//! What an export carries and how an import merges into the configuration (`SPEC.md` §5.1
//! Export and import; ADR 0022: the rules live here, the GUI previews them and sends the result).
//!
//! - **Dependencies** ([`needs`], [`needed`]): a profile needs the presets of its entries; a
//!   preset or a slot's Global buttons need their macros and the presets their *this device's
//!   preset* actions and cycle lists name. *Profile* actions don't count.
//! - **Import** ([`rows`], [`effective`], [`resolve`], [`build`]): each item of the file, its
//!   conflict with a local item (same id, else same name; for device settings, a slot that
//!   already has settings), the user's choice, the final ids and names, then the items to write
//!   with their references redirected, missing targets reset, and key codes moved to the
//!   importer's layout when asked.
//!
//! Pure: the caller passes the configuration it has and the file's items, and gets whole items
//! back.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ic_codes::{Code, EventType, InputId};

use crate::config::Config;
use crate::device_settings::DeviceSettings;
use crate::icx::Icx;
use crate::ids::{ItemPath, PathKind, SlotRef, classify};
use crate::macros::{Macro, StepAction};
use crate::mapping::{Action, Mapping, Mappings, PresetAction, PresetTarget, ProfileAction};
use crate::names::{NameKind, display_name, generate, same_name};
use crate::preset::Preset;
use crate::profile::{Entry, Profile};

/// An item an export or an import carries.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    Profile(String),
    Preset { type_id: String, id: String },
    Macro(String),
    DeviceSettings(SlotRef),
}

impl Key {
    pub fn item(&self) -> ItemPath {
        match self {
            Key::Profile(id) => ItemPath::Profile { id: id.clone() },
            Key::Preset { type_id, id } => ItemPath::Preset {
                type_id: type_id.clone(),
                id: id.clone(),
            },
            Key::Macro(id) => ItemPath::Macro { id: id.clone() },
            Key::DeviceSettings(s) => ItemPath::DeviceSettings(s.clone()),
        }
    }

    pub fn path(&self) -> String {
        self.item().path()
    }

    pub fn from_path(path: &str) -> Option<Key> {
        match classify(path) {
            PathKind::Item(ItemPath::Profile { id }) => Some(Key::Profile(id)),
            PathKind::Item(ItemPath::Preset { type_id, id }) => Some(Key::Preset { type_id, id }),
            PathKind::Item(ItemPath::Macro { id }) => Some(Key::Macro(id)),
            PathKind::Item(ItemPath::DeviceSettings(s)) => Some(Key::DeviceSettings(s)),
            _ => None,
        }
    }

    /// The type an item belongs to: a preset's, a slot's.
    pub fn type_id(&self) -> Option<&str> {
        match self {
            Key::Preset { type_id, .. } => Some(type_id),
            Key::DeviceSettings(s) => Some(&s.type_id),
            _ => None,
        }
    }

    fn name_kind(&self) -> Option<NameKind> {
        match self {
            Key::Profile(_) => Some(NameKind::Profile),
            Key::Preset { .. } => Some(NameKind::Preset),
            Key::Macro(_) => Some(NameKind::Macro),
            Key::DeviceSettings(_) => None,
        }
    }

    /// Items whose names must differ: profiles, the presets of one type, macros.
    fn scope(&self) -> (u8, &str) {
        match self {
            Key::Profile(_) => (0, ""),
            Key::Preset { type_id, .. } => (1, type_id),
            Key::Macro(_) => (2, ""),
            Key::DeviceSettings(s) => (3, &s.type_id),
        }
    }
}

/// An item's name in `config`, as the GUI shows it; `None` when it isn't there.
pub fn name_of(config: &Config, key: &Key) -> Option<String> {
    Some(match key {
        Key::Profile(id) => display_name(&config.profiles.get(id)?.name, NameKind::Profile),
        Key::Preset { type_id, id } => {
            display_name(&config.preset(type_id, id)?.name, NameKind::Preset)
        }
        Key::Macro(id) => display_name(&config.macros.get(id)?.name, NameKind::Macro),
        Key::DeviceSettings(s) => {
            let d = config.device_settings.get(s)?;
            d.name.clone().unwrap_or_else(|| s.to_string())
        }
    })
}

/// Every item of `config`, profiles first, then presets by type, macros, device settings.
pub fn keys(config: &Config) -> Vec<Key> {
    let mut out: Vec<Key> = config
        .profiles
        .keys()
        .map(|id| Key::Profile(id.clone()))
        .collect();
    for (type_id, presets) in &config.presets {
        out.extend(presets.keys().map(|id| Key::Preset {
            type_id: type_id.clone(),
            id: id.clone(),
        }));
    }
    out.extend(config.macros.keys().map(|id| Key::Macro(id.clone())));
    out.extend(
        config
            .device_settings
            .keys()
            .map(|s| Key::DeviceSettings(s.clone())),
    );
    out
}

