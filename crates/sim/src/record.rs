//! `ic-sim record`: a device description from a real device (ADR 0012).
//!
//! Read-only and safe on the author's desktop: it reads sysfs, and opens each event node only to
//! read its axis ranges (EVIOCGABS). It never reads events, never grabs, and never records the
//! serial (`uniq`).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use ic_codes::{Bits, EventType};
use ic_definitions::{Bus, shipped_for};

use crate::description::{Description, HidrawDef, NodeDef, VERSION};

fn read(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

fn hex(path: &Path) -> u16 {
    u16::from_str_radix(&read(path), 16).unwrap_or(0)
}

/// `usb-0000:00:14.0-3.1.1/input2` → (`usb-0000:00:14.0-3.1.1`, Some(2)); `/input1:2` gives 1.
/// Only a USB `phys` has an interface: the xone pad's `gip0.0/input0` has none, as the service
/// sees it (ADR 0018, 2026-11-28 amendment).
fn split_phys(phys: &str) -> (String, Option<u8>) {
    match phys.rsplit_once('/') {
        Some((prefix, last)) if last.starts_with("input") => {
            let n = last["input".len()..]
                .split(':')
                .next()
                .and_then(|n| n.parse().ok());
            (prefix.to_owned(), n.filter(|_| phys.starts_with("usb-")))
        }
        _ => (phys.to_owned(), None),
    }
}

struct Found {
    prefix: String,
    input: u32,
    node: NodeDef,
}

/// Records every event and hidraw node with these ids. `phys_prefix` picks one device when
/// several identical ones are connected.
pub fn record(vid: u16, pid: u16, phys_prefix: Option<&str>) -> Result<Description, String> {
    let mut found = Vec::new();
    let entries = fs::read_dir("/sys/class/input").map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let sysname = entry.file_name().to_string_lossy().into_owned();
        if !sysname.starts_with("event") {
            continue;
        }
        let dev = entry.path().join("device");
        if hex(&dev.join("id/vendor")) != vid || hex(&dev.join("id/product")) != pid {
            continue;
        }
        let phys = read(&dev.join("phys"));
        let (prefix, interface) = split_phys(&phys);
        let caps = |f: &str| Bits::parse(&read(&dev.join("capabilities").join(f)));
        let codes = |f: &str| caps(f).codes().collect::<Vec<u16>>();

        let mut abs = Vec::new();
        let abs_codes = codes("abs");
        let ff_codes = codes("ff");
        let mut ff_effects = 0;
        if !ff_codes.is_empty() {
            let devnode = Path::new("/dev/input").join(&sysname);
            let device = evdev::Device::open(&devnode)
                .map_err(|e| format!("{}: {e} (needed for force feedback)", devnode.display()))?;
            ff_effects = device.max_ff_effects() as u32;
        }
        if !abs_codes.is_empty() {
            let devnode = Path::new("/dev/input").join(&sysname);
            let device = evdev::Device::open(&devnode)
                .map_err(|e| format!("{}: {e} (needed for axis ranges)", devnode.display()))?;
            let state = device.get_abs_state().map_err(|e| e.to_string())?;
            for c in abs_codes {
                let i = &state[usize::from(c)];
                abs.push(NodeDef::abs_of(
                    c,
                    i.minimum,
                    i.maximum,
                    i.fuzz,
                    i.flat,
                    i.resolution,
                ));
            }
        }

        let input = fs::canonicalize(&dev)
            .ok()
            .and_then(|p| p.file_name()?.to_str()?.strip_prefix("input")?.parse().ok())
            .unwrap_or(u32::MAX);
        found.push(Found {
            prefix,
            input,
            node: NodeDef {
                interface,
                name: read(&dev.join("name")),
                bus: Bus(hex(&dev.join("id/bustype"))),
                vid,
                pid,
                version: hex(&dev.join("id/version")),
                properties: Bits::parse(&read(&dev.join("properties")))
                    .codes()
                    .collect(),
                keys: NodeDef::codes_of(EventType::Key, &codes("key")),
                rel: NodeDef::codes_of(EventType::Rel, &codes("rel")),
                abs,
                msc: NodeDef::codes_of(EventType::Msc, &codes("msc")),
                leds: NodeDef::codes_of(EventType::Led, &codes("led")),
                switches: NodeDef::codes_of(EventType::Sw, &codes("sw")),
                ff: ff_codes
                    .iter()
                    .map(|&c| {
                        crate::description::ff_name(c)
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("{c:#x}"))
                    })
                    .collect(),
                ff_effects,
            },
        });
    }

    let mut prefixes: BTreeMap<String, usize> = BTreeMap::new();
    for f in &found {
        *prefixes.entry(f.prefix.clone()).or_default() += 1;
    }
    let prefix = match (phys_prefix, prefixes.len()) {
        (_, 0) => return Err(format!("no event node with ids {vid:04x}:{pid:04x}")),
        (Some(p), _) if prefixes.contains_key(p) => p.to_owned(),
        (Some(p), _) => return Err(format!("no node with phys prefix {p}")),
        (None, 1) => prefixes.keys().next().cloned().unwrap_or_default(),
        (None, _) => {
            let list: Vec<&str> = prefixes.keys().map(String::as_str).collect();
            return Err(format!(
                "several devices with these ids; pick one with --phys-prefix: {}",
                list.join(", ")
            ));
        }
    };
    found.retain(|f| f.prefix == prefix);
    found.sort_by_key(|f| (f.node.interface, f.input));

    let bus = found[0].node.bus;
    let name = shipped_for(bus, vid, pid)
        .map(|d| d.name.clone())
        .unwrap_or_else(|| found[0].node.name.clone());
    Ok(Description {
        version: VERSION,
        name,
        nodes: found.into_iter().map(|f| f.node).collect(),
        hidraw: hidraw_nodes(vid, pid, &prefix),
        firmware: None,
    })
}

