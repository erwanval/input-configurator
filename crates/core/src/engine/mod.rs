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
pub mod macros;
mod outputs;
mod rng;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use ic_codes::{Code, EventType, Sign};
use ic_model::ids::SlotRef;
use ic_model::macros::Macro;
pub use ic_model::mapping::{
    Behaviour, DpiAction, PresetAction, PresetTarget, ProfileAction, WheelDirection,
};
pub use ic_model::millis::Millis;

use act::{Act, ActId, Kind};
use outputs::{NOTCH, Outputs};
pub use outputs::{PAD_DOWN, PAD_LEFT, PAD_LT, PAD_RIGHT, PAD_RT, PAD_UP};
use rng::Rng;

/// A physical device, numbered by the service.
pub type DeviceId = u32;
/// An open evdev node, numbered by the service.
pub type NodeId = u32;

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_REL: u16 = 2;
pub const EV_ABS: u16 = 3;
pub const SYN_REPORT: u16 = 0;
pub const SYN_DROPPED: u16 = 3;
pub const REL_HWHEEL: u16 = 0x06;
pub const REL_WHEEL: u16 = 0x08;
pub const REL_WHEEL_HI_RES: u16 = 0x0b;
pub const REL_HWHEEL_HI_RES: u16 = 0x0c;

/// Wheel steps mapped to a key never overlap: the next tap waits until 20 ms after the previous
/// one's release (`SPEC.md` §5.2 Behaviours).
const TAP_GAP: Duration = Duration::from_millis(20);

/// Key capture's hard limit: its grabs never outlive it (`SPEC.md` §5.2 Keys and keyboard
/// layout).
pub const CAPTURE_LIMIT: Duration = Duration::from_secs(10);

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
    /// A profile or device-preset switch, or a DPI change, fired on press (`SPEC.md` §5.2
    /// Behaviours).
    Switch(Switch),
    /// *Hold for DPI stage N*: active while held.
    DpiHold(u32),
    /// Pad buttons or directions sent to a virtual pad other than the device's own: Controller
    /// 1, for a keyboard or mouse (`SPEC.md` §5.2 Controllers).
    Pad(DeviceId, Vec<u16>),
    /// A macro, by id: each run and loop plays the version saved at its start (`SPEC.md` §5.2
    /// Macros). `pad`: where its controller steps go from a keyboard or mouse (Controller 1);
    /// a pad's own go to its own virtual pad.
    Macro { id: String, pad: Option<DeviceId> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Switch {
    Profile(ProfileAction),
    /// This device's preset: temporary (`SPEC.md` §5.2 Profiles and state).
    Preset {
        slot: SlotRef,
        action: PresetAction,
    },
    /// This mouse's DPI: set a stage, next or previous stage (`SPEC.md` §5.1 DPI).
    Dpi(DpiAction),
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
    /// A vendor node (the G910's HID++ interface): the desktop never sees its inputs, so they
    /// are handled whether or not it's "grabbed", and an input without a binding sends nothing.
    /// Its grab is a device state (G-keys unlocked), changed at once: the keyboard itself ends
    /// a key held across the change (`SPEC.md` §5.2 Presses, releases and grabs).
    pub vendor: bool,
    /// A real pad driving its virtual pad (`SPEC.md` §5.2 Controllers). Like a vendor node,
    /// an input without a binding sends nothing: every input the virtual pad has is bound.
    pub pad: Option<PadPlan>,
}

/// Whether a pad's bindings send something a virtual pad never sends: keys, mouse buttons, the
/// wheel, directly or in a macro.
fn needs_companion(plan: &NodePlan, macros: &BTreeMap<String, Arc<Macro>>) -> bool {
    plan.pad.is_some()
        && plan.bindings.values().any(|b| match &b.out {
            Out::Keys(keys) => keys.iter().any(|&k| !is_pad_output(k)),
            Out::Wheel(_) => true,
            Out::Macro { id, .. } => macros.get(id).is_some_and(|m| macros::needs(m).keys),
            _ => false,
        })
}

/// The virtual pad output for a pad button: a gamepad button, a d-pad direction (`ABS_HAT0Y-`
/// is up) or a trigger as a button (`ABS_Z`, `ABS_RZ`).
pub fn pad_code(code: Code, sign: Option<Sign>) -> Option<u16> {
    let out = match (code.ty, code.code, sign) {
        (EventType::Abs, ABS_HAT0Y, Some(Sign::Minus)) => PAD_UP,
        (EventType::Abs, ABS_HAT0Y, Some(Sign::Plus)) => PAD_DOWN,
        (EventType::Abs, ABS_HAT0X, Some(Sign::Minus)) => PAD_LEFT,
        (EventType::Abs, ABS_HAT0X, Some(Sign::Plus)) => PAD_RIGHT,
        (EventType::Abs, 0x02, None) => PAD_LT,
        (EventType::Abs, 0x05, None) => PAD_RT,
        (EventType::Key, c, None) => c,
        _ => return None,
    };
    is_pad_output(out).then_some(out)
}

/// The screen layout's bounding box, in KDE's logical pixels (`SPEC.md` §5.2 Macros): the
/// absolute pointer's axis ranges, and where a macro's positions must be (ADR 0017).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Bounds {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        let (x, y) = (i64::from(x), i64::from(y));
        let (bx, by) = (i64::from(self.x), i64::from(self.y));
        x >= bx && y >= by && x < bx + i64::from(self.width) && y < by + i64::from(self.height)
    }
}

