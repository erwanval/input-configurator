//! Slot assignment (`SPEC.md` §4.2, ADR 0009) and the slot map kept in
//! `$XDG_RUNTIME_DIR/input-configurator/slots.toml` across restarts in a session (ADR 0015).
//!
//! Pure: the service reads and writes the file and passes devices in. Kept virtual pads and the
//! keyboard-only Controller 1 pad (`SPEC.md` §4.2 rule 3, §5.2 Controllers) come with
//! controllers (ROADMAP M2).
//!
//! `--list` uses only `assign_at_start` so far; the service loop (ROADMAP M0, step 5) loads,
//! updates and saves the map.
#![cfg_attr(not(test), allow(dead_code))]

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::devices::Device;
use ic_definitions::Kind;
use ic_model::forget::Forget;
use ic_model::ids::SlotRef;

/// What filled a slot last: its serial when usable, else its USB port path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Filler {
    Serial(String),
    PortPath(String),
}

/// What identifies a device across a restart in the session, as text: its type and its serial
/// or USB port path (the slot map's rule). For files in `$XDG_RUNTIME_DIR` only.
pub fn device_key(device: &Device) -> Option<String> {
    Some(match Filler::of(device)? {
        Filler::Serial(s) => format!("{} serial {s}", device.type_id),
        Filler::PortPath(p) => format!("{} port {p}", device.type_id),
    })
}

