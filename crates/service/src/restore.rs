//! `--restore-devices`, the unit's `ExecStopPost=`: puts devices back as they are after any
//! exit, even when no restart follows (`SPEC.md` §5.2 Device state after an abnormal exit). It
//! never grabs and gives up after 2 s (ADR 0016): the G910's G-keys back in hardware mode, and
//! each Naga's own DPI, kept in `$XDG_RUNTIME_DIR` while the service ran.

use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use ic_definitions::shipped_for;

use crate::device_thread::transact;
use crate::devices::razer::{self, Reply};
use crate::devices::{self, NodeKind, hidpp};
use crate::own_dpi::OwnDpi;
use crate::{razer_thread, slots};

const LIMIT: Duration = Duration::from_secs(2);
const G_KEYS_MODULE: &str = "logitech-g-keys";
const NAGA_MODULE: &str = "razer-naga-trinity";

pub fn run() -> ExitCode {
    let start = Instant::now();
    let nodes = match devices::scan() {
        Ok(n) => n,
        Err(e) => {
            eprintln!("--restore-devices: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = false;
    let own = crate::paths::runtime_dir()
        .map(|r| OwnDpi::any(&r.join("dpi.toml")))
        .unwrap_or_default();
    for d in devices::group(nodes, cfg!(feature = "simulated-devices")) {
        let module = d
            .shipped
            .then(|| shipped_for(d.bus, d.vid, d.pid))
            .flatten()
            .and_then(|def| def.module.as_deref());
        if module == Some(NAGA_MODULE) {
            let dpi = slots::device_key(&d).and_then(|k| own.get(&k).copied());
            let node = d
                .nodes
                .iter()
                .find(|n| n.raw.kind == NodeKind::Hidraw && n.role.as_deref() == Some("dpi"));
            if let (Some(dpi), Some(node)) = (dpi, node) {
                let left = LIMIT.saturating_sub(start.elapsed());
                if restore_dpi(&node.raw.devnode, dpi, left) {
                    eprintln!("{}: its own DPI {dpi} back", d.name);
                } else {
                    eprintln!("{}: the mouse didn't answer", d.name);
                    failed = true;
                }
            }
            continue;
        }
        if module != Some(G_KEYS_MODULE) {
            continue;
        }
        for n in &d.nodes {
            if n.raw.kind != NodeKind::Hidraw || n.role.as_deref() != Some("hidpp") {
                continue;
            }
            if start.elapsed() >= LIMIT {
                eprintln!("--restore-devices: out of time");
                return ExitCode::FAILURE;
            }
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
                .open(&n.raw.devnode);
            let mut file = match file {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("--restore-devices: {}: {e}", n.raw.devnode);
                    failed = true;
                    continue;
                }
            };
            let gkey = transact(&mut file, &hidpp::get_feature(hidpp::GKEY), &mut |_| {})
                .and_then(|p| p.first().copied())
                .unwrap_or(0);
            let done = gkey != 0
                && transact(&mut file, &hidpp::set_software(gkey, false), &mut |_| {}).is_some();
            if done {
                eprintln!("{}: G-keys back in hardware mode", d.name);
            } else {
                eprintln!("{}: the keyboard didn't answer", d.name);
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Writes a DPI on a thread of its own: a mouse that stopped answering blocks a request for 5 s,
/// longer than this command may take. Whether it was done in time.
fn restore_dpi(devnode: &str, dpi: u32, limit: Duration) -> bool {
    let Ok(value) = u16::try_from(dpi) else {
        return false;
    };
    let Ok(file) = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC)
        .open(devnode)
    else {
        return false;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let ok = matches!(
            razer_thread::transact(&file, &razer::set_dpi(value)),
            Ok(Reply::Ok(_))
        );
        let _ = tx.send(ok);
    });
    rx.recv_timeout(limit).unwrap_or(false)
}
