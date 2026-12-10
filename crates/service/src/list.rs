//! `input-configurator-service --list [--all]`: the devices as the service sees them.
//!
//! Read-only: it reads udev and sysfs, and opens each node only to check access (no read, no
//! grab). Serials are never printed, only whether they're usable (ADR 0009).

use std::fmt::Write as _;

use ic_codes::{Code, EventType};
use ic_definitions::OWN_PHYS;
use ic_ipc::{ListedDevice, ListedKind};

use crate::devices::{Device, NodeKind, Origin, Serial};
use crate::slots::Slots;

const KEY_LEFTCTRL: u16 = 29;
const KEY_RIGHTCTRL: u16 = 97;
const KEY_LEFTALT: u16 = 56;
const KEY_RIGHTALT: u16 = 100;
const KEY_BACKSPACE: u16 = 14;

pub fn run(all: bool) -> Result<String, String> {
    let nodes = crate::devices::scan().map_err(|e| format!("can't read udev: {e}"))?;
    let devices = crate::devices::group(nodes, cfg!(feature = "simulated-devices"));
    Ok(render(&devices, all, &|path| {
        std::fs::File::open(path).is_ok()
    }))
}

/// The text of `--list`; `can_open` checks access to a node.
pub fn render(devices: &[Device], all: bool, can_open: &dyn Fn(&str) -> bool) -> String {
    let listed: Vec<&Device> = devices.iter().filter(|d| d.listed).collect();
    // Slots as a fresh service start numbers them (rule 4). Once the service runs, it will
    // answer this over IPC with its own slot map.
    let slots = Slots::new("").assign_at_start(&listed);
    let mut rows: Vec<(&Device, Option<u32>)> = listed
        .iter()
        .copied()
        .zip(slots.into_iter().map(Some))
        .collect();
    rows.sort_by(|(a, sa), (b, sb)| (&a.name, &a.type_id, sa).cmp(&(&b.name, &b.type_id, sb)));

    let mut out = String::new();
    for (d, slot) in &rows {
        device(&mut out, d, *slot, can_open);
    }
    let hidden: Vec<&Device> = devices.iter().filter(|d| !d.listed).collect();
    if all {
        for d in &hidden {
            device(&mut out, d, None, can_open);
        }
    } else if !hidden.is_empty() {
        let _ = writeln!(
            out,
            "{} more (virtual devices, receivers, power buttons…): --list --all",
            hidden.len()
        );
    }
    if rows.is_empty() {
        out.insert_str(0, "No keyboard, mouse or controller found.\n");
    }
    out
}

/// What *Show all devices* adds to the device list (`SPEC.md` §4.2): every device the list hides
/// that has an event node, read-only. The app's own virtual devices are told by their `phys`
/// (`ic_definitions::OWN_PHYS`) under `/devices/virtual/`, never by VID:PID: virtual pads reuse
/// a real pad's ids. `pad` names virtual pad `<n>` (`input-configurator/pad/<n>`).
pub fn hidden(devices: &[Device], pad: &dyn Fn(u32) -> String) -> Vec<ListedDevice> {
    let mut out: Vec<ListedDevice> = devices
        .iter()
        .filter(|d| !d.listed)
        .filter_map(|d| {
            let node = d.nodes.iter().find(|n| n.raw.kind == NodeKind::Event)?;
            let name = node.raw.name.clone();
            let (kind, label) = match d.origin {
                Origin::Own => (ListedKind::Own, own_label(&node.raw.phys, &name, pad)),
                Origin::OtherVirtual => (ListedKind::Other, name.clone()),
                Origin::Physical | Origin::Simulated => (ListedKind::NonInput, d.name.clone()),
            };
            Some(ListedDevice {
                name,
                label,
                kind,
                node: node
                    .raw
                    .devnode
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
            })
        })
        .collect();
    out.sort_by(|a, b| (a.kind, &a.label, &a.node).cmp(&(b.kind, &b.label, &b.node)));
    out
}

