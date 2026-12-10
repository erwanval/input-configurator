//! The button editor's content and what its controls change (SPEC §5.1 Remapping model, §5.2
//! Behaviours, §7.5 remembered settings). Pure: the window and the service are the caller's.

use std::collections::BTreeMap;

use ic_codes::Code;
use ic_model::ids::{NO_PRESET, NO_PRESET_EXCEPT_GLOBAL};
use ic_model::mapping::{
    Action, Behaviour, DpiAction, Mapping, PadButton, PresetAction, PresetTarget, ProfileAction,
    WheelDirection,
};
use ic_model::millis::Millis;

use crate::labels;
use crate::view::{self, Data, Slot, Source};

/// The editor's action tiles, in order.
pub const TILES: [&str; 8] = [
    "Default",
    "Key",
    "Mouse",
    "Controller",
    "Macro",
    "DPI",
    "Profile",
    "Disable",
];

pub fn tile_of(a: &Action) -> usize {
    match a {
        Action::Default => 0,
        Action::Key(_) => 1,
        Action::MouseButton(_) | Action::Wheel(_) => 2,
        Action::Controller(_) => 3,
        Action::Macro(_) => 4,
        Action::Dpi(_) => 5,
        Action::Profile(_) | Action::Preset(_) => 6,
        Action::Disabled => 7,
    }
}

const MOUSE: [(&str, &str); 7] = [
    ("Left click", "BTN_LEFT"),
    ("Right click", "BTN_RIGHT"),
    ("Middle click", "BTN_MIDDLE"),
    ("Back", "BTN_SIDE"),
    ("Forward", "BTN_EXTRA"),
    ("Wheel up", "+"),
    ("Wheel down", "-"),
];

const PAD: [(&str, &str); 17] = [
    ("A", "BTN_SOUTH"),
    ("B", "BTN_EAST"),
    ("X", "BTN_NORTH"),
    ("Y", "BTN_WEST"),
    ("LB", "BTN_TL"),
    ("RB", "BTN_TR"),
    ("LT", "ABS_Z"),
    ("RT", "ABS_RZ"),
    ("View", "BTN_SELECT"),
    ("Menu", "BTN_START"),
    ("Xbox", "BTN_MODE"),
    ("L3", "BTN_THUMBL"),
    ("R3", "BTN_THUMBR"),
    ("D-pad up", "ABS_HAT0Y-"),
    ("D-pad down", "ABS_HAT0Y+"),
    ("D-pad left", "ABS_HAT0X-"),
    ("D-pad right", "ABS_HAT0X+"),
];

pub const ONLINE_TIP: &str = "Turbo and macros may break the rules of online competitive games, and some games detect them from input timing.";

/// Settings remembered per button while switching *what it does* (SPEC §7.5), for the session.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    by_button: BTreeMap<(String, String, String), BTreeMap<usize, Mapping>>,
}

impl Memory {
    fn key(slot: &Slot, input: &str) -> (String, String, String) {
        (slot.key(), slot.preset_id.clone(), input.to_owned())
    }

    pub fn remember(&mut self, slot: &Slot, input: &str, m: &Mapping) {
        if m.action != Action::Default || m.behaviour != Behaviour::Normal {
            self.by_button
                .entry(Self::key(slot, input))
                .or_default()
                .insert(tile_of(&m.action), m.clone());
        }
    }

    pub fn recall(&self, slot: &Slot, input: &str, tile: usize) -> Option<Mapping> {
        self.by_button
            .get(&Self::key(slot, input))?
            .get(&tile)
            .cloned()
    }
}

fn is_wheel_input(input: &str) -> bool {
    input.ends_with("REL_WHEEL+") || input.ends_with("REL_WHEEL-")
}

fn is_trigger(input: &str) -> bool {
    input.ends_with("/ABS_Z") || input.ends_with("/ABS_RZ")
}

/// The behaviours the editor offers (SPEC §5.2 Behaviours); empty when only Normal applies, so
/// the section is hidden.
pub fn behaviours(slot: &Slot, input: &str, action: &Action) -> Vec<Behaviour> {
    let nothing = view::default_label(slot.definition, input) == "Nothing";
    if is_wheel_input(input) || (*action == Action::Default && nothing) {
        return Vec::new();
    }
    let all = [
        Behaviour::Normal,
        Behaviour::Toggle,
        Behaviour::Turbo,
        Behaviour::ToggleTurbo,
    ];
    let ok: Vec<Behaviour> = all.into_iter().filter(|b| action.allows(*b)).collect();
    if ok.len() <= 1 { Vec::new() } else { ok }
}

pub fn behaviour_text(b: Behaviour, action: &Action) -> (&'static str, &'static str) {
    match (action, b) {
        (Action::Macro(_), Behaviour::Normal) => ("Play once", "Plays the macro one time."),
        (Action::Macro(_), Behaviour::Turbo) => (
            "Loop while held",
            "Replays the macro as long as you hold the button.",
        ),
        (Action::Macro(_), _) => (
            "Loop until pressed again",
            "Press once to start looping, press again to stop.",
        ),
        (Action::Wheel(_), Behaviour::Normal) => ("Normal", "One notch per press."),
        (Action::Wheel(_), Behaviour::Turbo) => (
            "Repeat while held",
            "Scrolls at the interval while you hold the button.",
        ),
        (Action::Wheel(_), _) => ("Toggle repeat", "Scrolls until you press again."),
        (_, Behaviour::Normal) => ("Normal", "Works like a normal button."),
        (_, Behaviour::Toggle) => (
            "Toggle",
            "Press once to hold it down, press again to release.",
        ),
        (_, Behaviour::Turbo) => (
            "Repeat while held",
            "Repeats as long as you hold the button.",
        ),
        (_, Behaviour::ToggleTurbo) => (
            "Toggle repeat",
            "Press once to start repeating, press again to stop.",
        ),
    }
}

