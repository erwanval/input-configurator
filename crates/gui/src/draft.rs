//! The macro editor's draft (SPEC §5.1 Macros): a macro edited apart from its file until *Save*,
//! with its own Undo / Redo, the selected steps, and the operations on them (pair completion,
//! moves that keep a *key up* after its *key down*, copy and paste). Pure: the GUI shows it and
//! sends the saved macro as one batch (ADR 0022).

use std::collections::{BTreeMap, BTreeSet};

use ic_codes::Code;
use ic_model::macros::{DEFAULT_HOLD_MS, DelayMode, MAX_DELAY_MS, Macro, Step, StepAction};
use ic_model::mapping::{PadButton, WheelDirection};
use ic_model::millis::Millis;

/// The draft's own history keeps the last 100 changes, like the app's (SPEC §5.2).
const HISTORY: usize = 100;
/// "then wait" for a step added by hand, and the *Same for all* delay to start from.
pub const DEFAULT_DELAY_MS: u32 = 50;
/// What a move that would put a *key up* before its *key down* says.
pub const BLOCKED: &str =
    "Blocked: a key up can’t come before its key down. Turn on “Allow unsafe macro” to allow it.";

/// Which half of a pair a step is, and what pairs it: the key, mouse button or pad button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Half {
    Key(Code),
    Mouse(Code),
    Pad(PadButton),
}

fn half(a: &StepAction) -> Option<(Half, bool)> {
    match a {
        StepAction::KeyDown(c) => Some((Half::Key(*c), true)),
        StepAction::KeyUp(c) => Some((Half::Key(*c), false)),
        StepAction::MouseDown(c) => Some((Half::Mouse(*c), true)),
        StepAction::MouseUp(c) => Some((Half::Mouse(*c), false)),
        StepAction::ControllerDown(b) => Some((Half::Pad(*b), true)),
        StepAction::ControllerUp(b) => Some((Half::Pad(*b), false)),
        _ => None,
    }
}

/// The down/up pairs of a step list (SPEC §5.1 Macros: "Down/up pairs are visibly linked").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pairs {
    /// (down, up, lane): lanes keep overlapping pairs' lines apart in the margin.
    pub pairs: Vec<(usize, usize, usize)>,
    /// Halves without a partner: an incomplete pair.
    pub unpaired: BTreeSet<usize>,
    pub partner: BTreeMap<usize, usize>,
}

impl Pairs {
    pub fn lanes(&self) -> usize {
        self.pairs.iter().map(|p| p.2 + 1).max().unwrap_or(0)
    }
}

/// Each *up* pairs with the oldest open *down* of the same key or button.
pub fn pairs(steps: &[Step]) -> Pairs {
    let mut open: BTreeMap<Half, Vec<usize>> = BTreeMap::new();
    let mut found = Vec::new();
    let mut unpaired = BTreeSet::new();
    for (i, s) in steps.iter().enumerate() {
        let Some((h, down)) = half(&s.action) else {
            continue;
        };
        if down {
            open.entry(h).or_default().push(i);
        } else {
            match open.get_mut(&h).filter(|q| !q.is_empty()) {
                Some(q) => found.push((q.remove(0), i)),
                None => {
                    unpaired.insert(i);
                }
            }
        }
    }
    unpaired.extend(open.into_values().flatten());
    found.sort_unstable();
    let mut placed: Vec<(usize, usize, usize)> = Vec::new();
    for (a, b) in found {
        let lane = (0..)
            .find(|l| {
                !placed
                    .iter()
                    .any(|&(x, y, pl)| pl == *l && !(y < a || x > b))
            })
            .unwrap_or(0);
        placed.push((a, b, lane));
    }
    let mut partner = BTreeMap::new();
    for &(a, b, _) in &placed {
        partner.insert(a, b);
        partner.insert(b, a);
    }
    Pairs {
        pairs: placed,
        unpaired,
        partner,
    }
}

