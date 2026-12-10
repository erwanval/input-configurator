//! The system file pickers (SPEC §5.1 Export: "system folder picker"; Import: "pick a file"),
//! through the XDG desktop portal's FileChooser, so KDE shows its own dialog. Behind
//! [`FilePicker`], so tests answer without a window (AGENTS.md: never on the author's desktop).
//!
//! The portal's call returns at once; its answer comes as a `Response` signal on a request
//! object, so a pick blocks: the GUI runs it on a thread and takes the answer on its timer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What to pick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The export's destination folder.
    Folder,
    /// An `.icx` file to import.
    IcxFile,
}

/// `Ok(None)`: the user cancelled.
pub type Picked = Result<Option<PathBuf>, String>;

pub trait FilePicker: Send + Sync {
    /// Blocks until the user picks or cancels. `start`: the folder it opens in.
    fn pick(&self, what: Pick, start: Option<&Path>) -> Picked;
}

/// The XDG desktop portal.
#[derive(Debug, Default)]
pub struct Portal;

impl FilePicker for Portal {
    fn pick(&self, what: Pick, start: Option<&Path>) -> Picked {
        pick_portal(what, start).map_err(|e| {
            format!("The system file picker isn't available ({e}). Is xdg-desktop-portal running?")
        })
    }
}

fn pick_portal(what: Pick, start: Option<&Path>) -> Result<Option<PathBuf>, String> {
    use zbus::zvariant::{OwnedValue, Value};
    let conn = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
    let sender = conn
        .unique_name()
        .ok_or("no bus name")?
        .trim_start_matches(':')
        .replace('.', "_");
    let token = format!("ic{}", std::process::id());
    let request_path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    // Listen before calling, so the answer can't come first.
    let request = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        request_path.as_str(),
        "org.freedesktop.portal.Request",
    )
    .map_err(|e| e.to_string())?;
    let mut answers = request
        .receive_signal("Response")
        .map_err(|e| e.to_string())?;
    let chooser = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.FileChooser",
    )
    .map_err(|e| e.to_string())?;
    let mut options: HashMap<&str, Value> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    options.insert("modal", Value::from(true));
    let title = match what {
        Pick::Folder => {
            options.insert("directory", Value::from(true));
            "Export to folder"
        }
        Pick::IcxFile => {
            let filter: Vec<(&str, Vec<(u32, &str)>)> =
                vec![("Input Configurator files", vec![(0, "*.icx")])];
            options.insert("filters", Value::from(filter));
            "Import"
        }
    };
    if let Some(dir) = start {
        // A NUL-terminated byte string (the portal's `ay`).
        let mut bytes = dir.as_os_str().as_encoded_bytes().to_vec();
        bytes.push(0);
        options.insert("current_folder", Value::from(bytes));
    }
    chooser
        .call_method("OpenFile", &("", title, options))
        .map_err(|e| e.to_string())?;
    let msg = answers.next().ok_or("the portal didn't answer")?;
    let (code, results): (u32, HashMap<String, OwnedValue>) =
        msg.body().deserialize().map_err(|e| e.to_string())?;
    if code != 0 {
        return Ok(None);
    }
    let uris: Vec<String> = results
        .get("uris")
        .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
        .unwrap_or_default();
    Ok(uris.first().and_then(|u| path_of_uri(u)))
}

/// A `file://` URI's path, percent-decoded.
pub fn path_of_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
}

/// The picker the GUI uses.
#[derive(Clone)]
pub struct Picker(pub Arc<dyn FilePicker>);

impl Default for Picker {
    fn default() -> Picker {
        Picker(Arc::new(Portal))
    }
}

impl std::fmt::Debug for Picker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Picker")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris() {
        assert_eq!(
            path_of_uri("file:///srv/My%20Files/a%C3%A9.icx"),
            Some(PathBuf::from("/srv/My Files/aé.icx"))
        );
        assert_eq!(
            path_of_uri("file://localhost/tmp/x"),
            Some(PathBuf::from("/tmp/x"))
        );
        assert_eq!(path_of_uri("https://x/y"), None);
        assert_eq!(path_of_uri("file:///bad%2"), None);
    }
}
