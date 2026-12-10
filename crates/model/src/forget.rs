//! *Forget this slot* (`SPEC.md` §4.2): what it does to the configuration files, and how the
//! other slots of its type move, for the files, the state and the service's slot memory alike.
//!
//! The forgotten slot's device settings, state and profile entries go. When no slot above it is
//! connected, every slot above it moves down one place (rule 2 forbids it otherwise). Its undo
//! moves them back, unless a device now fills one of the places that moved (see
//! [`Forget::undo_refused`]). Pure: the service passes the files in and writes what comes back.

use std::collections::BTreeMap;

use crate::ids::{ItemPath, PathKind, SlotRef, classify};
use crate::profile::Profile;

/// One *Forget this slot*: the slot, and whether the slots above it moved down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forget {
    pub slot: SlotRef,
    /// No slot above it was connected, so the slots above it moved down one place.
    pub moved: bool,
}

impl Forget {
    /// `connected`: the slots that connected devices fill now. The slot itself must not be one
    /// of them (the caller refuses that).
    pub fn new(slot: SlotRef, connected: &[SlotRef]) -> Forget {
        let moved = !connected
            .iter()
            .any(|c| c.type_id == slot.type_id && c.slot > slot.slot);
        Forget { slot, moved }
    }

    /// Where a slot goes: `None` for the forgotten slot, one place down for a slot above it
    /// when they moved, unchanged otherwise.
    pub fn forward(&self, s: &SlotRef) -> Option<SlotRef> {
        if s.type_id != self.slot.type_id || s.slot < self.slot.slot {
            return Some(s.clone());
        }
        if s.slot == self.slot.slot {
            return None;
        }
        Some(if self.moved {
            SlotRef::new(s.type_id.clone(), s.slot - 1)
        } else {
            s.clone()
        })
    }

    /// The undo of [`Forget::forward`] for a slot that still exists: back up one place for a
    /// slot at or above the forgotten one when they moved.
    pub fn back(&self, s: &SlotRef) -> SlotRef {
        if self.moved && s.type_id == self.slot.type_id && s.slot >= self.slot.slot {
            SlotRef::new(s.type_id.clone(), s.slot + 1)
        } else {
            s.clone()
        }
    }

    /// Whether its undo must be refused: it would move a slot that a connected device fills
    /// (`SPEC.md` §4.2: slots never renumber while devices are connected). When the slots moved,
    /// that is any slot of the type from the forgotten one up: they all move back up one place.
    /// When nothing moved, the undo only puts the forgotten slot's settings back, which a device
    /// filling it now simply gets.
    pub fn undo_refused(&self, connected: &[SlotRef]) -> bool {
        self.moved
            && connected
                .iter()
                .any(|c| c.type_id == self.slot.type_id && c.slot >= self.slot.slot)
    }

    /// Whether doing it again (a redo) must be refused: the slot is connected now, or a slot
    /// that would move down is.
    pub fn redo_refused(&self, connected: &[SlotRef]) -> bool {
        connected.iter().any(|c| {
            c.type_id == self.slot.type_id
                && (c.slot == self.slot.slot || (self.moved && c.slot > self.slot.slot))
        })
    }

    /// Moves a map's entries as the slots move. Returns the forgotten slot's entry.
    pub fn apply_to<V>(&self, map: &mut BTreeMap<SlotRef, V>) -> Option<V> {
        let mut forgotten = None;
        *map = std::mem::take(map)
            .into_iter()
            .filter_map(|(k, v)| match self.forward(&k) {
                Some(k) => Some((k, v)),
                None => {
                    forgotten = Some(v);
                    None
                }
            })
            .collect();
        forgotten
    }

    /// The undo of [`Forget::apply_to`]: the entries move back, and the forgotten slot's entry,
    /// if any, comes back.
    pub fn undo_on<V>(&self, map: &mut BTreeMap<SlotRef, V>, forgotten: Option<V>) {
        *map = std::mem::take(map)
            .into_iter()
            .map(|(k, v)| (self.back(&k), v))
            .collect();
        if let Some(v) = forgotten {
            map.insert(self.slot.clone(), v);
        }
    }

