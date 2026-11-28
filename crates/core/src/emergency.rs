//! The emergency stop's combo (`SPEC.md` §5.1 Safety, §5.2 Emergency stop and failures).
//!
//! One [`Combo`] per physical device, run by the reader on every key event of the device's
//! keyboard nodes before anything reaches the engine (ADR 0004, 0016):
//! - the combo is either Ctrl and either Alt (AltGr included) plus Backspace, all on this
//!   device, held for 2 s;
//! - Ctrl and Alt always pass through; a Backspace press that starts the combo on a grabbed node
//!   is held back (its kernel repeats too);
//! - if the combo breaks before 2 s, the held-back press is handed on first, then the event that
//!   broke it; once 2 s are reached the stop fires and that Backspace is never handed on.
//!
//! Pure: the caller passes the time (any monotonic origin) and asks for the next deadline.

use std::time::Duration;

/// How long the combo must be held.
pub const HOLD: Duration = Duration::from_secs(2);

pub const KEY_BACKSPACE: u16 = 14;
pub const KEY_LEFTCTRL: u16 = 29;
pub const KEY_LEFTALT: u16 = 56;
pub const KEY_RIGHTCTRL: u16 = 97;
pub const KEY_RIGHTALT: u16 = 100;

/// A key event (`EV_KEY`) on one of the device's nodes. `value` is 0 (release), 1 (press) or
/// 2 (kernel repeat).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    /// The node's index within the device.
    pub node: usize,
    pub code: u16,
    pub value: i32,
}

/// What the reader does with an event.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    /// Events to hand on to the engine, in order (none, the event itself, or a held-back
    /// Backspace press followed by the event).
    pub forward: Vec<KeyEvent>,
    /// The combo was held for 2 s: start the emergency stop.
    pub stop: bool,
}

/// A Backspace press that started the combo.
#[derive(Clone, Copy, Debug)]
struct Pending {
    node: usize,
    since: Duration,
    /// Held back (its node is grabbed): it reaches the engine only if the combo breaks.
    held_back: bool,
}

/// The combo state of one device.
#[derive(Debug, Default)]
pub struct Combo {
    /// Ctrl and Alt keys held, with the node each was pressed on.
    held: Vec<(usize, u16)>,
    pending: Option<Pending>,
    /// After the stop fired, the release of that Backspace is dropped: its press was never sent.
    swallow_release: Option<usize>,
}

impl Combo {
    pub fn new() -> Combo {
        Combo::default()
    }

    fn is_held(&self, codes: [u16; 2]) -> bool {
        self.held.iter().any(|(_, c)| codes.contains(c))
    }

    fn ctrl_and_alt(&self) -> bool {
        self.is_held([KEY_LEFTCTRL, KEY_RIGHTCTRL]) && self.is_held([KEY_LEFTALT, KEY_RIGHTALT])
    }

    /// When the pending combo fires, if one is pending.
    pub fn deadline(&self) -> Option<Duration> {
        self.pending.map(|p| p.since + HOLD)
    }

    /// Fires the stop if the combo has been held long enough. The reader calls it on every
    /// wake-up (at least once a second, and at [`Combo::deadline`]).
    pub fn tick(&mut self, now: Duration) -> bool {
        match self.pending {
            Some(p) if now >= p.since + HOLD => {
                self.pending = None;
                // Backspace may already have been passed on (node not grabbed); its release
                // then goes through as usual.
                if p.held_back {
                    self.swallow_release = Some(p.node);
                }
                true
            }
            _ => false,
        }
    }

