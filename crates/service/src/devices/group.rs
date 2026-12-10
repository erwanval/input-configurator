//! Groups nodes into devices and gives each node its role (ADR 0018, `SPEC.md` §4.2).

use std::collections::{BTreeMap, BTreeSet};

use ic_definitions::{
    Bus, Capability, Definition, Kind, NodeCodes, NodeFacts, generic_kind, generic_roles,
    generic_type_id, shipped_for,
};

use super::{NodeKind, RawNode};

/// Subsystems of controller transport buses under USB: each device on one is its own device
/// (several pads on one adapter, ADR 0018).
const CONTROLLER_BUSES: &[&str] = &["xone-gip"];

/// The simulator's `phys` prefix (ADR 0012); our own is `ic_definitions::OWN_PHYS`.
const SIM_PHYS: &str = "ic-sim/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Physical,
    /// A test device of the harness, accepted only by test builds (ADR 0012).
    Simulated,
    /// One of the service's own virtual devices: never opened (`SPEC.md` §5.2 Virtual devices).
    Own,
    /// Another program's virtual device (Steam, InputPlumber…): read-only, hidden by default.
    OtherVirtual,
}

/// Whether a device's serial can send it back to its slot (`SPEC.md` §4.2 rule 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Serial {
    None,
    /// Only zeros and separators (`00-00-00-00`).
    Placeholder,
    /// The definition marks it as a placeholder (the Naga's `00000000001A`).
    Unreliable,
    /// Seen on two devices of the same type.
    Duplicate,
    Usable,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub raw: RawNode,
    pub interface: Option<u8>,
    /// The role in input ids (`main`, `side`, `if2`, `kbd`); `None` for a node outside the
    /// definition's inputs.
    pub role: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub origin: Origin,
    pub type_id: String,
    /// The shipped definition's name, or the evdev name for a generic type.
    pub name: String,
    pub kind: Kind,
    pub shipped: bool,
    pub bus: Bus,
    pub vid: u16,
    pub pid: u16,
    /// The USB port path (`1-3.1.1`), shared by everything behind one receiver or adapter.
    pub port_path: Option<String>,
    /// The lowest `inputN` of its event nodes.
    pub first_input: Option<u32>,
    pub serial: Serial,
    /// Shown in the device list: a physical (or simulated) device with a keyboard, mouse or
    /// joystick node (`SPEC.md` §4.2 Which devices are listed).
    pub listed: bool,
    pub nodes: Vec<Node>,
}

impl Device {
    /// The serial, for the in-memory slot map only. Never printed or stored in the configuration.
    pub fn usable_serial(&self) -> Option<&str> {
        (self.serial == Serial::Usable).then(|| self.first_event().map(|n| n.raw.uniq.as_str()))?
    }

    /// The generic definition built from its capabilities (ADR 0018), for a physical or
    /// simulated device without a shipped definition; `None` otherwise. Its id is the device's
    /// type id.
    pub fn generic_definition(&self) -> Option<Definition> {
        if self.shipped || !matches!(self.origin, Origin::Physical | Origin::Simulated) {
            return None;
        }
        let nodes: Vec<NodeCodes> = self
            .nodes
            .iter()
            .map(|n| NodeCodes {
                facts: NodeFacts {
                    hidraw: n.raw.kind == NodeKind::Hidraw,
                    interface: n.interface,
                    capabilities: n.raw.capabilities.clone(),
                },
                keys: n.raw.keys.codes().collect(),
                rel: n.raw.rel.codes().collect(),
                abs: n.raw.abs.codes().collect(),
            })
            .collect();
        // The type id's name part comes from the first node, event or not (`build`).
        let name = self
            .first_event()
            .or(self.nodes.first())
            .map_or("", |n| n.raw.name.as_str());
        let def = Definition::build_generic(self.bus, self.vid, self.pid, name, &nodes);
        debug_assert_eq!(def.id, self.type_id);
        Some(def)
    }

