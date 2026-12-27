//! The service's control thread (ADR 0016): one `async-io` thread for the IPC server (ADR 0014),
//! udev hotplug and the slot map, the state file, and signals. It never touches input: the
//! engine and the readers run on their own threads.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_executor::LocalExecutor;
use async_io::{Async, Timer};
use async_signal::{Signal, Signals};
use futures_lite::{AsyncReadExt, AsyncWriteExt, StreamExt, future};
use ic_core::engine::{DeviceId, Engine, Input, NodeId, PauseReason, Refusal, Stream};
use ic_core::resolve;
use ic_core::resolve::{DeviceInfo, NodeInfo, variant_keys, vendor_code, vendor_codes};
use ic_core::session::{Request as SessionRequest, Session};
use ic_ipc::{
    ClientMessage, Decoder, DeviceStatus, ErrorCode, ErrorReply, Event, HELLO_MAX, Hello, Reply,
    Request, Role, ServiceMessage, Status, StreamEvent,
};
use ic_model::config::{Config, StartProfile};
use ic_model::forget::Forget;
use ic_model::icx::{Icx, Kind as IcxKind};
use ic_model::ids::SlotRef;
use ic_model::ids::{NO_PRESET, NO_PRESET_EXCEPT_GLOBAL};
use ic_model::mapping::PresetTarget;
use ic_model::names::{self, NameKind};
use ic_model::profile::Entry;
use ic_model::state::{Loaded, SlotState, State};

use crate::config_files::Store;
use crate::desktop::{Logind, Note, Notifier};
use crate::devices::{NodeKind, RawNode};
use crate::engine_thread::{self, Command, Report};
use crate::helper;
use crate::history::{SlotStep, Step};
use crate::kwin;
use crate::latency::Latency;
use crate::notify::notify;
use crate::own_dpi::OwnDpi;
use crate::registry::{Key, Registry};
use crate::safety::{Clock, Heartbeat, Safety};
use crate::tray;
use crate::{
    awake, config_files, device_thread, evdev, guard, nodes, paths, razer_thread, reader, slots,
};
use ic_definitions::{
    Capability, Definition, Kind, VirtualDevice, shipped_for, shipped_virtual_pad,
};
use ic_helper_proto::PadType;
use rustix::fs::inotify;

const KEY_MAX: u16 = 0x2ff;
/// The device module of keyboards with G-keys over HID++ (the G910's definition).
const G_KEYS_MODULE: &str = "logitech-g-keys";
/// The device module of the Naga Trinity: panel swaps (and DPI, ROADMAP M2 step 4b).
const NAGA_MODULE: &str = "razer-naga-trinity";
const REL_MAX: u16 = 0x0f;
const ABS_MAX: u16 = 0x3f;
/// A mouse's pointer node moves the cursor with it.
const REL_X: u16 = 0x00;
/// The gamepad's A: a controller without it has no standard roles (`SPEC.md` §5.2 Controllers).
const BTN_SOUTH: u16 = 0x130;

const VERSION: &str = ic_ipc::APP_VERSION;
/// The unit's `WatchdogSec=` (`SPEC.md` §5.2 Emergency stop and failures).
const WATCHDOG: Duration = Duration::from_secs(5);
/// How long a session must stay inactive before everything is released.
const INACTIVE_GRACE: Duration = Duration::from_secs(1);
/// The watchdog timeout while suspended.
const SLEEP_WATCHDOG: Duration = Duration::from_secs(24 * 3600);
/// How long a request waits for the engine before answering with an error.
const ENGINE_TIMEOUT: Duration = Duration::from_secs(2);
/// How often the service tries to reach a missing controller helper while a pad needs it.
const HELPER_RETRY: Duration = Duration::from_secs(2);
/// How many undo and redo labels the status carries: the title bar's Undo, Redo and list of
/// recent changes, which shows the whole history (`SPEC.md` §5.2 Undo and redo: the last 100).
const HISTORY_SHOWN: usize = 100;

/// Runs the service until SIGTERM or SIGINT.
pub fn run() -> ExitCode {
    match start().and_then(|(svc, listener)| serve(svc, listener)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// How long a recording may run (`SPEC.md` §5.1 Macros, recording limits).
const RECORDING_LIMIT: Duration = Duration::from_secs(10 * 60);

/// A recording under way: only one at a time (`SPEC.md` §5.1 Macros).
struct Recording {
    id: u64,
    /// The GUI recorder's; otherwise a quick recording.
    gui: bool,
    started: Instant,
    /// Why the service is stopping it; `None` until then (a full release ends it by itself).
    why: Option<Why>,
}

/// Why a recording stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// The user's Stop: the GUI's button, the quick-record shortcut, the tray.
    User,
    TimeLimit,
    /// The GUI went away during its recording: its steps are discarded.
    GuiGone,
}

/// A macro refused: why, the version refused and the layout epoch then.
type Refused = (Refusal, Arc<ic_model::macros::Macro>, u64);

/// The control thread's state. Single-threaded: plain `Cell`s and `RefCell`s, except the state
/// file's contents, which the safety thread also reads for the forced exit.
struct Service {
    engine: crossbeam_channel::Sender<Command>,
    /// Keystroke stream events from the engine, for the GUI.
    streams: async_channel::Receiver<Stream>,
    overflow: Arc<AtomicBool>,
    latency: Arc<Mutex<Latency>>,
    /// Device presets a button switched to, for the status.
    temporary: RefCell<BTreeMap<SlotRef, PresetTarget>>,
    reports: async_channel::Receiver<Report>,
    reader: reader::Handle,
    /// The device thread: vendor hidraw files (ADR 0016), and what it reports.
    hid: device_thread::Handle,
    hid_reports: async_channel::Receiver<device_thread::Report>,
    /// `inputplumber.service` is active (checked at start).
    inputplumber: Cell<bool>,
    /// The controller helper: the connection and what it hid for this service (`helper.rs`).
    helper: RefCell<helper::Link>,
    /// Wakes [`helper_loop`]: a new connection to watch, or one dropped.
    helper_kick: async_channel::Sender<()>,
    helper_kicked: async_channel::Receiver<()>,
    /// The Naga panel nodes: their device and slot.
    panels: RefCell<BTreeMap<NodeId, (DeviceId, SlotRef)>>,
    /// Mice's pointer nodes, and the slots whose pointer speed hint is waiting for the GUI
    /// (`SPEC.md` §5.2 Virtual devices).
    pointer_nodes: RefCell<BTreeMap<NodeId, SlotRef>>,
    pointer_hints: RefCell<BTreeSet<SlotRef>>,
    /// The Razer worker (DPI), each mouse's own DPI across restarts, and the key of each mouse
    /// in that file.
    razer: razer_thread::Handle,
    own_dpi: RefCell<OwnDpi>,
    dpi_keys: RefCell<BTreeMap<DeviceId, String>>,
    state: Arc<Mutex<State>>,
    state_file: PathBuf,
    paused: Cell<Option<PauseReason>>,
    registry: RefCell<Registry>,
    /// Each connected device's id for the reader and the engine.
    ids: RefCell<BTreeMap<Key, DeviceId>>,
    /// Each controller's open joystick node, for Identify: a hidden pad's node can't be opened
    /// again (`SPEC.md` §5.2 Ghost controller).
    joysticks: RefCell<BTreeMap<DeviceId, Arc<fs::File>>>,
    /// Each open node's device and what the engine thread last reported about it.
    nodes: RefCell<BTreeMap<NodeId, (DeviceId, NodeState)>>,
    /// The configuration files and what the session was last given from them.
    store: Option<RefCell<Store>>,
    /// The GUI's undo history (ADR 0022).
    history: RefCell<crate::history::History>,
    /// The history's labels as the GUI was last told them (`Status::undo`, `Status::redo`).
    history_shown: RefCell<(Vec<String>, Vec<String>)>,
    /// The generic definitions known this session and their type files (`types.rs`).
    types: RefCell<crate::types::Types>,
    /// Slots whose virtual pad is kept while their real pad is away (`SPEC.md` §5.2
    /// Controllers), as the session last reported them.
    kept: RefCell<Vec<SlotRef>>,
    /// Each virtual pad's number and slot, for *Show all devices* and player numbers.
    pads: RefCell<BTreeMap<u32, Option<SlotRef>>>,
    /// The DPI each mouse is on, as last written or read, for the status.
    dpi_now: RefCell<BTreeMap<DeviceId, u32>>,
    config: RefCell<Arc<Config>>,
    /// The active profile, for the status.
    active: RefCell<Option<String>>,
    logind: Option<Logind>,
    /// The user's session is active (`SPEC.md` §5.2 Profiles and state): devices are opened
    /// only then.
    session_active: Cell<bool>,
    /// Between logind's `PrepareForSleep(true)` and `(false)`.
    sleeping: Cell<bool>,
    /// When the last `PrepareForSleep(false)` arrived.
    woke_at: Cell<Option<Instant>>,
    /// Notifications to show, in order (`notify_loop`).
    notes: async_channel::Sender<(Note, String, String)>,
    notes_rx: async_channel::Receiver<(Note, String, String)>,
    next_id: Cell<u32>,
    clock: Arc<Clock>,
    reader_beat: Arc<Heartbeat>,
    engine_beat: Arc<Heartbeat>,
    /// State events for the connected GUI (one at most).
    gui: RefCell<Option<async_channel::Sender<Event>>>,
    socket: PathBuf,
    marker: PathBuf,
    /// The KWin bridge, once connected (ADR 0017).
    bridge: RefCell<Option<Rc<kwin::Bridge>>>,
    /// Counts screen layout changes: a refused macro is notified again after one.
    layout_epoch: Cell<u64>,
    /// Macros already refused, with why, their version and the layout then: notified once
    /// (`SPEC.md` §5.2 Macros).
    refused: RefCell<BTreeMap<String, Refused>>,
    recording: RefCell<Option<Recording>>,
    next_recording: Cell<u64>,
    /// The steps of the GUI recording whose Stop is being answered.
    stopped: RefCell<Option<Vec<ic_model::macros::Step>>>,
    /// Mouse presses of the recording that need the cursor position: (recording, index).
    cursor_asks: async_channel::Sender<(u64, usize)>,
    cursor_asked: async_channel::Receiver<(u64, usize)>,
    /// Presses of the quick-record shortcut, with the modifiers to trim.
    quick_presses: async_channel::Sender<Vec<u16>>,
    quick_pressed: async_channel::Receiver<Vec<u16>>,
    /// The GUI's stream of physical inputs is on.
    stream_inputs: Cell<bool>,
    /// A key field of the GUI listens (`SPEC.md` §5.2 Keys and keyboard layout).
    capturing: Cell<bool>,
    /// Wakes [`tray_loop`]: the state the tray shows may have changed.
    tray_kick: async_channel::Sender<()>,
    tray_kicked: async_channel::Receiver<()>,
    /// What the user picked in the tray menu ([`tray_action_loop`]).
    tray_picks: async_channel::Sender<tray::Picked>,
    tray_picked: async_channel::Receiver<tray::Picked>,
    /// Whether a desktop tray has the icon; `None` while the icon is hidden or couldn't start.
    tray_online: RefCell<Option<Arc<AtomicBool>>>,
    /// The tray's *Quit*: [`serve`] stops the service.
    quit: async_channel::Sender<()>,
    quit_rx: async_channel::Receiver<()>,
}

/// Startup order (ADR 0016): the state file, the crash-loop guard, the threads, then the
/// devices. (Putting the G910 back in hardware mode comes here with M2.)
fn start() -> Result<(Rc<Service>, Async<UnixListener>), String> {
    tracing::info!("input-configurator-service {VERSION} starting");
    let runtime = paths::runtime_dir()?;
    let state_file = paths::state_dir()?.join("state.toml");
    let (mut state, mut paused) = load_state(&state_file);
    // The user's graphical session, from logind (`SPEC.md` §4.2 rule 5, ADR 0016).
    let logind = match async_io::block_on(Logind::connect()) {
        Ok(l) => Some(l),
        Err(e) => {
            tracing::warn!("logind isn't reachable ({e}): no suspend or session handling");
            None
        }
    };
    let session = logind
        .as_ref()
        .map_or_else(|| "unknown".to_owned(), |l| l.session_id.clone());

    let marker = runtime.join("running");
    let exits = runtime.join("abnormal-exits.toml");
    let read = |p: &Path| paths::read_optional(p).ok().flatten();
    let decision = guard::on_start(
        read(&marker).as_deref(),
        read(&exits).as_deref(),
        &session,
        std::process::id(),
        paths::boottime_secs(),
    );
    for (path, text) in [(&exits, &decision.exits), (&marker, &decision.marker)] {
        if let Err(e) = paths::write_atomic(path, text) {
            tracing::warn!("crash-loop guard: {e}");
        }
    }
    if decision.recent > 0 {
        tracing::warn!("{} abnormal exits in the last 5 minutes", decision.recent);
    }
    if decision.trip {
        paused = Some(PauseReason::CrashLoop);
        state.paused = true;
        if let Err(e) = paths::write_atomic(&state_file, &state.to_toml()) {
            tracing::error!("couldn't save the paused state: {e}");
        }
    }
    let (store, config, active) = load_config(&mut state, &state_file, &mut paused);
    let config = Arc::new(config);
    let variants: BTreeMap<SlotRef, String> = state
        .slots
        .iter()
        .filter_map(|(k, v)| Some((SlotRef::parse(k)?, v.variant.clone()?)))
        .collect();
    if let Some(reason) = paused {
        tracing::warn!("starting {}", reason.describe());
    }
    if let Some(a) = &active {
        tracing::info!("profile: {}", profile_name(&config, a));
    }
    let state = Arc::new(Mutex::new(state));

    let clock = Arc::new(Clock::new());
    let (reader_beat, engine_beat) = (
        Arc::new(Heartbeat::default()),
        Arc::new(Heartbeat::default()),
    );
    reader_beat.beat(&clock);
    engine_beat.beat(&clock);
    let safety = {
        let (state, file) = (state.clone(), state_file.clone());
        Safety::spawn(clock.clone(), move || save_paused_now(&state, &file))
            .map_err(|e| format!("can't start the safety thread: {e}"))?
    };
    let (cmd_tx, cmd_rx) = crossbeam_channel::bounded(256);
    let (ev_tx, ev_rx) = crossbeam_channel::bounded(4096);
    let (em_tx, em_rx) = crossbeam_channel::bounded(1);
    let (rep_tx, rep_rx) = async_channel::bounded(256);
    // ADR 0014: 1,024 stream events at most between the engine and the IPC side.
    let (stream_tx, stream_rx) = async_channel::bounded(1024);
    let overflow = Arc::new(AtomicBool::new(false));
    let latency = Arc::new(Mutex::new(Latency::default()));
    let (dev_tx, dev_rx) = async_channel::bounded(64);
    let razer = razer_thread::spawn(dev_tx.clone())
        .map_err(|e| format!("can't start the Razer worker: {e}"))?;
    let hid = device_thread::spawn(ev_tx.clone(), dev_tx)
        .map_err(|e| format!("can't start the device thread: {e}"))?;
    let own_dpi = OwnDpi::load(&runtime.join("dpi.toml"), &session);
    let reader = reader::spawn(reader::Setup {
        events: ev_tx,
        emergency: em_tx,
        safety: safety.clone(),
        clock: clock.clone(),
        heartbeat: reader_beat.clone(),
        pause_key: None,
    })
    .map_err(|e| format!("can't start the reader thread: {e}"))?;
    engine_thread::spawn(
        Session::new(
            Engine::new(paused, engine_thread::seed()),
            config.clone(),
            active.clone(),
            variants,
        ),
        reader.clone(),
        engine_thread::Vendor {
            hid: hid.clone(),
            razer: razer.clone(),
        },
        engine_thread::Channels {
            emergency: em_rx,
            events: ev_rx,
            commands: cmd_rx,
            reports: rep_tx,
            streams: stream_tx,
            overflow: overflow.clone(),
            latency: latency.clone(),
        },
        safety,
        clock.clone(),
        engine_beat.clone(),
    )
    .map_err(|e| format!("can't start the engine thread: {e}"))?;

    let registry = Registry::start(&session)?;
    let (notes_tx, notes_rx) = async_channel::unbounded();
    let (kick_tx, kick_rx) = async_channel::bounded(1);
    let socket = runtime.join(ic_ipc::SOCKET);
    let (cursor_asks, cursor_asked) = async_channel::unbounded();
    let (quick_presses, quick_pressed) = async_channel::unbounded();
    let (tray_kick, tray_kicked) = async_channel::bounded(1);
    let (tray_picks, tray_picked) = async_channel::unbounded();
    let (quit, quit_rx) = async_channel::bounded(1);
    let listener = bind(&socket)?;
    let svc = Rc::new(Service {
        engine: cmd_tx,
        streams: stream_rx,
        overflow,
        latency,
        temporary: RefCell::new(BTreeMap::new()),
        reports: rep_rx,
        reader,
        hid,
        hid_reports: dev_rx,
        inputplumber: Cell::new(false),
        helper: RefCell::default(),
        helper_kick: kick_tx,
        helper_kicked: kick_rx,
        panels: RefCell::new(BTreeMap::new()),
        pointer_nodes: RefCell::new(BTreeMap::new()),
        pointer_hints: RefCell::new(BTreeSet::new()),
        razer,
        own_dpi: RefCell::new(own_dpi),
        dpi_keys: RefCell::new(BTreeMap::new()),
        state,
        state_file,
        paused: Cell::new(paused),
        registry: RefCell::new(registry),
        ids: RefCell::new(BTreeMap::new()),
        joysticks: RefCell::new(BTreeMap::new()),
        nodes: RefCell::new(BTreeMap::new()),
        store: store.map(RefCell::new),
        history: RefCell::new(crate::history::History::default()),
        history_shown: RefCell::default(),
        types: RefCell::default(),
        kept: RefCell::new(Vec::new()),
        pads: RefCell::new(BTreeMap::new()),
        dpi_now: RefCell::new(BTreeMap::new()),
        logind,
        session_active: Cell::new(true),
        sleeping: Cell::new(false),
        woke_at: Cell::new(None),
        notes: notes_tx,
        notes_rx,
        config: RefCell::new(config),
        active: RefCell::new(active.clone()),
        next_id: Cell::new(1),
        clock,
        reader_beat,
        engine_beat,
        gui: RefCell::new(None),
        socket,
        marker,
        bridge: RefCell::new(None),
        layout_epoch: Cell::new(0),
        refused: RefCell::new(BTreeMap::new()),
        recording: RefCell::new(None),
        next_recording: Cell::new(1),
        stopped: RefCell::new(None),
        cursor_asks,
        cursor_asked,
        quick_presses,
        quick_pressed,
        stream_inputs: Cell::new(false),
        capturing: Cell::new(false),
        tray_kick,
        tray_kicked,
        tray_picks,
        tray_picked,
        tray_online: RefCell::new(None),
        quit,
        quit_rx,
    });
    if let Some(l) = &svc.logind {
        svc.session_active.set(async_io::block_on(l.active()));
    }
    // Type files at start (`SPEC.md` §6.5): written, grown or deleted before the devices open
    // with their definitions.
    svc.sync_types(true);
    let keys: Vec<Key> = svc.registry.borrow().keys();
    if svc.session_active.get() {
        svc.open_devices(&keys);
    }
    tracing::info!("{} devices connected", keys.len());
    // Starting paused because it was paused: the tray shows it, or a notification when the
    // tray icon can't be seen ([`starting_paused`]).
    if let Some(reason) = paused.filter(|r| *r != PauseReason::Saved) {
        svc.note_paused(reason);
    }
    svc.note_files();
    Ok((svc, listener))
}

/// What the engine thread last reported about a node.
#[derive(Clone, Debug, PartialEq, Eq)]
enum NodeState {
    Open,
    /// The codes held when the grab started waiting.
    Waiting(Vec<u16>),
    Grabbed,
    Failed(String),
    /// It couldn't be opened for lack of access (`SPEC.md` §6.3 *Fix device access*).
    NoAccess(String),
}

/// A profile's displayed name.
fn profile_name(config: &Config, id: &str) -> String {
    config.profiles.get(id).map_or_else(
        || id.to_owned(),
        |p| names::display_name(&p.name, NameKind::Profile),
    )
}

/// Loads the configuration folder and picks the profile to start on (`SPEC.md` §5.2 Profiles
/// and state, Emergency stop and failures). Problems are logged; notifications come with
/// ROADMAP M1 step 5.
fn load_config(
    state: &mut State,
    state_file: &Path,
    paused: &mut Option<PauseReason>,
) -> (Option<Store>, Config, Option<String>) {
    let dir = match config_files::config_dir() {
        Ok(d) => d,
        Err(e) => {
            tracing::error!("{e}: no configuration, every device stays native");
            return (None, Config::default(), None);
        }
    };
    let mut store = Store::new(dir);
    for m in store.scan().messages {
        tracing::warn!("{m}");
    }
    if store.settings_unreadable() && paused.is_none() {
        *paused = Some(PauseReason::UnreadableSettings);
    }
    let config = store.config();
    let mut save = false;
    let active =
        match config.start_profile(state.last_profile.as_deref(), &store.unreadable_profiles()) {
            StartProfile::Last(id) | StartProfile::First(id) => Some(id),
            StartProfile::Fallback { id, keep_last } => {
                tracing::warn!(
                    "the last active profile {}: using {}",
                    if keep_last {
                        "can't be read"
                    } else {
                        "no longer exists"
                    },
                    profile_name(&config, &id)
                );
                if !keep_last {
                    state.last_profile = Some(id.clone());
                    save = true;
                }
                Some(id)
            }
            StartProfile::None => match store.create_default_profile() {
                Ok(id) => {
                    tracing::info!("no profile: created one");
                    state.last_profile = Some(id.clone());
                    save = true;
                    Some(id)
                }
                Err(e) => {
                    tracing::error!("can't create the default profile: {e}");
                    None
                }
            },
        };
    if save && let Err(e) = paths::write_atomic(state_file, &state.to_toml()) {
        tracing::error!("couldn't save the active profile: {e}");
    }
    let config = store.config();
    (Some(store), config, active)
}

/// The forced exit's save (safety thread): the state with `paused = true`. If the control
/// thread holds the lock, a minimal file still says paused.
fn save_paused_now(state: &Mutex<State>, file: &Path) {
    let text = match state.try_lock() {
        Ok(mut s) => {
            s.paused = true;
            s.to_toml()
        }
        Err(_) => State {
            paused: true,
            ..State::new()
        }
        .to_toml(),
    };
    if let Err(e) = paths::write_atomic(file, &text) {
        tracing::error!("couldn't save the paused state: {e}");
    }
}

/// Reads the state file (`SPEC.md` §5.2 Emergency stop and failures): missing means not paused;
/// unreadable means kept as `state.toml.broken` and starting paused, with a fresh file saying so,
/// so a restart before any other write still starts paused.
fn load_state(path: &Path) -> (State, Option<PauseReason>) {
    let text = match paths::read_optional(path) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!("{e}");
            Some(String::new()) // unreadable: treated as broken below
        }
    };
    match State::load(text.as_deref()) {
        Loaded::Read(s) => {
            let paused = s.paused.then_some(PauseReason::Saved);
            (s, paused)
        }
        Loaded::Missing(s) => (s, None),
        Loaded::Broken { state, error } => {
            tracing::warn!("the state file can't be read ({error})");
            match config_files::keep_broken(path) {
                Ok(kept) => tracing::warn!("kept it as {}", kept.display()),
                Err(e) => tracing::warn!("couldn't keep it: {e}"),
            }
            if let Err(e) = paths::write_atomic(path, &state.to_toml()) {
                tracing::warn!("{e}");
            }
            (state, Some(PauseReason::UnreadableState))
        }
    }
}

