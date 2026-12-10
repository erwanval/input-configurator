//! Scenarios: simulated devices and scripted steps, played by `ic-sim play` in a test VM.
//!
//! ```toml
//! version = 1
//! desktop = "KDE"                      # optional: only in a session of that desktop (below)
//! [devices]
//! naga = { description = "../devices/razer-naga-trinity.toml", port = "1-2" }
//!
//! [[steps]]
//! create = "naga"
//! [[steps]]
//! wait-ms = 1500                       # let udev and the desktop see the device
//! [[steps]]
//! tap = "naga/if2/KEY_1"               # <device>/<node>/<code>; node = if<N> or #<index>
//! hold-ms = 50
//! [[steps]]
//! emit = "naga/if0/REL_WHEEL"          # any event, with its value
//! value = -1
//! [[steps]]
//! tap = "g910/hid/G1"                  # a vendor input, through the device's fake firmware
//! [[steps]]
//! emit = "naga/hid/panel"              # (G1-G9, M1-M3, MR, drop-reply, clear-log;
//! value = 2                            #  panel = 0-3)
//! [[steps]]
//! state = "naga"                       # the firmware's state and force-feedback requests,
//! expect = ["dpi 800x800"]             # checked like a command's output
//! [[steps]]
//! inputs = "naga"                      # prints the inputN of each node
//! [[steps]]
//! exec = ["input-configurator-service", "--list"]
//! expect = ["slot 1", "port 1-2,"]      # substrings of its output (stdout and stderr), in order
//! expect-absent = ["[simulated]"]       # substrings that must not appear
//! exit-code = 0                         # the exit status it must end with (default 0)
//! within-ms = 3000                      # retry every 200 ms until all the above hold
//! [[steps]]
//! exec = ["python3", "-I", "../run/tray.py", "tooltip"]
//! desktop = "KDE"                      # this step only in a KDE session
//! [[steps]]
//! remove = "naga"
//! ```
//! Description paths are relative to the scenario file. Devices left at the end are removed.
//! `desktop` names a desktop as `XDG_CURRENT_DESKTOP` does (`KDE`, `GNOME`; case doesn't
//! matter), for checks of one desktop's own parts (KWin, Plasma's tray and notifications). In
//! another session, a scenario with it is skipped (`ic-sim play` exits with 77, which the VM
//! runner reports as skipped) and a step with it does nothing.
//! A step that fails (a command's exit status, a missing or unwanted substring) stops the
//! scenario with an error, so `ic-sim play` exits with a failure (test layer 2, ADR 0012).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ic_codes::{Code, EventType};
use ic_uinput::Event;
use serde::Deserialize;

