//! App settings (`settings.toml`, ADR 0015, `SPEC.md` §6.5). Every key is optional.

use ic_codes::{Code, InputId};
use serde::{Deserialize, Serialize};

use crate::mapping::keyboard_key;
use crate::{LoadError, Parsed, VERSION, Warning, parse, rewrite};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProfileSort {
    #[default]
    Custom,
    #[serde(rename = "a-z")]
    AZ,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// The quick-record shortcut (`SPEC.md` §5.1 Macros).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickRecord {
    /// A key combination on any keyboard, modifiers first.
    Keys(Vec<Code>),
    /// One device button, on every slot of its type.
    Button { type_id: String, input: InputId },
}

fn yes() -> bool {
    true
}

/// Every setting is written, defaults included, so a hand editor sees them all.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Settings {
    pub version: u32,
    /// Profile ids; profiles not in it follow A–Z, unknown ids are ignored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile_order: Vec<String>,
    #[serde(default)]
    pub profile_sort: ProfileSort,
    #[serde(
        default,
        with = "quick_record",
        skip_serializing_if = "Option::is_none"
    )]
    pub quick_record: Option<QuickRecord>,
    #[serde(default = "yes")]
    pub notify_recording: bool,
    #[serde(default = "yes")]
    pub tray_icon: bool,
    #[serde(default = "yes")]
    pub close_keeps_running: bool,
    #[serde(default = "yes")]
    pub record_ignore_own_window: bool,
    #[serde(default)]
    pub record_mouse_movement: bool,
    #[serde(default)]
    pub record_cursor_position: bool,
    #[serde(default)]
    pub show_all_devices: bool,
    #[serde(default = "yes")]
    pub check_updates: bool,
    #[serde(default = "yes")]
    pub notify_profile_switch: bool,
    #[serde(default)]
    pub notify_dpi_change: bool,
    #[serde(default)]
    pub theme: Theme,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            version: VERSION,
            profile_order: Vec::new(),
            profile_sort: ProfileSort::Custom,
            quick_record: None,
            notify_recording: true,
            tray_icon: true,
            close_keeps_running: true,
            record_ignore_own_window: true,
            record_mouse_movement: false,
            record_cursor_position: false,
            show_all_devices: false,
            check_updates: true,
            notify_profile_switch: true,
            notify_dpi_change: false,
            theme: Theme::System,
        }
    }
}

impl Settings {
    pub fn parse(text: &str) -> Result<Parsed<Settings>, LoadError> {
        let mut item: Settings = parse::parse(text)?;
        let mut warnings = Vec::new();
        if let Some(QuickRecord::Keys(keys)) = &item.quick_record
            && let Some(why) = refused_combination(keys)
        {
            warnings.push(Warning::new(
                "quick-record",
                format!("{why}; no quick-record shortcut is set"),
            ));
            item.quick_record = None;
        }
        Ok(Parsed { item, warnings })
    }

    pub fn to_toml(&self, existing: Option<&str>) -> String {
        rewrite::write(self, existing)
    }
}

/// Ctrl+Alt+Backspace is the emergency stop and Ctrl+Alt+F1–F7 switch consoles: refused as the
/// quick-record shortcut (`SPEC.md` §5.1 Macros).
pub fn refused_combination(keys: &[Code]) -> Option<&'static str> {
    let has = |names: &[&str]| {
        keys.iter()
            .any(|k| k.name().is_some_and(|n| names.contains(&n)))
    };
    let ctrl_alt = has(&["KEY_LEFTCTRL", "KEY_RIGHTCTRL"]) && has(&["KEY_LEFTALT", "KEY_RIGHTALT"]);
    let last = keys.last().and_then(|k| k.name());
    match last {
        Some("KEY_BACKSPACE") if ctrl_alt => Some("Ctrl+Alt+Backspace is the emergency stop"),
        Some("KEY_F1" | "KEY_F2" | "KEY_F3" | "KEY_F4" | "KEY_F5" | "KEY_F6" | "KEY_F7")
            if ctrl_alt =>
        {
            Some("Ctrl+Alt+F1–F7 switch to another console")
        }
        _ => None,
    }
}

