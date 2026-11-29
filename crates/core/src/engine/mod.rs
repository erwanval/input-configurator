//! The engine: per-node mappings, behaviours, reference-counted outputs, pause, the emergency
//! stop and the full release (`SPEC.md` §5.2 Default action; Presses, releases and grabs;
//! Behaviours; Emergency stop and failures).
//!
//! Pure: inputs and the current time in, [`Output`]s out, in the order the engine thread must
//! perform them; [`Engine::next_deadline`] says when to call it again with [`Input::Tick`]
//! (ADR 0016). Time is a [`Duration`] from any monotonic origin.
//!
//! The engine applies a [`NodePlan`] per node: whether to grab it, and what each input does
//! there. Turning profiles and presets into plans is the resolver's job.

mod act;
mod outputs;
mod rng;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use ic_codes::{Code, EventType, Sign};
use ic_model::ids::SlotRef;
pub use ic_model::mapping::{Behaviour, PresetAction, PresetTarget, ProfileAction, WheelDirection};
pub use ic_model::millis::Millis;

use act::{Act, ActId, Kind};
use outputs::{NOTCH, Outputs};
use rng::Rng;

/// A physical device, numbered by the service.
pub type DeviceId = u32;
/// An open evdev node, numbered by the service.
pub type NodeId = u32;

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_REL: u16 = 2;
pub const SYN_REPORT: u16 = 0;
pub const SYN_DROPPED: u16 = 3;
pub const REL_HWHEEL: u16 = 0x06;
pub const REL_WHEEL: u16 = 0x08;
pub const REL_WHEEL_HI_RES: u16 = 0x0b;
pub const REL_HWHEEL_HI_RES: u16 = 0x0c;

/// Wheel steps mapped to a key never overlap: the next tap waits until 20 ms after the previous
/// one's release (`SPEC.md` §5.2 Behaviours).
const TAP_GAP: Duration = Duration::from_millis(20);

/// Why remapping is paused, for `status` and the notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseReason {
    /// *Pause remapping* (CLI, later the tray and the GUI).
    User,
    EmergencyStop,
    /// 3 abnormal exits within 5 minutes (`SPEC.md` §5.2).
    CrashLoop,
    /// The state file couldn't be read, so the service can't tell whether it was paused.
    UnreadableState,
    /// The state file says paused; the reason isn't kept.
    Saved,
    /// `settings.toml` couldn't be read at start: default settings, paused (`SPEC.md` §5.2).
    UnreadableSettings,
}

impl PauseReason {
    pub fn describe(self) -> &'static str {
        match self {
            PauseReason::User => "paused by the user",
            PauseReason::EmergencyStop => "paused by the emergency stop",
            PauseReason::CrashLoop => "paused after 3 abnormal exits within 5 minutes",
            PauseReason::UnreadableState => "paused: the state file couldn't be read",
            PauseReason::Saved => "paused (saved from an earlier session)",
            PauseReason::UnreadableSettings => "paused: the settings file couldn't be read",
        }
    }
}

/// An input on a node: a key or button, or one direction of a wheel (`REL_WHEEL` with a sign;
/// the hi-res code counts as the same input).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InputKey {
    pub code: Code,
    pub sign: Option<Sign>,
}

impl InputKey {
    pub fn key(code: u16) -> InputKey {
        InputKey {
            code: Code::new(EventType::Key, code),
            sign: None,
        }
    }

    /// `REL_WHEEL` or `REL_HWHEEL`, one direction.
    pub fn wheel(axis: u16, sign: Sign) -> InputKey {
        InputKey {
            code: Code::new(EventType::Rel, axis),
            sign: Some(sign),
        }
    }
}

/// What an input sends, resolved from its action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// Keys or mouse buttons, pressed in order and released in reverse, 5 ms apart when there
    /// are several (`SPEC.md` §5.2 Keys and keyboard layout).
    Keys(Vec<u16>),
    /// One notch per press or repetition.
    Wheel(WheelDirection),
    /// Swallowed: *Disabled*, or an action this build can't perform yet.
    Nothing,
    /// A profile or device-preset switch, fired on press (`SPEC.md` §5.2 Behaviours).
    Switch(Switch),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Switch {
    Profile(ProfileAction),
    /// This device's preset: temporary (`SPEC.md` §5.2 Profiles and state).
    Preset {
        slot: SlotRef,
        action: PresetAction,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub out: Out,
    pub behaviour: Behaviour,
    /// The turbo interval (repeats only).
    pub interval: Millis,
}

/// What the engine does with one node. Inputs without a binding pass through unchanged.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodePlan {
    pub grab: bool,
    pub bindings: BTreeMap<InputKey, Binding>,
    /// The node sends `REL_WHEEL_HI_RES` / `REL_HWHEEL_HI_RES` itself; if not, the engine counts
    /// 120 units per step and adds the hi-res code when passing a step through.
    pub hires_wheel: bool,
    pub hires_hwheel: bool,
}