/// Why a macro didn't run (`SPEC.md` §5.2 Macros): the notification says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refusal {
    /// It has absolute positions, and the screen layout is unknown (not KDE, or no KWin
    /// bridge).
    NoLayout,
    /// A position is outside the current screens.
    OutsideLayout,
}

/// The macro pointers (`SPEC.md` §5.2 Virtual devices): "Input Configurator macros" for relative
/// moves, and the absolute pointer sized to the screen layout. Each is made when an active
/// mapping uses a macro that needs it, and kept until a full release.
pub const MACRO_POINTER: DeviceId = 0x3000_0000;
pub const ABS_POINTER: DeviceId = 0x3000_0001;

/// A gamepad button (`BTN_SOUTH`…`BTN_THUMBR`, `BTN_TRIGGER_HAPPY*`) or a counted pad axis.
pub fn is_pad_output(code: u16) -> bool {
    (0x130..=0x13e).contains(&code)
        || (0x2c0..=0x2e7).contains(&code)
        || (outputs::PAD_UP..=outputs::PAD_RT).contains(&code)
}

/// Virtual pads have device ids of their own, from here up (`SPEC.md` §5.2 Controllers): a
/// virtual pad belongs to a slot, not to the real pad driving it, and outlives it.
pub const PAD_IDS: DeviceId = 0x4000_0000;

/// How a real pad's node drives its virtual pad.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PadPlan {
    /// The virtual pad it drives (an id from [`PAD_IDS`] up).
    pub target: DeviceId,
    /// Real axis → virtual axis, scaled to its range: sticks and triggers.
    pub axes: BTreeMap<u16, AxisMap>,
    /// Trigger axes, by real code: pressed at or above the first value, released below the
    /// second (its press point minus 5 % of its travel, so it doesn't flicker).
    pub triggers: BTreeMap<u16, (i32, i32)>,
    /// Triggers whose analog value passes through: *Default* with *Normal*.
    pub analog: BTreeSet<u16>,
    /// The virtual pad's full trigger values, by virtual axis.
    pub full: BTreeMap<u16, i32>,
}

/// A real axis on a virtual axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AxisMap {
    pub to: u16,
    pub from: (i32, i32),
    pub into: (i32, i32),
}

impl AxisMap {
    pub fn scale(&self, v: i32) -> i32 {
        let (a, b) = self.from;
        let (c, d) = self.into;
        if b == a {
            return c;
        }
        let v = i64::from(v.clamp(a.min(b), a.max(b)));
        (i64::from(c)
            + (v - i64::from(a)) * (i64::from(d) - i64::from(c)) / (i64::from(b) - i64::from(a)))
            as i32
    }
}