fn mapping_needs(config: &Config, type_id: &str, mappings: &Mappings, out: &mut Vec<Key>) {
    let preset = |id: &str, out: &mut Vec<Key>| {
        if config.preset(type_id, id).is_some() {
            out.push(Key::Preset {
                type_id: type_id.to_owned(),
                id: id.to_owned(),
            });
        }
    };
    for m in mappings.values() {
        match &m.action {
            Action::Macro(id) if config.macros.contains_key(id) => out.push(Key::Macro(id.clone())),
            Action::Preset(PresetAction::Fixed(PresetTarget::Preset(id))) => preset(id, out),
            Action::Preset(PresetAction::Cycle(list)) => {
                for t in list {
                    if let PresetTarget::Preset(id) = t {
                        preset(id, out);
                    }
                }
            }
            _ => {}
        }
    }
}

/// What `key` needs that `config` has (`SPEC.md` §5.1 Export).
pub fn needs(config: &Config, key: &Key) -> Vec<Key> {
    let mut out = Vec::new();
    match key {
        Key::Profile(id) => {
            if let Some(p) = config.profiles.get(id) {
                for (slot, e) in &p.entries {
                    if let Entry::Preset(pid) = e
                        && config.preset(&slot.type_id, pid).is_some()
                    {
                        out.push(Key::Preset {
                            type_id: slot.type_id.clone(),
                            id: pid.clone(),
                        });
                    }
                }
            }
        }
        Key::Preset { type_id, id } => {
            if let Some(p) = config.preset(type_id, id) {
                mapping_needs(config, type_id, &p.mappings, &mut out);
            }
        }
        Key::DeviceSettings(s) => {
            if let Some(d) = config.device_settings.get(s) {
                mapping_needs(config, &s.type_id, &d.global_buttons, &mut out);
            }
        }
        Key::Macro(_) => {}
    }
    out.retain(|k| k != key);
    out.dedup();
    out
}

/// The items `checked` items need, directly or not, that aren't checked themselves, each with
/// the item that needs it ("needed by X").
pub fn needed(config: &Config, checked: &BTreeSet<Key>) -> BTreeMap<Key, Key> {
    let mut out = BTreeMap::new();
    let mut queue: Vec<Key> = checked.iter().cloned().collect();
    let mut seen: BTreeSet<Key> = checked.clone();
    while !queue.is_empty() {
        let mut next = Vec::new();
        for k in &queue {
            for n in needs(config, k) {
                if seen.insert(n.clone()) {
                    out.insert(n.clone(), k.clone());
                    next.push(n);
                }
            }
        }
        queue = next;
    }
    out
}

/// The file's items as a configuration. [`Icx::parse`] already checked each one.
pub fn config_of(icx: &Icx) -> Config {
    let mut c = Config::default();
    for (path, text) in &icx.items {
        match classify(path) {
            PathKind::Item(ItemPath::Profile { id }) => {
                if let Ok(p) = Profile::parse(text) {
                    c.profiles.insert(id, p.item);
                }
            }
            PathKind::Item(ItemPath::Preset { type_id, id }) => {
                if let Ok(p) = Preset::parse(text) {
                    c.presets.entry(type_id).or_default().insert(id, p.item);
                }
            }
            PathKind::Item(ItemPath::Macro { id }) => {
                if let Ok(m) = Macro::parse(text) {
                    c.macros.insert(id, Arc::new(m.item));
                }
            }
            PathKind::Item(ItemPath::DeviceSettings(s)) => {
                if let Ok(d) = DeviceSettings::parse(text) {
                    c.device_settings.insert(s, d.item);
                }
            }
            _ => {}
        }
    }
    c
}

/// The file contains key actions or macro key steps: the keyboard layout check applies
/// (`SPEC.md` §5.1 Import).
pub fn has_keys(config: &Config) -> bool {
    let in_maps = |m: &Mappings| m.values().any(|m| matches!(m.action, Action::Key(_)));
    config
        .presets
        .values()
        .flat_map(|p| p.values())
        .any(|p| in_maps(&p.mappings))
        || config
            .device_settings
            .values()
            .any(|d| in_maps(&d.global_buttons))
        || config.macros.values().any(|m| {
            m.steps.iter().any(|s| {
                matches!(
                    s.action,
                    StepAction::KeyDown(_) | StepAction::KeyUp(_) | StepAction::KeyTap { .. }
                )
            })
        })
}

/// How an imported item meets the local configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conflict {
    /// "Same item (from an earlier import)": the same id, even if renamed on either side.
    /// `local_name` is `None` when the local file can't be read.
    SameId { local_name: Option<String> },
    /// "Different item with the same name".
    SameName {
        local_id: String,
        local_name: String,
    },
    /// The slot already has device settings (any non-default setting).
    DeviceSettings,
}

/// One item of the file, as the import list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: Key,
    pub name: String,
    pub conflict: Option<Conflict>,
}

impl Row {
    /// The local item a conflict is with.
    fn local_key(&self) -> Option<Key> {
        match &self.conflict {
            Some(Conflict::SameId { .. }) | Some(Conflict::DeviceSettings) => {
                Some(self.key.clone())
            }
            Some(Conflict::SameName { local_id, .. }) => Some(match &self.key {
                Key::Profile(_) => Key::Profile(local_id.clone()),
                Key::Preset { type_id, .. } => Key::Preset {
                    type_id: type_id.clone(),
                    id: local_id.clone(),
                },
                Key::Macro(_) => Key::Macro(local_id.clone()),
                Key::DeviceSettings(s) => Key::DeviceSettings(s.clone()),
            }),
            None => None,
        }
    }

