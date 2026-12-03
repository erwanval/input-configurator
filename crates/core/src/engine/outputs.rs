//! What the virtual devices hold, reference-counted (`SPEC.md` §5.2 Presses, releases and grabs):
//! a key or button stays pressed while at least one source holds it. Events written since the
//! last `SYN_REPORT` mark their device dirty; [`Outputs::flush`] ends the report.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    DeviceId, EV_ABS, EV_KEY, EV_REL, EV_SYN, Output, REL_WHEEL, REL_WHEEL_HI_RES, SYN_REPORT,
    WheelDirection,
};

/// Virtual pad outputs that aren't buttons, counted like keys and sent as axes (`SPEC.md` §5.2
/// Presses, releases and grabs): a d-pad direction is counted per direction and opposite ones
/// give neutral; a trigger fully pressed by a button source combines with its analog value
/// (the highest wins). Above every evdev code, never written as keys.
pub const PAD_UP: u16 = 0x1100;
pub const PAD_DOWN: u16 = 0x1101;
pub const PAD_LEFT: u16 = 0x1102;
pub const PAD_RIGHT: u16 = 0x1103;
pub const PAD_LT: u16 = 0x1104;
pub const PAD_RT: u16 = 0x1105;
const ABS_Z: u16 = 0x02;
const ABS_RZ: u16 = 0x05;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;

fn is_pad_code(code: u16) -> bool {
    (PAD_UP..=PAD_RT).contains(&code)
}

/// What a device's virtual pad's axes show.
#[derive(Debug, Default)]
struct PadAxes {
    /// A trigger's full value (the virtual pad's maximum), per trigger axis.
    full: BTreeMap<u16, i32>,
    /// Analog values passed through (sticks, triggers), per virtual axis.
    analog: BTreeMap<u16, i32>,
    /// What was last written, per axis.
    sent: BTreeMap<u16, i32>,
}

/// One notch in hi-res units.
pub const NOTCH: i32 = 120;

#[derive(Debug, Default)]
pub(super) struct Outputs {
    count: BTreeMap<(DeviceId, u16), u32>,
    dirty: BTreeSet<DeviceId>,
    pads: BTreeMap<DeviceId, PadAxes>,
    /// The last position written to each absolute pointer.
    positions: BTreeMap<DeviceId, (i32, i32)>,
}

const REL_X: u16 = 0x00;
const REL_Y: u16 = 0x01;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;

impl Outputs {
    pub fn down(&mut self, device: DeviceId, code: u16, out: &mut Vec<Output>) {
        let c = self.count.entry((device, code)).or_insert(0);
        *c += 1;
        if *c == 1 {
            if is_pad_code(code) {
                self.pad_axes(device, out);
            } else {
                self.emit(device, EV_KEY, code, 1, out);
            }
        }
    }

    /// The device is a virtual pad with these full trigger values (`ABS_Z`, `ABS_RZ`).
    pub fn set_pad(&mut self, device: DeviceId, full: BTreeMap<u16, i32>) {
        self.pads.entry(device).or_default().full = full;
    }

    /// An analog axis passed through to a virtual pad (scaled already): a stick, or a trigger
    /// whose value combines with full presses.
    pub fn axis(&mut self, device: DeviceId, code: u16, value: i32, out: &mut Vec<Output>) {
        self.pads
            .entry(device)
            .or_default()
            .analog
            .insert(code, value);
        self.pad_axes(device, out);
    }

    /// A virtual pad's analog axes back to rest (its real pad went away).
    pub fn clear_axes(&mut self, device: DeviceId, out: &mut Vec<Output>) {
        if let Some(p) = self.pads.get_mut(&device) {
            p.analog.clear();
            self.pad_axes(device, out);
        }
    }

    /// Writes the pad axes whose combined value changed.
    fn pad_axes(&mut self, device: DeviceId, out: &mut Vec<Output>) {
        let held = |c: u16| self.count.get(&(device, c)).is_some_and(|n| *n > 0);
        let dir = |minus: u16, plus: u16| i32::from(held(plus)) - i32::from(held(minus));
        // A virtual pad no real pad has driven yet has axes too: its d-pad and triggers can be
        // pressed by buttons.
        let p = self.pads.entry(device).or_default();
        // Every axis written before goes back to 0 when nothing holds it any more.
        let mut wanted: BTreeMap<u16, i32> = p.sent.keys().map(|c| (*c, 0)).collect();
        wanted.extend(p.analog.iter().map(|(c, v)| (*c, *v)));
        wanted.insert(ABS_HAT0X, dir(PAD_LEFT, PAD_RIGHT));
        wanted.insert(ABS_HAT0Y, dir(PAD_UP, PAD_DOWN));
        for (synth, axis) in [(PAD_LT, ABS_Z), (PAD_RT, ABS_RZ)] {
            let analog = p.analog.get(&axis).copied().unwrap_or(0);
            let full = if held(synth) {
                p.full.get(&axis).copied().unwrap_or(0)
            } else {
                0
            };
            wanted.insert(axis, analog.max(full));
        }
        let changed: Vec<(u16, i32)> = wanted
            .into_iter()
            .filter(|(c, v)| p.sent.get(c).copied().unwrap_or(0) != *v)
            .collect();
        for (code, value) in changed {
            if let Some(p) = self.pads.get_mut(&device) {
                p.sent.insert(code, value);
            }
            self.emit(device, EV_ABS, code, value, out);
        }
    }

