use std::collections::BTreeSet;

use ic_definitions::{Definition, shipped};
use ic_model::device_settings::DeviceSettings;
use ic_model::mapping::ProfileAction;
use ic_model::preset::Preset;
use ic_model::profile::Profile;

use super::*;
use crate::engine::{EV_KEY, EV_SYN, NodePlan, SYN_REPORT, Stream};
use crate::resolve::NodeInfo;

const KEY_1: u16 = 2;
const KEY_2: u16 = 3;
const KEY_3: u16 = 4;
const KEY_A: u16 = 30;
const KEY_B: u16 = 48;
const KEY_C: u16 = 46;
const KEY_R: u16 = 19;
const KEY_LEFTCTRL: u16 = 29;
const KEY_F12: u16 = 88;
const BTN_SIDE: u16 = 0x113;
const BTN_EXTRA: u16 = 0x114;

// Nodes: the Naga's main (1), extra (2) and side panel (3); the G910's keys (11).
const MAIN: u32 = 1;
const SIDE: u32 = 3;
const G910: u32 = 11;

fn def(id: &str) -> Arc<Definition> {
    Arc::new(shipped().iter().find(|d| d.id == id).unwrap().clone())
}

fn naga() -> DeviceInfo {
    DeviceInfo {
        slot: SlotRef::new("razer-naga-trinity", 1),
        definition: Some(def("razer-naga-trinity")),
        nodes: vec![
            NodeInfo {
                id: MAIN,
                role: Some("main".into()),
                keys: (0x110..=0x114).collect(),
                rel: BTreeSet::from([0, 1, 6, 8, 11, 12]),
            },
            NodeInfo {
                id: 2,
                role: Some("extra".into()),
                keys: (1..=127).collect(),
                rel: BTreeSet::new(),
            },
            NodeInfo {
                id: SIDE,
                role: Some("side".into()),
                keys: (KEY_1..=13).collect(),
                rel: BTreeSet::new(),
            },
        ],
    }
}

fn g910() -> DeviceInfo {
    DeviceInfo {
        slot: SlotRef::new("logitech-g910", 1),
        definition: Some(def("logitech-g910")),
        nodes: vec![NodeInfo {
            id: G910,
            role: Some("keys".into()),
            keys: (1..=127).collect(),
            rel: BTreeSet::new(),
        }],
    }
}

fn preset(text: &str) -> Preset {
    Preset::parse(&format!("version = 1\nname = \"P\"\n{text}"))
        .unwrap()
        .item
}

fn profile(name: &str, entries: &[(&str, &str)]) -> Profile {
    let mut p = Profile::new(name);
    for (slot, id) in entries {
        let e = if *id == "none-except-global-buttons" {
            ic_model::profile::Entry::NoPresetExceptGlobal
        } else {
            ic_model::profile::Entry::Preset((*id).into())
        };
        p.entries.insert(SlotRef::parse(slot).unwrap(), e);
    }
    p
}

/// The examples' shape: "games" puts the Naga on "action" and the G910 on "kb"; "desktop"
/// leaves both on No preset.
fn config() -> Config {
    let mut c = Config::default();
    c.presets
        .entry("razer-naga-trinity".into())
        .or_default()
        .insert(
            "action".into(),
            preset(
                r#"
[mappings."side12/KEY_1"]
action = "key"
keys = ["KEY_LEFTCTRL", "KEY_C"]
[mappings."side12/KEY_2"]
action = "key"
keys = ["KEY_R"]
behaviour = "toggle-turbo"
[mappings."side7/KEY_1"]
action = "key"
keys = ["KEY_B"]
[mappings."side12/KEY_3"]
action = "preset"
mode = "cycle"
targets = ["action", "other"]
[mappings."side12/KEY_4"]
action = "macro"
macro = "gone"
"#,
            ),
        );
    c.presets
        .entry("razer-naga-trinity".into())
        .or_default()
        .insert(
            "other".into(),
            preset("[mappings.\"side12/KEY_1\"]\naction = \"key\"\nkeys = [\"KEY_A\"]\n"),
        );
    c.presets.entry("logitech-g910".into()).or_default().insert(
        "kb".into(),
        preset(
            r#"
[mappings."keys/KEY_F12"]
action = "profile"
mode = "next"
[mappings."keys/KEY_A"]
action = "key"
keys = ["KEY_B"]
"#,
        ),
    );
    c.profiles.insert(
        "games".into(),
        profile(
            "Games",
            &[
                ("razer-naga-trinity/1", "action"),
                ("logitech-g910/1", "kb"),
            ],
        ),
    );
    c.profiles.insert("desktop".into(), profile("Desktop", &[]));
    c.settings.profile_order = vec!["games".into(), "desktop".into()];
    c
}

