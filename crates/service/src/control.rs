//! The service's control thread (ADR 0016): one `async-io` thread for the IPC server (ADR 0014),
//! udev hotplug and the slot map, the state file, and signals. It never touches input: the
//! engine and the readers run on their own threads.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_executor::LocalExecutor;
use async_io::{Async, Timer};
use async_signal::{Signal, Signals};
use futures_lite::{AsyncReadExt, AsyncWriteExt, StreamExt, future};
use ic_core::engine::{DeviceId, Engine, Input, NodeId, PauseReason, Stream};
use ic_core::resolve;
use ic_core::resolve::{DeviceInfo, NodeInfo};
use ic_core::session::{Request as SessionRequest, Session};
use ic_ipc::{
    ClientMessage, Decoder, DeviceStatus, ErrorCode, ErrorReply, Event, HELLO_MAX, Hello, Reply,
    Request, Role, ServiceMessage, Status, StreamEvent,
};
use ic_model::config::{Config, StartProfile};
use ic_model::ids::SlotRef;
use ic_model::ids::{NO_PRESET, NO_PRESET_EXCEPT_GLOBAL};
use ic_model::mapping::PresetTarget;
use ic_model::names::{self, NameKind};
use ic_model::profile::Entry;
use ic_model::state::{Loaded, State};

use crate::config_files::Store;
use crate::desktop::{Logind, Note, Notifier};
use crate::devices::NodeKind;
use crate::engine_thread::{self, Command, Report};
use crate::latency::Latency;
use crate::notify::notify;
use crate::registry::{Key, Registry};
use crate::safety::{Clock, Heartbeat, Safety};
use crate::{config_files, guard, nodes, paths, reader};
use ic_definitions::{VirtualDevice, shipped_for};
use rustix::fs::inotify;

const KEY_MAX: u16 = 0x2ff;
const REL_MAX: u16 = 0x0f;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The unit's `WatchdogSec=` (`SPEC.md` §5.2 Emergency stop and failures).
const WATCHDOG: Duration = Duration::from_secs(5);
/// How long a session must stay inactive before everything is released.
const INACTIVE_GRACE: Duration = Duration::from_secs(1);
/// The watchdog timeout while suspended.
const SLEEP_WATCHDOG: Duration = Duration::from_secs(24 * 3600);
/// How long a request waits for the engine before answering with an error.
const ENGINE_TIMEOUT: Duration = Duration::from_secs(2);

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
    state: Arc<Mutex<State>>,
    state_file: PathBuf,
    paused: Cell<Option<PauseReason>>,
    registry: RefCell<Registry>,
    /// Each connected device's id for the reader and the engine.
    ids: RefCell<BTreeMap<Key, DeviceId>>,
    /// Each open node's device and what the engine thread last reported about it.
    nodes: RefCell<BTreeMap<NodeId, (DeviceId, NodeState)>>,
    /// The configuration files and what the session was last given from them.
    store: Option<RefCell<Store>>,
    config: RefCell<Arc<Config>>,
    /// The active profile, for the status.
    active: RefCell<Option<String>>,
    logind: Option<Logind>,
    /// The user's session is active (`SPEC.md` §5.2 Profiles and state): devices are opened
    /// only then.
    session_active: Cell<bool>,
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
    let socket = runtime.join(ic_ipc::SOCKET);
    let listener = bind(&socket)?;
    let svc = Rc::new(Service {
        engine: cmd_tx,
        streams: stream_rx,
        overflow,
        latency,
        temporary: RefCell::new(BTreeMap::new()),
        reports: rep_rx,
        reader,
        state,
        state_file,
        paused: Cell::new(paused),
        registry: RefCell::new(registry),
        ids: RefCell::new(BTreeMap::new()),
        nodes: RefCell::new(BTreeMap::new()),
        store: store.map(RefCell::new),
        logind,
        session_active: Cell::new(true),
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
    });
    if let Some(l) = &svc.logind {
        svc.session_active.set(async_io::block_on(l.active()));
    }
    let keys: Vec<Key> = svc.registry.borrow().keys();
    if svc.session_active.get() {
        svc.open_devices(&keys);
    }
    tracing::info!("{} devices connected", keys.len());
    if let Some(reason) = paused {
        svc.note_paused(reason);
    }
    svc.note_files();
    Ok((svc, listener))
}

