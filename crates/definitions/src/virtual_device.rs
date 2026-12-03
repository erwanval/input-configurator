//! The virtual keyboard/mouse each physical device gets (`SPEC.md` §5.2 Virtual devices,
//! ADR 0005, ADR 0018): its name, ids, `phys` and fixed full capability set.

use ic_codes::{Code, EventType};

pub const BUS_VIRTUAL: u16 = 0x06;
/// Every own device's `phys` starts with it; the service never opens those (ADR 0005).
pub const OWN_PHYS: &str = "input-configurator/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualDevice {
    pub name: String,
    pub bus: u16,
    pub vid: u16,
    pub pid: u16,
    pub phys: String,
    pub keys: Vec<u16>,
    pub rel: Vec<u16>,
    pub leds: Vec<u16>,
}

/// Key codes left out so udev and game libraries never take it for a pad or a tablet:
/// `BTN_MISC`, joystick and gamepad buttons, tablet codes, `BTN_WHEEL`, `BTN_DPAD_*` and
/// `BTN_TRIGGER_HAPPY*`.
const LEFT_OUT: [(u16, u16); 6] = [
    (0x100, 0x10f),
    (0x120, 0x13f),
    (0x140, 0x14f),
    (0x150, 0x15f),
    (0x220, 0x223),
    (0x2c0, 0x2e7),
];
const KEY_ESC: u16 = 1;
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const REL_X: u16 = 0x00;
const REL_Y: u16 = 0x01;
const LED_NUML: u16 = 0;
const LED_CAPSL: u16 = 1;
const LED_SCROLLL: u16 = 2;

impl VirtualDevice {
    /// The virtual device of a physical device: `<type name>[ <slot>] (Input Configurator)`,
    /// the slot number from slot 2 on, `BUS_VIRTUAL` with the real vendor and product.
    pub fn for_device(type_name: &str, type_id: &str, slot: u32, vid: u16, pid: u16) -> Self {
        let name = if slot >= 2 {
            format!("{type_name} {slot} (Input Configurator)")
        } else {
            format!("{type_name} (Input Configurator)")
        };
        let keys = Code::all(EventType::Key)
            .map(|(c, _)| c.code)
            .filter(|&c| c >= KEY_ESC && !LEFT_OUT.iter().any(|&(a, b)| (a..=b).contains(&c)))
            .collect::<std::collections::BTreeSet<u16>>()
            .into_iter()
            .collect();
        let rel = Code::all(EventType::Rel)
            .map(|(c, _)| c.code)
            .collect::<std::collections::BTreeSet<u16>>()
            .into_iter()
            .collect();
        VirtualDevice {
            name,
            bus: BUS_VIRTUAL,
            vid,
            pid,
            phys: format!("{OWN_PHYS}dev/{type_id}/{slot}"),
            keys,
            rel,
            leds: vec![LED_NUML, LED_CAPSL, LED_SCROLLL],
        }
    }

    /// The macro pointer, for macros' relative moves (`SPEC.md` §5.2 Virtual devices): the left,
    /// right and middle buttons, so udev tags it as a mouse, and relative X and Y.
    pub fn macro_pointer() -> Self {
        VirtualDevice {
            name: "Input Configurator macros".into(),
            bus: BUS_VIRTUAL,
            vid: 0,
            pid: 1,
            phys: format!("{OWN_PHYS}macros"),
            keys: vec![BTN_LEFT, BTN_RIGHT, BTN_MIDDLE],
            rel: vec![REL_X, REL_Y],
            leds: Vec::new(),
        }
    }

    /// A pad's companion keyboard and mouse, for its inputs mapped to keys or mouse buttons
    /// (`SPEC.md` §5.2 Virtual devices): named like any device's, its own `phys`.
    pub fn companion(type_name: &str, type_id: &str, slot: u32, vid: u16, pid: u16) -> Self {
        VirtualDevice {
            phys: format!("{OWN_PHYS}companion/{type_id}/{slot}"),
            ..VirtualDevice::for_device(type_name, type_id, slot, vid, pid)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(name: &str) -> u16 {
        Code::from_name(name).unwrap().code
    }

    #[test]
    fn identity() {
        let d = VirtualDevice::for_device(
            "Razer Naga Trinity",
            "razer-naga-trinity",
            1,
            0x1532,
            0x0067,
        );
        assert_eq!(d.name, "Razer Naga Trinity (Input Configurator)");
        assert_eq!(d.phys, "input-configurator/dev/razer-naga-trinity/1");
        assert_eq!((d.bus, d.vid, d.pid), (BUS_VIRTUAL, 0x1532, 0x0067));
        let d2 = VirtualDevice::for_device("Razer Naga Trinity", "razer-naga-trinity", 2, 1, 2);
        assert_eq!(d2.name, "Razer Naga Trinity 2 (Input Configurator)");
    }

    #[test]
    fn full_keyboard_and_mouse_but_no_pad_or_tablet_codes() {
        let d = VirtualDevice::for_device("X", "x", 1, 0, 0);
        for has in [
            "KEY_ESC",
            "KEY_A",
            "KEY_BACKSPACE",
            "KEY_PAUSE",
            "BTN_LEFT",
            "BTN_TASK",
            "KEY_MACRO1",
        ] {
            assert!(d.keys.contains(&code(has)), "{has}");
        }
        for not in [
            "KEY_RESERVED",
            "BTN_0",
            "BTN_SOUTH",
            "BTN_JOYSTICK",
            "BTN_TOOL_PEN",
            "BTN_TOUCH",
            "BTN_GEAR_DOWN",
            "BTN_DPAD_UP",
            "BTN_TRIGGER_HAPPY1",
        ] {
            assert!(!d.keys.contains(&code(not)), "{not}");
        }
        for rel in [
            "REL_X",
            "REL_HWHEEL",
            "REL_WHEEL_HI_RES",
            "REL_HWHEEL_HI_RES",
        ] {
            assert!(d.rel.contains(&code(rel)), "{rel}");
        }
        assert_eq!(d.leds, [0, 1, 2]);
    }
}