struct T {
    s: Session,
    now: Duration,
}

impl T {
    fn new(config: Config, active: &str) -> T {
        T {
            s: Session::new(
                Engine::new(None, 1),
                Arc::new(config),
                Some(active.into()),
                BTreeMap::new(),
            ),
            now: Duration::ZERO,
        }
    }

    fn send(&mut self, r: Request) -> Vec<Output> {
        self.s.handle(r, self.now)
    }

    fn add(&mut self, id: DeviceId, info: DeviceInfo) -> Vec<Output> {
        self.send(Request::AddDevice { id, info })
    }

    fn key(&mut self, node: u32, code: u16, value: i32) -> Vec<Output> {
        let mut o = self.send(Request::Engine(Input::Event {
            node,
            ty: EV_KEY,
            code,
            value,
        }));
        o.extend(self.send(Request::Engine(Input::Event {
            node,
            ty: EV_SYN,
            code: SYN_REPORT,
            value: 0,
        })));
        o
    }

    fn tap(&mut self, node: u32, code: u16) -> Vec<Output> {
        let mut o = self.key(node, code, 1);
        o.extend(self.key(node, code, 0));
        o
    }

    fn at(&mut self, ms: u64) {
        self.now = Duration::from_millis(ms);
    }
}

fn grabs(o: &[Output]) -> Vec<u32> {
    o.iter()
        .filter_map(|o| match o {
            Output::Grab(n) => Some(*n),
            _ => None,
        })
        .collect()
}

fn keys(o: &[Output]) -> Vec<(u16, i32)> {
    o.iter()
        .filter_map(|o| match *o {
            Output::Emit {
                ty: EV_KEY,
                code,
                value,
                ..
            } => Some((code, value)),
            _ => None,
        })
        .collect()
}

#[test]
fn no_entry_grabs_nothing() {
    let mut t = T::new(config(), "desktop");
    assert_eq!(t.add(1, naga()), vec![]);
    assert_eq!(t.s.grabbed(), 0);
}

#[test]
fn only_nodes_with_a_changed_mapping_are_grabbed() {
    let mut t = T::new(config(), "games");
    // Side-panel keys only: the pointer node stays untouched (`SPEC.md` §5.2 Grab policy).
    assert_eq!(grabs(&t.add(1, naga())), [SIDE]);
    assert_eq!(keys(&t.key(SIDE, KEY_1, 1)), [(KEY_LEFTCTRL, 1)]);
    // A missing macro acts as Default: side 4 passes through.
    assert_eq!(keys(&t.key(SIDE, 5, 1)), [(5, 1)]);
}

#[test]
fn the_panel_in_use_picks_the_mappings() {
    let mut t = T::new(config(), "games");
    t.send(Request::SetVariant {
        slot: SlotRef::new("razer-naga-trinity", 1),
        variant: "side7".into(),
    });
    t.add(1, naga());
    assert_eq!(keys(&t.key(SIDE, KEY_1, 1)), [(KEY_B, 1)]);
    assert_eq!(
        keys(&t.key(SIDE, KEY_2, 1)),
        [(KEY_2, 1)],
        "side7/KEY_2 isn't mapped"
    );
}

