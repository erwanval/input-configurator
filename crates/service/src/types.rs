//! Generic types and their type files (`SPEC.md` §6.5 Device definition, ADR 0018).
//!
//! Definitions are looked up in this order: shipped, then the stored type file (its id is the
//! type id, which bus, vendor and product give, with the name for `0000:0000`), then a new one
//! built from the device's capabilities. A connected device's definition is its type file's
//! with the codes the device has now merged in.
//!
//! **Type files are derived from the rest of the configuration, outside the undo history.** The
//! service writes one once its type has a preset, a slot setting or a profile entry, grows it
//! when a device of its type connects with codes it lacks, and deletes it once none of those is
//! left (only after a change made in the app and at start, as `SPEC.md` §6.5 says; not after a
//! hand edit). None of these writes is part of a history step: a step that created a type's
//! first preset holds only the preset, and its undo deletes the preset, after which the type
//! file goes too. A type file in a step would make that step's undo conflict, and so drop it
//! (ADR 0022), as soon as a device grew the file. So that an undo can bring a type back while
//! no device of it is connected, every generic definition seen during the session is kept in
//! memory ([`Types::known`]), and its file is written again from there.
//!
//! A broken type file is never written or deleted automatically (`SPEC.md` §5.2); its last good
//! version, if any, is used, else its devices stay native.

use std::collections::BTreeMap;

use ic_definitions::Definition;
use ic_ipc::TypeDefinition;

use crate::config_files::Store;

#[derive(Debug, Default)]
pub struct Types {
    /// Every generic definition known this session, by type id: from type files and connected
    /// devices, merged. Kept when the service deletes a type file.
    known: BTreeMap<String, Definition>,
}

impl Types {
    /// The definition to use for a connected device of this generic type; `None` when its type
    /// file is broken and has no last good version (its devices stay native, `SPEC.md` §5.2).
    pub fn definition(&self, type_id: &str) -> Option<&Definition> {
        self.known.get(type_id)
    }

    /// A type file was deleted by hand (`SPEC.md` §6.5: the item no longer exists): the type
    /// is forgotten, unless a device of it is connected, which brings it back at the next
    /// [`Types::sync`].
    pub fn deleted_by_hand(&mut self, type_id: &str) {
        self.known.remove(type_id);
    }

    /// Brings the known definitions and the type files in line with the configuration and the
    /// connected devices (`connected`: each connected generic type's definition built from its
    /// device). `prune`: after a change made in the app, and at start, the type files of types
    /// with no data left are deleted. Returns the paths written or deleted.
    pub fn sync(
        &mut self,
        store: &mut Store,
        connected: &BTreeMap<String, Definition>,
        prune: bool,
    ) -> Vec<String> {
        // The type files' definitions (their last good ones while broken) win, then the devices
        // add what they have.
        let mut unusable = Vec::new();
        for id in store.stored_types() {
            if ic_definitions::shipped().iter().any(|d| d.id == id) {
                continue; // shipped definitions come first
            }
            match store.type_file(&id).and_then(|f| f.good) {
                Some(def) => {
                    self.known.insert(id, def.clone());
                }
                None => {
                    self.known.remove(&id);
                    unusable.push(id);
                }
            }
        }
        for (id, now) in connected {
            if unusable.contains(id) {
                continue;
            }
            self.known
                .entry(id.clone())
                .or_insert_with(|| now.clone())
                .merge(now);
        }

        let in_use = store.in_use();
        let mut paths = Vec::new();
        enum Do {
            Write,
            Grow(Option<String>),
            Delete,
        }
        for (id, def) in &self.known {
            let used = in_use.types.contains(id);
            let action = match store.type_file(id) {
                None if used => Do::Write,
                None => continue,
                Some(f) if f.broken => continue,
                Some(f) if used => {
                    if f.good
                        .is_some_and(|g| g.nodes == def.nodes && g.kind == def.kind)
                    {
                        continue;
                    }
                    Do::Grow(store.text(&format!("types/{id}.toml")))
                }
                Some(_) if prune && !in_use.unknown => Do::Delete,
                Some(_) => continue,
            };
            let (result, what) = match action {
                Do::Write => (
                    store.write_type(id, &def.to_toml(None)),
                    "written: the type has a preset, a slot setting or a profile entry",
                ),
                Do::Grow(text) => (
                    store.write_type(id, &def.to_toml(text.as_deref())),
                    "new inputs added, or the kind the device has now",
                ),
                Do::Delete => (
                    store.remove_type(id),
                    "deleted: the type has no preset, slot setting or profile entry left",
                ),
            };
            match result {
                Ok(path) => {
                    tracing::info!("{path}: {what}");
                    paths.push(path);
                }
                Err(e) => tracing::warn!("type file of {id}: {e}"),
            }
        }
        paths
    }

