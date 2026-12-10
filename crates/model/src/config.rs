//! Every configuration item the service has loaded, and the rules that read across items:
//! the profile list order and which profile to start on (`SPEC.md` §5.1 Profiles, Long lists;
//! §5.2 Profiles and state).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::device_settings::DeviceSettings;
use crate::ids::SlotRef;
use crate::macros::Macro;
use crate::names::{NameKind, display_name};
use crate::preset::Preset;
use crate::profile::Profile;
use crate::settings::{ProfileSort, Settings};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub settings: Settings,
    pub profiles: BTreeMap<String, Profile>,
    /// By type id, then preset id.
    pub presets: BTreeMap<String, BTreeMap<String, Preset>>,
    pub device_settings: BTreeMap<SlotRef, DeviceSettings>,
    /// The readable macros, by id. Shared: a running macro keeps the version it started with
    /// (`SPEC.md` §5.2 Macros).
    pub macros: BTreeMap<String, Arc<Macro>>,
    /// Slots whose device-settings file couldn't be read, with no last good version: their
    /// devices stay native (`SPEC.md` §5.2 Emergency stop and failures).
    pub broken_device_settings: BTreeSet<SlotRef>,
}

/// Which profile the service starts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartProfile {
    /// The last active profile.
    Last(String),
    /// No last profile (no state file): the first in list order, nothing to report.
    First(String),
    /// The last active profile is gone or unreadable: the first readable one in list order,
    /// reported. `keep_last` is true when it only couldn't be read: the state file keeps its id
    /// until a profile is selected.
    Fallback { id: String, keep_last: bool },
    /// No profile at all: create "Default profile".
    None,
}

impl Config {
    pub fn preset(&self, type_id: &str, id: &str) -> Option<&Preset> {
        self.presets.get(type_id)?.get(id)
    }

    /// A new profile named `base` (numbered if taken, `SPEC.md` §5.1 Names are unique), with
    /// *No preset (except Global buttons)* for every slot that has Global buttons, so it is never
    /// a dead end for them (`SPEC.md` §5.1 Profiles).
    pub fn new_profile(&self, base: &str) -> crate::profile::Profile {
        let taken = |n: &str| {
            self.profiles
                .values()
                .any(|p| crate::names::same_name(&p.name, n))
        };
        let mut profile = crate::profile::Profile::new(crate::names::generate(base, None, taken));
        for (slot, d) in &self.device_settings {
            if !d.global_buttons.is_empty() {
                profile
                    .entries
                    .insert(slot.clone(), crate::profile::Entry::NoPresetExceptGlobal);
            }
        }
        profile
    }

    /// Profile ids in list order: with *Custom*, the custom order first (unknown ids ignored),
    /// then the others A–Z; with *A–Z*, all A–Z by displayed name, ignoring case.
    pub fn profile_order(&self) -> Vec<&str> {
        let mut az: Vec<&str> = self.profiles.keys().map(String::as_str).collect();
        let key = |id: &str| {
            let name = self.profiles.get(id).map_or("", |p| p.name.as_str());
            (
                display_name(name, NameKind::Profile).to_lowercase(),
                id.to_owned(),
            )
        };
        az.sort_by_key(|id| key(id));
        if self.settings.profile_sort == ProfileSort::AZ {
            return az;
        }
        let mut order: Vec<&str> = Vec::new();
        for id in &self.settings.profile_order {
            if let Some((k, _)) = self.profiles.get_key_value(id)
                && !order.contains(&k.as_str())
            {
                order.push(k);
            }
        }
        let rest: Vec<&str> = az.into_iter().filter(|id| !order.contains(id)).collect();
        order.extend(rest);
        order
    }

    /// `last` comes from the state file; `unreadable` lists profile ids whose files exist but
    /// can't be read (`SPEC.md` §5.2 Profiles and state).
    pub fn start_profile(&self, last: Option<&str>, unreadable: &BTreeSet<String>) -> StartProfile {
        if let Some(last) = last
            && self.profiles.contains_key(last)
        {
            return StartProfile::Last(last.to_owned());
        }
        match (self.profile_order().first(), last) {
            (None, _) => StartProfile::None,
            (Some(first), None) => StartProfile::First((*first).to_owned()),
            (Some(first), Some(last)) => StartProfile::Fallback {
                id: (*first).to_owned(),
                keep_last: unreadable.contains(last),
            },
        }
    }

    /// Whether a slot has Global buttons (so *No preset (except Global buttons)* differs from
    /// *No preset* for it).
    pub fn has_global_buttons(&self, slot: &SlotRef) -> bool {
        self.device_settings
            .get(slot)
            .is_some_and(|d| !d.global_buttons.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(names: &[(&str, &str)], order: &[&str], sort: ProfileSort) -> Config {
        let mut c = Config::default();
        for (id, name) in names {
            c.profiles.insert((*id).into(), Profile::new(*name));
        }
        c.settings.profile_order = order.iter().map(|s| (*s).to_owned()).collect();
        c.settings.profile_sort = sort;
        c
    }

    #[test]
    fn profile_order() {
        let names = [("a", "zeta"), ("b", "Alpha"), ("c", "beta"), ("d", "")];
        let c = config(&names, &["c", "gone", "a", "c"], ProfileSort::Custom);
        // Custom first, then the rest A-Z ("Unnamed profile" sorts under U).
        assert_eq!(c.profile_order(), ["c", "a", "b", "d"]);
        let c = config(&names, &["c", "a"], ProfileSort::AZ);
        assert_eq!(c.profile_order(), ["b", "c", "d", "a"]);
    }

    #[test]
    fn start_profile() {
        let c = config(&[("a", "B"), ("b", "A")], &[], ProfileSort::Custom);
        let none = BTreeSet::new();
        assert_eq!(
            c.start_profile(Some("a"), &none),
            StartProfile::Last("a".into())
        );
        assert_eq!(
            c.start_profile(Some("gone"), &none),
            StartProfile::Fallback {
                id: "b".into(),
                keep_last: false
            }
        );
        let broken = BTreeSet::from(["x".to_owned()]);
        assert_eq!(
            c.start_profile(Some("x"), &broken),
            StartProfile::Fallback {
                id: "b".into(),
                keep_last: true
            }
        );
        assert_eq!(
            c.start_profile(None, &none),
            StartProfile::First("b".into())
        );
        assert_eq!(
            Config::default().start_profile(Some("a"), &none),
            StartProfile::None
        );
    }
}