    /// The choices offered: device settings only *Overwrite* and *Skip*.
    pub fn choices(&self) -> &'static [Choice] {
        match self.conflict {
            None => &[Choice::Import, Choice::Skip],
            Some(Conflict::DeviceSettings) => &[Choice::Overwrite, Choice::Skip],
            Some(_) => &[Choice::Overwrite, Choice::KeepBoth, Choice::Skip],
        }
    }

    /// The choice when the dialog opens: new items are imported, conflicts kept as copies,
    /// device settings that would replace the slot's own skipped.
    pub fn default_choice(&self) -> Choice {
        match self.conflict {
            None => Choice::Import,
            Some(Conflict::DeviceSettings) => Choice::Skip,
            Some(_) => Choice::KeepBoth,
        }
    }

    /// What *Check all* picks: a skipped row's default when it isn't Skip, else its first
    /// choice.
    pub fn checked_choice(&self) -> Choice {
        match self.default_choice() {
            Choice::Skip => self.choices()[0],
            c => c,
        }
    }
}

/// What to do with an item of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Choice {
    /// Not imported. For a conflict, references to it are redirected to the local item.
    Skip,
    /// No conflict: imported with its id and name.
    Import,
    /// Replaces the local item's content, keeping its id.
    Overwrite,
    /// A new id and the name "Name (copy)".
    KeepBoth,
}

/// The local configuration as the import sees it: the items, and every item file that exists,
/// readable or not.
#[derive(Clone, Copy, Debug)]
pub struct Local<'a> {
    pub config: &'a Config,
    pub paths: &'a BTreeSet<String>,
}

