//! Mock state for the spike screen: devices, one preset per device, the button editor's entries,
//! the profile list, undo. Nothing here touches devices or files.

use std::collections::BTreeMap;

use crate::drawing::Drawing;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Controller,
}

pub struct Device {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: DeviceKind,
    pub connection: &'static str,
    pub usb_id: &'static str,
    /// None: no drawing, the stage shows the generic list.
    pub drawing: Option<Drawing>,
    /// Inputs listed when there's no drawing: (id, name, default).
    pub generic_inputs: Vec<(&'static str, &'static str, &'static str)>,
    pub has_dpi: bool,
}

impl Device {
    pub fn inputs(&self) -> Vec<(String, String, String)> {
        match &self.drawing {
            Some(d) => d.hotspots.iter().map(|h| (h.id.clone(), h.name.clone(), h.default.clone())).collect(),
            None => self.generic_inputs.iter().map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())).collect(),
        }
    }
    pub fn input_name(&self, id: &str) -> String {
        self.inputs().into_iter().find(|(i, _, _)| i == id).map(|(_, n, _)| n).unwrap_or_else(|| id.to_owned())
    }
    pub fn input_default(&self, id: &str) -> String {
        self.inputs().into_iter().find(|(i, _, _)| i == id).map(|(_, _, d)| d).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionKind {
    Default,
    Key,
    Mouse,
    Controller,
    Macro,
    Dpi,
    Profile,
    Disable,
}

impl ActionKind {
    pub const ALL: [ActionKind; 8] = [
        ActionKind::Default,
        ActionKind::Key,
        ActionKind::Mouse,
        ActionKind::Controller,
        ActionKind::Macro,
        ActionKind::Dpi,
        ActionKind::Profile,
        ActionKind::Disable,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ActionKind::Default => "Default",
            ActionKind::Key => "Key",
            ActionKind::Mouse => "Mouse",
            ActionKind::Controller => "Controller",
            ActionKind::Macro => "Macro",
            ActionKind::Dpi => "DPI",
            ActionKind::Profile => "Profile",
            ActionKind::Disable => "Disable",
        }
    }
    /// Icon path (24×24 viewBox, stroked), from the mockup.
    pub fn icon(self) -> &'static str {
        match self {
            ActionKind::Default => "M4 12a8 8 0 1 0 3-6.2M4 4v4h4",
            ActionKind::Key => "M7 5h10a3 3 0 0 1 3 3v8a3 3 0 0 1-3 3H7a3 3 0 0 1-3-3V8a3 3 0 0 1 3-3zM9 10h6M9 14h4",
            ActionKind::Mouse => "M12 3a6 6 0 0 1 6 6v6a6 6 0 0 1-12 0V9a6 6 0 0 1 6-6zM12 3v7M6 10h12",
            ActionKind::Controller => "M9.8 7a2.2 2.2 0 1 0 4.4 0a2.2 2.2 0 1 0-4.4 0M9.8 17a2.2 2.2 0 1 0 4.4 0a2.2 2.2 0 1 0-4.4 0M4.8 12a2.2 2.2 0 1 0 4.4 0a2.2 2.2 0 1 0-4.4 0M14.8 12a2.2 2.2 0 1 0 4.4 0a2.2 2.2 0 1 0-4.4 0",
            ActionKind::Macro => "M4 6h10M4 12h7M4 18h10M16 10l5 3-5 3z",
            ActionKind::Dpi => "M4 18h3M10 18V9M14 18V5M18 18v-6",
            ActionKind::Profile => "M4 8h13l-3-3M20 16H7l3 3",
            ActionKind::Disable => "M4 12a8 8 0 1 0 16 0a8 8 0 1 0-16 0M6.5 6.5l11 11",
        }
    }
    /// Only "Normal" makes sense for these.
    pub fn normal_only(self) -> bool {
        matches!(self, ActionKind::Default | ActionKind::Disable | ActionKind::Profile | ActionKind::Dpi)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Behaviour {
    Normal,
    Toggle,
    Repeat,
    ToggleRepeat,
}

impl Behaviour {
    pub const ALL: [Behaviour; 4] = [Behaviour::Normal, Behaviour::Toggle, Behaviour::Repeat, Behaviour::ToggleRepeat];
    pub fn label(self, macro_: bool) -> &'static str {
        match (self, macro_) {
            (Behaviour::Normal, false) => "Normal",
            (Behaviour::Normal, true) => "Play once",
            (Behaviour::Toggle, _) => "Toggle",
            (Behaviour::Repeat, false) => "Repeat while held",
            (Behaviour::Repeat, true) => "Loop while held",
            (Behaviour::ToggleRepeat, false) => "Toggle repeat",
            (Behaviour::ToggleRepeat, true) => "Loop until pressed again",
        }
    }
    pub fn description(self, macro_: bool) -> &'static str {
        match (self, macro_) {
            (Behaviour::Normal, false) => "Works like a normal button.",
            (Behaviour::Normal, true) => "Plays the macro one time.",
            (Behaviour::Toggle, _) => "Press once to hold it down, press again to release.",
            (Behaviour::Repeat, false) => "Repeats as long as you hold the button.",
            (Behaviour::Repeat, true) => "Replays the macro as long as you hold the button.",
            (Behaviour::ToggleRepeat, false) => "Press once to start repeating, press again to stop.",
            (Behaviour::ToggleRepeat, true) => "Press once to start looping, press again to stop.",
        }
    }
    /// Macros have no plain Toggle.
    pub fn for_macro(self) -> bool {
        self != Behaviour::Toggle
    }
    pub fn badge(self) -> Option<&'static str> {
        match self {
            Behaviour::Normal => None,
            Behaviour::Toggle => Some("toggle"),
            Behaviour::Repeat => Some("repeat"),
            Behaviour::ToggleRepeat => Some("toggle repeat"),
        }
    }
    /// The small input/output timeline drawn on each behaviour card: two SVG path strings in a
    /// 112×34 box (input on top, output below).
    pub fn timeline(self) -> (String, String) {
        let pulses = |xs: &[(u32, u32)], y: u32| {
            let mut d = format!("M4 {y}");
            for (a, b) in xs {
                d += &format!(" L{a} {y} L{a} {} L{b} {} L{b} {y}", y - 6, y - 6);
            }
            d + &format!(" L108 {y}")
        };
        let rep = |a: u32, b: u32| (a..b.saturating_sub(4)).step_by(9).map(|x| (x, x + 4)).collect::<Vec<_>>();
        let (inp, out): (Vec<(u32, u32)>, Vec<(u32, u32)>) = match self {
            Behaviour::Normal => (vec![(24, 80)], vec![(24, 80)]),
            Behaviour::Toggle => (vec![(16, 26), (74, 84)], vec![(16, 74)]),
            Behaviour::Repeat => (vec![(24, 80)], rep(24, 84)),
            Behaviour::ToggleRepeat => (vec![(16, 26), (74, 84)], rep(16, 78)),
        };
        (pulses(&inp, 13), pulses(&out, 30))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interval {
    Fixed,
    Random,
}

/// One input's mapping. Every action kind keeps its own value, so switching "what it does" and
/// back restores the earlier value (SPEC §7.5).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub kind: ActionKind,
    pub key: Option<String>,
    pub mouse: String,
    pub controller: String,
    pub macro_: String,
    pub dpi: String,
    pub profile: String,
    pub behaviour: Behaviour,
    pub interval: Interval,
    pub every_ms: u32,
    pub min_ms: u32,
    pub max_ms: u32,
}

