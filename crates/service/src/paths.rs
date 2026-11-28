//! Where the service keeps its files (ADR 0015, 0016), and writing them safely.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

const APP: &str = "input-configurator";

/// `$XDG_RUNTIME_DIR/input-configurator/`, created with mode 0700: the socket, the slot map and
/// the crash-loop guard's files.
pub fn runtime_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|d| !d.is_empty())
        .ok_or("XDG_RUNTIME_DIR isn't set (the service runs in a user session)")?;
    let dir = PathBuf::from(base).join(APP);
    private_dir(&dir)?;
    Ok(dir)
}

/// `$XDG_STATE_HOME/input-configurator/` (default `~/.local/state/…`): the state file.
pub fn state_dir() -> Result<PathBuf, String> {
    let base = match std::env::var_os("XDG_STATE_HOME").filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => {
            PathBuf::from(std::env::var_os("HOME").ok_or("HOME isn't set")?).join(".local/state")
        }
    };
    let dir = base.join(APP);
    private_dir(&dir)?;
    Ok(dir)
}

fn private_dir(dir: &Path) -> Result<(), String> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("{}: {e}", dir.display()))
}

/// Writes `text` to a temporary file, syncs it and renames it over `path`, so a crash leaves
/// either the old file or the new one.
pub fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    result.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

/// The file's contents; `None` if it doesn't exist.
pub fn read_optional(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// The logind session the runtime files belong to: the user's graphical session, as logind
/// records it in `/run/systemd/users/<uid>` (`DISPLAY=`). A user service has no session of its
/// own. Falls back to the first of the user's sessions, then to `unknown`.
pub fn session_id() -> String {
    let uid = rustix::process::getuid().as_raw();
    let text = fs::read_to_string(format!("/run/systemd/users/{uid}")).unwrap_or_default();
    session_from(&text).unwrap_or_else(|| "unknown".into())
}

fn session_from(text: &str) -> Option<String> {
    let value = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .map(str::trim)
            .filter(|v| !v.is_empty())
    };
    value("DISPLAY=")
        .or_else(|| value("SESSIONS=").and_then(|s| s.split_whitespace().next()))
        .map(str::to_owned)
}

/// `CLOCK_BOOTTIME` in seconds: counts through suspend, restarts at boot (ADR 0016).
pub fn boottime_secs() -> u64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
    t.tv_sec.max(0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_prefers_the_graphical_one() {
        let text = "# This is private data. Do not parse.\nNAME=fedora\nSTATE=active\n\
                    SESSIONS=4 2\nDISPLAY=2\n";
        assert_eq!(session_from(text).as_deref(), Some("2"));
        assert_eq!(
            session_from("SESSIONS=7 3\nDISPLAY=\n").as_deref(),
            Some("7")
        );
        assert_eq!(session_from(""), None);
    }
}