pub const ABS_HAT0X: u16 = 0x10;
pub const ABS_HAT0Y: u16 = 0x11;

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
    /// Create this virtual pad now (one with no real pad: Controller 1 for keyboard and mouse
    /// output, ROADMAP M2 step 5b), unless paused. `full`: its full trigger values, by axis,
    /// for triggers pressed by buttons.
    MakePad {
        pad: DeviceId,
        full: BTreeMap<u16, i32>,
    },
    /// Destroy this virtual pad: the active profile no longer needs it and no real pad drives
    /// it (`SPEC.md` §5.2 Controllers). What it holds is released first.
    DropPad(DeviceId),
    /// The screen layout changed, or is unknown (`None`: not KDE, or the KWin bridge is
    /// missing). The absolute pointer is made again for a new bounding box (ADR 0017).
    Layout(Option<Bounds>),
    /// A key field starts listening (`SPEC.md` §5.2 Keys and keyboard layout): these nodes are
    /// grabbed (each once none of its keys is held), paused or not, and their keys go to
    /// capture only, for [`CAPTURE_LIMIT`] at most. Starting again restarts it.
    StartCapture(BTreeSet<NodeId>),
    /// The field stops listening. `at_once` (the GUI went away): the capture grabs end now,
    /// keys held or not; otherwise each ends once its keys are released, within the limit.
    StopCapture {
        at_once: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// Create the device's virtual device (a virtual pad for a pad); ready before any of its
    /// nodes is grabbed.
    CreateVirtual(DeviceId),
    /// Create a pad's companion keyboard and mouse: one of its inputs sends keys, mouse buttons
    /// or the wheel, which a virtual pad never sends (`SPEC.md` §5.2 Virtual devices). Destroyed
    /// with the virtual pad.
    CreateCompanion(DeviceId),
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
    /// A key showed which variant is attached (the Naga's 12-button panel): save it in the
    /// state file.
    VariantSelected {
        slot: SlotRef,
        variant: String,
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
    /// A virtual pad's real pad changed (`None`: none drives it now). Made by the session; the
    /// service routes rumble by it and takes the identity of the real pad's type.
    PadAttached {
        pad: DeviceId,
        device: Option<DeviceId>,
    },
    /// A *Hold for DPI stage* button pressed or released: the session keeps the holds.
    DpiHold {
        device: DeviceId,
        node: NodeId,
        code: u16,
        stage: u32,
        on: bool,
    },
    /// Write this DPI to the mouse (volatile, `SPEC.md` §5.1 DPI). Made by the session.
    SetDpi {
        device: DeviceId,
        dpi: u32,
    },
    /// Slots whose virtual pad is kept while their pad is away: no other pad takes them
    /// (`SPEC.md` §4.2 Slot assignment, rule 1). Made by the session when it changes.
    PadsHeld(Vec<SlotRef>),
    /// The device types that have virtual pads, and the pads driving one now: the helper hides
    /// those types (`SPEC.md` §5.2 Ghost controller). Made by the session when they change.
    Virtualised {
        types: BTreeSet<String>,
        devices: BTreeSet<DeviceId>,
    },
    /// A button changed the DPI (*Set*, *Next*, *Previous*; not a hold): notify.
    DpiChanged {
        slot: SlotRef,
        dpi: u32,
        stage: usize,
    },
    /// A macro didn't run: notify (`SPEC.md` §5.2 Macros).
    MacroRefused {
        id: String,
        reason: Refusal,
    },
    /// The quick-record shortcut was pressed: start or stop a quick recording. `trim`: the
    /// combination's modifiers, held, to drop from the end of a recording it stops.
    QuickRecord {
        trim: Vec<u16>,
    },
    /// The keys a node passes on as observations even when it isn't grabbed (the quick-record
    /// shortcut's). Made by the session when they change.
    QuickKeys {
        node: NodeId,
        codes: BTreeSet<u16>,
    },
    /// A recording needs the cursor position of the mouse press it recorded as `index`
    /// (answered with the session's `RecordPosition`). Made by the session.
    RecordCursor {
        id: u64,
        index: usize,
    },
    /// A recording ended, by a stop or a full release: its steps. Made by the session.
    RecordingEnded {
        id: u64,
        steps: Vec<ic_model::macros::Step>,
    },
    /// Grab the node for key capture once none of its keys is held. It needs no virtual
    /// device (nothing it sends reaches one) and doesn't change the device's status. A node
    /// already grabbed, or waiting to be ungrabbed, stays grabbed, now for capture.
    CaptureGrab(NodeId),
    /// A key event that went to key capture: for the GUI only (the session makes it a stream
    /// event, never logged).
    Captured {
        node: NodeId,
        code: u16,
        value: i32,
    },
    /// Key capture ended by itself: its limit (`timed_out`), a full release or a suspend.
    CaptureEnded {
        timed_out: bool,
    },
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
    /// Grabbed for key capture only (its plan doesn't grab it): no virtual device, and none of
    /// its events goes anywhere but to capture.
    bare: bool,
    /// Pad inputs from axes held now (d-pad directions, triggers past their press point), and
    /// the last hat value per hat axis.
    axis_held: BTreeSet<InputKey>,
    hats: BTreeMap<u16, i32>,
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
            bare: false,
            axis_held: BTreeSet::new(),
            hats: BTreeMap::new(),
            dropping: false,
            units: BTreeMap::new(),
            taps: BTreeMap::new(),
        }
    }

    fn forget_input(&mut self) {
        self.pressed.clear();
        self.axis_held.clear();
        self.hats.clear();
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
    /// A DPI hold: its release ends it.
    DpiHold(u32),
    /// Key capture: its release goes to capture too, even after it ends (`SPEC.md` §5.2 Keys
    /// and keyboard layout).
    Capture,
}