    /// Checks one key event. `grabbed` says whether its node is grabbed right now.
    pub fn key(&mut self, ev: KeyEvent, grabbed: bool, now: Duration) -> Verdict {
        let mut v = Verdict {
            stop: self.tick(now),
            ..Verdict::default()
        };
        let modifier = matches!(
            ev.code,
            KEY_LEFTCTRL | KEY_RIGHTCTRL | KEY_LEFTALT | KEY_RIGHTALT
        );

        if modifier {
            match ev.value {
                0 => self.held.retain(|&h| h != (ev.node, ev.code)),
                _ if !self.held.contains(&(ev.node, ev.code)) => self.held.push((ev.node, ev.code)),
                _ => {}
            }
            if ev.value == 0 && !self.ctrl_and_alt() {
                self.break_combo(&mut v);
            }
            v.forward.push(ev);
            return v;
        }

        if ev.code != KEY_BACKSPACE {
            v.forward.push(ev);
            return v;
        }

        if self.swallow_release == Some(ev.node) {
            if ev.value == 0 {
                self.swallow_release = None;
            }
            return v; // its press never reached the engine: drop its repeats and release
        }
        match (ev.value, self.pending) {
            (1, None) if self.ctrl_and_alt() => {
                self.pending = Some(Pending {
                    node: ev.node,
                    since: now,
                    held_back: grabbed,
                });
                if !grabbed {
                    v.forward.push(ev);
                }
            }
            // Its repeats: held back with it, or passed on with it.
            (2, Some(p)) if p.node == ev.node => {
                if !p.held_back {
                    v.forward.push(ev);
                }
            }
            (0, Some(p)) if p.node == ev.node => {
                self.break_combo(&mut v);
                v.forward.push(ev);
            }
            _ => v.forward.push(ev),
        }
        v
    }

    /// The combo broke before 2 s: a held-back Backspace press goes on first, as if it had just
    /// arrived.
    fn break_combo(&mut self, v: &mut Verdict) {
        if let Some(p) = self.pending.take()
            && p.held_back
        {
            v.forward.push(KeyEvent {
                node: p.node,
                code: KEY_BACKSPACE,
                value: 1,
            });
        }
    }

    /// Forgets everything: the device was closed, or its nodes were reopened.
    pub fn reset(&mut self) {
        *self = Combo::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }
    fn ev(node: usize, code: u16, value: i32) -> KeyEvent {
        KeyEvent { node, code, value }
    }

    #[test]
    fn codes_match_the_kernel() {
        for (code, name) in [
            (KEY_BACKSPACE, "KEY_BACKSPACE"),
            (KEY_LEFTCTRL, "KEY_LEFTCTRL"),
            (KEY_RIGHTCTRL, "KEY_RIGHTCTRL"),
            (KEY_LEFTALT, "KEY_LEFTALT"),
            (KEY_RIGHTALT, "KEY_RIGHTALT"),
        ] {
            assert_eq!(ic_codes::Code::from_name(name).map(|c| c.code), Some(code));
        }
    }

    /// Ctrl, Alt, then Backspace at `t`, all on node 0.
    fn start(c: &mut Combo, grabbed: bool, t: u64) -> Verdict {
        c.key(ev(0, KEY_LEFTCTRL, 1), grabbed, ms(t));
        c.key(ev(0, KEY_LEFTALT, 1), grabbed, ms(t));
        c.key(ev(0, KEY_BACKSPACE, 1), grabbed, ms(t))
    }

    #[test]
    fn held_two_seconds_on_a_grabbed_node_fires_and_backspace_never_goes_on() {
        let mut c = Combo::new();
        assert!(start(&mut c, true, 0).forward.is_empty());
        assert_eq!(c.deadline(), Some(ms(2000)));
        // Kernel repeats are held back too.
        assert!(
            c.key(ev(0, KEY_BACKSPACE, 2), true, ms(500))
                .forward
                .is_empty()
        );
        assert!(!c.tick(ms(1999)));
        assert!(c.tick(ms(2000)));
        assert_eq!(c.deadline(), None);
        // Its later repeats and release are dropped; Ctrl and Alt releases go through.
        assert!(
            c.key(ev(0, KEY_BACKSPACE, 2), true, ms(2100))
                .forward
                .is_empty()
        );
        assert!(
            c.key(ev(0, KEY_BACKSPACE, 0), true, ms(2200))
                .forward
                .is_empty()
        );
        let v = c.key(ev(0, KEY_LEFTCTRL, 0), true, ms(2300));
        assert_eq!(v.forward, vec![ev(0, KEY_LEFTCTRL, 0)]);
        assert!(!v.stop);
    }

    #[test]
    fn the_stop_also_fires_on_the_next_event_after_the_deadline() {
        let mut c = Combo::new();
        start(&mut c, true, 0);
        let v = c.key(ev(0, KEY_BACKSPACE, 2), true, ms(2033));
        assert!(v.stop);
        assert!(v.forward.is_empty());
    }

