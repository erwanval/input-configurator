//! Device descriptions: what a real device looks like to the kernel, recorded once by
//! `ic-sim record` and replayed by the simulator (ADR 0012). Serials are never recorded.
//!
//! One TOML file per device type, in `crates/sim/devices/<type-id>.toml`, tracked only after the
//! author's review.

use std::fmt::Write as _;

use ic_codes::{Code, EventType};
use ic_definitions::Bus;
use serde::Deserialize;

pub const VERSION: u32 = 1;

/// A code by its kernel name, or by number when it has none.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum CodeRef {
    Name(String),
    Number(u16),
}

impl CodeRef {
    fn of(ty: EventType, code: u16) -> CodeRef {
        match Code::new(ty, code).name() {
            Some(n) => CodeRef::Name(n.to_owned()),
            None => CodeRef::Number(code),
        }
    }

    pub fn resolve(&self, ty: EventType) -> Result<u16, String> {
        match self {
            CodeRef::Number(n) => Ok(*n),
            CodeRef::Name(n) => match Code::from_name(n) {
                Some(c) if c.ty == ty => Ok(c.code),
                Some(_) => Err(format!("`{n}` isn't a {} code", ty.name())),
                None => Err(format!("unknown code `{n}`")),
            },
        }
    }

    fn toml(&self) -> String {
        match self {
            CodeRef::Name(n) => format!("\"{n}\""),
            CodeRef::Number(n) => format!("{n:#x}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbsDef {
    pub code: CodeRef,
    pub min: i32,
    pub max: i32,
    #[serde(default)]
    pub fuzz: i32,
    #[serde(default)]
    pub flat: i32,
    #[serde(default)]
    pub resolution: i32,
}

/// One evdev node.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeDef {
    /// The USB interface (the `/inputN` suffix of `phys`); absent for nodes without one.
    pub interface: Option<u8>,
    pub name: String,
    pub bus: Bus,
    pub vid: u16,
    pub pid: u16,
    pub version: u16,
    /// `INPUT_PROP_*` numbers.
    #[serde(default)]
    pub properties: Vec<u16>,
    #[serde(default)]
    pub keys: Vec<CodeRef>,
    #[serde(default)]
    pub rel: Vec<CodeRef>,
    #[serde(default)]
    pub abs: Vec<AbsDef>,
    #[serde(default)]
    pub msc: Vec<CodeRef>,
    #[serde(default)]
    pub leds: Vec<CodeRef>,
    #[serde(default)]
    pub switches: Vec<CodeRef>,
    /// Force-feedback codes, by name (`FF_RUMBLE`…), and how many effects the node holds.
    #[serde(default)]
    pub ff: Vec<String>,
    #[serde(default, rename = "ff-effects")]
    pub ff_effects: u32,
}

/// Force-feedback codes from `linux/input-event-codes.h` (not in `ic-codes`, which covers what
/// mappings use).
pub const FF_CODES: [(&str, u16); 16] = [
    ("FF_RUMBLE", 0x50),
    ("FF_PERIODIC", 0x51),
    ("FF_CONSTANT", 0x52),
    ("FF_SPRING", 0x53),
    ("FF_FRICTION", 0x54),
    ("FF_DAMPER", 0x55),
    ("FF_INERTIA", 0x56),
    ("FF_RAMP", 0x57),
    ("FF_SQUARE", 0x58),
    ("FF_TRIANGLE", 0x59),
    ("FF_SINE", 0x5a),
    ("FF_SAW_UP", 0x5b),
    ("FF_SAW_DOWN", 0x5c),
    ("FF_CUSTOM", 0x5d),
    ("FF_GAIN", 0x60),
    ("FF_AUTOCENTER", 0x61),
];

fn ff_code(name: &str) -> Result<u16, String> {
    FF_CODES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| *c)
        .ok_or_else(|| format!("unknown force-feedback code `{name}`"))
}

pub fn ff_name(code: u16) -> Option<&'static str> {
    FF_CODES.iter().find(|(_, c)| *c == code).map(|(n, _)| *n)
}

