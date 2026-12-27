//! Generic types (ADR 0018, `SPEC.md` §6.5): their ids, their nodes' roles, and the definition
//! built from a device's evdev capabilities, merged into a stored one and written as a type file.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use ic_codes::{Code, EventType};

use crate::{Bus, Capability, Definition, GenericNode, Kind, Match, NodeFacts};

/// Item ids are at most 64 characters (`SPEC.md` §6.5).
const MAX_ID: usize = 64;

/// `<bus>-<vid>-<pid>`, or `<bus>-0000-0000-<name>` when vendor and product are both 0.
///
/// The name part is the evdev name in lowercase, each run of other characters than ASCII letters
/// and digits turned into `-`. When the id would pass 64 characters, the name is cut and followed
/// by `-` and 6 hex digits of the FNV-1a hash of the full evdev name. Ids are stored, so this
/// must never change.
pub fn generic_type_id(bus: Bus, vid: u16, pid: u16, name: &str) -> String {
    let base = format!("{bus}-{vid:04x}-{pid:04x}");
    if vid != 0 || pid != 0 {
        return base;
    }
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let id = format!("{base}-{slug}");
    if id.len() <= MAX_ID {
        return id;
    }
    let keep = MAX_ID - base.len() - 1 - 7;
    format!("{base}-{}-{:06x}", &slug[..keep], fnv1a(name) & 0xff_ffff)
}

