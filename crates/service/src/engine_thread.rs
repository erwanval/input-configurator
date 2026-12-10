//! The engine thread (ADR 0016): a thin loop around `core`'s [`Session`] (the engine and what
//! it is configured with). It takes the emergency stop (first), events from the reader and
//! commands from the control thread, performs the outputs that come back (virtual devices,
//! grabs), and reports state changes. It never does a blocking call besides device ioctls and
//! uinput writes: files and the IPC belong to the control thread.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, select_biased};
use ic_codes::{Code, EventType};
use ic_core::engine::{ABS_POINTER, Bounds, MACRO_POINTER, PAD_IDS, Refusal};
use ic_core::engine::{DeviceId, Input, NodeId, Output, PauseReason, Stream};
use ic_core::session::{Request, Session};
use ic_definitions::{OWN_PHYS, VirtualDevice, VirtualPad, shipped_virtual_pad};
use ic_model::ids::SlotRef;
use ic_model::mapping::PresetTarget;

use crate::latency::Latency;
use crate::safety::{Clock, Heartbeat, Safety};
use crate::{device_thread, evdev, razer_thread, reader};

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
        /// A pad hidden from the start: grabbed at once (`nodes::attach`).
        fresh: bool,
    },
    /// A vendor node (the G910's HID++ interface), served by the device thread: its grab is
    /// the G-key unlock.
    VendorNode { id: NodeId, device: DeviceId },
    /// What the device's virtual device is made from: its keyboard and mouse identity (a
    /// controller's companion), and for a controller, its virtual pad's identity.
    Device {
        id: DeviceId,
        identity: VirtualDevice,
        pad: Option<VirtualPad>,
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
    /// A grab waits for the node's keys to be released (`SPEC.md` §5.2), with the codes held
    /// then (none: a pad's trigger, stick or d-pad).
    Waiting(NodeId, Vec<u16>),
    Grabbed(NodeId),
    /// The node stays native: the reason, for the user.
    GrabFailed(NodeId, String),
    Ungrabbed(NodeId),
    /// The active profile changed: save it in the state file (and notify when `by_button`).
    ProfileSelected {
        id: String,
        by_button: bool,
    },
    /// A key showed which panel is attached: save it in the state file.
    VariantSelected {
        slot: SlotRef,
        variant: String,
    },
    /// Slots held by kept virtual pads, for slot assignment.
    PadsHeld(Vec<SlotRef>),
    /// Each virtual pad's number (its `phys`, `input-configurator/pad/<n>`) and the slot it
    /// belongs to (`None`: made for keyboard and mouse output alone), for *Show all devices*.
    Pads(Vec<(u32, Option<SlotRef>)>),
    /// The DPI a mouse was just set to (queued for the mouse), for the GUI's status.
    DpiApplied {
        device: DeviceId,
        dpi: u32,
    },
    /// The types that have virtual pads and the pads driving one, for the controller helper.
    Virtualised {
        types: BTreeSet<String>,
        devices: BTreeSet<DeviceId>,
    },
    /// A button changed a mouse's DPI: notify.
    DpiChanged {
        slot: SlotRef,
        dpi: u32,
        stage: usize,
    },
    /// A device preset switched from a button, for this session only.
    PresetSwitched {
        slot: SlotRef,
        preset: PresetTarget,
    },
    /// A macro didn't run: notify (`SPEC.md` §5.2 Macros).
    MacroRefused {
        id: String,
        reason: Refusal,
    },
    /// A recording needs the cursor position of a mouse press.
    RecordCursor {
        id: u64,
        index: usize,
    },
    /// The quick-record shortcut was pressed.
    QuickRecord {
        trim: Vec<u16>,
    },
    /// A recording ended: its steps.
    RecordingEnded {
        id: u64,
        steps: Vec<ic_model::macros::Step>,
    },
    /// Key capture ended by itself: its 10 s limit (`timed_out`), a full release or suspend.
    CaptureEnded {
        timed_out: bool,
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

/// The threads that talk to vendor protocols (ADR 0016).
pub struct Vendor {
    /// HID++ and panel reports.
    pub hid: device_thread::Handle,
    /// Razer requests (DPI).
    pub razer: razer_thread::Handle,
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
    /// Hidden from the start: its grab doesn't wait for its buttons.
    fresh: bool,
}

/// The devices the engine thread acts on.
struct Devices {
    reader: reader::Handle,
    /// The kernel timestamp of the event being handled, until its first output is written.
    event_time: Option<u64>,
    latency: Arc<Mutex<Latency>>,
    nodes: HashMap<NodeId, NodeFile>,
    /// Vendor nodes and their device; the ones unlocked.
    vendor: HashMap<NodeId, DeviceId>,
    unlocked: HashSet<NodeId>,
    hid: device_thread::Handle,
    razer: razer_thread::Handle,
    identities: HashMap<DeviceId, VirtualDevice>,
    pads: HashMap<DeviceId, VirtualPad>,
    virtuals: HashMap<DeviceId, (ic_uinput::Device, Settle)>,
    /// Pads' companion keyboards and mice.
    companions: HashMap<DeviceId, ic_uinput::Device>,
    /// Virtual pads are numbered in creation order: `input-configurator/pad/<n>` (ADR 0018).
    pads_made: u32,
    /// Each virtual pad's `<n>` (its `phys`), for the log.
    pad_numbers: HashMap<DeviceId, u32>,
    /// Each virtual pad's real pad, if one drives it now.
    pad_device: HashMap<DeviceId, Option<DeviceId>>,
    /// Grabs waiting for the settle delay or for keys to be released.
    pending: Vec<NodeId>,
    waiting: HashSet<NodeId>,
    /// Ungrabs waiting for keys to be released.
    releasing: Vec<NodeId>,
    /// Nodes grabbed, or waiting to be, for key capture alone: no virtual device to wait
    /// for, and the device's status doesn't show it (`SPEC.md` §5.2 Keys and keyboard layout).
    bare: HashSet<NodeId>,
    /// The screen layout's bounding box: the absolute pointer's range (ADR 0017).
    layout: Option<Bounds>,
}

pub fn spawn(
    mut session: Session,
    reader: reader::Handle,
    vendor: Vendor,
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
                vendor: HashMap::new(),
                unlocked: HashSet::new(),
                hid: vendor.hid,
                razer: vendor.razer,
                identities: HashMap::new(),
                pads: HashMap::new(),
                virtuals: HashMap::new(),
                companions: HashMap::new(),
                pads_made: 0,
                pad_device: HashMap::new(),
                pad_numbers: HashMap::new(),
                pending: Vec::new(),
                waiting: HashSet::new(),
                releasing: Vec::new(),
                bare: HashSet::new(),
                layout: None,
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
                        Ok(Command::Node {
                            id,
                            device,
                            file,
                            grabbed,
                            always,
                            fresh,
                        }) => {
                            devices.nodes.insert(
                                id,
                                NodeFile {
                                    device,
                                    file,
                                    grabbed,
                                    always,
                                    fresh,
                                },
                            );
                            continue;
                        }
                        Ok(Command::VendorNode { id, device }) => {
                            devices.vendor.insert(id, device);
                            continue;
                        }
                        Ok(Command::Device { id, identity, pad }) => {
                            devices.identities.insert(id, identity);
                            if let Some(pad) = pad {
                                devices.pads.insert(id, pad);
                            }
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
                if let Request::Engine(Input::Layout(l)) = request {
                    devices.layout = l;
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
    let mut pads_changed = false;
    while let Some(request) = queue.pop() {
        for out in session.handle(request, clock.elapsed()) {
            pads_changed |= matches!(out, Output::PadAttached { .. } | Output::PadsHeld(_))
                || matches!(
                    out,
                    Output::CreateVirtual(d) | Output::DestroyVirtual(d) if d >= PAD_IDS
                );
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
                Output::VariantSelected { slot, variant } => {
                    report(Report::VariantSelected { slot, variant })
                }
                Output::PadsHeld(slots) => report(Report::PadsHeld(slots)),
                Output::Virtualised { types, devices } => {
                    report(Report::Virtualised { types, devices })
                }
                Output::PadAttached { pad, device } => {
                    devices.pad_device.insert(pad, device);
                    devices
                        .reader
                        .send(reader::Command::PadAttached { pad, device });
                }
                Output::DpiChanged { slot, dpi, stage } => {
                    report(Report::DpiChanged { slot, dpi, stage })
                }
                Output::MacroRefused { id, reason } => report(Report::MacroRefused { id, reason }),
                Output::RecordCursor { id, index } => report(Report::RecordCursor { id, index }),
                Output::QuickRecord { trim } => report(Report::QuickRecord { trim }),
                Output::QuickKeys { node, codes } => devices
                    .reader
                    .send(reader::Command::QuickKeys { id: node, codes }),
                Output::RecordingEnded { id, steps } => {
                    report(Report::RecordingEnded { id, steps })
                }
                Output::CaptureEnded { timed_out } => report(Report::CaptureEnded { timed_out }),
                // Queued, never waited for: a stuck mouse blocks a request for 5 s.
                Output::SetDpi { device, dpi } => {
                    devices
                        .razer
                        .send(razer_thread::Command::Set { device, dpi });
                    report(Report::DpiApplied { device, dpi });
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
    if pads_changed {
        let pads = session
            .pad_slots()
            .into_iter()
            .filter_map(|(id, slot)| Some((*devices.pad_numbers.get(&id)?, slot)))
            .collect();
        report(Report::Pads(pads));
    }
}

impl Devices {
    fn perform(&mut self, out: Output, report: &impl Fn(Report)) {
        match out {
            Output::CreateVirtual(d) => self.create(d),
            Output::CreateCompanion(d) => self.create_companion(d),
            Output::Grab(node) => {
                self.bare.remove(&node);
                // A waiting ungrab is cancelled: the node stays grabbed.
                if let Some(i) = self.releasing.iter().position(|n| *n == node) {
                    self.releasing.remove(i);
                    report(Report::Grabbed(node));
                } else if !self.pending.contains(&node) {
                    self.pending.push(node);
                }
            }
            Output::CaptureGrab(node) => {
                // A waiting ungrab is cancelled; a pending grab waits for no virtual device now.
                let newly = self.bare.insert(node);
                self.releasing.retain(|n| *n != node);
                let held = self
                    .nodes
                    .get(&node)
                    .is_some_and(|n| n.grabbed.load(Ordering::Acquire));
                if !held && !self.pending.contains(&node) {
                    self.pending.push(node);
                }
                // A grab the plan let go of: the status follows the configuration.
                let waited = self.waiting.remove(&node);
                if newly && (held || waited) {
                    report(Report::Ungrabbed(node));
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
                // A real pad's own outputs are its keys and mouse output: its companion's. Its
                // pad outputs go to its virtual pad, which has an id of its own.
                if self.pads.contains_key(&device) {
                    if let Some(c) = self.companions.get_mut(&device)
                        && let Err(e) = c.write(&[ic_uinput::Event::new(ty, code, value)])
                    {
                        tracing::warn!("writing to the companion of device {device}: {e}");
                    }
                    return;
                }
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
                let bare = self.bare.remove(&node);
                if self.vendor.contains_key(&node) {
                    if self.lock(node) {
                        report(Report::Ungrabbed(node));
                    }
                } else if let Some(n) = self.nodes.get(&node)
                    && n.grabbed.swap(false, Ordering::AcqRel)
                {
                    if let Err(e) = evdev::grab(&n.file, false) {
                        tracing::warn!("ungrabbing node {node}: {e}");
                    }
                    self.watch(node, false);
                    if !bare {
                        report(Report::Ungrabbed(node));
                    }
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
                self.companions.remove(&d);
                if d >= PAD_IDS {
                    self.pad_device.remove(&d);
                }
                self.reader.send(reader::Command::RemoveVirtual(d));
                if self.virtuals.remove(&d).is_some() {
                    match self.pad_numbers.remove(&d) {
                        Some(n) => tracing::info!("virtual pad {n} destroyed"),
                        None if d == ABS_POINTER => tracing::info!("absolute pointer destroyed"),
                        None if d == MACRO_POINTER => tracing::info!("macro pointer destroyed"),
                        None => tracing::info!("virtual device {d} destroyed"),
                    }
                }
            }
            Output::SavePaused(_)
            | Output::Released
            | Output::Resync(_)
            | Output::Switch { .. }
            | Output::Stream(_)
            | Output::ProfileSelected { .. }
            | Output::PresetSwitched { .. }
            | Output::VariantSelected { .. }
            | Output::PadAttached { .. }
            | Output::PadsHeld(_)
            | Output::Virtualised { .. }
            | Output::DpiHold { .. }
            | Output::SetDpi { .. }
            | Output::DpiChanged { .. }
            | Output::MacroRefused { .. }
            | Output::RecordCursor { .. }
            | Output::QuickRecord { .. }
            | Output::QuickKeys { .. }
            | Output::RecordingEnded { .. }
            | Output::Captured { .. }
            | Output::CaptureEnded { .. } => {}
        }
    }

    fn create(&mut self, d: DeviceId) {
        if d >= PAD_IDS {
            // The identity of its real pad's type (`SPEC.md` §5.2 Controllers), else Xbox 360.
            let pad = self
                .pad_device
                .get(&d)
                .copied()
                .flatten()
                .and_then(|real| self.pads.get(&real).cloned())
                .or_else(|| shipped_virtual_pad("xbox360"));
            let Some(pad) = pad else {
                tracing::error!("no virtual pad identity");
                return;
            };
            self.pads_made += 1;
            self.pad_numbers.insert(d, self.pads_made);
            let spec = pad_spec(&pad, self.pads_made);
            self.created(d, &pad.name, ic_uinput::Device::create(&spec));
            return;
        }
        if d == ABS_POINTER {
            let Some(b) = self.layout else {
                tracing::error!("no screen layout for the absolute pointer");
                return;
            };
            let spec = abs_pointer_spec(b);
            let name = spec.name.clone();
            tracing::info!(
                "absolute pointer over {}×{} at {},{}",
                b.width,
                b.height,
                b.x,
                b.y
            );
            self.created(d, &name, ic_uinput::Device::create(&spec));
            return;
        }
        let pointer;
        let id = if d == MACRO_POINTER {
            pointer = VirtualDevice::macro_pointer();
            &pointer
        } else if let Some(id) = self.identities.get(&d) {
            id
        } else {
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
        let name = id.name.clone();
        self.created(d, &name, ic_uinput::Device::create(&spec));
    }

    /// A pad's companion keyboard and mouse.
    fn create_companion(&mut self, d: DeviceId) {
        let Some(id) = self.identities.get(&d) else {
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
                tracing::info!("companion \"{}\" created ({})", id.name, v.sysname());
                self.companions.insert(d, v);
            }
            Err(e) => tracing::error!("can't create the companion \"{}\": {e}", id.name),
        }
    }

    fn created(&mut self, d: DeviceId, name: &str, made: std::io::Result<ic_uinput::Device>) {
        match made {
            Ok(v) => {
                tracing::info!("virtual device \"{name}\" created ({})", v.sysname());
                // LED changes (keyboards) and rumble requests (pads) come back on it.
                match v.reader() {
                    Ok(file) => self
                        .reader
                        .send(reader::Command::AddVirtual { device: d, file }),
                    Err(e) => tracing::warn!("nothing read back from \"{name}\": {e}"),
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
            Err(e) => tracing::error!("can't create \"{name}\": {e}"),
        }
    }

    /// Grabs each waiting node whose virtual device has settled and whose keys are all up;
    /// checks again just after grabbing, since a key pressed in between would stick on the
    /// desktop (`SPEC.md` §5.2). Returns `GrabFailed` inputs for the engine.
    fn try_grabs(&mut self, report: &impl Fn(Report)) -> Vec<Input> {
        let mut failed = Vec::new();
        // Waiting ungrabs whose keys are all up (`SPEC.md` §5.2). A vendor node's lock doesn't
        // wait: the keyboard ends a held G-key itself.
        for node in std::mem::take(&mut self.releasing) {
            if self.vendor.contains_key(&node) {
                if self.lock(node) {
                    report(Report::Ungrabbed(node));
                }
                failed.push(Input::Ungrabbed(node));
                continue;
            }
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
            if !self.bare.remove(&node) {
                report(Report::Ungrabbed(node));
            }
            failed.push(Input::Ungrabbed(node));
        }
        let pending = std::mem::take(&mut self.pending);
        for node in pending {
            if let Some(&device) = self.vendor.get(&node) {
                match self.virtuals.get_mut(&device) {
                    None => {
                        report(Report::GrabFailed(
                            node,
                            "its virtual device couldn't be created".into(),
                        ));
                        failed.push(Input::GrabFailed(node));
                    }
                    Some((v, settle)) => {
                        if !settle.settled(v) {
                            self.pending.push(node);
                            continue;
                        }
                        // Waits for the keyboard's answer: two attempts of 60 ms at most.
                        if self.hid.mode(node, true) {
                            self.unlocked.insert(node);
                            report(Report::Grabbed(node));
                        } else {
                            report(Report::GrabFailed(
                                node,
                                "the keyboard didn't answer".into(),
                            ));
                            failed.push(Input::GrabFailed(node));
                        }
                    }
                }
                continue;
            }
            let Some(n) = self.nodes.get(&node) else {
                failed.push(Input::GrabFailed(node));
                continue;
            };
            // Key capture's grab: nothing it reads reaches a virtual device, and the device's
            // status doesn't show it; a failure leaves the node out of capture.
            let bare = self.bare.contains(&node);
            let fail = |bare: &mut HashSet<NodeId>, why: String| {
                if bare.remove(&node) {
                    tracing::warn!("node {node} can't be grabbed for key capture: {why}");
                } else {
                    report(Report::GrabFailed(node, why));
                }
            };
            if !bare {
                // A pad's node waits for its virtual pad, which has an id of its own.
                let v_id = self
                    .pad_device
                    .iter()
                    .find(|(_, real)| **real == Some(n.device))
                    .map_or(n.device, |(pad, _)| *pad);
                let Some((v, settle)) = self.virtuals.get_mut(&v_id) else {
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
            }
            match evdev::any_key_held(&n.file) {
                _ if n.fresh => {}
                Ok(false) => {}
                Ok(true) => {
                    if !bare && self.waiting.insert(node) {
                        let keys = evdev::keys_held(&n.file).unwrap_or_default();
                        report(Report::Waiting(node, keys));
                    }
                    self.pending.push(node);
                    continue;
                }
                Err(e) => {
                    fail(&mut self.bare, e.to_string());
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
                fail(&mut self.bare, why);
                failed.push(Input::GrabFailed(node));
                continue;
            }
            if !n.fresh && evdev::any_key_held(&n.file).unwrap_or(true) {
                let _ = evdev::grab(&n.file, false);
                self.pending.push(node);
                continue;
            }
            n.grabbed.store(true, Ordering::Release);
            self.waiting.remove(&node);
            self.watch(node, true);
            if !bare {
                report(Report::Grabbed(node));
            }
        }
        failed
    }

    /// Tells the reader to read a node that isn't read all the time, or to stop.
    fn watch(&self, node: NodeId, on: bool) {
        if self.nodes.get(&node).is_some_and(|n| !n.always) {
            self.reader.send(reader::Command::Watch { id: node, on });
        }
    }

    /// Locks a vendor node's G-keys (hardware mode); whether it was unlocked.
    fn lock(&mut self, node: NodeId) -> bool {
        let was = self.unlocked.remove(&node);
        if !self.hid.mode(node, false) {
            tracing::warn!("node {node}: the keyboard didn't answer the lock");
        }
        was
    }

    fn forget(&mut self, d: DeviceId) {
        let vendor: Vec<NodeId> = self
            .vendor
            .iter()
            .filter(|(_, dev)| **dev == d)
            .map(|(id, _)| *id)
            .collect();
        for id in vendor {
            self.vendor.remove(&id);
            self.unlocked.remove(&id);
            self.pending.retain(|n| *n != id);
            self.releasing.retain(|n| *n != id);
            self.hid.send(device_thread::Command::Remove(id));
        }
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
            self.bare.remove(&id);
        }
        self.identities.remove(&d);
    }
}

/// The absolute pointer (ADR 0018 names it): its axes span the screen layout's bounding box in
/// logical pixels, so KWin maps each value to that pixel (`spikes/README.md`, Absolute cursor);
/// the left, right and middle buttons make udev tag it as a mouse.
fn abs_pointer_spec(b: Bounds) -> ic_uinput::Spec {
    let axis = |code, min: i32, len: u32| ic_uinput::Axis {
        code,
        value: min,
        min,
        max: min.saturating_add(len.max(1) as i32 - 1),
        fuzz: 0,
        flat: 0,
        resolution: 0,
    };
    ic_uinput::Spec {
        name: "Input Configurator absolute pointer".into(),
        bus: ic_definitions::BUS_VIRTUAL,
        vendor: 0,
        product: 2,
        version: 1,
        phys: format!("{OWN_PHYS}absolute"),
        keys: vec![0x110, 0x111, 0x112],
        abs: vec![axis(0x00, b.x, b.width), axis(0x01, b.y, b.height)],
        ..ic_uinput::Spec::default()
    }
}

/// A virtual pad from its identity (`data/virtual-pads/`, ADR 0018): rumble with its effect
/// count, even with no real pad attached (`SPEC.md` §5.2 Controllers).
fn pad_spec(pad: &VirtualPad, n: u32) -> ic_uinput::Spec {
    let code = |name: &str, ty| Code::from_name(name).filter(|c| c.ty == ty).map(|c| c.code);
    ic_uinput::Spec {
        name: pad.name.clone(),
        bus: pad.bus.0,
        vendor: pad.vid,
        product: pad.pid,
        version: pad.version_id,
        phys: format!("{OWN_PHYS}pad/{n}"),
        keys: pad
            .buttons
            .iter()
            .filter_map(|b| code(b, EventType::Key))
            .collect(),
        abs: pad
            .axes
            .iter()
            .filter_map(|(name, a)| {
                Some(ic_uinput::Axis {
                    code: code(name, EventType::Abs)?,
                    value: 0,
                    min: a.min,
                    max: a.max,
                    fuzz: a.fuzz,
                    flat: a.flat,
                    resolution: 0,
                })
            })
            .collect(),
        ff: vec![ic_uinput::FF_RUMBLE],
        ff_effects_max: u32::from(pad.rumble_effects),
        ..ic_uinput::Spec::default()
    }
}
