//! Grouping on node layouts read from the reference machine (2026-11-28; sysfs paths and udev
//! classes as read there, serials replaced by made-up values).

use std::collections::BTreeSet;

use ic_definitions::Capability::{self, Joystick, Keyboard, Keys, Mouse};

use super::*;
use crate::devices::Ancestor;

const PCI: &str = "/sys/devices/pci0000:00/0000:00:14.0/usb1";

/// Ancestors inferred from a sysfs path, the way udev's `parent()` walks it.
fn ancestors(syspath: &str) -> Vec<Ancestor> {
    let mut out = Vec::new();
    let mut path = String::new();
    for seg in syspath.trim_start_matches('/').split('/') {
        path.push('/');
        path.push_str(seg);
        // Class folders aren't devices; udev's parent() skips them.
        if ["sys", "devices", "input", "hidraw", "virtual", "bluetooth"].contains(&seg) {
            continue;
        }
        let is_hid = seg.len() == 19 && seg.as_bytes()[4] == b':' && seg.as_bytes()[14] == b'.';
        let (subsystem, devtype, interface_number) =
            if seg.starts_with("input") || seg.starts_with("event") {
                ("input", "", None)
            } else if seg.starts_with("hidraw") {
                ("hidraw", "", None)
            } else if seg.starts_with("hci") {
                ("bluetooth", "", None)
            } else if is_hid {
                ("hid", "", None)
            } else if seg.starts_with("gip") && seg.contains('.') {
                ("xone-gip", "", None)
            } else if let Some((_, conf)) = seg.split_once(':').filter(|_| seg.contains('-')) {
                let iface = conf
                    .split('.')
                    .nth(1)
                    .and_then(|i| u8::from_str_radix(i, 16).ok());
                ("usb", "usb_interface", iface)
            } else if seg.starts_with("usb") || (seg.contains('-') && !seg.contains(':')) {
                ("usb", "usb_device", None)
            } else {
                ("", "", None)
            };
        out.push(Ancestor {
            syspath: path.clone(),
            subsystem: subsystem.into(),
            devtype: devtype.into(),
            sysname: seg.into(),
            interface_number,
        });
    }
    out.pop(); // the node itself
    out.reverse(); // parent first
    out
}

#[allow(clippy::too_many_arguments)]
fn event(
    n: u32,
    input: u32,
    parent: &str,
    ids: (u16, u16, u16),
    name: &str,
    phys: &str,
    uniq: &str,
    caps: &[Capability],
) -> RawNode {
    let syspath = format!("{parent}/input/input{input}/event{n}");
    RawNode {
        kind: NodeKind::Event,
        devnode: format!("/dev/input/event{n}"),
        ancestors: ancestors(&syspath),
        syspath,
        input_number: Some(input),
        name: name.into(),
        phys: phys.into(),
        uniq: uniq.into(),
        bus: ids.0,
        vid: ids.1,
        pid: ids.2,
        capabilities: caps.iter().copied().collect::<BTreeSet<_>>(),
        ..RawNode::default()
    }
}

fn hidraw(n: u32, parent: &str, ids: (u16, u16, u16)) -> RawNode {
    let syspath = format!("{parent}/hidraw/hidraw{n}");
    RawNode {
        kind: NodeKind::Hidraw,
        devnode: format!("/dev/hidraw{n}"),
        ancestors: ancestors(&syspath),
        syspath,
        bus: ids.0,
        vid: ids.1,
        pid: ids.2,
        ..RawNode::default()
    }
}

const NAGA: (u16, u16, u16) = (3, 0x1532, 0x0067);
const G910: (u16, u16, u16) = (3, 0x046d, 0xc335);
const RECEIVER: (u16, u16, u16) = (3, 0x046d, 0xc534);
const WMOUSE: (u16, u16, u16) = (3, 0x046d, 0x4091);
const WKBD: (u16, u16, u16) = (3, 0x046d, 0x4023);
const PAD: (u16, u16, u16) = (6, 0x045e, 0x02ea);

