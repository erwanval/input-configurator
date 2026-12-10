use std::collections::{BTreeMap, BTreeSet};

use ic_definitions::{Definition, shipped};
use ic_model::device_settings::DeviceSettings;
use ic_model::mapping::ProfileAction;
use ic_model::preset::Preset;
use ic_model::profile::Profile;

use super::*;
use crate::engine::{EV_KEY, EV_SYN, NodePlan, PAD_IDS, SYN_REPORT, Stream};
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

// Nodes: the Naga's main (1), extra (2) and side panel (3); the G910's keys (11) and HID++ (12).
const MAIN: u32 = 1;
const SIDE: u32 = 3;
const G910: u32 = 11;
const HIDPP: u32 = 12;
const KEY_F1: u16 = 59;
const KEY_F3: u16 = 61;

/// A G910 vendor input's code (`G1`, `M1`, `MR`…).
fn g(name: &str) -> u16 {
    resolve::vendor_code(&def("logitech-g910"), "hidpp", name).unwrap()
}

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
                axes: BTreeMap::new(),
                vendor: false,
            },
            NodeInfo {
                id: 2,
                role: Some("extra".into()),
                keys: (1..=127).collect(),
                rel: BTreeSet::new(),
                axes: BTreeMap::new(),
                vendor: false,
            },
            NodeInfo {
                id: SIDE,
                role: Some("side".into()),
                keys: (KEY_1..=13).collect(),
                rel: BTreeSet::new(),
                axes: BTreeMap::new(),
                vendor: false,
            },
        ],
    }
}

fn g910() -> DeviceInfo {
    DeviceInfo {
        slot: SlotRef::new("logitech-g910", 1),
        definition: Some(def("logitech-g910")),
        nodes: vec![
            NodeInfo {
                id: G910,
                role: Some("keys".into()),
                keys: (1..=127).collect(),
                rel: BTreeSet::new(),
                axes: BTreeMap::new(),
                vendor: false,
            },
            NodeInfo {
                id: HIDPP,
                role: Some("hidpp".into()),
                keys: resolve::vendor_codes(&def("logitech-g910"), "hidpp"),
                rel: BTreeSet::new(),
                axes: BTreeMap::new(),
                vendor: true,
            },
        ],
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
            axes: BTreeMap::new(),
            vendor: false,
        }],
    };
    let plan = &resolve::plans(
        &c,
        &info,
        &PresetTarget::Preset("p".into()),
        None,
        None,
        None,
    )[0]
    .1;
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

fn g910_settings(c: &mut Config, toml: &str) {
    let ds = DeviceSettings::parse(&format!("version = 1\n{toml}"))
        .unwrap()
        .item;
    c.device_settings
        .insert(SlotRef::new("logitech-g910", 1), ds);
    c.profiles.insert(
        "globals".into(),
        profile(
            "Globals",
            &[("logitech-g910/1", "none-except-global-buttons")],
        ),
    );
}

#[test]
fn g_keys_are_unlocked_in_any_preset_and_type_f_keys_by_default() {
    let mut t = T::new(config(), "games");
    let o = t.add(2, g910());
    assert!(grabs(&o).contains(&HIDPP), "{o:?}");
    assert!(o.contains(&Output::CreateVirtual(2)));
    // G1 has no mapping in "kb": it types F1 through the virtual device.
    assert_eq!(keys(&t.tap(HIDPP, g("G1"))), [(KEY_F1, 1), (KEY_F1, 0)]);
    // M1 has no native output: nothing.
    assert_eq!(keys(&t.tap(HIDPP, g("M1"))), []);
}

#[test]
fn g_keys_stay_locked_with_no_preset() {
    let mut t = T::new(config(), "desktop");
    assert_eq!(grabs(&t.add(2, g910())), []);
    // M-keys report without an unlock, and send nothing on their own.
    assert_eq!(keys(&t.tap(HIDPP, g("M1"))), []);
}

#[test]
fn a_global_button_on_an_m_key_unlocks_the_g_keys_too() {
    // M1–M3 and MR report only while the G-keys are unlocked (`spikes/README.md`).
    let mut c = config();
    g910_settings(
        &mut c,
        "[global-buttons.\"hidpp/M1\"]\naction = \"key\"\nkeys = [\"KEY_A\"]\n",
    );
    let mut t = T::new(c, "globals");
    let o = t.add(2, g910());
    assert_eq!(grabs(&o), [HIDPP]);
    assert!(o.contains(&Output::CreateVirtual(2)), "{o:?}");
    assert_eq!(keys(&t.tap(HIDPP, g("M1"))), [(KEY_A, 1), (KEY_A, 0)]);
    assert_eq!(keys(&t.tap(HIDPP, g("G1"))), [(KEY_F1, 1), (KEY_F1, 0)]);
}

#[test]
fn a_global_button_on_a_g_key_unlocks_them_all() {
    let mut c = config();
    g910_settings(
        &mut c,
        "[global-buttons.\"hidpp/G3\"]\naction = \"key\"\nkeys = [\"KEY_A\"]\n",
    );
    let mut t = T::new(c, "globals");
    assert_eq!(grabs(&t.add(2, g910())), [HIDPP]);
    assert_eq!(keys(&t.tap(HIDPP, g("G3"))), [(KEY_A, 1), (KEY_A, 0)]);
    assert_eq!(keys(&t.tap(HIDPP, g("G1"))), [(KEY_F1, 1), (KEY_F1, 0)]);
    assert_ne!(g("G3"), KEY_F3);
}