#[test]
fn global_buttons_take_priority_except_on_no_preset() {
    let mut c = config();
    let mut d = DeviceSettings::default();
    let ds = DeviceSettings::parse(
        "version = 1\n[global-buttons.\"side12/KEY_1\"]\naction = \"default\"\n[global-buttons.\"main/BTN_SIDE\"]\naction = \"key\"\nkeys = [\"KEY_C\"]\n",
    )
    .unwrap()
    .item;
    d.global_buttons = ds.global_buttons;
    c.device_settings
        .insert(SlotRef::new("razer-naga-trinity", 1), d);
    c.profiles.insert(
        "globals".into(),
        profile(
            "Globals",
            &[("razer-naga-trinity/1", "none-except-global-buttons")],
        ),
    );
    let mut t = T::new(c.clone(), "games");
    // A Global button with Default keeps side 1 native over the preset's Ctrl+C.
    let g = grabs(&t.add(1, naga()));
    assert_eq!(g, [MAIN, SIDE]);
    assert_eq!(keys(&t.key(SIDE, KEY_1, 1)), [(KEY_1, 1)]);
    assert_eq!(keys(&t.key(MAIN, BTN_SIDE, 1)), [(KEY_C, 1)]);
    // No preset (except Global buttons): only the Global button grabs.
    let mut t = T::new(c.clone(), "globals");
    assert_eq!(grabs(&t.add(1, naga())), [MAIN]);
    // No preset: nothing.
    let mut t = T::new(c, "desktop");
    assert_eq!(grabs(&t.add(1, naga())), []);
}

#[test]
fn a_missing_preset_is_no_preset() {
    let mut c = config();
    c.presets.remove("razer-naga-trinity");
    let mut t = T::new(c, "games");
    assert_eq!(grabs(&t.add(1, naga())), []);
    assert_eq!(
        t.s.preset_of(&SlotRef::new("razer-naga-trinity", 1)),
        PresetTarget::NoPreset
    );
}

#[test]
fn an_unreadable_device_settings_file_leaves_the_device_native() {
    let mut c = config();
    c.broken_device_settings
        .insert(SlotRef::new("razer-naga-trinity", 1));
    let mut t = T::new(c, "games");
    assert_eq!(grabs(&t.add(1, naga())), []);
}

#[test]
fn a_profile_switch_from_a_button() {
    let mut t = T::new(config(), "games");
    t.add(1, naga());
    t.add(2, g910());
    // A toggle-turbo running on the Naga stops when the G910 switches profile.
    t.key(SIDE, KEY_2, 1);
    t.key(SIDE, KEY_2, 0);
    t.at(10);
    let o = t.key(G910, KEY_F12, 1);
    assert!(o.contains(&Output::ProfileSelected {
        id: "desktop".into(),
        by_button: true
    }));
    assert!(keys(&o).contains(&(KEY_R, 0)), "{o:?}");
    // Desktop has no entries: both devices' nodes are let go once their keys are up.
    assert!(o.contains(&Output::UngrabWhenUp(SIDE)));
    assert!(o.contains(&Output::UngrabWhenUp(G910)));
    // The switch key's release does nothing in the new profile.
    assert_eq!(keys(&t.key(G910, KEY_F12, 0)), []);
    assert_eq!(t.s.active_profile(), Some("desktop"));
    assert_eq!(t.s.next_deadline(), None);
}

#[test]
fn a_device_preset_cycle_is_temporary() {
    let mut t = T::new(config(), "games");
    t.add(1, naga());
    t.add(2, g910());
    let slot = SlotRef::new("razer-naga-trinity", 1);
    let o = t.key(SIDE, KEY_3, 1);
    assert!(o.contains(&Output::PresetSwitched {
        slot: slot.clone(),
        preset: PresetTarget::Preset("other".into())
    }));
    t.key(SIDE, KEY_3, 0);
    assert_eq!(keys(&t.tap(SIDE, KEY_1)), [(KEY_A, 1), (KEY_A, 0)]);
    assert_eq!(
        t.s.temporary(&slot),
        Some(&PresetTarget::Preset("other".into()))
    );
    // The other device keeps its preset.
    assert_eq!(keys(&t.key(G910, KEY_A, 1)), [(KEY_B, 1)]);
    // Selecting a profile, even the same one, ends it.
    let o = t.send(Request::SelectProfile("games".into()));
    assert!(o.contains(&Output::ProfileSelected {
        id: "games".into(),
        by_button: false
    }));
    assert_eq!(t.s.temporary(&slot), None);
    assert_eq!(keys(&t.key(SIDE, KEY_1, 1)), [(KEY_LEFTCTRL, 1)]);
}