pub(crate) fn reference_machine() -> Vec<RawNode> {
    let naga = format!("{PCI}/1-3/1-3.1/1-3.1.1");
    let g910 = format!("{PCI}/1-3/1-3.1/1-3.1.2");
    let recv = format!("{PCI}/1-5/1-5.3/1-5.3.3");
    let adapter = format!("{PCI}/1-5/1-5.3/1-5.3.2/1-5.3.2:1.0/gip0");
    let n = "Razer Razer Naga Trinity";
    let nphys = "usb-0000:00:14.0-3.1.1";
    vec![
        event(
            5,
            5,
            &format!("{naga}/1-3.1.1:1.0/0003:1532:0067.0004"),
            NAGA,
            n,
            &format!("{nphys}/input0"),
            "00000000001A",
            &[Mouse],
        ),
        event(
            6,
            6,
            &format!("{naga}/1-3.1.1:1.1/0003:1532:0067.0005"),
            NAGA,
            &format!("{n} Keyboard"),
            &format!("{nphys}/input1"),
            "00000000001A",
            &[Keyboard, Keys],
        ),
        event(
            7,
            7,
            &format!("{naga}/1-3.1.1:1.1/0003:1532:0067.0005"),
            NAGA,
            n,
            &format!("{nphys}/input1"),
            "00000000001A",
            &[],
        ),
        event(
            8,
            8,
            &format!("{naga}/1-3.1.1:1.2/0003:1532:0067.0006"),
            NAGA,
            n,
            &format!("{nphys}/input2"),
            "00000000001A",
            &[Keyboard, Keys],
        ),
        hidraw(3, &format!("{naga}/1-3.1.1:1.0/0003:1532:0067.0004"), NAGA),
        hidraw(4, &format!("{naga}/1-3.1.1:1.1/0003:1532:0067.0005"), NAGA),
        hidraw(5, &format!("{naga}/1-3.1.1:1.2/0003:1532:0067.0006"), NAGA),
        event(
            9,
            9,
            &format!("{g910}/1-3.1.2:1.0/0003:046D:C335.0008"),
            G910,
            "Logitech Gaming Keyboard G910",
            "usb-0000:00:14.0-3.1.2/input0",
            "FAKE0123",
            &[Keyboard, Keys],
        ),
        event(
            10,
            10,
            &format!("{g910}/1-3.1.2:1.1/0003:046D:C335.0009"),
            G910,
            "Logitech Gaming Keyboard G910 Keyboard",
            "usb-0000:00:14.0-3.1.2/input1",
            "FAKE0123",
            &[Keyboard, Keys],
        ),
        hidraw(7, &format!("{g910}/1-3.1.2:1.0/0003:046D:C335.0008"), G910),
        hidraw(8, &format!("{g910}/1-3.1.2:1.1/0003:046D:C335.0009"), G910),
        event(
            14,
            27,
            &format!("{recv}/1-5.3.3:1.1/0003:046D:C534.000D/0003:046D:4091.000F"),
            WMOUSE,
            "Logitech Wireless Mouse",
            "usb-0000:00:14.0-5.3.3/input1:2",
            "00-00-00-00",
            &[Mouse, Keys],
        ),
        event(
            15,
            28,
            &format!("{recv}/1-5.3.3:1.1/0003:046D:C534.000D/0003:046D:4023.000E"),
            WKBD,
            "Logitech Wireless Keyboard PID:4023",
            "usb-0000:00:14.0-5.3.3/input1:1",
            "00-00-00-00",
            &[Keyboard, Keys],
        ),
        hidraw(
            11,
            &format!("{recv}/1-5.3.3:1.0/0003:046D:C534.000C"),
            RECEIVER,
        ),
        hidraw(
            12,
            &format!("{recv}/1-5.3.3:1.1/0003:046D:C534.000D"),
            RECEIVER,
        ),
        hidraw(
            14,
            &format!("{recv}/1-5.3.3:1.1/0003:046D:C534.000D/0003:046D:4091.000F"),
            WMOUSE,
        ),
        hidraw(
            15,
            &format!("{recv}/1-5.3.3:1.1/0003:046D:C534.000D/0003:046D:4023.000E"),
            WKBD,
        ),
        event(
            31,
            45,
            &format!("{adapter}/gip0.0"),
            PAD,
            "Microsoft Xbox Controller",
            "gip0.0/input0",
            "FAKEPAD1",
            &[Joystick],
        ),
    ]
}

fn find<'a>(devices: &'a [Device], type_id: &str) -> Vec<&'a Device> {
    devices.iter().filter(|d| d.type_id == type_id).collect()
}

fn roles(d: &Device) -> Vec<(String, Option<u8>, Option<&str>)> {
    d.nodes
        .iter()
        .map(|n| (n.raw.devnode.clone(), n.interface, n.role.as_deref()))
        .collect()
}