/// Key capture under way (`SPEC.md` §5.2 Keys and keyboard layout).
#[derive(Debug)]
struct Capture {
    /// A key field listens. Once it stops, capture lasts until its grabs are released.
    listening: bool,
    /// The keyboard nodes it grabs: those without pointer axes (the session picks them).
    nodes: BTreeSet<NodeId>,
    /// Its grabs end at once then.
    until: Duration,
}

#[derive(Debug)]
pub struct Engine {
    paused: Option<PauseReason>,
    /// The session is inactive: like paused, but not saved and not shown as paused.
    inactive: bool,
    nodes: BTreeMap<NodeId, Node>,
    virtuals: BTreeSet<DeviceId>,
    companions: BTreeSet<DeviceId>,
    outputs: Outputs,
    acts: BTreeMap<ActId, Act>,
    next_act: ActId,
    handlers: BTreeMap<(NodeId, InputKey), Handler>,
    /// Running toggles and toggle-turbos, by the input that started them.
    toggles: BTreeMap<(NodeId, InputKey), ActId>,
    rng: Rng,
    macros: BTreeMap<String, Arc<Macro>>,
    layout: Option<Bounds>,
    capture: Option<Capture>,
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
            companions: BTreeSet::new(),
            outputs: Outputs::default(),
            acts: BTreeMap::new(),
            next_act: 0,
            handlers: BTreeMap::new(),
            toggles: BTreeMap::new(),
            rng: Rng::new(seed),
            macros: BTreeMap::new(),
            layout: None,
            capture: None,
        }
    }

    /// The macros as saved now: runs and loops that start from now on play them. Plans that
    /// use them come next (they decide which virtual devices exist).
    pub fn set_macros(&mut self, macros: BTreeMap<String, Arc<Macro>>) {
        self.macros = macros;
    }

    pub fn paused(&self) -> Option<PauseReason> {
        self.paused
    }

    pub fn grabbed(&self) -> usize {
        self.nodes.values().filter(|n| n.grabbed).count()
    }

    /// A key field listens (`SPEC.md` §5.2 Keys and keyboard layout).
    pub fn listening(&self) -> bool {
        self.capture.as_ref().is_some_and(|c| c.listening)
    }

    /// The node's grabbed keys go to capture now: a field listens and captures it, or it is
    /// grabbed for capture alone.
    pub fn captures(&self, node: NodeId) -> bool {
        self.nodes.get(&node).is_some_and(|n| n.bare) || self.listens_to(node)
    }

    fn listens_to(&self, node: NodeId) -> bool {
        self.capture
            .as_ref()
            .is_some_and(|c| c.listening && c.nodes.contains(&node))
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
        let capture = self.capture.as_ref().map(|c| c.until);
        acts.chain(taps).chain(capture).min()
    }

    pub fn handle(&mut self, input: Input, now: Duration) -> Vec<Output> {
        let mut out = Vec::new();
        self.advance(now, &mut out);
        // Key capture's grabs never outlive its limit (`SPEC.md` §5.2 Keys and keyboard layout).
        if self.capture.as_ref().is_some_and(|c| now >= c.until) {
            self.end_capture(Some(true), &mut out);
        }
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
                self.end_capture(Some(false), &mut out);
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
            Input::MakePad { pad, full } => {
                self.outputs.set_pad(pad, full);
                if self.paused.is_none() && !self.inactive && self.virtuals.insert(pad) {
                    out.push(Output::CreateVirtual(pad));
                }
            }
            Input::Layout(layout) => {
                if layout != self.layout {
                    self.layout = layout;
                    // Its range is fixed at creation: made again, if anything still needs it.
                    if self.virtuals.remove(&ABS_POINTER) {
                        self.outputs.forget(ABS_POINTER);
                        out.push(Output::DestroyVirtual(ABS_POINTER));
                    }
                    self.apply_grabs(&mut out);
                }
            }
            Input::StartCapture(nodes) => {
                self.capture = Some(Capture {
                    listening: true,
                    nodes,
                    until: now + CAPTURE_LIMIT,
                });
                self.apply_grabs(&mut out);
            }
            Input::StopCapture { at_once: true } => self.end_capture(None, &mut out),
            Input::StopCapture { at_once: false } => {
                if let Some(c) = &mut self.capture {
                    c.listening = false;
                    self.apply_grabs(&mut out);
                }
            }
            Input::DropPad(pad) => {
                self.cancel(|a| a.device == pad, &mut out);
                self.outputs.release_all(Some(pad), &mut out);
                if self.virtuals.remove(&pad) {
                    self.outputs.forget(pad);
                    out.push(Output::DestroyVirtual(pad));
                }
            }
        }
        self.advance(now, &mut out);
        if !mid_report {
            self.outputs.flush(&mut out);
        }
        // Capture is over once no field listens and its last grab is released.
        if self
            .capture
            .as_ref()
            .is_some_and(|c| !c.listening && !self.nodes.values().any(|n| n.bare))
        {
            self.capture = None;
        }
        out
    }

    /// Ends key capture at once: its own grabs are released now, keys held or not (`SPEC.md`
    /// §5.2 Keys and keyboard layout); the desktop ignores the releases of keys it never saw
    /// pressed. `ended`: it ended by itself (whether by its limit), for the GUI, if a field
    /// still listened.
    fn end_capture(&mut self, ended: Option<bool>, out: &mut Vec<Output>) {
        let Some(c) = self.capture.take() else {
            return;
        };
        let mut released = BTreeSet::new();
        for (&id, n) in &mut self.nodes {
            if std::mem::take(&mut n.bare) {
                n.grabbed = false;
                n.ungrabbing = false;
                n.forget_input();
                released.insert(id);
                out.push(Output::Ungrab(id));
            }
        }
        self.handlers.retain(|(n, _), _| !released.contains(n));
        if c.listening
            && let Some(timed_out) = ended
        {
            out.push(Output::CaptureEnded { timed_out });
        }
        // A plan that wants one of them grabs it again, the usual way.
        self.apply_grabs(out);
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
                a.cycle(now, &mut self.rng, &self.macros, self.layout);
                if let Some((id, reason)) = a.refused.take() {
                    out.push(Output::MacroRefused { id, reason });
                }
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
        if n.plan.vendor {
            if self.paused.is_some() || self.inactive {
                return; // everything is native (`SPEC.md` §5.2 Full release)
            }
        } else if !n.grabbed {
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
                0 => self.release(node_id, code, now, out),
                _ => {} // kernel repeat is never a press (`SPEC.md` §5.2)
            },
            // Key capture: nothing of the node reaches the desktop or a mapping.
            _ if self.captures(node_id) => {}
            EV_REL => self.rel(node_id, code, value, now, out),
            EV_ABS => self.abs(node_id, code, value, now, out),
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
        // Key capture: no mapping fires and nothing reaches the desktop (`SPEC.md` §5.2 Keys
        // and keyboard layout). A node grabbed for capture alone swallows presses after the
        // field stops listening, until its keys are up and its grab ends.
        if self.captures(node_id) {
            self.handlers
                .insert((node_id, InputKey::key(code)), Handler::Capture);
            if self.listens_to(node_id) {
                out.push(Output::Captured {
                    node: node_id,
                    code,
                    value: 1,
                });
            }
            return;
        }
        self.press_input(node_id, InputKey::key(code), now, out);
    }

    /// A press of any input: a key or button, or a pad input from an axis.
    fn press_input(
        &mut self,
        node_id: NodeId,
        key: InputKey,
        now: Duration,
        out: &mut Vec<Output>,
    ) {
        let Some(n) = self.nodes.get_mut(&node_id) else {
            return;
        };
        let device = n.device;
        let pad_target = n.plan.pad.as_ref().map(|p| p.target);
        let code = key.code.code;
        let origin = (node_id, key);
        let passes = key.code.ty == EventType::Key && !n.plan.vendor && n.plan.pad.is_none();
        let b = n.plan.bindings.get(&key).cloned().unwrap_or(Binding {
            out: if passes {
                Out::Keys(vec![code])
            } else {
                Out::Nothing
            },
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
        if let Out::DpiHold(stage) = b.out {
            out.push(Output::DpiHold {
                device,
                node: node_id,
                code,
                stage,
                on: true,
            });
            self.handlers.insert(origin, Handler::DpiHold(stage));
            return;
        }
        // A macro played once ignores presses of its input while it plays (`SPEC.md` §5.2
        // Macros).
        if matches!(b.out, Out::Macro { .. })
            && b.behaviour == Behaviour::Normal
            && self.playing(origin)
        {
            self.handlers.insert(origin, Handler::Nothing);
            return;
        }
        // A pad's own pad outputs go to its virtual pad; keys and mouse output to its device
        // (the companion). A pad's macro sends its controller steps to its own virtual pad.
        let (to, act_out) = match (&b.out, pad_target) {
            (Out::Pad(t, k), _) => (*t, Out::Keys(k.clone())),
            (Out::Keys(k), Some(t)) if k.iter().all(|&c| is_pad_output(c)) => (t, b.out.clone()),
            (Out::Macro { id, .. }, Some(t)) => (
                device,
                Out::Macro {
                    id: id.clone(),
                    pad: Some(t),
                },
            ),
            _ => (device, b.out.clone()),
        };
        let is_macro = matches!(act_out, Out::Macro { .. });
        let start = |kind| Act::start(to, origin, kind, act_out.clone(), b.interval, now);
        let (hold, repeat) = if is_macro {
            (
                Kind::Macro { looping: false },
                Kind::Macro { looping: true },
            )
        } else {
            (Kind::Hold, Kind::Repeat)
        };
        let handler = match b.behaviour {
            Behaviour::Normal => Handler::Act(self.add(start(hold))),
            Behaviour::Turbo => Handler::Act(self.add(start(repeat))),
            Behaviour::Toggle | Behaviour::ToggleTurbo => {
                if let Some(id) = self.toggles.remove(&origin) {
                    if let Some(a) = self.acts.get_mut(&id) {
                        a.stop(now);
                    }
                } else {
                    // A macro has no Toggle: it loops until pressed again.
                    let kind = if b.behaviour == Behaviour::Toggle && !is_macro {
                        Kind::Toggle
                    } else {
                        repeat
                    };
                    let id = self.add(start(kind));
                    self.toggles.insert(origin, id);
                }
                Handler::Nothing
            }
        };
        self.handlers.insert(origin, handler);
    }

    /// Whether a macro this input started is still playing.
    fn playing(&self, origin: (NodeId, InputKey)) -> bool {
        self.acts
            .values()
            .any(|a| a.origin == origin && matches!(a.kind, Kind::Macro { .. }) && !a.done())
    }

    fn release(&mut self, node_id: NodeId, code: u16, now: Duration, out: &mut Vec<Output>) {
        let Some(n) = self.nodes.get_mut(&node_id) else {
            return;
        };
        if !n.pressed.remove(&code) {
            return; // its press was never seen: nothing to end
        }
        self.release_input(node_id, InputKey::key(code), now, out);
    }

    fn release_input(
        &mut self,
        node_id: NodeId,
        key: InputKey,
        now: Duration,
        out: &mut Vec<Output>,
    ) {
        let Some(n) = self.nodes.get(&node_id) else {
            return;
        };
        let device = n.device;
        let code = key.code.code;
        match self.handlers.remove(&(node_id, key)) {
            Some(Handler::Act(id)) => {
                if let Some(a) = self.acts.get_mut(&id) {
                    a.stop(now);
                }
            }
            Some(Handler::DpiHold(stage)) => out.push(Output::DpiHold {
                device,
                node: node_id,
                code,
                stage,
                on: false,
            }),
            // Once capture stops listening, the release is swallowed.
            Some(Handler::Capture) if self.listens_to(node_id) => out.push(Output::Captured {
                node: node_id,
                code,
                value: 0,
            }),
            _ => {}
        }
    }

    /// A pad's axes (`SPEC.md` §5.2 Controllers): sticks pass through scaled; a trigger is a
    /// button at its press point and passes its analog value through only with *Default* and
    /// *Normal*; each d-pad direction is a button. Other nodes' axes aren't in the virtual
    /// devices' set.
    fn abs(
        &mut self,
        node_id: NodeId,
        code: u16,
        value: i32,
        now: Duration,
        out: &mut Vec<Output>,
    ) {
        let Some(n) = self.nodes.get_mut(&node_id) else {
            return;
        };
        let Some(pad) = n.plan.pad.clone() else {
            return;
        };
        if code == ABS_HAT0X || code == ABS_HAT0Y {
            let old = n.hats.insert(code, value.signum()).unwrap_or(0);
            let new = value.signum();
            if old == new {
                return;
            }
            let dir = |v: i32| InputKey {
                code: Code::new(EventType::Abs, code),
                sign: Some(if v < 0 { Sign::Minus } else { Sign::Plus }),
            };
            if old != 0 && n.axis_held.remove(&dir(old)) {
                self.release_input(node_id, dir(old), now, out);
            }
            if new != 0
                && let Some(n) = self.nodes.get_mut(&node_id)
                && n.axis_held.insert(dir(new))
            {
                self.press_input(node_id, dir(new), now, out);
            }
            return;
        }
        if let Some(&(press, release)) = pad.triggers.get(&code) {
            let key = InputKey {
                code: Code::new(EventType::Abs, code),
                sign: None,
            };
            let held = n.axis_held.contains(&key);
            if !held && value >= press {
                n.axis_held.insert(key);
                self.press_input(node_id, key, now, out);
            } else if held && value < release {
                n.axis_held.remove(&key);
                self.release_input(node_id, key, now, out);
            }
            if !pad.analog.contains(&code) {
                return;
            }
        }
        if let Some(map) = pad.axes.get(&code) {
            self.outputs.axis(pad.target, map.to, map.scale(value), out);
        }
    }

    /// Relative axes. Wheel directions with a binding are counted in hi-res units and fire once
    /// per 120; others pass through, with the hi-res code added for a node that lacks it
    /// (`SPEC.md` §5.2 Behaviours, High-resolution wheel).
    fn rel(
        &mut self,
        node_id: NodeId,
        code: u16,
        value: i32,
        now: Duration,
        out: &mut Vec<Output>,
    ) {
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
        // A wheel step fires a macro at once, played once; it ignores steps while it plays.
        if let Out::Macro { id, pad } = &b.out {
            let out = Out::Macro {
                id: id.clone(),
                pad: n.plan.pad.as_ref().map(|p| p.target).or(*pad),
            };
            let interval = b.interval;
            let origin = (node_id, key);
            if steps > 0 && !self.playing(origin) {
                let kind = Kind::Macro { looping: false };
                self.add(Act::start(device, origin, kind, out, interval, now));
            }
            return;
        }
        for _ in 0..steps {
            match &b.out {
                // Taps wait their turn; `advance` starts them.
                Out::Keys(_) => n.taps.entry(key).or_default().pending += 1,
                Out::Wheel(dir) => self.outputs.notch(device, *dir, out),
                Out::Switch(switch) => out.push(Output::Switch {
                    device,
                    switch: switch.clone(),
                }),
                // A wheel step can't be held (the model makes such a mapping *Default*); a
                // wheel step to a pad does nothing in v1.
                Out::Nothing | Out::DpiHold(_) | Out::Pad(..) | Out::Macro { .. } => {}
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
            self.release(node_id, k, now, out);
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
        if let Some(pad) = &plan.pad {
            self.outputs.set_pad(pad.target, pad.full.clone());
        }
        n.plan = plan;
        n.device = device;
        n.failed = false;
        self.nodes.insert(node_id, n);
        self.apply_grabs(out);
    }

    /// Grabs what the plans want and releases what they no longer want, unless paused, and
    /// what key capture wants, paused or not (`SPEC.md` §5.2 Keys and keyboard layout). Each
    /// virtual device comes before its first grab.
    fn apply_grabs(&mut self, out: &mut Vec<Output>) {
        let active = self.paused.is_none() && !self.inactive;
        if active {
            self.make_pointers(out);
        }
        let capture = match &self.capture {
            Some(c) if c.listening && !self.inactive => c.nodes.clone(),
            _ => BTreeSet::new(),
        };
        for (&id, n) in &mut self.nodes {
            // A vendor node acts without a grab: its outputs need the virtual device.
            if active
                && n.plan.vendor
                && !n.plan.bindings.is_empty()
                && self.virtuals.insert(n.device)
            {
                out.push(Output::CreateVirtual(n.device));
            }
            // While paused or inactive, no node is grabbed for its plan (the full release
            // ungrabbed them all): a grab then is capture's.
            let plan = active && n.plan.grab;
            let capture = capture.contains(&id) && !n.plan.vendor;
            if plan && n.bare {
                // Capture's grab has no virtual device: once no field listens, it ends when
                // the keys are up, and the plan's grab follows the usual way (`ungrabbed`).
                if capture && n.ungrabbing {
                    n.ungrabbing = false;
                    out.push(Output::CaptureGrab(id)); // cancels the waiting ungrab
                } else if !capture && !n.ungrabbing {
                    n.ungrabbing = true;
                    out.push(Output::UngrabWhenUp(id));
                }
            } else if plan && n.ungrabbing {
                n.ungrabbing = false;
                out.push(Output::Grab(id)); // cancels the waiting ungrab
            } else if plan && !n.grabbed && !n.failed {
                let v = n.plan.pad.as_ref().map_or(n.device, |p| p.target);
                if self.virtuals.insert(v) {
                    out.push(Output::CreateVirtual(v));
                }
                n.grabbed = true;
                out.push(Output::Grab(id));
            } else if !plan && capture && (!n.bare || n.ungrabbing) {
                // Grabbed for capture alone: a new grab, or one the plan let go of, kept.
                n.bare = true;
                n.grabbed = true;
                n.ungrabbing = false;
                out.push(Output::CaptureGrab(id));
            } else if !plan && !capture && n.grabbed && !n.ungrabbing {
                // Until its keys are up, the node follows its new plan: passed through.
                n.ungrabbing = true;
                out.push(Output::UngrabWhenUp(id));
            }
            if plan
                && !n.bare
                && needs_companion(&n.plan, &self.macros)
                && self.companions.insert(n.device)
            {
                out.push(Output::CreateCompanion(n.device));
            }
        }
    }

    /// Makes the macro pointers that the plans' macros need, ahead of any run: KWin needs a
    /// moment to map a new device (`SPEC.md` §5.2 Virtual devices). Kept until a full release.
    fn make_pointers(&mut self, out: &mut Vec<Output>) {
        let mut needs = macros::Needs::default();
        for n in self.nodes.values() {
            if !(n.plan.grab || n.plan.vendor) || n.failed {
                continue;
            }
            for b in n.plan.bindings.values() {
                if let Out::Macro { id, .. } = &b.out
                    && let Some(m) = self.macros.get(id)
                {
                    let m = macros::needs(m);
                    needs.motion |= m.motion;
                    needs.position |= m.position;
                }
            }
        }
        // The absolute pointer is sized to the screen layout: none while it's unknown.
        let position = needs.position && self.layout.is_some();
        for (need, d) in [(needs.motion, MACRO_POINTER), (position, ABS_POINTER)] {
            if need && self.virtuals.insert(d) {
                out.push(Output::CreateVirtual(d));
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
        let bare = std::mem::take(&mut n.bare);
        n.forget_input();
        self.cancel(|a| a.origin.0 == node_id, out);
        self.handlers.retain(|(n, _), _| *n != node_id);
        if bare {
            // Its plan may want it grabbed now that capture is done with it.
            self.apply_grabs(out);
        }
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
        n.forget_input();
        if std::mem::take(&mut n.bare) {
            // Key capture goes on without it: it isn't asked for again, and it has no virtual
            // device to destroy.
            if let Some(c) = &mut self.capture {
                c.nodes.remove(&node_id);
            }
            return;
        }
        n.failed = true;
        let device = n.device;
        if !self.nodes.values().any(|n| n.device == device && n.grabbed)
            && self.virtuals.remove(&device)
        {
            self.companions.remove(&device);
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
        // Its virtual pad stays (`SPEC.md` §5.2 Controllers), with its sticks and triggers back
        // to rest.
        let pads: Vec<DeviceId> = self
            .nodes
            .values()
            .filter(|n| n.device == device)
            .filter_map(|n| n.plan.pad.as_ref().map(|p| p.target))
            .collect();
        for pad in pads {
            self.outputs.clear_axes(pad, out);
        }
        if self.companions.remove(&device) {
            out.push(Output::DestroyVirtual(device));
        }
        self.nodes.retain(|id, _| !nodes.contains(id)); // closed with the device: nothing to ungrab
        if let Some(c) = &mut self.capture {
            c.nodes.retain(|id| !nodes.contains(id));
        }
        self.companions.remove(&device);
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
            n.bare = false;
            if std::mem::take(&mut n.grabbed) {
                out.push(Output::Ungrab(id));
            }
        }
        // Key capture ends with every other grab (`SPEC.md` §5.2 Keys and keyboard layout).
        if self.capture.take().is_some_and(|c| c.listening) {
            out.push(Output::CaptureEnded { timed_out: false });
        }
        self.companions.clear();
        for device in std::mem::take(&mut self.virtuals) {
            self.outputs.forget(device);
            out.push(Output::DestroyVirtual(device));
        }
    }
}