impl NodePlan {
    /// Grabbed, every input passed through (`--test-grab`).
    pub fn pass_through(hires_wheel: bool, hires_hwheel: bool) -> NodePlan {
        NodePlan {
            grab: true,
            hires_wheel,
            hires_hwheel,
            ..NodePlan::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// A node and its plan, new or changed. Applies at once; the grab follows the plan.
    Node {
        node: NodeId,
        device: DeviceId,
        plan: NodePlan,
    },
    /// The engine thread couldn't grab the node (another program holds it): it stays native,
    /// retried on resume or with its next plan (`SPEC.md` §5.2).
    GrabFailed(NodeId),
    /// An event read from a grabbed node (after the reader's combo check and repeat filter).
    Event {
        node: NodeId,
        ty: u16,
        code: u16,
        value: i32,
    },
    /// An event of a node that isn't grabbed, read only for the keystroke streams (press to
    /// find): the engine never acts on it.
    Observed {
        node: NodeId,
        ty: u16,
        code: u16,
        value: i32,
    },
    /// The node's keys held now, read after [`Output::Resync`].
    KeyState {
        node: NodeId,
        keys: Vec<u16>,
    },
    /// The engine thread released the grab asked for with [`Output::UngrabWhenUp`].
    Ungrabbed(NodeId),
    /// The desktop set a keyboard LED on a device's virtual device.
    Led {
        device: DeviceId,
        code: u16,
        value: i32,
    },
    /// A deadline passed.
    Tick,
    /// The device was unplugged: its nodes are closed.
    DeviceGone(DeviceId),
    /// Before suspend: every source stops and the virtual devices release what they hold, but
    /// grabs and virtual devices stay (`SPEC.md` §5.2 Profiles and state).
    Suspend,
    /// The user's session became inactive (another user, a text console) or active again.
    /// Inactive: a full release, not saved as paused, and nothing grabbed until it's active.
    SessionActive(bool),
    Pause,
    Resume,
    EmergencyStop,
    /// A clean exit: a full release, nothing saved.
    Exit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// Create the device's virtual device; ready before any of its nodes is grabbed.
    CreateVirtual(DeviceId),
    /// Grab the node once none of its keys is held (`SPEC.md` §5.2).
    Grab(NodeId),
    Emit {
        device: DeviceId,
        ty: u16,
        code: u16,
        value: i32,
    },
    /// Release the grab now (a full release doesn't wait, `SPEC.md` §5.2).
    Ungrab(NodeId),
    /// Release the grab once none of the node's keys is held, then answer with
    /// [`Input::Ungrabbed`]; until then its events still come, and pass through. A
    /// [`Output::Grab`] of the same node cancels it.
    UngrabWhenUp(NodeId),
    DestroyVirtual(DeviceId),
    /// Events were lost on the node (`SYN_DROPPED`): read its keys and answer with
    /// [`Input::KeyState`].
    Resync(NodeId),
    /// Set a LED on the real device behind a virtual device (`SPEC.md` §5.2 Virtual devices).
    SetLed {
        device: DeviceId,
        code: u16,
        value: i32,
    },
    /// A keystroke stream event for the GUI (made by the session, never logged).
    Stream(Stream),
    /// A switch action fired: the session performs it.
    Switch {
        device: DeviceId,
        switch: Switch,
    },
    /// The active profile changed (save it in the state file; notify when `by_button`).
    ProfileSelected {
        id: String,
        by_button: bool,
    },
    /// A device's preset changed for the session only, from a button (notify).
    PresetSwitched {
        slot: SlotRef,
        preset: PresetTarget,
    },
    /// Save the paused state in the state file.
    SavePaused(bool),
    /// A full release is complete (what the emergency stop's safety thread waits for).
    Released,
}

/// One event of the keystroke streams (ADR 0014).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stream {
    /// A physical input: `side12/KEY_1` 1, `main/REL_WHEEL+` 1.
    Input {
        slot: SlotRef,
        input: String,
        value: i32,
    },
    /// What a slot's virtual device sent.
    Output {
        slot: SlotRef,
        code: Code,
        value: i32,
    },
}

#[derive(Debug, Default)]
struct TapQueue {
    pending: u32,
    free_at: Duration,
}

#[derive(Debug)]
struct Node {
    device: DeviceId,
    plan: NodePlan,
    /// A grab was asked for and didn't fail.
    grabbed: bool,
    /// An ungrab waits for the node's keys to be released.
    ungrabbing: bool,
    /// The last grab failed: not retried until resume or a new plan.
    failed: bool,
    /// Keys physically down, as the engine saw them.
    pressed: BTreeSet<u16>,
    /// After `SYN_DROPPED`, events are dropped until the next `SYN_REPORT`.
    dropping: bool,
    /// Hi-res units added up per remapped wheel direction.
    units: BTreeMap<InputKey, i32>,
    taps: BTreeMap<InputKey, TapQueue>,
}

impl Node {
    fn new(device: DeviceId) -> Node {
        Node {
            device,
            plan: NodePlan::default(),
            grabbed: false,
            ungrabbing: false,
            failed: false,
            pressed: BTreeSet::new(),
            dropping: false,
            units: BTreeMap::new(),
            taps: BTreeMap::new(),
        }
    }

