//! The `.icx` file: exports and backups (`SPEC.md` §5.1 Export and import, Backups; ADR 0015,
//! Export and backups).
//!
//! An item's section has exactly the keys of its file, minus `version`; its id, type and slot
//! come from the table path, as in the folder layout. [`Icx`] holds each item as its file text
//! (with `version`), so the caller reads and writes items the way it reads and writes files.
//!
//! Also here: the backups' file names, which backups pruning deletes, and the date stamps they
//! carry. Pure: the caller passes the clock in.

use std::collections::BTreeMap;

use toml_edit::{DocumentMut, Item, Table};

use crate::ids::{ItemPath, PathKind, SlotRef, classify, valid_id};
use crate::settings::ProfileSort;
use crate::{LoadError, VERSION};

/// Each kind of backup keeps its last 10 (`SPEC.md` §5.1 Import).
pub const KEEP_BACKUPS: usize = 10;

/// What made an `.icx`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Export,
    BeforeImport,
    BeforeRestore,
    BeforeUpdate,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Export => "export",
            Kind::BeforeImport => "before-import",
            Kind::BeforeRestore => "before-restore",
            Kind::BeforeUpdate => "before-update",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        [
            Kind::Export,
            Kind::BeforeImport,
            Kind::BeforeRestore,
            Kind::BeforeUpdate,
        ]
        .into_iter()
        .find(|k| k.as_str() == s)
    }
}

/// What a full backup adds (`SPEC.md` §5.1 Backups): the active profile and the profile order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Full {
    pub active_profile: Option<String>,
    pub profile_order: Vec<String>,
    pub profile_sort: ProfileSort,
}

/// A device type's definition (ADR 0018) and its drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeDef {
    /// The definition's text, with `version`.
    pub text: String,
    pub drawing: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icx {
    pub kind: Kind,
    /// A TOML offset date-time, as written: `2026-11-28T14:03:00+01:00`.
    pub created: String,
    pub app_version: String,
    /// Backups: what triggered it (the imported file's name, the restored backup's date, the
    /// versions of an update).
    pub created_by: Option<String>,
    /// The exporter's keyboard layout, `layout` or `layout(variant)`; `None` when it couldn't be
    /// read (`SPEC.md` §5.1 Import, Keyboard layout check).
    pub keyboard_layout: Option<String>,
    /// Full backups only.
    pub full: Option<Full>,
    /// Each item's path in the configuration folder (profiles, presets, macros, device settings)
    /// and its file text.
    pub items: BTreeMap<String, String>,
    /// By type id.
    pub types: BTreeMap<String, TypeDef>,
    /// Before-update backups only: `settings.toml`'s text.
    pub settings: Option<String>,
    /// Full backups: the files the app couldn't read, by path, unchanged.
    pub unreadable: BTreeMap<String, Vec<u8>>,
}

impl Icx {
    pub fn new(kind: Kind, created: &str, app_version: &str) -> Icx {
        Icx {
            kind,
            created: created.to_owned(),
            app_version: app_version.to_owned(),
            created_by: None,
            keyboard_layout: None,
            full: None,
            items: BTreeMap::new(),
            types: BTreeMap::new(),
            settings: None,
            unreadable: BTreeMap::new(),
        }
    }