/// The small press/output diagram of a behaviour card (spike T0).
pub fn timeline(b: Behaviour) -> (String, String) {
    let pulses = |xs: &[(u32, u32)], y: u32| {
        let mut d = format!("M4 {y}");
        for (a, b) in xs {
            d += &format!(" L{a} {y} L{a} {} L{b} {} L{b} {y}", y - 6, y - 6);
        }
        d + &format!(" L108 {y}")
    };
    let rep = |a: u32, b: u32| {
        (a..b.saturating_sub(4))
            .step_by(9)
            .map(|x| (x, x + 4))
            .collect::<Vec<_>>()
    };
    let (i, o) = match b {
        Behaviour::Normal => (vec![(24, 80)], vec![(24, 80)]),
        Behaviour::Toggle => (vec![(16, 26), (74, 84)], vec![(16, 74)]),
        Behaviour::Turbo => (vec![(24, 80)], rep(24, 84)),
        Behaviour::ToggleTurbo => (vec![(16, 26), (74, 84)], rep(16, 78)),
    };
    (pulses(&i, 13), pulses(&o, 30))
}

/// What the editor shows for one button.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub title: String,
    pub default_text: String,
    pub footer: String,
    pub mode: i32,
    pub lock_text: String,
    pub global_shown: bool,
    pub global_on: bool,
    /// Under an on Global switch (SPEC §5.1 Profiles): "Not active in: Desktop (No preset)",
    /// and the preset's own mapping it replaces.
    pub global_note: String,
    pub replaced: String,
    pub tile: usize,
    pub dpi_allowed: bool,
    pub can_reset: bool,
    pub keys: Vec<String>,
    pub value_label: String,
    pub options: Vec<String>,
    pub option: String,
    pub scope: i32,
    /// "Switch to": next, previous, a fixed one or a cycle list, as offered for the scope.
    pub modes: Vec<String>,
    pub mode_label: String,
    /// The fixed target's choices and pick, when the mode is a fixed one.
    pub targets: Vec<String>,
    pub target: String,
    /// The cycle list's names in order, when the mode is a cycle; and what can still be added.
    pub cycle: Option<Vec<String>>,
    pub cycle_add: Vec<String>,
    pub behaviours: Vec<(Behaviour, bool)>,
    pub interval: Option<(String, bool, String, String, String, String)>,
    pub trigger: Option<(u8, String)>,
    /// (tone, text): 1 blue, 2 amber, 3 red, 4 purple.
    pub callouts: Vec<(i32, String)>,
}

fn quick_record_button(data: &Data, slot: &Slot, input: &str) -> bool {
    view::quick_record_input(data, slot).as_deref() == Some(input)
}

/// Whether any button switches profile or preset in these mappings.
fn switches<'a>(mut maps: impl Iterator<Item = &'a ic_model::mapping::Mapping>) -> bool {
    maps.any(|m| matches!(m.action, Action::Profile(_) | Action::Preset(_)))
}

/// The "no way back" warning (SPEC §5.1 Profiles, mockup v4 `noWayBack`): a profile-switch or
/// preset-cycle action that leads somewhere no button leads back from.
pub fn no_way_back(data: &Data, slot: &Slot, action: &Action) -> Option<String> {
    use ic_model::mapping::{PresetAction, PresetTarget, ProfileAction};
    let config = &data.config;
    let globals = config.device_settings.get(&slot.slot);
    match action {
        Action::Profile(ProfileAction::Cycle(l)) if l.is_empty() => {
            Some("the list is empty, so this button does nothing.".into())
        }
        Action::Preset(PresetAction::Cycle(l)) if l.is_empty() => {
            Some("the list is empty, so this button does nothing.".into())
        }
        Action::Profile(p) => {
            let targets: Vec<&String> = match p {
                ProfileAction::Fixed(t) => vec![t],
                ProfileAction::Cycle(l) => l.iter().collect(),
                ProfileAction::Next | ProfileAction::Previous => config.profiles.keys().collect(),
            };
            targets.into_iter().find_map(|t| {
                let profile = config.profiles.get(t)?;
                // Any slot's preset or Global buttons in that profile.
                let maps = profile
                    .entries
                    .iter()
                    .filter_map(|(s, e)| match e {
                        ic_model::profile::Entry::Preset(id) => config.preset(&s.type_id, id),
                        ic_model::profile::Entry::NoPresetExceptGlobal => None,
                    })
                    .flat_map(|p| p.mappings.values())
                    .chain(
                        profile
                            .entries
                            .keys()
                            .filter_map(|s| config.device_settings.get(s))
                            .flat_map(|d| d.global_buttons.values()),
                    );
                (!switches(maps)).then(|| {
                    format!(
                        "In “{}”, no button switches profile; use the tray to come back.",
                        profile.name
                    )
                })
            })
        }
        Action::Preset(p) => {
            let targets: Vec<&PresetTarget> = match p {
                PresetAction::Fixed(t) => vec![t],
                PresetAction::Cycle(l) => l.iter().collect(),
            };
            let word = match slot.kind {
                ic_definitions::Kind::Mouse => "mouse",
                ic_definitions::Kind::Keyboard => "keyboard",
                ic_definitions::Kind::Controller => "controller",
            };
            targets.into_iter().find_map(|t| {
                let own: Vec<&ic_model::mapping::Mapping> = match t {
                    PresetTarget::NoPreset => Vec::new(),
                    PresetTarget::NoPresetExceptGlobal => {
                        globals.iter().flat_map(|d| d.global_buttons.values()).collect()
                    }
                    PresetTarget::Preset(id) => config
                        .preset(&slot.slot.type_id, id)
                        .iter()
                        .flat_map(|p| p.mappings.values())
                        .chain(globals.iter().flat_map(|d| d.global_buttons.values()))
                        .collect(),
                };
                (!switches(own.into_iter())).then(|| {
                    let name = match t {
                        PresetTarget::NoPreset => "No preset".to_owned(),
                        PresetTarget::NoPresetExceptGlobal => {
                            "No preset (except Global buttons)".to_owned()
                        }
                        PresetTarget::Preset(id) => {
                            view::preset_label(config, &slot.slot.type_id, id)
                        }
                    };
                    format!(
                        "On “{name}”, no button of this {word} switches back; use the Preset menu or select a profile from the tray."
                    )
                })
            })
        }
        _ => None,
    }
}