    #[test]
    fn broken_early_replays_backspace_then_the_breaking_event() {
        for breaker in [
            ev(0, KEY_BACKSPACE, 0),
            ev(0, KEY_LEFTCTRL, 0),
            ev(0, KEY_LEFTALT, 0),
        ] {
            let mut c = Combo::new();
            start(&mut c, true, 0);
            let v = c.key(breaker, true, ms(800));
            assert_eq!(
                v.forward,
                vec![ev(0, KEY_BACKSPACE, 1), breaker],
                "{breaker:?}"
            );
            assert!(!v.stop);
            assert!(!c.tick(ms(5000)));
        }
    }

    #[test]
    fn a_node_that_isnt_grabbed_passes_everything_but_still_fires() {
        let mut c = Combo::new();
        assert_eq!(
            start(&mut c, false, 0).forward,
            vec![ev(0, KEY_BACKSPACE, 1)]
        );
        assert_eq!(
            c.key(ev(0, KEY_BACKSPACE, 2), false, ms(600)).forward,
            vec![ev(0, KEY_BACKSPACE, 2)]
        );
        assert!(c.tick(ms(2000)));
        // Nothing was held back, so its release goes on.
        assert_eq!(
            c.key(ev(0, KEY_BACKSPACE, 0), false, ms(2100)).forward,
            vec![ev(0, KEY_BACKSPACE, 0)]
        );
        // Broken early: nothing to replay.
        let mut c = Combo::new();
        start(&mut c, false, 0);
        let v = c.key(ev(0, KEY_LEFTALT, 0), false, ms(100));
        assert_eq!(v.forward, vec![ev(0, KEY_LEFTALT, 0)]);
    }

    #[test]
    fn either_ctrl_and_either_alt_on_any_node_of_the_device() {
        // NKRO: modifiers on node 1, Backspace on node 0; right Ctrl and AltGr.
        let mut c = Combo::new();
        c.key(ev(1, KEY_RIGHTCTRL, 1), true, ms(0));
        c.key(ev(1, KEY_RIGHTALT, 1), true, ms(0));
        assert!(
            c.key(ev(0, KEY_BACKSPACE, 1), true, ms(10))
                .forward
                .is_empty()
        );
        assert!(c.tick(ms(2010)));
    }

    #[test]
    fn releasing_one_of_two_ctrls_keeps_the_combo() {
        let mut c = Combo::new();
        c.key(ev(0, KEY_RIGHTCTRL, 1), true, ms(0));
        start(&mut c, true, 0);
        let v = c.key(ev(0, KEY_LEFTCTRL, 0), true, ms(300));
        assert_eq!(v.forward, vec![ev(0, KEY_LEFTCTRL, 0)]);
        assert!(c.tick(ms(2000)));
    }

    #[test]
    fn needs_ctrl_and_alt_first() {
        let mut c = Combo::new();
        // Backspace before Alt: no combo, everything passes.
        c.key(ev(0, KEY_LEFTCTRL, 1), true, ms(0));
        assert_eq!(
            c.key(ev(0, KEY_BACKSPACE, 1), true, ms(0)).forward,
            vec![ev(0, KEY_BACKSPACE, 1)]
        );
        c.key(ev(0, KEY_LEFTALT, 1), true, ms(10));
        assert_eq!(c.deadline(), None);
        assert!(!c.tick(ms(5000)));
        // Only Ctrl: no combo.
        let mut c = Combo::new();
        c.key(ev(0, KEY_LEFTCTRL, 1), true, ms(0));
        assert_eq!(c.key(ev(0, KEY_BACKSPACE, 1), true, ms(0)).forward.len(), 1);
    }

    #[test]
    fn other_keys_pass_while_pending() {
        let mut c = Combo::new();
        start(&mut c, true, 0);
        let a = ev(0, 30, 1); // KEY_A
        assert_eq!(c.key(a, true, ms(100)).forward, vec![a]);
        assert!(c.tick(ms(2000)));
    }

    #[test]
    fn a_new_combo_works_after_a_stop() {
        let mut c = Combo::new();
        start(&mut c, true, 0);
        assert!(c.tick(ms(2000)));
        c.key(ev(0, KEY_BACKSPACE, 0), true, ms(2100));
        // Ctrl and Alt still held: a new Backspace press starts the combo again.
        assert!(
            c.key(ev(0, KEY_BACKSPACE, 1), true, ms(3000))
                .forward
                .is_empty()
        );
        assert!(c.tick(ms(5000)));
    }
}
