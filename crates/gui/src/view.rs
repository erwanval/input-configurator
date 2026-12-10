//! From what the service sent (its status and the configuration items, ADR 0022) to what the
//! window shows. No I/O and no Slint types here, so it is tested on its own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ic_definitions::{Definition, Drawing, InputKey, Kind, ShapeClass, Side};
use ic_ipc::{ConfigItem, DeviceStatus, Status};
use ic_model::config::Config;
use ic_model::device_settings::DeviceSettings;
use ic_model::ids::{ItemPath, NO_PRESET, NO_PRESET_EXCEPT_GLOBAL, PathKind, SlotRef, classify};
use ic_model::macros::Macro;
use ic_model::mapping::{Action, Mapping};
use ic_model::names::{NameKind, display_name};
use ic_model::preset::Preset;
use ic_model::profile::{Entry, Profile};
use ic_model::settings::Settings;

use crate::labels;

/// Everything the GUI knows, as the service last told it.
#[derive(Clone, Debug, Default)]
pub struct Data {
    pub status: Option<Status>,
    pub items: BTreeMap<String, ConfigItem>,
    pub config: Config,
    /// Generic types' definitions (SPEC §6.5): from the stored type files, and from the service
    /// for connected types that have none yet.
    pub generic: BTreeMap<String, &'static Definition>,
    /// The ones the service sent, kept apart so a type file read later wins.
    pub from_service: BTreeMap<String, &'static Definition>,
}

impl Data {
    /// Takes the whole configuration (`config` reply).
    pub fn set_items(&mut self, items: Vec<ConfigItem>) {
        self.items = items.into_iter().map(|i| (i.path.clone(), i)).collect();
        self.config = config_from(&self.items);
        self.refresh_generic();
    }

    /// The definition of a type: shipped, else generic (SPEC §6.5 lookup order).
    pub fn definition(&self, type_id: &str) -> Option<&'static Definition> {
        shipped(type_id).or_else(|| self.generic.get(type_id).copied())
    }

    /// Takes the generic definitions the service sent: `(type id, TOML)`.
    pub fn set_service_definitions(&mut self, types: impl IntoIterator<Item = (String, String)>) {
        self.from_service = types
            .into_iter()
            .filter_map(|(id, text)| Some((id.clone(), leak_definition(&id, &text)?)))
            .collect();
        self.refresh_generic();
    }

    fn refresh_generic(&mut self) {
        let mut all = self.from_service.clone();
        for (path, item) in &self.items {
            if let Some(id) = path
                .strip_prefix("types/")
                .and_then(|p| p.strip_suffix(".toml"))
                && let Some(text) = &item.text
                && item.problem.is_none()
                && let Some(d) = leak_definition(id, text)
            {
                all.insert(id.to_owned(), d);
            }
        }
        self.generic = all;
    }

    /// Takes changed and removed items (`config-changed` event, `applied` reply).
    pub fn update_items(&mut self, items: Vec<ConfigItem>, removed: &[String]) {
        for r in removed {
            self.items.remove(r);
        }
        for i in items {
            self.items.insert(i.path.clone(), i);
        }
        self.config = config_from(&self.items);
        self.refresh_generic();
    }
}

/// A parsed definition that lives as long as the GUI: each distinct text is parsed once, so
/// the few generic types a user has cost a few kilobytes at most.
fn leak_definition(type_id: &str, text: &str) -> Option<&'static Definition> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<(String, u64), &'static Definition>>> = OnceLock::new();
    let key = (type_id.to_owned(), ic_ipc::version(text));
    let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
    if let Some(d) = cache.get(&key) {
        return Some(d);
    }
    let d: &'static Definition = Box::leak(Box::new(Definition::parse(type_id, text).ok()?));
    cache.insert(key, d);
    Some(d)
}

/// The configuration from the readable items, as the service builds it from its files.
pub fn config_from(items: &BTreeMap<String, ConfigItem>) -> Config {
    let mut c = Config::default();
    for (path, item) in items {
        let (PathKind::Item(kind), Some(text)) = (classify(path), item.text.as_deref()) else {
            continue;
        };
        match kind {
            ItemPath::Settings => {
                if let Ok(p) = Settings::parse(text) {
                    c.settings = p.item;
                }
            }
            ItemPath::Profile { id } => {
                if let Ok(p) = Profile::parse(text) {
                    c.profiles.insert(id, p.item);
                }
            }
            ItemPath::Preset { type_id, id } => {
                if let Ok(p) = Preset::parse(text) {
                    c.presets.entry(type_id).or_default().insert(id, p.item);
                }
            }
            ItemPath::Macro { id } => {
                if let Ok(p) = Macro::parse(text) {
                    c.macros.insert(id, Arc::new(p.item));
                }
            }
            ItemPath::DeviceSettings(slot) => {
                if let Ok(p) = DeviceSettings::parse(text) {
                    c.device_settings.insert(slot, p.item);
                }
            }
            ItemPath::Type { .. } => {}
        }
    }
    c
}

