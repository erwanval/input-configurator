//! The test VM runner (ADR 0012): test layers 2 and 5 in the libvirt test VMs, over SSH.
//!
//! Each VM has two snapshots. `clean` is the VM as installed (updated, SSH, guest agent).
//! `harness` is built from it by this runner (`tools/test-vm/snapshot/`: the polkit rule, the
//! test user's autologin, the SSH key) and rebuilt by itself when those files or the key change.
//! A run reverts to `harness`, copies the builds and fixtures, runs the layer's tests, keeps the
//! logs in `target/test-vm/` and shuts the VM down.
//!
//! The SSH key, its known-hosts file and an ssh config for reaching the VMs by name live in
//! `$XDG_STATE_HOME/input-configurator/test-vms/` (default `~/.local/state/…`), outside the
//! repository and the scratchpads, so they last across sessions and worktrees.

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::{Result, cargo, root};

pub struct Vm {
    pub name: &'static str,
    /// The test user; its password is the same word (test VMs only).
    pub user: &'static str,
}

pub const VMS: [Vm; 4] = [
    Vm {
        name: "ic-nobara-kde",
        user: "nobara",
    },
    Vm {
        name: "ic-bazzite-kde",
        user: "bazzite",
    },
    Vm {
        name: "ic-fedora-kde",
        user: "fedora",
    },
    Vm {
        name: "ic-fedora-gnome",
        user: "fedora",
    },
];

/// The VMs of every run of layers 2 and 5 (ADR 0012); the others need `--vm` or `--all-vms`.
const EVERY_RUN: [&str; 2] = ["ic-nobara-kde", "ic-bazzite-kde"];

const HARNESS: &str = "harness";
const CLEAN: &str = "clean";
/// Where the runner's copy lives in the VM, under the test user's home.
const REMOTE_DIR: &str = "ic-test";

pub const HELP: &str = "\
  test 2|5 [--vm <name>]... [--all-vms] [--only <test>]... [--keep-running]
                   layer 2 (simulated devices) or 5 (system tests) in the test VMs; by
                   default Nobara KDE and Bazzite KDE, one after the other. Logs in
                   target/test-vm/<vm>/. --only runs the scenarios or scripts whose file
                   name starts with <test>. --keep-running leaves the VMs up afterwards.
  vm up <name>...  revert to the harness snapshot (built if needed), boot, print how to SSH
  vm down <name>...
                   shut the VMs down
  vm prepare <name>...
                   build or refresh the harness snapshots only
";

/// Options of `test 2|5` and `vm`.
struct Options {
    vms: Vec<&'static Vm>,
    keep_running: bool,
    only: Vec<String>,
}

fn parse_options(args: &[&str], default_every_run: bool) -> Result<Options> {
    let mut vms: Vec<&'static Vm> = Vec::new();
    let mut keep_running = false;
    let mut only = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match *a {
            "--vm" => {
                let name = it.next().ok_or("--vm needs a VM name")?;
                vms.push(find(name)?);
            }
            "--all-vms" => vms.extend(VMS.iter()),
            "--keep-running" => keep_running = true,
            "--only" => only.push((*it.next().ok_or("--only needs a test name")?).to_owned()),
            name if !name.starts_with("--") && !default_every_run => vms.push(find(name)?),
            other => return Err(format!("unknown option `{other}`")),
        }
    }
    if vms.is_empty() {
        if !default_every_run {
            return Err("name at least one VM".into());
        }
        vms = EVERY_RUN.iter().map(|n| find(n)).collect::<Result<_>>()?;
    }
    vms.dedup_by_key(|v| v.name);
    Ok(Options {
        vms,
        keep_running,
        only,
    })
}

/// `ic-nobara-kde` or `nobara-kde`.
fn find(name: &str) -> Result<&'static Vm> {
    VMS.iter()
        .find(|v| v.name == name || v.name.strip_prefix("ic-") == Some(name))
        .ok_or_else(|| {
            let names: Vec<&str> = VMS.iter().map(|v| v.name).collect();
            format!("no test VM `{name}`; they are {}", names.join(", "))
        })
}

