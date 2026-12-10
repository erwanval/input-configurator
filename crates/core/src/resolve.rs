//! From configuration to per-node plans: which preset a slot is on, which mappings apply to
//! which node, what each one sends, and the grab policy (`SPEC.md` §5.1 Profiles; §5.2 Default
//! action, Presses releases and grabs, Profiles and state, Naga side panels).
//!
//! Pure functions of the configuration and the device; the [`crate::session::Session`] calls
//! them whenever something they read changes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ic_codes::{Code, EventType, InputId, Sign};
use ic_definitions::{Definition, InputDef, shipped_virtual_pad};
use ic_model::config::Config;
use ic_model::ids::SlotRef;
use ic_model::mapping::{
    Action, Behaviour, DpiAction, Mapping, PresetAction, PresetTarget, ProfileAction,
};
use ic_model::millis::Millis;
use ic_model::profile::Entry;
use ic_model::settings::QuickRecord;

use crate::engine::{
    AxisMap, Binding, DeviceId, InputKey, NodeId, NodePlan, Out, PadPlan, REL_HWHEEL,
    REL_HWHEEL_HI_RES, REL_WHEEL, REL_WHEEL_HI_RES, Switch, pad_code,
};

/// A connected device, as the session needs it.
#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub slot: SlotRef,
    /// The shipped definition, or a generic type's (ADR 0018). A generic definition has no
    /// roles table, listed inputs, DPI or virtual pad identity, so it acts like `None`: roles
    /// as they are, each input's default is its own code.
    pub definition: Option<Arc<Definition>>,
    pub nodes: Vec<NodeInfo>,
}

/// One of its evdev nodes, or a vendor node (the G910's HID++ interface).
#[derive(Clone, Debug, Default)]
pub struct NodeInfo {
    pub id: NodeId,
    /// `None`: not part of the definition's inputs, never grabbed (ADR 0018).
    pub role: Option<String>,
    /// A vendor protocol's inputs (see [`NodePlan::vendor`]), keyed by [`vendor_code`].
    pub vendor: bool,
    /// The key and button codes it can send.
    pub keys: BTreeSet<u16>,
    /// The relative axes it can send.
    pub rel: BTreeSet<u16>,
    /// The absolute axes it can send, with their ranges (a pad's sticks, triggers and hat).
    pub axes: BTreeMap<u16, (i32, i32)>,
}

/// Vendor inputs (`hidpp/G1`) get key codes above every evdev code, from their place among the
/// definition's inputs of their role. They exist only on vendor nodes and never reach a
/// virtual device.
pub const VENDOR_CODE: u16 = 0x1000;

fn vendor_inputs<'a>(def: &'a Definition, role: &'a str) -> impl Iterator<Item = &'a InputDef> {
    def.inputs
        .iter()
        .filter(move |i| i.id.split_once('/').is_some_and(|(r, _)| r == role))
}

/// The code of a vendor input, e.g. `G1` of role `hidpp`.
pub fn vendor_code(def: &Definition, role: &str, name: &str) -> Option<u16> {
    let at =
        vendor_inputs(def, role).position(|i| i.id.split_once('/').map(|x| x.1) == Some(name))?;
    Some(VENDOR_CODE + u16::try_from(at).ok()?)
}

/// The name of a vendor input from its code.
pub fn vendor_name<'a>(def: &'a Definition, role: &'a str, code: u16) -> Option<&'a str> {
    let at = usize::from(code.checked_sub(VENDOR_CODE)?);
    vendor_inputs(def, role)
        .nth(at)
        .and_then(|i| i.id.split_once('/').map(|x| x.1))
}

/// Every vendor code of a role, for its node's [`NodeInfo::keys`].
pub fn vendor_codes(def: &Definition, role: &str) -> BTreeSet<u16> {
    (0..vendor_inputs(def, role).count())
        .filter_map(|i| u16::try_from(i).ok())
        .map(|i| VENDOR_CODE + i)
        .collect()
}