/// Binds the socket; a stale one (no service answers) is replaced.
fn bind(path: &Path) -> Result<Async<UnixListener>, String> {
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(format!(
                "another service already listens on {}",
                path.display()
            ));
        }
        let _ = fs::remove_file(path);
    }
    let listener =
        Async::<UnixListener>::bind(path).map_err(|e| format!("{}: {e}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(listener)
}

fn serve(svc: Rc<Service>, listener: Async<UnixListener>) -> Result<(), String> {
    let mut signals =
        Signals::new([Signal::Term, Signal::Int]).map_err(|e| format!("signals: {e}"))?;
    let ex = LocalExecutor::new();
    async_io::block_on(ex.run(async {
        ex.spawn(report_loop(svc.clone())).detach();
        ex.spawn(device_report_loop(svc.clone())).detach();
        ex.spawn(inputplumber_check(svc.clone())).detach();
        ex.spawn(helper_loop(svc.clone())).detach();
        ex.spawn(hotplug_loop(svc.clone())).detach();
        ex.spawn(watchdog_loop(svc.clone())).detach();
        ex.spawn(config_loop(svc.clone())).detach();
        ex.spawn(notify_loop(svc.clone())).detach();
        ex.spawn(stream_loop(svc.clone())).detach();
        ex.spawn(session_loop(svc.clone())).detach();
        ex.spawn(sleep_loop(svc.clone())).detach();
        ex.spawn(bridge_loop(svc.clone())).detach();
        ex.spawn(recording_loop(svc.clone())).detach();
        ex.spawn(tray_loop(svc.clone())).detach();
        ex.spawn(tray_action_loop(svc.clone())).detach();
        ex.spawn(starting_paused(svc.clone())).detach();
        svc.finish_restore().await;
        notify("READY=1");
        tracing::info!("ready");

        let accept = async {
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => ex.spawn(client(svc.clone(), stream)).detach(),
                    Err(e) => tracing::warn!("accept: {e}"),
                }
            }
        };
        let signal = async {
            let name = match signals.next().await {
                Some(Ok(Signal::Int)) => "SIGINT",
                _ => "SIGTERM",
            };
            tracing::info!("{name}: stopping");
        };
        let quit = async {
            let _ = svc.quit_rx.recv().await;
            notify("STOPPING=1");
        };
        future::or(accept, future::or(signal, quit)).await;
        svc.clean_exit().await;
    }));
    Ok(())
}

impl Service {
    /// Sends a command to the engine and waits until it's done (2 s at most).
    async fn engine_do(&self, input: Input) -> Result<(), String> {
        self.session_do(SessionRequest::Engine(input)).await
    }

    /// Sends a request to the session and waits until it's done (2 s at most).
    async fn session_do(&self, request: SessionRequest) -> Result<(), String> {
        let (done, wait) = async_channel::bounded(1);
        self.engine
            .try_send(Command::Do {
                request,
                done: Some(done),
            })
            .map_err(|_| "the engine isn't answering".to_string())?;
        let finished = future::or(async { wait.recv().await.is_ok() }, async {
            awake::after(ENGINE_TIMEOUT).await;
            false
        })
        .await;
        // Reports sent before `done` are applied now, so the caller sees their effect.
        while let Ok(r) = self.reports.try_recv() {
            self.apply(r);
        }
        if finished {
            Ok(())
        } else {
            Err("the engine didn't answer within 2 s".into())
        }
    }

    fn apply(&self, report: Report) {
        match report {
            Report::Paused(p) => {
                self.paused.set(p);
                match p {
                    Some(r) => tracing::info!("{}", r.describe()),
                    None => tracing::info!("remapping resumed"),
                }
                if p == Some(PauseReason::EmergencyStop) {
                    self.note_paused(PauseReason::EmergencyStop);
                }
                self.broadcast();
            }
            Report::SavePaused(paused) => {
                let text = {
                    let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    s.paused = paused;
                    s.to_toml()
                };
                if let Err(e) = paths::write_atomic(&self.state_file, &text) {
                    tracing::error!("couldn't save the paused state: {e}");
                }
            }
            Report::Waiting(n, keys) => {
                tracing::info!("node {n}: waiting for its keys to be released");
                self.node_state(n, NodeState::Waiting(keys));
            }
            Report::Grabbed(n) => {
                tracing::info!("node {n} grabbed");
                let pointer = self.pointer_nodes.borrow().get(&n).cloned();
                if let Some(slot) = pointer {
                    self.pointer_grabbed(&slot);
                }
                self.node_state(n, NodeState::Grabbed);
            }
            Report::Ungrabbed(n) => {
                tracing::info!("node {n} released");
                self.node_state(n, NodeState::Open);
            }
            Report::GrabFailed(n, why) => {
                tracing::warn!("node {n} stays native: {why}");
                self.node_state(n, NodeState::Failed(why));
            }
            Report::ProfileSelected { id, by_button } => {
                tracing::info!(
                    "profile {} selected{}",
                    profile_name(&self.config.borrow(), &id),
                    if by_button { " from a button" } else { "" }
                );
                *self.active.borrow_mut() = Some(id.clone());
                self.temporary.borrow_mut().clear();
                self.broadcast();
                if by_button && self.config.borrow().settings.notify_profile_switch {
                    let name = profile_name(&self.config.borrow(), &id);
                    self.note(Note::Switch, format!("Profile: {name}"), String::new());
                }
                let text = {
                    let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    s.last_profile = Some(id);
                    s.to_toml()
                };
                if let Err(e) = paths::write_atomic(&self.state_file, &text) {
                    tracing::error!("couldn't save the active profile: {e}");
                }
            }
            Report::Virtualised { types, devices } => {
                {
                    let mut link = self.helper.borrow_mut();
                    link.types = types;
                    link.devices = devices;
                }
                self.sync_helper();
            }
            Report::PadsHeld(slots) => {
                self.registry
                    .borrow_mut()
                    .hold_slots(slots.iter().map(|s| (s.type_id.clone(), s.slot)).collect());
                *self.kept.borrow_mut() = slots;
                self.broadcast();
            }
            Report::Pads(pads) => {
                let new: BTreeMap<u32, Option<SlotRef>> = pads.into_iter().collect();
                // A pad that isn't Xbox-type now drives a virtual pad: it loses its own features
                // (`SPEC.md` §5.2 Controllers). The GUI warns before a change it makes; this covers
                // the rest (a hotplug, a button's profile switch).
                let fresh: Vec<SlotRef> = {
                    let old = self.pads.borrow();
                    new.values()
                        .flatten()
                        .filter(|s| !old.values().any(|o| o.as_ref() == Some(*s)))
                        .filter(|s| !shipped_for_type(&s.type_id).is_some_and(|d| d.xbox_type))
                        .cloned()
                        .collect()
                };
                *self.pads.borrow_mut() = new;
                for slot in fresh {
                    tracing::info!("{slot}: seen as an Xbox pad while remapped");
                    self.note(
                        Note::Pad,
                        format!("{} is seen as an Xbox pad", self.slot_label(&slot)),
                        "While remapped it has no gyro, touchpad or PlayStation features.".into(),
                    );
                }
                self.broadcast();
            }
            Report::DpiApplied { device, dpi } => {
                self.dpi_now.borrow_mut().insert(device, dpi);
                self.broadcast();
            }
            Report::MacroRefused { id, reason } => self.macro_refused(&id, reason),
            Report::RecordCursor { id, index } => {
                let _ = self.cursor_asks.try_send((id, index));
            }
            Report::QuickRecord { trim } => {
                let _ = self.quick_presses.try_send(trim);
            }
            Report::RecordingEnded { id, steps } => self.recording_ended(id, steps),
            Report::CaptureEnded { timed_out } => {
                tracing::info!(
                    "key capture ended ({})",
                    if timed_out {
                        "10 s without a key"
                    } else {
                        "a full release or suspend"
                    }
                );
                self.capturing.set(false);
                self.observe();
                if let Some(gui) = self.gui.borrow().as_ref() {
                    let _ = gui.try_send(Event::CaptureEnded { timed_out });
                }
            }
            Report::DpiChanged { slot, dpi, stage } => {
                tracing::info!("{}: DPI {dpi}, stage {stage}", self.slot_name(&slot));
                if self.config.borrow().settings.notify_dpi_change {
                    self.note(
                        Note::Dpi,
                        format!("DPI {dpi}, stage {stage}"),
                        String::new(),
                    );
                }
            }
            Report::VariantSelected { slot, variant } => {
                self.panel_in_use(&slot, &variant, "a key only that panel has", false);
            }
            Report::PresetSwitched { slot, preset } => {
                self.temporary
                    .borrow_mut()
                    .insert(slot.clone(), preset.clone());
                self.broadcast();
                let config = self.config.borrow();
                let preset = match &preset {
                    PresetTarget::NoPreset => "No preset".to_owned(),
                    PresetTarget::NoPresetExceptGlobal => {
                        "No preset (except Global buttons)".to_owned()
                    }
                    PresetTarget::Preset(id) => config
                        .preset(&slot.type_id, id)
                        .map_or_else(|| id.clone(), |p| p.name.clone()),
                };
                let device = self.slot_name(&slot);
                tracing::info!("{device}: preset {preset} for this session");
                if config.settings.notify_profile_switch {
                    self.note(
                        Note::Switch,
                        format!("{device}: {preset}"),
                        "For this session; selecting a profile ends it.".into(),
                    );
                }
            }
        }
    }

