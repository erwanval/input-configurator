//! The device thread (ADR 0016): the vendor hidraw files.
//! - The G910's HID++ node (ROADMAP M2 step 3): it puts the keyboard back in hardware mode when
//!   it's added (`SPEC.md` §5.2 Device state after an abnormal exit), unlocks and locks the
//!   G-keys when the engine thread asks, and turns the G-key, M-key and MR reports into engine
//!   events on the vendor node.
//! - The Naga's panel node (step 4a): swap reports, accepted once the same panel has held for
//!   1 s, go to the control thread (`SPEC.md` §5.2 Naga side panels).
//!
//! Never logs a key or a report (ADR 0019).

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use ic_core::engine::{EV_KEY, EV_SYN, Input, NodeId, SYN_REPORT};

use crate::devices::hidpp::{self, Keys, Packet};
use crate::engine_thread::Timed;

/// How long one request waits for its reply; it's sent twice at most (a reply was once lost
/// on the reference keyboard, `spikes/README.md`), so a full release's lock stays within the
/// emergency stop's 200 ms.
pub const REPLY_WAIT: Duration = Duration::from_millis(60);
const ATTEMPTS: u32 = 2;
/// A panel swap report counts once the same panel has held this long: the signal bounces for
/// about 10 s while a panel is being attached (`spikes/README.md`).
const PANEL_HOLD: Duration = Duration::from_secs(1);

/// What the device thread tells the control thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Report {
    /// A Naga panel held for 1 s: 1 two-button, 2 seven-button, 3 twelve-button.
    Panel { node: NodeId, panel: u8 },
    /// A Naga's DPI read when it was added (by the Razer worker); `None` when it didn't answer.
    Dpi {
        device: ic_core::engine::DeviceId,
        current: Option<u32>,
    },
}

pub enum Command {
    /// A G910's HID++ node, with the engine codes of its vendor inputs (`G1` → code).
    AddGKeys {
        node: NodeId,
        file: File,
        codes: Vec<(String, u16)>,
    },
    /// A Naga's interface 1 hidraw node, where it reports panel swaps.
    AddPanel {
        node: NodeId,
        file: File,
    },
    Remove(NodeId),
    /// Unlock (`true`) or lock the G-keys; `done` gets whether the keyboard answered.
    Mode {
        node: NodeId,
        software: bool,
        done: Option<Sender<bool>>,
    },
    /// After resume: each keyboard's mode again, in case it lost power.
    Reapply,
}

/// Sends commands to the device thread and wakes it.
#[derive(Clone)]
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

    /// Changes the G-key mode and waits for the keyboard's answer, at most the time both
    /// attempts take. Whether it answered.
    pub fn mode(&self, node: NodeId, software: bool) -> bool {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.send(Command::Mode {
            node,
            software,
            done: Some(tx),
        });
        rx.recv_timeout(REPLY_WAIT * ATTEMPTS + Duration::from_millis(20))
            .unwrap_or(false)
    }
}

struct Panel {
    file: File,
    /// The last panel reported and since when, until it has held for [`PANEL_HOLD`].
    pending: Option<(u8, Instant)>,
}

impl Panel {
    /// A swap report: `05 0e <panel>`; `00` (panel removed) is ignored, the selection stays.
    fn report(&mut self, data: &[u8], now: Instant) {
        if let [0x05, 0x0e, panel, ..] = *data
            && panel != 0
            && self.pending.map(|(p, _)| p) != Some(panel)
        {
            self.pending = Some((panel, now));
        }
    }

    /// The panel once it has held long enough.
    fn settled(&mut self, now: Instant) -> Option<u8> {
        let (panel, since) = self.pending?;
        (now.duration_since(since) >= PANEL_HOLD).then(|| {
            self.pending = None;
            panel
        })
    }

    fn deadline(&self) -> Option<Instant> {
        self.pending.map(|(_, since)| since + PANEL_HOLD)
    }
}

struct GKeys {
    file: File,
    keys: Keys,
    codes: HashMap<String, u16>,
    software: bool,
}

pub fn spawn(events: Sender<Timed>, reports: async_channel::Sender<Report>) -> io::Result<Handle> {
    // SAFETY: eventfd returns a new fd we own, or -1.
    let raw = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a valid fd owned by nobody else.
    let wake = Arc::new(unsafe { OwnedFd::from_raw_fd(raw) });
    let (tx, rx) = crossbeam_channel::unbounded();
    let thread_wake = wake.clone();
    std::thread::Builder::new()
        .name("device".into())
        .spawn(move || run(&rx, &thread_wake, &events, &reports))?;
    Ok(Handle { commands: tx, wake })
}