/// The preset a profile entry (or a temporary choice) gives a slot.
pub fn chosen(entry: Option<&Entry>) -> PresetTarget {
    match entry {
        None => PresetTarget::NoPreset,
        Some(Entry::NoPresetExceptGlobal) => PresetTarget::NoPresetExceptGlobal,
        Some(Entry::Preset(id)) => PresetTarget::Preset(id.clone()),
    }
}

/// What a slot is actually on: a preset that doesn't exist is treated like a deleted one
/// (No preset, or *No preset (except Global buttons)* when the slot has Global buttons), and
/// *No preset (except Global buttons)* without Global buttons is No preset (`SPEC.md` §5.2
/// Profiles and state).
pub fn effective(config: &Config, slot: &SlotRef, chosen: PresetTarget) -> PresetTarget {
    let globals = config.has_global_buttons(slot);
    match chosen {
        PresetTarget::Preset(id) if config.preset(&slot.type_id, &id).is_none() => {
            if globals {
                PresetTarget::NoPresetExceptGlobal
            } else {
                PresetTarget::NoPreset
            }
        }
        PresetTarget::NoPresetExceptGlobal if !globals => PresetTarget::NoPreset,
        t => t,
    }
}

/// The role a node's inputs use: for a role with variants (the Naga's side panel), the variant
/// in use, else the definition's default (`SPEC.md` §5.2 Naga side panels).
pub fn input_role(def: Option<&Definition>, role: &str, variant: Option<&str>) -> String {
    let Some(def) = def else {
        return role.to_owned();
    };
    match def.roles.get(role).and_then(|r| r.variants.as_ref()) {
        Some(variants) => variant
            .filter(|v| variants.iter().any(|x| x == v))
            .or_else(|| def.default_variant(role))
            .unwrap_or(role)
            .to_owned(),
        None => role.to_owned(),
    }
}

/// The variant that a key on a node of `role` proves is attached, when only one variant has
/// it: a key above 7 on the Naga's side panel is the 12-button panel's (`SPEC.md` §5.2 Naga
/// side panels). `None` when several variants have the key, or the role has none.
pub fn variant_of_key(def: &Definition, role: &str, code: u16) -> Option<String> {
    let variants = def.roles.get(role)?.variants.as_ref()?;
    let name = Code::new(EventType::Key, code).to_string();
    let mut having = variants.iter().filter(|v| {
        def.inputs
            .iter()
            .any(|i| i.id.split_once('/') == Some((v.as_str(), name.as_str())))
    });
    let first = having.next()?;
    having.next().is_none().then(|| first.clone())
}

/// The key codes for which [`variant_of_key`] picks a variant: the ones a node of `role` must
/// report even when it isn't grabbed.
pub fn variant_keys(def: &Definition, role: &str) -> BTreeSet<u16> {
    (1..0x300)
        .filter(|&c| variant_of_key(def, role, c).is_some())
        .collect()
}

