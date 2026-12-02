//! Each mouse's own DPI, kept in `$XDG_RUNTIME_DIR/input-configurator/dpi.toml` so that a
//! restart in the same session (update, crash, forced exit) restores the mouse's real value
//! instead of taking the app's DPI for its own, and so that `--restore-devices` can write it
//! back (`SPEC.md` §5.2 Emergency stop and failures). Like the slot map: a version and the
//! graphical session it belongs to; a file of another session or version is ignored (the DPI
//! read now is then the mouse's own).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths;

const VERSION: u32 = 1;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct File {
    version: u32,
    session: String,
    /// Device key (`slots::device_key`) → its own DPI.
    #[serde(default)]
    mice: BTreeMap<String, u32>,
}

#[derive(Debug)]
pub struct OwnDpi {
    path: PathBuf,
    file: File,
}

impl OwnDpi {
    pub fn load(path: &Path, session: &str) -> OwnDpi {
        let file = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| toml_edit::de::from_str::<File>(&t).ok())
            .filter(|f| f.version == VERSION && f.session == session)
            .unwrap_or_else(|| File {
                version: VERSION,
                session: session.to_owned(),
                mice: BTreeMap::new(),
            });
        OwnDpi {
            path: path.to_owned(),
            file,
        }
    }

    pub fn get(&self, key: &str) -> Option<u32> {
        self.file.mice.get(key).copied()
    }

    pub fn set(&mut self, key: &str, dpi: u32) {
        if self.file.mice.insert(key.to_owned(), dpi) == Some(dpi) {
            return;
        }
        let text = toml_edit::ser::to_string_pretty(&self.file).unwrap_or_default();
        if let Err(e) = paths::write_atomic(&self.path, &text) {
            tracing::warn!("couldn't save the mice's own DPI: {e}");
        }
    }

    /// For `--restore-devices`, which has no session: whatever the file holds.
    pub fn any(path: &Path) -> BTreeMap<String, u32> {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| toml_edit::de::from_str::<File>(&t).ok())
            .filter(|f| f.version == VERSION)
            .map(|f| f.mice)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_per_session() {
        let dir = std::env::temp_dir().join(format!("ic-own-dpi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dpi.toml");
        let mut a = OwnDpi::load(&path, "s1");
        a.set("razer-naga-trinity port 1-3.1.1", 8000);
        assert_eq!(
            OwnDpi::load(&path, "s1").get("razer-naga-trinity port 1-3.1.1"),
            Some(8000)
        );
        // Another session's file is ignored, except by --restore-devices.
        assert_eq!(
            OwnDpi::load(&path, "s2").get("razer-naga-trinity port 1-3.1.1"),
            None
        );
        assert_eq!(OwnDpi::any(&path).len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
