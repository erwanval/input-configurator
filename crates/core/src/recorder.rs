//! The macro recorder (`SPEC.md` §5.1 Macros, recorder and quick record; §5.2 Macros,
//! recording): events as they reach the desktop in, macro steps out. Pure, like the engine: the
//! session feeds it, the service starts and stops it.
//!
//! - A release whose press wasn't recorded (keys held when recording started) is dropped.
//! - A press and its release with nothing in between become one tap, click or controller press
//!   that keeps the measured hold time; otherwise they stay separate down and up steps.
//! - Mouse movement (when recorded) is merged into relative moves of at least 3 units, grouping
//!   the motion of about 120 ms.
//! - With cursor positions on, each click stores where it happened; a press that isn't a click
//!   (a drag) gets a *move cursor to* step just before it.
//! - Each step's delay runs from its end to the next step; the last one's is 0 ms.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use ic_codes::{Code, EventType};
use ic_model::macros::{MAX_DELAY_MS, Step, StepAction};
use ic_model::mapping::{PadButton, WheelDirection};
use ic_model::millis::Millis;

/// Motion within this long of a group's first event is one move.
const MOTION_GROUP: Duration = Duration::from_millis(120);
/// The smallest recorded move, in units on either axis.
const MIN_MOVE: i32 = 3;
const MAX_HOLD_MS: u32 = 10_000;
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;

/// One event as it reaches the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Captured {
    Key {
        code: u16,
        down: bool,
    },
    Button {
        code: u16,
        down: bool,
    },
    Pad {
        button: PadButton,
        down: bool,
    },
    /// One notch.
    Wheel(WheelDirection),
    Motion {
        dx: i32,
        dy: i32,
    },
}

/// A recorded event: when, what, and the cursor position of a mouse press.
type Event = (Duration, Captured, Option<(i32, i32)>);

/// What a press is, for pairing it with its release.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Held {
    Key(u16),
    Button(u16),
    Pad(PadButton),
}

impl Held {
    fn release(self) -> Captured {
        match self {
            Held::Key(code) => Captured::Key { code, down: false },
            Held::Button(code) => Captured::Button { code, down: false },
            Held::Pad(button) => Captured::Pad {
                button,
                down: false,
            },
        }
    }
}

impl Captured {
    fn held(&self) -> Option<(Held, bool)> {
        match *self {
            Captured::Key { code, down } => Some((Held::Key(code), down)),
            Captured::Button { code, down } => Some((Held::Button(code), down)),
            Captured::Pad { button, down } => Some((Held::Pad(button), down)),
            _ => None,
        }
    }
}

/// The recorder's options (`SPEC.md` §6.5 Settings).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub motion: bool,
    pub positions: bool,
}

/// What a recording drops when it stops (`SPEC.md` §5.2 Macros, what the recorder ignores).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trim {
    /// The other keys of the quick-record combination: their presses still held at the end are
    /// dropped.
    pub keys: Vec<u16>,
    /// The clicks that stopped the recording, dropped from its end (`SPEC.md` §5.2 Macros):
    /// 1 for the GUI's Stop button; 2 for the tray's *Stop recording*, the click that opened
    /// the tray menu and the one that chose it.
    pub stop_clicks: u8,
}

#[derive(Debug)]
pub struct Recorder {
    options: Options,
    events: Vec<(Duration, Captured)>,
    /// What is down, as recorded.
    down: BTreeSet<Held>,
    /// Cursor positions of recorded mouse presses, by event index.
    positions: BTreeMap<usize, (i32, i32)>,
}

impl Recorder {
    pub fn new(options: Options) -> Recorder {
        Recorder {
            options,
            events: Vec::new(),
            down: BTreeSet::new(),
            positions: BTreeMap::new(),
        }
    }

    pub fn options(&self) -> Options {
        self.options
    }

    /// Records an event. Returns the index of a mouse press that needs the cursor position
    /// (cursor positions on), for [`Recorder::position`].
    pub fn feed(&mut self, at: Duration, ev: Captured) -> Option<usize> {
        if let Captured::Motion { .. } = ev
            && !self.options.motion
        {
            return None;
        }
        if let Some((h, down)) = ev.held() {
            if down {
                if !self.down.insert(h) {
                    return None; // already down
                }
            } else if !self.down.remove(&h) {
                return None; // its press wasn't recorded
            }
        }
        self.events.push((at, ev));
        let i = self.events.len() - 1;
        (self.options.positions && matches!(ev, Captured::Button { down: true, .. })).then_some(i)
    }