pub fn state(data: &Data, slot: &Slot, input: &str) -> State {
    let (m, src) = view::mapping_for(&data.config, slot, input);
    let mut s = State {
        title: view::input_name(slot.definition, input),
        default_text: view::default_label(slot.definition, input),
        footer: format!("Changes apply instantly · preset “{}”", slot.preset_label),
        global_shown: true,
        global_on: src == Source::Global,
        tile: tile_of(&m.action),
        dpi_allowed: slot.definition.is_some_and(|d| d.dpi.is_some()),
        ..State::default()
    };
    if s.global_on {
        s.footer = format!("Global button · device settings of {}", slot.name);
        // Profiles where the slot is on No preset turn Global buttons off.
        let inactive: Vec<String> = data
            .config
            .profile_order()
            .iter()
            .filter_map(|id| data.config.profiles.get(*id))
            .filter(|p| !p.entries.contains_key(&slot.slot))
            .map(|p| format!("{} (No preset)", p.name))
            .collect();
        if !inactive.is_empty() {
            s.global_note = format!("Not active in: {}", limit_names(&inactive, 2));
        }
        let own = data
            .config
            .preset(&slot.slot.type_id, &slot.preset_id)
            .and_then(|p| p.mappings.iter().find(|(k, _)| k.to_string() == input))
            .map(|(_, m)| m)
            .filter(|m| m.is_changed());
        if let Some(own) = own {
            let label = labels::action_label(
                &own.action,
                &view::default_label(slot.definition, input),
                &|kind, id| view::name_of(&data.config, slot, kind, id),
            );
            s.replaced = format!(
                "This preset’s own mapping, {label}, is “replaced by the Global button” and comes back when you turn it off."
            );
        }
    }
    let preset_item = format!("presets/{}/{}.toml", slot.slot.type_id, slot.preset_id);
    let broken = data
        .items
        .get(&preset_item)
        .is_some_and(|i| i.problem.is_some());
    if slot.unsupported {
        s.mode = 4;
        s.lock_text = "Not supported yet: this controller is listed so you know the app sees it. It stays as it is.".into();
        s.global_shown = false;
        return s;
    }
    if quick_record_button(data, slot, input) {
        s.mode = 3;
        s.lock_text = "Quick record (set in Settings). Pressing it starts and stops a macro recording, anywhere. It never makes the app grab this device by itself.".into();
        if let Some(def) = slot.definition
            && def.inputs.iter().any(|i| i.id == input && i.needs_unlock)
        {
            s.lock_text += &format!(
                " It reports only while a {} preset (or a Global button) unlocks the {}.",
                def.name,
                def.unlock_name.as_deref().unwrap_or("special keys")
            );
        }
        s.global_shown = false;
        // Its own mapping is kept for when it stops being the shortcut (SPEC §5.1 Macros).
        if m.is_changed() {
            let label = labels::action_label(
                &m.action,
                &view::default_label(slot.definition, input),
                &|kind, id| view::name_of(&data.config, slot, kind, id),
            );
            s.replaced = format!("Its mapping here, {label}, is kept: “replaced by Quick record”.");
        }
        return s;
    }
    if slot.preset_id == NO_PRESET {
        s.mode = 1;
        s.global_shown = false;
        s.lock_text = "No preset is this device's own behaviour and can't be changed. Nothing is grabbed and nothing is changed. Create a preset to start remapping; it starts from these defaults.".into();
        if view::seen_as_xbox(slot) {
            s.callouts.push((2, xbox_warning(&slot.name, false)));
        }
        return s;
    }
    if slot.preset_id == NO_PRESET_EXCEPT_GLOBAL && !s.global_on {
        s.mode = 2;
        s.lock_text = "No preset (except Global buttons): only Global buttons work; every other button keeps the device's default. Make this one a Global button to change it here.".into();
        return s;
    }
    if broken && !s.global_on {
        s.mode = 4;
        s.lock_text =
            "This preset's file can't be read, so it is read-only. Reset it from the Presets tab."
                .into();
        return s;
    }
    s.can_reset = m.is_changed() && !s.global_on;
    match &m.action {
        Action::Key(codes) => {
            s.keys = codes.iter().map(|c| labels::code_label(*c)).collect();
            s.value_label = s.keys.join("+");
        }
        Action::MouseButton(_) | Action::Wheel(_) => {
            s.value_label = "Mouse button or wheel".into();
            s.options = MOUSE.iter().map(|(l, _)| (*l).to_owned()).collect();
            s.option = mouse_label(&m.action).to_owned();
        }
        Action::Controller(b) => {
            if slot.kind == ic_definitions::Kind::Controller {
                s.value_label = "Sent on this controller's virtual pad".into();
            } else {
                // Who gets it (SPEC §5.2 Controllers): player 1's slot, or a pad of its own.
                let c1 = view::controller1(data);
                s.value_label = format!("Sent to {}", view::controller1_label(data));
                match c1 {
                    Some(p) if view::seen_as_xbox(&p) && p.player != Some(1) => {
                        s.callouts.push((2, xbox_warning(&p.name, true)));
                    }
                    None => s.callouts.push((1, "No controller is connected: the app creates a virtual pad for this output. The first controller you connect takes it over and becomes player 1.".into())),
                    Some(_) => {}
                }
            }
            s.options = PAD.iter().map(|(l, _)| (*l).to_owned()).collect();
            s.option = PAD
                .iter()
                .find(|(_, c)| *c == b.to_string())
                .map_or_else(|| b.to_string(), |(l, _)| (*l).to_owned());
        }
        Action::Macro(id) => {
            s.value_label = "Macro".into();
            s.options = macro_names(data);
            s.option = data
                .config
                .macros
                .get(id)
                .map_or_else(|| "(missing macro)".into(), |m| m.name.clone());
            if !data.config.macros.contains_key(id) {
                s.callouts.push((3, "Its macro is missing or can't be read, so this button acts as Default for now. Pick another macro to fix it.".into()));
            }
        }
        Action::Dpi(d) => {
            s.value_label = "DPI action".into();
            s.options = dpi_options(data, slot, input);
            s.option = dpi_label(d);
        }
        Action::Profile(_) | Action::Preset(_) => {
            s.scope = i32::from(matches!(m.action, Action::Preset(_)));
            let device = s.scope == 1;
            s.modes = switch_modes(device)
                .iter()
                .map(|m| (*m).to_owned())
                .collect();
            s.mode_label = switch_mode(&m.action).to_owned();
            if let Some(list) = cycle_names(data, slot, &m.action) {
                s.cycle_add = targets(data, slot, device)
                    .into_iter()
                    .filter(|t| !list.contains(t))
                    .collect();
                s.cycle = Some(list);
            } else if matches!(
                m.action,
                Action::Profile(ProfileAction::Fixed(_)) | Action::Preset(PresetAction::Fixed(_))
            ) {
                s.targets = targets(data, slot, device);
                s.target = target_label(data, slot, &m.action);
            }
            if matches!(m.action, Action::Preset(_)) {
                s.callouts.push((1, "A preset switch from a button is temporary: the profile isn't changed, and selecting a profile ends it.".into()));
            }
            if let Some(w) = no_way_back(data, slot, &m.action) {
                s.callouts.push((2, format!("No way back: {w}")));
            }
        }
        Action::Default | Action::Disabled => {}
    }
    s.behaviours = behaviours(slot, input, &m.action)
        .into_iter()
        .map(|b| {
            (
                b,
                b == m.behaviour
                    || (matches!(m.action, Action::Macro(_))
                        && m.behaviour == Behaviour::Toggle
                        && b == Behaviour::ToggleTurbo),
            )
        })
        .collect();
    if m.behaviour.repeats() && !s.behaviours.is_empty() {
        let (lo, hi) = (m.action.min_interval(), m.action.max_interval());
        let mods = match &m.action {
            Action::Key(k) => k.len().saturating_sub(1),
            _ => 0,
        };
        let hint = if matches!(m.action, Action::Macro(_)) {
            "0 ms to 60 s. One loop lasts at least 40 ms.".to_owned()
        } else if mods > 0 {
            format!(
                "Minimum {lo} ms for a shortcut with {mods} modifier{} (its keys are sent 5 ms apart); maximum 10 s.",
                if mods > 1 { "s" } else { "" }
            )
        } else {
            format!(
                "Minimum {lo} ms ({} per second), so games don't miss presses; maximum {} s.",
                1000 / lo.max(1),
                hi / 1000
            )
        };
        let title = if matches!(m.action, Action::Macro(_)) {
            "Pause between loops"
        } else {
            "Repeat every"
        };
        s.interval = Some(match m.interval() {
            Millis::Fixed(v) => (
                title.into(),
                true,
                v.to_string(),
                v.to_string(),
                v.to_string(),
                hint,
            ),
            Millis::Range(a, b) => (
                title.into(),
                false,
                a.to_string(),
                a.to_string(),
                b.to_string(),
                hint,
            ),
        });
    }
    if is_trigger(input) && m.is_changed() {
        let p = m.press_point();
        s.trigger = Some((
            p,
            format!(
                "Counts as pressed past {p} % of its travel, released below {} %.{}",
                p.saturating_sub(5),
                if m.action == Action::Default {
                    " Sent as a button: fully pressed or released."
                } else {
                    " Its analog value isn't sent; it only fires this action."
                }
            ),
        ));
    }
    s
}