impl Filler {
    fn of(device: &Device) -> Option<Filler> {
        match device.usable_serial() {
            Some(s) => Some(Filler::Serial(s.to_owned())),
            None => device.port_path.clone().map(Filler::PortPath),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct TypeSlots {
    /// Slot number (as a TOML key) → what filled it last.
    #[serde(default)]
    slots: BTreeMap<String, Filler>,
    /// Serials seen on two devices of this type in the session (`SPEC.md` §4.2 rule 3).
    #[serde(default)]
    unusable_serials: BTreeSet<String>,
}

const VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct File {
    version: u32,
    session: String,
    #[serde(default)]
    types: BTreeMap<String, TypeSlots>,
}

/// The slot map of one graphical session, plus which slots are filled right now.
#[derive(Debug, Default)]
pub struct Slots {
    session: String,
    types: BTreeMap<String, TypeSlots>,
    /// (type id, slot) currently filled by a connected device.
    filled: BTreeSet<(String, u32)>,
    /// (type id, slot) whose virtual pad is kept while its pad is away: free only for the
    /// device that last filled it (`SPEC.md` §4.2 rule 1).
    held: BTreeSet<(String, u32)>,
}

impl Slots {
    pub fn new(session: &str) -> Slots {
        Slots {
            session: session.to_owned(),
            ..Slots::default()
        }
    }

    /// The saved map, if it belongs to this session and this version; otherwise an empty map,
    /// so slots follow rule 4 (`SPEC.md` §4.2 rule 5).
    pub fn load(text: &str, session: &str) -> Slots {
        match toml_edit::de::from_str::<File>(text) {
            Ok(f) if f.version == VERSION && f.session == session => Slots {
                session: f.session,
                types: f.types,
                filled: BTreeSet::new(),
                held: BTreeSet::new(),
            },
            _ => Slots::new(session),
        }
    }

    pub fn save(&self) -> String {
        let file = File {
            version: VERSION,
            session: self.session.clone(),
            types: self.types.clone(),
        };
        toml_edit::ser::to_string_pretty(&file).expect("the slot map serialises")
    }

    /// Slots for the devices present when the service starts. Returns one slot per device, in
    /// the order given. A fresh map numbers each type by USB port path (rule 4); a map saved in
    /// this session sends each device back to its slot first (rule 5).
    pub fn assign_at_start(&mut self, devices: &[&Device]) -> Vec<u32> {
        let mut order: Vec<usize> = (0..devices.len()).collect();
        order.sort_by(|&a, &b| start_order(devices[a], devices[b]));

        let mut slots = vec![0; devices.len()];
        // Devices the saved map knows claim their slots first, so that a newcomer earlier in
        // port order can't take one.
        for &i in &order {
            if let Some(slot) = self.remembered_slot(devices[i]) {
                slots[i] = slot;
                self.fill(devices[i], slot);
            }
        }
        for &i in &order {
            if slots[i] == 0 {
                slots[i] = self.lowest_free(&devices[i].type_id);
                self.fill(devices[i], slots[i]);
            }
        }
        slots
    }

    /// A device that connects during the session (rules 1 and 3).
    pub fn connect(&mut self, device: &Device) -> u32 {
        let slot = self
            .remembered_slot(device)
            .or_else(|| self.unclaimed_kept_slot(device))
            .unwrap_or_else(|| self.lowest_free(&device.type_id));
        self.fill(device, slot);
        slot
    }

    /// Rule 3, for a controller that neither its serial nor its port path matched: the only
    /// slot of its type held by a kept virtual pad whose last pad had no usable serial (it was
    /// matched by port path, so it may come back on another port). A kept virtual pad whose
    /// last pad had a usable serial waits for that serial only.
    fn unclaimed_kept_slot(&self, device: &Device) -> Option<u32> {
        if device.kind != Kind::Controller {
            return None;
        }
        let ts = self.types.get(&device.type_id);
        let mut candidates = self
            .held
            .iter()
            .filter(|(t, _)| *t == device.type_id)
            .map(|(_, slot)| *slot)
            .filter(|slot| {
                !matches!(
                    ts.and_then(|ts| ts.slots.get(&slot.to_string())),
                    Some(Filler::Serial(_))
                )
            });
        let first = candidates.next()?;
        candidates.next().is_none().then_some(first)
    }

    pub fn disconnect(&mut self, type_id: &str, slot: u32) {
        self.filled.remove(&(type_id.to_owned(), slot));
    }

    /// The slot this device last filled, if no connected device fills it now.
    fn remembered_slot(&self, device: &Device) -> Option<u32> {
        let filler = Filler::of(device)?;
        let ts = self.types.get(&device.type_id)?;
        let (slot, _) = ts.slots.iter().find(|(_, f)| **f == filler)?;
        let slot: u32 = slot.parse().ok()?;
        (!self.filled.contains(&(device.type_id.clone(), slot))).then_some(slot)
    }

    fn lowest_free(&self, type_id: &str) -> u32 {
        (1..)
            .find(|s| {
                let k = (type_id.to_owned(), *s);
                !self.filled.contains(&k) && !self.held.contains(&k)
            })
            .expect("a free slot exists")
    }

    /// *Forget this slot* (`SPEC.md` §4.2): what filled the slot is forgotten, and when the
    /// slots above it moved down, what filled them moves with them, so a device that comes back
    /// finds its settings. Returns what filled the forgotten slot, for an undo.
    pub fn forget(&mut self, forget: &Forget) -> Option<Filler> {
        let ts = self.types.get_mut(&forget.slot.type_id)?;
        let mut map = numbered(ts, &forget.slot.type_id);
        let gone = forget.apply_to(&mut map);
        ts.slots = map
            .into_iter()
            .map(|(k, v)| (k.slot.to_string(), v))
            .collect();
        gone
    }

    /// The undo of [`Slots::forget`]: the slots move back, and what filled the forgotten slot
    /// fills it again, unless a device filled it or another slot since.
    pub fn unforget(&mut self, forget: &Forget, filler: Option<Filler>) {
        let ts = self.types.entry(forget.slot.type_id.clone()).or_default();
        let mut map = numbered(ts, &forget.slot.type_id);
        forget.undo_on(&mut map, None);
        if let Some(f) = filler
            && !map.contains_key(&forget.slot)
            && !map.values().any(|g| *g == f)
        {
            map.insert(forget.slot.clone(), f);
        }
        ts.slots = map
            .into_iter()
            .map(|(k, v)| (k.slot.to_string(), v))
            .collect();
    }

    /// The slots held by kept virtual pads, as the session reports them.
    pub fn hold(&mut self, held: BTreeSet<(String, u32)>) {
        self.held = held;
    }

    fn fill(&mut self, device: &Device, slot: u32) {
        self.filled.insert((device.type_id.clone(), slot));
        let Some(filler) = Filler::of(device) else {
            return;
        };
        let ts = self.types.entry(device.type_id.clone()).or_default();
        // One filler names one slot: a device that moved forgets its old slot.
        ts.slots.retain(|_, f| *f != filler);
        ts.slots.insert(slot.to_string(), filler);
    }
}

/// A type's slot memory keyed by slot (entries whose key isn't a number are dropped).
fn numbered(ts: &TypeSlots, type_id: &str) -> BTreeMap<SlotRef, Filler> {
    ts.slots
        .iter()
        .filter_map(|(k, f)| Some((SlotRef::new(type_id, k.parse().ok()?), f.clone())))
        .collect()
}

/// Rule 4: by USB port path compared segment by segment as numbers, devices without one last;
/// ties (one adapter or receiver, or none) by `inputN`.
fn start_order(a: &Device, b: &Device) -> Ordering {
    let port = |d: &Device| d.port_path.as_deref().map(port_segments);
    match (port(a), port(b)) {
        (Some(pa), Some(pb)) => pa.cmp(&pb),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
    .then(a.first_input.cmp(&b.first_input))
}

/// `1-1.10` → [1, 1, 10].
fn port_segments(path: &str) -> Vec<u32> {
    path.split(['-', '.'])
        .map(|s| s.parse().unwrap_or(u32::MAX))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{Origin, Serial};
    use ic_definitions::Bus;

    impl Slots {
        fn clone_for_test(&self) -> Slots {
            Slots::load(&self.save(), &self.session)
        }
    }

    fn dev(port: Option<&str>, input: u32, serial: Option<&str>) -> Device {
        Device {
            origin: Origin::Physical,
            type_id: "usb-1234-5678".into(),
            name: "Test".into(),
            kind: Kind::Controller,
            shipped: false,
            bus: Bus::USB,
            vid: 0x1234,
            pid: 0x5678,
            port_path: port.map(str::to_owned),
            first_input: Some(input),
            serial: if serial.is_some() {
                Serial::Usable
            } else {
                Serial::None
            },
            listed: true,
            nodes: vec![crate::devices::Node {
                raw: crate::devices::RawNode {
                    uniq: serial.unwrap_or("").into(),
                    input_number: Some(input),
                    ..Default::default()
                },
                interface: None,
                role: None,
            }],
        }
    }

    #[test]
    fn a_slot_held_by_a_kept_virtual_pad_is_free_only_for_its_own_pad() {
        let a = dev(None, 5, Some("pad-a"));
        let b = dev(None, 6, Some("pad-b"));
        let mut slots = Slots::new("s");
        assert_eq!(slots.connect(&a), 1);
        // Pad a sleeps; its virtual pad is kept, so slot 1 is held.
        slots.disconnect(&a.type_id, 1);
        slots.hold(BTreeSet::from([(a.type_id.clone(), 1)]));
        assert_eq!(slots.connect(&b), 2);
        // Pad a wakes: its own slot.
        assert_eq!(slots.connect(&a), 1);
    }

    #[test]
    fn a_pad_with_no_serial_on_another_port_takes_the_only_kept_slot_without_one() {
        let a = dev(Some("1-7"), 5, None);
        let mut slots = Slots::new("s");
        assert_eq!(slots.connect(&a), 1);
        slots.disconnect(&a.type_id, 1);
        slots.hold(BTreeSet::from([(a.type_id.clone(), 1)]));
        // Back on another port: neither its serial (none) nor its port path matches.
        let moved = dev(Some("1-9"), 8, None);
        assert_eq!(slots.connect(&moved), 1);
    }

    #[test]
    fn a_kept_slot_whose_pad_had_a_serial_waits_for_that_serial() {
        let a = dev(Some("1-7"), 5, Some("pad-a"));
        let mut slots = Slots::new("s");
        assert_eq!(slots.connect(&a), 1);
        slots.disconnect(&a.type_id, 1);
        slots.hold(BTreeSet::from([(a.type_id.clone(), 1)]));
        let other = dev(Some("1-9"), 8, None);
        assert_eq!(slots.connect(&other), 2);
    }

    #[test]
    fn with_two_kept_slots_without_serial_a_new_pad_takes_neither() {
        let a = dev(Some("1-7"), 5, None);
        let b = dev(Some("1-8"), 6, None);
        let mut slots = Slots::new("s");
        assert_eq!(slots.connect(&a), 1);
        assert_eq!(slots.connect(&b), 2);
        slots.disconnect(&a.type_id, 1);
        slots.disconnect(&b.type_id, 2);
        slots.hold(BTreeSet::from([
            (a.type_id.clone(), 1),
            (a.type_id.clone(), 2),
        ]));
        assert_eq!(slots.connect(&dev(Some("1-9"), 9, None)), 3);
    }

    #[test]
    fn forgetting_a_slot_moves_the_memory_above_it_and_its_undo_puts_it_back() {
        let (a, b, c) = (
            dev(None, 5, Some("pad-a")),
            dev(Some("1-8"), 6, None),
            dev(None, 7, Some("pad-c")),
        );
        let mut slots = Slots::new("s");
        assert_eq!(slots.assign_at_start(&[&a, &b, &c]), [2, 1, 3]);
        for (d, n) in [(&a, 2), (&b, 1), (&c, 3)] {
            slots.disconnect(&d.type_id, n);
        }
        let saved = slots.save();
        let forget = Forget::new(SlotRef::new(&a.type_id, 2), &[]);
        let gone = slots.forget(&forget);
        assert_eq!(gone, Some(Filler::Serial("pad-a".into())));
        // Pad c comes back in slot 2, where its settings went; b keeps slot 1.
        assert_eq!(slots.clone_for_test().connect(&c), 2);
        assert_eq!(slots.clone_for_test().connect(&b), 1);
        // Pad a is forgotten: the lowest free slot.
        assert_eq!(slots.clone_for_test().connect(&a), 1);
        slots.unforget(&forget, gone);
        assert_eq!(slots.save(), saved);
    }

    #[test]
    fn port_paths_compare_as_numbers() {
        assert!(port_segments("1-1.2") < port_segments("1-1.10"));
        assert!(port_segments("1-9") < port_segments("2-1"));
    }

    #[test]
    fn rule_4_at_start() {
        let a = dev(Some("1-1.10"), 5, None);
        let b = dev(Some("1-1.2"), 9, None);
        let c = dev(None, 3, None); // Bluetooth: after those with a port
        let d = dev(Some("1-1.2"), 7, None); // same port as b: by inputN
        let mut slots = Slots::new("s");
        assert_eq!(slots.assign_at_start(&[&a, &b, &c, &d]), [3, 2, 4, 1]);
    }

    #[test]
    fn rule_5_restart_keeps_slots() {
        // Session: b (port 1-1.2) was plugged in after a (port 1-1.10), so a has slot 1.
        let a = dev(Some("1-1.10"), 5, None);
        let b = dev(Some("1-1.2"), 9, None);
        let mut slots = Slots::new("s");
        assert_eq!(slots.connect(&a), 1);
        assert_eq!(slots.connect(&b), 2);
        let saved = slots.save();

        // Restart in the same session: the saved map wins over port order.
        let mut restarted = Slots::load(&saved, "s");
        assert_eq!(restarted.assign_at_start(&[&b, &a]), [2, 1]);
        // Another session, or an unreadable file: rule 4.
        assert_eq!(
            Slots::load(&saved, "other").assign_at_start(&[&b, &a]),
            [1, 2]
        );
        assert_eq!(
            Slots::load("garbage", "s").assign_at_start(&[&b, &a]),
            [1, 2]
        );
    }

    #[test]
    fn remembered_devices_claim_their_slots_before_newcomers() {
        let mut slots = Slots::new("s");
        let old = dev(Some("1-5"), 5, None);
        assert_eq!(slots.connect(&dev(Some("1-4"), 4, None)), 1);
        assert_eq!(slots.connect(&old), 2);
        let mut restarted = Slots::load(&slots.save(), "s");
        // A newcomer on an earlier port doesn't take slot 2 from the remembered device.
        let newcomer = dev(Some("1-1"), 1, None);
        assert_eq!(restarted.assign_at_start(&[&newcomer, &old]), [1, 2]);
    }

    #[test]
    fn reconnect_by_serial_then_lowest_free() {
        let mut slots = Slots::new("s");
        let p1 = dev(Some("1-5"), 1, Some("PAD-A"));
        let p2 = dev(Some("1-5"), 2, Some("PAD-B"));
        assert_eq!(slots.connect(&p1), 1);
        assert_eq!(slots.connect(&p2), 2);
        // Pad A sleeps, pad B stays: slots don't renumber (rule 2).
        slots.disconnect("usb-1234-5678", 1);
        // Pad A wakes up on another inputN: back to slot 1 by its serial (rule 3).
        assert_eq!(slots.connect(&dev(Some("1-5"), 7, Some("PAD-A"))), 1);
        // A third pad takes the lowest free slot (rule 1).
        assert_eq!(slots.connect(&dev(Some("1-5"), 8, Some("PAD-C"))), 3);
    }

    #[test]
    fn saved_file_has_version_and_session() {
        let mut slots = Slots::new("c2");
        slots.connect(&dev(Some("1-3.1.1"), 5, None));
        let text = slots.save();
        assert!(
            text.contains("version = 1") && text.contains("session = \"c2\""),
            "{text}"
        );
        assert!(text.contains("port-path = \"1-3.1.1\""), "{text}");
    }
}