    fn forget_input(&mut self) {
        self.pressed.clear();
        self.dropping = false;
        self.units.clear();
        self.taps.clear();
    }
}

/// Where a release goes: what handled the press (`SPEC.md` §5.2, first rule).
#[derive(Clone, Copy, Debug)]
enum Handler {
    Act(ActId),
    /// A toggle's press: its release does nothing.
    Nothing,
}

#[derive(Debug)]
pub struct Engine {
    paused: Option<PauseReason>,
    /// The session is inactive: like paused, but not saved and not shown as paused.
    inactive: bool,
    nodes: BTreeMap<NodeId, Node>,
    virtuals: BTreeSet<DeviceId>,
    outputs: Outputs,
    acts: BTreeMap<ActId, Act>,
    next_act: ActId,
    handlers: BTreeMap<(NodeId, InputKey), Handler>,
    /// Running toggles and toggle-turbos, by the input that started them.
    toggles: BTreeMap<(NodeId, InputKey), ActId>,
    rng: Rng,
}

impl Engine {
    /// `paused` comes from the state file and the crash-loop guard; `seed` drives random
    /// intervals.
    pub fn new(paused: Option<PauseReason>, seed: u64) -> Engine {
        Engine {
            paused,
            inactive: false,
            nodes: BTreeMap::new(),
            virtuals: BTreeSet::new(),
            outputs: Outputs::default(),
            acts: BTreeMap::new(),
            next_act: 0,
            handlers: BTreeMap::new(),
            toggles: BTreeMap::new(),
            rng: Rng::new(seed),
        }
    }

    pub fn paused(&self) -> Option<PauseReason> {
        self.paused
    }

    pub fn grabbed(&self) -> usize {
        self.nodes.values().filter(|n| n.grabbed).count()
    }

    /// When to call again with [`Input::Tick`], if anything is scheduled.
    pub fn next_deadline(&self) -> Option<Duration> {
        let acts = self.acts.values().filter_map(Act::deadline);
        let taps = self
            .nodes
            .values()
            .flat_map(|n| n.taps.values())
            .filter(|q| q.pending > 0)
            .map(|q| q.free_at);
        acts.chain(taps).min()
    }

