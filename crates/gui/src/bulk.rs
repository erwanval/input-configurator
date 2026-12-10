//! *Delete…* on several items of a list (SPEC §5.1 Profiles, Multi-select in item lists): each
//! item follows its own deletion rule, the ones in use are listed with what unbinding does, and
//! everything goes in one batch, so one undo brings it all back.

use ic_model::delete::Item;
use slint::SharedString;

use crate::app::App;
use crate::client::Client;
use crate::view;
use crate::{DialogChoice, DialogInfo};

impl App {
    fn item_name(&self, item: &Item) -> String {
        match item {
            Item::Macro(id) => self.macro_name(id),
            Item::Profile(id) => self
                .data
                .config
                .profiles
                .get(id)
                .map_or_else(|| id.clone(), |p| p.name.clone()),
            Item::Preset { type_id, id } => format!(
                "{} ({})",
                view::preset_label(&self.data.config, type_id, id),
                view::preset_slot(&self.data, type_id, id).name
            ),
        }
    }

    /// What uses an item, in words; empty when nothing does.
    fn item_use(&self, item: &Item) -> String {
        let config = &self.data.config;
        let plural = |n: usize, one: &str, many: &str| {
            if n == 1 {
                format!("1 {one}")
            } else {
                format!("{n} {many}")
            }
        };
        match item {
            Item::Macro(id) => match ic_model::delete::macro_uses(config, id).len() {
                0 => String::new(),
                n => format!("used by {}", plural(n, "button", "buttons")),
            },
            Item::Profile(id) => {
                if ic_model::delete::profile_uses(config, id).in_use() {
                    "buttons switch to it".into()
                } else {
                    String::new()
                }
            }
            Item::Preset { type_id, id } => {
                let u = ic_model::delete::preset_uses(config, type_id, id);
                if !u.profiles.is_empty() {
                    format!(
                        "used by {}",
                        plural(u.profiles.len(), "profile entry", "profile entries")
                    )
                } else if u.in_use() {
                    "buttons switch to it".into()
                } else {
                    String::new()
                }
            }
        }
    }

    fn kind_word(items: &[Item]) -> &'static str {
        match items.first() {
            Some(Item::Macro(_)) => "macros",
            Some(Item::Profile(_)) => "profiles",
            _ => "presets",
        }
    }

    /// The bulk delete dialog (mockup v4 `dBulkDel`).
    pub(crate) fn bulk_dialog(&self, items: &[Item]) -> DialogInfo {
        let rows: Vec<(String, String)> = items
            .iter()
            .map(|i| (self.item_name(i), self.item_use(i)))
            .collect();
        let used = rows.iter().filter(|(_, u)| !u.is_empty()).count();
        let kind = Self::kind_word(items);
        let mut notes: Vec<String> = rows
            .iter()
            .map(|(n, u)| {
                if u.is_empty() {
                    n.clone()
                } else {
                    format!("{n} · {u}")
                }
            })
            .collect();
        let active = self.data.status.as_ref().and_then(|s| s.profile_id.clone());
        let bulk = ic_model::delete::delete_many(&self.data.config, items, active.as_deref());
        if let Some(kept) = &bulk.kept_last {
            notes.push(format!(
                "“{}” stays: the last profile can’t be deleted.",
                self.item_name(&Item::Profile(kept.clone()))
            ));
        }
        if used > 0 {
            notes.push(format!(
                "Items in use follow their own rule ({}). You can undo this as one step.",
                if kind == "presets" {
                    "switch the profiles to No preset, unbind buttons"
                } else {
                    "unbind buttons"
                }
            ));
        }
        let choices: Vec<DialogChoice> = if used > 0 && used < rows.len() {
            vec![DialogChoice {
                title: format!("Delete only the {} unused", rows.len() - used).into(),
                badge: SharedString::new(),
                detail: "The items in use stay as they are.".into(),
            }]
        } else {
            Vec::new()
        };
        DialogInfo {
            shown: true,
            title: format!("Delete {} {kind}?", rows.len()).into(),
            summary: SharedString::new(),
            notes: self.rows.get(
                "dialog.notes",
                notes
                    .into_iter()
                    .map(SharedString::from)
                    .collect::<Vec<_>>(),
            ),
            choices: self.rows.get("dialog.choices", choices),
            confirm: if used == 0 {
                "Delete"
            } else if kind == "presets" {
                "Switch to No preset, unbind and delete all"
            } else {
                "Unbind and delete all"
            }
            .into(),
            danger: true,
            ..DialogInfo::default()
        }
    }

    /// Deletes the items (only the unused ones with `unused_only`) as one batch.
    pub(crate) fn bulk_delete(&mut self, client: &Client, items: &[Item], unused_only: bool) {
        let items: Vec<Item> = items
            .iter()
            .filter(|i| !unused_only || self.item_use(i).is_empty())
            .cloned()
            .collect();
        if items.is_empty() {
            return;
        }
        let active = self.data.status.as_ref().and_then(|s| s.profile_id.clone());
        let bulk = ic_model::delete::delete_many(&self.data.config, &items, active.as_deref());
        let n = items
            .iter()
            .filter(|i| !matches!(i, Item::Profile(p) if Some(p) == bulk.kept_last.as_ref()))
            .count();
        let label = format!("Delete {n} {}", Self::kind_word(&items));
        let edit = crate::edit::deletion(&self.data, bulk.deletion, label);
        for i in &items {
            match i {
                Item::Macro(id) if self.mac.current.as_deref() == Some(id.as_str()) => {
                    self.mac.current = None;
                    self.mac.draft = None;
                }
                Item::Profile(id) if self.profile_sel.as_deref() == Some(id.as_str()) => {
                    self.profile_sel = None;
                }
                Item::Preset { type_id, id }
                    if self.preset_sel.as_ref() == Some(&(type_id.clone(), id.clone())) =>
                {
                    self.preset_sel = None;
                    self.selected = None;
                }
                _ => {}
            }
        }
        self.mac.picked.clear();
        self.picked_profiles.clear();
        self.picked_presets.clear();
        let place = match items.first() {
            Some(Item::Macro(_)) => "Macros",
            Some(Item::Profile(_)) => "Profiles",
            _ => "Presets",
        };
        self.send_edit(client, edit, place);
    }
}