fn mouse_label(a: &Action) -> &'static str {
    match a {
        Action::Wheel(WheelDirection::Up) => "Wheel up",
        Action::Wheel(WheelDirection::Down) => "Wheel down",
        Action::MouseButton(c) => MOUSE
            .iter()
            .find(|(_, n)| c.name() == Some(*n))
            .map_or("Left click", |(l, _)| l),
        _ => "Left click",
    }
}

fn macro_names(data: &Data) -> Vec<String> {
    let mut v: Vec<String> = data
        .config
        .macros
        .values()
        .map(|m| m.name.clone())
        .collect();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

fn stages(data: &Data, slot: &Slot) -> u32 {
    data.config
        .device_settings
        .get(&slot.slot)
        .and_then(|d| d.dpi_stages.as_ref())
        .map_or(1, |s| u32::try_from(s.len()).unwrap_or(1))
}

fn dpi_options(data: &Data, slot: &Slot, input: &str) -> Vec<String> {
    let n = stages(data, slot);
    let mut v = vec!["Next DPI stage".to_owned(), "Previous DPI stage".to_owned()];
    v.extend((1..=n).map(|i| format!("Set DPI stage {i}")));
    if !is_wheel_input(input) {
        v.extend((1..=n).map(|i| format!("Hold for DPI stage {i}")));
    }
    v
}

fn dpi_label(d: &DpiAction) -> String {
    match d {
        DpiAction::Next => "Next DPI stage".into(),
        DpiAction::Previous => "Previous DPI stage".into(),
        DpiAction::Set(n) => format!("Set DPI stage {n}"),
        DpiAction::Hold(n) => format!("Hold for DPI stage {n}"),
    }
}

fn targets(data: &Data, slot: &Slot, device: bool) -> Vec<String> {
    if device {
        let mut v = vec!["No preset".to_owned()];
        if data.config.has_global_buttons(&slot.slot) {
            v.push("No preset (except Global buttons)".into());
        }
        let mut names: Vec<String> = data
            .config
            .presets
            .get(&slot.slot.type_id)
            .map(|ps| ps.values().map(|p| p.name.clone()).collect())
            .unwrap_or_default();
        names.sort_by_key(|n| n.to_lowercase());
        v.extend(names);
        v
    } else {
        data.config
            .profile_order()
            .iter()
            .filter_map(|id| data.config.profiles.get(*id))
            .map(|p| p.name.clone())
            .collect()
    }
}

/// SPEC §5.2 Virtual devices: once a mouse's pointer goes through its virtual device, KDE's
/// settings for that device set its speed.
pub fn pointer_hint(slot: &Slot) -> String {
    let name = slot
        .definition
        .map_or_else(|| slot.name.clone(), |d| d.name.clone());
    format!(
        "Pointer speed now comes from “{name} (Input Configurator)” in KDE’s mouse settings: the app now sends this mouse’s pointer through its virtual device. Set its speed and acceleration there once; KDE remembers them."
    )
}

/// SPEC §5.2 Controllers: a pad that isn't Xbox-type loses its own features while virtualised.
/// `becomes`: it is made Controller 1 by this choice.
pub fn xbox_warning(name: &str, becomes: bool) -> String {
    if becomes {
        format!(
            "{name} becomes Controller 1 and will be seen as an Xbox pad while remapped: no gyro, touchpad or PlayStation features."
        )
    } else {
        "This controller will be seen as an Xbox pad while remapped: no gyro, touchpad or PlayStation features.".into()
    }
}

/// "A, B +3": at most `max` names, then how many more (mockup v4 `limitNames`).
pub fn limit_names(names: &[String], max: usize) -> String {
    if names.len() <= max {
        names.join(", ")
    } else {
        format!("{} +{}", names[..max].join(", "), names.len() - max)
    }
}

/// The "Switch to" choices (mockup v4 `profileDetail`).
pub fn switch_modes(device: bool) -> &'static [&'static str] {
    if device {
        &["A preset", "Cycle through a list"]
    } else {
        &[
            "Next profile",
            "Previous profile",
            "A profile",
            "Cycle through a list",
        ]
    }
}

