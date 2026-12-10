//! What the GUI asks systemd for the service's user unit (SPEC §6.3, §7.10): "Start remapping
//! when I log in" is whether the unit is enabled (read, not stored, SPEC §6.5 Settings), and
//! closing the window stops the service when "Closing the window keeps remapping running in the
//! tray" is off. Behind a trait, so headless tests never touch the user's own systemd.

use std::process::Command;
use std::rc::Rc;

pub const UNIT: &str = "input-configurator.service";

pub trait System {
    /// Whether the unit is enabled; `None` when systemd can't tell (no such unit, no systemd).
    fn login_enabled(&self) -> Option<bool>;
    /// Enables or disables the unit, without starting or stopping it.
    fn set_login(&self, on: bool) -> Result<(), String>;
    /// Stops the service: a clean exit, as the tray's *Quit*.
    fn stop_service(&self);
}

/// `systemctl --user`.
#[derive(Debug)]
pub struct Systemctl;

impl System for Systemctl {
    fn login_enabled(&self) -> Option<bool> {
        let out = Command::new("systemctl")
            .args(["--user", "is-enabled", UNIT])
            .output()
            .ok()?;
        parse_is_enabled(&String::from_utf8_lossy(&out.stdout))
    }

    fn set_login(&self, on: bool) -> Result<(), String> {
        let verb = if on { "enable" } else { "disable" };
        let out = Command::new("systemctl")
            .args(["--user", verb, UNIT])
            .output()
            .map_err(|e| format!("systemctl: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "systemctl --user {verb} {UNIT} failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }

    fn stop_service(&self) {
        let _ = Command::new("systemctl")
            .args(["--user", "stop", "--no-block", UNIT])
            .status();
    }
}

/// `systemctl is-enabled`'s answer: `enabled` (also `-runtime`, `linked`, `alias`), `disabled`;
/// anything else (`static`, `not-found`, nothing) can't be switched from the app.
pub fn parse_is_enabled(out: &str) -> Option<bool> {
    match out.trim() {
        "enabled" | "enabled-runtime" | "linked" | "linked-runtime" | "alias" => Some(true),
        "disabled" => Some(false),
        _ => None,
    }
}

/// The App's handle, `systemctl` unless a test replaces it.
#[derive(Clone)]
pub struct Sys(pub Rc<dyn System>);

impl Default for Sys {
    fn default() -> Sys {
        Sys(Rc::new(Systemctl))
    }
}

impl std::fmt::Debug for Sys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sys")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_enabled_answers() {
        assert_eq!(parse_is_enabled("enabled\n"), Some(true));
        assert_eq!(parse_is_enabled("disabled\n"), Some(false));
        assert_eq!(parse_is_enabled("static\n"), None);
        assert_eq!(parse_is_enabled(""), None);
    }
}