/// What one of the app's own virtual devices is, from its `phys` (ADR 0018), e.g. "Virtual
/// device of Razer Naga Trinity (Input Configurator)".
fn own_label(phys: &str, name: &str, pad: &dyn Fn(u32) -> String) -> String {
    const SUFFIX: &str = " (Input Configurator)";
    let of = name.strip_suffix(SUFFIX).unwrap_or(name);
    let what = phys.strip_prefix(OWN_PHYS).unwrap_or(phys);
    match what.split('/').collect::<Vec<_>>().as_slice() {
        ["dev", ..] => format!("Virtual device of {of}{SUFFIX}"),
        ["companion", ..] => format!("Virtual keyboard and mouse of {of}{SUFFIX}"),
        ["pad", n] => match n.parse() {
            Ok(n) => pad(n),
            Err(_) => format!("Virtual pad{SUFFIX}"),
        },
        ["macros"] => format!("Macro pointer{SUFFIX}"),
        ["absolute"] => format!("Absolute pointer{SUFFIX}"),
        _ => name.to_owned(),
    }
}

fn device(out: &mut String, d: &Device, slot: Option<u32>, can_open: &dyn Fn(&str) -> bool) {
    let what = match (d.origin, slot) {
        (Origin::Physical | Origin::Simulated, Some(s)) => format!("{}, slot {s}", d.type_id),
        (Origin::Physical | Origin::Simulated, None) => format!("{}, not listed", d.type_id),
        (Origin::Own, _) => "own virtual device, never opened".into(),
        (Origin::OtherVirtual, _) => "another program's virtual device, read-only".into(),
    };
    let sim = if d.origin == Origin::Simulated {
        " [simulated]"
    } else {
        ""
    };
    let _ = writeln!(out, "{}{sim}  ({what})", d.name);

    let serial = match d.serial {
        Serial::None => "none",
        Serial::Placeholder => "placeholder",
        Serial::Unreliable => "unreliable (definition)",
        Serial::Duplicate => "same on two devices",
        Serial::Usable => "usable",
    };
    let kind = format!("{:?}", d.kind).to_lowercase();
    let definition = if d.shipped { "shipped" } else { "generic" };
    let _ = writeln!(
        out,
        "  {kind}, {} {:04x}:{:04x}, port {}, serial {serial}, {definition} definition{}",
        d.bus,
        d.vid,
        d.pid,
        d.port_path.as_deref().unwrap_or("none"),
        if emergency_combo(d) {
            ", emergency stop combo available"
        } else {
            ""
        },
    );
    for n in &d.nodes {
        let role = n.role.as_deref().unwrap_or("-");
        let iface = n.interface.map_or("-".into(), |i| format!("if{i}"));
        let input = n
            .raw
            .input_number
            .map_or("-".into(), |i| format!("input{i}"));
        let access = if d.origin == Origin::Own || can_open(&n.raw.devnode) {
            ""
        } else {
            "  NO ACCESS"
        };
        let mut caps: Vec<&str> = n.raw.capabilities.iter().map(|c| c.name()).collect();
        if caps.is_empty() && n.raw.kind == NodeKind::Event {
            caps.push("unclassified");
        }
        let _ = writeln!(
            out,
            "    {role:<8} {:<20} {iface:<4} {input:<8} {:<26} {}{access}",
            n.raw.devnode,
            caps.join(" "),
            codes(n),
        );
        if n.raw.kind == NodeKind::Event && !n.raw.name.is_empty() {
            let _ = writeln!(out, "             \"{}\"  {}", n.raw.name, n.raw.phys);
        }
    }
    out.push('\n');
}

