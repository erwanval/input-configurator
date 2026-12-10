//! Deleting a preset, a profile or a macro, alone or several at once: what uses it, and what
//! deleting it cascades to (`SPEC.md` §5.2 Profiles and state, Deleting; §5.1 Macros; ADR 0022:
//! the rules live here, the GUI previews them and sends the result as one batch).
//!
//! Deleting is blocked while the item is in use; the dialog's one-click option (*Switch them to No
//! preset and delete*, *Unbind from all buttons and delete*) unbinds and deletes in one step,
//! which is what [`delete_preset`] and [`delete_profile`] compute. [`preset_uses`] and
//! [`profile_uses`] tell the dialog whether it's blocked and what to list.
//!
//! **Unbinding** resets a preset's mapping to *Default* with *Normal* (it is removed from the
//! preset), and turns a Global button off (it is removed from the slot's device settings, so each
//! preset's own mapping for that button comes back).
//!
//! Pure: it reads the [`Config`] the GUI has and returns whole items; the GUI writes each with
//! its `to_toml(existing)` to keep comments. Items the configuration couldn't read aren't in the
//! [`Config`], so their uses aren't seen; a missing target already acts as *Default* (`SPEC.md`
//! §5.2 Profiles and state).

use std::fmt;

use ic_codes::InputId;

use crate::config::Config;
use crate::device_settings::DeviceSettings;
use crate::ids::{ItemPath, SlotRef};
use crate::mapping::{Action, Mapping, Mappings, PresetAction, PresetTarget, ProfileAction};
use crate::preset::Preset;
use crate::profile::{Entry, Profile};
use crate::settings::Settings;

/// Where a button's mapping lives.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ButtonPlace {
    Preset { type_id: String, id: String },
    GlobalButton(SlotRef),
}

/// A button whose mapping points at the item being deleted.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ButtonUse {
    pub place: ButtonPlace,
    pub input: InputId,
}

/// What uses a preset (`SPEC.md` §5.2 Deleting: "A preset is in use when a profile uses it, a
/// button or Global button switches to it, or a cycle list contains it").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PresetUses {
    /// Profile entries on it: (profile id, slot), by profile id then slot.
    pub profiles: Vec<(String, SlotRef)>,
    /// Buttons and Global buttons with *this device's preset → it*.
    pub fixed: Vec<ButtonUse>,
    /// Buttons and Global buttons whose preset cycle list contains it.
    pub cycles: Vec<ButtonUse>,
}

impl PresetUses {
    /// Deleting is blocked: the dialog lists the uses and offers *Switch them to No preset and
    /// delete* when [`PresetUses::profiles`] isn't empty, otherwise *Unbind from all buttons and
    /// delete*.
    pub fn in_use(&self) -> bool {
        !self.profiles.is_empty() || !self.fixed.is_empty() || !self.cycles.is_empty()
    }
}

/// What uses a profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileUses {
    /// Buttons and Global buttons with *Profile → it*.
    pub fixed: Vec<ButtonUse>,
    /// Buttons and Global buttons whose profile cycle list contains it.
    pub cycles: Vec<ButtonUse>,
}

impl ProfileUses {
    /// Deleting is blocked, with *Unbind from all buttons and delete*. Only *Profile → it* blocks
    /// (`SPEC.md` §5.2 Deleting, A profile: "If buttons have a *Profile → X* action pointing at
    /// it, deletion is blocked"); the spec removes it from cycle lists without blocking, unlike a
    /// preset. The dialog can still list [`ProfileUses::cycles`].
    pub fn in_use(&self) -> bool {
        !self.fixed.is_empty()
    }
}

/// What a deletion changes, as whole items for one batch (ADR 0022). Only items that change are
/// listed; each list is in id order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deletion {
    /// Changed profiles: (id, new profile).
    pub profiles: Vec<(String, Profile)>,
    /// Changed presets: (type id, id, new preset).
    pub presets: Vec<(String, String, Preset)>,
    /// Changed device settings that still differ from the defaults. Those left at their defaults
    /// are in [`Deletion::deleted`] instead (`SPEC.md` §6.5).
    pub device_settings: Vec<(SlotRef, DeviceSettings)>,
    /// The new settings, when the custom profile order lists the deleted profile. The caller
    /// leaves it out of the batch while `settings.toml` is broken (the order isn't used then,
    /// `SPEC.md` §5.1 Long lists).
    pub settings: Option<Settings>,
    /// Files to delete: the item itself first, then device settings back to their defaults.
    pub deleted: Vec<ItemPath>,
    /// Cycle lists left empty by the deletion, for the "no way back" warning (`SPEC.md` §5.1
    /// Profiles). They stay empty.
    pub emptied_cycles: Vec<ButtonUse>,
    /// The profile the service switches to: set when the deleted profile is the active one.
    pub next_active: Option<String>,
}

