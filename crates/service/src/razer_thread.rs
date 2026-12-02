//! The Razer worker (ROADMAP M2 step 4b): DPI requests to the Naga, on a thread of their own.
//! A request is a blocking feature-report ioctl that the kernel gives up on only after 5 s when
//! the mouse stops answering (`spikes/README.md`), so nothing else ever waits on it: the engine
//! queues writes and moves on, and the emergency stop's 200 ms don't include them (`SPEC.md`
//! §5.2 Emergency stop and failures). `--restore-devices` and the next start write the mouse's
//! own DPI back anyway.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use ic_core::engine::DeviceId;

use crate::device_thread::Report;
use crate::devices::razer::{self, REPORT_LEN, Reply};

pub enum Command {
    /// A Naga's interface 0 hidraw node: its current DPI is read and reported.
    Add {
        device: DeviceId,
        file: File,
    },
    Remove(DeviceId),
    /// Write this DPI (volatile).
    Set {
        device: DeviceId,
        dpi: u32,
    },
    /// Answered once every command before it is done.
    Flush(Sender<()>),
}

#[derive(Clone)]
pub struct Handle {
    commands: Sender<Command>,
}

impl Handle {
    pub fn send(&self, c: Command) {
        let _ = self.commands.send(c);
    }

    /// Waits at most `limit` for the queued writes (a clean exit).
    pub fn flush(&self, limit: Duration) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.send(Command::Flush(tx));
        let _ = rx.recv_timeout(limit);
    }
}

struct Mouse {
    file: File,
    /// Stopped answering: skipped until replugged (a new device).
    stalled: bool,
}

pub fn spawn(reports: async_channel::Sender<Report>) -> io::Result<Handle> {
    let (tx, rx) = crossbeam_channel::unbounded();
    std::thread::Builder::new()
        .name("razer".into())
        .spawn(move || run(&rx, &reports))?;
    Ok(Handle { commands: tx })
}

fn run(commands: &Receiver<Command>, reports: &async_channel::Sender<Report>) {
    let mut mice: HashMap<DeviceId, Mouse> = HashMap::new();
    while let Ok(first) = commands.recv() {
        // Writes queued for one mouse: only the last one matters.
        let mut batch = vec![first];
        batch.extend(commands.try_iter());
        let mut writes: BTreeMap<DeviceId, u32> = BTreeMap::new();
        for c in batch {
            match c {
                Command::Set { device, dpi } => {
                    writes.insert(device, dpi);
                }
                other => {
                    write_all(&mut mice, &mut writes);
                    match other {
                        Command::Add { device, file } => {
                            let mut m = Mouse {
                                file,
                                stalled: false,
                            };
                            let current =
                                request(&mut m, &razer::get_dpi()).map(|r| razer::dpi_of(&r));
                            if current.is_none() {
                                tracing::warn!("mouse {device}: couldn't read its DPI");
                            }
                            let _ = reports.try_send(Report::Dpi { device, current });
                            mice.insert(device, m);
                        }
                        Command::Remove(device) => {
                            mice.remove(&device);
                        }
                        Command::Flush(done) => {
                            let _ = done.try_send(());
                        }
                        Command::Set { .. } => {}
                    }
                }
            }
        }
        write_all(&mut mice, &mut writes);
    }
}

fn write_all(mice: &mut HashMap<DeviceId, Mouse>, writes: &mut BTreeMap<DeviceId, u32>) {
    for (device, dpi) in std::mem::take(writes) {
        let Some(m) = mice.get_mut(&device) else {
            continue;
        };
        let Ok(value) = u16::try_from(dpi) else {
            continue;
        };
        if request(m, &razer::set_dpi(value)).is_some() {
            tracing::info!("mouse {device}: DPI {dpi}");
        }
    }
}

/// One request, retried while the mouse says it's busy. `None` when it failed; a request the
/// kernel gave up on marks the mouse stalled.
fn request(m: &mut Mouse, req: &[u8; REPORT_LEN]) -> Option<[u8; REPORT_LEN]> {
    if m.stalled {
        return None;
    }
    for _ in 0..5 {
        match transact(&m.file, req) {
            Ok(Reply::Ok(r)) => return Some(r),
            Ok(Reply::Busy) => std::thread::sleep(Duration::from_millis(10)),
            Ok(Reply::Failed(code)) => {
                tracing::warn!("Razer request failed (status {code:#04x})");
                return None;
            }
            Err(e) => {
                tracing::warn!(
                    "the mouse doesn't answer ({e}); no more DPI requests until it's replugged"
                );
                m.stalled = true;
                return None;
            }
        }
    }
    None
}

/// `_IOC(_IOC_READ | _IOC_WRITE, 'H', nr, len)`: HIDIOCSFEATURE (6), HIDIOCGFEATURE (7).
fn ioc(nr: u32, len: usize) -> libc::Ioctl {
    ((3 << 30) | ((len as u32) << 16) | (u32::from(b'H') << 8) | nr) as libc::Ioctl
}

/// Sends a request and reads its reply, 1 ms later (report number 0 first, as hidraw wants).
/// Also used by `--restore-devices`.
pub fn transact(file: &File, req: &[u8; REPORT_LEN]) -> io::Result<Reply> {
    let mut buf = [0u8; REPORT_LEN + 1];
    buf[1..].copy_from_slice(req);
    // SAFETY: HIDIOCSFEATURE reads `buf.len()` bytes from `buf`.
    if unsafe { libc::ioctl(file.as_raw_fd(), ioc(6, buf.len()), buf.as_ptr()) } < 0 {
        return Err(io::Error::last_os_error());
    }
    std::thread::sleep(Duration::from_millis(1));
    let mut reply = [0u8; REPORT_LEN + 1];
    // SAFETY: HIDIOCGFEATURE writes at most `reply.len()` bytes into `reply`.
    let n = unsafe { libc::ioctl(file.as_raw_fd(), ioc(7, reply.len()), reply.as_mut_ptr()) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(razer::check(req, &reply[1..]))
}
