//! Writing files: a fresh layout for new files, and a key-by-key merge into an existing file so a
//! hand-edited file keeps its comments and formatting (ADR 0015, Rewrites that keep comments).
//!
//! Merge rules: unchanged values keep their formatting and comments; changed values are replaced
//! in place, keeping the comment after them; new keys are appended; removed keys are deleted.
//! Arrays are merged element by element, so editing one macro step keeps the others' comments.
//! If the existing text isn't valid TOML, the fresh file is written instead.

use serde::Serialize;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};

/// Keys whose inline table stays inline (`quick-record = { … }`).
const KEEP_INLINE: &[&str] = &["quick-record"];

pub(crate) fn write<T: Serialize>(item: &T, existing: Option<&str>) -> String {
    let fresh = fresh(item);
    match existing {
        Some(old) => merge(old, &fresh),
        None => fresh.to_string(),
    }
}

/// The new file's layout: nested tables as `[a."b"]` sections with a blank line before them,
/// arrays of inline tables one element per line, everything else inline.
fn fresh<T: Serialize>(item: &T) -> DocumentMut {
    let mut doc = toml_edit::ser::to_document(item).expect("configuration types always serialise");
    layout_table(doc.as_table_mut(), true);
    doc
}

fn layout_table(table: &mut Table, root: bool) {
    table.set_implicit(true);
    if !root {
        table.decor_mut().set_prefix("\n");
    }
    for (key, item) in table.iter_mut() {
        if let Item::Value(Value::InlineTable(_)) = item
            && !KEEP_INLINE.contains(&key.get())
        {
            let Item::Value(Value::InlineTable(t)) = std::mem::take(item) else {
                unreachable!()
            };
            *item = Item::Table(t.into_table());
        }
        match item {
            Item::Table(t) => layout_table(t, false),
            Item::Value(Value::Array(a)) => layout_array(a),
            _ => {}
        }
    }
}

fn layout_array(a: &mut Array) {
    if a.iter().any(Value::is_inline_table) {
        for v in a.iter_mut() {
            v.decor_mut().set_prefix("\n  ");
        }
        a.set_trailing("\n");
        a.set_trailing_comma(true);
    }
}

/// Merges `fresh` into `existing`'s text.
pub fn merge(existing: &str, fresh: &DocumentMut) -> String {
    let Ok(mut doc) = existing.parse::<DocumentMut>() else {
        return fresh.to_string();
    };
    merge_table(doc.as_table_mut(), fresh.as_table());
    doc.to_string()
}

fn merge_table(old: &mut Table, new: &Table) {
    let gone: Vec<String> = old
        .iter()
        .map(|(k, _)| k.to_owned())
        .filter(|k| !new.contains_key(k))
        .collect();
    for k in gone {
        old.remove(&k);
    }
    for (k, new_item) in new.iter() {
        match old.get_mut(k) {
            Some(old_item) => merge_item(old_item, new_item),
            None => {
                let mut item = new_item.clone();
                clear_positions(&mut item);
                old.insert(k, item);
            }
        }
    }
}

fn merge_item(old: &mut Item, new: &Item) {
    match (old, new) {
        (Item::Table(o), Item::Table(n)) => merge_table(o, n),
        (Item::Value(o), Item::Value(n)) => merge_value(o, n),
        (old, new) => {
            let mut item = new.clone();
            clear_positions(&mut item);
            *old = item;
        }
    }
}

fn merge_value(old: &mut Value, new: &Value) {
    if same(old, new) {
        return;
    }
    match (&mut *old, new) {
        (Value::Array(o), Value::Array(n)) => merge_array(o, n),
        (Value::InlineTable(o), Value::InlineTable(n)) => merge_inline(o, n),
        (o, n) => {
            let decor = o.decor().clone();
            *o = n.clone();
            *o.decor_mut() = decor;
        }
    }
}

fn merge_array(old: &mut Array, new: &Array) {
    while old.len() > new.len() {
        old.remove(old.len() - 1);
    }
    for (i, n) in new.iter().enumerate() {
        match old.get_mut(i) {
            Some(o) => merge_value(o, n),
            None => {
                // Indent like the previous element (without its comments), so a multi-line
                // array stays one.
                let indent = i
                    .checked_sub(1)
                    .and_then(|p| old.get(p))
                    .and_then(|p| p.decor().prefix().and_then(|p| p.as_str()))
                    .and_then(|p| p.rsplit_once('\n').map(|(_, indent)| format!("\n{indent}")));
                let mut v = n.clone();
                v.decor_mut()
                    .set_prefix(indent.unwrap_or_else(|| " ".into()));
                v.decor_mut().set_suffix("");
                if i == 0 {
                    v.decor_mut().set_prefix("");
                }
                old.push_formatted(v);
            }
        }
    }
}

