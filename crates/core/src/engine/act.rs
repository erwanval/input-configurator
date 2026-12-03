//! Activations: what one press of one input started, and the outputs it holds
//! (`SPEC.md` §5.2 Behaviours, Keys and keyboard layout).
//!
//! Each activation runs a small script of timed operations, every time an absolute deadline
//! (ADR 0016): a shortcut's presses and releases 5 ms apart, a turbo's cycles from its start time,
//! a wheel step's 30 ms tap, a macro's steps (`SPEC.md` §5.2 Macros).

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use ic_model::macros::Macro;

use super::macros::{self, MIN_LOOP};
use super::outputs::Outputs;
use super::rng::Rng;
use super::{Bounds, DeviceId, InputKey, Millis, NodeId, Out, Output, Refusal, WheelDirection};

/// The gap between a shortcut's presses, and between its releases.
pub const STEP: Duration = Duration::from_millis(5);
/// How long a tap is held (a wheel step mapped to a key).
pub const TAP_HOLD: Duration = Duration::from_millis(30);

/// The shortest period the engine accepts.
const MIN_PERIOD: Duration = Duration::from_millis(2);

pub type ActId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Normal: held until the input is released.
    Hold,
    /// Toggle: held until the input is pressed again.
    Toggle,
    /// Turbo (until released) or Toggle-turbo (until pressed again).
    Repeat,
    /// A wheel step's tap: ends by itself.
    Tap,
    /// A macro: played once to its end (Normal), or looped until stopped (Turbo,
    /// Toggle-turbo).
    Macro { looping: bool },
}

/// One timed operation, on a virtual device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Down(DeviceId, u16),
    Up(DeviceId, u16),
    Notch(DeviceId, WheelDirection),
    /// Relative pointer motion.
    Move(DeviceId, i32, i32),
    /// An absolute pointer position.
    MoveTo(DeviceId, i32, i32),
    /// Everything the activation still holds is released (a macro's end of run).
    ReleaseAll,
}

/// What a macro activation plays: its macro's id (looked up at each run and loop, so a saved
/// macro applies from the next one) and where its controller steps go.
#[derive(Clone, Debug)]
struct MacroRun {
    id: String,
    pad: Option<DeviceId>,
}

#[derive(Debug)]
pub struct Act {
    pub device: DeviceId,
    pub origin: (NodeId, InputKey),
    pub kind: Kind,
    out: Out,
    /// Repeat only: the interval, and when the next cycle starts.
    period: Millis,
    next: Duration,
    /// Codes held now, with their device, in press order.
    held: Vec<(DeviceId, u16)>,
    script: VecDeque<(Duration, Op)>,
    /// No more cycles: done once the script has run.
    ending: bool,
    run: Option<MacroRun>,
    /// A macro that couldn't start its run: the engine reports it.
    pub refused: Option<(String, Refusal)>,
}

impl Act {
    pub fn start(
        device: DeviceId,
        origin: (NodeId, InputKey),
        kind: Kind,
        out: Out,
        period: Millis,
        now: Duration,
    ) -> Act {
        let mut a = Act {
            device,
            origin,
            kind,
            out,
            period,
            next: now,
            held: Vec::new(),
            script: VecDeque::new(),
            ending: false,
            run: None,
            refused: None,
        };
        match (kind, a.out.clone()) {
            // Its first cycle or run is scheduled by `cycle`, at once.
            (Kind::Repeat, _) => {}
            (Kind::Macro { .. }, Out::Macro { id, pad }) => a.run = Some(MacroRun { id, pad }),
            (Kind::Macro { .. }, _) => a.ending = true,
            (Kind::Tap, Out::Keys(keys)) => {
                let last = a.press(keys.clone(), now);
                a.release(keys.clone(), last + TAP_HOLD);
                a.ending = true;
            }
            (_, Out::Keys(keys)) => {
                a.press(keys.clone(), now);
            }
            (_, Out::Wheel(dir)) => {
                a.script.push_back((now, Op::Notch(device, dir)));
                a.ending = true;
            }
            (
                _,
                Out::Nothing | Out::Switch(_) | Out::DpiHold(_) | Out::Pad(..) | Out::Macro { .. },
            ) => a.ending = true,
        }
        a
    }

