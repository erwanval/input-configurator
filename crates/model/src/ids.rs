//! Item ids, slot references and what a path in the configuration folder holds (`SPEC.md` §6.5,
//! ADR 0015 Folder layout). The path alone gives an item's id, type and slot.

use std::fmt;

/// Preset targets with these meanings; never item ids (ADR 0015).
pub const NO_PRESET: &str = "none";
pub const NO_PRESET_EXCEPT_GLOBAL: &str = "none-except-global-buttons";

const MAX_ID: usize = 64;

/// 1–64 ASCII letters, digits, `-` or `_`, and not one of the reserved words. Type ids follow the
/// same rule (shipped ids and generic ids alike, ADR 0018).
pub fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_ID
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && s != NO_PRESET
        && s != NO_PRESET_EXCEPT_GLOBAL
}

/// A slot of a type: `<type-id>/<slot>`, slot numbers from 1 (`SPEC.md` §4.2).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SlotRef {
    pub type_id: String,
    pub slot: u32,
}

impl SlotRef {
    pub fn new(type_id: impl Into<String>, slot: u32) -> SlotRef {
        SlotRef {
            type_id: type_id.into(),
            slot,
        }
    }

    pub fn parse(s: &str) -> Option<SlotRef> {
        let (type_id, slot) = s.split_once('/')?;
        Some(SlotRef::new(type_id, parse_slot(slot)?)).filter(|r| valid_id(&r.type_id))
    }
}

impl fmt::Display for SlotRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.type_id, self.slot)
    }
}

/// A slot number as written in paths and keys: a positive decimal with no leading zero.
fn parse_slot(s: &str) -> Option<u32> {
    if s.starts_with('0') || s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// The configuration files that hold items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemPath {
    Settings,
    Profile {
        id: String,
    },
    Preset {
        type_id: String,
        id: String,
    },
    Macro {
        id: String,
    },
    DeviceSettings(SlotRef),
    /// A stored generic definition (ADR 0018).
    Type {
        type_id: String,
    },
}

impl ItemPath {
    /// The path relative to the configuration folder.
    pub fn path(&self) -> String {
        match self {
            ItemPath::Settings => "settings.toml".into(),
            ItemPath::Profile { id } => format!("profiles/{id}.toml"),
            ItemPath::Preset { type_id, id } => format!("presets/{type_id}/{id}.toml"),
            ItemPath::Macro { id } => format!("macros/{id}.toml"),
            ItemPath::DeviceSettings(s) => format!("device-settings/{}/{}.toml", s.type_id, s.slot),
            ItemPath::Type { type_id } => format!("types/{type_id}.toml"),
        }
    }
}

/// What a file found in the configuration folder is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathKind {
    Item(ItemPath),
    /// Not loaded and not reported: other files, `.broken` copies, the app's own `.<name>.tmp`
    /// files, editor leftovers, `backups/`.
    Ignored,
    /// A `.toml` file in an item folder whose name isn't a valid id: reported as "file name not
    /// usable" (`SPEC.md` §6.5).
    Unusable,
}

/// `rel` is relative to the configuration folder, with `/` separators.
pub fn classify(rel: &str) -> PathKind {
    let parts: Vec<&str> = rel.split('/').collect();
    let Some(file) = parts.last() else {
        return PathKind::Ignored;
    };
    let Some(stem) = file.strip_suffix(".toml") else {
        return PathKind::Ignored;
    };
    if file.starts_with('.') {
        return PathKind::Ignored;
    }
    let item = |ok: bool, path: ItemPath| {
        if ok {
            PathKind::Item(path)
        } else {
            PathKind::Unusable
        }
    };
    match parts.as_slice() {
        ["settings.toml"] => PathKind::Item(ItemPath::Settings),
        ["profiles", _] => item(valid_id(stem), ItemPath::Profile { id: stem.into() }),
        ["macros", _] => item(valid_id(stem), ItemPath::Macro { id: stem.into() }),
        ["types", _] => item(
            valid_id(stem),
            ItemPath::Type {
                type_id: stem.into(),
            },
        ),
        ["presets", type_id, _] => item(
            valid_id(type_id) && valid_id(stem),
            ItemPath::Preset {
                type_id: (*type_id).into(),
                id: stem.into(),
            },
        ),
        ["device-settings", type_id, _] => match parse_slot(stem) {
            Some(slot) if valid_id(type_id) => {
                PathKind::Item(ItemPath::DeviceSettings(SlotRef::new(*type_id, slot)))
            }
            _ => PathKind::Unusable,
        },
        _ => PathKind::Ignored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        for ok in [
            "fps2",
            "8c1d3e2a-5b7f-4c1e-9a0d-2f6b7e8c9d10",
            "A_b-9",
            &"x".repeat(64),
        ] {
            assert!(valid_id(ok), "{ok}");
        }
        for bad in [
            "",
            ".x",
            "a b",
            "é",
            "a.b",
            "none",
            "none-except-global-buttons",
            &"x".repeat(65),
        ] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn slot_refs() {
        let s = SlotRef::parse("razer-naga-trinity/2").unwrap();
        assert_eq!(s, SlotRef::new("razer-naga-trinity", 2));
        assert_eq!(s.to_string(), "razer-naga-trinity/2");
        for bad in [
            "x",
            "x/0",
            "x/01",
            "x/-1",
            "x/1/2",
            "/1",
            "x/a",
            "x y/1",
            "x/99999999999",
        ] {
            assert_eq!(SlotRef::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn paths() {
        use ItemPath::*;
        let cases = [
            ("settings.toml", PathKind::Item(Settings)),
            (
                "profiles/p1.toml",
                PathKind::Item(Profile { id: "p1".into() }),
            ),
            ("macros/m.toml", PathKind::Item(Macro { id: "m".into() })),
            (
                "types/usb-1234-5678.toml",
                PathKind::Item(Type {
                    type_id: "usb-1234-5678".into(),
                }),
            ),
            (
                "presets/logitech-g910/fps.toml",
                PathKind::Item(Preset {
                    type_id: "logitech-g910".into(),
                    id: "fps".into(),
                }),
            ),
            (
                "device-settings/xbox-one-controller/2.toml",
                PathKind::Item(DeviceSettings(SlotRef::new("xbox-one-controller", 2))),
            ),
            ("profiles/my profile.toml", PathKind::Unusable),
            ("profiles/none.toml", PathKind::Unusable),
            ("device-settings/x/01.toml", PathKind::Unusable),
            ("device-settings/x/guest.toml", PathKind::Unusable),
            ("profiles/p1.toml.broken", PathKind::Ignored),
            ("profiles/.p1.toml.tmp", PathKind::Ignored),
            ("profiles/.hidden.toml", PathKind::Ignored),
            ("profiles/p1.toml~", PathKind::Ignored),
            ("backups/before-import.icx", PathKind::Ignored),
            ("notes.toml", PathKind::Ignored),
            ("profiles/sub/p.toml", PathKind::Ignored),
        ];
        for (path, kind) in cases {
            assert_eq!(classify(path), kind, "{path}");
            if let PathKind::Item(item) = kind {
                assert_eq!(item.path(), path);
            }
        }
    }
}
