//! *Uninstall* (`SPEC.md` §6.3 Uninstall), in its order: the service's clean exit and the user
//! unit, the root step (behind its checkbox), the app's own files, the configuration only if
//! asked.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::layout::{self, Paths};
use crate::{Host, Result, Root, names, system};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// "Also remove the system parts (controller helper, device access rule)".
    pub system: bool,
    /// "Also delete my configuration (presets, profiles, macros, settings and backups)".
    pub config: bool,
}

/// What the uninstall did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    /// The root step, when it was asked for.
    pub root: Option<Root>,
    /// System files still there (the root step was declined, failed or not asked for).
    pub left: Vec<PathBuf>,
    /// The commands that remove them, for the user to run.
    pub commands: Vec<String>,
}

/// Files the root step installs, as `uninstall` removes them.
const SYSTEM_FILES: &[&str] = &[
    system::HELPER,
    "/usr/local/libexec/input-configurator/input-configurator-helper.minisig",
    "/usr/local/libexec/input-configurator/70-input-configurator.rules.minisig",
    system::RULE,
    "/etc/systemd/system/input-configurator-helper.socket",
    "/etc/systemd/system/input-configurator-helper.service",
    "/etc/modules-load.d/input-configurator.conf",
];

/// Whether another account on this computer runs the service now: the default of the system
/// parts' checkbox (`SPEC.md` §6.3 Uninstall: unchecked if another account here uses the app).
pub fn other_account_runs_it() -> bool {
    let me = std::fs::metadata("/proc/self").map(|m| std::os::unix::fs::MetadataExt::uid(&m));
    let Ok(me) = me else { return false };
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return false;
    };
    rd.flatten().any(|e| {
        let comm = std::fs::read_to_string(e.path().join("comm")).unwrap_or_default();
        // `comm` holds the first 15 bytes of the name.
        comm.trim_end() == &names::SERVICE[..15]
            && std::fs::metadata(e.path())
                .is_ok_and(|m| std::os::unix::fs::MetadataExt::uid(&m) != me)
    })
}

/// Runs the uninstall. Errors from the user-level parts are reported but don't stop the rest.
pub fn uninstall(
    host: &dyn Host,
    p: &Paths,
    opts: Options,
    log: &mut dyn FnMut(&str),
) -> Result<Done> {
    let mut errors = Vec::new();
    log("Stopping the service and restoring your devices");
    // A clean exit: full release, G910 hardware mode, DPI restored, pads shown again.
    for args in [&["stop", names::UNIT][..], &["disable", names::UNIT]] {
        if let Err(e) = host.systemctl(args) {
            errors.push(e);
        }
    }
    remove_file(&p.unit_file(), &mut errors);
    let _ = host.systemctl(&["daemon-reload"]);
    let _ = host.systemctl(&["reset-failed", names::UNIT]);

    let root = if opts.system {
        log("Removing the controller helper and the device access rule");
        Some(root_uninstall(host, p))
    } else {
        None
    };

    log("Removing the app");
    remove_file(&p.desktop_file(), &mut errors);
    remove_file(&p.icon_file(), &mut errors);
    for dir in [
        Some(&p.data),
        Some(&p.state),
        Some(&p.cache),
        p.runtime.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        remove_dir(dir, &mut errors);
    }
    if opts.config {
        log("Deleting your configuration");
        remove_dir(&p.config, &mut errors);
    }
    let left: Vec<PathBuf> = SYSTEM_FILES
        .iter()
        .map(PathBuf::from)
        .filter(|f| f.exists())
        .collect();
    let commands = if left.is_empty() {
        Vec::new()
    } else {
        removal_commands(&left)
    };
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok(Done {
        root,
        left,
        commands,
    })
}

/// The helper's `uninstall`, through `pkexec`: the installed helper, or the installed version's
/// own copy when the system one is gone.
fn root_uninstall(host: &dyn Host, p: &Paths) -> Root {
    let installed = Path::new(system::HELPER);
    let program = if installed.is_file() {
        installed.to_path_buf()
    } else if let Some(v) = layout::installed_version(p) {
        p.version(&v).join(names::HELPER)
    } else {
        return Root::Failed("no copy of the controller helper is left to remove the rule".into());
    };
    host.pkexec(&program, &[OsStr::new("uninstall")])
}

/// The commands that remove what's left, for the user to run (`SPEC.md` §6.3: if the root
/// prompt is declined, the GUI shows what remains and the commands to remove it).
fn removal_commands(left: &[PathBuf]) -> Vec<String> {
    let mut c = Vec::new();
    if left
        .iter()
        .any(|f| f.to_string_lossy().ends_with(".socket"))
    {
        c.push("sudo systemctl disable --now input-configurator-helper.socket input-configurator-helper.service".to_owned());
    }
    let files: Vec<String> = left.iter().map(|f| f.display().to_string()).collect();
    c.push(format!("sudo rm -f {}", files.join(" ")));
    c.push("sudo rmdir /usr/local/libexec/input-configurator".to_owned());
    c.push("sudo systemctl daemon-reload".to_owned());
    c.push("sudo udevadm control --reload-rules".to_owned());
    c.push(
        "sudo udevadm trigger --action=change --subsystem-match=input --subsystem-match=hidraw --subsystem-match=misc"
            .to_owned(),
    );
    c
}

fn remove_file(path: &Path, errors: &mut Vec<String>) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => errors.push(format!("{}: {e}", path.display())),
    }
}

fn remove_dir(path: &Path, errors: &mut Vec<String>) {
    match std::fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => errors.push(format!("{}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::tests::fake_release;
    use crate::setup::tests::Fake;

    #[test]
    fn uninstall_removes_the_app_and_keeps_the_configuration() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Paths::under(tmp.path());
        let m = fake_release(&tmp.path().join("dl"), "0.5.0");
        let host = Fake::new(&p);
        crate::setup::first_run(&host, &p, &tmp.path().join("dl"), &m, &mut |_| {}).unwrap();
        std::fs::create_dir_all(&p.config).unwrap();
        std::fs::write(p.config.join("settings.toml"), "version = 1\n").unwrap();
        std::fs::create_dir_all(&p.state).unwrap();

        let done = uninstall(
            &host,
            &p,
            Options {
                system: true,
                config: false,
            },
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(done.root, Some(Root::Done));
        assert!(!p.data.exists() && !p.state.exists());
        assert!(!p.unit_file().exists() && !p.desktop_file().exists() && !p.icon_file().exists());
        assert!(p.config.join("settings.toml").is_file());
        let calls = host.calls();
        let stop = calls
            .iter()
            .position(|c| c == "systemctl stop input-configurator.service");
        let root = calls
            .iter()
            .position(|c| c == "pkexec input-configurator-helper uninstall");
        assert!(stop.is_some() && stop < root, "{calls:?}");

        uninstall(
            &host,
            &p,
            Options {
                system: false,
                config: true,
            },
            &mut |_| {},
        )
        .unwrap();
        assert!(!p.config.exists());
    }

    #[test]
    fn the_commands_name_what_is_left() {
        let c = removal_commands(&[PathBuf::from(system::RULE)]);
        assert_eq!(c[0], format!("sudo rm -f {}", system::RULE));
    }
}