/// How a step is drawn: 0 keys, 1 mouse, 2 controller, 3 wait.
pub fn category(a: &StepAction) -> i32 {
    match a {
        StepAction::KeyDown(_) | StepAction::KeyUp(_) | StepAction::KeyTap { .. } => 0,
        StepAction::MouseDown(_)
        | StepAction::MouseUp(_)
        | StepAction::Click { .. }
        | StepAction::Wheel { .. }
        | StepAction::Move { .. }
        | StepAction::MoveTo { .. } => 1,
        StepAction::ControllerDown(_)
        | StepAction::ControllerUp(_)
        | StepAction::ControllerPress { .. } => 2,
        StepAction::Delay => 3,
    }
}

/// A step's hold time, for taps, clicks and presses.
pub fn hold(a: &StepAction) -> Option<u32> {
    match a {
        StepAction::KeyTap { hold_ms, .. }
        | StepAction::Click { hold_ms, .. }
        | StepAction::ControllerPress { hold_ms, .. } => Some(*hold_ms),
        _ => None,
    }
}

/// The step types of the inline editor, in its order (mockup v4 `STEP_TYPES`).
pub const STEP_TYPES: [&str; 13] = [
    "Tap key",
    "Press key (hold)",
    "Release key",
    "Click button",
    "Press button (hold)",
    "Release button",
    "Scroll wheel",
    "Move mouse by",
    "Move cursor to position",
    "Press controller button",
    "Hold controller button",
    "Release controller button",
    "Wait",
];

pub fn type_index(a: &StepAction) -> usize {
    match a {
        StepAction::KeyTap { .. } => 0,
        StepAction::KeyDown(_) => 1,
        StepAction::KeyUp(_) => 2,
        StepAction::Click { .. } => 3,
        StepAction::MouseDown(_) => 4,
        StepAction::MouseUp(_) => 5,
        StepAction::Wheel { .. } => 6,
        StepAction::Move { .. } => 7,
        StepAction::MoveTo { .. } => 8,
        StepAction::ControllerPress { .. } => 9,
        StepAction::ControllerDown(_) => 10,
        StepAction::ControllerUp(_) => 11,
        StepAction::Delay => 12,
    }
}

fn code(name: &str) -> Code {
    Code::from_name(name).expect("a known code")
}

fn pad(name: &str) -> PadButton {
    PadButton::parse(name).expect("a known pad button")
}

/// The step of type `index` (in [`STEP_TYPES`]), keeping what `from` has that still fits: the
/// key, mouse button or pad button, the hold time, the position.
pub fn with_type(from: &StepAction, index: usize) -> StepAction {
    let key = match from {
        StepAction::KeyDown(c) | StepAction::KeyUp(c) | StepAction::KeyTap { key: c, .. } => *c,
        _ => code("KEY_A"),
    };
    let button = match from {
        StepAction::MouseDown(c) | StepAction::MouseUp(c) | StepAction::Click { button: c, .. } => {
            *c
        }
        _ => code("BTN_LEFT"),
    };
    let pad_button = match from {
        StepAction::ControllerDown(b)
        | StepAction::ControllerUp(b)
        | StepAction::ControllerPress { button: b, .. } => *b,
        _ => pad("BTN_SOUTH"),
    };
    let hold_ms = hold(from).unwrap_or(DEFAULT_HOLD_MS);
    match index {
        0 => StepAction::KeyTap { key, hold_ms },
        1 => StepAction::KeyDown(key),
        2 => StepAction::KeyUp(key),
        3 => StepAction::Click {
            button,
            hold_ms,
            position: match from {
                StepAction::MoveTo { x, y } => Some((*x, *y)),
                StepAction::Click { position, .. } => *position,
                _ => None,
            },
        },
        4 => StepAction::MouseDown(button),
        5 => StepAction::MouseUp(button),
        6 => StepAction::Wheel {
            direction: WheelDirection::Down,
            notches: 1,
        },
        7 => StepAction::Move { dx: 50, dy: 0 },
        8 => match from {
            StepAction::Click {
                position: Some((x, y)),
                ..
            } => StepAction::MoveTo { x: *x, y: *y },
            _ => StepAction::MoveTo { x: 960, y: 540 },
        },
        9 => StepAction::ControllerPress {
            button: pad_button,
            hold_ms,
        },
        10 => StepAction::ControllerDown(pad_button),
        11 => StepAction::ControllerUp(pad_button),
        _ => StepAction::Delay,
    }
}