// ---------------------------------------------------------------------------------------------
// Entry points

/// `cargo xtask test 2|5 …`.
pub fn test(layer: u8, args: &[&str]) -> Result {
    let opts = parse_options(args, true)?;
    let keys = Keys::ensure()?;
    let stage = stage(layer)?;
    if !opts.only.is_empty() {
        for dir in ["scenarios", "system-tests"] {
            for name in files(&stage.join(dir), "")? {
                if !opts.only.iter().any(|o| name.starts_with(o.as_str())) {
                    fs::remove_file(stage.join(dir).join(&name)).map_err(|e| e.to_string())?;
                }
            }
        }
    }
    let mut results = Vec::new();
    for vm in &opts.vms {
        let r = run_layer(vm, layer, &keys, &stage, opts.keep_running);
        if let Err(e) = &r {
            say(vm, &format!("error: {e}"));
        }
        results.push((vm, r));
    }
    summary(layer, &results)
}

/// `cargo xtask vm up|down|prepare …`.
pub fn command(args: &[&str]) -> Result {
    let (cmd, rest) = args.split_first().ok_or("vm up | down | prepare")?;
    let opts = parse_options(rest, false)?;
    match *cmd {
        "up" => {
            let keys = Keys::ensure()?;
            for vm in &opts.vms {
                let ip = boot_harness(vm, &keys)?;
                say(
                    vm,
                    &format!("up at {ip}: ssh -F {} {}", keys.config().display(), vm.name),
                );
            }
            Ok(())
        }
        "down" => opts.vms.iter().try_for_each(|vm| shutdown(vm)),
        "prepare" => {
            let keys = Keys::ensure()?;
            opts.vms.iter().try_for_each(|vm| ensure_harness(vm, &keys))
        }
        other => Err(format!("unknown `vm {other}`; use up, down or prepare")),
    }
}

// ---------------------------------------------------------------------------------------------
// A run

/// One test's result in one VM.
struct TestResult {
    name: String,
    passed: bool,
    /// The test doesn't apply to this VM (exit status 77): a scenario for another desktop, a
    /// system test with nothing to test.
    skipped: bool,
    log: PathBuf,
}

/// The exit status of a skipped test (`ic-sim play`'s, a system test's), as in automake.
const SKIPPED: i32 = 77;

fn run_layer(
    vm: &Vm,
    layer: u8,
    keys: &Keys,
    stage: &Path,
    keep_running: bool,
) -> Result<Vec<TestResult>> {
    let started = Instant::now();
    let result = boot_harness(vm, keys).and_then(|_| {
        say(vm, "copying the builds and fixtures");
        ssh(vm, keys, &format!("rm -rf {REMOTE_DIR}"))?;
        scp_dir(vm, keys, stage, REMOTE_DIR)?;
        let logs = root()
            .join("target/test-vm")
            .join(vm.name)
            .join(format!("layer{layer}"));
        let _ = fs::remove_dir_all(&logs);
        fs::create_dir_all(&logs).map_err(|e| format!("{}: {e}", logs.display()))?;
        match layer {
            2 => layer2(vm, keys, stage, &logs),
            5 => layer5(vm, keys, stage, &logs),
            _ => unreachable!("layers 2 and 5 only"),
        }
    });
    if keep_running {
        say(
            vm,
            &format!(
                "left running: ssh -F {} {}",
                keys.config().display(),
                vm.name
            ),
        );
    } else if let Err(e) = shutdown(vm) {
        say(vm, &format!("couldn't shut down: {e}"));
    }
    say(vm, &format!("done in {} s", started.elapsed().as_secs()));
    result
}

