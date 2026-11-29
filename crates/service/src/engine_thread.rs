//! The engine thread (ADR 0016): a thin loop around `core`'s [`Session`] (the engine and what
//! it is configured with). It takes the emergency stop (first), events from the reader and
//! commands from the control thread, performs the outputs that come back (virtual devices,
//! grabs), and reports state changes. It never does a blocking call besides device ioctls and
//! uinput writes: files and the IPC belong to the control thread.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, select_biased};
use ic_core::engine::{DeviceId, Input, NodeId, Output, PauseReason, Stream};
use ic_core::session::{Request, Session};
use ic_definitions::VirtualDevice;
use ic_model::ids::SlotRef;
use ic_model::mapping::PresetTarget;

use crate::latency::Latency;
use crate::safety::{Clock, Heartbeat, Safety};
use crate::{evdev, reader};

/// A node is grabbed for a new virtual device only once udev has processed the device's event
/// node, plus this margin: the compositor opens it then, and events sent before that are lost
/// (`SPEC.md` §5.2 Virtual devices). Measured in the test VMs (ROADMAP M1): KWin adds the device
/// 1–3.5 ms after udev is done, while udev itself takes 25–50 ms on Nobara and about 400 ms on
/// Bazzite (`spikes/README.md`).
const SETTLE_MARGIN: Duration = Duration::from_millis(50);
/// If udev never says it's done, the grab goes ahead anyway after this.
const SETTLE_LIMIT: Duration = Duration::from_secs(2);
/// How often a waiting grab or ungrab checks the node's keys again.
const GRAB_POLL: Duration = Duration::from_millis(20);

#[derive(Debug)]
pub enum Command {
    /// A session request, with an optional channel to signal once it's done.
    Do {
        request: Request,
        done: Option<async_channel::Sender<()>>,
    },
    /// A node the engine may grab: the reader's open file and grabbed flag.
    Node {
        id: NodeId,
        device: DeviceId,
        file: Arc<File>,
        grabbed: Arc<AtomicBool>,
        /// Read all the time by the reader; otherwise the reader is told while it's grabbed.
        always: bool,
    },
    /// What the device's virtual device is made from.
    Device {
        id: DeviceId,
        identity: VirtualDevice,
    },
}

impl Command {
    pub fn input(input: Input) -> Command {
        Command::request(Request::Engine(input))
    }

    pub fn request(request: Request) -> Command {
        Command::Do {
            request,
            done: None,
        }
    }
}

/// What the engine reports to the control thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    Paused(Option<PauseReason>),
    /// Write the paused state to the state file.
    SavePaused(bool),
    /// A grab waits for the node's keys to be released (`SPEC.md` §5.2).
    Waiting(NodeId),
    Grabbed(NodeId),
    /// The node stays native: the reason, for the user.
    GrabFailed(NodeId, String),
    Ungrabbed(NodeId),
    /// The active profile changed: save it in the state file (and notify when `by_button`).
    ProfileSelected {
        id: String,
        by_button: bool,
    },
    /// A device preset switched from a button, for this session only.
    PresetSwitched {
        slot: SlotRef,
        preset: PresetTarget,
    },
}

/// An event from the reader, with its kernel timestamp (µs of `CLOCK_MONOTONIC`, 0 if none).
#[derive(Debug)]
pub struct Timed {
    pub input: Input,
    pub time_us: u64,
}

impl Timed {
    pub fn new(input: Input) -> Timed {
        Timed { input, time_us: 0 }
    }
}

pub struct Channels {
    pub emergency: Receiver<()>,
    pub events: Receiver<Timed>,
    pub commands: Receiver<Command>,
    pub reports: async_channel::Sender<Report>,
    /// The keystroke streams (bounded, never waited for; dropped events set `overflow`).
    pub streams: async_channel::Sender<Stream>,
    pub overflow: Arc<AtomicBool>,
    /// The added latency, also read by the control thread for `status`.
    pub latency: Arc<Mutex<Latency>>,
}

struct NodeFile {
    device: DeviceId,
    file: Arc<File>,
    grabbed: Arc<AtomicBool>,
    always: bool,
}

/// The devices the engine thread acts on.
struct Devices {
    reader: reader::Handle,
    /// The kernel timestamp of the event being handled, until its first output is written.
    event_time: Option<u64>,
    latency: Arc<Mutex<Latency>>,
    nodes: HashMap<NodeId, NodeFile>,
    identities: HashMap<DeviceId, VirtualDevice>,
    virtuals: HashMap<DeviceId, (ic_uinput::Device, Settle)>,
    /// Grabs waiting for the settle delay or for keys to be released.
    pending: Vec<NodeId>,
    waiting: HashSet<NodeId>,
    /// Ungrabs waiting for keys to be released.
    releasing: Vec<NodeId>,
}