use crate::description::Description;
use crate::live::Live;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeviceRef {
    description: PathBuf,
    port: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Step {
    create: Option<String>,
    remove: Option<String>,
    wait_ms: Option<u64>,
    press: Option<String>,
    release: Option<String>,
    tap: Option<String>,
    hold_ms: Option<u64>,
    emit: Option<String>,
    value: Option<i32>,
    inputs: Option<String>,
    state: Option<String>,
    exec: Option<Vec<String>>,
    expect: Option<Vec<String>>,
    expect_absent: Option<Vec<String>>,
    exit_code: Option<i32>,
    within_ms: Option<u64>,
    desktop: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    desktop: Option<String>,
    devices: BTreeMap<String, DeviceRef>,
    steps: Vec<Step>,
}

/// What a step does, checked before anything runs.
#[derive(Debug, PartialEq)]
enum Action {
    Create(String),
    Remove(String),
    Wait(u64),
    Emit(Target, Vec<i32>, u64),
    Inputs(String),
    State(String, Expect),
    Exec(Vec<String>, Expect),
}

/// What a command must end with: its exit status, what its output must contain (in order) and
/// must not contain, and how long it may be retried until it does.
#[derive(Debug, Default, PartialEq)]
struct Expect {
    in_order: Vec<String>,
    absent: Vec<String>,
    exit_code: i32,
    within_ms: u64,
}

impl Expect {
    fn is_empty(&self) -> bool {
        self.in_order.is_empty() && self.absent.is_empty() && self.exit_code == 0
    }

    /// Checks `output`; the error names the first expectation that failed.
    fn check(&self, output: &str) -> Result<(), String> {
        let mut rest = output;
        for want in &self.in_order {
            match rest.find(want.as_str()) {
                Some(at) => rest = &rest[at + want.len()..],
                None if output.contains(want.as_str()) => {
                    return Err(format!(
                        "`{want}` appears, but not after the ones before it"
                    ));
                }
                None => return Err(format!("`{want}` isn't in the output")),
            }
        }
        match self.absent.iter().find(|a| output.contains(a.as_str())) {
            Some(a) => Err(format!("`{a}` is in the output")),
            None => Ok(()),
        }
    }
}

/// An event source: a device, and one of its nodes and a code, or a vendor input.
#[derive(Debug, PartialEq)]
struct Target {
    device: String,
    input: Input,
}

#[derive(Debug, PartialEq)]
enum Input {
    Node(usize, Code),
    Vendor(String),
}

#[derive(Debug)]
pub struct Scenario {
    /// The desktop the whole scenario needs.
    pub desktop: Option<String>,
    devices: BTreeMap<String, (Description, String)>,
    /// Each step's action, and the desktop it needs.
    actions: Vec<(Action, Option<String>)>,
}

/// The exit status of `ic-sim play` for a scenario skipped in this session.
pub const SKIPPED: u8 = 77;

/// The graphical session's desktop names, as `XDG_CURRENT_DESKTOP` gives them. Over SSH, where
/// it isn't set: the user manager's copy, which the graphical session imports; else the
/// `Desktop` of seat0's active session (empty for GDM's autologin, seen on Fedora GNOME).
pub fn session_desktops() -> Vec<String> {
    let run = |cmd: &str, args: &[&str]| {
        Command::new(cmd)
            .args(args)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    let mut names = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if names.is_empty() {
        names = run("systemctl", &["--user", "show-environment"])
            .lines()
            .find_map(|l| l.strip_prefix("XDG_CURRENT_DESKTOP="))
            .unwrap_or_default()
            .to_owned();
    }
    if names.is_empty() {
        let session = run(
            "loginctl",
            &["show-seat", "seat0", "-p", "ActiveSession", "--value"],
        );
        names = run(
            "loginctl",
            &["show-session", session.trim(), "-p", "Desktop", "--value"],
        );
    }
    names
        .trim()
        .split(':')
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Whether `want` is one of the session's desktops.
pub fn runs_on(want: &str, desktops: &[String]) -> bool {
    desktops.iter().any(|d| d.eq_ignore_ascii_case(want))
}

impl Scenario {
    pub fn load(path: &Path) -> Result<Scenario, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let base = path.parent().unwrap_or(Path::new("."));
        Scenario::parse(&text, &|p| {
            let full = base.join(p);
            std::fs::read_to_string(&full).map_err(|e| format!("{}: {e}", full.display()))
        })
    }

    fn parse(
        text: &str,
        read: &dyn Fn(&Path) -> Result<String, String>,
    ) -> Result<Scenario, String> {
        let file: File = toml_edit::de::from_str(text).map_err(|e| e.to_string())?;
        if file.version != 1 {
            return Err(format!("scenario format version {}", file.version));
        }
        let mut devices = BTreeMap::new();
        for (name, d) in file.devices {
            let desc = Description::parse(&read(&d.description)?)
                .map_err(|e| format!("{}: {e}", d.description.display()))?;
            devices.insert(name, (desc, d.port));
        }
        let actions = file
            .steps
            .into_iter()
            .enumerate()
            .map(|(i, s)| {
                let desktop = s.desktop.clone();
                action(s, &devices)
                    .map(|a| (a, desktop))
                    .map_err(|e| format!("step {}: {e}", i + 1))
            })
            .collect::<Result<_, _>>()?;
        Ok(Scenario {
            desktop: file.desktop,
            devices,
            actions,
        })
    }

    /// Plays the steps. Creating devices needs the VM check to have passed.
    pub fn play(&self, desktops: &[String]) -> Result<(), String> {
        let mut live: BTreeMap<&str, Live> = BTreeMap::new();
        for (action, desktop) in &self.actions {
            if desktop.is_some() && desktops.is_empty() {
                return Err("a step names a desktop, and this session's isn't known".into());
            }
            if let Some(want) = desktop.as_deref().filter(|w| !runs_on(w, desktops)) {
                println!(
                    "(a step for {want} only: skipped in {})",
                    desktops.join(":")
                );
                continue;
            }
            match action {
                Action::Create(name) => {
                    let (desc, port) = &self.devices[name];
                    let dev =
                        Live::create(desc, port).map_err(|e| format!("creating {name} {e}"))?;
                    println!("created {name} ({}) on port {port}", desc.name);
                    live.insert(name, dev);
                }
                Action::Remove(name) => {
                    live.remove(name.as_str());
                    println!("removed {name}");
                }
                Action::Wait(ms) => std::thread::sleep(Duration::from_millis(*ms)),
                Action::Emit(t, values, hold) => {
                    let dev = live
                        .get(t.device.as_str())
                        .ok_or_else(|| format!("{} isn't created", t.device))?;
                    for (k, v) in values.iter().enumerate() {
                        if k > 0 {
                            std::thread::sleep(Duration::from_millis(*hold));
                        }
                        match &t.input {
                            Input::Node(node, code) => dev.write(
                                *node,
                                &[Event::new(code.ty as u16, code.code, *v), Event::syn()],
                            ),
                            Input::Vendor(input) => dev.vendor(input, *v),
                        }
                        .map_err(|e| format!("{}: {e}", t.device))?;
                    }
                }
                Action::Inputs(name) => {
                    let dev = live
                        .get(name.as_str())
                        .ok_or_else(|| format!("{name} isn't created"))?;
                    println!("{name}: {}", dev.sysnames().join(" "));
                }
                Action::State(name, expect) => {
                    println!("state of {name}");
                    checked(&format!("state of {name}"), expect, || {
                        let dev = live
                            .get(name.as_str())
                            .ok_or_else(|| format!("{name} isn't created"))?;
                        Ok((dev.state(), None))
                    })?;
                }
                Action::Exec(cmd, expect) => {
                    println!("$ {}", cmd.join(" "));
                    checked(&format!("`{}`", cmd.join(" ")), expect, || {
                        let out = Command::new(&cmd[0])
                            .args(&cmd[1..])
                            .output()
                            .map_err(|e| format!("{}: {e}", cmd[0]))?;
                        let text = format!(
                            "{}{}",
                            String::from_utf8_lossy(&out.stdout),
                            String::from_utf8_lossy(&out.stderr)
                        );
                        Ok((text, Some(out.status)))
                    })?;
                }
            }
        }
        Ok(())
    }
}

/// Runs `run` until its output meets `expect`, every 200 ms for at most `within-ms`, then
/// prints the last output. `run` gives the output, and an exit status for a command.
fn checked(
    what: &str,
    expect: &Expect,
    mut run: impl FnMut() -> Result<(String, Option<std::process::ExitStatus>), String>,
) -> Result<(), String> {
    let start = Instant::now();
    let mut tries = 0;
    loop {
        tries += 1;
        let (text, status) = run()?;
        let result = match status.map(|s| (s, s.code())) {
            Some((_, Some(c))) if c == expect.exit_code => expect.check(&text),
            Some((s, _)) => Err(format!(
                "ended with {s} instead of exit status {}",
                expect.exit_code
            )),
            None => expect.check(&text),
        };
        let late = start.elapsed() >= Duration::from_millis(expect.within_ms);
        if result.is_ok() || late {
            print!("{text}");
            result.map_err(|e| format!("{what}: {e}"))?;
            if !expect.is_empty() || tries > 1 {
                println!(
                    "(expectations met after {tries} tries, {} ms)",
                    start.elapsed().as_millis()
                );
            }
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn action(s: Step, devices: &BTreeMap<String, (Description, String)>) -> Result<Action, String> {
    let known = |name: &str| {
        devices
            .contains_key(name)
            .then(|| name.to_owned())
            .ok_or_else(|| format!("no device `{name}` in [devices]"))
    };
    let hold = s.hold_ms.unwrap_or(30);
    let expect = Expect {
        in_order: s.expect.clone().unwrap_or_default(),
        absent: s.expect_absent.clone().unwrap_or_default(),
        exit_code: s.exit_code.unwrap_or(0),
        within_ms: s.within_ms.unwrap_or(0),
    };
    if (!expect.is_empty() || expect.within_ms > 0) && s.exec.is_none() && s.state.is_none() {
        return Err(
            "`expect`, `expect-absent`, `exit-code` and `within-ms` go with `exec` or `state`"
                .into(),
        );
    }
    if s.state.is_some() && s.exit_code.is_some() {
        return Err("`exit-code` goes with `exec`".into());
    }
    let set = [
        s.create.is_some(),
        s.remove.is_some(),
        s.wait_ms.is_some(),
        s.press.is_some(),
        s.release.is_some(),
        s.tap.is_some(),
        s.emit.is_some(),
        s.inputs.is_some(),
        s.state.is_some(),
        s.exec.is_some(),
    ];
    if set.iter().filter(|b| **b).count() != 1 {
        return Err("exactly one action per step".into());
    }
    Ok(match s {
        Step {
            create: Some(d), ..
        } => Action::Create(known(&d)?),
        Step {
            remove: Some(d), ..
        } => Action::Remove(known(&d)?),
        Step {
            wait_ms: Some(ms), ..
        } => Action::Wait(ms),
        Step { press: Some(t), .. } => Action::Emit(target(&t, devices)?, vec![1], 0),
        Step {
            release: Some(t), ..
        } => Action::Emit(target(&t, devices)?, vec![0], 0),
        Step { tap: Some(t), .. } => Action::Emit(target(&t, devices)?, vec![1, 0], hold),
        Step {
            emit: Some(t),
            value,
            ..
        } => {
            let value = value.ok_or("`emit` needs a `value`")?;
            Action::Emit(target(&t, devices)?, vec![value], 0)
        }
        Step {
            inputs: Some(d), ..
        } => Action::Inputs(known(&d)?),
        Step { state: Some(d), .. } => Action::State(known(&d)?, expect),
        Step {
            exec: Some(cmd), ..
        } if !cmd.is_empty() => Action::Exec(cmd, expect),
        _ => return Err("`exec` needs a command".into()),
    })
}

/// `naga/if2/KEY_1`, `pad/#0/BTN_SOUTH` or `g910/hid/G1`.
fn target(s: &str, devices: &BTreeMap<String, (Description, String)>) -> Result<Target, String> {
    let mut parts = s.splitn(3, '/');
    let (Some(device), Some(node), Some(code)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(format!("`{s}`: expected <device>/<node>/<code>"));
    };
    let (desc, _) = devices
        .get(device)
        .ok_or_else(|| format!("no device `{device}`"))?;
    if node == "hid" {
        if desc.firmware.is_none() {
            return Err(format!("{device} has no fake firmware for `{code}`"));
        }
        return Ok(Target {
            device: device.to_owned(),
            input: Input::Vendor(code.to_owned()),
        });
    }
    let code = Code::from_name(code).ok_or_else(|| format!("unknown code `{code}`"))?;
    let node = if let Some(i) = node.strip_prefix('#') {
        let i: usize = i.parse().map_err(|_| format!("`{node}`: bad node index"))?;
        (i < desc.nodes.len())
            .then_some(i)
            .ok_or(format!("no node {node}"))?
    } else if let Some(iface) = node.strip_prefix("if").and_then(|n| n.parse::<u8>().ok()) {
        desc.nodes
            .iter()
            .position(|n| n.interface == Some(iface) && n.sends(code.ty, code.code))
            .ok_or_else(|| format!("no node on interface {iface} sends {code}"))?
    } else {
        return Err(format!("`{node}`: a node is if<N> or #<index>"));
    };
    if !desc.nodes[node].sends(code.ty, code.code) && code.ty != EventType::Syn {
        return Err(format!("node {node} of {device} doesn't send {code}"));
    }
    Ok(Target {
        device: device.to_owned(),
        input: Input::Node(node, code),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESC: &str = r#"
version = 1
name = "Test mouse"
[[nodes]]
interface = 0
name = "Test mouse"
bus = "usb"
vid = 0x1234
pid = 0x5678
version = 1
keys = ["BTN_LEFT"]
rel = ["REL_X", "REL_WHEEL"]
[[nodes]]
interface = 2
name = "Test mouse"
bus = "usb"
vid = 0x1234
pid = 0x5678
version = 1
keys = ["KEY_1"]
"#;

    fn parse(steps: &str) -> Result<Scenario, String> {
        let text = format!(
            "version = 1\n[devices]\nm = {{ description = \"m.toml\", port = \"1-2\" }}\n{steps}"
        );
        Scenario::parse(&text, &|_| Ok(DESC.to_owned()))
    }

    #[test]
    fn steps() {
        let s = parse(
            "[[steps]]\ncreate = \"m\"\n[[steps]]\ntap = \"m/if2/KEY_1\"\nhold-ms = 40\n\
             [[steps]]\nemit = \"m/#0/REL_WHEEL\"\nvalue = -1\n[[steps]]\nremove = \"m\"\n",
        )
        .unwrap();
        assert_eq!(s.actions.len(), 4);
        assert_eq!(s.actions[0].0, Action::Create("m".into()));
        let Action::Emit(t, values, hold) = &s.actions[1].0 else {
            panic!()
        };
        assert_eq!(t.input, Input::Node(1, Code::from_name("KEY_1").unwrap()));
        assert_eq!((values.as_slice(), *hold), (&[1, 0][..], 40));
        let Action::Emit(t, values, _) = &s.actions[2].0 else {
            panic!()
        };
        assert_eq!(
            t.input,
            Input::Node(0, Code::from_name("REL_WHEEL").unwrap())
        );
        assert_eq!(values.as_slice(), &[-1][..]);
    }

    #[test]
    fn desktops() {
        let s = parse("[[steps]]\nexec = [\"true\"]\ndesktop = \"KDE\"\n[[steps]]\nwait-ms = 1\n")
            .unwrap();
        assert_eq!(s.desktop, None);
        assert_eq!(s.actions[0].1.as_deref(), Some("KDE"));
        assert_eq!(s.actions[1].1, None);
        let whole = Scenario::parse(
            "version = 1\ndesktop = \"KDE\"\n[devices]\n[[steps]]\nwait-ms = 1\n",
            &|_| Ok(DESC.to_owned()),
        )
        .unwrap();
        assert_eq!(whole.desktop.as_deref(), Some("KDE"));
        let kde = ["KDE".to_owned()];
        let gnome = ["GNOME".to_owned(), "GNOME-Classic".to_owned()];
        assert!(runs_on("kde", &kde));
        assert!(!runs_on("KDE", &gnome));
        assert!(runs_on("GNOME", &gnome));
        assert!(!runs_on("KDE", &[]));
    }

    #[test]
    fn expectations() {
        let s = parse(
            "[[steps]]\nexec = [\"true\"]\nexpect = [\"slot 1\", \"slot 2\"]\n\
             expect-absent = [\"[simulated]\"]\n",
        )
        .unwrap();
        let Action::Exec(_, e) = &s.actions[0].0 else {
            panic!()
        };
        assert_eq!(e.check("a slot 1, b slot 2"), Ok(()));
        assert!(
            e.check("b slot 2, a slot 1")
                .unwrap_err()
                .contains("not after")
        );
        assert!(e.check("a slot 1").unwrap_err().contains("isn't in"));
        assert!(
            e.check("slot 1 slot 2 [simulated]")
                .unwrap_err()
                .contains("is in")
        );
        // The same substring twice must appear twice.
        let twice = Expect {
            in_order: vec!["naga".into(), "naga".into()],
            ..Expect::default()
        };
        assert!(twice.check("one naga").is_err());
        assert_eq!(twice.check("naga, naga"), Ok(()));
    }

    #[test]
    fn mistakes_are_caught_before_anything_runs() {
        for (steps, error) in [
            ("[[steps]]\ncreate = \"x\"\n", "no device `x`"),
            (
                "[[steps]]\ntap = \"m/if2/KEY_2\"\n",
                "no node on interface 2 sends KEY_2",
            ),
            ("[[steps]]\ntap = \"m/#0/KEY_1\"\n", "doesn't send KEY_1"),
            ("[[steps]]\nemit = \"m/#0/REL_X\"\n", "needs a `value`"),
            (
                "[[steps]]\ncreate = \"m\"\nremove = \"m\"\n",
                "exactly one action",
            ),
            ("[[steps]]\ntypo = 1\n", "typo"),
            (
                "[[steps]]\ncreate = \"m\"\nexpect = [\"x\"]\n",
                "go with `exec`",
            ),
            ("[[steps]]\ntap = \"m/hid/G1\"\n", "no fake firmware"),
            (
                "[[steps]]\nstate = \"m\"\nexit-code = 1\n",
                "goes with `exec`",
            ),
        ] {
            let e = parse(steps).err().unwrap_or_default();
            assert!(e.contains(error), "{steps}: {e}");
        }
    }
}
