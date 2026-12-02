//! Service <-> helper messages and the helper's fixed hello (ADR 0001, ADR 0021, `SPEC.md` §6.3).
//!
//! No dependencies, so the helper stays small enough to review in full (ADR 0013). This is the
//! only place that parses request strings: everything the helper acts on comes through
//! [`Request::parse`], and the helper then checks the path against sysfs itself.
//!
//! On connect the helper sends the hello line ([`hello`]); after it, each message is a frame:
//! a 4-byte little-endian length, then that many bytes of UTF-8 text ([`frame`]).

use std::fmt;

/// The helper protocol version (ADR 0020): bumped only when the messages change.
pub const PROTOCOL: u32 = 1;

/// The helper's socket (its systemd socket unit, ADR 0021).
pub const SOCKET: &str = "/run/input-configurator-helper.sock";

/// The hello line's maximum length, newline included. Its shape never changes.
pub const MAX_HELLO: usize = 128;

/// A frame's maximum length, without its 4-byte header.
pub const MAX_FRAME: usize = 4096;

/// A sysfs path's maximum length.
const MAX_PATH: usize = 1024;

const HELLO_WORD: &str = "ICFG-HELPER";

/// The hello line: `ICFG-HELPER <protocol> <build>\n`. `build` is a hash of the helper's own
/// source, for diagnostics; it must be one word.
pub fn hello(build: &str) -> String {
    format!("{HELLO_WORD} {PROTOCOL} {build}\n")
}

/// The protocol version and build of a hello line (without its newline), or `None` if it isn't
/// one.
pub fn parse_hello(line: &str) -> Option<(u32, &str)> {
    let mut words = line.split(' ');
    if words.next()? != HELLO_WORD {
        return None;
    }
    let protocol = words.next()?;
    if protocol.is_empty() || !protocol.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let build = words.next()?;
    if words.next().is_some() || !build.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some((protocol.parse().ok()?, build))
}

/// A frame holding `text`. Text longer than [`MAX_FRAME`] is cut (only an error message can be
/// that long).
pub fn frame(text: &str) -> Vec<u8> {
    let mut end = text.len().min(MAX_FRAME);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let text = &text.as_bytes()[..end];
    let mut out = Vec::with_capacity(4 + text.len());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(text);
    out
}

/// The length a frame header announces, if it isn't over [`MAX_FRAME`].
pub fn frame_len(header: [u8; 4]) -> Result<usize, String> {
    let len = u32::from_le_bytes(header) as usize;
    if len > MAX_FRAME {
        return Err(format!("a frame of {len} bytes (at most {MAX_FRAME})"));
    }
    Ok(len)
}

/// A pad type as the helper reads it from sysfs: its vendor and product ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PadType {
    pub vid: u16,
    pub pid: u16,
}

impl PadType {
    /// Two ids of exactly 4 lowercase hex digits each, as sysfs writes them.
    pub fn parse(vid: &str, pid: &str) -> Result<PadType, String> {
        Ok(PadType {
            vid: hex4(vid)?,
            pid: hex4(pid)?,
        })
    }
}

/// `045e 02ea`: the form used in messages.
impl fmt::Display for PadType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04x} {:04x}", self.vid, self.pid)
    }
}

/// Exactly 4 lowercase hex digits.
pub fn hex4(s: &str) -> Result<u16, String> {
    if s.len() == 4
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        u16::from_str_radix(s, 16).map_err(|e| e.to_string())
    } else {
        Err(format!(
            "not an id of 4 lowercase hex digits: {}",
            printable(s)
        ))
    }
}

/// A sysfs device path that passed the syntax checks: under `/sys/devices/`, only the
/// characters sysfs device names use (letters, digits and `/:._-+@!`), no empty, `.` or `..`
/// component, no trailing slash. The helper
/// still checks it against sysfs (that it's a real input device, with no symlink on the way).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SysPath(String);

