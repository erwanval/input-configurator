//! A mouse's DPI (`SPEC.md` §5.1 DPI, §5.2 Behaviours): its own DPI, the stages of its slot,
//! the DPI the active preset and the buttons chose, and the stage holds. Pure: the session asks
//! [`Dpi::wanted`] after every change and writes the mouse when the answer changes.

use ic_model::mapping::DpiAction;

/// One mouse's DPI state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dpi {
    /// Read from the mouse when it connected (or kept in `$XDG_RUNTIME_DIR` across a restart).
    pub own: Option<u32>,
    /// The DPI outside holds: the active preset's starting stage, or what a button set. `None`
    /// is the mouse's own DPI.
    base: Option<Base>,
    /// Held *Hold for DPI stage* buttons, oldest first: (node, code, DPI).
    holds: Vec<(u32, u16, u32)>,
    /// The DPI last written (or read): writes happen only on a change.
    pub applied: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Base {
    dpi: u32,
    /// The stage it came from, so editing that stage's value applies at once; `None` once the
    /// stage is gone or for a DPI that isn't a stage.
    stage: Option<usize>,
}

/// The stage a number points at: past the last one, the last one (`SPEC.md` §5.1 DPI).
fn stage_index(stages: &[u32], n: u32) -> Option<usize> {
    if stages.is_empty() {
        return None;
    }
    Some((n.max(1) as usize - 1).min(stages.len() - 1))
}

impl Dpi {
    /// The stages of the slot: its own, or the automatic one (the mouse's own DPI).
    pub fn stages(&self, configured: Option<&[u32]>) -> Vec<u32> {
        match configured {
            Some(s) if !s.is_empty() => s.to_vec(),
            _ => self.own.into_iter().collect(),
        }
    }

    /// The preset became active (or a profile was selected): its starting stage, or the
    /// mouse's own DPI. A hold in progress keeps going; this is what its release returns to.
    pub fn start(&mut self, stages: &[u32], start_stage: Option<u32>) {
        self.base = start_stage
            .and_then(|n| stage_index(stages, n))
            .map(|i| Base {
                dpi: stages[i],
                stage: Some(i),
            });
    }

    /// The stages changed (device settings edited): the stage in use takes its new value; a
    /// stage in use that's gone keeps the current DPI until the next DPI action or preset.
    pub fn stages_changed(&mut self, stages: &[u32]) {
        if let Some(b) = &mut self.base
            && let Some(i) = b.stage
        {
            match stages.get(i) {
                Some(&v) => b.dpi = v,
                None => b.stage = None,
            }
        }
    }

    /// *Set DPI stage*, *Next / previous stage*: changes the DPI outside holds (during a hold,
    /// the value its release returns to). The new DPI and its stage number, for the
    /// notification.
    pub fn act(&mut self, action: &DpiAction, stages: &[u32]) -> Option<(u32, usize)> {
        let current = self.base_dpi()?;
        let i = match action {
            DpiAction::Set(n) => stage_index(stages, *n)?,
            DpiAction::Next | DpiAction::Previous if stages.is_empty() => return None,
            DpiAction::Next => match self.base.and_then(|b| b.stage) {
                Some(i) if stages.get(i) == Some(&current) => (i + 1) % stages.len(),
                // From a DPI that isn't a stage: the lowest stage above it, else the lowest.
                _ => lowest(stages, |v| v > current).or_else(|| lowest(stages, |_| true))?,
            },
            DpiAction::Previous => match self.base.and_then(|b| b.stage) {
                Some(i) if stages.get(i) == Some(&current) => (i + stages.len() - 1) % stages.len(),
                // The highest stage below it, else the highest.
                _ => highest(stages, |v| v < current).or_else(|| highest(stages, |_| true))?,
            },
            DpiAction::Hold(_) => return None,
        };
        self.base = Some(Base {
            dpi: stages[i],
            stage: Some(i),
        });
        Some((stages[i], i + 1))
    }

    /// A *Hold for DPI stage* button pressed or released (`SPEC.md` §5.2 Behaviours: holds
    /// stack, the latest one applies).
    pub fn hold(&mut self, node: u32, code: u16, stage: u32, on: bool, stages: &[u32]) {
        self.holds.retain(|(n, c, _)| (*n, *c) != (node, code));
        if on && let Some(i) = stage_index(stages, stage) {
            self.holds.push((node, code, stages[i]));
        }
    }

    /// Every source stops (pause, emergency stop, suspend, unplug): holds end, and the DPI
    /// outside them stays for when remapping resumes.
    pub fn end_holds(&mut self) {
        self.holds.clear();
    }

    fn base_dpi(&self) -> Option<u32> {
        self.base.map(|b| b.dpi).or(self.own)
    }

    /// The DPI the mouse should be on: the latest hold, else the base; the mouse's own DPI
    /// while remapping isn't active.
    pub fn wanted(&self, active: bool) -> Option<u32> {
        if !active {
            return self.own;
        }
        self.holds
            .last()
            .map(|(_, _, d)| *d)
            .or_else(|| self.base_dpi())
    }
}

