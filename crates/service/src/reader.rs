//! The reader thread (ADR 0016): it owns every open evdev file, checks the emergency combo per
//! device before anything else, holds back Backspace (`SPEC.md` §5.2), drops kernel key repeat
//! on grabbed nodes, and hands events to the engine without ever waiting for it. It also reads
//! the LED changes the desktop sends to the virtual devices.
//!
//! Keyboard nodes are read all the time (the emergency stop); other nodes only while grabbed,
//! so an untouched mouse costs no wake-ups.
//!
//! Safety-critical: keep it small. It never takes a lock the engine holds, never does a blocking
//! call besides `epoll_wait`, and never logs an event (ADR 0019).

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, TrySendError};
use ic_core::emergency::{Combo, KeyEvent};
use ic_core::engine::{DeviceId, Input, NodeId};

use crate::engine_thread::Timed;
use crate::evdev::{self, EV_KEY, RawEvent};
use crate::safety::{Clock, Heartbeat, Safety};

const KEY_PAUSE: u16 = 119;
/// The epoll data of the wake-up eventfd; node ids start at 1.
const WAKE: u64 = 0;
/// Added to a device id for its virtual device's file.
const VIRTUAL: u64 = 1 << 40;

/// An open node the reader reads.
#[derive(Debug, Clone)]
pub struct Node {
    pub id: NodeId,
    pub device: DeviceId,
    pub file: Arc<File>,
    /// Set by the engine thread while it holds the node's grab.
    pub grabbed: Arc<AtomicBool>,
    /// Read all the time (a keyboard node); otherwise only between `Watch` on and off.
    pub always: bool,
}

#[derive(Debug)]
pub enum Command {
    Add(Node),
    /// Start (after dropping what queued up unread) or stop reading a node that isn't
    /// read all the time: the engine thread grabbed or released it.
    Watch {
        id: NodeId,
        on: bool,
    },
    /// Read every node, grabbed or not, and pass the events of nodes that aren't grabbed on as
    /// observations (the GUI's input stream, press to find); or stop.
    Observe(bool),
    /// A virtual device's file: what the desktop sends it (LEDs) goes to the engine.
    AddVirtual {
        device: DeviceId,
        file: File,
    },
    RemoveVirtual(DeviceId),
    /// Close every node of the device (unplugged, or the service is releasing devices).
    RemoveDevice(DeviceId),
}

/// Sends commands to the reader and wakes it.
#[derive(Debug, Clone)]
pub struct Handle {
    commands: Sender<Command>,
    wake: Arc<OwnedFd>,
}

impl Handle {
    pub fn send(&self, c: Command) {
        if self.commands.send(c).is_ok() {
            let one = 1u64.to_ne_bytes();
            // SAFETY: writing 8 bytes to an eventfd.
            unsafe { libc::write(self.wake.as_raw_fd(), one.as_ptr().cast(), 8) };
        }
    }
}

/// What the reader hands its findings to.
pub struct Setup {
    /// Events of grabbed nodes, for the engine (bounded; dropped when full, ADR 0016).
    pub events: Sender<Timed>,
    /// The emergency stop's own channel to the engine.
    pub emergency: Sender<()>,
    pub safety: Safety,
    pub clock: Arc<Clock>,
    pub heartbeat: Arc<Heartbeat>,
    /// `--test-grab`: told when Pause is pressed on any read node.
    pub pause_key: Option<Sender<()>>,
}

struct Reader {
    epoll: OwnedFd,
    wake: Arc<OwnedFd>,
    commands: Receiver<Command>,
    nodes: HashMap<NodeId, Node>,
    /// Virtual devices' files: their LED changes go to the engine.
    virtuals: HashMap<DeviceId, File>,
    /// Nodes in the epoll set, and the ones the engine thread asked for (grabbed).
    watched: HashSet<NodeId>,
    grab_watched: HashSet<NodeId>,
    /// The GUI wants the input stream: every node is read.
    observe: bool,
    combos: HashMap<DeviceId, Combo>,
    setup: Setup,
    dropped: u64,
}