    /// Opens the keyboard nodes of these devices for the reader: every node with Ctrl, Alt or
    /// Backspace, grabbed or not, so the emergency stop works on any keyboard (`SPEC.md` §5.1
    /// Safety). Nothing is grabbed here.
    fn open_devices(&self, keys: &[Key]) {
        let registry = self.registry.borrow();
        for key in keys {
            let Some(c) = registry.get(key) else { continue };
            let id = self.next_id.get();
            self.next_id.set(id + 1);
            self.ids.borrow_mut().insert(key.clone(), id);
            // Shipped, else the generic type's: its type file's with the device's codes merged
            // in (`SPEC.md` §6.5 lookup order). The core treats a generic definition like none
            // (no roles table, listed inputs, DPI or virtual pad identity); the GUI uses it.
            let definition = if c.device.shipped {
                shipped_for(c.device.bus, c.device.vid, c.device.pid).map(|d| Arc::new(d.clone()))
            } else {
                self.types
                    .borrow()
                    .definition(&c.device.type_id)
                    .map(|d| Arc::new(d.clone()))
            };
            // A broken type file with no last good version: the type's devices stay native
            // (`SPEC.md` §5.2). Checked when the device opens: a file fixed later takes
            // effect at its next connection or the next start.
            let native = !c.device.shipped
                && self.store.as_ref().is_some_and(|s| {
                    s.borrow()
                        .type_file(&c.device.type_id)
                        .is_some_and(|f| f.good.is_none())
                });
            if native {
                tracing::warn!(
                    "{}: its type file can't be read, so it stays native",
                    c.device.name
                );
            }
            // A controller's virtual device is its virtual pad (its identity from data, Xbox
            // 360 by default); its keyboard and mouse outputs go to a companion (`SPEC.md`
            // §5.2 Controllers, Virtual devices).
            let controller = c.device.kind == Kind::Controller;
            let pad = controller
                .then(|| {
                    let id = definition
                        .as_ref()
                        .and_then(|d| d.virtual_pad.clone())
                        .unwrap_or_else(|| "xbox360".to_owned());
                    shipped_virtual_pad(&id)
                })
                .flatten();
            let identity = if controller {
                VirtualDevice::companion
            } else {
                VirtualDevice::for_device
            };
            let _ = self.engine.try_send(Command::Device {
                id,
                identity: identity(
                    &c.device.name,
                    &c.device.type_id,
                    c.slot,
                    c.device.vid,
                    c.device.pid,
                ),
                pad,
            });
            let mut opened = 0;
            let mut infos = Vec::new();
            // Keyboard nodes for the emergency stop, and every node with a role, which the
            // session may grab. Nothing is grabbed here.
            for node in &c.device.nodes {
                if node.raw.kind == NodeKind::Hidraw {
                    if let (Some(def), Some(role)) = (&definition, &node.role)
                        && def.module.as_deref() == Some(NAGA_MODULE)
                        && role == "dpi"
                    {
                        match (open_hidraw(&node.raw.devnode), slots::device_key(&c.device)) {
                            (Ok(file), Some(key)) => {
                                self.dpi_keys.borrow_mut().insert(id, key);
                                self.razer
                                    .send(razer_thread::Command::Add { device: id, file });
                            }
                            (Err(e), _) => tracing::warn!("{}: {e}", node.raw.devnode),
                            (_, None) => {
                                tracing::warn!("{}: no serial or port path", c.device.name)
                            }
                        }
                    } else if let (Some(def), Some(role)) = (&definition, &node.role)
                        && def.module.as_deref() == Some(NAGA_MODULE)
                        && role == "panel"
                    {
                        let node_id = self.next_id.get();
                        self.next_id.set(node_id + 1);
                        match open_hidraw(&node.raw.devnode) {
                            Ok(file) => {
                                let slot = SlotRef::new(c.device.type_id.clone(), c.slot);
                                self.panels.borrow_mut().insert(node_id, (id, slot));
                                self.hid.send(device_thread::Command::AddPanel {
                                    node: node_id,
                                    file,
                                });
                            }
                            Err(e) => tracing::warn!("{}: {e}", node.raw.devnode),
                        }
                    } else if let (Some(def), Some(role)) = (&definition, &node.role)
                        && def.module.as_deref() == Some(G_KEYS_MODULE)
                        && role == "hidpp"
                    {
                        let node_id = self.next_id.get();
                        self.next_id.set(node_id + 1);
                        match self.add_g_keys(node_id, id, &node.raw.devnode, def, role) {
                            Ok(info) => {
                                self.nodes
                                    .borrow_mut()
                                    .insert(node_id, (id, NodeState::Open));
                                infos.push(info);
                            }
                            Err(e) => tracing::warn!("{}: {e}", node.raw.devnode),
                        }
                    }
                    continue;
                }
                let keyboard = nodes::is_keyboard(&node.raw);
                // A node udev doesn't class as a keyboard, key, mouse or joystick node (e.g. a
                // keyboard's `abs MISC`-only or *System Multi Axis* node) is left alone: the
                // access rule doesn't cover it, so opening it would be a lasting "no access"
                // that *Fix device access* can't fix, and it has no input to remap (`SPEC.md`
                // §6.3).
                if node.raw.kind != NodeKind::Event
                    || node.raw.capabilities.is_empty()
                    || (!keyboard && (node.role.is_none() || native))
                {
                    continue;
                }
                let node_id = self.next_id.get();
                self.next_id.set(node_id + 1);
                let joystick =
                    controller && !native && node.raw.capabilities.contains(&Capability::Joystick);
                let hidden = joystick.then(|| self.helper_open(&node.raw)).flatten();
                match nodes::attach(&node.raw, hidden, node_id, id, &self.reader, &self.engine) {
                    Ok(file) => {
                        if joystick {
                            self.joysticks.borrow_mut().insert(id, file.clone());
                        }
                        // Keys that show which panel is attached, grabbed or not.
                        if let (Some(def), Some(role)) = (&definition, &node.role) {
                            let codes = variant_keys(def, role);
                            if !codes.is_empty() {
                                self.reader
                                    .send(reader::Command::Notice { id: node_id, codes });
                            }
                        }
                        opened += usize::from(keyboard);
                        if c.device.kind == ic_definitions::Kind::Mouse && node.raw.rel.has(REL_X) {
                            self.pointer_nodes
                                .borrow_mut()
                                .insert(node_id, SlotRef::new(c.device.type_id.clone(), c.slot));
                        }
                        self.nodes
                            .borrow_mut()
                            .insert(node_id, (id, NodeState::Open));
                        infos.push(NodeInfo {
                            id: node_id,
                            role: node.role.clone().filter(|_| !native),
                            vendor: false,
                            axes: axis_ranges(&node.raw, &file),
                            keys: (0..=KEY_MAX).filter(|c| node.raw.keys.has(*c)).collect(),
                            rel: (0..=REL_MAX).filter(|c| node.raw.rel.has(*c)).collect(),
                        });
                    }
                    Err(e) => {
                        tracing::warn!("{}: {e}", node.raw.devnode);
                        if e.kind() == std::io::ErrorKind::PermissionDenied {
                            self.nodes.borrow_mut().insert(
                                node_id,
                                (id, NodeState::NoAccess(node.raw.devnode.clone())),
                            );
                        }
                    }
                }
            }
            if opened > 0 {
                tracing::info!(
                    "{} (slot {}): reading {opened} keyboard nodes",
                    c.device.name,
                    c.slot
                );
            }
            let _ = self
                .engine
                .try_send(Command::request(SessionRequest::AddDevice {
                    id,
                    info: DeviceInfo {
                        slot: SlotRef::new(c.device.type_id.clone(), c.slot),
                        definition,
                        nodes: infos,
                    },
                }));
        }
    }

    /// Opens a G910's HID++ node for the device thread, which puts the keyboard back in
    /// hardware mode at once (`SPEC.md` §5.2 Device state after an abnormal exit).
    fn add_g_keys(
        &self,
        node_id: NodeId,
        device: DeviceId,
        devnode: &str,
        def: &Definition,
        role: &str,
    ) -> std::io::Result<NodeInfo> {
        let file = open_hidraw(devnode)?;
        let codes: Vec<(String, u16)> = def
            .inputs
            .iter()
            .filter_map(|i| {
                let (r, name) = i.id.split_once('/')?;
                (r == role).then(|| Some((name.to_owned(), vendor_code(def, role, name)?)))?
            })
            .collect();
        let _ = self.engine.try_send(Command::VendorNode {
            id: node_id,
            device,
        });
        self.hid.send(device_thread::Command::AddGKeys {
            node: node_id,
            file,
            codes,
        });
        Ok(NodeInfo {
            id: node_id,
            role: Some(role.to_owned()),
            vendor: true,
            keys: vendor_codes(def, role),
            rel: BTreeSet::new(),
            axes: BTreeMap::new(),
        })
    }

    /// *Identify*: two 300 ms rumble pulses on the slot's pad (`SPEC.md` §5.2 Controllers),
    /// on a thread of its own, through a second file on its joystick node.
    fn identify(&self, slot: &str) -> Result<(), String> {
        let slot =
            SlotRef::parse(slot).ok_or_else(|| format!("`{slot}` isn't <type-id>/<slot>"))?;
        let registry = self.registry.borrow();
        let (key, c) = registry
            .connected()
            .into_iter()
            .find(|(_, c)| c.device.type_id == slot.type_id && c.slot == slot.slot)
            .ok_or_else(|| format!("no controller connected in slot {slot}"))?;
        // The node the service holds open (a hidden pad's can't be opened again), else its own.
        let open = self
            .ids
            .borrow()
            .get(key)
            .and_then(|id| self.joysticks.borrow().get(id).cloned());
        let file = match open {
            Some(f) => f,
            None => {
                let devnode = c
                    .device
                    .nodes
                    .iter()
                    .find(|n| n.raw.capabilities.contains(&Capability::Joystick))
                    .map(|n| n.raw.devnode.clone())
                    .ok_or_else(|| format!("no controller connected in slot {slot}"))?;
                Arc::new(evdev::open(Path::new(&devnode)).map_err(|e| format!("{devnode}: {e}"))?)
            }
        };
        std::thread::spawn(move || {
            if let Err(e) = evdev::rumble_twice(&file) {
                tracing::warn!("identify: {e}");
            }
        });
        Ok(())
    }

