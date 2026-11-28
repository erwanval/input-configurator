//! The engine thread (ADR 0016): a thin loop around `core`'s [`Engine`]. It takes the emergency
//! stop (first), events from the reader and commands from the control thread, performs the
//! outputs that come back (virtual devices, grabs), and reports state changes. It never does a
//! blocking call besides device ioctls and uinput writes: files and the IPC belong to the
//! control thread.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, select_biased};
use ic_core::engine::{DeviceId, Engine, Input, NodeId, Output, PauseReason};
use ic_definitions::VirtualDevice;

use crate::evdev;
use crate::safety::{Clock, Heartbeat, Safety};

/// How long a new virtual device has before a node is grabbed for it: KWin needs a moment to
/// open a new device, and events sent before that are lost (`SPEC.md` §5.2 Virtual devices).
/// A placeholder until ROADMAP M1 measures it.
const SETTLE: Duration = Duration::from_millis(500);
/// How often a waiting grab checks the node's keys again.
const GRAB_POLL: Duration = Duration::from_millis(20);

#[derive(Debug)]
pub enum Command {
    /// An engine input, with an optional channel to signal once it's done.
    Do {
        input: Input,
        done: Option<async_channel::Sender<()>>,
    },
    /// A node the engine may grab: the reader's open file and grabbed flag.
    Node {
        id: NodeId,
        device: DeviceId,
        file: Arc<File>,
        grabbed: Arc<AtomicBool>,
    },
    /// What the device's virtual device is made from.
    Device {
        id: DeviceId,
        identity: VirtualDevice,
    },
}

impl Command {
    pub fn input(input: Input) -> Command {
        Command::Do { input, done: None }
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
}

pub struct Channels {
    pub emergency: Receiver<()>,
    pub events: Receiver<Input>,
    pub commands: Receiver<Command>,
    pub reports: async_channel::Sender<Report>,
}

struct NodeFile {
    device: DeviceId,
    file: Arc<File>,
    grabbed: Arc<AtomicBool>,
}

/// The devices the engine thread acts on.
#[derive(Default)]
struct Devices {
    nodes: HashMap<NodeId, NodeFile>,
    identities: HashMap<DeviceId, VirtualDevice>,
    virtuals: HashMap<DeviceId, (ic_uinput::Device, Instant)>,
    /// Grabs waiting for the settle delay or for keys to be released.
    pending: Vec<NodeId>,
    waiting: HashSet<NodeId>,
}

pub fn spawn(
    mut engine: Engine,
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
            let mut devices = Devices::default();
            loop {
                heartbeat.beat(&clock);
                let timeout = if devices.pending.is_empty() {
                    Duration::from_secs(1)
                } else {
                    GRAB_POLL
                };
                let (input, done) = select_biased! {
                    recv(ch.emergency) -> m => match m {
                        Ok(()) => (Input::EmergencyStop, None),
                        Err(_) => return,
                    },
                    recv(ch.commands) -> m => match m {
                        Ok(Command::Do { input, done }) => (input, done),
                        Ok(Command::Node { id, device, file, grabbed }) => {
                            devices.nodes.insert(id, NodeFile { device, file, grabbed });
                            continue;
                        }
                        Ok(Command::Device { id, identity }) => {
                            devices.identities.insert(id, identity);
                            continue;
                        }
                        Err(_) => return,
                    },
                    recv(ch.events) -> m => match m {
                        Ok(i) => (i, None),
                        Err(_) => return,
                    },
                    default(timeout) => {
                        for failed in devices.try_grabs(&report) {
                            perform_all(&mut engine, failed, &mut devices, &safety, &report);
                        }
                        continue;
                    },
                };
                #[cfg(feature = "test-hooks")]
                if input == Input::EmergencyStop {
                    crate::test_hooks::maybe_stick_engine();
                }
                let before = engine.paused();
                let exit = input == Input::Exit;
                if let Input::DeviceGone(d) = input {
                    devices.forget(d);
                }
                perform_all(&mut engine, input, &mut devices, &safety, &report);
                if engine.paused() != before {
                    report(Report::Paused(engine.paused()));
                }
                if let Some(done) = done {
                    let _ = done.try_send(());
                }
                if exit {
                    return;
                }
                for failed in devices.try_grabs(&report) {
                    perform_all(&mut engine, failed, &mut devices, &safety, &report);
                }
            }
        })
}

fn perform_all(
    engine: &mut Engine,
    input: Input,
    devices: &mut Devices,
    safety: &Safety,
    report: &impl Fn(Report),
) {
    for out in engine.handle(input) {
        match out {
            Output::SavePaused(p) => report(Report::SavePaused(p)),
            Output::Released => safety.released(),
            other => devices.perform(other, report),
        }
    }
}

impl Devices {
    fn perform(&mut self, out: Output, report: &impl Fn(Report)) {
        match out {
            Output::CreateVirtual(d) => self.create(d),
            Output::Grab(node) => {
                if !self.pending.contains(&node) {
                    self.pending.push(node);
                }
            }
            Output::Emit {
                device,
                ty,
                code,
                value,
            } => {
                if let Some((v, _)) = self.virtuals.get_mut(&device)
                    && let Err(e) = v.write(&[ic_uinput::Event::new(ty, code, value)])
                {
                    // Never the event itself (ADR 0019).
                    tracing::warn!("writing to virtual device {device}: {e}");
                }
            }
            Output::Ungrab(node) => {
                self.pending.retain(|n| *n != node);
                self.waiting.remove(&node);
                if let Some(n) = self.nodes.get(&node)
                    && n.grabbed.swap(false, Ordering::AcqRel)
                {
                    if let Err(e) = evdev::grab(&n.file, false) {
                        tracing::warn!("ungrabbing node {node}: {e}");
                    }
                    report(Report::Ungrabbed(node));
                }
            }
            Output::DestroyVirtual(d) => {
                if self.virtuals.remove(&d).is_some() {
                    tracing::info!("virtual device {d} destroyed");
                }
            }
            Output::SavePaused(_) | Output::Released => {}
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
                self.virtuals.insert(d, (v, Instant::now()));
            }
            Err(e) => tracing::error!("can't create \"{}\": {e}", id.name),
        }
    }

    /// Grabs each waiting node whose virtual device has settled and whose keys are all up;
    /// checks again just after grabbing, since a key pressed in between would stick on the
    /// desktop (`SPEC.md` §5.2). Returns `GrabFailed` inputs for the engine.
    fn try_grabs(&mut self, report: &impl Fn(Report)) -> Vec<Input> {
        let mut failed = Vec::new();
        let pending = std::mem::take(&mut self.pending);
        for node in pending {
            let Some(n) = self.nodes.get(&node) else {
                failed.push(Input::GrabFailed(node));
                continue;
            };
            let Some((_, created)) = self.virtuals.get(&n.device) else {
                report(Report::GrabFailed(
                    node,
                    "its virtual device couldn't be created".into(),
                ));
                failed.push(Input::GrabFailed(node));
                continue;
            };
            if created.elapsed() < SETTLE {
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
            report(Report::Grabbed(node));
        }
        failed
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
            self.waiting.remove(&id);
        }
        self.identities.remove(&d);
    }
}