/// One hidraw node, for the uhid simulator (vendor protocols, ROADMAP M2).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct HidrawDef {
    pub interface: Option<u8>,
    pub bus: Bus,
    pub vid: u16,
    pub pid: u16,
    /// The HID report descriptor, in hex.
    pub report_descriptor: String,
    /// Written by hand, for a node the simulator makes (uhid): the vendor part of the report
    /// descriptor, in hex, in application collections on a vendor usage page, so the kernel
    /// makes no evdev node from it (the `[[nodes]]` are the evdev side). Reports keep the real
    /// device's bytes.
    #[serde(default)]
    pub simulate: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Description {
    pub version: u32,
    pub name: String,
    pub nodes: Vec<NodeDef>,
    #[serde(default)]
    pub hidraw: Vec<HidrawDef>,
    /// Written by hand: the fake firmware that answers the simulated hidraw nodes
    /// (`firmware::by_name`).
    #[serde(default)]
    pub firmware: Option<String>,
}

impl Description {
    pub fn parse(text: &str) -> Result<Description, String> {
        let d: Description = toml_edit::de::from_str(text).map_err(|e| e.to_string())?;
        if d.version != VERSION {
            return Err(format!(
                "format version {} (this build reads {VERSION})",
                d.version
            ));
        }
        if d.nodes.is_empty() {
            return Err("no [[nodes]]".into());
        }
        for (i, n) in d.nodes.iter().enumerate() {
            n.spec("test", i)
                .map_err(|e| format!("node {i} ({}): {e}", n.name))?;
        }
        for h in &d.hidraw {
            if let Some(hex) = &h.simulate {
                unhex(hex).map_err(|e| format!("hidraw `simulate`: {e}"))?;
            }
        }
        if let Some(f) = &d.firmware {
            crate::firmware::by_name(f)?;
        }
        if d.firmware.is_some() != d.hidraw.iter().any(|h| h.simulate.is_some()) {
            return Err("`firmware` and a hidraw `simulate` go together".into());
        }
        Ok(d)
    }

    /// The TOML text, readable for the review before it's tracked.
    pub fn to_toml(&self, header: &str) -> String {
        let mut out = String::new();
        for line in header.lines() {
            let _ = writeln!(out, "# {line}");
        }
        let _ = writeln!(out, "version = {VERSION}");
        let _ = writeln!(out, "name = {}", quote(&self.name));
        if let Some(f) = &self.firmware {
            let _ = writeln!(out, "firmware = {}", quote(f));
        }
        for n in &self.nodes {
            out.push_str("\n[[nodes]]\n");
            if let Some(i) = n.interface {
                let _ = writeln!(out, "interface = {i}");
            }
            let _ = writeln!(out, "name = {}", quote(&n.name));
            let _ = writeln!(out, "bus = \"{}\"", n.bus);
            let _ = writeln!(out, "vid = {:#06x}", n.vid);
            let _ = writeln!(out, "pid = {:#06x}", n.pid);
            let _ = writeln!(out, "version = {:#06x}", n.version);
            if !n.properties.is_empty() {
                let _ = writeln!(out, "properties = {:?}", n.properties);
            }
            for (key, codes) in [
                ("keys", &n.keys),
                ("rel", &n.rel),
                ("msc", &n.msc),
                ("leds", &n.leds),
                ("switches", &n.switches),
            ] {
                if !codes.is_empty() {
                    let items: Vec<String> = codes.iter().map(CodeRef::toml).collect();
                    let _ = writeln!(out, "{key} = [{}]", wrap(&items));
                }
            }
            if !n.abs.is_empty() {
                out.push_str("abs = [\n");
                for a in &n.abs {
                    let _ = writeln!(
                        out,
                        "  {{ code = {}, min = {}, max = {}, fuzz = {}, flat = {}, resolution = {} }},",
                        a.code.toml(),
                        a.min,
                        a.max,
                        a.fuzz,
                        a.flat,
                        a.resolution
                    );
                }
                out.push_str("]\n");
            }
            if !n.ff.is_empty() {
                let items: Vec<String> = n.ff.iter().map(|c| quote(c)).collect();
                let _ = writeln!(out, "ff = [{}]", wrap(&items));
                let _ = writeln!(out, "ff-effects = {}", n.ff_effects);
            }
        }
        for h in &self.hidraw {
            out.push_str("\n[[hidraw]]\n");
            if let Some(i) = h.interface {
                let _ = writeln!(out, "interface = {i}");
            }
            let _ = writeln!(out, "bus = \"{}\"", h.bus);
            let _ = writeln!(out, "vid = {:#06x}", h.vid);
            let _ = writeln!(out, "pid = {:#06x}", h.pid);
            let _ = writeln!(out, "report-descriptor = \"{}\"", h.report_descriptor);
            if let Some(sim) = &h.simulate {
                let _ = writeln!(out, "simulate = \"{sim}\"");
            }
        }
        out
    }
}

