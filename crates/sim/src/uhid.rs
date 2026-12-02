//! uhid: HID devices made in user space, for the vendor protocols on hidraw (ADR 0012). Each
//! one gets a hidraw node, through which the service talks to it as to the real device; the
//! simulator's fake firmware answers. `/dev/uhid` is root-only; the test VMs' layer 2 rule gives
//! the test user access to it.
//!
//! Layouts from `linux/uhid.h`, checked with a C compiler on x86_64.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;

const EVENT_SIZE: usize = 4380;
const DATA_MAX: usize = 4096;

const UHID_DESTROY: u32 = 1;
const UHID_OUTPUT: u32 = 6;
const UHID_GET_REPORT: u32 = 9;
const UHID_GET_REPORT_REPLY: u32 = 10;
const UHID_CREATE2: u32 = 11;
const UHID_INPUT2: u32 = 12;
const UHID_SET_REPORT: u32 = 13;
const UHID_SET_REPORT_REPLY: u32 = 14;

/// `rtype` values.
pub const FEATURE_REPORT: u8 = 0;
pub const OUTPUT_REPORT: u8 = 1;

/// What the HID device asks of its firmware.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// An output report (a hidraw `write`), report number first when the device numbers them.
    Output { rtype: u8, data: Vec<u8> },
    /// A get-report request (e.g. `HIDIOCGFEATURE`): must be answered with [`Uhid::reply_get`].
    Get { id: u32, rnum: u8, rtype: u8 },
    /// A set-report request (e.g. `HIDIOCSFEATURE`): must be answered with [`Uhid::reply_set`],
    /// or the kernel gives up after 5 s. `data` starts with the report number.
    Set {
        id: u32,
        rnum: u8,
        rtype: u8,
        data: Vec<u8>,
    },
}

/// What the HID device is created with.
#[derive(Clone, Debug)]
pub struct Spec {
    pub name: String,
    pub phys: String,
    pub bus: u16,
    pub vendor: u32,
    pub product: u32,
    pub version: u32,
    pub descriptor: Vec<u8>,
}

/// A live uhid device; destroyed when dropped.
#[derive(Debug)]
pub struct Uhid {
    file: File,
}

fn put(buf: &mut [u8], at: usize, bytes: &[u8]) {
    buf[at..at + bytes.len()].copy_from_slice(bytes);
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_ne_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

impl Uhid {
    pub fn create(spec: &Spec) -> io::Result<Uhid> {
        if spec.name.len() >= 128 || spec.phys.len() >= 64 || spec.descriptor.len() > DATA_MAX {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "too long"));
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_CLOEXEC)
            .open("/dev/uhid")?;
        let mut ev = vec![0u8; EVENT_SIZE];
        put(&mut ev, 0, &UHID_CREATE2.to_ne_bytes());
        let req = 4;
        put(&mut ev, req, spec.name.as_bytes());
        put(&mut ev, req + 128, spec.phys.as_bytes());
        put(
            &mut ev,
            req + 256,
            &(spec.descriptor.len() as u16).to_ne_bytes(),
        );
        put(&mut ev, req + 258, &spec.bus.to_ne_bytes());
        put(&mut ev, req + 260, &spec.vendor.to_ne_bytes());
        put(&mut ev, req + 264, &spec.product.to_ne_bytes());
        put(&mut ev, req + 268, &spec.version.to_ne_bytes());
        put(&mut ev, req + 276, &spec.descriptor);
        let uhid = Uhid { file };
        uhid.send(&ev)?;
        Ok(uhid)
    }

    fn send(&self, ev: &[u8]) -> io::Result<()> {
        (&self.file).write_all(ev)
    }

    /// Sends an input report (report number first when the device numbers them).
    pub fn input(&self, data: &[u8]) -> io::Result<()> {
        let mut ev = vec![0u8; EVENT_SIZE];
        put(&mut ev, 0, &UHID_INPUT2.to_ne_bytes());
        put(&mut ev, 4, &(data.len() as u16).to_ne_bytes());
        put(&mut ev, 6, data);
        self.send(&ev)
    }

    pub fn reply_get(&self, id: u32, err: u16, data: &[u8]) -> io::Result<()> {
        let mut ev = vec![0u8; EVENT_SIZE];
        put(&mut ev, 0, &UHID_GET_REPORT_REPLY.to_ne_bytes());
        put(&mut ev, 4, &id.to_ne_bytes());
        put(&mut ev, 8, &err.to_ne_bytes());
        put(&mut ev, 10, &(data.len() as u16).to_ne_bytes());
        put(&mut ev, 12, data);
        self.send(&ev)
    }

    pub fn reply_set(&self, id: u32, err: u16) -> io::Result<()> {
        let mut ev = vec![0u8; EVENT_SIZE];
        put(&mut ev, 0, &UHID_SET_REPORT_REPLY.to_ne_bytes());
        put(&mut ev, 4, &id.to_ne_bytes());
        put(&mut ev, 8, &err.to_ne_bytes());
        self.send(&ev)
    }

    /// The next request, waiting at most `timeout`. Other events (start, open…) are skipped.
    pub fn next(&self, timeout: Duration) -> io::Result<Option<Request>> {
        let mut pfd = libc::pollfd {
            fd: self.file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one pollfd, owned here.
        let n = unsafe { libc::poll(&mut pfd, 1, timeout.as_millis() as libc::c_int) };
        if n <= 0 {
            return Ok(None);
        }
        let mut ev = vec![0u8; EVENT_SIZE];
        let len = (&self.file).read(&mut ev)?;
        Ok(parse(&ev[..len]))
    }
}

