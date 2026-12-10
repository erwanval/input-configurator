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
use ic_model::forget::Forget;
use ic_model::ids::SlotRef;
use ic_model::mapping::PresetTarget;

use ic_codes::{Code, EventType};

use crate::dpi::Dpi;
use crate::engine::{ABS_HAT0X, ABS_HAT0Y, ABS_POINTER, EV_ABS, PAD_IDS, PAD_UP, is_pad_output};
use crate::engine::{
    DeviceId, EV_KEY, EV_REL, Engine, Input, NodeId, Output, PauseReason, REL_HWHEEL, REL_WHEEL,
    Stream, Switch,
};
use ic_codes::Sign;
use ic_model::mapping::{PadButton, WheelDirection};
use ic_model::settings::QuickRecord;

const BTN_SOUTH: u16 = 0x130;
const REL_X: u16 = 0x00;
const REL_Y: u16 = 0x01;
const ABS_Z: u16 = 0x02;
const ABS_RZ: u16 = 0x05;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
use crate::recorder::{self, Captured, Recorder};
use crate::resolve::{self, DeviceInfo};

/// A keyboard key rather than a mouse, joystick, pad or tablet button (`BTN_*`).
fn is_keyboard_key(code: u16) -> bool {
    code != 0
        && !(0x100..=0x15f).contains(&code)
        && !(0x220..=0x223).contains(&code)
        && !(0x2c0..=0x2e7).contains(&code)
}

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
    /// Start recording a macro (`SPEC.md` §5.1 Macros): what reaches the desktop from now on.
    /// `id` tells recordings apart; `ignore_focused`: events are dropped while the GUI window
    /// has focus (the GUI recorder's option).
    RecordStart {
        id: u64,
        options: recorder::Options,
        ignore_focused: bool,
    },
    /// The GUI window gained or lost focus.
    RecordFocus(bool),
    /// The cursor position of a recorded mouse press ([`Output::RecordCursor`]).
    RecordPosition {
        id: u64,
        index: usize,
        x: i32,
        y: i32,
    },
    /// Stop recording: [`Output::RecordingEnded`] carries the steps.
    RecordStop { trim: recorder::Trim },
    /// A key field starts listening (`SPEC.md` §5.2 Keys and keyboard layout): every keyboard
    /// node without pointer axes is grabbed for capture, those with pointer axes only read.
    StartCapture,
    /// The field stops listening; `at_once` when the GUI went away (see
    /// [`Input::StopCapture`]).
    StopCapture { at_once: bool },
    /// *Forget this slot* (`SPEC.md` §4.2), or its undo, with the configuration that goes with
    /// it, applied together so no virtual pad is planned against half-moved slots. Forgetting
    /// destroys the slot's kept virtual pad and moves the kept virtual pads, panels in use and
    /// temporary presets of the slots above it; the undo moves them back and puts the slot's
    /// panel in use (`variant`) back. A destroyed virtual pad isn't made again.
    Forget {
        forget: Forget,
        undo: bool,
        variant: Option<String>,
        config: Arc<Config>,
    },
    /// *Release this controller* (`SPEC.md` §4.2): the slot's kept virtual pad is destroyed.
    ReleasePad(SlotRef),
    /// The GUI puts a mouse on one of its DPI stages, as a *Set DPI stage* button would
    /// (`SPEC.md` §5.1 DPI).
    DpiStage { slot: SlotRef, stage: u32 },
    /// The GUI makes a preset the slot's temporary preset, as a *this device's preset → X*
    /// button would (`SPEC.md` §5.1 Profiles: a copy of a shared temporary preset).
    TemporaryPreset {
        slot: SlotRef,
        target: ic_model::mapping::PresetTarget,
    },
}

/// A recording under way.
#[derive(Debug)]
struct Recording {
    id: u64,
    recorder: Recorder,
    ignore_focused: bool,
    focused: bool,
    /// Pad hat values and triggers past half their travel, by source and axis.
    hats: BTreeMap<(bool, u32, u16), i32>,
    triggers: BTreeSet<(bool, u32, u16)>,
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
    recording: Option<Recording>,
    /// Keys physically down per device, for the quick-record combination.
    physical: BTreeMap<DeviceId, BTreeSet<u16>>,
    /// Grabbed keys whose press was the quick-record shortcut: their release is swallowed too.
    swallowed: BTreeSet<(NodeId, u16)>,
    /// The keys each node must pass on even when it isn't grabbed, as last reported.
    quick_keys: BTreeMap<NodeId, BTreeSet<u16>>,
    /// Keyboard nodes with pointer axes: key capture only reads them, so their keys reach
    /// the desktop too (`SPEC.md` §5.2 Keys and keyboard layout).
    capture_read: BTreeSet<NodeId>,
}

