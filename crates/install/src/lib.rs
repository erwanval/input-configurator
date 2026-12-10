//! First run, update, rollback and uninstall (`SPEC.md` §6.3; ADR 0002, 0020). Toolkit-neutral:
//! the GUI calls these from a worker thread and shows their progress.
//!
//! Everything that talks to the system or the service goes through [`Host`], so the flows can be
//! tested on a temporary home folder.

pub mod archive;
pub mod host;
pub mod layout;
pub mod manifest;
pub mod setup;
pub mod sign;
pub mod uninstall;
pub mod update;

pub use host::{Host, Root};
pub use layout::{Launch, Paths};

pub type Result<T = ()> = std::result::Result<T, String>;

/// The app's version (the GUI's and the service's, `ic-ipc`'s `APP_VERSION`): a test release
/// sets `IC_TEST_VERSION` at build time.
pub const VERSION: &str = match option_env!("IC_TEST_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// The files of a release folder (`SPEC.md` §6.3 Installation).
pub mod names {
    pub const GUI: &str = "input-configurator";
    pub const SERVICE: &str = "input-configurator-service";
    pub const HELPER: &str = "input-configurator-helper";
    pub const RULE: &str = "70-input-configurator.rules";
    pub const ICON: &str = "input-configurator.svg";
    pub const MANIFEST: &str = "manifest.toml";
    /// The signatures the helper's install mode checks.
    pub const HELPER_SIG: &str = "input-configurator-helper.minisig";
    pub const RULE_SIG: &str = "70-input-configurator.rules.minisig";
    /// Every file, in the order the manifest lists them.
    pub const ALL: &[&str] = &[GUI, SERVICE, HELPER, HELPER_SIG, RULE, RULE_SIG, ICON];
    /// The ones that must be executable.
    pub const PROGRAMS: &[&str] = &[GUI, SERVICE, HELPER];
    /// The user unit.
    pub const UNIT: &str = "input-configurator.service";
    /// The menu entry.
    pub const DESKTOP: &str = "input-configurator.desktop";
    /// The archive and the folder it holds: `input-configurator-<version>`.
    pub fn folder(version: &str) -> String {
        format!("input-configurator-{version}")
    }
    pub fn archive(version: &str) -> String {
        format!("input-configurator-{version}.tar.gz")
    }
}

/// Where the root steps install things (`SPEC.md` §6.3), as the helper's install mode writes
/// them; read here only to tell whether a root step is needed.
pub mod system {
    pub const HELPER: &str = "/usr/local/libexec/input-configurator/input-configurator-helper";
    pub const RULE: &str = "/etc/udev/rules.d/70-input-configurator.rules";
}

fn ctx<T, E: std::fmt::Display>(
    r: std::result::Result<T, E>,
    what: impl std::fmt::Display,
) -> Result<T> {
    r.map_err(|e| format!("{what}: {e}"))
}

/// `major.minor.patch`, with an optional `-pre` part, which comes before the release itself.
fn parse_version(v: &str) -> Option<([u64; 3], Option<&str>)> {
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (v, None),
    };
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let n = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some((n, pre))
}

/// Whether `v` is a version this app reads (`0.5.0`, `1.0.0-rc1`).
pub fn is_version(v: &str) -> bool {
    parse_version(v).is_some()
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

/// Whether `latest` is newer than `current`. An unreadable version is never newer.
pub fn is_newer(latest: &str, current: &str) -> bool {
    let (Some((a, ap)), Some((b, bp))) = (parse_version(latest), parse_version(current)) else {
        return false;
    };
    match a.cmp(&b) {
        std::cmp::Ordering::Equal => match (ap, bp) {
            (None, Some(_)) => true,
            (Some(x), Some(y)) => x > y,
            _ => false,
        },
        o => o.is_gt(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically_and_a_pre_release_comes_first() {
        assert!(is_newer("0.10.0", "0.9.3"));
        assert!(is_newer("1.0.0", "1.0.0-rc2"));
        assert!(is_newer("1.0.0-rc2", "1.0.0-rc1"));
        assert!(!is_newer("0.4.0", "0.4.0"));
        assert!(!is_newer("0.3.9", "0.4.0"));
        assert!(!is_newer("1.0.0-rc1", "1.0.0"));
        assert!(!is_newer("latest", "0.1.0"));
        assert!(!is_newer("1.2", "0.1.0"));
        assert!(is_version("1.0.0-rc1"));
        assert!(!is_version("1.0.0/../x"));
        assert!(!is_version("1.0"));
    }
}
