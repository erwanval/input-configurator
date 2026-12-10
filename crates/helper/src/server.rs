//! One helper process serving every connection with `poll` (ADR 0021). Hides belong to a
//! connection: they are restored when it closes, and when its user's session stops being the
//! active local one. Two connections hiding one type share its rule.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, IoSlice, Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

use ic_helper_proto::{self as proto, Answer, PadType, Request};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::inotify;
use rustix::io::Errno;
use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags};

use crate::{rules, sessions, sysfs, udev};

/// How long the helper stays with no client and nothing hidden before it exits.
const IDLE: Duration = Duration::from_secs(30);
/// Connections served at once; more are closed at once.
const MAX_CLIENTS: usize = 32;
/// Unanswered input a client may send ahead.
const MAX_INPUT: usize = 64 * 1024;
/// How long a user's session must stay inactive before the helper restores what that user hid.
/// Around suspend the session is inactive for a moment (2.8 s with NVIDIA's sleep scripts on
/// the reference machine, `spikes/README.md`), and suspend keeps pads hidden (`SPEC.md` §5.2
/// Profiles and state). The service itself restores after 1 s of a real switch.
const INACTIVE_GRACE: Duration = Duration::from_secs(5);

#[derive(Debug)]
struct Client {
    stream: UnixStream,
    uid: u32,
    input: Vec<u8>,
    /// The types this connection hid.
    hidden: BTreeSet<PadType>,
}

#[derive(Debug, Default)]
struct Helper {
    clients: BTreeMap<u64, Client>,
    next: u64,
    /// The types in the rule files.
    applied: BTreeSet<PadType>,
    /// Users with hides whose session is no longer the active local one, and since when.
    inactive: BTreeMap<u32, Instant>,
}

/// Whether this process's binary was replaced (an update's root step renames the new one over
/// it): it then takes no new connection and exits once idle, so socket activation starts the
/// new binary for the next one (`SPEC.md` §6.3 Updates: the helper restarts if it was
/// replaced). Waiting connections stay in the socket's queue for it.
fn replaced() -> bool {
    std::fs::read_link("/proc/self/exe")
        .is_ok_and(|p| p.as_os_str().as_encoded_bytes().ends_with(b" (deleted)"))
}

/// Serves until the helper has been idle for [`IDLE`], or at once when idle after its binary
/// was replaced.
pub fn serve(listener: UnixListener, build: &str) -> Result<(), String> {
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("socket: {e}"))?;
    let watch = watch_sessions();
    let mut h = Helper::default();
    let mut idle_since = Instant::now();
    loop {
        h.expire_sessions();
        let idle = h.clients.is_empty() && h.applied.is_empty();
        if !idle {
            idle_since = Instant::now();
        }
        let replaced = replaced();
        if idle && (replaced || idle_since.elapsed() >= IDLE) {
            if replaced {
                eprintln!("a new helper was installed: this one stops");
            }
            return Ok(());
        }
        let deadline = [idle.then(|| idle_since + IDLE), h.next_deadline()]
            .into_iter()
            .flatten()
            .min();
        let ids: Vec<u64> = h.clients.keys().copied().collect();
        let ready: Vec<bool> = {
            let listen = if replaced {
                PollFlags::empty()
            } else {
                PollFlags::IN
            };
            let mut fds = vec![PollFd::new(&listener, listen)];
            if let Some(w) = &watch {
                fds.push(PollFd::new(w, PollFlags::IN));
            }
            fds.extend(
                ids.iter()
                    .map(|id| PollFd::new(&h.clients[id].stream, PollFlags::IN)),
            );
            let timeout = deadline.map(|d| {
                let left = d.saturating_duration_since(Instant::now());
                Timespec {
                    tv_sec: left.as_secs() as i64,
                    tv_nsec: i64::from(left.subsec_nanos()),
                }
            });
            match poll(&mut fds, timeout.as_ref()) {
                Ok(_) | Err(Errno::INTR) => {}
                Err(e) => return Err(format!("poll: {e}")),
            }
            fds.iter().map(|f| !f.revents().is_empty()).collect()
        };
        let mut ready = ready.into_iter();
        if ready.next() == Some(true) {
            h.accept(&listener, build);
        }
        if let Some(w) = &watch
            && ready.next() == Some(true)
        {
            drain(w);
            h.sessions_changed();
        }
        for (id, r) in ids.into_iter().zip(ready) {
            if r {
                h.read(id);
            }
        }
    }
}

