//! The unsaved macro draft's recovery file (SPEC §5.1 Macros): kept up to date about 1 s after
//! each change while a draft has unsaved changes, in `$XDG_STATE_HOME/input-configurator/`
//! (outside the watched configuration folder), and removed by *Save* or *Discard*. When the GUI
//! closed without asking (the tray's *Quit*, an update) or crashed, the next start offers to
//! restore it.
//!
//! The file is the macro's own TOML (ADR 0015) after a few `# key: value` comment lines: the
//! macro's id, the version of its file the draft started from (`none` for a macro never saved),
//! and when it was written.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use ic_model::macros::Macro;

const NAME: &str = "macro-draft.toml";
const HEAD: &str = "# Input Configurator: an unsaved macro draft (SPEC §5.1 Macros). The app offers to restore it at its next start.";

/// A draft as the file keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Recovery {
    pub id: String,
    /// The version of `macros/<id>.toml` the draft started from; `None`: a new macro.
    pub base: Option<u64>,
    /// Seconds since the epoch.
    pub written: u64,
    pub draft: Macro,
}

impl Recovery {
    pub fn encode(&self) -> String {
        format!(
            "{HEAD}\n# macro-id: {}\n# base: {}\n# written: {}\n{}",
            self.id,
            self.base
                .map_or_else(|| "none".to_owned(), |b| b.to_string()),
            self.written,
            self.draft.to_toml(None)
        )
    }

    pub fn decode(text: &str) -> Option<Recovery> {
        let field = |key: &str| {
            text.lines()
                .take(8)
                .find_map(|l| l.strip_prefix(&format!("# {key}: ")))
                .map(str::trim)
        };
        let id = field("macro-id")?.to_owned();
        // An id is what a file name can hold (ADR 0015): nothing that leaves the folder.
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return None;
        }
        let base = match field("base")? {
            "none" => None,
            v => Some(v.parse().ok()?),
        };
        let written = field("written")?.parse().ok()?;
        let draft = Macro::parse(text).ok()?.item;
        Some(Recovery {
            id,
            base,
            written,
            draft,
        })
    }

    /// "5 minutes ago", for the restore dialog.
    pub fn age(&self, now: u64) -> String {
        let s = now.saturating_sub(self.written);
        let (n, unit) = match s {
            0..60 => return "less than a minute ago".into(),
            60..3600 => (s / 60, "minute"),
            3600..86_400 => (s / 3600, "hour"),
            _ => (s / 86_400, "day"),
        };
        format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `$XDG_STATE_HOME/input-configurator/` (default `~/.local/state/…`): the GUI's own state,
/// outside the watched configuration folder.
pub fn state_dir() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_STATE_HOME").filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var_os("HOME")?).join(".local/state"),
    };
    Some(base.join("input-configurator"))
}

/// `$XDG_STATE_HOME/input-configurator/macro-draft.toml`.
pub fn path() -> Option<PathBuf> {
    Some(state_dir()?.join(NAME))
}

pub fn read() -> Option<Recovery> {
    Recovery::decode(&std::fs::read_to_string(path()?).ok()?)
}

/// Writes the file whole, through a temporary file, so a crash never leaves half a draft.
pub fn write(r: &Recovery) -> Result<(), String> {
    let p = path().ok_or("no state folder")?;
    let dir = p.parent().ok_or("no state folder")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = dir.join(format!(".{NAME}.tmp"));
    std::fs::write(&tmp, r.encode()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &p).map_err(|e| format!("{}: {e}", p.display()))
}

pub fn remove() {
    if let Some(p) = path() {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_reads_back_and_a_bad_file_is_ignored() {
        let mut m = Macro::new("Build order");
        m.allow_unsafe = true;
        let r = Recovery {
            id: "0b5e-12".into(),
            base: Some(77),
            written: 1000,
            draft: m,
        };
        assert_eq!(Recovery::decode(&r.encode()), Some(r.clone()));
        let new = Recovery {
            base: None,
            ..r.clone()
        };
        assert_eq!(Recovery::decode(&new.encode()).unwrap().base, None);
        assert_eq!(Recovery::decode("version = 1\nname = \"x\"\n"), None);
        let escape = r.encode().replace("0b5e-12", "../x");
        assert_eq!(Recovery::decode(&escape), None);
        assert_eq!(r.age(1030), "less than a minute ago");
        assert_eq!(r.age(1000 + 3 * 60), "3 minutes ago");
        assert_eq!(r.age(1000 + 3600), "1 hour ago");
    }
}