fn parse(ev: &[u8]) -> Option<Request> {
    if ev.len() < 4 {
        return None;
    }
    let u = &ev[4..];
    match u32_at(ev, 0) {
        UHID_OUTPUT if u.len() >= DATA_MAX + 3 => {
            let size = (u16_at(u, DATA_MAX) as usize).min(DATA_MAX);
            Some(Request::Output {
                rtype: u[DATA_MAX + 2],
                data: u[..size].to_vec(),
            })
        }
        UHID_GET_REPORT if u.len() >= 6 => Some(Request::Get {
            id: u32_at(u, 0),
            rnum: u[4],
            rtype: u[5],
        }),
        UHID_SET_REPORT if u.len() >= 8 => {
            let size = (u16_at(u, 6) as usize).min(u.len() - 8);
            Some(Request::Set {
                id: u32_at(u, 0),
                rnum: u[4],
                rtype: u[5],
                data: u[8..8 + size].to_vec(),
            })
        }
        _ => None,
    }
}

impl Drop for Uhid {
    fn drop(&mut self) {
        let mut ev = vec![0u8; EVENT_SIZE];
        put(&mut ev, 0, &UHID_DESTROY.to_ne_bytes());
        // Closing the file destroys the device too; this makes the order clear.
        let _ = self.send(&ev);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_parsed() {
        let mut ev = vec![0u8; EVENT_SIZE];
        put(&mut ev, 0, &UHID_SET_REPORT.to_ne_bytes());
        put(&mut ev, 4, &7u32.to_ne_bytes());
        ev[8] = 0;
        ev[9] = FEATURE_REPORT;
        put(&mut ev, 10, &3u16.to_ne_bytes());
        put(&mut ev, 12, &[0, 1, 2]);
        assert_eq!(
            parse(&ev),
            Some(Request::Set {
                id: 7,
                rnum: 0,
                rtype: FEATURE_REPORT,
                data: vec![0, 1, 2]
            })
        );
        let mut ev = vec![0u8; EVENT_SIZE];
        put(&mut ev, 0, &UHID_OUTPUT.to_ne_bytes());
        put(&mut ev, 4, &[0x11, 0xff]);
        put(&mut ev, 4 + DATA_MAX, &2u16.to_ne_bytes());
        ev[4 + DATA_MAX + 2] = OUTPUT_REPORT;
        assert_eq!(
            parse(&ev),
            Some(Request::Output {
                rtype: OUTPUT_REPORT,
                data: vec![0x11, 0xff]
            })
        );
    }
}