fn switch_mode(a: &Action) -> &'static str {
    match a {
        Action::Profile(ProfileAction::Next) => "Next profile",
        Action::Profile(ProfileAction::Previous) => "Previous profile",
        Action::Profile(ProfileAction::Fixed(_)) => "A profile",
        Action::Preset(PresetAction::Fixed(_)) => "A preset",
        _ => "Cycle through a list",
    }
}

fn preset_target_label(data: &Data, slot: &Slot, t: &PresetTarget) -> String {
    match t {
        PresetTarget::NoPreset => "No preset".into(),
        PresetTarget::NoPresetExceptGlobal => "No preset (except Global buttons)".into(),
        PresetTarget::Preset(id) => view::preset_label(&data.config, &slot.slot.type_id, id),
    }
}

/// A cycle list's names, in order; a missing target says so (SPEC §5.2: it is skipped).
fn cycle_names(data: &Data, slot: &Slot, a: &Action) -> Option<Vec<String>> {
    match a {
        Action::Profile(ProfileAction::Cycle(l)) => Some(
            l.iter()
                .map(|id| {
                    data.config
                        .profiles
                        .get(id)
                        .map_or_else(|| "(missing profile)".into(), |p| p.name.clone())
                })
                .collect(),
        ),
        Action::Preset(PresetAction::Cycle(l)) => Some(
            l.iter()
                .map(|t| preset_target_label(data, slot, t))
                .collect(),
        ),
        _ => None,
    }
}

fn preset_target(data: &Data, slot: &Slot, name: &str) -> Option<PresetTarget> {
    Some(match name {
        "No preset" => PresetTarget::NoPreset,
        "No preset (except Global buttons)" => PresetTarget::NoPresetExceptGlobal,
        name => PresetTarget::Preset(
            data.config
                .presets
                .get(&slot.slot.type_id)?
                .iter()
                .find(|(_, p)| p.name == name)?
                .0
                .clone(),
        ),
    })
}

fn profile_id(data: &Data, name: &str) -> Option<String> {
    data.config
        .profiles
        .iter()
        .find(|(_, p)| p.name == name)
        .map(|(id, _)| id.clone())
}

/// The mapping after picking a "Switch to" mode. A fixed target starts from the cycle's first
/// one, or the first in list order; a cycle starts from the fixed target, or empty.
pub fn with_switch_mode(data: &Data, current: &Mapping, mode: &str) -> Option<Mapping> {
    let action = match (&current.action, mode) {
        (Action::Profile(_), "Next profile") => Action::Profile(ProfileAction::Next),
        (Action::Profile(_), "Previous profile") => Action::Profile(ProfileAction::Previous),
        (Action::Profile(p), "A profile") => Action::Profile(ProfileAction::Fixed(match p {
            ProfileAction::Fixed(_) => return None,
            ProfileAction::Cycle(l) if !l.is_empty() => l[0].clone(),
            _ => data.config.profile_order().first()?.to_string(),
        })),
        (Action::Profile(p), "Cycle through a list") => {
            Action::Profile(ProfileAction::Cycle(match p {
                ProfileAction::Cycle(_) => return None,
                ProfileAction::Fixed(t) => vec![t.clone()],
                _ => Vec::new(),
            }))
        }
        (Action::Preset(PresetAction::Cycle(l)), "A preset") => Action::Preset(
            PresetAction::Fixed(l.first().cloned().unwrap_or(PresetTarget::NoPreset)),
        ),
        (Action::Preset(PresetAction::Fixed(t)), "Cycle through a list") => {
            Action::Preset(PresetAction::Cycle(vec![t.clone()]))
        }
        _ => return None,
    };
    Some(Mapping {
        action,
        behaviour: Behaviour::Normal,
        ..current.clone()
    })
}