    /// The Naga's panel in use changed: a swap report (`from_report`) or a key only one panel
    /// has (the session already applied it). Saved per slot in the state file (`SPEC.md` §5.2
    /// Naga side panels).
    fn panel_in_use(&self, slot: &SlotRef, variant: &str, why: &str, from_report: bool) {
        let text = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let entry = s.slots.entry(slot.to_string()).or_default();
            if entry.variant.as_deref() == Some(variant) {
                return;
            }
            entry.variant = Some(variant.to_owned());
            s.to_toml()
        };
        if from_report {
            let _ = self
                .engine
                .try_send(Command::request(SessionRequest::SetVariant {
                    slot: slot.clone(),
                    variant: variant.to_owned(),
                }));
        }
        let name = shipped_for_type(&slot.type_id)
            .and_then(|d| d.variants.get(variant).map(|v| v.name.clone()))
            .unwrap_or_else(|| variant.to_owned());
        tracing::info!("{}: {name} in use ({why})", self.slot_name(slot));
        if let Err(e) = paths::write_atomic(&self.state_file, &text) {
            tracing::error!("couldn't save the panel in use: {e}");
        }
        self.broadcast();
    }

    /// Closes the nodes of devices that went away, and tells the engine.
    fn close_devices(&self, keys: &[Key]) {
        for key in keys {
            if let Some(id) = self.ids.borrow_mut().remove(key) {
                let gone: Vec<NodeId> = self
                    .panels
                    .borrow()
                    .iter()
                    .filter(|(_, (d, _))| *d == id)
                    .map(|(n, _)| *n)
                    .collect();
                for n in gone {
                    self.panels.borrow_mut().remove(&n);
                    self.hid.send(device_thread::Command::Remove(n));
                }
                if self.dpi_keys.borrow_mut().remove(&id).is_some() {
                    self.razer.send(razer_thread::Command::Remove(id));
                }
                self.nodes.borrow_mut().retain(|_, (d, _)| *d != id);
                self.joysticks.borrow_mut().remove(&id);
                self.reader.send(reader::Command::RemoveDevice(id));
                let _ = self.engine.try_send(Command::input(Input::DeviceGone(id)));
            }
        }
    }

    /// Hides the types that have virtual pads and restores those whose last virtual pad went
    /// (`SPEC.md` §5.2 Ghost controller). Connects to the controller helper first when needed.
    fn sync_helper(&self) {
        // Each pad driving a virtual pad: its type as its node reports it, its input device, and
        // its device type.
        let pads: Vec<(PadType, String, String)> = {
            let link = self.helper.borrow();
            if link.devices.is_empty() && link.hidden.is_empty() {
                return;
            }
            let registry = self.registry.borrow();
            self.ids
                .borrow()
                .iter()
                .filter(|(_, d)| link.devices.contains(d))
                .filter_map(|(key, _)| registry.get(key))
                .filter_map(|c| {
                    let raw = &c
                        .device
                        .nodes
                        .iter()
                        .find(|n| {
                            n.raw.kind == NodeKind::Event
                                && n.raw.capabilities.contains(&Capability::Joystick)
                        })?
                        .raw;
                    let ty = PadType {
                        vid: raw.vid,
                        pid: raw.pid,
                    };
                    Some((ty, input_path(raw)?, c.device.type_id.clone()))
                })
                .collect()
        };
        let mut link = self.helper.borrow_mut();
        if link.client.is_none() {
            match helper::Client::connect() {
                Ok(c) => {
                    tracing::info!("controller helper connected (build {})", c.build);
                    link.client = Some(c);
                    link.missing = None;
                }
                Err(e) => {
                    if link.missing.as_ref() != Some(&e) {
                        tracing::warn!("{e}: games see the real controllers");
                    }
                    link.missing = Some(e);
                }
            }
            let _ = self.helper_kick.try_send(());
        }
        let mut lost = None;
        for (ty, input, type_id) in pads {
            if link.hidden.contains_key(&ty) {
                continue;
            }
            let Some(client) = link.client.as_mut() else {
                break;
            };
            match client.hide(&input) {
                Ok(t) => {
                    tracing::info!("{type_id} ({t}): hidden from other programs");
                    link.hidden.insert(t, type_id);
                }
                Err(helper::Error::Refused(e)) => {
                    tracing::warn!("{type_id}: the helper didn't hide it: {e}")
                }
                Err(helper::Error::Lost(e)) => {
                    lost = Some(e);
                    break;
                }
            }
        }
        let gone: Vec<(PadType, String)> = link
            .hidden
            .iter()
            .filter(|(_, type_id)| !link.types.contains(*type_id))
            .map(|(t, type_id)| (*t, type_id.clone()))
            .collect();
        for (t, type_id) in gone {
            let Some(client) = link.client.as_mut().filter(|_| lost.is_none()) else {
                break;
            };
            match client.restore(t) {
                Ok(()) => tracing::info!("{type_id} ({t}): shown to other programs again"),
                // Already restored by the helper (the session was inactive for a while).
                Err(helper::Error::Refused(e)) => tracing::info!("{type_id}: {e}"),
                Err(helper::Error::Lost(e)) => {
                    lost = Some(e);
                    break;
                }
            }
            link.hidden.remove(&t);
        }
        drop(link);
        if let Some(e) = lost {
            self.helper_lost(e);
        }
        self.broadcast();
    }

    /// A pad of a type the helper hid for this service connected: it's hidden from the start, so
    /// its node comes from the helper.
    fn helper_open(&self, raw: &RawNode) -> Option<fs::File> {
        let ty = PadType {
            vid: raw.vid,
            pid: raw.pid,
        };
        let mut link = self.helper.borrow_mut();
        if !link.hidden.contains_key(&ty) {
            return None;
        }
        let input = input_path(raw)?;
        let result = link.client.as_mut()?.open(&input);
        drop(link);
        match result {
            Ok(fd) => {
                tracing::info!("{}: hidden, opened through the helper", raw.devnode);
                Some(fs::File::from(fd))
            }
            Err(helper::Error::Refused(e)) => {
                tracing::warn!("{}: the helper didn't open it: {e}", raw.devnode);
                None
            }
            Err(helper::Error::Lost(e)) => {
                self.helper_lost(e);
                None
            }
        }
    }

    /// The connection to the helper broke: the helper restores what it hid when a connection
    /// closes, so nothing is hidden any more.
    fn helper_lost(&self, why: String) {
        tracing::warn!("{why}: games see the real controllers until it's back");
        self.helper.borrow_mut().drop_client(why);
        let _ = self.helper_kick.try_send(());
        self.broadcast();
    }

    /// *Reset* of a broken configuration file (`SPEC.md` §5.2 Emergency stop and failures).
    fn reset(&self, path: &str) -> Result<(), String> {
        let store = self
            .store
            .as_ref()
            .ok_or("there's no configuration folder")?;
        let before = store.borrow().text(path);
        let fresh_type = match ic_model::ids::classify(path) {
            ic_model::ids::PathKind::Item(ic_model::ids::ItemPath::Type { type_id }) => {
                self.rebuilt_type(&type_id)
            }
            _ => None,
        };
        let message = store.borrow_mut().reset(path, fresh_type)?;
        tracing::info!("{message}");
        let after = store.borrow().text(path);
        let written = vec![(path.to_owned(), before, after)];
        self.history.borrow_mut().push(Step {
            label: format!("Reset {path}"),
            focus: None,
            files: written.clone(),
            slots: None,
        });
        self.after_batch(&written);
        Ok(())
    }

    /// A broken type file's *Reset* text (`SPEC.md` §5.2 Emergency stop and failures): rebuilt
    /// from the connected devices of its type, keeping the inputs its presets and Global buttons
    /// map that the devices lack. `None` while no device of the type is connected.
    fn rebuilt_type(&self, type_id: &str) -> Option<String> {
        let mut def = self.connected_generic().remove(type_id)?;
        let config = self.config.borrow();
        let mapped: Vec<String> = config
            .presets
            .get(type_id)
            .into_iter()
            .flat_map(|ps| ps.values())
            .flat_map(|p| p.mappings.keys())
            .chain(
                config
                    .device_settings
                    .iter()
                    .filter(|(s, _)| s.type_id == type_id)
                    .flat_map(|(_, d)| d.global_buttons.keys()),
            )
            .map(ToString::to_string)
            .collect();
        def.add_input_ids(mapped.iter().map(String::as_str));
        Some(def.to_toml(None))
    }

    /// Rescans the configuration folder and gives the session what changed (`SPEC.md` §6.5
    /// Hand edits and live reload). Type files are written or grown as the hand edit needs,
    /// never deleted: `SPEC.md` §6.5 deletes them only after a change made in the app and at
    /// start.
    fn reload(&self) {
        let Some(store) = &self.store else { return };
        let scan = store.borrow_mut().scan();
        for m in &scan.messages {
            tracing::warn!("{m}");
        }
        if scan.messages.iter().any(|m| m.starts_with("can't use")) {
            self.note_files();
        }
        for p in &scan.paths {
            if let ic_model::ids::PathKind::Item(ic_model::ids::ItemPath::Type { type_id }) =
                ic_model::ids::classify(p)
                && store.borrow().type_file(&type_id).is_none()
            {
                self.types.borrow_mut().deleted_by_hand(&type_id);
            }
        }
        if !scan.paths.is_empty() {
            self.history.borrow_mut().changed_outside(&scan.paths);
            self.config_changed(&scan.paths);
            self.history_kick();
        }
        if scan.changed {
            self.apply_config();
        }
        let types = self.sync_types(false);
        if !types.is_empty() {
            self.config_changed(&types);
        }
    }

    /// Tells the GUI which item files changed, with their new texts (ADR 0022).
    fn config_changed(&self, paths: &[String]) {
        let (Some(gui), Some(store)) = (self.gui.borrow().clone(), &self.store) else {
            return;
        };
        let store = store.borrow();
        let (mut items, mut removed) = (Vec::new(), Vec::new());
        for p in paths {
            match store.item(p) {
                Some(i) => items.push(i),
                None => removed.push(p.clone()),
            }
        }
        let _ = gui.try_send(Event::ConfigChanged { items, removed });
    }

    /// One user action from the GUI, written as a batch and kept as an undo step (ADR 0022).
    fn apply_batch(
        &self,
        label: String,
        focus: Option<String>,
        changes: &[ic_ipc::Change],
    ) -> Result<Reply, ErrorReply> {
        let store = self.store.as_ref().ok_or_else(|| {
            ErrorReply::new(ErrorCode::Internal, "there's no configuration folder")
        })?;
        // A hand edit not scanned yet is taken first, so it is seen as a conflict.
        self.reload();
        let written = store
            .borrow_mut()
            .apply(changes, true)
            .map_err(apply_error)?;
        self.history.borrow_mut().push(Step {
            label,
            focus,
            files: written.clone(),
            slots: None,
        });
        Ok(self.after_batch(&written))
    }

    /// Undo or redo the newest step (`SPEC.md` §5.2 Undo and redo). A *Forget this slot* step
    /// also moves the slots back (or again); it is refused when that would renumber a connected
    /// device's slot, and then it and every step behind it are dropped (`SPEC.md` §4.2).
    async fn undo_redo(&self, undo: bool) -> Result<Reply, ErrorReply> {
        let store = self.store.as_ref().ok_or_else(|| {
            ErrorReply::new(ErrorCode::Internal, "there's no configuration folder")
        })?;
        self.reload();
        let step = {
            let mut h = self.history.borrow_mut();
            if undo { h.take_undo() } else { h.take_redo() }
        }
        .ok_or_else(|| {
            ErrorReply::new(
                ErrorCode::Empty,
                if undo {
                    "Nothing to undo"
                } else {
                    "Nothing to redo"
                },
            )
        })?;
        if let Some(slots) = &step.slots {
            let connected = self.registry.borrow().filled();
            let refused = if undo {
                slots.forget.undo_refused(&connected)
            } else {
                slots.forget.redo_refused(&connected)
            };
            if refused {
                let mut h = self.history.borrow_mut();
                if undo {
                    h.drop_older();
                } else {
                    h.drop_redo();
                }
                tracing::info!(
                    "{} {}: a device is connected in a slot it would move",
                    if undo { "can't undo" } else { "can't redo" },
                    step.label
                );
                return Err(ErrorReply::new(
                    ErrorCode::NotAllowed,
                    format!(
                        "Can't {} “{}”: a device is connected in a slot it would move, and slots \
                         never change while devices are connected. It can't be {} any more.",
                        if undo { "undo" } else { "redo" },
                        step.label,
                        if undo {
                            "undone, nor can older changes"
                        } else {
                            "redone"
                        }
                    ),
                ));
            }
        }
        let result = store.borrow_mut().apply(&step.changes(undo), false);
        match result {
            Ok(written) => {
                let mut step = step;
                match &mut step.slots {
                    Some(slots) if undo => {
                        self.move_slots(
                            &slots.forget,
                            true,
                            slots.state.clone(),
                            slots.memory.clone(),
                        )
                        .await;
                        self.slot_batch(&written);
                    }
                    Some(slots) => {
                        // Done again: the slot's state now goes, and a pad kept for it since.
                        (slots.state, slots.memory) =
                            self.move_slots(&slots.forget, false, None, None).await;
                        self.slot_batch(&written);
                    }
                    None => {
                        self.after_batch(&written);
                    }
                }
                let (label, focus) = (step.label.clone(), step.focus.clone());
                let mut h = self.history.borrow_mut();
                if undo {
                    h.undone(step)
                } else {
                    h.redone(step)
                }
                Ok(Reply::Undone { label, focus })
            }
            Err(e) => {
                // The step's files changed outside the GUI: it and everything older go.
                let paths: Vec<String> = step.files.iter().map(|(p, _, _)| p.clone()).collect();
                self.history.borrow_mut().changed_outside(&paths);
                Err(apply_error(e))
            }
        }
    }

    /// *Forget this slot* (`SPEC.md` §4.2), on a slot no device fills: its device settings,
    /// state and profile entries go; the slots above it move down one place with theirs and
    /// with the slot memory, unless one of them is connected; its kept virtual pad is destroyed
    /// (the real pad's type is shown again once its last virtual pad is gone, ADR 0001); a
    /// generic type left with no slot and no preset loses its type file (§6.5). One undo step
    /// (ADR 0022).
    /// The backups folder, `backups/` in the configuration folder.
    fn backups_dir(&self) -> Result<PathBuf, ErrorReply> {
        let store = self.store.as_ref().ok_or_else(|| {
            ErrorReply::new(ErrorCode::Internal, "there's no configuration folder")
        })?;
        Ok(crate::backups::dir(store.borrow().dir()))
    }

    /// Settings → Backups (`SPEC.md` §5.1 Backups).
    fn backup_list(&self) -> Result<Reply, ErrorReply> {
        Ok(Reply::Backups {
            backups: crate::backups::list(&self.backups_dir()?),
        })
    }

    /// Saves a full backup of the configuration as it is now; returns its file name.
    fn save_backup(&self, kind: IcxKind, created_by: Option<&str>) -> Result<String, ErrorReply> {
        self.save_full_backup(kind, created_by, None)
    }

    /// [`Self::save_backup`]; with `update` (this version, the new one), a before-update
    /// backup, which also carries `settings.toml` (`SPEC.md` §5.1 Backups).
    fn save_full_backup(
        &self,
        kind: IcxKind,
        created_by: Option<&str>,
        update: Option<(&str, &str)>,
    ) -> Result<String, ErrorReply> {
        let store = self.store.as_ref().ok_or_else(|| {
            ErrorReply::new(ErrorCode::Internal, "there's no configuration folder")
        })?;
        let stamp = crate::backups::now();
        let active = self.active.borrow().clone();
        let x = crate::backups::full(
            &store.borrow(),
            kind,
            created_by,
            active.as_deref(),
            update.is_some(),
            &stamp,
        );
        let name = crate::backups::save(&self.backups_dir()?, &x, update, &stamp)
            .map_err(|e| ErrorReply::new(ErrorCode::Internal, format!("the backup failed: {e}")))?;
        tracing::info!("backup saved: {name}");
        Ok(name)
    }

    /// An import from the GUI (`SPEC.md` §5.1 Import): checked like a batch, a backup first if
    /// asked, then written. Not an undo step: steps touching its files are dropped, as after a
    /// hand edit, and the backup is the way back.
    fn import(
        &self,
        source: &str,
        backup: bool,
        changes: &[ic_ipc::Change],
    ) -> Result<Reply, ErrorReply> {
        let store = self.store.as_ref().ok_or_else(|| {
            ErrorReply::new(ErrorCode::Internal, "there's no configuration folder")
        })?;
        self.reload();
        store
            .borrow()
            .check_batch(changes, true)
            .map_err(apply_error)?;
        // Only the file's name: the full path of the user's file isn't kept.
        let source = Path::new(source)
            .file_name()
            .map_or_else(|| source.to_owned(), |n| n.to_string_lossy().into_owned());
        let backup = if backup {
            Some(self.save_backup(IcxKind::BeforeImport, Some(&source))?)
        } else {
            None
        };
        let written = store
            .borrow_mut()
            .apply(changes, true)
            .map_err(apply_error)?;
        let paths: Vec<String> = written.iter().map(|(p, _, _)| p.clone()).collect();
        self.history.borrow_mut().changed_outside(&paths);
        tracing::info!("imported {source}: {} files", written.len());
        let versions = match self.after_batch(&written) {
            Reply::Applied { versions } => versions,
            _ => Vec::new(),
        };
        Ok(Reply::Imported { backup, versions })
    }

    /// The update's before-update backup (`SPEC.md` §5.1 Backups): this service's version and
    /// the one it is updated to in its name.
    fn backup_before_update(&self, to: &str) -> Result<Reply, ErrorReply> {
        let valid = !to.is_empty()
            && to
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
        if !valid {
            return Err(ErrorReply::new(
                ErrorCode::Invalid,
                format!("“{to}” isn't a version"),
            ));
        }
        self.reload();
        let file = self.save_full_backup(IcxKind::BeforeUpdate, None, Some((VERSION, to)))?;
        Ok(Reply::BackupSaved { file })
    }

    /// *Restore* (`SPEC.md` §5.1 Backups): a backup of the configuration now, then the whole
    /// configuration replaced with the backup's, under the restore marker.
    async fn restore(&self, file: &str) -> Result<Reply, ErrorReply> {
        if file.contains('/') || file.starts_with('.') || !file.ends_with(".icx") {
            return Err(ErrorReply::new(
                ErrorCode::Invalid,
                format!("“{file}” isn't a backup"),
            ));
        }
        let path = self.backups_dir()?.join(file);
        let text = fs::read_to_string(&path)
            .map_err(|e| ErrorReply::new(ErrorCode::Invalid, format!("{}: {e}", path.display())))?;
        let x = Icx::parse(&text).map_err(|e| match e {
            ic_model::LoadError::Newer(_) => ErrorReply::new(
                ErrorCode::NotAllowed,
                "This file was made with a newer version of Input Configurator. Update the app first.",
            ),
            e => ErrorReply::new(ErrorCode::Invalid, format!("{file} can't be read: {e}")),
        })?;
        if !x.is_full() {
            return Err(ErrorReply::new(
                ErrorCode::NotAllowed,
                format!("{file} isn't a full backup: use Import instead"),
            ));
        }
        self.reload();
        let before = self.save_backup(
            IcxKind::BeforeRestore,
            Some(&ic_model::icx::display_date(&x.created)),
        )?;
        let marker = paths::state_dir()
            .map(|d| crate::backups::marker(&d))
            .map_err(|e| ErrorReply::new(ErrorCode::Internal, e))?;
        paths::write_atomic(&marker, file).map_err(|e| ErrorReply::new(ErrorCode::Internal, e))?;
        let done = self.restore_from(&x).await;
        if done.is_ok() {
            let _ = fs::remove_file(&marker);
        }
        done?;
        tracing::info!("restored {file}; the configuration before it is in {before}");
        Ok(Reply::Restored { backup: before })
    }

    /// Writes a backup's configuration over the current one, then switches to its active
    /// profile.
    async fn restore_from(&self, x: &Icx) -> Result<(), ErrorReply> {
        let store = self.store.as_ref().ok_or_else(|| {
            ErrorReply::new(ErrorCode::Internal, "there's no configuration folder")
        })?;
        let plan = crate::backups::restore_plan(&store.borrow(), x);
        let written = store
            .borrow_mut()
            .apply(&plan.changes, false)
            .map_err(apply_error)?;
        let dir = store.borrow().dir().to_path_buf();
        for (rel, bytes) in &plan.raw {
            if let Err(e) = crate::backups::write_raw(&dir, rel, bytes) {
                tracing::warn!("restore: {e}");
            }
        }
        let paths: Vec<String> = written.iter().map(|(p, _, _)| p.clone()).collect();
        self.history.borrow_mut().changed_outside(&paths);
        self.after_batch(&written);
        if !plan.raw.is_empty() {
            // The files written as bytes are read like hand edits.
            self.reload();
        }
        if let Some(a) = x.full.as_ref().and_then(|f| f.active_profile.clone())
            && self.config.borrow().profiles.contains_key(&a)
            && self.active.borrow().as_deref() != Some(&a)
            && let Err(e) = self.select_profile(&a).await
        {
            tracing::warn!("restore: couldn't select the restored active profile: {e}");
        }
        Ok(())
    }

    /// A restore that didn't finish (its marker is still there at start) runs again, without a
    /// second backup (`SPEC.md` §6.5 Safe writes).
    async fn finish_restore(&self) {
        let Ok(state) = paths::state_dir() else {
            return;
        };
        let marker = crate::backups::marker(&state);
        let Ok(Some(file)) = paths::read_optional(&marker) else {
            return;
        };
        let file = file.trim().to_owned();
        let x = self
            .backups_dir()
            .ok()
            .and_then(|d| fs::read_to_string(d.join(&file)).ok())
            .and_then(|t| Icx::parse(&t).ok());
        match x {
            Some(x) if x.is_full() => {
                tracing::warn!("a restore of {file} didn't finish: running it again");
                self.reload();
                if self.restore_from(&x).await.is_ok() {
                    let _ = fs::remove_file(&marker);
                }
            }
            _ => {
                tracing::warn!("a restore of {file} didn't finish, and the backup can't be read");
                let _ = fs::remove_file(&marker);
            }
        }
    }

    async fn forget_slot(&self, slot: &str) -> Result<Reply, ErrorReply> {
        let slot = SlotRef::parse(slot).ok_or_else(|| {
            ErrorReply::new(
                ErrorCode::Internal,
                format!("`{slot}` isn't <type-id>/<slot>"),
            )
        })?;
        let store = self.store.as_ref().ok_or_else(|| {
            ErrorReply::new(ErrorCode::Internal, "there's no configuration folder")
        })?;
        // A hand edit not scanned yet is taken first, so the step's texts are current.
        self.reload();
        let label = self.slot_label(&slot);
        let connected = self.registry.borrow().filled();
        if connected.contains(&slot) {
            return Err(ErrorReply::new(
                ErrorCode::NotAllowed,
                format!("{label} is connected: only a slot that isn't connected can be forgotten"),
            ));
        }
        let forget = Forget::new(slot.clone(), &connected);
        // The type file isn't part of the step: like every type file, it is deleted after the
        // step when the type has nothing left, and written again from memory if an undo brings
        // something back (`types.rs`). In the step, its undo would conflict as soon as a device
        // grew the file meanwhile, and drop the step (ADR 0022).
        let changes = store
            .borrow()
            .forget_batch(&forget, true)
            .map_err(|paths| ErrorReply {
                code: ErrorCode::Invalid,
                message: format!(
                    "{label} can't be forgotten while these files can't be read: {}",
                    paths.join(", ")
                ),
                paths,
            })?;
        let written = store
            .borrow_mut()
            .apply(&changes, false)
            .map_err(apply_error)?;
        let (state, memory) = self.move_slots(&forget, false, None, None).await;
        tracing::info!(
            "{label} forgotten{}",
            if forget.moved {
                ": the slots above it moved down"
            } else {
                ""
            }
        );
        self.history.borrow_mut().push(Step {
            label: format!("Forget {label}"),
            focus: Some(slot.to_string()),
            files: written.clone(),
            slots: Some(SlotStep {
                forget,
                state,
                memory,
            }),
        });
        Ok(self.slot_batch(&written))
    }

    /// What *Forget this slot* or its undo does outside the configuration files (`SPEC.md`
    /// §4.2): the state file and the slot memory move, with the temporary presets; the session
    /// gets the moved slots and the new configuration at once. Forgetting returns the slot's
    /// state and memory; an undo puts back the ones given.
    async fn move_slots(
        &self,
        forget: &Forget,
        undo: bool,
        state: Option<SlotState>,
        memory: Option<crate::slots::Filler>,
    ) -> (Option<SlotState>, Option<crate::slots::Filler>) {
        let variant = state.as_ref().and_then(|s| s.variant.clone());
        let (text, state) = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let gone = if undo {
                s.unforget_slot(forget, state);
                None
            } else {
                s.forget_slot(forget)
            };
            (s.to_toml(), gone)
        };
        if let Err(e) = paths::write_atomic(&self.state_file, &text) {
            tracing::error!("couldn't save the state: {e}");
        }
        let memory = if undo {
            self.registry.borrow_mut().unforget(forget, memory);
            None
        } else {
            self.registry.borrow_mut().forget(forget)
        };
        {
            let mut t = self.temporary.borrow_mut();
            if undo {
                forget.undo_on(&mut t, None);
            } else {
                forget.apply_to(&mut t);
            }
        }
        if let Some((old, new)) = self.swap_config() {
            let request = SessionRequest::Forget {
                forget: forget.clone(),
                undo,
                variant,
                config: new.clone(),
            };
            if let Err(e) = self.session_do(request).await {
                tracing::error!("moving the slots: {e}");
            }
            self.config_applied(&old, &new);
        }
        (state, memory)
    }

    /// *Release this controller* (`SPEC.md` §4.2): the kept virtual pad of a slot that isn't
    /// connected is destroyed; the slot keeps its settings and profile entries. Not an undo step:
    /// it's state, not configuration.
    async fn release_controller(&self, slot: &str) -> Result<Reply, ErrorReply> {
        let slot = SlotRef::parse(slot).ok_or_else(|| {
            ErrorReply::new(
                ErrorCode::Internal,
                format!("`{slot}` isn't <type-id>/<slot>"),
            )
        })?;
        let label = self.slot_label(&slot);
        if self.registry.borrow().filled().contains(&slot) {
            return Err(ErrorReply::new(
                ErrorCode::NotAllowed,
                format!("{label} is connected: its controller is in use"),
            ));
        }
        if !self.kept.borrow().contains(&slot) {
            return Err(ErrorReply::new(
                ErrorCode::NotAllowed,
                format!("No virtual pad is kept for {label}"),
            ));
        }
        self.session_do(SessionRequest::ReleasePad(slot))
            .await
            .map_err(|e| ErrorReply::new(ErrorCode::Internal, e))?;
        tracing::info!("{label}: its virtual pad was released");
        Ok(Reply::Status(self.status()))
    }

    /// A mouse's pointer node is grabbed: the first time for its slot, the GUI gets the pointer
    /// speed hint, and the state file says it was given (`SPEC.md` §5.2 Virtual devices).
    fn pointer_grabbed(&self, slot: &SlotRef) {
        let text = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let st = s.slots.entry(slot.to_string()).or_default();
            if st.pointer_hint_shown {
                return;
            }
            st.pointer_hint_shown = true;
            s.to_toml()
        };
        tracing::info!("{slot}: pointer speed hint");
        self.pointer_hints.borrow_mut().insert(slot.clone());
        if let Err(e) = paths::write_atomic(&self.state_file, &text) {
            tracing::error!("couldn't save the pointer speed hint: {e}");
        }
    }

    /// *Show all devices* (`SPEC.md` §4.2): the devices the list hides, read-only.
    fn all_devices(&self) -> Result<Reply, ErrorReply> {
        let nodes = crate::devices::scan()
            .map_err(|e| ErrorReply::new(ErrorCode::Internal, format!("can't read udev: {e}")))?;
        let devices = crate::devices::group(nodes, cfg!(feature = "simulated-devices"));
        let pads = self.pads.borrow();
        let pad = |n: u32| match pads.get(&n) {
            Some(Some(slot)) => format!(
                "Virtual pad of {} (Input Configurator)",
                self.slot_label(slot)
            ),
            Some(None) => "Virtual pad for keyboard and mouse output (Input Configurator)".into(),
            None => "Virtual pad (Input Configurator)".into(),
        };
        Ok(Reply::AllDevices {
            devices: crate::list::hidden(&devices, &pad),
        })
    }

    /// A slot's name as the GUI shows it (`SPEC.md` §4.2 Slot names): the user's name for it,
    /// else its type's name, with the slot number when the type has two or more known slots
    /// (a device fills it, a virtual pad is kept for it, or it has device settings or a profile
    /// entry).
    fn slot_label(&self, slot: &SlotRef) -> String {
        let config = self.config.borrow();
        if let Some(name) = config
            .device_settings
            .get(slot)
            .and_then(|d| d.name.clone())
            .filter(|n| !n.trim().is_empty())
        {
            return name;
        }
        let registry = self.registry.borrow();
        let type_name = shipped_for_type(&slot.type_id)
            .map(|d| d.name.clone())
            .or_else(|| {
                registry
                    .connected()
                    .into_iter()
                    .find(|(_, c)| c.device.type_id == slot.type_id)
                    .map(|(_, c)| c.device.name.clone())
            })
            .unwrap_or_else(|| slot.type_id.clone());
        let mut known: BTreeSet<u32> = registry
            .filled()
            .into_iter()
            .chain(self.kept.borrow().iter().cloned())
            .chain(config.device_settings.keys().cloned())
            .chain(
                config
                    .profiles
                    .values()
                    .flat_map(|p| p.entries.keys().cloned()),
            )
            .filter(|s| s.type_id == slot.type_id)
            .map(|s| s.slot)
            .collect();
        known.insert(slot.slot);
        if known.len() >= 2 {
            format!("{type_name} {}", slot.slot)
        } else {
            type_name
        }
    }

    /// After *Forget this slot* or its undo or redo, whose configuration the session already
    /// has: the GUI gets the new files.
    fn slot_batch(&self, written: &[crate::config_files::Written]) -> Reply {
        let mut paths: Vec<String> = written.iter().map(|(p, _, _)| p.clone()).collect();
        paths.extend(self.sync_types(true));
        self.config_changed(&paths);
        self.broadcast();
        applied(written)
    }

    /// After a batch: the session gets the new configuration and the GUI the new files.
    fn after_batch(&self, written: &[crate::config_files::Written]) -> Reply {
        let mut paths: Vec<String> = written.iter().map(|(p, _, _)| p.clone()).collect();
        self.apply_config();
        paths.extend(self.sync_types(true));
        self.config_changed(&paths);
        applied(written)
    }

    /// Each connected generic type's definition built from its devices (several devices of one
    /// type: merged).
    fn connected_generic(&self) -> BTreeMap<String, Definition> {
        let mut out: BTreeMap<String, Definition> = BTreeMap::new();
        for (_, c) in self.registry.borrow().connected() {
            if let Some(def) = c.device.generic_definition() {
                match out.get_mut(&def.id) {
                    Some(d) => {
                        d.merge(&def);
                    }
                    None => {
                        out.insert(def.id.clone(), def);
                    }
                }
            }
        }
        out
    }

    /// The generic definitions for the GUI (`definitions`, ADR 0014).
    fn definitions(&self) -> Vec<ic_ipc::TypeDefinition> {
        let Some(store) = &self.store else {
            return Vec::new();
        };
        self.types
            .borrow()
            .list(&store.borrow(), &self.connected_generic())
    }

    /// Writes, grows or deletes type files as the configuration and the connected devices now
    /// need (`types.rs`; `prune` after a change made in the app and at start). Never a history
    /// step. The GUI gets `definitions-changed` when the list changed; the caller sends the
    /// returned paths in `config-changed`.
    fn sync_types(&self, prune: bool) -> Vec<String> {
        let Some(store) = &self.store else {
            return Vec::new();
        };
        let connected = self.connected_generic();
        let before = self.types.borrow().list(&store.borrow(), &connected);
        let paths = self
            .types
            .borrow_mut()
            .sync(&mut store.borrow_mut(), &connected, prune);
        let after = self.types.borrow().list(&store.borrow(), &connected);
        if before != after
            && let Some(gui) = self.gui.borrow().as_ref()
        {
            let _ = gui.try_send(Event::DefinitionsChanged { types: after });
        }
        paths
    }

    /// Sends the store's configuration to the session. If the active profile is gone, the next
    /// one in the old list order is selected, as when a profile is deleted in the GUI
    /// (`SPEC.md` §5.2 Profiles and state, Deleting); with none left, every device is on No
    /// preset until "Default profile" is created at the next start.
    fn apply_config(&self) {
        let Some((old, new)) = self.swap_config() else {
            return;
        };
        let _ = self
            .engine
            .try_send(Command::request(SessionRequest::Config(new.clone())));
        self.config_applied(&old, &new);
    }

    /// Takes the store's configuration as the current one: (old, new).
    fn swap_config(&self) -> Option<(Arc<Config>, Arc<Config>)> {
        let store = self.store.as_ref()?;
        let new = Arc::new(store.borrow().config());
        let old = self.config.replace(new.clone());
        Some((old, new))
    }

    /// The session has the new configuration: a deleted active profile is replaced, and the GUI
    /// gets the new status.
    fn config_applied(&self, old: &Config, new: &Config) {
        // A temporary preset that no longer exists ends, as in the session (`SPEC.md` §5.2
        // Profiles and state): the status shows the profile's preset again.
        self.temporary.borrow_mut().retain(|slot, t| match t {
            PresetTarget::Preset(id) => new.preset(&slot.type_id, id).is_some(),
            _ => true,
        });
        let active = self.active.borrow().clone();
        if let Some(active) = active
            && !new.profiles.contains_key(&active)
            && old.profiles.contains_key(&active)
        {
            let order = old.profile_order();
            let at = order.iter().position(|p| *p == active).unwrap_or(0);
            let next = order
                .iter()
                .cycle()
                .skip(at + 1)
                .take(order.len())
                .find(|p| new.profiles.contains_key(**p));
            match next {
                Some(next) => {
                    tracing::info!(
                        "the active profile {} was deleted: switching to {}",
                        profile_name(old, &active),
                        profile_name(new, next)
                    );
                    let _ = self
                        .engine
                        .try_send(Command::request(SessionRequest::SelectProfile(
                            (*next).to_owned(),
                        )));
                }
                None => tracing::warn!(
                    "the active profile {} was deleted and no profile is left: every device \
                     is on No preset",
                    profile_name(old, &active)
                ),
            }
        }
        self.broadcast();
    }

    /// A profile chosen by id or by name (`SPEC.md` §5.1 Profiles).
    async fn select_profile(&self, wanted: &str) -> Result<(), String> {
        let id = {
            let config = self.config.borrow();
            find_profile(&config, wanted).ok_or_else(|| format!("no profile `{wanted}`"))?
        };
        self.session_do(SessionRequest::SelectProfile(id)).await
    }

    /// The Preset menu: the slot's entry in the active profile changes (its file is rewritten,
    /// keeping its comments) and the slot's temporary preset ends (`SPEC.md` §5.1 Profiles,
    /// §5.2 Profiles and state).
    async fn set_preset(&self, slot: &str, wanted: &str) -> Result<(), String> {
        let slot =
            SlotRef::parse(slot).ok_or_else(|| format!("`{slot}` isn't <type-id>/<slot>"))?;
        let store = self
            .store
            .as_ref()
            .ok_or("there's no configuration folder")?;
        let active = self.active.borrow().clone().ok_or("no profile is active")?;
        let config = self.config.borrow().clone();
        let mut profile = config
            .profiles
            .get(&active)
            .cloned()
            .ok_or("the active profile can't be read")?;
        let entry = match wanted {
            NO_PRESET => None,
            NO_PRESET_EXCEPT_GLOBAL => Some(Entry::NoPresetExceptGlobal),
            _ => {
                let presets = config.presets.get(&slot.type_id);
                let id = presets
                    .and_then(|ps| {
                        ps.get_key_value(wanted)
                            .map(|(k, _)| k.clone())
                            .or_else(|| {
                                ps.iter()
                                    .find(|(_, p)| names::same_name(&p.name, wanted))
                                    .map(|(k, _)| k.clone())
                            })
                    })
                    .ok_or_else(|| format!("{} has no preset `{wanted}`", slot.type_id))?;
                Some(Entry::Preset(id))
            }
        };
        let preset_name = match &entry {
            None => "No preset".to_owned(),
            Some(Entry::NoPresetExceptGlobal) => "No preset (except Global buttons)".to_owned(),
            Some(Entry::Preset(id)) => config
                .preset(&slot.type_id, id)
                .map_or_else(|| id.clone(), |p| p.name.clone()),
        };
        match entry {
            Some(e) => profile.entries.insert(slot.clone(), e),
            None => profile.entries.remove(&slot),
        };
        // Profile contents are configuration: one undo step (`SPEC.md` §5.2 Undo and redo).
        let path = ic_model::ids::ItemPath::Profile { id: active.clone() }.path();
        let old_text = store.borrow().item(&path).and_then(|i| i.text);
        let change = ic_ipc::Change {
            base: old_text.as_deref().map(ic_ipc::version),
            text: Some(profile.to_toml(old_text.as_deref())),
            path,
        };
        let written = store
            .borrow_mut()
            .apply(&[change], true)
            .map_err(|e| apply_error(e).message)?;
        self.history.borrow_mut().push(Step {
            label: format!("{} → {preset_name}", self.slot_label(&slot)),
            focus: Some(slot.to_string()),
            files: written.clone(),
            slots: None,
        });
        self.after_batch(&written);
        self.temporary.borrow_mut().remove(&slot);
        self.session_do(SessionRequest::EndTemporary(slot)).await
    }

    /// The GUI's keystroke streams: the reader reads every node while inputs are wanted.
    async fn set_streams(&self, inputs: bool, outputs: bool) {
        self.stream_inputs.set(inputs);
        self.observe();
        let _ = self
            .session_do(SessionRequest::Streams { inputs, outputs })
            .await;
    }

    /// The id of the preset a slot is on (the GUI reads it from the configuration, ADR 0022),
    /// and whether it is temporary.
    fn preset_id(&self, slot: &SlotRef) -> (String, bool) {
        let config = self.config.borrow();
        let temporary = self.temporary.borrow().get(slot).cloned();
        let chosen = temporary.clone().unwrap_or_else(|| {
            resolve::chosen(
                self.active
                    .borrow()
                    .as_ref()
                    .and_then(|a| config.profiles.get(a))
                    .and_then(|p| p.entries.get(slot)),
            )
        });
        let id = match resolve::effective(&config, slot, chosen) {
            PresetTarget::NoPreset => ic_model::ids::NO_PRESET.to_owned(),
            PresetTarget::NoPresetExceptGlobal => ic_model::ids::NO_PRESET_EXCEPT_GLOBAL.to_owned(),
            PresetTarget::Preset(id) => id,
        };
        (id, temporary.is_some())
    }

    /// What the status shows as a slot's preset.
    fn preset_label(&self, slot: &SlotRef) -> String {
        let config = self.config.borrow();
        let temporary = self.temporary.borrow().get(slot).cloned();
        let chosen = temporary.clone().unwrap_or_else(|| {
            resolve::chosen(
                self.active
                    .borrow()
                    .as_ref()
                    .and_then(|a| config.profiles.get(a))
                    .and_then(|p| p.entries.get(slot)),
            )
        });
        let missing = matches!(&chosen, PresetTarget::Preset(id) if config.preset(&slot.type_id, id).is_none());
        let label = match resolve::effective(&config, slot, chosen) {
            PresetTarget::NoPreset => "No preset".to_owned(),
            PresetTarget::NoPresetExceptGlobal => "No preset (except Global buttons)".to_owned(),
            PresetTarget::Preset(id) => config
                .preset(&slot.type_id, &id)
                .map_or(id, |p| names::display_name(&p.name, NameKind::Preset)),
        };
        match (temporary.is_some(), missing) {
            (true, _) => format!("{label} (temporary)"),
            (false, true) => format!("{label} (preset missing)"),
            (false, false) => label,
        }
    }

    /// The reader reads every node while the GUI streams inputs, a recording runs or a key
    /// field listens: a recording needs the nodes that aren't grabbed too, since they reach the
    /// desktop as they are, and key capture the keyboard nodes it only reads.
    fn observe(&self) {
        let on =
            self.stream_inputs.get() || self.recording.borrow().is_some() || self.capturing.get();
        self.reader.send(reader::Command::Observe(on));
    }

    /// A key field starts or stops listening (`SPEC.md` §5.2 Keys and keyboard layout).
    /// `at_once`: the GUI went away, so capture's grabs end now, keys held or not.
    async fn capture(&self, on: bool, at_once: bool) -> Result<(), String> {
        let was = self.capturing.replace(on);
        if on != was {
            tracing::info!("key capture {}", if on { "started" } else { "stopped" });
        }
        self.observe();
        let request = if on {
            SessionRequest::StartCapture
        } else {
            SessionRequest::StopCapture { at_once }
        };
        self.session_do(request).await
    }

    /// Starts a recording (`SPEC.md` §5.1 Macros, recording limits): not while paused, and only
    /// one at a time.
    async fn start_recording(&self, gui: bool) -> Result<(), String> {
        if self.paused.get().is_some() {
            return Err("Remapping is paused".into());
        }
        if self.recording.borrow().is_some() {
            return Err("A recording is already running".into());
        }
        let settings = self.config.borrow().settings.clone();
        let id = self.next_recording.get();
        self.next_recording.set(id + 1);
        *self.recording.borrow_mut() = Some(Recording {
            id,
            gui,
            started: Instant::now(),
            why: None,
        });
        self.observe();
        let started = self
            .session_do(SessionRequest::RecordStart {
                id,
                options: ic_core::recorder::Options {
                    motion: settings.record_mouse_movement,
                    positions: settings.record_cursor_position,
                },
                // Quick record ignores this option (`SPEC.md` §5.1 Macros).
                ignore_focused: gui && settings.record_ignore_own_window,
            })
            .await;
        if let Err(e) = started {
            *self.recording.borrow_mut() = None;
            self.observe();
            return Err(e);
        }
        tracing::info!(
            "recording a macro ({})",
            if gui { "GUI" } else { "quick record" }
        );
        if settings.notify_recording {
            self.note(
                Note::Recording,
                "Recording a macro".into(),
                "What you type and click is recorded until you stop it.".into(),
            );
        }
        self.broadcast();
        Ok(())
    }

    /// Stops the recording that runs: its steps come back with the session's report (see
    /// [`Service::recording_ended`]).
    async fn stop_recording(&self, why: Why, trim: ic_core::recorder::Trim) -> Result<(), String> {
        match self.recording.borrow_mut().as_mut() {
            Some(r) => r.why = Some(why),
            None => return Err("No recording is running".into()),
        }
        self.session_do(SessionRequest::RecordStop { trim }).await
    }

    /// A recording ended: a quick recording is saved, the GUI's steps go to the GUI (`SPEC.md`
    /// §5.1 Macros, recording limits).
    fn recording_ended(&self, id: u64, steps: Vec<ic_model::macros::Step>) {
        let rec = {
            let mut r = self.recording.borrow_mut();
            if r.as_ref().is_none_or(|r| r.id != id) {
                return;
            }
            r.take()
        };
        let Some(rec) = rec else { return };
        self.observe();
        self.broadcast();
        let notify = self.config.borrow().settings.notify_recording;
        let why = match rec.why {
            Some(Why::User) => None,
            Some(Why::TimeLimit) => Some("It stopped by itself after 10 minutes."),
            Some(Why::GuiGone) => Some("The window closed during the recording."),
            None => Some("Remapping stopped (paused, the emergency stop or the service quitting)."),
        };
        tracing::info!("recording ended: {} steps", steps.len());
        if rec.gui {
            if rec.why == Some(Why::GuiGone) {
                // Its draft is gone: so are its steps.
                tracing::info!("GUI recording discarded: the GUI went away");
                self.note(
                    Note::Recording,
                    "Recording discarded".into(),
                    why.unwrap_or_default().into(),
                );
                return;
            }
            let mut m = ic_model::macros::Macro::new("");
            m.steps = steps;
            let text = m.to_toml(None);
            match why {
                None => *self.stopped.borrow_mut() = Some(m.steps),
                Some(why) => {
                    let gui = self.gui.borrow().clone();
                    if let Some(gui) = gui {
                        let _ = gui.try_send(Event::RecordingEnded {
                            macro_toml: text,
                            why: why.into(),
                        });
                    }
                    self.note(
                        Note::Recording,
                        "Recording stopped".into(),
                        format!("{why} The steps are in the macro editor."),
                    );
                    return;
                }
            }
            if notify {
                self.note(Note::Recording, "Recording stopped".into(), String::new());
            }
            return;
        }
        // A quick recording.
        let (summary, body) = if steps.is_empty() {
            (
                "Recording stopped".to_owned(),
                "Nothing was recorded.".to_owned(),
            )
        } else {
            let mut m = ic_model::macros::Macro::new("");
            m.steps = steps;
            let saved = self
                .store
                .as_ref()
                .ok_or_else(|| "there's no configuration folder".to_owned())
                .and_then(|s| s.borrow_mut().create_quick_recording(m));
            match saved {
                Ok((name, path)) => {
                    tracing::info!("saved as {name}");
                    // The store wrote it, so a rescan doesn't see it as new: the GUI's macro
                    // list and the session are told here.
                    self.config_changed(std::slice::from_ref(&path));
                    self.apply_config();
                    self.reload();
                    (
                        format!("Saved as {name}"),
                        "Assign it to a button in the app.".to_owned(),
                    )
                }
                Err(e) => {
                    tracing::error!("the quick recording couldn't be saved: {e}");
                    ("The recording couldn't be saved".to_owned(), e)
                }
            }
        };
        let body = match why {
            Some(w) => format!("{w} {body}"),
            None => body,
        };
        if notify || why.is_some() {
            self.note(Note::Recording, summary, body);
        }
    }

    /// Quick record (the tray's *Record macro*, the CLI; the shortcut uses the same): starts a
    /// quick recording, or stops the one running. A GUI recording isn't stopped from here.
    async fn quick_record(&self, trim: ic_core::recorder::Trim) -> Result<(), String> {
        let running = self.recording.borrow().as_ref().map(|r| r.gui);
        match running {
            None => self.start_recording(false).await,
            Some(false) => self.stop_recording(Why::User, trim).await,
            Some(true) => Err("The app is recording a macro".into()),
        }
    }

    /// A macro that can't run is notified once, and again only after the screen layout or the
    /// macro changes (`SPEC.md` §5.2 Macros).
    fn macro_refused(&self, id: &str, reason: Refusal) {
        let Some(m) = self.config.borrow().macros.get(id).cloned() else {
            return;
        };
        let epoch = self.layout_epoch.get();
        let mut refused = self.refused.borrow_mut();
        if refused
            .get(id)
            .is_some_and(|(r, old, e)| *r == reason && **old == *m && *e == epoch)
        {
            return;
        }
        refused.insert(id.to_owned(), (reason, m.clone(), epoch));
        let name = names::display_name(&m.name, NameKind::Macro);
        let (summary, body) = match reason {
            Refusal::NoLayout => (
                format!("Macro {name} can't run"),
                "It moves the cursor to positions on the screen, which needs KDE Plasma: the                  screen layout can't be read here."
                    .to_owned(),
            ),
            Refusal::OutsideLayout => (
                format!("Macro {name} uses a position outside your current screens"),
                "It didn't run. Edit its positions, or connect the screens it was recorded on."
                    .to_owned(),
            ),
        };
        tracing::info!("{summary}");
        self.note(Note::Macro, summary, body);
    }

    fn note(&self, kind: Note, summary: String, body: String) {
        let _ = self.notes.try_send((kind, summary, body));
    }

    /// Why remapping is paused, when it happens without the user asking (`SPEC.md` §5.1 Safety,
    /// §5.2 Emergency stop and failures, Profiles and state). Starting paused because it was
    /// paused is shown only when the tray icon can't be seen ([`starting_paused`]).
    fn note_paused(&self, reason: PauseReason) {
        let why = match reason {
            PauseReason::User => return,
            PauseReason::EmergencyStop => {
                "Ctrl+Alt+Backspace was held for 2 seconds: every device is back to normal."
            }
            PauseReason::CrashLoop => {
                "The service stopped unexpectedly 3 times in 5 minutes: every device is back to \
                 normal."
            }
            PauseReason::UnreadableState => {
                "Its saved state couldn't be read, so it can't tell whether remapping was paused."
            }
            PauseReason::UnreadableSettings => {
                "settings.toml couldn't be read: default settings are used."
            }
            PauseReason::Saved => "It was paused when the service last ran.",
        };
        self.note(
            Note::Paused,
            "Remapping is paused".into(),
            format!("{why} Resume it from the tray or the app when you're ready."),
        );
    }

    /// Configuration files that can't be used (`SPEC.md` §6.5).
    fn note_files(&self) {
        let Some(store) = &self.store else { return };
        let problems = store.borrow().problems();
        if problems.is_empty() {
            return;
        }
        let summary = if problems.len() == 1 {
            "A configuration file can't be used".to_owned()
        } else {
            format!("{} configuration files can't be used", problems.len())
        };
        self.note(Note::Files, summary, problems.join("\n"));
    }

    /// A slot's name as the GUI shows it: the type's name, with the slot number from slot 2.
    fn slot_name(&self, slot: &SlotRef) -> String {
        let registry = self.registry.borrow();
        let name = registry
            .connected()
            .into_iter()
            .find(|(_, c)| c.device.type_id == slot.type_id)
            .map_or_else(|| slot.type_id.clone(), |(_, c)| c.device.name.clone());
        let several = registry
            .connected()
            .iter()
            .filter(|(_, c)| c.device.type_id == slot.type_id)
            .count()
            > 1;
        if several || slot.slot > 1 {
            format!("{name} {}", slot.slot)
        } else {
            name
        }
    }

    /// Whether a suspend is under way or ended less than 1 s ago.
    fn suspend_in_progress(&self) -> bool {
        self.sleeping.get()
            || self
                .woke_at
                .get()
                .is_some_and(|t| t.elapsed() < INACTIVE_GRACE)
    }

    /// The session became inactive (another user, a text console): a full release, every node
    /// closed so the other user's keys are never read; reopened when it's active again
    /// (`SPEC.md` §5.2 Profiles and state).
    async fn session_changed(&self, active: bool) {
        if active == self.session_active.get() {
            return;
        }
        self.session_active.set(active);
        if active {
            tracing::info!("the session is active again: reopening the devices");
            let _ = self.engine_do(Input::SessionActive(true)).await;
            let _ = self.registry.borrow_mut().rescan();
            let keys: Vec<Key> = self.registry.borrow().keys();
            self.open_devices(&keys);
        } else {
            tracing::info!("the session is inactive: everything released, devices closed");
            if let Err(e) = self.engine_do(Input::SessionActive(false)).await {
                tracing::error!("release on an inactive session: {e}");
            }
            let keys: Vec<Key> = self.ids.borrow().keys().cloned().collect();
            self.close_devices(&keys);
        }
        self.broadcast();
    }

    fn node_state(&self, node: NodeId, state: NodeState) {
        if let Some((_, s)) = self.nodes.borrow_mut().get_mut(&node) {
            *s = state;
        }
        self.broadcast();
    }

    /// The player number of a slot's virtual pad: games number the existing virtual pads in
    /// the order they were created (`SPEC.md` §5.2 Controllers, player order).
    fn player(&self, slot: &SlotRef) -> Option<u32> {
        let pads = self.pads.borrow();
        let i = pads.values().position(|s| s.as_ref() == Some(slot))?;
        u32::try_from(i + 1).ok()
    }

    /// The panel in use of a slot whose definition has panels: the one saved in the state
    /// file, else the default (`SPEC.md` §5.2 Naga side panels).
    fn panel(&self, slot: &SlotRef) -> Option<String> {
        let def = shipped_for_type(&slot.type_id)?;
        let default = def.roles.keys().find_map(|r| def.default_variant(r))?;
        let saved = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .slots
            .get(&slot.to_string())
            .and_then(|s| s.variant.clone());
        Some(saved.unwrap_or_else(|| default.to_owned()))
    }

    /// The GUI picks the panel in use (`SPEC.md` §5.2 Naga side panels).
    fn set_panel(&self, slot: &str, variant: &str) -> Result<(), String> {
        let slot =
            SlotRef::parse(slot).ok_or_else(|| format!("`{slot}` isn't <type-id>/<slot>"))?;
        let v = shipped_for_type(&slot.type_id)
            .and_then(|d| d.variants.get(variant))
            .ok_or_else(|| format!("{} has no panel `{variant}`", slot.type_id))?;
        if !v.supported {
            return Err(format!("The {} isn't supported yet", v.name));
        }
        self.panel_in_use(&slot, variant, "chosen in the window", true);
        Ok(())
    }

    /// The GUI puts a mouse on one of its DPI stages now (`SPEC.md` §5.1 DPI).
    async fn set_dpi_stage(&self, slot: &str, stage: u32) -> Result<(), String> {
        let slot =
            SlotRef::parse(slot).ok_or_else(|| format!("`{slot}` isn't <type-id>/<slot>"))?;
        if !self.registry.borrow().filled().contains(&slot) {
            return Err(format!("{} isn't connected", self.slot_label(&slot)));
        }
        self.session_do(SessionRequest::DpiStage { slot, stage })
            .await
    }

    /// The GUI makes a preset of a connected slot its temporary preset (`SPEC.md` §5.1
    /// Profiles: the copy of a shared temporary preset).
    async fn set_temporary_preset(&self, slot: &str, preset: &str) -> Result<(), String> {
        let slot =
            SlotRef::parse(slot).ok_or_else(|| format!("`{slot}` isn't <type-id>/<slot>"))?;
        if !self.registry.borrow().filled().contains(&slot) {
            return Err(format!("{} isn't connected", self.slot_label(&slot)));
        }
        // A copy made in the same breath is written before this request is read.
        self.reload();
        if self.config.borrow().preset(&slot.type_id, preset).is_none() {
            return Err(format!("{} has no preset `{preset}`", slot.type_id));
        }
        let target = ic_model::mapping::PresetTarget::Preset(preset.to_owned());
        self.session_do(SessionRequest::TemporaryPreset { slot, target })
            .await
    }

    /// A device's status, the first that applies (`SPEC.md` §5.2 Virtual devices).
    fn device_status(&self, device: Option<DeviceId>) -> String {
        if self.paused.get().is_some() {
            return "Paused".into();
        }
        let nodes = self.nodes.borrow();
        let states: Vec<&NodeState> = nodes
            .values()
            .filter(|(d, _)| Some(*d) == device)
            .map(|(_, s)| s)
            .collect();
        if let Some(NodeState::NoAccess(node)) =
            states.iter().find(|s| matches!(s, NodeState::NoAccess(_)))
        {
            format!("Error: no access to {node}")
        } else if let Some(NodeState::Failed(why)) =
            states.iter().find(|s| matches!(s, NodeState::Failed(_)))
        {
            format!("Error: {why}")
        } else if let Some(NodeState::Waiting(keys)) =
            states.iter().find(|s| matches!(s, NodeState::Waiting(_)))
        {
            // The evdev name: the GUI shows it in the user's layout (`SPEC.md` §5.2).
            match keys
                .first()
                .and_then(|c| ic_codes::Code::new(ic_codes::EventType::Key, *c).name())
            {
                Some(name) => format!("Waiting for you to release {name}"),
                None => "Waiting for you to release a key".into(),
            }
        } else if states.iter().any(|s| **s == NodeState::Grabbed) {
            "Remapped".into()
        } else {
            "Native".into()
        }
    }

    fn status(&self) -> Status {
        let paused = self.paused.get();
        let registry = self.registry.borrow();
        let ids = self.ids.borrow();
        let devices = registry
            .connected()
            .into_iter()
            .map(|(k, c)| {
                let slot = SlotRef::new(c.device.type_id.clone(), c.slot);
                let (preset_id, temporary) = self.preset_id(&slot);
                DeviceStatus {
                    name: c.device.name.clone(),
                    type_id: c.device.type_id.clone(),
                    slot: c.slot,
                    status: self.device_status(ids.get(k).copied()),
                    preset: self.preset_label(&slot),
                    preset_id: Some(preset_id),
                    temporary,
                    kind: match c.device.kind {
                        ic_definitions::Kind::Mouse => "mouse",
                        ic_definitions::Kind::Keyboard => "keyboard",
                        ic_definitions::Kind::Controller => "controller",
                    }
                    .to_owned(),
                    shipped: c.device.shipped,
                    ids: format!("{} {:04x}:{:04x}", c.device.bus, c.device.vid, c.device.pid),
                    player: self.player(&slot),
                    panel: self.panel(&slot),
                    dpi: ids
                        .get(k)
                        .and_then(|d| self.dpi_now.borrow().get(d).copied()),
                    no_access: ids.get(k).is_some_and(|d| {
                        self.nodes
                            .borrow()
                            .values()
                            .any(|(n, s)| n == d && matches!(s, NodeState::NoAccess(_)))
                    }),
                    pointer_hint: self.pointer_hints.borrow().contains(&slot),
                    unsupported: c.device.kind == ic_definitions::Kind::Controller
                        && !c.device.nodes.iter().any(|n| {
                            n.raw.kind == NodeKind::Event
                                && n.raw.keys.has(BTN_SOUTH)
                                && (0..=ABS_MAX).any(|a| n.raw.abs.has(a))
                        }),
                }
            })
            .collect();
        let active = self.active.borrow();
        let (undo, redo) = self.history.borrow().recent(HISTORY_SHOWN);
        Status {
            paused: paused.map(|r| r.describe().to_owned()),
            profile: active
                .as_ref()
                .map(|a| profile_name(&self.config.borrow(), a)),
            profile_id: active.clone(),
            latency: self
                .latency
                .lock()
                .ok()
                .and_then(|l| l.summary())
                .map(|s| ic_ipc::Latency {
                    events: s.total,
                    median_us: s.median,
                    p99_us: s.p99,
                    max_us: s.max,
                }),
            problems: self
                .store
                .as_ref()
                .map(|s| s.borrow().problems())
                .unwrap_or_default(),
            inputplumber: self.inputplumber.get(),
            recording: self
                .recording
                .borrow()
                .as_ref()
                .map(|r| if r.gui { "gui" } else { "quick" }.to_owned()),
            screens: self
                .bridge
                .borrow()
                .as_ref()
                .and_then(|b| b.layout())
                .map(|l| l.describe()),
            helper_missing: {
                let link = self.helper.borrow();
                let needed = !link.devices.is_empty() && link.client.is_none();
                link.missing.clone().filter(|_| needed)
            },
            devices,
            kept_pads: self.kept.borrow().iter().map(SlotRef::to_string).collect(),
            undo,
            redo,
        }
    }

    /// Tells the GUI when what Undo and Redo would do changed: after each request, and after
    /// a hand edit dropped steps.
    fn history_kick(&self) {
        let now = self.history.borrow().recent(HISTORY_SHOWN);
        if *self.history_shown.borrow() != now {
            *self.history_shown.borrow_mut() = now;
            self.broadcast();
        }
    }

    fn broadcast(&self) {
        if let Some(gui) = self.gui.borrow().as_ref() {
            let _ = gui.try_send(Event::State(self.status()));
        }
        let _ = self.tray_kick.try_send(());
    }

    /// What the tray shows now (`SPEC.md` §7.10).
    fn tray_view(&self) -> tray::View {
        let recording = self.recording.borrow().as_ref().map(|r| {
            if r.gui {
                tray::Recording::Gui
            } else {
                tray::Recording::Quick
            }
        });
        let unreadable = self
            .store
            .as_ref()
            .is_some_and(|s| !s.borrow().problems().is_empty());
        let no_access = self
            .nodes
            .borrow()
            .values()
            .any(|(_, s)| matches!(s, NodeState::NoAccess(_)));
        let error = if unreadable {
            Some("A file can’t be read")
        } else if no_access {
            Some("Device access is missing")
        } else {
            None
        };
        tray::View::new(
            &self.config.borrow(),
            self.active.borrow().as_deref(),
            self.paused.get().is_some(),
            recording,
            error,
        )
    }

    /// The tray's *Open* and *More profiles…* (`SPEC.md` §7.10): a GUI that is connected comes
    /// to the front; otherwise the GUI starts in a systemd unit of its own, never as a child of
    /// the service (ADR 0003), so a service restart or crash never takes it along. A GUI
    /// already open but not connected gets the second launch's request (single instance).
    fn open_gui(&self, tab: Option<&str>, token: Option<String>) -> Result<(), String> {
        if let Some(gui) = self.gui.borrow().as_ref() {
            let event = match tab {
                Some(tab) => Event::ShowTab {
                    tab: tab.to_owned(),
                    token,
                },
                None => Event::RaiseWindow { token },
            };
            let _ = gui.try_send(event);
            return Ok(());
        }
        // Installed next to the service (`SPEC.md` §6.3: both in the same version folder).
        let exe = std::env::current_exe().map_err(|e| format!("the service's own path: {e}"))?;
        let gui = exe.with_file_name("input-configurator");
        if !gui.is_file() {
            return Err(format!(
                "the app isn't installed: {} is missing",
                gui.display()
            ));
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let mut cmd = std::process::Command::new("systemd-run");
        cmd.args(["--user", "--collect", "--quiet"])
            .arg(format!("--unit=input-configurator-gui-{stamp}"))
            .arg("--description=Input Configurator");
        // On Wayland, the click's activation token lets the new window take the focus.
        if let Some(token) = token {
            cmd.arg(format!("--setenv=XDG_ACTIVATION_TOKEN={token}"));
        }
        cmd.arg("--").arg(&gui);
        if let Some(tab) = tab {
            cmd.args(["--tab", tab]);
        }
        let notes = self.notes.clone();
        std::thread::Builder::new()
            .name("open-gui".into())
            .spawn(move || {
                let why = match cmd.output() {
                    Ok(out) if out.status.success() => return,
                    Ok(out) => String::from_utf8_lossy(&out.stderr).trim().to_owned(),
                    Err(e) => format!("systemd-run: {e}"),
                };
                tracing::error!("couldn't open the app: {why}");
                let _ =
                    notes.try_send((Note::Files, "Input Configurator couldn't open".into(), why));
            })
            .map_err(|e| format!("a thread to open the app: {e}"))?;
        Ok(())
    }

    /// The tray's *Quit* (`SPEC.md` §7.10): the GUI closes first, without asking, then the
    /// service stops as on SIGTERM, a clean exit.
    async fn quit(&self) {
        tracing::info!("Quit from the tray: stopping");
        let gui = self.gui.borrow().clone();
        if let Some(gui) = gui {
            let _ = gui.try_send(Event::Quit);
            // Its connection closes as it goes; it doesn't take longer than this.
            for _ in 0..40 {
                if self.gui.borrow().is_none() {
                    break;
                }
                Timer::after(Duration::from_millis(50)).await;
            }
        }
        let _ = self.quit.try_send(());
    }

    async fn handle(&self, role: Role, msg: ClientMessage) -> ServiceMessage {
        let result = if role == Role::Cli && !msg.body.allowed_for_cli() {
            Err(ErrorReply::new(
                ErrorCode::NotAllowed,
                "not allowed from the command line",
            ))
        } else {
            let done = match msg.body {
                Request::Status => Ok(()),
                Request::Pause => self.engine_do(Input::Pause).await,
                Request::Resume => self.engine_do(Input::Resume).await,
                Request::Reset { path } => self.reset(&path),
                Request::SelectProfile { profile } => self.select_profile(&profile).await,
                Request::SetPreset { slot, preset } => self.set_preset(&slot, &preset).await,
                Request::Identify { slot } => self.identify(&slot),
                Request::StartRecording => self.start_recording(true).await,
                Request::RecordFocus { focused } => {
                    self.session_do(SessionRequest::RecordFocus(focused)).await
                }
                Request::QuickRecord => self.quick_record(ic_core::recorder::Trim::default()).await,
                Request::StopRecording => {
                    let gui = self.recording.borrow().as_ref().map(|r| r.gui);
                    let result = match gui {
                        Some(true) => {
                            // The click that pressed Stop isn't recorded (`SPEC.md` §5.2 Macros).
                            let trim = ic_core::recorder::Trim {
                                keys: Vec::new(),
                                stop_clicks: 1,
                            };
                            match self.stop_recording(Why::User, trim).await {
                                Ok(()) => self
                                    .stopped
                                    .borrow_mut()
                                    .take()
                                    .map(|steps| {
                                        let mut m = ic_model::macros::Macro::new("");
                                        m.steps = steps;
                                        Reply::Recorded {
                                            macro_toml: m.to_toml(None),
                                        }
                                    })
                                    .ok_or_else(|| "the recording didn't end".to_owned()),
                                Err(e) => Err(e),
                            }
                        }
                        _ => Err("The app isn't recording".to_owned()),
                    };
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: result
                            .map_err(|message| ErrorReply::new(ErrorCode::Internal, message)),
                    };
                }
                Request::Cursor => {
                    let bridge = self.bridge.borrow().clone();
                    let pos = match bridge {
                        Some(b) => b.cursor().await,
                        None => None,
                    };
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: pos
                            .map(|(x, y)| Reply::Cursor {
                                x: x.round() as i32,
                                y: y.round() as i32,
                            })
                            .ok_or(ErrorReply::new(
                                ErrorCode::Internal,
                                "the cursor position can't be read (KDE Plasma only)",
                            )),
                    };
                }
                Request::Subscribe { inputs, outputs } => {
                    self.set_streams(inputs, outputs).await;
                    Ok(())
                }
                Request::Capture { on } => self.capture(on, false).await,
                Request::Config => {
                    let items = self
                        .store
                        .as_ref()
                        .map(|s| s.borrow().snapshot())
                        .unwrap_or_default();
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: Ok(Reply::Config { items }),
                    };
                }
                Request::Apply {
                    label,
                    focus,
                    changes,
                } => {
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: self.apply_batch(label, focus, &changes),
                    };
                }
                Request::Undo | Request::Redo => {
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: self.undo_redo(msg.body == Request::Undo).await,
                    };
                }
                Request::ForgetSlot { slot } => {
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: self.forget_slot(&slot).await,
                    };
                }
                Request::ReleaseController { slot } => {
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: self.release_controller(&slot).await,
                    };
                }
                Request::PointerHintSeen { slot } => {
                    if let Some(s) = SlotRef::parse(&slot) {
                        self.pointer_hints.borrow_mut().remove(&s);
                    }
                    self.broadcast();
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: Ok(Reply::Status(self.status())),
                    };
                }
                Request::AllDevices => {
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: self.all_devices(),
                    };
                }
                Request::Definitions => {
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: Ok(Reply::Definitions {
                            types: self.definitions(),
                        }),
                    };
                }
                Request::SetPanel { slot, variant } => self.set_panel(&slot, &variant),
                Request::SetDpiStage { slot, stage } => self.set_dpi_stage(&slot, stage).await,
                Request::SetTemporaryPreset { slot, preset } => {
                    self.set_temporary_preset(&slot, &preset).await
                }
                Request::Backups => {
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: self.backup_list(),
                    };
                }
                Request::Import {
                    source,
                    backup,
                    changes,
                } => {
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: self.import(&source, backup, &changes),
                    };
                }
                Request::Restore { file } => {
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: self.restore(&file).await,
                    };
                }
                Request::BackupBeforeUpdate { to } => {
                    return ServiceMessage::Response {
                        id: msg.id,
                        result: self.backup_before_update(&to),
                    };
                }
            };
            done.map(|()| Reply::Status(self.status()))
                .map_err(|message| ErrorReply::new(ErrorCode::Internal, message))
        };
        ServiceMessage::Response { id: msg.id, result }
    }

    /// SIGTERM, SIGINT: a full release, then exit 0 (ADR 0016).
    async fn clean_exit(&self) {
        if let Err(e) = self.engine_do(Input::Exit).await {
            tracing::error!("full release on exit: {e}");
        }
        let bridge = self.bridge.borrow().clone();
        if let Some(b) = bridge {
            b.unload().await;
        }
        // The mice's own DPI, queued by the release (`--restore-devices` writes it again).
        self.razer.flush(Duration::from_millis(500));
        let _ = fs::remove_file(&self.socket);
        // A clean exit: the crash-loop guard doesn't count it.
        let _ = fs::remove_file(&self.marker);
        tracing::info!("stopped");
    }
}