    /// The document. An item text that isn't valid TOML can't be a section: it goes to
    /// `unreadable` instead, so nothing is lost.
    pub fn to_text(&self) -> String {
        let mut doc = DocumentMut::new();
        let root = doc.as_table_mut();
        root.insert("version", toml_edit::value(i64::from(VERSION)));
        root.insert("kind", toml_edit::value(self.kind.as_str()));
        match self.created.parse::<toml_edit::Datetime>() {
            Ok(d) => root.insert("created", toml_edit::value(d)),
            Err(_) => root.insert("created", toml_edit::value(self.created.as_str())),
        };
        root.insert("app-version", toml_edit::value(self.app_version.as_str()));
        if let Some(c) = &self.created_by {
            root.insert("created-by", toml_edit::value(c.as_str()));
        }
        if let Some(l) = &self.keyboard_layout {
            root.insert("keyboard-layout", toml_edit::value(l.as_str()));
        }
        if let Some(full) = &self.full {
            root.insert("full", toml_edit::value(true));
            if let Some(a) = &full.active_profile {
                root.insert("active-profile", toml_edit::value(a.as_str()));
            }
            let order: toml_edit::Array = full.profile_order.iter().map(String::as_str).collect();
            root.insert("profile-order", toml_edit::value(order));
            let sort = match full.profile_sort {
                ProfileSort::Custom => "custom",
                ProfileSort::AZ => "a-z",
            };
            root.insert("profile-sort", toml_edit::value(sort));
        }
        let mut unreadable = self.unreadable.clone();
        let rank = |p: &str| {
            ["profiles/", "presets/", "macros/", "device-settings/"]
                .iter()
                .position(|k| p.starts_with(k))
                .unwrap_or(4)
        };
        let mut items: Vec<(&String, &String)> = self.items.iter().collect();
        items.sort_by_key(|(p, _)| rank(p));
        for (path, text) in items {
            let Some(keys) = section_keys(path) else {
                continue;
            };
            match section(text, &[]) {
                Some(t) => put(root, &keys, t),
                None => {
                    unreadable.insert(path.clone(), text.as_bytes().to_vec());
                }
            }
        }
        for (id, def) in &self.types {
            let Some(mut t) = section(&def.text, &[]) else {
                continue;
            };
            if let Some(svg) = &def.drawing {
                t.insert("drawing", toml_edit::value(svg.as_str()));
            }
            put(root, &["types", id], t);
        }
        if let Some(text) = &self.settings
            && let Some(t) = section(text, &[])
        {
            put(root, &["settings"], t);
        }
        for (path, bytes) in &unreadable {
            let mut t = Table::new();
            match std::str::from_utf8(bytes) {
                Ok(s) => t.insert("content", toml_edit::value(s)),
                Err(_) => t.insert("content-base64", toml_edit::value(base64_encode(bytes))),
            };
            put(root, &["unreadable", path], t);
        }
        doc.to_string()
    }