/// A device's status as the list shows it (SPEC §5.2 Virtual devices): the pill's kind and text,
/// and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    Native = 0,
    Remapped = 1,
    Paused = 2,
    Error = 3,
    Waiting = 4,
    NotConnected = 5,
    /// A controller without standard gamepad roles (SPEC §5.2 Controllers).
    Unsupported = 6,
}

/// One known slot (SPEC §4.2): connected, or known through its settings or a profile entry.
#[derive(Clone, Debug)]
pub struct Slot {
    pub slot: SlotRef,
    /// "Xbox One controller 2", or the user's name for it.
    pub name: String,
    /// The generated name, shown next to a user's name.
    pub tech_name: String,
    pub kind: Kind,
    pub connected: bool,
    pub status: StatusKind,
    pub status_text: String,
    pub status_why: String,
    /// The preset in effect, by id (`none`, `none-except-global-buttons` or an id).
    pub preset_id: String,
    pub preset_label: String,
    pub temporary: bool,
    pub missing_preset: bool,
    pub connection: String,
    pub definition: Option<&'static Definition>,
    /// From the status (`ic_ipc::DeviceStatus`): its virtual pad's player number, the panel
    /// in use, the DPI it is on, and whether a node lacks access.
    pub player: Option<u32>,
    pub panel: Option<String>,
    pub dpi: Option<u32>,
    pub no_access: bool,
    /// A controller without standard gamepad roles: listed, greyed, read-only.
    pub unsupported: bool,
    /// Its pointer node was just grabbed for the first time (SPEC §5.2 Virtual devices).
    pub pointer_hint: bool,
}

impl Slot {
    pub fn key(&self) -> String {
        format!("{}/{}", self.slot.type_id, self.slot.slot)
    }
}

fn kind_of(def: Option<&Definition>, status: Option<&DeviceStatus>) -> Kind {
    if let Some(d) = def {
        return d.kind;
    }
    match status.map(|s| s.kind.as_str()) {
        Some("keyboard") => Kind::Keyboard,
        Some("controller") => Kind::Controller,
        _ => Kind::Mouse,
    }
}

fn shipped(type_id: &str) -> Option<&'static Definition> {
    ic_definitions::shipped().iter().find(|d| d.id == type_id)
}

/// A preset edited in the Presets tab, as a slot that is never connected (SPEC §5.1 Presets
/// tab: "edited from here, on the type's drawing, like a slot that isn't connected"): slot 0 of
/// its type, which has no device settings, so no Global buttons apply.
pub fn preset_slot(data: &Data, type_id: &str, preset_id: &str) -> Slot {
    let def = data.definition(type_id);
    let status = data
        .status
        .iter()
        .flat_map(|s| &s.devices)
        .find(|d| d.type_id == type_id);
    let name = def
        .map(|d| d.name.clone())
        .or_else(|| status.map(|s| s.name.clone()))
        .unwrap_or_else(|| type_id.to_owned());
    Slot {
        slot: SlotRef::new(type_id.to_owned(), 0),
        name: name.clone(),
        tech_name: String::new(),
        kind: kind_of(def, status),
        connected: false,
        status: StatusKind::NotConnected,
        status_text: String::new(),
        status_why: String::new(),
        preset_label: preset_label(&data.config, type_id, preset_id),
        preset_id: preset_id.to_owned(),
        temporary: false,
        missing_preset: false,
        connection: String::new(),
        definition: def,
        player: None,
        panel: None,
        dpi: None,
        no_access: false,
        unsupported: false,
        pointer_hint: false,
    }
}

/// Every known slot, in list order: by kind (mice, keyboards, controllers), then name and slot.
/// Who "Controller 1" is for a keyboard's or mouse's *Controller* output (SPEC §5.2
/// Controllers): the slot whose virtual pad is player 1, else the first connected pad, which would
/// become it. `None`: a virtual pad of no slot ("no controller connected").
pub fn controller1(data: &Data) -> Option<Slot> {
    let pads: Vec<Slot> = slots(data)
        .into_iter()
        .filter(|s| s.kind == Kind::Controller)
        .collect();
    if let Some(p) = pads.iter().find(|s| s.player == Some(1)) {
        return Some(p.clone());
    }
    // Player 1 exists but belongs to no slot.
    if pads.iter().any(|s| s.player.is_some()) {
        return None;
    }
    // Player order follows connection order, which slot numbers follow within a type.
    pads.into_iter()
        .filter(|s| s.connected && !s.unsupported)
        .min_by_key(|s| s.slot.slot)
}

