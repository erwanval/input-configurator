//! User actions as batches of item files (ADR 0022): each builds the new texts from the items the
//! GUI has, with the versions they were based on, and a label for the history.

use ic_codes::InputId;
use ic_ipc::Change;
use ic_model::device_settings::DeviceSettings;
use ic_model::ids::{ItemPath, NO_PRESET, NO_PRESET_EXCEPT_GLOBAL};
use ic_model::macros::Macro;
use ic_model::mapping::Mapping;
use ic_model::names;
use ic_model::preset::Preset;
use ic_model::profile::{Entry, Profile};

use crate::view::{Data, Slot};

/// One user action, ready for an `apply` request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub label: String,
    /// What the toast shows when clicked: `<type-id>/<slot>|<input id>`.
    pub focus: Option<String>,
    pub changes: Vec<Change>,
}

fn change(data: &Data, path: String, text: Option<String>) -> Change {
    Change {
        base: data.items.get(&path).map(|i| i.version),
        path,
        text,
    }
}

fn existing(data: &Data, path: &str) -> Option<String> {
    data.items.get(path).and_then(|i| i.text.clone())
}

/// A button's mapping, in the preset in effect or as the slot's Global button. A preset mapping
/// back to *Default* with *Normal* leaves the file (SPEC §5.2 Default action); a Global button
/// stays until its switch is turned off, since *Default* is a valid Global button.
pub fn set_mapping(
    data: &Data,
    slot: &Slot,
    input: &str,
    mapping: Mapping,
    global: bool,
    label: String,
) -> Result<Edit, String> {
    let id = InputId::parse(input).map_err(|e| e.to_string())?;
    let focus = Some(format!("{}|{input}", slot.key()));
    if global {
        let path = ItemPath::DeviceSettings(slot.slot.clone()).path();
        let old = existing(data, &path);
        let mut ds = old
            .as_deref()
            .map(|t| DeviceSettings::parse(t).map(|p| p.item))
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        ds.global_buttons.insert(id, mapping);
        let text = ds.to_toml(old.as_deref());
        return Ok(Edit {
            label,
            focus,
            changes: vec![change(data, path, Some(text))],
        });
    }
    if slot.preset_id == NO_PRESET || slot.preset_id == NO_PRESET_EXCEPT_GLOBAL {
        return Err("This preset is read-only: create a preset first.".into());
    }
    let path = ItemPath::Preset {
        type_id: slot.slot.type_id.clone(),
        id: slot.preset_id.clone(),
    }
    .path();
    let old = existing(data, &path).ok_or("The preset can't be read.")?;
    let mut preset = Preset::parse(&old).map_err(|e| e.to_string())?.item;
    if mapping.is_changed() || mapping.press_point.is_some() {
        preset.mappings.insert(id, mapping);
    } else {
        preset.mappings.remove(&id);
    }
    let text = preset.to_toml(Some(&old));
    Ok(Edit {
        label,
        focus,
        changes: vec![change(data, path, Some(text))],
    })
}

/// The Global button switch (SPEC §5.1 Profiles): on, the button's mapping moves to the slot's
/// device settings, starting from the preset's; off, it leaves them and the preset's own comes
/// back. Device settings left at their defaults lose their file (SPEC §6.5).
pub fn set_global(
    data: &Data,
    slot: &Slot,
    input: &str,
    on: bool,
    from: Mapping,
    label: String,
) -> Result<Edit, String> {
    let id = InputId::parse(input).map_err(|e| e.to_string())?;
    let path = ItemPath::DeviceSettings(slot.slot.clone()).path();
    let old = existing(data, &path);
    let mut ds = old
        .as_deref()
        .map(|t| DeviceSettings::parse(t).map(|p| p.item))
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    if on {
        ds.global_buttons.insert(id, from);
    } else {
        ds.global_buttons.remove(&id);
    }
    let text = (!ds.is_default()).then(|| ds.to_toml(old.as_deref()));
    Ok(Edit {
        label,
        focus: Some(format!("{}|{input}", slot.key())),
        changes: vec![change(data, path, text)],
    })
}