    /// Reads an `.icx`. A newer format is [`LoadError::Newer`] (`SPEC.md` §5.1 Import: refused);
    /// a section that can't be loaded makes the whole file broken, naming the section. Type
    /// sections aren't checked here: the caller parses them as definitions.
    pub fn parse(text: &str) -> Result<Icx, LoadError> {
        let doc: DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| {
            LoadError::Broken(crate::parse::one_line(&e.to_string()))
        })?;
        let broken = |m: String| LoadError::Broken(m);
        match doc.get("version").map(|v| v.as_integer()) {
            None => return Err(broken("`version` is missing".into())),
            Some(Some(v)) if v == i64::from(VERSION) => {}
            Some(Some(v)) if v > i64::from(VERSION) => {
                return Err(LoadError::Newer(u32::try_from(v).unwrap_or(u32::MAX)));
            }
            Some(_) => return Err(broken(format!("`version` must be {VERSION}"))),
        }
        let str_of = |key: &str| -> Result<Option<String>, LoadError> {
            match doc.get(key) {
                None => Ok(None),
                Some(i) => i
                    .as_str()
                    .map(|s| Some(s.to_owned()))
                    .ok_or_else(|| LoadError::Broken(format!("`{key}` must be a string"))),
            }
        };
        let kind = str_of("kind")?
            .and_then(|k| Kind::parse(&k))
            .ok_or_else(|| broken("`kind` is missing or unknown".into()))?;
        let created = match doc.get("created") {
            Some(i) => match i.as_datetime() {
                Some(d) => d.to_string(),
                None => i.as_str().unwrap_or_default().to_owned(),
            },
            None => String::new(),
        };
        let mut icx = Icx::new(kind, &created, &str_of("app-version")?.unwrap_or_default());
        icx.created_by = str_of("created-by")?;
        icx.keyboard_layout = str_of("keyboard-layout")?;
        if doc.get("full").and_then(Item::as_bool) == Some(true) {
            let profile_order = match doc.get("profile-order") {
                None => Vec::new(),
                Some(i) => i
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .ok_or_else(|| broken("`profile-order` must be a list".into()))?,
            };
            let profile_sort = match str_of("profile-sort")?.as_deref() {
                None | Some("custom") => ProfileSort::Custom,
                Some("a-z") => ProfileSort::AZ,
                Some(s) => return Err(broken(format!("unknown `profile-sort` “{s}”"))),
            };
            icx.full = Some(Full {
                active_profile: str_of("active-profile")?,
                profile_order,
                profile_sort,
            });
        }
        for (key, item) in doc.iter() {
            match key {
                "version" | "kind" | "created" | "app-version" | "created-by"
                | "keyboard-layout" | "full" | "active-profile" | "profile-order"
                | "profile-sort" => {}
                "profiles" | "macros" => {
                    for (id, t) in tables(item, key)? {
                        icx.add_item(&format!("{key}/{id}.toml"), &format!("{key}.{id}"), t)?;
                    }
                }
                "presets" | "device-settings" => {
                    for (type_id, inner) in tables(item, key)? {
                        for (id, t) in tables_of(inner, &format!("{key}.{type_id}"))? {
                            icx.add_item(
                                &format!("{key}/{type_id}/{id}.toml"),
                                &format!("{key}.{type_id}.{id}"),
                                t,
                            )?;
                        }
                    }
                }
                "types" => {
                    for (type_id, t) in tables(item, key)? {
                        if !valid_id(type_id) {
                            return Err(broken(format!("types.{type_id}: not a type id")));
                        }
                        let drawing = t.get("drawing").and_then(Item::as_str).map(str::to_owned);
                        icx.types.insert(
                            type_id.to_owned(),
                            TypeDef {
                                text: file_text(t, &["drawing"]),
                                drawing,
                            },
                        );
                    }
                }
                "settings" => {
                    let t = item
                        .as_table_like()
                        .ok_or_else(|| broken("`settings` must be a table".into()))?;
                    let text = file_text(t, &[]);
                    crate::settings::Settings::parse(&text)
                        .map_err(|e| broken(format!("settings: {e}")))?;
                    icx.settings = Some(text);
                }
                "unreadable" => {
                    for (path, t) in tables(item, key)? {
                        let bytes = if let Some(s) = t.get("content").and_then(Item::as_str) {
                            s.as_bytes().to_vec()
                        } else if let Some(s) = t.get("content-base64").and_then(Item::as_str) {
                            base64_decode(s)
                                .ok_or_else(|| broken(format!("unreadable.{path}: bad base64")))?
                        } else {
                            return Err(broken(format!("unreadable.{path}: no content")));
                        };
                        if matches!(classify(path), PathKind::Ignored) || path.contains("..") {
                            return Err(broken(format!(
                                "unreadable.{path}: not a configuration file"
                            )));
                        }
                        icx.unreadable.insert(path.to_owned(), bytes);
                    }
                }
                other => return Err(broken(format!("unknown key `{other}`"))),
            }
        }
        Ok(icx)
    }

    fn add_item(
        &mut self,
        path: &str,
        at: &str,
        t: &dyn toml_edit::TableLike,
    ) -> Result<(), LoadError> {
        let PathKind::Item(item) = classify(path) else {
            return Err(LoadError::Broken(format!("{at}: not a valid id")));
        };
        let text = file_text(t, &[]);
        check_item(&item, &text).map_err(|e| match e {
            LoadError::Broken(m) => LoadError::Broken(format!("{at}: {m}")),
            other => other,
        })?;
        self.items.insert(path.to_owned(), text);
        Ok(())
    }

    /// Whether this is a full backup, which Restore can use.
    pub fn is_full(&self) -> bool {
        self.full.is_some()
    }
}

/// Loads an item text the way the service loads its file.
pub fn check_item(item: &ItemPath, text: &str) -> Result<(), LoadError> {
    match item {
        ItemPath::Settings => crate::settings::Settings::parse(text).map(|_| ()),
        ItemPath::Profile { .. } => crate::profile::Profile::parse(text).map(|_| ()),
        ItemPath::Preset { .. } => crate::preset::Preset::parse(text).map(|_| ()),
        ItemPath::Macro { .. } => crate::macros::Macro::parse(text).map(|_| ()),
        ItemPath::DeviceSettings(_) => {
            crate::device_settings::DeviceSettings::parse(text).map(|_| ())
        }
        ItemPath::Type { .. } => Ok(()),
    }
}

/// The table path of an item's section: `["presets", type, id]`.
fn section_keys(path: &str) -> Option<Vec<String>> {
    match classify(path) {
        PathKind::Item(ItemPath::Profile { id }) => Some(vec!["profiles".into(), id]),
        PathKind::Item(ItemPath::Macro { id }) => Some(vec!["macros".into(), id]),
        PathKind::Item(ItemPath::Preset { type_id, id }) => {
            Some(vec!["presets".into(), type_id, id])
        }
        PathKind::Item(ItemPath::DeviceSettings(SlotRef { type_id, slot })) => {
            Some(vec!["device-settings".into(), type_id, slot.to_string()])
        }
        _ => None,
    }
}