/// "Controller 1 (Guest pad)" or "Controller 1 (no controller connected)".
pub fn controller1_label(data: &Data) -> String {
    match controller1(data) {
        Some(s) => format!("Controller 1 ({})", s.name),
        None => "Controller 1 (no controller connected)".into(),
    }
}

/// Whether this preset sends to a virtual pad: a *Controller* action, or a macro with
/// controller steps (SPEC §5.2 Controllers, rule (c)).
pub fn sends_to_pad(config: &ic_model::config::Config, type_id: &str, preset_id: &str) -> bool {
    use ic_model::macros::StepAction;
    use ic_model::mapping::Action;
    config.preset(type_id, preset_id).is_some_and(|p| {
        p.mappings.values().any(|m| match &m.action {
            Action::Controller(_) => true,
            Action::Macro(id) => config.macros.get(id).is_some_and(|m| {
                m.steps.iter().any(|s| {
                    matches!(
                        s.action,
                        StepAction::ControllerDown(_)
                            | StepAction::ControllerUp(_)
                            | StepAction::ControllerPress { .. }
                    )
                })
            }),
            _ => false,
        })
    })
}

/// The warning a preset pick gets when it makes a pad that isn't Xbox-type a virtual pad
/// (SPEC §5.2 Controllers): the pad's own preset, or a keyboard's or mouse's that sends to
/// Controller 1.
pub fn xbox_pick_warning(data: &Data, slot: &Slot, preset_id: &str) -> Option<String> {
    if slot.kind == Kind::Controller {
        return (seen_as_xbox(slot) && slot.player.is_none()).then(|| {
            "It will be seen as an Xbox pad while remapped: no gyro, touchpad or PlayStation features.".to_owned()
        });
    }
    if !sends_to_pad(&data.config, &slot.slot.type_id, preset_id) {
        return None;
    }
    let pad = controller1(data)?;
    (seen_as_xbox(&pad) && pad.player != Some(1)).then(|| {
        format!(
            "{} becomes Controller 1 and will be seen as an Xbox pad while remapped: no gyro, touchpad or PlayStation features.",
            pad.name
        )
    })
}

/// A pad whose definition doesn't mark it as Xbox-type (generic pads included) is seen as an
/// Xbox pad while virtualised (SPEC §5.2 Controllers).
pub fn seen_as_xbox(slot: &Slot) -> bool {
    slot.kind == Kind::Controller && !slot.definition.is_some_and(|d| d.xbox_type)
}

pub fn slots(data: &Data) -> Vec<Slot> {
    let mut keys: BTreeSet<SlotRef> = BTreeSet::new();
    let devices: Vec<&DeviceStatus> = data.status.iter().flat_map(|s| &s.devices).collect();
    for d in &devices {
        keys.insert(SlotRef::new(d.type_id.clone(), d.slot));
    }
    keys.extend(data.config.device_settings.keys().cloned());
    // A slot whose virtual pad is kept is known (SPEC §4.2).
    let kept: Vec<SlotRef> = data
        .status
        .iter()
        .flat_map(|s| &s.kept_pads)
        .filter_map(|k| SlotRef::parse(k))
        .collect();
    keys.extend(kept.iter().cloned());
    for p in data.config.profiles.values() {
        keys.extend(p.entries.keys().cloned());
    }
    let per_type = |t: &str| keys.iter().filter(|k| k.type_id == t).count();
    let paused = data.status.as_ref().and_then(|s| s.paused.clone());
    let active = data
        .status
        .as_ref()
        .and_then(|s| s.profile_id.as_ref())
        .and_then(|id| data.config.profiles.get(id));
    let mut out: Vec<Slot> = keys
        .iter()
        .map(|k| {
            let status = devices
                .iter()
                .find(|d| d.type_id == k.type_id && d.slot == k.slot)
                .copied();
            let def = data.definition(&k.type_id);
            let type_name = def
                .map(|d| d.name.clone())
                .or_else(|| status.map(|s| s.name.clone()))
                .unwrap_or_else(|| k.type_id.clone());
            let tech_name = if per_type(&k.type_id) >= 2 {
                format!("{type_name} {}", k.slot)
            } else {
                type_name
            };
            let user = data
                .config
                .device_settings
                .get(k)
                .and_then(|d| d.name.clone())
                .filter(|n| !n.trim().is_empty());
            let (status_kind, status_text, why) = match status {
                None if kept.contains(k) => (
                    StatusKind::NotConnected,
                    "Not connected".to_owned(),
                    "Games still see its controller: its virtual pad is kept until it comes back."
                        .to_owned(),
                ),
                None => (
                    StatusKind::NotConnected,
                    "Not connected".to_owned(),
                    "This slot keeps its settings and profile entries until the device comes back."
                        .to_owned(),
                ),
                Some(s) if s.unsupported => (
                    StatusKind::Unsupported,
                    "Not supported yet".to_owned(),
                    "This controller doesn’t send standard gamepad buttons, so a virtual Xbox pad would drop its axes and buttons. It stays as it is.".to_owned(),
                ),
                Some(s) => parse_status(&s.status, paused.is_some()),
            };
            let (preset_id, temporary) = match status.and_then(|s| s.preset_id.clone()) {
                Some(id) => (id, status.is_some_and(|s| s.temporary)),
                None => (
                    match active.and_then(|p| p.entries.get(k)) {
                        None => NO_PRESET.to_owned(),
                        Some(Entry::NoPresetExceptGlobal) => NO_PRESET_EXCEPT_GLOBAL.to_owned(),
                        Some(Entry::Preset(id)) => id.clone(),
                    },
                    false,
                ),
            };
            let missing_preset = active.and_then(|p| p.entries.get(k)).is_some_and(
                |e| matches!(e, Entry::Preset(id) if data.config.preset(&k.type_id, id).is_none()),
            );
            Slot {
                slot: k.clone(),
                name: user.clone().unwrap_or_else(|| tech_name.clone()),
                tech_name: if user.is_some() {
                    tech_name
                } else {
                    String::new()
                },
                kind: kind_of(def, status),
                connected: status.is_some(),
                status: status_kind,
                status_text,
                status_why: why,
                preset_label: preset_label(&data.config, &k.type_id, &preset_id),
                preset_id,
                temporary,
                missing_preset,
                connection: status.map(|s| s.ids.clone()).unwrap_or_default(),
                definition: def,
                player: status.and_then(|s| s.player),
                panel: status.and_then(|s| s.panel.clone()),
                dpi: status.and_then(|s| s.dpi),
                no_access: status.is_some_and(|s| s.no_access),
                unsupported: status.is_some_and(|s| s.unsupported),
                pointer_hint: status.is_some_and(|s| s.pointer_hint),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        (a.kind as u8, a.name.to_lowercase(), a.slot.slot).cmp(&(
            b.kind as u8,
            b.name.to_lowercase(),
            b.slot.slot,
        ))
    });
    out
}

fn kind_order(k: Kind) -> u8 {
    match k {
        Kind::Mouse => 0,
        Kind::Keyboard => 1,
        Kind::Controller => 2,
    }
}

/// The group headings of the device list, in order.
pub fn kind_heading(k: Kind) -> &'static str {
    match k {
        Kind::Mouse => "MICE",
        Kind::Keyboard => "KEYBOARDS",
        Kind::Controller => "CONTROLLERS",
    }
}