/// A change to a cycle list.
#[derive(Clone, Copy, Debug)]
pub enum CycleEdit<'a> {
    Add(&'a str),
    /// Moves the entry at this index one place up (-1) or down (1).
    Move(usize, i32),
    Remove(usize),
}

fn edit_list<T: Clone>(
    l: &[T],
    edit: CycleEdit,
    add: impl FnOnce(&str) -> Option<T>,
) -> Option<Vec<T>> {
    let mut l = l.to_vec();
    match edit {
        CycleEdit::Add(name) => l.push(add(name)?),
        CycleEdit::Move(i, d) => {
            let j = usize::try_from(i64::try_from(i).ok()? + i64::from(d)).ok()?;
            if i >= l.len() || j >= l.len() {
                return None;
            }
            l.swap(i, j);
        }
        CycleEdit::Remove(i) => {
            if i >= l.len() {
                return None;
            }
            l.remove(i);
        }
    }
    Some(l)
}

/// The mapping after a change to its cycle list (SPEC §5.1 Remapping model).
pub fn with_cycle(data: &Data, slot: &Slot, current: &Mapping, edit: CycleEdit) -> Option<Mapping> {
    let action = match &current.action {
        Action::Profile(ProfileAction::Cycle(l)) => {
            Action::Profile(ProfileAction::Cycle(edit_list(l, edit, |n| {
                profile_id(data, n)
            })?))
        }
        Action::Preset(PresetAction::Cycle(l)) => {
            Action::Preset(PresetAction::Cycle(edit_list(l, edit, |n| {
                preset_target(data, slot, n)
            })?))
        }
        _ => return None,
    };
    Some(Mapping {
        action,
        ..current.clone()
    })
}

fn target_label(data: &Data, slot: &Slot, a: &Action) -> String {
    match a {
        Action::Profile(ProfileAction::Next) => "Next profile".into(),
        Action::Profile(ProfileAction::Previous) => "Previous profile".into(),
        Action::Profile(ProfileAction::Fixed(id)) => data
            .config
            .profiles
            .get(id)
            .map_or_else(|| "(missing profile)".into(), |p| p.name.clone()),
        Action::Profile(ProfileAction::Cycle(l)) => format!("Cycle through {} profiles", l.len()),
        Action::Preset(PresetAction::Fixed(t)) => match t {
            PresetTarget::NoPreset => "No preset".into(),
            PresetTarget::NoPresetExceptGlobal => "No preset (except Global buttons)".into(),
            PresetTarget::Preset(id) => view::preset_label(&data.config, &slot.slot.type_id, id),
        },
        Action::Preset(PresetAction::Cycle(l)) => format!("Cycle through {} presets", l.len()),
        _ => String::new(),
    }
}

/// The mapping after picking an action tile: the remembered one for this button if any (SPEC
/// §7.5), else a starting value; a behaviour the new action doesn't allow becomes Normal.
pub fn with_tile(
    data: &Data,
    slot: &Slot,
    input: &str,
    current: &Mapping,
    tile: usize,
    memory: &Memory,
) -> (Mapping, bool) {
    if let Some(m) = memory.recall(slot, input, tile) {
        return (m, true);
    }
    let action = match tile {
        0 => Action::Default,
        1 => Action::Key(Vec::new()),
        2 => Action::MouseButton(Code::from_name("BTN_LEFT").expect("known")),
        3 => Action::Controller(PadButton::parse("BTN_SOUTH").expect("known")),
        4 => match data.config.macros.keys().next() {
            Some(id) => Action::Macro(id.clone()),
            None => Action::Default,
        },
        5 => Action::Dpi(DpiAction::Next),
        6 => Action::Profile(ProfileAction::Next),
        _ => Action::Disabled,
    };
    let mut m = Mapping {
        action,
        ..current.clone()
    };
    if !behaviours(slot, input, &m.action).contains(&m.behaviour) {
        m.behaviour = if matches!(m.action, Action::Macro(_)) && m.behaviour == Behaviour::Toggle {
            Behaviour::ToggleTurbo
        } else {
            Behaviour::Normal
        };
    }
    if m.interval.is_some_and(|i| {
        i.clamped(m.action.min_interval(), m.action.max_interval())
            .is_some()
    }) {
        m.interval = None;
    }
    (m, false)
}

/// The mapping after picking an option of the action's list (mouse, controller, macro, DPI).
pub fn with_option(data: &Data, current: &Mapping, option: &str) -> Option<Mapping> {
    let action = match &current.action {
        Action::MouseButton(_) | Action::Wheel(_) => {
            let (_, c) = MOUSE.iter().find(|(l, _)| *l == option)?;
            match *c {
                "+" => Action::Wheel(WheelDirection::Up),
                "-" => Action::Wheel(WheelDirection::Down),
                c => Action::MouseButton(Code::from_name(c)?),
            }
        }
        Action::Controller(_) => {
            Action::Controller(PadButton::parse(PAD.iter().find(|(l, _)| *l == option)?.1)?)
        }
        Action::Macro(_) => Action::Macro(
            data.config
                .macros
                .iter()
                .find(|(_, m)| m.name == option)?
                .0
                .clone(),
        ),
        Action::Dpi(_) => Action::Dpi(match option {
            "Next DPI stage" => DpiAction::Next,
            "Previous DPI stage" => DpiAction::Previous,
            o => {
                let n: u32 = o.rsplit(' ').next()?.parse().ok()?;
                if o.starts_with("Hold") {
                    DpiAction::Hold(n)
                } else {
                    DpiAction::Set(n)
                }
            }
        }),
        _ => return None,
    };
    let mut m = Mapping {
        action,
        ..current.clone()
    };
    if !m.action.allows(m.behaviour) {
        m.behaviour = Behaviour::Normal;
    }
    Some(m)
}

