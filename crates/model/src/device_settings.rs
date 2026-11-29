//! A slot's device settings: its name, Global buttons and DPI stages
//! (`device-settings/<type-id>/<slot>.toml`, ADR 0015).

use serde::{Deserialize, Serialize};

use crate::mapping::{self, Mappings};
use crate::names::MAX_NAME;
use crate::{LoadError, Parsed, VERSION, Warning, parse, rewrite};

/// A mouse has 1 to 10 DPI stages (`SPEC.md` §5.1 DPI).
pub const MAX_DPI_STAGES: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DeviceSettings {
    pub version: u32,
    /// The user's name for the slot; `None` = the generated slot name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `None` = the automatic first stage, the DPI read from the mouse (`SPEC.md` §5.1 DPI).
    /// The allowed range comes from the device definition, checked where it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dpi_stages: Option<Vec<u32>>,
    #[serde(
        default,
        with = "mapping::global_table",
        skip_serializing_if = "Mappings::is_empty"
    )]
    pub global_buttons: Mappings,
}

impl Default for DeviceSettings {
    fn default() -> DeviceSettings {
        DeviceSettings {
            version: VERSION,
            name: None,
            dpi_stages: None,
            global_buttons: Mappings::new(),
        }
    }
}

impl DeviceSettings {
    pub fn parse(text: &str) -> Result<Parsed<DeviceSettings>, LoadError> {
        let mut item: DeviceSettings = parse::parse(text)?;
        let mut warnings = Vec::new();
        if let Some(name) = &item.name {
            let n = name.trim();
            if n.is_empty() {
                warnings.push(Warning::new(
                    "name",
                    "the name is empty; the slot's own name is used",
                ));
                item.name = None;
            } else if n.chars().count() > MAX_NAME {
                warnings.push(Warning::new(
                    "name",
                    format!("the name is longer than {MAX_NAME} characters"),
                ));
            }
        }
        if let Some(stages) = &mut item.dpi_stages {
            if stages.is_empty() {
                warnings.push(Warning::new(
                    "dpi-stages",
                    "no stage: the mouse's own DPI is used",
                ));
                item.dpi_stages = None;
            } else if stages.len() > MAX_DPI_STAGES {
                warnings.push(Warning::new(
                    "dpi-stages",
                    format!(
                        "more than {MAX_DPI_STAGES} stages: the first {MAX_DPI_STAGES} are used"
                    ),
                ));
                stages.truncate(MAX_DPI_STAGES);
            }
        }
        mapping::check_all(&mut item.global_buttons, "global-buttons", &mut warnings);
        Ok(Parsed { item, warnings })
    }

    /// Everything at its default: the file is deleted rather than written (`SPEC.md` §6.5).
    pub fn is_default(&self) -> bool {
        self.name.is_none() && self.dpi_stages.is_none() && self.global_buttons.is_empty()
    }

    pub fn to_toml(&self, existing: Option<&str>) -> String {
        rewrite::write(self, existing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::{Action, DpiAction};
    use ic_codes::InputId;

    #[test]
    fn examples() {
        let d = DeviceSettings::parse(include_str!(
            "../../../docs/examples/config/device-settings/razer-naga-trinity/1.toml"
        ))
        .unwrap();
        assert_eq!(d.warnings, []);
        assert_eq!(d.item.dpi_stages.as_deref(), Some(&[800, 1800, 3200][..]));
        assert_eq!(
            d.item.global_buttons[&InputId::parse("main/BTN_SIDE").unwrap()].action,
            Action::Dpi(DpiAction::Hold(1))
        );
        let d = DeviceSettings::parse(include_str!(
            "../../../docs/examples/config/device-settings/xbox-one-controller/2.toml"
        ))
        .unwrap();
        assert_eq!(d.item.name.as_deref(), Some("Guest pad"));
    }

    #[test]
    fn defaults_and_ranges() {
        let d = DeviceSettings::parse("version = 1\n").unwrap().item;
        assert!(d.is_default());
        let d = DeviceSettings::parse("version = 1\nname = \" \"\ndpi-stages = []\n").unwrap();
        assert!(d.item.is_default());
        assert_eq!(d.warnings.len(), 2);
        let d =
            DeviceSettings::parse("version = 1\ndpi-stages = [1,2,3,4,5,6,7,8,9,10,11]\n").unwrap();
        assert_eq!(d.item.dpi_stages.unwrap().len(), 10);
    }

    #[test]
    fn a_default_global_button_is_written() {
        let mut d = DeviceSettings::default();
        d.global_buttons
            .insert(InputId::parse("main/BTN_SIDE").unwrap(), Default::default());
        let text = d.to_toml(None);
        assert!(
            text.contains("[global-buttons.\"main/BTN_SIDE\"]\naction = \"default\"\n"),
            "{text}"
        );
        assert_eq!(DeviceSettings::parse(&text).unwrap().item, d);
    }
}