    /// The generic definitions for the GUI (`definitions`): every known type with a connected
    /// device or a usable type file, sorted by type id.
    pub fn list(
        &self,
        store: &Store,
        connected: &BTreeMap<String, Definition>,
    ) -> Vec<TypeDefinition> {
        self.known
            .iter()
            .filter(|(id, _)| {
                connected.contains_key(*id) || store.type_file(id).is_some_and(|f| f.good.is_some())
            })
            .map(|(id, def)| TypeDefinition {
                type_id: id.clone(),
                toml: def.to_toml(None),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use ic_definitions::{Bus, Capability, NodeCodes, NodeFacts};

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ic-types-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    const ID: &str = "usb-1234-5678";
    const TYPE: &str = "types/usb-1234-5678.toml";
    const PRESET: &str = "presets/usb-1234-5678/p.toml";

    /// A generic mouse, with or without its side button.
    fn mouse(side: bool) -> BTreeMap<String, Definition> {
        let mut keys: Vec<u16> = vec![0x110, 0x111];
        if side {
            keys.push(0x113);
        }
        let node = NodeCodes {
            facts: NodeFacts {
                hidraw: false,
                interface: Some(0),
                capabilities: [Capability::Mouse].into(),
            },
            keys: keys.into_iter().collect(),
            rel: [0, 1, 8].into(),
            abs: Default::default(),
        };
        let def = Definition::build_generic(Bus::USB, 0x1234, 0x5678, "Mouse", &[node]);
        BTreeMap::from([(ID.to_owned(), def)])
    }

    fn change(path: &str, base: Option<&str>, text: Option<&str>) -> ic_ipc::Change {
        ic_ipc::Change {
            path: path.into(),
            base: base.map(ic_ipc::version),
            text: text.map(str::to_owned),
        }
    }

    #[test]
    fn a_device_plugged_in_once_leaves_nothing_behind() {
        let dir = scratch("once");
        let mut s = Store::new(dir.clone());
        s.scan();
        let mut t = Types::default();
        assert!(t.sync(&mut s, &mouse(false), true).is_empty());
        assert!(!dir.join(TYPE).exists());
        assert_eq!(t.list(&s, &mouse(false)).len(), 1, "known while connected");
        assert!(t.list(&s, &BTreeMap::new()).is_empty(), "not once gone");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn written_with_data_grown_on_connect_deleted_when_unused() {
        let dir = scratch("life");
        let mut s = Store::new(dir.clone());
        s.scan();
        let mut t = Types::default();
        let connected = mouse(false);
        t.sync(&mut s, &connected, true);
        // The GUI's batch creates the type's first preset: the type file follows, outside it.
        let preset = "version = 1\nname = \"P\"\n";
        let written = s
            .apply(&[change(PRESET, None, Some(preset))], true)
            .unwrap();
        assert_eq!(written.len(), 1, "the step holds the preset only");
        assert_eq!(t.sync(&mut s, &connected, true), [TYPE]);
        let text = fs::read_to_string(dir.join(TYPE)).unwrap();
        assert_eq!(text, connected[ID].to_toml(None));
        assert!(s.scan().paths.is_empty(), "the service's own write");
        assert!(
            t.sync(&mut s, &connected, true).is_empty(),
            "nothing more to do"
        );

        // Unplugged: the stored file is the type's definition.
        assert_eq!(t.list(&s, &BTreeMap::new())[0].toml, text);

        // A hand-edited comment survives the device growing the file.
        let commented = format!("# mine\n{text}");
        put(&dir, TYPE, &commented);
        s.scan();
        assert_eq!(t.sync(&mut s, &mouse(true), false), [TYPE]);
        let grown = fs::read_to_string(dir.join(TYPE)).unwrap();
        assert!(
            grown.starts_with("# mine\n") && grown.contains("BTN_SIDE"),
            "{grown}"
        );

        // The undo of the preset's step: the type file goes after it.
        let undo = change(PRESET, Some(preset), None);
        s.apply(&[undo], false).unwrap();
        assert!(
            t.sync(&mut s, &BTreeMap::new(), false).is_empty(),
            "a hand edit (prune off) deletes nothing"
        );
        assert_eq!(t.sync(&mut s, &BTreeMap::new(), true), [TYPE]);
        assert!(!dir.join(TYPE).exists());
        // Its redo, with no device connected: the file comes back from memory, grown codes and
        // all (the comment isn't kept).
        s.apply(&[change(PRESET, None, Some(preset))], false)
            .unwrap();
        assert_eq!(t.sync(&mut s, &BTreeMap::new(), true), [TYPE]);
        let back = fs::read_to_string(dir.join(TYPE)).unwrap();
        assert!(back.contains("BTN_SIDE"), "{back}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn slot_settings_and_profile_entries_count_and_unreadable_profiles_keep_files() {
        let dir = scratch("data");
        put(
            &dir,
            "device-settings/usb-1234-5678/1.toml",
            "version = 1\nname = \"Mine\"\n",
        );
        let mut s = Store::new(dir.clone());
        s.scan();
        let mut t = Types::default();
        assert_eq!(t.sync(&mut s, &mouse(false), true), [TYPE]);
        fs::remove_file(dir.join("device-settings/usb-1234-5678/1.toml")).unwrap();
        put(
            &dir,
            "profiles/a.toml",
            "version = 1\nname = \"A\"\n[entries]\n\"usb-1234-5678/2\" = \"none-except-global-buttons\"\n",
        );
        s.scan();
        assert!(
            t.sync(&mut s, &BTreeMap::new(), true).is_empty(),
            "an entry"
        );
        // A profile that can't be read might have an entry: nothing is deleted.
        put(&dir, "profiles/a.toml", "version = 1\nname = [\n");
        s.scan();
        assert!(t.sync(&mut s, &BTreeMap::new(), true).is_empty());
        fs::remove_file(dir.join("profiles/a.toml")).unwrap();
        s.scan();
        assert_eq!(t.sync(&mut s, &BTreeMap::new(), true), [TYPE]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_type_files_are_never_touched() {
        let dir = scratch("broken");
        put(&dir, PRESET, "version = 1\nname = \"P\"\n");
        put(&dir, TYPE, "version = 1\nname = \"M\"\nkind = \"mouse\"\n"); // no match, no generic
        let mut s = Store::new(dir.clone());
        s.scan();
        assert!(
            s.problems().iter().any(|p| p.starts_with(TYPE)),
            "{:?}",
            s.problems()
        );
        let mut t = Types::default();
        assert!(t.sync(&mut s, &mouse(true), true).is_empty());
        assert!(t.definition(ID).is_none(), "its devices stay native");
        assert!(t.list(&s, &BTreeMap::new()).is_empty());
        fs::remove_file(dir.join(PRESET)).unwrap();
        s.scan();
        assert!(t.sync(&mut s, &mouse(true), true).is_empty(), "not deleted");
        assert!(dir.join(TYPE).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hand_deleted_type_files_are_forgotten() {
        let dir = scratch("hand");
        put(&dir, PRESET, "version = 1\nname = \"P\"\n");
        put(&dir, TYPE, &mouse(true)[ID].to_toml(None));
        let mut s = Store::new(dir.clone());
        s.scan();
        let mut t = Types::default();
        assert!(t.sync(&mut s, &BTreeMap::new(), true).is_empty());
        assert!(t.definition(ID).is_some());
        fs::remove_file(dir.join(TYPE)).unwrap();
        s.scan();
        t.deleted_by_hand(ID);
        assert!(
            t.sync(&mut s, &BTreeMap::new(), false).is_empty(),
            "not written again"
        );
        // Connected again with its preset: written again from the device.
        assert_eq!(t.sync(&mut s, &mouse(false), false), [TYPE]);
        let _ = fs::remove_dir_all(&dir);
    }
}