/// Watches the controller helper's connection. When the helper closes it (stopped, crashed,
/// updated), it has shown every pad again: the service hides them again through a new
/// connection (`SPEC.md` §5.2 Ghost controller). While a pad needs the helper and it's missing,
/// tries again every [`HELPER_RETRY`].
async fn helper_loop(svc: Rc<Service>) {
    loop {
        let watch = svc
            .helper
            .borrow()
            .client
            .as_ref()
            .and_then(|c| c.watch_fd().ok())
            .and_then(|fd| Async::new_nonblocking(fd).ok());
        let kicked = async {
            let _ = svc.helper_kicked.recv().await;
        };
        if let Some(w) = watch {
            future::or(
                async {
                    let _ = w.readable().await;
                },
                kicked,
            )
            .await;
            drop(w);
            let closed = svc
                .helper
                .borrow()
                .client
                .as_ref()
                .is_some_and(helper::Client::closed);
            if closed {
                svc.helper_lost("the controller helper closed the connection".into());
                svc.sync_helper();
            }
        } else if svc.helper.borrow().devices.is_empty() {
            kicked.await;
        } else {
            Timer::after(HELPER_RETRY).await;
            while svc.helper_kicked.try_recv().is_ok() {}
            svc.sync_helper();
        }
    }
}

