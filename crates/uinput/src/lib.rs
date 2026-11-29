//! uinput devices: create one with any capability set (LEDs included, which the `evdev` crate's
//! builder can't declare), write events to it, read back what the desktop sends it (LED changes).
//!
//! Used by the service (virtual devices, `SPEC.md` §5.2 Virtual devices) and the test simulator
//! (ADR 0012). The device is destroyed when the value is dropped.

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

/// Event types (`EV_*`), as the kernel numbers them.
pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;
pub const EV_ABS: u16 = 0x03;
pub const EV_MSC: u16 = 0x04;
pub const EV_SW: u16 = 0x05;
pub const EV_LED: u16 = 0x11;
pub const SYN_REPORT: u16 = 0;

/// One absolute axis: its code and `input_absinfo`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Axis {
    pub code: u16,
    pub value: i32,
    pub min: i32,
    pub max: i32,
    pub fuzz: i32,
    pub flat: i32,
    pub resolution: i32,
}

/// Everything uinput fixes when the device is created.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spec {
    pub name: String,
    pub bus: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
    /// `phys`, which the service uses to recognise its own and simulated devices (ADR 0005, 0012).
    pub phys: String,
    pub keys: Vec<u16>,
    pub rel: Vec<u16>,
    pub abs: Vec<Axis>,
    pub msc: Vec<u16>,
    pub leds: Vec<u16>,
    pub switches: Vec<u16>,
    /// Input properties (`INPUT_PROP_*`).
    pub props: Vec<u16>,
}

/// An input event as written to or read from the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub ty: u16,
    pub code: u16,
    pub value: i32,
}

impl Event {
    pub const fn new(ty: u16, code: u16, value: i32) -> Event {
        Event { ty, code, value }
    }

    pub const fn syn() -> Event {
        Event::new(EV_SYN, SYN_REPORT, 0)
    }
}

/// A live uinput device. Dropping it destroys the device.
#[derive(Debug)]
pub struct Device {
    file: File,
    sysname: String,
}

// ioctl numbers from linux/uinput.h, checked against the C header (x86_64).
const UI_DEV_CREATE: u32 = 0x5501;
const UI_DEV_DESTROY: u32 = 0x5502;
const UI_DEV_SETUP: u32 = 0x405c_5503;
const UI_ABS_SETUP: u32 = 0x401c_5504;
const UI_SET_EVBIT: u32 = 0x4004_5564;
const UI_SET_KEYBIT: u32 = 0x4004_5565;
const UI_SET_RELBIT: u32 = 0x4004_5566;
const UI_SET_ABSBIT: u32 = 0x4004_5567;
const UI_SET_MSCBIT: u32 = 0x4004_5568;
const UI_SET_LEDBIT: u32 = 0x4004_5569;
const UI_SET_PHYS: u32 = 0x4008_556c;
const UI_SET_SWBIT: u32 = 0x4004_556d;
const UI_SET_PROPBIT: u32 = 0x4004_556e;
const fn ui_get_sysname(len: usize) -> u32 {
    0x8000_552c | ((len as u32) << 16)
}

/// The ioctl request type is `c_ulong` with glibc and `c_int` with musl; the bits are the same.
fn req(n: u32) -> libc::Ioctl {
    n as libc::Ioctl
}

const NAME_SIZE: usize = 80;

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; NAME_SIZE],
    ff_effects_max: u32,
}

#[repr(C)]
struct AbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[repr(C)]
struct UinputAbsSetup {
    code: u16,
    absinfo: AbsInfo,
}

#[repr(C)]
struct RawEvent {
    time: libc::timeval,
    ty: u16,
    code: u16,
    value: i32,
}

const EVENT_SIZE: usize = std::mem::size_of::<RawEvent>();