    pub fn handle(&mut self, input: Input, now: Duration) -> Vec<Output> {
        let mut out = Vec::new();
        self.advance(now, &mut out);
        // An event inside a report: the report ends with the device's own SYN_REPORT.
        let mid_report =
            matches!(input, Input::Event { ty, code, .. } if ty != EV_SYN || code != SYN_REPORT);
        match input {
            Input::Node { node, device, plan } => self.set_plan(node, device, plan, now, &mut out),
            Input::GrabFailed(node) => self.grab_failed(node, &mut out),
            Input::Event {
                node,
                ty,
                code,
                value,
            } => self.event(node, ty, code, value, now, &mut out),
            Input::KeyState { node, keys } => self.resync(node, &keys, now, &mut out),
            Input::Ungrabbed(node) => self.ungrabbed(node, &mut out),
            Input::Led {
                device,
                code,
                value,
            } => {
                if self.virtuals.contains(&device) {
                    out.push(Output::SetLed {
                        device,
                        code,
                        value,
                    });
                }
            }
            Input::Tick | Input::Observed { .. } => {}
            Input::DeviceGone(device) => self.device_gone(device, &mut out),
            Input::Suspend => {
                self.cancel(|_| true, &mut out);
                self.handlers.clear();
                self.toggles.clear();
                self.outputs.release_all(None, &mut out);
                for n in self.nodes.values_mut() {
                    n.forget_input();
                }
            }
            Input::SessionActive(active) => {
                if !active && !self.inactive {
                    self.inactive = true;
                    self.full_release(&mut out);
                } else if active && self.inactive {
                    self.inactive = false;
                    self.apply_grabs(&mut out);
                }
            }
            Input::Pause => {
                self.full_release(&mut out);
                if self.paused.is_none() {
                    self.paused = Some(PauseReason::User);
                    out.push(Output::SavePaused(true));
                }
            }
            Input::Resume => {
                if self.paused.take().is_some() {
                    // Saved even while the session is inactive; the grabs wait for it.
                    out.push(Output::SavePaused(false));
                    for n in self.nodes.values_mut() {
                        n.failed = false;
                    }
                    self.apply_grabs(&mut out);
                }
            }
            Input::EmergencyStop => {
                self.full_release(&mut out);
                self.paused = Some(PauseReason::EmergencyStop);
                // Destroying a virtual device can take 50-70 ms (test VMs, `spikes/README.md`):
                // it comes after the release that the 200 ms deadline waits for; by then the
                // devices hold nothing.
                let (destroy, rest): (Vec<Output>, Vec<Output>) = std::mem::take(&mut out)
                    .into_iter()
                    .partition(|o| matches!(o, Output::DestroyVirtual(_)));
                out = rest;
                out.push(Output::SavePaused(true));
                out.push(Output::Released);
                out.extend(destroy);
            }
            Input::Exit => {
                self.full_release(&mut out);
                self.nodes.clear();
                out.push(Output::Released);
            }
        }
        self.advance(now, &mut out);
        if !mid_report {
            self.outputs.flush(&mut out);
        }
        out
    }

    // --- Timers ----------------------------------------------------------------------------

    /// Runs every operation due at `now`, in time order, ending the report between operations
    /// scheduled at different times (a shortcut's steps are separate reports even when a late
    /// wake-up runs them together).
    fn advance(&mut self, now: Duration, out: &mut Vec<Output>) {
        let mut last: Option<Duration> = None;
        loop {
            self.start_taps(now);
            for a in self.acts.values_mut() {
                a.cycle(now, &mut self.rng);
            }
            let due = self
                .acts
                .iter()
                .filter_map(|(id, a)| a.due(now).map(|t| (t, *id)))
                .min();
            let Some((t, id)) = due else {
                break;
            };
            if last.is_some_and(|l| l < t) {
                self.outputs.flush(out);
            }
            last = Some(t);
            if let Some(a) = self.acts.get_mut(&id) {
                a.step(&mut self.outputs, out);
            }
        }
        self.acts.retain(|_, a| !a.done());
        let acts = &self.acts;
        self.toggles.retain(|_, id| acts.contains_key(id));
    }

    /// Starts the next waiting wheel-step tap of each queue whose previous tap is over.
    fn start_taps(&mut self, now: Duration) {
        let mut started = Vec::new();
        for (&node_id, n) in &mut self.nodes {
            for (key, q) in &mut n.taps {
                if q.pending == 0 || q.free_at > now {
                    continue;
                }
                q.pending -= 1;
                let Some(b) = n.plan.bindings.get(key) else {
                    q.pending = 0;
                    continue;
                };
                let act = Act::start(
                    n.device,
                    (node_id, *key),
                    Kind::Tap,
                    b.out.clone(),
                    b.interval,
                    now,
                );
                q.free_at = act.script_end().unwrap_or(now) + TAP_GAP;
                started.push(act);
            }
        }
        for act in started {
            self.add(act);
        }
    }

    fn add(&mut self, act: Act) -> ActId {
        let id = self.next_act;
        self.next_act += 1;
        self.acts.insert(id, act);
        id
    }