/// The mapping after choosing a profile or preset target.
pub fn with_target(
    data: &Data,
    slot: &Slot,
    current: &Mapping,
    device: bool,
    target: &str,
) -> Option<Mapping> {
    let action = if device {
        Action::Preset(PresetAction::Fixed(preset_target(data, slot, target)?))
    } else {
        Action::Profile(match target {
            "Next profile" => ProfileAction::Next,
            "Previous profile" => ProfileAction::Previous,
            name => ProfileAction::Fixed(profile_id(data, name)?),
        })
    };
    Some(Mapping {
        action,
        behaviour: Behaviour::Normal,
        ..current.clone()
    })
}

/// The mapping after typing an interval (`which`: 0 fixed, 1 range start, 2 range end), clamped to
/// the action's limits (SPEC §5.2 Behaviours).
pub fn with_interval(current: &Mapping, which: i32, text: &str) -> Option<Mapping> {
    let v: u32 = text.trim().parse().ok()?;
    let (lo, hi) = (current.action.min_interval(), current.action.max_interval());
    let v = v.clamp(lo, hi);
    let interval = match (which, current.interval()) {
        (0, _) => Millis::Fixed(v),
        (1, Millis::Range(_, b)) => Millis::Range(v.min(b), v.max(b)),
        (2, Millis::Range(a, _)) => Millis::Range(a.min(v), a.max(v)),
        (1 | 2, Millis::Fixed(f)) => Millis::Range(v.min(f), v.max(f)),
        _ => return None,
    };
    Some(Mapping {
        interval: Some(interval),
        ..current.clone()
    })
}

