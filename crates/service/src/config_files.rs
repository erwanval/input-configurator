//! The configuration folder, `~/.config/input-configurator/` (`SPEC.md` §6.5, ADR 0015).
//!
//! The [`Store`] keeps, for each item file, the last text read from it (or written by the
//! service), its last good item, and why it can't be used now. A scan compares each file with
//! that text, so the service's own writes never count as changes, and applies the rules of
//! hand edits: a file that breaks keeps its last good version, a file deleted by hand means the
//! item is gone, and a folder that disappears changes nothing until it comes back.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use ic_model::config::Config;
use ic_model::device_settings::DeviceSettings;
use ic_model::forget::Forget;
use ic_model::ids::{ItemPath, PathKind, classify};
use ic_model::macros::Macro;
use ic_model::names;
use ic_model::preset::Preset;
use ic_model::profile::Profile;
use ic_model::settings::Settings;
use ic_model::{LoadError, Warning};

const APP: &str = "input-configurator";

/// `$XDG_CONFIG_HOME/input-configurator/` (default `~/.config/…`), created if missing.
pub fn config_dir() -> Result<PathBuf, String> {
    let base = match std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var_os("HOME").ok_or("HOME isn't set")?).join(".config"),
    };
    let dir = base.join(APP);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// A loaded item.
#[derive(Clone, Debug)]
enum Good {
    Settings(Settings),
    Profile(Profile),
    Preset(Preset),
    Macro(Macro),
    DeviceSettings(DeviceSettings),
    /// A stored generic definition (`types/<type-id>.toml`, ADR 0018).
    Type(ic_definitions::Definition),
}

/// A type file as the store has it.
#[derive(Clone, Copy, Debug)]
pub struct TypeFile<'a> {
    /// Its definition: the current one, or the last good one while the file is broken.
    pub good: Option<&'a ic_definitions::Definition>,
    /// The file can't be used now.
    pub broken: bool,
}

/// Which types have data (`SPEC.md` §6.5): a preset, a slot setting or a profile entry.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct InUse {
    pub types: BTreeSet<String>,
    /// A profile can't be read (and has no last good version): its entries aren't known, so
    /// no type may be taken as unused.
    pub unknown: bool,
}

#[derive(Debug)]
struct FileState {
    item: ItemPath,
    /// The text last read from the file or written to it.
    text: String,
    good: Option<Good>,
    /// Why the current text can't be used.
    error: Option<String>,
}

#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
    files: BTreeMap<String, FileState>,
    /// File names not usable, already reported.
    unusable: BTreeSet<String>,
    /// The folder was missing at the last scan (reported once).
    missing: bool,
}

/// What a scan found, for the log (notifications come with ROADMAP M1 step 5).
#[derive(Debug, Default)]
pub struct Scan {
    /// Something that the configuration depends on changed.
    pub changed: bool,
    pub messages: Vec<String>,
    /// The item files that changed, appeared or disappeared (ADR 0022: the GUI reloads them,
    /// the history drops what they make stale).
    pub paths: Vec<String>,
}

/// Why a batch wasn't written (ADR 0022).
#[derive(Debug, PartialEq, Eq)]
pub enum ApplyError {
    /// These files changed since the versions given.
    Conflict(Vec<String>),
    /// This file's new text can't be loaded, or its path isn't an item.
    Invalid(String, String),
    /// Writing failed part-way.
    Io(String),
}

/// One file of a written batch: its path, its text before and after (`None`: no file).
pub type Written = (String, Option<String>, Option<String>);

