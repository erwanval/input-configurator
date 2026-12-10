//! The definitions and virtual pad identities shipped in `data/`, embedded at build time.

use std::sync::OnceLock;

use crate::{Bus, Definition, VirtualPad};

/// `(type id, file contents)`. Adding a device: its file here, nothing else in code (ADR 0018).
const DEVICES: &[(&str, &str)] = &[
    (
        "logitech-g910",
        include_str!("../../../data/devices/logitech-g910.toml"),
    ),
    (
        "razer-naga-trinity",
        include_str!("../../../data/devices/razer-naga-trinity.toml"),
    ),
    (
        "xbox-one-controller",
        include_str!("../../../data/devices/xbox-one-controller.toml"),
    ),
];

const VIRTUAL_PADS: &[(&str, &str)] = &[(
    "xbox360",
    include_str!("../../../data/virtual-pads/xbox360.toml"),
)];

/// Every shipped definition. A shipped file that doesn't parse is a bug caught by the tests.
pub fn shipped() -> &'static [Definition] {
    static ALL: OnceLock<Vec<Definition>> = OnceLock::new();
    ALL.get_or_init(|| {
        DEVICES
            .iter()
            .map(|(id, text)| {
                Definition::parse(id, text)
                    .unwrap_or_else(|e| panic!("data/devices/{id}.toml: {e}"))
            })
            .collect()
    })
}

/// The shipped definition for a device's ids, if there is one.
pub fn shipped_for(bus: Bus, vid: u16, pid: u16) -> Option<&'static Definition> {
    shipped().iter().find(|d| d.matches(bus, vid, pid))
}

/// `(type id or generic drawing name, SVG)` (ADR 0018). Placeholders until ROADMAP M6. The
/// texts are also what exports carry (`SPEC.md` §5.1 Export), so they're built in without the
/// `drawings` feature too.
const DRAWINGS: &[(&str, &str)] = &[
    (
        "logitech-g910",
        include_str!("../../../data/devices/logitech-g910.svg"),
    ),
    (
        "razer-naga-trinity",
        include_str!("../../../data/devices/razer-naga-trinity.svg"),
    ),
    (
        "xbox-one-controller",
        include_str!("../../../data/devices/xbox-one-controller.svg"),
    ),
    (
        "generic-keyboard",
        include_str!("../../../data/devices/generic-keyboard.svg"),
    ),
    (
        "generic-mouse",
        include_str!("../../../data/devices/generic-mouse.svg"),
    ),
    (
        "generic-controller",
        include_str!("../../../data/devices/generic-controller.svg"),
    ),
];

#[cfg(feature = "drawings")]
fn drawings() -> &'static [(&'static str, crate::Drawing)] {
    static ALL: OnceLock<Vec<(&'static str, crate::Drawing)>> = OnceLock::new();
    ALL.get_or_init(|| {
        DRAWINGS
            .iter()
            .map(|(id, text)| {
                let d = crate::Drawing::parse(text)
                    .unwrap_or_else(|e| panic!("data/devices/{id}.svg: {e}"));
                (*id, d)
            })
            .collect()
    })
}

/// A shipped type's own drawing, if it has one.
#[cfg(feature = "drawings")]
pub fn shipped_drawing(type_id: &str) -> Option<&'static crate::Drawing> {
    drawings()
        .iter()
        .find(|(id, _)| *id == type_id)
        .map(|(_, d)| d)
}

/// The generic drawing for a kind: inputs named by standard code (`data-code`).
#[cfg(feature = "drawings")]
pub fn generic_drawing(kind: crate::Kind) -> &'static crate::Drawing {
    let id = match kind {
        crate::Kind::Keyboard => "generic-keyboard",
        crate::Kind::Mouse => "generic-mouse",
        crate::Kind::Controller => "generic-controller",
    };
    shipped_drawing(id).expect("generic drawings are shipped")
}

/// A shipped type's definition file and drawing, as written in `data/devices/`: what an export
/// carries for it (`SPEC.md` §5.1 Export: "every exported type's definition, shipped ones
/// included").
pub fn shipped_source(type_id: &str) -> Option<(&'static str, Option<&'static str>)> {
    let (_, text) = DEVICES.iter().find(|(id, _)| *id == type_id)?;
    let svg = DRAWINGS
        .iter()
        .find(|(id, _)| *id == type_id)
        .map(|(_, s)| *s);
    Some((text, svg))
}