#[test]
fn next_and_previous_follow_the_list_order_and_wrap() {
    let c = config();
    let next = ProfileAction::Next;
    assert_eq!(
        resolve::profile_target(&c, Some("games"), &next).as_deref(),
        Some("desktop")
    );
    assert_eq!(
        resolve::profile_target(&c, Some("desktop"), &next).as_deref(),
        Some("games")
    );
    assert_eq!(
        resolve::profile_target(&c, Some("games"), &ProfileAction::Previous).as_deref(),
        Some("desktop")
    );
    let cycle = ProfileAction::Cycle(vec!["desktop".into()]);
    assert_eq!(
        resolve::profile_target(&c, Some("games"), &cycle).as_deref(),
        Some("desktop"),
        "not in the list: the first"
    );
}

#[test]
fn an_ungrab_waits_and_the_node_passes_through_meanwhile() {
    let mut t = T::new(config(), "games");
    t.add(1, naga());
    t.key(SIDE, KEY_1, 1);
    let o = t.send(Request::SelectProfile("desktop".into()));
    assert!(o.contains(&Output::UngrabWhenUp(SIDE)));
    // Still grabbed until the thread confirms: side 1's release ends Ctrl+C, side 2 passes
    // through.
    t.at(100);
    t.key(SIDE, KEY_1, 0);
    assert_eq!(keys(&t.key(SIDE, KEY_2, 1)), [(KEY_2, 1)]);
    t.key(SIDE, KEY_2, 0);
    t.send(Request::Engine(Input::Ungrabbed(SIDE)));
    assert_eq!(t.s.grabbed(), 0);
    assert_eq!(keys(&t.key(SIDE, KEY_2, 1)), [], "no longer grabbed");
    // Back to a profile that grabs it.
    assert_eq!(
        grabs(&t.send(Request::SelectProfile("games".into()))),
        [SIDE]
    );
}

#[test]
fn a_grab_asked_again_cancels_a_waiting_ungrab() {
    let mut t = T::new(config(), "games");
    t.add(1, naga());
    t.send(Request::SelectProfile("desktop".into()));
    let o = t.send(Request::SelectProfile("games".into()));
    assert_eq!(grabs(&o), [SIDE]);
    assert!(!o.iter().any(|o| matches!(o, Output::CreateVirtual(_))));
    // A late confirmation of the cancelled ungrab is ignored.
    t.send(Request::Engine(Input::Ungrabbed(SIDE)));
    assert_eq!(t.s.grabbed(), 1);
}

#[test]
fn a_config_change_applies_live() {
    let mut t = T::new(config(), "games");
    t.add(1, naga());
    let mut c = config();
    c.presets
        .get_mut("razer-naga-trinity")
        .unwrap()
        .get_mut("action")
        .unwrap()
        .mappings
        .retain(|k, _| k.to_string() != "side12/KEY_1");
    t.send(Request::Config(Arc::new(c)));
    assert_eq!(keys(&t.key(SIDE, KEY_1, 1)), [(KEY_1, 1)]);
}