/// A file's keys as a section: without `version` and `skip`, every table placed after the
/// previous one, comments dropped.
fn section(text: &str, skip: &[&str]) -> Option<Table> {
    let doc: DocumentMut = text.parse().ok()?;
    let mut t = Table::new();
    for (k, v) in doc.iter() {
        if k == "version" || skip.contains(&k) {
            continue;
        }
        t.insert(k, clean(v.clone()));
    }
    Some(t)
}

fn clean(item: Item) -> Item {
    match item {
        Item::Table(t) => {
            let mut out = Table::new();
            out.set_implicit(true);
            for (k, v) in t.into_iter() {
                out.insert(&k, clean(v));
            }
            Item::Table(out)
        }
        Item::Value(mut v) => {
            v.decor_mut().clear();
            v.decor_mut().set_prefix(" ");
            Item::Value(v)
        }
        other => other,
    }
}

/// Puts `t` at `keys`, creating implicit tables on the way.
fn put<S: AsRef<str>>(root: &mut Table, keys: &[S], mut t: Table) {
    let mut at = root;
    for k in &keys[..keys.len() - 1] {
        let entry = at.entry(k.as_ref()).or_insert_with(|| {
            let mut t = Table::new();
            t.set_implicit(true);
            Item::Table(t)
        });
        at = entry.as_table_mut().expect("section paths are tables");
    }
    t.set_implicit(false);
    t.decor_mut().set_prefix("\n");
    let last = keys[keys.len() - 1].as_ref();
    at.insert(last, Item::Table(t));
}

/// A section back as a file text: `version` first, then its keys.
fn file_text(t: &dyn toml_edit::TableLike, skip: &[&str]) -> String {
    let mut doc = DocumentMut::new();
    doc.insert("version", toml_edit::value(i64::from(VERSION)));
    for (k, v) in t.iter() {
        if k == "version" || skip.contains(&k) {
            continue;
        }
        doc.insert(k, clean(v.clone()));
    }
    let mut text = doc.to_string();
    // A section's own sub-tables come back as `[a]`; keep them separated for reading.
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

fn tables<'a>(
    item: &'a Item,
    at: &str,
) -> Result<Vec<(&'a str, &'a dyn toml_edit::TableLike)>, LoadError> {
    let t = item
        .as_table_like()
        .ok_or_else(|| LoadError::Broken(format!("`{at}` must be a table")))?;
    tables_of(t, at)
}

fn tables_of<'a>(
    t: &'a dyn toml_edit::TableLike,
    at: &str,
) -> Result<Vec<(&'a str, &'a dyn toml_edit::TableLike)>, LoadError> {
    t.iter()
        .map(|(k, v)| {
            v.as_table_like()
                .map(|t| (k, t))
                .ok_or_else(|| LoadError::Broken(format!("{at}.{k} must be a table")))
        })
        .collect()
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(B64[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !clean.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks(4) {
        let mut n = 0u32;
        let mut pad = 0;
        for &c in chunk {
            let v = match c {
                b'=' => {
                    pad += 1;
                    0
                }
                _ if pad > 0 => return None,
                _ => B64.iter().position(|&x| x == c)? as u32,
            };
            n = (n << 6) | v;
        }
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        if pad > 2 {
            return None;
        }
        out.extend_from_slice(&bytes[..3 - pad]);
    }
    Some(out)
}

/// A moment, in the forms backups use (UTC: `offset` 0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// `2026-12-02T21:14:02+01:00`, for `created`.
    pub rfc3339: String,
    /// `2026-12-02-211402`, for file names.
    pub file: String,
}

/// `unix` seconds, shown at `offset` seconds east of UTC (the local time).
pub fn stamp(unix: i64, offset: i32) -> Stamp {
    let local = unix + i64::from(offset);
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let (hh, mm, ss) = (secs / 3600, secs / 60 % 60, secs % 60);
    let tz = if offset == 0 {
        "Z".to_owned()
    } else {
        let a = offset.unsigned_abs();
        format!(
            "{}{:02}:{:02}",
            if offset < 0 { '-' } else { '+' },
            a / 3600,
            a / 60 % 60
        )
    };
    Stamp {
        rfc3339: format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}{tz}"),
        file: format!("{y:04}-{m:02}-{d:02}-{hh:02}{mm:02}{ss:02}"),
    }
}

