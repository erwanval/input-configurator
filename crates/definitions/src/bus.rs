//! evdev bus types and their names in type ids and `[[match]]` tables (ADR 0018).

use std::fmt;

use serde::{Deserialize, Deserializer};

/// An evdev bus type (`BUS_*` in `linux/input.h`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Bus(pub u16);

impl Bus {
    pub const USB: Bus = Bus(0x03);
    pub const BLUETOOTH: Bus = Bus(0x05);
    /// `BUS_VIRTUAL`: uinput devices, and the xone driver's pads (checked on the reference
    /// machine, 2026-11-28), which are not under `/devices/virtual/`.
    pub const VIRTUAL: Bus = Bus(0x06);
    pub const I8042: Bus = Bus(0x11);
    pub const I2C: Bus = Bus(0x18);
    pub const HOST: Bus = Bus(0x19);

    const NAMES: [(Bus, &'static str); 6] = [
        (Bus::USB, "usb"),
        (Bus::BLUETOOTH, "bluetooth"),
        (Bus::VIRTUAL, "virtual"),
        (Bus::I8042, "i8042"),
        (Bus::I2C, "i2c"),
        (Bus::HOST, "host"),
    ];

    /// `usb`, `bluetooth`, … or `bus<hex>` for the others.
    pub fn parse(s: &str) -> Option<Bus> {
        if let Some(&(bus, _)) = Self::NAMES.iter().find(|(_, n)| *n == s) {
            return Some(bus);
        }
        let hex = s.strip_prefix("bus")?;
        if hex.is_empty() || hex.len() > 4 || hex.chars().any(|c| c.is_ascii_uppercase()) {
            return None;
        }
        let bus = Bus(u16::from_str_radix(hex, 16).ok()?);
        // A named bus is always written by its name, so each bus has one spelling.
        (!Self::NAMES.iter().any(|(b, _)| *b == bus)).then_some(bus)
    }
}

impl fmt::Display for Bus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match Self::NAMES.iter().find(|(b, _)| b == self) {
            Some((_, name)) => f.write_str(name),
            None => write!(f, "bus{:02x}", self.0),
        }
    }
}

impl<'de> Deserialize<'de> for Bus {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Bus, D::Error> {
        let s = String::deserialize(d)?;
        Bus::parse(&s).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "unknown bus `{s}`: usb, bluetooth, virtual, i8042, i2c, host or bus<hex>"
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Bus;

    #[test]
    fn names() {
        for (s, bus) in [
            ("usb", Bus::USB),
            ("i8042", Bus::I8042),
            ("bus1c", Bus(0x1c)),
        ] {
            assert_eq!(Bus::parse(s), Some(bus));
            assert_eq!(bus.to_string(), s);
        }
        assert_eq!(Bus::parse("bus03"), None, "usb has a name");
        assert_eq!(Bus::parse("bus1C"), None);
        assert_eq!(Bus::parse("bus"), None);
        assert_eq!(Bus::parse("serial"), None);
    }
}
