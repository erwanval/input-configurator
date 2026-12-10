//! `input-configurator-service`: the user service (SPEC §6.1, ADR 0016).

mod awake;
mod backups;
mod cli;
mod config_files;
mod control;
mod desktop;
mod device_thread;
mod devices;
mod engine_thread;
mod evdev;
mod guard;
mod helper;
mod history;
mod kwin;
mod latency;
mod list;
mod log;
mod nodes;
mod notify;
mod own_dpi;
mod paths;
mod razer_thread;
mod reader;
mod registry;
mod restore;
mod safety;
mod slots;
mod test_grab;
#[cfg(feature = "test-hooks")]
mod test_hooks;
mod tray;
mod tray_icon;
mod types;

use std::process::ExitCode;

/// Test features built into this binary; release builds have none (ADR 0012, 0020).
const BUILD_FEATURES: &[(&str, bool)] = &[
    ("simulated-devices", cfg!(feature = "simulated-devices")),
    ("trace-input", cfg!(feature = "trace-input")),
    ("test-hooks", cfg!(feature = "test-hooks")),
];

const HELP: &str = "\
input-configurator-service [command]

  (no command)    run the service (normally started by its systemd user unit)
  status          say whether remapping is paused, and list the devices
  pause           pause remapping: a full release, saved across restarts
  resume          resume remapping
  profile <name>  select a profile (by name or id)
  preset <type-id>/<slot> <preset>
                  give a slot a preset (name or id, `none`, `none-except-global-buttons`) in
                  the active profile
  identify <type-id>/<slot>
                  rumble a controller twice, to tell identical pads apart
  record          start a quick recording, or stop the one running and save it as a macro
  cursor          print the cursor position in logical pixels (KDE Plasma: the KWin bridge)
  definitions     print the generic device definitions the service knows (type files and
                  connected devices without a shipped definition)
  backups         list the backups (~/.config/input-configurator/backups/), newest first
  reset <path>    reset a broken configuration file (its path in ~/.config/input-configurator/):
                  it's kept as <name>.broken and replaced by a fresh one with the same id
  --test-grab <VID:PID> <interface> [--seconds <1-60>]
                  debug: pass one node through to a virtual device, with the emergency stop;
                  stops on Pause, Ctrl+C or after 60 s (the hardware checklist)
  --restore-devices
                  after any exit (the unit's ExecStopPost): put devices back as they are
                  without the app; never grabs
  --list [--all]  list keyboards, mice and controllers with their nodes, roles and slots;
                  --all adds virtual devices and nodes that aren't listed (read-only)
  --version       print the version and the test features built in
  --help          print this help
";

fn version() -> String {
    let features: Vec<&str> = BUILD_FEATURES
        .iter()
        .filter(|(_, on)| *on)
        .map(|(name, _)| *name)
        .collect();
    let mut s = format!("input-configurator-service {}", env!("CARGO_PKG_VERSION"));
    if !features.is_empty() {
        s.push_str(&format!("\nbuild features: {}", features.join(", ")));
    }
    s
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => {
            log::init();
            control::run()
        }
        [cmd @ ("status" | "pause" | "resume")] => cli::run(cmd, &[]),
        [cmd @ ("reset" | "profile"), arg] => cli::run(cmd, &[arg]),
        ["preset", slot, preset] => cli::run("preset", &[slot, preset]),
        ["identify", slot] => cli::run("identify", &[slot]),
        ["cursor"] => cli::run("cursor", &[]),
        ["record"] => cli::run("record", &[]),
        ["definitions"] => cli::run("definitions", &[]),
        ["backups"] => cli::run("backups", &[]),
        ["--test-grab", rest @ ..] => test_grab::run(rest),
        ["--restore-devices"] => restore::run(),
        ["--version"] => {
            println!("{}", version());
            ExitCode::SUCCESS
        }
        ["--list"] | ["--list", "--all"] => match list::run(args.len() == 2) {
            Ok(text) => {
                print!("{text}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("input-configurator-service: {e}");
                ExitCode::FAILURE
            }
        },
        ["--help"] | ["-h"] => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        _ => {
            eprint!("{HELP}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_lists_only_enabled_features() {
        let v = super::version();
        assert!(v.starts_with("input-configurator-service "));
        assert_eq!(
            v.contains("build features"),
            cfg!(any(
                feature = "simulated-devices",
                feature = "trace-input",
                feature = "test-hooks"
            ))
        );
    }
}