#[test]
fn reference_machine_groups_and_roles() {
    let devices = group(reference_machine(), false);

    let naga = find(&devices, "razer-naga-trinity");
    assert_eq!(naga.len(), 1, "Naga's interfaces are one device");
    let naga = naga[0];
    assert!(naga.listed && naga.shipped && naga.kind == Kind::Mouse);
    assert_eq!(naga.port_path.as_deref(), Some("1-3.1.1"));
    assert_eq!(naga.serial, Serial::Unreliable);
    assert_eq!(
        roles(naga),
        [
            ("/dev/input/event5".into(), Some(0), Some("main")),
            ("/dev/input/event6".into(), Some(1), Some("extra")),
            ("/dev/input/event7".into(), Some(1), Some("extra")), // sibling, same role
            ("/dev/input/event8".into(), Some(2), Some("side")),
            ("/dev/hidraw3".into(), Some(0), Some("dpi")),
            ("/dev/hidraw4".into(), Some(1), Some("panel")),
            ("/dev/hidraw5".into(), Some(2), None),
        ]
    );

    let g910 = find(&devices, "logitech-g910")[0];
    assert_eq!(g910.serial, Serial::Usable);
    assert_eq!(g910.usable_serial(), Some("FAKE0123"));
    assert_eq!(
        roles(g910),
        [
            ("/dev/input/event9".into(), Some(0), Some("keys")),
            ("/dev/input/event10".into(), Some(1), Some("extra")),
            ("/dev/hidraw7".into(), Some(0), None),
            ("/dev/hidraw8".into(), Some(1), Some("hidpp")),
        ]
    );

    // Devices paired to the receiver are devices of their own, with their own ids.
    let mouse = find(&devices, "usb-046d-4091")[0];
    assert!(mouse.listed && !mouse.shipped && mouse.kind == Kind::Mouse);
    assert_eq!(mouse.name, "Logitech Wireless Mouse");
    assert_eq!(mouse.serial, Serial::Placeholder);
    assert_eq!(mouse.port_path.as_deref(), Some("1-5.3.3"));
    assert_eq!(
        roles(mouse),
        [
            ("/dev/input/event14".into(), Some(1), Some("if1")),
            ("/dev/hidraw14".into(), Some(1), None),
        ]
    );
    // Its generic definition (ADR 0018): the same id, name and kind, its roles' codes.
    let def = mouse.generic_definition().unwrap();
    assert_eq!(
        (def.id.as_str(), def.name.as_str(), def.kind),
        ("usb-046d-4091", "Logitech Wireless Mouse", Kind::Mouse)
    );
    // (The fixture's nodes carry no capability bitmaps, so no codes.)
    assert!(def.nodes.iter().all(|n| n.role == "if1"));
    assert!(ic_definitions::Definition::parse(&def.id, &def.to_toml(None)).is_ok());
    assert!(g910.generic_definition().is_none(), "shipped");
    let kbd = find(&devices, "usb-046d-4023")[0];
    assert!(kbd.listed && kbd.kind == Kind::Keyboard);

    // The receiver itself has only hidraw nodes: a device, but not listed.
    let receiver = find(&devices, "usb-046d-c534")[0];
    assert!(!receiver.listed);
    assert_eq!(receiver.nodes.len(), 2);

    let pad = find(&devices, "xbox-one-controller")[0];
    assert!(pad.listed && pad.kind == Kind::Controller);
    assert_eq!(
        roles(pad),
        [("/dev/input/event31".into(), None, Some("pad"))]
    );
    assert_eq!(pad.port_path.as_deref(), Some("1-5.3.2"));

    assert_eq!(devices.len(), 6);
}

#[test]
fn pads_on_one_adapter_are_separate_devices() {
    let adapter = format!("{PCI}/1-5/1-5.3/1-5.3.2/1-5.3.2:1.0/gip0");
    let nodes = vec![
        event(
            31,
            45,
            &format!("{adapter}/gip0.0"),
            PAD,
            "Microsoft Xbox Controller",
            "gip0.0/input0",
            "FAKEPAD1",
            &[Joystick],
        ),
        event(
            32,
            46,
            &format!("{adapter}/gip0.1"),
            PAD,
            "Microsoft Xbox Controller",
            "gip0.1/input0",
            "FAKEPAD2",
            &[Joystick],
        ),
    ];
    let devices = group(nodes, false);
    assert_eq!(devices.len(), 2);
    assert!(devices.iter().all(|d| d.serial == Serial::Usable));
}