fn codes(n: &crate::devices::Node) -> String {
    if n.raw.kind == NodeKind::Hidraw {
        return "hidraw".into();
    }
    let mut parts = Vec::new();
    let keys = n.raw.keys.count();
    if keys > 0 {
        // Which of the emergency stop's keys this node can send, for the hardware checklist.
        let combo: Vec<&str> = [
            ("Ctrl", [KEY_LEFTCTRL, KEY_RIGHTCTRL]),
            ("Alt", [KEY_LEFTALT, KEY_RIGHTALT]),
            ("Backspace", [KEY_BACKSPACE; 2]),
        ]
        .into_iter()
        .filter(|(_, codes)| codes.iter().any(|c| n.raw.keys.has(*c)))
        .map(|(name, _)| name)
        .collect();
        if combo.is_empty() {
            parts.push(format!("{keys} keys/buttons"));
        } else {
            parts.push(format!("{keys} keys/buttons ({})", combo.join(" ")));
        }
    }
    for (ty, bits, prefix) in [
        (EventType::Rel, &n.raw.rel, "REL_"),
        (EventType::Abs, &n.raw.abs, "ABS_"),
    ] {
        let names: Vec<String> = bits
            .codes()
            .map(|c| {
                Code::new(ty, c)
                    .to_string()
                    .trim_start_matches(prefix)
                    .to_owned()
            })
            .collect();
        if !names.is_empty() {
            parts.push(format!(
                "{} {}",
                prefix.trim_end_matches('_').to_lowercase(),
                names.join(" ")
            ));
        }
    }
    parts.join(", ")
}