pub fn spawn(
    mut session: Session,
    reader: reader::Handle,
    ch: Channels,
    safety: Safety,
    clock: Arc<Clock>,
    heartbeat: Arc<Heartbeat>,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("engine".into())
        .spawn(move || {
            let report = |r: Report| {
                // Bounded, never waited for (ADR 0016); a full queue means a stuck control thread.
                if ch.reports.try_send(r).is_err() {
                    tracing::warn!("engine report dropped");
                }
            };
            let mut devices = Devices {
                reader,
                event_time: None,
                latency: ch.latency.clone(),
                nodes: HashMap::new(),
                identities: HashMap::new(),
                virtuals: HashMap::new(),
                pending: Vec::new(),
                waiting: HashSet::new(),
                releasing: Vec::new(),
            };
            let run = |session: &mut Session, devices: &mut Devices, request: Request| {
                perform_all(session, request, devices, &safety, &clock, &report, &ch);
                for answer in devices.try_grabs(&report) {
                    perform_all(
                        session,
                        Request::Engine(answer),
                        devices,
                        &safety,
                        &clock,
                        &report,
                        &ch,
                    );
                }
            };
            loop {
                heartbeat.beat(&clock);
                // At least once a second (the watchdog), at the engine's next deadline, and
                // often while grabs or ungrabs wait.
                let mut timeout = Duration::from_secs(1);
                if let Some(d) = session.next_deadline() {
                    timeout = timeout.min(d.saturating_sub(clock.elapsed()));
                }
                if !devices.pending.is_empty() || !devices.releasing.is_empty() {
                    timeout = timeout.min(GRAB_POLL);
                }
                let (request, done) = select_biased! {
                    recv(ch.emergency) -> m => match m {
                        Ok(()) => (Request::Engine(Input::EmergencyStop), None),
                        Err(_) => return,
                    },
                    recv(ch.commands) -> m => match m {
                        Ok(Command::Do { request, done }) => (request, done),
                        Ok(Command::Node { id, device, file, grabbed, always }) => {
                            devices.nodes.insert(id, NodeFile { device, file, grabbed, always });
                            continue;
                        }
                        Ok(Command::Device { id, identity }) => {
                            devices.identities.insert(id, identity);
                            continue;
                        }
                        Err(_) => return,
                    },
                                        recv(ch.events) -> m => match m {
                        Ok(t) => {
                            devices.event_time = (t.time_us > 0).then_some(t.time_us);
                            (Request::Engine(t.input), None)
                        }
                        Err(_) => return,
                    },default(timeout) => {
                        run(&mut session, &mut devices, Request::Engine(Input::Tick));
                        continue;
                    },
                };
                #[cfg(feature = "test-hooks")]
                if matches!(request, Request::Engine(Input::EmergencyStop)) {
                    crate::test_hooks::maybe_stick_engine();
                }
                let before = session.paused();
                let exit = matches!(request, Request::Engine(Input::Exit));
                if let Request::Engine(Input::DeviceGone(d)) = request {
                    devices.forget(d);
                }
                if exit {
                    perform_all(
                        &mut session,
                        request,
                        &mut devices,
                        &safety,
                        &clock,
                        &report,
                        &ch,
                    );
                } else {
                    run(&mut session, &mut devices, request);
                }
                devices.event_time = None;
                if session.paused() != before {
                    report(Report::Paused(session.paused()));
                }
                if let Some(done) = done {
                    let _ = done.try_send(());
                }
                if exit {
                    return;
                }
            }
        })
}

/// When a new virtual device is ready for its physical node to be grabbed.
struct Settle {
    created: Instant,
    /// When udev was seen done with its event node.
    ready: Option<Instant>,
}

impl Settle {
    fn settled(&mut self, v: &ic_uinput::Device) -> bool {
        if self.ready.is_none() && (udev_done(v) || self.created.elapsed() > SETTLE_LIMIT) {
            self.ready = Some(Instant::now());
            tracing::info!(
                "virtual device {} ready after {} ms",
                v.sysname(),
                self.created.elapsed().as_millis()
            );
        }
        self.ready.is_some_and(|r| r.elapsed() >= SETTLE_MARGIN)
    }
}

