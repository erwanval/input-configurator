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
use ic_model::ids::{ItemPath, PathKind, classify};
use ic_model::macros::Macro;
use ic_model::names;
use ic_model::preset::Preset;
use ic_model::profile::{Entry, Profile};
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
    /// Stored generic definitions matter once presets of unplugged generic types are shown
    /// (ROADMAP M4).
    Type,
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
}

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

    /// Saves a profile changed in the app, keeping its file's comments (ADR 0015).
    pub fn save_profile(&mut self, id: &str, profile: &Profile) -> Result<(), String> {
        let item = ItemPath::Profile { id: id.to_owned() };
        let existing = self.files.get(&item.path()).map(|f| f.text.clone());
        self.write(&item, &profile.to_toml(existing.as_deref()))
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
    /// §5.1 Macros). Returns its name.
    pub fn create_quick_recording(&mut self, mut m: Macro) -> Result<String, String> {
        let config = self.config();
        let taken = |n: &str| config.macros.values().any(|m| names::same_name(&m.name, n));
        let name = (1u32..)
            .map(|n| format!("Quick recording {n}"))
            .find(|n| !taken(n))
            .unwrap_or_default();
        m.name = name.clone();
        let id = new_id()?;
        self.write(&ItemPath::Macro { id }, &m.to_toml(None))?;
        Ok(name)
    }

    /// A profile like *New profile*: no entries except *No preset (except Global buttons)*
    /// for the slots that have Global buttons (`SPEC.md` §5.1 Profiles).
    fn new_profile(&self, base: &str) -> Profile {
        let config = self.config();
        let taken = |n: &str| {
            config
                .profiles
                .values()
                .any(|p| names::same_name(&p.name, n))
        };
        let mut profile = Profile::new(names::generate(base, None, taken));
        for (slot, d) in &config.device_settings {
            if !d.global_buttons.is_empty() {
                profile
                    .entries
                    .insert(slot.clone(), Entry::NoPresetExceptGlobal);
            }
        }
        profile
    }

    /// *Reset* (`SPEC.md` §5.2 Emergency stop and failures): a broken file is kept as
    /// `<name>.broken` (`.broken.2`… if taken) and replaced by a fresh one with the same id.
    /// Undoing it comes with the undo history (ROADMAP M4).
    pub fn reset(&mut self, rel: &str) -> Result<String, String> {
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
            ItemPath::Type { .. } => {
                return Err(
                    "resetting a stored device type comes with the GUI (ROADMAP M4)".into(),
                );
            }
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
        ItemPath::Type { .. } => (Good::Type, Vec::new()),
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
        assert!(s.reset("profiles/x.toml").is_err(), "not broken");
        let msg = s.reset("profiles/bad.toml").unwrap();
        assert!(msg.contains("bad.toml.broken"), "{msg}");
        assert!(dir.join("profiles/bad.toml.broken").exists());
        assert_eq!(s.config().profiles["bad"].name, "Recovered profile");
        assert!(!s.scan().changed);
        assert!(s.problems().is_empty());
        // Twice: `.broken.2`.
        put(&dir, "profiles/bad.toml", "nope");
        s.scan();
        assert!(
            s.reset("profiles/bad.toml")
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
        s.reset("device-settings/logitech-g910/1.toml").unwrap();
        assert!(
            !dir.join("device-settings/logitech-g910/1.toml").exists(),
            "defaults: no file"
        );
        assert!(s.config().broken_device_settings.is_empty());
        s.reset("settings.toml").unwrap();
        assert!(!s.settings_unreadable());
        assert!(
            fs::read_to_string(dir.join("settings.toml"))
                .unwrap()
                .contains("theme = \"system\"")
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