    /// Schedules downs from `at`, `STEP` apart; returns the last one's time.
    fn press(&mut self, keys: Vec<u16>, at: Duration) -> Duration {
        let mut t = at;
        for (i, k) in keys.into_iter().enumerate() {
            t = at + STEP * i as u32;
            self.script.push_back((t, Op::Down(self.device, k)));
        }
        t
    }

    /// Schedules ups in reverse order from `at`, `STEP` apart; returns the last one's time.
    fn release(&mut self, keys: Vec<u16>, at: Duration) -> Duration {
        let mut t = at;
        for (i, k) in keys.into_iter().rev().enumerate() {
            t = at + STEP * i as u32;
            self.script.push_back((t, Op::Up(self.device, k)));
        }
        t
    }

    /// When the script ends (the last scheduled operation), if anything is scheduled.
    pub fn script_end(&self) -> Option<Duration> {
        self.script.back().map(|(t, _)| *t)
    }

    pub fn deadline(&self) -> Option<Duration> {
        let op = self.script.front().map(|(t, _)| *t);
        let cycles = matches!(self.kind, Kind::Repeat | Kind::Macro { .. });
        let cycle = (cycles && !self.ending && self.script.is_empty()).then_some(self.next);
        op.into_iter().chain(cycle).min()
    }

    pub fn done(&self) -> bool {
        self.ending && self.script.is_empty() && self.held.is_empty()
    }

    /// Repeat: schedules the cycle that starts at `next`, if it is due. A cycle presses at its
    /// start and releases at half its period; the next starts one period later, drawn again for
    /// a random interval (`SPEC.md` §5.2 Behaviours). Cycles whose release time a late wake-up
    /// already missed are skipped rather than played in a burst of zero-length presses.
    pub fn cycle(
        &mut self,
        now: Duration,
        rng: &mut Rng,
        macros: &BTreeMap<String, Arc<Macro>>,
        layout: Option<Bounds>,
    ) {
        if self.ending || !self.script.is_empty() || self.next > now {
            return;
        }
        if let Kind::Macro { looping } = self.kind {
            self.macro_run(looping, rng, macros, layout);
            return;
        }
        if self.kind != Kind::Repeat {
            return;
        }
        // The model never gives less than 40 ms; a shorter period must still never spin.
        let mut draw = || ms(rng.draw(self.period)).max(MIN_PERIOD);
        let mut period = draw();
        while self.next + period / 2 <= now {
            self.next += period;
            period = draw();
        }
        let start = self.next;
        match self.out.clone() {
            Out::Keys(keys) => {
                self.press(keys.clone(), start);
                self.release(keys, start + period / 2);
            }
            Out::Wheel(dir) => self.script.push_back((start, Op::Notch(self.device, dir))),
            Out::Nothing | Out::Switch(_) | Out::DpiHold(_) | Out::Pad(..) | Out::Macro { .. } => {}
        }
        self.next = start + period;
    }

