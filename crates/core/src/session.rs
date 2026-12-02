//! The session: the engine plus what it is configured with (the active profile, temporary
//! device presets, the panel in use per slot, the connected devices), and the switches buttons
//! make (`SPEC.md` §5.1 Profiles; §5.2 Profiles and state).
//!
//! The engine thread owns it, so a switch made from a button applies before the next event,
//! without a round trip through the control thread. Pure, like the engine.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use ic_model::config::Config;
use ic_model::ids::SlotRef;
use ic_model::mapping::PresetTarget;

use ic_codes::{Code, EventType};

use crate::dpi::Dpi;
use crate::engine::PAD_IDS;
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
    /// A mouse's own DPI (read when it connected, or kept across a restart in the session) and
    /// the DPI it's on now.
    DpiOwn {
        device: DeviceId,
        own: u32,
        current: u32,
    },
    /// After resume: the mice back on the DPI they had before suspend.
    Woke,
}

/// A virtual pad: the slot it belongs to, and the real pad driving it now (`None` while that
/// pad is asleep or unplugged: the virtual pad stays, silent).
#[derive(Clone, Debug, PartialEq, Eq)]
struct VirtualPad {
    id: DeviceId,
    /// `None`: made for keyboard and mouse output alone, until a pad takes it over.
    slot: Option<SlotRef>,
    device: Option<DeviceId>,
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
    /// Mice with DPI in their definition: their DPI and the preset it was started for.
    dpi: BTreeMap<DeviceId, (Dpi, Option<PresetTarget>)>,
    /// Virtual pads, in creation order: player order (`SPEC.md` §5.2 Controllers).
    pads: Vec<VirtualPad>,
    next_pad: DeviceId,
    /// The slots last reported as held by a kept virtual pad.
    held: Vec<SlotRef>,
    /// What was last reported as [`Output::Virtualised`].
    virtualised: (BTreeSet<String>, BTreeSet<DeviceId>),
    /// Controller 1 as last planned: when it changes, every device is planned again.
    controller1: Option<DeviceId>,
    /// Suspended (until [`Request::Woke`]), session inactive, exiting: every mouse on its own
    /// DPI (`SPEC.md` §5.1 DPI).
    asleep: bool,
    inactive: bool,
    exited: bool,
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
            dpi: BTreeMap::new(),
            pads: Vec::new(),
            next_pad: PAD_IDS,
            held: Vec::new(),
            virtualised: Default::default(),
            controller1: None,
            asleep: false,
            inactive: false,
            exited: false,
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
                    self.dpi.remove(&d);
                }
                // Every source stops: DPI holds end (`SPEC.md` §5.2 Presses, releases and grabs).
                match input {
                    Input::Suspend => self.asleep = true,
                    Input::Exit => self.exited = true,
                    Input::SessionActive(a) => self.inactive = !a,
                    _ => {}
                }
                if matches!(
                    input,
                    Input::Suspend
                        | Input::Exit
                        | Input::Pause
                        | Input::EmergencyStop
                        | Input::SessionActive(false)
                ) {
                    for (d, _) in self.dpi.values_mut() {
                        d.end_holds();
                    }
                }
                let proved = match input {
                    Input::Event {
                        node,
                        ty: EV_KEY,
                        code,
                        value: 1,
                    }
                    | Input::Observed {
                        node,
                        ty: EV_KEY,
                        code,
                        value: 1,
                    } => self.proved_variant(node, code),
                    _ => None,
                };
                let full_release = matches!(
                    input,
                    Input::Pause | Input::EmergencyStop | Input::SessionActive(false)
                );
                let back = matches!(input, Input::Resume | Input::SessionActive(true));
                let gone = match input {
                    Input::DeviceGone(d) => Some(d),
                    _ => None,
                };
                let mut out = self.engine.handle(input, now);
                if full_release {
                    // The engine destroyed every virtual pad; after resuming, only the connected
                    // pads the active profile needs get one again (`SPEC.md` §5.2 Controllers).
                    self.pads.clear();
                    if !self.held.is_empty() {
                        self.held.clear();
                        out.push(Output::PadsHeld(Vec::new()));
                    }
                    out.extend(self.apply(|_| true, now));
                } else if back {
                    out.extend(self.apply(|_| true, now));
                } else if let Some(d) = gone {
                    // Its virtual pad stays, silent, while the profile needs it.
                    for p in self.pads.iter_mut().filter(|p| p.device == Some(d)) {
                        p.device = None;
                        out.push(Output::PadAttached {
                            pad: p.id,
                            device: None,
                        });
                    }
                    out.extend(self.apply(|_| false, now));
                }
                if let Some((slot, variant)) = proved {
                    self.variants.insert(slot.clone(), variant.clone());
                    let ids = self.slot_devices(&slot);
                    out.extend(self.apply(|d| ids.contains(&d), now));
                    out.push(Output::VariantSelected { slot, variant });
                }
                out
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
            Request::DpiOwn {
                device,
                own,
                current,
            } => {
                if let Some((d, _)) = self.dpi.get_mut(&device) {
                    d.own = Some(own);
                    d.applied = Some(current);
                }
                Vec::new()
            }
            Request::Woke => {
                self.asleep = false;
                Vec::new()
            }
            Request::AddDevice { id, info } => {
                if info.definition.as_ref().is_some_and(|d| d.dpi.is_some()) {
                    self.dpi.insert(id, (Dpi::default(), None));
                }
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
                Output::DpiHold {
                    device,
                    node,
                    code,
                    stage,
                    on,
                } => {
                    let stages = self.dpi_stages(device);
                    if let Some((d, _)) = self.dpi.get_mut(&device) {
                        d.hold(node, code, stage, on, &stages);
                    }
                }
                o => done.push(o),
            }
        }
        self.sync_dpi(&mut done);
        self.sync_virtualised(&mut done);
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
            (EV_KEY, _) if n.vendor && (value == 0 || value == 1) => {
                let def = info.definition.as_deref()?;
                format!("{role}/{}", resolve::vendor_name(def, &role, code)?)
            }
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

    /// The slot and variant a key press proves, when it isn't the variant in use already.
    fn proved_variant(&self, node: NodeId, code: u16) -> Option<(SlotRef, String)> {
        let (info, n) = self
            .devices
            .values()
            .find_map(|d| d.nodes.iter().find(|n| n.id == node).map(|n| (d, n)))?;
        let def = info.definition.as_deref()?;
        let variant = resolve::variant_of_key(def, n.role.as_deref()?, code)?;
        let current = self
            .variants
            .get(&info.slot)
            .map(String::as_str)
            .or_else(|| def.default_variant(n.role.as_deref()?));
        (current != Some(variant.as_str())).then(|| (info.slot.clone(), variant))
    }

    /// The DPI stages of a device's slot (the automatic one when it has none).
    fn dpi_stages(&self, device: DeviceId) -> Vec<u32> {
        let configured = self
            .devices
            .get(&device)
            .and_then(|i| self.config.device_settings.get(&i.slot))
            .and_then(|s| s.dpi_stages.as_deref());
        self.dpi
            .get(&device)
            .map(|(d, _)| d.stages(configured))
            .unwrap_or_default()
    }

    /// Writes each mouse whose wanted DPI changed: its preset's and buttons' DPI while remapping
    /// is active, else its own. Values outside the definition's range and step are brought in.
    fn sync_dpi(&mut self, out: &mut Vec<Output>) {
        let active =
            self.engine.paused().is_none() && !self.inactive && !self.asleep && !self.exited;
        for (id, (d, _)) in &mut self.dpi {
            // Nothing is written before the mouse's own DPI is known: a write read back as its
            // own would be restored as such.
            if d.own.is_none() {
                continue;
            }
            let Some(mut wanted) = d.wanted(active) else {
                continue;
            };
            if Some(wanted) != d.own
                && let Some(r) = self
                    .devices
                    .get(id)
                    .and_then(|i| i.definition.as_ref()?.dpi.as_ref())
            {
                let step = r.step.max(1);
                wanted = wanted.clamp(r.min, r.max);
                wanted = r.min + (wanted - r.min + step / 2) / step * step;
                wanted = wanted.min(r.max);
            }
            if d.applied != Some(wanted) {
                d.applied = Some(wanted);
                out.push(Output::SetDpi {
                    device: *id,
                    dpi: wanted,
                });
            }
        }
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

    /// Which virtual pads exist and which real pad drives each (`SPEC.md` §5.2 Controllers,
    /// *When a virtual pad is needed*):
    /// - a connected pad whose slot needs one by rule (a), or whose type has a slot that does
    ///   (rule (b), co-op), gets its slot's virtual pad, made if there is none;
    /// - rule (c): while a keyboard or mouse sends to Controller 1 and no virtual pad exists,
    ///   the first connected pad is virtualised, or a virtual pad with no slot is made, which
    ///   the first pad that connects takes over;
    /// - a virtual pad no real pad drives goes when nothing needs it any more; a connected pad
    ///   keeps its virtual pad as pure pass-through.
    ///
    /// Nothing while remapping is off.
    fn sync_pads(&mut self, now: Duration) -> Vec<Output> {
        let mut out = Vec::new();
        if self.engine.paused().is_some() || self.inactive || self.exited {
            return out;
        }
        let pad_devices: Vec<(DeviceId, SlotRef)> = self
            .devices
            .iter()
            .filter(|(_, i)| resolve::has_pad(i))
            .map(|(id, i)| (*id, i.slot.clone()))
            .collect();
        let controller1 = self
            .devices
            .values()
            .any(|i| resolve::uses_controller1(&self.config, i, &self.preset_of(&i.slot)));
        let slots: BTreeSet<SlotRef> = pad_devices
            .iter()
            .map(|(_, s)| s.clone())
            .chain(self.pads.iter().filter_map(|p| p.slot.clone()))
            .collect();
        let mut a: BTreeSet<SlotRef> = slots
            .into_iter()
            .filter(|s| resolve::wants_pad(&self.config, s, &self.preset_of(s)))
            .collect();
        // Rule (c) with no virtual pad yet: the first connected pad, in player order.
        if controller1
            && self.pads.is_empty()
            && let Some((_, slot)) = pad_devices.first()
        {
            a.insert(slot.clone());
        }
        let types: BTreeSet<String> = a.iter().map(|s| s.type_id.clone()).collect();
        let first = self.pads.first().map(|p| p.id);
        let needed = |p: &VirtualPad| match &p.slot {
            Some(s) => {
                a.contains(s) || types.contains(&s.type_id) || (controller1 && Some(p.id) == first)
            }
            None => controller1,
        };
        let drop: Vec<DeviceId> = self
            .pads
            .iter()
            .filter(|p| p.device.is_none() && !needed(p))
            .map(|p| p.id)
            .collect();
        for id in drop {
            self.pads.retain(|p| p.id != id);
            out.extend(self.engine.handle(Input::DropPad(id), now));
        }
        for (device, slot) in pad_devices {
            if self.pads.iter().any(|p| p.device == Some(device)) {
                continue;
            }
            // Its own slot's virtual pad; else the one with no slot, which it takes over.
            let own = self
                .pads
                .iter()
                .position(|p| p.slot.as_ref() == Some(&slot));
            let slotless = self
                .pads
                .iter()
                .position(|p| p.slot.is_none() && p.device.is_none());
            if let Some(i) = own.or(slotless) {
                let p = &mut self.pads[i];
                p.slot = Some(slot);
                p.device = Some(device);
                out.push(Output::PadAttached {
                    pad: p.id,
                    device: Some(device),
                });
            } else if a.contains(&slot) || types.contains(&slot.type_id) {
                let id = self.next_pad;
                self.next_pad += 1;
                self.pads.push(VirtualPad {
                    id,
                    slot: Some(slot),
                    device: Some(device),
                });
                out.push(Output::PadAttached {
                    pad: id,
                    device: Some(device),
                });
            }
        }
        // Rule (c) with no pad connected: a virtual pad of its own, belonging to no slot.
        if controller1 && self.pads.is_empty() {
            let id = self.next_pad;
            self.next_pad += 1;
            self.pads.push(VirtualPad {
                id,
                slot: None,
                device: None,
            });
            out.push(Output::PadAttached {
                pad: id,
                device: None,
            });
            out.extend(self.engine.handle(Input::MakePad(id), now));
        }
        let held: Vec<SlotRef> = self
            .pads
            .iter()
            .filter(|p| p.device.is_none())
            .filter_map(|p| p.slot.clone())
            .collect();
        if held != self.held {
            self.held = held.clone();
            out.push(Output::PadsHeld(held));
        }
        out
    }

    /// Reports the types that have virtual pads and the pads driving one when they change, for
    /// the controller helper (`SPEC.md` §5.2 Ghost controller).
    fn sync_virtualised(&mut self, out: &mut Vec<Output>) {
        let now = (
            self.pads
                .iter()
                .filter_map(|p| Some(p.slot.as_ref()?.type_id.clone()))
                .collect(),
            self.pads.iter().filter_map(|p| p.device).collect(),
        );
        if now != self.virtualised {
            self.virtualised = now.clone();
            out.push(Output::Virtualised {
                types: now.0,
                devices: now.1,
            });
        }
    }

    /// The virtual pad a device drives, if it's virtualised.
    fn pad_of(&self, device: DeviceId) -> Option<DeviceId> {
        self.pads
            .iter()
            .find(|p| p.device == Some(device))
            .map(|p| p.id)
    }

    /// Gives the matching devices' nodes their plans.
    fn apply(&mut self, which: impl Fn(DeviceId) -> bool, now: Duration) -> Vec<Output> {
        let mut out = self.sync_pads(now);
        // A new Controller 1: keyboards and mice sending to it are planned again.
        let controller1 = self.pads.first().map(|p| p.id);
        let all = controller1 != self.controller1;
        self.controller1 = controller1;
        let ids: Vec<DeviceId> = self
            .devices
            .keys()
            .copied()
            .filter(|d| all || which(*d))
            .collect();
        for id in ids {
            let info = &self.devices[&id];
            let preset = self.preset_of(&info.slot);
            let variant = self.variants.get(&info.slot).map(String::as_str);
            // The preset's starting stage when it becomes active (`SPEC.md` §5.1 DPI).
            let start = match &preset {
                PresetTarget::Preset(p) => self
                    .config
                    .preset(&info.slot.type_id, p)
                    .and_then(|p| p.start_dpi_stage),
                _ => None,
            };
            let stages = self.dpi_stages(id);
            if let Some((d, started)) = self.dpi.get_mut(&id) {
                d.stages_changed(&stages);
                if started.as_ref() != Some(&preset) {
                    d.start(&stages, start);
                    *started = Some(preset.clone());
                }
            }
            let info = &self.devices[&id];
            let pad = self.pad_of(id);
            for (node, plan) in
                resolve::plans(&self.config, info, &preset, variant, pad, controller1)
            {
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
        // Selecting a profile ends a DPI set by a button, even with the same preset.
        for (_, started) in self.dpi.values_mut() {
            *started = None;
        }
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
            Switch::Dpi(action) => {
                let stages = self.dpi_stages(device);
                let Some(slot) = self.devices.get(&device).map(|i| i.slot.clone()) else {
                    return Vec::new();
                };
                match self
                    .dpi
                    .get_mut(&device)
                    .and_then(|(d, _)| d.act(&action, &stages))
                {
                    Some((dpi, stage)) => vec![Output::DpiChanged { slot, dpi, stage }],
                    None => Vec::new(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