pub fn same_group(a: Kind, b: Kind) -> bool {
    kind_order(a) == kind_order(b)
}

/// The service's status string (`Remapped`, `Error: …`) as the pill shows it.
pub fn parse_status(s: &str, paused: bool) -> (StatusKind, String, String) {
    if paused || s == "Paused" {
        return (
            StatusKind::Paused,
            "Paused".into(),
            "Remapping is paused: every device behaves as without the app.".into(),
        );
    }
    if let Some(why) = s.strip_prefix("Error: ") {
        return (StatusKind::Error, "Error".into(), why.to_owned());
    }
    match s {
        "Remapped" => (
            StatusKind::Remapped,
            "Remapped".into(),
            "The app grabs this device or changes its state.".into(),
        ),
        w if w.starts_with("Waiting") => {
            // The service names the key by its evdev code; the label follows the layout.
            let key = w
                .strip_prefix("Waiting for you to release ")
                .and_then(ic_codes::Code::from_name)
                .map(crate::labels::code_label);
            match key {
                Some(k) => (
                    StatusKind::Waiting,
                    format!("Waiting for you to release {k}"),
                    format!("The new mappings start once {k} is released, so no key stays stuck."),
                ),
                None => (
                    StatusKind::Waiting,
                    w.to_owned(),
                    "The new mappings start once the key is released, so no key stays stuck."
                        .into(),
                ),
            }
        }
        _ => (
            StatusKind::Native,
            "Native".into(),
            "The app doesn't interfere with this device (it still reads it for the emergency stop and press to find).".into(),
        ),
    }
}

pub fn preset_label(config: &Config, type_id: &str, id: &str) -> String {
    match id {
        NO_PRESET => "No preset".into(),
        NO_PRESET_EXCEPT_GLOBAL => "No preset (except Global buttons)".into(),
        id => config
            .preset(type_id, id)
            .map(|p| display_name(&p.name, NameKind::Preset))
            .unwrap_or_else(|| "No preset".into()),
    }
}

/// Every entry that names a preset: (profile id, slot), in profile id order (SPEC §5.1
/// Profiles: a preset can be shared by several profiles, or by several slots of one).
pub fn preset_users(config: &Config, type_id: &str, id: &str) -> Vec<(String, SlotRef)> {
    config
        .profiles
        .iter()
        .flat_map(|(pid, p)| {
            p.entries
                .iter()
                .filter(|(slot, e)| {
                    slot.type_id == type_id && matches!(e, Entry::Preset(x) if x == id)
                })
                .map(move |(slot, _)| (pid.clone(), slot.clone()))
        })
        .collect()
}