impl NodeDef {
    pub fn codes_of(ty: EventType, codes: &[u16]) -> Vec<CodeRef> {
        codes.iter().map(|&c| CodeRef::of(ty, c)).collect()
    }

    pub fn abs_of(code: u16, min: i32, max: i32, fuzz: i32, flat: i32, resolution: i32) -> AbsDef {
        AbsDef {
            code: CodeRef::of(EventType::Abs, code),
            min,
            max,
            fuzz,
            flat,
            resolution,
        }
    }

    /// The uinput spec for this node of a simulated device on USB port `port`
    /// (`phys` = `ic-sim/<port>/input<N>`, ADR 0012; `ic-sim/<port>/node<i>` without interface).
    pub fn spec(&self, port: &str, index: usize) -> Result<ic_uinput::Spec, String> {
        let resolve = |codes: &[CodeRef], ty| -> Result<Vec<u16>, String> {
            codes.iter().map(|c| c.resolve(ty)).collect()
        };
        let phys = match self.interface {
            Some(i) => format!("ic-sim/{port}/input{i}"),
            None => format!("ic-sim/{port}/node{index}"),
        };
        Ok(ic_uinput::Spec {
            name: self.name.clone(),
            bus: self.bus.0,
            vendor: self.vid,
            product: self.pid,
            version: self.version,
            phys,
            keys: resolve(&self.keys, EventType::Key)?,
            rel: resolve(&self.rel, EventType::Rel)?,
            abs: self
                .abs
                .iter()
                .map(|a| {
                    Ok(ic_uinput::Axis {
                        code: a.code.resolve(EventType::Abs)?,
                        value: 0,
                        min: a.min,
                        max: a.max,
                        fuzz: a.fuzz,
                        flat: a.flat,
                        resolution: a.resolution,
                    })
                })
                .collect::<Result<_, String>>()?,
            msc: resolve(&self.msc, EventType::Msc)?,
            leds: resolve(&self.leds, EventType::Led)?,
            switches: resolve(&self.switches, EventType::Sw)?,
            props: self.properties.clone(),
            ff: self
                .ff
                .iter()
                .map(|c| ff_code(c))
                .collect::<Result<_, _>>()?,
            ff_effects_max: self.ff_effects,
        })
    }

    /// Whether this node can send `code` of type `ty`.
    pub fn sends(&self, ty: EventType, code: u16) -> bool {
        let has = |codes: &[CodeRef]| codes.iter().any(|c| c.resolve(ty) == Ok(code));
        match ty {
            EventType::Key => has(&self.keys),
            EventType::Rel => has(&self.rel),
            EventType::Abs => self.abs.iter().any(|a| a.code.resolve(ty) == Ok(code)),
            EventType::Msc => has(&self.msc),
            EventType::Sw => has(&self.switches),
            _ => false,
        }
    }
}