    pub fn up(&mut self, device: DeviceId, code: u16, out: &mut Vec<Output>) {
        let Some(c) = self.count.get_mut(&(device, code)) else {
            return;
        };
        *c -= 1;
        if *c == 0 {
            self.count.remove(&(device, code));
            if is_pad_code(code) {
                self.pad_axes(device, out);
            } else {
                self.emit(device, EV_KEY, code, 0, out);
            }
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

    /// Relative pointer motion, in one report.
    pub fn motion(&mut self, device: DeviceId, dx: i32, dy: i32, out: &mut Vec<Output>) {
        if dx != 0 {
            self.emit(device, EV_REL, REL_X, dx, out);
        }
        if dy != 0 {
            self.emit(device, EV_REL, REL_Y, dy, out);
        }
    }

    /// An absolute pointer position. The kernel drops an axis value equal to the last one it
    /// passed, but the cursor may have moved since (the real mouse): the same position again is
    /// sent one pixel off first, in a report of its own.
    pub fn position(&mut self, device: DeviceId, x: i32, y: i32, out: &mut Vec<Output>) {
        if self.positions.get(&device) == Some(&(x, y)) {
            let nudge = if x > 0 { x - 1 } else { x + 1 };
            self.emit(device, EV_ABS, ABS_X, nudge, out);
            self.flush(out);
        }
        self.positions.insert(device, (x, y));
        self.emit(device, EV_ABS, ABS_X, x, out);
        self.emit(device, EV_ABS, ABS_Y, y, out);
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
            if !is_pad_code(code) {
                self.emit(device, EV_KEY, code, 0, out);
            }
        }
        // Pads: every axis back to rest, sticks included.
        let pads: Vec<DeviceId> = self
            .pads
            .keys()
            .copied()
            .filter(|d| only.is_none_or(|o| o == *d))
            .collect();
        for device in pads {
            if let Some(p) = self.pads.get_mut(&device) {
                p.analog.clear();
            }
            self.pad_axes(device, out);
        }
        self.flush(out);
    }

    /// Forgets a device that is gone, without writing to it.
    pub fn forget(&mut self, device: DeviceId) {
        self.count.retain(|(d, _), _| *d != device);
        self.dirty.remove(&device);
        self.pads.remove(&device);
        self.positions.remove(&device);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn abs(o: &[Output]) -> Vec<(u16, i32)> {
        o.iter()
            .filter_map(|o| match *o {
                Output::Emit {
                    ty: EV_ABS,
                    code,
                    value,
                    ..
                } => Some((code, value)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn d_pad_directions_are_counted_and_opposites_cancel() {
        let mut o = Outputs::default();
        o.set_pad(1, BTreeMap::from([(ABS_Z, 255), (ABS_RZ, 255)]));
        let mut out = Vec::new();
        o.down(1, PAD_LEFT, &mut out);
        assert_eq!(abs(&out), [(ABS_HAT0X, -1)]);
        out.clear();
        // Two sources hold left: one release keeps it.
        o.down(1, PAD_LEFT, &mut out);
        o.up(1, PAD_LEFT, &mut out);
        assert_eq!(abs(&out), []);
        // Right with left held: neutral.
        o.down(1, PAD_RIGHT, &mut out);
        assert_eq!(abs(&out), [(ABS_HAT0X, 0)]);
        out.clear();
        o.up(1, PAD_LEFT, &mut out);
        assert_eq!(abs(&out), [(ABS_HAT0X, 1)]);
    }

    #[test]
    fn a_trigger_sends_the_highest_of_its_analog_value_and_full_presses() {
        let mut o = Outputs::default();
        o.set_pad(1, BTreeMap::from([(ABS_Z, 255), (ABS_RZ, 255)]));
        let mut out = Vec::new();
        o.axis(1, ABS_Z, 100, &mut out);
        assert_eq!(abs(&out), [(ABS_Z, 100)]);
        out.clear();
        o.down(1, PAD_LT, &mut out);
        assert_eq!(abs(&out), [(ABS_Z, 255)]);
        out.clear();
        o.axis(1, ABS_Z, 200, &mut out);
        assert_eq!(abs(&out), []);
        o.up(1, PAD_LT, &mut out);
        assert_eq!(abs(&out), [(ABS_Z, 200)]);
        out.clear();
        // A full release puts every axis back to rest.
        o.axis(1, 0x00, -5000, &mut out);
        out.clear();
        o.release_all(None, &mut out);
        let mut a = abs(&out);
        a.sort();
        assert_eq!(a, [(0x00, 0), (ABS_Z, 0)]);
    }
}
