//! Export and import (SPEC §5.1 Export and import, Backups; mockup v4 `dExport`, `dImport`,
//! Settings → Backup & sharing).
//!
//! The rules are `ic_model::share`'s (ADR 0022): the GUI previews them in the dialogs. An export
//! is written here, from the configuration the GUI has, to the folder the user picks. An import
//! is sent to the service as one request, which saves the backup first and writes the files; a
//! restore is the service's alone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use ic_ipc::{BackupInfo, Change, Reply, Request};
use ic_model::LoadError;
use ic_model::config::Config;
use ic_model::icx::{self, Icx, Kind as IcxKind, TypeDef};
use ic_model::ids::{ItemPath, SlotRef};
use ic_model::share::{self, Choice, Conflict, Effective, Key, Local, Resolution, Row};
use slint::SharedString;

use crate::app::{App, Dialog, Pending};
use crate::client::Client;
use crate::portal::{Pick, Picked};
use crate::{BackupRow, DialogInfo, ExportState, ImportState, MainWindow, ShareRow};

#[derive(Debug, Default)]
pub struct Sharing {
    pub export: Option<Export>,
    pub import: Option<Import>,
    /// Settings → Backups, as the service last listed them.
    pub backups: Vec<BackupInfo>,
    pub backups_error: String,
    /// The list is to be asked for (the Settings tab opened).
    pub want_backups: bool,
    pub picker: crate::portal::Picker,
    picking: Option<(Pick, mpsc::Receiver<Picked>)>,
    /// The import sent, waiting for the service: what "Import finished" will say.
    pub sent: Option<Finished>,
}

/// The export dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    pub checked: BTreeSet<Key>,
    /// As shown: `~/Documents`.
    pub folder: String,
    pub file: String,
    pub error: String,
    /// The file exists: the next *Export* replaces it.
    pub replace: bool,
}

/// The import dialog.
#[derive(Clone, Debug)]
pub struct Import {
    pub path: PathBuf,
    pub icx: Icx,
    pub incoming: Config,
    pub choices: BTreeMap<Key, Choice>,
    /// Each row's last choice that wasn't Skip, for a box checked again.
    pub last: BTreeMap<Key, Choice>,
    pub only_conflicts: bool,
    pub backup: bool,
    /// The file's layout and this one (`fr`, `us(intl)`), when they differ and the file has
    /// key actions or key steps.
    pub layouts: Option<(String, String)>,
    pub same_chars: bool,
    pub layout_note: String,
    pub error: String,
}

/// What "Import finished" says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Finished {
    pub imported: usize,
    pub skipped: usize,
    pub backup: Option<String>,
    /// "Celeste (Logitech G910): M2 → Profile “Celeste B-sides”".
    pub reset: Vec<String>,
    /// Keys whose character this layout doesn't have.
    pub unmatched: Vec<String>,
}

/// `p:<id>`, `d:<type>:<id>`, `m:<id>`, `s:<type>/<n>`: a row's key in the window.
pub fn key_str(k: &Key) -> String {
    match k {
        Key::Profile(id) => format!("p:{id}"),
        Key::Preset { type_id, id } => format!("d:{type_id}:{id}"),
        Key::Macro(id) => format!("m:{id}"),
        Key::DeviceSettings(s) => format!("s:{s}"),
    }
}

pub fn key_parse(s: &str) -> Option<Key> {
    let (kind, rest) = s.split_at_checked(2)?;
    Some(match kind {
        "p:" => Key::Profile(rest.to_owned()),
        "d:" => {
            let (type_id, id) = rest.split_once(':')?;
            Key::Preset {
                type_id: type_id.to_owned(),
                id: id.to_owned(),
            }
        }
        "m:" => Key::Macro(rest.to_owned()),
        "s:" => Key::DeviceSettings(SlotRef::parse(rest)?),
        _ => return None,
    })
}

/// "Action games" → `action-games`.
pub fn slug(t: &str) -> String {
    let mut out = String::new();
    for c in t.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let s = out.trim_matches('-').to_owned();
    if s.is_empty() { "export".into() } else { s }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// The Documents folder (`XDG_DOCUMENTS_DIR`), else the home folder.
fn documents() -> PathBuf {
    let home = home().unwrap_or_else(|| PathBuf::from("/"));
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|d| !d.is_empty())
        .map_or_else(|| home.join(".config"), PathBuf::from);
    if let Ok(text) = std::fs::read_to_string(config.join("user-dirs.dirs"))
        && let Some(v) = text
            .lines()
            .find_map(|l| l.trim().strip_prefix("XDG_DOCUMENTS_DIR="))
    {
        let v = v.trim().trim_matches('"');
        let p = match v.strip_prefix("$HOME") {
            Some(rest) => home.join(rest.trim_start_matches('/')),
            None => PathBuf::from(v),
        };
        if p.is_dir() {
            return p;
        }
    }
    let docs = home.join("Documents");
    if docs.is_dir() { docs } else { home }
}

/// `$XDG_STATE_HOME/input-configurator/last-folder`: the folder of the last export or of the
/// last file picked to import, one path.
const LAST_FOLDER: &str = "last-folder";

/// Where the export dialog and the import picker start: the folder of the last export or
/// import, shared and kept across restarts, else Documents (SPEC §5.1 Export).
fn start_folder() -> PathBuf {
    crate::recovery::state_dir()
        .and_then(|d| std::fs::read_to_string(d.join(LAST_FOLDER)).ok())
        .map(|t| PathBuf::from(t.trim_end_matches('\n')))
        .filter(|p| p.is_absolute() && p.is_dir())
        .unwrap_or_else(documents)
}

/// Remembers the folder for the next export or import. Losing it is harmless.
fn remember_folder(folder: &Path) {
    let Some(dir) = crate::recovery::state_dir() else {
        return;
    };
    let Some(text) = folder.to_str().filter(|_| folder.is_absolute()) else {
        return;
    };
    let tmp = dir.join(format!(".{LAST_FOLDER}.tmp"));
    let _ = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(&tmp, format!("{text}\n")))
        .and_then(|()| std::fs::rename(&tmp, dir.join(LAST_FOLDER)));
}

/// The home folder's `Documents` → `~/Documents`.
pub fn shown(p: &Path) -> String {
    if let Some(h) = home()
        && let Ok(rest) = p.strip_prefix(&h)
    {
        return if rest.as_os_str().is_empty() {
            "~".into()
        } else {
            format!("~/{}", rest.display())
        };
    }
    p.display().to_string()
}