/// One preset of the Preset menu or the Presets tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetChoice {
    pub id: String,
    pub name: String,
    /// Built-in and read-only (No preset, No preset (except Global buttons)).
    pub locked: bool,
    /// Its file can't be read.
    pub broken: bool,
    pub uses: usize,
}

/// The presets a slot can be on (SPEC §5.1): No preset, No preset (except Global buttons) when
/// the slot has Global buttons, then the type's presets by name.
pub fn preset_choices(data: &Data, slot: &SlotRef) -> Vec<PresetChoice> {
    let config = &data.config;
    let mut out = vec![PresetChoice {
        id: NO_PRESET.into(),
        name: "No preset".into(),
        locked: true,
        broken: false,
        uses: 0,
    }];
    if config
        .device_settings
        .get(slot)
        .is_some_and(|d| !d.global_buttons.is_empty())
    {
        out.push(PresetChoice {
            id: NO_PRESET_EXCEPT_GLOBAL.into(),
            name: "No preset (except Global buttons)".into(),
            locked: true,
            broken: false,
            uses: 0,
        });
    }
    let mut own: Vec<PresetChoice> = config
        .presets
        .get(&slot.type_id)
        .into_iter()
        .flatten()
        .map(|(id, p)| PresetChoice {
            id: id.clone(),
            name: display_name(&p.name, NameKind::Preset),
            locked: false,
            broken: data
                .items
                .get(&format!("presets/{}/{id}.toml", slot.type_id))
                .is_some_and(|i| i.problem.is_some()),
            uses: preset_users(config, &slot.type_id, id).len(),
        })
        .collect();
    // A file broken since the service started has no last good version: listed by its id, so
    // it can be seen and reset (SPEC §5.2 Emergency stop and failures).
    let folder = format!("presets/{}/", slot.type_id);
    for (path, item) in &data.items {
        if let Some(id) = path
            .strip_prefix(&folder)
            .and_then(|p| p.strip_suffix(".toml"))
            && item.problem.is_some()
            && !own.iter().any(|p| p.id == id)
        {
            own.push(PresetChoice {
                id: id.to_owned(),
                name: id.to_owned(),
                locked: false,
                broken: true,
                uses: preset_users(config, &slot.type_id, id).len(),
            });
        }
    }
    own.sort_by_key(|p| p.name.to_lowercase());
    out.extend(own);
    out
}

/// Where a button's mapping comes from (SPEC §5.1 Profiles, Global buttons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The device's own behaviour: no preset, or not changed.
    Default,
    Preset,
    Global,
}

/// The mapping in effect for an input of a slot, and where it comes from. On No preset nothing
/// applies, Global buttons included; on *No preset (except Global buttons)* only those.
pub fn mapping_for(config: &Config, slot: &Slot, input: &str) -> (Mapping, Source) {
    let global = config
        .device_settings
        .get(&slot.slot)
        .and_then(|d| {
            d.global_buttons
                .iter()
                .find(|(k, _)| k.to_string() == input)
        })
        .map(|(_, m)| m.clone());
    if slot.preset_id == NO_PRESET {
        return (Mapping::default(), Source::Default);
    }
    if let Some(g) = global {
        return (g, Source::Global);
    }
    if slot.preset_id == NO_PRESET_EXCEPT_GLOBAL {
        return (Mapping::default(), Source::Default);
    }
    config
        .preset(&slot.slot.type_id, &slot.preset_id)
        .and_then(|p| p.mappings.iter().find(|(k, _)| k.to_string() == input))
        .map(|(_, m)| (m.clone(), Source::Preset))
        .unwrap_or((Mapping::default(), Source::Default))
}

/// What an input does natively: its `emits` in the definition, else its own code.
pub fn default_label(def: Option<&Definition>, input: &str) -> String {
    if let Some(d) = def.and_then(|d| d.inputs.iter().find(|i| i.id == input)) {
        match &d.emits {
            Some(e) if e.is_empty() => return "Nothing".into(),
            Some(e) => {
                return e
                    .iter()
                    .filter_map(|c| ic_codes::Code::from_name(c))
                    .map(labels::code_label)
                    .collect::<Vec<_>>()
                    .join("+");
            }
            None => {}
        }
    }
    let code = input.split_once('/').map_or(input, |(_, c)| c);
    match code {
        "REL_WHEEL+" => "Wheel up".into(),
        "REL_WHEEL-" => "Wheel down".into(),
        "ABS_HAT0Y-" => "D-pad up".into(),
        "ABS_HAT0Y+" => "D-pad down".into(),
        "ABS_HAT0X-" => "D-pad left".into(),
        "ABS_HAT0X+" => "D-pad right".into(),
        c => ic_codes::Code::from_name(c)
            .map(labels::code_label)
            .unwrap_or_else(|| c.to_owned()),
    }
}