mod quick_record {
    use super::*;

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Raw {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keys: Option<Vec<String>>,
        #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
        type_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input: Option<String>,
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<Option<QuickRecord>, D::Error> {
        use serde::de::Error;
        let r = Raw::deserialize(d)?;
        match (r.keys, r.type_id, r.input) {
            (Some(keys), None, None) if !keys.is_empty() => keys
                .iter()
                .map(|k| keyboard_key(k))
                .collect::<Result<Vec<_>, _>>()
                .map(|k| Some(QuickRecord::Keys(k)))
                .map_err(D::Error::custom),
            (None, Some(type_id), Some(input)) if crate::ids::valid_id(&type_id) => {
                InputId::parse(&input)
                    .map(|input| Some(QuickRecord::Button { type_id, input }))
                    .map_err(|e| D::Error::custom(format!("`{input}` isn't an input id: {e}")))
            }
            _ => Err(D::Error::custom(
                "quick-record is either { keys = [...] } or { type = \"<type-id>\", input = \"<input id>\" }",
            )),
        }
    }

    pub fn serialize<S: serde::Serializer>(
        q: &Option<QuickRecord>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let raw = match q {
            Some(QuickRecord::Keys(keys)) => Raw {
                keys: Some(keys.iter().map(|k| k.to_string()).collect()),
                type_id: None,
                input: None,
            },
            Some(QuickRecord::Button { type_id, input }) => Raw {
                keys: None,
                type_id: Some(type_id.clone()),
                input: Some(input.to_string()),
            },
            None => return s.serialize_none(),
        };
        raw.serialize(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_and_defaults() {
        let s =
            Settings::parse(include_str!("../../../docs/examples/config/settings.toml")).unwrap();
        assert_eq!(s.warnings, []);
        let s = s.item;
        assert_eq!(s.profile_order.len(), 2);
        assert_eq!(
            s.quick_record,
            Some(QuickRecord::Button {
                type_id: "logitech-g910".into(),
                input: InputId::parse("hidpp/MR").unwrap()
            })
        );
        assert_eq!(
            Settings {
                profile_order: vec![],
                quick_record: None,
                ..s
            },
            Settings::default()
        );
        assert_eq!(
            Settings::parse("version = 1\n").unwrap().item,
            Settings::default()
        );
    }

    #[test]
    fn quick_record_forms() {
        let parse = |q: &str| Settings::parse(&format!("version = 1\nquick-record = {q}\n"));
        let s = parse("{ keys = [\"KEY_LEFTCTRL\", \"KEY_LEFTALT\", \"KEY_R\"] }").unwrap();
        assert!(matches!(s.item.quick_record, Some(QuickRecord::Keys(ref k)) if k.len() == 3));
        for refused in [
            "{ keys = [\"KEY_RIGHTCTRL\", \"KEY_LEFTALT\", \"KEY_BACKSPACE\"] }",
            "{ keys = [\"KEY_LEFTCTRL\", \"KEY_RIGHTALT\", \"KEY_F3\"] }",
        ] {
            let s = parse(refused).unwrap();
            assert_eq!(s.item.quick_record, None, "{refused}");
            assert_eq!(s.warnings.len(), 1);
        }
        assert_eq!(
            parse("{ keys = [\"KEY_LEFTCTRL\", \"KEY_F8\"] }")
                .unwrap()
                .warnings,
            []
        );
        for bad in [
            "{ keys = [] }",
            "{ type = \"x\" }",
            "{ keys = [\"KEY_A\"], type = \"x\", input = \"a/B\" }",
            "{ type = \"x\", input = \"bad\" }",
            "\"KEY_A\"",
        ] {
            assert!(matches!(parse(bad), Err(LoadError::Broken(_))), "{bad}");
        }
    }
}
