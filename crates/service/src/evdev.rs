//! evdev nodes: open, read, grab, and the held-keys check (`SPEC.md` §5.2 Presses, releases and
//! grabs). One open file per node, shared by the reader (which reads it) and the engine thread
//! (which grabs it): a grab belongs to the open file, so both act on the same one.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// One `struct input_event` on 64-bit Linux: a timeval (16 bytes), type, code, value.
const EVENT_SIZE: usize = 24;
const KEY_MAX: usize = 0x2ff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawEvent {
    pub ty: u16,
    pub code: u16,
    pub value: i32,
    /// The kernel's timestamp, in µs of `CLOCK_MONOTONIC` (set by [`open`]).
    pub time_us: u64,
}

pub const EV_KEY: u16 = 1;
pub const EV_LED: u16 = 0x11;
pub const EV_REL: u16 = 2;

/// Opens a node non-blocking and close-on-exec (std's default), so no child keeps a grab alive
/// (`SPEC.md` §5.1 Safety).
pub fn open(path: &Path) -> io::Result<File> {
    // Writable when allowed, to set a keyboard's LEDs (`SPEC.md` §5.2 Virtual devices).
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .or_else(|_| {
            OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
                .open(path)
        })?;
    // Event timestamps on the monotonic clock, to measure the added latency (ADR 0016).
    let clock: libc::c_int = libc::CLOCK_MONOTONIC;
    // SAFETY: EVIOCSCLOCKID reads one int from the pointer; the fd is open.
    unsafe { libc::ioctl(file.as_raw_fd(), EVIOCSCLOCKID, &clock) };
    Ok(file)
}

/// `_IOW('E', 0xa0, int)`
const EVIOCSCLOCKID: libc::c_ulong = 0x4004_45a0;

/// `CLOCK_MONOTONIC` now, in µs: comparable with event timestamps.
pub fn now_us() -> u64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    t.tv_sec as u64 * 1_000_000 + t.tv_nsec as u64 / 1000
}

/// Writes one event and the end of its report to the node (a LED change).
pub fn write_event(mut file: &File, ty: u16, code: u16, value: i32) -> io::Result<()> {
    let mut buf = [0u8; EVENT_SIZE * 2];
    for (i, (ty, code, value)) in [(ty, code, value), (0, 0, 0)].into_iter().enumerate() {
        let e = &mut buf[i * EVENT_SIZE..(i + 1) * EVENT_SIZE];
        e[16..18].copy_from_slice(&ty.to_ne_bytes());
        e[18..20].copy_from_slice(&code.to_ne_bytes());
        e[20..24].copy_from_slice(&value.to_ne_bytes());
    }
    file.write_all(&buf)
}

/// Reads every event waiting on the node (none if nothing is waiting).
pub fn read_events(mut file: &File, out: &mut Vec<RawEvent>) -> io::Result<()> {
    let mut buf = [0u8; EVENT_SIZE * 64];
    loop {
        match file.read(&mut buf) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                for e in buf[..n].as_chunks::<EVENT_SIZE>().0 {
                    let sec = i64::from_ne_bytes(e[0..8].try_into().unwrap_or_default());
                    let usec = i64::from_ne_bytes(e[8..16].try_into().unwrap_or_default());
                    out.push(RawEvent {
                        ty: u16::from_ne_bytes([e[16], e[17]]),
                        code: u16::from_ne_bytes([e[18], e[19]]),
                        value: i32::from_ne_bytes([e[20], e[21], e[22], e[23]]),
                        time_us: (sec.max(0) as u64) * 1_000_000 + usec.max(0) as u64,
                    });
                }
                if n < buf.len() {
                    return Ok(());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// `_IOW('E', 0x90, int)`
const EVIOCGRAB: libc::c_ulong = 0x4004_4590;

/// Grabs (`on`) or releases the node: while grabbed, only this open file receives its events.
pub fn grab(file: &File, on: bool) -> io::Result<()> {
    // SAFETY: EVIOCGRAB takes an int by value; the fd is open for the call's duration.
    let r = unsafe { libc::ioctl(file.as_raw_fd(), EVIOCGRAB, libc::c_int::from(on)) };
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// `EVIOCGKEY(len)`: `_IOC(_IOC_READ, 'E', 0x18, len)`.
fn eviocgkey(len: usize) -> libc::c_ulong {
    (2 << 30) | ((len as libc::c_ulong) << 16) | (0x45 << 8) | 0x18
}

/// Whether any key or button is held on the node right now.
pub fn any_key_held(file: &File) -> io::Result<bool> {
    let mut bits = [0u8; KEY_MAX / 8 + 1];
    // SAFETY: the kernel writes at most `bits.len()` bytes into the buffer.
    let r = unsafe { libc::ioctl(file.as_raw_fd(), eviocgkey(bits.len()), bits.as_mut_ptr()) };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(bits.iter().any(|b| *b != 0))
}

/// The keys and buttons held on the node right now (after lost events, `SPEC.md` §5.2).
pub fn keys_held(file: &File) -> io::Result<Vec<u16>> {
    let mut bits = [0u8; KEY_MAX / 8 + 1];
    // SAFETY: the kernel writes at most `bits.len()` bytes into the buffer.
    let r = unsafe { libc::ioctl(file.as_raw_fd(), eviocgkey(bits.len()), bits.as_mut_ptr()) };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((0..=KEY_MAX as u16)
        .filter(|c| bits[usize::from(*c) / 8] & (1 << (c % 8)) != 0)
        .collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn ioctl_numbers_match_the_kernel_headers() {
        // From <linux/input.h> on x86_64: EVIOCGKEY(96) == 0x80604518.
        assert_eq!(super::eviocgkey(96), 0x8060_4518);
        assert_eq!(super::EVIOCGRAB, 0x4004_4590);
    }
}