fn lowest(stages: &[u32], keep: impl Fn(u32) -> bool) -> Option<usize> {
    (0..stages.len())
        .filter(|&i| keep(stages[i]))
        .min_by_key(|&i| stages[i])
}

fn highest(stages: &[u32], keep: impl Fn(u32) -> bool) -> Option<usize> {
    (0..stages.len())
        .filter(|&i| keep(stages[i]))
        .max_by_key(|&i| stages[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAGES: [u32; 3] = [800, 1800, 3200];

    fn mouse(own: u32) -> Dpi {
        Dpi {
            own: Some(own),
            ..Dpi::default()
        }
    }

    #[test]
    fn the_preset_starts_on_its_stage_or_the_mouse_s_own_dpi() {
        let mut d = mouse(1000);
        assert_eq!(d.wanted(true), Some(1000));
        d.start(&STAGES, Some(2));
        assert_eq!(d.wanted(true), Some(1800));
        // A stage past the last one is the last one.
        d.start(&STAGES, Some(9));
        assert_eq!(d.wanted(true), Some(3200));
        d.start(&STAGES, None);
        assert_eq!(d.wanted(true), Some(1000));
        // Paused: the mouse's own DPI.
        d.start(&STAGES, Some(1));
        assert_eq!(d.wanted(false), Some(1000));
    }

    #[test]
    fn next_and_previous_wrap_and_start_from_a_dpi_that_isn_t_a_stage() {
        let mut d = mouse(1000);
        // From 1000: the lowest stage above it, 1800 (stage 2).
        assert_eq!(d.act(&DpiAction::Next, &STAGES), Some((1800, 2)));
        assert_eq!(d.act(&DpiAction::Next, &STAGES), Some((3200, 3)));
        assert_eq!(d.act(&DpiAction::Next, &STAGES), Some((800, 1)));
        assert_eq!(d.act(&DpiAction::Previous, &STAGES), Some((3200, 3)));
        let mut d = mouse(5000);
        assert_eq!(d.act(&DpiAction::Next, &STAGES), Some((800, 1)));
        let mut d = mouse(500);
        assert_eq!(d.act(&DpiAction::Previous, &STAGES), Some((3200, 3)));
        let mut d = mouse(1000);
        assert_eq!(d.act(&DpiAction::Previous, &STAGES), Some((800, 1)));
    }

    #[test]
    fn holds_stack_and_return_to_the_dpi_before_the_first() {
        let mut d = mouse(1000);
        d.start(&STAGES, Some(1));
        d.hold(1, 10, 3, true, &STAGES);
        assert_eq!(d.wanted(true), Some(3200));
        d.hold(1, 11, 2, true, &STAGES);
        assert_eq!(d.wanted(true), Some(1800));
        // Releasing the older one: the latest still applies.
        d.hold(1, 10, 3, false, &STAGES);
        assert_eq!(d.wanted(true), Some(1800));
        // A Set during a hold changes the return value, not the current DPI.
        d.act(&DpiAction::Set(3), &STAGES);
        assert_eq!(d.wanted(true), Some(1800));
        d.hold(1, 11, 2, false, &STAGES);
        assert_eq!(d.wanted(true), Some(3200));
        // A preset switch during a hold sets the return value to its starting stage.
        d.hold(1, 10, 1, true, &STAGES);
        d.start(&STAGES, None);
        assert_eq!(d.wanted(true), Some(800));
        d.hold(1, 10, 1, false, &STAGES);
        assert_eq!(d.wanted(true), Some(1000));
    }

    #[test]
    fn a_pause_ends_holds_and_resuming_restores_what_their_release_would_have() {
        let mut d = mouse(1000);
        d.act(&DpiAction::Set(2), &STAGES);
        d.hold(1, 10, 3, true, &STAGES);
        d.end_holds();
        assert_eq!(d.wanted(false), Some(1000));
        assert_eq!(d.wanted(true), Some(1800));
    }

    #[test]
    fn editing_the_stage_in_use_applies_and_deleting_it_keeps_the_dpi() {
        let mut d = mouse(1000);
        d.act(&DpiAction::Set(3), &STAGES);
        d.stages_changed(&[800, 1800, 3600]);
        assert_eq!(d.wanted(true), Some(3600));
        d.stages_changed(&[800, 1800]);
        assert_eq!(d.wanted(true), Some(3600));
        // From a DPI that's no longer a stage, next goes to the lowest stage above it.
        assert_eq!(d.act(&DpiAction::Next, &[800, 1800]), Some((800, 1)));
    }

    #[test]
    fn without_stages_the_automatic_one_is_the_mouse_s_own_dpi() {
        let d = mouse(1200);
        assert_eq!(d.stages(None), [1200]);
        assert_eq!(d.stages(Some(&[])), [1200]);
        assert_eq!(d.stages(Some(&STAGES)), STAGES);
    }
}