/// One plan per node of the device, for the given preset.
/// `pad`: the virtual pad the device's pad node drives, when the session virtualised it
/// (`SPEC.md` §5.2 Controllers); without one, a pad node is never grabbed.
pub fn plans(
    config: &Config,
    device: &DeviceInfo,
    preset: &PresetTarget,
    variant: Option<&str>,
    pad: Option<DeviceId>,
    controller1: Option<DeviceId>,
) -> Vec<(NodeId, NodePlan)> {
    let slot = &device.slot;
    let mut merged: BTreeMap<&InputId, &Mapping> = BTreeMap::new();
    // An unreadable device-settings file leaves the device native (`SPEC.md` §5.2 Emergency
    // stop and failures).
    let broken = config.broken_device_settings.contains(slot);
    if !broken {
        if let PresetTarget::Preset(id) = preset
            && let Some(p) = config.preset(&slot.type_id, id)
        {
            merged.extend(&p.mappings);
        }
        // Global buttons take priority, in every preset except No preset.
        if *preset != PresetTarget::NoPreset
            && let Some(d) = config.device_settings.get(slot)
        {
            merged.extend(&d.global_buttons);
        }
    }
    // The quick-record button replaces its mapping, and never causes a grab by itself
    // (`SPEC.md` §5.1 Macros); the session swallows it. A controller's buttons can't be it.
    if let Some(QuickRecord::Button { type_id, input }) = &config.settings.quick_record
        && *type_id == slot.type_id
        && !device
            .nodes
            .iter()
            .any(|n| is_pad(n) && n.role.as_deref() == Some(input.role()))
    {
        merged.remove(input);
    }
    device
        .nodes
        .iter()
        .map(|node| {
            let mut plan = NodePlan {
                hires_wheel: node.rel.contains(&REL_WHEEL_HI_RES),
                hires_hwheel: node.rel.contains(&REL_HWHEEL_HI_RES),
                ..NodePlan::default()
            };
            if let Some(role) = &node.role {
                let role = input_role(device.definition.as_deref(), role, variant);
                for (input, mapping) in &merged {
                    if input.role() != role {
                        continue;
                    }
                    if let Some((key, b)) = binding(config, device, input, mapping, controller1)
                        && sends(node, key)
                    {
                        plan.bindings.insert(key, b);
                    }
                }
            }
            // Grab policy: only a node with a changed mapping is grabbed (`SPEC.md` §5.2).
            plan.grab = !plan.bindings.is_empty();
            if node.vendor
                && let (Some(def), Some(role)) = (device.definition.as_deref(), &node.role)
            {
                vendor_plan(def, role, preset, broken, &mut plan);
            }
            if is_pad(node) {
                match pad {
                    Some(target) => pad_plan(device, node, &merged, target, &mut plan),
                    None => {
                        plan.bindings.clear();
                        plan.grab = false;
                    }
                }
            }
            (node.id, plan)
        })
        .collect()
}

/// A vendor node's plan: its "grab" is the unlock that makes inputs with a native output (the
/// G910's G1–G9, which type F1–F9 in hardware mode) reach the service. They're unlocked in any
/// preset, and with *No preset (except Global buttons)* only when a Global button is on one of
/// its inputs (G1–G9, M1–M3, MR); never with No preset. Once unlocked, those without a mapping
/// send their native output (`SPEC.md` §5.2 Default action). Inputs with no native output (M1–M3,
/// MR) report only while unlocked too (`spikes/README.md`).
fn vendor_plan(
    def: &Definition,
    role: &str,
    preset: &PresetTarget,
    broken: bool,
    plan: &mut NodePlan,
) {
    plan.vendor = true;
    let native: Vec<(u16, Vec<u16>)> = vendor_inputs(def, role)
        .enumerate()
        .filter_map(|(i, input)| {
            let keys: Vec<u16> = input
                .emits
                .as_ref()?
                .iter()
                .filter_map(|c| Code::from_name(c))
                .filter(|c| c.ty == EventType::Key)
                .map(|c| c.code)
                .collect();
            (!keys.is_empty()).then(|| (VENDOR_CODE + i as u16, keys))
        })
        .collect();
    plan.grab = !broken
        && match preset {
            PresetTarget::NoPreset => false,
            // Any Global button on the node: G-keys, M-keys and MR alike.
            PresetTarget::NoPresetExceptGlobal => !plan.bindings.is_empty(),
            PresetTarget::Preset(_) => true,
        };
    if plan.grab {
        for (code, keys) in native {
            plan.bindings.entry(InputKey::key(code)).or_insert(Binding {
                out: Out::Keys(keys),
                behaviour: Behaviour::Normal,
                interval: Millis::Fixed(100),
            });
        }
    }
}

const BTN_SOUTH: u16 = 0x130;
const ABS_Z: u16 = 0x02;
const ABS_RZ: u16 = 0x05;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;
/// Trigger hysteresis: released 5 % of its travel below its press point (`SPEC.md` §5.2
/// Controllers).
const TRIGGER_HYSTERESIS: i64 = 5;

