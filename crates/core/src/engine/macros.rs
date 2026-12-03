//! A macro's steps as timed operations (`SPEC.md` §5.1 Macros, §5.2 Macros).
//!
//! Each step starts when the previous one's hold time and "then wait" delay are over. Random
//! delays are drawn for every step on every run. Key and mouse-button steps go to the virtual
//! device of the device whose input started the macro, controller steps to its pad target (the
//! pad's own virtual pad, or Controller 1 for a keyboard or mouse), mouse moves to the macro
//! pointers (`SPEC.md` §5.2 Virtual devices).

use std::collections::VecDeque;
use std::time::Duration;

use ic_model::macros::{DelayMode, Macro, StepAction};

use super::act::{Op, STEP, ms};
use super::rng::Rng;
use super::{ABS_POINTER, Bounds, DeviceId, MACRO_POINTER, Refusal, pad_code};

/// A loop lasts at least 40 ms, its steps and the pause between loops included (`SPEC.md` §5.2
/// Macros).
pub const MIN_LOOP: Duration = Duration::from_millis(40);

/// The times of one scheduled pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pass {
    /// When the last step ends (its hold time included, its delay not): a run played once
    /// releases what it still holds then.
    pub steps_end: Duration,
    /// The whole pass, every delay included: a loop's length before its pause.
    pub length: Duration,
}

/// Schedules one pass of the macro's steps from `start`.
pub fn schedule(
    m: &Macro,
    start: Duration,
    device: DeviceId,
    pad: Option<DeviceId>,
    rng: &mut Rng,
    script: &mut VecDeque<(Duration, Op)>,
) -> Pass {
    let mut t = start;
    let mut steps_end = start;
    let pad_op = |b: &ic_model::mapping::PadButton, down: bool| {
        let (p, c) = (pad?, pad_code(b.code, b.sign)?);
        Some(if down { Op::Down(p, c) } else { Op::Up(p, c) })
    };
    for step in &m.steps {
        let mut push = |at: Duration, op: Option<Op>| {
            if let Some(op) = op {
                script.push_back((at, op));
            }
        };
        let end = match &step.action {
            StepAction::KeyDown(k) | StepAction::MouseDown(k) => {
                push(t, Some(Op::Down(device, k.code)));
                t
            }
            StepAction::KeyUp(k) | StepAction::MouseUp(k) => {
                push(t, Some(Op::Up(device, k.code)));
                t
            }
            StepAction::KeyTap { key, hold_ms } => {
                push(t, Some(Op::Down(device, key.code)));
                push(t + ms(*hold_ms), Some(Op::Up(device, key.code)));
                t + ms(*hold_ms)
            }
            StepAction::Click {
                button,
                hold_ms,
                position,
            } => {
                // The pointer moves first, in a report of its own, so the click lands there.
                let at = match position {
                    Some((x, y)) => {
                        push(t, Some(Op::MoveTo(ABS_POINTER, *x, *y)));
                        t + STEP
                    }
                    None => t,
                };
                push(at, Some(Op::Down(device, button.code)));
                push(at + ms(*hold_ms), Some(Op::Up(device, button.code)));
                at + ms(*hold_ms)
            }
            // Without a pad target (no Controller 1), a controller step sends nothing but keeps
            // its time.
            StepAction::ControllerDown(b) => {
                push(t, pad_op(b, true));
                t
            }
            StepAction::ControllerUp(b) => {
                push(t, pad_op(b, false));
                t
            }
            StepAction::ControllerPress { button, hold_ms } => {
                push(t, pad_op(button, true));
                push(t + ms(*hold_ms), pad_op(button, false));
                t + ms(*hold_ms)
            }
            // One notch per report, 5 ms apart, as a notched wheel sends them.
            StepAction::Wheel { direction, notches } => {
                let mut at = t;
                for i in 0..(*notches).max(1) {
                    at = t + STEP * i;
                    push(at, Some(Op::Notch(device, *direction)));
                }
                at
            }
            StepAction::Move { dx, dy } => {
                push(t, Some(Op::Move(MACRO_POINTER, *dx, *dy)));
                t
            }
            StepAction::MoveTo { x, y } => {
                push(t, Some(Op::MoveTo(ABS_POINTER, *x, *y)));
                t
            }
            StepAction::Delay => t,
        };
        let delay = match m.delay_mode {
            DelayMode::PerStep => step.delay,
            DelayMode::SameForAll => m.same_delay.unwrap_or(step.delay),
        };
        steps_end = end;
        t = end + ms(rng.draw(delay));
    }
    Pass {
        steps_end,
        length: t - start,
    }
}

/// Why the macro can't run on this screen layout, if it can't: it has absolute positions and
/// the layout is unknown, or one of them is outside it (`SPEC.md` §5.2 Macros).
pub fn refusal(m: &Macro, layout: Option<Bounds>) -> Option<Refusal> {
    let mut positions = m
        .steps
        .iter()
        .filter_map(|s| match s.action {
            StepAction::MoveTo { x, y } => Some((x, y)),
            StepAction::Click { position, .. } => position,
            _ => None,
        })
        .peekable();
    positions.peek()?;
    let Some(bounds) = layout else {
        return Some(Refusal::NoLayout);
    };
    positions
        .any(|(x, y)| !bounds.contains(x, y))
        .then_some(Refusal::OutsideLayout)
}

/// What a macro needs besides the device's own virtual device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// Relative moves: the macro pointer.
    pub motion: bool,
    /// Absolute positions: the absolute pointer.
    pub position: bool,
    /// Keys, mouse buttons or the wheel: a pad's companion.
    pub keys: bool,
    /// Controller steps: a virtual pad (Controller 1 for a keyboard or mouse).
    pub pad: bool,
}

pub fn needs(m: &Macro) -> Needs {
    let mut n = Needs::default();
    for s in &m.steps {
        match s.action {
            StepAction::Move { .. } => n.motion = true,
            StepAction::MoveTo { .. } => n.position = true,
            StepAction::Click { position, .. } => {
                n.keys = true;
                n.position |= position.is_some();
            }
            StepAction::KeyDown(_)
            | StepAction::KeyUp(_)
            | StepAction::KeyTap { .. }
            | StepAction::MouseDown(_)
            | StepAction::MouseUp(_)
            | StepAction::Wheel { .. } => n.keys = true,
            StepAction::ControllerDown(_)
            | StepAction::ControllerUp(_)
            | StepAction::ControllerPress { .. } => n.pad = true,
            StepAction::Delay => {}
        }
    }
    n
}