/// The hidraw nodes of the same device, with their report descriptors (readable by anyone in
/// sysfs, unlike the nodes themselves).
fn hidraw_nodes(vid: u16, pid: u16, prefix: &str) -> Vec<HidrawDef> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/hidraw") else {
        return out;
    };
    for entry in entries.flatten() {
        let dev = entry.path().join("device");
        let uevent = read(&dev.join("uevent"));
        let field = |k: &str| {
            uevent
                .lines()
                .find_map(|l| l.strip_prefix(k))
                .unwrap_or("")
                .to_owned()
        };
        // HID_ID=0003:0000046D:0000C335
        let ids: Vec<u32> = field("HID_ID=")
            .split(':')
            .map(|p| u32::from_str_radix(p, 16).unwrap_or(0))
            .collect();
        if ids.len() != 3 || ids[1] != u32::from(vid) || ids[2] != u32::from(pid) {
            continue;
        }
        let (p, interface) = split_phys(&field("HID_PHYS="));
        if p != prefix {
            continue;
        }
        let Ok(descriptor) = fs::read(dev.join("report_descriptor")) else {
            continue;
        };
        out.push(HidrawDef {
            interface,
            bus: Bus(ids[0] as u16),
            vid,
            pid,
            report_descriptor: descriptor.iter().map(|b| format!("{b:02x}")).collect(),
            simulate: None,
        });
    }
    out.sort_by_key(|h| h.interface);
    out
}

#[cfg(test)]
mod tests {
    use super::split_phys;

    #[test]
    fn phys_suffixes() {
        assert_eq!(
            split_phys("usb-0000:00:14.0-3.1.1/input2"),
            ("usb-0000:00:14.0-3.1.1".into(), Some(2))
        );
        assert_eq!(
            split_phys("usb-0000:00:14.0-5.3.3/input1:2"),
            ("usb-0000:00:14.0-5.3.3".into(), Some(1))
        );
        assert_eq!(split_phys("gip0.0/input0"), ("gip0.0".into(), None));
        assert_eq!(
            split_phys("isa0060/serio0"),
            ("isa0060/serio0".into(), None)
        );
    }
}