#[test]
fn vendor_inputs_are_ignored_while_paused() {
    let mut t = T::new(config(), "games");
    t.add(2, g910());
    let o = t.send(Request::Engine(Input::Pause));
    assert!(o.contains(&Output::Ungrab(HIDPP)), "{o:?}");
    assert_eq!(keys(&t.tap(HIDPP, g("G1"))), []);
}

#[test]
fn g_keys_are_named_in_the_streams() {
    let mut t = T::new(config(), "games");
    t.add(2, g910());
    t.send(Request::Streams {
        inputs: true,
        outputs: true,
    });
    assert_eq!(
        streams(&t.key(HIDPP, g("G1"), 1)),
        [
            "in logitech-g910/1 hidpp/G1 1",
            "out logitech-g910/1 KEY_F1 1"
        ]
    );
    assert_eq!(
        streams(&t.key(HIDPP, g("MR"), 1)),
        ["in logitech-g910/1 hidpp/MR 1"]
    );
}

#[test]
fn a_key_above_7_proves_the_12_button_panel() {
    const KEY_8: u16 = 9;
    let mut t = T::new(config(), "games");
    t.add(1, naga());
    t.send(Request::SetVariant {
        slot: SlotRef::new("razer-naga-trinity", 1),
        variant: "side7".into(),
    });
    assert_eq!(keys(&t.tap(SIDE, KEY_1)), [(KEY_B, 1), (KEY_B, 0)]);
    let o = t.key(SIDE, KEY_8, 1);
    assert!(
        o.contains(&Output::VariantSelected {
            slot: SlotRef::new("razer-naga-trinity", 1),
            variant: "side12".into()
        }),
        "{o:?}"
    );
    t.key(SIDE, KEY_8, 0);
    assert_eq!(keys(&t.key(SIDE, KEY_1, 1))[..1], [(KEY_LEFTCTRL, 1)]);
    // Keys both panels have prove nothing; nor does key 8 on the panel in use.
    assert!(
        !t.key(SIDE, KEY_8, 1)
            .iter()
            .any(|o| matches!(o, Output::VariantSelected { .. }))
    );
}

fn dpi_writes(o: &[Output]) -> Vec<u32> {
    o.iter()
        .filter_map(|o| match o {
            Output::SetDpi { dpi, .. } => Some(*dpi),
            _ => None,
        })
        .collect()
}

#[test]
fn the_naga_s_dpi_follows_its_preset_its_buttons_and_remapping() {
    const KEY_5: u16 = 6;
    const KEY_6: u16 = 7;
    let mut c = config();
    c.presets
        .entry("razer-naga-trinity".into())
        .or_default()
        .insert(
            "dpi".into(),
            preset(
                "start-dpi-stage = 2\n[mappings.\"side12/KEY_5\"]\naction = \"dpi\"\nmode = \"next\"\n\
                 [mappings.\"side12/KEY_6\"]\naction = \"dpi\"\nmode = \"hold\"\nstage = 1\n",
            ),
        );
    let ds = DeviceSettings::parse("version = 1\ndpi-stages = [800, 1800, 3200]\n")
        .unwrap()
        .item;
    c.device_settings
        .insert(SlotRef::new("razer-naga-trinity", 1), ds);
    c.profiles.insert(
        "dpi".into(),
        profile("DPI", &[("razer-naga-trinity/1", "dpi")]),
    );
    let mut t = T::new(c, "dpi");
    // Nothing is written before the mouse's own DPI is known.
    assert_eq!(dpi_writes(&t.add(1, naga())), Vec::<u32>::new());
    let own = |t: &mut T| {
        t.send(Request::DpiOwn {
            device: 1,
            own: 1000,
            current: 1000,
        })
    };
    assert_eq!(dpi_writes(&own(&mut t)), [1800]);
    // Next: stage 3, with its notification.
    let o = t.tap(SIDE, KEY_5);
    assert_eq!(dpi_writes(&o), [3200]);
    assert!(o.contains(&Output::DpiChanged {
        slot: SlotRef::new("razer-naga-trinity", 1),
        dpi: 3200,
        stage: 3
    }));
    // Hold for stage 1 while held, back on release; no notification.
    let o = t.key(SIDE, KEY_6, 1);
    assert_eq!(dpi_writes(&o), [800]);
    assert!(!o.iter().any(|o| matches!(o, Output::DpiChanged { .. })));
    assert_eq!(dpi_writes(&t.key(SIDE, KEY_6, 0)), [3200]);
    // Pause: the mouse's own DPI; resume: what it was.
    assert_eq!(dpi_writes(&t.send(Request::Engine(Input::Pause))), [1000]);
    assert_eq!(dpi_writes(&t.send(Request::Engine(Input::Resume))), [3200]);
    // Selecting the profile again starts the preset again.
    assert_eq!(
        dpi_writes(&t.send(Request::SelectProfile("dpi".into()))),
        [1800]
    );
    // Suspend: own DPI until woken.
    assert_eq!(dpi_writes(&t.send(Request::Engine(Input::Suspend))), [1000]);
    assert_eq!(dpi_writes(&t.send(Request::Woke)), [1800]);
    assert_eq!(dpi_writes(&t.send(Request::Engine(Input::Exit))), [1000]);
}

const PAD: u32 = 21;
const BTN_SOUTH: u16 = 0x130;
const BTN_NORTH: u16 = 0x133;
const BTN_WEST: u16 = 0x134;
const ABS_X: u16 = 0x00;
const ABS_Z: u16 = 0x02;
const ABS_HAT0X: u16 = 0x10;