impl Store {
    pub fn new(dir: PathBuf) -> Store {
        Store {
            dir,
            files: BTreeMap::new(),
            unusable: BTreeSet::new(),
            missing: false,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Reads the folder and applies what changed since the last scan.
    pub fn scan(&mut self) -> Scan {
        let mut scan = Scan::default();
        if !self.dir.is_dir() {
            if !self.missing {
                self.missing = true;
                scan.messages.push(format!(
                    "{} is missing: the configuration stays as it was until it comes back",
                    self.dir.display()
                ));
            }
            return scan;
        }
        self.missing = false;
        let mut seen = BTreeSet::new();
        let mut rels = Vec::new();
        list(&self.dir, &self.dir, &mut rels);
        rels.sort();
        for rel in rels {
            let item = match classify(&rel) {
                PathKind::Item(item) => item,
                PathKind::Ignored => continue,
                PathKind::Unusable => {
                    if self.unusable.insert(rel.clone()) {
                        scan.messages
                            .push(format!("can't use {rel}: file name not usable"));
                    }
                    seen.insert(rel);
                    continue;
                }
            };
            seen.insert(rel.clone());
            // An unreadable file gets a text no file can have, so it differs from any later one.
            let text =
                fs::read_to_string(self.dir.join(&rel)).unwrap_or_else(|e| format!("\u{0}{e}"));
            if self.files.get(&rel).is_some_and(|f| f.text == text) {
                continue;
            }
            scan.changed = true;
            scan.paths.push(rel.clone());
            let old = self.files.remove(&rel);
            let parsed = match text.strip_prefix('\u{0}') {
                Some(e) => Err(LoadError::Broken(e.to_owned())),
                None => parse(&item, &text),
            };
            let state = match parsed {
                Ok((good, warnings)) => {
                    if old.is_some() {
                        scan.messages.push(format!("{rel}: reloaded"));
                    }
                    for w in warnings {
                        scan.messages.push(format!("{rel}: {w}"));
                    }
                    FileState {
                        item,
                        text,
                        good: Some(good),
                        error: None,
                    }
                }
                Err(e) => {
                    let good = old.and_then(|o| o.good);
                    scan.messages.push(if good.is_some() {
                        format!("can't use {rel}: {e} (using its last good version)")
                    } else {
                        format!("can't use {rel}: {e}")
                    });
                    FileState {
                        item,
                        text,
                        good,
                        error: Some(e.to_string()),
                    }
                }
            };
            self.files.insert(rel, state);
        }
        let gone: Vec<String> = self
            .files
            .keys()
            .filter(|r| !seen.contains(*r))
            .cloned()
            .collect();
        for rel in gone {
            self.files.remove(&rel);
            scan.changed = true;
            scan.paths.push(rel.clone());
            scan.messages.push(format!("{rel}: deleted"));
        }
        self.unusable.retain(|r| seen.contains(r));
        scan
    }

    /// The configuration from every last good item.
    pub fn config(&self) -> Config {
        let mut c = Config::default();
        for f in self.files.values() {
            match (&f.item, &f.good) {
                (ItemPath::Settings, Some(Good::Settings(s))) => c.settings = s.clone(),
                (ItemPath::Profile { id }, Some(Good::Profile(p))) => {
                    c.profiles.insert(id.clone(), p.clone());
                }
                (ItemPath::Preset { type_id, id }, Some(Good::Preset(p))) => {
                    c.presets
                        .entry(type_id.clone())
                        .or_default()
                        .insert(id.clone(), p.clone());
                }
                (ItemPath::Macro { id }, Some(Good::Macro(m))) => {
                    c.macros.insert(id.clone(), std::sync::Arc::new(m.clone()));
                }
                (ItemPath::DeviceSettings(slot), Some(Good::DeviceSettings(d))) => {
                    c.device_settings.insert(slot.clone(), d.clone());
                }
                // No good version: its devices stay native (`SPEC.md` §5.2).
                (ItemPath::DeviceSettings(slot), None) => {
                    c.broken_device_settings.insert(slot.clone());
                }
                _ => {}
            }
        }
        c
    }

    /// `settings.toml` exists but has never been readable (paused at start, `SPEC.md` §5.2).
    pub fn settings_unreadable(&self) -> bool {
        self.files
            .values()
            .any(|f| f.item == ItemPath::Settings && f.good.is_none())
    }

    /// Profiles whose file exists but has never been readable.
    pub fn unreadable_profiles(&self) -> BTreeSet<String> {
        self.files
            .values()
            .filter(|f| f.good.is_none())
            .filter_map(|f| match &f.item {
                ItemPath::Profile { id } => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    /// Files that can't be used now, with why (for `status` and, later, the GUI).
    pub fn problems(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .files
            .iter()
            .filter_map(|(rel, f)| {
                let e = f.error.as_ref()?;
                Some(if f.good.is_some() {
                    format!("{rel}: {e} (using its last good version)")
                } else {
                    format!("{rel}: {e}")
                })
            })
            .collect();
        out.extend(
            self.unusable
                .iter()
                .map(|r| format!("{r}: file name not usable")),
        );
        out
    }

    /// Writes an item safely and takes it as its current version.
    pub fn write(&mut self, item: &ItemPath, text: &str) -> Result<(), String> {
        let rel = item.path();
        let (good, _) = parse(item, text).map_err(|e| format!("{rel}: {e}"))?;
        write_config(&self.dir.join(&rel), text)?;
        self.files.insert(
            rel,
            FileState {
                item: item.clone(),
                text: text.to_owned(),
                good: Some(good),
                error: None,
            },
        );
        Ok(())
    }

    /// The type file of a type, if there is one.
    pub fn type_file(&self, type_id: &str) -> Option<TypeFile<'_>> {
        let f = self.files.get(&type_path(type_id))?;
        Some(TypeFile {
            good: match &f.good {
                Some(Good::Type(d)) => Some(d),
                _ => None,
            },
            broken: f.error.is_some(),
        })
    }

    /// The ids of every type file.
    pub fn stored_types(&self) -> Vec<String> {
        self.files
            .values()
            .filter_map(|f| match &f.item {
                ItemPath::Type { type_id } => Some(type_id.clone()),
                _ => None,
            })
            .collect()
    }

    /// The types that have a preset, a slot setting or a profile entry (`SPEC.md` §6.5). A
    /// preset or device-settings file counts even when it can't be read: the item exists.
    pub fn in_use(&self) -> InUse {
        let mut out = InUse::default();
        for f in self.files.values() {
            match (&f.item, &f.good) {
                (ItemPath::Preset { type_id, .. }, _) => {
                    out.types.insert(type_id.clone());
                }
                (ItemPath::DeviceSettings(slot), _) => {
                    out.types.insert(slot.type_id.clone());
                }
                (ItemPath::Profile { .. }, Some(Good::Profile(p))) => {
                    out.types
                        .extend(p.entries.keys().map(|s| s.type_id.clone()));
                }
                (ItemPath::Profile { .. }, _) => out.unknown = true,
                _ => {}
            }
        }
        out
    }

    /// Writes a type file outside any batch (the service's own write, `SPEC.md` §6.5): taken as
    /// the file's current version, so the next scan doesn't see it as a change. Returns its path.
    pub fn write_type(&mut self, type_id: &str, text: &str) -> Result<String, String> {
        let item = ItemPath::Type {
            type_id: type_id.to_owned(),
        };
        self.write(&item, text)?;
        Ok(item.path())
    }

    /// Deletes a type file outside any batch. Returns its path.
    pub fn remove_type(&mut self, type_id: &str) -> Result<String, String> {
        let rel = type_path(type_id);
        let path = self.dir.join(&rel);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
        self.files.remove(&rel);
        Ok(rel)
    }

    /// One item file for the GUI (ADR 0022); `None`: no such file.
    pub fn item(&self, rel: &str) -> Option<ic_ipc::ConfigItem> {
        let f = self.files.get(rel)?;
        Some(ic_ipc::ConfigItem {
            path: rel.to_owned(),
            version: ic_ipc::version(&f.text),
            text: (!f.text.starts_with('\u{0}')).then(|| f.text.clone()),
            problem: f.error.clone(),
            last_good: f.error.is_some() && f.good.is_some(),
        })
    }

    /// Every item file, for the GUI's `config` request.
    pub fn snapshot(&self) -> Vec<ic_ipc::ConfigItem> {
        self.files.keys().filter_map(|r| self.item(r)).collect()
    }

    /// Every item file: its path, its text, and whether it can be used now.
    pub fn files(&self) -> Vec<(String, String, bool)> {
        self.files
            .iter()
            .map(|(rel, f)| (rel.clone(), f.text.clone(), f.error.is_none()))
            .collect()
    }

    /// A file's current text, as the store has it (`None`: no file).
    pub fn text(&self, rel: &str) -> Option<String> {
        self.files.get(rel).map(|f| f.text.clone())
    }

    /// The batch of *Forget this slot* (`SPEC.md` §4.2): [`Forget::files`] on the current texts,
    /// each change based on the file's current version. `Err`: the files that can't be read.
    pub fn forget_batch(
        &self,
        forget: &Forget,
        keep_type: bool,
    ) -> Result<Vec<ic_ipc::Change>, Vec<String>> {
        let texts: BTreeMap<String, Option<String>> = self
            .files
            .iter()
            .map(|(rel, f)| {
                (
                    rel.clone(),
                    (!f.text.starts_with('\u{0}')).then(|| f.text.clone()),
                )
            })
            .collect();
        Ok(forget
            .files(&texts, keep_type)?
            .into_iter()
            .map(|(path, text)| ic_ipc::Change {
                base: self.files.get(&path).map(|f| ic_ipc::version(&f.text)),
                path,
                text,
            })
            .collect())
    }

    /// Writes one user action's files (ADR 0022): all or nothing as far as checks go. Each
    /// file's version must be the one given; with `check`, each new text must load (an undo
    /// or redo puts back texts the store had, broken ones included, so it skips that). New
    /// files are written first, then changed ones, then deletions (`SPEC.md` §6.5 Safe
    /// writes). A broken file that is replaced or deleted is kept as `<name>.broken`.
    pub fn apply(
        &mut self,
        changes: &[ic_ipc::Change],
        check: bool,
    ) -> Result<Vec<Written>, ApplyError> {
        let items = self.check_batch(changes, check)?;
        let order = |c: &ic_ipc::Change| match (&c.text, c.base) {
            (Some(_), None) => 0,
            (Some(_), Some(_)) => 1,
            (None, _) => 2,
        };
        let mut batch: Vec<_> = changes.iter().zip(items).collect();
        batch.sort_by_key(|(c, _)| order(c));
        let mut written = Vec::new();
        for (c, item) in batch {
            let before = self.text(&c.path);
            let broken = self.files.get(&c.path).is_some_and(|f| f.error.is_some());
            let path = self.dir.join(&c.path);
            if broken && path.exists() {
                keep_broken(&path).map_err(ApplyError::Io)?;
            }
            match &c.text {
                Some(text) => self.put(&item, text).map_err(ApplyError::Io)?,
                None => {
                    if !broken && path.exists() {
                        fs::remove_file(&path)
                            .map_err(|e| ApplyError::Io(format!("{}: {e}", path.display())))?;
                    }
                    self.files.remove(&c.path);
                }
            }
            written.push((c.path.clone(), before, c.text.clone()));
        }
        Ok(written)
    }

    /// The checks of [`Store::apply`], without writing: each path an item, listed once, at
    /// the version given, and (with `check`) each new text loadable.
    pub fn check_batch(
        &self,
        changes: &[ic_ipc::Change],
        check: bool,
    ) -> Result<Vec<ItemPath>, ApplyError> {
        let mut items = Vec::new();
        let mut conflicts = Vec::new();
        for c in changes {
            let PathKind::Item(item) = classify(&c.path) else {
                return Err(ApplyError::Invalid(
                    c.path.clone(),
                    "not a configuration item".into(),
                ));
            };
            if changes.iter().filter(|o| o.path == c.path).count() > 1 {
                return Err(ApplyError::Invalid(c.path.clone(), "listed twice".into()));
            }
            let current = self.files.get(&c.path).map(|f| ic_ipc::version(&f.text));
            if current != c.base {
                conflicts.push(c.path.clone());
            }
            if check
                && let Some(text) = &c.text
                && let Err(e) = parse(&item, text)
            {
                return Err(ApplyError::Invalid(c.path.clone(), e.to_string()));
            }
            items.push(item);
        }
        if !conflicts.is_empty() {
            return Err(ApplyError::Conflict(conflicts));
        }
        Ok(items)
    }

    /// Writes a text safely and takes it as the file's current version, loadable or not.
    fn put(&mut self, item: &ItemPath, text: &str) -> Result<(), String> {
        let rel = item.path();
        write_config(&self.dir.join(&rel), text)?;
        let (good, error) = match parse(item, text) {
            Ok((good, _)) => (Some(good), None),
            Err(e) => (None, Some(e.to_string())),
        };
        self.files.insert(
            rel,
            FileState {
                item: item.clone(),
                text: text.to_owned(),
                good,
                error,
            },
        );
        Ok(())
    }

    /// Creates "Default profile" (numbered if the name is taken), with *No preset (except
    /// Global buttons)* for every slot that has Global buttons (`SPEC.md` §5.2 Profiles and
    /// state). Returns its id.
    pub fn create_default_profile(&mut self) -> Result<String, String> {
        let profile = self.new_profile("Default profile");
        let id = new_id()?;
        self.write(
            &ItemPath::Profile { id: id.clone() },
            &profile.to_toml(None),
        )?;
        Ok(id)
    }

    /// Saves a recorded macro as "Quick recording N", N the lowest number not in use (`SPEC.md`
    /// §5.1 Macros). Returns its name and path. Taken as the file's current version, so the next
    /// scan doesn't see it: the caller tells the GUI and the session.
    pub fn create_quick_recording(&mut self, mut m: Macro) -> Result<(String, String), String> {
        let config = self.config();
        let taken = |n: &str| config.macros.values().any(|m| names::same_name(&m.name, n));
        let name = (1u32..)
            .map(|n| format!("Quick recording {n}"))
            .find(|n| !taken(n))
            .unwrap_or_default();
        m.name = name.clone();
        let item = ItemPath::Macro { id: new_id()? };
        self.write(&item, &m.to_toml(None))?;
        Ok((name, item.path()))
    }

    /// A profile like *New profile*: no entries except *No preset (except Global buttons)*
    /// for the slots that have Global buttons (`SPEC.md` §5.1 Profiles).
    fn new_profile(&self, base: &str) -> Profile {
        self.config().new_profile(base)
    }

    /// *Reset* (`SPEC.md` §5.2 Emergency stop and failures): a broken file is kept as
    /// `<name>.broken` (`.broken.2`… if taken) and replaced by a fresh one with the same id.
    /// Undoing it comes with the undo history (ROADMAP M4). A type file's fresh text is
    /// `fresh_type`, built by the caller from a connected device of that type; without one the
    /// reset is refused.
    pub fn reset(&mut self, rel: &str, fresh_type: Option<String>) -> Result<String, String> {
        let Some(f) = self.files.get(rel) else {
            return Err(format!("{rel}: no such configuration file"));
        };
        if f.error.is_none() {
            return Err(format!("{rel} isn't broken: there's nothing to reset"));
        }
        let item = f.item.clone();
        let config = self.config();
        let fresh = match &item {
            ItemPath::Preset { type_id, .. } => {
                let presets = config.presets.get(type_id);
                let taken = |n: &str| {
                    presets.is_some_and(|ps| ps.values().any(|p| names::same_name(&p.name, n)))
                };
                Some(Preset::new(names::generate("Recovered preset", None, taken)).to_toml(None))
            }
            ItemPath::Profile { .. } => Some(self.new_profile("Recovered profile").to_toml(None)),
            ItemPath::Macro { .. } => {
                let taken = |n: &str| {
                    self.files.values().any(
                        |f| matches!(&f.good, Some(Good::Macro(m)) if names::same_name(&m.name, n)),
                    )
                };
                Some(Macro::new(names::generate("Recovered macro", None, taken)).to_toml(None))
            }
            // Its defaults: no file at all.
            ItemPath::DeviceSettings(_) => None,
            ItemPath::Settings => Some(Settings::default().to_toml(None)),
            // Rebuilt by the caller from a connected device (`SPEC.md` §5.2).
            ItemPath::Type { type_id } => Some(fresh_type.ok_or_else(|| {
                format!("{type_id}: connect a device of this type to reset its file")
            })?),
        };
        let kept = keep_broken(&self.dir.join(rel))?;
        match fresh {
            Some(text) => self.write(&item, &text)?,
            None => {
                self.files.remove(rel);
            }
        }
        Ok(format!(
            "{rel} reset; the broken file is kept as {}",
            kept.file_name().unwrap_or_default().to_string_lossy()
        ))
    }
}

fn type_path(type_id: &str) -> String {
    ItemPath::Type {
        type_id: type_id.to_owned(),
    }
    .path()
}

fn parse(item: &ItemPath, text: &str) -> Result<(Good, Vec<Warning>), LoadError> {
    Ok(match item {
        ItemPath::Settings => {
            Settings::parse(text).map(|p| (Good::Settings(p.item), p.warnings))?
        }
        ItemPath::Profile { .. } => {
            Profile::parse(text).map(|p| (Good::Profile(p.item), p.warnings))?
        }
        ItemPath::Preset { .. } => {
            Preset::parse(text).map(|p| (Good::Preset(p.item), p.warnings))?
        }
        ItemPath::Macro { .. } => Macro::parse(text).map(|p| (Good::Macro(p.item), p.warnings))?,
        ItemPath::DeviceSettings(_) => {
            DeviceSettings::parse(text).map(|p| (Good::DeviceSettings(p.item), p.warnings))?
        }
        ItemPath::Type { type_id } => {
            use ic_definitions::DefinitionError;
            let def = ic_definitions::Definition::parse(type_id, text).map_err(|e| match e {
                DefinitionError::NewerVersion(v) => LoadError::Newer(v),
                e => LoadError::Broken(e.to_string()),
            })?;
            if !def.generic {
                return Err(LoadError::Broken(
                    "a type file holds a generic definition: `generic = true` is missing".into(),
                ));
            }
            (Good::Type(def), Vec::new())
        }
    })
}

/// Every file under `dir`, relative, with `/` separators; `backups/` is left out.
fn list(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().into_owned();
        if rel == "backups" {
            continue;
        }
        match entry.file_type() {
            Ok(t) if t.is_dir() => list(root, &path, out),
            Ok(t) if t.is_file() => out.push(rel),
            _ => {}
        }
    }
}

/// The folders to watch: the configuration folder and every folder under it but `backups/`.
pub fn folders(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![dir.to_path_buf()];
    let mut i = 0;
    while i < out.len() {
        if let Ok(entries) = fs::read_dir(&out[i]) {
            for e in entries.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name() != "backups" {
                    out.push(e.path());
                }
            }
        }
        i += 1;
    }
    out
}

/// A new item id: a random (v4) UUID in lowercase (ADR 0015).
pub fn new_id() -> Result<String, String> {
    let mut b = [0u8; 16];
    // SAFETY: the kernel writes at most `b.len()` bytes into the buffer.
    let n = unsafe { libc::getrandom(b.as_mut_ptr().cast(), b.len(), 0) };
    if n != 16 {
        return Err(format!("getrandom: {}", std::io::Error::last_os_error()));
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    ))
}

/// Writes a configuration file safely: a `.<name>.<pid>-<n>.tmp` file next to it (which
/// loading ignores), synced, renamed over the file, then the folder synced (`SPEC.md` §6.5 Safe
/// writes).
pub fn write_config(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("no folder")?;
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = crate::paths::temp_path(path);
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        fs::File::open(dir)?.sync_all()
    })();
    result.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