/// An input's name: the definition's, else its default.
pub fn input_name(def: Option<&Definition>, input: &str) -> String {
    def.and_then(|d| d.inputs.iter().find(|i| i.id == input))
        .map(|i| i.name.clone())
        .unwrap_or_else(|| {
            let d = default_label(None, input);
            if input.contains("/KEY_") {
                format!("Key {d}")
            } else {
                d
            }
        })
}

/// The drawing a slot shows: its type's own, or the generic one for its kind.
pub fn drawing_for(slot: &Slot) -> &'static Drawing {
    ic_definitions::shipped_drawing(&slot.slot.type_id)
        .unwrap_or_else(|| ic_definitions::generic_drawing(slot.kind))
}

/// A drawn input of one view, with what it does.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub input: String,
    pub d: String,
    pub lead: String,
    pub name: String,
    pub value: String,
    pub badge: String,
    /// 0 unchanged, 1 changed, 2 Global button, 3 disabled, 4 quick record.
    pub state: i32,
    pub inside: bool,
    pub label: (f64, f64),
    /// For a value shown inside its input, the input's width: the value is centred on `label`
    /// and cut to fit, so it never runs into the next tile.
    pub width: f64,
    pub side: Side,
}

/// The input id a drawn input stands for. A generic drawing names standard codes: the input is
/// the first of its type's nodes that has that code (`if0/BTN_SIDE`); without a definition yet,
/// the code stands in.
pub fn spot_input(def: Option<&Definition>, key: &InputKey) -> String {
    match key {
        InputKey::Id(id) => id.clone(),
        InputKey::Code(c) => def
            .and_then(|d| d.nodes.iter().find(|n| n.codes.iter().any(|x| x == c)))
            .map_or_else(|| c.clone(), |n| format!("{}/{c}", n.role)),
    }
}

/// Whether a slot shows a generic drawing (its type has no drawing of its own).
pub fn generic_drawing(slot: &Slot) -> bool {
    ic_definitions::shipped_drawing(&slot.slot.type_id).is_none()
}

/// The view's shapes and inputs; for a view with panel variants, only `variant`'s.
pub fn view_spots(
    data: &Data,
    slot: &Slot,
    view: usize,
    variant: Option<&str>,
) -> (Vec<(String, ShapeClass)>, Vec<Spot>) {
    let drawing = drawing_for(slot);
    let Some(v) = drawing.views.get(view) else {
        return (Vec::new(), Vec::new());
    };
    let shapes = v
        .shapes
        .iter()
        .filter(|s| s.variant.is_none() || s.variant.as_deref() == variant)
        .map(|s| (s.d.clone(), s.class))
        .collect();
    let quick = quick_record_input(data, slot);
    let spots = v
        .inputs
        .iter()
        .filter(|i| i.variant.is_none() || i.variant.as_deref() == variant)
        .map(|i| {
            let input = spot_input(slot.definition, &i.key);
            let (m, src) = mapping_for(&data.config, slot, &input);
            let default = default_label(slot.definition, &input);
            let mut value = labels::action_label(&m.action, &default, &|kind, id| {
                name_of(&data.config, slot, kind, id)
            });
            let state = match (src, &m.action) {
                _ if quick.as_ref() == Some(&input) => 4,
                (Source::Global, _) => 2,
                (_, Action::Disabled) => 3,
                _ if m.is_changed() => 1,
                _ => 0,
            };
            if state == 4 {
                value = QUICK_RECORD.to_owned();
            }
            let lead = i
                .anchor
                .map(|a| {
                    let start = match i.side {
                        Side::Left => (i.label.x + 2.0, i.label.y),
                        Side::Right => (i.label.x - 2.0, i.label.y),
                        Side::Center => (i.label.x, i.label.y + 12.0),
                    };
                    format!("M {} {} L {} {}", start.0, start.1, a.x, a.y)
                })
                .unwrap_or_default();
            Spot {
                name: input_name(slot.definition, &input),
                input,
                d: i.d.clone(),
                lead,
                value: if i.anchor.is_none() && state == 0 {
                    String::new()
                } else {
                    value
                },
                badge: labels::behaviour_badge(&m),
                state,
                inside: i.anchor.is_none(),
                label: (i.label.x, i.label.y),
                width: i.width(),
                side: i.side,
            }
        })
        .collect();
    (shapes, spots)
}

pub fn name_of(config: &Config, slot: &Slot, kind: &str, id: &str) -> String {
    match kind {
        "macro" => config
            .macros
            .get(id)
            .map_or_else(|| "(missing macro)".into(), |m| m.name.clone()),
        "profile" => config
            .profiles
            .get(id)
            .map_or_else(|| "(missing profile)".into(), |p| p.name.clone()),
        _ => preset_label(config, &slot.slot.type_id, id),
    }
}

