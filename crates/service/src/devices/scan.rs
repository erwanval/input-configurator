//! Reads the input and hidraw nodes from udev into plain values ([`RawNode`]).
//!
//! Everything comes from udev and sysfs: no device node is opened, so this never reads input.

use std::collections::BTreeSet;
use std::ffi::OsStr;

use ic_definitions::Capability;

use ic_codes::Bits;

use super::{Ancestor, NodeKind, RawNode};

pub fn scan() -> std::io::Result<Vec<RawNode>> {
    let mut nodes = Vec::new();
    for (subsystem, kind) in [("input", NodeKind::Event), ("hidraw", NodeKind::Hidraw)] {
        let mut e = udev::Enumerator::new()?;
        e.match_subsystem(subsystem)?;
        for dev in e.scan_devices()? {
            let Some(devnode) = dev.devnode().map(|p| p.to_string_lossy().into_owned()) else {
                continue;
            };
            if kind == NodeKind::Event && !dev.sysname().to_string_lossy().starts_with("event") {
                continue; // js and mouse nodes: the event node of the same device is enough.
            }
            if let Some(node) = read_node(&dev, kind, devnode) {
                nodes.push(node);
            }
        }
    }
    Ok(nodes)
}

fn text(v: Option<&OsStr>) -> String {
    v.map(|s| s.to_string_lossy().trim().to_owned())
        .unwrap_or_default()
}

fn hex(v: Option<&OsStr>) -> u16 {
    u16::from_str_radix(&text(v), 16).unwrap_or(0)
}

fn read_node(dev: &udev::Device, kind: NodeKind, devnode: String) -> Option<RawNode> {
    let mut ancestors = Vec::new();
    let mut parent = dev.parent();
    while let Some(p) = parent {
        let subsystem = text(p.subsystem());
        let devtype = text(p.devtype());
        let interface_number = (devtype == "usb_interface")
            .then(|| u8::from_str_radix(&text(p.attribute_value("bInterfaceNumber")), 16).ok())
            .flatten();
        ancestors.push(Ancestor {
            syspath: p.syspath().to_string_lossy().into_owned(),
            subsystem,
            devtype,
            sysname: text(Some(p.sysname())),
            interface_number,
        });
        parent = p.parent();
    }

    let mut node = RawNode {
        kind,
        devnode,
        syspath: dev.syspath().to_string_lossy().into_owned(),
        ancestors,
        ..RawNode::default()
    };
    match kind {
        NodeKind::Event => {
            // The eventN node's parent is the inputN device, which holds the ids and capabilities.
            let input = dev.parent()?;
            node.input_number = text(Some(input.sysname()))
                .strip_prefix("input")
                .and_then(|n| n.parse().ok());
            node.name = text(input.attribute_value("name"));
            node.phys = text(input.attribute_value("phys"));
            node.uniq = text(input.attribute_value("uniq"));
            node.bus = hex(input.attribute_value("id/bustype"));
            node.vid = hex(input.attribute_value("id/vendor"));
            node.pid = hex(input.attribute_value("id/product"));
            node.keys = Bits::parse(&text(input.attribute_value("capabilities/key")));
            node.rel = Bits::parse(&text(input.attribute_value("capabilities/rel")));
            node.abs = Bits::parse(&text(input.attribute_value("capabilities/abs")));
            node.capabilities = capabilities(dev);
        }
        NodeKind::Hidraw => {
            // The hidraw node's parent is its HID device: `HID_ID=0003:0000046D:0000C335`.
            let hid = dev.parent()?;
            let id = text(hid.property_value("HID_ID"));
            let mut parts = id
                .split(':')
                .map(|p| u32::from_str_radix(p, 16).unwrap_or(0));
            node.bus = parts.next().unwrap_or(0) as u16;
            node.vid = parts.next().unwrap_or(0) as u16;
            node.pid = parts.next().unwrap_or(0) as u16;
            node.name = text(hid.property_value("HID_NAME"));
            node.phys = text(hid.property_value("HID_PHYS"));
        }
    }
    Some(node)
}

fn capabilities(dev: &udev::Device) -> BTreeSet<Capability> {
    let on = |p: &str| dev.property_value(p).is_some_and(|v| v == "1");
    [
        ("ID_INPUT_JOYSTICK", Capability::Joystick),
        ("ID_INPUT_MOUSE", Capability::Mouse),
        ("ID_INPUT_KEYBOARD", Capability::Keyboard),
        ("ID_INPUT_KEY", Capability::Keys),
    ]
    .into_iter()
    .filter(|(p, _)| on(p))
    .map(|(_, c)| c)
    .collect()
}
