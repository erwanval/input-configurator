//! The session: the engine plus what it is configured with (the active profile, temporary
//! device presets, the panel in use per slot, the connected devices), and the switches buttons
//! make (`SPEC.md` §5.1 Profiles; §5.2 Profiles and state).
//!
//! The engine thread owns it, so a switch made from a button applies before the next event,
//! without a round trip through the control thread. Pure, like the engine.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use ic_model::config::Config;
use ic_model::ids::SlotRef;
use ic_model::mapping::PresetTarget;

use ic_codes::{Code, EventType};

use crate::engine::{
    DeviceId, EV_KEY, EV_REL, Engine, Input, NodeId, Output, PauseReason, REL_HWHEEL, REL_WHEEL,
    Stream, Switch,
};
use crate::resolve::{self, DeviceInfo};

#[derive(Debug)]
pub enum Request {
    /// Events, pause, resume, the emergency stop, timers, grab results.
    Engine(Input),
    /// A device connected and filled its slot (`SPEC.md` §5.2 Hotplug).
    AddDevice { id: DeviceId, info: DeviceInfo },
    /// The configuration was loaded or changed: the mapping-change rules apply to what moved.
    Config(Arc<Config>),
    /// A profile chosen from the tray, the GUI or the CLI. Ends temporary presets, even when it
    /// is the active one; while paused, it applies on resume.
    SelectProfile(String),
    /// The Naga's panel in use changed (swap report, a key above 7, the GUI).
    SetVariant { slot: SlotRef, variant: String },
    /// A preset chosen in the GUI's Preset menu ends the slot's temporary preset (`SPEC.md`
    /// §5.2 Profiles and state); the profile file itself comes with the next `Config`.
    EndTemporary(SlotRef),
    /// Turn the keystroke streams on or off (a GUI subscribed or went away).
    Streams { inputs: bool, outputs: bool },
}

#[derive(Debug)]
pub struct Session {
    engine: Engine,
    config: Arc<Config>,
    active: Option<String>,
    /// Device presets switched from a button, for this session only.
    temporary: BTreeMap<SlotRef, PresetTarget>,
    variants: BTreeMap<SlotRef, String>,
    devices: BTreeMap<DeviceId, DeviceInfo>,
    stream_inputs: bool,
    stream_outputs: bool,
}

impl Session {
    /// `active` is the profile to start on; `variants` the panels in use from the state file.
    pub fn new(
        engine: Engine,
        config: Arc<Config>,
        active: Option<String>,
        variants: BTreeMap<SlotRef, String>,
    ) -> Session {
        Session {
            engine,
            config,
            active,
            temporary: BTreeMap::new(),
            variants,
            devices: BTreeMap::new(),
            stream_inputs: false,
            stream_outputs: false,
        }
    }

    pub fn paused(&self) -> Option<PauseReason> {
        self.engine.paused()
    }

    pub fn grabbed(&self) -> usize {
        self.engine.grabbed()
    }

    pub fn next_deadline(&self) -> Option<Duration> {
        self.engine.next_deadline()
    }

    pub fn active_profile(&self) -> Option<&str> {
        self.active.as_deref()
    }

    /// The slot's temporary preset, if a button switched it.
    pub fn temporary(&self, slot: &SlotRef) -> Option<&PresetTarget> {
        self.temporary.get(slot)
    }

    pub fn handle(&mut self, request: Request, now: Duration) -> Vec<Output> {
        let mut streamed = Vec::new();
        let out = match request {
            Request::Engine(input) => {
                if self.stream_inputs
                    && let Input::Event {
                        node,
                        ty,
                        code,
                        value,
                    }
                    | Input::Observed {
                        node,
                        ty,
                        code,
                        value,
                    } = input
                    && let Some(s) = self.input_stream(node, ty, code, value)
                {
                    streamed.push(Output::Stream(s));
                }
                if let Input::DeviceGone(d) = input {
                    self.devices.remove(&d);
                }
                self.engine.handle(input, now)
            }
            Request::EndTemporary(slot) => {
                if self.temporary.remove(&slot).is_some() {
                    let ids = self.slot_devices(&slot);
                    self.apply(|d| ids.contains(&d), now)
                } else {
                    Vec::new()
                }
            }
            Request::Streams { inputs, outputs } => {
                self.stream_inputs = inputs;
                self.stream_outputs = outputs;
                Vec::new()
            }
            Request::AddDevice { id, info } => {
                self.devices.insert(id, info);
                self.apply(|d| d == id, now)
            }
            Request::Config(config) => {
                self.config = config;
                // A temporary preset that no longer exists ends (`SPEC.md` §5.2).
                let c = &self.config;
                self.temporary.retain(|slot, t| match t {
                    PresetTarget::Preset(id) => c.preset(&slot.type_id, id).is_some(),
                    _ => true,
                });
                self.apply(|_| true, now)
            }
            Request::SelectProfile(id) => self.select(id, false, now),
            Request::SetVariant { slot, variant } => {
                self.variants.insert(slot.clone(), variant);
                let ids = self.slot_devices(&slot);
                self.apply(|d| ids.contains(&d), now)
            }
        };
        // Switches fired by buttons are performed here, in place.
        let mut done = streamed;
        for o in out {
            match o {
                Output::Switch { device, switch } => done.extend(self.switch(device, switch, now)),
                o => done.push(o),
            }
        }
        if self.stream_outputs {
            let outputs: Vec<Output> = done
                .iter()
                .filter_map(|o| self.output_stream(o))
                .map(Output::Stream)
                .collect();
            done.extend(outputs);
        }
        done
    }