/// Whether udev has finished processing the device's event node (its database entry, written
/// just before udev tells libinput about it). A small file read.
fn udev_done(v: &ic_uinput::Device) -> bool {
    let Ok(dir) = std::fs::read_dir(v.syspath()) else {
        return false;
    };
    dir.flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with("event"))
        .and_then(|e| udev::Device::from_syspath(&e.path()).ok())
        .is_some_and(|d| d.is_initialized())
}

/// A seed for random turbo intervals: not secret, only different from run to run.
pub fn seed() -> u64 {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (t.as_nanos() as u64) ^ (u64::from(std::process::id()) << 32)
}

fn perform_all(
    session: &mut Session,
    request: Request,
    devices: &mut Devices,
    safety: &Safety,
    clock: &Clock,
    report: &impl Fn(Report),
    ch: &Channels,
) {
    let mut queue = vec![request];
    while let Some(request) = queue.pop() {
        for out in session.handle(request, clock.elapsed()) {
            match out {
                Output::SavePaused(p) => report(Report::SavePaused(p)),
                Output::Released => safety.released(),
                Output::Stream(s) => {
                    if ch.streams.try_send(s).is_err() {
                        ch.overflow.store(true, Ordering::Relaxed);
                    }
                }
                Output::ProfileSelected { id, by_button } => {
                    report(Report::ProfileSelected { id, by_button })
                }
                Output::PresetSwitched { slot, preset } => {
                    report(Report::PresetSwitched { slot, preset })
                }
                // Answered at once, before the next queued event (`SPEC.md` §5.2 Lost events).
                Output::Resync(node) => {
                    match devices.nodes.get(&node).map(|n| evdev::keys_held(&n.file)) {
                        Some(Ok(keys)) => {
                            queue.push(Request::Engine(Input::KeyState { node, keys }))
                        }
                        Some(Err(e)) => tracing::warn!("reading the keys of node {node}: {e}"),
                        None => {}
                    }
                }
                other => devices.perform(other, report),
            }
        }
    }
}

impl Devices {
    fn perform(&mut self, out: Output, report: &impl Fn(Report)) {
        match out {
            Output::CreateVirtual(d) => self.create(d),
            Output::Grab(node) => {
                // A waiting ungrab is cancelled: the node stays grabbed.
                if let Some(i) = self.releasing.iter().position(|n| *n == node) {
                    self.releasing.remove(i);
                    report(Report::Grabbed(node));
                } else if !self.pending.contains(&node) {
                    self.pending.push(node);
                }
            }
            Output::UngrabWhenUp(node) => {
                self.pending.retain(|n| *n != node);
                if !self.releasing.contains(&node) {
                    self.releasing.push(node);
                }
            }
            Output::Emit {
                device,
                ty,
                code,
                value,
            } => {
                if let Some((v, _)) = self.virtuals.get_mut(&device) {
                    if let Err(e) = v.write(&[ic_uinput::Event::new(ty, code, value)]) {
                        // Never the event itself (ADR 0019).
                        tracing::warn!("writing to virtual device {device}: {e}");
                    } else if let Some(t) = self.event_time.take()
                        && let Ok(mut l) = self.latency.try_lock()
                    {
                        l.record(evdev::now_us().saturating_sub(t));
                    }
                }
            }
            Output::Ungrab(node) => {
                self.pending.retain(|n| *n != node);
                self.releasing.retain(|n| *n != node);
                self.waiting.remove(&node);
                if let Some(n) = self.nodes.get(&node)
                    && n.grabbed.swap(false, Ordering::AcqRel)
                {
                    if let Err(e) = evdev::grab(&n.file, false) {
                        tracing::warn!("ungrabbing node {node}: {e}");
                    }
                    self.watch(node, false);
                    report(Report::Ungrabbed(node));
                }
            }
            Output::SetLed {
                device,
                code,
                value,
            } => {
                for n in self.nodes.values().filter(|n| n.device == device) {
                    // A node without that LED ignores it.
                    let _ = evdev::write_event(&n.file, evdev::EV_LED, code, value);
                }
            }
            Output::DestroyVirtual(d) => {
                self.reader.send(reader::Command::RemoveVirtual(d));
                if self.virtuals.remove(&d).is_some() {
                    tracing::info!("virtual device {d} destroyed");
                }
            }
            Output::SavePaused(_)
            | Output::Released
            | Output::Resync(_)
            | Output::Switch { .. }
            | Output::Stream(_)
            | Output::ProfileSelected { .. }
            | Output::PresetSwitched { .. } => {}
        }
    }