    // --- Events ----------------------------------------------------------------------------

    fn event(
        &mut self,
        node_id: NodeId,
        ty: u16,
        code: u16,
        value: i32,
        now: Duration,
        out: &mut Vec<Output>,
    ) {
        let Some(n) = self.nodes.get_mut(&node_id) else {
            return;
        };
        if !n.grabbed {
            return; // the desktop gets it from the real device
        }
        if n.dropping {
            if ty == EV_SYN && code == SYN_REPORT {
                n.dropping = false;
            }
            return;
        }
        match ty {
            EV_SYN if code == SYN_DROPPED => {
                n.dropping = true;
                out.push(Output::Resync(node_id));
            }
            EV_SYN => {}
            EV_KEY => match value {
                1 => self.press(node_id, code, now, out),
                0 => self.release(node_id, code, now),
                _ => {} // kernel repeat is never a press (`SPEC.md` §5.2)
            },
            EV_REL => self.rel(node_id, code, value, out),
            _ => {} // EV_MSC and the rest: not in the virtual devices' set
        }
    }

    fn press(&mut self, node_id: NodeId, code: u16, now: Duration, out: &mut Vec<Output>) {
        let Some(n) = self.nodes.get_mut(&node_id) else {
            return;
        };
        if !n.pressed.insert(code) {
            return; // already down (after a resync)
        }
        let device = n.device;
        let key = InputKey::key(code);
        let origin = (node_id, key);
        let b = n.plan.bindings.get(&key).cloned().unwrap_or(Binding {
            out: Out::Keys(vec![code]),
            behaviour: Behaviour::Normal,
            interval: Millis::Fixed(100),
        });
        if let Some(Handler::Act(id)) = self.handlers.remove(&origin)
            && let Some(a) = self.acts.get_mut(&id)
        {
            a.stop(now);
        }
        if let Out::Switch(switch) = b.out {
            out.push(Output::Switch { device, switch });
            self.handlers.insert(origin, Handler::Nothing);
            return;
        }
        let start = |kind| Act::start(device, origin, kind, b.out.clone(), b.interval, now);
        let handler = match b.behaviour {
            Behaviour::Normal => Handler::Act(self.add(start(Kind::Hold))),
            Behaviour::Turbo => Handler::Act(self.add(start(Kind::Repeat))),
            Behaviour::Toggle | Behaviour::ToggleTurbo => {
                if let Some(id) = self.toggles.remove(&origin) {
                    if let Some(a) = self.acts.get_mut(&id) {
                        a.stop(now);
                    }
                } else {
                    let kind = if b.behaviour == Behaviour::Toggle {
                        Kind::Toggle
                    } else {
                        Kind::Repeat
                    };
                    let id = self.add(start(kind));
                    self.toggles.insert(origin, id);
                }
                Handler::Nothing
            }
        };
        self.handlers.insert(origin, handler);
    }

    fn release(&mut self, node_id: NodeId, code: u16, now: Duration) {
        let Some(n) = self.nodes.get_mut(&node_id) else {
            return;
        };
        if !n.pressed.remove(&code) {
            return; // its press was never seen: nothing to end
        }
        if let Some(Handler::Act(id)) = self.handlers.remove(&(node_id, InputKey::key(code)))
            && let Some(a) = self.acts.get_mut(&id)
        {
            a.stop(now);
        }
    }

