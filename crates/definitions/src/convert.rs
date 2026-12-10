//! *Convert to…* (`SPEC.md` §5.1 Profiles, Converting a preset to another type): a new preset for
//! another type of the same kind, made from a preset, with the preview's four groups.
//!
//! It lives here because it needs both the definitions and the model's presets: ADR 0013 lets
//! `definitions` depend on `model`, and the GUI, which calls it, depends on `definitions` but not
//! on `core`. Pure: definitions and a preset in, a new preset and the groups out.

use std::collections::BTreeSet;

use ic_codes::{Code, InputId, Sign};
use ic_model::mapping::{Action, Mapping};
use ic_model::names::{self, NameKind};
use ic_model::preset::Preset;

use crate::{Definition, InputDef};

/// A standard role (`SPEC.md` §5.1 Converting): a Linux standard code (gamepad code, key code,
/// mouse button, wheel) and, for one direction of an axis, its sign. Aliases are one code
/// (`BTN_A` = `BTN_SOUTH`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Standard {
    pub code: Code,
    pub sign: Option<Sign>,
}

impl Definition {
    /// The listed input with this id.
    pub fn input(&self, id: &str) -> Option<&InputDef> {
        self.inputs.iter().find(|i| i.id == id)
    }

    /// The role whose variants include `role` (`side` for `side7`), if `role` is a variant.
    pub fn variant_owner(&self, role: &str) -> Option<&str> {
        self.roles
            .iter()
            .find(|(_, r)| r.variants.iter().flatten().any(|v| v == role))
            .map(|(name, _)| name.as_str())
    }

    /// An input's standard role: a listed input's `standard` (with the id's sign), else its own
    /// code. `None` for `standard = ""` (G-keys) and for inputs that aren't evdev codes (vendor
    /// inputs). An input the definition doesn't list (a key reached with press to find, any
    /// input of a generic type) has its own code.
    pub fn standard_role(&self, input: &InputId) -> Option<Standard> {
        let code = match self
            .input(&input.to_string())
            .and_then(|i| i.standard.as_deref())
        {
            Some("") => return None,
            Some(name) => Code::from_name(name)?,
            None => input.evdev_code()?,
        };
        Some(canonical(Standard {
            code,
            sign: input.sign(),
        }))
    }

    /// A shipped type's role that sends codes it doesn't list (ADR 0018: "a keyboard's whole key
    /// set"): an input node role without variants and with no listed input (the G910's `keys`,
    /// the Naga's `extra`). The first by USB interface, then by name. Generic types list every
    /// code they have, so they have none.
    fn open_role(&self) -> Option<&str> {
        if self.generic {
            return None;
        }
        self.roles
            .iter()
            .filter(|(name, r)| {
                !r.hidraw()
                    && r.variants.is_none()
                    && !self.inputs.iter().any(|i| role_of(&i.id) == name.as_str())
            })
            .min_by_key(|(name, r)| (r.interface.is_none(), r.interface, name.as_str()))
            .map(|(name, _)| name.as_str())
    }

    /// The inputs the definition names, in its order: a shipped type's listed inputs, or every
    /// code of a generic type's nodes.
    fn named_inputs(&self) -> Vec<InputId> {
        if self.generic {
            self.nodes
                .iter()
                .flat_map(|n| n.codes.iter().map(move |c| format!("{}/{c}", n.role)))
                .filter_map(|id| InputId::parse(&id).ok())
                .collect()
        } else {
            self.inputs
                .iter()
                .filter_map(|i| InputId::parse(&i.id).ok())
                .collect()
        }
    }

    /// Whether the input is on a panel that isn't the role's default (the Naga's 7-button
    /// panel): from such a type, only the default panel converts (`SPEC.md` §5.1 Converting).
    fn other_variant(&self, input: &InputId) -> bool {
        self.variant_owner(input.role())
            .is_some_and(|owner| self.default_variant(owner) != Some(input.role()))
    }

