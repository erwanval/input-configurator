//! From configuration to per-node plans: which preset a slot is on, which mappings apply to
//! which node, what each one sends, and the grab policy (`SPEC.md` §5.1 Profiles; §5.2 Default
//! action, Presses releases and grabs, Profiles and state, Naga side panels).
//!
//! Pure functions of the configuration and the device; the [`crate::session::Session`] calls
//! them whenever something they read changes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ic_codes::{Code, EventType, InputId};
use ic_definitions::Definition;
use ic_model::config::Config;
use ic_model::ids::SlotRef;
use ic_model::mapping::{Action, Behaviour, Mapping, PresetAction, PresetTarget, ProfileAction};
use ic_model::profile::Entry;

use crate::engine::{
    Binding, InputKey, NodeId, NodePlan, Out, REL_HWHEEL, REL_HWHEEL_HI_RES, REL_WHEEL,
    REL_WHEEL_HI_RES, Switch,
};

/// A connected device, as the session needs it.
#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub slot: SlotRef,
    /// The shipped definition; `None` for a generic type (roles as they are, each input's
    /// default is its own code).
    pub definition: Option<Arc<Definition>>,
    pub nodes: Vec<NodeInfo>,
}

/// One of its evdev nodes.
#[derive(Clone, Debug, Default)]
pub struct NodeInfo {
    pub id: NodeId,
    /// `None`: not part of the definition's inputs, never grabbed (ADR 0018).
    pub role: Option<String>,
    /// The key and button codes it can send.
    pub keys: BTreeSet<u16>,
    /// The relative axes it can send.
    pub rel: BTreeSet<u16>,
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

/// One plan per node of the device, for the given preset.
pub fn plans(
    config: &Config,
    device: &DeviceInfo,
    preset: &PresetTarget,
    variant: Option<&str>,
) -> Vec<(NodeId, NodePlan)> {
    let slot = &device.slot;
    let mut merged: BTreeMap<&InputId, &Mapping> = BTreeMap::new();
    // An unreadable device-settings file leaves the device native (`SPEC.md` §5.2 Emergency
    // stop and failures).
    if !config.broken_device_settings.contains(slot) {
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
                    if let Some((key, b)) = binding(config, device, input, mapping)
                        && sends(node, key)
                    {
                        plan.bindings.insert(key, b);
                    }
                }
            }
            // Grab policy: only a node with a changed mapping is grabbed (`SPEC.md` §5.2).
            plan.grab = !plan.bindings.is_empty();
            (node.id, plan)
        })
        .collect()
}

/// Whether the node can send this input; a changed mapping grabs every node of the role that
/// can (`SPEC.md` §4.2).
fn sends(node: &NodeInfo, key: InputKey) -> bool {
    match key.code.ty {
        EventType::Key => node.keys.contains(&key.code.code),
        EventType::Rel => node.rel.contains(&key.code.code),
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
) -> Option<(InputKey, Binding)> {
    let code = input.evdev_code()?;
    let key = match (code.ty, input.sign()) {
        (EventType::Key, None) => InputKey::key(code.code),
        (EventType::Rel, Some(s)) if code.code == REL_WHEEL || code.code == REL_HWHEEL => {
            InputKey::wheel(code.code, s)
        }
        _ => return None,
    };
    let out = match &mapping.action {
        Action::Default => default_out(device.definition.as_deref(), input, code),
        Action::Disabled => Out::Nothing,
        Action::Key(keys) => Out::Keys(keys.iter().map(|c| c.code).collect()),
        Action::MouseButton(b) => Out::Keys(vec![b.code]),
        Action::Wheel(d) => Out::Wheel(*d),
        // A changed mapping (it grabs), with no output until ROADMAP M2 (virtual pads, DPI).
        Action::Controller(_) | Action::Dpi(_) => Out::Nothing,
        // Runs in ROADMAP M3; a missing macro acts as Default.
        Action::Macro(id) => {
            if !config.macros.contains(id) {
                return None;
            }
            Out::Nothing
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
        None if code.ty == EventType::Key => Out::Keys(vec![code.code]),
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