    /// Relative axes. Wheel directions with a binding are counted in hi-res units and fire once
    /// per 120; others pass through, with the hi-res code added for a node that lacks it
    /// (`SPEC.md` §5.2 Behaviours, High-resolution wheel).
    fn rel(&mut self, node_id: NodeId, code: u16, value: i32, out: &mut Vec<Output>) {
        let Some(n) = self.nodes.get_mut(&node_id) else {
            return;
        };
        let device = n.device;
        let (axis, hires_code, is_hires, node_hires) = match code {
            REL_WHEEL => (REL_WHEEL, REL_WHEEL_HI_RES, false, n.plan.hires_wheel),
            REL_WHEEL_HI_RES => (REL_WHEEL, REL_WHEEL_HI_RES, true, n.plan.hires_wheel),
            REL_HWHEEL => (REL_HWHEEL, REL_HWHEEL_HI_RES, false, n.plan.hires_hwheel),
            REL_HWHEEL_HI_RES => (REL_HWHEEL, REL_HWHEEL_HI_RES, true, n.plan.hires_hwheel),
            _ => {
                self.outputs.emit(device, EV_REL, code, value, out);
                return;
            }
        };
        if value == 0 {
            return;
        }
        let sign = if value > 0 { Sign::Plus } else { Sign::Minus };
        let key = InputKey::wheel(axis, sign);
        // Turning the other way starts the other direction's count again.
        let other = InputKey::wheel(
            axis,
            if sign == Sign::Plus {
                Sign::Minus
            } else {
                Sign::Plus
            },
        );
        n.units.remove(&other);
        let Some(b) = n.plan.bindings.get(&key) else {
            self.outputs.emit(device, EV_REL, code, value, out);
            if !is_hires && !node_hires {
                self.outputs
                    .emit(device, EV_REL, hires_code, value * NOTCH, out);
            }
            return;
        };
        // Count the hi-res code, or the step code on a node that has no hi-res code.
        if is_hires != node_hires {
            return;
        }
        let units = if is_hires {
            value.abs()
        } else {
            value.abs() * NOTCH
        };
        let u = n.units.entry(key).or_insert(0);
        *u += units;
        let steps = *u / NOTCH;
        *u %= NOTCH;
        for _ in 0..steps {
            match &b.out {
                // Taps wait their turn; `advance` starts them.
                Out::Keys(_) => n.taps.entry(key).or_default().pending += 1,
                Out::Wheel(dir) => self.outputs.notch(device, *dir, out),
                Out::Switch(switch) => out.push(Output::Switch {
                    device,
                    switch: switch.clone(),
                }),
                Out::Nothing => {}
            }
        }
    }

    /// After lost events: every difference between the keys the engine saw down and the keys
    /// down now is a press or a release (`SPEC.md` §5.2 Lost events).
    fn resync(&mut self, node_id: NodeId, keys: &[u16], now: Duration, out: &mut Vec<Output>) {
        let Some(n) = self.nodes.get(&node_id) else {
            return;
        };
        if !n.grabbed {
            return;
        }
        let now_down: BTreeSet<u16> = keys.iter().copied().collect();
        let released: Vec<u16> = n.pressed.difference(&now_down).copied().collect();
        let pressed: Vec<u16> = now_down.difference(&n.pressed).copied().collect();
        for k in released {
            self.release(node_id, k, now);
        }
        for k in pressed {
            self.press(node_id, k, now, out);
        }
    }

    // --- Plans and grabs -------------------------------------------------------------------

    fn set_plan(
        &mut self,
        node_id: NodeId,
        device: DeviceId,
        plan: NodePlan,
        _now: Duration,
        out: &mut Vec<Output>,
    ) {
        let mut n = self
            .nodes
            .remove(&node_id)
            .unwrap_or_else(|| Node::new(device));
        let inputs: BTreeSet<InputKey> = n
            .plan
            .bindings
            .keys()
            .chain(plan.bindings.keys())
            .copied()
            .collect();
        for k in inputs {
            let (old, new) = (n.plan.bindings.get(&k), plan.bindings.get(&k));
            if old == new {
                continue;
            }
            // A new interval alone applies from the next repetition (`SPEC.md` §5.2).
            if let (Some(o), Some(b)) = (old, new)
                && o.out == b.out
                && o.behaviour == b.behaviour
            {
                for a in self.acts.values_mut().filter(|a| a.origin == (node_id, k)) {
                    a.set_period(b.interval);
                }
                continue;
            }
            // Toggles, repeats and taps it started stop; a held Normal press lasts until its
            // release (`SPEC.md` §5.2 Presses, releases and grabs).
            self.cancel(|a| a.origin == (node_id, k) && a.kind != Kind::Hold, out);
            n.units.remove(&k);
            n.taps.remove(&k);
        }
        n.plan = plan;
        n.device = device;
        n.failed = false;
        self.nodes.insert(node_id, n);
        self.apply_grabs(out);
    }