    /// The cursor position of the mouse press at `index`, in logical pixels.
    pub fn position(&mut self, index: usize, x: i32, y: i32) {
        self.positions.insert(index, (x, y));
    }

    /// Whether nothing was recorded.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The steps, after the trimming rules.
    pub fn finish(self, trim: &Trim) -> Vec<Step> {
        let Recorder {
            events, positions, ..
        } = self;
        let mut events: Vec<Event> = events
            .into_iter()
            .enumerate()
            .map(|(i, (t, e))| (t, e, positions.get(&i).copied()))
            .collect();
        drop_unreleased(
            &mut events,
            |e| matches!(e, Captured::Key { code, down: true } if trim.keys.contains(code)),
        );
        for _ in 0..trim.stop_clicks {
            drop_stop_click(&mut events);
        }
        release_held(&mut events);
        let events = group_motion(events);
        steps(&events)
    }
}

/// Presses still held when the recording stopped get their release at its end, so a recording
/// never makes an unsafe macro (`SPEC.md` §5.2 Macros).
fn release_held(events: &mut Vec<Event>) {
    let mut held: Vec<Held> = Vec::new();
    for (_, e, _) in events.iter() {
        match e.held() {
            Some((h, true)) if !held.contains(&h) => held.push(h),
            Some((h, false)) => held.retain(|x| *x != h),
            _ => {}
        }
    }
    let Some(end) = events.last().map(|(t, _, _)| *t) else {
        return;
    };
    events.extend(held.into_iter().map(|h| (end, h.release(), None)));
}

/// Drops the presses matching `pred` that have no release after them.
fn drop_unreleased(events: &mut Vec<Event>, pred: impl Fn(&Captured) -> bool) {
    let mut keep = vec![true; events.len()];
    for (i, (_, e, _)) in events.iter().enumerate() {
        if !pred(e) {
            continue;
        }
        let Some((h, _)) = e.held() else { continue };
        let released = events[i + 1..]
            .iter()
            .any(|(_, l, _)| l.held() == Some((h, false)));
        if !released {
            keep[i] = false;
        }
    }
    let mut k = keep.into_iter();
    events.retain(|_| k.next().unwrap_or(true));
}

/// A click that stopped the recording: the last left or right press, and its release if
/// recorded.
fn drop_stop_click(events: &mut Vec<Event>) {
    let found = events.iter().rposition(|(_, e, _)| {
        matches!(
            e,
            Captured::Button {
                code: BTN_LEFT | BTN_RIGHT,
                down: true
            }
        )
    });
    if let Some(i) = found {
        let Captured::Button { code, .. } = events[i].1 else {
            return;
        };
        let release = Captured::Button { code, down: false };
        if let Some(j) = events[i..].iter().position(|(_, e, _)| *e == release) {
            events.remove(i + j);
        }
        events.remove(i);
    }
}

/// Motion merged into moves of at least 3 units, each grouping about 120 ms; smaller motion
/// carries over into the next group.
fn group_motion(events: Vec<Event>) -> Vec<Event> {
    let mut out = Vec::new();
    // The group: its start, and the motion so far.
    let mut group: Option<(Duration, i32, i32)> = None;
    let flush = |group: &mut Option<(Duration, i32, i32)>, out: &mut Vec<Event>| {
        if let Some((t, dx, dy)) = *group
            && (dx.abs() >= MIN_MOVE || dy.abs() >= MIN_MOVE)
        {
            out.push((t, Captured::Motion { dx, dy }, None));
            *group = None;
        }
    };
    for (t, e, p) in events {
        match e {
            Captured::Motion { dx, dy } => match &mut group {
                Some((start, gx, gy)) if t.saturating_sub(*start) < MOTION_GROUP => {
                    *gx += dx;
                    *gy += dy;
                }
                Some(_) => {
                    flush(&mut group, &mut out);
                    // Too small: carried into this group, which starts now.
                    let (cx, cy) = group.map_or((0, 0), |(_, x, y)| (x, y));
                    group = Some((t, cx + dx, cy + dy));
                }
                None => group = Some((t, dx, dy)),
            },
            _ => {
                flush(&mut group, &mut out);
                group = None;
                out.push((t, e, p));
            }
        }
    }
    flush(&mut group, &mut out);
    out
}