/// The input device (`/sys/devices/…/inputN`) an event node belongs to.
fn input_path(raw: &RawNode) -> Option<String> {
    raw.ancestors
        .first()
        .filter(|a| a.subsystem == "input")
        .map(|a| a.syspath.clone())
}

/// InputPlumber may already grab controllers: the service says so and never fights for the
/// device (`SPEC.md` §6.3 Coexistence).
async fn inputplumber_check(svc: Rc<Service>) {
    if crate::desktop::inputplumber_active().await {
        tracing::warn!(
            "InputPlumber is running: it may take controllers; disable it or leave that controller alone"
        );
        svc.inputplumber.set(true);
        svc.broadcast();
    }
}

/// Applies the device thread's reports.
async fn device_report_loop(svc: Rc<Service>) {
    while let Ok(r) = svc.hid_reports.recv().await {
        match r {
            device_thread::Report::Panel { node, panel } => {
                let Some((_, slot)) = svc.panels.borrow().get(&node).cloned() else {
                    continue;
                };
                // 1 two-button, 2 seven-button, 3 twelve-button (`spikes/README.md`).
                let variant = match panel {
                    1 => "side2",
                    2 => "side7",
                    3 => "side12",
                    _ => continue,
                };
                svc.panel_in_use(&slot, variant, "swap report", true);
            }
            device_thread::Report::Dpi { device, current } => {
                let Some(key) = svc.dpi_keys.borrow().get(&device).cloned() else {
                    continue;
                };
                // Kept across a restart in the session: the mouse may still be on the app's
                // DPI (`SPEC.md` §5.2 Emergency stop and failures).
                let kept = svc.own_dpi.borrow().get(&key);
                let Some(own) = kept.or(current) else {
                    continue;
                };
                svc.own_dpi.borrow_mut().set(&key, own);
                svc.dpi_now
                    .borrow_mut()
                    .insert(device, current.unwrap_or(own));
                let _ = svc
                    .engine
                    .try_send(Command::request(SessionRequest::DpiOwn {
                        device,
                        own,
                        current: current.unwrap_or(own),
                    }));
            }
        }
    }
}