impl Default for Entry {
    fn default() -> Self {
        Entry {
            kind: ActionKind::Default,
            key: None,
            mouse: MOUSE_OUT[0].to_owned(),
            controller: PAD_OUT[0].to_owned(),
            macro_: MACROS[0].to_owned(),
            dpi: DPI_OUT[0].to_owned(),
            profile: "Next profile".to_owned(),
            behaviour: Behaviour::Normal,
            interval: Interval::Fixed,
            every_ms: 100,
            min_ms: 90,
            max_ms: 110,
        }
    }
}

impl Entry {
    pub fn is_changed(&self) -> bool {
        self.kind != ActionKind::Default || self.behaviour != Behaviour::Normal
    }
    pub fn action_label(&self, default: &str) -> String {
        match self.kind {
            ActionKind::Default => default.to_owned(),
            ActionKind::Key => self.key.clone().unwrap_or_else(|| "Key (not set)".to_owned()),
            ActionKind::Mouse => self.mouse.clone(),
            ActionKind::Controller => format!("Pad {}", self.controller),
            ActionKind::Macro => format!("Macro: {}", self.macro_),
            ActionKind::Dpi => self.dpi.clone(),
            ActionKind::Profile => self.profile.clone(),
            ActionKind::Disable => "Disabled".to_owned(),
        }
    }
    pub fn options(&self) -> Option<(&'static str, &'static [&'static str], &str)> {
        match self.kind {
            ActionKind::Mouse => Some(("Mouse action", MOUSE_OUT, &self.mouse)),
            ActionKind::Controller => Some(("Controller button (virtual Xbox controller)", PAD_OUT, &self.controller)),
            ActionKind::Macro => Some(("Macro", MACROS, &self.macro_)),
            ActionKind::Dpi => Some(("DPI action", DPI_OUT, &self.dpi)),
            ActionKind::Profile => Some(("Switch to", PROFILE_OUT, &self.profile)),
            _ => None,
        }
    }
    pub fn set_option(&mut self, value: &str) {
        let v = value.to_owned();
        match self.kind {
            ActionKind::Mouse => self.mouse = v,
            ActionKind::Controller => self.controller = v,
            ActionKind::Macro => self.macro_ = v,
            ActionKind::Dpi => self.dpi = v,
            ActionKind::Profile => self.profile = v,
            _ => {}
        }
    }
    pub fn rate_hint(&self) -> String {
        match self.interval {
            Interval::Fixed => {
                let r = 1000.0 / self.every_ms.max(1) as f64;
                let s = format!("{r:.1}");
                format!("≈ {} times per second", s.trim_end_matches(".0"))
            }
            Interval::Random => "A new random delay is picked for every repeat.".to_owned(),
        }
    }
}

pub const MOUSE_OUT: &[&str] = &["Left click", "Right click", "Middle click", "Back", "Forward", "Scroll up", "Scroll down", "Scroll left", "Scroll right"];
pub const PAD_OUT: &[&str] = &["A", "B", "X", "Y", "LB", "RB", "LT", "RT", "View", "Menu", "Xbox", "Left stick click", "Right stick click", "D-pad up", "D-pad down", "D-pad left", "D-pad right"];
pub const DPI_OUT: &[&str] = &["Next DPI stage", "Previous DPI stage", "DPI stage 1", "DPI stage 2", "DPI stage 3"];
pub const MACROS: &[&str] = &["Dash combo", "Heal and dodge", "Open map"];
pub const PROFILE_OUT: &[&str] = &["Next profile", "Previous profile", "Default", "Ember Knights", "Hades", "Desktop"];

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub id: u32,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileSort {
    Alpha,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

/// Mappings of every device: device id → input id → entry.
pub type Mappings = BTreeMap<&'static str, BTreeMap<String, Entry>>;

pub struct App {
    pub devices: Vec<Device>,
    pub device: usize,
    pub selected: Option<String>,
    pub hovered: Option<String>,
    pub mappings: Mappings,
    pub undo: Vec<Mappings>,
    pub remapping: bool,
    /// Profiles in custom order.
    pub profiles: Vec<Profile>,
    pub active_profile: u32,
    pub profile_sort: ProfileSort,
    pub profile_filter: String,
    pub selected_profile: Option<u32>,
    pub export_folder: Option<String>,
    pub theme: ThemeChoice,
    /// Some(mods so far) while the key field captures.
    pub capturing: Option<Vec<String>>,
    pub toast: Option<String>,
}

fn e(kind: ActionKind, f: impl FnOnce(&mut Entry)) -> Entry {
    let mut x = Entry { kind, ..Entry::default() };
    f(&mut x);
    x
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        let devices = vec![
            Device { id: "naga", name: "Razer Naga Trinity", kind: DeviceKind::Mouse, connection: "USB", usb_id: "1532:0067", drawing: Some(Drawing::naga_top()), generic_inputs: vec![], has_dpi: true },
            Device { id: "xbox", name: "Xbox Wireless Controller", kind: DeviceKind::Controller, connection: "Xbox Wireless Adapter", usb_id: "045e:02ea", drawing: Some(Drawing::xbox()), generic_inputs: vec![], has_dpi: false },
            Device {
                id: "generic",
                name: "Logitech Wireless Mouse",
                kind: DeviceKind::Mouse,
                connection: "USB receiver",
                usb_id: "046d:4091",
                drawing: None,
                generic_inputs: vec![
                    ("b1", "Left button", "Left click"),
                    ("b2", "Right button", "Right click"),
                    ("b3", "Wheel click", "Middle click"),
                    ("b4", "Side button (back)", "Back"),
                    ("b5", "Side button (forward)", "Forward"),
                    ("wu", "Wheel up", "Scroll up"),
                    ("wd", "Wheel down", "Scroll down"),
                ],
                has_dpi: false,
            },
        ];
        let mut mappings: Mappings = BTreeMap::new();
        let naga = mappings.entry("naga").or_default();
        naga.insert("wclick".into(), e(ActionKind::Mouse, |x| x.mouse = "Back".into()));
        naga.insert("dpiup".into(), e(ActionKind::Key, |x| { x.key = Some("F5".into()); x.behaviour = Behaviour::Toggle }));
        naga.insert("right".into(), e(ActionKind::Key, |x| { x.key = Some("Space".into()); x.behaviour = Behaviour::Repeat }));
        let xbox = mappings.entry("xbox").or_default();
        xbox.insert("X".into(), e(ActionKind::Controller, |x| { x.controller = "X".into(); x.behaviour = Behaviour::Repeat }));
        xbox.insert("XBOX".into(), e(ActionKind::Macro, |x| x.macro_ = "Open map".into()));
        mappings.entry("generic").or_default();
        let names = ["Default", "Ember Knights", "Hades", "Desktop", "Cyberpunk 2077", "Elden Ring", "Factorio", "Baldur's Gate 3", "Hollow Knight", "Video editing"];
        App {
            devices,
            device: 0,
            selected: None,
            hovered: None,
            mappings,
            undo: Vec::new(),
            remapping: true,
            profiles: names.iter().enumerate().map(|(i, n)| Profile { id: i as u32 + 1, name: (*n).to_owned() }).collect(),
            active_profile: 2,
            profile_sort: ProfileSort::Custom,
            profile_filter: String::new(),
            selected_profile: Some(2),
            export_folder: None,
            theme: ThemeChoice::System,
            capturing: None,
            toast: None,
        }
    }

    pub fn dev(&self) -> &Device {
        &self.devices[self.device]
    }

    pub fn entry(&self, dev: &str, id: &str) -> Entry {
        self.mappings.get(dev).and_then(|m| m.get(id)).cloned().unwrap_or_default()
    }

    pub fn current_entry(&self) -> Option<Entry> {
        self.selected.as_ref().map(|id| self.entry(self.dev().id, id))
    }

    pub fn changed_count(&self, dev: &str) -> usize {
        self.mappings.get(dev).map(|m| m.values().filter(|e| e.is_changed()).count()).unwrap_or(0)
    }

    /// The callout text for an input: action label plus behaviour badge.
    pub fn callout(&self, id: &str) -> (String, Option<&'static str>, bool) {
        let dev = self.dev();
        let e = self.entry(dev.id, id);
        (e.action_label(&dev.input_default(id)), e.behaviour.badge(), e.is_changed())
    }

    /// Changes the selected input's entry, with undo.
    pub fn edit(&mut self, f: impl FnOnce(&mut Entry)) {
        let Some(id) = self.selected.clone() else { return };
        let dev = self.dev().id;
        let mut entry = self.entry(dev, &id);
        let before = entry.clone();
        f(&mut entry);
        if entry.normal_fix() != before {
            self.undo.push(self.mappings.clone());
            if self.undo.len() > 50 {
                self.undo.remove(0);
            }
            self.mappings.entry(dev).or_default().insert(id, entry.normal_fix());
        }
    }

    pub fn reset_selected(&mut self) {
        self.edit(|e| {
            let keep = e.clone();
            *e = Entry::default();
            // Keep remembered values (SPEC §7.5), only the visible choice resets.
            e.key = keep.key;
            e.mouse = keep.mouse;
            e.controller = keep.controller;
            e.macro_ = keep.macro_;
            e.dpi = keep.dpi;
            e.profile = keep.profile;
        });
        self.toast = Some("Reset to default".to_owned());
    }

    pub fn undo(&mut self) {
        if let Some(m) = self.undo.pop() {
            self.mappings = m;
            self.toast = Some("Undone".to_owned());
        }
    }

    pub fn select_device(&mut self, i: usize) {
        if i < self.devices.len() && i != self.device {
            self.device = i;
            self.selected = None;
            self.hovered = None;
            self.capturing = None;
        }
    }

    pub fn select_input(&mut self, id: Option<String>) {
        self.selected = id;
        self.capturing = None;
    }

    /// Profiles as listed: sorted or custom order, then filtered. Returns (index in custom order, profile).
    pub fn visible_profiles(&self) -> Vec<(usize, &Profile)> {
        let q = self.profile_filter.to_lowercase();
        let mut v: Vec<(usize, &Profile)> = self.profiles.iter().enumerate().filter(|(_, p)| p.name.to_lowercase().contains(&q)).collect();
        if self.profile_sort == ProfileSort::Alpha {
            v.sort_by_key(|(_, p)| p.name.to_lowercase());
        }
        v
    }

    /// Moves a profile in the custom order so it lands at `to` (an index in the custom order, before the move).
    pub fn move_profile(&mut self, from: usize, to: usize) {
        if from >= self.profiles.len() || from == to {
            return;
        }
        let p = self.profiles.remove(from);
        let to = if to > from { to - 1 } else { to }.min(self.profiles.len());
        self.profiles.insert(to, p);
    }

    pub fn active_profile_name(&self) -> &str {
        self.profiles.iter().find(|p| p.id == self.active_profile).map(|p| p.name.as_str()).unwrap_or("?")
    }

    /// Key capture: a key went down. `key` is a display name ("Ctrl", "A", "F5"…), `is_modifier` true for
    /// Ctrl/Shift/Alt/Super. A non-modifier finishes the capture.
    pub fn capture_key(&mut self, key: &str, is_modifier: bool) {
        let Some(mods) = self.capturing.as_mut() else { return };
        if is_modifier {
            if !mods.iter().any(|m| m == key) {
                mods.push(key.to_owned());
            }
            return;
        }
        let mut parts: Vec<String> = Vec::new();
        for m in ["Ctrl", "Shift", "Alt", "Super"] {
            if mods.iter().any(|x| x == m) {
                parts.push(m.to_owned());
            }
        }
        parts.push(key.to_owned());
        let combo = parts.join("+");
        self.capturing = None;
        self.edit(|e| {
            e.kind = ActionKind::Key;
            e.key = Some(combo);
        });
    }

    /// Key capture: a modifier went up before any other key.
    pub fn capture_release(&mut self, key: &str) {
        if let Some(mods) = self.capturing.as_mut() {
            mods.retain(|m| m != key);
        }
    }
}

impl Entry {
    /// Behaviour must be Normal for actions where only Normal makes sense; a macro has no plain Toggle.
    fn normal_fix(&self) -> Entry {
        let mut e = self.clone();
        if e.kind.normal_only() {
            e.behaviour = Behaviour::Normal;
        } else if e.kind == ActionKind::Macro && e.behaviour == Behaviour::Toggle {
            e.behaviour = Behaviour::ToggleRepeat;
        }
        e
    }
}

/// Splits a combo ("Ctrl+Shift+T") into keycaps.
pub fn keycaps(combo: &str) -> Vec<&str> {
    combo.split('+').collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_kind_restores_value_and_undo_works() {
        let mut a = App::new();
        a.select_input(Some("left".into()));
        a.capturing = Some(vec![]);
        a.capture_key("Ctrl", true);
        a.capture_key("F", false);
        assert_eq!(a.current_entry().unwrap().key.as_deref(), Some("Ctrl+F"));
        a.edit(|e| e.kind = ActionKind::Macro);
        a.edit(|e| e.kind = ActionKind::Key);
        assert_eq!(a.current_entry().unwrap().key.as_deref(), Some("Ctrl+F"));
        a.undo();
        assert_eq!(a.current_entry().unwrap().kind, ActionKind::Macro);
    }

    #[test]
    fn move_profile_orders() {
        let mut a = App::new();
        let first = a.profiles[0].name.clone();
        a.move_profile(0, 3);
        assert_eq!(a.profiles[2].name, first);
        a.move_profile(2, 0);
        assert_eq!(a.profiles[0].name, first);
    }
}