/// A pad node with standard roles: it has `BTN_SOUTH` and axes. Pads without standard roles
/// are never virtualised (`SPEC.md` §5.2 Controllers).
pub fn is_pad(node: &NodeInfo) -> bool {
    node.keys.contains(&BTN_SOUTH) && !node.axes.is_empty() && node.role.is_some()
}

/// Whether the device's active mappings send to Controller 1: a *Controller* action on a
/// keyboard or mouse, in its preset or its Global buttons (`SPEC.md` §5.2 Controllers, rule
/// (c)), or a macro with controller steps.
pub fn uses_controller1(config: &Config, device: &DeviceInfo, preset: &PresetTarget) -> bool {
    if has_pad(device) || config.broken_device_settings.contains(&device.slot) {
        return false;
    }
    let controller = |m: &&Mapping| match &m.action {
        Action::Controller(_) => true,
        Action::Macro(id) => config
            .macros
            .get(id)
            .is_some_and(|m| crate::engine::macros::needs(m).pad),
        _ => false,
    };
    let in_preset = match preset {
        PresetTarget::Preset(id) => config
            .preset(&device.slot.type_id, id)
            .is_some_and(|p| p.mappings.values().any(|m| controller(&m))),
        _ => false,
    };
    let in_globals = *preset != PresetTarget::NoPreset
        && config
            .device_settings
            .get(&device.slot)
            .is_some_and(|d| d.global_buttons.values().any(|m| controller(&m)));
    in_preset || in_globals
}

/// A controller with standard roles, which a virtual pad can stand in for.
pub fn has_pad(device: &DeviceInfo) -> bool {
    device.nodes.iter().any(is_pad)
}

/// Rule (a) of `SPEC.md` §5.2 Controllers (*When a virtual pad is needed*): the slot is on one
/// of its type's presets, or on *No preset (except Global buttons)* with a changed Global
/// button. Not with an unreadable device-settings file.
pub fn wants_pad(config: &Config, slot: &SlotRef, preset: &PresetTarget) -> bool {
    if config.broken_device_settings.contains(slot) {
        return false;
    }
    match preset {
        PresetTarget::Preset(_) => true,
        PresetTarget::NoPresetExceptGlobal => config.device_settings.get(slot).is_some_and(|d| {
            d.global_buttons
                .values()
                .any(|m| m.action != Action::Default || m.behaviour != Behaviour::Normal)
        }),
        PresetTarget::NoPreset => false,
    }
}

/// What a pad input sends on its virtual pad with *Default*: the button of its standard role
/// (absent in the definition: its own code; `""`: none), a d-pad direction or a full trigger.
fn pad_default(def: Option<&Definition>, input: &str, code: Code, sign: Option<Sign>) -> Out {
    let code = if code.ty == EventType::Key && sign.is_none() {
        let standard = def
            .and_then(|d| d.inputs.iter().find(|i| i.id == input))
            .and_then(|i| i.standard.as_deref());
        match standard {
            None => code,
            Some("") => return Out::Nothing,
            Some(name) => match Code::from_name(name) {
                Some(s) if s.ty == EventType::Key => s,
                _ => return Out::Nothing,
            },
        }
    } else {
        code
    };
    match pad_code(code, sign) {
        Some(c) => Out::Keys(vec![c]),
        None => Out::Nothing,
    }
}