    /// A physical key, button or wheel step as an input id of its slot (wheel steps from
    /// `REL_WHEEL` / `REL_HWHEEL`, one per notch). Pointer motion isn't streamed.
    fn input_stream(&self, node: NodeId, ty: u16, code: u16, value: i32) -> Option<Stream> {
        let (info, n) = self
            .devices
            .values()
            .find_map(|d| d.nodes.iter().find(|n| n.id == node).map(|n| (d, n)))?;
        let role = n.role.as_deref()?;
        let role = resolve::input_role(
            info.definition.as_deref(),
            role,
            self.variants.get(&info.slot).map(String::as_str),
        );
        let input = match (ty, code) {
            (EV_KEY, _) if value == 0 || value == 1 => {
                format!("{role}/{}", Code::new(EventType::Key, code))
            }
            (EV_REL, REL_WHEEL | REL_HWHEEL) if value != 0 => {
                let sign = if value > 0 { '+' } else { '-' };
                format!("{role}/{}{sign}", Code::new(EventType::Rel, code))
            }
            _ => return None,
        };
        Some(Stream::Input {
            slot: info.slot.clone(),
            input,
            value: if ty == EV_REL { value.abs() } else { value },
        })
    }

    /// What a virtual device sent: keys, buttons and wheel notches.
    fn output_stream(&self, o: &Output) -> Option<Stream> {
        let Output::Emit {
            device,
            ty,
            code,
            value,
        } = *o
        else {
            return None;
        };
        let code = match (ty, code) {
            (EV_KEY, c) => Code::new(EventType::Key, c),
            (EV_REL, c @ (REL_WHEEL | REL_HWHEEL)) => Code::new(EventType::Rel, c),
            _ => return None,
        };
        let slot = self.devices.get(&device)?.slot.clone();
        Some(Stream::Output { slot, code, value })
    }

    fn slot_devices(&self, slot: &SlotRef) -> Vec<DeviceId> {
        self.devices
            .iter()
            .filter(|(_, d)| d.slot == *slot)
            .map(|(id, _)| *id)
            .collect()
    }

    /// What the slot is on now: its temporary preset, else the active profile's entry.
    pub fn preset_of(&self, slot: &SlotRef) -> PresetTarget {
        let chosen = match self.temporary.get(slot) {
            Some(t) => t.clone(),
            None => resolve::chosen(
                self.active
                    .as_ref()
                    .and_then(|a| self.config.profiles.get(a))
                    .and_then(|p| p.entries.get(slot)),
            ),
        };
        resolve::effective(&self.config, slot, chosen)
    }

    /// Gives the matching devices' nodes their plans.
    fn apply(&mut self, which: impl Fn(DeviceId) -> bool, now: Duration) -> Vec<Output> {
        let mut out = Vec::new();
        let ids: Vec<DeviceId> = self.devices.keys().copied().filter(|d| which(*d)).collect();
        for id in ids {
            let info = &self.devices[&id];
            let preset = self.preset_of(&info.slot);
            let variant = self.variants.get(&info.slot).map(String::as_str);
            for (node, plan) in resolve::plans(&self.config, info, &preset, variant) {
                out.extend(self.engine.handle(
                    Input::Node {
                        node,
                        device: id,
                        plan,
                    },
                    now,
                ));
            }
        }
        out
    }

    /// Selecting a profile stops every macro and repeat and releases every toggle, on every
    /// device, then applies it (`SPEC.md` §5.2 Profiles and state).
    fn select(&mut self, id: String, by_button: bool, now: Duration) -> Vec<Output> {
        let mut out = Vec::new();
        self.engine.stop_sources(None, &mut out);
        self.active = Some(id.clone());
        self.temporary.clear();
        out.extend(self.apply(|_| true, now));
        out.push(Output::ProfileSelected { id, by_button });
        out
    }

    fn switch(&mut self, device: DeviceId, switch: Switch, now: Duration) -> Vec<Output> {
        match switch {
            Switch::Profile(a) => {
                match resolve::profile_target(&self.config, self.active.as_deref(), &a) {
                    Some(id) => self.select(id, true, now),
                    None => Vec::new(),
                }
            }
            Switch::Preset { slot, action } => {
                let current = self.preset_of(&slot);
                let target = resolve::preset_target(&self.config, &slot, &current, &action);
                let mut out = Vec::new();
                // Only what this device's inputs started stops.
                self.engine.stop_sources(Some(device), &mut out);
                self.temporary.insert(slot.clone(), target.clone());
                let ids = self.slot_devices(&slot);
                out.extend(self.apply(|d| ids.contains(&d), now));
                out.push(Output::PresetSwitched {
                    slot,
                    preset: target,
                });
                out
            }
        }
    }
}

#[cfg(test)]
mod tests;
