//! What the virtual devices hold, reference-counted (`SPEC.md` §5.2 Presses, releases and grabs):
//! a key or button stays pressed while at least one source holds it. Events written since the
//! last `SYN_REPORT` mark their device dirty; [`Outputs::flush`] ends the report.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    DeviceId, EV_KEY, EV_REL, EV_SYN, Output, REL_WHEEL, REL_WHEEL_HI_RES, SYN_REPORT,
    WheelDirection,
};

/// One notch in hi-res units.
pub const NOTCH: i32 = 120;

#[derive(Debug, Default)]
pub(super) struct Outputs {
    count: BTreeMap<(DeviceId, u16), u32>,
    dirty: BTreeSet<DeviceId>,
}

impl Outputs {
    pub fn down(&mut self, device: DeviceId, code: u16, out: &mut Vec<Output>) {
        let c = self.count.entry((device, code)).or_insert(0);
        *c += 1;
        if *c == 1 {
            self.emit(device, EV_KEY, code, 1, out);
        }
    }

    pub fn up(&mut self, device: DeviceId, code: u16, out: &mut Vec<Output>) {
        let Some(c) = self.count.get_mut(&(device, code)) else {
            return;
        };
        *c -= 1;
        if *c == 0 {
            self.count.remove(&(device, code));
            self.emit(device, EV_KEY, code, 0, out);
        }
    }

    /// One wheel notch: both codes, as the desktop reads the hi-res one (`SPEC.md` §5.2).
    pub fn notch(&mut self, device: DeviceId, dir: WheelDirection, out: &mut Vec<Output>) {
        let s = match dir {
            WheelDirection::Up => 1,
            WheelDirection::Down => -1,
        };
        self.emit(device, EV_REL, REL_WHEEL, s, out);
        self.emit(device, EV_REL, REL_WHEEL_HI_RES, s * NOTCH, out);
    }

    /// An event passed through unchanged (pointer motion, a wheel direction left alone).
    pub fn emit(
        &mut self,
        device: DeviceId,
        ty: u16,
        code: u16,
        value: i32,
        out: &mut Vec<Output>,
    ) {
        self.dirty.insert(device);
        out.push(Output::Emit {
            device,
            ty,
            code,
            value,
        });
    }

    /// Ends the report on every device written to since the last one.
    pub fn flush(&mut self, out: &mut Vec<Output>) {
        for device in std::mem::take(&mut self.dirty) {
            out.push(Output::Emit {
                device,
                ty: EV_SYN,
                code: SYN_REPORT,
                value: 0,
            });
        }
    }

    /// Releases everything one device holds (or every device), whoever holds it, and ends the
    /// reports. Sources must forget what they held.
    pub fn release_all(&mut self, only: Option<DeviceId>, out: &mut Vec<Output>) {
        let keys: Vec<(DeviceId, u16)> = self
            .count
            .keys()
            .copied()
            .filter(|(d, _)| only.is_none_or(|o| o == *d))
            .collect();
        for (device, code) in keys {
            self.count.remove(&(device, code));
            self.emit(device, EV_KEY, code, 0, out);
        }
        self.flush(out);
    }

    /// Forgets a device that is gone, without writing to it.
    pub fn forget(&mut self, device: DeviceId) {
        self.count.retain(|(d, _), _| *d != device);
        self.dirty.remove(&device);
    }
}