/// A virtualised pad's plan (`SPEC.md` §5.2 Controllers): grabbed even with no changed
/// mapping (a pure pass-through with No preset); every input the virtual pad has is bound to
/// its *Default* unless mapped.
fn pad_plan(
    device: &DeviceInfo,
    node: &NodeInfo,
    merged: &BTreeMap<&InputId, &Mapping>,
    target: DeviceId,
    plan: &mut NodePlan,
) {
    let def = device.definition.as_deref();
    let Some(identity) = shipped_virtual_pad(
        def.and_then(|d| d.virtual_pad.as_deref())
            .unwrap_or("xbox360"),
    ) else {
        return;
    };
    let Some(role) = node.role.as_deref() else {
        return;
    };
    let virtual_axis = |code: u16| -> Option<(i32, i32)> {
        let name = Code::new(EventType::Abs, code).to_string();
        identity.axes.get(&name).map(|a| (a.min, a.max))
    };
    let mut pad = PadPlan {
        target,
        ..PadPlan::default()
    };
    for (&code, &from) in &node.axes {
        if code == ABS_HAT0X || code == ABS_HAT0Y {
            continue;
        }
        if let Some(into) = virtual_axis(code) {
            pad.axes.insert(
                code,
                AxisMap {
                    to: code,
                    from,
                    into,
                },
            );
        }
    }
    for t in [ABS_Z, ABS_RZ] {
        let (Some(&(min, max)), Some((_, full))) = (node.axes.get(&t), virtual_axis(t)) else {
            continue;
        };
        let id = format!("{role}/{}", Code::new(EventType::Abs, t));
        let mapping = merged
            .iter()
            .find(|(i, _)| i.to_string() == id)
            .map(|(_, m)| *m);
        let point = i64::from(mapping.map_or(50, |m| m.press_point()));
        let travel = i64::from(max) - i64::from(min);
        let press = i64::from(min) + travel * point / 100;
        let release = press - travel * TRIGGER_HYSTERESIS / 100;
        pad.triggers.insert(t, (press as i32, release as i32));
        pad.full.insert(t, full);
        let analog =
            mapping.is_none_or(|m| m.action == Action::Default && m.behaviour == Behaviour::Normal);
        if analog {
            pad.analog.insert(t);
        }
    }
    // Every input without a mapping sends its Default on the virtual pad.
    for &code in &node.keys {
        if let std::collections::btree_map::Entry::Vacant(e) =
            plan.bindings.entry(InputKey::key(code))
        {
            let input = format!("{role}/{}", Code::new(EventType::Key, code));
            if let Out::Keys(k) = pad_default(def, &input, Code::new(EventType::Key, code), None) {
                e.insert(normal(k));
            }
        }
    }
    for axis in [ABS_HAT0X, ABS_HAT0Y] {
        if !node.axes.contains_key(&axis) {
            continue;
        }
        for sign in [Sign::Minus, Sign::Plus] {
            let key = InputKey {
                code: Code::new(EventType::Abs, axis),
                sign: Some(sign),
            };
            if let (false, Out::Keys(k)) = (
                plan.bindings.contains_key(&key),
                pad_default(def, "", key.code, Some(sign)),
            ) {
                plan.bindings.insert(key, normal(k));
            }
        }
    }
    plan.grab = true;
    plan.pad = Some(pad);
}

/// A virtual pad identity's full trigger values, by axis (`ABS_Z`, `ABS_RZ`).
pub fn pad_full(identity: &str) -> BTreeMap<u16, i32> {
    let Some(identity) = shipped_virtual_pad(identity) else {
        return BTreeMap::new();
    };
    [ABS_Z, ABS_RZ]
        .into_iter()
        .filter_map(|t| {
            let name = Code::new(EventType::Abs, t).to_string();
            Some((t, identity.axes.get(&name)?.max))
        })
        .collect()
}

fn normal(keys: Vec<u16>) -> Binding {
    Binding {
        out: Out::Keys(keys),
        behaviour: Behaviour::Normal,
        interval: Millis::Fixed(100),
    }
}

/// Whether the node can send this input; a changed mapping grabs every node of the role that
/// can (`SPEC.md` §4.2).
fn sends(node: &NodeInfo, key: InputKey) -> bool {
    match key.code.ty {
        EventType::Key => node.keys.contains(&key.code.code),
        EventType::Rel => node.rel.contains(&key.code.code),
        EventType::Abs => node.axes.contains_key(&key.code.code),
        _ => false,
    }
}