/// The last remaining profile can't be deleted (`SPEC.md` §5.2 Deleting, A profile).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastProfile;

impl fmt::Display for LastProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the last profile can't be deleted")
    }
}

impl std::error::Error for LastProfile {}

/// How a mapping points at the item being deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ref {
    Fixed,
    Cycle,
}

fn preset_ref(m: &Mapping, id: &str) -> Option<Ref> {
    match &m.action {
        Action::Preset(PresetAction::Fixed(PresetTarget::Preset(t))) if t == id => Some(Ref::Fixed),
        Action::Preset(PresetAction::Cycle(list))
            if list
                .iter()
                .any(|t| matches!(t, PresetTarget::Preset(t) if t == id)) =>
        {
            Some(Ref::Cycle)
        }
        _ => None,
    }
}

fn profile_ref(m: &Mapping, id: &str) -> Option<Ref> {
    match &m.action {
        Action::Profile(ProfileAction::Fixed(t)) if t == id => Some(Ref::Fixed),
        Action::Profile(ProfileAction::Cycle(list)) if list.iter().any(|t| t == id) => {
            Some(Ref::Cycle)
        }
        _ => None,
    }
}

/// The mapping with `id` removed from its cycle list, and whether the list is now empty.
fn without_preset(m: &Mapping, id: &str) -> (Mapping, bool) {
    let mut m = m.clone();
    let mut empty = false;
    if let Action::Preset(PresetAction::Cycle(list)) = &mut m.action {
        list.retain(|t| !matches!(t, PresetTarget::Preset(t) if t == id));
        empty = list.is_empty();
    }
    (m, empty)
}

fn without_profile(m: &Mapping, id: &str) -> (Mapping, bool) {
    let mut m = m.clone();
    let mut empty = false;
    if let Action::Profile(ProfileAction::Cycle(list)) = &mut m.action {
        list.retain(|t| t != id);
        empty = list.is_empty();
    }
    (m, empty)
}

/// Every button mapping a deletion can touch: the presets and the Global buttons of `type_id`'s
/// slots (all types for `None`), except the preset being deleted (`skip`), whose own buttons go
/// with it.
fn buttons<'a>(
    config: &'a Config,
    type_id: Option<&'a str>,
    skip: Option<(&'a str, &'a str)>,
) -> impl Iterator<Item = (ButtonPlace, &'a Mappings)> + 'a {
    let of_type = move |t: &str| type_id.is_none_or(|w| w == t);
    let presets = config
        .presets
        .iter()
        .filter(move |(t, _)| of_type(t))
        .flat_map(move |(t, presets)| {
            presets
                .iter()
                .filter(move |(id, _)| skip != Some((t.as_str(), id.as_str())))
                .map(move |(id, p)| {
                    (
                        ButtonPlace::Preset {
                            type_id: t.clone(),
                            id: id.clone(),
                        },
                        &p.mappings,
                    )
                })
        });
    let globals = config
        .device_settings
        .iter()
        .filter(move |(s, _)| of_type(&s.type_id))
        .map(|(s, d)| (ButtonPlace::GlobalButton(s.clone()), &d.global_buttons));
    presets.chain(globals)
}

fn uses_in<'a>(
    config: &'a Config,
    type_id: Option<&'a str>,
    skip: Option<(&'a str, &'a str)>,
    refers: impl Fn(&Mapping) -> Option<Ref>,
) -> (Vec<ButtonUse>, Vec<ButtonUse>) {
    let (mut fixed, mut cycles) = (Vec::new(), Vec::new());
    for (place, mappings) in buttons(config, type_id, skip) {
        for (input, m) in mappings {
            let used = ButtonUse {
                place: place.clone(),
                input: input.clone(),
            };
            match refers(m) {
                Some(Ref::Fixed) => fixed.push(used),
                Some(Ref::Cycle) => cycles.push(used),
                None => {}
            }
        }
    }
    (fixed, cycles)
}

/// What uses preset `id` of type `type_id`. The preset's own buttons don't count: they are
/// deleted with it. A temporary preset isn't a use (it's state, not configuration): deleting a
/// preset active only as a temporary preset isn't blocked, and the service ends the override
/// when the preset disappears (`SPEC.md` §5.2 Temporary device preset).
pub fn preset_uses(config: &Config, type_id: &str, id: &str) -> PresetUses {
    let profiles = config
        .profiles
        .iter()
        .flat_map(|(pid, p)| {
            p.entries
                .iter()
                .filter(|(s, e)| s.type_id == type_id && matches!(e, Entry::Preset(e) if e == id))
                .map(move |(s, _)| (pid.clone(), s.clone()))
        })
        .collect();
    let (fixed, cycles) = uses_in(config, Some(type_id), Some((type_id, id)), |m| {
        preset_ref(m, id)
    });
    PresetUses {
        profiles,
        fixed,
        cycles,
    }
}