    fn first_event(&self) -> Option<&Node> {
        self.nodes.iter().find(|n| n.raw.kind == NodeKind::Event)
    }
}

/// Where a node belongs: its device's key, port path and USB interface.
struct Place {
    origin: Origin,
    key: String,
    port_path: Option<String>,
    interface: Option<u8>,
}

fn place(node: &RawNode, accept_simulated: bool) -> Option<Place> {
    let virtual_node = node.syspath.contains("/devices/virtual/");
    if virtual_node && accept_simulated && node.phys.starts_with(SIM_PHYS) {
        // `ic-sim/<port path>/input<N>`: the simulator puts the port and interface there.
        let rest = &node.phys[SIM_PHYS.len()..];
        let (port, input) = rest.rsplit_once('/')?;
        let interface = input
            .strip_prefix("input")
            .and_then(|n| n.split(':').next()?.parse().ok());
        return Some(Place {
            origin: Origin::Simulated,
            key: format!("{SIM_PHYS}{port}"),
            port_path: Some(port.to_owned()),
            interface,
        });
    }
    if virtual_node {
        let origin = if node.phys.starts_with(ic_definitions::OWN_PHYS) {
            Origin::Own
        } else {
            Origin::OtherVirtual
        };
        // Each virtual input device on its own: its inputN (or the HID device of a hidraw node).
        let key = node.ancestors.first()?.syspath.clone();
        return Some(Place {
            origin,
            key,
            port_path: None,
            interface: None,
        });
    }

    // A Bluetooth adapter on USB is the device's transport, not the device: stop below it, so
    // Bluetooth devices don't get the adapter's USB device, port path or interface.
    let a = match node
        .ancestors
        .iter()
        .position(|anc| anc.subsystem == "bluetooth")
    {
        Some(i) => &node.ancestors[..i],
        None => &node.ancestors[..],
    };
    let rule = a.iter().enumerate().find(|(i, anc)| {
        (anc.subsystem == "hid" && a.get(i + 1).is_some_and(|p| p.subsystem == "hid"))
            || CONTROLLER_BUSES.contains(&anc.subsystem.as_str())
            || anc.devtype == "usb_device"
    });
    let key = match rule {
        Some((_, anc)) => anc.syspath.clone(),
        // No USB or receiver parent (Bluetooth, i8042, I2C): the parent device of the inputN
        // device, which for a hidraw node is its own parent, the HID device.
        None => match node.kind {
            NodeKind::Event => a.get(1)?.syspath.clone(),
            NodeKind::Hidraw => a.first()?.syspath.clone(),
        },
    };
    Some(Place {
        origin: Origin::Physical,
        key,
        port_path: a
            .iter()
            .find(|anc| anc.devtype == "usb_device")
            .map(|anc| anc.sysname.clone()),
        // A device on a controller bus (xone) has no USB interface of its own: the one above
        // belongs to the adapter (ADR 0018: `pad = { capability = "joystick" }`).
        interface: match rule {
            Some((_, anc)) if CONTROLLER_BUSES.contains(&anc.subsystem.as_str()) => None,
            _ => a.iter().find_map(|anc| anc.interface_number),
        },
    })
}

/// Groups nodes into devices. `accept_simulated` is true only in builds with the
/// `simulated-devices` feature.
pub fn group(nodes: Vec<RawNode>, accept_simulated: bool) -> Vec<Device> {
    struct Pending {
        origin: Origin,
        port_path: Option<String>,
        nodes: Vec<(RawNode, Option<u8>)>,
    }
    let mut groups: BTreeMap<String, Pending> = BTreeMap::new();
    for node in nodes {
        let Some(p) = place(&node, accept_simulated) else {
            continue;
        };
        let g = groups.entry(p.key).or_insert_with(|| Pending {
            origin: p.origin,
            port_path: p.port_path,
            nodes: Vec::new(),
        });
        g.nodes.push((node, p.interface));
    }

    let mut devices: Vec<Device> = groups
        .into_values()
        .filter_map(|mut g| {
            g.nodes.sort_by(|(a, _), (b, _)| {
                (a.kind, a.input_number, devnode_number(&a.devnode)).cmp(&(
                    b.kind,
                    b.input_number,
                    devnode_number(&b.devnode),
                ))
            });
            build(g.origin, g.port_path, g.nodes)
        })
        .collect();
    classify_serials(&mut devices);
    devices
}

