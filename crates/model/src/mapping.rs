//! A mapping: what one input does, in a preset or as a Global button (`SPEC.md` §5.1 Remapping
//! model, §5.2 Behaviours; ADR 0015 Mappings).

use std::collections::BTreeMap;
use std::fmt;

use ic_codes::{Code, EventType, InputId, Sign};
use serde::{Deserialize, Serialize};

use crate::Warning;
use crate::ids::{NO_PRESET, NO_PRESET_EXCEPT_GLOBAL};
use crate::millis::Millis;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Behaviour {
    #[default]
    Normal,
    Toggle,
    Turbo,
    ToggleTurbo,
}

impl Behaviour {
    pub fn repeats(self) -> bool {
        matches!(self, Behaviour::Turbo | Behaviour::ToggleTurbo)
    }

    fn name(self) -> &'static str {
        match self {
            Behaviour::Normal => "normal",
            Behaviour::Toggle => "toggle",
            Behaviour::Turbo => "turbo",
            Behaviour::ToggleTurbo => "toggle-turbo",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WheelDirection {
    Up,
    Down,
}

/// A virtual pad output: a standard gamepad button, a trigger as a button (`ABS_Z`, `ABS_RZ`) or
/// one d-pad direction (`ABS_HAT0Y-` is up).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PadButton {
    pub code: Code,
    pub sign: Option<Sign>,
}

impl PadButton {
    pub fn parse(s: &str) -> Option<PadButton> {
        let (name, sign) = match s.as_bytes().last() {
            Some(b'+') => (&s[..s.len() - 1], Some(Sign::Plus)),
            Some(b'-') => (&s[..s.len() - 1], Some(Sign::Minus)),
            _ => (s, None),
        };
        let code = Code::from_name(name)?;
        let ok = match (code.ty, sign) {
            (EventType::Key, None) => code.is_gamepad_button(),
            // ABS_Z, ABS_RZ: triggers, pressed fully.
            (EventType::Abs, None) => matches!(code.code, 0x02 | 0x05),
            // ABS_HAT0X, ABS_HAT0Y: one d-pad direction.
            (EventType::Abs, Some(_)) => matches!(code.code, 0x10 | 0x11),
            _ => false,
        };
        ok.then_some(PadButton { code, sign })
    }
}

impl fmt::Display for PadButton {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.code)?;
        match self.sign {
            Some(Sign::Plus) => f.write_str("+"),
            Some(Sign::Minus) => f.write_str("-"),
            None => Ok(()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DpiAction {
    /// Stage numbers start at 1.
    Set(u32),
    Next,
    Previous,
    Hold(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ProfileAction {
    Fixed(String),
    Next,
    Previous,
    Cycle(Vec<String>),
}

/// A device-preset target: one of the type's presets or a built-in.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PresetTarget {
    NoPreset,
    NoPresetExceptGlobal,
    Preset(String),
}

impl PresetTarget {
    fn parse(s: String) -> PresetTarget {
        match s.as_str() {
            NO_PRESET => PresetTarget::NoPreset,
            NO_PRESET_EXCEPT_GLOBAL => PresetTarget::NoPresetExceptGlobal,
            _ => PresetTarget::Preset(s),
        }
    }

    fn as_str(&self) -> &str {
        match self {
            PresetTarget::NoPreset => NO_PRESET,
            PresetTarget::NoPresetExceptGlobal => NO_PRESET_EXCEPT_GLOBAL,
            PresetTarget::Preset(id) => id,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PresetAction {
    Fixed(PresetTarget),
    Cycle(Vec<PresetTarget>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Action {
    /// What the input does with No preset (`SPEC.md` §5.2 Default action).
    #[default]
    Default,
    Disabled,
    /// A key or a shortcut: modifiers first, in press order.
    Key(Vec<Code>),
    MouseButton(Code),
    Wheel(WheelDirection),
    Controller(PadButton),
    /// A macro id.
    Macro(String),
    Dpi(DpiAction),
    Profile(ProfileAction),
    Preset(PresetAction),
}

impl Action {
    fn kind(&self) -> ActionKind {
        match self {
            Action::Default => ActionKind::Default,
            Action::Disabled => ActionKind::Disabled,
            Action::Key(_) => ActionKind::Key,
            Action::MouseButton(_) => ActionKind::MouseButton,
            Action::Wheel(_) => ActionKind::Wheel,
            Action::Controller(_) => ActionKind::Controller,
            Action::Macro(_) => ActionKind::Macro,
            Action::Dpi(_) => ActionKind::Dpi,
            Action::Profile(_) => ActionKind::Profile,
            Action::Preset(_) => ActionKind::Preset,
        }
    }

    /// The behaviours this action allows (`SPEC.md` §5.2 Behaviours, the table).
    pub fn allows(&self, b: Behaviour) -> bool {
        match self {
            Action::Default | Action::Key(_) | Action::MouseButton(_) | Action::Controller(_) => {
                true
            }
            Action::Wheel(_) | Action::Macro(_) => b != Behaviour::Toggle,
            Action::Disabled | Action::Dpi(_) | Action::Profile(_) | Action::Preset(_) => {
                b == Behaviour::Normal
            }
        }
    }

    /// The shortest turbo interval: 40 ms, plus 10 ms per modifier of a shortcut (its presses and
    /// releases are 5 ms apart); 0 ms for a macro's pause between loops (`SPEC.md` §5.2).
    pub fn min_interval(&self) -> u32 {
        match self {
            Action::Macro(_) => 0,
            Action::Key(keys) => 40 + 10 * u32::try_from(keys.len().saturating_sub(1)).unwrap_or(0),
            _ => 40,
        }
    }

    /// 10 s; 60 s for a macro's pause between loops.
    pub fn max_interval(&self) -> u32 {
        match self {
            Action::Macro(_) => 60_000,
            _ => 10_000,
        }
    }

    /// 100 ms; 0 ms for a macro's pause between loops.
    pub fn default_interval(&self) -> Millis {
        match self {
            Action::Macro(_) => Millis::Fixed(0),
            _ => Millis::Fixed(100),
        }
    }
}

pub const DEFAULT_PRESS_POINT: u8 = 50;
const PRESS_POINT_RANGE: (u8, u8) = (10, 90);

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawMapping", into = "RawMapping")]
pub struct Mapping {
    pub action: Action,
    pub behaviour: Behaviour,
    /// The turbo interval, or a macro's pause between loops; `None` = the action's default.
    pub interval: Option<Millis>,
    /// A trigger's press point, in percent of travel; `None` = 50 %.
    pub press_point: Option<u8>,
}

impl Mapping {
    /// Anything but *Default* with *Normal* (`SPEC.md` §5.2 Default action).
    pub fn is_changed(&self) -> bool {
        self.action != Action::Default || self.behaviour != Behaviour::Normal
    }

    pub fn interval(&self) -> Millis {
        self.interval
            .unwrap_or_else(|| self.action.default_interval())
    }

    pub fn press_point(&self) -> u8 {
        self.press_point.unwrap_or(DEFAULT_PRESS_POINT)
    }

    /// The range pass: clamps what is out of range and sets a behaviour the action or the input
    /// doesn't allow to Normal, each with a warning. `at` is the mapping's TOML path.
    pub fn check(&mut self, input: &InputId, at: &str, warnings: &mut Vec<Warning>) {
        let wheel_step =
            input.sign().is_some() && input.evdev_code().is_some_and(|c| c.ty == EventType::Rel);
        if wheel_step && matches!(self.action, Action::Dpi(DpiAction::Hold(_))) {
            warnings.push(Warning::new(
                format!("{at}.mode"),
                "a wheel step can't be held, so it can't hold a DPI stage; it does its default",
            ));
            self.action = Action::Default;
        }
        let allowed = self.action.allows(self.behaviour)
            && !(wheel_step && self.behaviour != Behaviour::Normal);
        if !allowed {
            warnings.push(Warning::new(
                format!("{at}.behaviour"),
                format!(
                    "`{}` isn't allowed {}; `normal` is used",
                    self.behaviour.name(),
                    if wheel_step {
                        "on a wheel step".to_owned()
                    } else {
                        format!("with action `{}`", self.action.kind().name())
                    }
                ),
            ));
            self.behaviour = Behaviour::Normal;
        }
        if let Some(ms) = self.interval {
            let (lo, hi) = (self.action.min_interval(), self.action.max_interval());
            if let Some(new) = ms.clamped(lo, hi) {
                warnings.push(Warning::new(
                    format!("{at}.interval-ms"),
                    format!("{ms} is outside {lo}–{hi} ms for this action; {new} is used"),
                ));
                self.interval = Some(new);
            }
        }
        if let Some(p) = self.press_point {
            let (lo, hi) = PRESS_POINT_RANGE;
            if !(lo..=hi).contains(&p) {
                let new = p.clamp(lo, hi);
                warnings.push(Warning::new(
                    format!("{at}.press-point"),
                    format!("{p} % is outside {lo}–{hi} %; {new} % is used"),
                ));
                self.press_point = Some(new);
            }
        }
        if let Action::Dpi(DpiAction::Set(s) | DpiAction::Hold(s)) = &mut self.action
            && *s == 0
        {
            warnings.push(Warning::new(
                format!("{at}.stage"),
                "stages start at 1; 1 is used",
            ));
            *s = 1;
        }
    }
}

/// Mappings keyed by input id, as in a preset or a slot's Global buttons.
pub type Mappings = BTreeMap<InputId, Mapping>;

/// The range pass over a table of mappings (`table` is its TOML key).
pub(crate) fn check_all(mappings: &mut Mappings, table: &str, warnings: &mut Vec<Warning>) {
    for (input, m) in mappings {
        m.check(input, &format!("{table}.\"{input}\""), warnings);
    }
}

/// An input id as a table key: a malformed one makes the file broken, with its line.
struct Key(InputId);

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Key, D::Error> {
        let s = String::deserialize(d)?;
        InputId::parse(&s)
            .map(Key)
            .map_err(|e| serde::de::Error::custom(format!("`{s}` isn't an input id: {e}")))
    }
}

impl PartialEq for Key {
    fn eq(&self, o: &Key) -> bool {
        self.0 == o.0
    }
}
impl Eq for Key {}
impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Key) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Key {
    fn cmp(&self, o: &Key) -> std::cmp::Ordering {
        self.0.cmp(&o.0)
    }
}

fn deserialize_table<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Mappings, D::Error> {
    let raw = BTreeMap::<Key, Mapping>::deserialize(d)?;
    Ok(raw.into_iter().map(|(k, m)| (k.0, m)).collect())
}

/// A preset's `mappings`: *Default* with *Normal* isn't a changed mapping, so it isn't written.
pub(crate) mod preset_table {
    use super::*;

    pub fn serialize<S: serde::Serializer>(m: &Mappings, s: S) -> Result<S::Ok, S::Error> {
        let raw: BTreeMap<String, RawMapping> = m
            .iter()
            .filter(|(_, m)| m.is_changed())
            .map(|(k, m)| (k.to_string(), m.clone().into()))
            .collect();
        raw.serialize(s)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Mappings, D::Error> {
        deserialize_table(d)
    }
}

/// A slot's `global-buttons`: every one is written, *Default* with *Normal* as `action =
/// "default"`, since it keeps the button native over the preset.
pub(crate) mod global_table {
    use super::*;

    pub fn serialize<S: serde::Serializer>(m: &Mappings, s: S) -> Result<S::Ok, S::Error> {
        let raw: BTreeMap<String, RawMapping> = m
            .iter()
            .map(|(k, m)| (k.to_string(), RawMapping::from(m.clone()).explicit()))
            .collect();
        raw.serialize(s)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Mappings, D::Error> {
        deserialize_table(d)
    }
}

// --- The file form ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum ActionKind {
    #[default]
    Default,
    Disabled,
    Key,
    MouseButton,
    Wheel,
    Controller,
    Macro,
    Dpi,
    Profile,
    Preset,
}

impl ActionKind {
    fn name(self) -> &'static str {
        match self {
            ActionKind::Default => "default",
            ActionKind::Disabled => "disabled",
            ActionKind::Key => "key",
            ActionKind::MouseButton => "mouse-button",
            ActionKind::Wheel => "wheel",
            ActionKind::Controller => "controller",
            ActionKind::Macro => "macro",
            ActionKind::Dpi => "dpi",
            ActionKind::Profile => "profile",
            ActionKind::Preset => "preset",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub(crate) struct RawMapping {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    action: Option<ActionKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    keys: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    button: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    direction: Option<WheelDirection>,
    #[serde(default, rename = "macro", skip_serializing_if = "Option::is_none")]
    macro_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stage: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    targets: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    behaviour: Option<Behaviour>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    interval_ms: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    press_point: Option<u8>,
}

impl RawMapping {
    /// A Global button's mapping is written even when it is *Default* with *Normal*: it keeps
    /// the button native over the preset (`SPEC.md` §5.1 Profiles).
    pub(crate) fn explicit(mut self) -> RawMapping {
        if self.action.is_none() {
            self.action = Some(ActionKind::Default);
        }
        self
    }
}

/// Parses a key code name for a *Key* action or a macro key step.
pub(crate) fn keyboard_key(name: &str) -> Result<Code, String> {
    match Code::from_name(name) {
        Some(c) if c.is_keyboard_key() => Ok(c),
        Some(_) => Err(format!("`{name}` isn't a keyboard key")),
        None => Err(format!("`{name}` isn't a key code")),
    }
}

pub(crate) fn mouse_button(name: &str) -> Result<Code, String> {
    match Code::from_name(name) {
        Some(c) if c.is_mouse_button() => Ok(c),
        _ => Err(format!("`{name}` isn't a mouse button (BTN_LEFT…BTN_TASK)")),
    }
}

pub(crate) fn pad_button(name: &str) -> Result<PadButton, String> {
    PadButton::parse(name).ok_or_else(|| {
        format!("`{name}` isn't a controller button (a gamepad button, ABS_Z, ABS_RZ or a d-pad direction such as ABS_HAT0Y-)")
    })
}

impl TryFrom<RawMapping> for Mapping {
    type Error = String;

    fn try_from(r: RawMapping) -> Result<Mapping, String> {
        let kind = r.action.unwrap_or_default();
        let name = kind.name();
        let mut used: Vec<&str> = Vec::new();
        let mut need = |field: &'static str, present: bool| -> Result<(), String> {
            used.push(field);
            if present {
                Ok(())
            } else {
                Err(format!("action `{name}` needs `{field}`"))
            }
        };
        let action = match kind {
            ActionKind::Default => Action::Default,
            ActionKind::Disabled => Action::Disabled,
            ActionKind::Key => {
                need("keys", r.keys.as_ref().is_some_and(|k| !k.is_empty()))?;
                let keys = r.keys.as_deref().unwrap_or_default();
                Action::Key(
                    keys.iter()
                        .map(|k| keyboard_key(k))
                        .collect::<Result<_, _>>()?,
                )
            }
            ActionKind::MouseButton => {
                need("button", r.button.is_some())?;
                Action::MouseButton(mouse_button(r.button.as_deref().unwrap_or_default())?)
            }
            ActionKind::Controller => {
                need("button", r.button.is_some())?;
                Action::Controller(pad_button(r.button.as_deref().unwrap_or_default())?)
            }
            ActionKind::Wheel => {
                need("direction", r.direction.is_some())?;
                Action::Wheel(r.direction.unwrap_or(WheelDirection::Up))
            }
            ActionKind::Macro => {
                need("macro", r.macro_id.is_some())?;
                Action::Macro(r.macro_id.clone().unwrap_or_default())
            }
            ActionKind::Dpi => {
                need("mode", r.mode.is_some())?;
                match r.mode.as_deref().unwrap_or_default() {
                    m @ ("set" | "hold") => {
                        need("stage", r.stage.is_some())?;
                        let s = r.stage.unwrap_or(1);
                        Action::Dpi(if m == "set" {
                            DpiAction::Set(s)
                        } else {
                            DpiAction::Hold(s)
                        })
                    }
                    "next" => Action::Dpi(DpiAction::Next),
                    "previous" => Action::Dpi(DpiAction::Previous),
                    m => return Err(unknown_mode(name, m, "set, next, previous, hold")),
                }
            }
            ActionKind::Profile => {
                need("mode", r.mode.is_some())?;
                match r.mode.as_deref().unwrap_or_default() {
                    "fixed" => {
                        need("target", r.target.is_some())?;
                        Action::Profile(ProfileAction::Fixed(r.target.clone().unwrap_or_default()))
                    }
                    "next" => Action::Profile(ProfileAction::Next),
                    "previous" => Action::Profile(ProfileAction::Previous),
                    "cycle" => {
                        need("targets", r.targets.is_some())?;
                        Action::Profile(ProfileAction::Cycle(r.targets.clone().unwrap_or_default()))
                    }
                    m => return Err(unknown_mode(name, m, "fixed, next, previous, cycle")),
                }
            }
            ActionKind::Preset => {
                need("mode", r.mode.is_some())?;
                match r.mode.as_deref().unwrap_or_default() {
                    "fixed" => {
                        need("target", r.target.is_some())?;
                        let t = PresetTarget::parse(r.target.clone().unwrap_or_default());
                        Action::Preset(PresetAction::Fixed(t))
                    }
                    "cycle" => {
                        need("targets", r.targets.is_some())?;
                        let t = r.targets.clone().unwrap_or_default();
                        Action::Preset(PresetAction::Cycle(
                            t.into_iter().map(PresetTarget::parse).collect(),
                        ))
                    }
                    m => return Err(unknown_mode(name, m, "fixed, cycle")),
                }
            }
        };
        // Strict keys: a field this action doesn't use is a typo too (ADR 0015).
        let present = [
            ("keys", r.keys.is_some()),
            ("button", r.button.is_some()),
            ("direction", r.direction.is_some()),
            ("macro", r.macro_id.is_some()),
            ("mode", r.mode.is_some()),
            ("stage", r.stage.is_some()),
            ("target", r.target.is_some()),
            ("targets", r.targets.is_some()),
        ];
        if let Some((field, _)) = present.iter().find(|(f, p)| *p && !used.contains(f)) {
            return Err(match r.mode.as_deref() {
                Some(m) if used.contains(&"mode") => {
                    format!("`{field}` isn't used by action `{name}` with mode `{m}`")
                }
                _ => format!("`{field}` isn't used by action `{name}`"),
            });
        }
        Ok(Mapping {
            action,
            behaviour: r.behaviour.unwrap_or_default(),
            interval: r.interval_ms,
            press_point: r.press_point,
        })
    }
}

fn unknown_mode(action: &str, mode: &str, known: &str) -> String {
    format!("unknown mode `{mode}` for action `{action}` (expected one of: {known})")
}

impl From<Mapping> for RawMapping {
    fn from(m: Mapping) -> RawMapping {
        let mut r = RawMapping {
            action: (m.action != Action::Default).then(|| m.action.kind()),
            behaviour: (m.behaviour != Behaviour::Normal).then_some(m.behaviour),
            interval_ms: m.interval,
            press_point: m.press_point,
            ..RawMapping::default()
        };
        let name = |c: Code| c.to_string();
        match m.action {
            Action::Default | Action::Disabled => {}
            Action::Key(keys) => r.keys = Some(keys.into_iter().map(name).collect()),
            Action::MouseButton(b) => r.button = Some(name(b)),
            Action::Controller(b) => r.button = Some(b.to_string()),
            Action::Wheel(d) => r.direction = Some(d),
            Action::Macro(id) => r.macro_id = Some(id),
            Action::Dpi(d) => {
                let (mode, stage) = match d {
                    DpiAction::Set(s) => ("set", Some(s)),
                    DpiAction::Next => ("next", None),
                    DpiAction::Previous => ("previous", None),
                    DpiAction::Hold(s) => ("hold", Some(s)),
                };
                r.mode = Some(mode.into());
                r.stage = stage;
            }
            Action::Profile(p) => match p {
                ProfileAction::Fixed(t) => (r.mode, r.target) = (Some("fixed".into()), Some(t)),
                ProfileAction::Next => r.mode = Some("next".into()),
                ProfileAction::Previous => r.mode = Some("previous".into()),
                ProfileAction::Cycle(t) => (r.mode, r.targets) = (Some("cycle".into()), Some(t)),
            },
            Action::Preset(p) => match p {
                PresetAction::Fixed(t) => {
                    (r.mode, r.target) = (Some("fixed".into()), Some(t.as_str().to_owned()));
                }
                PresetAction::Cycle(t) => {
                    r.mode = Some("cycle".into());
                    r.targets = Some(t.iter().map(|t| t.as_str().to_owned()).collect());
                }
            },
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(body: &str) -> Result<Mapping, String> {
        toml_edit::de::from_str::<Mapping>(body).map_err(|e| crate::parse::one_line(&e.to_string()))
    }

    fn code(n: &str) -> Code {
        Code::from_name(n).unwrap()
    }

    #[test]
    fn actions() {
        assert_eq!(parse("").unwrap(), Mapping::default());
        assert!(!parse("").unwrap().is_changed());
        assert!(parse("behaviour = \"turbo\"").unwrap().is_changed());
        assert_eq!(
            parse("action = \"key\"\nkeys = [\"KEY_LEFTCTRL\", \"KEY_C\"]")
                .unwrap()
                .action,
            Action::Key(vec![code("KEY_LEFTCTRL"), code("KEY_C")])
        );
        assert_eq!(
            parse("action = \"controller\"\nbutton = \"ABS_HAT0Y-\"")
                .unwrap()
                .action,
            Action::Controller(PadButton {
                code: code("ABS_HAT0Y"),
                sign: Some(Sign::Minus)
            })
        );
        assert_eq!(
            parse("action = \"preset\"\nmode = \"cycle\"\ntargets = [\"a\", \"none\"]")
                .unwrap()
                .action,
            Action::Preset(PresetAction::Cycle(vec![
                PresetTarget::Preset("a".into()),
                PresetTarget::NoPreset
            ]))
        );
        assert_eq!(
            parse("action = \"dpi\"\nmode = \"hold\"\nstage = 2")
                .unwrap()
                .action,
            Action::Dpi(DpiAction::Hold(2))
        );
    }

    #[test]
    fn broken() {
        for (body, expect) in [
            ("action = \"key\"", "action `key` needs `keys`"),
            ("action = \"key\"\nkeys = []", "action `key` needs `keys`"),
            (
                "action = \"key\"\nkeys = [\"KEY_NOPE\"]",
                "`KEY_NOPE` isn't a key code",
            ),
            (
                "action = \"key\"\nkeys = [\"BTN_LEFT\"]",
                "`BTN_LEFT` isn't a keyboard key",
            ),
            (
                "action = \"mouse-button\"\nbutton = \"KEY_A\"",
                "isn't a mouse button",
            ),
            (
                "action = \"controller\"\nbutton = \"ABS_X\"",
                "isn't a controller button",
            ),
            (
                "action = \"controller\"\nbutton = \"BTN_SOUTH+\"",
                "isn't a controller button",
            ),
            (
                "action = \"mouse-button\"\nbutton = \"BTN_LEFT\"\nkeys = [\"KEY_A\"]",
                "`keys` isn't used by action `mouse-button`",
            ),
            (
                "action = \"dpi\"\nmode = \"next\"\nstage = 2",
                "`stage` isn't used by action `dpi` with mode `next`",
            ),
            ("action = \"dpi\"\nmode = \"up\"", "unknown mode `up`"),
            ("action = \"profile\"\nmode = \"fixed\"", "needs `target`"),
            ("action = \"typo\"", "unknown variant `typo`"),
            ("behaviour = \"sometimes\"", "unknown variant `sometimes`"),
            (
                "keys = [\"KEY_A\"]",
                "`keys` isn't used by action `default`",
            ),
            ("acton = \"key\"", "unknown field `acton`"),
            ("interval-ms = -5", "interval-ms"),
        ] {
            let e = parse(body).unwrap_err();
            assert!(e.contains(expect), "{body}: {e}");
        }
    }

    fn checked(input: &str, body: &str) -> (Mapping, Vec<Warning>) {
        let mut m = parse(body).unwrap();
        let mut w = Vec::new();
        m.check(&InputId::parse(input).unwrap(), "m", &mut w);
        (m, w)
    }

    #[test]
    fn clamping() {
        let (m, w) = checked(
            "side12/KEY_1",
            "action = \"key\"\nkeys = [\"KEY_LEFTCTRL\", \"KEY_C\"]\nbehaviour = \"turbo\"\ninterval-ms = 40",
        );
        assert_eq!(m.interval, Some(Millis::Fixed(50)), "Ctrl+C: 40 + 10 ms");
        assert_eq!(w[0].key, "m.interval-ms");
        let (m, w) = checked(
            "side12/KEY_1",
            "action = \"macro\"\nmacro = \"x\"\nbehaviour = \"toggle\"\ninterval-ms = 0",
        );
        assert_eq!(
            (m.behaviour, m.interval),
            (Behaviour::Normal, Some(Millis::Fixed(0)))
        );
        assert_eq!(w.len(), 1);
        let (m, _) = checked("pad/ABS_Z", "press-point = 95");
        assert_eq!(m.press_point(), 90);
        let (m, w) = checked(
            "main/REL_WHEEL+",
            "action = \"key\"\nkeys = [\"KEY_A\"]\nbehaviour = \"turbo\"",
        );
        assert_eq!(m.behaviour, Behaviour::Normal);
        assert!(w[0].message.contains("wheel step"), "{:?}", w);
        let (m, w) = checked(
            "main/REL_WHEEL-",
            "action = \"dpi\"\nmode = \"hold\"\nstage = 1",
        );
        assert_eq!(m.action, Action::Default);
        assert_eq!(w.len(), 1);
        let (m, _) = checked(
            "main/BTN_SIDE",
            "action = \"dpi\"\nmode = \"set\"\nstage = 0",
        );
        assert_eq!(m.action, Action::Dpi(DpiAction::Set(1)));
        let (_, w) = checked(
            "main/BTN_SIDE",
            "action = \"wheel\"\ndirection = \"up\"\nbehaviour = \"toggle-turbo\"\ninterval-ms = [90, 110]",
        );
        assert_eq!(w, []);
    }

    #[test]
    fn round_trip() {
        for body in [
            "action = \"key\"\nkeys = [\"KEY_LEFTCTRL\", \"KEY_C\"]\nbehaviour = \"turbo\"\ninterval-ms = [90, 110]",
            "action = \"preset\"\nmode = \"cycle\"\ntargets = [\"a\", \"none-except-global-buttons\"]",
            "action = \"profile\"\nmode = \"next\"",
            "action = \"dpi\"\nmode = \"set\"\nstage = 3",
            "action = \"controller\"\nbutton = \"ABS_HAT0X+\"\npress-point = 30",
            "behaviour = \"toggle\"",
        ] {
            let m = parse(body).unwrap();
            let text = toml_edit::ser::to_string(&m).unwrap();
            assert_eq!(text.trim(), body, "written back as read");
            assert_eq!(parse(&text).unwrap(), m);
        }
    }
}