/// What uses profile `id`: buttons of any preset and Global buttons of any slot.
pub fn profile_uses(config: &Config, id: &str) -> ProfileUses {
    let (fixed, cycles) = uses_in(config, None, None, |m| profile_ref(m, id));
    ProfileUses { fixed, cycles }
}

/// Unbinds or edits the buttons `edit` returns a change for, adding the changed items to `out`.
/// `edit` answers `None` to keep a mapping, `Some((None, _))` to unbind it, `Some((Some(m),
/// emptied))` to replace it.
fn edit_buttons(
    config: &Config,
    type_id: Option<&str>,
    skip: Option<(&str, &str)>,
    edit: impl Fn(&Mapping) -> Option<(Option<Mapping>, bool)>,
    out: &mut Deletion,
) {
    let apply = |place: &ButtonPlace, mappings: &Mappings, out: &mut Deletion| {
        let mut new = mappings.clone();
        for (input, m) in mappings {
            let Some((replace, emptied)) = edit(m) else {
                continue;
            };
            match replace {
                None => {
                    new.remove(input);
                }
                Some(r) => {
                    new.insert(input.clone(), r);
                }
            }
            if emptied {
                out.emptied_cycles.push(ButtonUse {
                    place: place.clone(),
                    input: input.clone(),
                });
            }
        }
        (new != *mappings).then_some(new)
    };
    for (place, mappings) in buttons(config, type_id, skip) {
        let Some(new) = apply(&place, mappings, out) else {
            continue;
        };
        match place {
            ButtonPlace::Preset { type_id, id } => {
                let mut preset = config.presets[&type_id][&id].clone();
                preset.mappings = new;
                out.presets.push((type_id, id, preset));
            }
            ButtonPlace::GlobalButton(slot) => {
                let mut d = config.device_settings[&slot].clone();
                d.global_buttons = new;
                if d.is_default() {
                    out.deleted.push(ItemPath::DeviceSettings(slot));
                } else {
                    out.device_settings.push((slot, d));
                }
            }
        }
    }
}

/// Deletes preset `id` of type `type_id`, unbinding everything that uses it (`SPEC.md` §5.2
/// Deleting, A preset is in use):
/// - every profile entry on it goes to *No preset* (the entry is removed), or to *No preset
///   (except Global buttons)* when the slot still has Global buttons after the unbinding, as
///   with *New profile*. A slot whose device-settings file can't be read gets *No preset
///   (except Global buttons)* too: whether it has Global buttons isn't known, and for a slot
///   without them it means *No preset* (`SPEC.md` §5.1 Remapping model);
/// - buttons and Global buttons of that type with *this device's preset → it* are unbound;
/// - it is removed from every preset cycle list of that type; lists left empty are reported;
/// - its file is deleted.
///
/// The preset needn't be readable: a broken preset's file is deleted the same way.
pub fn delete_preset(config: &Config, type_id: &str, id: &str) -> Deletion {
    let mut out = Deletion {
        deleted: vec![ItemPath::Preset {
            type_id: type_id.to_owned(),
            id: id.to_owned(),
        }],
        ..Deletion::default()
    };
    edit_buttons(
        config,
        Some(type_id),
        Some((type_id, id)),
        |m| match preset_ref(m, id)? {
            Ref::Fixed => Some((None, false)),
            Ref::Cycle => {
                let (m, empty) = without_preset(m, id);
                Some((Some(m), empty))
            }
        },
        &mut out,
    );
    // Global buttons after the unbinding: changed device settings, minus the deleted ones.
    let has_global = |slot: &SlotRef| {
        if config.broken_device_settings.contains(slot) {
            return true;
        }
        if out
            .deleted
            .contains(&ItemPath::DeviceSettings(slot.clone()))
        {
            return false;
        }
        match out.device_settings.iter().find(|(s, _)| s == slot) {
            Some((_, d)) => !d.global_buttons.is_empty(),
            None => config.has_global_buttons(slot),
        }
    };
    let mut profiles = Vec::new();
    for (pid, profile) in &config.profiles {
        let mut new = profile.clone();
        for (slot, entry) in &profile.entries {
            if slot.type_id != type_id || !matches!(entry, Entry::Preset(e) if e == id) {
                continue;
            }
            if has_global(slot) {
                new.entries
                    .insert(slot.clone(), Entry::NoPresetExceptGlobal);
            } else {
                new.entries.remove(slot);
            }
        }
        if new != *profile {
            profiles.push((pid.clone(), new));
        }
    }
    out.profiles = profiles;
    out
}

/// What uses macro `id` (`SPEC.md` §5.1 Macros, Deleting a macro): buttons of any preset and
/// Global buttons of any slot with *Macro → it*.
pub fn macro_uses(config: &Config, id: &str) -> Vec<ButtonUse> {
    uses_in(config, None, None, |m| {
        matches!(&m.action, Action::Macro(x) if x == id).then_some(Ref::Fixed)
    })
    .0
}