async fn report_loop(svc: Rc<Service>) {
    while let Ok(r) = svc.reports.recv().await {
        svc.apply(r);
    }
}

/// udev events for input and hidraw devices; a burst (a device's nodes appear one by one) is
/// handled once, 250 ms after it ends.
async fn hotplug_loop(svc: Rc<Service>) {
    let socket = udev::MonitorBuilder::new()
        .and_then(|b| b.match_subsystem("input"))
        .and_then(|b| b.match_subsystem("hidraw"))
        .and_then(|b| b.listen())
        .and_then(Async::new);
    let socket = match socket {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("no hotplug: can't watch udev ({e})");
            return;
        }
    };
    loop {
        if socket.readable().await.is_err() {
            return;
        }
        socket.get_ref().iter().for_each(drop);
        loop {
            let more = future::or(async { socket.readable().await.is_ok() }, async {
                Timer::after(Duration::from_millis(250)).await;
                false
            })
            .await;
            if !more {
                break;
            }
            socket.get_ref().iter().for_each(drop);
        }
        let changes = svc.registry.borrow_mut().rescan();
        match changes {
            Ok(c) if !c.is_empty() => {
                tracing::info!(
                    "devices: {} connected, {} disconnected",
                    c.added.len(),
                    c.removed.len()
                );
                // A generic type's file is written or grown before its device opens with the
                // merged definition (`SPEC.md` §6.5); never deleted here.
                let types = svc.sync_types(false);
                if !types.is_empty() {
                    svc.config_changed(&types);
                }
                svc.close_devices(&c.removed);
                if svc.session_active.get() {
                    svc.open_devices(&c.added);
                }
                svc.broadcast();
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("{e}"),
        }
    }
}

/// Watches the configuration folder and reloads 200 ms after the last change (`SPEC.md` §6.5).
/// inotify isn't recursive: every folder is watched, again after each rescan (new folders), and
/// the parent too, so a folder that disappears is noticed when it comes back.
async fn config_loop(svc: Rc<Service>) {
    let Some(store) = &svc.store else { return };
    let dir = store.borrow().dir().to_path_buf();
    let fd = match inotify::init(inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK)
        .map_err(io::Error::from)
        .and_then(Async::new)
    {
        Ok(fd) => fd,
        Err(e) => {
            tracing::error!("no live reload: can't watch the configuration folder ({e})");
            return;
        }
    };
    let watch = |fd: &Async<std::os::fd::OwnedFd>| {
        let flags = inotify::WatchFlags::CREATE
            | inotify::WatchFlags::DELETE
            | inotify::WatchFlags::CLOSE_WRITE
            | inotify::WatchFlags::MODIFY
            | inotify::WatchFlags::MOVED_FROM
            | inotify::WatchFlags::MOVED_TO
            | inotify::WatchFlags::DELETE_SELF
            | inotify::WatchFlags::MOVE_SELF
            | inotify::WatchFlags::ONLYDIR;
        if let Some(parent) = dir.parent() {
            let _ = inotify::add_watch(fd.get_ref(), parent, flags);
        }
        for folder in config_files::folders(&dir) {
            let _ = inotify::add_watch(fd.get_ref(), &folder, flags);
        }
    };
    watch(&fd);
    let mut buf = [0u8; 4096];
    let drain = |fd: &Async<std::os::fd::OwnedFd>, buf: &mut [u8]| {
        while rustix::io::read(fd.get_ref(), &mut *buf).is_ok_and(|n| n > 0) {}
    };
    loop {
        if fd.readable().await.is_err() {
            return;
        }
        drain(&fd, &mut buf);
        // Editors save through temporary files: wait until the folder is quiet for 200 ms.
        loop {
            let more = future::or(async { fd.readable().await.is_ok() }, async {
                Timer::after(Duration::from_millis(200)).await;
                false
            })
            .await;
            if !more {
                break;
            }
            drain(&fd, &mut buf);
        }
        watch(&fd);
        svc.reload();
    }
}

/// Forwards the keystroke streams to the GUI; never logged (ADR 0014, 0019).
async fn stream_loop(svc: Rc<Service>) {
    while let Ok(s) = svc.streams.recv().await {
        let Some(gui) = svc.gui.borrow().clone() else {
            continue;
        };
        if svc.overflow.swap(false, Ordering::Relaxed) {
            let _ = gui.try_send(Event::StreamOverflow);
        }
        let event = match s {
            Stream::Input { slot, input, value } => StreamEvent::Input {
                slot: slot.to_string(),
                input,
                value,
            },
            Stream::Output { slot, code, value } => StreamEvent::Output {
                slot: slot.to_string(),
                code: code.to_string(),
                value,
            },
        };
        if gui.try_send(Event::Stream(event)).is_err() {
            svc.overflow.store(true, Ordering::Relaxed);
        }
    }
}

/// A profile by id, else by name (ignoring case).
fn find_profile(config: &Config, wanted: &str) -> Option<String> {
    if config.profiles.contains_key(wanted) {
        return Some(wanted.to_owned());
    }
    config
        .profiles
        .iter()
        .find(|(_, p)| names::same_name(&p.name, wanted))
        .map(|(id, _)| id.clone())
}