    /// Grabs what the plans want and releases what they no longer want, unless paused. Each
    /// virtual device comes before its first grab.
    fn apply_grabs(&mut self, out: &mut Vec<Output>) {
        if self.paused.is_some() || self.inactive {
            return;
        }
        for (&id, n) in &mut self.nodes {
            if n.plan.grab && n.ungrabbing {
                n.ungrabbing = false;
                out.push(Output::Grab(id)); // cancels the waiting ungrab
            } else if n.plan.grab && !n.grabbed && !n.failed {
                if self.virtuals.insert(n.device) {
                    out.push(Output::CreateVirtual(n.device));
                }
                n.grabbed = true;
                out.push(Output::Grab(id));
            } else if !n.plan.grab && n.grabbed && !n.ungrabbing {
                // Until its keys are up, the node follows its new plan: passed through.
                n.ungrabbing = true;
                out.push(Output::UngrabWhenUp(id));
            }
        }
    }

    fn ungrabbed(&mut self, node_id: NodeId, out: &mut Vec<Output>) {
        let Some(n) = self.nodes.get_mut(&node_id) else {
            return;
        };
        if !n.ungrabbing {
            return;
        }
        n.ungrabbing = false;
        n.grabbed = false;
        n.forget_input();
        self.cancel(|a| a.origin.0 == node_id, out);
        self.handlers.retain(|(n, _), _| *n != node_id);
    }

    /// A profile switch (every device) or a device-preset switch (one device): toggles,
    /// repeats and waiting taps stop; a held Normal press lasts until its release
    /// (`SPEC.md` §5.2 Profiles and state).
    pub fn stop_sources(&mut self, device: Option<DeviceId>, out: &mut Vec<Output>) {
        let nodes: BTreeSet<NodeId> = self
            .nodes
            .iter()
            .filter(|(_, n)| device.is_none_or(|d| d == n.device))
            .map(|(id, _)| *id)
            .collect();
        self.cancel(|a| a.kind != Kind::Hold && nodes.contains(&a.origin.0), out);
        for id in &nodes {
            if let Some(n) = self.nodes.get_mut(id) {
                n.taps.clear();
                n.units.clear();
            }
        }
        self.outputs.flush(out);
    }

    fn grab_failed(&mut self, node_id: NodeId, out: &mut Vec<Output>) {
        let Some(n) = self.nodes.get_mut(&node_id) else {
            return;
        };
        n.grabbed = false;
        n.ungrabbing = false;
        n.failed = true;
        n.forget_input();
        let device = n.device;
        if !self.nodes.values().any(|n| n.device == device && n.grabbed)
            && self.virtuals.remove(&device)
        {
            self.outputs.forget(device);
            out.push(Output::DestroyVirtual(device));
        }
    }

    fn device_gone(&mut self, device: DeviceId, out: &mut Vec<Output>) {
        let nodes: BTreeSet<NodeId> = self
            .nodes
            .iter()
            .filter(|(_, n)| n.device == device)
            .map(|(id, _)| *id)
            .collect();
        self.cancel(|a| a.device == device || nodes.contains(&a.origin.0), out);
        self.handlers.retain(|(n, _), _| !nodes.contains(n));
        self.nodes.retain(|id, _| !nodes.contains(id)); // closed with the device: nothing to ungrab
        if self.virtuals.remove(&device) {
            self.outputs.release_all(Some(device), out);
            self.outputs.forget(device);
            out.push(Output::DestroyVirtual(device));
        }
    }

    /// Stops the matching sources at once, releasing what they hold.
    fn cancel(&mut self, pred: impl Fn(&Act) -> bool, out: &mut Vec<Output>) {
        let ids: Vec<ActId> = self
            .acts
            .iter()
            .filter(|(_, a)| pred(a))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(mut a) = self.acts.remove(&id) {
                a.cancel(&mut self.outputs, out);
            }
        }
        let acts = &self.acts;
        self.toggles.retain(|_, id| acts.contains_key(id));
    }

    /// The full release (`SPEC.md` §5.2), as far as M1 goes: stop every source, release what
    /// the virtual devices hold, ungrab every node, destroy the virtual devices. The G910, DPI
    /// and the helper join it in M2. Plans are kept for a resume.
    fn full_release(&mut self, out: &mut Vec<Output>) {
        self.cancel(|_| true, out);
        self.handlers.clear();
        self.toggles.clear();
        self.outputs.release_all(None, out);
        for (&id, n) in &mut self.nodes {
            n.forget_input();
            n.ungrabbing = false;
            if std::mem::take(&mut n.grabbed) {
                out.push(Output::Ungrab(id));
            }
        }
        for device in std::mem::take(&mut self.virtuals) {
            self.outputs.forget(device);
            out.push(Output::DestroyVirtual(device));
        }
    }
}
