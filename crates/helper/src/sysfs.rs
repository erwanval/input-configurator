//! What the helper reads about pads: sysfs and udev's database. A request only names a path;
//! everything the helper acts on (ids, nodes) is read and checked here (ADR 0021).

use std::fs;
use std::path::{Path, PathBuf};

use ic_helper_proto::{PadType, SysPath, hex4};

/// The test feature: simulated pads (virtual input devices with `phys` `ic-sim/…`) count as
/// physical (ADR 0012, 0021).
pub const SIMULATED: bool = cfg!(feature = "simulated-devices");

/// The major number of input nodes.
const INPUT_MAJOR: u32 = 13;

/// A checked pad: its type and its joystick event node.
#[derive(Debug)]
pub struct Pad {
    pub ty: PadType,
    /// `/dev/input/eventN`.
    pub devnode: PathBuf,
    /// The node's device number, for `fstat` after opening it.
    pub dev: (u32, u32),
}

/// A node a hide applies to: its sysfs folder (for announcing it) and its `/dev` file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Node {
    pub sys: PathBuf,
    pub devnode: PathBuf,
}

/// Checks a requested path: a canonical sysfs path (no symlink on the way) to an input device
/// (`inputN`), physical (or simulated in a test build), with an event node udev marks as a
/// joystick. Reads its type from its own `id/` files.
pub fn check(path: &SysPath) -> Result<Pad, String> {
    let p = Path::new(path.as_str());
    let real = fs::canonicalize(p).map_err(|e| format!("{path}: {e}"))?;
    if real != p {
        return Err(format!("{path}: not a canonical sysfs path"));
    }
    if !numbered(name(p), "input") || !in_subsystem(p, "input") {
        return Err(format!("{path}: not an input device"));
    }
    if !allowed(p) {
        return Err(format!("{path}: a virtual device"));
    }
    let (event, dev) = joystick_event(p).ok_or_else(|| format!("{path}: not a joystick"))?;
    Ok(Pad {
        ty: input_type(p)?,
        devnode: Path::new("/dev/input").join(event),
        dev,
    })
}

/// The joystick event and `js` nodes, and the hidraw nodes, of the physical (or simulated) pads
/// of type `ty`: what the rules for that type match.
pub fn nodes_of(ty: PadType) -> Vec<Node> {
    let mut out: Vec<Node> = joystick_nodes()
        .into_iter()
        .filter(|(_, t)| *t == Some(ty))
        .map(|(n, _)| n)
        .collect();
    out.extend(
        hidraw_nodes()
            .into_iter()
            .filter(|(_, t)| *t == Some(ty))
            .map(|(n, _)| n),
    );
    out
}

/// Joystick event and `js` nodes of physical (or simulated) input devices, with their type.
fn joystick_nodes() -> Vec<(Node, Option<PadType>)> {
    let mut out = Vec::new();
    for entry in entries(Path::new("/sys/class/input")) {
        let n = name(&entry);
        if !numbered(n, "event") && !numbered(n, "js") {
            continue;
        }
        let Ok(sys) = fs::canonicalize(&entry) else {
            continue;
        };
        let Some(input) = sys.parent() else { continue };
        if !allowed(input) || dev_number(&sys).is_none_or(|d| !joystick(d)) {
            continue;
        }
        let ty = input_type(input).ok();
        let devnode = Path::new("/dev/input").join(n);
        out.push((Node { sys, devnode }, ty));
    }
    out
}

/// Hidraw nodes of physical HID devices, with the HID device's own type (from its name,
/// `BBBB:VVVV:PPPP.NNNN`), never the USB device's.
fn hidraw_nodes() -> Vec<(Node, Option<PadType>)> {
    let mut out = Vec::new();
    for entry in entries(Path::new("/sys/class/hidraw")) {
        let n = name(&entry);
        if !numbered(n, "hidraw") {
            continue;
        }
        let Ok(sys) = fs::canonicalize(&entry) else {
            continue;
        };
        if sys.starts_with("/sys/devices/virtual") {
            continue;
        }
        let ty = sys.parent().and_then(Path::parent).and_then(hid_type);
        let devnode = Path::new("/dev").join(n);
        out.push((Node { sys, devnode }, ty));
    }
    out
}