#[test]
fn duplicate_serials_are_unusable() {
    let adapter = format!("{PCI}/1-5/1-5.3/1-5.3.2/1-5.3.2:1.0/gip0");
    let nodes = vec![
        event(
            31,
            45,
            &format!("{adapter}/gip0.0"),
            PAD,
            "Pad",
            "gip0.0/input0",
            "SAME",
            &[Joystick],
        ),
        event(
            32,
            46,
            &format!("{adapter}/gip0.1"),
            PAD,
            "Pad",
            "gip0.1/input0",
            "SAME",
            &[Joystick],
        ),
    ];
    assert!(
        group(nodes, false)
            .iter()
            .all(|d| d.serial == Serial::Duplicate)
    );
}

#[test]
fn nodes_without_usb_are_grouped_by_parent_and_capability() {
    let bt = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-7/1-7:1.0/bluetooth/hci0/hci0:256/0005:045E:0B13.0010";
    let kbd = "/sys/devices/platform/i8042/serio0";
    let nodes = vec![
        event(
            20,
            50,
            bt,
            (5, 0x045e, 0x0b13),
            "Xbox Wireless Controller",
            "aa:bb",
            "11:22:33:44:55:66",
            &[Joystick],
        ),
        event(
            21,
            51,
            bt,
            (5, 0x045e, 0x0b13),
            "Xbox Wireless Controller Consumer Control",
            "aa:bb",
            "11:22:33:44:55:66",
            &[Keys],
        ),
        hidraw(20, bt, (5, 0x045e, 0x0b13)),
        event(
            3,
            3,
            kbd,
            (0x11, 1, 1),
            "AT Translated Set 2 keyboard",
            "isa0060/serio0/input0",
            "",
            &[Keyboard, Keys],
        ),
    ];
    let devices = group(nodes, false);
    assert_eq!(devices.len(), 2);
    let pad = find(&devices, "bluetooth-045e-0b13")[0];
    assert!(pad.port_path.is_none());
    // The Bluetooth adapter is on USB, but the pad's nodes are told apart by capability.
    assert_eq!(
        roles(pad),
        [
            ("/dev/input/event20".into(), None, Some("pad")),
            ("/dev/input/event21".into(), None, Some("keys")),
            ("/dev/hidraw20".into(), None, None),
        ]
    );
    let at = find(&devices, "i8042-0001-0001")[0];
    assert_eq!(roles(at), [("/dev/input/event3".into(), None, Some("kbd"))]);
    assert!(at.port_path.is_none());
}

#[test]
fn virtual_devices() {
    let v = "/sys/devices/virtual/input";
    let own = |phys: &str, input: u32| {
        let mut n = event(
            90 + input,
            90 + input,
            "/sys/devices/virtual",
            (3, 0x1532, 0x0067),
            "x",
            phys,
            "",
            &[Mouse],
        );
        n.syspath = format!("{v}/input{}/event{}", 90 + input, 90 + input);
        n.ancestors = ancestors(&n.syspath);
        n
    };
    let nodes = vec![
        own("input-configurator/dev/razer-naga-trinity/1", 0),
        own("", 1),
        own("ic-sim/1-2/input0", 2),
        own("ic-sim/1-2/input2", 3),
    ];
    let normal = group(nodes.clone(), false);
    assert_eq!(normal.len(), 4);
    assert!(normal.iter().all(|d| !d.listed));
    assert_eq!(normal.iter().filter(|d| d.origin == Origin::Own).count(), 1);
    assert_eq!(
        normal
            .iter()
            .filter(|d| d.origin == Origin::OtherVirtual)
            .count(),
        3
    );

    let test = group(nodes, true);
    let sim: Vec<_> = test
        .iter()
        .filter(|d| d.origin == Origin::Simulated)
        .collect();
    assert_eq!(sim.len(), 1, "one simulated device with two interfaces");
    assert!(sim[0].listed);
    assert_eq!(
        sim[0].type_id, "razer-naga-trinity",
        "simulated devices use shipped definitions"
    );
    assert_eq!(sim[0].port_path.as_deref(), Some("1-2"));
    assert_eq!(
        sim[0]
            .nodes
            .iter()
            .map(|n| (n.interface, n.role.as_deref()))
            .collect::<Vec<_>>(),
        [(Some(0), Some("main")), (Some(2), Some("side"))]
    );
}