/// What the engine thread last reported about a node.
#[derive(Clone, Debug, PartialEq, Eq)]
enum NodeState {
    Open,
    Waiting,
    Grabbed,
    Failed(String),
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
        ex.spawn(hotplug_loop(svc.clone())).detach();
        ex.spawn(watchdog_loop(svc.clone())).detach();
        ex.spawn(config_loop(svc.clone())).detach();
        ex.spawn(notify_loop(svc.clone())).detach();
        ex.spawn(stream_loop(svc.clone())).detach();
        ex.spawn(session_loop(svc.clone())).detach();
        ex.spawn(sleep_loop(svc.clone())).detach();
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
        future::or(accept, signal).await;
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
            Timer::after(ENGINE_TIMEOUT).await;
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
            Report::Waiting(n) => {
                tracing::info!("node {n}: waiting for its keys to be released");
                self.node_state(n, NodeState::Waiting);
            }
            Report::Grabbed(n) => {
                tracing::info!("node {n} grabbed");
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
            let _ = self.engine.try_send(Command::Device {
                id,
                identity: VirtualDevice::for_device(
                    &c.device.name,
                    &c.device.type_id,
                    c.slot,
                    c.device.vid,
                    c.device.pid,
                ),
            });
            let mut opened = 0;
            let mut infos = Vec::new();
            // Keyboard nodes for the emergency stop, and every node with a role, which the
            // session may grab. Nothing is grabbed here.
            for node in &c.device.nodes {
                let keyboard = nodes::is_keyboard(&node.raw);
                if node.raw.kind != NodeKind::Event || (!keyboard && node.role.is_none()) {
                    continue;
                }
                let node_id = self.next_id.get();
                self.next_id.set(node_id + 1);
                match nodes::attach(&node.raw, node_id, id, &self.reader, &self.engine) {
                    Ok(()) => {
                        opened += usize::from(keyboard);
                        self.nodes
                            .borrow_mut()
                            .insert(node_id, (id, NodeState::Open));
                        infos.push(NodeInfo {
                            id: node_id,
                            role: node.role.clone(),
                            keys: (0..=KEY_MAX).filter(|c| node.raw.keys.has(*c)).collect(),
                            rel: (0..=REL_MAX).filter(|c| node.raw.rel.has(*c)).collect(),
                        });
                    }
                    Err(e) => tracing::warn!("{}: {e}", node.raw.devnode),
                }
            }
            if opened > 0 {
                tracing::info!(
                    "{} (slot {}): reading {opened} keyboard nodes",
                    c.device.name,
                    c.slot
                );
            }
            let definition = c
                .device
                .shipped
                .then(|| shipped_for(c.device.bus, c.device.vid, c.device.pid))
                .flatten()
                .map(|d| Arc::new(d.clone()));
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

    /// Closes the nodes of devices that went away, and tells the engine.
    fn close_devices(&self, keys: &[Key]) {
        for key in keys {
            if let Some(id) = self.ids.borrow_mut().remove(key) {
                self.nodes.borrow_mut().retain(|_, (d, _)| *d != id);
                self.reader.send(reader::Command::RemoveDevice(id));
                let _ = self.engine.try_send(Command::input(Input::DeviceGone(id)));
            }
        }
    }

    /// *Reset* of a broken configuration file (`SPEC.md` §5.2 Emergency stop and failures).
    fn reset(&self, path: &str) -> Result<(), String> {
        let store = self
            .store
            .as_ref()
            .ok_or("there's no configuration folder")?;
        let message = store.borrow_mut().reset(path)?;
        tracing::info!("{message}");
        self.apply_config();
        Ok(())
    }

    /// Rescans the configuration folder and gives the session what changed (`SPEC.md` §6.5
    /// Hand edits and live reload).
    fn reload(&self) {
        let Some(store) = &self.store else { return };
        let scan = store.borrow_mut().scan();
        for m in &scan.messages {
            tracing::warn!("{m}");
        }
        if scan.messages.iter().any(|m| m.starts_with("can't use")) {
            self.note_files();
        }
        if scan.changed {
            self.apply_config();
        }
    }

    /// Sends the store's configuration to the session. If the active profile is gone, the next
    /// one in the old list order is selected, as when a profile is deleted in the GUI
    /// (`SPEC.md` §5.2 Profiles and state, Deleting); with none left, every device is on No
    /// preset until "Default profile" is created at the next start.
    fn apply_config(&self) {
        let Some(store) = &self.store else { return };
        let new = Arc::new(store.borrow().config());
        let old = self.config.replace(new.clone());
        let _ = self
            .engine
            .try_send(Command::request(SessionRequest::Config(new.clone())));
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
                        profile_name(&old, &active),
                        profile_name(&new, next)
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
                    profile_name(&old, &active)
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
        match entry {
            Some(e) => profile.entries.insert(slot.clone(), e),
            None => profile.entries.remove(&slot),
        };
        store.borrow_mut().save_profile(&active, &profile)?;
        self.apply_config();
        self.temporary.borrow_mut().remove(&slot);
        self.session_do(SessionRequest::EndTemporary(slot)).await
    }

    /// The GUI's keystroke streams: the reader reads every node while inputs are wanted.
    async fn set_streams(&self, inputs: bool, outputs: bool) {
        self.reader.send(reader::Command::Observe(inputs));
        let _ = self
            .session_do(SessionRequest::Streams { inputs, outputs })
            .await;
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

    fn note(&self, kind: Note, summary: String, body: String) {
        let _ = self.notes.try_send((kind, summary, body));
    }

    /// Why remapping is paused, when it happens without the user asking (`SPEC.md` §5.1 Safety,
    /// §5.2 Emergency stop and failures, Profiles and state). Starting paused is shown here
    /// until the tray exists (ROADMAP M4), which then shows it instead when visible.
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
        if let Some(NodeState::Failed(why)) =
            states.iter().find(|s| matches!(s, NodeState::Failed(_)))
        {
            format!("Error: {why}")
        } else if states.iter().any(|s| **s == NodeState::Waiting) {
            "Waiting for you to release a key".into()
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
            .map(|(k, c)| DeviceStatus {
                name: c.device.name.clone(),
                type_id: c.device.type_id.clone(),
                slot: c.slot,
                status: self.device_status(ids.get(k).copied()),
                preset: self.preset_label(&SlotRef::new(c.device.type_id.clone(), c.slot)),
            })
            .collect();
        let active = self.active.borrow();
        Status {
            paused: paused.map(|r| r.describe().to_owned()),
            profile: active
                .as_ref()
                .map(|a| profile_name(&self.config.borrow(), a)),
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
            devices,
        }
    }

    fn broadcast(&self) {
        if let Some(gui) = self.gui.borrow().as_ref() {
            let _ = gui.try_send(Event::State(self.status()));
        }
    }

    async fn handle(&self, role: Role, msg: ClientMessage) -> ServiceMessage {
        let result = if role == Role::Cli && !msg.body.allowed_for_cli() {
            Err(ErrorReply {
                code: ErrorCode::NotAllowed,
                message: "not allowed from the command line".into(),
            })
        } else {
            let done = match msg.body {
                Request::Status => Ok(()),
                Request::Pause => self.engine_do(Input::Pause).await,
                Request::Resume => self.engine_do(Input::Resume).await,
                Request::Reset { path } => self.reset(&path),
                Request::SelectProfile { profile } => self.select_profile(&profile).await,
                Request::SetPreset { slot, preset } => self.set_preset(&slot, &preset).await,
                Request::Subscribe { inputs, outputs } => {
                    self.set_streams(inputs, outputs).await;
                    Ok(())
                }
            };
            done.map(|()| Reply::Status(self.status()))
                .map_err(|message| ErrorReply {
                    code: ErrorCode::Internal,
                    message,
                })
        };
        ServiceMessage::Response { id: msg.id, result }
    }

    /// SIGTERM, SIGINT: a full release, then exit 0 (ADR 0016).
    async fn clean_exit(&self) {
        if let Err(e) = self.engine_do(Input::Exit).await {
            tracing::error!("full release on exit: {e}");
        }
        let _ = fs::remove_file(&self.socket);
        // A clean exit: the crash-loop guard doesn't count it.
        let _ = fs::remove_file(&self.marker);
        tracing::info!("stopped");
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
    let mut notifier = Notifier::connect().await;
    while let Ok((kind, summary, body)) = svc.notes_rx.recv().await {
        notifier.send(kind, &summary, &body).await;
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
        // A session can be inactive for a moment around suspend (the kernel switches the
        // virtual terminal): only an inactive period of 1 s or more counts, so a resume doesn't
        // cost a full release.
        while !active {
            let next = future::or(async { Some(changes.next().await) }, async {
                Timer::after(INACTIVE_GRACE).await;
                None
            })
            .await;
            match next {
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
            notify(&format!("WATCHDOG_USEC={}", WATCHDOG.as_micros()));
            lock = logind.inhibit_sleep().await.ok();
        }
    }
}

/// Feeds systemd's watchdog every second, but only while the reader and the engine both woke
/// up in the last 2 s (`SPEC.md` §5.2 Emergency stop and failures, ADR 0016).
async fn watchdog_loop(svc: Rc<Service>) {
    let limit = Duration::from_secs(2);
    let mut stalled = false;
    loop {
        Timer::after(Duration::from_secs(1)).await;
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
            let _ = gui.try_send(Event::RaiseWindow);
            s.write_all(&ic_ipc::encode(&ServiceMessage::Event(Event::Busy)))
                .await?;
            return Ok(());
        }
        *svc.gui.borrow_mut() = Some(tx);
    } else {
        drop(tx); // a CLI gets responses only
    }
    let result = frames(svc, theirs.role, stream, &events).await;
    if theirs.role == Role::Gui {
        *svc.gui.borrow_mut() = None;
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
        Event(Event),
    }
    let mut s = stream;
    let mut decoder = Decoder::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let mut r = stream;
        let next = future::or(async { Next::Read(r.read(&mut buf).await) }, async {
            match events.recv().await {
                Ok(e) => Next::Event(e),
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
                    s.write_all(&ic_ipc::encode(&reply)).await?;
                }
            }
            Next::Event(e) => {
                s.write_all(&ic_ipc::encode(&ServiceMessage::Event(e)))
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
