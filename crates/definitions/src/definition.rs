//! The device definition format (ADR 0018), shared by shipped files and stored generic types.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use ic_codes::{Code, InputId};
use serde::Deserialize;

use crate::{Bus, FORMAT_VERSION};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Mouse,
    Keyboard,
    Controller,
}

/// What a node is, as udev classifies it (`ID_INPUT_JOYSTICK`, `_MOUSE`, `_KEYBOARD`, `_KEY`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Capability {
    Joystick,
    Mouse,
    Keyboard,
    Keys,
}

impl Capability {
    pub fn name(self) -> &'static str {
        match self {
            Capability::Joystick => "joystick",
            Capability::Mouse => "mouse",
            Capability::Keyboard => "keyboard",
            Capability::Keys => "keys",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Match {
    pub bus: Bus,
    pub vid: u16,
    pub pid: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum NodeType {
    Hidraw,
}

/// How a node gets a role: by USB interface, by capability, or as a vendor hidraw node.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleSpec {
    pub interface: Option<u8>,
    pub capability: Option<Capability>,
    node: Option<NodeType>,
    pub variants: Option<Vec<String>>,
}

impl RoleSpec {
    pub fn hidraw(&self) -> bool {
        self.node == Some(NodeType::Hidraw)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub name: String,
    #[serde(default)]
    pub default: bool,
    #[serde(default = "yes")]
    pub supported: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputDef {
    pub id: String,
    pub name: String,
    /// Absent: the input emits its own code. `[]`: nothing. Else what it sends natively.
    pub emits: Option<Vec<String>>,
    /// Absent: its own code is its standard role. `""`: none.
    pub standard: Option<String>,
    /// It reports only while the device module has unlocked it (G910 G-keys, M-keys, MR).
    #[serde(default, rename = "needs-unlock")]
    pub needs_unlock: bool,
}

impl InputDef {
    /// It can be the quick-record shortcut: not a button that, locked, sends a key of its own
    /// (G1-G9 send F1-F9 then, so the service can't tell them apart, SPEC 5.1 Macros).
    pub fn can_be_quick_record(&self) -> bool {
        !(self.needs_unlock && self.emits.as_ref().is_some_and(|e| !e.is_empty()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dpi {
    pub min: u32,
    pub max: u32,
    pub step: u32,
}

/// A generic type's node: its role and the codes seen on it (ADR 0018).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenericNode {
    pub role: String,
    pub codes: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawFile {
    version: u32,
    name: String,
    kind: Kind,
    #[serde(default)]
    generic: bool,
    module: Option<String>,
    #[serde(default)]
    serial_unreliable: bool,
    #[serde(default)]
    inputs: Vec<InputDef>,
    #[serde(rename = "match")]
    matches: Vec<Match>,
    #[serde(default)]
    roles: BTreeMap<String, RoleSpec>,
    #[serde(default)]
    variants: BTreeMap<String, Variant>,
    dpi: Option<Dpi>,
    virtual_pad: Option<String>,
    #[serde(default)]
    xbox_type: bool,
    #[serde(default)]
    nodes: Vec<GenericNode>,
    #[serde(default)]
    aliases: BTreeMap<String, String>,
    unlock_name: Option<String>,
    quick_record_suggestion: Option<String>,
}

/// A parsed and checked device definition. Its id is its file name (ADR 0018).
#[derive(Clone, Debug)]
pub struct Definition {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub generic: bool,
    pub module: Option<String>,
    pub serial_unreliable: bool,
    pub inputs: Vec<InputDef>,
    pub matches: Vec<Match>,
    pub roles: BTreeMap<String, RoleSpec>,
    pub variants: BTreeMap<String, Variant>,
    pub dpi: Option<Dpi>,
    pub virtual_pad: Option<String>,
    pub xbox_type: bool,
    pub nodes: Vec<GenericNode>,
    pub aliases: BTreeMap<String, String>,
    /// What the GUI calls the inputs that need unlocking ("G-keys").
    pub unlock_name: Option<String>,
    /// The input the quick-record setting suggests while it's empty (the G910's MR).
    pub quick_record_suggestion: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DefinitionError {
    /// Not valid TOML, or not the schema (unknown key, wrong type…). The message names the line.
    Parse(String),
    /// Written by a newer version of the app.
    NewerVersion(u32),
    /// Valid TOML and schema, but inconsistent (e.g. an input whose role doesn't exist).
    Invalid(String),
}

impl fmt::Display for DefinitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DefinitionError::Parse(e) => write!(f, "{e}"),
            DefinitionError::NewerVersion(v) => write!(f, "made by a newer version (format {v})"),
            DefinitionError::Invalid(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for DefinitionError {}

/// What the service knows about one node when it looks for its role.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeFacts {
    pub hidraw: bool,
    pub interface: Option<u8>,
    pub capabilities: BTreeSet<Capability>,
}

impl Definition {
    pub fn parse(id: &str, text: &str) -> Result<Definition, DefinitionError> {
        let file: RawFile =
            toml_edit::de::from_str(text).map_err(|e| DefinitionError::Parse(e.to_string()))?;
        if file.version > FORMAT_VERSION {
            return Err(DefinitionError::NewerVersion(file.version));
        }
        if file.version == 0 {
            return Err(DefinitionError::Invalid("version 0 doesn't exist".into()));
        }
        let def = Definition {
            id: id.to_owned(),
            name: file.name,
            kind: file.kind,
            generic: file.generic,
            module: file.module,
            serial_unreliable: file.serial_unreliable,
            inputs: file.inputs,
            matches: file.matches,
            roles: file.roles,
            variants: file.variants,
            dpi: file.dpi,
            virtual_pad: file.virtual_pad,
            xbox_type: file.xbox_type,
            nodes: file.nodes,
            aliases: file.aliases,
            unlock_name: file.unlock_name,
            quick_record_suggestion: file.quick_record_suggestion,
        };
        def.check().map_err(DefinitionError::Invalid)?;
        Ok(def)
    }

    pub fn matches(&self, bus: Bus, vid: u16, pid: u16) -> bool {
        self.matches
            .iter()
            .any(|m| m.bus == bus && m.vid == vid && m.pid == pid)
    }

    /// The node's role: by USB interface, then by capability, or the vendor hidraw role.
    /// `None`: not part of the definition's inputs (passed through, never grabbed).
    pub fn role_for(&self, node: &NodeFacts) -> Option<&str> {
        let roles = || self.roles.iter().filter(|(_, r)| r.hidraw() == node.hidraw);
        if node.hidraw {
            return roles()
                .find(|(_, r)| r.interface.is_some() && r.interface == node.interface)
                .map(|(n, _)| n.as_str());
        }
        if let Some(i) = node.interface
            && let Some((name, _)) = roles().find(|(_, r)| r.interface == Some(i))
        {
            return Some(name);
        }
        // Capabilities in their fixed order (joystick first), so the result never depends on
        // the order of the roles table.
        node.capabilities.iter().find_map(|c| {
            roles()
                .find(|(_, r)| r.capability == Some(*c))
                .map(|(n, _)| n.as_str())
        })
    }

    /// The default variant of a role with variants.
    pub fn default_variant(&self, role: &str) -> Option<&str> {
        let variants = self.roles.get(role)?.variants.as_ref()?;
        variants
            .iter()
            .find(|v| self.variants.get(*v).is_some_and(|v| v.default))
            .map(String::as_str)
    }

    fn check(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("`name` is empty".into());
        }
        if self.matches.is_empty() {
            return Err("at least one [[match]] is needed".into());
        }
        self.check_roles()?;
        self.check_inputs()?;
        if self.generic {
            if !self.inputs.is_empty() || self.module.is_some() || !self.variants.is_empty() {
                return Err("a generic type has [[nodes]], no inputs, module or variants".into());
            }
            for node in &self.nodes {
                for code in &node.codes {
                    InputId::parse(&format!("{}/{code}", node.role))
                        .map_err(|e| format!("[[nodes]] {}: `{code}`: {e}", node.role))?;
                }
            }
        } else if !self.nodes.is_empty() {
            return Err("[[nodes]] is only for generic types".into());
        }
        if self.kind != Kind::Controller && (self.virtual_pad.is_some() || self.xbox_type) {
            return Err("`virtual-pad` and `xbox-type` are for controllers".into());
        }
        self.check_unlock()?;
        if let Some(dpi) = &self.dpi
            && (self.kind != Kind::Mouse || dpi.step == 0 || dpi.min > dpi.max)
        {
            return Err("[dpi] is for mice, with min <= max and step > 0".into());
        }
        Ok(())
    }

    fn check_roles(&self) -> Result<(), String> {
        let mut interfaces = BTreeSet::new();
        let mut capabilities = BTreeSet::new();
        let mut used_variants = BTreeSet::new();
        for (name, role) in &self.roles {
            if !valid_role_name(name) {
                return Err(format!("role `{name}`: lowercase letters and digits only"));
            }
            match (role.interface, role.capability, role.hidraw()) {
                (Some(i), None, hidraw) => {
                    if !interfaces.insert((i, hidraw)) {
                        return Err(format!("role `{name}`: two roles for interface {i}"));
                    }
                }
                (None, Some(c), false) => {
                    if !capabilities.insert(c) {
                        return Err(format!("role `{name}`: two roles for {}", c.name()));
                    }
                }
                _ => {
                    return Err(format!(
                        "role `{name}`: needs `interface` or `capability` (a hidraw role needs `interface`)"
                    ));
                }
            }
            if let Some(variants) = &role.variants {
                if role.hidraw() || variants.is_empty() {
                    return Err(format!("role `{name}`: variants need an input node role"));
                }
                let mut defaults = 0;
                for v in variants {
                    let Some(variant) = self.variants.get(v) else {
                        return Err(format!("role `{name}`: variant `{v}` isn't in [variants]"));
                    };
                    if self.roles.contains_key(v) || !used_variants.insert(v.as_str()) {
                        return Err(format!("variant `{v}` is used twice"));
                    }
                    defaults += usize::from(variant.default);
                }
                if defaults != 1 {
                    return Err(format!("role `{name}`: exactly one variant is the default"));
                }
            }
        }
        if let Some(v) = self
            .variants
            .keys()
            .find(|v| !used_variants.contains(v.as_str()))
        {
            return Err(format!("variant `{v}` belongs to no role"));
        }
        Ok(())
    }

    fn check_inputs(&self) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        for input in &self.inputs {
            let id = InputId::parse(&input.id).map_err(|e| format!("input `{}`: {e}", input.id))?;
            let role_ok = match self.roles.get(id.role()) {
                Some(role) => role.variants.is_none(),
                None => self.variants.contains_key(id.role()),
            };
            if !role_ok {
                return Err(format!(
                    "input `{}`: no role `{}` (a role with variants is used through its variants)",
                    input.id,
                    id.role()
                ));
            }
            if !seen.insert(&input.id) {
                return Err(format!("input `{}` is listed twice", input.id));
            }
            for code in input.emits.iter().flatten() {
                if Code::from_name(code).is_none() {
                    return Err(format!(
                        "input `{}`: unknown code `{code}` in emits",
                        input.id
                    ));
                }
            }
            if let Some(code) = input.standard.as_deref().filter(|s| !s.is_empty())
                && Code::from_name(code).is_none()
            {
                return Err(format!(
                    "input `{}`: unknown standard code `{code}`",
                    input.id
                ));
            }
        }
        Ok(())
    }
}

impl Definition {
    fn check_unlock(&self) -> Result<(), String> {
        let any = self.inputs.iter().any(|i| i.needs_unlock);
        if any && self.module.is_none() {
            return Err("`needs-unlock` inputs need a `module` that unlocks them".into());
        }
        if any
            != self
                .unlock_name
                .as_deref()
                .is_some_and(|n| !n.trim().is_empty())
        {
            return Err("`unlock-name` goes with at least one `needs-unlock` input".into());
        }
        if let Some(id) = &self.quick_record_suggestion {
            let Some(input) = self.inputs.iter().find(|i| &i.id == id) else {
                return Err(format!(
                    "`quick-record-suggestion`: `{id}` isn't in the inputs"
                ));
            };
            if self.kind == Kind::Controller || !input.can_be_quick_record() {
                return Err(format!(
                    "`quick-record-suggestion`: `{id}` can't be the quick-record shortcut"
                ));
            }
        }
        Ok(())
    }
}

fn valid_role_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = r#"
version = 1
name = "Test mouse"
kind = "mouse"
inputs = [ { id = "main/BTN_LEFT", name = "Left" } ]
[[match]]
bus = "usb"
vid = 0x1234
pid = 0x5678
[roles]
main = { interface = 0 }
"#;

    fn parse(text: &str) -> Result<Definition, DefinitionError> {
        Definition::parse("test", text)
    }

    fn invalid(text: &str) -> String {
        match parse(text) {
            Err(DefinitionError::Invalid(e)) => e,
            other => panic!("expected an invalid definition, got {other:?}"),
        }
    }

    #[test]
    fn minimal() {
        let def = parse(MINIMAL).unwrap();
        assert!(def.matches(Bus::USB, 0x1234, 0x5678));
        assert!(!def.matches(Bus::BLUETOOTH, 0x1234, 0x5678));
    }

    #[test]
    fn unknown_key_names_the_line() {
        let text = MINIMAL.replace("kind = \"mouse\"", "kind = \"mouse\"\ncolour = 1");
        let Err(DefinitionError::Parse(e)) = parse(&text) else {
            panic!()
        };
        assert!(e.contains("colour") && e.contains("line 5"), "{e}");
    }

    #[test]
    fn newer_version() {
        let text = MINIMAL.replace("version = 1", "version = 2");
        assert_eq!(parse(&text).unwrap_err(), DefinitionError::NewerVersion(2));
    }

    #[test]
    fn inconsistent_files() {
        let e = invalid(&MINIMAL.replace("main/BTN_LEFT", "side/BTN_LEFT"));
        assert!(e.contains("no role `side`"), "{e}");
        let e = invalid(&MINIMAL.replace("main = { interface = 0 }", "main = { }"));
        assert!(e.contains("needs `interface`"), "{e}");
        let e = invalid(&MINIMAL.replace(
            "main = { interface = 0 }",
            "main = { interface = 0 }\nmain2 = { interface = 0 }",
        ));
        assert!(e.contains("two roles for interface 0"), "{e}");
        let e =
            invalid(&MINIMAL.replace("name = \"Left\"", "name = \"Left\", emits = [\"KEY_NOPE\"]"));
        assert!(e.contains("KEY_NOPE"), "{e}");
        let e = invalid(&format!(
            "{MINIMAL}[dpi]\nmin = 200\nmax = 100\nstep = 50\n"
        ));
        assert!(e.contains("[dpi]"), "{e}");
    }

    #[test]
    fn unlock_fields() {
        let module = MINIMAL.replace("kind = \"mouse\"", "kind = \"keyboard\"\nmodule = \"m\"");
        let with = |extra: &str, inputs: &str| {
            module
                .replace(
                    "kind = \"keyboard\"",
                    &format!("kind = \"keyboard\"\n{extra}"),
                )
                .replace(
                    "inputs = [ { id = \"main/BTN_LEFT\", name = \"Left\" } ]",
                    inputs,
                )
        };
        let inputs = r#"inputs = [ { id = "main/G1", name = "G1", emits = ["KEY_F1"], needs-unlock = true },
  { id = "main/MR", name = "MR", emits = [], needs-unlock = true } ]"#;
        let def = parse(&with(
            "unlock-name = \"G-keys\"\nquick-record-suggestion = \"main/MR\"",
            inputs,
        ))
        .unwrap();
        assert!(!def.inputs[0].can_be_quick_record());
        assert!(def.inputs[1].can_be_quick_record());
        assert_eq!(def.quick_record_suggestion.as_deref(), Some("main/MR"));
        let e = invalid(&with("", inputs));
        assert!(e.contains("unlock-name"), "{e}");
        let e = invalid(&with(
            "unlock-name = \"G-keys\"\nquick-record-suggestion = \"main/G1\"",
            inputs,
        ));
        assert!(e.contains("can't be the quick-record shortcut"), "{e}");
        let e = invalid(&with(
            "unlock-name = \"G-keys\"\nquick-record-suggestion = \"main/G2\"",
            inputs,
        ));
        assert!(e.contains("isn't in the inputs"), "{e}");
        let e = invalid(&with("unlock-name = \"G-keys\"", inputs).replace("module = \"m\"\n", ""));
        assert!(e.contains("need a `module`"), "{e}");
    }

    #[test]
    fn roles_by_interface_then_capability_then_hidraw() {
        let def = parse(&MINIMAL.replace(
            "main = { interface = 0 }",
            "main = { interface = 0 }\nvendor = { interface = 0, node = \"hidraw\" }\npad = { capability = \"joystick\" }",
        ))
        .unwrap();
        let node = |hidraw, interface, caps: &[Capability]| NodeFacts {
            hidraw,
            interface,
            capabilities: caps.iter().copied().collect(),
        };
        assert_eq!(
            def.role_for(&node(false, Some(0), &[Capability::Joystick])),
            Some("main")
        );
        assert_eq!(
            def.role_for(&node(false, None, &[Capability::Joystick])),
            Some("pad")
        );
        assert_eq!(
            def.role_for(&node(false, Some(3), &[Capability::Joystick])),
            Some("pad")
        );
        assert_eq!(def.role_for(&node(true, Some(0), &[])), Some("vendor"));
        assert_eq!(def.role_for(&node(true, Some(1), &[])), None);
        assert_eq!(
            def.role_for(&node(false, Some(1), &[Capability::Mouse])),
            None
        );
    }
}