pub fn shipped_virtual_pad(id: &str) -> Option<VirtualPad> {
    let (id, text) = VIRTUAL_PADS.iter().find(|(i, _)| *i == id)?;
    Some(VirtualPad::parse(id, text).unwrap_or_else(|e| panic!("data/virtual-pads/{id}.toml: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Capability, NodeFacts};

    #[cfg(feature = "drawings")]
    #[test]
    fn every_drawing_parses_and_matches_its_definition() {
        for def in shipped() {
            let d = shipped_drawing(&def.id).unwrap_or_else(|| panic!("{} has no drawing", def.id));
            d.check_against(def)
                .unwrap_or_else(|e| panic!("data/devices/{}.svg: {e}", def.id));
        }
        for kind in [
            crate::Kind::Keyboard,
            crate::Kind::Mouse,
            crate::Kind::Controller,
        ] {
            generic_drawing(kind).check_generic().unwrap();
        }
        let naga = shipped_drawing("razer-naga-trinity").unwrap();
        assert_eq!(
            naga.views.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(),
            ["top", "side"]
        );
        let side = naga.view("side").unwrap();
        let count = |v: &str| {
            side.inputs
                .iter()
                .filter(|i| i.variant.as_deref() == Some(v))
                .count()
        };
        assert_eq!(
            (count("side12"), count("side7"), count("side2")),
            (12, 7, 0)
        );
        // Every listed input of a shipped type is drawn, so none is reachable only by press to find.
        for def in shipped() {
            let d = shipped_drawing(&def.id).unwrap();
            for input in &def.inputs {
                let key = crate::InputKey::Id(input.id.clone());
                let drawn = d.views.iter().flat_map(|v| &v.inputs).any(|i| i.key == key);
                assert!(drawn, "{}: `{}` isn't drawn", def.id, input.id);
            }
        }
    }

    #[test]
    fn every_shipped_file_parses() {
        assert_eq!(shipped().len(), DEVICES.len());
        for (id, _) in VIRTUAL_PADS {
            shipped_virtual_pad(id).unwrap();
        }
        for def in shipped() {
            assert!(!def.generic, "{}", def.id);
            if let Some(pad) = &def.virtual_pad {
                assert!(
                    shipped_virtual_pad(pad).is_some(),
                    "{}: no pad {pad}",
                    def.id
                );
            }
        }
    }

    #[test]
    fn no_two_definitions_match_the_same_ids() {
        let mut seen = std::collections::BTreeSet::new();
        for def in shipped() {
            for m in &def.matches {
                assert!(
                    seen.insert((m.bus, m.vid, m.pid)),
                    "{}: {m:?} twice",
                    def.id
                );
            }
        }
    }

    #[test]
    fn shipped_ids_never_look_generic() {
        for def in shipped() {
            let prefix = def.id.split('-').next().unwrap();
            assert!(crate::Bus::parse(prefix).is_none(), "{}", def.id);
        }
    }

    fn evdev(interface: Option<u8>, caps: &[Capability]) -> NodeFacts {
        NodeFacts {
            hidraw: false,
            interface,
            capabilities: caps.iter().copied().collect(),
        }
    }

    fn hidraw(interface: u8) -> NodeFacts {
        NodeFacts {
            hidraw: true,
            interface: Some(interface),
            ..NodeFacts::default()
        }
    }

    /// Node layouts read on the reference machine (spikes/README.md, ADR 0018).
    #[test]
    fn reference_devices_roles() {
        let naga = shipped_for(Bus::USB, 0x1532, 0x0067).unwrap();
        assert_eq!(
            naga.role_for(&evdev(Some(0), &[Capability::Mouse])),
            Some("main")
        );
        assert_eq!(
            naga.role_for(&evdev(Some(1), &[Capability::Keyboard])),
            Some("extra")
        );
        assert_eq!(
            naga.role_for(&evdev(Some(1), &[Capability::Keys])),
            Some("extra")
        );
        assert_eq!(
            naga.role_for(&evdev(Some(2), &[Capability::Keyboard])),
            Some("side")
        );
        assert_eq!(naga.role_for(&hidraw(1)), Some("panel"));
        assert_eq!(naga.role_for(&hidraw(0)), Some("dpi"));
        assert_eq!(naga.role_for(&hidraw(2)), None);
        assert_eq!(naga.default_variant("side"), Some("side12"));

        let g910 = shipped_for(Bus::USB, 0x046d, 0xc335).unwrap();
        assert_eq!(
            g910.role_for(&evdev(Some(0), &[Capability::Keyboard])),
            Some("keys")
        );
        assert_eq!(
            g910.role_for(&evdev(Some(1), &[Capability::Keyboard])),
            Some("extra")
        );
        assert_eq!(g910.role_for(&hidraw(1)), Some("hidpp"));

        let pad = shipped_for(Bus::VIRTUAL, 0x045e, 0x02ea).unwrap();
        assert_eq!(
            pad.role_for(&evdev(None, &[Capability::Joystick])),
            Some("pad")
        );
    }
}
