//! Activations: what one press of one input started, and the outputs it holds
//! (`SPEC.md` §5.2 Behaviours, Keys and keyboard layout).
//!
//! Each activation runs a small script of timed operations, every time an absolute deadline
//! (ADR 0016): a shortcut's presses and releases 5 ms apart, a turbo's cycles from its start time,
//! a wheel step's 30 ms tap.

use std::collections::VecDeque;
use std::time::Duration;

use super::outputs::Outputs;
use super::rng::Rng;
use super::{DeviceId, InputKey, Millis, NodeId, Out, Output, WheelDirection};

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Down(u16),
    Up(u16),
    Notch(WheelDirection),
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
    /// Codes held now, in press order.
    held: Vec<u16>,
    script: VecDeque<(Duration, Op)>,
    /// No more cycles: done once the script has run.
    ending: bool,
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
        };
        match (kind, a.out.clone()) {
            (Kind::Repeat, _) => {} // its first cycle is scheduled by `cycle`, at once
            (Kind::Tap, Out::Keys(keys)) => {
                let last = a.press(keys.clone(), now);
                a.release(keys.clone(), last + TAP_HOLD);
                a.ending = true;
            }
            (_, Out::Keys(keys)) => {
                a.press(keys.clone(), now);
            }
            (_, Out::Wheel(dir)) => {
                a.script.push_back((now, Op::Notch(dir)));
                a.ending = true;
            }
            (_, Out::Nothing | Out::Switch(_) | Out::DpiHold(_) | Out::Pad(..)) => a.ending = true,
        }
        a
    }

    /// Schedules downs from `at`, `STEP` apart; returns the last one's time.
    fn press(&mut self, keys: Vec<u16>, at: Duration) -> Duration {
        let mut t = at;
        for (i, k) in keys.into_iter().enumerate() {
            t = at + STEP * i as u32;
            self.script.push_back((t, Op::Down(k)));
        }
        t
    }

    /// Schedules ups in reverse order from `at`, `STEP` apart; returns the last one's time.
    fn release(&mut self, keys: Vec<u16>, at: Duration) -> Duration {
        let mut t = at;
        for (i, k) in keys.into_iter().rev().enumerate() {
            t = at + STEP * i as u32;
            self.script.push_back((t, Op::Up(k)));
        }
        t
    }

    /// When the script ends (the last scheduled operation), if anything is scheduled.
    pub fn script_end(&self) -> Option<Duration> {
        self.script.back().map(|(t, _)| *t)
    }

    pub fn deadline(&self) -> Option<Duration> {
        let op = self.script.front().map(|(t, _)| *t);
        let cycle = (self.kind == Kind::Repeat && !self.ending && self.script.is_empty())
            .then_some(self.next);
        op.into_iter().chain(cycle).min()
    }

    pub fn done(&self) -> bool {
        self.ending && self.script.is_empty() && self.held.is_empty()
    }

    /// Repeat: schedules the cycle that starts at `next`, if it is due. A cycle presses at its
    /// start and releases at half its period; the next starts one period later, drawn again for
    /// a random interval (`SPEC.md` §5.2 Behaviours). Cycles whose release time a late wake-up
    /// already missed are skipped rather than played in a burst of zero-length presses.
    pub fn cycle(&mut self, now: Duration, rng: &mut Rng) {
        if self.kind != Kind::Repeat || self.ending || !self.script.is_empty() || self.next > now {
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
            Out::Wheel(dir) => self.script.push_back((start, Op::Notch(dir))),
            Out::Nothing | Out::Switch(_) | Out::DpiHold(_) | Out::Pad(..) => {}
        }
        self.next = start + period;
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
            Op::Down(k) => {
                outputs.down(self.device, k, out);
                self.held.push(k);
            }
            Op::Up(k) => {
                if let Some(i) = self.held.iter().rposition(|h| *h == k) {
                    self.held.remove(i);
                    outputs.up(self.device, k, out);
                }
            }
            Op::Notch(dir) => outputs.notch(self.device, dir, out),
        }
    }

    /// The input was released (Normal, Turbo) or pressed again (Toggle, Toggle-turbo).
    /// A hold finishes pressing, then releases in reverse order, 5 ms apart. A repeat stops at
    /// once: its pending cycle is dropped and what it holds is released (`SPEC.md` §5.2).
    pub fn stop(&mut self, now: Duration) {
        if self.ending {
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
                let held = self.held.clone();
                self.release(held, now);
            }
            Kind::Tap => {}
        }
    }

    /// A source that stops (switch, unplug, mapping change, pause): everything it holds is
    /// released at once, nothing more is sent.
    pub fn cancel(&mut self, outputs: &mut Outputs, out: &mut Vec<Output>) {
        self.script.clear();
        self.ending = true;
        for k in std::mem::take(&mut self.held).into_iter().rev() {
            outputs.up(self.device, k, out);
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
