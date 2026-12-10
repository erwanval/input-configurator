//! What the flows ask of the system and of the running service. The GUI implements [`Host`]
//! with [`systemctl_user`], [`pkexec`] and its own connection to the service; tests use a fake.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

use crate::Result;

/// How a root step (`pkexec`) ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Root {
    Done,
    /// The user dismissed the password prompt.
    Declined,
    /// Not authorised, or the root step itself failed: the message says which.
    Failed(String),
}

pub trait Host {
    /// `systemctl --user <args>`.
    fn systemctl(&self, args: &[&str]) -> Result;
    /// `pkexec <program> <args>`: one password prompt.
    fn pkexec(&self, program: &Path, args: &[&OsStr]) -> Root;
    /// The version the running service says in its hello; an error when it doesn't answer.
    fn service_version(&self) -> Result<String>;
    /// Asks the running (old) service for the before-update backup (`SPEC.md` §5.1 Backups);
    /// returns its file name.
    fn backup_before_update(&self, to: &str) -> Result<String>;
    /// Asks the running service to restore a full backup from its backups folder.
    fn restore(&self, file: &str) -> Result;
}

/// `systemctl --user <args>`, its error output in the message when it fails.
pub fn systemctl_user(args: &[&str]) -> Result {
    let out = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .output()
        .map_err(|e| format!("systemctl: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "systemctl --user {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// `pkexec <program> <args>`. pkexec answers 126 when the prompt was dismissed and 127 when
/// the user isn't allowed; otherwise it passes on the program's own exit status.
pub fn pkexec(program: &Path, args: &[&OsStr]) -> Root {
    let out = match Command::new("pkexec")
        .arg("--disable-internal-agent")
        .arg(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
    {
        Ok(o) => o,
        Err(e) => return Root::Failed(format!("pkexec: {e}")),
    };
    let said = || {
        let err = String::from_utf8_lossy(&out.stderr);
        let lines: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
        lines[lines.len().saturating_sub(3)..].join("\n")
    };
    match out.status.code() {
        Some(0) => Root::Done,
        Some(126) => Root::Declined,
        Some(127) => Root::Failed(format!(
            "the system didn't allow it (pkexec: not authorised). {}",
            said()
        )),
        _ => Root::Failed(said()),
    }
}