/// The engine binding of a changed mapping; `None` when it isn't one: *Default* with *Normal*,
/// or a mapping whose target is missing, which acts as that (`SPEC.md` §5.2 Profiles and
/// state). Vendor inputs (G-keys) and controller inputs come with ROADMAP M2.
fn binding(
    config: &Config,
    device: &DeviceInfo,
    input: &InputId,
    mapping: &Mapping,
    controller1: Option<DeviceId>,
) -> Option<(InputKey, Binding)> {
    let code = match input.evdev_code() {
        Some(c) => c,
        None => {
            let def = device.definition.as_deref()?;
            Code::new(
                EventType::Key,
                vendor_code(def, input.role(), input.code_name())?,
            )
        }
    };
    let key = match (code.ty, input.sign()) {
        (EventType::Key, None) => InputKey::key(code.code),
        (EventType::Rel, Some(s)) if code.code == REL_WHEEL || code.code == REL_HWHEEL => {
            InputKey::wheel(code.code, s)
        }
        // A pad's d-pad directions and triggers (`SPEC.md` §5.2 Controllers).
        (EventType::Abs, sign) => InputKey { code, sign },
        _ => return None,
    };
    let pad_input = code.ty == EventType::Abs
        || (code.ty == EventType::Key
            && device
                .nodes
                .iter()
                .any(|n| is_pad(n) && n.keys.contains(&code.code)));
    let out = match &mapping.action {
        Action::Default if pad_input => pad_default(
            device.definition.as_deref(),
            &input.to_string(),
            code,
            input.sign(),
        ),
        Action::Default => default_out(device.definition.as_deref(), input, code),
        Action::Disabled => Out::Nothing,
        Action::Key(keys) => Out::Keys(keys.iter().map(|c| c.code).collect()),
        Action::MouseButton(b) => Out::Keys(vec![b.code]),
        Action::Wheel(d) => Out::Wheel(*d),
        // A pad's own buttons send to its own virtual pad; keyboard and mouse buttons to
        // Controller 1, the oldest virtual pad (`SPEC.md` §5.2 Controllers).
        Action::Controller(b) if device.nodes.iter().any(is_pad) => {
            pad_default(None, "", b.code, b.sign)
        }
        Action::Controller(b) => match (controller1, pad_default(None, "", b.code, b.sign)) {
            (Some(t), Out::Keys(k)) => Out::Pad(t, k),
            _ => Out::Nothing,
        },
        // Only a mouse with DPI in its definition has stages (`SPEC.md` §5.1 DPI).
        Action::Dpi(_) if device.definition.as_ref().is_none_or(|d| d.dpi.is_none()) => {
            Out::Nothing
        }
        Action::Dpi(DpiAction::Hold(n)) => Out::DpiHold(*n),
        Action::Dpi(a) => Out::Switch(Switch::Dpi(a.clone())),
        // A missing macro acts as Default (`SPEC.md` §5.2 Profiles and state). Controller steps
        // from a keyboard or mouse go to Controller 1; a pad's to its own virtual pad, which
        // the engine knows.
        Action::Macro(id) => {
            if !config.macros.contains_key(id) {
                return None;
            }
            Out::Macro {
                id: id.clone(),
                pad: if device.nodes.iter().any(is_pad) {
                    None
                } else {
                    controller1
                },
            }
        }
        Action::Profile(a) => Out::Switch(Switch::Profile(profile_action(config, a)?)),
        Action::Preset(a) => Out::Switch(Switch::Preset {
            slot: device.slot.clone(),
            action: preset_action(config, &device.slot, a)?,
        }),
    };
    // *Default* whose default is "nothing" allows only Normal (`SPEC.md` §5.2 Behaviours).
    let behaviour = if mapping.action == Action::Default && out == Out::Nothing {
        Behaviour::Normal
    } else {
        mapping.behaviour
    };
    if mapping.action == Action::Default && behaviour == Behaviour::Normal {
        return None;
    }
    Some((
        key,
        Binding {
            out,
            behaviour,
            interval: mapping.interval(),
        },
    ))
}

