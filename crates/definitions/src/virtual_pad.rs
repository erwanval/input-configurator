//! Virtual pad identities (`data/virtual-pads/<name>.toml`, ADR 0018).

use std::collections::BTreeMap;

use ic_codes::{Code, EventType};
use serde::Deserialize;

use crate::{Bus, DefinitionError, FORMAT_VERSION};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AxisDef {
    pub min: i32,
    pub max: i32,
    #[serde(default)]
    pub fuzz: i32,
    #[serde(default)]
    pub flat: i32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct VirtualPad {
    #[serde(skip)]
    pub id: String,
    version: u32,
    pub name: String,
    pub bus: Bus,
    pub vid: u16,
    pub pid: u16,
    pub version_id: u16,
    pub buttons: Vec<String>,
    #[serde(default)]
    pub rumble_effects: u16,
    pub axes: BTreeMap<String, AxisDef>,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
}

impl VirtualPad {
    pub fn parse(id: &str, text: &str) -> Result<VirtualPad, DefinitionError> {
        let mut pad: VirtualPad =
            toml_edit::de::from_str(text).map_err(|e| DefinitionError::Parse(e.to_string()))?;
        if pad.version > FORMAT_VERSION {
            return Err(DefinitionError::NewerVersion(pad.version));
        }
        let code_of = |name: &str, ty| {
            Code::from_name(name)
                .filter(|c| c.ty == ty)
                .ok_or_else(|| DefinitionError::Invalid(format!("`{name}` isn't a {ty:?} code")))
        };
        for b in &pad.buttons {
            code_of(b, EventType::Key)?;
        }
        for (a, def) in &pad.axes {
            code_of(a, EventType::Abs)?;
            if def.min >= def.max {
                return Err(DefinitionError::Invalid(format!("axis {a}: min >= max")));
            }
        }
        for code in pad.labels.keys() {
            if !pad.buttons.contains(code) && !pad.axes.contains_key(code) {
                return Err(DefinitionError::Invalid(format!(
                    "label for `{code}`, not on the pad"
                )));
            }
        }
        pad.id = id.to_owned();
        Ok(pad)
    }
}