/// *Create a preset* / *New preset* (SPEC §5.1 Profiles): "New preset" (numbered if taken), with
/// no changed mappings, active for the slot in the active profile. `id` is the new preset's.
pub fn new_preset(data: &Data, slot: &Slot, profile_id: &str, id: &str) -> Result<Edit, String> {
    let presets = data.config.presets.get(&slot.slot.type_id);
    let taken =
        |n: &str| presets.is_some_and(|ps| ps.values().any(|p| names::same_name(&p.name, n)));
    let name = names::generate("New preset", None, taken);
    let preset_path = ItemPath::Preset {
        type_id: slot.slot.type_id.clone(),
        id: id.to_owned(),
    }
    .path();
    let profile_path = ItemPath::Profile {
        id: profile_id.to_owned(),
    }
    .path();
    let old = existing(data, &profile_path).ok_or("The active profile can't be read.")?;
    let mut profile = Profile::parse(&old).map_err(|e| e.to_string())?.item;
    profile
        .entries
        .insert(slot.slot.clone(), Entry::Preset(id.to_owned()));
    Ok(Edit {
        label: format!("New preset for {}", slot.name),
        focus: Some(slot.key()),
        changes: vec![
            change(data, preset_path, Some(Preset::new(name).to_toml(None))),
            change(data, profile_path, Some(profile.to_toml(Some(&old)))),
        ],
    })
}

/// The names of a type's presets, to keep a new one unique (SPEC §5.1 Names are unique).
fn preset_taken(data: &Data, type_id: &str) -> impl Fn(&str) -> bool {
    let names: Vec<String> = data
        .config
        .presets
        .get(type_id)
        .map(|ps| ps.values().map(|p| p.name.clone()).collect())
        .unwrap_or_default();
    move |n: &str| names.iter().any(|t| names::same_name(t, n))
}

/// A preset's file, parsed, with its text.
fn read_preset(data: &Data, type_id: &str, id: &str) -> Result<(String, String, Preset), String> {
    let path = ItemPath::Preset {
        type_id: type_id.to_owned(),
        id: id.to_owned(),
    }
    .path();
    let old = existing(data, &path).ok_or("The preset can't be read.")?;
    let preset = Preset::parse(&old).map_err(|e| e.to_string())?.item;
    Ok((path, old, preset))
}

/// The active profile with the slot on `preset_id`: its change.
fn entry_change(
    data: &Data,
    slot: &Slot,
    profile_id: &str,
    preset_id: &str,
) -> Result<Change, String> {
    let path = ItemPath::Profile {
        id: profile_id.to_owned(),
    }
    .path();
    let old = existing(data, &path).ok_or("The active profile can't be read.")?;
    let mut profile = Profile::parse(&old).map_err(|e| e.to_string())?.item;
    profile
        .entries
        .insert(slot.slot.clone(), Entry::Preset(preset_id.to_owned()));
    Ok(change(data, path, Some(profile.to_toml(Some(&old)))))
}

/// *Duplicate preset "X"* (SPEC §5.1 Trying changes safely): "X (copy)", numbered if taken,
/// active for the slot in the active profile. `new_id` is the copy's id.
pub fn duplicate_preset(
    data: &Data,
    slot: &Slot,
    profile_id: &str,
    source_id: &str,
    new_id: &str,
) -> Result<Edit, String> {
    let type_id = &slot.slot.type_id;
    let (_, _, mut preset) = read_preset(data, type_id, source_id)?;
    let source_name = preset.name.clone();
    preset.name = names::generate(&source_name, Some("copy"), preset_taken(data, type_id));
    let path = ItemPath::Preset {
        type_id: type_id.clone(),
        id: new_id.to_owned(),
    }
    .path();
    Ok(Edit {
        label: format!("Duplicate preset “{source_name}”"),
        focus: Some(slot.key()),
        changes: vec![
            change(data, path, Some(preset.to_toml(None))),
            entry_change(data, slot, profile_id, new_id)?,
        ],
    })
}

/// Renames a preset (SPEC §5.1 Names are unique): trimmed, not empty, at most 64 characters,
/// not reserved, unique in its type ignoring case. Renaming never asks, shared or not.
pub fn rename_preset(data: &Data, type_id: &str, id: &str, name: &str) -> Result<Edit, String> {
    let name = name.trim();
    if let Some(issue) = names::name_issue(name, names::NameKind::Preset) {
        return Err(format!("Can't rename: {issue}."));
    }
    let clash = data.config.presets.get(type_id).is_some_and(|ps| {
        ps.iter()
            .any(|(k, p)| k != id && names::same_name(&p.name, name))
    });
    if clash {
        return Err(format!(
            "Can't rename: “{name}” is already a preset of this device."
        ));
    }
    let (path, old, mut preset) = read_preset(data, type_id, id)?;
    let before = preset.name.clone();
    preset.name = name.to_owned();
    Ok(Edit {
        label: format!("Rename preset “{before}” → “{name}”"),
        focus: None,
        changes: vec![change(data, path, Some(preset.to_toml(Some(&old))))],
    })
}