/// Layer 2: every scenario in `crates/sim/scenarios/`, played by `ic-sim` as the test user.
fn layer2(vm: &Vm, keys: &Keys, stage: &Path, logs: &Path) -> Result<Vec<TestResult>> {
    say(vm, "installing the access rule for simulated nodes");
    ssh(
        vm,
        keys,
        &format!("pkexec sh \"$HOME/{REMOTE_DIR}/run/setup-layer2.sh\" </dev/null"),
    )?;
    say(vm, "installing the service's user unit");
    ssh(vm, keys, &format!("sh {REMOTE_DIR}/run/setup-user.sh"))?;
    let mut results = Vec::new();
    for scenario in files(&stage.join("scenarios"), "toml")? {
        let cmd = format!(
            "cd {REMOTE_DIR}/scenarios && PATH=\"$HOME/{REMOTE_DIR}/bin:$PATH\" \
             timeout 300 ic-sim play {scenario}"
        );
        results.push(run_test(vm, keys, &scenario, &cmd, logs)?);
    }
    Ok(results)
}

/// Layer 5: every script in `tools/test-vm/system-tests/`, as the test user.
fn layer5(vm: &Vm, keys: &Keys, stage: &Path, logs: &Path) -> Result<Vec<TestResult>> {
    let mut results = Vec::new();
    for script in files(&stage.join("system-tests"), "sh")? {
        let cmd = format!("cd {REMOTE_DIR} && timeout 600 sh system-tests/{script}");
        results.push(run_test(vm, keys, &script, &cmd, logs)?);
    }
    Ok(results)
}

fn run_test(vm: &Vm, keys: &Keys, name: &str, cmd: &str, logs: &Path) -> Result<TestResult> {
    say(vm, &format!("{name}…"));
    let out = ssh_output(vm, keys, cmd)?;
    let log = logs.join(format!("{name}.log"));
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    let skipped = out.status.code() == Some(SKIPPED);
    let passed = out.status.success() || skipped;
    let mut saved = text.clone();
    if !passed {
        // The service's side of a failure: its journal since the scenario's last reset.
        let journal = format!("sh {REMOTE_DIR}/run/journal.sh 2>&1 || true");
        if let Ok(j) = ssh_output(vm, keys, &journal) {
            saved.push_str("\n--- the service's journal since the last reset-service.sh ---\n");
            saved.push_str(&String::from_utf8_lossy(&j.stdout));
        }
    }
    fs::write(&log, &saved).map_err(|e| format!("{}: {e}", log.display()))?;
    say(vm, &format!("{name}: {}", result_word(passed, skipped)));
    if !passed {
        let tail: Vec<&str> = text.lines().rev().take(15).collect();
        for line in tail.iter().rev() {
            eprintln!("    {line}");
        }
    }
    Ok(TestResult {
        name: name.into(),
        passed,
        skipped,
        log,
    })
}

fn result_word(passed: bool, skipped: bool) -> &'static str {
    match (passed, skipped) {
        (_, true) => "skipped",
        (true, false) => "passed",
        (false, false) => "FAILED",
    }
}

fn summary(layer: u8, results: &[(&&Vm, Result<Vec<TestResult>>)]) -> Result {
    let mut failed = 0;
    let mut text = format!("\nlayer {layer} summary:\n");
    for (vm, r) in results {
        match r {
            Ok(tests) if tests.is_empty() => {
                let _ = writeln!(text, "  {:<16} no tests", vm.name);
            }
            Ok(tests) => {
                for t in tests {
                    failed += usize::from(!t.passed);
                    let state = result_word(t.passed, t.skipped);
                    let log = t.log.strip_prefix(root()).unwrap_or(&t.log);
                    let _ = writeln!(
                        text,
                        "  {:<16} {:<24} {state:<7} {}",
                        vm.name,
                        t.name,
                        log.display()
                    );
                }
            }
            Err(e) => {
                failed += 1;
                let _ = writeln!(text, "  {:<16} not run: {e}", vm.name);
            }
        }
    }
    eprint!("{text}");
    if failed == 0 {
        Ok(())
    } else {
        Err(format!("layer {layer}: {failed} failed"))
    }
}