impl Local<'_> {
    fn has(&self, key: &Key) -> bool {
        self.paths.contains(&key.path())
    }

    fn names(&self, scope: (u8, &str)) -> Vec<(Key, String)> {
        let c = self.config;
        match scope {
            (0, _) => c
                .profiles
                .iter()
                .map(|(id, p)| (Key::Profile(id.clone()), p.name.clone()))
                .collect(),
            (1, t) => c
                .presets
                .get(t)
                .into_iter()
                .flatten()
                .map(|(id, p)| {
                    (
                        Key::Preset {
                            type_id: t.to_owned(),
                            id: id.clone(),
                        },
                        p.name.clone(),
                    )
                })
                .collect(),
            (2, _) => c
                .macros
                .iter()
                .map(|(id, m)| (Key::Macro(id.clone()), m.name.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// The import list: every item of the file with its conflict, profiles first, then presets by
/// type, macros, device settings (`SPEC.md` §5.1 Import: "Conflict = same id or same name").
pub fn rows(local: &Local, incoming: &Config) -> Vec<Row> {
    keys(incoming)
        .into_iter()
        .map(|key| {
            let name = name_of(incoming, &key).unwrap_or_default();
            let conflict = if let Key::DeviceSettings(s) = &key {
                // A settings file exists only while the slot has a non-default setting
                // (`SPEC.md` §6.5); a broken one counts too.
                let set = local.has(&key)
                    && local
                        .config
                        .device_settings
                        .get(s)
                        .is_none_or(|d| !d.is_default());
                set.then_some(Conflict::DeviceSettings)
            } else if local.has(&key) {
                Some(Conflict::SameId {
                    local_name: name_of(local.config, &key),
                })
            } else {
                let raw = raw_name(incoming, &key);
                local
                    .names(key.scope())
                    .into_iter()
                    .find(|(_, n)| same_name(n, &raw))
                    .map(|(k, n)| Conflict::SameName {
                        local_id: id_of(&k).to_owned(),
                        local_name: n,
                    })
            };
            Row {
                key,
                name,
                conflict,
            }
        })
        .collect()
}

fn raw_name(config: &Config, key: &Key) -> String {
    match key {
        Key::Profile(id) => config.profiles.get(id).map(|p| p.name.clone()),
        Key::Preset { type_id, id } => config.preset(type_id, id).map(|p| p.name.clone()),
        Key::Macro(id) => config.macros.get(id).map(|m| m.name.clone()),
        Key::DeviceSettings(_) => None,
    }
    .unwrap_or_default()
}

fn id_of(key: &Key) -> &str {
    match key {
        Key::Profile(id) | Key::Macro(id) | Key::Preset { id, .. } => id,
        Key::DeviceSettings(_) => "",
    }
}

/// The choices in force, and what needs what.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Effective {
    pub choice: BTreeMap<Key, Choice>,
    /// An item that an imported item needs, and that item ("needed by X").
    pub needed_by: BTreeMap<Key, Key>,
}

impl Effective {
    pub fn get(&self, key: &Key) -> Choice {
        self.choice.get(key).copied().unwrap_or(Choice::Skip)
    }

    /// The row's checkbox is locked: an imported item needs it and it has no local item to
    /// stand in for it (`SPEC.md` §5.1 Import, Dependencies).
    pub fn locked(&self, row: &Row) -> bool {
        self.needed_by.contains_key(&row.key) && row.conflict.is_none()
    }
}

/// The user's choices, with the dependency rule applied: an item an imported item needs is
/// imported too, unless a local item stands in for it (a conflict skipped: references are
/// redirected to the local item, so no imported item points at nothing).
pub fn effective(incoming: &Config, rows: &[Row], choices: &BTreeMap<Key, Choice>) -> Effective {
    let by_key: BTreeMap<&Key, &Row> = rows.iter().map(|r| (&r.key, r)).collect();
    let mut choice: BTreeMap<Key, Choice> = rows
        .iter()
        .map(|r| {
            let c = choices
                .get(&r.key)
                .copied()
                .unwrap_or_else(|| r.default_choice());
            let c = if r.choices().contains(&c) {
                c
            } else {
                r.default_choice()
            };
            (r.key.clone(), c)
        })
        .collect();
    let mut needed_by = BTreeMap::new();
    loop {
        let imported: BTreeSet<Key> = choice
            .iter()
            .filter(|(_, c)| **c != Choice::Skip)
            .map(|(k, _)| k.clone())
            .collect();
        let mut changed = false;
        needed_by.clear();
        for k in &imported {
            for n in needs(incoming, k) {
                needed_by.entry(n.clone()).or_insert_with(|| k.clone());
                if let Some(r) = by_key.get(&n)
                    && r.conflict.is_none()
                    && choice.get(&n) == Some(&Choice::Skip)
                {
                    choice.insert(n, Choice::Import);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    Effective { choice, needed_by }
}

/// An imported item's final id and name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// Its id here (for device settings, the slot is the id).
    pub key: Key,
    pub name: String,
    /// *Overwrite* kept the local name because the imported one is taken: the name that is.
    pub name_taken: Option<String>,
}

/// Where each item of the file ends up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolution {
    /// The items imported, by their key in the file.
    pub targets: BTreeMap<Key, Target>,
    /// Skipped conflicts: the local item that stands in for them.
    pub stand_ins: BTreeMap<Key, Key>,
}

impl Resolution {
    /// Where a reference to `key` (as the file names it) points after the import: the imported
    /// item, the local item standing in for a skipped one, or a local item with that id; `None`
    /// when there's nothing (a missing target).
    pub fn redirect(&self, local: &Local, key: &Key) -> Option<Key> {
        if let Some(t) = self.targets.get(key) {
            return Some(t.key.clone());
        }
        if let Some(k) = self.stand_ins.get(key) {
            return Some(k.clone());
        }
        local.has(key).then(|| key.clone())
    }
}

/// Final ids and names (`SPEC.md` §5.1 Import): *Overwrite* keeps the local id and takes the
/// imported name unless another item has it; *Keep both* takes a new id from `new_id` and
/// "Name (copy)"; a new item keeps its id and name.
pub fn resolve(
    local: &Local,
    incoming: &Config,
    rows: &[Row],
    eff: &Effective,
    new_id: &mut dyn FnMut() -> String,
) -> Resolution {
    let mut res = Resolution::default();
    // Names in use per scope after the import, as (key here, name).
    let mut names: BTreeMap<(u8, String), Vec<(Key, String)>> = BTreeMap::new();
    let taken = |list: &[(Key, String)], name: &str, except: Option<&Key>| {
        list.iter()
            .any(|(k, n)| Some(k) != except && same_name(n, name))
    };
    let order = [Choice::Overwrite, Choice::Import, Choice::KeepBoth];
    for pass in order {
        for r in rows.iter().filter(|r| eff.get(&r.key) == pass) {
            let raw = raw_name(incoming, &r.key);
            let scope = r.key.scope();
            let list = names
                .entry((scope.0, scope.1.to_owned()))
                .or_insert_with(|| local.names(scope));
            let target = match pass {
                Choice::Overwrite => {
                    let here = r.local_key().unwrap_or_else(|| r.key.clone());
                    let local_name = list
                        .iter()
                        .find(|(k, _)| *k == here)
                        .map(|(_, n)| n.clone());
                    let (name, name_taken) = match (r.key.name_kind(), local_name) {
                        (None, _) => (r.name.clone(), None),
                        (Some(_), _) if !taken(list, &raw, Some(&here)) => (raw.clone(), None),
                        (Some(_), Some(n)) => (n, Some(raw.trim().to_owned())),
                        (Some(_), None) => (raw.clone(), None),
                    };
                    list.retain(|(k, _)| *k != here);
                    list.push((here.clone(), name.clone()));
                    Target {
                        key: here,
                        name,
                        name_taken,
                    }
                }
                Choice::Import => {
                    let name = if r.key.name_kind().is_some() && taken(list, &raw, None) {
                        generate(&raw, Some("copy"), |n| taken(list, n, None))
                    } else {
                        raw.clone()
                    };
                    list.push((r.key.clone(), name.clone()));
                    Target {
                        key: r.key.clone(),
                        name,
                        name_taken: None,
                    }
                }
                _ => {
                    let name = generate(&raw, Some("copy"), |n| taken(list, n, None));
                    let id = new_id();
                    let key = match &r.key {
                        Key::Profile(_) => Key::Profile(id),
                        Key::Preset { type_id, .. } => Key::Preset {
                            type_id: type_id.clone(),
                            id,
                        },
                        Key::Macro(_) => Key::Macro(id),
                        Key::DeviceSettings(s) => Key::DeviceSettings(s.clone()),
                    };
                    list.push((key.clone(), name.clone()));
                    Target {
                        key,
                        name,
                        name_taken: None,
                    }
                }
            };
            res.targets.insert(r.key.clone(), target);
        }
    }
    for r in rows {
        if eff.get(&r.key) == Choice::Skip
            && let Some(k) = r.local_key()
        {
            res.stand_ins.insert(r.key.clone(), k);
        }
    }
    res
}

/// A button whose target is neither in the file nor here: reset to *Default* (`SPEC.md` §5.1
/// Import, Missing targets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reset {
    /// The imported item it is on, by its key here.
    pub place: Key,
    pub input: InputId,
    /// What it pointed at, as the file names it: "Profile “Celeste B-sides”".
    pub target: String,
}

/// What an import writes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// Each item to write: its key here and its new text.
    pub writes: Vec<(Key, String)>,
    /// Imported profiles that are new here, in list order: they go at the end of a custom
    /// profile order.
    pub new_profiles: Vec<String>,
    pub reset: Vec<Reset>,
    /// With *Keep the same characters*: keys whose character the importer's layout doesn't
    /// have; they keep their physical key.
    pub unmatched: BTreeSet<Code>,
}

/// The layout question's answer (`SPEC.md` §5.1 Import, Keyboard layout check).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyMove {
    /// Exporter's key → importer's key typing the same character.
    pub map: BTreeMap<Code, Code>,
    /// Keys whose character the importer's layout doesn't type.
    pub missing: BTreeSet<Code>,
}

/// *Keep the same characters*: for each key that types a character in the exporter's layout
/// (`from`, evdev code → character), the importer's key typing the same one (`to`). Keys that
/// type the same character in both stay.
pub fn key_move(from: &BTreeMap<u16, String>, to: &BTreeMap<u16, String>) -> KeyMove {
    let mut out = KeyMove::default();
    for (&code, ch) in from {
        if to.get(&code) == Some(ch) {
            continue;
        }
        let k = Code::new(EventType::Key, code);
        match to.iter().find(|(_, c)| *c == ch) {
            Some((&there, _)) => {
                out.map.insert(k, Code::new(EventType::Key, there));
            }
            None => {
                out.missing.insert(k);
            }
        }
    }
    out
}

/// The items to write for an import whose choices are `eff` and targets `res`.
pub fn build(
    local: &Local,
    local_texts: &BTreeMap<String, String>,
    incoming: &Config,
    rows: &[Row],
    eff: &Effective,
    res: &Resolution,
    keys_moved: Option<&KeyMove>,
) -> Outcome {
    let mut out = Outcome::default();
    let profile_name = |id: &str| {
        incoming
            .profiles
            .get(id)
            .or_else(|| local.config.profiles.get(id))
            .map_or_else(|| id.to_owned(), |p| p.name.clone())
    };
    let preset_name = |t: &str, id: &str| {
        incoming
            .preset(t, id)
            .or_else(|| local.config.preset(t, id))
            .map_or_else(|| id.to_owned(), |p| p.name.clone())
    };
    let macro_name = |id: &str| {
        incoming
            .macros
            .get(id)
            .or_else(|| local.config.macros.get(id))
            .map_or_else(|| id.to_owned(), |m| m.name.clone())
    };
    let id_here = |k: Key| res.redirect(local, &k).map(|k| id_of(&k).to_owned());
    let fix = |place: &Key, type_id: &str, maps: &Mappings, out: &mut Outcome| -> Mappings {
        let mut new = Mappings::new();
        for (input, m) in maps {
            let mut m: Mapping = m.clone();
            let mut lost: Option<String> = None;
            match &mut m.action {
                Action::Macro(id) => match id_here(Key::Macro(id.clone())) {
                    Some(here) => *id = here,
                    None => lost = Some(format!("Macro “{}”", macro_name(id))),
                },
                Action::Profile(ProfileAction::Fixed(id)) => {
                    match id_here(Key::Profile(id.clone())) {
                        Some(here) => *id = here,
                        None => lost = Some(format!("Profile “{}”", profile_name(id))),
                    }
                }
                Action::Profile(ProfileAction::Cycle(list)) => {
                    *list = list
                        .iter()
                        .filter_map(|id| id_here(Key::Profile(id.clone())))
                        .collect();
                }
                Action::Preset(PresetAction::Fixed(PresetTarget::Preset(id))) => {
                    let k = Key::Preset {
                        type_id: type_id.to_owned(),
                        id: id.clone(),
                    };
                    match id_here(k) {
                        Some(here) => *id = here,
                        None => lost = Some(format!("Preset “{}”", preset_name(type_id, id))),
                    }
                }
                Action::Preset(PresetAction::Cycle(list)) => {
                    *list = list
                        .iter()
                        .filter_map(|t| match t {
                            PresetTarget::Preset(id) => id_here(Key::Preset {
                                type_id: type_id.to_owned(),
                                id: id.clone(),
                            })
                            .map(PresetTarget::Preset),
                            other => Some(other.clone()),
                        })
                        .collect();
                }
                Action::Key(codes) => {
                    if let Some(mv) = keys_moved {
                        for c in codes.iter_mut() {
                            if let Some(n) = mv.map.get(c) {
                                *c = *n;
                            } else if mv.missing.contains(c) {
                                out.unmatched.insert(*c);
                            }
                        }
                    }
                }
                _ => {}
            }
            if let Some(target) = lost {
                out.reset.push(Reset {
                    place: place.clone(),
                    input: input.clone(),
                    target,
                });
                // Back to Default: the mapping goes (`SPEC.md` §5.2 Default action).
                continue;
            }
            new.insert(input.clone(), m);
        }
        new
    };
    for r in rows {
        let Some(target) = res.targets.get(&r.key) else {
            continue;
        };
        if eff.get(&r.key) == Choice::Skip {
            continue;
        }
        let here = target.key.clone();
        let existing = (eff.get(&r.key) == Choice::Overwrite)
            .then(|| local_texts.get(&here.path()).map(String::as_str))
            .flatten();
        let text = match &r.key {
            Key::Profile(id) => {
                let Some(p) = incoming.profiles.get(id) else {
                    continue;
                };
                let mut p = p.clone();
                p.name = target.name.clone();
                for (slot, e) in p.entries.iter_mut() {
                    if let Entry::Preset(pid) = e
                        && let Some(h) = id_here(Key::Preset {
                            type_id: slot.type_id.clone(),
                            id: pid.clone(),
                        })
                    {
                        *pid = h;
                    }
                }
                if eff.get(&r.key) != Choice::Overwrite {
                    out.new_profiles.push(id_of(&here).to_owned());
                }
                p.to_toml(existing)
            }
            Key::Preset { type_id, id } => {
                let Some(p) = incoming.preset(type_id, id) else {
                    continue;
                };
                let mut p = p.clone();
                p.name = target.name.clone();
                p.mappings = fix(&here, type_id, &p.mappings, &mut out);
                p.to_toml(existing)
            }
            Key::Macro(id) => {
                let Some(m) = incoming.macros.get(id) else {
                    continue;
                };
                let mut m: Macro = (**m).clone();
                m.name = target.name.clone();
                if let Some(mv) = keys_moved {
                    for s in &mut m.steps {
                        let c = match &mut s.action {
                            StepAction::KeyDown(c)
                            | StepAction::KeyUp(c)
                            | StepAction::KeyTap { key: c, .. } => c,
                            _ => continue,
                        };
                        if let Some(n) = mv.map.get(c) {
                            *c = *n;
                        } else if mv.missing.contains(c) {
                            out.unmatched.insert(*c);
                        }
                    }
                }
                m.to_toml(existing)
            }
            Key::DeviceSettings(s) => {
                let Some(d) = incoming.device_settings.get(s) else {
                    continue;
                };
                let mut d = d.clone();
                d.global_buttons = fix(&here, &s.type_id, &d.global_buttons, &mut out);
                d.to_toml(existing)
            }
        };
        out.writes.push((here, text));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAGA: &str = "razer-naga-trinity";

    fn preset(name: &str, maps: &[(&str, Action)]) -> Preset {
        let mut p = Preset::new(name);
        for (i, a) in maps {
            p.mappings.insert(
                InputId::parse(i).unwrap(),
                Mapping {
                    action: a.clone(),
                    ..Mapping::default()
                },
            );
        }
        p
    }

    fn profile(name: &str, entries: &[(&str, &str)]) -> Profile {
        let mut p = Profile::new(name);
        for (s, id) in entries {
            p.entries
                .insert(SlotRef::parse(s).unwrap(), Entry::Preset((*id).into()));
        }
        p
    }

    fn pk(id: &str) -> Key {
        Key::Preset {
            type_id: NAGA.into(),
            id: id.into(),
        }
    }

    /// A friend's file: profile "Hades" (needs preset "Souls", which needs macro "Roll"), a
    /// preset "Action games", a macro "Interact".
    fn incoming() -> Config {
        let mut c = Config::default();
        c.profiles.insert(
            "hades".into(),
            profile("Hades", &[("razer-naga-trinity/1", "souls")]),
        );
        c.presets.entry(NAGA.into()).or_default().extend([
            (
                "souls".to_owned(),
                preset(
                    "Souls",
                    &[
                        ("side12/KEY_1", Action::Macro("roll".into())),
                        (
                            "side12/KEY_2",
                            Action::Profile(ProfileAction::Fixed("celeste-b".into())),
                        ),
                        (
                            "side12/KEY_3",
                            Action::Key(vec![
                                Code::from_name("KEY_LEFTCTRL").unwrap(),
                                Code::from_name("KEY_Z").unwrap(),
                            ]),
                        ),
                        (
                            "side12/KEY_4",
                            Action::Preset(PresetAction::Cycle(vec![
                                PresetTarget::Preset("action".into()),
                                PresetTarget::Preset("gone".into()),
                                PresetTarget::NoPreset,
                            ])),
                        ),
                    ],
                ),
            ),
            ("action".to_owned(), preset("Action games", &[])),
        ]);
        c.macros.insert("roll".into(), Arc::new(Macro::new("Roll")));
        c.macros
            .insert("interact".into(), Arc::new(Macro::new("Interact")));
        let d = DeviceSettings {
            name: Some("Couch".into()),
            ..DeviceSettings::default()
        };
        c.device_settings.insert(SlotRef::new(NAGA, 1), d);
        c
    }

    /// Mine: "Hades" from an earlier import (renamed "Hades 1"), my own "Action games", my
    /// "Interact" with a different id, and settings for the Naga's slot.
    fn mine() -> (Config, BTreeSet<String>) {
        let mut c = Config::default();
        c.profiles.insert("hades".into(), profile("Hades 1", &[]));
        c.profiles.insert("mine".into(), profile("Mine", &[]));
        c.presets
            .entry(NAGA.into())
            .or_default()
            .insert("my-action".into(), preset("action GAMES", &[]));
        c.macros
            .insert("my-interact".into(), Arc::new(Macro::new("Interact")));
        let d = DeviceSettings {
            dpi_stages: Some(vec![800]),
            ..DeviceSettings::default()
        };
        c.device_settings.insert(SlotRef::new(NAGA, 1), d);
        let paths = keys(&c).iter().map(Key::path).collect();
        (c, paths)
    }

    #[test]
    fn export_dependencies() {
        let c = incoming();
        assert_eq!(needs(&c, &Key::Profile("hades".into())), [pk("souls")]);
        let got = needed(&c, &BTreeSet::from([Key::Profile("hades".into())]));
        assert_eq!(got.get(&pk("souls")), Some(&Key::Profile("hades".into())));
        assert_eq!(got.get(&Key::Macro("roll".into())), Some(&pk("souls")));
        assert_eq!(got.get(&pk("action")), Some(&pk("souls")));
        // Profile actions don't pull profiles in.
        assert_eq!(got.len(), 3);
    }

    #[test]
    fn conflicts() {
        let (mine, paths) = mine();
        let local = Local {
            config: &mine,
            paths: &paths,
        };
        let rows = rows(&local, &incoming());
        let conf: BTreeMap<Key, Option<Conflict>> = rows
            .iter()
            .map(|r| (r.key.clone(), r.conflict.clone()))
            .collect();
        assert_eq!(
            conf[&Key::Profile("hades".into())],
            Some(Conflict::SameId {
                local_name: Some("Hades 1".into())
            })
        );
        assert_eq!(
            conf[&pk("action")],
            Some(Conflict::SameName {
                local_id: "my-action".into(),
                local_name: "action GAMES".into()
            })
        );
        assert_eq!(conf[&pk("souls")], None);
        assert_eq!(conf[&Key::Macro("roll".into())], None);
        assert!(matches!(
            conf[&Key::Macro("interact".into())],
            Some(Conflict::SameName { .. })
        ));
        assert_eq!(
            conf[&Key::DeviceSettings(SlotRef::new(NAGA, 1))],
            Some(Conflict::DeviceSettings)
        );
        assert_eq!(rows[0].key, Key::Profile("hades".into()));
    }

    #[test]
    fn dependencies_are_forced_unless_a_local_item_stands_in() {
        let (mine, paths) = mine();
        let local = Local {
            config: &mine,
            paths: &paths,
        };
        let inc = incoming();
        let rows = rows(&local, &inc);
        // Only "Hades" checked: Souls and Roll are forced in; Action games conflicts, so it may
        // stay skipped and the cycle list uses mine.
        let mut choices: BTreeMap<Key, Choice> =
            rows.iter().map(|r| (r.key.clone(), Choice::Skip)).collect();
        choices.insert(Key::Profile("hades".into()), Choice::Overwrite);
        let eff = effective(&inc, &rows, &choices);
        assert_eq!(eff.get(&pk("souls")), Choice::Import);
        assert_eq!(eff.get(&Key::Macro("roll".into())), Choice::Import);
        assert_eq!(eff.get(&pk("action")), Choice::Skip);
        assert_eq!(eff.needed_by.get(&pk("action")), Some(&pk("souls")));
        let row = |k: &Key| rows.iter().find(|r| &r.key == k).unwrap();
        assert!(eff.locked(row(&pk("souls"))));
        assert!(!eff.locked(row(&pk("action"))));

        let mut n = 0;
        let res = resolve(&local, &inc, &rows, &eff, &mut || {
            n += 1;
            format!("new{n}")
        });
        // Overwrite keeps the local id and takes the imported name (free).
        assert_eq!(res.targets[&Key::Profile("hades".into())].name, "Hades");
        assert_eq!(res.redirect(&local, &pk("action")), Some(pk("my-action")));

        let texts = BTreeMap::from([(
            "profiles/hades.toml".to_owned(),
            "version = 1\nname = \"Hades 1\" # mine\n".to_owned(),
        )]);
        let out = build(&local, &texts, &inc, &rows, &eff, &res, None);
        let text = |k: &Key| {
            out.writes
                .iter()
                .find(|(w, _)| w == k)
                .map(|(_, t)| t.clone())
                .unwrap()
        };
        let souls = Preset::parse(&text(&pk("souls"))).unwrap().item;
        let m = |i: &str| {
            souls
                .mappings
                .get(&InputId::parse(i).unwrap())
                .map(|m| m.action.clone())
        };
        assert_eq!(m("side12/KEY_1"), Some(Action::Macro("roll".into())));
        // The profile target is neither in the file nor here: reset and listed.
        assert_eq!(m("side12/KEY_2"), None);
        assert_eq!(out.reset.len(), 1);
        assert_eq!(out.reset[0].target, "Profile “celeste-b”");
        // The cycle list follows the stand-in and drops the missing one.
        assert_eq!(
            m("side12/KEY_4"),
            Some(Action::Preset(PresetAction::Cycle(vec![
                PresetTarget::Preset("my-action".into()),
                PresetTarget::NoPreset
            ])))
        );
        // The overwritten profile keeps the local file's comments and its id.
        assert!(text(&Key::Profile("hades".into())).contains("# mine"));
        assert!(out.new_profiles.is_empty());
        assert!(
            !out.writes
                .iter()
                .any(|(k, _)| *k == Key::Macro("interact".into()))
        );
    }

    #[test]
    fn keep_both_and_names() {
        let (mine, paths) = mine();
        let local = Local {
            config: &mine,
            paths: &paths,
        };
        let inc = incoming();
        let rows = rows(&local, &inc);
        let mut choices = BTreeMap::new();
        for r in &rows {
            choices.insert(r.key.clone(), r.checked_choice());
        }
        choices.insert(pk("action"), Choice::KeepBoth);
        choices.insert(Key::Macro("interact".into()), Choice::Overwrite);
        let eff = effective(&inc, &rows, &choices);
        let mut n = 0;
        let res = resolve(&local, &inc, &rows, &eff, &mut || {
            n += 1;
            format!("new{n}")
        });
        let action = &res.targets[&pk("action")];
        assert_eq!(action.name, "Action games (copy)");
        assert!(matches!(&action.key, Key::Preset { id, .. } if id.starts_with("new")));
        assert_eq!(
            res.targets[&Key::Macro("interact".into())].key,
            Key::Macro("my-interact".into())
        );
        // Keep both on "Hades" (same id): a new profile, at the end of the order.
        assert_eq!(
            res.targets[&Key::Profile("hades".into())].name,
            "Hades (copy)"
        );
        let out = build(&local, &BTreeMap::new(), &inc, &rows, &eff, &res, None);
        assert_eq!(out.new_profiles.len(), 1);
        assert!(out.new_profiles[0].starts_with("new"));
        // Souls' cycle list points at the copy.
        let souls = out.writes.iter().find(|(k, _)| *k == pk("souls")).unwrap();
        assert!(souls.1.contains(id_of(&action.key)), "{}", souls.1);
        // Device settings were checked with Overwrite (their first choice).
        assert!(
            out.writes
                .iter()
                .any(|(k, _)| matches!(k, Key::DeviceSettings(_)))
        );
    }

    #[test]
    fn overwrite_keeps_the_local_name_when_the_imported_one_is_taken() {
        let mut mine = Config::default();
        mine.profiles
            .insert("hades".into(), profile("Everyday", &[]));
        mine.profiles.insert("other".into(), profile("hades", &[]));
        let paths: BTreeSet<String> = keys(&mine).iter().map(Key::path).collect();
        let local = Local {
            config: &mine,
            paths: &paths,
        };
        let inc = incoming();
        let rows = rows(&local, &inc);
        let choices = BTreeMap::from([(Key::Profile("hades".into()), Choice::Overwrite)]);
        let eff = effective(&inc, &rows, &choices);
        let res = resolve(&local, &inc, &rows, &eff, &mut || "x".into());
        let t = &res.targets[&Key::Profile("hades".into())];
        assert_eq!(t.name, "Everyday");
        assert_eq!(t.name_taken.as_deref(), Some("Hades"));
    }

    #[test]
    fn keyboard_layout() {
        // QWERTY: KEY_Q types Q, KEY_A types A, KEY_W types W; AZERTY: KEY_Q types A, KEY_A
        // types Q, KEY_W types Z, KEY_Z types W. The semicolon key types ; here, nothing there.
        let us = BTreeMap::from([
            (16, "Q".into()),
            (30, "A".into()),
            (17, "W".into()),
            (44, "Z".into()),
            (39, ";".into()),
        ]);
        let fr = BTreeMap::from([
            (16, "A".into()),
            (30, "Q".into()),
            (17, "Z".into()),
            (44, "W".into()),
            (39, "M".into()),
        ]);
        let mv = key_move(&us, &fr);
        let k = |n: &str| Code::from_name(n).unwrap();
        assert_eq!(mv.map.get(&k("KEY_Z")), Some(&k("KEY_W")));
        assert_eq!(mv.map.get(&k("KEY_Q")), Some(&k("KEY_A")));
        assert!(mv.missing.contains(&k("KEY_SEMICOLON")));

        let (mine, paths) = mine();
        let local = Local {
            config: &mine,
            paths: &paths,
        };
        let inc = incoming();
        assert!(has_keys(&inc));
        let rows = rows(&local, &inc);
        let eff = effective(&inc, &rows, &BTreeMap::new());
        let res = resolve(&local, &inc, &rows, &eff, &mut || "x".into());
        let out = build(&local, &BTreeMap::new(), &inc, &rows, &eff, &res, Some(&mv));
        let souls = out.writes.iter().find(|(k, _)| *k == pk("souls")).unwrap();
        let p = Preset::parse(&souls.1).unwrap().item;
        // Ctrl+Z stays Ctrl+Z: on AZERTY, Z is KEY_W.
        assert_eq!(
            p.mappings[&InputId::parse("side12/KEY_3").unwrap()].action,
            Action::Key(vec![k("KEY_LEFTCTRL"), k("KEY_W")])
        );
        // Inputs are never moved.
        assert!(
            p.mappings
                .contains_key(&InputId::parse("side12/KEY_1").unwrap())
        );
    }
}
