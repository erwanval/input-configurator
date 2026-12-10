//! First run and the root step (`SPEC.md` §6.3 First run, Root steps, *Fix device access*).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::layout::{self, Paths};
use crate::manifest::{self, Manifest};
use crate::{Host, Result, Root, names, system};

/// How long a starting service has to answer with the right version (`SPEC.md` §6.3).
pub const ANSWER_WITHIN: Duration = if cfg!(test) {
    Duration::from_millis(300)
} else {
    Duration::from_secs(10)
};
/// How long it must then keep running.
pub const KEEPS_RUNNING: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_secs(2)
};

/// Whether the installed helper or udev rule differs from the release's (or is missing).
pub fn root_step_needed(m: &Manifest) -> bool {
    root_step_needed_at(Path::new(system::HELPER), Path::new(system::RULE), m)
}

pub(crate) fn root_step_needed_at(helper: &Path, rule: &Path, m: &Manifest) -> bool {
    let same = |installed: &Path, name: &str| {
        std::fs::read(installed)
            .is_ok_and(|data| Some(manifest::sha256_hex(&data).as_str()) == m.sum(name))
    };
    !(same(helper, names::HELPER) && same(rule, names::RULE))
}

/// The program that runs the root step: the installed helper, which checks the new files'
/// signatures; at first run (none installed) the release's own (`SPEC.md` §6.3 Install mode).
pub fn installer(dir: &Path) -> PathBuf {
    let installed = Path::new(system::HELPER);
    if installed.is_file() {
        installed.to_path_buf()
    } else {
        dir.join(names::HELPER)
    }
}

/// One `pkexec` prompt: the helper's install mode on the release folder `dir`.
pub fn root_step(host: &dyn Host, dir: &Path) -> Root {
    host.pkexec(&installer(dir), &[OsStr::new("install"), dir.as_os_str()])
}

/// Waits until the service answers with `version`, then checks it still answers a moment later
/// (`SPEC.md` §6.3: "answers the version check within 10 s and keeps running").
pub fn wait_for_service(host: &dyn Host, version: &str) -> Result {
    let start = Instant::now();
    loop {
        match host.service_version() {
            Ok(v) if v == version => break,
            Ok(v) if start.elapsed() >= ANSWER_WITHIN => {
                return Err(format!(
                    "the service answers with version {v}, not {version}"
                ));
            }
            Err(e) if start.elapsed() >= ANSWER_WITHIN => {
                return Err(format!(
                    "the service didn't answer within {} s: {e}",
                    ANSWER_WITHIN.as_secs()
                ));
            }
            _ => std::thread::sleep(Duration::from_millis(250)),
        }
    }
    std::thread::sleep(KEEPS_RUNNING);
    match host.service_version() {
        Ok(v) if v == version => Ok(()),
        Ok(v) => Err(format!("the service now answers with version {v}")),
        Err(e) => Err(format!("the service stopped after starting: {e}")),
    }
}

/// What a first run did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: String,
    /// The root step: `None` when the installed helper and rule were already these.
    pub root: Option<Root>,
    /// The service didn't start or answer: the app is installed, but the GUI shows this.
    pub service_problem: Option<String>,
}

/// First run from the release folder `src` (`SPEC.md` §6.3): the version folder and `current`,
/// the menu entry, icon and user unit, the root step (helper and udev rule, one prompt), then
/// `enable --now` and the version check. A declined or failed root step doesn't stop it: the
/// banner and the controller view offer it again.
pub fn first_run(
    host: &dyn Host,
    p: &Paths,
    src: &Path,
    m: &Manifest,
    log: &mut dyn FnMut(&str),
) -> Result<Installed> {
    log("Copying the app");
    let dir = layout::copy_version(p, src, m)?;
    layout::switch_current(p, &m.version)?;
    log("Adding the menu entry and the service");
    layout::write_integration(p, &dir)?;
    let root = if root_step_needed(m) {
        log("Installing the device access rule and the controller helper");
        Some(root_step(host, &dir))
    } else {
        None
    };
    log("Starting the service");
    host.systemctl(&["daemon-reload"])?;
    host.systemctl(&["enable", names::UNIT])?;
    let _ = host.systemctl(&["reset-failed", names::UNIT]);
    // `restart`: a service already running (an older install's) runs this version from now on.
    let service_problem = host
        .systemctl(&["restart", names::UNIT])
        .and_then(|()| wait_for_service(host, &m.version))
        .err();
    // Versions left by an earlier install, other than this one.
    layout::prune_versions(p, &[m.version.as_str()]);
    Ok(Installed {
        version: m.version.clone(),
        root,
        service_problem,
    })
}