/// Builds what the VMs need and gathers it in `target/test-vm/stage/`: `bin/` (ic-sim, both
/// service builds, the GUI, the helper's test build), `devices/`, `scenarios/`, `fixtures/`, `run/`,
/// `system-tests/` and `systemd/`.
fn stage(layer: u8) -> Result<PathBuf> {
    let root = root();
    eprintln!("xtask: building for the test VMs");
    cargo(&[
        "build",
        "--release",
        "-p",
        "ic-sim",
        "--target",
        "x86_64-unknown-linux-musl",
    ])?;
    let service = "input-configurator-service";
    cargo(&["build", "--release", "-p", service])?;
    // The GUI, next to the services: the tray's *Open* starts it from there (SPEC §6.3, §7.10).
    cargo(&["build", "--release", "-p", "input-configurator"])?;
    // Its own target folder, so the two builds don't rebuild each other.
    cargo(&[
        "build",
        "--release",
        "-p",
        service,
        "--features",
        "simulated-devices,test-hooks",
        "--target-dir",
        "target/sim",
    ])?;
    // The helper's test build (simulated pads), static like a release build.
    cargo(&[
        "build",
        "--release",
        "-p",
        "input-configurator-helper",
        "--features",
        "simulated-devices",
        "--target",
        "x86_64-unknown-linux-musl",
        "--target-dir",
        "target/sim",
    ])?;

    let stage = root.join("target/test-vm/stage");
    let _ = fs::remove_dir_all(&stage);
    let bin = stage.join("bin");
    fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
    for (from, to) in [
        ("target/x86_64-unknown-linux-musl/release/ic-sim", "ic-sim"),
        ("target/release/input-configurator-service", service),
        ("target/release/input-configurator", "input-configurator"),
        (
            "target/sim/release/input-configurator-service",
            "input-configurator-service-sim",
        ),
        (
            "target/sim/x86_64-unknown-linux-musl/release/input-configurator-helper",
            "input-configurator-helper-sim",
        ),
    ] {
        copy(&root.join(from), &bin.join(to))?;
    }
    for (from, to) in [
        ("crates/sim/devices", "devices"),
        ("crates/sim/scenarios", "scenarios"),
        ("crates/sim/fixtures", "fixtures"),
        ("tools/test-vm/run", "run"),
        ("tools/test-vm/system-tests", "system-tests"),
        ("data/systemd", "systemd"),
    ] {
        copy_dir(&root.join(from), &stage.join(to))?;
    }
    // The quick install script (README), which `system-tests/30-release.sh` runs.
    copy(&root.join("install.sh"), &stage.join("install.sh"))?;
    // The test releases (`cargo xtask release-test`), which layer 5 serves (ADR 0020).
    let mock = crate::release::mock_dir();
    if mock.is_dir() {
        copy_dir(&mock, &stage.join("release-mock"))?;
    }
    eprintln!("xtask: layer {layer}, staged in {}", stage.display());
    Ok(stage)
}

// ---------------------------------------------------------------------------------------------
// Snapshots

/// Reverts to `harness` (building it first if it's missing or stale), boots and waits for SSH
/// and the test user's session. Returns the VM's address.
fn boot_harness(vm: &Vm, keys: &Keys) -> Result<String> {
    ensure_harness(vm, keys)?;
    shutdown(vm)?;
    say(vm, "reverting to harness, booting");
    virsh(&["snapshot-revert", vm.name, HARNESS])?;
    virsh(&["start", vm.name])?;
    let ip = wait_ssh(vm, keys)?;
    wait_session(vm, keys)?;
    Ok(ip)
}

/// What `harness` is built from: `tools/test-vm/snapshot/` and the public key.
fn fingerprint(keys: &Keys) -> Result<String> {
    let dir = root().join("tools/test-vm/snapshot");
    let mut inputs = Vec::new();
    for name in files(&dir, "")? {
        let data = fs::read(dir.join(&name)).map_err(|e| e.to_string())?;
        inputs.push((name, data));
    }
    inputs.push(("key".into(), keys.public()?.into_bytes()));
    Ok(fnv1a(&inputs))
}