/// Shows notifications one after the other.
async fn notify_loop(svc: Rc<Service>) {
    enum Next {
        Note(Option<(Note, String, String)>),
        Closed(Option<u32>),
    }
    let mut notifier = Notifier::connect().await;
    let mut closed = notifier.closed_stream().await;
    loop {
        let note = async { Next::Note(svc.notes_rx.recv().await.ok()) };
        let gone = async {
            match closed.as_mut() {
                Some(s) => Next::Closed(s.next().await.map(|m| {
                    m.body()
                        .deserialize::<(u32, u32)>()
                        .map_or(0, |(id, _reason)| id)
                })),
                None => future::pending().await,
            }
        };
        match future::or(note, gone).await {
            Next::Note(Some((kind, summary, body))) => {
                notifier.send(kind, &summary, &body).await;
            }
            Next::Note(None) => return,
            Next::Closed(Some(id)) => notifier.closed(id),
            Next::Closed(None) => closed = None,
        }
    }
}

/// Follows the session's `Active` property (logind).
async fn session_loop(svc: Rc<Service>) {
    let Some(logind) = svc.logind.clone() else {
        return;
    };
    let mut changes = logind.active_changes().await;
    while let Some(change) = changes.next().await {
        let Ok(mut active) = change.get().await else {
            continue;
        };
        // A session can be inactive for a moment around suspend: the kernel switches the virtual
        // terminal, and NVIDIA's sleep scripts switch to their own for 1.5 s before the freeze
        // and 1.3 s after it on the reference machine (spikes/README.md). Only an inactive
        // period of 1 s or more counts, not counting time frozen for suspend, and none while a
        // suspend is in progress or less than 1 s after it, so a resume doesn't cost a full
        // release (suspend isn't one, SPEC.md §5.2 Profiles and state).
        while !active {
            let next = future::or(async { Some(changes.next().await) }, async {
                awake::after(INACTIVE_GRACE).await;
                None
            })
            .await;
            match next {
                None if svc.suspend_in_progress() => continue,
                None => break,
                Some(None) => return,
                Some(Some(c)) => active = c.get().await.unwrap_or(active),
            }
        }
        svc.session_changed(active).await;
    }
}

/// Before suspend, every source stops and what the virtual devices hold is released, behind a
/// delay lock; after resume, a new lock (`SPEC.md` §5.2 Profiles and state).
async fn sleep_loop(svc: Rc<Service>) {
    let Some(logind) = svc.logind.clone() else {
        return;
    };
    let mut signals = match logind.sleep_signals().await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("no suspend handling: {e}");
            return;
        }
    };
    let mut lock = match logind.inhibit_sleep().await {
        Ok(fd) => Some(fd),
        Err(e) => {
            tracing::warn!("no suspend delay lock: {e}");
            None
        }
    };
    while let Some(msg) = signals.next().await {
        let Ok(going) = msg.body().deserialize::<bool>() else {
            continue;
        };
        if going {
            svc.sleeping.set(true);
            tracing::info!("suspending: releasing everything held");
            if let Err(e) = svc.engine_do(Input::Suspend).await {
                tracing::error!("release before suspend: {e}");
            }
            // The monotonic clock may count the time asleep (suspend-to-idle, VMs): without
            // this, systemd would kill the service on resume for a missed watchdog.
            notify(&format!("WATCHDOG_USEC={}", SLEEP_WATCHDOG.as_micros()));
            drop(lock.take());
        } else {
            tracing::info!("resumed");
            // The G910 may have lost power: its G-key mode again; the mice their DPI.
            svc.hid.send(device_thread::Command::Reapply);
            let _ = svc.engine.try_send(Command::request(SessionRequest::Woke));
            svc.sleeping.set(false);
            svc.woke_at.set(Some(Instant::now()));
            notify(&format!("WATCHDOG_USEC={}", WATCHDOG.as_micros()));
            lock = logind.inhibit_sleep().await.ok();
        }
    }
}

/// Feeds systemd's watchdog every second, but only while the reader and the engine both woke
/// up in the last 2 s (`SPEC.md` §5.2 Emergency stop and failures, ADR 0016).
async fn watchdog_loop(svc: Rc<Service>) {
    let limit = Duration::from_secs(2);
    let tick = Duration::from_secs(1);
    let mut stalled = false;
    loop {
        let start = Instant::now();
        Timer::after(tick).await;
        if awake::was_frozen(tick, start.elapsed()) {
            // Thawed after suspend: the reader and the engine haven't had a chance to run yet.
            continue;
        }
        let reader = svc.reader_beat.recent(&svc.clock, limit);
        let engine = svc.engine_beat.recent(&svc.clock, limit);
        if reader && engine {
            notify("WATCHDOG=1");
            stalled = false;
        } else if !stalled {
            stalled = true;
            tracing::error!(
                "watchdog not fed: {} hasn't woken up for 2 s",
                if reader { "the engine" } else { "the reader" }
            );
        }
    }
}

/// One connection (ADR 0014): the peer check, the hellos, then frames.
async fn client(svc: Rc<Service>, stream: Async<UnixStream>) {
    match client_inner(&svc, &stream).await {
        Ok(()) => {}
        Err(e) => tracing::debug!("connection closed: {e}"),
    }
}

async fn client_inner(svc: &Service, stream: &Async<UnixStream>) -> io::Result<()> {
    let uid = rustix::net::sockopt::socket_peercred(stream.get_ref())?.uid;
    if uid != rustix::process::getuid() {
        tracing::warn!("refused a connection from uid {}", uid.as_raw());
        return Ok(());
    }
    let mut s = stream;
    let ours = Hello::new(Role::Service, VERSION);
    s.write_all(ours.to_line().as_bytes()).await?;
    let line = future::or(read_line(stream), async {
        Timer::after(Duration::from_secs(5)).await;
        Err(io::Error::new(io::ErrorKind::TimedOut, "no hello"))
    })
    .await?;
    let theirs = Hello::parse(&line).map_err(io::Error::other)?;
    if !ours.matches(&theirs) || theirs.role == Role::Service {
        return Ok(()); // the client sees the versions in our hello and says so
    }
    tracing::debug!("{:?} connected", theirs.role);

    // Room for a burst of stream events; a GUI that stops reading loses them (StreamOverflow).
    let (tx, events) = async_channel::bounded::<Event>(1024);
    if theirs.role == Role::Gui {
        let connected = svc.gui.borrow().clone();
        if let Some(gui) = connected {
            let _ = gui.try_send(Event::RaiseWindow { token: None });
            s.write_all(&ic_ipc::encode(&ServiceMessage::Event(Event::Busy)))
                .await?;
            return Ok(());
        }
        *svc.gui.borrow_mut() = Some(tx);
        tracing::info!("the GUI connected");
    } else {
        drop(tx); // a CLI gets responses only
    }
    let result = frames(svc, theirs.role, stream, &events).await;
    if theirs.role == Role::Gui {
        *svc.gui.borrow_mut() = None;
        tracing::info!("the GUI disconnected");
        // Key capture's grabs end at once with the GUI, even after its field stopped
        // listening, while keys are still held (`SPEC.md` §5.2 Keys and keyboard layout).
        if let Err(e) = svc.capture(false, true).await {
            tracing::error!("ending key capture: {e}");
        }
        // A GUI recording ends with its GUI; its steps go with its draft (`SPEC.md` §5.1 Macros).
        let gui_recording = svc.recording.borrow().as_ref().is_some_and(|r| r.gui);
        if gui_recording {
            let _ = svc
                .stop_recording(Why::GuiGone, ic_core::recorder::Trim::default())
                .await;
        }
        // The keystroke streams end with the GUI (ADR 0014).
        svc.set_streams(false, false).await;
    }
    result
}

async fn frames(
    svc: &Service,
    role: Role,
    stream: &Async<UnixStream>,
    events: &async_channel::Receiver<Event>,
) -> io::Result<()> {
    enum Next {
        Read(io::Result<usize>),
        Event(Box<Event>),
    }
    let mut s = stream;
    let mut decoder = Decoder::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let mut r = stream;
        let next = future::or(async { Next::Read(r.read(&mut buf).await) }, async {
            match events.recv().await {
                Ok(e) => Next::Event(Box::new(e)),
                Err(_) => future::pending().await,
            }
        })
        .await;
        match next {
            Next::Read(Ok(0)) => return Ok(()),
            Next::Read(Err(e)) => return Err(e),
            Next::Read(Ok(n)) => {
                decoder.push(&buf[..n]);
                while let Some(msg) = decoder
                    .message::<ClientMessage>()
                    .map_err(io::Error::other)?
                {
                    let reply = svc.handle(role, msg).await;
                    svc.history_kick();
                    s.write_all(&ic_ipc::encode(&reply)).await?;
                }
            }
            Next::Event(e) => {
                s.write_all(&ic_ipc::encode(&ServiceMessage::Event(*e)))
                    .await?
            }
        }
    }
}

/// Reads the hello line one byte at a time, so nothing after it is consumed.
async fn read_line(stream: &Async<UnixStream>) -> io::Result<String> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    let mut s = stream;
    while line.len() < HELLO_MAX {
        if s.read(&mut byte).await? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        line.push(byte[0]);
        if byte[0] == b'\n' {
            return String::from_utf8(line).map_err(io::Error::other);
        }
    }
    Err(io::Error::other("hello line too long"))
}

/// A vendor hidraw node, opened for the device thread.
fn open_hidraw(devnode: &str) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(devnode)
}

/// The shipped definition of a type id.
fn shipped_for_type(type_id: &str) -> Option<&'static Definition> {
    ic_definitions::shipped().iter().find(|d| d.id == type_id)
}

/// The ranges of a node's absolute axes (a pad's sticks, triggers and hat), read from its open
/// file without reading events.
fn axis_ranges(raw: &crate::devices::RawNode, file: &fs::File) -> BTreeMap<u16, (i32, i32)> {
    (0..=0x3f)
        .filter(|c| raw.abs.has(*c))
        .filter_map(|c| evdev::abs_info(file, c).map(|(_, min, max)| (c, (min, max))))
        .collect()
}

/// The KWin bridge (ADR 0017): the screen layout goes to the engine (the absolute pointer's
/// range, the macros' position check) and to the status.
async fn bridge_loop(svc: Rc<Service>) {
    let runtime = match paths::runtime_dir() {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("no KWin bridge: {e}");
            return;
        }
    };
    let Some(bridge) = kwin::Bridge::connect(&runtime).await else {
        return;
    };
    let bridge = Rc::new(bridge);
    *svc.bridge.borrow_mut() = Some(bridge.clone());
    bridge
        .run(|layout| {
            svc.layout_epoch.set(svc.layout_epoch.get() + 1);
            let bounds = layout.map(kwin::Layout::bounds);
            if svc
                .engine
                .try_send(Command::input(Input::Layout(bounds)))
                .is_err()
            {
                tracing::warn!("the engine isn't answering: screen layout not applied");
            }
            svc.broadcast();
        })
        .await;
}

/// The recording's limits and its click positions: a recording stops by itself after 10 minutes
/// (`SPEC.md` §5.1 Macros), and each recorded mouse press gets the cursor position from the KWin
/// bridge when the option is on.
async fn recording_loop(svc: Rc<Service>) {
    loop {
        enum Next {
            Cursor(u64, usize),
            Quick(Vec<u16>),
            Tick,
        }
        let next = future::or(
            future::or(
                async {
                    match svc.cursor_asked.recv().await {
                        Ok((id, index)) => Next::Cursor(id, index),
                        Err(_) => future::pending().await,
                    }
                },
                async {
                    match svc.quick_pressed.recv().await {
                        Ok(trim) => Next::Quick(trim),
                        Err(_) => future::pending().await,
                    }
                },
            ),
            async {
                Timer::after(Duration::from_secs(1)).await;
                Next::Tick
            },
        )
        .await;
        if let Next::Quick(keys) = &next {
            let trim = ic_core::recorder::Trim {
                keys: keys.clone(),
                stop_clicks: 0,
            };
            if let Err(e) = svc.quick_record(trim).await {
                tracing::info!("quick-record shortcut: {e}");
            }
        }
        if let Next::Cursor(id, index) = next {
            let bridge = svc.bridge.borrow().clone();
            if let Some(b) = bridge
                && let Some((x, y)) = b.cursor().await
            {
                let _ = svc
                    .engine
                    .try_send(Command::request(SessionRequest::RecordPosition {
                        id,
                        index,
                        x: x.round() as i32,
                        y: y.round() as i32,
                    }));
            }
        }
        #[cfg(feature = "test-hooks")]
        let limit = crate::test_hooks::recording_limit().unwrap_or(RECORDING_LIMIT);
        #[cfg(not(feature = "test-hooks"))]
        let limit = RECORDING_LIMIT;
        let over = svc
            .recording
            .borrow()
            .as_ref()
            .is_some_and(|r| r.why.is_none() && r.started.elapsed() >= limit);
        if over {
            tracing::info!("recording: 10 minutes reached");
            let _ = svc
                .stop_recording(Why::TimeLimit, ic_core::recorder::Trim::default())
                .await;
        }
    }
}

/// The tray icon (`SPEC.md` §7.10): shown or hidden as the setting says, and kept up to date
/// with what it shows. The icon registers with the desktop's tray whenever one appears: a
/// service started before the desktop's panel gets its icon once the panel is up.
async fn tray_loop(svc: Rc<Service>) {
    use ksni::TrayMethods as _;
    let mut handle: Option<ksni::Handle<tray::Tray>> = None;
    let mut shown: Option<tray::View> = None;
    loop {
        let wanted = svc.config.borrow().settings.tray_icon;
        if wanted && handle.is_none() {
            let view = svc.tray_view();
            let (t, online) = tray::Tray::new(view.clone(), svc.tray_picks.clone());
            match t.assume_sni_available(true).spawn().await {
                Ok(h) => {
                    tracing::info!("tray icon shown");
                    handle = Some(h);
                    shown = Some(view);
                    *svc.tray_online.borrow_mut() = Some(online);
                }
                Err(e) => tracing::warn!("no tray icon: {e}"),
            }
        } else if !wanted && let Some(h) = handle.take() {
            h.shutdown().await;
            shown = None;
            *svc.tray_online.borrow_mut() = None;
            tracing::info!("tray icon hidden (Settings)");
        }
        if let Some(h) = &handle {
            let view = svc.tray_view();
            if shown.as_ref() != Some(&view) {
                let new = view.clone();
                if h.update(move |t| t.view = new).await.is_none() {
                    tracing::warn!("the tray icon stopped; starting it again");
                    handle = None;
                    *svc.tray_online.borrow_mut() = None;
                    continue;
                }
                shown = Some(view);
            }
        }
        if svc.tray_kicked.recv().await.is_err() {
            return;
        }
    }
}

/// What the user picked in the tray menu.
async fn tray_action_loop(svc: Rc<Service>) {
    use tray::Action;
    while let Ok((action, token)) = svc.tray_picked.recv().await {
        tracing::info!("tray: {action:?}");
        let done = match action {
            Action::Profile(id) => svc.select_profile(&id).await,
            Action::MoreProfiles => svc.open_gui(Some("profiles"), token),
            Action::Pause => svc.engine_do(Input::Pause).await,
            Action::Resume => svc.engine_do(Input::Resume).await,
            // Stopping: the click that opened the menu and the one that chose *Stop
            // recording* aren't recorded (`SPEC.md` §5.2 Macros).
            Action::Record => {
                let trim = ic_core::recorder::Trim {
                    keys: Vec::new(),
                    stop_clicks: 2,
                };
                svc.quick_record(trim).await
            }
            Action::Open => svc.open_gui(None, token),
            Action::Quit => {
                svc.quit().await;
                Ok(())
            }
        };
        if let Err(e) = done {
            tracing::warn!("tray: {e}");
        }
        // The menu shows the state again, e.g. a profile choice that didn't happen.
        svc.broadcast();
    }
}

/// Starting paused because it was paused (`SPEC.md` §5.2 Profiles and state): the tray icon
/// shows it; when the icon is hidden, or no desktop tray took it within a few seconds (e.g.
/// GNOME without the AppIndicator extension), a notification says so instead.
async fn starting_paused(svc: Rc<Service>) {
    if svc.paused.get() != Some(PauseReason::Saved) {
        return;
    }
    let visible = || {
        svc.tray_online
            .borrow()
            .as_ref()
            .is_some_and(|o| o.load(Ordering::Relaxed))
    };
    if svc.config.borrow().settings.tray_icon {
        for _ in 0..40 {
            if visible() {
                tracing::info!("starting paused: the tray icon shows it");
                return;
            }
            Timer::after(Duration::from_millis(250)).await;
        }
    }
    if svc.paused.get() == Some(PauseReason::Saved) {
        tracing::info!("starting paused, and the tray icon can't be seen: notified");
        svc.note_paused(PauseReason::Saved);
    }
}

/// The reply to a written batch: each path's new version (`None`: deleted).
fn applied(written: &[crate::config_files::Written]) -> Reply {
    Reply::Applied {
        versions: written
            .iter()
            .map(|(p, _, after)| (p.clone(), after.as_deref().map(ic_ipc::version)))
            .collect(),
    }
}

fn apply_error(e: crate::config_files::ApplyError) -> ErrorReply {
    use crate::config_files::ApplyError;
    match e {
        ApplyError::Conflict(paths) => ErrorReply {
            code: ErrorCode::Conflict,
            message: "Changed outside the app meanwhile: reloaded, nothing was written".into(),
            paths,
        },
        ApplyError::Invalid(path, why) => ErrorReply {
            code: ErrorCode::Invalid,
            message: format!("{path}: {why}"),
            paths: vec![path],
        },
        ApplyError::Io(why) => ErrorReply::new(ErrorCode::Internal, why),
    }
}