fn cvt(r: libc::c_int) -> io::Result<libc::c_int> {
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

pub fn spawn(setup: Setup) -> io::Result<Handle> {
    // SAFETY: plain syscalls; each returned fd is owned right away.
    let epoll = unsafe { OwnedFd::from_raw_fd(cvt(libc::epoll_create1(libc::EPOLL_CLOEXEC))?) };
    let wake = unsafe {
        OwnedFd::from_raw_fd(cvt(libc::eventfd(
            0,
            libc::EFD_CLOEXEC | libc::EFD_NONBLOCK,
        ))?)
    };
    let wake = Arc::new(wake);
    epoll_add(&epoll, wake.as_raw_fd(), WAKE)?;
    let (tx, rx) = crossbeam_channel::unbounded();
    let mut reader = Reader {
        epoll,
        wake: wake.clone(),
        commands: rx,
        nodes: HashMap::new(),
        virtuals: HashMap::new(),
        watched: HashSet::new(),
        grab_watched: HashSet::new(),
        observe: false,
        combos: HashMap::new(),
        setup,
        dropped: 0,
    };
    std::thread::Builder::new()
        .name("reader".into())
        .spawn(move || reader.run())?;
    Ok(Handle { commands: tx, wake })
}

fn epoll_del(epoll: &OwnedFd, fd: i32) {
    // SAFETY: removing an fd that is still open; an fd that isn't registered only fails.
    unsafe {
        libc::epoll_ctl(
            epoll.as_raw_fd(),
            libc::EPOLL_CTL_DEL,
            fd,
            std::ptr::null_mut(),
        )
    };
}

fn epoll_add(epoll: &OwnedFd, fd: i32, data: u64) -> io::Result<()> {
    let mut ev = libc::epoll_event {
        events: libc::EPOLLIN as u32,
        u64: data,
    };
    // SAFETY: `ev` is a valid epoll_event for the call.
    cvt(unsafe { libc::epoll_ctl(epoll.as_raw_fd(), libc::EPOLL_CTL_ADD, fd, &mut ev) }).map(drop)
}

impl Reader {
    fn run(&mut self) {
        let mut ready = [libc::epoll_event { events: 0, u64: 0 }; 32];
        let mut events = Vec::new();
        loop {
            self.setup.heartbeat.beat(&self.setup.clock);
            #[cfg(feature = "test-hooks")]
            crate::test_hooks::maybe_stick_reader(&self.setup.clock);

            let timeout = self.timeout().as_millis() as i32;
            // SAFETY: `ready` has room for `ready.len()` events.
            let n = unsafe {
                libc::epoll_wait(
                    self.epoll.as_raw_fd(),
                    ready.as_mut_ptr(),
                    ready.len() as i32,
                    timeout,
                )
            };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() != io::ErrorKind::Interrupted {
                    tracing::error!("reader: epoll_wait: {e}");
                    std::thread::sleep(Duration::from_millis(100));
                }
                continue;
            }
            for ev in &ready[..n as usize] {
                let data = ev.u64;
                if data == WAKE {
                    self.commands();
                } else if data >= VIRTUAL {
                    self.read_virtual((data - VIRTUAL) as DeviceId, &mut events);
                } else {
                    self.read(data as NodeId, &mut events);
                }
            }
            self.tick();
        }
    }

    /// Until the next combo deadline, at most 1 s (the watchdog wants a wake-up every second).
    fn timeout(&self) -> Duration {
        let now = self.setup.clock.elapsed();
        self.combos
            .values()
            .filter_map(Combo::deadline)
            .map(|d| d.saturating_sub(now))
            .min()
            .unwrap_or(Duration::from_secs(1))
            .min(Duration::from_secs(1))
    }

    fn commands(&mut self) {
        let mut buf = [0u8; 8];
        // SAFETY: reading 8 bytes from an eventfd into an 8-byte buffer.
        unsafe { libc::read(self.wake.as_raw_fd(), buf.as_mut_ptr().cast(), 8) };
        while let Ok(c) = self.commands.try_recv() {
            match c {
                Command::Add(node) => {
                    let id = node.id;
                    self.combos.entry(node.device).or_default();
                    self.nodes.insert(id, node);
                    self.update_watch(id);
                }
                Command::Watch { id, on } => {
                    if on {
                        self.grab_watched.insert(id);
                    } else {
                        self.grab_watched.remove(&id);
                    }
                    self.update_watch(id);
                }
                Command::Observe(on) => {
                    self.observe = on;
                    let ids: Vec<NodeId> = self.nodes.keys().copied().collect();
                    for id in ids {
                        self.update_watch(id);
                    }
                }
                Command::AddVirtual { device, file } => {
                    let data = VIRTUAL + u64::from(device);
                    match epoll_add(&self.epoll, file.as_raw_fd(), data) {
                        Ok(()) => {
                            self.virtuals.insert(device, file);
                        }
                        Err(e) => {
                            tracing::warn!("reader: can't watch virtual device {device}: {e}")
                        }
                    }
                }
                Command::RemoveVirtual(device) => {
                    if let Some(file) = self.virtuals.remove(&device) {
                        epoll_del(&self.epoll, file.as_raw_fd());
                    }
                }
                Command::RemoveDevice(device) => {
                    let ids: Vec<NodeId> = self
                        .nodes
                        .values()
                        .filter(|n| n.device == device)
                        .map(|n| n.id)
                        .collect();
                    for id in ids {
                        self.close(id);
                    }
                    self.combos.remove(&device);
                }
            }
        }
    }

    /// Reads a node when it's a keyboard (the emergency stop), grabbed, or observed.
    fn update_watch(&mut self, id: NodeId) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        let want = node.always || self.observe || self.grab_watched.contains(&id);
        let fd = node.file.as_raw_fd();
        if want && !self.watched.contains(&id) {
            if !node.always {
                // What queued up while nobody read it is stale: drop it.
                let _ = evdev::read_events(&node.file, &mut Vec::new());
            }
            match epoll_add(&self.epoll, fd, id.into()) {
                Ok(()) => {
                    self.watched.insert(id);
                }
                Err(e) => tracing::warn!("reader: can't watch node {id}: {e}"),
            }
        } else if !want && self.watched.remove(&id) {
            epoll_del(&self.epoll, fd);
        }
    }

    fn close(&mut self, id: NodeId) {
        self.watched.remove(&id);
        self.grab_watched.remove(&id);
        if let Some(node) = self.nodes.remove(&id) {
            // SAFETY: removing an fd that is still open (the file is dropped after).
            unsafe {
                libc::epoll_ctl(
                    self.epoll.as_raw_fd(),
                    libc::EPOLL_CTL_DEL,
                    node.file.as_raw_fd(),
                    std::ptr::null_mut(),
                )
            };
        }
    }

    /// LED changes the desktop made on a virtual device.
    fn read_virtual(&mut self, device: DeviceId, events: &mut Vec<RawEvent>) {
        let Some(file) = self.virtuals.get(&device) else {
            return;
        };
        events.clear();
        let result = evdev::read_events(file, events);
        for ev in events.drain(..) {
            if ev.ty == evdev::EV_LED {
                let _ = self.setup.events.try_send(Timed::new(Input::Led {
                    device,
                    code: ev.code,
                    value: ev.value,
                }));
            }
        }
        if result.is_err()
            && let Some(file) = self.virtuals.remove(&device)
        {
            epoll_del(&self.epoll, file.as_raw_fd());
        }
    }

    fn read(&mut self, id: NodeId, events: &mut Vec<RawEvent>) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        events.clear();
        let result = evdev::read_events(&node.file, events);
        let (device, grabbed) = (node.device, node.grabbed.clone());
        for ev in events.drain(..) {
            self.event(id, device, &grabbed, ev);
        }
        if let Err(e) = result {
            tracing::info!("reader: node {id} closed ({e})");
            self.close(id);
        }
    }

    fn event(&mut self, id: NodeId, device: DeviceId, grabbed: &AtomicBool, ev: RawEvent) {
        if ev.ty != EV_KEY {
            if grabbed.load(Ordering::Acquire) {
                self.hand_on(id, ev);
            } else if self.observe && ev.ty == evdev::EV_REL {
                self.observed(id, ev);
            }
            return;
        }
        if ev.code == KEY_PAUSE
            && ev.value == 1
            && let Some(p) = &self.setup.pause_key
        {
            let _ = p.try_send(());
        }
        let now = self.setup.clock.elapsed();
        let key = KeyEvent {
            node: id as usize,
            code: ev.code,
            value: ev.value,
        };
        let is_grabbed = grabbed.load(Ordering::Acquire);
        let verdict = self
            .combos
            .entry(device)
            .or_default()
            .key(key, is_grabbed, now);
        for f in verdict.forward {
            // A replayed Backspace may come from another node of the device.
            let node = f.node as NodeId;
            let Some(g) = self
                .nodes
                .get(&node)
                .map(|n| n.grabbed.load(Ordering::Acquire))
            else {
                continue;
            };
            // Kernel repeat: dropped on a grabbed node (`SPEC.md` §5.2), and never observed.
            let ev = RawEvent {
                ty: EV_KEY,
                code: f.code,
                value: f.value,
                time_us: ev.time_us,
            };
            if g && f.value != 2 {
                self.hand_on(node, ev);
            } else if !g && self.observe && f.value != 2 {
                self.observed(node, ev);
            }
        }
        if verdict.stop {
            self.fire(device);
        }
    }

    fn tick(&mut self) {
        let now = self.setup.clock.elapsed();
        let fired: Vec<DeviceId> = self
            .combos
            .iter_mut()
            .filter_map(|(d, c)| c.tick(now).then_some(*d))
            .collect();
        for d in fired {
            self.fire(d);
        }
    }

    fn fire(&self, device: DeviceId) {
        tracing::warn!("emergency stop: the combo was held for 2 s on device {device}");
        self.setup.safety.arm();
        let _ = self.setup.emergency.try_send(());
    }

    /// An event of a node that isn't grabbed, for the GUI's input stream only. Dropped when the
    /// engine's queue is full, like any event.
    fn observed(&mut self, node: NodeId, ev: RawEvent) {
        let _ = self.setup.events.try_send(Timed::new(Input::Observed {
            node,
            ty: ev.ty,
            code: ev.code,
            value: ev.value,
        }));
    }

    fn hand_on(&mut self, node: NodeId, ev: RawEvent) {
        let input = Input::Event {
            node,
            ty: ev.ty,
            code: ev.code,
            value: ev.value,
        };
        match self.setup.events.try_send(Timed {
            input,
            time_us: ev.time_us,
        }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                // The engine is stuck: keep reading, so the emergency stop still works.
                self.dropped += 1;
                if self.dropped.is_power_of_two() {
                    tracing::error!(
                        "reader: the engine's queue is full ({} dropped)",
                        self.dropped
                    );
                }
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }
}