impl SysPath {
    pub fn new(path: &str) -> Result<SysPath, String> {
        let bad = || format!("not a sysfs device path: {}", printable(path));
        let rest = path.strip_prefix("/sys/devices/").ok_or_else(bad)?;
        let allowed = |b: u8| b.is_ascii_alphanumeric() || b"/:._-+@!".contains(&b);
        if path.len() > MAX_PATH || !path.bytes().all(allowed) {
            return Err(bad());
        }
        if rest
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..")
        {
            return Err(bad());
        }
        Ok(SysPath(path.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SysPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A request from the service, answered in order (ADR 0021).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Hide the type of the pad at this input device (`inputN`); answered with the type read.
    Hide(SysPath),
    /// Hand over this pad's open joystick event node; its type must be one this connection hid.
    Open(SysPath),
    /// Restore a type this connection hid, as `hide` answered it.
    Restore(PadType),
    /// Restore every type this connection hid.
    RestoreAll,
}

impl Request {
    pub fn parse(text: &str) -> Result<Request, String> {
        let words: Vec<&str> = text.split(' ').collect();
        match words.as_slice() {
            ["hide", path] => Ok(Request::Hide(SysPath::new(path)?)),
            ["open", path] => Ok(Request::Open(SysPath::new(path)?)),
            ["restore", vid, pid] => Ok(Request::Restore(PadType::parse(vid, pid)?)),
            ["restore-all"] => Ok(Request::RestoreAll),
            _ => Err(format!("not a request: {}", printable(text))),
        }
    }

    pub fn encode(&self) -> String {
        match self {
            Request::Hide(p) => format!("hide {p}"),
            Request::Open(p) => format!("open {p}"),
            Request::Restore(t) => format!("restore {t}"),
            Request::RestoreAll => "restore-all".to_owned(),
        }
    }
}

/// The helper's answer to one request. `open`'s `Ok` carries the open file alongside
/// (`SCM_RIGHTS`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Ok,
    /// `hide`'s answer: the type as the helper read it.
    Hidden(PadType),
    /// For the service's log.
    Error(String),
}

impl Answer {
    pub fn parse(text: &str) -> Result<Answer, String> {
        if text == "ok" {
            return Ok(Answer::Ok);
        }
        if let Some(message) = text.strip_prefix("error ") {
            return Ok(Answer::Error(printable(message)));
        }
        match text.split(' ').collect::<Vec<_>>().as_slice() {
            ["ok", vid, pid] => Ok(Answer::Hidden(PadType::parse(vid, pid)?)),
            _ => Err(format!("not an answer: {}", printable(text))),
        }
    }

    pub fn encode(&self) -> String {
        match self {
            Answer::Ok => "ok".to_owned(),
            Answer::Hidden(t) => format!("ok {t}"),
            Answer::Error(m) => format!("error {}", printable(m)),
        }
    }
}

/// `s` with every control character replaced and cut to 200 characters, for logs.
pub fn printable(s: &str) -> String {
    s.chars()
        .take(200)
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAD: &str = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-7/1-7:1.0/input/input23";

    #[test]
    fn hello_round_trip() {
        let h = hello("0123abcd");
        assert_eq!(h, "ICFG-HELPER 1 0123abcd\n");
        assert!(h.len() <= MAX_HELLO);
        assert_eq!(parse_hello(h.trim_end()), Some((1, "0123abcd")));
        for bad in [
            "",
            "ICFG-HELPER",
            "ICFG-HELPER 1",
            "ICFG-HELPER x abc",
            "ICFG-HELPER -1 abc",
            "ICFG-HELPER 1 abc extra",
            "ICFG-HELPER 1 a/b",
            "OTHER 1 abc",
            "ICFG-HELPER 99999999999 abc",
        ] {
            assert_eq!(parse_hello(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn frames() {
        let f = frame("ok");
        assert_eq!(f, [2, 0, 0, 0, b'o', b'k']);
        assert_eq!(frame_len([2, 0, 0, 0]), Ok(2));
        assert_eq!(frame_len(4096u32.to_le_bytes()), Ok(4096));
        assert!(frame_len(4097u32.to_le_bytes()).is_err());
        assert!(frame_len([0xff; 4]).is_err());
        // Cut at a character boundary.
        let long = "é".repeat(3000);
        let f = frame(&long);
        assert_eq!(f.len(), 4 + 4096);
        assert!(std::str::from_utf8(&f[4..]).is_ok());
    }

    #[test]
    fn requests_round_trip() {
        let path = SysPath::new(PAD).unwrap();
        let t = PadType {
            vid: 0x045e,
            pid: 0x02ea,
        };
        for r in [
            Request::Hide(path.clone()),
            Request::Open(path),
            Request::Restore(t),
            Request::RestoreAll,
        ] {
            assert_eq!(Request::parse(&r.encode()), Ok(r));
        }
        assert_eq!(Request::Restore(t).encode(), "restore 045e 02ea");
    }

    #[test]
    fn hostile_paths_are_refused() {
        for bad in [
            "",
            "/sys/devices",
            "/sys/devices/",
            "/sys/class/input/event3",
            "/dev/input/event3",
            "/sys/devices/../../etc/passwd",
            "/sys/devices/pci0000:00/../../../etc",
            "/sys/devices/a/./b",
            "/sys/devices/a//b",
            "/sys/devices/a/",
            "/sys/devices/a b",
            "/sys/devices/a\nb",
            "/sys/devices/a\tb",
            "/sys/devices/a\"b",
            "/sys/devices/a\\b",
            "/sys/devices/a,RUN+=x",
            "/sys/devices/a$b",
            "/sys/devices/é",
            "sys/devices/a",
        ] {
            assert!(SysPath::new(bad).is_err(), "{bad:?}");
        }
        assert!(SysPath::new(&format!("/sys/devices/{}", "a".repeat(1100))).is_err());
        assert!(SysPath::new(PAD).is_ok());
        assert!(SysPath::new("/sys/devices/virtual/input/input7").is_ok());
    }

    #[test]
    fn hostile_requests_are_refused() {
        for bad in [
            "",
            "hide",
            "hide  /sys/devices/a",
            "hide /sys/devices/a extra",
            "HIDE /sys/devices/a",
            "open",
            "restore 045e",
            "restore 045E 02EA",
            "restore 45e 2ea",
            "restore 0x45 02ea",
            "restore 045e 02ea extra",
            "restore 045g 02ea",
            "restore-all now",
            "restore\n045e 02ea",
            "shutdown",
        ] {
            assert!(Request::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn answers() {
        let t = PadType {
            vid: 0x045e,
            pid: 0x02ea,
        };
        for a in [
            Answer::Ok,
            Answer::Hidden(t),
            Answer::Error("no such pad".into()),
        ] {
            assert_eq!(Answer::parse(&a.encode()), Ok(a));
        }
        assert_eq!(
            Answer::Error("a\nb".into()).encode(),
            "error a?b",
            "control characters never reach a log line"
        );
        for bad in ["", "OK", "ok 045e", "ok 045e 02ea x", "yes"] {
            assert!(Answer::parse(bad).is_err(), "{bad:?}");
        }
    }
}
