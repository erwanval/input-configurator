//! The connected devices and their slots, kept by the control thread (`SPEC.md` §4.2, ADR 0009).
//!
//! Each udev change leads to a rescan; devices are matched to the previous scan by
//! [`Key`], so a device keeps its slot while connected. The slot map is saved in
//! `$XDG_RUNTIME_DIR/input-configurator/slots.toml` after each change (ADR 0015).

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::devices::{self, Device};
use crate::paths;
use crate::slots::Slots;

/// What identifies a connected device between two scans. Its first `inputN` never changes while
/// it stays connected (a new node gets a higher number), and the type and port tell apart the
/// devices behind one receiver.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    type_id: String,
    port_path: Option<String>,
    first_input: Option<u32>,
}

impl Key {
    fn of(d: &Device) -> Key {
        Key {
            type_id: d.type_id.clone(),
            port_path: d.port_path.clone(),
            first_input: d.first_input,
        }
    }
}

#[derive(Debug)]
pub struct Connected {
    pub device: Device,
    pub slot: u32,
}

/// What a rescan changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub added: Vec<Key>,
    pub removed: Vec<Key>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
}

#[derive(Debug)]
pub struct Registry {
    slots: Slots,
    devices: BTreeMap<Key, Connected>,
    file: Option<PathBuf>,
}

impl Registry {
    /// Slots whose virtual pad is kept while their pad is away (`SPEC.md` §4.2 rule 1).
    pub fn hold_slots(&mut self, held: std::collections::BTreeSet<(String, u32)>) {
        self.slots.hold(held);
    }

    /// *Forget this slot*: the slot memory moves with the slots, and the map is saved
    /// (`SPEC.md` §4.2). Returns what filled the forgotten slot, for an undo.
    pub fn forget(&mut self, forget: &ic_model::forget::Forget) -> Option<crate::slots::Filler> {
        let gone = self.slots.forget(forget);
        self.save();
        gone
    }

    /// The undo of [`Registry::forget`].
    pub fn unforget(
        &mut self,
        forget: &ic_model::forget::Forget,
        filler: Option<crate::slots::Filler>,
    ) {
        self.slots.unforget(forget, filler);
        self.save();
    }

    /// The slots connected devices fill.
    pub fn filled(&self) -> Vec<ic_model::ids::SlotRef> {
        self.devices
            .values()
            .map(|c| ic_model::ids::SlotRef::new(c.device.type_id.clone(), c.slot))
            .collect()
    }

    /// Loads the slot map of this session and scans the devices present at start.
    pub fn start(session: &str) -> Result<Registry, String> {
        let file = paths::runtime_dir()?.join("slots.toml");
        let slots = match paths::read_optional(&file) {
            Ok(Some(text)) => Slots::load(&text, session),
            Ok(None) => Slots::new(session),
            Err(e) => {
                tracing::warn!("{e}: slots follow USB port order");
                Slots::new(session)
            }
        };
        let mut r = Registry {
            slots,
            devices: BTreeMap::new(),
            file: Some(file),
        };
        let listed = r.scan()?;
        let refs: Vec<&Device> = listed.iter().collect();
        let numbers = r.slots.assign_at_start(&refs);
        for (device, slot) in listed.into_iter().zip(numbers) {
            r.devices
                .insert(Key::of(&device), Connected { device, slot });
        }
        r.save();
        Ok(r)
    }

    fn scan(&self) -> Result<Vec<Device>, String> {
        let nodes = devices::scan().map_err(|e| format!("can't read udev: {e}"))?;
        Ok(devices::group(nodes, cfg!(feature = "simulated-devices"))
            .into_iter()
            .filter(|d| d.listed)
            .collect())
    }

    /// Rescans after a udev event: devices gone free their slot, new ones take one (rules 1
    /// and 3), and devices still there get their new node list.
    pub fn rescan(&mut self) -> Result<Changes, String> {
        let listed = self.scan()?;
        let changes = self.update(listed);
        if !changes.is_empty() {
            self.save();
        }
        Ok(changes)
    }