/// The Changed buttons list (SPEC §7.1): every changed mapping of the preset in effect, plus the
/// Global buttons.
/// The input of this slot's type that is the quick-record shortcut (SPEC §5.1 Macros), if any.
pub fn quick_record_input(data: &Data, slot: &Slot) -> Option<String> {
    match &data.config.settings.quick_record {
        Some(ic_model::settings::QuickRecord::Button { type_id, input })
            if *type_id == slot.slot.type_id =>
        {
            Some(input.to_string())
        }
        _ => None,
    }
}

/// The drawing's and the Changed list's text for the quick-record button.
pub const QUICK_RECORD: &str = "● Quick record";

pub fn changed(data: &Data, slot: &Slot) -> Vec<(String, String, String, String, i32)> {
    let mut ids: BTreeSet<String> = BTreeSet::new();
    let quick = quick_record_input(data, slot);
    ids.extend(quick.clone());
    if slot.preset_id != NO_PRESET {
        if let Some(d) = data.config.device_settings.get(&slot.slot) {
            ids.extend(d.global_buttons.keys().map(|k| k.to_string()));
        }
        if slot.preset_id != NO_PRESET_EXCEPT_GLOBAL
            && let Some(p) = data.config.preset(&slot.slot.type_id, &slot.preset_id)
        {
            ids.extend(
                p.mappings
                    .iter()
                    .filter(|(_, m)| m.is_changed())
                    .map(|(k, _)| k.to_string()),
            );
        }
    }
    ids.into_iter()
        .map(|input| {
            let (m, src) = mapping_for(&data.config, slot, &input);
            let default = default_label(slot.definition, &input);
            let value = labels::action_label(&m.action, &default, &|k, id| {
                name_of(&data.config, slot, k, id)
            });
            let name = input_name(slot.definition, &input);
            if quick.as_ref() == Some(&input) {
                return (input, name, QUICK_RECORD.to_owned(), String::new(), 4);
            }
            let state = match (src, &m.action) {
                (Source::Global, _) => 2,
                (_, Action::Disabled) => 3,
                _ => 1,
            };
            (input, name, value, labels::behaviour_badge(&m), state)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SPEC §5.2: "Waiting for you to release <key>", the key named in the user's layout.
    #[test]
    fn a_waiting_grab_names_its_key() {
        let a = crate::labels::code_label(ic_codes::Code::from_name("KEY_Q").unwrap());
        let (kind, text, why) = parse_status("Waiting for you to release KEY_Q", false);
        assert_eq!(kind, StatusKind::Waiting);
        assert_eq!(text, format!("Waiting for you to release {a}"));
        assert!(why.contains(&format!("once {a} is released")));
        // A pad's trigger or stick: no key to name.
        let (_, text, _) = parse_status("Waiting for you to release a key", false);
        assert_eq!(text, "Waiting for you to release a key");
    }

    /// SPEC §5.2 Controllers: Controller 1 is player 1's slot, else the first connected pad,
    /// else a pad of no slot; a pad without standard roles is never it.
    #[test]
    fn controller_1_is_named_by_its_slot() {
        let pad = |type_id: &str, slot: u32, player: Option<u32>, unsupported: bool| DeviceStatus {
            name: type_id.into(),
            type_id: type_id.into(),
            slot,
            status: "Native".into(),
            kind: "controller".into(),
            player,
            unsupported,
            ..DeviceStatus::default()
        };
        let with = |devices: Vec<DeviceStatus>| Data {
            status: Some(ic_ipc::Status {
                devices,
                ..ic_ipc::Status::default()
            }),
            ..Data::default()
        };
        assert_eq!(
            controller1_label(&with(Vec::new())),
            "Controller 1 (no controller connected)"
        );
        let d = with(vec![
            pad("usb-1209-0003", 1, None, true),
            pad("xbox-one-controller", 2, None, false),
            pad("xbox-one-controller", 1, None, false),
        ]);
        assert_eq!(
            controller1_label(&d),
            "Controller 1 (Xbox One controller 1)"
        );
        let d = with(vec![
            pad("xbox-one-controller", 1, Some(2), false),
            pad("usb-1209-0002", 1, Some(1), false),
        ]);
        let c1 = controller1(&d).unwrap();
        assert_eq!(c1.slot.type_id, "usb-1209-0002");
        assert!(seen_as_xbox(&c1));
        // Player 1 belongs to no slot.
        let d = with(vec![pad("xbox-one-controller", 1, Some(2), false)]);
        assert_eq!(
            controller1_label(&d),
            "Controller 1 (no controller connected)"
        );
    }

    fn item(path: &str, text: &str) -> ConfigItem {
        ConfigItem {
            path: path.into(),
            version: ic_ipc::version(text),
            text: Some(text.into()),
            problem: None,
            last_good: false,
        }
    }

    fn device(type_id: &str, slot: u32, status: &str, preset_id: &str) -> DeviceStatus {
        DeviceStatus {
            name: type_id.into(),
            type_id: type_id.into(),
            slot,
            status: status.into(),
            preset: String::new(),
            preset_id: Some(preset_id.into()),
            temporary: false,
            kind: String::new(),
            shipped: true,
            ids: "usb 1532:0067".into(),
            ..DeviceStatus::default()
        }
    }

    fn data() -> Data {
        let mut d = Data::default();
        d.set_items(vec![
            item("profiles/p.toml", "version = 1\nname = \"Games\"\n[entries]\n\"xbox-one-controller/2\" = \"x\"\n"),
            item(
                "presets/razer-naga-trinity/n.toml",
                "version = 1\nname = \"Action\"\n[mappings.\"side12/KEY_1\"]\naction = \"key\"\nkeys = [\"KEY_Q\"]\n[mappings.\"side12/KEY_2\"]\naction = \"disabled\"\n",
            ),
            item(
                "device-settings/razer-naga-trinity/1.toml",
                "version = 1\nname = \"Main mouse\"\n[global-buttons.\"main/BTN_SIDE\"]\naction = \"dpi\"\nmode = \"hold\"\nstage = 1\n",
            ),
        ]);
        d.status = Some(Status {
            profile_id: Some("p".into()),
            devices: vec![device("razer-naga-trinity", 1, "Remapped", "n")],
            ..Status::default()
        });
        d
    }

    #[test]
    fn a_stored_type_file_is_its_types_definition() {
        let mut d = Data::default();
        let text = "version = 1\nname = \"MMO mouse\"\nkind = \"mouse\"\ngeneric = true\nnodes = [\n  { role = \"if0\", codes = [\"BTN_LEFT\", \"BTN_SIDE\"] },\n  { role = \"if2\", codes = [\"KEY_1\"] },\n]\n[[match]]\nbus = \"usb\"\nvid = 0x1234\npid = 0x5678\n";
        d.set_items(vec![ConfigItem {
            path: "types/usb-1234-5678.toml".into(),
            version: ic_ipc::version(text),
            text: Some(text.into()),
            problem: None,
            last_good: false,
        }]);
        let def = d.definition("usb-1234-5678").expect("its definition");
        assert!(def.generic && def.name == "MMO mouse");
        assert_eq!(
            spot_input(Some(def), &InputKey::Code("BTN_SIDE".into())),
            "if0/BTN_SIDE"
        );
        // A code no node has stays a code; shipped types come first.
        assert_eq!(
            spot_input(Some(def), &InputKey::Code("BTN_EXTRA".into())),
            "BTN_EXTRA"
        );
        assert!(!d.definition("razer-naga-trinity").unwrap().generic);
    }

    #[test]
    fn known_slots_include_unplugged_ones_and_names_follow_the_rules() {
        let d = data();
        let s = slots(&d);
        let keys: Vec<String> = s.iter().map(Slot::key).collect();
        assert_eq!(keys, ["razer-naga-trinity/1", "xbox-one-controller/2"]);
        assert_eq!(s[0].name, "Main mouse");
        assert_eq!(s[0].tech_name, "Razer Naga Trinity");
        assert_eq!(s[0].status, StatusKind::Remapped);
        assert_eq!(s[1].status, StatusKind::NotConnected);
        assert_eq!(s[1].name, "Xbox One controller");
        assert!(s[1].missing_preset);
    }

    #[test]
    fn spots_show_presets_globals_and_disabled() {
        let d = data();
        let s = &slots(&d)[0];
        let side = drawing_for(s)
            .views
            .iter()
            .position(|v| v.id == "side")
            .unwrap();
        let (_, spots) = view_spots(&d, s, side, Some("side12"));
        assert_eq!(spots.len(), 12);
        let one = spots.iter().find(|x| x.input == "side12/KEY_1").unwrap();
        assert_eq!((one.value.as_str(), one.state, one.inside), ("Q", 1, true));
        assert_eq!(
            spots
                .iter()
                .find(|x| x.input == "side12/KEY_2")
                .unwrap()
                .state,
            3
        );
        let (_, top) = view_spots(&d, s, 0, None);
        let front = top.iter().find(|x| x.input == "main/BTN_SIDE").unwrap();
        assert_eq!(
            (front.state, front.value.as_str()),
            (2, "Hold for DPI stage 1")
        );
        assert!(!front.lead.is_empty());
        let names: Vec<String> = changed(&d, s).into_iter().map(|c| c.1).collect();
        assert_eq!(names, ["Button behind wheel (front)", "Side 1", "Side 2"]);
    }
}