/// A HID device's type from its folder name: `0003:045E:02EA.0001`.
fn hid_type(hid: &Path) -> Option<PadType> {
    let n = name(hid);
    let (ids, _) = n.split_once('.')?;
    let mut parts = ids.split(':');
    let (_bus, vid, pid) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    PadType::parse(&vid.to_ascii_lowercase(), &pid.to_ascii_lowercase()).ok()
}

/// An input device's type, from its own `id/vendor` and `id/product`.
fn input_type(input: &Path) -> Result<PadType, String> {
    let read = |f: &str| {
        fs::read_to_string(input.join("id").join(f))
            .map(|s| s.trim().to_owned())
            .map_err(|e| format!("{}: {e}", input.display()))
    };
    Ok(PadType {
        vid: hex4(&read("vendor")?)?,
        pid: hex4(&read("product")?)?,
    })
}

/// A physical device, or a simulated one in a test build.
fn allowed(input: &Path) -> bool {
    if !input.starts_with("/sys/devices/virtual") {
        return true;
    }
    SIMULATED
        && fs::read_to_string(input.join("phys")).is_ok_and(|p| p.trim().starts_with("ic-sim/"))
}

/// The input device's event node that udev marks as a joystick, and its device number.
fn joystick_event(input: &Path) -> Option<(String, (u32, u32))> {
    entries(input).into_iter().find_map(|e| {
        let n = name(&e);
        let dev = dev_number(&e)?;
        (numbered(n, "event") && joystick(dev)).then(|| (n.to_owned(), dev))
    })
}

/// A node's device number, from its sysfs `dev` file (`13:67`).
fn dev_number(sys: &Path) -> Option<(u32, u32)> {
    let text = fs::read_to_string(sys.join("dev")).ok()?;
    let (major, minor) = text.trim().split_once(':')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// Whether udev's database marks this input node as a joystick (`ID_INPUT_JOYSTICK=1`).
fn joystick((major, minor): (u32, u32)) -> bool {
    major == INPUT_MAJOR
        && fs::read_to_string(format!("/run/udev/data/c{major}:{minor}"))
            .is_ok_and(|t| t.lines().any(|l| l == "E:ID_INPUT_JOYSTICK=1"))
}

/// Whether `sys`'s `subsystem` link points at that subsystem.
fn in_subsystem(sys: &Path, subsystem: &str) -> bool {
    fs::read_link(sys.join("subsystem")).is_ok_and(|l| name(&l) == subsystem)
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn name(p: &Path) -> &str {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

/// `prefix` followed by digits only.
fn numbered(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(numbered("input23", "input"));
        assert!(numbered("event0", "event"));
        assert!(!numbered("input", "input"));
        assert!(!numbered("input2x", "input"));
        assert!(!numbered("mouse0", "event"));
    }

    #[test]
    fn hid_device_types() {
        let t = |s: &str| hid_type(Path::new(s));
        assert_eq!(
            t("/sys/devices/x/0003:045E:02EA.0001"),
            Some(PadType {
                vid: 0x045e,
                pid: 0x02ea
            })
        );
        assert_eq!(
            t("/sys/devices/x/0005:054C:0CE6.000A").map(|p| p.pid),
            Some(0x0ce6)
        );
        assert_eq!(t("/sys/devices/x/0003:045E.0001"), None);
        assert_eq!(t("/sys/devices/x/0003:45E:2EA.0001"), None);
        assert_eq!(t("/sys/devices/x/usb1"), None);
    }

    #[test]
    fn requests_outside_input_devices_are_refused() {
        // Real paths on any Linux machine, none of them an input device.
        for p in ["/sys/devices/system/cpu/cpu0", "/sys/devices/virtual/misc"] {
            if Path::new(p).exists() {
                assert!(check(&SysPath::new(p).unwrap()).is_err(), "{p}");
            }
        }
        // A path through a symlink (`subsystem`) isn't canonical.
        let p = "/sys/devices/system/cpu/cpu0/subsystem/devices";
        if Path::new(p).exists() {
            let e = check(&SysPath::new(p).unwrap()).unwrap_err();
            assert!(e.contains("canonical"), "{e}");
        }
        assert!(check(&SysPath::new("/sys/devices/nowhere/input1").unwrap()).is_err());
    }
}