/// Renames a broken file to `<name>.broken`, or `.broken.2`… if taken: never overwritten.
pub fn keep_broken(path: &Path) -> Result<PathBuf, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let target = (1..)
        .map(|n| match n {
            1 => path.with_file_name(format!("{name}.broken")),
            n => path.with_file_name(format!("{name}.broken.{n}")),
        })
        .find(|p| !p.exists())
        .expect("a free name");
    fs::rename(path, &target).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use ic_model::ids::SlotRef;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ic-config-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn change(path: &str, base: Option<&str>, text: Option<&str>) -> ic_ipc::Change {
        ic_ipc::Change {
            path: path.into(),
            base: base.map(ic_ipc::version),
            text: text.map(str::to_owned),
        }
    }

    #[test]
    fn batches_create_change_and_delete_all_or_nothing() {
        let dir = scratch("apply");
        let mut s = Store::new(dir.clone());
        s.scan();
        let a = "version = 1\nname = \"A\"\n";
        let b = "version = 1\nname = \"B\"\n";
        let done = s
            .apply(
                &[
                    change("profiles/a.toml", None, Some(a)),
                    change("macros/m.toml", None, Some("version = 1\nname = \"M\"\n")),
                ],
                true,
            )
            .unwrap();
        assert_eq!(done.len(), 2);
        assert_eq!(fs::read_to_string(dir.join("profiles/a.toml")).unwrap(), a);
        // The service's own writes aren't changes for the next scan.
        assert!(s.scan().paths.is_empty());
        // A stale base refuses the whole batch, naming the file, and writes nothing.
        let e = s
            .apply(
                &[
                    change("profiles/a.toml", Some(b), Some(b)),
                    change("macros/m.toml", None, None),
                ],
                true,
            )
            .unwrap_err();
        assert_eq!(
            e,
            ApplyError::Conflict(vec!["profiles/a.toml".into(), "macros/m.toml".into()])
        );
        assert_eq!(fs::read_to_string(dir.join("profiles/a.toml")).unwrap(), a);
        // A text that can't load is refused.
        let e = s
            .apply(
                &[change(
                    "profiles/a.toml",
                    Some(a),
                    Some("version = 1\nnope = 1\n"),
                )],
                true,
            )
            .unwrap_err();
        assert!(matches!(e, ApplyError::Invalid(p, _) if p == "profiles/a.toml"));
        assert!(matches!(
            s.apply(&[change("notes.txt", None, Some("x"))], true),
            Err(ApplyError::Invalid(..))
        ));
        // Change, then delete.
        s.apply(&[change("profiles/a.toml", Some(a), Some(b))], true)
            .unwrap();
        let done = s
            .apply(&[change("profiles/a.toml", Some(b), None)], true)
            .unwrap();
        assert_eq!(done, vec![("profiles/a.toml".into(), Some(b.into()), None)]);
        assert!(!dir.join("profiles/a.toml").exists());
        assert!(s.item("profiles/a.toml").is_none());
    }

    #[test]
    fn forgetting_a_slot_is_one_batch_that_an_undo_puts_back() {
        let dir = scratch("forget");
        let profile = "version = 1\nname = \"P\"\n\n[entries]\n\"usb-1234-5678/1\" = \"a\"\n\
                       \"usb-1234-5678/2\" = \"b\"\n";
        let one = "version = 1\nname = \"Mine\"\n";
        let two = "version = 1\nname = \"Guest pad\"\n";
        put(&dir, "profiles/p.toml", profile);
        put(&dir, "device-settings/usb-1234-5678/1.toml", one);
        put(&dir, "device-settings/usb-1234-5678/2.toml", two);
        put(&dir, "types/usb-1234-5678.toml", "version = 1\n");
        let mut s = Store::new(dir.clone());
        s.scan();
        let before = s.snapshot();
        let forget = Forget::new(SlotRef::new("usb-1234-5678", 1), &[]);
        let batch = s.forget_batch(&forget, false).unwrap();
        let written = s.apply(&batch, false).unwrap();
        // Slot 2 is slot 1 now, with its name and its profile entry; the type keeps its file.
        assert_eq!(
            fs::read_to_string(dir.join("device-settings/usb-1234-5678/1.toml")).unwrap(),
            two
        );
        assert!(!dir.join("device-settings/usb-1234-5678/2.toml").exists());
        let p = s.config().profiles["p"].entries.clone();
        assert_eq!(
            p.keys().collect::<Vec<_>>(),
            [&SlotRef::new("usb-1234-5678", 1)]
        );
        assert!(dir.join("types/usb-1234-5678.toml").exists());
        assert!(s.scan().paths.is_empty(), "its own writes");
        // The undo is the history's: the texts before, each based on the text after.
        let step = crate::history::Step {
            label: "Forget".into(),
            focus: None,
            files: written,
            slots: None,
        };
        s.apply(&step.changes(true), false).unwrap();
        assert_eq!(s.snapshot(), before);
        // Forgetting the last slot of a type with no preset deletes its type file.
        let last = Forget::new(SlotRef::new("usb-1234-5678", 2), &[]);
        let batch = s.forget_batch(&last, false).unwrap();
        assert!(
            !batch.iter().any(|c| c.path == "types/usb-1234-5678.toml"),
            "slot 1 is still known"
        );
        s.apply(&batch, false).unwrap();
        let batch = s.forget_batch(&forget, false).unwrap();
        assert!(
            batch
                .iter()
                .any(|c| c.path == "types/usb-1234-5678.toml" && c.text.is_none())
        );
    }

    #[test]
    fn a_broken_file_replaced_by_a_batch_is_kept_and_an_undo_may_put_it_back() {
        let dir = scratch("apply-broken");
        put(&dir, "profiles/p.toml", "version = 1\nname = \"P\"\noops\n");
        let mut s = Store::new(dir.clone());
        s.scan();
        let broken = s.item("profiles/p.toml").unwrap();
        assert!(broken.problem.is_some());
        let good = "version = 1\nname = \"P\"\n";
        let done = s
            .apply(
                &[ic_ipc::Change {
                    path: "profiles/p.toml".into(),
                    base: Some(broken.version),
                    text: Some(good.into()),
                }],
                true,
            )
            .unwrap();
        assert!(dir.join("profiles/p.toml.broken").exists());
        assert!(s.item("profiles/p.toml").unwrap().problem.is_none());
        // An undo writes the broken text back unchecked, and the file is broken again.
        let (path, before, after) = done[0].clone();
        let undo = ic_ipc::Change {
            path,
            base: after.as_deref().map(ic_ipc::version),
            text: before,
        };
        assert!(s.apply(std::slice::from_ref(&undo), true).is_err());
        s.apply(&[undo], false).unwrap();
        assert!(s.item("profiles/p.toml").unwrap().problem.is_some());
    }

    #[test]
    fn the_test_fixtures_load_as_intended() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../sim/fixtures");
        for entry in fs::read_dir(&root).unwrap() {
            let dir = entry.unwrap().path();
            if !dir.is_dir() {
                continue;
            }
            let mut s = Store::new(dir.clone());
            let scan = s.scan();
            let name = dir.file_name().unwrap().to_string_lossy().into_owned();
            if name == "config-broken-settings" {
                assert!(s.settings_unreadable(), "{name}");
            } else {
                assert!(scan.messages.is_empty(), "{name}: {:?}", scan.messages);
                assert!(!s.config().profiles.is_empty(), "{name}");
            }
        }
    }

    #[test]
    fn ids_are_v4_uuids() {
        let id = new_id().unwrap();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
        assert!("89ab".contains(&id[19..20]));
        assert!(ic_model::ids::valid_id(&id));
        assert_ne!(id, new_id().unwrap());
    }

    #[test]
    fn loads_the_examples_and_reports_broken_files() {
        let dir = scratch("load");
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/config");
        let mut files = Vec::new();
        list(&examples, &examples, &mut files);
        for rel in &files {
            put(&dir, rel, &fs::read_to_string(examples.join(rel)).unwrap());
        }
        put(&dir, "profiles/broken.toml", "version = 1\nname = 3\n");
        put(
            &dir,
            "profiles/bad name.toml",
            "version = 1\nname = \"x\"\n",
        );
        put(&dir, "profiles/.x.toml.tmp", "junk");
        put(
            &dir,
            "device-settings/logitech-g910/1.toml",
            "version = 1\ntypo = 1\n",
        );
        let mut s = Store::new(dir.clone());
        let scan = s.scan();
        assert!(scan.changed);
        let c = s.config();
        assert_eq!(c.profiles.len(), 2);
        assert_eq!(c.presets.values().map(|p| p.len()).sum::<usize>(), 3);
        assert_eq!(c.macros.len(), 1);
        assert_eq!(c.device_settings.len(), 2);
        assert!(!s.settings_unreadable());
        assert_eq!(
            s.unreadable_profiles(),
            BTreeSet::from(["broken".to_owned()])
        );
        assert!(
            c.broken_device_settings
                .contains(&SlotRef::new("logitech-g910", 1))
        );
        assert_eq!(s.problems().len(), 3, "{:?}", s.problems());
        assert!(
            scan.messages
                .iter()
                .any(|m| m.contains("bad name.toml: file name not usable"))
        );
        // Nothing changed: nothing to do, nothing reported again.
        let again = s.scan();
        assert!(!again.changed && again.messages.is_empty(), "{again:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hand_edits_keep_the_last_good_version_and_deletions_count() {
        let dir = scratch("edits");
        put(&dir, "profiles/p.toml", "version = 1\nname = \"One\"\n");
        put(
            &dir,
            "settings.toml",
            "version = 1\nnotify-dpi-change = true\n",
        );
        let mut s = Store::new(dir.clone());
        s.scan();
        // Broken during the session: the last good version stays.
        put(&dir, "profiles/p.toml", "version = 1\nname = \n");
        let scan = s.scan();
        assert!(scan.changed);
        assert!(
            scan.messages[0].contains("using its last good version"),
            "{scan:?}"
        );
        assert_eq!(s.config().profiles["p"].name, "One");
        assert!(s.unreadable_profiles().is_empty());
        put(&dir, "profiles/p.toml", "version = 1\nname = \"Two\"\n");
        s.scan();
        assert_eq!(s.config().profiles["p"].name, "Two");
        assert!(s.problems().is_empty());
        // Deleted settings: default settings.
        fs::remove_file(dir.join("settings.toml")).unwrap();
        assert!(s.scan().changed);
        assert!(!s.config().settings.notify_dpi_change);
        // A missing folder changes nothing.
        let moved = dir.with_extension("away");
        fs::rename(&dir, &moved).unwrap();
        let scan = s.scan();
        assert!(!scan.changed && scan.messages.len() == 1, "{scan:?}");
        assert_eq!(s.config().profiles.len(), 1);
        fs::rename(&moved, &dir).unwrap();
        assert!(!s.scan().changed);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn own_writes_are_not_changes() {
        let dir = scratch("own");
        let mut s = Store::new(dir.clone());
        s.scan();
        let id = s.create_default_profile().unwrap();
        assert!(!s.scan().changed);
        assert_eq!(s.config().profiles[&id].name, "Default profile");
        let entries: Vec<_> = fs::read_dir(dir.join("profiles")).unwrap().collect();
        assert_eq!(entries.len(), 1, "no temporary file left");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_and_recovered_profiles() {
        let dir = scratch("default");
        put(
            &dir,
            "profiles/x.toml",
            "version = 1\nname = \"Default profile\"\n",
        );
        put(
            &dir,
            "device-settings/razer-naga-trinity/1.toml",
            "version = 1\n[global-buttons.\"main/BTN_SIDE\"]\naction = \"disabled\"\n",
        );
        put(&dir, "profiles/bad.toml", "version = 1\nname = [\n");
        let mut s = Store::new(dir.clone());
        s.scan();
        let id = s.create_default_profile().unwrap();
        let text = fs::read_to_string(dir.join(format!("profiles/{id}.toml"))).unwrap();
        assert_eq!(
            text,
            "version = 1\nname = \"Default profile 2\"\n\n[entries]\n\"razer-naga-trinity/1\" = \"none-except-global-buttons\"\n"
        );
        // Reset: the broken file is kept, a fresh one has the same id.
        assert!(s.reset("profiles/x.toml", None).is_err(), "not broken");
        let msg = s.reset("profiles/bad.toml", None).unwrap();
        assert!(msg.contains("bad.toml.broken"), "{msg}");
        assert!(dir.join("profiles/bad.toml.broken").exists());
        assert_eq!(s.config().profiles["bad"].name, "Recovered profile");
        assert!(!s.scan().changed);
        assert!(s.problems().is_empty());
        // Twice: `.broken.2`.
        put(&dir, "profiles/bad.toml", "nope");
        s.scan();
        assert!(
            s.reset("profiles/bad.toml", None)
                .unwrap()
                .contains("bad.toml.broken.2")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resetting_device_settings_and_settings() {
        let dir = scratch("reset");
        put(
            &dir,
            "device-settings/logitech-g910/1.toml",
            "version = 1\nname = 5\n",
        );
        put(&dir, "settings.toml", "version = 1\ntheme = \"purple\"\n");
        let mut s = Store::new(dir.clone());
        s.scan();
        assert!(s.settings_unreadable());
        s.reset("device-settings/logitech-g910/1.toml", None)
            .unwrap();
        assert!(
            !dir.join("device-settings/logitech-g910/1.toml").exists(),
            "defaults: no file"
        );
        assert!(s.config().broken_device_settings.is_empty());
        s.reset("settings.toml", None).unwrap();
        assert!(!s.settings_unreadable());
        assert!(
            fs::read_to_string(dir.join("settings.toml"))
                .unwrap()
                .contains("theme = \"system\"")
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