fn pad() -> DeviceInfo {
    let stick = (-32768, 32767);
    DeviceInfo {
        slot: SlotRef::new("xbox-one-controller", 1),
        definition: Some(def("xbox-one-controller")),
        nodes: vec![NodeInfo {
            id: PAD,
            role: Some("pad".into()),
            keys: (0x130..=0x13e).collect(),
            rel: BTreeSet::new(),
            axes: BTreeMap::from([
                (0x00, stick),
                (0x01, stick),
                (0x03, stick),
                (0x04, stick),
                (0x02, (0, 1023)),
                (0x05, (0, 1023)),
                (0x10, (-1, 1)),
                (0x11, (-1, 1)),
            ]),
            vendor: false,
        }],
    }
}

fn abs_event(t: &mut T, code: u16, value: i32) -> Vec<Output> {
    let mut o = t.send(Request::Engine(Input::Event {
        node: PAD,
        ty: 3,
        code,
        value,
    }));
    o.extend(t.send(Request::Engine(Input::Event {
        node: PAD,
        ty: EV_SYN,
        code: SYN_REPORT,
        value: 0,
    })));
    o
}

fn axes(o: &[Output]) -> Vec<(u16, i32)> {
    o.iter()
        .filter_map(|o| match *o {
            Output::Emit {
                ty: 3, code, value, ..
            } => Some((code, value)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_pad_with_a_preset_drives_its_virtual_pad() {
    let mut c = config();
    c.presets
        .entry("xbox-one-controller".into())
        .or_default()
        .insert(
            "p".into(),
            preset(
                "[mappings.\"pad/ABS_Z\"]\naction = \"controller\"\nbutton = \"BTN_SOUTH\"\n\
             [mappings.\"pad/BTN_WEST\"]\naction = \"controller\"\nbutton = \"ABS_HAT0X+\"\n\
             [mappings.\"pad/BTN_NORTH\"]\naction = \"key\"\nkeys = [\"KEY_A\"]\n",
            ),
        );
    c.profiles.insert(
        "pad".into(),
        profile("Pad", &[("xbox-one-controller/1", "p")]),
    );
    let mut t = T::new(c, "pad");
    let o = t.add(3, pad());
    assert_eq!(grabs(&o), [PAD]);
    assert!(o.contains(&Output::CreateVirtual(PAD_IDS)));
    // Y sends a key: the pad needs its companion keyboard.
    assert!(o.contains(&Output::CreateCompanion(3)), "{o:?}");
    // A passes through on the virtual pad; the stick is scaled to its range (the same here).
    assert_eq!(
        keys(&t.tap(PAD, BTN_SOUTH)),
        [(BTN_SOUTH, 1), (BTN_SOUTH, 0)]
    );
    assert_eq!(axes(&abs_event(&mut t, ABS_X, 16000)), [(ABS_X, 16000)]);
    // LT is mapped to A: at its press point (50 %) it presses A, and its analog value isn't
    // sent; it releases 5 % below.
    let o = abs_event(&mut t, ABS_Z, 600);
    assert_eq!(keys(&o), [(BTN_SOUTH, 1)]);
    assert_eq!(axes(&o), []);
    assert_eq!(keys(&abs_event(&mut t, ABS_Z, 470)), []);
    assert_eq!(keys(&abs_event(&mut t, ABS_Z, 400)), [(BTN_SOUTH, 0)]);
    // The d-pad's left and X mapped to right: neutral while both are held.
    assert_eq!(axes(&abs_event(&mut t, ABS_HAT0X, -1)), [(ABS_HAT0X, -1)]);
    assert_eq!(axes(&t.key(PAD, BTN_WEST, 1)), [(ABS_HAT0X, 0)]);
    assert_eq!(axes(&abs_event(&mut t, ABS_HAT0X, 0)), [(ABS_HAT0X, 1)]);
    // Y types A (through the companion).
    assert_eq!(keys(&t.tap(PAD, BTN_NORTH)), [(30, 1), (30, 0)]);
}

#[test]
fn an_unmapped_trigger_passes_its_analog_value_scaled() {
    let mut c = config();
    c.presets
        .entry("xbox-one-controller".into())
        .or_default()
        .insert("q".into(), preset(""));
    c.profiles.insert(
        "pad".into(),
        profile("Pad", &[("xbox-one-controller/1", "q")]),
    );
    let mut t = T::new(c, "pad");
    let o = t.add(3, pad());
    // A preset with no changed mapping still goes through the virtual pad.
    assert_eq!(grabs(&o), [PAD]);
    assert!(!o.contains(&Output::CreateCompanion(3)));
    assert_eq!(axes(&abs_event(&mut t, ABS_Z, 1023)), [(ABS_Z, 255)]);
    assert_eq!(axes(&abs_event(&mut t, ABS_Z, 0)), [(ABS_Z, 0)]);
}

#[test]
fn a_pad_with_no_preset_stays_native() {
    let mut t = T::new(config(), "desktop");
    assert_eq!(grabs(&t.add(3, pad())), []);
}

fn pad_in_slot(slot: u32, node: u32) -> DeviceInfo {
    let mut p = pad();
    p.slot = SlotRef::new("xbox-one-controller", slot);
    p.nodes[0].id = node;
    p
}

fn pad_config() -> Config {
    let mut c = config();
    c.presets
        .entry("xbox-one-controller".into())
        .or_default()
        .insert("q".into(), preset(""));
    c.profiles.insert(
        "pad".into(),
        profile("Pad", &[("xbox-one-controller/1", "q")]),
    );
    c.settings.profile_order = vec!["pad".into(), "games".into(), "desktop".into()];
    c
}

fn emitted_to(o: &[Output], to: DeviceId) -> Vec<(u16, i32)> {
    o.iter()
        .filter_map(|o| match *o {
            Output::Emit {
                device,
                ty: EV_KEY,
                code,
                value,
            } if device == to => Some((code, value)),
            _ => None,
        })
        .collect()
}

#[test]
fn co_op_every_pad_of_the_type_gets_a_virtual_pad_in_connection_order() {
    let mut t = T::new(pad_config(), "pad");
    let o = t.add(3, pad_in_slot(1, 21));
    assert!(o.contains(&Output::CreateVirtual(PAD_IDS)));
    // Slot 2 has no preset: virtualised anyway (co-op), as pure pass-through.
    let o = t.add(4, pad_in_slot(2, 22));
    assert_eq!(grabs(&o), [22]);
    assert!(o.contains(&Output::CreateVirtual(PAD_IDS + 1)));
    assert_eq!(
        emitted_to(&t.tap(22, BTN_SOUTH), PAD_IDS + 1),
        [(BTN_SOUTH, 1), (BTN_SOUTH, 0)]
    );
}

#[test]
fn a_virtual_pad_survives_its_pad_disconnecting_and_profile_switches() {
    let mut t = T::new(pad_config(), "pad");
    t.add(3, pad_in_slot(1, 21));
    // The pad sleeps: its virtual pad stays, silent.
    let o = t.send(Request::Engine(Input::DeviceGone(3)));
    assert!(
        !o.iter().any(|o| matches!(o, Output::DestroyVirtual(_))),
        "{o:?}"
    );
    assert!(o.contains(&Output::PadAttached {
        pad: PAD_IDS,
        device: None
    }));
    // It wakes as a new device in the same slot: the same virtual pad.
    let o = t.add(5, pad_in_slot(1, 23));
    assert!(o.contains(&Output::PadAttached {
        pad: PAD_IDS,
        device: Some(5)
    }));
    assert!(!o.contains(&Output::CreateVirtual(PAD_IDS + 1)));
    assert_eq!(
        emitted_to(&t.tap(23, BTN_SOUTH), PAD_IDS),
        [(BTN_SOUTH, 1), (BTN_SOUTH, 0)]
    );
    // A profile without the pad keeps it, as pure pass-through.
    let o = t.send(Request::SelectProfile("desktop".into()));
    assert!(
        !o.iter()
            .any(|o| matches!(o, Output::DestroyVirtual(_) | Output::UngrabWhenUp(_))),
        "{o:?}"
    );
    assert_eq!(
        emitted_to(&t.tap(23, BTN_SOUTH), PAD_IDS),
        [(BTN_SOUTH, 1), (BTN_SOUTH, 0)]
    );
    // Not needed and no pad drives it: it goes.
    let o = t.send(Request::Engine(Input::DeviceGone(5)));
    assert!(o.contains(&Output::DestroyVirtual(PAD_IDS)), "{o:?}");
}

#[test]
fn after_a_pause_only_the_pads_the_profile_needs_come_back() {
    let mut t = T::new(pad_config(), "pad");
    t.add(3, pad_in_slot(1, 21));
    t.send(Request::SelectProfile("desktop".into()));
    let o = t.send(Request::Engine(Input::Pause));
    assert!(o.contains(&Output::DestroyVirtual(PAD_IDS)));
    // Desktop doesn't need it: no virtual pad after resuming.
    let o = t.send(Request::Engine(Input::Resume));
    assert_eq!(grabs(&o), Vec::<u32>::new());
    // Back on Pad, a new virtual pad.
    let o = t.send(Request::SelectProfile("pad".into()));
    assert!(o.contains(&Output::CreateVirtual(PAD_IDS + 1)), "{o:?}");
}

fn c1_config() -> Config {
    let mut c = pad_config();
    c.presets.entry("logitech-g910".into()).or_default().insert(
        "c1".into(),
        preset("[mappings.\"keys/KEY_A\"]\naction = \"controller\"\nbutton = \"BTN_SOUTH\"\n"),
    );
    c.profiles
        .insert("c1".into(), profile("C1", &[("logitech-g910/1", "c1")]));
    c
}

#[test]
fn controller1_with_no_pad_gets_a_virtual_pad_that_the_first_pad_takes_over() {
    let mut t = T::new(c1_config(), "c1");
    let o = t.add(2, g910());
    assert!(o.contains(&Output::CreateVirtual(PAD_IDS)), "{o:?}");
    assert_eq!(
        emitted_to(&t.tap(G910, KEY_A), PAD_IDS),
        [(BTN_SOUTH, 1), (BTN_SOUTH, 0)]
    );
    // A pad connects: it takes the virtual pad over (player 1), as pure pass-through.
    let o = t.add(3, pad_in_slot(1, 21));
    assert!(o.contains(&Output::PadAttached {
        pad: PAD_IDS,
        device: Some(3)
    }));
    assert!(!o.contains(&Output::CreateVirtual(PAD_IDS + 1)));
    // The key's A and the pad's own A combine.
    t.key(G910, KEY_A, 1);
    assert_eq!(emitted_to(&t.key(21, BTN_SOUTH, 1), PAD_IDS), []);
    assert_eq!(emitted_to(&t.key(G910, KEY_A, 0), PAD_IDS), []);
    assert_eq!(
        emitted_to(&t.key(21, BTN_SOUTH, 0), PAD_IDS),
        [(BTN_SOUTH, 0)]
    );
}

#[test]
fn controller1_virtualises_a_native_pad_and_a_kept_pad_holds_its_slot() {
    let mut t = T::new(c1_config(), "c1");
    // The pad has no preset: native until the keyboard needs Controller 1.
    t.add(3, pad_in_slot(1, 21));
    let o = t.add(2, g910());
    assert!(o.contains(&Output::CreateVirtual(PAD_IDS)), "{o:?}");
    // Its pad's node too (and the G910's own nodes for its preset).
    assert!(grabs(&o).contains(&21));
    assert_eq!(
        emitted_to(&t.tap(G910, KEY_A), PAD_IDS),
        [(BTN_SOUTH, 1), (BTN_SOUTH, 0)]
    );
    // The pad sleeps: its virtual pad is kept (Controller 1 is still needed), and its slot
    // is held for it.
    let o = t.send(Request::Engine(Input::DeviceGone(3)));
    assert!(
        o.contains(&Output::PadsHeld(vec![SlotRef::new(
            "xbox-one-controller",
            1
        )])),
        "{o:?}"
    );
    assert!(!o.iter().any(|o| matches!(o, Output::DestroyVirtual(_))));
}

/// Two pads, each with its own preset, both asleep: their virtual pads are kept.
fn two_kept_pads() -> T {
    let mut c = pad_config();
    c.profiles.insert(
        "pad".into(),
        profile(
            "Pad",
            &[
                ("xbox-one-controller/1", "q"),
                ("xbox-one-controller/2", "q"),
            ],
        ),
    );
    let mut t = T::new(c, "pad");
    t.add(3, pad_in_slot(1, 21));
    t.add(4, pad_in_slot(2, 22));
    t.send(Request::Engine(Input::DeviceGone(3)));
    let o = t.send(Request::Engine(Input::DeviceGone(4)));
    assert!(o.contains(&Output::PadsHeld(vec![
        SlotRef::new("xbox-one-controller", 1),
        SlotRef::new("xbox-one-controller", 2)
    ])));
    t
}

/// The configuration after forgetting `slot` (its profile entries, the ones above moved).
fn forgotten(t: &T, forget: &Forget) -> Arc<Config> {
    let mut c = (*t.s.config).clone();
    for p in c.profiles.values_mut() {
        forget.apply_to(&mut p.entries);
    }
    Arc::new(c)
}

#[test]
fn forgetting_a_slot_destroys_its_kept_pad_and_moves_the_ones_above_and_back() {
    let mut t = two_kept_pads();
    let before = (*t.s.config).clone();
    let forget = Forget::new(SlotRef::new("xbox-one-controller", 1), &[]);
    let config = forgotten(&t, &forget);
    let o = t.send(Request::Forget {
        forget: forget.clone(),
        undo: false,
        variant: None,
        config,
    });
    assert!(o.contains(&Output::DestroyVirtual(PAD_IDS)), "{o:?}");
    assert!(!o.contains(&Output::DestroyVirtual(PAD_IDS + 1)), "{o:?}");
    // Slot 2's kept pad is slot 1's now.
    assert!(
        o.contains(&Output::PadsHeld(vec![SlotRef::new(
            "xbox-one-controller",
            1
        )])),
        "{o:?}"
    );
    assert_eq!(
        t.s.pad_slots(),
        [(PAD_IDS + 1, Some(SlotRef::new("xbox-one-controller", 1)))]
    );
    // Its undo moves it back; the destroyed pad isn't made again.
    let o = t.send(Request::Forget {
        forget,
        undo: true,
        variant: None,
        config: Arc::new(before),
    });
    assert!(
        !o.iter().any(|o| matches!(o, Output::CreateVirtual(_))),
        "{o:?}"
    );
    assert!(
        o.contains(&Output::PadsHeld(vec![SlotRef::new(
            "xbox-one-controller",
            2
        )])),
        "{o:?}"
    );
    // Its pad wakes in its own slot 2 and drives it again.
    let o = t.add(5, pad_in_slot(2, 23));
    assert!(o.contains(&Output::PadAttached {
        pad: PAD_IDS + 1,
        device: Some(5)
    }));
}

#[test]
fn releasing_a_controller_destroys_only_its_kept_pad() {
    let mut t = two_kept_pads();
    let o = t.send(Request::ReleasePad(SlotRef::new("xbox-one-controller", 2)));
    assert!(o.contains(&Output::DestroyVirtual(PAD_IDS + 1)), "{o:?}");
    assert!(!o.contains(&Output::DestroyVirtual(PAD_IDS)), "{o:?}");
    assert!(
        o.contains(&Output::PadsHeld(vec![SlotRef::new(
            "xbox-one-controller",
            1
        )])),
        "{o:?}"
    );
    // A slot with no kept pad: nothing happens.
    let o = t.send(Request::ReleasePad(SlotRef::new("xbox-one-controller", 2)));
    assert!(
        !o.iter().any(|o| matches!(o, Output::DestroyVirtual(_))),
        "{o:?}"
    );
}

// --- M3: macros -------------------------------------------------------------------------------

fn with_macro(mut c: Config, id: &str, steps: &str) -> Config {
    let text = format!("version = 1\nname = \"M\"\nsteps = [\n{steps}\n]\n");
    let m = ic_model::macros::Macro::parse(&text).unwrap().item;
    c.macros.insert(id.into(), Arc::new(m));
    c
}

fn abs_emitted_to(o: &[Output], to: DeviceId) -> Vec<(u16, i32)> {
    o.iter()
        .filter_map(|o| match *o {
            Output::Emit {
                device,
                ty: 3,
                code,
                value,
            } if device == to => Some((code, value)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_keyboard_macro_with_controller_steps_plays_them_on_controller_1() {
    let mut c = with_macro(
        pad_config(),
        "m",
        r#"{ type = "controller-press", button = "BTN_SOUTH", hold-ms = 10 },
{ type = "controller-press", button = "ABS_HAT0Y-", hold-ms = 10 },"#,
    );
    c.presets.entry("logitech-g910".into()).or_default().insert(
        "mk".into(),
        preset("[mappings.\"keys/KEY_A\"]\naction = \"macro\"\nmacro = \"m\"\n"),
    );
    c.profiles
        .insert("mk".into(), profile("MK", &[("logitech-g910/1", "mk")]));
    let mut t = T::new(c, "mk");
    // No pad connected: Controller 1 is made for it, before any run.
    let o = t.add(2, g910());
    assert!(o.contains(&Output::CreateVirtual(PAD_IDS)), "{o:?}");
    let mut o = t.key(G910, KEY_A, 1);
    for ms in [10, 20] {
        t.at(ms);
        o.extend(t.send(Request::Engine(Input::Tick)));
    }
    assert_eq!(emitted_to(&o, PAD_IDS), [(BTN_SOUTH, 1), (BTN_SOUTH, 0)]);
    // The d-pad of a virtual pad that no real pad drives works too.
    assert_eq!(abs_emitted_to(&o, PAD_IDS), [(0x11, -1), (0x11, 0)]);
}

#[test]
fn a_pads_macro_sends_keys_through_its_companion_and_buttons_to_its_own_pad() {
    let mut c = with_macro(
        pad_config(),
        "m",
        r#"{ type = "key-tap", key = "KEY_A", hold-ms = 10 },
{ type = "controller-press", button = "BTN_SOUTH", hold-ms = 10 },"#,
    );
    c.presets
        .entry("xbox-one-controller".into())
        .or_default()
        .insert(
            "q".into(),
            preset("[mappings.\"pad/BTN_WEST\"]\naction = \"macro\"\nmacro = \"m\"\n"),
        );
    let mut t = T::new(c, "pad");
    let o = t.add(3, pad_in_slot(1, 21));
    assert!(o.contains(&Output::CreateCompanion(3)), "{o:?}");
    let mut o = t.key(21, 0x134, 1); // BTN_WEST
    for ms in [10, 20] {
        t.at(ms);
        o.extend(t.send(Request::Engine(Input::Tick)));
    }
    assert_eq!(emitted_to(&o, 3), [(KEY_A, 1), (KEY_A, 0)]);
    assert_eq!(emitted_to(&o, PAD_IDS), [(BTN_SOUTH, 1), (BTN_SOUTH, 0)]);
}

#[test]
fn a_recording_takes_what_reaches_the_desktop_and_a_pause_ends_it() {
    use crate::recorder::Options;
    use ic_model::macros::{Step, StepAction};
    let mut t = T::new(config(), "games");
    t.add(1, naga());
    t.add(2, g910());
    t.send(Request::RecordStart {
        id: 7,
        options: Options {
            motion: false,
            positions: true,
        },
        ignore_focused: true,
    });
    let observed = |node, code, value| {
        Request::Engine(Input::Observed {
            node,
            ty: EV_KEY,
            code,
            value,
        })
    };
    // A click on the Naga's pointer node, which isn't grabbed: raw, with its position.
    let o = t.send(observed(MAIN, 0x110, 1));
    assert!(
        o.contains(&Output::RecordCursor { id: 7, index: 0 }),
        "{o:?}"
    );
    t.send(Request::RecordPosition {
        id: 7,
        index: 0,
        x: 10,
        y: 20,
    });
    t.at(40);
    t.send(observed(MAIN, 0x110, 0));
    // Side 1 sends Ctrl+C: what the virtual device sends is recorded, not the side key.
    t.at(100);
    t.key(SIDE, KEY_1, 1);
    t.at(105);
    t.send(Request::Engine(Input::Tick));
    t.at(150);
    t.key(SIDE, KEY_1, 0);
    t.at(155);
    t.send(Request::Engine(Input::Tick));
    // While the GUI window has focus, nothing is recorded.
    t.send(Request::RecordFocus(true));
    t.at(300);
    t.send(observed(2, KEY_A, 1));
    t.send(observed(2, KEY_A, 0));
    t.send(Request::RecordFocus(false));
    // Pause ends it, keeping its steps.
    let o = t.send(Request::Engine(Input::Pause));
    let steps = o
        .iter()
        .find_map(|o| match o {
            Output::RecordingEnded { id: 7, steps } => Some(steps.clone()),
            _ => None,
        })
        .expect("the recording ended");
    let k = |c| Code::new(EventType::Key, c);
    let step = |action, ms| Step {
        action,
        delay: ic_model::millis::Millis::Fixed(ms),
    };
    assert_eq!(
        steps,
        vec![
            step(
                StepAction::Click {
                    button: k(0x110),
                    hold_ms: 40,
                    position: Some((10, 20))
                },
                60
            ),
            step(StepAction::KeyDown(k(KEY_LEFTCTRL)), 5),
            step(
                StepAction::KeyTap {
                    key: k(KEY_C),
                    hold_ms: 45
                },
                5
            ),
            step(StepAction::KeyUp(k(KEY_LEFTCTRL)), 0),
        ]
    );
}

fn code(name: &str) -> Code {
    Code::from_name(name).unwrap()
}

#[test]
fn the_quick_record_combination_is_read_on_physical_keys_and_its_last_key_swallowed() {
    use ic_model::settings::QuickRecord;
    let mut c = config();
    c.settings.quick_record = Some(QuickRecord::Keys(vec![
        code("KEY_LEFTCTRL"),
        code("KEY_LEFTALT"),
        code("KEY_R"),
    ]));
    let mut t = T::new(c, "games");
    // The reader passes the combination's keys on from every keyboard node, both sides of each
    // modifier.
    let o = t.add(2, g910());
    assert!(
        o.contains(&Output::QuickKeys {
            node: G910,
            codes: BTreeSet::from([KEY_R, 29, 97, 56, 100])
        }),
        "{o:?}"
    );
    // The G910 is grabbed (its preset): Ctrl and Alt go through, R doesn't, press or release.
    t.key(G910, 29, 1);
    t.key(G910, 100, 1); // AltGr counts as Alt
    let o = t.key(G910, KEY_R, 1);
    assert!(
        o.contains(&Output::QuickRecord {
            trim: vec![29, 100]
        }),
        "{o:?}"
    );
    assert_eq!(keys(&o), []);
    assert_eq!(keys(&t.key(G910, KEY_R, 0)), []);
    assert_eq!(keys(&t.key(G910, 100, 0)), [(100, 0)]);
    // Another modifier held too: not the shortcut.
    t.key(G910, 42, 1);
    let o = t.key(G910, KEY_R, 1);
    assert!(!o.iter().any(|o| matches!(o, Output::QuickRecord { .. })));
    t.key(G910, KEY_R, 0);
    t.key(G910, 42, 0);
    // Not while paused.
    t.send(Request::Engine(Input::Pause));
    t.send(Request::Engine(Input::Observed {
        node: G910,
        ty: EV_KEY,
        code: 56,
        value: 1,
    }));
    let o = t.send(Request::Engine(Input::Observed {
        node: G910,
        ty: EV_KEY,
        code: KEY_R,
        value: 1,
    }));
    assert!(!o.iter().any(|o| matches!(o, Output::QuickRecord { .. })));
}

#[test]
fn the_quick_record_combination_is_not_recorded_on_a_keyboard_only_read() {
    // Ctrl+KP0 on the G910 under No preset (nothing grabbed): the desktop gets KP0, the
    // recording doesn't, so the macro doesn't end on a press with no release.
    use crate::recorder::{Options, Trim};
    use ic_model::settings::QuickRecord;
    const KEY_KP0: u16 = 82;
    let mut c = config();
    c.settings.quick_record = Some(QuickRecord::Keys(vec![
        code("KEY_LEFTCTRL"),
        code("KEY_KP0"),
    ]));
    let mut t = T::new(c, "desktop");
    assert_eq!(grabs(&t.add(2, g910())), Vec::<u32>::new());
    t.send(Request::RecordStart {
        id: 3,
        options: Options::default(),
        ignore_focused: false,
    });
    let observed = |code, value| {
        Request::Engine(Input::Observed {
            node: G910,
            ty: EV_KEY,
            code,
            value,
        })
    };
    t.send(observed(KEY_R, 1));
    t.at(30);
    t.send(observed(KEY_R, 0));
    t.at(500);
    t.send(observed(29, 1));
    let o = t.send(observed(KEY_KP0, 1));
    assert!(o.contains(&Output::QuickRecord { trim: vec![29] }), "{o:?}");
    let o = t.send(Request::RecordStop {
        trim: Trim {
            keys: vec![29],
            stop_clicks: 0,
        },
    });
    let Some(Output::RecordingEnded { steps, .. }) = o.first() else {
        panic!("{o:?}")
    };
    assert_eq!(
        steps.iter().map(|s| s.action.clone()).collect::<Vec<_>>(),
        [ic_model::macros::StepAction::KeyTap {
            key: Code::new(EventType::Key, KEY_R),
            hold_ms: 30
        }]
    );
    // Its release goes no further either.
    assert!(t.send(observed(KEY_KP0, 0)).is_empty());
}

#[test]
fn a_quick_record_button_replaces_its_mapping_and_never_grabs_by_itself() {
    use ic_model::settings::QuickRecord;
    let button = |input: &str| {
        Some(QuickRecord::Button {
            type_id: "razer-naga-trinity".into(),
            input: ic_codes::InputId::parse(input).unwrap(),
        })
    };
    // Side 2 (turbo R in "action") is the shortcut: side 1's mapping still grabs the panel.
    let mut c = config();
    c.settings.quick_record = button("side12/KEY_2");
    let mut t = T::new(c, "games");
    let o = t.add(1, naga());
    assert!(grabs(&o).contains(&SIDE));
    assert!(o.contains(&Output::QuickKeys {
        node: SIDE,
        codes: BTreeSet::from([KEY_2])
    }));
    let o = t.key(SIDE, KEY_2, 1);
    assert!(o.contains(&Output::QuickRecord { trim: vec![] }), "{o:?}");
    assert_eq!(keys(&o), []);
    assert_eq!(keys(&t.key(SIDE, KEY_2, 0)), []);
    // On No preset it's only read: nothing is grabbed for it.
    let mut c = config();
    c.settings.quick_record = button("main/BTN_SIDE");
    let mut t = T::new(c, "desktop");
    let o = t.add(1, naga());
    assert_eq!(grabs(&o), Vec::<u32>::new());
    assert!(o.contains(&Output::QuickKeys {
        node: MAIN,
        codes: BTreeSet::from([BTN_SIDE])
    }));
    let o = t.send(Request::Engine(Input::Observed {
        node: MAIN,
        ty: EV_KEY,
        code: BTN_SIDE,
        value: 1,
    }));
    assert!(o.contains(&Output::QuickRecord { trim: vec![] }));
}

#[test]
fn the_g910_mr_key_as_the_quick_record_button_never_unlocks_the_keyboard() {
    // Being the shortcut doesn't unlock the G-keys: on No preset the keyboard sends no MR report
    // (`SPEC.md` §5.1 Macros); when one comes (unlocked by a preset), it's the shortcut.
    use ic_model::settings::QuickRecord;
    let mut c = config();
    c.settings.quick_record = Some(QuickRecord::Button {
        type_id: "logitech-g910".into(),
        input: ic_codes::InputId::parse("hidpp/MR").unwrap(),
    });
    let mut t = T::new(c, "desktop");
    let o = t.add(2, g910());
    assert_eq!(grabs(&o), Vec::<u32>::new());
    let o = t.key(HIDPP, g("MR"), 1);
    assert!(o.contains(&Output::QuickRecord { trim: vec![] }), "{o:?}");
    assert_eq!(keys(&o), []);
}

/// A mouse whose main node has keys too (`SPEC.md` §5.2 Keys and keyboard layout: some gaming
/// mice): key capture only reads it.
fn mouse_with_keys() -> DeviceInfo {
    DeviceInfo {
        slot: SlotRef::new("generic-mouse", 1),
        definition: None,
        nodes: vec![NodeInfo {
            id: 30,
            role: Some("main".into()),
            keys: [KEY_1, KEY_2, 0x110, 0x111].into_iter().collect(),
            rel: BTreeSet::from([0, 1, 8]),
            axes: BTreeMap::new(),
            vendor: false,
        }],
    }
}

fn observed(node: u32, code: u16, value: i32) -> Request {
    Request::Engine(Input::Observed {
        node,
        ty: EV_KEY,
        code,
        value,
    })
}

#[test]
fn key_capture_grabs_keyboards_reads_mice_with_keys_and_streams_without_a_subscription() {
    use ic_model::settings::QuickRecord;
    let mut c = config();
    c.settings.quick_record = Some(QuickRecord::Keys(vec![code("KEY_LEFTCTRL"), code("KEY_R")]));
    let mut t = T::new(c, "games");
    t.add(1, naga());
    t.add(2, g910());
    t.add(3, mouse_with_keys());
    // The Naga's side panel and the G910's keys are grabbed for their presets already; the
    // Naga's keyboard node (extra) isn't, and is grabbed for capture. Neither the Naga's main
    // node (buttons only), the G910's HID++ node, nor the mouse with keys (pointer axes) is.
    let o = t.send(Request::StartCapture);
    let grabs: Vec<u32> = o
        .iter()
        .filter_map(|o| match o {
            Output::CaptureGrab(n) => Some(*n),
            _ => None,
        })
        .collect();
    assert_eq!(grabs, [2]);
    // A remapped key goes to capture: no mapping fires, nothing is emitted. Nor does the
    // quick-record shortcut fire.
    t.key(G910, KEY_LEFTCTRL, 1);
    let o = t.key(G910, KEY_R, 1);
    assert_eq!(streams(&o), ["in logitech-g910/1 keys/KEY_R 1"]);
    assert!(!o.iter().any(|o| matches!(o, Output::QuickRecord { .. })));
    let o = t.key(G910, KEY_A, 1);
    assert_eq!(keys(&o), []);
    assert_eq!(streams(&o), ["in logitech-g910/1 keys/KEY_A 1"]);
    // The mouse's keys are captured, and reach the desktop too; its buttons aren't keys.
    assert_eq!(
        streams(&t.send(observed(30, KEY_1, 1))),
        ["in generic-mouse/1 main/KEY_1 1"]
    );
    assert_eq!(
        streams(&t.send(observed(30, 0x110, 1))),
        Vec::<String>::new()
    );
    // Stopped: the keyboard grabbed for capture alone is released once its keys are up; the
    // releases of captured keys are swallowed.
    assert_eq!(
        t.send(Request::StopCapture { at_once: false }),
        [Output::UngrabWhenUp(2)]
    );
    for code in [KEY_A, KEY_R, KEY_LEFTCTRL] {
        let o = t.key(G910, code, 0);
        assert_eq!((keys(&o), streams(&o)), (vec![], vec![]));
    }
    assert_eq!(
        streams(&t.send(observed(30, KEY_2, 1))),
        Vec::<String>::new()
    );
    // The G910's mapping works again.
    assert_eq!(keys(&t.key(G910, KEY_A, 1)), [(KEY_B, 1)]);
    t.key(G910, KEY_A, 0);
    // Subscribed to inputs: each captured key reaches the GUI once.
    t.send(Request::Streams {
        inputs: true,
        outputs: false,
    });
    t.send(Request::StartCapture);
    assert_eq!(
        streams(&t.key(G910, KEY_A, 1)),
        ["in logitech-g910/1 keys/KEY_A 1"]
    );
    assert_eq!(
        streams(&t.send(observed(30, KEY_1, 0))),
        ["in generic-mouse/1 main/KEY_1 0"]
    );
}

#[test]
fn key_capture_ends_by_itself_after_10_s() {
    let mut t = T::new(config(), "desktop");
    t.add(2, g910());
    assert_eq!(t.send(Request::StartCapture), [Output::CaptureGrab(G910)]);
    assert_eq!(t.s.next_deadline(), Some(Duration::from_secs(10)));
    t.at(10_000);
    assert_eq!(
        t.send(Request::Engine(Input::Tick)),
        [
            Output::Ungrab(G910),
            Output::CaptureEnded { timed_out: true }
        ]
    );
}