fn ms(d: Duration) -> u32 {
    u32::try_from((d.as_micros() + 500) / 1000).unwrap_or(u32::MAX)
}

fn hold(d: Duration) -> Option<u32> {
    let h = ms(d).max(1);
    (h <= MAX_HOLD_MS).then_some(h)
}

/// Pairs presses with releases that follow at once, and sets each step's delay.
fn steps(events: &[Event]) -> Vec<Step> {
    // (start, end, action)
    let mut timed: Vec<(Duration, Duration, StepAction)> = Vec::new();
    let mut i = 0;
    while i < events.len() {
        let (t, e, pos) = events[i];
        let next = events.get(i + 1);
        let released_next = |h| next.and_then(|(_, n, _)| n.held()) == Some((h, false));
        match e {
            Captured::Key { code, down } => {
                let key = Code::new(EventType::Key, code);
                if down && released_next(Held::Key(code)) {
                    let up = next.map_or(t, |n| n.0);
                    if let Some(hold_ms) = hold(up - t) {
                        timed.push((t, up, StepAction::KeyTap { key, hold_ms }));
                        i += 2;
                        continue;
                    }
                }
                let a = if down {
                    StepAction::KeyDown(key)
                } else {
                    StepAction::KeyUp(key)
                };
                timed.push((t, t, a));
            }
            Captured::Button { code, down } => {
                let button = Code::new(EventType::Key, code);
                if down && released_next(Held::Button(code)) {
                    let up = next.map_or(t, |n| n.0);
                    if let Some(hold_ms) = hold(up - t) {
                        timed.push((
                            t,
                            up,
                            StepAction::Click {
                                button,
                                hold_ms,
                                position: pos,
                            },
                        ));
                        i += 2;
                        continue;
                    }
                }
                if down {
                    // A drag: the cursor goes there first.
                    if let Some((x, y)) = pos {
                        timed.push((t, t, StepAction::MoveTo { x, y }));
                    }
                    timed.push((t, t, StepAction::MouseDown(button)));
                } else {
                    timed.push((t, t, StepAction::MouseUp(button)));
                }
            }
            Captured::Pad { button, down } => {
                if down && released_next(Held::Pad(button)) {
                    let up = next.map_or(t, |n| n.0);
                    if let Some(hold_ms) = hold(up - t) {
                        timed.push((t, up, StepAction::ControllerPress { button, hold_ms }));
                        i += 2;
                        continue;
                    }
                }
                let a = if down {
                    StepAction::ControllerDown(button)
                } else {
                    StepAction::ControllerUp(button)
                };
                timed.push((t, t, a));
            }
            Captured::Wheel(direction) => timed.push((
                t,
                t,
                StepAction::Wheel {
                    direction,
                    notches: 1,
                },
            )),
            Captured::Motion { dx, dy } => timed.push((t, t, StepAction::Move { dx, dy })),
        }
        i += 1;
    }
    let mut out = Vec::with_capacity(timed.len());
    for (k, (_, end, action)) in timed.iter().enumerate() {
        let delay = timed
            .get(k + 1)
            .map_or(0, |(start, _, _)| ms(start.saturating_sub(*end)))
            .min(MAX_DELAY_MS);
        out.push(Step {
            action: action.clone(),
            delay: Millis::Fixed(delay),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: u16 = 30;
    const KEY_LEFTSHIFT: u16 = 42;
    const KEY_LEFTCTRL: u16 = 29;
    const KEY_LEFTALT: u16 = 56;
    const KEY_R: u16 = 19;

    fn t(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }
    fn key(code: u16, down: bool) -> Captured {
        Captured::Key { code, down }
    }
    fn k(code: u16) -> Code {
        Code::new(EventType::Key, code)
    }
    fn step(action: StepAction, delay: u32) -> Step {
        Step {
            action,
            delay: Millis::Fixed(delay),
        }
    }

    #[test]
    fn taps_keep_their_hold_time_and_overlaps_stay_separate() {
        let mut r = Recorder::new(Options::default());
        // A released at the start: its press wasn't recorded.
        r.feed(t(0), key(KEY_A, false));
        r.feed(t(100), key(KEY_A, true));
        r.feed(t(180), key(KEY_A, false));
        // Shift held while A is typed.
        r.feed(t(300), key(KEY_LEFTSHIFT, true));
        r.feed(t(350), key(KEY_A, true));
        r.feed(t(400), key(KEY_A, false));
        r.feed(t(450), key(KEY_LEFTSHIFT, false));
        assert_eq!(
            r.finish(&Trim::default()),
            vec![
                step(
                    StepAction::KeyTap {
                        key: k(KEY_A),
                        hold_ms: 80
                    },
                    120
                ),
                step(StepAction::KeyDown(k(KEY_LEFTSHIFT)), 50),
                step(
                    StepAction::KeyTap {
                        key: k(KEY_A),
                        hold_ms: 50
                    },
                    50
                ),
                step(StepAction::KeyUp(k(KEY_LEFTSHIFT)), 0),
            ]
        );
    }

    #[test]
    fn motion_is_merged_and_small_motion_carries_over_or_is_ignored() {
        let mut r = Recorder::new(Options {
            motion: true,
            positions: false,
        });
        for i in 0..10 {
            r.feed(t(i * 10), Captured::Motion { dx: 2, dy: -1 });
        }
        // 100 ms in: one group of 20, -10. Then a tiny move, carried into the next group.
        r.feed(t(200), Captured::Motion { dx: 1, dy: 0 });
        r.feed(t(330), Captured::Motion { dx: 2, dy: 0 });
        r.feed(t(400), key(KEY_A, true));
        r.feed(t(430), key(KEY_A, false));
        // A last tiny move is dropped.
        r.feed(t(500), Captured::Motion { dx: 1, dy: 1 });
        assert_eq!(
            r.finish(&Trim::default()),
            vec![
                // The carried unit moves with the group that takes it, at 330 ms.
                step(StepAction::Move { dx: 20, dy: -10 }, 330),
                step(StepAction::Move { dx: 3, dy: 0 }, 70),
                step(
                    StepAction::KeyTap {
                        key: k(KEY_A),
                        hold_ms: 30
                    },
                    0
                ),
            ]
        );
        // Without the option, motion isn't recorded at all.
        let mut r = Recorder::new(Options::default());
        r.feed(t(0), Captured::Motion { dx: 50, dy: 0 });
        assert!(r.is_empty());
    }

    #[test]
    fn clicks_keep_their_position_and_a_drag_moves_there_first() {
        let mut r = Recorder::new(Options {
            motion: false,
            positions: true,
        });
        let left = |down| Captured::Button {
            code: BTN_LEFT,
            down,
        };
        let i = r.feed(t(0), left(true)).unwrap();
        r.position(i, 1240, 610);
        assert_eq!(r.feed(t(40), left(false)), None);
        let i = r.feed(t(100), left(true)).unwrap();
        r.position(i, 10, 20);
        r.feed(t(150), key(KEY_A, true));
        r.feed(t(160), key(KEY_A, false));
        r.feed(t(300), left(false));
        assert_eq!(
            r.finish(&Trim::default()),
            vec![
                step(
                    StepAction::Click {
                        button: k(BTN_LEFT),
                        hold_ms: 40,
                        position: Some((1240, 610))
                    },
                    60
                ),
                step(StepAction::MoveTo { x: 10, y: 20 }, 0),
                step(StepAction::MouseDown(k(BTN_LEFT)), 50),
                step(
                    StepAction::KeyTap {
                        key: k(KEY_A),
                        hold_ms: 10
                    },
                    140
                ),
                step(StepAction::MouseUp(k(BTN_LEFT)), 0),
            ]
        );
    }

    #[test]
    fn the_shortcut_and_the_stop_click_are_trimmed() {
        // Ctrl+Alt+R: Ctrl and Alt reached the desktop before R stopped the recording.
        let mut r = Recorder::new(Options::default());
        r.feed(t(0), key(KEY_A, true));
        r.feed(t(30), key(KEY_A, false));
        r.feed(t(500), key(KEY_LEFTCTRL, true));
        r.feed(t(520), key(KEY_LEFTALT, true));
        let trim = Trim {
            keys: vec![KEY_LEFTCTRL, KEY_LEFTALT],
            stop_clicks: 0,
        };
        assert_eq!(
            r.finish(&trim),
            vec![step(
                StepAction::KeyTap {
                    key: k(KEY_A),
                    hold_ms: 30
                },
                0
            )]
        );
        // The GUI's Stop: its click is dropped, press and release.
        let mut r = Recorder::new(Options::default());
        r.feed(t(0), key(KEY_R, true));
        r.feed(t(20), key(KEY_R, false));
        r.feed(
            t(900),
            Captured::Button {
                code: BTN_LEFT,
                down: true,
            },
        );
        r.feed(
            t(980),
            Captured::Button {
                code: BTN_LEFT,
                down: false,
            },
        );
        let trim = Trim {
            keys: vec![],
            stop_clicks: 1,
        };
        assert_eq!(
            r.finish(&trim),
            vec![step(
                StepAction::KeyTap {
                    key: k(KEY_R),
                    hold_ms: 20
                },
                0
            )]
        );
    }

    #[test]
    fn a_key_still_held_at_the_stop_is_released_at_the_end() {
        // Shift held down through the stop: the macro gets its release, so it isn't unsafe.
        let mut r = Recorder::new(Options::default());
        r.feed(t(0), key(KEY_LEFTSHIFT, true));
        r.feed(t(100), key(KEY_A, true));
        r.feed(t(130), key(KEY_A, false));
        assert_eq!(
            r.finish(&Trim::default()),
            vec![
                step(StepAction::KeyDown(k(KEY_LEFTSHIFT)), 100),
                step(
                    StepAction::KeyTap {
                        key: k(KEY_A),
                        hold_ms: 30
                    },
                    0
                ),
                step(StepAction::KeyUp(k(KEY_LEFTSHIFT)), 0),
            ]
        );
    }

    #[test]
    fn the_tray_menu_clicks_are_trimmed() {
        // A click of the macro, then the tray: a right click opens the menu, a left click
        // chooses *Stop recording*, whose release may come after the stop.
        let button = |code, down| Captured::Button { code, down };
        let mut r = Recorder::new(Options::default());
        r.feed(t(0), button(BTN_LEFT, true));
        r.feed(t(50), button(BTN_LEFT, false));
        r.feed(t(900), button(BTN_RIGHT, true));
        r.feed(t(950), button(BTN_RIGHT, false));
        r.feed(t(1500), button(BTN_LEFT, true));
        let trim = Trim {
            keys: vec![],
            stop_clicks: 2,
        };
        assert_eq!(
            r.finish(&trim),
            vec![step(
                StepAction::Click {
                    button: k(BTN_LEFT),
                    hold_ms: 50,
                    position: None
                },
                0
            )]
        );
    }

    #[test]
    fn controller_presses_wheel_notches_and_long_gaps() {
        let mut r = Recorder::new(Options::default());
        let a = PadButton::parse("BTN_SOUTH").unwrap();
        r.feed(
            t(0),
            Captured::Pad {
                button: a,
                down: true,
            },
        );
        r.feed(
            t(60),
            Captured::Pad {
                button: a,
                down: false,
            },
        );
        r.feed(t(100), Captured::Wheel(WheelDirection::Down));
        r.feed(t(90_000), Captured::Wheel(WheelDirection::Down));
        assert_eq!(
            r.finish(&Trim::default()),
            vec![
                step(
                    StepAction::ControllerPress {
                        button: a,
                        hold_ms: 60
                    },
                    40
                ),
                step(
                    StepAction::Wheel {
                        direction: WheelDirection::Down,
                        notches: 1
                    },
                    60_000
                ),
                step(
                    StepAction::Wheel {
                        direction: WheelDirection::Down,
                        notches: 1
                    },
                    0
                ),
            ]
        );
    }
}