/// Days since 1970-01-01 to a proleptic Gregorian date (H. Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// "2026-12-02 20:14 UTC" from a `created` value: its date and time as written, marked UTC when
/// they are (`SPEC.md` §5.1 Import: backup and export times are UTC).
pub fn display_date(created: &str) -> String {
    let (date, rest) = created.split_once('T').unwrap_or((created, ""));
    let time: String = rest.chars().take(5).collect();
    let utc = if rest.ends_with('Z') { " UTC" } else { "" };
    if time.len() == 5 {
        format!("{date} {time}{utc}")
    } else {
        date.to_owned()
    }
}

/// A backup's file name (`SPEC.md` §5.1 Import, Backups): `before-import-<date>-<time>.icx`,
/// `before-update-<old>-<new>-<date>-<time>.icx`, never one that is `taken` (`-2`, `-3`…).
pub fn backup_name(
    kind: Kind,
    stamp: &Stamp,
    versions: Option<(&str, &str)>,
    taken: impl Fn(&str) -> bool,
) -> String {
    let middle = match (kind, versions) {
        (Kind::BeforeUpdate, Some((old, new))) => format!("{old}-{new}-"),
        _ => String::new(),
    };
    let base = format!("{}-{middle}{}", kind.as_str(), stamp.file);
    let mut name = format!("{base}.icx");
    let mut n = 2;
    while taken(&name) {
        name = format!("{base}-{n}.icx");
        n += 1;
    }
    name
}

/// Whether a file in `backups/` is one of the app's own backups, by its name: its kind and a key
/// that sorts it by date. Other files are never pruned.
pub fn backup_of(name: &str) -> Option<(Kind, String)> {
    let stem = name.strip_suffix(".icx")?;
    let (kind, rest) = [Kind::BeforeImport, Kind::BeforeRestore, Kind::BeforeUpdate]
        .into_iter()
        .find_map(|k| Some((k, stem.strip_prefix(k.as_str())?.strip_prefix('-')?)))?;
    let mut parts: Vec<&str> = rest.split('-').collect();
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    let mut copy = 1u32;
    if let Some(last) = parts.last()
        && !last.is_empty()
        && last.len() < 6
        && last.bytes().all(|b| b.is_ascii_digit())
    {
        copy = last.parse().ok()?;
        parts.pop();
    }
    if parts.len() < 4 {
        return None;
    }
    let stamp = &parts[parts.len() - 4..];
    if !(digits(stamp[0], 4) && digits(stamp[1], 2) && digits(stamp[2], 2) && digits(stamp[3], 6)) {
        return None;
    }
    let before = parts.len() - 4;
    let ok = match kind {
        Kind::BeforeUpdate => before >= 2,
        _ => before == 0,
    };
    ok.then(|| (kind, format!("{}{copy:05}", stamp.join(""))))
}

/// The backups to delete so each kind keeps its newest [`KEEP_BACKUPS`].
pub fn prune(names: &[String]) -> Vec<String> {
    let mut by_kind: BTreeMap<Kind, Vec<(String, &String)>> = BTreeMap::new();
    for n in names {
        if let Some((k, key)) = backup_of(n) {
            by_kind.entry(k).or_default().push((key, n));
        }
    }
    let mut out = Vec::new();
    for (_, mut list) in by_kind {
        list.sort_by(|a, b| b.cmp(a));
        out.extend(list.into_iter().skip(KEEP_BACKUPS).map(|(_, n)| n.clone()));
    }
    out.sort();
    out
}

