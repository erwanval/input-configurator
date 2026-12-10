//! The undo history (`SPEC.md` §5.2 Undo and redo, ADR 0022): the last 100 batches written for
//! the GUI, with every file's text before and after. In memory only: a restart clears it.

use std::collections::VecDeque;

use ic_model::forget::Forget;
use ic_model::state::SlotState;

use crate::config_files::Written;
use crate::slots::Filler;

const KEEP: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub label: String,
    pub focus: Option<String>,
    pub files: Vec<Written>,
    /// For *Forget this slot*, what isn't in the files (`SPEC.md` §4.2, §5.2 Undo and redo).
    pub slots: Option<SlotStep>,
}

/// The part of a *Forget this slot* step outside the configuration files: how the slots moved,
/// and the forgotten slot's state and slot memory, which its undo puts back. Its kept virtual
/// pad isn't: an undo doesn't make it again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotStep {
    pub forget: Forget,
    pub state: Option<SlotState>,
    pub memory: Option<Filler>,
}

impl Step {
    fn touches(&self, paths: &[String]) -> bool {
        self.files.iter().any(|(p, _, _)| paths.contains(p))
    }

    /// The batch that puts the files back as they were before (`undo`) or after (`redo`).
    pub fn changes(&self, undo: bool) -> Vec<ic_ipc::Change> {
        self.files
            .iter()
            .map(|(path, before, after)| {
                let (from, to) = if undo {
                    (after, before)
                } else {
                    (before, after)
                };
                ic_ipc::Change {
                    path: path.clone(),
                    base: from.as_deref().map(ic_ipc::version),
                    text: to.clone(),
                }
            })
            .collect()
    }
}

#[derive(Debug, Default)]
pub struct History {
    /// Oldest first.
    undo: VecDeque<Step>,
    /// Newest undone last.
    redo: Vec<Step>,
}

impl History {
    /// A new user action: it can't be redone past.
    pub fn push(&mut self, step: Step) {
        self.undo.push_back(step);
        if self.undo.len() > KEEP {
            self.undo.pop_front();
        }
        self.redo.clear();
    }

    pub fn take_undo(&mut self) -> Option<Step> {
        self.undo.pop_back()
    }

    pub fn take_redo(&mut self) -> Option<Step> {
        self.redo.pop()
    }

    pub fn undone(&mut self, step: Step) {
        self.redo.push(step);
    }

    pub fn redone(&mut self, step: Step) {
        self.undo.push_back(step);
        if self.undo.len() > KEEP {
            self.undo.pop_front();
        }
    }

    /// An undo refused because it would renumber a connected device's slot (`SPEC.md` §4.2): the
    /// step, already taken, and every older one are dropped.
    pub fn drop_older(&mut self) {
        self.undo.clear();
    }

    /// A redo refused the same way: the step, already taken, and every step undone before it
    /// (which would be redone after it) are dropped.
    pub fn drop_redo(&mut self) {
        self.redo.clear();
    }

    /// Files changed outside the GUI: the newest step that touches one, and every older step,
    /// are dropped, so the rest can always be undone in order (`SPEC.md` §5.2). Undone steps
    /// that touch one are dropped with everything undone before them.
    pub fn changed_outside(&mut self, paths: &[String]) {
        if let Some(i) = self.undo.iter().rposition(|s| s.touches(paths)) {
            self.undo.drain(..=i);
        }
        if let Some(i) = self.redo.iter().position(|s| s.touches(paths)) {
            self.redo.drain(..=i);
        }
    }

    /// The labels of the steps an undo, then a redo, would take next: newest first, at most `n`
    /// each (the title bar's Undo and Redo, `SPEC.md` §5.2 Undo and redo).
    pub fn recent(&self, n: usize) -> (Vec<String>, Vec<String>) {
        (
            self.undo
                .iter()
                .rev()
                .take(n)
                .map(|s| s.label.clone())
                .collect(),
            self.redo
                .iter()
                .rev()
                .take(n)
                .map(|s| s.label.clone())
                .collect(),
        )
    }

    #[cfg(test)]
    fn labels(&self) -> (Vec<&str>, Vec<&str>) {
        (
            self.undo.iter().map(|s| s.label.as_str()).collect(),
            self.redo.iter().map(|s| s.label.as_str()).collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(label: &str, path: &str) -> Step {
        Step {
            label: label.into(),
            focus: None,
            files: vec![(path.into(), Some("a".into()), Some("b".into()))],
            slots: None,
        }
    }

    #[test]
    fn keeps_the_last_100_and_clears_redo_on_a_new_step() {
        let mut h = History::default();
        for i in 0..105 {
            h.push(step(&i.to_string(), "x"));
        }
        assert_eq!(h.undo.len(), 100);
        assert_eq!(h.undo[0].label, "5");
        let s = h.take_undo().unwrap();
        h.undone(s);
        h.push(step("new", "x"));
        assert!(h.redo.is_empty());
    }

    #[test]
    fn an_outside_change_drops_the_newest_step_touching_it_and_older() {
        let mut h = History::default();
        for (l, p) in [("1", "a"), ("2", "b"), ("3", "a"), ("4", "c")] {
            h.push(step(l, p));
        }
        let s = h.take_undo().unwrap();
        h.undone(s);
        h.changed_outside(&["a".into()]);
        assert_eq!(h.labels(), (vec![], vec!["4"]));
        h.changed_outside(&["c".into()]);
        assert_eq!(h.labels(), (vec![], vec![]));
    }

    #[test]
    fn a_refused_undo_drops_older_steps_and_keeps_the_redo_ones() {
        let mut h = History::default();
        for (l, p) in [("1", "a"), ("2", "b"), ("forget", "c"), ("4", "d")] {
            h.push(step(l, p));
        }
        let s = h.take_undo().unwrap();
        h.undone(s);
        // Undoing "forget" is refused: it and everything older go; "4" can still be redone.
        assert_eq!(h.take_undo().unwrap().label, "forget");
        h.drop_older();
        assert_eq!(h.labels(), (vec![], vec!["4"]));
        let s = h.take_redo().unwrap();
        h.redone(s);
        assert_eq!(h.labels(), (vec!["4"], vec![]));
    }

    #[test]
    fn undo_and_redo_batches_swap_before_and_after() {
        let s = step("x", "p");
        let u = s.changes(true);
        assert_eq!(u[0].text.as_deref(), Some("a"));
        assert_eq!(u[0].base, Some(ic_ipc::version("b")));
        let r = s.changes(false);
        assert_eq!(r[0].text.as_deref(), Some("b"));
        assert_eq!(r[0].base, Some(ic_ipc::version("a")));
    }
}