/// What the input sends with No preset: its own code, or what its definition says it emits.
fn default_out(def: Option<&Definition>, input: &InputId, code: Code) -> Out {
    let id = input.to_string();
    let emits = def
        .and_then(|d| d.inputs.iter().find(|i| i.id == id))
        .and_then(|i| i.emits.as_ref());
    match emits {
        None if code.ty == EventType::Key && code.code < VENDOR_CODE => Out::Keys(vec![code.code]),
        None => Out::Nothing,
        Some(codes) => {
            let keys: Vec<u16> = codes
                .iter()
                .filter_map(|c| Code::from_name(c))
                .filter(|c| c.ty == EventType::Key)
                .map(|c| c.code)
                .collect();
            if keys.is_empty() {
                Out::Nothing
            } else {
                Out::Keys(keys)
            }
        }
    }
}

/// Drops missing targets; `None` when nothing is left to switch to.
fn profile_action(config: &Config, a: &ProfileAction) -> Option<ProfileAction> {
    match a {
        ProfileAction::Fixed(id) => config.profiles.contains_key(id).then(|| a.clone()),
        ProfileAction::Next | ProfileAction::Previous => Some(a.clone()),
        ProfileAction::Cycle(list) => {
            let list: Vec<String> = list
                .iter()
                .filter(|id| config.profiles.contains_key(*id))
                .cloned()
                .collect();
            (!list.is_empty()).then_some(ProfileAction::Cycle(list))
        }
    }
}

fn preset_action(config: &Config, slot: &SlotRef, a: &PresetAction) -> Option<PresetAction> {
    let exists = |t: &PresetTarget| match t {
        PresetTarget::Preset(id) => config.preset(&slot.type_id, id).is_some(),
        _ => true,
    };
    match a {
        PresetAction::Fixed(t) => exists(t).then(|| a.clone()),
        PresetAction::Cycle(list) => {
            let list: Vec<PresetTarget> = list.iter().filter(|t| exists(t)).cloned().collect();
            (!list.is_empty()).then_some(PresetAction::Cycle(list))
        }
    }
}

/// The profile a profile action goes to from `active`, in list order for next and previous
/// (`SPEC.md` §5.2 Profiles and state).
pub fn profile_target(config: &Config, active: Option<&str>, a: &ProfileAction) -> Option<String> {
    let step = |list: &[&str], by: isize| -> Option<String> {
        let n = list.len() as isize;
        if n == 0 {
            return None;
        }
        let i = match active.and_then(|a| list.iter().position(|x| *x == a)) {
            Some(i) => (i as isize + by).rem_euclid(n),
            None => 0,
        };
        Some(list[i as usize].to_owned())
    };
    match a {
        ProfileAction::Fixed(id) => Some(id.clone()),
        ProfileAction::Next => step(&config.profile_order(), 1),
        ProfileAction::Previous => step(&config.profile_order(), -1),
        ProfileAction::Cycle(list) => {
            let list: Vec<&str> = list.iter().map(String::as_str).collect();
            step(&list, 1)
        }
    }
}

/// The preset a preset action goes to from the slot's current one (both as [`effective`]).
pub fn preset_target(
    config: &Config,
    slot: &SlotRef,
    current: &PresetTarget,
    a: &PresetAction,
) -> PresetTarget {
    let eff = |t: &PresetTarget| effective(config, slot, t.clone());
    match a {
        PresetAction::Fixed(t) => eff(t),
        PresetAction::Cycle(list) => {
            let list: Vec<PresetTarget> = list.iter().map(eff).collect();
            match list.iter().position(|t| t == current) {
                Some(i) => list[(i + 1) % list.len()].clone(),
                None => list.first().cloned().unwrap_or(PresetTarget::NoPreset),
            }
        }
    }
}