/// Ctrl, Alt and Backspace available on the device's keyboard nodes (`SPEC.md` §5.2: all on the
/// same device, any of its nodes).
fn emergency_combo(d: &Device) -> bool {
    let has = |code| d.nodes.iter().any(|n| n.raw.keys.has(code));
    (has(KEY_LEFTCTRL) || has(KEY_RIGHTCTRL))
        && (has(KEY_LEFTALT) || has(KEY_RIGHTALT))
        && has(KEY_BACKSPACE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{RawNode, group};

    fn own_virtual_device() -> RawNode {
        let syspath = "/sys/devices/virtual/input/input99/event99".to_string();
        RawNode {
            devnode: "/dev/input/event99".into(),
            ancestors: vec![crate::devices::Ancestor {
                syspath: "/sys/devices/virtual/input/input99".into(),
                subsystem: "input".into(),
                ..Default::default()
            }],
            syspath,
            phys: "input-configurator/dev/razer-naga-trinity/1".into(),
            name: "Razer Naga Trinity (Input Configurator)".into(),
            ..Default::default()
        }
    }

    #[test]
    fn never_prints_serials_or_opens_own_devices() {
        let mut nodes = crate::devices::reference_machine();
        nodes.push(own_virtual_device());
        let devices = group(nodes, false);
        let text = render(&devices, true, &|path| {
            assert_ne!(path, "/dev/input/event99", "opened an own virtual device");
            true
        });
        for serial in ["FAKE0123", "FAKEPAD1", "00000000001A"] {
            assert!(!text.contains(serial), "serial printed:\n{text}");
        }
        assert!(text.contains("own virtual device, never opened"), "{text}");
        assert!(
            text.contains("Razer Naga Trinity  (razer-naga-trinity, slot 1)"),
            "{text}"
        );
        assert!(text.contains("serial unreliable (definition)"), "{text}");
    }

    fn virtual_node(n: u32, phys: &str, name: &str) -> RawNode {
        RawNode {
            devnode: format!("/dev/input/event{n}"),
            ancestors: vec![crate::devices::Ancestor {
                syspath: format!("/sys/devices/virtual/input/input{n}"),
                subsystem: "input".into(),
                ..Default::default()
            }],
            syspath: format!("/sys/devices/virtual/input/input{n}/event{n}"),
            phys: phys.into(),
            name: name.into(),
            // A virtual pad has the ids of an Xbox 360 pad, like a real one.
            vid: 0x045e,
            pid: 0x028e,
            capabilities: [ic_definitions::Capability::Joystick].into(),
            ..Default::default()
        }
    }

    #[test]
    fn show_all_devices_lists_own_other_and_non_input_devices() {
        let mut nodes = crate::devices::reference_machine();
        nodes.push(own_virtual_device());
        nodes.push(virtual_node(
            100,
            "input-configurator/pad/1",
            "Microsoft X-Box 360 pad",
        ));
        nodes.push(virtual_node(
            101,
            "input-configurator/pad/2",
            "Microsoft X-Box 360 pad",
        ));
        nodes.push(virtual_node(
            102,
            "input-configurator/macros",
            "Input Configurator macros",
        ));
        nodes.push(virtual_node(
            103,
            "input-configurator/companion/xbox-one-controller/2",
            "Xbox One controller 2 (Input Configurator)",
        ));
        nodes.push(virtual_node(104, "", "Steam Virtual Gamepad"));
        let button = "/sys/devices/LNXSYSTM:00/LNXPWRBN:00";
        nodes.push(RawNode {
            devnode: "/dev/input/event3".into(),
            syspath: format!("{button}/input/input3/event3"),
            ancestors: vec![
                crate::devices::Ancestor {
                    syspath: format!("{button}/input/input3"),
                    subsystem: "input".into(),
                    ..Default::default()
                },
                crate::devices::Ancestor {
                    syspath: button.into(),
                    subsystem: "acpi".into(),
                    ..Default::default()
                },
            ],
            name: "Power Button".into(),
            phys: "LNXPWRBN/button/input0".into(),
            bus: 0x19,
            capabilities: [ic_definitions::Capability::Keys].into(),
            ..Default::default()
        });
        let devices = group(nodes, false);
        let pad = |n: u32| match n {
            1 => "Virtual pad for keyboard and mouse output (Input Configurator)".to_owned(),
            _ => format!("Virtual pad of Xbox One controller {n} (Input Configurator)"),
        };
        let listed: Vec<(ListedKind, String, String)> = hidden(&devices, &pad)
            .into_iter()
            .map(|d| (d.kind, d.label, d.node))
            .collect();
        let own = |label: &str, node: &str| (ListedKind::Own, label.to_owned(), node.to_owned());
        let hidden_physical: Vec<&(ListedKind, String, String)> = listed
            .iter()
            .filter(|(k, ..)| *k == ListedKind::NonInput)
            .collect();
        assert_eq!(
            listed[..6],
            [
                own("Macro pointer (Input Configurator)", "event102"),
                own(
                    "Virtual device of Razer Naga Trinity (Input Configurator)",
                    "event99"
                ),
                own(
                    "Virtual keyboard and mouse of Xbox One controller 2 (Input Configurator)",
                    "event103"
                ),
                own(
                    "Virtual pad for keyboard and mouse output (Input Configurator)",
                    "event100"
                ),
                own(
                    "Virtual pad of Xbox One controller 2 (Input Configurator)",
                    "event101"
                ),
                (
                    ListedKind::Other,
                    "Steam Virtual Gamepad".into(),
                    "event104".into()
                ),
            ]
        );
        // The power button; the receiver's hidraw nodes have no event node; the listed
        // devices aren't here.
        assert_eq!(
            hidden_physical,
            [&(
                ListedKind::NonInput,
                "Power Button".to_owned(),
                "event3".to_owned()
            )]
        );
        assert!(
            !listed.iter().any(|(_, l, _)| l == "Razer Naga Trinity"),
            "{listed:?}"
        );
    }

    #[test]
    fn hidden_devices_are_counted() {
        let devices = group(crate::devices::reference_machine(), false);
        let text = render(&devices, false, &|_| false);
        assert!(text.contains("1 more (virtual devices"), "{text}");
        assert!(text.contains("NO ACCESS"), "{text}");
    }
}