    /// The configuration files it changes (`SPEC.md` §4.2): the forgotten slot's device settings
    /// and profile entries go, the slots above it move down with theirs, and the type file goes
    /// when the type is left with no slot, no preset and no shipped definition (§6.5).
    ///
    /// `files` maps each item file's path to its text (`None`: it can't be read as text).
    /// `keep_type`: the type has a shipped definition, or a slot known otherwise than through the
    /// files (a connected device, a kept virtual pad other than the forgotten slot's).
    ///
    /// Returns each changed path with its new text (`None`: deleted), or the files it can't
    /// change: a profile that can't be read, or a device-settings file that must move and can't
    /// be read.
    pub fn files(
        &self,
        files: &BTreeMap<String, Option<String>>,
        keep_type: bool,
    ) -> Result<Vec<(String, Option<String>)>, Vec<String>> {
        let type_id = &self.slot.type_id;
        let mut out = Vec::new();
        let mut unusable = Vec::new();
        let mut settings: BTreeMap<SlotRef, Option<String>> = BTreeMap::new();
        let mut entries_left = false;
        let mut presets = false;
        let mut type_file = None;
        for (path, text) in files {
            let PathKind::Item(item) = classify(path) else {
                continue;
            };
            match item {
                ItemPath::DeviceSettings(s) if &s.type_id == type_id => {
                    settings.insert(s, text.clone());
                }
                ItemPath::Profile { .. } => {
                    let Some(profile) = text
                        .as_deref()
                        .and_then(|t| Profile::parse(t).ok())
                        .map(|p| p.item)
                    else {
                        unusable.push(path.clone());
                        continue;
                    };
                    let mut moved = profile.clone();
                    self.apply_to(&mut moved.entries);
                    entries_left |= moved.entries.keys().any(|s| &s.type_id == type_id);
                    if moved != profile {
                        out.push((path.clone(), Some(moved.to_toml(text.as_deref()))));
                    }
                }
                ItemPath::Preset { type_id: t, .. } if &t == type_id => presets = true,
                ItemPath::Type { type_id: t } if &t == type_id => type_file = Some(path.clone()),
                _ => {}
            }
        }
        // An unreadable file can't be moved: its text isn't known.
        for (s, text) in &settings {
            if text.is_none() && self.forward(s).is_some_and(|to| to != *s) {
                unusable.push(ItemPath::DeviceSettings(s.clone()).path());
            }
        }
        if !unusable.is_empty() {
            unusable.sort();
            return Err(unusable);
        }
        let mut moved = settings.clone();
        self.apply_to(&mut moved);
        let places: std::collections::BTreeSet<&SlotRef> =
            settings.keys().chain(moved.keys()).collect();
        for s in places {
            let after = moved.get(s);
            if settings.get(s) != after {
                let path = ItemPath::DeviceSettings(s.clone()).path();
                out.push((path, after.cloned().flatten()));
            }
        }
        if let Some(path) = type_file
            && !keep_type
            && !presets
            && moved.is_empty()
            && !entries_left
        {
            out.push((path, None));
        }
        out.sort();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: u32) -> SlotRef {
        SlotRef::new("pad", n)
    }

    fn files(list: &[(&str, &str)]) -> BTreeMap<String, Option<String>> {
        list.iter()
            .map(|(p, t)| ((*p).to_owned(), Some((*t).to_owned())))
            .collect()
    }

    const PROFILE: &str = "version = 1\nname = \"P\"\n\n[entries]\n# player 1\n\"pad/1\" = \"a\"\n\
                           \"pad/2\" = \"b\"\n\"pad/3\" = \"c\"\n\"mouse/1\" = \"m\"\n";

    #[test]
    fn slots_above_move_down_unless_one_is_connected() {
        let f = Forget::new(s(2), &[s(1)]);
        assert!(f.moved);
        assert_eq!(f.forward(&s(1)), Some(s(1)));
        assert_eq!(f.forward(&s(2)), None);
        assert_eq!(f.forward(&s(4)), Some(s(3)));
        assert_eq!(
            f.forward(&SlotRef::new("mouse", 4)),
            Some(SlotRef::new("mouse", 4))
        );
        assert_eq!(f.back(&s(3)), s(4));
        assert_eq!(f.back(&s(1)), s(1));
        // Slot 3 is connected: nothing moves (rule 2).
        let f = Forget::new(s(2), &[s(3), SlotRef::new("mouse", 5)]);
        assert!(!f.moved);
        assert_eq!(f.forward(&s(4)), Some(s(4)));
        assert_eq!(f.back(&s(4)), s(4));
    }

    #[test]
    fn maps_move_and_move_back() {
        let f = Forget::new(s(1), &[]);
        let before: BTreeMap<SlotRef, &str> =
            BTreeMap::from([(s(1), "one"), (s(2), "two"), (s(4), "four")]);
        let mut m = before.clone();
        assert_eq!(f.apply_to(&mut m), Some("one"));
        assert_eq!(m, BTreeMap::from([(s(1), "two"), (s(3), "four")]));
        f.undo_on(&mut m, Some("one"));
        assert_eq!(m, before);
    }