/// Deletes macro `id`, unbinding the buttons that use it (*Unbind from all buttons and delete*):
/// each goes back to *Default* with *Normal*, and a Global button is turned off. The macro needn't
/// be readable.
pub fn delete_macro(config: &Config, id: &str) -> Deletion {
    let mut out = Deletion {
        deleted: vec![ItemPath::Macro { id: id.to_owned() }],
        ..Deletion::default()
    };
    edit_buttons(
        config,
        None,
        None,
        |m| matches!(&m.action, Action::Macro(x) if x == id).then_some((None, false)),
        &mut out,
    );
    out
}

/// An item of a multi-selection in an item list (`SPEC.md` §5.1 Profiles, Multi-select).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Item {
    Preset { type_id: String, id: String },
    Profile(String),
    Macro(String),
}

/// What a bulk *Delete* does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bulk {
    /// Every deletion and its cascade, as one batch (one undo step, `SPEC.md` §5.2 Undo and
    /// redo).
    pub deletion: Deletion,
    /// A selected profile kept because it would have been the last one.
    pub kept_last: Option<String>,
}

impl Deletion {
    /// `config` after this deletion.
    pub fn apply(&self, config: &mut Config) {
        for (id, p) in &self.profiles {
            config.profiles.insert(id.clone(), p.clone());
        }
        for (t, id, p) in &self.presets {
            config
                .presets
                .entry(t.clone())
                .or_default()
                .insert(id.clone(), p.clone());
        }
        for (slot, d) in &self.device_settings {
            config.device_settings.insert(slot.clone(), d.clone());
        }
        if let Some(s) = &self.settings {
            config.settings = s.clone();
        }
        for item in &self.deleted {
            match item {
                ItemPath::Profile { id } => {
                    config.profiles.remove(id);
                }
                ItemPath::Preset { type_id, id } => {
                    if let Some(ps) = config.presets.get_mut(type_id) {
                        ps.remove(id);
                    }
                }
                ItemPath::Macro { id } => {
                    config.macros.remove(id);
                }
                ItemPath::DeviceSettings(slot) => {
                    config.device_settings.remove(slot);
                }
                ItemPath::Settings | ItemPath::Type { .. } => {}
            }
        }
    }

    /// This deletion, then `later` (computed on the configuration this one leaves), as one.
    fn then(mut self, later: Deletion) -> Deletion {
        fn merge<K: PartialEq, V>(into: &mut Vec<(K, V)>, from: Vec<(K, V)>) {
            for (k, v) in from {
                match into.iter_mut().find(|(x, _)| *x == k) {
                    Some(slot) => slot.1 = v,
                    None => into.push((k, v)),
                }
            }
        }
        merge(&mut self.profiles, later.profiles);
        merge(&mut self.device_settings, later.device_settings);
        for (t, id, p) in later.presets {
            match self
                .presets
                .iter_mut()
                .find(|(a, b, _)| *a == t && *b == id)
            {
                Some(slot) => slot.2 = p,
                None => self.presets.push((t, id, p)),
            }
        }
        if later.settings.is_some() {
            self.settings = later.settings;
        }
        self.deleted.extend(later.deleted);
        self.emptied_cycles.extend(later.emptied_cycles);
        if later.next_active.is_some() {
            self.next_active = later.next_active;
        }
        // A changed item deleted afterwards is only deleted; so is a cycle list it held.
        let gone = |p: &ItemPath| self.deleted.contains(p);
        self.profiles
            .retain(|(id, _)| !gone(&ItemPath::Profile { id: id.clone() }));
        self.presets.retain(|(t, id, _)| {
            !gone(&ItemPath::Preset {
                type_id: t.clone(),
                id: id.clone(),
            })
        });
        self.device_settings
            .retain(|(s, _)| !gone(&ItemPath::DeviceSettings(s.clone())));
        self.emptied_cycles.retain(|u| match &u.place {
            ButtonPlace::Preset { type_id, id } => !gone(&ItemPath::Preset {
                type_id: type_id.clone(),
                id: id.clone(),
            }),
            ButtonPlace::GlobalButton(s) => !gone(&ItemPath::DeviceSettings(s.clone())),
        });
        self.profiles.sort_by(|a, b| a.0.cmp(&b.0));
        self.presets.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        self.device_settings.sort_by(|a, b| a.0.cmp(&b.0));
        self
    }
}