/// The step the add bar creates: 0 key, 1 mouse button, 2 controller button, 3 wheel, 4 move by,
/// 5 move to position, 6 wait (mockup v4 add bar).
pub fn new_step(kind: usize, delay: Millis) -> Step {
    let index = [0, 3, 9, 6, 7, 8, 12].get(kind).copied().unwrap_or(12);
    let mut action = with_type(&StepAction::Delay, index);
    if index == 12 {
        // A wait added by hand waits something: its delay is the wait.
        return Step {
            action,
            delay: Millis::Fixed(100),
        };
    }
    if let StepAction::Click { position, .. } = &mut action {
        *position = None;
    }
    Step { action, delay }
}

/// How long a step lasts on the timeline, in ms: its delay (a range counts its middle), hold time
/// and the 5 ms before a click at a position (SPEC §5.2 Macros).
pub fn duration(m: &Macro, s: &Step) -> u32 {
    let d = effective_delay(m, s);
    let wait = (d.min() + d.max()) / 2;
    let extra = match &s.action {
        StepAction::Click {
            position: Some(_), ..
        } => 5,
        StepAction::Wheel { notches, .. } => notches.saturating_sub(1) * 5,
        _ => 0,
    };
    wait + hold(&s.action).unwrap_or(0) + extra
}

/// The delay after a step, as the macro runs it (*Same for all* replaces each step's own).
pub fn effective_delay(m: &Macro, s: &Step) -> Millis {
    match m.delay_mode {
        DelayMode::PerStep => s.delay,
        DelayMode::SameForAll => m.same_delay.unwrap_or(Millis::Fixed(DEFAULT_DELAY_MS)),
    }
}

/// A delay typed in a field: `a`, or `a`–`b` for a range, each 0 to 60 s, in order.
pub fn delay_value(min: u32, max: Option<u32>) -> Millis {
    let c = |v: u32| v.min(MAX_DELAY_MS);
    match max {
        None => Millis::Fixed(c(min)),
        Some(b) => Millis::Range(c(min.min(b)), c(min.max(b))),
    }
}

/// One macro being edited.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    /// The macro's id: its file is `macros/<id>.toml`.
    pub id: String,
    /// The saved macro this draft started from; `None`: a new macro with no file yet (*Record a
    /// new macro for this button*, SPEC §5.1 Macros).
    pub saved: Option<Macro>,
    pub current: Macro,
    undo: Vec<Macro>,
    redo: Vec<Macro>,
    /// The selected steps, in order.
    pub sel: Vec<usize>,
    /// The last clicked step: where a Shift+click range starts.
    anchor: Option<usize>,
}

impl Draft {
    pub fn open(id: &str, saved: Option<Macro>, new_name: &str) -> Draft {
        let current = saved.clone().unwrap_or_else(|| Macro::new(new_name));
        Draft {
            id: id.to_owned(),
            saved,
            current,
            undo: Vec::new(),
            redo: Vec::new(),
            sel: Vec::new(),
            anchor: None,
        }
    }