    #[test]
    fn the_undo_is_refused_when_a_device_fills_a_place_that_moved() {
        let f = Forget::new(s(1), &[]);
        assert!(f.moved);
        // A device now fills slot 1 (slot 2 moved there) or a slot above: refused.
        assert!(f.undo_refused(&[s(1)]));
        assert!(f.undo_refused(&[s(3)]));
        assert!(!f.undo_refused(&[SlotRef::new("mouse", 1)]));
        assert!(!f.undo_refused(&[]));
        // Nothing moved: a device in the forgotten slot just gets its settings back.
        let f = Forget::new(s(1), &[s(2)]);
        assert!(!f.undo_refused(&[s(1), s(2)]));
        // A redo needs the slot free, and the slots above too when they move.
        assert!(f.redo_refused(&[s(1)]));
        assert!(!f.redo_refused(&[s(2)]));
        assert!(Forget::new(s(1), &[]).redo_refused(&[s(2)]));
    }

    #[test]
    fn files_move_down_with_their_entries_and_keep_comments() {
        let f = Forget::new(s(2), &[s(1)]);
        let changes = f
            .files(
                &files(&[
                    ("profiles/p.toml", PROFILE),
                    ("profiles/q.toml", "version = 1\nname = \"Q\"\n"),
                    (
                        "device-settings/pad/1.toml",
                        "version = 1\nname = \"One\"\n",
                    ),
                    (
                        "device-settings/pad/2.toml",
                        "version = 1\nname = \"Two\"\n",
                    ),
                    (
                        "device-settings/pad/4.toml",
                        "version = 1\nname = \"Four\"\n",
                    ),
                    (
                        "device-settings/mouse/2.toml",
                        "version = 1\nname = \"M\"\n",
                    ),
                    ("presets/pad/a.toml", "version = 1\nname = \"A\"\n"),
                    ("types/pad.toml", "version = 1\n"),
                ]),
                false,
            )
            .unwrap();
        let paths: Vec<&str> = changes.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(
            paths,
            [
                "device-settings/pad/2.toml",
                "device-settings/pad/3.toml",
                "device-settings/pad/4.toml",
                "profiles/p.toml",
            ],
            "the type has presets: its file stays"
        );
        assert_eq!(changes[0].1, None, "slot 2 had no slot 3 to take its place");
        assert_eq!(
            changes[1].1.as_deref(),
            Some("version = 1\nname = \"Four\"\n")
        );
        assert_eq!(changes[2].1, None);
        let p = changes[3].1.as_deref().unwrap();
        assert!(p.contains("# player 1\n\"pad/1\" = \"a\""), "{p}");
        let entries = Profile::parse(p).unwrap().item.entries;
        assert_eq!(
            entries,
            BTreeMap::from([
                (s(1), crate::profile::Entry::Preset("a".into())),
                (s(2), crate::profile::Entry::Preset("c".into())),
                (
                    SlotRef::new("mouse", 1),
                    crate::profile::Entry::Preset("m".into())
                ),
            ])
        );
    }

    #[test]
    fn the_type_file_goes_with_the_last_slot_of_a_type_without_presets() {
        let list = [
            (
                "device-settings/pad/1.toml",
                "version = 1\nname = \"One\"\n",
            ),
            ("types/pad.toml", "version = 1\n"),
        ];
        let f = Forget::new(s(1), &[]);
        assert_eq!(
            f.files(&files(&list), false).unwrap(),
            [
                ("device-settings/pad/1.toml".to_owned(), None),
                ("types/pad.toml".to_owned(), None),
            ]
        );
        // A shipped type, or one with another slot known (a kept pad, a connected device).
        assert_eq!(f.files(&files(&list), true).unwrap().len(), 1);
        // A profile entry for another slot keeps it too.
        let mut more = files(&list);
        more.insert(
            "profiles/p.toml".into(),
            Some("version = 1\nname = \"P\"\n[entries]\n\"pad/3\" = \"x\"\n".into()),
        );
        let changes = f.files(&more, false).unwrap();
        assert!(
            !changes.iter().any(|(p, _)| p == "types/pad.toml"),
            "{changes:?}"
        );
    }

    #[test]
    fn unreadable_profiles_and_settings_that_must_move_stop_it() {
        let f = Forget::new(s(1), &[]);
        let mut list = files(&[("profiles/p.toml", "version = 1\nname = ")]);
        list.insert("device-settings/pad/2.toml".into(), None);
        list.insert("device-settings/pad/1.toml".into(), None);
        assert_eq!(
            f.files(&list, true),
            Err(vec![
                "device-settings/pad/2.toml".to_owned(),
                "profiles/p.toml".to_owned()
            ])
        );
        // The forgotten slot's own unreadable file is just deleted.
        let list = BTreeMap::from([("device-settings/pad/1.toml".to_owned(), None)]);
        assert_eq!(
            f.files(&list, true).unwrap(),
            [("device-settings/pad/1.toml".to_owned(), None)]
        );
    }
}