/// Deletes several items in one step (`SPEC.md` §5.1 Profiles, Multi-select: "each item follows
/// its own deletion rule"): each one unbinds what uses it, as when deleted alone, computed on
/// what the previous ones left. A profile that would be the last one is kept and reported.
/// `active` is the active profile.
pub fn delete_many(config: &Config, items: &[Item], active: Option<&str>) -> Bulk {
    let mut config = config.clone();
    let mut active = active.map(str::to_owned);
    let mut out = Bulk::default();
    for item in items {
        let d = match item {
            Item::Preset { type_id, id } => delete_preset(&config, type_id, id),
            Item::Macro(id) => delete_macro(&config, id),
            Item::Profile(id) => match delete_profile(&config, id, active.as_deref()) {
                Ok(d) => d,
                Err(LastProfile) => {
                    out.kept_last = Some(id.clone());
                    continue;
                }
            },
        };
        d.apply(&mut config);
        if let Some(next) = &d.next_active {
            active = Some(next.clone());
        }
        out.deletion = std::mem::take(&mut out.deletion).then(d);
    }
    out
}

/// The profile after `id` in list order ([`Config::profile_order`]), wrapping around; the
/// first one when `id` isn't in the list. `None` when no other profile exists. The service
/// switches to it on its own when the active profile is deleted.
pub fn profile_after(config: &Config, id: &str) -> Option<String> {
    let order = config.profile_order();
    let at = order.iter().position(|p| *p == id).map_or(0, |i| i + 1);
    order
        .iter()
        .cycle()
        .skip(at)
        .take(order.len())
        .find(|p| **p != id)
        .map(|p| (*p).to_owned())
}