    fn update(&mut self, listed: Vec<Device>) -> Changes {
        let mut changes = Changes::default();
        let now: BTreeMap<Key, Device> = listed.into_iter().map(|d| (Key::of(&d), d)).collect();
        let gone: Vec<Key> = self
            .devices
            .keys()
            .filter(|k| !now.contains_key(*k))
            .cloned()
            .collect();
        for key in gone {
            if let Some(c) = self.devices.remove(&key) {
                self.slots.disconnect(&c.device.type_id, c.slot);
                changes.removed.push(key);
            }
        }
        // In port order, so two devices that appear together are numbered like at start.
        let mut new: Vec<(Key, Device)> = Vec::new();
        for (key, device) in now {
            match self.devices.get_mut(&key) {
                Some(c) => c.device = device,
                None => new.push((key, device)),
            }
        }
        new.sort_by(|a, b| a.1.port_path.cmp(&b.1.port_path).then(a.0.cmp(&b.0)));
        for (key, device) in new {
            let slot = self.slots.connect(&device);
            changes.added.push(key.clone());
            self.devices.insert(key, Connected { device, slot });
        }
        changes
    }

    fn save(&self) {
        if let Some(file) = &self.file
            && let Err(e) = paths::write_atomic(file, &self.slots.save())
        {
            tracing::warn!("couldn't save the slot map: {e}");
        }
    }

    pub fn keys(&self) -> Vec<Key> {
        self.devices.keys().cloned().collect()
    }

    pub fn get(&self, key: &Key) -> Option<&Connected> {
        self.devices.get(key)
    }

    /// Connected devices, sorted by name, type and slot (as `--list` shows them).
    pub fn connected(&self) -> Vec<(&Key, &Connected)> {
        let mut v: Vec<(&Key, &Connected)> = self.devices.iter().collect();
        v.sort_by(|(_, a), (_, b)| {
            (&a.device.name, &a.device.type_id, a.slot).cmp(&(
                &b.device.name,
                &b.device.type_id,
                b.slot,
            ))
        });
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> Registry {
        Registry {
            slots: Slots::new("1"),
            devices: BTreeMap::new(),
            file: None,
        }
    }

    fn slots_of(r: &Registry) -> Vec<(String, u32)> {
        r.connected()
            .iter()
            .map(|(_, c)| (c.device.port_path.clone().unwrap_or_default(), c.slot))
            .collect()
    }

    #[test]
    fn hotplug_keeps_slots_and_reuses_the_freed_one() {
        let naga = devices::group(devices::reference_machine(), false)
            .into_iter()
            .find(|d| d.type_id == "razer-naga-trinity")
            .unwrap();
        let on = |port: &str, input: u32| {
            let mut d = naga.clone();
            d.port_path = Some(port.into());
            d.first_input = Some(input);
            d
        };
        let mut r = registry();
        let c = r.update(vec![on("1-2", 10), on("1-1", 20)]);
        assert_eq!(c.added.len(), 2);
        // Appearing together: numbered in port order.
        assert_eq!(slots_of(&r), [("1-1".into(), 1), ("1-2".into(), 2)]);
        // An unchanged scan changes nothing.
        assert!(r.update(vec![on("1-2", 10), on("1-1", 20)]).is_empty());
        // Unplug the first: the second keeps slot 2.
        let c = r.update(vec![on("1-2", 10)]);
        assert_eq!(c.removed.len(), 1);
        assert_eq!(slots_of(&r), [("1-2".into(), 2)]);
        // A device on a new port takes the free slot 1.
        r.update(vec![on("1-2", 10), on("1-3", 30)]);
        assert_eq!(slots_of(&r), [("1-3".into(), 1), ("1-2".into(), 2)]);
    }
}