/// *Make a copy for … only* (SPEC §5.1, first edit of a shared preset): a copy of the slot's
/// preset with the change, named `<preset> (<suffix>)` (the profile's name, or the slot's when
/// only another slot of this profile shares it), used only by this slot in the active profile.
/// Without a profile (the Presets tab), the copy is assigned nowhere.
#[allow(clippy::too_many_arguments)]
pub fn copy_with_change(
    data: &Data,
    slot: &Slot,
    profile_id: Option<&str>,
    new_id: &str,
    suffix: &str,
    input: &str,
    mapping: Mapping,
    label: String,
) -> Result<Edit, String> {
    let id = InputId::parse(input).map_err(|e| e.to_string())?;
    let type_id = &slot.slot.type_id;
    let (_, _, mut preset) = read_preset(data, type_id, &slot.preset_id)?;
    preset.name = names::generate(&preset.name, Some(suffix), preset_taken(data, type_id));
    if mapping.is_changed() || mapping.press_point.is_some() {
        preset.mappings.insert(id, mapping);
    } else {
        preset.mappings.remove(&id);
    }
    let path = ItemPath::Preset {
        type_id: type_id.clone(),
        id: new_id.to_owned(),
    }
    .path();
    let mut changes = vec![change(data, path, Some(preset.to_toml(None)))];
    if let Some(p) = profile_id {
        changes.push(entry_change(data, slot, p, new_id)?);
    }
    Ok(Edit {
        label,
        focus: Some(format!("{}|{input}", slot.key())),
        changes,
    })
}

/// *New preset* from the Presets tab (SPEC §5.1): "New preset" (numbered if taken), assigned
/// nowhere.
pub fn new_preset_unassigned(data: &Data, type_id: &str, id: &str) -> Result<Edit, String> {
    let name = names::generate("New preset", None, preset_taken(data, type_id));
    let path = ItemPath::Preset {
        type_id: type_id.to_owned(),
        id: id.to_owned(),
    }
    .path();
    Ok(Edit {
        label: format!("New preset “{name}”"),
        focus: None,
        changes: vec![change(data, path, Some(Preset::new(name).to_toml(None)))],
    })
}