/// Watches logind's session files: logind replaces a session's file on each change.
fn watch_sessions() -> Option<OwnedFd> {
    let fd = inotify::init(inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK).ok()?;
    let flags = inotify::WatchFlags::CREATE
        | inotify::WatchFlags::DELETE
        | inotify::WatchFlags::MOVED_TO
        | inotify::WatchFlags::MOVED_FROM
        | inotify::WatchFlags::CLOSE_WRITE;
    match inotify::add_watch(&fd, sessions::DIR, flags) {
        Ok(_) => Some(fd),
        Err(e) => {
            eprintln!(
                "can't watch {}: {e}; sessions are checked on requests only",
                sessions::DIR
            );
            None
        }
    }
}

fn drain(fd: &OwnedFd) {
    let mut buf = [0u8; 4096];
    while matches!(rustix::io::read(fd, &mut buf), Ok(n) if n > 0) {}
}

impl Helper {
    fn accept(&mut self, listener: &UnixListener, build: &str) {
        loop {
            let mut stream = match listener.accept() {
                Ok((s, _)) => s,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return,
                Err(e) => {
                    eprintln!("accept: {e}");
                    return;
                }
            };
            if self.clients.len() >= MAX_CLIENTS {
                eprintln!("{MAX_CLIENTS} connections already: one refused");
                continue;
            }
            let uid = match rustix::net::sockopt::socket_peercred(&stream) {
                Ok(c) => c.uid.as_raw(),
                Err(e) => {
                    eprintln!("a connection without credentials: {e}");
                    continue;
                }
            };
            if stream.set_nonblocking(true).is_err()
                || stream.write_all(proto::hello(build).as_bytes()).is_err()
            {
                continue;
            }
            let id = self.next;
            self.next += 1;
            self.clients.insert(
                id,
                Client {
                    stream,
                    uid,
                    input: Vec::new(),
                    hidden: BTreeSet::new(),
                },
            );
        }
    }

