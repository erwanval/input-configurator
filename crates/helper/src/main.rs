//! `input-configurator-helper`: the root helper (ADR 0001). It hides remapped controllers from
//! every other program and hands the user service their open joystick node (`SPEC.md` §5.2
//! Ghost controller, §6.3 Controller helper); its protocol is ADR 0021.
//!
//! Its whole dependency tree is `helper-proto` and `rustix`, so it can be reviewed in full
//! (ADR 0013; checked by `cargo xtask check-deps`).
//!
//! - no argument: serve the socket systemd passes (`input-configurator-helper.socket`);
//! - `cleanup`: restore what an earlier run left hidden (its unit's `ExecStopPost=`, so a crash
//!   or a stop never leaves a pad hidden; the helper also does it when it starts);
//! - `install <folder>` and `uninstall`: the root steps, through `pkexec` (`install`);
//! - `--version`.

mod install;
mod rules;
mod server;
mod sessions;
mod sysfs;
mod udev;

use std::os::fd::FromRawFd;
use std::os::unix::net::UnixListener;
use std::process::ExitCode;

/// A hash of the helper's own source (`build.rs`).
const BUILD: &str = env!("IC_HELPER_BUILD");

/// The first file descriptor systemd passes (`sd_listen_fds`).
const LISTEN_FD: i32 = 3;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => serve(),
        ["cleanup"] => cleanup(),
        ["install", folder] => install::install(std::path::Path::new(folder)),
        ["uninstall"] => install::uninstall(),
        ["--version"] => {
            let features = if sysfs::SIMULATED {
                " (test build: simulated-devices)"
            } else {
                ""
            };
            // No app version: the helper's binary changes only when its code does (`SPEC.md`
            // §6.3 Helper version).
            println!(
                "input-configurator-helper protocol {} build {BUILD}{features}",
                ic_helper_proto::PROTOCOL,
            );
            Ok(())
        }
        _ => {
            eprintln!(
                "usage: input-configurator-helper [cleanup | install <folder> | uninstall | --version]"
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<(), String> {
    let listener = listener()?;
    cleanup()?;
    server::serve(listener, BUILD)
}

/// The listening socket systemd passed: `LISTEN_PID` is this process and `LISTEN_FDS` is 1.
fn listener() -> Result<UnixListener, String> {
    let var = |k: &str| std::env::var(k).unwrap_or_default();
    if var("LISTEN_PID") != std::process::id().to_string() || var("LISTEN_FDS") != "1" {
        return Err("no socket from systemd (input-configurator-helper.socket)".into());
    }
    // SAFETY: LISTEN_PID and LISTEN_FDS say systemd passed exactly one open file at fd 3, and
    // nothing else in this process owns it.
    let listener = unsafe { UnixListener::from_raw_fd(LISTEN_FD) };
    let socket =
        rustix::net::sockopt::socket_type(&listener).map_err(|e| format!("fd {LISTEN_FD}: {e}"))?;
    if socket != rustix::net::SocketType::STREAM {
        return Err(format!("fd {LISTEN_FD}: not a stream socket"));
    }
    Ok(listener)
}

/// Removes the rule files an earlier run left and shows the pads they hid again.
pub(crate) fn cleanup() -> Result<(), String> {
    let types = rules::leftover_types();
    rules::remove_all()?;
    if types.is_empty() {
        return Ok(());
    }
    for t in &types {
        eprintln!("restoring {t}, left hidden by an earlier run");
    }
    let nodes: Vec<sysfs::Node> = types.iter().flat_map(|t| sysfs::nodes_of(*t)).collect();
    udev::apply(&nodes)
}