/// *Duplicate* from the Presets tab (SPEC §5.1): "X (copy)", assigned nowhere.
pub fn duplicate_preset_unassigned(
    data: &Data,
    type_id: &str,
    source_id: &str,
    new_id: &str,
) -> Result<Edit, String> {
    let (_, _, mut preset) = read_preset(data, type_id, source_id)?;
    let source_name = preset.name.clone();
    preset.name = names::generate(&source_name, Some("copy"), preset_taken(data, type_id));
    let path = ItemPath::Preset {
        type_id: type_id.to_owned(),
        id: new_id.to_owned(),
    }
    .path();
    Ok(Edit {
        label: format!("Duplicate preset “{source_name}”"),
        focus: None,
        changes: vec![change(data, path, Some(preset.to_toml(None)))],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{self, Data};
    use ic_ipc::{ConfigItem, DeviceStatus, Status};
    use ic_model::mapping::{Action, Behaviour};

    fn item(path: &str, text: &str) -> ConfigItem {
        ConfigItem {
            path: path.into(),
            version: ic_ipc::version(text),
            text: Some(text.into()),
            problem: None,
            last_good: false,
        }
    }

    fn data() -> Data {
        let mut d = Data::default();
        d.set_items(vec![
            item(
                "profiles/p.toml",
                "version = 1\nname = \"P\"\n\n[entries]\n\"razer-naga-trinity/1\" = \"n\"\n",
            ),
            item(
                "presets/razer-naga-trinity/n.toml",
                "version = 1\nname = \"Action\" # kept\n",
            ),
        ]);
        d.status = Some(Status {
            profile_id: Some("p".into()),
            devices: vec![DeviceStatus {
                type_id: "razer-naga-trinity".into(),
                slot: 1,
                status: "Native".into(),
                preset_id: Some("n".into()),
                ..DeviceStatus::default()
            }],
            ..Status::default()
        });
        d
    }

    #[test]
    fn a_mapping_goes_to_the_preset_keeping_its_comments_and_back_to_default_leaves_it() {
        let d = data();
        let slot = &view::slots(&d)[0];
        let m = Mapping {
            action: Action::Disabled,
            ..Mapping::default()
        };
        let e = set_mapping(&d, slot, "side12/KEY_1", m, false, "x".into()).unwrap();
        let c = &e.changes[0];
        assert_eq!(c.path, "presets/razer-naga-trinity/n.toml");
        assert_eq!(
            c.base,
            Some(ic_ipc::version("version = 1\nname = \"Action\" # kept\n"))
        );
        let text = c.text.clone().unwrap();
        assert!(
            text.contains("# kept") && text.contains("disabled"),
            "{text}"
        );
        let mut d2 = d.clone();
        d2.update_items(vec![item(&c.path, &text)], &[]);
        let e = set_mapping(
            &d2,
            slot,
            "side12/KEY_1",
            Mapping::default(),
            false,
            "x".into(),
        )
        .unwrap();
        assert!(!e.changes[0].text.clone().unwrap().contains("KEY_1"));
    }

    #[test]
    fn global_buttons_create_and_delete_the_device_settings_file() {
        let d = data();
        let slot = &view::slots(&d)[0];
        let m = Mapping {
            behaviour: Behaviour::Turbo,
            ..Mapping::default()
        };
        let e = set_global(&d, slot, "main/BTN_SIDE", true, m, "on".into()).unwrap();
        assert_eq!(
            e.changes[0].path,
            "device-settings/razer-naga-trinity/1.toml"
        );
        assert_eq!(e.changes[0].base, None);
        let text = e.changes[0].text.clone().unwrap();
        let mut d2 = d.clone();
        d2.update_items(vec![item(&e.changes[0].path, &text)], &[]);
        let e = set_global(
            &d2,
            slot,
            "main/BTN_SIDE",
            false,
            Mapping::default(),
            "off".into(),
        )
        .unwrap();
        assert_eq!(e.changes[0].text, None);
    }

    #[test]
    fn a_new_preset_is_numbered_and_becomes_the_slots_entry() {
        let mut d = data();
        d.update_items(
            vec![item(
                "presets/razer-naga-trinity/m.toml",
                "version = 1\nname = \"New preset\"\n",
            )],
            &[],
        );
        let slot = &view::slots(&d)[0];
        let e = new_preset(&d, slot, "p", "abc").unwrap();
        assert!(e.changes[0].text.clone().unwrap().contains("New preset 2"));
        assert!(
            e.changes[1]
                .text
                .clone()
                .unwrap()
                .contains("\"razer-naga-trinity/1\" = \"abc\"")
        );
    }
}

/// The slot's device settings after `f`; the file goes when they are back to their defaults
/// (SPEC §6.5).
fn device_settings(
    data: &Data,
    slot: &Slot,
    label: String,
    f: impl FnOnce(&mut DeviceSettings),
) -> Result<Edit, String> {
    let path = ItemPath::DeviceSettings(slot.slot.clone()).path();
    let old = existing(data, &path);
    let mut ds = old
        .as_deref()
        .map(|t| DeviceSettings::parse(t).map(|p| p.item))
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    f(&mut ds);
    let text = (!ds.is_default()).then(|| ds.to_toml(old.as_deref()));
    Ok(Edit {
        label,
        focus: Some(slot.key()),
        changes: vec![change(data, path, text)],
    })
}

/// The custom profile order with `id` put at `at` (SPEC §5.1 Long lists): the current order
/// (custom ids first, then the rest A–Z), ids of profiles that are gone dropped.
fn order_with(data: &Data, id: &str, at: Option<usize>) -> Vec<String> {
    let mut order: Vec<String> = {
        let mut c = data.config.clone();
        c.settings.profile_sort = ic_model::settings::ProfileSort::Custom;
        c.profile_order().into_iter().map(str::to_owned).collect()
    };
    order.retain(|x| x != id);
    let at = at.unwrap_or(order.len()).min(order.len());
    order.insert(at, id.to_owned());
    order
}

/// The settings change that writes a new custom order, unless `settings.toml` is broken (then
/// the list stays A–Z and nothing is written, SPEC §5.1 Long lists).
fn order_change(data: &Data, order: Vec<String>) -> Result<Option<Change>, String> {
    let path = ItemPath::Settings.path();
    if data.items.get(&path).is_some_and(|i| i.problem.is_some()) {
        return Ok(None);
    }
    Ok(
        set_settings(data, String::new(), |s| s.profile_order = order)?
            .changes
            .pop(),
    )
}

/// *New profile* (SPEC §5.1 Profiles): "New profile" (numbered if taken), No preset except
/// *No preset (except Global buttons)* for slots with Global buttons; at the end of the custom
/// order.
pub fn new_profile(data: &Data, id: &str) -> Result<Edit, String> {
    let profile = data.config.new_profile("New profile");
    let path = ItemPath::Profile { id: id.to_owned() }.path();
    let mut changes = vec![change(data, path, Some(profile.to_toml(None)))];
    let mut order = order_with(data, id, None);
    order.retain(|x| x == id || data.config.profiles.contains_key(x));
    changes.extend(order_change(data, order)?);
    Ok(Edit {
        label: format!("New profile “{}”", profile.name),
        focus: Some(format!("profile|{id}")),
        changes,
    })
}

/// *Duplicate profile* (SPEC §5.1 Profiles): "<name> (copy)" with the same entries, right after
/// its source in the custom order.
pub fn duplicate_profile(data: &Data, source: &str, id: &str) -> Result<Edit, String> {
    let src_path = ItemPath::Profile {
        id: source.to_owned(),
    }
    .path();
    let old = existing(data, &src_path).ok_or("The profile can't be read.")?;
    let mut profile = Profile::parse(&old).map_err(|e| e.to_string())?.item;
    let source_name = profile.name.clone();
    let taken = |n: &str| {
        data.config
            .profiles
            .values()
            .any(|p| names::same_name(&p.name, n))
    };
    profile.name = names::generate(&source_name, Some("copy"), taken);
    let path = ItemPath::Profile { id: id.to_owned() }.path();
    let mut changes = vec![change(data, path, Some(profile.to_toml(None)))];
    let after = order_with(data, source, None)
        .iter()
        .position(|x| x == source)
        .map(|i| i + 1);
    changes.extend(order_change(data, order_with(data, id, after))?);
    Ok(Edit {
        label: format!("Duplicate profile “{source_name}”"),
        focus: Some(format!("profile|{id}")),
        changes,
    })
}

/// Renames a profile (SPEC §5.1 Names are unique).
pub fn rename_profile(data: &Data, id: &str, name: &str) -> Result<Edit, String> {
    let name = name.trim();
    if let Some(issue) = names::name_issue(name, names::NameKind::Profile) {
        return Err(format!("Can't rename: {issue}."));
    }
    if data
        .config
        .profiles
        .iter()
        .any(|(k, p)| k != id && names::same_name(&p.name, name))
    {
        return Err(format!("Can't rename: “{name}” is already a profile."));
    }
    let path = ItemPath::Profile { id: id.to_owned() }.path();
    let old = existing(data, &path).ok_or("The profile can't be read.")?;
    let mut profile = Profile::parse(&old).map_err(|e| e.to_string())?.item;
    let before = profile.name.clone();
    profile.name = name.to_owned();
    Ok(Edit {
        label: format!("Rename profile “{before}” → “{name}”"),
        focus: Some(format!("profile|{id}")),
        changes: vec![change(data, path, Some(profile.to_toml(Some(&old))))],
    })
}

/// A slot's preset in a profile (the Profiles tab): a preset id, or `none` (the entry goes) or
/// `none-except-global-buttons`.
pub fn set_entry(
    data: &Data,
    profile_id: &str,
    slot: &ic_model::ids::SlotRef,
    preset_id: &str,
    label: String,
) -> Result<Edit, String> {
    let path = ItemPath::Profile {
        id: profile_id.to_owned(),
    }
    .path();
    let old = existing(data, &path).ok_or("The profile can't be read.")?;
    let mut profile = Profile::parse(&old).map_err(|e| e.to_string())?.item;
    match preset_id {
        NO_PRESET => {
            profile.entries.remove(slot);
        }
        NO_PRESET_EXCEPT_GLOBAL => {
            profile
                .entries
                .insert(slot.clone(), Entry::NoPresetExceptGlobal);
        }
        id => {
            profile
                .entries
                .insert(slot.clone(), Entry::Preset(id.to_owned()));
        }
    }
    Ok(Edit {
        label,
        focus: Some(format!("profile|{profile_id}")),
        changes: vec![change(data, path, Some(profile.to_toml(Some(&old))))],
    })
}

/// A profile dragged to another place in the custom order (SPEC §5.1 Long lists).
pub fn move_profile(data: &Data, id: &str, to: usize) -> Result<Edit, String> {
    let name = data
        .config
        .profiles
        .get(id)
        .map_or_else(|| id.to_owned(), |p| p.name.clone());
    let change = order_change(data, order_with(data, id, Some(to)))?
        .ok_or("settings.toml can't be read: the list stays A–Z until it's fixed.")?;
    Ok(Edit {
        label: format!("Move profile “{name}”"),
        focus: Some(format!("profile|{id}")),
        changes: vec![change],
    })
}

/// The profile list's sort mode (SPEC §5.1 Long lists).
pub fn set_profile_sort(data: &Data, az: bool) -> Result<Edit, String> {
    let mut e = set_settings(
        data,
        if az {
            "Sort profiles A–Z"
        } else {
            "Sort profiles in custom order"
        }
        .into(),
        |s| {
            s.profile_sort = if az {
                ic_model::settings::ProfileSort::AZ
            } else {
                ic_model::settings::ProfileSort::Custom
            }
        },
    )?;
    e.focus = None;
    Ok(e)
}

/// A deletion with its cascade (SPEC §5.2 Profiles and state, Deleting) as one batch: each
/// changed item rewritten keeping its comments, the deleted files removed. The custom order is
/// left alone while `settings.toml` can't be read.
pub fn deletion(data: &Data, d: ic_model::delete::Deletion, label: String) -> Edit {
    let mut changes = Vec::new();
    for (id, p) in d.profiles {
        let path = ItemPath::Profile { id }.path();
        let old = existing(data, &path);
        changes.push(change(data, path, Some(p.to_toml(old.as_deref()))));
    }
    for (type_id, id, p) in d.presets {
        let path = ItemPath::Preset { type_id, id }.path();
        let old = existing(data, &path);
        changes.push(change(data, path, Some(p.to_toml(old.as_deref()))));
    }
    for (slot, ds) in d.device_settings {
        let path = ItemPath::DeviceSettings(slot).path();
        let old = existing(data, &path);
        changes.push(change(data, path, Some(ds.to_toml(old.as_deref()))));
    }
    let settings_path = ItemPath::Settings.path();
    if let Some(st) = d.settings
        && !data
            .items
            .get(&settings_path)
            .is_some_and(|i| i.problem.is_some())
    {
        let old = existing(data, &settings_path);
        changes.push(change(
            data,
            settings_path,
            Some(st.to_toml(old.as_deref())),
        ));
    }
    for item in d.deleted {
        changes.push(change(data, item.path(), None));
    }
    Edit {
        label,
        focus: None,
        changes,
    }
}

/// The app settings after `f` (`settings.toml`, SPEC §6.5).
pub fn set_settings(
    data: &Data,
    label: String,
    f: impl FnOnce(&mut ic_model::settings::Settings),
) -> Result<Edit, String> {
    let path = ItemPath::Settings.path();
    let old = existing(data, &path);
    let mut settings = old
        .as_deref()
        .map(|t| ic_model::settings::Settings::parse(t).map(|p| p.item))
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    f(&mut settings);
    Ok(Edit {
        label,
        focus: None,
        changes: vec![change(
            data,
            path.clone(),
            Some(settings.to_toml(old.as_deref())),
        )],
    })
}

/// The slot's name (SPEC §4.2 Slot names); empty gives the generated name back. Slot names are
/// unique, ignoring case.
pub fn set_slot_name(
    data: &Data,
    slot: &Slot,
    others: &[Slot],
    name: &str,
) -> Result<Edit, String> {
    let name = name.trim();
    if name.chars().count() > 64 {
        return Err("A name has at most 64 characters.".into());
    }
    if !name.is_empty()
        && others
            .iter()
            .any(|o| o.slot != slot.slot && names::same_name(&o.name, name))
    {
        return Err(format!("Another device is already called “{name}”."));
    }
    let label = if name.is_empty() {
        format!("{}: back to its own name", slot.name)
    } else {
        format!("Rename {} to “{name}”", slot.name)
    };
    device_settings(data, slot, label, |d| {
        d.name = (!name.is_empty()).then(|| name.to_owned())
    })
}

/// The DPI stages (SPEC §5.1 DPI); `None` goes back to the mouse's own DPI.
pub fn set_dpi_stages(
    data: &Data,
    slot: &Slot,
    stages: Option<Vec<u32>>,
    label: String,
) -> Result<Edit, String> {
    if let Some(s) = &stages
        && (s.is_empty() || s.len() > 10)
    {
        return Err("A mouse has between 1 and 10 DPI stages.".into());
    }
    device_settings(data, slot, label, |d| d.dpi_stages = stages)
}

/// A preset's starting DPI stage; `None`: the mouse's own DPI (SPEC §5.1 DPI).
pub fn set_start_dpi(data: &Data, slot: &Slot, stage: Option<u32>) -> Result<Edit, String> {
    if slot.preset_id == NO_PRESET || slot.preset_id == NO_PRESET_EXCEPT_GLOBAL {
        return Err("No preset has no starting stage.".into());
    }
    let path = ItemPath::Preset {
        type_id: slot.slot.type_id.clone(),
        id: slot.preset_id.clone(),
    }
    .path();
    let old = existing(data, &path).ok_or("The preset can't be read.")?;
    let mut preset = Preset::parse(&old).map_err(|e| e.to_string())?.item;
    preset.start_dpi_stage = stage;
    let label = match stage {
        Some(n) => format!("“{}” starts on DPI stage {n}", preset.name),
        None => format!("“{}” starts on the mouse's own DPI", preset.name),
    };
    Ok(Edit {
        label,
        focus: Some(slot.key()),
        changes: vec![change(data, path, Some(preset.to_toml(Some(&old))))],
    })
}

#[cfg(test)]
mod settings_tests {
    use super::*;
    use crate::view::{self, Data};
    use ic_ipc::{DeviceStatus, Status};

    fn data() -> Data {
        Data {
            status: Some(Status {
                devices: vec![
                    DeviceStatus {
                        type_id: "razer-naga-trinity".into(),
                        slot: 1,
                        status: "Native".into(),
                        preset_id: Some("none".into()),
                        ..DeviceStatus::default()
                    },
                    DeviceStatus {
                        type_id: "logitech-g910".into(),
                        slot: 1,
                        status: "Native".into(),
                        preset_id: Some("none".into()),
                        ..DeviceStatus::default()
                    },
                ],
                ..Status::default()
            }),
            ..Data::default()
        }
    }

    #[test]
    fn names_are_unique_and_an_empty_one_removes_the_file() {
        let d = data();
        let slots = view::slots(&d);
        let naga = slots
            .iter()
            .find(|s| s.slot.type_id == "razer-naga-trinity")
            .unwrap();
        assert!(set_slot_name(&d, naga, &slots, "logitech g910").is_err());
        let e = set_slot_name(&d, naga, &slots, " Main mouse ").unwrap();
        assert!(
            e.changes[0]
                .text
                .clone()
                .unwrap()
                .contains("name = \"Main mouse\"")
        );
        assert_eq!(
            set_slot_name(&d, naga, &slots, "").unwrap().changes[0].text,
            None
        );
    }

    #[test]
    fn dpi_stages_have_one_to_ten() {
        let d = data();
        let naga = view::slots(&d)
            .into_iter()
            .find(|s| s.slot.type_id == "razer-naga-trinity")
            .unwrap();
        assert!(set_dpi_stages(&d, &naga, Some(vec![]), "x".into()).is_err());
        assert!(set_dpi_stages(&d, &naga, Some(vec![800; 11]), "x".into()).is_err());
        let e = set_dpi_stages(&d, &naga, Some(vec![800, 1600]), "x".into()).unwrap();
        assert!(
            e.changes[0]
                .text
                .clone()
                .unwrap()
                .contains("dpi-stages = [800, 1600]")
        );
        assert_eq!(
            set_dpi_stages(&d, &naga, None, "x".into()).unwrap().changes[0].text,
            None
        );
    }
}

/// Macro names are unique, ignoring case (SPEC §5.1 Names are unique).
fn macro_taken<'a>(data: &'a Data, except: &'a str) -> impl Fn(&str) -> bool + 'a {
    move |n: &str| {
        data.config
            .macros
            .iter()
            .any(|(id, m)| id != except && names::same_name(&m.name, n))
    }
}

/// The problem with a macro name, if any: the rules of every name, and unique among macros.
pub fn macro_name_issue(data: &Data, id: &str, name: &str) -> Option<String> {
    if let Some(issue) = names::name_issue(name, names::NameKind::Macro) {
        return Some(format!("Can't save: {issue}."));
    }
    macro_taken(data, id)(name)
        .then(|| format!("Can't save: “{}” is already a macro.", name.trim()))
}

/// *+ New* in the Macros tab (SPEC §5.1 Macros): "New macro" (numbered if taken), no steps.
pub fn new_macro(data: &Data, id: &str) -> Result<Edit, String> {
    let name = names::generate("New macro", None, macro_taken(data, id));
    let path = ItemPath::Macro { id: id.to_owned() }.path();
    Ok(Edit {
        label: format!("New macro “{name}”"),
        focus: Some(format!("macro|{id}")),
        changes: vec![change(data, path, Some(Macro::new(name).to_toml(None)))],
    })
}

/// *Save* of a macro's draft (SPEC §5.1 Macros): the whole macro, keeping the file's comments.
/// `base` is the file's version when the draft was opened (`None`: a new macro, no file yet), so
/// a macro changed elsewhere meanwhile isn't overwritten (ADR 0022).
pub fn save_macro(
    data: &Data,
    id: &str,
    m: &Macro,
    base: Option<u64>,
    label: String,
) -> Result<Edit, String> {
    if let Some(issue) = macro_name_issue(data, id, &m.name) {
        return Err(issue);
    }
    let mut m = m.clone();
    m.name = m.name.trim().to_owned();
    let path = ItemPath::Macro { id: id.to_owned() }.path();
    let old = existing(data, &path).filter(|_| base.is_some());
    Ok(Edit {
        label,
        focus: Some(format!("macro|{id}")),
        changes: vec![Change {
            path,
            base,
            text: Some(m.to_toml(old.as_deref())),
        }],
    })
}

/// *Duplicate* a macro: "X (copy)", the same steps.
pub fn duplicate_macro(data: &Data, source: &str, id: &str) -> Result<Edit, String> {
    let mut m = data
        .config
        .macros
        .get(source)
        .map(|m| (**m).clone())
        .ok_or("The macro can't be read.")?;
    let from = m.name.clone();
    m.name = names::generate(&from, Some("copy"), macro_taken(data, id));
    let path = ItemPath::Macro { id: id.to_owned() }.path();
    Ok(Edit {
        label: format!("Duplicate macro “{from}”"),
        focus: Some(format!("macro|{id}")),
        changes: vec![change(data, path, Some(m.to_toml(None)))],
    })
}

#[cfg(test)]
mod macro_tests {
    use super::*;
    use ic_ipc::ConfigItem;

    fn data() -> Data {
        let mut d = Data::default();
        d.set_items(vec![ConfigItem {
            path: "macros/a.toml".into(),
            version: ic_ipc::version("# mine\nversion = 1\nname = \"Build\"\n"),
            text: Some("# mine\nversion = 1\nname = \"Build\"\n".into()),
            problem: None,
            last_good: false,
        }]);
        d
    }

    #[test]
    fn macro_names_are_unique_and_saving_keeps_comments() {
        let d = data();
        let e = new_macro(&d, "b").unwrap();
        assert_eq!(e.label, "New macro “New macro”");
        assert_eq!(e.changes[0].base, None);
        let e = duplicate_macro(&d, "a", "c").unwrap();
        assert!(e.changes[0].text.as_ref().unwrap().contains("Build (copy)"));
        let mut m = Macro::new("  build ");
        assert!(
            macro_name_issue(&d, "b", &m.name).is_some(),
            "case and spaces ignored"
        );
        assert!(macro_name_issue(&d, "a", &m.name).is_none(), "its own name");
        m.name = "Build 2".into();
        let base = d.items["macros/a.toml"].version;
        let e = save_macro(&d, "a", &m, Some(base), "Save".into()).unwrap();
        let text = e.changes[0].text.clone().unwrap();
        assert!(
            text.starts_with("# mine") && text.contains("Build 2"),
            "{text}"
        );
        assert_eq!(e.changes[0].base, Some(base));
        assert!(save_macro(&d, "n", &Macro::new(""), None, "x".into()).is_err());
    }
}