/// A click in an item list (SPEC §5.1 Profiles, Multi-select, with the macro steps' rules):
/// alone it clears the multi-selection and opens the item (`false`); Ctrl adds or removes one,
/// starting from the item shown; Shift selects the range from the last clicked item (or the one
/// shown); Ctrl+Shift adds that range. Those return `true`: only the selection changed.
pub fn pick<K: Clone + PartialEq>(
    picked: &mut Vec<K>,
    anchor: &mut Option<K>,
    order: &[K],
    current: Option<&K>,
    k: &K,
    ctrl: bool,
    shift: bool,
) -> bool {
    let from = anchor
        .clone()
        .filter(|a| order.contains(a))
        .or_else(|| current.cloned());
    let seed = |picked: &mut Vec<K>| {
        if picked.is_empty()
            && let Some(c) = current
        {
            picked.push(c.clone());
        }
    };
    if shift && let Some(a) = from {
        let (Some(x), Some(y)) = (
            order.iter().position(|o| *o == a),
            order.iter().position(|o| o == k),
        ) else {
            return true;
        };
        let range = &order[x.min(y)..=x.max(y)];
        if ctrl {
            seed(picked);
            for r in range {
                if !picked.contains(r) {
                    picked.push(r.clone());
                }
            }
        } else {
            *picked = range.to_vec();
        }
        return true;
    }
    if ctrl {
        seed(picked);
        match picked.iter().position(|p| p == k) {
            Some(i) => {
                picked.remove(i);
            }
            None => picked.push(k.clone()),
        }
        *anchor = Some(k.clone());
        return true;
    }
    picked.clear();
    *anchor = Some(k.clone());
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_clicks_follow_the_step_rules() {
        let order = ["a", "b", "c", "d"];
        let (mut picked, mut anchor) = (Vec::new(), None);
        let mut click = |k: &'static str, ctrl, shift, picked: &mut Vec<&'static str>| {
            pick(picked, &mut anchor, &order, Some(&"b"), &k, ctrl, shift)
        };
        assert!(click("d", true, false, &mut picked));
        assert_eq!(picked, ["b", "d"], "Ctrl starts from the item shown");
        assert!(click("a", false, true, &mut picked));
        assert_eq!(picked, ["a", "b", "c", "d"], "Shift: from the last clicked");
        assert!(click("c", true, false, &mut picked));
        assert_eq!(picked, ["a", "b", "d"]);
        assert!(
            !click("c", false, false, &mut picked),
            "a plain click opens it"
        );
        assert!(picked.is_empty());
    }
}