/// What the Backups list says made a backup: "before importing friends.icx".
pub fn describe(kind: Kind, created_by: Option<&str>) -> String {
    let by = created_by.unwrap_or("").trim();
    match kind {
        Kind::Export => "export".into(),
        Kind::BeforeImport if by.is_empty() => "before an import".into(),
        Kind::BeforeImport => format!("before importing {by}"),
        Kind::BeforeRestore if by.is_empty() => "before a restore".into(),
        Kind::BeforeRestore => format!("before restoring a backup from {by}"),
        Kind::BeforeUpdate if by.is_empty() => "before an update".into(),
        Kind::BeforeUpdate => format!("before updating {by}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRESET: &str = "version = 1\nname = \"Action games\"\n\n[mappings.\"side12/KEY_1\"]\naction = \"key\"\nkeys = [\"KEY_LEFTCTRL\", \"KEY_C\"]\n";
    const PROFILE: &str =
        "version = 1\nname = \"Ember\" # comment\n\n[entries]\n\"razer-naga-trinity/1\" = \"p1\"\n";
    const MACRO: &str = "version = 1\nname = \"Dash\"\nsteps = [\n  { type = \"key-tap\", key = \"KEY_W\", hold-ms = 30, delay-ms = 50 },\n]\n";
    const DSET: &str = "version = 1\ndpi-stages = [800, 1800]\n";

    fn sample() -> Icx {
        let mut x = Icx::new(Kind::BeforeImport, "2026-11-28T14:03:00+01:00", "0.4.0");
        x.created_by = Some("friends.icx".into());
        x.keyboard_layout = Some("fr".into());
        x.full = Some(Full {
            active_profile: Some("8c1d".into()),
            profile_order: vec!["8c1d".into(), "2a77".into()],
            profile_sort: ProfileSort::Custom,
        });
        x.items
            .insert("presets/razer-naga-trinity/p1.toml".into(), PRESET.into());
        x.items.insert("profiles/8c1d.toml".into(), PROFILE.into());
        x.items.insert("macros/m1.toml".into(), MACRO.into());
        x.items.insert(
            "device-settings/razer-naga-trinity/1.toml".into(),
            DSET.into(),
        );
        x.types.insert(
            "usb-1234-5678".into(),
            TypeDef {
                text: "version = 1\nname = \"Pad\"\nkind = \"controller\"\ngeneric = true\n".into(),
                drawing: None,
            },
        );
        x.unreadable.insert(
            "presets/razer-naga-trinity/bad.toml".into(),
            b"name = [".to_vec(),
        );
        x.unreadable
            .insert("macros/bin.toml".into(), vec![0xff, 0x00, 0x41]);
        x
    }

    #[test]
    fn round_trip() {
        let x = sample();
        let text = x.to_text();
        assert!(
            text.starts_with("version = 1\nkind = \"before-import\"\n"),
            "{text}"
        );
        assert!(text.contains("[presets.razer-naga-trinity.p1]"), "{text}");
        assert!(
            text.contains("[presets.razer-naga-trinity.p1.mappings.\"side12/KEY_1\"]"),
            "{text}"
        );
        assert!(
            text.contains("[device-settings.razer-naga-trinity.1]"),
            "{text}"
        );
        assert!(text.contains("content-base64 = \"/wBB\""), "{text}");
        let back = Icx::parse(&text).unwrap();
        assert_eq!(back.kind, Kind::BeforeImport);
        assert_eq!(back.created, "2026-11-28T14:03:00+01:00");
        assert_eq!(back.full, x.full);
        assert_eq!(back.unreadable, x.unreadable);
        assert_eq!(back.keyboard_layout.as_deref(), Some("fr"));
        for (path, text) in &x.items {
            let got = &back.items[path];
            let item = match classify(path) {
                PathKind::Item(i) => i,
                _ => unreachable!(),
            };
            check_item(&item, got).unwrap();
            // Same values: both parse to the same item.
            match item {
                ItemPath::Preset { .. } => assert_eq!(
                    crate::preset::Preset::parse(got).unwrap(),
                    crate::preset::Preset::parse(text).unwrap()
                ),
                ItemPath::Profile { .. } => assert_eq!(
                    crate::profile::Profile::parse(got).unwrap(),
                    crate::profile::Profile::parse(text).unwrap()
                ),
                ItemPath::Macro { .. } => assert_eq!(
                    crate::macros::Macro::parse(got).unwrap(),
                    crate::macros::Macro::parse(text).unwrap()
                ),
                _ => assert_eq!(
                    crate::device_settings::DeviceSettings::parse(got).unwrap(),
                    crate::device_settings::DeviceSettings::parse(text).unwrap()
                ),
            }
        }
        assert_eq!(
            back.types["usb-1234-5678"].text,
            x.types["usb-1234-5678"].text
        );
    }

    #[test]
    fn newer_and_broken_files() {
        assert_eq!(
            Icx::parse("version = 2\nkind = \"export\"\nfuture = 1\n").unwrap_err(),
            LoadError::Newer(2)
        );
        for bad in [
            "kind = \"export\"\n",
            "version = 1\nkind = \"nope\"\n",
            "version = 1\nkind = \"export\"\nextra = 1\n",
            "version = 1\nkind = \"export\"\n[presets.t.p]\nname = \"x\"\ntypo = 1\n",
            "version = 1\nkind = \"export\"\n[profiles.\"bad id\"]\nname = \"x\"\n",
            "version = 1\nkind = \"export\"\n[unreadable.\"../etc/x.toml\"]\ncontent = \"\"\n",
        ] {
            assert!(
                matches!(Icx::parse(bad), Err(LoadError::Broken(_))),
                "{bad}"
            );
        }
        let LoadError::Broken(e) =
            Icx::parse("version = 1\nkind = \"export\"\n[presets.t.p]\nname = \"x\"\ntypo = 1\n")
                .unwrap_err()
        else {
            panic!()
        };
        assert!(e.starts_with("presets.t.p: "), "{e}");
    }

    #[test]
    fn base64() {
        for s in [
            &b""[..],
            b"f",
            b"fo",
            b"foo",
            b"foob",
            b"fooba",
            b"foobar",
            &[0xff, 0, 1],
        ] {
            assert_eq!(base64_decode(&base64_encode(s)).unwrap(), s);
        }
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert!(base64_decode("Zm8").is_none());
        assert!(base64_decode("Z=m8").is_none());
    }

    #[test]
    fn stamps() {
        // 2026-12-02 20:14:02 UTC.
        let t = 1_796_242_442;
        assert_eq!(
            stamp(t, 3600),
            Stamp {
                rfc3339: "2026-12-02T21:14:02+01:00".into(),
                file: "2026-12-02-211402".into()
            }
        );
        assert_eq!(stamp(t, 0).rfc3339, "2026-12-02T20:14:02Z");
        assert_eq!(
            stamp(0, -5 * 3600 - 1800).rfc3339,
            "1969-12-31T18:30:00-05:30"
        );
        assert_eq!(
            display_date("2026-12-02T21:14:02+01:00"),
            "2026-12-02 21:14"
        );
        assert_eq!(display_date("2026-12-02T20:14:02Z"), "2026-12-02 20:14 UTC");
    }

    #[test]
    fn backup_names_and_pruning() {
        let s = stamp(1_796_242_442, 3600);
        assert_eq!(
            backup_name(Kind::BeforeImport, &s, None, |_| false),
            "before-import-2026-12-02-211402.icx"
        );
        assert_eq!(
            backup_name(Kind::BeforeImport, &s, None, |n| n
                == "before-import-2026-12-02-211402.icx"),
            "before-import-2026-12-02-211402-2.icx"
        );
        assert_eq!(
            backup_name(Kind::BeforeUpdate, &s, Some(("0.3.1", "0.4.0")), |_| false),
            "before-update-0.3.1-0.4.0-2026-12-02-211402.icx"
        );
        assert_eq!(
            backup_of("before-update-0.3.1-0.4.0-2026-12-02-211402.icx").map(|b| b.0),
            Some(Kind::BeforeUpdate)
        );
        for not in [
            "friends.icx",
            "before-import-2026-12-02.icx",
            "before-import-x-2026-12-02-211402.icx",
            "before-update-2026-12-02-211402.icx",
            "before-import-2026-12-02-211402.toml",
        ] {
            assert_eq!(backup_of(not), None, "{not}");
        }
        let mut names: Vec<String> = (0..12)
            .map(|i| format!("before-import-2026-12-{:02}-100000.icx", i + 1))
            .collect();
        names.push("before-import-2026-12-12-100000-2.icx".into());
        names.push("before-restore-2026-01-01-000000.icx".into());
        names.push("mine.icx".into());
        assert_eq!(
            prune(&names),
            [
                "before-import-2026-12-01-100000.icx",
                "before-import-2026-12-02-100000.icx",
                "before-import-2026-12-03-100000.icx"
            ]
        );
        assert_eq!(
            describe(Kind::BeforeImport, Some("friends.icx")),
            "before importing friends.icx"
        );
    }
}