/// *Fix device access* (`SPEC.md` §6.3): the root step from the installed version's folder,
/// which installs the rule (and the helper if it's missing or different), reloads udev and loads
/// `uinput`. Runs even when the files match: the reload is what fixes access then.
pub fn fix_access(host: &dyn Host, p: &Paths) -> Result<Root> {
    let v = layout::installed_version(p).ok_or("the app isn't installed")?;
    Ok(root_step(host, &p.version(&v)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::manifest::tests::fake_release;
    use std::cell::RefCell;

    /// A host that records what it was asked and plays a service.
    #[derive(Default)]
    pub struct Fake {
        pub calls: RefCell<Vec<String>>,
        pub root: RefCell<Option<Root>>,
        /// The version the service answers with; `None`: not running.
        pub service: RefCell<Option<String>>,
        /// What `current` holds when `start`/`restart` runs: the version the service then says.
        pub paths: Option<Paths>,
        /// Versions whose service dies at start.
        pub broken: Vec<String>,
    }

    impl Fake {
        pub fn new(p: &Paths) -> Fake {
            Fake {
                paths: Some(p.clone()),
                ..Fake::default()
            }
        }
        pub fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }
    }

    impl Host for Fake {
        fn systemctl(&self, args: &[&str]) -> Result {
            self.calls
                .borrow_mut()
                .push(format!("systemctl {}", args.join(" ")));
            match args.first() {
                Some(&"start" | &"restart") => {
                    let v = self.paths.as_ref().and_then(layout::installed_version);
                    *self.service.borrow_mut() = v.filter(|v| !self.broken.contains(v));
                }
                Some(&"stop") => *self.service.borrow_mut() = None,
                _ => {}
            }
            Ok(())
        }
        fn pkexec(&self, program: &Path, args: &[&OsStr]) -> Root {
            let args: Vec<String> = args.iter().map(|a| a.to_string_lossy().into()).collect();
            let name = program.file_name().unwrap().to_string_lossy();
            self.calls
                .borrow_mut()
                .push(format!("pkexec {name} {}", args.join(" ")));
            self.root.borrow().clone().unwrap_or(Root::Done)
        }
        fn service_version(&self) -> Result<String> {
            self.service.borrow().clone().ok_or("not running".into())
        }
        fn backup_before_update(&self, to: &str) -> Result<String> {
            let from = self.service_version()?;
            self.calls.borrow_mut().push(format!("backup {from} {to}"));
            Ok(format!("before-update-{from}-{to}-x.icx"))
        }
        fn restore(&self, file: &str) -> Result {
            self.calls.borrow_mut().push(format!("restore {file}"));
            Ok(())
        }
    }

    #[test]
    fn first_run_installs_starts_and_asks_for_root_once() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Paths::under(tmp.path());
        let dl = tmp.path().join("dl");
        let m = fake_release(&dl, "0.5.0");
        let host = Fake::new(&p);
        let done = first_run(&host, &p, &dl, &m, &mut |_| {}).unwrap();
        assert_eq!(done.version, "0.5.0");
        assert_eq!(done.root, Some(Root::Done));
        assert_eq!(done.service_problem, None);
        assert_eq!(layout::installed_version(&p).as_deref(), Some("0.5.0"));
        assert!(p.unit_file().is_file() && p.desktop_file().is_file());
        let calls = host.calls();
        assert_eq!(
            calls.iter().filter(|c| c.starts_with("pkexec")).count(),
            1,
            "{calls:?}"
        );
        assert!(calls.contains(&"systemctl enable input-configurator.service".to_string()));
    }

    #[test]
    fn a_declined_root_step_still_installs() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Paths::under(tmp.path());
        let m = fake_release(&tmp.path().join("dl"), "0.5.0");
        let host = Fake::new(&p);
        *host.root.borrow_mut() = Some(Root::Declined);
        let done = first_run(&host, &p, &tmp.path().join("dl"), &m, &mut |_| {}).unwrap();
        assert_eq!(done.root, Some(Root::Declined));
        assert_eq!(layout::installed_version(&p).as_deref(), Some("0.5.0"));
    }

    #[test]
    fn the_root_step_is_skipped_when_the_installed_files_match() {
        let tmp = tempfile::tempdir().unwrap();
        let m = fake_release(&tmp.path().join("dl"), "0.5.0");
        let dl = tmp.path().join("dl");
        assert!(!root_step_needed_at(
            &dl.join(names::HELPER),
            &dl.join(names::RULE),
            &m
        ));
        assert!(root_step_needed_at(
            &dl.join(names::HELPER),
            &tmp.path().join("none"),
            &m
        ));
        assert!(root_step_needed_at(
            &dl.join(names::ICON),
            &dl.join(names::RULE),
            &m
        ));
    }
}