    /// The inputs a mapping with this standard role goes to: the first named input that has it
    /// and, when that one is on a panel variant, the same input of every other panel (to the
    /// Naga, a mapping fills both panels). A keyboard key no input names goes to the open role.
    fn inputs_for(&self, standard: Standard) -> Vec<InputId> {
        let named: Vec<InputId> = self
            .named_inputs()
            .into_iter()
            .filter(|i| self.standard_role(i) == Some(standard))
            .collect();
        if let Some(first) = named.first() {
            return match self.variant_owner(first.role()) {
                Some(owner) => named
                    .iter()
                    .filter(|i| self.variant_owner(i.role()) == Some(owner))
                    .cloned()
                    .collect(),
                None => vec![first.clone()],
            };
        }
        let key = standard.sign.is_none() && standard.code.is_keyboard_key();
        match (key, self.open_role(), standard.code.name()) {
            (true, Some(role), Some(name)) => InputId::parse(&format!("{role}/{name}"))
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Whether an action does something on this type (`SPEC.md` §5.1 Converting, *Reset to
    /// Default*): DPI actions need DPI support, and *this device's preset* actions name the old
    /// type's presets, unless their targets are only the built-ins every type has.
    fn can_use(&self, action: &Action) -> bool {
        use ic_model::mapping::{PresetAction, PresetTarget};
        let builtin = |t: &PresetTarget| !matches!(t, PresetTarget::Preset(_));
        match action {
            Action::Dpi(_) => self.dpi.is_some(),
            Action::Preset(PresetAction::Fixed(t)) => builtin(t),
            Action::Preset(PresetAction::Cycle(l)) => !l.is_empty() && l.iter().all(builtin),
            _ => true,
        }
    }
}

/// Standard roles that are one input (ADR 0018 amendment of 2026-12-04): a d-pad as buttons is
/// the hat axis's directions, and triggers as buttons are the trigger axes.
fn canonical(s: Standard) -> Standard {
    let to = |name: &str, sign: Option<Sign>| Standard {
        code: Code::from_name(name).unwrap_or(s.code),
        sign,
    };
    match (s.code.name(), s.sign) {
        (Some("BTN_DPAD_UP"), None) => to("ABS_HAT0Y", Some(Sign::Minus)),
        (Some("BTN_DPAD_DOWN"), None) => to("ABS_HAT0Y", Some(Sign::Plus)),
        (Some("BTN_DPAD_LEFT"), None) => to("ABS_HAT0X", Some(Sign::Minus)),
        (Some("BTN_DPAD_RIGHT"), None) => to("ABS_HAT0X", Some(Sign::Plus)),
        (Some("BTN_TL2"), None) => to("ABS_Z", None),
        (Some("BTN_TR2"), None) => to("ABS_RZ", None),
        _ => s,
    }
}

/// The role part of an input id (`side12` of `side12/KEY_1`).
fn role_of(id: &str) -> &str {
    id.split_once('/').map_or(id, |(role, _)| role)
}

/// The result of [`convert`]: the new preset and the preview's four groups (`SPEC.md` §5.1
/// Converting). Input ids are strings, as the GUI shows them; each group is in input-id order,
/// except *New on this device*, in the target definition's order.
#[derive(Clone, Debug, PartialEq)]
pub struct Conversion {
    /// The new preset for the target type, never the original. Its name follows the
    /// generated-name rule: "<original name> (<target type's name>)", numbered inside the
    /// parenthesis when taken ("Turbo A (8BitDo 2)").
    pub preset: Preset,
    /// *Converted*: (input on the source, input on the target) for each changed mapping that
    /// carries over. To a type with panel variants, one source input gives one pair per panel.
    pub converted: Vec<(String, String)>,
    /// *Not on the new device*: source inputs with a changed mapping that the target lacks,
    /// listed and dropped (G-keys to a plain keyboard, the Naga's 7-button panel).
    pub not_on_new: Vec<String>,
    /// *New on this device*: inputs the target definition names (a shipped type's listed
    /// inputs, a generic type's codes) whose standard role no input of the source has. They
    /// start at *Default* (8BitDo paddles).
    pub new_on_device: Vec<String>,
    /// *Reset to Default*: source inputs on both devices whose action the target can't use
    /// (DPI actions on a mouse without DPI support; *this device's preset* actions, fixed or
    /// cycle, that name one of the old type's presets). They aren't in the new preset.
    pub reset: Vec<String>,
}

/// Converts a preset of type `from` to type `to` (`SPEC.md` §5.1 Profiles, Converting a preset
/// to another type). `taken`: the names of `to`'s presets (names are unique per type, ignoring
/// case). The original preset isn't changed.
///
/// - Only between two different types of the same kind; otherwise an error.
/// - Each changed mapping goes to the target input with the same standard role
///   ([`Definition::standard_role`]); its action, behaviour, interval and trigger press point
///   (a percentage) carry over unchanged. Unchanged mappings (*Default*, *Normal*) are left out.
/// - Panel variants: from a type with them, only the default panel's mappings convert (the
///   Naga's 12-button panel); the other panels' are *Not on the new device*. To a type with
///   them, each mapping fills every panel that has the input.
/// - A keyboard key a shipped definition doesn't list (its main keys, reached with press to
///   find) goes to its first role that lists no input (the G910's `keys`): such a role sends a
///   whole key set (ADR 0018). Mouse buttons, wheels and pad inputs must be listed.
/// - Two source inputs with one standard role (one listed, one found with press to find): the
///   first in input-id order converts, the other is *Not on the new device*, never dropped
///   silently.
/// - The starting DPI stage carries over only if the target supports DPI.
///
/// Readings of the SPEC (it doesn't say more):
/// - *Converted* lists the changed mappings that carry over, not every input both devices
///   have, so the preview stays short.
/// - *New on this device* lists the inputs the target names whose standard role the source has
///   none of, not every unlisted key: a shipped type that sends unlisted keys (the G910) has
///   every keyboard key.
/// - *Reset to Default* takes the *this device's preset* actions that name one of the old type's
///   presets; one whose targets are only built-ins (*No preset*) is kept (`SPEC.md` §5.1).
/// - A d-pad or triggers reported as buttons match the hat axis and the trigger axes.
pub fn convert(
    preset: &Preset,
    from: &Definition,
    to: &Definition,
    taken: &[String],
) -> Result<Conversion, String> {
    if from.kind != to.kind {
        return Err(format!(
            "“{}” and “{}” aren't the same kind of device",
            from.name, to.name
        ));
    }
    if from.id == to.id {
        return Err(format!("“{}” is already this preset's type", to.name));
    }
    let base = names::display_name(&preset.name, NameKind::Preset);
    let name = names::generate(&base, Some(to.name.trim()), |n| {
        taken.iter().any(|t| names::same_name(t, n))
    });
    let mut new = Preset::new(name);
    new.start_dpi_stage = preset.start_dpi_stage.filter(|_| to.dpi.is_some());

    let mut converted = Vec::new();
    let mut not_on_new = Vec::new();
    let mut reset = Vec::new();
    let mut used: BTreeSet<InputId> = BTreeSet::new();
    for (input, mapping) in preset.mappings.iter().filter(|(_, m)| m.is_changed()) {
        let targets: Vec<InputId> = match from.standard_role(input) {
            Some(s) if !from.other_variant(input) => to
                .inputs_for(s)
                .into_iter()
                .filter(|t| !used.contains(t))
                .collect(),
            _ => Vec::new(),
        };
        if targets.is_empty() {
            not_on_new.push(input.to_string());
            continue;
        }
        used.extend(targets.iter().cloned());
        if !to.can_use(&mapping.action) {
            reset.push(input.to_string());
            continue;
        }
        for target in targets {
            converted.push((input.to_string(), target.to_string()));
            new.mappings.insert(target, Mapping::clone(mapping));
        }
    }

    let had = source_standards(preset, from);
    let new_on_device = to
        .named_inputs()
        .into_iter()
        .filter(|i| match to.standard_role(i) {
            None => true,
            Some(s) => !had.has(s),
        })
        .map(|i| i.to_string())
        .collect();

    Ok(Conversion {
        preset: new,
        converted,
        not_on_new,
        new_on_device,
        reset,
    })
}

/// The standard roles the source's convertible inputs have (not the other panels').
struct Had {
    standards: BTreeSet<Standard>,
    /// It has a role that sends unlisted keys, so every keyboard key.
    keys: bool,
}

impl Had {
    fn has(&self, s: Standard) -> bool {
        self.standards.contains(&s) || (self.keys && s.sign.is_none() && s.code.is_keyboard_key())
    }
}

fn source_standards(preset: &Preset, from: &Definition) -> Had {
    let standards = from
        .named_inputs()
        .into_iter()
        .chain(preset.mappings.keys().cloned())
        .filter(|i| !from.other_variant(i))
        .filter_map(|i| from.standard_role(&i))
        .collect();
    Had {
        standards,
        keys: from.open_role().is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shipped;
    use ic_model::mapping::{
        Behaviour, DpiAction, PadButton, PresetAction, PresetTarget, WheelDirection,
    };
    use ic_model::millis::Millis;

    fn def(id: &str) -> &'static Definition {
        shipped().iter().find(|d| d.id == id).unwrap()
    }

    fn generic(id: &str, name: &str, kind: &str, nodes: &[(&str, &[&str])]) -> Definition {
        let nodes: Vec<String> = nodes
            .iter()
            .map(|(role, codes)| {
                let codes: Vec<String> = codes.iter().map(|c| format!("\"{c}\"")).collect();
                format!("  {{ role = \"{role}\", codes = [{}] }},", codes.join(", "))
            })
            .collect();
        let text = format!(
            "version = 1\nname = \"{name}\"\nkind = \"{kind}\"\ngeneric = true\nnodes = [\n{}\n]\n\
             [[match]]\nbus = \"usb\"\nvid = 0x1234\npid = 0x5678\n",
            nodes.join("\n")
        );
        Definition::parse(id, &text).unwrap()
    }

    /// A generic MMO mouse: buttons and both wheels on interface 0, number keys on interface 2.
    fn generic_mouse() -> Definition {
        generic(
            "usb-1234-5678",
            "Generic mouse",
            "mouse",
            &[
                (
                    "if0",
                    &[
                        "BTN_LEFT",
                        "BTN_RIGHT",
                        "BTN_MIDDLE",
                        "BTN_SIDE",
                        "BTN_EXTRA",
                        "REL_WHEEL+",
                        "REL_WHEEL-",
                        "REL_HWHEEL+",
                        "REL_HWHEEL-",
                    ],
                ),
                ("if2", &["KEY_1", "KEY_2", "KEY_3", "KEY_4", "KEY_5"]),
            ],
        )
    }

    fn generic_keyboard() -> Definition {
        generic(
            "usb-1234-0001",
            "Plain keyboard",
            "keyboard",
            &[
                ("if0", &["KEY_Q", "KEY_W", "KEY_LEFTCTRL"]),
                ("if1", &["KEY_VOLUMEUP", "KEY_VOLUMEDOWN"]),
            ],
        )
    }

    fn generic_pad() -> Definition {
        generic(
            "usb-2dc8-0001",
            "8BitDo",
            "controller",
            &[(
                "pad",
                &[
                    "BTN_SOUTH",
                    "BTN_EAST",
                    "BTN_NORTH",
                    "BTN_WEST",
                    "BTN_TL",
                    "BTN_TR",
                    "BTN_SELECT",
                    "BTN_START",
                    "BTN_MODE",
                    "BTN_THUMBL",
                    "BTN_THUMBR",
                    "ABS_HAT0Y-",
                    "ABS_HAT0Y+",
                    "ABS_HAT0X-",
                    "ABS_HAT0X+",
                    "ABS_Z",
                    "ABS_RZ",
                    "BTN_TRIGGER_HAPPY1",
                    "BTN_TRIGGER_HAPPY2",
                ],
            )],
        )
    }

    fn id(s: &str) -> InputId {
        InputId::parse(s).unwrap()
    }

    fn mapping(action: Action) -> Mapping {
        Mapping {
            action,
            ..Mapping::default()
        }
    }

    fn key(name: &str) -> Action {
        Action::Key(vec![Code::from_name(name).unwrap()])
    }

    fn preset(name: &str, mappings: &[(&str, Mapping)]) -> Preset {
        let mut p = Preset::new(name);
        for (input, m) in mappings {
            p.mappings.insert(id(input), m.clone());
        }
        p
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn naga_to_generic_mouse() {
        let naga = def("razer-naga-trinity");
        let turbo = Mapping {
            action: key("KEY_E"),
            behaviour: Behaviour::Turbo,
            interval: Some(Millis::Range(90, 110)),
            press_point: None,
        };
        let mut p = preset(
            "Action games",
            &[
                ("main/BTN_SIDE", turbo.clone()),
                ("main/BTN_EXTRA", mapping(Action::Macro("m1".into()))),
                ("side12/KEY_1", mapping(key("KEY_F1"))),
                ("side12/KEY_9", mapping(Action::Disabled)),
                ("side7/KEY_2", mapping(key("KEY_F2"))),
                ("main/REL_WHEEL+", mapping(Action::Dpi(DpiAction::Next))),
                (
                    "main/BTN_MIDDLE",
                    mapping(Action::Preset(PresetAction::Fixed(PresetTarget::Preset(
                        "p2".into(),
                    )))),
                ),
                // Unchanged: left out, listed nowhere.
                ("side12/KEY_2", Mapping::default()),
            ],
        );
        p.start_dpi_stage = Some(2);
        let c = convert(&p, naga, &generic_mouse(), &[]).unwrap();
        assert_eq!(c.preset.name, "Action games (Generic mouse)");
        assert_eq!(c.preset.start_dpi_stage, None, "the target has no DPI");
        assert_eq!(
            c.converted,
            pairs(&[
                ("main/BTN_EXTRA", "if0/BTN_EXTRA"),
                ("main/BTN_SIDE", "if0/BTN_SIDE"),
                ("side12/KEY_1", "if2/KEY_1"),
            ])
        );
        assert_eq!(c.preset.mappings[&id("if0/BTN_SIDE")], turbo);
        assert_eq!(c.preset.mappings.len(), 3);
        assert_eq!(c.not_on_new, strings(&["side12/KEY_9", "side7/KEY_2"]));
        assert_eq!(c.reset, strings(&["main/BTN_MIDDLE", "main/REL_WHEEL+"]));
        assert_eq!(
            c.new_on_device,
            strings(&["if0/REL_HWHEEL+", "if0/REL_HWHEEL-"])
        );
        assert_eq!(p.name, "Action games", "the original isn't changed");
    }

    #[test]
    fn generic_mouse_to_naga_fills_both_panels() {
        let naga = def("razer-naga-trinity");
        let p = preset(
            "MMO",
            &[
                (
                    "if0/BTN_LEFT",
                    mapping(Action::MouseButton(Code::from_name("BTN_RIGHT").unwrap())),
                ),
                (
                    "if0/REL_HWHEEL+",
                    mapping(Action::Wheel(WheelDirection::Up)),
                ),
                ("if2/KEY_1", mapping(key("KEY_F1"))),
                ("if2/KEY_5", mapping(Action::Disabled)),
            ],
        );
        let c = convert(&p, &generic_mouse(), naga, &[]).unwrap();
        assert_eq!(c.preset.name, "MMO (Razer Naga Trinity)");
        assert_eq!(
            c.converted,
            pairs(&[
                ("if0/BTN_LEFT", "main/BTN_LEFT"),
                ("if2/KEY_1", "side12/KEY_1"),
                ("if2/KEY_1", "side7/KEY_1"),
                ("if2/KEY_5", "side12/KEY_5"),
                ("if2/KEY_5", "side7/KEY_5"),
            ])
        );
        assert_eq!(c.not_on_new, strings(&["if0/REL_HWHEEL+"]));
        assert!(c.reset.is_empty());
        let new = [
            "side12/KEY_6",
            "side12/KEY_7",
            "side12/KEY_8",
            "side12/KEY_9",
            "side12/KEY_0",
            "side12/KEY_MINUS",
            "side12/KEY_EQUAL",
            "side7/KEY_6",
            "side7/KEY_7",
        ];
        assert_eq!(c.new_on_device, strings(&new));

        // And back: the 12-button panel's mappings come back, the 7-button panel's copies are
        // left behind.
        let back = convert(&c.preset, naga, &generic_mouse(), &[]).unwrap();
        assert_eq!(
            back.converted,
            pairs(&[
                ("main/BTN_LEFT", "if0/BTN_LEFT"),
                ("side12/KEY_1", "if2/KEY_1"),
                ("side12/KEY_5", "if2/KEY_5"),
            ])
        );
        assert_eq!(back.not_on_new, strings(&["side7/KEY_1", "side7/KEY_5"]));
        let mut expected = p.mappings.clone();
        expected.remove(&id("if0/REL_HWHEEL+"));
        assert_eq!(back.preset.mappings, expected);
    }

    #[test]
    fn g910_to_plain_keyboard_drops_g_keys() {
        let g910 = def("logitech-g910");
        let p = preset(
            "Work",
            &[
                ("hidpp/G1", mapping(Action::Macro("m1".into()))),
                ("hidpp/MR", mapping(Action::Disabled)),
                ("keys/KEY_Q", mapping(key("KEY_A"))),
                ("extra/KEY_VOLUMEUP", mapping(Action::Disabled)),
                ("keys/KEY_F13", mapping(key("KEY_B"))),
            ],
        );
        let c = convert(&p, g910, &generic_keyboard(), &[]).unwrap();
        assert_eq!(c.preset.name, "Work (Plain keyboard)");
        assert_eq!(
            c.converted,
            pairs(&[
                ("extra/KEY_VOLUMEUP", "if1/KEY_VOLUMEUP"),
                ("keys/KEY_Q", "if0/KEY_Q"),
            ])
        );
        assert_eq!(
            c.not_on_new,
            strings(&["hidpp/G1", "hidpp/MR", "keys/KEY_F13"])
        );
        assert!(c.new_on_device.is_empty(), "the G910 has every key");

        // To the G910: keys it doesn't list go to its main keys; the G-keys are new.
        let p = preset("Plain", &[("if1/KEY_VOLUMEUP", mapping(key("KEY_A")))]);
        let c = convert(&p, &generic_keyboard(), g910, &[]).unwrap();
        assert_eq!(
            c.converted,
            pairs(&[("if1/KEY_VOLUMEUP", "keys/KEY_VOLUMEUP")])
        );
        let g_keys: Vec<String> = g910.inputs.iter().map(|i| i.id.clone()).collect();
        assert_eq!(c.new_on_device, g_keys);
        assert_eq!(c.new_on_device.len(), 13);
    }

    #[test]
    fn xbox_to_generic_pad() {
        let xbox = def("xbox-one-controller");
        let trigger = Mapping {
            action: Action::Controller(PadButton::parse("BTN_SOUTH").unwrap()),
            behaviour: Behaviour::Normal,
            interval: None,
            press_point: Some(30),
        };
        let toggle_turbo = Mapping {
            action: Action::Default,
            behaviour: Behaviour::ToggleTurbo,
            interval: Some(Millis::Fixed(60)),
            press_point: None,
        };
        let p = preset(
            "Turbo A",
            &[
                ("pad/ABS_Z", trigger.clone()),
                ("pad/BTN_SOUTH", toggle_turbo.clone()),
                ("pad/ABS_HAT0Y-", mapping(key("KEY_UP"))),
                (
                    "pad/BTN_MODE",
                    mapping(Action::Preset(PresetAction::Cycle(vec![
                        PresetTarget::NoPreset,
                        PresetTarget::Preset("p2".into()),
                    ]))),
                ),
            ],
        );
        let c = convert(&p, xbox, &generic_pad(), &[]).unwrap();
        assert_eq!(c.preset.name, "Turbo A (8BitDo)");
        assert_eq!(
            c.converted,
            pairs(&[
                ("pad/ABS_HAT0Y-", "pad/ABS_HAT0Y-"),
                ("pad/ABS_Z", "pad/ABS_Z"),
                ("pad/BTN_SOUTH", "pad/BTN_SOUTH"),
            ])
        );
        assert_eq!(c.preset.mappings[&id("pad/ABS_Z")], trigger);
        assert_eq!(c.preset.mappings[&id("pad/BTN_SOUTH")], toggle_turbo);
        assert_eq!(c.reset, strings(&["pad/BTN_MODE"]));
        assert!(c.not_on_new.is_empty());
        assert_eq!(
            c.new_on_device,
            strings(&["pad/BTN_TRIGGER_HAPPY1", "pad/BTN_TRIGGER_HAPPY2"])
        );
    }

    #[test]
    fn dpi_carries_over_only_with_dpi_support() {
        let naga = def("razer-naga-trinity");
        let other = Definition::parse(
            "test-dpi-mouse",
            "version = 1\nname = \"DPI mouse\"\nkind = \"mouse\"\n\
             inputs = [ { id = \"main/BTN_SIDE\", name = \"Back\" } ]\n\
             [[match]]\nbus = \"usb\"\nvid = 0x1\npid = 0x2\n\
             [roles]\nmain = { interface = 0 }\n[dpi]\nmin = 100\nmax = 8000\nstep = 100\n",
        )
        .unwrap();
        let mut p = preset(
            "Sniper",
            &[("main/BTN_SIDE", mapping(Action::Dpi(DpiAction::Hold(1))))],
        );
        p.start_dpi_stage = Some(3);
        let c = convert(&p, naga, &other, &[]).unwrap();
        assert_eq!(c.preset.start_dpi_stage, Some(3));
        assert_eq!(c.converted, pairs(&[("main/BTN_SIDE", "main/BTN_SIDE")]));
        assert!(c.reset.is_empty());
        let c = convert(&p, naga, &generic_mouse(), &[]).unwrap();
        assert_eq!(c.preset.start_dpi_stage, None);
        assert_eq!(c.reset, strings(&["main/BTN_SIDE"]));
        assert!(c.preset.mappings.is_empty());
    }

    #[test]
    fn generated_names_are_unique() {
        let p = preset("Turbo A", &[]);
        let taken = strings(&["turbo a (8bitdo)", "Other"]);
        let c = convert(&p, def("xbox-one-controller"), &generic_pad(), &taken).unwrap();
        assert_eq!(c.preset.name, "Turbo A (8BitDo 2)");
        let taken = strings(&["Turbo A (8BitDo)", "Turbo A (8BitDo 2)"]);
        let c = convert(&p, def("xbox-one-controller"), &generic_pad(), &taken).unwrap();
        assert_eq!(c.preset.name, "Turbo A (8BitDo 3)");
        let long = preset(&"x".repeat(64), &[]);
        let c = convert(&long, def("xbox-one-controller"), &generic_pad(), &[]).unwrap();
        assert_eq!(c.preset.name.chars().count(), 64);
        assert!(c.preset.name.ends_with("x (8BitDo)"));
    }

    #[test]
    fn dpad_and_trigger_buttons_are_the_hat_and_the_trigger_axes() {
        // A pad that reports its d-pad and triggers as buttons.
        let buttons = generic(
            "usb-2dc8-0002",
            "Button pad",
            "controller",
            &[(
                "pad",
                &[
                    "BTN_SOUTH",
                    "BTN_DPAD_UP",
                    "BTN_DPAD_DOWN",
                    "BTN_DPAD_LEFT",
                    "BTN_DPAD_RIGHT",
                    "BTN_TL2",
                    "BTN_TR2",
                ],
            )],
        );
        let p = preset(
            "P",
            &[
                ("pad/ABS_HAT0Y-", mapping(Action::Disabled)),
                ("pad/ABS_HAT0X+", mapping(Action::Disabled)),
                ("pad/ABS_Z", mapping(Action::Disabled)),
            ],
        );
        let c = convert(&p, def("xbox-one-controller"), &buttons, &[]).unwrap();
        assert_eq!(
            c.converted,
            [
                ("pad/ABS_HAT0X+".to_owned(), "pad/BTN_DPAD_RIGHT".to_owned()),
                ("pad/ABS_HAT0Y-".to_owned(), "pad/BTN_DPAD_UP".to_owned()),
                ("pad/ABS_Z".to_owned(), "pad/BTN_TL2".to_owned()),
            ]
        );
        assert!(c.not_on_new.is_empty());
        // And back.
        let back = convert(&c.preset, &buttons, def("xbox-one-controller"), &[]).unwrap();
        assert_eq!(back.preset.mappings, p.mappings);
    }

    #[test]
    fn preset_actions_to_built_ins_only_are_kept() {
        let to_none = Action::Preset(PresetAction::Fixed(PresetTarget::NoPreset));
        let mixed = Action::Preset(PresetAction::Cycle(vec![
            PresetTarget::NoPreset,
            PresetTarget::Preset("x".into()),
        ]));
        let p = preset(
            "P",
            &[
                ("pad/BTN_SOUTH", mapping(to_none.clone())),
                ("pad/BTN_EAST", mapping(mixed)),
            ],
        );
        let c = convert(&p, def("xbox-one-controller"), &generic_pad(), &[]).unwrap();
        assert_eq!(c.reset, ["pad/BTN_EAST"]);
        assert_eq!(
            c.preset
                .mappings
                .values()
                .map(|m| &m.action)
                .collect::<Vec<_>>(),
            [&to_none]
        );
    }

    #[test]
    fn only_between_other_types_of_one_kind() {
        let p = preset("P", &[]);
        let e = convert(&p, def("razer-naga-trinity"), def("logitech-g910"), &[]).unwrap_err();
        assert!(e.contains("same kind"), "{e}");
        let e = convert(&p, def("logitech-g910"), def("logitech-g910"), &[]).unwrap_err();
        assert!(e.contains("already"), "{e}");
    }

    #[test]
    fn one_target_input_takes_one_mapping() {
        // The Naga's `extra` role sends keys it doesn't list: `extra/KEY_1`, found with press to
        // find, has the same standard role as `side12/KEY_1`.
        let p = preset(
            "P",
            &[
                ("extra/KEY_1", mapping(key("KEY_A"))),
                ("side12/KEY_1", mapping(key("KEY_B"))),
            ],
        );
        let c = convert(&p, def("razer-naga-trinity"), &generic_mouse(), &[]).unwrap();
        assert_eq!(c.converted, pairs(&[("extra/KEY_1", "if2/KEY_1")]));
        assert_eq!(c.not_on_new, strings(&["side12/KEY_1"]));
    }

    #[test]
    fn standard_roles() {
        let g910 = def("logitech-g910");
        assert_eq!(g910.standard_role(&id("hidpp/G1")), None);
        let q = g910.standard_role(&id("keys/KEY_Q")).unwrap();
        assert_eq!(q.code, Code::from_name("KEY_Q").unwrap());
        let xbox = def("xbox-one-controller");
        let a = xbox.standard_role(&id("pad/BTN_A")).unwrap();
        assert_eq!(a, xbox.standard_role(&id("pad/BTN_SOUTH")).unwrap());
        let up = xbox.standard_role(&id("pad/ABS_HAT0Y-")).unwrap();
        assert_eq!(up.sign, Some(Sign::Minus));
        assert_eq!(
            def("razer-naga-trinity").variant_owner("side7"),
            Some("side")
        );
    }
}
