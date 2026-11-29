//! A profile: which preset each slot uses (`profiles/<id>.toml`, ADR 0015). A slot with no entry
//! is on No preset.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::{NO_PRESET, NO_PRESET_EXCEPT_GLOBAL, SlotRef};
use crate::names::{NameKind, check_name};
use crate::{LoadError, Parsed, VERSION, parse, rewrite};

/// A slot's entry. No preset is the absence of an entry.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Entry {
    /// A preset id of the slot's type. It may not exist ("Preset missing", `SPEC.md` §5.2).
    Preset(String),
    NoPresetExceptGlobal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Profile {
    pub version: u32,
    pub name: String,
    #[serde(default, with = "entries", skip_serializing_if = "BTreeMap::is_empty")]
    pub entries: BTreeMap<SlotRef, Entry>,
}

impl Profile {
    pub fn new(name: impl Into<String>) -> Profile {
        Profile {
            version: VERSION,
            name: name.into(),
            entries: BTreeMap::new(),
        }
    }

    pub fn parse(text: &str) -> Result<Parsed<Profile>, LoadError> {
        let item: Profile = parse::parse(text)?;
        let mut warnings = Vec::new();
        check_name(&item.name, NameKind::Profile, &mut warnings);
        Ok(Parsed { item, warnings })
    }

    pub fn to_toml(&self, existing: Option<&str>) -> String {
        rewrite::write(self, existing)
    }
}

mod entries {
    use super::*;

    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    struct Key(SlotRef);

    impl<'de> Deserialize<'de> for Key {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Key, D::Error> {
            let s = String::deserialize(d)?;
            SlotRef::parse(&s).map(Key).ok_or_else(|| {
                serde::de::Error::custom(format!(
                    "`{s}` isn't a slot: an entry's key is \"<type-id>/<slot number>\""
                ))
            })
        }
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<BTreeMap<SlotRef, Entry>, D::Error> {
        // Keys parse one by one, so a bad one is reported with its line.
        Ok(BTreeMap::<Key, String>::deserialize(d)?
            .into_iter()
            .filter_map(|(k, v)| match v.as_str() {
                // Written by hand: the same as no entry.
                NO_PRESET => None,
                NO_PRESET_EXCEPT_GLOBAL => Some((k.0, Entry::NoPresetExceptGlobal)),
                _ => Some((k.0, Entry::Preset(v))),
            })
            .collect())
    }

    pub fn serialize<S: serde::Serializer>(
        e: &BTreeMap<SlotRef, Entry>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let raw: BTreeMap<String, &str> = e
            .iter()
            .map(|(k, v)| {
                let v = match v {
                    Entry::Preset(id) => id.as_str(),
                    Entry::NoPresetExceptGlobal => NO_PRESET_EXCEPT_GLOBAL,
                };
                (k.to_string(), v)
            })
            .collect();
        raw.serialize(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples() {
        let p = Profile::parse(include_str!(
            "../../../docs/examples/config/profiles/8c1d3e2a-5b7f-4c1e-9a0d-2f6b7e8c9d10.toml"
        ))
        .unwrap();
        assert_eq!(p.warnings, []);
        assert_eq!(p.item.entries.len(), 4);
        assert_eq!(
            p.item.entries[&SlotRef::new("xbox-one-controller", 2)],
            Entry::Preset("1f4b6d8e-2a3c-4e5f-a6b7-c8d9e0f1a2b3".into())
        );
        let p = Profile::parse(include_str!(
            "../../../docs/examples/config/profiles/2a77e5d3-c1b9-4f8e-a7d6-c5b4a3f2e1d0.toml"
        ))
        .unwrap();
        assert_eq!(
            p.item.entries[&SlotRef::new("razer-naga-trinity", 1)],
            Entry::NoPresetExceptGlobal
        );
    }

    #[test]
    fn entries() {
        let p = Profile::parse(
            "version = 1\nname = \"P\"\n[entries]\n\"x/1\" = \"none\"\n\"x/2\" = \"a\"\n",
        )
        .unwrap()
        .item;
        assert_eq!(p.entries.len(), 1, "\"none\" is the same as no entry");
        for bad in ["\"x\" = \"a\"", "\"x/0\" = \"a\"", "\"x/1\" = 1"] {
            let text = format!("version = 1\nname = \"P\"\n[entries]\n{bad}\n");
            let Err(LoadError::Broken(e)) = Profile::parse(&text) else {
                panic!("{bad}")
            };
            assert!(e.starts_with("line"), "{e}");
        }
        assert_eq!(
            Profile::new("Default profile").to_toml(None),
            "version = 1\nname = \"Default profile\"\n"
        );
    }
}
