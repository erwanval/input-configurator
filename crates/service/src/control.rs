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
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_executor::LocalExecutor;
use async_io::{Async, Timer};
use async_signal::{Signal, Signals};
use futures_lite::{AsyncReadExt, AsyncWriteExt, StreamExt, future};
use ic_core::engine::{DeviceId, Engine, Input, PauseReason};
use ic_ipc::{
    ClientMessage, Decoder, DeviceStatus, ErrorCode, ErrorReply, Event, HELLO_MAX, Hello, Reply,
    Request, Role, ServiceMessage, Status,
};
use ic_model::state::{Loaded, State};

use crate::engine_thread::{self, Command, Report};
use crate::notify::notify;
use crate::registry::{Key, Registry};
use crate::safety::{Clock, Heartbeat, Safety};
use crate::{guard, nodes, paths, reader};
use ic_definitions::VirtualDevice;

const VERSION: &str = env!("CARGO_PKG_VERSION");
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
    reports: async_channel::Receiver<Report>,
    reader: reader::Handle,
    state: Arc<Mutex<State>>,
    state_file: PathBuf,
    paused: Cell<Option<PauseReason>>,
    registry: RefCell<Registry>,
    /// Each connected device's id for the reader and the engine.
    ids: RefCell<BTreeMap<Key, DeviceId>>,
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
    let session = paths::session_id();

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
    if let Some(reason) = paused {
        tracing::warn!("starting {}", reason.describe());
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
    engine_thread::spawn(
        Engine::new(paused),
        engine_thread::Channels {
            emergency: em_rx,
            events: ev_rx,
            commands: cmd_rx,
            reports: rep_tx,
        },
        safety.clone(),
        clock.clone(),
        engine_beat.clone(),
    )
    .map_err(|e| format!("can't start the engine thread: {e}"))?;
    let reader = reader::spawn(reader::Setup {
        events: ev_tx,
        emergency: em_tx,
        safety,
        clock: clock.clone(),
        heartbeat: reader_beat.clone(),
        pause_key: None,
    })
    .map_err(|e| format!("can't start the reader thread: {e}"))?;

    let registry = Registry::start(&session)?;
    let socket = runtime.join(ic_ipc::SOCKET);
    let listener = bind(&socket)?;
    let svc = Rc::new(Service {
        engine: cmd_tx,
        reports: rep_rx,
        reader,
        state,
        state_file,
        paused: Cell::new(paused),
        registry: RefCell::new(registry),
        ids: RefCell::new(BTreeMap::new()),
        next_id: Cell::new(1),
        clock,
        reader_beat,
        engine_beat,
        gui: RefCell::new(None),
        socket,
        marker,
    });
    let keys: Vec<Key> = svc.registry.borrow().keys();
    svc.open_devices(&keys);
    tracing::info!("{} devices connected", keys.len());
    Ok((svc, listener))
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
            match keep_broken(path) {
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

/// Renames a broken file to `<name>.broken`, or `.broken.2`… if taken: never overwritten.
fn keep_broken(path: &Path) -> Result<PathBuf, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let target = (1..)
        .map(|n| match n {
            1 => path.with_file_name(format!("{name}.broken")),
            n => path.with_file_name(format!("{name}.broken.{n}")),
        })
        .find(|p| !p.exists())
        .expect("a free name");
    fs::rename(path, &target).map_err(|e| e.to_string())?;
    Ok(target)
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
        let (done, wait) = async_channel::bounded(1);
        self.engine
            .try_send(Command::Do {
                input,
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
            Report::Waiting(n) => tracing::info!("node {n}: waiting for its keys to be released"),
            Report::Grabbed(n) => tracing::info!("node {n} grabbed"),
            Report::Ungrabbed(n) => tracing::info!("node {n} released"),
            Report::GrabFailed(n, why) => tracing::warn!("node {n} stays native: {why}"),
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
            for node in c.device.nodes.iter().filter(|n| nodes::is_keyboard(&n.raw)) {
                let node_id = self.next_id.get();
                self.next_id.set(node_id + 1);
                match nodes::attach(&node.raw, node_id, id, &self.reader, &self.engine) {
                    Ok(()) => opened += 1,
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
        }
    }

    /// Closes the nodes of devices that went away, and tells the engine.
    fn close_devices(&self, keys: &[Key]) {
        for key in keys {
            if let Some(id) = self.ids.borrow_mut().remove(key) {
                self.reader.send(reader::Command::RemoveDevice(id));
                let _ = self.engine.try_send(Command::input(Input::DeviceGone(id)));
            }
        }
    }

    fn status(&self) -> Status {
        let paused = self.paused.get();
        let devices = self
            .registry
            .borrow()
            .connected()
            .iter()
            .map(|c| DeviceStatus {
                name: c.device.name.clone(),
                type_id: c.device.type_id.clone(),
                slot: c.slot,
                status: if paused.is_some() { "Paused" } else { "Native" }.into(),
            })
            .collect();
        Status {
            paused: paused.map(|r| r.describe().to_owned()),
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
                svc.open_devices(&c.added);
                svc.broadcast();
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("{e}"),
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

    let (tx, events) = async_channel::bounded::<Event>(64);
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
