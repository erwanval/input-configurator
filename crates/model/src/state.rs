//! The state file, `$XDG_STATE_HOME/input-configurator/state.toml` (ADR 0015, `SPEC.md` §6.5).
//!
//! It isn't configuration: the service rewrites it whole. What to do when it's missing or broken
//! (`SPEC.md` §5.2 Emergency stop and failures) is [`State::load`]'s job; keeping the broken file
//! as `state.toml.broken` is the caller's, which owns the files.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::VERSION;
use crate::forget::Forget;
use crate::ids::SlotRef;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct State {
    pub version: u32,
    /// The last active profile's id (`SPEC.md` §5.2 Profiles and state).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_profile: Option<String>,
    #[serde(default)]
    pub paused: bool,
    /// Per slot, keyed `<type-id>/<slot>`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub slots: BTreeMap<String, SlotState>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SlotState {
    /// The selected variant of a definition with variants (the Naga's side panel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pointer_hint_shown: bool,
}

/// What the service starts with.
#[derive(Debug, PartialEq, Eq)]
pub enum Loaded {
    /// Read as it is.
    Read(State),
    /// No file: not paused, nothing per slot, nothing to report.
    Missing(State),
    /// Unreadable: keep it as `state.toml.broken`, start **paused** with an empty state, and say
    /// why (the message names the key and line where it can).
    Broken { state: State, error: String },
}

impl Loaded {
    pub fn state(&self) -> &State {
        match self {
            Loaded::Read(s) | Loaded::Missing(s) | Loaded::Broken { state: s, .. } => s,
        }
    }
}

impl State {
    pub fn new() -> State {
        State {
            version: VERSION,
            ..State::default()
        }
    }

    /// `text` is the file's contents, or `None` if there's no file.
    pub fn load(text: Option<&str>) -> Loaded {
        let Some(text) = text else {
            return Loaded::Missing(State::new());
        };
        match State::parse(text) {
            Ok(s) => Loaded::Read(s),
            Err(error) => Loaded::Broken {
                state: State {
                    paused: true,
                    ..State::new()
                },
                error,
            },
        }
    }

    pub fn parse(text: &str) -> Result<State, String> {
        let state: State = toml_edit::de::from_str(text).map_err(|e| e.to_string())?;
        if state.version != VERSION {
            return Err(format!(
                "format version {} (this version reads {VERSION})",
                state.version
            ));
        }
        Ok(state)
    }

    /// *Forget this slot* (`SPEC.md` §4.2): the slot's state goes and the slots above it move
    /// with theirs. Returns the forgotten slot's state, for an undo.
    pub fn forget_slot(&mut self, forget: &Forget) -> Option<SlotState> {
        let (mut slots, other) = self.slot_refs();
        let forgotten = forget.apply_to(&mut slots);
        self.set_slot_refs(slots, other);
        forgotten
    }

    /// The undo of [`State::forget_slot`].
    pub fn unforget_slot(&mut self, forget: &Forget, forgotten: Option<SlotState>) {
        let (mut slots, other) = self.slot_refs();
        forget.undo_on(&mut slots, forgotten);
        self.set_slot_refs(slots, other);
    }

    /// The slot states by slot, and the keys that aren't slots (left as they are).
    fn slot_refs(&mut self) -> (BTreeMap<SlotRef, SlotState>, BTreeMap<String, SlotState>) {
        let mut slots = BTreeMap::new();
        let mut other = BTreeMap::new();
        for (k, v) in std::mem::take(&mut self.slots) {
            match SlotRef::parse(&k) {
                Some(s) => {
                    slots.insert(s, v);
                }
                None => {
                    other.insert(k, v);
                }
            }
        }
        (slots, other)
    }

    fn set_slot_refs(
        &mut self,
        slots: BTreeMap<SlotRef, SlotState>,
        other: BTreeMap<String, SlotState>,
    ) {
        self.slots = other;
        self.slots
            .extend(slots.into_iter().map(|(k, v)| (k.to_string(), v)));
    }

    pub fn to_toml(&self) -> String {
        let mut s = State {
            version: VERSION,
            ..self.clone()
        };
        s.slots.retain(|_, v| *v != SlotState::default());
        toml_edit::ser::to_string_pretty(&s).expect("the state always serialises")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_parses() {
        let s = State::parse(include_str!("../../../docs/examples/state/state.toml")).unwrap();
        assert!(!s.paused);
        assert_eq!(
            s.slots["razer-naga-trinity/1"].variant.as_deref(),
            Some("side12")
        );
    }

    #[test]
    fn missing_is_not_paused_and_broken_is() {
        assert_eq!(State::load(None), Loaded::Missing(State::new()));
        for text in [
            "version = 1\npaused = maybe\n",
            "version = 1\ntypo = true\n",
            "paused = true\n",
            "version = 2\n",
            "not toml",
        ] {
            let Loaded::Broken { state, error } = State::load(Some(text)) else {
                panic!("{text} should be broken");
            };
            assert!(state.paused, "{text}");
            assert!(!error.is_empty());
        }
        let Loaded::Broken { error, .. } = State::load(Some("version = 1\npaused = maybe\n"))
        else {
            panic!()
        };
        assert!(error.contains("line 2"), "{error}");
    }

    #[test]
    fn forgetting_a_slot_moves_the_state_above_it_and_its_undo_puts_it_back() {
        let mut s = State::new();
        let panel = |v: &str| SlotState {
            variant: Some(v.into()),
            pointer_hint_shown: false,
        };
        s.slots
            .insert("razer-naga-trinity/1".into(), panel("side7"));
        s.slots
            .insert("razer-naga-trinity/3".into(), panel("side12"));
        s.slots.insert("logitech-g910/2".into(), panel("x"));
        let before = s.clone();
        let f = Forget::new(SlotRef::new("razer-naga-trinity", 1), &[]);
        let gone = s.forget_slot(&f);
        assert_eq!(gone, Some(panel("side7")));
        assert_eq!(
            s.slots.keys().collect::<Vec<_>>(),
            ["logitech-g910/2", "razer-naga-trinity/2"]
        );
        s.unforget_slot(&f, gone);
        assert_eq!(s, before);
    }

    #[test]
    fn round_trip() {
        let mut s = State::new();
        s.paused = true;
        s.last_profile = Some("8c1d3e2a-5b7f-4c1e-9a0d-2f6b7e8c9d10".into());
        s.slots.insert(
            "razer-naga-trinity/1".into(),
            SlotState {
                variant: Some("side7".into()),
                pointer_hint_shown: true,
            },
        );
        s.slots
            .insert("logitech-g910/1".into(), SlotState::default());
        let text = s.to_toml();
        assert!(text.starts_with("version = 1\n"), "{text}");
        assert!(
            !text.contains("logitech-g910"),
            "empty slot states aren't written"
        );
        let back = State::parse(&text).unwrap();
        assert!(back.paused);
        assert_eq!(back.last_profile, s.last_profile);
        assert_eq!(back.slots.len(), 1);
        assert_eq!(State::parse(&State::new().to_toml()), Ok(State::new()));
    }
}