#[test]
fn a_default_that_emits_other_codes() {
    let def = Definition::parse(
        "test-pad",
        r#"version = 1
name = "Test"
kind = "mouse"
inputs = [
  { id = "main/BTN_EXTRA", name = "X", emits = ["KEY_F1"] },
  { id = "main/BTN_SIDE", name = "S", emits = [] },
]
[[match]]
bus = "usb"
vid = 1
pid = 2
[roles]
main = { interface = 0 }
"#,
    )
    .unwrap();
    let mut c = Config::default();
    c.presets.entry("test-pad".into()).or_default().insert(
        "p".into(),
        preset(
            "[mappings.\"main/BTN_EXTRA\"]\nbehaviour = \"toggle\"\n[mappings.\"main/BTN_SIDE\"]\nbehaviour = \"turbo\"\n",
        ),
    );
    c.profiles
        .insert("a".into(), profile("A", &[("test-pad/1", "p")]));
    let info = DeviceInfo {
        slot: SlotRef::new("test-pad", 1),
        definition: Some(Arc::new(def)),
        nodes: vec![NodeInfo {
            id: 5,
            role: Some("main".into()),
            keys: BTreeSet::from([BTN_SIDE, BTN_EXTRA]),
            rel: BTreeSet::new(),
        }],
    };
    let plan = &resolve::plans(&c, &info, &PresetTarget::Preset("p".into()), None)[0].1;
    // Default with Toggle toggles what it emits; a default of "nothing" allows only Normal,
    // so the turbo is no changed mapping.
    assert_eq!(plan.bindings.len(), 1);
    let b = plan.bindings.values().next().unwrap();
    assert_eq!(b.out, crate::engine::Out::Keys(vec![59]));
    assert!(plan.grab);
    let _ = NodePlan::default();
}

fn streams(o: &[Output]) -> Vec<String> {
    o.iter()
        .filter_map(|o| match o {
            Output::Stream(Stream::Input { slot, input, value }) => {
                Some(format!("in {slot} {input} {value}"))
            }
            Output::Stream(Stream::Output { slot, code, value }) => {
                Some(format!("out {slot} {code} {value}"))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn keystroke_streams_for_the_gui() {
    let mut t = T::new(config(), "games");
    t.add(1, naga());
    assert_eq!(
        streams(&t.key(SIDE, KEY_1, 1)),
        Vec::<String>::new(),
        "off by default"
    );
    t.key(SIDE, KEY_1, 0);
    t.at(100);
    t.send(Request::Engine(Input::Tick));
    t.send(Request::Streams {
        inputs: true,
        outputs: true,
    });
    assert_eq!(
        streams(&t.key(SIDE, KEY_1, 1)),
        [
            "in razer-naga-trinity/1 side12/KEY_1 1",
            "out razer-naga-trinity/1 KEY_LEFTCTRL 1"
        ]
    );
    // A node that isn't grabbed: observed for press to find, never acted on.
    let o = t.send(Request::Engine(Input::Observed {
        node: MAIN,
        ty: EV_KEY,
        code: 0x110,
        value: 1,
    }));
    assert_eq!(
        o,
        vec![Output::Stream(Stream::Input {
            slot: SlotRef::new("razer-naga-trinity", 1),
            input: "main/BTN_LEFT".into(),
            value: 1
        })]
    );
    let o = t.send(Request::Engine(Input::Observed {
        node: MAIN,
        ty: crate::engine::EV_REL,
        code: crate::engine::REL_WHEEL,
        value: -1,
    }));
    assert_eq!(streams(&o), ["in razer-naga-trinity/1 main/REL_WHEEL- 1"]);
    t.send(Request::Streams {
        inputs: false,
        outputs: false,
    });
    assert_eq!(streams(&t.key(SIDE, KEY_2, 1)), Vec::<String>::new());
}

#[test]
fn a_preset_chosen_in_the_menu_ends_the_temporary_one() {
    let mut t = T::new(config(), "games");
    t.add(1, naga());
    t.key(SIDE, KEY_3, 1);
    t.key(SIDE, KEY_3, 0);
    let slot = SlotRef::new("razer-naga-trinity", 1);
    assert!(t.s.temporary(&slot).is_some());
    t.send(Request::EndTemporary(slot.clone()));
    assert_eq!(t.s.temporary(&slot), None);
    assert_eq!(keys(&t.key(SIDE, KEY_1, 1)), [(KEY_LEFTCTRL, 1)]);
}