fn run(
    commands: &Receiver<Command>,
    wake: &OwnedFd,
    events: &Sender<Timed>,
    reports: &async_channel::Sender<Report>,
) {
    let mut nodes: HashMap<NodeId, GKeys> = HashMap::new();
    let mut panels: HashMap<NodeId, Panel> = HashMap::new();
    loop {
        let ids: Vec<NodeId> = nodes.keys().copied().collect();
        let panel_ids: Vec<NodeId> = panels.keys().copied().collect();
        let mut fds: Vec<libc::pollfd> = std::iter::once(wake.as_raw_fd())
            .chain(ids.iter().map(|id| nodes[id].file.as_raw_fd()))
            .chain(panel_ids.iter().map(|id| panels[id].file.as_raw_fd()))
            .map(|fd| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        let timeout = panels
            .values()
            .filter_map(Panel::deadline)
            .min()
            .map_or(-1, |d| {
                d.saturating_duration_since(Instant::now()).as_millis() as libc::c_int + 1
            });
        // SAFETY: `fds` is a valid array of pollfd of this length.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        if n < 0 {
            continue; // EINTR
        }
        let now = Instant::now();
        for (i, id) in panel_ids.iter().enumerate() {
            let revents = fds[1 + ids.len() + i].revents;
            if revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                panels.remove(id);
            } else if revents & libc::POLLIN != 0
                && let Some(p) = panels.get_mut(id)
            {
                let mut buf = [0u8; 64];
                while let Ok(n) = p.file.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    p.report(&buf[..n], now);
                }
            }
        }
        for (id, p) in panels.iter_mut() {
            if let Some(panel) = p.settled(now) {
                let _ = reports.try_send(Report::Panel { node: *id, panel });
            }
        }
        for (i, id) in ids.iter().enumerate() {
            let revents = fds[i + 1].revents;
            if revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                // Unplugged: the control thread removes it; release what it held meanwhile.
                if let Some(mut g) = nodes.remove(id) {
                    let changes = g.keys.release_all();
                    send_keys(events, *id, &g.codes, changes);
                }
            } else if revents & libc::POLLIN != 0
                && let Some(g) = nodes.get_mut(id)
            {
                while let Some(p) = read_packet(&mut g.file) {
                    handle(events, *id, g, p);
                }
            }
        }
        if fds[0].revents & libc::POLLIN != 0 {
            let mut buf = [0u8; 8];
            // SAFETY: reading 8 bytes from an eventfd into `buf`.
            unsafe { libc::read(wake.as_raw_fd(), buf.as_mut_ptr().cast(), 8) };
        }
        loop {
            match commands.try_recv() {
                Ok(Command::AddPanel { node, file }) => {
                    panels.insert(
                        node,
                        Panel {
                            file,
                            pending: None,
                        },
                    );
                }
                Ok(Command::Remove(node)) if panels.remove(&node).is_some() => {}
                Ok(c) => command(c, &mut nodes, events),
                Err(crossbeam_channel::TryRecvError::Empty) => break,
                Err(crossbeam_channel::TryRecvError::Disconnected) => return,
            }
        }
    }
}

fn command(c: Command, nodes: &mut HashMap<NodeId, GKeys>, events: &Sender<Timed>) {
    match c {
        Command::AddGKeys { node, file, codes } => {
            let mut g = GKeys {
                file,
                keys: Keys::default(),
                codes: codes.into_iter().collect(),
                software: false,
            };
            let index = |g: &mut GKeys, id| {
                transact(&mut g.file, &hidpp::get_feature(id), &mut |_| {})
                    .and_then(|p| p.first().copied())
                    .unwrap_or(0)
            };
            let (gkey, mkeys, mr) = (
                index(&mut g, hidpp::GKEY),
                index(&mut g, hidpp::MKEYS),
                index(&mut g, hidpp::MR),
            );
            g.keys = Keys::new(gkey, mkeys, mr);
            if gkey == 0 {
                tracing::warn!("G910 node {node}: no G-key feature found over HID++");
            } else if !set_mode(node, &mut g, false, events) {
                tracing::warn!("G910 node {node}: couldn't put it back in hardware mode");
            }
            nodes.insert(node, g);
        }
        Command::AddPanel { .. } => {}
        Command::Remove(node) => {
            if let Some(mut g) = nodes.remove(&node) {
                let changes = g.keys.release_all();
                send_keys(events, node, &g.codes, changes);
            }
        }
        Command::Mode {
            node,
            software,
            done,
        } => {
            let ok = nodes
                .get_mut(&node)
                .is_some_and(|g| set_mode(node, g, software, events));
            if let Some(done) = done {
                let _ = done.try_send(ok);
            }
        }
        Command::Reapply => {
            for (node, g) in nodes.iter_mut() {
                let software = g.software;
                set_mode(*node, g, software, events);
            }
        }
    }
}

