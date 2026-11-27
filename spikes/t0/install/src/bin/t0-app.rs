//! Spike T0 stand-in for the GUI's install and update screens, as a command line, so the packaging
//! flow can be tested before a toolkit is chosen. The GUI builds call the same library.
//!   t0-app            first run when started from a downloaded file, else status
//!   t0-app status | check | update | uninstall [--root]
//! `--no-root` skips the root step at first run.

use t0_install::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let mut log = |m: &str| println!("· {m}");
    let p = Paths::new();
    let cmd = args.iter().find(|a| !a.starts_with("--")).map(String::as_str);
    let r: Result<()> = match cmd {
        None if !running_installed(&p) => {
            match (Payload::from_self(), installed_version(&p)) {
                (Err(e), _) => Err(e),
                (Ok(pl), Some(v)) => {
                    let mine = pl.version().unwrap_or_default();
                    if parse_version(&mine) > parse_version(&v) {
                        println!("version {v} is installed; this file is {mine}: use the app's Update (spike: not offered from a download)");
                    } else {
                        println!("version {v} is installed; opening it");
                        let _ = relaunch(&[]);
                    }
                    Ok(())
                }
                (Ok(pl), None) => first_run(&pl, &InstallOptions { root_step: !flag("--no-root") }, &mut log).map(|v| println!("installed {v}")),
            }
        }
        None | Some("status") => {
            println!("app {APP_VERSION}, installed {:?}, running from install: {}", installed_version(&p), running_installed(&p));
            println!("service: {:?}", service_hello(&p));
            Ok(())
        }
        Some("check") => check_latest().map(|r| println!("latest {} (installed {:?})\n{}", r.version, installed_version(&p), r.notes)),
        Some("update") => check_latest().and_then(|r| update(&r, &mut log)).and_then(|o| match o {
            UpdateOutcome::Updated { from, to } => {
                println!("updated {from} → {to}; relaunching");
                relaunch(&["status"]).map(|_| ())
            }
            UpdateOutcome::RolledBack { error } => Err(format!("rolled back: {error}")),
        }),
        Some("uninstall") => uninstall_user(&mut log).and_then(|_| if flag("--root") { uninstall_root() } else { Ok(()) }),
        Some(c) => Err(format!("unknown command {c}")),
    };
    if let Err(e) = r {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