fn build(
    origin: Origin,
    port_path: Option<String>,
    nodes: Vec<(RawNode, Option<u8>)>,
) -> Option<Device> {
    let (first, _) = nodes
        .iter()
        .find(|(n, _)| n.kind == NodeKind::Event)
        .or(nodes.first())?;
    let bus = Bus(first.bus);
    let (vid, pid) = (first.vid, first.pid);
    let facts: Vec<NodeFacts> = nodes
        .iter()
        .map(|(n, interface)| NodeFacts {
            hidraw: n.kind == NodeKind::Hidraw,
            interface: *interface,
            capabilities: n.capabilities.clone(),
        })
        .collect();
    let all_caps: BTreeSet<Capability> = facts
        .iter()
        .flat_map(|f| f.capabilities.iter().copied())
        .collect();

    let definition = match origin {
        Origin::Physical | Origin::Simulated => shipped_for(bus, vid, pid),
        Origin::Own | Origin::OtherVirtual => None,
    };
    let (type_id, name, kind, roles) = match definition {
        Some(def) => (
            def.id.clone(),
            def.name.clone(),
            def.kind,
            facts
                .iter()
                .map(|f| def.role_for(f).map(str::to_owned))
                .collect(),
        ),
        None => (
            generic_type_id(bus, vid, pid, &first.name),
            first.name.clone(),
            generic_kind(&facts),
            generic_roles(&facts),
        ),
    };

    let first_input = nodes.iter().filter_map(|(n, _)| n.input_number).min();
    let listed = matches!(origin, Origin::Physical | Origin::Simulated)
        && all_caps.iter().any(|c| {
            matches!(
                c,
                Capability::Joystick | Capability::Mouse | Capability::Keyboard
            )
        });
    let serial_unreliable = definition.is_some_and(|d| d.serial_unreliable);
    let uniq = nodes
        .iter()
        .find(|(n, _)| n.kind == NodeKind::Event)
        .map(|(n, _)| n.uniq.as_str())
        .unwrap_or("");
    let serial = if uniq.is_empty() {
        Serial::None
    } else if uniq.chars().all(|c| c == '0' || !c.is_ascii_alphanumeric()) {
        Serial::Placeholder
    } else if serial_unreliable {
        Serial::Unreliable
    } else {
        Serial::Usable
    };

    Some(Device {
        origin,
        type_id,
        name,
        kind,
        shipped: definition.is_some(),
        bus,
        vid,
        pid,
        port_path,
        first_input,
        serial,
        listed,
        nodes: nodes
            .into_iter()
            .zip(roles)
            .map(|((raw, interface), role)| Node {
                raw,
                interface,
                role,
            })
            .collect(),
    })
}

/// A serial seen on two devices of the same type is unusable for that type (`SPEC.md` §4.2).
fn classify_serials(devices: &mut [Device]) {
    let mut count: BTreeMap<(String, String), usize> = BTreeMap::new();
    for d in devices.iter() {
        if let Some(s) = d.usable_serial() {
            *count.entry((d.type_id.clone(), s.to_owned())).or_default() += 1;
        }
    }
    for d in devices.iter_mut() {
        let key = d.usable_serial().map(|s| (d.type_id.clone(), s.to_owned()));
        if key.is_some_and(|k| count[&k] > 1) {
            d.serial = Serial::Duplicate;
        }
    }
}

/// `/dev/hidraw12` → 12, for a stable order of hidraw nodes.
fn devnode_number(devnode: &str) -> u32 {
    let digits = devnode.trim_start_matches(|c: char| !c.is_ascii_digit());
    digits.parse().unwrap_or(u32::MAX)
}

#[cfg(test)]
pub(crate) mod tests;