/// Sets the G-key mode. Locking ends every G-key held: the keyboard reports them released
/// (`spikes/README.md`); if it doesn't answer, they're released here.
fn set_mode(node: NodeId, g: &mut GKeys, software: bool, events: &Sender<Timed>) -> bool {
    if g.keys.gkey == 0 {
        return false;
    }
    let request = hidpp::set_software(g.keys.gkey, software);
    let mut seen = Vec::new();
    let ok = transact(&mut g.file, &request, &mut |p| seen.push(p)).is_some();
    for p in seen {
        handle(events, node, g, p);
    }
    if ok {
        g.software = software;
        tracing::info!(
            "G910 node {node}: G-keys {}",
            if software { "unlocked" } else { "locked" }
        );
    } else {
        tracing::warn!(
            "G910 node {node}: no answer to {} the G-keys",
            if software { "unlock" } else { "lock" }
        );
        if !software {
            let changes = g.keys.release_all();
            send_keys(events, node, &g.codes, changes);
        }
    }
    ok
}

fn handle(events: &Sender<Timed>, node: NodeId, g: &mut GKeys, p: Packet) {
    if let Packet::Notification { index, params } = p {
        let changes = g.keys.notification(index, &params);
        send_keys(events, node, &g.codes, changes);
    }
}

fn send_keys(
    events: &Sender<Timed>,
    node: NodeId,
    codes: &HashMap<String, u16>,
    changes: Vec<(String, bool)>,
) {
    for (name, down) in changes {
        let Some(&code) = codes.get(&name) else {
            continue;
        };
        for (ty, code, value) in [(EV_KEY, code, i32::from(down)), (EV_SYN, SYN_REPORT, 0)] {
            // Bounded and never waited for, like the reader's (ADR 0016).
            let _ = events.try_send(Timed::new(Input::Event {
                node,
                ty,
                code,
                value,
            }));
        }
    }
}

fn read_packet(file: &mut File) -> Option<Packet> {
    let mut buf = [0u8; 64];
    loop {
        match file.read(&mut buf) {
            Ok(n) if n > 0 => {
                if let Some(p) = hidpp::parse(&buf[..n]) {
                    return Some(p);
                }
            }
            _ => return None,
        }
    }
}

/// Sends a request and waits for its reply's parameters (twice at most); other packets seen
/// meanwhile go to `other`. `None` when it failed or nothing answered. Also used by
/// `--restore-devices`.
pub fn transact(
    file: &mut File,
    request: &[u8; hidpp::LONG_LEN],
    other: &mut dyn FnMut(Packet),
) -> Option<Vec<u8>> {
    let (index, function) = (request[2], request[3] >> 4);
    for _ in 0..ATTEMPTS {
        if file.write_all(request).is_err() {
            return None;
        }
        let deadline = Instant::now() + REPLY_WAIT;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            let mut pfd = libc::pollfd {
                fd: file.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one pollfd, owned here.
            let n = unsafe { libc::poll(&mut pfd, 1, left.as_millis().max(1) as libc::c_int) };
            if n <= 0 {
                break;
            }
            while let Some(p) = read_packet(file) {
                match p {
                    Packet::Reply {
                        index: i,
                        function: f,
                        params,
                    } if i == index && f == function => return Some(params),
                    Packet::Error {
                        index: i,
                        function: f,
                        code,
                    } if i == index && f == function => {
                        tracing::warn!("HID++ error {code:#04x} for feature index {index}");
                        return None;
                    }
                    p => other(p),
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_counts_once_it_held_for_1_s() {
        let (a, b) = std::os::unix::net::UnixStream::pair().unwrap();
        drop(b);
        let mut p = Panel {
            file: File::from(OwnedFd::from(a)),
            pending: None,
        };
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        // Bouncing between the two-button and seven-button panels while attaching.
        p.report(&[0x05, 0x0e, 0x01], ms(0));
        p.report(&[0x05, 0x0e, 0x02], ms(300));
        p.report(&[0x05, 0x0e, 0x01], ms(600));
        assert_eq!(p.settled(ms(1500)), None);
        p.report(&[0x05, 0x0e, 0x02], ms(1550));
        // A removal report changes nothing, nor does another kind of report.
        p.report(&[0x05, 0x0e, 0x00], ms(1600));
        p.report(&[0x01, 0x00, 0x04], ms(1700));
        assert_eq!(p.settled(ms(2500)), None);
        assert_eq!(p.settled(ms(2550)), Some(2));
        assert_eq!(p.settled(ms(4000)), None);
    }
}