/// Deletes profile `id`, unbinding the buttons that switch to it (`SPEC.md` §5.2 Deleting, A
/// profile): its presets are kept; buttons and Global buttons with *Profile → it* are unbound;
/// it is removed from every profile cycle list (lists left empty are reported); its file is
/// deleted and its id dropped from the custom order. `active` is the active profile: when it's
/// this one, [`Deletion::next_active`] is the next one in list order.
///
/// Refused when no other readable profile would remain. The profile needn't be readable itself.
pub fn delete_profile(
    config: &Config,
    id: &str,
    active: Option<&str>,
) -> Result<Deletion, LastProfile> {
    if !config.profiles.keys().any(|p| p != id) {
        return Err(LastProfile);
    }
    let mut out = Deletion {
        deleted: vec![ItemPath::Profile { id: id.to_owned() }],
        next_active: (active == Some(id))
            .then(|| profile_after(config, id))
            .flatten(),
        ..Deletion::default()
    };
    edit_buttons(
        config,
        None,
        None,
        |m| match profile_ref(m, id)? {
            Ref::Fixed => Some((None, false)),
            Ref::Cycle => {
                let (m, empty) = without_profile(m, id);
                Some((Some(m), empty))
            }
        },
        &mut out,
    );
    // Only this id goes: an unreadable profile's id keeps its place in the order.
    if config.settings.profile_order.iter().any(|p| p == id) {
        let mut settings = config.settings.clone();
        settings.profile_order.retain(|p| p != id);
        out.settings = Some(settings);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ProfileSort;

    const T: &str = "pad";

    fn input(s: &str) -> InputId {
        InputId::parse(s).unwrap()
    }

    fn action(a: Action) -> Mapping {
        Mapping {
            action: a,
            ..Mapping::default()
        }
    }

    fn to_preset(id: &str) -> Mapping {
        action(Action::Preset(PresetAction::Fixed(PresetTarget::Preset(
            id.into(),
        ))))
    }

    fn preset_cycle(ids: &[&str]) -> Mapping {
        action(Action::Preset(PresetAction::Cycle(
            ids.iter()
                .map(|i| match *i {
                    "none" => PresetTarget::NoPreset,
                    i => PresetTarget::Preset(i.into()),
                })
                .collect(),
        )))
    }

    fn to_profile(id: &str) -> Mapping {
        action(Action::Profile(ProfileAction::Fixed(id.into())))
    }

    fn profile_cycle(ids: &[&str]) -> Mapping {
        action(Action::Profile(ProfileAction::Cycle(
            ids.iter().map(|i| (*i).to_owned()).collect(),
        )))
    }

    fn preset(maps: &[(&str, Mapping)]) -> Preset {
        let mut p = Preset::new("P");
        for (i, m) in maps {
            p.mappings.insert(input(i), m.clone());
        }
        p
    }

    fn globals(name: Option<&str>, maps: &[(&str, Mapping)]) -> DeviceSettings {
        let mut d = DeviceSettings {
            name: name.map(str::to_owned),
            ..DeviceSettings::default()
        };
        for (i, m) in maps {
            d.global_buttons.insert(input(i), m.clone());
        }
        d
    }

    fn slot(n: u32) -> SlotRef {
        SlotRef::new(T, n)
    }

    fn uses(place: ButtonPlace, i: &str) -> ButtonUse {
        ButtonUse {
            place,
            input: input(i),
        }
    }

    fn in_preset(t: &str, id: &str) -> ButtonPlace {
        ButtonPlace::Preset {
            type_id: t.into(),
            id: id.into(),
        }
    }

    /// Pad presets a (deleted), b, c; slot 1 with only a Global button switching to a, slot 2
    /// with a name and a Global button cycling, slot 3 with an unrelated Global button.
    fn preset_config() -> Config {
        let mut c = Config::default();
        let pads = c.presets.entry(T.into()).or_default();
        pads.insert(
            "a".into(),
            preset(&[
                ("main/BTN_SOUTH", to_preset("a")),
                ("main/BTN_EAST", preset_cycle(&["a", "b"])),
            ]),
        );
        pads.insert(
            "b".into(),
            preset(&[
                ("main/BTN_SOUTH", to_preset("a")),
                ("main/BTN_EAST", preset_cycle(&["a", "none", "a"])),
                ("main/BTN_WEST", preset_cycle(&["a"])),
                ("main/BTN_NORTH", to_preset("c")),
            ]),
        );
        pads.insert(
            "c".into(),
            preset(&[(
                "main/BTN_NORTH",
                action(Action::Key(vec![
                    ic_codes::Code::from_name("KEY_A").unwrap(),
                ])),
            )]),
        );
        // Another type with a preset of the same id: never touched.
        c.presets
            .entry("mouse".into())
            .or_default()
            .insert("x".into(), preset(&[("main/BTN_SIDE", to_preset("a"))]));
        c.device_settings
            .insert(slot(1), globals(None, &[("main/BTN_MODE", to_preset("a"))]));
        c.device_settings.insert(
            slot(2),
            globals(Some("Guest"), &[("main/BTN_MODE", preset_cycle(&["a"]))]),
        );
        c.device_settings.insert(
            slot(3),
            globals(None, &[("main/BTN_MODE", Mapping::default())]),
        );
        let mut p = Profile::new("One");
        for n in 1..=4 {
            p.entries.insert(slot(n), Entry::Preset("a".into()));
        }
        p.entries
            .insert(SlotRef::new("mouse", 1), Entry::Preset("a".into()));
        c.profiles.insert("p1".into(), p);
        let mut p = Profile::new("Two");
        p.entries.insert(slot(1), Entry::Preset("b".into()));
        c.profiles.insert("p2".into(), p);
        c
    }

    #[test]
    fn what_uses_a_preset() {
        let c = preset_config();
        let u = preset_uses(&c, T, "a");
        assert!(u.in_use());
        assert_eq!(
            u.profiles,
            (1..=4)
                .map(|n| ("p1".to_owned(), slot(n)))
                .collect::<Vec<_>>(),
            "the mouse slot's entry names a mouse preset"
        );
        assert_eq!(
            u.fixed,
            [
                uses(in_preset(T, "b"), "main/BTN_SOUTH"),
                uses(ButtonPlace::GlobalButton(slot(1)), "main/BTN_MODE"),
            ],
            "a's own buttons go with it; the mouse preset's target is a mouse preset"
        );
        assert_eq!(
            u.cycles,
            [
                uses(in_preset(T, "b"), "main/BTN_EAST"),
                uses(in_preset(T, "b"), "main/BTN_WEST"),
                uses(ButtonPlace::GlobalButton(slot(2)), "main/BTN_MODE"),
            ]
        );
        // c: only a fixed target, no profile.
        let u = preset_uses(&c, T, "c");
        assert_eq!((u.profiles.len(), u.fixed.len(), u.cycles.len()), (0, 1, 0));
        assert!(!preset_uses(&c, T, "unused").in_use());
    }

    #[test]
    fn deleting_a_preset_unbinds_and_switches_to_no_preset() {
        let c = preset_config();
        let d = delete_preset(&c, T, "a");
        assert_eq!(
            d.deleted,
            [
                ItemPath::Preset {
                    type_id: T.into(),
                    id: "a".into()
                },
                ItemPath::DeviceSettings(slot(1)),
            ],
            "slot 1's only Global button is turned off: its file is back to defaults"
        );
        // Slot 2 keeps its name and its (now empty) cycle; slot 3 is unchanged.
        assert_eq!(
            d.device_settings,
            [(
                slot(2),
                globals(Some("Guest"), &[("main/BTN_MODE", preset_cycle(&[]))])
            )]
        );
        assert_eq!(
            d.presets,
            [(
                T.to_owned(),
                "b".to_owned(),
                preset(&[
                    ("main/BTN_EAST", preset_cycle(&["none"])),
                    ("main/BTN_WEST", preset_cycle(&[])),
                    ("main/BTN_NORTH", to_preset("c")),
                ])
            )],
            "the fixed target is unbound, both copies leave the cycle"
        );
        assert_eq!(
            d.emptied_cycles,
            [
                uses(in_preset(T, "b"), "main/BTN_WEST"),
                uses(ButtonPlace::GlobalButton(slot(2)), "main/BTN_MODE"),
            ]
        );
        // Slots 2 and 3 still have Global buttons; slot 1 lost its own, slot 4 never had any.
        let mut p1 = c.profiles["p1"].clone();
        p1.entries.insert(slot(2), Entry::NoPresetExceptGlobal);
        p1.entries.insert(slot(3), Entry::NoPresetExceptGlobal);
        p1.entries.remove(&slot(1));
        p1.entries.remove(&slot(4));
        assert_eq!(d.profiles, [("p1".to_owned(), p1)]);
        assert_eq!((d.settings.clone(), d.next_active.clone()), (None, None));
        // An empty cycle list is written and read back as one.
        let text = d.presets[0].2.to_toml(None);
        assert!(text.contains("targets = []"), "{text}");
        assert_eq!(Preset::parse(&text).unwrap().item, d.presets[0].2);
    }

    #[test]
    fn a_preset_nothing_uses_only_loses_its_file() {
        let c = preset_config();
        let d = delete_preset(&c, "mouse", "x");
        assert_eq!(
            d,
            Deletion {
                deleted: vec![ItemPath::Preset {
                    type_id: "mouse".into(),
                    id: "x".into()
                }],
                ..Deletion::default()
            }
        );
    }

    #[test]
    fn a_slot_whose_device_settings_are_broken_keeps_its_global_buttons_working() {
        let mut c = preset_config();
        c.broken_device_settings.insert(slot(4));
        let d = delete_preset(&c, T, "a");
        assert_eq!(
            d.profiles[0].1.entries.get(&slot(4)),
            Some(&Entry::NoPresetExceptGlobal)
        );
    }

    fn profile_config() -> Config {
        let mut c = Config::default();
        for (id, name) in [("p1", "A"), ("p2", "B"), ("p3", "C")] {
            c.profiles.insert(id.into(), Profile::new(name));
        }
        c.settings.profile_order = vec!["p3".into(), "p1".into(), "p2".into()];
        c.presets.entry("kbd".into()).or_default().insert(
            "k".into(),
            preset(&[
                ("main/KEY_F1", to_profile("p1")),
                ("main/KEY_F2", profile_cycle(&["p1", "p2"])),
                ("main/KEY_F3", profile_cycle(&["p1"])),
                ("main/KEY_F4", action(Action::Profile(ProfileAction::Next))),
            ]),
        );
        c.presets
            .entry(T.into())
            .or_default()
            .insert("u".into(), preset(&[("main/BTN_SOUTH", to_profile("p2"))]));
        c.device_settings.insert(
            slot(1),
            globals(None, &[("main/BTN_MODE", to_profile("p1"))]),
        );
        c
    }

    #[test]
    fn what_uses_a_profile() {
        let c = profile_config();
        let u = profile_uses(&c, "p1");
        assert!(u.in_use());
        assert_eq!(
            u.fixed,
            [
                uses(in_preset("kbd", "k"), "main/KEY_F1"),
                uses(ButtonPlace::GlobalButton(slot(1)), "main/BTN_MODE"),
            ]
        );
        assert_eq!(
            u.cycles,
            [
                uses(in_preset("kbd", "k"), "main/KEY_F2"),
                uses(in_preset("kbd", "k"), "main/KEY_F3"),
            ]
        );
        // Only in cycle lists: not blocked.
        let mut c = c;
        c.presets.get_mut(T).unwrap().clear();
        let u = profile_uses(&c, "p2");
        assert_eq!((u.fixed.len(), u.cycles.len()), (0, 1));
        assert!(!u.in_use());
    }

    #[test]
    fn deleting_a_profile_unbinds_and_drops_it_from_the_order() {
        let c = profile_config();
        let d = delete_profile(&c, "p1", Some("p1")).unwrap();
        assert_eq!(
            d.deleted,
            [
                ItemPath::Profile { id: "p1".into() },
                ItemPath::DeviceSettings(slot(1)),
            ]
        );
        assert_eq!(
            d.presets,
            [(
                "kbd".to_owned(),
                "k".to_owned(),
                preset(&[
                    ("main/KEY_F2", profile_cycle(&["p2"])),
                    ("main/KEY_F3", profile_cycle(&[])),
                    ("main/KEY_F4", action(Action::Profile(ProfileAction::Next))),
                ])
            )]
        );
        assert_eq!(
            d.emptied_cycles,
            [uses(in_preset("kbd", "k"), "main/KEY_F3")]
        );
        assert_eq!(
            d.settings.as_ref().map(|s| s.profile_order.clone()),
            Some(vec!["p3".to_owned(), "p2".to_owned()])
        );
        assert_eq!(
            d.next_active.as_deref(),
            Some("p2"),
            "after p1 in p3, p1, p2"
        );
        assert!(d.profiles.is_empty() && d.device_settings.is_empty());
        // Not active: no switch. Last in the order: wraps to the first.
        let d = delete_profile(&c, "p2", Some("p1")).unwrap();
        assert_eq!(d.next_active, None);
        assert_eq!(profile_after(&c, "p2").as_deref(), Some("p3"));
        assert_eq!(profile_after(&c, "gone").as_deref(), Some("p3"));
    }

    #[test]
    fn the_order_is_kept_when_it_does_not_list_the_profile() {
        let mut c = profile_config();
        c.settings.profile_order = vec!["p2".into(), "unreadable".into()];
        c.settings.profile_sort = ProfileSort::AZ;
        let d = delete_profile(&c, "p3", Some("p3")).unwrap();
        assert_eq!(d.settings, None);
        // A–Z: A (p1), B (p2), C (p3) → wraps to p1.
        assert_eq!(d.next_active.as_deref(), Some("p1"));
    }

    fn macro_config() -> Config {
        let mut c = profile_config();
        for id in ["m1", "m2"] {
            c.macros.insert(
                id.into(),
                std::sync::Arc::new(crate::macros::Macro::new(id)),
            );
        }
        let play = |id: &str| action(Action::Macro(id.into()));
        c.presets
            .get_mut("kbd")
            .unwrap()
            .get_mut("k")
            .unwrap()
            .mappings
            .insert(input("main/KEY_F5"), play("m1"));
        c.device_settings
            .get_mut(&slot(1))
            .unwrap()
            .global_buttons
            .insert(input("main/BTN_START"), play("m1"));
        c
    }

    #[test]
    fn deleting_a_macro_unbinds_its_buttons() {
        let c = macro_config();
        assert_eq!(
            macro_uses(&c, "m1"),
            [
                uses(in_preset("kbd", "k"), "main/KEY_F5"),
                uses(ButtonPlace::GlobalButton(slot(1)), "main/BTN_START"),
            ]
        );
        assert!(macro_uses(&c, "m2").is_empty());
        let d = delete_macro(&c, "m1");
        assert_eq!(d.deleted, [ItemPath::Macro { id: "m1".into() }]);
        assert!(!d.presets[0].2.mappings.contains_key(&input("main/KEY_F5")));
        assert_eq!(
            d.device_settings,
            [(
                slot(1),
                globals(None, &[("main/BTN_MODE", to_profile("p1"))])
            )],
            "the Global button is turned off; the slot keeps its other one"
        );
    }

    #[test]
    fn a_bulk_delete_is_each_rule_in_turn_as_one_batch() {
        let c = macro_config();
        let b = delete_many(
            &c,
            &[
                Item::Macro("m1".into()),
                Item::Profile("p1".into()),
                Item::Profile("p2".into()),
                Item::Profile("p3".into()),
            ],
            Some("p1"),
        );
        assert_eq!(b.kept_last.as_deref(), Some("p3"), "the last one stays");
        let d = &b.deletion;
        assert_eq!(
            d.deleted,
            [
                ItemPath::Macro { id: "m1".into() },
                ItemPath::Profile { id: "p1".into() },
                ItemPath::DeviceSettings(slot(1)),
                ItemPath::Profile { id: "p2".into() },
            ],
            "slot 1 lost its macro, then its profile button: back to defaults"
        );
        assert!(d.device_settings.is_empty(), "deleted, not changed");
        // The keyboard preset lost both the macro and every profile button: one change; the pad
        // preset lost its button to p2.
        assert_eq!(
            d.presets
                .iter()
                .map(|(t, id, _)| (t.as_str(), id.as_str()))
                .collect::<Vec<_>>(),
            [("kbd", "k"), (T, "u")]
        );
        assert!(d.presets[1].2.mappings.is_empty());
        let k = &d.presets[0].2.mappings;
        assert!(!k.contains_key(&input("main/KEY_F5")) && !k.contains_key(&input("main/KEY_F1")));
        assert_eq!(
            k.get(&input("main/KEY_F2")),
            Some(&profile_cycle(&[])),
            "p1 then p2 left the cycle"
        );
        assert_eq!(
            d.settings.as_ref().map(|s| s.profile_order.clone()),
            Some(vec!["p3".to_owned()])
        );
        assert_eq!(d.next_active.as_deref(), Some("p3"));
        // The result applied is what deleting them one by one leaves.
        let mut one = c.clone();
        d.apply(&mut one);
        assert_eq!(one.profiles.keys().collect::<Vec<_>>(), ["p3"]);
        assert!(!one.macros.contains_key("m1") && one.macros.contains_key("m2"));
        assert!(!one.device_settings.contains_key(&slot(1)));
    }

    #[test]
    fn the_last_profile_cant_be_deleted() {
        let mut c = Config::default();
        c.profiles.insert("p1".into(), Profile::new("A"));
        assert_eq!(delete_profile(&c, "p1", Some("p1")), Err(LastProfile));
        // A broken profile (not readable, so not in the configuration) can go.
        assert!(delete_profile(&c, "broken", None).is_ok());
        assert_eq!(profile_after(&c, "p1"), None);
    }
}