/// The other way round.
pub fn expanded(s: &str) -> PathBuf {
    let s = s.trim();
    match (s.strip_prefix('~'), home()) {
        (Some(rest), Some(h)) if rest.is_empty() || rest.starts_with('/') => {
            h.join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(s),
    }
}

/// Seconds since 1970, for the export's `created`.
fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl App {
    fn type_name(&self, type_id: &str, im: Option<&Import>) -> String {
        if let Some(d) = self.data.definition(type_id) {
            return d.name.clone();
        }
        im.and_then(|im| im.icx.types.get(type_id))
            .and_then(|t| ic_definitions::Definition::parse(type_id, &t.text).ok())
            .map_or_else(|| type_id.to_owned(), |d| d.name)
    }

    /// A type is known here: shipped, or with a definition, a preset, slot settings or an entry.
    fn type_known(&self, type_id: &str) -> bool {
        let c = &self.data.config;
        self.data.definition(type_id).is_some()
            || c.presets.contains_key(type_id)
            || c.device_settings.keys().any(|s| s.type_id == type_id)
            || c.profiles
                .values()
                .any(|p| p.entries.keys().any(|s| s.type_id == type_id))
    }

    /// "name “Couch pad”, 2 Global buttons, 3 DPI stages".
    fn settings_summary(c: &Config, s: &SlotRef) -> String {
        let Some(d) = c.device_settings.get(s) else {
            return String::new();
        };
        let mut parts = Vec::new();
        if let Some(n) = &d.name {
            parts.push(format!("name “{n}”"));
        }
        if !d.global_buttons.is_empty() {
            parts.push(plural(
                d.global_buttons.len(),
                "Global button",
                "Global buttons",
            ));
        }
        if let Some(st) = &d.dpi_stages {
            parts.push(plural(st.len(), "DPI stage", "DPI stages"));
        }
        parts.join(", ")
    }

    // ---- export -------------------------------------------------------------------------

    /// Opens the export dialog with `what` checked: `all`, `preset`, `profile`, `macro`,
    /// `slot` (what the tab shows), or the list's multi-selection (`picked-presets`…).
    pub fn open_export(&mut self, what: &str) {
        let c = &self.data.config;
        let mut checked = BTreeSet::new();
        let mut file = "selection.icx".to_owned();
        match what {
            "all" => {
                checked.extend(share::keys(c));
                let date = icx::stamp(unix_now(), 0).file;
                file = format!("input-configurator-backup-{}.icx", &date[..10]);
            }
            "preset" => {
                let Some((t, id)) = self.preset_sel.clone() else {
                    return;
                };
                let name = view_name(
                    c,
                    &Key::Preset {
                        type_id: t.clone(),
                        id: id.clone(),
                    },
                );
                file = format!("{}-{}.icx", slug(&name), slug(&self.type_name(&t, None)));
                checked.insert(Key::Preset { type_id: t, id });
            }
            "profile" => {
                let Some(id) = self.profile_sel.clone() else {
                    return;
                };
                file = format!("{}.icx", slug(&view_name(c, &Key::Profile(id.clone()))));
                checked.insert(Key::Profile(id));
            }
            "macro" => {
                let Some(id) = self.mac.current.clone() else {
                    return;
                };
                file = format!("{}.icx", slug(&view_name(c, &Key::Macro(id.clone()))));
                checked.insert(Key::Macro(id));
            }
            "slot" => {
                let Some(s) = self.current.as_deref().and_then(SlotRef::parse) else {
                    return;
                };
                file = format!("{}-settings.icx", slug(&self.slot_label(&s)));
                checked.insert(Key::DeviceSettings(s));
            }
            "picked-presets" => {
                checked.extend(self.picked_presets.iter().map(|(t, id)| Key::Preset {
                    type_id: t.clone(),
                    id: id.clone(),
                }))
            }
            "picked-profiles" => {
                checked.extend(self.picked_profiles.iter().cloned().map(Key::Profile));
            }
            "picked-macros" => checked.extend(self.mac.picked.iter().cloned().map(Key::Macro)),
            _ => {
                if let Some(rest) = what.strip_prefix("preset:")
                    && let Some((t, id)) = rest.split_once('/')
                {
                    let name = view_name(
                        c,
                        &Key::Preset {
                            type_id: t.into(),
                            id: id.into(),
                        },
                    );
                    file = format!("{}-{}.icx", slug(&name), slug(&self.type_name(t, None)));
                    checked.insert(Key::Preset {
                        type_id: t.to_owned(),
                        id: id.to_owned(),
                    });
                }
            }
        }
        // Only items that exist and can be read.
        let all: BTreeSet<Key> = share::keys(c).into_iter().collect();
        checked.retain(|k| all.contains(k));
        self.menu = None;
        self.sharing.export = Some(Export {
            checked,
            folder: shown(&start_folder()),
            file,
            error: String::new(),
            replace: false,
        });
    }

    fn export_sections(&self) -> Vec<(&'static str, &'static str, Vec<Key>)> {
        let c = &self.data.config;
        let profiles: Vec<Key> = c
            .profile_order()
            .into_iter()
            .map(|id| Key::Profile(id.to_owned()))
            .collect();
        let mut types: Vec<&String> = c.presets.keys().collect();
        types.sort_by_key(|t| self.type_name(t, None).to_lowercase());
        let mut presets = Vec::new();
        for t in types {
            let mut list: Vec<Key> = c.presets[t]
                .keys()
                .map(|id| Key::Preset {
                    type_id: t.clone(),
                    id: id.clone(),
                })
                .collect();
            list.sort_by_key(|k| view_name(c, k).to_lowercase());
            presets.extend(list);
        }
        let mut macros: Vec<Key> = c.macros.keys().map(|id| Key::Macro(id.clone())).collect();
        macros.sort_by_key(|k| view_name(c, k).to_lowercase());
        let settings: Vec<Key> = c
            .device_settings
            .iter()
            .filter(|(_, d)| !d.is_default())
            .map(|(s, _)| Key::DeviceSettings(s.clone()))
            .collect();
        vec![
            ("Profiles", "p:", profiles),
            ("Presets", "d:", presets),
            ("Macros", "m:", macros),
            ("Device settings", "s:", settings),
        ]
    }

    /// The export's checked items and what they need.
    fn export_items(&self, ex: &Export) -> (BTreeSet<Key>, BTreeMap<Key, Key>) {
        let needed = share::needed(&self.data.config, &ex.checked);
        let mut all = ex.checked.clone();
        all.extend(needed.keys().cloned());
        (all, needed)
    }

    fn slot_label(&self, s: &SlotRef) -> String {
        self.slot_name(s)
    }

    pub fn export_state(&self) -> ExportState {
        let Some(ex) = &self.sharing.export else {
            return ExportState::default();
        };
        let c = &self.data.config;
        let (all, needed) = self.export_items(ex);
        let mut rows = Vec::new();
        for (title, prefix, keys) in self.export_sections() {
            if keys.is_empty() {
                continue;
            }
            rows.push(ShareRow {
                key: prefix.into(),
                section: title.to_uppercase().into(),
                ..ShareRow::default()
            });
            let mut last_type = String::new();
            for k in keys {
                if let Key::Preset { type_id, .. } = &k
                    && *type_id != last_type
                {
                    last_type = type_id.clone();
                    rows.push(ShareRow {
                        sub: self.type_name(type_id, None).into(),
                        ..ShareRow::default()
                    });
                }
                let (name, note) = match &k {
                    Key::DeviceSettings(s) => (self.slot_label(s), Self::settings_summary(c, s)),
                    _ => (view_name(c, &k), String::new()),
                };
                let need = needed.get(&k);
                rows.push(ShareRow {
                    key: key_str(&k).into(),
                    name: name.into(),
                    note: note.into(),
                    checked: all.contains(&k),
                    locked: need.is_some(),
                    needed: need
                        .map(|by| format!("needed by “{}”", self.key_label(c, by)))
                        .unwrap_or_default()
                        .into(),
                    ..ShareRow::default()
                });
            }
        }
        let count = |f: fn(&Key) -> bool| all.iter().filter(|k| f(k)).count();
        let summary = format!(
            "{} · {} · {} · {}",
            plural(
                count(|k| matches!(k, Key::Profile(_))),
                "profile",
                "profiles"
            ),
            plural(
                count(|k| matches!(k, Key::Preset { .. })),
                "preset",
                "presets"
            ),
            plural(count(|k| matches!(k, Key::Macro(_))), "macro", "macros"),
            plural(
                count(|k| matches!(k, Key::DeviceSettings(_))),
                "device settings",
                "device settings"
            ),
        );
        ExportState {
            shown: true,
            rows: self.rows.get("export.rows", rows),
            folder: ex.folder.clone().into(),
            file: ex.file.clone().into(),
            summary: summary.into(),
            error: ex.error.clone().into(),
            confirm: if ex.replace { "Replace" } else { "Export" }.into(),
            can_export: !all.is_empty() && !ex.file.trim().is_empty(),
        }
    }

    fn key_label(&self, c: &Config, k: &Key) -> String {
        match k {
            Key::DeviceSettings(s) => self.slot_label(s),
            _ => view_name(c, k),
        }
    }

    pub fn ex_check(&mut self, key: &str) {
        let needed = self
            .sharing
            .export
            .as_ref()
            .map(|ex| share::needed(&self.data.config, &ex.checked))
            .unwrap_or_default();
        let (Some(ex), Some(k)) = (self.sharing.export.as_mut(), key_parse(key)) else {
            return;
        };
        if !ex.checked.remove(&k) && !needed.contains_key(&k) {
            ex.checked.insert(k);
        }
        ex.replace = false;
    }

    pub fn ex_section(&mut self, prefix: &str, on: bool) {
        let keys: Vec<Key> = self
            .export_sections()
            .into_iter()
            .filter(|(_, p, _)| *p == prefix)
            .flat_map(|(_, _, k)| k)
            .collect();
        if let Some(ex) = self.sharing.export.as_mut() {
            for k in keys {
                if on {
                    ex.checked.insert(k);
                } else {
                    ex.checked.remove(&k);
                }
            }
        }
    }

    pub fn ex_all(&mut self, on: bool) {
        let all = share::keys(&self.data.config);
        if let Some(ex) = self.sharing.export.as_mut() {
            ex.checked = if on {
                all.into_iter().collect()
            } else {
                BTreeSet::new()
            };
        }
    }

    pub fn ex_folder(&mut self, t: &str) {
        if let Some(ex) = self.sharing.export.as_mut() {
            ex.folder = t.to_owned();
            ex.replace = false;
            ex.error.clear();
        }
    }

    pub fn ex_file(&mut self, t: &str) {
        if let Some(ex) = self.sharing.export.as_mut() {
            ex.file = t.to_owned();
            ex.replace = false;
            ex.error.clear();
        }
    }

    pub fn ex_browse(&mut self) {
        let start = self
            .sharing
            .export
            .as_ref()
            .map(|ex| expanded(&ex.folder))
            .filter(|p| p.is_dir());
        self.start_pick(Pick::Folder, start);
    }

    /// The `.icx` of the export: the items, the types they use, the exporter's layout.
    pub fn export_icx(&self, keys: &BTreeSet<Key>) -> Icx {
        let mut x = Icx::new(
            IcxKind::Export,
            &icx::stamp(unix_now(), 0).rfc3339,
            env!("CARGO_PKG_VERSION"),
        );
        x.keyboard_layout = crate::layout::read().map(|l| crate::layout::as_icx(&l));
        let c = &self.data.config;
        let mut types = BTreeSet::new();
        for k in keys {
            let path = k.path();
            if let Some(text) = self
                .data
                .items
                .get(&path)
                .filter(|i| i.problem.is_none())
                .and_then(|i| i.text.clone())
            {
                x.items.insert(path, text);
            }
            match k {
                Key::Preset { type_id, .. } => {
                    types.insert(type_id.clone());
                }
                Key::DeviceSettings(s) => {
                    types.insert(s.type_id.clone());
                }
                Key::Profile(id) => {
                    if let Some(p) = c.profiles.get(id) {
                        types.extend(p.entries.keys().map(|s| s.type_id.clone()));
                    }
                }
                Key::Macro(_) => {}
            }
        }
        for t in types {
            if let Some(def) = self.type_def(&t) {
                x.types.insert(t, def);
            }
        }
        x
    }

    /// A type's definition as an export carries it: shipped (with its drawing), else its type
    /// file, else the service's generic definition.
    fn type_def(&self, t: &str) -> Option<TypeDef> {
        if let Some((text, svg)) = ic_definitions::shipped_source(t) {
            return Some(TypeDef {
                text: text.to_owned(),
                drawing: svg.map(str::to_owned),
            });
        }
        let path = ItemPath::Type {
            type_id: t.to_owned(),
        }
        .path();
        if let Some(text) = self
            .data
            .items
            .get(&path)
            .filter(|i| i.problem.is_none())
            .and_then(|i| i.text.clone())
        {
            return Some(TypeDef {
                text,
                drawing: None,
            });
        }
        self.data.generic.get(t).map(|d| TypeDef {
            text: d.to_toml(None),
            drawing: None,
        })
    }

    pub fn ex_export(&mut self) {
        let Some(ex) = self.sharing.export.clone() else {
            return;
        };
        let (all, _) = self.export_items(&ex);
        let mut name = ex.file.trim().to_owned();
        if name.contains('/') {
            self.set_export_error("The file name can’t contain “/”.");
            return;
        }
        if !name.to_lowercase().ends_with(".icx") {
            name.push_str(".icx");
        }
        let dir = expanded(&ex.folder);
        if !dir.is_dir() {
            self.set_export_error(&format!("The folder {} doesn’t exist.", ex.folder.trim()));
            return;
        }
        let path = dir.join(&name);
        if path.exists() && !ex.replace {
            if let Some(e) = self.sharing.export.as_mut() {
                e.replace = true;
                e.error = format!("“{name}” already exists in this folder. Replace it?");
            }
            return;
        }
        let text = self.export_icx(&all).to_text();
        let tmp = dir.join(format!(".{name}.tmp"));
        let written = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &path));
        match written {
            Ok(()) => {
                self.sharing.export = None;
                remember_folder(&dir);
                let n = all.len();
                self.show_toast(
                    format!(
                        "Exported {} to {}",
                        plural(n, "item", "items"),
                        shown(&path)
                    ),
                    "",
                );
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                self.set_export_error(&format!("{}: {e}", shown(&path)));
            }
        }
    }

    fn set_export_error(&mut self, e: &str) {
        if let Some(ex) = self.sharing.export.as_mut() {
            ex.error = e.to_owned();
            ex.replace = false;
        }
    }

    // ---- the file pickers ---------------------------------------------------------------

    fn start_pick(&mut self, what: Pick, start: Option<PathBuf>) {
        if self.sharing.picking.is_some() {
            return;
        }
        let picker = self.sharing.picker.0.clone();
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("file-picker".into())
            .spawn(move || {
                let _ = tx.send(picker.pick(what, start.as_deref()));
            });
        match spawned {
            Ok(_) => self.sharing.picking = Some((what, rx)),
            Err(e) => self.show_toast(e.to_string(), ""),
        }
    }

    /// The picker's answer, and the backups list asked for; whether something changed.
    pub fn sharing_tick(&mut self, client: &Client) -> bool {
        let mut changed = false;
        if std::mem::take(&mut self.sharing.want_backups) {
            self.ask_tracked(client, Request::Backups, Pending::Backups);
        }
        let Some((what, rx)) = &self.sharing.picking else {
            return changed;
        };
        let what = *what;
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(mpsc::TryRecvError::Empty) => return changed,
            Err(mpsc::TryRecvError::Disconnected) => Ok(None),
        };
        self.sharing.picking = None;
        changed = true;
        match (what, answer) {
            (_, Ok(None)) => {}
            (Pick::Folder, Ok(Some(p))) => {
                if let Some(ex) = self.sharing.export.as_mut() {
                    ex.folder = shown(&p);
                    ex.replace = false;
                    ex.error.clear();
                }
            }
            (Pick::IcxFile, Ok(Some(p))) => {
                if let Some(d) = p.parent() {
                    remember_folder(d);
                }
                self.open_import(&p);
            }
            (Pick::Folder, Err(e)) => self.set_export_error(&e),
            (Pick::IcxFile, Err(e)) => self.show_toast(e, ""),
        }
        changed
    }

    // ---- import -------------------------------------------------------------------------

    /// *Import…*: the system file picker, then the import dialog.
    pub fn pick_import(&mut self) {
        self.menu = None;
        self.dialog = None;
        self.start_pick(Pick::IcxFile, Some(start_folder()));
    }

    /// *Import…* on a backup of the list.
    pub fn import_backup(&mut self, file: &str) {
        if let Some(b) = self.sharing.backups.iter().find(|b| b.file == file) {
            let p = PathBuf::from(&b.path);
            self.open_import(&p);
        }
    }

    /// Reads a file and opens the import dialog, or says why it can't.
    pub fn open_import(&mut self, path: &Path) {
        let refused = |why: String, newer: bool| Dialog::ImportRefused { why, newer };
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.dialog = Some(refused(format!("{}: {e}", shown(path)), false));
                return;
            }
        };
        let icx = match Icx::parse(&text) {
            Ok(x) => x,
            Err(LoadError::Newer(_)) => {
                self.dialog = Some(refused(
                    "This file was made with a newer version of Input Configurator. Update the app first."
                        .into(),
                    true,
                ));
                return;
            }
            Err(e) => {
                self.dialog = Some(refused(format!("This file can’t be read: {e}"), false));
                return;
            }
        };
        let incoming = share::config_of(&icx);
        if share::keys(&incoming).is_empty() {
            self.dialog = Some(refused("This file has nothing to import.".into(), false));
            return;
        }
        let (mut layouts, mut layout_note) = (None, String::new());
        if share::has_keys(&incoming) {
            match (&icx.keyboard_layout, crate::layout::read()) {
                (Some(theirs), Some(mine)) => {
                    let mine = crate::layout::as_icx(&mine);
                    if *theirs != mine {
                        layouts = Some((theirs.clone(), mine));
                    }
                }
                _ => {
                    layout_note = "The keyboard layout couldn’t be compared, so key actions keep their physical keys.".into();
                }
            }
        }
        self.sharing.import = Some(Import {
            path: path.to_path_buf(),
            icx,
            incoming,
            choices: BTreeMap::new(),
            last: BTreeMap::new(),
            only_conflicts: false,
            backup: true,
            layouts,
            same_chars: false,
            layout_note,
            error: String::new(),
        });
    }

    fn local_paths(&self) -> BTreeSet<String> {
        self.data.items.keys().cloned().collect()
    }

    /// The rows, the choices in force and the final names, as the dialog previews them.
    fn import_plan(&self, im: &Import) -> (Vec<Row>, Effective, Resolution) {
        let paths = self.local_paths();
        let local = Local {
            config: &self.data.config,
            paths: &paths,
        };
        let rows = share::rows(&local, &im.incoming);
        let eff = share::effective(&im.incoming, &rows, &im.choices);
        let mut n = 0;
        let res = share::resolve(&local, &im.incoming, &rows, &eff, &mut || {
            n += 1;
            format!("new-{n}")
        });
        (rows, eff, res)
    }

    pub fn import_state(&self) -> ImportState {
        let Some(im) = &self.sharing.import else {
            return ImportState::default();
        };
        let (rows, eff, res) = self.import_plan(im);
        let inc = &im.incoming;
        let conflicts = rows.iter().filter(|r| r.conflict.is_some()).count();
        let mut out = Vec::new();
        type Section = (&'static str, fn(&Key) -> bool);
        let sections: [Section; 4] = [
            ("Profiles", |k| matches!(k, Key::Profile(_))),
            ("Presets", |k| matches!(k, Key::Preset { .. })),
            ("Macros", |k| matches!(k, Key::Macro(_))),
            ("Device settings", |k| matches!(k, Key::DeviceSettings(_))),
        ];
        for (title, is) in sections {
            let list: Vec<&Row> = rows.iter().filter(|r| is(&r.key)).collect();
            if list.is_empty() {
                continue;
            }
            let c = list.iter().filter(|r| r.conflict.is_some()).count();
            out.push(ShareRow {
                section: format!("{} · {}", title.to_uppercase(), list.len()).into(),
                note: if c > 0 {
                    format!("⚠ {}", plural(c, "conflict", "conflicts"))
                } else {
                    String::new()
                }
                .into(),
                ..ShareRow::default()
            });
            for r in list {
                if im.only_conflicts && r.conflict.is_none() {
                    continue;
                }
                let n = out.len();
                out.push(self.import_row(im, r, &eff, &res, inc, n));
            }
        }
        let chosen = |c: Choice| rows.iter().filter(|r| eff.get(&r.key) == c).count();
        let (new, copies, over) = (
            chosen(Choice::Import),
            chosen(Choice::KeepBoth),
            chosen(Choice::Overwrite),
        );
        let n = new + copies + over;
        let skipped = rows.len() - n;
        let mut summary = format!(
            "{n} to import: {new} new · {copies} kept as {} · {over} overwrite",
            if copies == 1 { "a copy" } else { "copies" }
        );
        if skipped > 0 {
            summary.push_str(&format!(" · {skipped} skipped"));
        }
        let layout_text = im
            .layouts
            .as_ref()
            .map(|(theirs, mine)| {
                format!(
                    "This file was made with the “{theirs}” keyboard layout; yours is “{mine}”. It contains key actions. Which should stay the same?"
                )
            })
            .unwrap_or_default();
        ImportState {
            shown: true,
            file: shown(&im.path).into(),
            rows: self.rows.get("import.rows", out),
            only_conflicts: im.only_conflicts,
            conflicts: i32::try_from(conflicts).unwrap_or(i32::MAX),
            layout_shown: im.layouts.is_some(),
            layout_text: layout_text.into(),
            same_chars: im.same_chars,
            layout_note: if im.error.is_empty() {
                im.layout_note.clone()
            } else {
                im.error.clone()
            }
            .into(),
            backup: im.backup,
            summary: summary.into(),
            confirm: format!("Import {n}").into(),
            can_import: n > 0 && self.sharing.sent.is_none(),
        }
    }

    fn import_row(
        &self,
        im: &Import,
        r: &Row,
        eff: &Effective,
        res: &Resolution,
        inc: &Config,
        n: usize,
    ) -> ShareRow {
        let choice = eff.get(&r.key);
        let target = res.targets.get(&r.key);
        let mut note = String::new();
        let mut danger = String::new();
        let mut info = String::new();
        let name = match &r.key {
            Key::DeviceSettings(s) => {
                note = Self::settings_summary(inc, s);
                self.slot_label(s)
            }
            _ => r.name.clone(),
        };
        let conflict = match &r.conflict {
            None => "",
            Some(Conflict::SameId { local_name }) => {
                match local_name {
                    Some(l) if *l != r.name => note = format!("yours is “{l}”"),
                    None => note = "yours can’t be read".into(),
                    _ => {}
                }
                "Same item (from an earlier import)"
            }
            Some(Conflict::SameName { .. }) => "Different item with the same name",
            Some(Conflict::DeviceSettings) => "This slot already has settings",
        };
        let also = |note: &mut String, more: String| {
            if note.is_empty() {
                *note = more;
            } else {
                *note = format!("{note} · {more}");
            }
        };
        match (choice, target) {
            (Choice::KeepBoth, Some(t)) => also(&mut note, format!("→ imported as “{}”", t.name)),
            (Choice::Import, Some(t)) if t.name != r.name => {
                also(&mut note, format!("→ imported as “{}”", t.name));
            }
            (Choice::Overwrite, Some(t)) => {
                danger = match (&t.name_taken, &r.conflict) {
                    (Some(taken), _) => {
                        format!(
                            "replaces yours, keeps the name “{}”: “{taken}” is taken",
                            t.name
                        )
                    }
                    (
                        None,
                        Some(Conflict::SameId {
                            local_name: Some(l),
                        }),
                    )
                    | (None, Some(Conflict::SameName { local_name: l, .. }))
                        if *l != t.name =>
                    {
                        format!("replaces yours, renamed to “{}”", t.name)
                    }
                    _ => "replaces yours".into(),
                };
            }
            (Choice::Skip, _) if r.conflict.is_some() && eff.needed_by.contains_key(&r.key) => {
                also(&mut note, "yours is used instead".into());
            }
            _ => {}
        }
        if let Key::Preset { type_id, .. } = &r.key
            && choice != Choice::Skip
            && !self.type_known(type_id)
        {
            info = "new device type: shows in the Presets tab, and can be converted".into();
        }
        let needed = eff
            .needed_by
            .get(&r.key)
            .filter(|by| eff.get(by) != Choice::Skip)
            .map(|by| {
                format!(
                    "needed by “{}”",
                    share::name_of(inc, by).unwrap_or_default()
                )
            })
            .unwrap_or_default();
        let (choices, index): (Vec<SharedString>, i32) = if r.conflict.is_some() {
            let list = r.choices();
            let i = list.iter().position(|c| *c == choice).unwrap_or(0);
            (
                list.iter()
                    .map(|c| {
                        SharedString::from(match c {
                            Choice::Overwrite => "Overwrite",
                            Choice::KeepBoth => "Keep both",
                            Choice::Skip => "Skip",
                            Choice::Import => "Import",
                        })
                    })
                    .collect(),
                i32::try_from(i).unwrap_or(0),
            )
        } else {
            (Vec::new(), -1)
        };
        ShareRow {
            key: key_str(&r.key).into(),
            name: name.into(),
            note: note.into(),
            tag: r
                .key
                .type_id()
                .filter(|_| matches!(r.key, Key::Preset { .. }))
                .map(|t| self.type_name(t, Some(im)))
                .unwrap_or_default()
                .into(),
            checked: choice != Choice::Skip,
            locked: eff.locked(r),
            needed: needed.into(),
            conflict: conflict.into(),
            danger: danger.into(),
            info: info.into(),
            choices: self.rows.nth("import.choices", n, choices),
            choice: index,
            is_new: r.conflict.is_none(),
            ..ShareRow::default()
        }
    }

    fn import_rows(&self) -> Vec<Row> {
        self.sharing
            .import
            .as_ref()
            .map(|im| self.import_plan(im).0)
            .unwrap_or_default()
    }

    fn set_choice(&mut self, key: &Key, c: Choice) {
        if let Some(im) = self.sharing.import.as_mut() {
            if c != Choice::Skip {
                im.last.insert(key.clone(), c);
            }
            im.choices.insert(key.clone(), c);
            im.error.clear();
        }
    }

    pub fn im_check(&mut self, key: &str) {
        let Some(k) = key_parse(key) else { return };
        let rows = self.import_rows();
        let Some(r) = rows.iter().find(|r| r.key == k) else {
            return;
        };
        let Some(im) = &self.sharing.import else {
            return;
        };
        let (_, eff, _) = self.import_plan(im);
        if eff.locked(r) {
            return;
        }
        let next = if eff.get(&k) == Choice::Skip {
            im.last
                .get(&k)
                .copied()
                .unwrap_or_else(|| r.checked_choice())
        } else {
            Choice::Skip
        };
        self.set_choice(&k, next);
    }

    pub fn im_choose(&mut self, key: &str, i: i32) {
        let Some(k) = key_parse(key) else { return };
        let rows = self.import_rows();
        let Some(r) = rows.iter().find(|r| r.key == k) else {
            return;
        };
        if let Some(c) = usize::try_from(i).ok().and_then(|i| r.choices().get(i)) {
            self.set_choice(&k, *c);
        }
    }

    pub fn im_all(&mut self, on: bool) {
        let rows = self.import_rows();
        for r in &rows {
            let c = if on {
                self.sharing
                    .import
                    .as_ref()
                    .and_then(|im| im.last.get(&r.key).copied())
                    .unwrap_or_else(|| r.checked_choice())
            } else {
                Choice::Skip
            };
            self.set_choice(&r.key, c);
        }
    }

    /// *Overwrite all* (0), *Keep both for all* (1: device settings are skipped), *Skip all
    /// conflicts* (2).
    pub fn im_bulk(&mut self, i: i32) {
        let rows = self.import_rows();
        for r in rows.iter().filter(|r| r.conflict.is_some()) {
            let c = match i {
                0 => Choice::Overwrite,
                1 if r.conflict == Some(Conflict::DeviceSettings) => Choice::Skip,
                1 => Choice::KeepBoth,
                _ => Choice::Skip,
            };
            self.set_choice(&r.key, c);
        }
    }

    pub fn im_only_conflicts(&mut self) {
        if let Some(im) = self.sharing.import.as_mut() {
            im.only_conflicts = !im.only_conflicts;
        }
    }

    pub fn im_layout(&mut self, same_chars: bool) {
        if let Some(im) = self.sharing.import.as_mut() {
            im.same_chars = same_chars;
        }
    }

    pub fn im_backup(&mut self) {
        if let Some(im) = self.sharing.import.as_mut() {
            im.backup = !im.backup;
        }
    }

    pub fn im_abort(&mut self) {
        if self.sharing.import.take().is_some() && self.sharing.sent.is_none() {
            self.show_toast("Import aborted. Nothing was changed.".into(), "");
        }
    }

    /// *Import N*: the items to write, sent as one request.
    pub fn im_import(&mut self, client: &Client) {
        let Some(im) = self.sharing.import.clone() else {
            return;
        };
        if self.sharing.sent.is_some() {
            return;
        }
        let paths = self.local_paths();
        let local = Local {
            config: &self.data.config,
            paths: &paths,
        };
        let rows = share::rows(&local, &im.incoming);
        let eff = share::effective(&im.incoming, &rows, &im.choices);
        let mut failed = None;
        let res = share::resolve(&local, &im.incoming, &rows, &eff, &mut || {
            crate::app::new_id().unwrap_or_else(|e| {
                failed = Some(e);
                String::new()
            })
        });
        if let Some(e) = failed {
            self.set_import_error(e);
            return;
        }
        let moved = match (&im.layouts, im.same_chars) {
            (Some((theirs, mine)), true) => {
                let (fl, fv) = crate::layout::from_icx(theirs);
                let (ml, mv) = crate::layout::from_icx(mine);
                Some(share::key_move(
                    &crate::layout::characters(&fl, &fv),
                    &crate::layout::characters(&ml, &mv),
                ))
            }
            _ => None,
        };
        let texts: BTreeMap<String, String> = self
            .data
            .items
            .iter()
            .filter_map(|(p, i)| Some((p.clone(), i.text.clone()?)))
            .collect();
        let out = share::build(
            &local,
            &texts,
            &im.incoming,
            &rows,
            &eff,
            &res,
            moved.as_ref(),
        );
        let base = |p: &str| self.data.items.get(p).map(|i| i.version);
        let mut changes: Vec<Change> = out
            .writes
            .iter()
            .map(|(k, text)| Change {
                path: k.path(),
                base: base(&k.path()),
                text: Some(text.clone()),
            })
            .collect();
        // Imported types the app doesn't know yet bring their definition (SPEC §5.1 Import:
        // "makes that type known"); a shipped one wins.
        let mut types = BTreeSet::new();
        for r in rows.iter().filter(|r| eff.get(&r.key) != Choice::Skip) {
            match &r.key {
                Key::Preset { type_id, .. } => {
                    types.insert(type_id.clone());
                }
                Key::DeviceSettings(s) => {
                    types.insert(s.type_id.clone());
                }
                Key::Profile(id) => {
                    if let Some(p) = im.incoming.profiles.get(id) {
                        types.extend(p.entries.keys().map(|s| s.type_id.clone()));
                    }
                }
                Key::Macro(_) => {}
            }
        }
        for t in types {
            let path = ItemPath::Type { type_id: t.clone() }.path();
            let shipped = ic_definitions::shipped().iter().any(|d| d.id == t);
            if shipped || self.data.items.contains_key(&path) {
                continue;
            }
            if let Some(def) = im.icx.types.get(&t)
                && ic_definitions::Definition::parse(&t, &def.text).is_ok()
            {
                changes.push(Change {
                    path,
                    base: None,
                    text: Some(def.text.clone()),
                });
            }
        }
        // New profiles go at the end of the custom order (SPEC §5.1 Import).
        let settings = self.data.items.get("settings.toml");
        if !out.new_profiles.is_empty() && settings.is_none_or(|s| s.problem.is_none()) {
            let mut c = self.data.config.clone();
            c.settings.profile_sort = ic_model::settings::ProfileSort::Custom;
            let mut order: Vec<String> = c.profile_order().into_iter().map(str::to_owned).collect();
            order.retain(|id| !out.new_profiles.contains(id));
            order.extend(out.new_profiles.iter().cloned());
            let mut s = self.data.config.settings.clone();
            s.profile_order = order;
            let existing = settings.and_then(|i| i.text.clone());
            changes.push(Change {
                path: "settings.toml".into(),
                base: settings.map(|i| i.version),
                text: Some(s.to_toml(existing.as_deref())),
            });
        }
        let reset = out
            .reset
            .iter()
            .map(|r| {
                let (place, type_id) = match &r.place {
                    Key::DeviceSettings(s) => (
                        format!("Global buttons of {}", self.slot_label(s)),
                        s.type_id.clone(),
                    ),
                    k => (
                        res.targets
                            .values()
                            .find(|t| t.key == *k)
                            .map_or_else(String::new, |t| t.name.clone()),
                        k.type_id().unwrap_or_default().to_owned(),
                    ),
                };
                let def = self.data.definition(&type_id);
                format!(
                    "{place} ({}): {} → {}",
                    self.type_name(&type_id, Some(&im)),
                    crate::view::input_name(def, &r.input.to_string()),
                    r.target
                )
            })
            .collect();
        let unmatched = out
            .unmatched
            .iter()
            .map(|c| crate::labels::code_label(*c))
            .collect();
        let imported = out.writes.len();
        let finished = Finished {
            imported,
            skipped: rows.len().saturating_sub(imported),
            backup: None,
            reset,
            unmatched,
        };
        let source = im
            .path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let sent = self.ask_tracked(
            client,
            Request::Import {
                source,
                backup: im.backup,
                changes,
            },
            Pending::Import,
        );
        if sent {
            self.sharing.sent = Some(finished);
        } else {
            self.set_import_error("The service isn’t reachable.".into());
        }
    }

    fn set_import_error(&mut self, e: String) {
        if let Some(im) = self.sharing.import.as_mut() {
            im.error = e;
        }
    }

    /// The service's answer to an import.
    pub(crate) fn imported(
        &mut self,
        client: &Client,
        result: Result<&Reply, &ic_ipc::ErrorReply>,
    ) {
        let finished = self.sharing.sent.take();
        match result {
            Ok(Reply::Imported { backup, .. }) => {
                self.sharing.import = None;
                let mut f = finished.unwrap_or_default();
                f.backup = backup.clone();
                self.dialog = Some(Dialog::ImportFinished(Box::new(f)));
                self.ask_tracked(client, Request::Backups, Pending::Backups);
            }
            Ok(_) => {}
            Err(e) => {
                if e.code == ic_ipc::ErrorCode::Conflict {
                    // The configuration changed meanwhile: the rows follow it.
                    self.ask_tracked(client, Request::Config, Pending::Config);
                    self.set_import_error(
                        "Your configuration changed meanwhile, so nothing was imported. Check the list again."
                            .into(),
                    );
                } else {
                    self.set_import_error(format!("Nothing was imported: {}", e.message));
                }
            }
        }
    }

    // ---- backups and restore ------------------------------------------------------------

    pub fn backup_rows(&self) -> Vec<BackupRow> {
        self.sharing
            .backups
            .iter()
            .map(|b| BackupRow {
                file: b.file.clone().into(),
                date: if b.created.is_empty() {
                    "—".into()
                } else {
                    icx::display_date(&b.created).into()
                },
                what: match IcxKind::parse(&b.kind) {
                    Some(IcxKind::Export) => b.file.clone(),
                    Some(k) => icx::describe(k, b.created_by.as_deref()),
                    None => b.file.clone(),
                }
                .into(),
                version: b.app_version.clone().into(),
                full: b.full,
                problem: b.problem.clone().unwrap_or_default().into(),
            })
            .collect()
    }

    /// *Restore…*: asks first.
    pub fn ask_restore(&mut self, file: &str) {
        if self
            .sharing
            .backups
            .iter()
            .any(|b| b.file == file && b.full)
        {
            self.dialog = Some(Dialog::Restore(file.to_owned()));
        }
    }

    pub(crate) fn restored(
        &mut self,
        client: &Client,
        result: Result<&Reply, &ic_ipc::ErrorReply>,
    ) {
        match result {
            Ok(Reply::Restored { backup }) => self.show_toast(
                format!("Restored. Your previous configuration was saved first, as {backup}."),
                "",
            ),
            Ok(_) => {}
            Err(e) => self.show_toast(format!("Nothing was restored: {}", e.message), ""),
        }
        self.ask_tracked(client, Request::Backups, Pending::Backups);
    }

    /// The dialogs of this module, in the shared confirmation dialog.
    pub(crate) fn sharing_dialog(&self, d: &Dialog) -> Option<DialogInfo> {
        let notes = |v: Vec<String>| {
            self.rows.get(
                "dialog.notes",
                v.into_iter().map(SharedString::from).collect::<Vec<_>>(),
            )
        };
        Some(match d {
            Dialog::ImportRefused { why, newer } => DialogInfo {
                shown: true,
                title: "Can’t import this file".into(),
                summary: String::new().into(),
                warn: why.clone().into(),
                notes: notes(if *newer {
                    Vec::new()
                } else {
                    vec![
                        "Pick an .icx file made by Input Configurator: an export, or a backup."
                            .into(),
                    ]
                }),
                confirm: "Choose another file…".into(),
                cancel: "OK".into(),
                ..DialogInfo::default()
            },
            Dialog::ImportFinished(f) => {
                let mut summary = format!("Imported {}", plural(f.imported, "item", "items"));
                if f.skipped > 0 {
                    summary.push_str(&format!(", skipped {}", f.skipped));
                }
                summary.push('.');
                if let Some(b) = &f.backup {
                    summary.push_str(&format!(" A backup was saved first: {b}."));
                }
                let warn = if f.reset.is_empty() {
                    String::new()
                } else {
                    format!(
                        "{} reset to Default: their target is neither in the file nor here.\n• {}",
                        plural(f.reset.len(), "button was", "buttons were"),
                        f.reset.join("\n• ")
                    )
                };
                let mut n = Vec::new();
                if !f.unmatched.is_empty() {
                    n.push(format!(
                        "Your keyboard layout has no key for these characters, so they kept their physical key: {}.",
                        f.unmatched.join(", ")
                    ));
                }
                n.push("Undo an import by restoring the backup made before it (Settings → Backup & sharing).".into());
                DialogInfo {
                    shown: true,
                    title: "Import finished".into(),
                    summary: summary.into(),
                    warn: warn.into(),
                    notes: notes(n),
                    cancel: "OK".into(),
                    ..DialogInfo::default()
                }
            }
            Dialog::Restore(file) => {
                let b = self.sharing.backups.iter().find(|b| b.file == *file)?;
                let what = IcxKind::parse(&b.kind).map_or_else(
                    || b.file.clone(),
                    |k| icx::describe(k, b.created_by.as_deref()),
                );
                DialogInfo {
                    shown: true,
                    title: "Restore this backup?".into(),
                    summary: format!(
                        "From {}, {what} (app {}). It replaces your entire configuration: profiles, presets, macros and device settings, and removes what was added since. The active profile and the profile order come back too.",
                        icx::display_date(&b.created),
                        b.app_version
                    )
                    .into(),
                    notes: notes(vec![
                        "Your current configuration is saved first as a backup, so you can go back. To get back a single item instead, use Import on this backup.".into(),
                    ]),
                    confirm: "Restore".into(),
                    ..DialogInfo::default()
                }
            }
            _ => return None,
        })
    }

    /// A confirmed dialog of this module.
    pub(crate) fn sharing_confirm(&mut self, client: &Client, d: Dialog) -> bool {
        match d {
            Dialog::ImportRefused { .. } => self.pick_import(),
            Dialog::Restore(file) => {
                self.ask_tracked(client, Request::Restore { file }, Pending::Restore);
            }
            Dialog::ImportFinished(_) => {}
            _ => return false,
        }
        true
    }

    pub fn render_sharing(&self, w: &MainWindow) {
        w.set_export_state(self.export_state());
        w.set_import_state(self.import_state());
    }
}

