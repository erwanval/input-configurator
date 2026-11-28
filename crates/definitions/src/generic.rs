//! Generic types: their ids and their nodes' roles (ADR 0018).

use crate::{Bus, Capability, NodeFacts};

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
}