    /// Reads what a client sent and answers each complete request.
    fn read(&mut self, id: u64) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let mut buf = [0u8; 4096];
        loop {
            match c.stream.read(&mut buf) {
                Ok(0) => return self.close(id),
                Ok(n) => c.input.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return self.close(id),
            }
            if c.input.len() > MAX_INPUT {
                return self.close(id);
            }
        }
        loop {
            let Some(c) = self.clients.get_mut(&id) else {
                return;
            };
            let Some(header) = c.input.first_chunk::<4>() else {
                return;
            };
            let Ok(len) = proto::frame_len(*header) else {
                return self.close(id);
            };
            if c.input.len() < 4 + len {
                return;
            }
            let frame: Vec<u8> = c.input.drain(..4 + len).skip(4).collect();
            let (answer, file) = match String::from_utf8(frame) {
                Ok(text) => self.handle(id, &text),
                Err(_) => (Answer::Error("not UTF-8".into()), None),
            };
            if self.send(id, &answer, file).is_err() {
                return self.close(id);
            }
        }
    }

    fn handle(&mut self, id: u64, text: &str) -> (Answer, Option<OwnedFd>) {
        let request = match Request::parse(text) {
            Ok(r) => r,
            Err(e) => return (Answer::Error(e), None),
        };
        match self.serve_request(id, request) {
            Ok(done) => done,
            Err(e) => (Answer::Error(e), None),
        }
    }

    fn serve_request(
        &mut self,
        id: u64,
        request: Request,
    ) -> Result<(Answer, Option<OwnedFd>), String> {
        let uid = self.clients[&id].uid;
        let active = || {
            if sessions::active_local(uid) {
                Ok(())
            } else {
                Err("only the user of the active local session may hide controllers".to_owned())
            }
        };
        match request {
            Request::Hide(path) => {
                active()?;
                let pad = sysfs::check(&path)?;
                let new = self.hidden_mut(id).insert(pad.ty);
                if let Err(e) = self.apply() {
                    if new {
                        self.hidden_mut(id).remove(&pad.ty);
                    }
                    let _ = self.apply();
                    return Err(e);
                }
                Ok((Answer::Hidden(pad.ty), None))
            }
            Request::Open(path) => {
                active()?;
                let pad = sysfs::check(&path)?;
                if !self.clients[&id].hidden.contains(&pad.ty) {
                    return Err(format!("{} isn't hidden by this connection", pad.ty));
                }
                Ok((Answer::Ok, Some(open(&pad)?)))
            }
            // From the user who hid it, active or not (`SPEC.md` §6.3): hides belong to the
            // connection.
            Request::Restore(ty) => {
                if !self.hidden_mut(id).remove(&ty) {
                    return Err(format!("{ty} isn't hidden by this connection"));
                }
                self.apply().map(|()| (Answer::Ok, None))
            }
            Request::RestoreAll => {
                self.hidden_mut(id).clear();
                self.apply().map(|()| (Answer::Ok, None))
            }
        }
    }

    fn hidden_mut(&mut self, id: u64) -> &mut BTreeSet<PadType> {
        &mut self
            .clients
            .get_mut(&id)
            .expect("a connected client")
            .hidden
    }

    fn send(&mut self, id: u64, answer: &Answer, file: Option<OwnedFd>) -> io::Result<()> {
        let c = &mut self.clients.get_mut(&id).expect("a connected client");
        let bytes = proto::frame(&answer.encode());
        let Some(file) = file else {
            return c.stream.write_all(&bytes);
        };
        let fds = [file.as_fd()];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        control.push(SendAncillaryMessage::ScmRights(&fds));
        let sent = rustix::net::sendmsg(
            &c.stream,
            &[IoSlice::new(&bytes)],
            &mut control,
            SendFlags::NOSIGNAL,
        )?;
        // The helper's own copy closes here (`file` dropped): a grab lasts as long as any
        // process holds the open file (`SPEC.md` §6.3).
        if sent == bytes.len() {
            Ok(())
        } else {
            Err(io::ErrorKind::WriteZero.into())
        }
    }

    /// A connection closed (the service exited, crashed or was killed): its hides are restored.
    fn close(&mut self, id: u64) {
        if let Some(c) = self.clients.remove(&id)
            && !c.hidden.is_empty()
        {
            eprintln!("a connection closed: restoring what it hid");
            if let Err(e) = self.apply() {
                eprintln!("{e}");
            }
        }
    }

    /// A session file changed: notes when users with hides stop (or start again) being the
    /// active local session.
    fn sessions_changed(&mut self) {
        let uids: BTreeSet<u32> = self
            .clients
            .values()
            .filter(|c| !c.hidden.is_empty())
            .map(|c| c.uid)
            .collect();
        self.inactive.retain(|uid, _| uids.contains(uid));
        for uid in uids {
            if sessions::active_local(uid) {
                self.inactive.remove(&uid);
            } else {
                self.inactive.entry(uid).or_insert_with(Instant::now);
            }
        }
    }

    /// When the next user's grace ends.
    fn next_deadline(&self) -> Option<Instant> {
        self.inactive.values().map(|t| *t + INACTIVE_GRACE).min()
    }

    /// Restores every hide of a user whose session has been inactive for [`INACTIVE_GRACE`].
    fn expire_sessions(&mut self) {
        let expired: Vec<u32> = self
            .inactive
            .iter()
            .filter(|(_, since)| since.elapsed() >= INACTIVE_GRACE)
            .map(|(uid, _)| *uid)
            .collect();
        if expired.is_empty() {
            return;
        }
        for uid in expired {
            self.inactive.remove(&uid);
            if sessions::active_local(uid) {
                continue;
            }
            eprintln!("uid {uid}: no active local session: restoring what it hid");
            for c in self.clients.values_mut().filter(|c| c.uid == uid) {
                c.hidden.clear();
            }
        }
        if let Err(e) = self.apply() {
            eprintln!("{e}");
        }
    }

    /// Makes the rule files match the types every connection hid, then announces the nodes of
    /// the types added or removed.
    fn apply(&mut self) -> Result<(), String> {
        let want: BTreeSet<PadType> = self
            .clients
            .values()
            .flat_map(|c| c.hidden.iter().copied())
            .collect();
        if want == self.applied {
            return Ok(());
        }
        rules::write(&want)?;
        let added: Vec<PadType> = want.difference(&self.applied).copied().collect();
        let removed: Vec<PadType> = self.applied.difference(&want).copied().collect();
        self.applied = want;
        let hidden: Vec<sysfs::Node> = added.iter().flat_map(|t| sysfs::nodes_of(*t)).collect();
        let mut nodes: Vec<sysfs::Node> =
            removed.iter().flat_map(|t| sysfs::nodes_of(*t)).collect();
        nodes.extend(hidden.iter().cloned());
        for t in &added {
            eprintln!("hiding {t}");
        }
        for t in &removed {
            eprintln!("restoring {t}");
        }
        let result = udev::apply(&nodes);
        udev::drop_acls(&hidden);
        result
    }
}

/// Opens a checked pad's joystick event node, and checks that the open file is that node.
fn open(pad: &sysfs::Pad) -> Result<OwnedFd, String> {
    use rustix::fs::{FileType, Mode, OFlags};
    let flags =
        OFlags::RDWR | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NOCTTY;
    let fd = rustix::fs::open(&pad.devnode, flags, Mode::empty())
        .map_err(|e| format!("{}: {e}", pad.devnode.display()))?;
    let st = rustix::fs::fstat(&fd).map_err(|e| format!("{}: {e}", pad.devnode.display()))?;
    if FileType::from_raw_mode(st.st_mode) != FileType::CharacterDevice
        || st.st_rdev != rustix::fs::makedev(pad.dev.0, pad.dev.1)
    {
        return Err(format!("{}: not the pad's node", pad.devnode.display()));
    }
    Ok(fd)
}