/// Fixed or random interval: random starts at ±10 % of the fixed value.
pub fn with_interval_mode(current: &Mapping, fixed: bool) -> Mapping {
    let (lo, hi) = (current.action.min_interval(), current.action.max_interval());
    let interval = match (fixed, current.interval()) {
        (true, Millis::Range(a, b)) => Millis::Fixed((a + b) / 2),
        (false, Millis::Fixed(v)) => {
            Millis::Range((v * 9 / 10).clamp(lo, hi), (v * 11 / 10).clamp(lo, hi))
        }
        (_, same) => same,
    };
    Mapping {
        interval: Some(interval),
        ..current.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot() -> Slot {
        let d = Data {
            status: Some(ic_ipc::Status {
                devices: vec![ic_ipc::DeviceStatus {
                    type_id: "razer-naga-trinity".into(),
                    slot: 1,
                    status: "Native".into(),
                    preset_id: Some("n".into()),
                    ..ic_ipc::DeviceStatus::default()
                }],
                ..ic_ipc::Status::default()
            }),
            ..Data::default()
        };
        view::slots(&d).remove(0)
    }

    #[test]
    fn no_way_back_names_where_nothing_switches_back() {
        use ic_model::mapping::{PresetAction, PresetTarget, ProfileAction};
        let item = |path: &str, text: &str| ic_ipc::ConfigItem {
            path: path.into(),
            version: ic_ipc::version(text),
            text: Some(text.into()),
            problem: None,
            last_good: false,
        };
        let mut d = Data::default();
        d.set_items(vec![
            item(
                "profiles/p.toml",
                "version = 1\nname = \"Games\"\n[entries]\n\"razer-naga-trinity/1\" = \"n\"\n",
            ),
            item("profiles/q.toml", "version = 1\nname = \"Desktop\"\n"),
            item(
                "presets/razer-naga-trinity/n.toml",
                "version = 1\nname = \"Action\"\n[mappings.\"side12/KEY_1\"]\naction = \"profile\"\nmode = \"fixed\"\ntarget = \"q\"\n",
            ),
            item("presets/razer-naga-trinity/m.toml", "version = 1\nname = \"Menus\"\n"),
        ]);
        let s = slot();
        // Desktop has no switch back; Games has one (this very button).
        let to_desktop = Action::Profile(ProfileAction::Fixed("q".into()));
        assert_eq!(
            no_way_back(&d, &s, &to_desktop).as_deref(),
            Some("In “Desktop”, no button switches profile; use the tray to come back.")
        );
        let to_games = Action::Profile(ProfileAction::Fixed("p".into()));
        assert_eq!(no_way_back(&d, &s, &to_games), None);
        // A preset with no switch, and an empty cycle list.
        let to_menus = Action::Preset(PresetAction::Fixed(PresetTarget::Preset("m".into())));
        assert!(
            no_way_back(&d, &s, &to_menus)
                .unwrap()
                .starts_with("On “Menus”, no button of this mouse")
        );
        let empty = Action::Profile(ProfileAction::Cycle(Vec::new()));
        assert_eq!(
            no_way_back(&d, &s, &empty).as_deref(),
            Some("the list is empty, so this button does nothing.")
        );
    }

    /// SPEC §5.1 Remapping model: a cycle through profiles or this device's presets, built-ins
    /// included, picked and ordered in the editor.
    #[test]
    fn cycle_lists_are_built_in_the_editor() {
        use ic_model::mapping::{PresetAction, PresetTarget, ProfileAction};
        let item = |path: &str, text: &str| ic_ipc::ConfigItem {
            path: path.into(),
            version: ic_ipc::version(text),
            text: Some(text.into()),
            problem: None,
            last_good: false,
        };
        let mut d = Data::default();
        d.set_items(vec![
            item("profiles/p.toml", "version = 1\nname = \"Games\"\n"),
            item("profiles/q.toml", "version = 1\nname = \"Desktop\"\n"),
            item(
                "presets/razer-naga-trinity/m.toml",
                "version = 1\nname = \"Menus\"\n",
            ),
        ]);
        let s = slot();
        let m = |action| Mapping {
            action,
            ..Mapping::default()
        };
        // What the editor shows with this mapping on Side 1 of the slot's preset "n".
        let shown = |map: &Mapping| {
            let mut d2 = d.clone();
            let mut p = ic_model::preset::Preset::new("Action");
            p.mappings.insert(
                ic_codes::InputId::parse("side12/KEY_1").unwrap(),
                map.clone(),
            );
            d2.config
                .presets
                .entry("razer-naga-trinity".into())
                .or_default()
                .insert("n".into(), p);
            state(&d2, &s, "side12/KEY_1")
        };
        // Fixed → cycle keeps the target; cycle → fixed takes the first.
        let fixed = m(Action::Profile(ProfileAction::Fixed("q".into())));
        let cyc = with_switch_mode(&d, &fixed, "Cycle through a list").unwrap();
        assert_eq!(
            cyc.action,
            Action::Profile(ProfileAction::Cycle(vec!["q".into()]))
        );
        let st = shown(&cyc);
        assert_eq!(st.mode_label, "Cycle through a list");
        assert_eq!(st.cycle.as_deref(), Some(&["Desktop".to_owned()][..]));
        assert_eq!(st.cycle_add, ["Games"]);
        assert!(st.targets.is_empty());
        let two = with_cycle(&d, &s, &cyc, CycleEdit::Add("Games")).unwrap();
        let up = with_cycle(&d, &s, &two, CycleEdit::Move(1, -1)).unwrap();
        assert_eq!(
            up.action,
            Action::Profile(ProfileAction::Cycle(vec!["p".into(), "q".into()]))
        );
        assert_eq!(with_cycle(&d, &s, &up, CycleEdit::Move(1, 1)), None);
        let back = with_switch_mode(&d, &up, "A profile").unwrap();
        assert_eq!(
            back.action,
            Action::Profile(ProfileAction::Fixed("p".into()))
        );
        // Next → cycle starts empty: the "no way back" warning says so.
        let next = m(Action::Profile(ProfileAction::Next));
        let empty = with_switch_mode(&d, &next, "Cycle through a list").unwrap();
        let st = shown(&empty);
        assert_eq!(st.cycle.as_deref(), Some(&[][..]));
        assert!(
            st.callouts
                .iter()
                .any(|(_, t)| t.contains("the list is empty"))
        );
        // This device's presets: the built-in No preset can be in the list.
        let preset = m(Action::Preset(PresetAction::Fixed(PresetTarget::Preset(
            "m".into(),
        ))));
        let pc = with_switch_mode(&d, &preset, "Cycle through a list").unwrap();
        let pc = with_cycle(&d, &s, &pc, CycleEdit::Add("No preset")).unwrap();
        assert_eq!(
            pc.action,
            Action::Preset(PresetAction::Cycle(vec![
                PresetTarget::Preset("m".into()),
                PresetTarget::NoPreset
            ]))
        );
        let pc = with_cycle(&d, &s, &pc, CycleEdit::Remove(0)).unwrap();
        assert_eq!(
            pc.action,
            Action::Preset(PresetAction::Cycle(vec![PresetTarget::NoPreset]))
        );
        assert_eq!(with_cycle(&d, &s, &pc, CycleEdit::Add("Nope")), None);
    }

    #[test]
    fn behaviours_follow_the_action_and_the_input() {
        let s = slot();
        assert_eq!(behaviours(&s, "side12/KEY_1", &Action::Default).len(), 4);
        assert!(behaviours(&s, "main/REL_WHEEL+", &Action::Default).is_empty());
        assert!(behaviours(&s, "side12/KEY_1", &Action::Dpi(DpiAction::Next)).is_empty());
        assert_eq!(
            behaviours(&s, "side12/KEY_1", &Action::Macro("m".into())).len(),
            3
        );
    }

    #[test]
    fn switching_actions_remembers_and_drops_what_the_new_action_doesnt_allow() {
        let s = slot();
        let d = Data::default();
        let mut mem = Memory::default();
        let turbo_key = Mapping {
            action: Action::Key(vec![Code::from_name("KEY_Q").unwrap()]),
            behaviour: Behaviour::Toggle,
            ..Mapping::default()
        };
        mem.remember(&s, "side12/KEY_1", &turbo_key);
        let (dpi, _) = with_tile(&d, &s, "side12/KEY_1", &turbo_key, 5, &mem);
        assert_eq!(dpi.behaviour, Behaviour::Normal);
        let (back, restored) = with_tile(&d, &s, "side12/KEY_1", &dpi, 1, &mem);
        assert!(restored);
        assert_eq!(back, turbo_key);
    }

    #[test]
    fn intervals_are_clamped_to_the_actions_limits() {
        let ctrl_c = Mapping {
            action: Action::Key(vec![
                Code::from_name("KEY_LEFTCTRL").unwrap(),
                Code::from_name("KEY_C").unwrap(),
            ]),
            behaviour: Behaviour::Turbo,
            ..Mapping::default()
        };
        assert_eq!(
            with_interval(&ctrl_c, 0, "10").unwrap().interval,
            Some(Millis::Fixed(50))
        );
        let r = with_interval_mode(&ctrl_c, false);
        assert_eq!(r.interval, Some(Millis::Range(90, 110)));
        assert_eq!(
            with_interval(&r, 2, "70").unwrap().interval,
            Some(Millis::Range(70, 90))
        );
    }
}