fn fnv1a(s: &str) -> u32 {
    s.bytes().fold(0x811c_9dc5, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// The roles of a generic device's nodes, in the device's node order: `if<N>` for a node with a
/// USB interface; otherwise by capability, `pad`, `mouse`, `kbd` or `keys`, numbered from the
/// second node of the same capability (`kbd2`). Hidraw nodes and nodes with none of these
/// capabilities get no role.
pub fn generic_roles(nodes: &[NodeFacts]) -> Vec<Option<String>> {
    let mut counts = [0u32; 4];
    nodes
        .iter()
        .map(|node| {
            if node.hidraw {
                return None;
            }
            if let Some(i) = node.interface {
                return Some(format!("if{i}"));
            }
            let (slot, name) = match node.capabilities.first()? {
                Capability::Joystick => (0, "pad"),
                Capability::Mouse => (1, "mouse"),
                Capability::Keyboard => (2, "kbd"),
                Capability::Keys => (3, "keys"),
            };
            counts[slot] += 1;
            Some(match counts[slot] {
                1 => name.to_owned(),
                n => format!("{name}{n}"),
            })
        })
        .collect()
}

/// A generic device's kind (ADR 0018 amendment of 2026-12-12, `SPEC.md` §5.1 Profiles): a
/// joystick node makes it a controller. Otherwise a mouse node alone on its USB interface (no
/// other node udev classes there) makes it a mouse: a mouse, or a mouse dongle whose keyboard
/// interface comes first. Otherwise the first node, in the device's node order (the kernel's, so
/// USB interface 0 first), that udev classes as a mouse or a keyboard decides, the mouse class
/// first on a node with both; with neither, a keyboard. So a keyboard whose mouse collection
/// shares an interface with its other collections (many Sinowealth-based boards) is a keyboard.
pub fn generic_kind(nodes: &[NodeFacts]) -> Kind {
    if nodes
        .iter()
        .any(|n| n.capabilities.contains(&Capability::Joystick))
    {
        return Kind::Controller;
    }
    let classed = |n: &&NodeFacts| !n.hidraw && !n.capabilities.is_empty();
    let lone_mouse = nodes.iter().filter(classed).any(|n| {
        n.capabilities.contains(&Capability::Mouse)
            && n.interface.is_some()
            && nodes
                .iter()
                .filter(classed)
                .filter(|m| m.interface == n.interface)
                .count()
                == 1
    });
    if lone_mouse {
        return Kind::Mouse;
    }
    nodes
        .iter()
        .find_map(|n| {
            if n.capabilities.contains(&Capability::Mouse) {
                Some(Kind::Mouse)
            } else if n.capabilities.contains(&Capability::Keyboard) {
                Some(Kind::Keyboard)
            } else {
                None
            }
        })
        .unwrap_or(Kind::Keyboard)
}

/// One node of a device, as a generic definition is built from it: its facts (for its role)
/// and the codes its evdev capabilities list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeCodes {
    pub facts: NodeFacts,
    /// `EV_KEY` codes.
    pub keys: BTreeSet<u16>,
    /// `EV_REL` codes.
    pub rel: BTreeSet<u16>,
    /// `EV_ABS` codes.
    pub abs: BTreeSet<u16>,
}

const REL_HWHEEL: u16 = 0x06;
const REL_WHEEL: u16 = 0x08;
const REL_WHEEL_HI_RES: u16 = 0x0b;
const REL_HWHEEL_HI_RES: u16 = 0x0c;
const ABS_Z: u16 = 0x02;
const ABS_RZ: u16 = 0x05;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;

impl NodeCodes {
    /// The code parts of its input ids (`SPEC.md` §6.5 Input id), in a fixed order: every named
    /// key and button (not `KEY_RESERVED`); each direction of the wheels (`REL_WHEEL_HI_RES`
    /// counts as `REL_WHEEL`); on a joystick node, the d-pad's hat directions and the triggers
    /// (`ABS_Z`, `ABS_RZ`), the axes the engine takes as buttons. Sticks and pointer motion
    /// aren't inputs.
    pub fn input_codes(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .keys
            .iter()
            .filter(|c| **c != 0)
            .filter_map(|c| Code::new(EventType::Key, *c).name())
            .map(str::to_owned)
            .collect();
        for (axis, hires, name) in [
            (REL_WHEEL, REL_WHEEL_HI_RES, "REL_WHEEL"),
            (REL_HWHEEL, REL_HWHEEL_HI_RES, "REL_HWHEEL"),
        ] {
            if self.rel.contains(&axis) || self.rel.contains(&hires) {
                out.push(format!("{name}+"));
                out.push(format!("{name}-"));
            }
        }
        if self.facts.capabilities.contains(&Capability::Joystick) {
            for (axis, name) in [(ABS_HAT0Y, "ABS_HAT0Y"), (ABS_HAT0X, "ABS_HAT0X")] {
                if self.abs.contains(&axis) {
                    out.push(format!("{name}-"));
                    out.push(format!("{name}+"));
                }
            }
            for (axis, name) in [(ABS_Z, "ABS_Z"), (ABS_RZ, "ABS_RZ")] {
                if self.abs.contains(&axis) {
                    out.push(name.to_owned());
                }
            }
        }
        out
    }
}

impl Definition {
    /// A new generic definition built from a device's nodes, in the device's node order
    /// (ADR 0018): `name` is its first node's evdev name, one `[[match]]` with its bus, vendor
    /// and product, and one `[[nodes]]` entry per role with the codes of every node of that
    /// role (sibling nodes share one). Nodes without a role or a udev class, and roles without
    /// codes, are left out.
    pub fn build_generic(bus: Bus, vid: u16, pid: u16, name: &str, nodes: &[NodeCodes]) -> Self {
        let facts: Vec<NodeFacts> = nodes.iter().map(|n| n.facts.clone()).collect();
        let mut def = Definition {
            id: generic_type_id(bus, vid, pid, name),
            name: if name.trim().is_empty() {
                // `name` can't be empty (the check refuses it); a nameless node is rare.
                format!("{bus} {vid:04x}:{pid:04x}")
            } else {
                name.to_owned()
            },
            kind: generic_kind(&facts),
            generic: true,
            module: None,
            serial_unreliable: false,
            inputs: Vec::new(),
            matches: vec![Match { bus, vid, pid }],
            roles: Default::default(),
            variants: Default::default(),
            dpi: None,
            virtual_pad: None,
            xbox_type: false,
            nodes: Vec::new(),
            aliases: Default::default(),
            unlock_name: None,
            quick_record_suggestion: None,
        };
        for (node, role) in nodes.iter().zip(generic_roles(&facts)) {
            let Some(role) = role else { continue };
            // A node udev doesn't class is never opened (`SPEC.md` §6.3): no inputs.
            if !node.facts.hidraw && node.facts.capabilities.is_empty() {
                continue;
            }
            let codes = node.input_codes();
            if !codes.is_empty() {
                def.add_codes(&role, &codes);
            }
        }
        def
    }

    /// Adds codes to a generic role (the role too, if new), after the ones it has. Returns
    /// whether anything was added.
    fn add_codes(&mut self, role: &str, codes: &[String]) -> bool {
        let at = match self.nodes.iter().position(|n| n.role == role) {
            Some(i) => i,
            None => {
                self.nodes.push(GenericNode {
                    role: role.to_owned(),
                    codes: Vec::new(),
                });
                self.nodes.len() - 1
            }
        };
        let node = &mut self.nodes[at];
        let before = node.codes.len();
        for c in codes {
            if !node.codes.contains(c) {
                node.codes.push(c.clone());
            }
        }
        node.codes.len() != before
    }

    /// Merges what a device has now into a stored generic definition (`SPEC.md` §6.5): the
    /// codes and roles of `now` that this one lacks are added after its own; none is removed,
    /// and its name and `[[match]]` stay. Its kind becomes the device's, as the service always
    /// takes a generic device's kind from its nodes (ADR 0018 amendment of 2026-12-12: a file
    /// written under the older kind rule follows the new one). Returns whether anything changed.
    pub fn merge(&mut self, now: &Definition) -> bool {
        let mut changed = self.kind != now.kind;
        self.kind = now.kind;
        for node in &now.nodes {
            changed |= self.add_codes(&node.role, &node.codes);
        }
        changed
    }

    /// Adds input ids (`<role>/<code>`) a generic definition lacks: the inputs presets and
    /// Global buttons map, kept when a broken type file is rebuilt from a device that lacks
    /// them (`SPEC.md` §5.2 Emergency stop and failures). Ids that aren't valid input ids are
    /// skipped. Returns whether anything was added.
    pub fn add_input_ids<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>) -> bool {
        let mut changed = false;
        for id in ids {
            if ic_codes::InputId::parse(id).is_err() {
                continue;
            }
            if let Some((role, code)) = id.split_once('/') {
                changed |= self.add_codes(role, &[code.to_owned()]);
            }
        }
        changed
    }

    /// A generic definition as a type file (the ADR 0018 format, read back by
    /// [`Definition::parse`]). With `existing`, the stored file's text: it is kept as it is,
    /// comments included, and only gains the codes and roles it lacks (`SPEC.md` §6.5: a
    /// rewritten hand-edited file keeps its comments). An `existing` text that can't be edited
    /// that way is replaced by a fresh one.
    pub fn to_toml(&self, existing: Option<&str>) -> String {
        if let Some(text) = existing
            && let Some(grown) = self.grow(text)
        {
            return grown;
        }
        let mut out = String::new();
        let _ = writeln!(out, "version = {}", crate::FORMAT_VERSION);
        let _ = writeln!(out, "name = {}", toml_edit::Value::from(self.name.as_str()));
        let _ = writeln!(out, "kind = \"{}\"", self.kind_name());
        out.push_str("generic = true\n");
        for node in &self.nodes {
            let _ = write!(out, "\n[[nodes]]\nrole = \"{}\"\ncodes = [", node.role);
            for (i, code) in node.codes.iter().enumerate() {
                out.push_str(if i % 6 == 0 { "\n  " } else { " " });
                let _ = write!(out, "\"{code}\",");
            }
            out.push_str(if node.codes.is_empty() {
                "]\n"
            } else {
                "\n]\n"
            });
        }
        for m in &self.matches {
            let _ = write!(
                out,
                "\n[[match]]\nbus = \"{}\"\nvid = 0x{:04x}\npid = 0x{:04x}\n",
                m.bus, m.vid, m.pid
            );
        }
        out
    }

    fn kind_name(&self) -> &'static str {
        match self.kind {
            Kind::Mouse => "mouse",
            Kind::Keyboard => "keyboard",
            Kind::Controller => "controller",
        }
    }

    /// `existing` with this definition's missing codes and roles added and its kind, or `None`
    /// when it isn't TOML or its `kind` or `nodes` isn't something this can edit.
    fn grow(&self, existing: &str) -> Option<String> {
        use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, Value};
        let mut doc: DocumentMut = existing.parse().ok()?;
        // The kind in place, its comment kept.
        if let Some(item) = doc.get_mut("kind") {
            let value = item.as_value_mut()?;
            if value.as_str() != Some(self.kind_name()) {
                let decor = value.decor().clone();
                *value = Value::from(self.kind_name());
                *value.decor_mut() = decor;
            }
        }
        let missing = |codes: &Array, node: &GenericNode| -> Vec<String> {
            let have: BTreeSet<&str> = codes.iter().filter_map(Value::as_str).collect();
            node.codes
                .iter()
                .filter(|c| !have.contains(c.as_str()))
                .cloned()
                .collect()
        };
        let table = |node: &GenericNode| {
            let mut t = Table::new();
            t["role"] = toml_edit::value(node.role.as_str());
            t["codes"] = toml_edit::value(Array::from_iter(node.codes.iter()));
            t
        };
        match doc.get_mut("nodes") {
            None => {
                let mut tables = ArrayOfTables::new();
                for node in &self.nodes {
                    tables.push(table(node));
                }
                if !tables.is_empty() {
                    doc.insert("nodes", Item::ArrayOfTables(tables));
                }
            }
            Some(Item::ArrayOfTables(tables)) => {
                for node in &self.nodes {
                    let found = tables
                        .iter_mut()
                        .find(|t| t.get("role").and_then(Item::as_str) == Some(node.role.as_str()));
                    match found {
                        Some(t) => {
                            let codes = t.get_mut("codes")?.as_array_mut()?;
                            for c in missing(codes, node) {
                                codes.push(c);
                            }
                        }
                        None => tables.push(table(node)),
                    }
                }
            }
            Some(Item::Value(Value::Array(list))) => {
                for node in &self.nodes {
                    let found = list.iter_mut().find_map(|v| {
                        let t = v.as_inline_table_mut()?;
                        (t.get("role").and_then(Value::as_str) == Some(node.role.as_str()))
                            .then_some(t)
                    });
                    match found {
                        Some(t) => {
                            let codes = t.get_mut("codes")?.as_array_mut()?;
                            for c in missing(codes, node) {
                                codes.push(c);
                            }
                        }
                        None => {
                            let mut t = InlineTable::new();
                            t.insert("role", node.role.as_str().into());
                            t.insert("codes", Value::Array(Array::from_iter(node.codes.iter())));
                            list.push(t);
                        }
                    }
                }
            }
            Some(_) => return None,
        }
        Some(doc.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_ids() {
        assert_eq!(
            generic_type_id(Bus::USB, 0x046d, 0x4091, "x"),
            "usb-046d-4091"
        );
        assert_eq!(
            generic_type_id(Bus(0x1c), 0xabcd, 1, "x"),
            "bus1c-abcd-0001"
        );
        assert_eq!(
            generic_type_id(Bus::I8042, 0, 0, "AT Translated Set 2 keyboard"),
            "i8042-0000-0000-at-translated-set-2-keyboard"
        );
    }

    #[test]
    fn long_names_are_cut_with_a_hash() {
        let name = "A very long device name that goes on and on, well past the limit of ids";
        let id = generic_type_id(Bus::HOST, 0, 0, name);
        assert_eq!(id.len(), MAX_ID);
        assert!(
            id.starts_with("host-0000-0000-a-very-long-device-name-that-"),
            "{id}"
        );
        let other = generic_type_id(Bus::HOST, 0, 0, &name.replace("ids", "IDs!"));
        assert_ne!(id, other, "the hash tells cut names apart");
        assert_eq!(fnv1a(""), 0x811c_9dc5);
        assert_eq!(fnv1a("a"), 0xe40c_292c);
    }

    #[test]
    fn roles() {
        let node = |interface, caps: &[Capability]| NodeFacts {
            hidraw: false,
            interface,
            capabilities: caps.iter().copied().collect(),
        };
        let hidraw = NodeFacts {
            hidraw: true,
            interface: Some(1),
            ..NodeFacts::default()
        };
        let roles = generic_roles(&[
            node(Some(2), &[Capability::Keyboard]),
            node(None, &[Capability::Keyboard, Capability::Keys]),
            node(None, &[Capability::Keys]),
            node(None, &[Capability::Keyboard]),
            node(None, &[Capability::Mouse, Capability::Keyboard]),
            node(None, &[Capability::Joystick]),
            node(None, &[]),
            hidraw,
        ]);
        let expected = ["if2", "kbd", "keys", "kbd2", "mouse", "pad"];
        let expected: Vec<Option<String>> = expected
            .iter()
            .map(|s| Some(s.to_string()))
            .chain([None, None])
            .collect();
        assert_eq!(roles, expected);
    }

    fn node(interface: Option<u8>, caps: &[Capability]) -> NodeCodes {
        NodeCodes {
            facts: NodeFacts {
                hidraw: false,
                interface,
                capabilities: caps.iter().copied().collect(),
            },
            ..NodeCodes::default()
        }
    }

    fn codes(def: &Definition) -> Vec<(String, Vec<String>)> {
        def.nodes
            .iter()
            .map(|n| (n.role.clone(), n.codes.clone()))
            .collect()
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// An MMO mouse: buttons and wheels on interface 0 (with hi-res wheels and pointer axes),
    /// two sibling keyboard nodes on interface 2, and a hidraw node.
    fn mouse() -> Vec<NodeCodes> {
        let mut main = node(Some(0), &[Capability::Mouse]);
        main.keys = [0x110, 0x111, 0x112, 0x113].into();
        main.rel = [0x00, 0x01, 0x08, 0x0b, 0x0c].into(); // X, Y, WHEEL, both HI_RES
        let mut keys = node(Some(2), &[Capability::Keyboard]);
        keys.keys = [0, 2, 3].into(); // KEY_RESERVED, KEY_1, KEY_2
        let mut sibling = node(Some(2), &[Capability::Keys]);
        sibling.keys = [3, 4, 113].into(); // KEY_2, KEY_3, KEY_MUTE
        let hidraw = NodeCodes {
            facts: NodeFacts {
                hidraw: true,
                interface: Some(1),
                ..NodeFacts::default()
            },
            ..NodeCodes::default()
        };
        vec![main, keys, sibling, hidraw]
    }

    #[test]
    fn nodes_udev_does_not_class_have_no_inputs() {
        // A Royal Kludge board's interface 1: a key node, then its *System Multi Axis* node (one
        // button, a dial and absolute axes, but no udev class), which is never opened.
        let mut keys = node(Some(1), &[Capability::Keys]);
        keys.keys = [113].into(); // KEY_MUTE
        let mut multi_axis = node(Some(1), &[]);
        multi_axis.keys = [0x100].into(); // BTN_0
        let def = Definition::build_generic(Bus::USB, 0x258a, 0x0150, "KB", &[keys, multi_axis]);
        assert_eq!(codes(&def), [("if1".into(), strings(&["KEY_MUTE"]))]);
    }

    #[test]
    fn building_a_mouse() {
        let def = Definition::build_generic(Bus::USB, 0x1234, 0x5678, "Some Mouse", &mouse());
        assert_eq!(def.id, "usb-1234-5678");
        assert!(def.generic);
        assert_eq!(def.kind, Kind::Mouse);
        assert_eq!(def.name, "Some Mouse");
        assert!(def.matches(Bus::USB, 0x1234, 0x5678));
        assert_eq!(
            codes(&def),
            [
                (
                    "if0".into(),
                    strings(&[
                        "BTN_LEFT",
                        "BTN_RIGHT",
                        "BTN_MIDDLE",
                        "BTN_SIDE",
                        "REL_WHEEL+",
                        "REL_WHEEL-",
                        "REL_HWHEEL+",
                        "REL_HWHEEL-",
                    ])
                ),
                // Siblings share the role; no KEY_RESERVED, no duplicate.
                (
                    "if2".into(),
                    strings(&["KEY_1", "KEY_2", "KEY_3", "KEY_MUTE"])
                ),
            ]
        );
    }

    #[test]
    fn building_a_pad_and_a_keyboard() {
        let mut pad = node(None, &[Capability::Joystick]);
        pad.keys = [0x130, 0x131, 0x13a].into(); // SOUTH, EAST, SELECT
        pad.abs = [0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x10, 0x11].into();
        let def = Definition::build_generic(Bus::BLUETOOTH, 0x2dc8, 1, "Pad", &[pad]);
        assert_eq!(def.kind, Kind::Controller);
        assert_eq!(
            codes(&def),
            [(
                "pad".into(),
                // Sticks (ABS_X, ABS_Y, ABS_RX, ABS_RY) aren't inputs.
                strings(&[
                    "BTN_SOUTH",
                    "BTN_EAST",
                    "BTN_SELECT",
                    "ABS_HAT0Y-",
                    "ABS_HAT0Y+",
                    "ABS_HAT0X-",
                    "ABS_HAT0X+",
                    "ABS_Z",
                    "ABS_RZ",
                ])
            )]
        );
        // Absolute axes of a node that isn't a joystick aren't inputs (a tablet, a touchpad).
        let mut kbd = node(None, &[Capability::Keyboard]);
        kbd.keys = [30].into();
        kbd.abs = [0x02].into();
        let def = Definition::build_generic(Bus::I8042, 0, 0, "AT keyboard", &[kbd]);
        assert_eq!(def.kind, Kind::Keyboard);
        assert_eq!(def.id, "i8042-0000-0000-at-keyboard");
        assert_eq!(codes(&def), [("kbd".into(), strings(&["KEY_A"]))]);
    }

    #[test]
    fn type_files_round_trip() {
        let def = Definition::build_generic(
            Bus::USB,
            0x1234,
            0x5678,
            "Some \"Quoted\" Mouse \\ 2",
            &mouse(),
        );
        let text = def.to_toml(None);
        assert!(text.contains("[[nodes]]\nrole = \"if0\""), "{text}");
        let back = Definition::parse(&def.id, &text).unwrap();
        assert!(back.generic);
        assert_eq!(back.name, def.name);
        assert_eq!(back.kind, def.kind);
        assert_eq!(back.matches, def.matches);
        assert_eq!(back.nodes, def.nodes);
        assert_eq!(back.to_toml(None), text, "stable");
        // A pad's file too, and a role with more codes than one line holds.
        let mut pad = node(None, &[Capability::Joystick]);
        pad.keys = (0x130..=0x13e).collect();
        pad.abs = [0x10, 0x11].into();
        let def = Definition::build_generic(Bus::VIRTUAL, 0x045e, 0x0b12, "Pad", &[pad]);
        let back = Definition::parse(&def.id, &def.to_toml(None)).unwrap();
        assert_eq!(back.nodes, def.nodes);
        assert_eq!(back.kind, Kind::Controller);
    }

    #[test]
    fn merging_adds_and_never_removes() {
        let all = mouse();
        let mut stored = Definition::build_generic(Bus::USB, 0x1234, 0x5678, "Old name", &all[..1]);
        stored.nodes[0].codes.push("BTN_TASK".into()); // seen before, gone now
        let now = Definition::build_generic(Bus::USB, 0x1234, 0x5678, "New name", &all);
        assert!(stored.merge(&now));
        assert_eq!(stored.name, "Old name");
        assert_eq!(stored.nodes[0].codes[8], "BTN_TASK", "kept, in its place");
        assert_eq!(stored.nodes[0].codes.len(), 9);
        assert_eq!(stored.nodes[1].role, "if2");
        assert!(!stored.merge(&now), "nothing new");
        // Mapped inputs a rebuilt file keeps.
        assert!(stored.add_input_ids(["if5/KEY_F1", "nonsense", "if0/BTN_LEFT"]));
        assert_eq!(codes(&stored)[2], ("if5".into(), strings(&["KEY_F1"])));
    }

    #[test]
    fn a_lone_mouse_interface_then_the_first_node_decides_the_kind() {
        use Capability::{Joystick, Keyboard, Keys, Mouse};
        // (USB interface, classes) per node, in node order.
        let kind = |nodes: &[(Option<u8>, &[Capability])]| {
            let facts: Vec<NodeFacts> = nodes
                .iter()
                .map(|(interface, caps)| node(*interface, caps).facts)
                .collect();
            generic_kind(&facts)
        };
        // The devices of a test on Bazzite and of the reference machine (`--list`).
        // A Royal Kludge board: a keyboard on interface 0, then interface 1's unclassed,
        // system, consumer, unclassed, keyboard, mouse and multi-axis (unclassed) nodes.
        let rk: &[(Option<u8>, &[Capability])] = &[
            (Some(0), &[Keyboard, Keys]),
            (Some(1), &[]),
            (Some(1), &[Keys]),
            (Some(1), &[Keys]),
            (Some(1), &[]),
            (Some(1), &[Keyboard, Keys]),
            (Some(1), &[Mouse]),
            (Some(1), &[]),
        ];
        assert_eq!(kind(rk), Kind::Keyboard);
        // A mouse dongle with its keyboard and consumer interfaces first.
        let dongle: &[(Option<u8>, &[Capability])] = &[
            (Some(0), &[Keyboard, Keys]),
            (Some(1), &[Keys]),
            (Some(2), &[Mouse]),
        ];
        assert_eq!(kind(dongle), Kind::Mouse);
        // An MMO mouse (the Naga's layout): an unclassed node beside interface 1's keys.
        let mmo: &[(Option<u8>, &[Capability])] = &[
            (Some(0), &[Mouse]),
            (Some(1), &[Keyboard, Keys]),
            (Some(1), &[]),
            (Some(2), &[Keyboard, Keys]),
        ];
        assert_eq!(kind(mmo), Kind::Mouse);
        // A receiver's mouse whose node has keys too, and a KVM's two absolute mice.
        assert_eq!(kind(&[(Some(1), &[Mouse, Keys])]), Kind::Mouse);
        assert_eq!(
            kind(&[(Some(0), &[Mouse]), (Some(1), &[Mouse])]),
            Kind::Mouse
        );
        // Keyboards (a YubiKey too).
        assert_eq!(kind(&[(Some(1), &[Keyboard, Keys])]), Kind::Keyboard);
        // Without interfaces (Bluetooth): the first classed node, unclassed and key nodes skipped.
        assert_eq!(
            kind(&[(None, &[Keyboard]), (None, &[Mouse])]),
            Kind::Keyboard
        );
        assert_eq!(
            kind(&[
                (None, &[]),
                (None, &[Keys]),
                (None, &[Mouse]),
                (None, &[Keyboard])
            ]),
            Kind::Mouse
        );
        // A mouse sharing its interface with a keyboard comes after it: a keyboard.
        assert_eq!(
            kind(&[(Some(0), &[Keyboard]), (Some(0), &[Mouse])]),
            Kind::Keyboard
        );
        // A joystick node anywhere: a controller.
        assert_eq!(
            kind(&[
                (Some(0), &[Keyboard]),
                (Some(1), &[Mouse]),
                (Some(2), &[Joystick])
            ]),
            Kind::Controller
        );
        // Nothing classed mouse or keyboard: a keyboard (media keys, a power button).
        assert_eq!(kind(&[(Some(0), &[Keys])]), Kind::Keyboard);
        assert_eq!(kind(&[]), Kind::Keyboard);
    }

    #[test]
    fn a_stored_file_takes_the_kind_the_device_has_now() {
        // Written under the older rule (any mouse node made a mouse), with a comment.
        let mut keyboard = node(Some(0), &[Capability::Keyboard]);
        keyboard.keys = [2, 3].into();
        // Its mouse shares interface 1 with its consumer keys.
        let mut consumer = node(Some(1), &[Capability::Keys]);
        consumer.keys = [113].into();
        let mut pointer = node(Some(1), &[Capability::Mouse]);
        pointer.keys = [0x110].into();
        let now = Definition::build_generic(
            Bus::USB,
            0x258a,
            0x0001,
            "Gaming KB",
            &[keyboard, consumer, pointer],
        );
        assert_eq!(now.kind, Kind::Keyboard);
        let old = now
            .to_toml(None)
            .replace("kind = \"keyboard\"", "kind = \"mouse\" # as found");
        let mut stored = Definition::parse("usb-258a-0001", &old).unwrap();
        assert_eq!(stored.kind, Kind::Mouse);
        assert!(stored.merge(&now), "the kind changed");
        assert_eq!(stored.kind, Kind::Keyboard);
        let text = stored.to_toml(Some(&old));
        assert!(text.contains("kind = \"keyboard\" # as found"), "{text}");
        let back = Definition::parse("usb-258a-0001", &text).unwrap();
        assert_eq!((back.kind, back.nodes), (stored.kind, stored.nodes.clone()));
        assert!(!stored.merge(&now), "nothing new");
    }

    #[test]
    fn growing_a_stored_file_keeps_its_comments() {
        let all = mouse();
        let old = Definition::build_generic(Bus::USB, 0x1234, 0x5678, "Mouse", &all[..1]);
        let text = format!("# my notes\n{}", old.to_toml(None));
        let mut grown = Definition::parse("usb-1234-5678", &text).unwrap();
        let mut now = Definition::build_generic(Bus::USB, 0x1234, 0x5678, "Mouse", &all);
        now.nodes[0].codes.push("BTN_EXTRA".into());
        assert!(grown.merge(&now));
        let new_text = grown.to_toml(Some(&text));
        assert!(new_text.starts_with("# my notes\n"), "{new_text}");
        let back = Definition::parse("usb-1234-5678", &new_text).unwrap();
        assert_eq!(back.nodes, grown.nodes);
        // The inline form of ADR 0018's example grows too.
        let inline = "version = 1\nname = \"M\"\nkind = \"mouse\"\ngeneric = true # hi\n\
                      nodes = [ { role = \"if0\", codes = [\"BTN_LEFT\"] } ]\n\
                      [[match]]\nbus = \"usb\"\nvid = 0x1234\npid = 0x5678\n";
        let mut def = Definition::parse("usb-1234-5678", inline).unwrap();
        def.merge(&now);
        let new_text = def.to_toml(Some(inline));
        assert!(new_text.contains("# hi"), "{new_text}");
        assert_eq!(
            Definition::parse("usb-1234-5678", &new_text).unwrap().nodes,
            def.nodes
        );
    }
}