    /// It has unsaved changes. A new macro always has: it has no file yet.
    pub fn dirty(&self) -> bool {
        self.saved.as_ref() != Some(&self.current)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// One step of the draft's history: `f` on the macro, kept only if it changed something.
    pub fn change(&mut self, f: impl FnOnce(&mut Macro)) -> bool {
        let before = self.current.clone();
        f(&mut self.current);
        if self.current == before {
            return false;
        }
        self.undo.push(before);
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.sel.retain(|&i| i < self.current.steps.len());
        true
    }

    pub fn undo(&mut self) -> bool {
        let Some(m) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.current, m));
        self.sel.clear();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(m) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.current, m));
        self.sel.clear();
        true
    }

    /// *Discard*: back to the saved macro, with an empty history.
    pub fn discard(&mut self) {
        if let Some(m) = &self.saved {
            self.current = m.clone();
        }
        self.undo.clear();
        self.redo.clear();
        self.sel.clear();
    }

    /// The draft was saved as `m`: it is the new starting point, and the history is kept.
    pub fn saved_as(&mut self, m: Macro) {
        self.saved = Some(m);
    }

    /// A click on step `i` (SPEC §5.1 Macros, Multi-select): alone it selects that step (or
    /// clears it when it was the only one); Ctrl adds or removes it; Shift selects the range from
    /// the last clicked step; Ctrl+Shift adds that range.
    pub fn click(&mut self, i: usize, ctrl: bool, shift: bool) {
        if i >= self.current.steps.len() {
            return;
        }
        let anchor = self
            .anchor
            .filter(|&a| a < self.current.steps.len())
            .or_else(|| self.sel.last().copied());
        if shift && let Some(a) = anchor {
            let range = a.min(i)..=a.max(i);
            if ctrl {
                self.sel.extend(range);
            } else {
                self.sel = range.collect();
            }
        } else if ctrl {
            match self.sel.iter().position(|&x| x == i) {
                Some(at) => {
                    self.sel.remove(at);
                }
                None => self.sel.push(i),
            }
            self.anchor = Some(i);
        } else {
            self.sel = if self.sel == [i] { Vec::new() } else { vec![i] };
            self.anchor = Some(i);
        }
        self.sel.sort_unstable();
        self.sel.dedup();
    }

    /// Ctrl+A.
    pub fn select_all(&mut self) {
        self.sel = (0..self.current.steps.len()).collect();
    }

    /// The box drawn on the timeline selected these steps; with Ctrl they are added.
    pub fn select_box(&mut self, steps: impl IntoIterator<Item = usize>, ctrl: bool) {
        if !ctrl {
            self.sel.clear();
        }
        let n = self.current.steps.len();
        self.sel.extend(steps.into_iter().filter(|&i| i < n));
        self.sel.sort_unstable();
        self.sel.dedup();
    }

    /// The selection with the partner of each selected half (SPEC §5.1 Macros: "Complete pairs
    /// by default"), unless the macro allows unsafe pairs.
    pub fn with_partners(&self) -> Vec<usize> {
        let mut out: BTreeSet<usize> = self.sel.iter().copied().collect();
        if !self.current.allow_unsafe {
            let p = pairs(&self.current.steps);
            for i in &self.sel {
                if let Some(o) = p.partner.get(i) {
                    out.insert(*o);
                }
            }
        }
        out.into_iter().collect()
    }

    /// Where new steps go: after the last selected step, or at the end.
    fn insert_at(&self) -> usize {
        self.sel.last().map_or(self.current.steps.len(), |&i| i + 1)
    }

    /// Inserts steps (recorded, pasted, added) where new steps go, and selects them.
    pub fn insert(&mut self, steps: Vec<Step>) -> bool {
        if steps.is_empty() {
            return false;
        }
        let at = self.insert_at();
        let n = steps.len();
        self.change(|m| {
            m.steps.splice(at..at, steps);
        });
        self.sel = (at..at + n).collect();
        true
    }

    /// The selected steps, pairs completed, for Copy.
    pub fn copy(&self) -> Vec<Step> {
        self.with_partners()
            .into_iter()
            .map(|i| self.current.steps[i].clone())
            .collect()
    }

    /// Deletes the selected steps, pairs completed.
    pub fn delete(&mut self) -> bool {
        let gone = self.with_partners();
        if gone.is_empty() {
            return false;
        }
        self.change(|m| {
            let mut i = 0;
            m.steps.retain(|_| {
                let keep = !gone.contains(&i);
                i += 1;
                keep
            });
        });
        self.sel.clear();
        true
    }

    /// Duplicates the selected steps, pairs completed: the copies go right after the last
    /// selected step, in the same order, and become the selection.
    pub fn duplicate(&mut self) -> bool {
        let copies = self.copy();
        if copies.is_empty() {
            return false;
        }
        let at = self.with_partners().last().map_or(0, |&i| i + 1);
        let n = copies.len();
        self.change(|m| {
            m.steps.splice(at..at, copies);
        });
        self.sel = (at..at + n).collect();
        true
    }

    /// Moves the selected steps as one block so they are inserted before step `to` of the
    /// current list (0 to its length). Refused when it would put a *key up* before its *key
    /// down*, unless the macro allows unsafe pairs.
    pub fn move_to(&mut self, to: usize) -> Result<bool, &'static str> {
        let moving = self.sel.clone();
        if moving.is_empty() {
            return Ok(false);
        }
        let steps = &self.current.steps;
        let block: Vec<Step> = moving.iter().map(|&i| steps[i].clone()).collect();
        let rest: Vec<Step> = steps
            .iter()
            .enumerate()
            .filter(|(i, _)| !moving.contains(i))
            .map(|(_, s)| s.clone())
            .collect();
        let before = moving.iter().filter(|&&i| i < to).count();
        let at = to.saturating_sub(before).min(rest.len());
        let mut new = rest;
        let n = block.len();
        new.splice(at..at, block);
        if new == *steps {
            return Ok(false);
        }
        if !self.current.allow_unsafe && pairs(&new).unpaired.len() > pairs(steps).unpaired.len() {
            return Err(BLOCKED);
        }
        self.change(|m| m.steps = new);
        self.sel = (at..at + n).collect();
        Ok(true)
    }

    /// Alt+↑ / Alt+↓: the selection one place up or down.
    pub fn move_by(&mut self, up: bool) -> Result<bool, &'static str> {
        let (Some(&first), Some(&last)) = (self.sel.first(), self.sel.last()) else {
            return Ok(false);
        };
        if up {
            if first == 0 {
                return Ok(false);
            }
            self.move_to(first - 1)
        } else {
            if last + 1 >= self.current.steps.len() {
                return Ok(false);
            }
            self.move_to(last + 2)
        }
    }

    /// The "then wait" delay of the selected steps (with *Per step*), or the delay of every step
    /// (with *Same for all*).
    pub fn set_delay(&mut self, steps: &[usize], d: Millis) -> bool {
        self.change(|m| match m.delay_mode {
            DelayMode::SameForAll => m.same_delay = Some(d),
            DelayMode::PerStep => {
                for &i in steps {
                    if let Some(s) = m.steps.get_mut(i) {
                        s.delay = d;
                    }
                }
            }
        })
    }

    /// The hold time of the selected taps, clicks and presses (1 ms to 10 s).
    pub fn set_hold(&mut self, steps: &[usize], ms: u32) -> bool {
        let ms = ms.clamp(1, 10_000);
        self.change(|m| {
            for &i in steps {
                if let Some(
                    StepAction::KeyTap { hold_ms, .. }
                    | StepAction::Click { hold_ms, .. }
                    | StepAction::ControllerPress { hold_ms, .. },
                ) = m.steps.get_mut(i).map(|s| &mut s.action)
                {
                    *hold_ms = ms;
                }
            }
        })
    }

    /// Replaces one step's action (the inline editor).
    pub fn set_action(&mut self, i: usize, action: StepAction) -> bool {
        self.change(|m| {
            if let Some(s) = m.steps.get_mut(i) {
                s.action = action;
            }
        })
    }

    /// *Per step* or *Same for all*. Switching back to *Per step* finds each step's own delay
    /// again: they are kept meanwhile (SPEC §5.1 Macros).
    pub fn set_delay_mode(&mut self, mode: DelayMode) -> bool {
        self.change(|m| {
            m.delay_mode = mode;
            if mode == DelayMode::SameForAll && m.same_delay.is_none() {
                m.same_delay = Some(Millis::Fixed(DEFAULT_DELAY_MS));
            }
        })
    }

    /// "Allow unsafe macro" (SPEC §5.1 Macros).
    pub fn set_unsafe(&mut self, on: bool) -> bool {
        self.change(|m| m.allow_unsafe = on)
    }

    pub fn set_name(&mut self, name: &str) -> bool {
        self.change(|m| m.name = name.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(a: StepAction) -> Step {
        Step {
            action: a,
            delay: Millis::Fixed(10),
        }
    }

    fn k(n: &str) -> Code {
        code(n)
    }

    fn down(n: &str) -> Step {
        s(StepAction::KeyDown(k(n)))
    }

    fn up(n: &str) -> Step {
        s(StepAction::KeyUp(k(n)))
    }

    fn wait() -> Step {
        s(StepAction::Delay)
    }

    fn draft(steps: Vec<Step>) -> Draft {
        let mut m = Macro::new("M");
        m.steps = steps;
        Draft::open("m", Some(m), "")
    }

    fn kinds(d: &Draft) -> Vec<String> {
        d.current
            .steps
            .iter()
            .map(|s| match &s.action {
                StepAction::KeyDown(c) => format!("v{}", &c.name().unwrap()[4..]),
                StepAction::KeyUp(c) => format!("^{}", &c.name().unwrap()[4..]),
                StepAction::Delay => "w".into(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn pairs_take_the_oldest_open_down_and_overlaps_get_their_own_lane() {
        // Shift down, A down, A up, Shift up, a stray B up, C down never released.
        let p = pairs(&[
            down("KEY_LEFTSHIFT"),
            down("KEY_A"),
            up("KEY_A"),
            up("KEY_LEFTSHIFT"),
            up("KEY_B"),
            down("KEY_C"),
        ]);
        assert_eq!(p.pairs, [(0, 3, 0), (1, 2, 1)]);
        assert_eq!(p.unpaired, BTreeSet::from([4, 5]));
        assert_eq!(p.partner[&2], 1);
        assert_eq!(p.lanes(), 2);
        // Two presses of the same key in a row pair in order.
        let p = pairs(&[down("KEY_A"), down("KEY_A"), up("KEY_A"), up("KEY_A")]);
        assert_eq!(p.pairs, [(0, 2, 0), (1, 3, 1)]);
    }

    #[test]
    fn clicks_select_like_a_file_list() {
        let mut d = draft(vec![wait(), wait(), wait(), wait(), wait()]);
        d.click(1, false, false);
        assert_eq!(d.sel, [1]);
        d.click(3, false, true);
        assert_eq!(d.sel, [1, 2, 3], "Shift: the range from the last click");
        d.click(2, true, false);
        assert_eq!(d.sel, [1, 3], "Ctrl removes one");
        d.click(0, true, true);
        assert_eq!(
            d.sel,
            [0, 1, 2, 3],
            "Ctrl+Shift adds the range from the last click (2)"
        );
        d.click(4, false, false);
        d.click(4, false, false);
        assert!(
            d.sel.is_empty(),
            "clicking the only selected step clears it"
        );
        d.select_all();
        assert_eq!(d.sel.len(), 5);
        d.select_box([1, 2, 9], false);
        assert_eq!(d.sel, [1, 2]);
    }

    #[test]
    fn delete_duplicate_and_copy_complete_pairs_unless_unsafe() {
        let mut d = draft(vec![down("KEY_A"), wait(), up("KEY_A"), wait()]);
        d.click(0, false, false);
        assert_eq!(d.with_partners(), [0, 2]);
        assert!(d.duplicate());
        assert_eq!(kinds(&d), ["vA", "w", "^A", "vA", "^A", "w"]);
        assert_eq!(
            d.sel,
            [3, 4],
            "the copies, right after the last selected step"
        );
        assert!(d.delete());
        assert_eq!(kinds(&d), ["vA", "w", "^A", "w"]);
        d.set_unsafe(true);
        d.click(2, false, false);
        assert_eq!(d.copy().len(), 1, "unsafe: only what is selected");
        assert!(d.delete());
        assert_eq!(kinds(&d), ["vA", "w", "w"]);
        // Every operation is one undo step.
        assert!(d.undo() && d.undo() && d.undo() && d.undo());
        assert_eq!(kinds(&d), ["vA", "w", "^A", "w"]);
        assert!(!d.dirty());
        assert!(d.redo());
        assert!(d.dirty());
    }

    #[test]
    fn a_move_that_puts_an_up_before_its_down_is_blocked() {
        let mut d = draft(vec![down("KEY_A"), wait(), up("KEY_A"), wait()]);
        d.click(2, false, false);
        assert_eq!(d.move_by(true), Ok(true));
        assert_eq!(kinds(&d), ["vA", "^A", "w", "w"]);
        assert_eq!(d.move_by(true), Err(BLOCKED));
        assert_eq!(d.move_to(0), Err(BLOCKED));
        // A block keeps its order and lands where it was dropped.
        d.click(2, false, false);
        d.click(3, true, false);
        assert_eq!(d.move_to(0), Ok(true));
        assert_eq!(kinds(&d), ["w", "w", "vA", "^A"]);
        assert_eq!(d.sel, [0, 1]);
        assert_eq!(d.move_by(false), Ok(true));
        assert_eq!(kinds(&d), ["vA", "w", "w", "^A"]);
        // Unsafe allows it.
        d.set_unsafe(true);
        d.click(3, false, false);
        assert_eq!(d.move_to(0), Ok(true));
        assert_eq!(kinds(&d)[0], "^A");
    }

    #[test]
    fn new_steps_go_after_the_selection_and_delays_follow_the_mode() {
        let mut d = draft(vec![wait(), wait()]);
        d.click(0, false, false);
        d.insert(vec![down("KEY_B"), up("KEY_B")]);
        assert_eq!(kinds(&d), ["w", "vB", "^B", "w"]);
        assert_eq!(d.sel, [1, 2]);
        d.sel.clear();
        d.insert(vec![wait()]);
        assert_eq!(d.sel, [4], "at the end with nothing selected");
        d.set_delay(&[1, 2], delay_value(90, Some(40)));
        assert_eq!(d.current.steps[1].delay, Millis::Range(40, 90));
        d.set_delay_mode(DelayMode::SameForAll);
        assert_eq!(d.current.same_delay, Some(Millis::Fixed(DEFAULT_DELAY_MS)));
        d.set_delay(&[0], Millis::Fixed(70));
        assert_eq!(d.current.same_delay, Some(Millis::Fixed(70)));
        assert_eq!(
            d.current.steps[1].delay,
            Millis::Range(40, 90),
            "kept for Per step"
        );
        assert_eq!(
            effective_delay(&d.current, &d.current.steps[1]),
            Millis::Fixed(70)
        );
        assert_eq!(delay_value(70_000, None), Millis::Fixed(MAX_DELAY_MS));
    }

    #[test]
    fn changing_a_steps_type_keeps_what_fits() {
        let tap = StepAction::KeyTap {
            key: k("KEY_Q"),
            hold_ms: 80,
        };
        assert_eq!(with_type(&tap, 1), StepAction::KeyDown(k("KEY_Q")));
        assert_eq!(
            with_type(&tap, 9),
            StepAction::ControllerPress {
                button: pad("BTN_SOUTH"),
                hold_ms: 80
            }
        );
        let click = StepAction::Click {
            button: k("BTN_RIGHT"),
            hold_ms: 30,
            position: Some((10, 20)),
        };
        assert_eq!(with_type(&click, 8), StepAction::MoveTo { x: 10, y: 20 });
        assert_eq!(with_type(&click, 5), StepAction::MouseUp(k("BTN_RIGHT")));
        for (i, _) in STEP_TYPES.iter().enumerate() {
            assert_eq!(type_index(&with_type(&tap, i)), i);
        }
        let mut d = draft(vec![s(tap)]);
        d.set_hold(&[0], 0);
        assert_eq!(hold(&d.current.steps[0].action), Some(1));
    }
}