/// FNV-1a over names and contents: enough to notice a change (no crate needed).
fn fnv1a(inputs: &[(String, Vec<u8>)]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (name, data) in inputs {
        for b in name
            .bytes()
            .chain([0])
            .chain(data.iter().copied())
            .chain([0])
        {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

fn ensure_harness(vm: &Vm, keys: &Keys) -> Result {
    let want = fingerprint(keys)?;
    let snapshots = virsh(&["snapshot-list", vm.name, "--name"])?;
    let has = |name: &str| snapshots.lines().any(|l| l.trim() == name);
    if !has(CLEAN) {
        return Err(format!(
            "{} has no `{CLEAN}` snapshot (test-vm skill)",
            vm.name
        ));
    }
    if has(HARNESS) {
        let xml = virsh(&["snapshot-dumpxml", vm.name, HARNESS])?;
        if description(&xml).is_some_and(|d| d.contains(&format!("inputs {want}"))) {
            return Ok(());
        }
        say(vm, "the harness snapshot is out of date: rebuilding it");
    } else {
        say(vm, "no harness snapshot yet: building it");
    }

    shutdown(vm)?;
    virsh(&["snapshot-revert", vm.name, CLEAN])?;
    virsh(&["start", vm.name])?;
    let ip = wait_ip(vm, keys)?;
    wait_port(vm, &ip)?;
    // sshd can refuse logins for a moment after its port opens: retry before deciding the key
    // is missing.
    if !wait_for(
        Duration::from_secs(30),
        || Ok(ssh(vm, keys, "true").is_ok()),
    )? {
        say(
            vm,
            "the key isn't installed: installing it with the password",
        );
        let mut tries = 0;
        while let Err(e) = install_key(vm, keys, &ip) {
            tries += 1;
            if tries == 3 {
                return Err(e);
            }
            say(vm, &format!("{e}; trying again"));
            std::thread::sleep(Duration::from_secs(5));
        }
    }
    ssh(vm, keys, "rm -rf ic-harness")?;
    scp_dir(
        vm,
        keys,
        &root().join("tools/test-vm/snapshot"),
        "ic-harness",
    )?;
    // pkexec has no rule yet: sudo with the test password, the same word as the user name.
    let out = ssh(
        vm,
        keys,
        &format!(
            "echo {pw} | sudo -S -p '' sh ic-harness/provision.sh {user} && rm -rf ic-harness",
            pw = vm.user,
            user = vm.user
        ),
    )?;
    say(vm, out.trim());
    shutdown(vm)?;
    if has(HARNESS) {
        virsh(&["snapshot-delete", vm.name, HARNESS])?;
    }
    let desc = format!(
        "clean plus the test harness (polkit rule, autologin, SSH key), built by cargo xtask; \
         inputs {want}"
    );
    virsh(&["snapshot-create-as", vm.name, HARNESS, &desc])?;
    say(vm, "harness snapshot built");
    Ok(())
}

/// The `<description>` of a snapshot's XML.
fn description(xml: &str) -> Option<&str> {
    let start = xml.find("<description>")? + "<description>".len();
    let len = xml[start..].find("</description>")?;
    Some(&xml[start..start + len])
}

// ---------------------------------------------------------------------------------------------
// VM state

fn state(vm: &Vm) -> Result<String> {
    Ok(virsh(&["domstate", vm.name])?.trim().to_owned())
}

/// Shuts the VM down through the guest agent (Nobara ignores ACPI), or forces it off after 2 min.
fn shutdown(vm: &Vm) -> Result {
    if state(vm)? == "shut off" {
        return Ok(());
    }
    say(vm, "shutting down");
    if virsh(&["shutdown", vm.name, "--mode", "agent"]).is_err() {
        let _ = virsh(&["shutdown", vm.name]);
    }
    if wait_for(Duration::from_secs(120), || Ok(state(vm)? == "shut off"))? {
        return Ok(());
    }
    say(vm, "no clean shutdown after 2 min: forcing it off");
    virsh(&["destroy", vm.name])?;
    Ok(())
}

/// Waits for an address from the DHCP lease, then for SSH (3 min in all). Writes the VM's ssh
/// config entry once its address is known.
fn wait_ssh(vm: &Vm, keys: &Keys) -> Result<String> {
    let ip = wait_ip(vm, keys)?;
    wait_port(vm, &ip)?;
    if !wait_for(Duration::from_secs(180), || {
        Ok(ssh(vm, keys, "true").is_ok())
    })? {
        return Err(format!("no SSH at {ip} after 3 min"));
    }
    Ok(ip)
}

fn wait_ip(vm: &Vm, keys: &Keys) -> Result<String> {
    let mut ip = None;
    wait_for(Duration::from_secs(180), || {
        ip = parse_ip(&virsh(&["domifaddr", vm.name])?);
        Ok(ip.is_some())
    })?;
    let ip = ip.ok_or("no address after 3 min")?;
    keys.write_entry(vm, &ip)?;
    Ok(ip)
}

/// Waits until sshd accepts connections on port 22 (3 min).
fn wait_port(vm: &Vm, ip: &str) -> Result {
    let addr: std::net::SocketAddr = format!("{ip}:22")
        .parse()
        .map_err(|e| format!("{ip}: {e}"))?;
    let open = wait_for(Duration::from_secs(180), || {
        Ok(std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok())
    })?;
    if open {
        Ok(())
    } else {
        Err(format!("{}: port 22 closed at {ip} after 3 min", vm.name))
    }
}

/// The first IPv4 address in `virsh domifaddr` output.
fn parse_ip(out: &str) -> Option<String> {
    let mut words = out.split_whitespace();
    words.find(|w| *w == "ipv4")?;
    let addr = words.next()?;
    Some(addr.split('/').next()?.to_owned())
}

/// Waits until the test user owns seat0's active session (the snapshot's autologin), so
/// uaccess ACLs go to that user.
fn wait_session(vm: &Vm, keys: &Keys) -> Result {
    let check = format!(
        "s=$(loginctl show-seat seat0 -p ActiveSession --value) && [ -n \"$s\" ] && \
         [ \"$(loginctl show-session \"$s\" -p Name --value)\" = {} ]",
        vm.user
    );
    if wait_for(Duration::from_secs(120), || {
        Ok(ssh(vm, keys, &check).is_ok())
    })? {
        Ok(())
    } else {
        Err(format!(
            "{} isn't logged in on seat0 after 2 min (autologin)",
            vm.user
        ))
    }
}

/// Polls `done` every 2 s until it's true or `limit` has passed.
fn wait_for(limit: Duration, mut done: impl FnMut() -> Result<bool>) -> Result<bool> {
    let start = Instant::now();
    loop {
        if done()? {
            return Ok(true);
        }
        if start.elapsed() > limit {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn virsh(args: &[&str]) -> Result<String> {
    let out = Command::new("virsh")
        .args(["-c", "qemu:///system"])
        .args(args)
        // Parsed output: untranslated whatever the user's locale (test-vm skill).
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("virsh: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!(
            "`virsh {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

// ---------------------------------------------------------------------------------------------
// SSH

/// The dedicated key and the files around it (never the author's own key or ssh config).
struct Keys {
    dir: PathBuf,
}

impl Keys {
    fn ensure() -> Result<Keys> {
        let base = match std::env::var_os("XDG_STATE_HOME") {
            Some(d) if !d.is_empty() => PathBuf::from(d),
            _ => PathBuf::from(std::env::var_os("HOME").ok_or("HOME isn't set")?)
                .join(".local/state"),
        };
        let keys = Keys {
            dir: base.join("input-configurator/test-vms"),
        };
        fs::create_dir_all(keys.dir.join("config.d")).map_err(|e| e.to_string())?;
        if !keys.key().exists() {
            eprintln!(
                "xtask: creating the test VMs' SSH key in {}",
                keys.dir.display()
            );
            let status = Command::new("ssh-keygen")
                .args([
                    "-q",
                    "-t",
                    "ed25519",
                    "-N",
                    "",
                    "-C",
                    "input-configurator test VMs",
                ])
                .arg("-f")
                .arg(keys.key())
                .status()
                .map_err(|e| format!("ssh-keygen: {e}"))?;
            if !status.success() {
                return Err("ssh-keygen failed".into());
            }
        }
        // An absolute path: ssh reads a relative Include from ~/.ssh, not from this folder.
        let text = format!(
            "# Reach the test VMs by name: ssh -F <this file> ic-<name> (written by cargo xtask)\n\
             Include {}/*\n",
            keys.dir.join("config.d").display()
        );
        fs::write(keys.config(), text).map_err(|e| e.to_string())?;
        Ok(keys)
    }

    fn key(&self) -> PathBuf {
        self.dir.join("id_ed25519")
    }

    fn config(&self) -> PathBuf {
        self.dir.join("config")
    }

    fn public(&self) -> Result<String> {
        let path = self.dir.join("id_ed25519.pub");
        fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The options every ssh and scp call uses. `-F /dev/null` keeps the user's own ssh config
    /// out; the host key is stored under the VM's name, so a new address doesn't matter.
    fn options(&self, vm: &Vm) -> Vec<String> {
        let mut o: Vec<String> = vec!["-F".into(), "/dev/null".into()];
        for opt in [
            format!("IdentityFile={}", self.key().display()),
            "IdentitiesOnly=yes".into(),
            format!(
                "UserKnownHostsFile={}",
                self.dir.join("known_hosts").display()
            ),
            format!("HostKeyAlias={}", vm.name),
            "StrictHostKeyChecking=accept-new".into(),
            "ConnectTimeout=5".into(),
            "ServerAliveInterval=10".into(),
            "ServerAliveCountMax=3".into(),
            "BatchMode=yes".into(),
            "LogLevel=ERROR".into(),
        ] {
            o.push("-o".into());
            o.push(opt);
        }
        o
    }

    /// `config.d/<vm>`, for people and agents reaching a VM by name.
    fn write_entry(&self, vm: &Vm, ip: &str) -> Result {
        let entry = format!(
            "Host {name}\n  HostName {ip}\n  User {user}\n  IdentityFile {key}\n  \
             IdentitiesOnly yes\n  UserKnownHostsFile {kh}\n  HostKeyAlias {name}\n  \
             StrictHostKeyChecking accept-new\n",
            name = vm.name,
            user = vm.user,
            key = self.key().display(),
            kh = self.dir.join("known_hosts").display(),
        );
        let path = self.dir.join("config.d").join(vm.name);
        fs::write(&path, entry).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn address(&self, vm: &Vm) -> Result<String> {
        let path = self.dir.join("config.d").join(vm.name);
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        text.lines()
            .find_map(|l| l.trim().strip_prefix("HostName "))
            .map(|ip| format!("{}@{}", vm.user, ip.trim()))
            .ok_or_else(|| format!("{}: no HostName", path.display()))
    }
}

fn ssh_output(vm: &Vm, keys: &Keys, cmd: &str) -> Result<Output> {
    Command::new("ssh")
        .args(keys.options(vm))
        .arg(keys.address(vm)?)
        .arg(cmd)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ssh: {e}"))
}

/// Runs `cmd` in the VM; its stdout, or an error with its output.
fn ssh(vm: &Vm, keys: &Keys, cmd: &str) -> Result<String> {
    let out = ssh_output(vm, keys, cmd)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!(
            "`{cmd}` failed in {} ({}): {}{}",
            vm.name,
            out.status,
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Copies a local folder to `remote` (relative to the test user's home).
fn scp_dir(vm: &Vm, keys: &Keys, local: &Path, remote: &str) -> Result {
    let status = Command::new("scp")
        .args(keys.options(vm))
        .args(["-q", "-r"])
        .arg(local)
        .arg(format!("{}:{remote}", keys.address(vm)?))
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("scp: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("copying {} to {} failed", local.display(), vm.name))
    }
}

/// Adds the public key to the test user's `authorized_keys`, logging in with the password
/// through an askpass script (no prompt, no terminal needed).
fn install_key(vm: &Vm, keys: &Keys, ip: &str) -> Result {
    let askpass = keys.dir.join("askpass");
    fs::write(&askpass, "#!/bin/sh\necho \"$IC_VM_PASSWORD\"\n").map_err(|e| e.to_string())?;
    let status = Command::new("chmod")
        .arg("700")
        .arg(&askpass)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("chmod failed".into());
    }
    let mut opts = keys.options(vm);
    for o in opts.iter_mut() {
        if o == "BatchMode=yes" {
            *o = "BatchMode=no".into();
        }
    }
    let mut child = Command::new("ssh")
        .args(opts)
        .args(["-o", "PubkeyAuthentication=no"])
        .arg(format!("{}@{ip}", vm.user))
        .arg("umask 077 && mkdir -p .ssh && cat >> .ssh/authorized_keys")
        .env("SSH_ASKPASS", &askpass)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("IC_VM_PASSWORD", vm.user)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ssh: {e}"))?;
    child
        .stdin
        .take()
        .ok_or("no stdin")?
        .write_all(keys.public()?.as_bytes())
        .map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "installing the key in {} failed ({}): {}",
            vm.name,
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

// ---------------------------------------------------------------------------------------------
// Files

/// File names in `dir` with extension `ext` (any if empty), sorted.
fn files(dir: &Path, ext: &str) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_file() && (ext.is_empty() || path.extension().is_some_and(|e| e == ext)) {
            names.push(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    names.sort();
    Ok(names)
}

fn copy(from: &Path, to: &Path) -> Result {
    fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| format!("copying {}: {e}", from.display()))
}

/// Copies a folder and its subfolders (the configuration fixtures are trees).
fn copy_dir(from: &Path, to: &Path) -> Result {
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for name in files(from, "")? {
        copy(&from.join(&name), &to.join(&name))?;
    }
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            let name = path.file_name().unwrap_or_default();
            copy_dir(&path, &to.join(name))?;
        }
    }
    Ok(())
}

fn say(vm: &Vm, msg: &str) {
    eprintln!("[{}] {msg}", vm.name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let o = parse_options(&[], true).unwrap();
        let names: Vec<&str> = o.vms.iter().map(|v| v.name).collect();
        assert_eq!(names, EVERY_RUN);
        let o = parse_options(&["--vm", "fedora-gnome", "--keep-running"], true).unwrap();
        assert_eq!(o.vms[0].name, "ic-fedora-gnome");
        assert!(o.keep_running);
        assert_eq!(parse_options(&["--all-vms"], true).unwrap().vms.len(), 4);
        assert!(parse_options(&["--vm", "ubuntu"], true).is_err());
        assert!(parse_options(&["bazzite-kde"], true).is_err());
        assert_eq!(parse_options(&["bazzite-kde"], false).unwrap().vms.len(), 1);
        assert!(parse_options(&[], false).is_err());
    }

    #[test]
    fn virsh_parsing() {
        let out = " Name       MAC address          Protocol     Address\n\
                   -------------------------------------------------------------\n \
                   vnet3      52:54:00:12:34:56    ipv4         192.168.122.175/24\n";
        assert_eq!(parse_ip(out).as_deref(), Some("192.168.122.175"));
        assert_eq!(
            parse_ip(" Name  MAC address  Protocol  Address\n---\n"),
            None
        );
        let xml = "<domainsnapshot>\n  <name>harness</name>\n  \
                   <description>clean plus; inputs 0123</description>\n";
        assert_eq!(description(xml), Some("clean plus; inputs 0123"));
    }

    #[test]
    fn fingerprint_changes_with_any_input() {
        let a = fnv1a(&[("a".into(), b"x".to_vec())]);
        assert_ne!(a, fnv1a(&[("a".into(), b"y".to_vec())]));
        assert_ne!(a, fnv1a(&[("b".into(), b"x".to_vec())]));
        assert_ne!(
            fnv1a(&[("ab".into(), vec![]), ("c".into(), vec![])]),
            fnv1a(&[("a".into(), vec![]), ("bc".into(), vec![])])
        );
    }
}