impl Session {
    /// `active` is the profile to start on; `variants` the panels in use from the state file.
    pub fn new(
        engine: Engine,
        config: Arc<Config>,
        active: Option<String>,
        variants: BTreeMap<SlotRef, String>,
    ) -> Session {
        let mut engine = engine;
        engine.set_macros(config.macros.clone());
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
            recording: None,
            physical: BTreeMap::new(),
            swallowed: BTreeSet::new(),
            quick_keys: BTreeMap::new(),
            capture_read: BTreeSet::new(),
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
        // The quick-record shortcut, on the physical keys: its last key goes no further on a
        // grabbed keyboard (`SPEC.md` §5.1 Macros). A key press that goes to key capture is
        // nothing else.
        if let Request::Engine(input) = &request
            && !self.to_capture(input)
            && self.quick_record(input, &mut streamed)
        {
            self.sync_quick_keys(&mut streamed);
            return streamed;
        }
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
                // Key capture on a node it only reads: its keys go to the GUI, and reach the
                // desktop too. Mouse buttons aren't keys.
                if !self.stream_inputs
                    && let Input::Observed {
                        node,
                        ty: EV_KEY,
                        code,
                        value: value @ (0 | 1),
                    } = input
                    && self.engine.listening()
                    && self.capture_read.contains(&node)
                    && is_keyboard_key(code)
                    && let Some(s) = self.input_stream(node, EV_KEY, code, value)
                {
                    streamed.push(Output::Stream(s));
                }
                if let Input::Observed {
                    node,
                    ty,
                    code,
                    value,
                } = input
                {
                    self.record_raw(node, ty, code, value, now, &mut streamed);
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
                // Pause, the emergency stop and a clean exit end a recording, keeping what it
                // captured (`SPEC.md` §5.1 Macros, recording limits).
                if (full_release || matches!(input, Input::Exit))
                    && let Some(r) = self.recording.take()
                {
                    streamed.push(Output::RecordingEnded {
                        id: r.id,
                        steps: r.recorder.finish(&recorder::Trim::default()),
                    });
                }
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
            Request::RecordStart {
                id,
                options,
                ignore_focused,
            } => {
                self.recording = Some(Recording {
                    id,
                    recorder: Recorder::new(options),
                    ignore_focused,
                    focused: false,
                    hats: BTreeMap::new(),
                    triggers: BTreeSet::new(),
                });
                Vec::new()
            }
            Request::RecordFocus(focused) => {
                if let Some(r) = &mut self.recording {
                    r.focused = focused;
                }
                Vec::new()
            }
            Request::RecordPosition { id, index, x, y } => {
                if let Some(r) = &mut self.recording
                    && r.id == id
                {
                    r.recorder.position(index, x, y);
                }
                Vec::new()
            }
            Request::RecordStop { trim } => match self.recording.take() {
                Some(r) => vec![Output::RecordingEnded {
                    id: r.id,
                    steps: r.recorder.finish(&trim),
                }],
                None => Vec::new(),
            },
            Request::StartCapture => {
                let (grab, read) = self.capture_nodes();
                self.capture_read = read;
                self.engine.handle(Input::StartCapture(grab), now)
            }
            Request::StopCapture { at_once } => {
                self.engine.handle(Input::StopCapture { at_once }, now)
            }
            Request::AddDevice { id, info } => {
                if info.definition.as_ref().is_some_and(|d| d.dpi.is_some()) {
                    self.dpi.insert(id, (Dpi::default(), None));
                }
                self.devices.insert(id, info);
                self.apply(|d| d == id, now)
            }
            Request::Config(config) => {
                self.set_config(config);
                self.apply(|_| true, now)
            }
            Request::Forget {
                forget,
                undo,
                variant,
                config,
            } => {
                let mut out = Vec::new();
                if undo {
                    for p in &mut self.pads {
                        if let Some(s) = &p.slot {
                            p.slot = Some(forget.back(s));
                        }
                    }
                    forget.undo_on(&mut self.variants, variant);
                    forget.undo_on(&mut self.temporary, None);
                } else {
                    out.extend(self.drop_kept_pad(&forget.slot, now));
                    for p in &mut self.pads {
                        if let Some(s) = &p.slot {
                            p.slot = forget.forward(s).or(p.slot.take());
                        }
                    }
                    forget.apply_to(&mut self.variants);
                    forget.apply_to(&mut self.temporary);
                }
                self.set_config(config);
                out.extend(self.apply(|_| true, now));
                out
            }
            Request::ReleasePad(slot) => {
                let mut out = self.drop_kept_pad(&slot, now);
                out.extend(self.apply(|_| false, now));
                out
            }
            Request::SelectProfile(id) => self.select(id, false, now),
            Request::TemporaryPreset { slot, target } => {
                let ids = self.slot_devices(&slot);
                let action = ic_model::mapping::PresetAction::Fixed(target);
                match ids.first() {
                    Some(&d) => self.switch(d, Switch::Preset { slot, action }, now),
                    None => Vec::new(),
                }
            }
            Request::DpiStage { slot, stage } => {
                let action = ic_model::mapping::DpiAction::Set(stage);
                let ids = self.slot_devices(&slot);
                ids.into_iter()
                    .flat_map(|d| self.switch(d, Switch::Dpi(action.clone()), now))
                    .collect()
            }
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
                // Captured keys reach the GUI whether it subscribed or not (when it did, the
                // event was streamed already).
                Output::Captured { node, code, value } => {
                    if !self.stream_inputs
                        && let Some(s) = self.input_stream(node, EV_KEY, code, value)
                    {
                        done.push(Output::Stream(s));
                    }
                }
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
        self.sync_quick_keys(&mut done);
        if self.recording.is_some() {
            let emitted: Vec<(DeviceId, u16, u16, i32)> = done
                .iter()
                .filter_map(|o| match *o {
                    Output::Emit {
                        device,
                        ty,
                        code,
                        value,
                    } => Some((device, ty, code, value)),
                    _ => None,
                })
                .collect();
            let mut asks = Vec::new();
            for (device, ty, code, value) in emitted {
                self.record_emitted(device, ty, code, value, now, &mut asks);
            }
            done.extend(asks);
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

    /// Key capture's nodes (`SPEC.md` §5.2 Keys and keyboard layout): every keyboard node,
    /// i.e. one with keys rather than only buttons, that isn't a pad's or a vendor protocol's
    /// and has a role (a node without one is never grabbed, ADR 0018). Those without pointer
    /// axes are grabbed (the first set); those with them (the main node of some gaming mice)
    /// only read, so the pointer keeps working (the second).
    fn capture_nodes(&self) -> (BTreeSet<NodeId>, BTreeSet<NodeId>) {
        let (mut grab, mut read) = (BTreeSet::new(), BTreeSet::new());
        let nodes = self.devices.values().flat_map(|d| &d.nodes);
        for n in nodes.filter(|n| {
            !n.vendor
                && n.role.is_some()
                && !resolve::is_pad(n)
                && n.keys.iter().any(|&k| is_keyboard_key(k))
        }) {
            let pointer = n.rel.contains(&REL_X)
                || n.rel.contains(&REL_Y)
                || n.axes.contains_key(&ABS_X)
                || n.axes.contains_key(&ABS_Y);
            if pointer {
                read.insert(n.id);
            } else {
                grab.insert(n.id);
            }
        }
        (grab, read)
    }

    /// Whether this event is a key press that goes to key capture.
    fn to_capture(&self, input: &Input) -> bool {
        match *input {
            Input::Event {
                node,
                ty: EV_KEY,
                value,
                ..
            } => value != 0 && self.engine.captures(node),
            Input::Observed {
                node,
                ty: EV_KEY,
                value,
                ..
            } => value != 0 && self.engine.listening() && self.capture_read.contains(&node),
            _ => false,
        }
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

    /// The quick-record shortcut (`SPEC.md` §5.1 Macros): a key combination on the physical
    /// keys of one keyboard, modifiers first (either Ctrl, Shift, Alt or Meta; no other
    /// modifier held), or one device button on any slot of its type. Not while paused. Reports
    /// [`Output::QuickRecord`]; returns whether the event goes no further: the combination's
    /// last key, press, repeat and release, so neither the engine nor the recorder gets it (the
    /// shortcut isn't recorded). On a keyboard that isn't grabbed, the desktop still sees it
    /// from the device itself. A device button is swallowed by its plan instead, where its node
    /// is grabbed anyway.
    fn quick_record(&mut self, input: &Input, out: &mut Vec<Output>) -> bool {
        let (node, code, value) = match *input {
            Input::Event {
                node,
                ty: EV_KEY,
                code,
                value,
            }
            | Input::Observed {
                node,
                ty: EV_KEY,
                code,
                value,
            } => (node, code, value),
            _ => return false,
        };
        if value == 0 && self.swallowed.remove(&(node, code)) {
            if let Some(d) = self.device_of(node) {
                self.physical.entry(d).or_default().remove(&code);
            }
            return true;
        }
        if value != 0 && self.swallowed.contains(&(node, code)) {
            return true;
        }
        let Some(device) = self.device_of(node) else {
            return false;
        };
        let vendor = self
            .devices
            .get(&device)
            .is_some_and(|i| i.nodes.iter().any(|n| n.id == node && n.vendor));
        let down = self.physical.entry(device).or_default();
        match value {
            0 => {
                down.remove(&code);
                return false;
            }
            1 => {}
            _ => return false,
        }
        let held: Vec<u16> = down.iter().copied().collect();
        down.insert(code);
        if self.engine.paused().is_some() || self.inactive {
            return false;
        }
        match &self.config.settings.quick_record {
            Some(QuickRecord::Keys(keys)) if !vendor => {
                let Some((last, mods)) = keys.split_last() else {
                    return false;
                };
                if last.code != code || !modifiers_match(mods, &held) {
                    return false;
                }
                let trim: Vec<u16> = held
                    .into_iter()
                    .filter(|k| modifier(*k).is_some())
                    .collect();
                out.push(Output::QuickRecord { trim });
                self.swallowed.insert((node, code));
                true
            }
            Some(QuickRecord::Button { .. }) => {
                if self.quick_button(device, node) != Some(code) {
                    return false;
                }
                out.push(Output::QuickRecord { trim: Vec::new() });
                // Neither the engine nor the recorder gets it, press or release. On a node that
                // isn't grabbed, the desktop still sees it from the device itself.
                self.swallowed.insert((node, code));
                true
            }
            _ => false,
        }
    }

    /// The code of the quick-record device button on this node, if it's there.
    fn quick_button(&self, device: DeviceId, node: NodeId) -> Option<u16> {
        let Some(QuickRecord::Button { type_id, input }) = &self.config.settings.quick_record
        else {
            return None;
        };
        let info = self.devices.get(&device)?;
        if info.slot.type_id != *type_id {
            return None;
        }
        let n = info.nodes.iter().find(|n| n.id == node)?;
        if resolve::is_pad(n) {
            return None; // controller buttons can't be the shortcut
        }
        let role = resolve::input_role(
            info.definition.as_deref(),
            n.role.as_deref()?,
            self.variants.get(&info.slot).map(String::as_str),
        );
        if input.role() != role {
            return None;
        }
        let code = match input.evdev_code() {
            Some(c) if c.ty == EventType::Key => c.code,
            Some(_) => return None,
            None => resolve::vendor_code(info.definition.as_deref()?, &role, input.code_name())?,
        };
        n.keys.contains(&code).then_some(code)
    }

    fn device_of(&self, node: NodeId) -> Option<DeviceId> {
        self.devices
            .iter()
            .find(|(_, d)| d.nodes.iter().any(|n| n.id == node))
            .map(|(id, _)| *id)
    }

    /// The keys each node must pass on even when it isn't grabbed: the combination's keys on
    /// every keyboard node (both sides of its modifiers), and the device button on its own node.
    fn sync_quick_keys(&mut self, out: &mut Vec<Output>) {
        let mut want: BTreeMap<NodeId, BTreeSet<u16>> = BTreeMap::new();
        match &self.config.settings.quick_record {
            Some(QuickRecord::Keys(keys)) => {
                let mut codes = BTreeSet::new();
                for k in keys {
                    match modifier(k.code) {
                        Some(m) => codes.extend(MODIFIERS[m]),
                        None => {
                            codes.insert(k.code);
                        }
                    }
                }
                for info in self.devices.values() {
                    for n in info.nodes.iter().filter(|n| !n.vendor) {
                        let have: BTreeSet<u16> = codes.intersection(&n.keys).copied().collect();
                        if !have.is_empty() {
                            want.insert(n.id, have);
                        }
                    }
                }
            }
            Some(QuickRecord::Button { .. }) => {
                for (&d, info) in &self.devices {
                    for n in info.nodes.iter().filter(|n| !n.vendor) {
                        if let Some(code) = self.quick_button(d, n.id) {
                            want.insert(n.id, BTreeSet::from([code]));
                        }
                    }
                }
            }
            None => {}
        }
        let nodes: BTreeSet<NodeId> = want.keys().chain(self.quick_keys.keys()).copied().collect();
        for node in nodes {
            let codes = want.get(&node).cloned().unwrap_or_default();
            if self.quick_keys.get(&node).cloned().unwrap_or_default() != codes {
                out.push(Output::QuickKeys {
                    node,
                    codes: codes.clone(),
                });
            }
        }
        self.quick_keys = want;
    }

    /// A raw event of a node that isn't grabbed: it reaches the desktop as it is.
    fn record_raw(
        &mut self,
        node: NodeId,
        ty: u16,
        code: u16,
        value: i32,
        now: Duration,
        out: &mut Vec<Output>,
    ) {
        if self.recording.is_none() {
            return;
        }
        let Some(n) = self
            .devices
            .values()
            .find_map(|d| d.nodes.iter().find(|n| n.id == node))
        else {
            return;
        };
        if n.vendor {
            return; // a vendor protocol never reaches the desktop
        }
        let pad = n.keys.contains(&BTN_SOUTH) && !n.axes.is_empty();
        let range = n.axes.get(&code).copied();
        let src = (false, node);
        match ty {
            EV_KEY if pad && is_pad_output(code) => {
                self.record_pad_key(src, code, value, now, out);
            }
            EV_ABS if pad => self.record_pad_axis(src, code, value, range, now, out),
            _ => self.record_plain(ty, code, value, now, out),
        }
    }

    /// What a virtual device sent: it reaches the desktop, or a game for a virtual pad.
    fn record_emitted(
        &mut self,
        device: DeviceId,
        ty: u16,
        code: u16,
        value: i32,
        now: Duration,
        out: &mut Vec<Output>,
    ) {
        if device == ABS_POINTER {
            return;
        }
        if device >= PAD_IDS {
            let src = (true, device);
            match ty {
                EV_KEY => self.record_pad_key(src, code, value, now, out),
                EV_ABS => {
                    let full = resolve::pad_full("xbox360").get(&code).copied();
                    self.record_pad_axis(src, code, value, full.map(|f| (0, f)), now, out);
                }
                _ => {}
            }
            return;
        }
        self.record_plain(ty, code, value, now, out);
    }

    /// Keys, mouse buttons, motion and wheel notches.
    fn record_plain(
        &mut self,
        ty: u16,
        code: u16,
        value: i32,
        now: Duration,
        out: &mut Vec<Output>,
    ) {
        let ev = match (ty, code) {
            (EV_KEY, _) if value != 0 && value != 1 => return,
            (EV_KEY, 0x110..=0x117) => Captured::Button {
                code,
                down: value == 1,
            },
            (EV_KEY, c) if (1..0x100).contains(&c) || (0x160..0x2c0).contains(&c) => {
                Captured::Key {
                    code,
                    down: value == 1,
                }
            }
            (EV_REL, REL_X) => Captured::Motion { dx: value, dy: 0 },
            (EV_REL, REL_Y) => Captured::Motion { dx: 0, dy: value },
            (EV_REL, REL_WHEEL) if value != 0 => {
                let dir = if value > 0 {
                    WheelDirection::Up
                } else {
                    WheelDirection::Down
                };
                for _ in 0..value.unsigned_abs().min(100) {
                    self.feed(now, Captured::Wheel(dir), out);
                }
                return;
            }
            _ => return,
        };
        self.feed(now, ev, out);
    }

    fn record_pad_key(
        &mut self,
        _src: (bool, u32),
        code: u16,
        value: i32,
        now: Duration,
        out: &mut Vec<Output>,
    ) {
        if (value == 0 || value == 1) && is_pad_output(code) && code < PAD_UP {
            let button = PadButton {
                code: Code::new(EventType::Key, code),
                sign: None,
            };
            self.feed(
                now,
                Captured::Pad {
                    button,
                    down: value == 1,
                },
                out,
            );
        }
    }

    /// A pad's d-pad directions, and its triggers as buttons past half their travel.
    fn record_pad_axis(
        &mut self,
        src: (bool, u32),
        code: u16,
        value: i32,
        range: Option<(i32, i32)>,
        now: Duration,
        out: &mut Vec<Output>,
    ) {
        let Some(r) = &mut self.recording else {
            return;
        };
        let key = (src.0, src.1, code);
        let mut events = Vec::new();
        if code == ABS_HAT0X || code == ABS_HAT0Y {
            let new = value.signum();
            let old = r.hats.insert(key, new).unwrap_or(0);
            let dir = |v: i32| PadButton {
                code: Code::new(EventType::Abs, code),
                sign: Some(if v < 0 { Sign::Minus } else { Sign::Plus }),
            };
            if old != new && old != 0 {
                events.push(Captured::Pad {
                    button: dir(old),
                    down: false,
                });
            }
            if old != new && new != 0 {
                events.push(Captured::Pad {
                    button: dir(new),
                    down: true,
                });
            }
        } else if (code == ABS_Z || code == ABS_RZ)
            && let Some((min, max)) = range
        {
            let pressed = i64::from(value) * 2 >= i64::from(min) + i64::from(max);
            let was = r.triggers.contains(&key);
            if pressed != was {
                if pressed {
                    r.triggers.insert(key);
                } else {
                    r.triggers.remove(&key);
                }
                events.push(Captured::Pad {
                    button: PadButton {
                        code: Code::new(EventType::Abs, code),
                        sign: None,
                    },
                    down: pressed,
                });
            }
        }
        for e in events {
            self.feed(now, e, out);
        }
    }

    /// Records one event, unless the GUI window has focus and the recording ignores it; asks for
    /// the cursor position of a mouse press when needed.
    fn feed(&mut self, now: Duration, ev: Captured, out: &mut Vec<Output>) {
        let Some(r) = &mut self.recording else {
            return;
        };
        if r.ignore_focused && r.focused {
            return;
        }
        if let Some(index) = r.recorder.feed(now, ev) {
            out.push(Output::RecordCursor { id: r.id, index });
        }
    }

    fn slot_devices(&self, slot: &SlotRef) -> Vec<DeviceId> {
        self.devices
            .iter()
            .filter(|(_, d)| d.slot == *slot)
            .map(|(id, _)| *id)
            .collect()
    }

    /// A new configuration: what it means for the macros and temporary presets.
    fn set_config(&mut self, config: Arc<Config>) {
        self.config = config;
        self.engine.set_macros(self.config.macros.clone());
        // A temporary preset that no longer exists ends (`SPEC.md` §5.2).
        let c = &self.config;
        self.temporary.retain(|slot, t| match t {
            PresetTarget::Preset(id) => c.preset(&slot.type_id, id).is_some(),
            _ => true,
        });
    }

    /// Destroys a slot's virtual pad if it's kept while no real pad drives it (*Forget this
    /// slot*, *Release this controller*, `SPEC.md` §4.2). Games lose that controller.
    fn drop_kept_pad(&mut self, slot: &SlotRef, now: Duration) -> Vec<Output> {
        let Some(i) = self
            .pads
            .iter()
            .position(|p| p.slot.as_ref() == Some(slot) && p.device.is_none())
        else {
            return Vec::new();
        };
        let id = self.pads.remove(i).id;
        self.engine.handle(Input::DropPad(id), now)
    }

    /// The virtual pads in player order, with the slot each belongs to (`None`: made for
    /// keyboard and mouse output alone), for *Show all devices*.
    pub fn pad_slots(&self) -> Vec<(DeviceId, Option<SlotRef>)> {
        self.pads.iter().map(|p| (p.id, p.slot.clone())).collect()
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
            let full = resolve::pad_full("xbox360");
            out.extend(self.engine.handle(Input::MakePad { pad: id, full }, now));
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

/// Ctrl, Shift, Alt (AltGr included) and Meta, each with both sides.
const MODIFIERS: [[u16; 2]; 4] = [[29, 97], [42, 54], [56, 100], [125, 126]];

/// Which modifier a key is, if it is one.
fn modifier(code: u16) -> Option<usize> {
    MODIFIERS.iter().position(|m| m.contains(&code))
}

/// Whether the modifiers held are exactly the combination's, either side.
fn modifiers_match(mods: &[Code], held: &[u16]) -> bool {
    let want: BTreeSet<usize> = mods.iter().filter_map(|k| modifier(k.code)).collect();
    let have: BTreeSet<usize> = held.iter().filter_map(|k| modifier(*k)).collect();
    want == have
}

#[cfg(test)]
mod tests;