fn check(ret: libc::c_int) -> io::Result<()> {
    if ret < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

impl Device {
    /// Creates the device. Needs write access to `/dev/uinput`.
    pub fn create(spec: &Spec) -> io::Result<Device> {
        if spec.name.len() >= NAME_SIZE {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "name too long"));
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open("/dev/uinput")?;
        let fd = file.as_raw_fd();
        let set_int = |request, value: u16| {
            // SAFETY: an int-valued uinput ioctl on a file we own.
            check(unsafe { libc::ioctl(fd, req(request), libc::c_int::from(value)) })
        };

        for (ty, bit, codes) in [
            (EV_KEY, UI_SET_KEYBIT, &spec.keys),
            (EV_REL, UI_SET_RELBIT, &spec.rel),
            (EV_MSC, UI_SET_MSCBIT, &spec.msc),
            (EV_LED, UI_SET_LEDBIT, &spec.leds),
            (EV_SW, UI_SET_SWBIT, &spec.switches),
        ] {
            if !codes.is_empty() {
                set_int(UI_SET_EVBIT, ty)?;
                for &c in codes {
                    set_int(bit, c)?;
                }
            }
        }
        for &p in &spec.props {
            set_int(UI_SET_PROPBIT, p)?;
        }
        if !spec.abs.is_empty() {
            set_int(UI_SET_EVBIT, EV_ABS)?;
            for a in &spec.abs {
                set_int(UI_SET_ABSBIT, a.code)?;
                let setup = UinputAbsSetup {
                    code: a.code,
                    absinfo: AbsInfo {
                        value: a.value,
                        minimum: a.min,
                        maximum: a.max,
                        fuzz: a.fuzz,
                        flat: a.flat,
                        resolution: a.resolution,
                    },
                };
                // SAFETY: UI_ABS_SETUP reads one `uinput_abs_setup`, which `setup` is.
                check(unsafe {
                    libc::ioctl(fd, req(UI_ABS_SETUP), &setup as *const UinputAbsSetup)
                })?;
            }
        }
        if !spec.phys.is_empty() {
            let phys = CString::new(spec.phys.as_str())
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "phys contains NUL"))?;
            // SAFETY: UI_SET_PHYS reads a NUL-terminated string, which `phys` is; the kernel
            // copies it before returning.
            check(unsafe { libc::ioctl(fd, req(UI_SET_PHYS), phys.as_ptr()) })?;
        }

        let mut setup = UinputSetup {
            id: InputId {
                bustype: spec.bus,
                vendor: spec.vendor,
                product: spec.product,
                version: spec.version,
            },
            name: [0; NAME_SIZE],
            ff_effects_max: 0,
        };
        setup.name[..spec.name.len()].copy_from_slice(spec.name.as_bytes());
        // SAFETY: UI_DEV_SETUP reads one `uinput_setup`, which `setup` is.
        check(unsafe { libc::ioctl(fd, req(UI_DEV_SETUP), &setup as *const UinputSetup) })?;
        // SAFETY: argument-less ioctl on a file we own.
        check(unsafe { libc::ioctl(fd, req(UI_DEV_CREATE)) })?;

        let mut buf = [0u8; 64];
        // SAFETY: UI_GET_SYSNAME writes at most `buf.len()` bytes into `buf`.
        check(unsafe { libc::ioctl(fd, req(ui_get_sysname(buf.len())), buf.as_mut_ptr()) })?;
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let sysname = String::from_utf8_lossy(&buf[..end]).into_owned();
        Ok(Device { file, sysname })
    }

    /// `inputN`: the device's name in sysfs.
    pub fn sysname(&self) -> &str {
        &self.sysname
    }

    /// The `N` of `inputN`.
    pub fn input_number(&self) -> Option<u32> {
        self.sysname.strip_prefix("input")?.parse().ok()
    }

    pub fn syspath(&self) -> PathBuf {
        PathBuf::from("/sys/devices/virtual/input").join(&self.sysname)
    }

    /// Writes events as they are; add `Event::syn()` to end a report.
    pub fn write(&mut self, events: &[Event]) -> io::Result<()> {
        let mut bytes = Vec::with_capacity(events.len() * EVENT_SIZE);
        for e in events {
            let raw = RawEvent {
                time: libc::timeval {
                    tv_sec: 0,
                    tv_usec: 0,
                },
                ty: e.ty,
                code: e.code,
                value: e.value,
            };
            // SAFETY: RawEvent is plain old data of exactly EVENT_SIZE bytes.
            let slice = unsafe {
                std::slice::from_raw_parts(&raw as *const RawEvent as *const u8, EVENT_SIZE)
            };
            bytes.extend_from_slice(slice);
        }
        self.file.write_all(&bytes)
    }

    /// A second handle on the device's file, for a thread that waits for what the desktop
    /// sends (LED changes) while this one writes. Closing it doesn't destroy the device;
    /// dropping the [`Device`] does, and the handle then reads an error.
    pub fn reader(&self) -> io::Result<File> {
        self.file.try_clone()
    }

    /// Events the desktop sent to the device (LED changes…), without waiting.
    pub fn read_pending(&mut self) -> io::Result<Vec<Event>> {
        let mut out = Vec::new();
        let mut buf = [0u8; EVENT_SIZE * 16];
        loop {
            match self.file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    for chunk in buf[..n].as_chunks::<EVENT_SIZE>().0 {
                        let ty = u16::from_ne_bytes([chunk[16], chunk[17]]);
                        let code = u16::from_ne_bytes([chunk[18], chunk[19]]);
                        let value =
                            i32::from_ne_bytes([chunk[20], chunk[21], chunk[22], chunk[23]]);
                        out.push(Event { ty, code, value });
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: argument-less ioctl on a file we own. Closing the file would destroy the
        // device too; doing it explicitly makes the order clear.
        unsafe { libc::ioctl(self.file.as_raw_fd(), req(UI_DEV_DESTROY)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_sizes_match_the_kernel() {
        // Checked against linux/uinput.h with a C compiler on x86_64.
        assert_eq!(std::mem::size_of::<UinputSetup>(), 92);
        assert_eq!(std::mem::size_of::<UinputAbsSetup>(), 28);
        assert_eq!(EVENT_SIZE, 24);
        assert_eq!(ui_get_sysname(64), 0x8040_552c);
    }
}