    /// A macro: schedules its next run or loop, from the version saved now (`SPEC.md` §5.2
    /// Macros). Played once, it ends with the release of what it still holds. Looping, the
    /// next loop starts after the steps, their delays and the pause between loops, and no
    /// sooner than 40 ms after this one; what it holds stays held across loops.
    ///
    /// A run or loop whose absolute positions can't be played (no screen layout, or a position
    /// outside it) doesn't start, and ends the activation (`SPEC.md` §5.2 Macros).
    fn macro_run(
        &mut self,
        looping: bool,
        rng: &mut Rng,
        macros: &BTreeMap<String, Arc<Macro>>,
        layout: Option<Bounds>,
    ) {
        let Some(run) = &self.run else {
            self.ending = true;
            return;
        };
        let Some(m) = macros.get(&run.id) else {
            // Gone: its mapping changes too, which stops the activation; until then, nothing.
            self.ending = true;
            self.script.push_back((self.next, Op::ReleaseAll));
            return;
        };
        if let Some(reason) = macros::refusal(m, layout) {
            self.refused = Some((run.id.clone(), reason));
            self.ending = true;
            self.script.push_back((self.next, Op::ReleaseAll));
            return;
        }
        let start = self.next;
        let pass = macros::schedule(m, start, self.device, run.pad, rng, &mut self.script);
        if looping {
            let pause = ms(rng.draw(self.period));
            self.next = start + (pass.length + pause).max(MIN_LOOP);
        } else {
            self.ending = true;
            self.script.push_back((pass.steps_end, Op::ReleaseAll));
        }
    }

    /// The time of the next due operation, if one is due at `now`.
    pub fn due(&self, now: Duration) -> Option<Duration> {
        self.script.front().map(|(t, _)| *t).filter(|t| *t <= now)
    }

    /// Runs the next operation.
    pub fn step(&mut self, outputs: &mut Outputs, out: &mut Vec<Output>) {
        let Some((_, op)) = self.script.pop_front() else {
            return;
        };
        match op {
            Op::Down(d, k) => {
                outputs.down(d, k, out);
                self.held.push((d, k));
            }
            // A release of something it doesn't hold does nothing (an unsafe macro's key up
            // before its key down).
            Op::Up(d, k) => {
                if let Some(i) = self.held.iter().rposition(|h| *h == (d, k)) {
                    self.held.remove(i);
                    outputs.up(d, k, out);
                }
            }
            Op::Notch(d, dir) => outputs.notch(d, dir, out),
            Op::Move(d, dx, dy) => outputs.motion(d, dx, dy, out),
            Op::MoveTo(d, x, y) => outputs.position(d, x, y, out),
            Op::ReleaseAll => {
                for (d, k) in std::mem::take(&mut self.held).into_iter().rev() {
                    outputs.up(d, k, out);
                }
            }
        }
    }

    /// The input was released (Normal, Turbo) or pressed again (Toggle, Toggle-turbo).
    /// A hold finishes pressing, then releases in reverse order, 5 ms apart. A repeat stops at
    /// once: its pending cycle is dropped and what it holds is released (`SPEC.md` §5.2).
    /// A macro played once isn't stopped by its input: it plays to its end (`SPEC.md` §5.2
    /// Macros); a looping one stops at once, releasing everything it holds.
    pub fn stop(&mut self, now: Duration) {
        if self.ending || self.kind == (Kind::Macro { looping: false }) {
            return;
        }
        self.ending = true;
        match self.kind {
            Kind::Hold | Kind::Toggle => {
                if let Out::Keys(keys) = self.out.clone() {
                    let at = self.script_end().map_or(now, |t| (t + STEP).max(now));
                    self.release(keys, at);
                }
            }
            Kind::Repeat => {
                self.script.clear();
                let held: Vec<u16> = self.held.iter().map(|(_, k)| *k).collect();
                self.release(held, now);
            }
            Kind::Macro { .. } => {
                self.script.clear();
                self.script.push_back((now, Op::ReleaseAll));
            }
            Kind::Tap => {}
        }
    }

    /// A source that stops (switch, unplug, mapping change, pause): everything it holds is
    /// released at once, nothing more is sent.
    pub fn cancel(&mut self, outputs: &mut Outputs, out: &mut Vec<Output>) {
        self.script.clear();
        self.ending = true;
        for (d, k) in std::mem::take(&mut self.held).into_iter().rev() {
            outputs.up(d, k, out);
        }
    }

    /// A new interval for a running repeat: it applies from the next cycle.
    pub fn set_period(&mut self, period: Millis) {
        self.period = period;
    }
}

pub fn ms(v: u32) -> Duration {
    Duration::from_millis(u64::from(v))
}
