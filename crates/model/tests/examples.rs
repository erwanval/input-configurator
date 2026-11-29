//! Every file in `docs/examples/config/` loads with the real code, with no warning, and writing
//! it back unchanged gives the same bytes (ADR 0015), so the examples can't drift from the schema.

use std::path::Path;

use ic_model::device_settings::DeviceSettings;
use ic_model::ids::{ItemPath, PathKind, classify};
use ic_model::macros::Macro;
use ic_model::preset::Preset;
use ic_model::profile::Profile;
use ic_model::settings::Settings;
use ic_model::{LoadError, Warning};

fn files(dir: &Path, root: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, root, out);
        } else {
            out.push(
                path.strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned(),
            );
        }
    }
}

/// Parses and rewrites one file: `(warnings, rewritten text)`.
fn load(item: &ItemPath, text: &str) -> Result<(Vec<Warning>, String), LoadError> {
    fn go<T>(
        parsed: Result<ic_model::Parsed<T>, LoadError>,
        write: impl Fn(&T) -> String,
    ) -> Result<(Vec<Warning>, String), LoadError> {
        let p = parsed?;
        Ok((p.warnings, write(&p.item)))
    }
    match item {
        ItemPath::Settings => go(Settings::parse(text), |s| s.to_toml(Some(text))),
        ItemPath::Profile { .. } => go(Profile::parse(text), |s| s.to_toml(Some(text))),
        ItemPath::Preset { .. } => go(Preset::parse(text), |s| s.to_toml(Some(text))),
        ItemPath::Macro { .. } => go(Macro::parse(text), |s| s.to_toml(Some(text))),
        ItemPath::DeviceSettings(_) => go(DeviceSettings::parse(text), |s| s.to_toml(Some(text))),
        ItemPath::Type { .. } => panic!("no type file among the examples yet"),
    }
}

#[test]
fn every_example_loads_and_rewrites_identically() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/config");
    let mut paths = Vec::new();
    files(&root, &root, &mut paths);
    paths.sort();
    assert!(paths.len() >= 9, "{paths:?}");
    for rel in paths {
        let PathKind::Item(item) = classify(&rel) else {
            panic!("{rel} isn't an item file");
        };
        let text = std::fs::read_to_string(root.join(&rel)).unwrap();
        let (warnings, again) = load(&item, &text).unwrap_or_else(|e| panic!("{rel}: {e}"));
        assert_eq!(warnings, [], "{rel}");
        assert_eq!(again, text, "{rel}: written back unchanged");
    }
}

#[test]
fn the_state_example_loads() {
    let text = include_str!("../../../docs/examples/state/state.toml");
    assert!(ic_model::state::State::parse(text).is_ok());
}