/// Bytes from hex text.
pub fn unhex(s: &str) -> Result<Vec<u8>, String> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if !s.len().is_multiple_of(2) {
        return Err("odd number of hex digits".into());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| format!("bad hex `{s}`")))
        .collect()
}

fn quote(s: &str) -> String {
    format!("{s:?}")
}

/// A long code list on several lines.
fn wrap(items: &[String]) -> String {
    if items.len() <= 8 {
        return items.join(", ");
    }
    let mut out = String::from("\n");
    for chunk in items.chunks(8) {
        let _ = writeln!(out, "  {},", chunk.join(", "));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Description {
        Description {
            version: VERSION,
            name: "Test \"mouse\"".into(),
            nodes: vec![NodeDef {
                interface: Some(2),
                name: "Test mouse".into(),
                bus: Bus::USB,
                vid: 0x1234,
                pid: 0xabcd,
                version: 0x0111,
                properties: vec![],
                keys: NodeDef::codes_of(
                    EventType::Key,
                    &[0x110, 0x111, 1, 2, 3, 4, 5, 6, 7, 0x2fe],
                ),
                rel: NodeDef::codes_of(EventType::Rel, &[0, 1, 8]),
                abs: vec![NodeDef::abs_of(0, -32768, 32767, 16, 128, 0)],
                msc: NodeDef::codes_of(EventType::Msc, &[4]),
                leds: NodeDef::codes_of(EventType::Led, &[0, 1]),
                switches: vec![],
                ff: vec!["FF_RUMBLE".into(), "FF_GAIN".into()],
                ff_effects: 16,
            }],
            hidraw: vec![HidrawDef {
                interface: Some(1),
                bus: Bus::USB,
                vid: 0x1234,
                pid: 0xabcd,
                report_descriptor: "05010902".into(),
                simulate: Some("0600ff0902a101c0".into()),
            }],
            firmware: Some("razer-naga-trinity".into()),
        }
    }

    #[test]
    fn round_trips_through_toml() {
        let d = sample();
        let text = d.to_toml("Recorded from a test device.\nNo serial.");
        assert!(
            text.starts_with("# Recorded from a test device.\n# No serial.\nversion = 1"),
            "{text}"
        );
        assert!(text.contains("vid = 0x1234"), "{text}");
        assert!(text.contains("0x2fe"), "unnamed codes are numbers:\n{text}");
        assert_eq!(Description::parse(&text).unwrap(), d);
    }

    #[test]
    fn uinput_spec() {
        let d = sample();
        let spec = d.nodes[0].spec("1-2", 0).unwrap();
        assert_eq!(spec.phys, "ic-sim/1-2/input2");
        assert_eq!(spec.keys[0], 0x110);
        assert_eq!(spec.leds, [0, 1]);
        assert_eq!(spec.abs[0].flat, 128);
        assert_eq!(
            (spec.ff.as_slice(), spec.ff_effects_max),
            (&[0x50, 0x60][..], 16)
        );
        let mut no_iface = d.nodes[0].clone();
        no_iface.interface = None;
        assert_eq!(no_iface.spec("1-5", 3).unwrap().phys, "ic-sim/1-5/node3");
        assert!(d.nodes[0].sends(EventType::Key, 0x110));
        assert!(!d.nodes[0].sends(EventType::Key, 0x112));
    }

    #[test]
    fn the_tracked_descriptions_parse() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("devices");
        let mut n = 0;
        for e in std::fs::read_dir(&dir).unwrap() {
            let path = e.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            Description::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            n += 1;
        }
        assert!(n >= 3);
    }

    #[test]
    fn wrong_code_types_are_refused() {
        let text = sample().to_toml("").replace("\"REL_X\"", "\"KEY_A\"");
        assert!(
            Description::parse(&text)
                .unwrap_err()
                .contains("isn't a EV_REL code")
        );
    }
}
