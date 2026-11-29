//! A preset: the mappings for one device type (`presets/<type-id>/<id>.toml`, ADR 0015).

use serde::{Deserialize, Serialize};

use crate::mapping::{self, Mappings};
use crate::names::{NameKind, check_name};
use crate::{LoadError, Parsed, VERSION, Warning, parse, rewrite};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Preset {
    pub version: u32,
    pub name: String,
    /// Applied when the preset becomes active; `None` = the mouse's own DPI (`SPEC.md` §5.1 DPI).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_dpi_stage: Option<u32>,
    #[serde(
        default,
        with = "mapping::preset_table",
        skip_serializing_if = "no_change"
    )]
    pub mappings: Mappings,
}

fn no_change(m: &Mappings) -> bool {
    !m.values().any(|m| m.is_changed())
}

impl Preset {
    pub fn new(name: impl Into<String>) -> Preset {
        Preset {
            version: VERSION,
            name: name.into(),
            start_dpi_stage: None,
            mappings: Mappings::new(),
        }
    }

    pub fn parse(text: &str) -> Result<Parsed<Preset>, LoadError> {
        let mut item: Preset = parse::parse(text)?;
        let mut warnings = Vec::new();
        check_name(&item.name, NameKind::Preset, &mut warnings);
        if item.start_dpi_stage == Some(0) {
            warnings.push(Warning::new(
                "start-dpi-stage",
                "stages start at 1; 1 is used",
            ));
            item.start_dpi_stage = Some(1);
        }
        mapping::check_all(&mut item.mappings, "mappings", &mut warnings);
        Ok(Parsed { item, warnings })
    }

    /// The file's new text; `existing` is its current text, whose comments are kept.
    pub fn to_toml(&self, existing: Option<&str>) -> String {
        rewrite::write(self, existing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::{Action, Behaviour};
    use crate::millis::Millis;
    use ic_codes::InputId;

    const NAGA: &str = include_str!(
        "../../../docs/examples/config/presets/razer-naga-trinity/5e0f9a7c-3d21-4b8e-8f6a-1c2d3e4f5a6b.toml"
    );

    #[test]
    fn example() {
        let p = Preset::parse(NAGA).unwrap();
        assert_eq!(p.warnings, []);
        let p = p.item;
        assert_eq!(
            (p.name.as_str(), p.start_dpi_stage),
            ("Action games", Some(2))
        );
        let side1 = &p.mappings[&InputId::parse("side12/KEY_1").unwrap()];
        assert_eq!(side1.behaviour, Behaviour::Turbo);
        assert_eq!(side1.interval(), Millis::Range(90, 110));
        assert!(matches!(
            p.mappings[&InputId::parse("main/REL_WHEEL+").unwrap()].action,
            Action::Preset(_)
        ));
    }

    #[test]
    fn broken_and_warnings() {
        let e = Preset::parse(
            "version = 1\nname = \"x\"\n[mappings.\"side-12/KEY_1\"]\naction = \"disabled\"\n",
        )
        .unwrap_err();
        let LoadError::Broken(e) = e else { panic!() };
        assert!(
            e.starts_with("line 3") && e.contains("isn't an input id"),
            "{e}"
        );
        let e = Preset::parse(
            "version = 1\nname = \"x\"\n\n[mappings.\"main/BTN_SIDE\"]\naction = \"key\"\n",
        )
        .unwrap_err();
        let LoadError::Broken(e) = e else { panic!() };
        assert!(e.starts_with("line 4") && e.contains("needs `keys`"), "{e}");
        let p = Preset::parse("version = 1\nname = \"\"\nstart-dpi-stage = 0\n[mappings.\"pad/ABS_Z\"]\npress-point = 5\n")
            .unwrap();
        let keys: Vec<&str> = p.warnings.iter().map(|w| w.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "name",
                "start-dpi-stage",
                "mappings.\"pad/ABS_Z\".press-point"
            ]
        );
    }

    #[test]
    fn unchanged_mappings_are_not_written() {
        let mut p = Preset::new("P");
        p.mappings
            .insert(InputId::parse("main/BTN_SIDE").unwrap(), Default::default());
        assert_eq!(p.to_toml(None), "version = 1\nname = \"P\"\n");
    }
}