fn merge_inline(old: &mut InlineTable, new: &InlineTable) {
    let gone: Vec<String> = old
        .iter()
        .map(|(k, _)| k.to_owned())
        .filter(|k| !new.contains_key(k))
        .collect();
    for k in gone {
        old.remove(&k);
    }
    for (k, n) in new.iter() {
        match old.get_mut(k) {
            Some(o) => merge_value(o, n),
            None => {
                old.insert(k, n.clone());
            }
        }
    }
}

/// Equal as TOML values, whatever their formatting.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.value() == b.value(),
        (Value::Integer(a), Value::Integer(b)) => a.value() == b.value(),
        (Value::Float(a), Value::Float(b)) => a.value() == b.value(),
        (Value::Boolean(a), Value::Boolean(b)) => a.value() == b.value(),
        (Value::Datetime(a), Value::Datetime(b)) => a.value() == b.value(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same(a, b))
        }
        (Value::InlineTable(a), Value::InlineTable(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
        }
        _ => false,
    }
}

/// A table taken from the fresh document goes after its siblings in the existing one.
fn clear_positions(item: &mut Item) {
    if let Item::Table(t) = item {
        t.set_position(None);
        for (_, i) in t.iter_mut() {
            clear_positions(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::mapping::{Action, Mapping};
    use crate::preset::Preset;
    use ic_codes::{Code, InputId};

    const NAGA: &str = include_str!(
        "../../../docs/examples/config/presets/razer-naga-trinity/5e0f9a7c-3d21-4b8e-8f6a-1c2d3e4f5a6b.toml"
    );

    fn id(s: &str) -> InputId {
        InputId::parse(s).unwrap()
    }

    #[test]
    fn unchanged_is_byte_identical() {
        let p = Preset::parse(NAGA).unwrap().item;
        assert_eq!(p.to_toml(Some(NAGA)), NAGA);
    }

    #[test]
    fn one_mapping_changed_keeps_the_rest() {
        let mut p = Preset::parse(NAGA).unwrap().item;
        p.mappings.get_mut(&id("side12/KEY_3")).unwrap().action =
            Action::Key(vec![Code::from_name("KEY_T").unwrap()]);
        let text = p.to_toml(Some(NAGA));
        assert_eq!(
            text,
            NAGA.replace("keys = [\"KEY_R\"]", "keys = [\"KEY_T\"]")
        );
    }

    #[test]
    fn interval_changed_keeps_its_comment() {
        let mut p = Preset::parse(NAGA).unwrap().item;
        p.mappings.get_mut(&id("side12/KEY_1")).unwrap().interval =
            Some(crate::millis::Millis::Range(80, 120));
        let text = p.to_toml(Some(NAGA));
        assert_eq!(
            text,
            NAGA.replace("interval-ms = [90, 110]", "interval-ms = [80, 120]")
        );
    }

    #[test]
    fn mapping_added_and_removed() {
        let mut p = Preset::parse(NAGA).unwrap().item;
        p.mappings.remove(&id("side7/KEY_1"));
        p.mappings.insert(
            id("side12/KEY_4"),
            Mapping {
                action: Action::Disabled,
                ..Mapping::default()
            },
        );
        let text = p.to_toml(Some(NAGA));
        assert!(!text.contains("side7/KEY_1"), "{text}");
        assert!(text.contains("# 12-button panel"), "{text}");
        assert!(
            text.contains("# random interval, drawn for each repetition"),
            "{text}"
        );
        assert!(
            text.contains("\n[mappings.\"side12/KEY_4\"]\naction = \"disabled\"\n"),
            "{text}"
        );
        assert_eq!(Preset::parse(&text).unwrap().item, p);
        // Order: the existing mappings stay where they were.
        let a = text.find("side12/KEY_1").unwrap();
        let b = text.find("main/BTN_EXTRA").unwrap();
        assert!(a < b);
    }

    #[test]
    fn broken_existing_text_is_replaced() {
        let p = Preset::new("P");
        assert_eq!(p.to_toml(Some("not [ toml")), "version = 1\nname = \"P\"\n");
    }

    #[test]
    fn fresh_layout() {
        let p = Preset::parse(NAGA).unwrap().item;
        let text = p.to_toml(None);
        assert!(
            text.starts_with(
                "version = 1\nname = \"Action games\"\nstart-dpi-stage = 2\n\n[mappings.\""
            ),
            "{text}"
        );
        assert!(!text.contains("[mappings]\n"), "{text}");
        assert_eq!(Preset::parse(&text).unwrap().item, p);
    }
}