fn view_name(c: &Config, k: &Key) -> String {
    share::name_of(c, k).unwrap_or_else(|| match k {
        Key::Profile(id) | Key::Macro(id) | Key::Preset { id, .. } => id.clone(),
        Key::DeviceSettings(s) => s.to_string(),
    })
}

type Control = Box<dyn Fn(&mut App, &Client)>;

/// The dialogs' controls and the entry points.
pub fn wire(
    w: &MainWindow,
    app: std::rc::Rc<std::cell::RefCell<App>>,
    client: Client,
    redraw: std::rc::Rc<dyn Fn()>,
) {
    let on = |f: Control| {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        move || {
            f(&mut app.borrow_mut(), &client);
            redraw();
        }
    };
    macro_rules! with_str {
        ($set:ident, $f:expr) => {{
            let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
            let f: fn(&mut App, &Client, &str) = $f;
            w.$set(move |s| {
                f(&mut app.borrow_mut(), &client, &s);
                redraw();
            });
        }};
    }
    with_str!(on_share_export, |a, _, s| a.open_export(s));
    with_str!(on_share_restore, |a, _, s| a.ask_restore(s));
    with_str!(on_share_import_backup, |a, _, s| a.import_backup(s));
    with_str!(on_ex_check, |a, _, s| a.ex_check(s));
    with_str!(on_ex_folder, |a, _, s| a.ex_folder(s));
    with_str!(on_ex_file, |a, _, s| a.ex_file(s));
    with_str!(on_im_check, |a, _, s| a.im_check(s));
    w.on_share_import(on(Box::new(|a, _| a.pick_import())));
    w.on_ex_browse(on(Box::new(|a, _| a.ex_browse())));
    w.on_ex_cancel(on(Box::new(|a, _| a.sharing.export = None)));
    w.on_ex_export(on(Box::new(|a, _| a.ex_export())));
    w.on_im_only_conflicts(on(Box::new(|a, _| a.im_only_conflicts())));
    w.on_im_backup(on(Box::new(|a, _| a.im_backup())));
    w.on_im_other_file(on(Box::new(|a, _| a.pick_import())));
    w.on_im_abort(on(Box::new(|a, _| a.im_abort())));
    w.on_im_import(on(Box::new(|a, c| a.im_import(c))));
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_ex_section(move |p, on| {
            app.borrow_mut().ex_section(&p, on);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_ex_all(move |on| {
            app.borrow_mut().ex_all(on);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_im_choose(move |k, i| {
            app.borrow_mut().im_choose(&k, i);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_im_all(move |on| {
            app.borrow_mut().im_all(on);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_im_bulk(move |i| {
            app.borrow_mut().im_bulk(i);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_im_layout(move |c| {
            app.borrow_mut().im_layout(c);
            redraw();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_names() {
        for k in [
            Key::Profile("a".into()),
            Key::Preset {
                type_id: "razer-naga-trinity".into(),
                id: "p".into(),
            },
            Key::Macro("m".into()),
            Key::DeviceSettings(SlotRef::new("xbox-one-controller", 2)),
        ] {
            assert_eq!(key_parse(&key_str(&k)), Some(k));
        }
        assert_eq!(key_parse("x:1"), None);
        assert_eq!(slug("Action games!"), "action-games");
        assert_eq!(slug("Baldur's Gate 3"), "baldur-s-gate-3");
        assert_eq!(slug("…"), "export");
    }
}