    fn create(&mut self, d: DeviceId) {
        let Some(id) = self.identities.get(&d) else {
            tracing::error!("no identity for virtual device {d}");
            return;
        };
        let spec = ic_uinput::Spec {
            name: id.name.clone(),
            bus: id.bus,
            vendor: id.vid,
            product: id.pid,
            version: 1,
            phys: id.phys.clone(),
            keys: id.keys.clone(),
            rel: id.rel.clone(),
            leds: id.leds.clone(),
            ..ic_uinput::Spec::default()
        };
        match ic_uinput::Device::create(&spec) {
            Ok(v) => {
                tracing::info!("virtual device \"{}\" created ({})", id.name, v.sysname());
                match v.reader() {
                    Ok(file) => self
                        .reader
                        .send(reader::Command::AddVirtual { device: d, file }),
                    Err(e) => tracing::warn!("no LED forwarding for \"{}\": {e}", id.name),
                }
                self.virtuals.insert(
                    d,
                    (
                        v,
                        Settle {
                            created: Instant::now(),
                            ready: None,
                        },
                    ),
                );
            }
            Err(e) => tracing::error!("can't create \"{}\": {e}", id.name),
        }
    }

    /// Grabs each waiting node whose virtual device has settled and whose keys are all up;
    /// checks again just after grabbing, since a key pressed in between would stick on the
    /// desktop (`SPEC.md` §5.2). Returns `GrabFailed` inputs for the engine.
    fn try_grabs(&mut self, report: &impl Fn(Report)) -> Vec<Input> {
        let mut failed = Vec::new();
        // Waiting ungrabs whose keys are all up (`SPEC.md` §5.2).
        for node in std::mem::take(&mut self.releasing) {
            let Some(n) = self.nodes.get(&node) else {
                continue;
            };
            if evdev::any_key_held(&n.file).unwrap_or(false) {
                self.releasing.push(node);
                continue;
            }
            if n.grabbed.swap(false, Ordering::AcqRel)
                && let Err(e) = evdev::grab(&n.file, false)
            {
                tracing::warn!("ungrabbing node {node}: {e}");
            }
            self.watch(node, false);
            report(Report::Ungrabbed(node));
            failed.push(Input::Ungrabbed(node));
        }
        let pending = std::mem::take(&mut self.pending);
        for node in pending {
            let Some(n) = self.nodes.get(&node) else {
                failed.push(Input::GrabFailed(node));
                continue;
            };
            let Some((v, settle)) = self.virtuals.get_mut(&n.device) else {
                report(Report::GrabFailed(
                    node,
                    "its virtual device couldn't be created".into(),
                ));
                failed.push(Input::GrabFailed(node));
                continue;
            };
            if !settle.settled(v) {
                self.pending.push(node);
                continue;
            }
            match evdev::any_key_held(&n.file) {
                Ok(false) => {}
                Ok(true) => {
                    if self.waiting.insert(node) {
                        report(Report::Waiting(node));
                    }
                    self.pending.push(node);
                    continue;
                }
                Err(e) => {
                    report(Report::GrabFailed(node, e.to_string()));
                    failed.push(Input::GrabFailed(node));
                    continue;
                }
            }
            if let Err(e) = evdev::grab(&n.file, true) {
                let why = if e.raw_os_error() == Some(libc::EBUSY) {
                    "another program is using this device".to_string()
                } else {
                    e.to_string()
                };
                report(Report::GrabFailed(node, why));
                failed.push(Input::GrabFailed(node));
                continue;
            }
            if evdev::any_key_held(&n.file).unwrap_or(true) {
                let _ = evdev::grab(&n.file, false);
                self.pending.push(node);
                continue;
            }
            n.grabbed.store(true, Ordering::Release);
            self.waiting.remove(&node);
            self.watch(node, true);
            report(Report::Grabbed(node));
        }
        failed
    }

    /// Tells the reader to read a node that isn't read all the time, or to stop.
    fn watch(&self, node: NodeId, on: bool) {
        if self.nodes.get(&node).is_some_and(|n| !n.always) {
            self.reader.send(reader::Command::Watch { id: node, on });
        }
    }

    fn forget(&mut self, d: DeviceId) {
        let gone: Vec<NodeId> = self
            .nodes
            .iter()
            .filter(|(_, n)| n.device == d)
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.nodes.remove(&id);
            self.pending.retain(|n| *n != id);
            self.releasing.retain(|n| *n != id);
            self.waiting.remove(&id);
        }
        self.identities.remove(&d);
    }
}
