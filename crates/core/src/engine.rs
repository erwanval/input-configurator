//! The engine's state as of M0: pass-throughs, pause and resume, the emergency stop and the full
//! release (`SPEC.md` §5.2 Presses, releases and grabs; Emergency stop and failures; Profiles and
//! state). Mappings come with M1; until then a grabbed node is passed through unchanged to its
//! device's virtual device (`--test-grab`).
//!
//! Pure: inputs in, [`Output`]s out, in the order the engine thread must perform them.

use std::collections::{BTreeMap, BTreeSet};

/// A physical device, numbered by the service.
pub type DeviceId = u32;
/// An open evdev node, numbered by the service.
pub type NodeId = u32;

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const SYN_REPORT: u16 = 0;

/// Why remapping is paused, for `status` and, from M1, the notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseReason {
    /// *Pause remapping* (CLI, later the tray and the GUI).
    User,
    EmergencyStop,
    /// 3 abnormal exits within 5 minutes (`SPEC.md` §5.2).
    CrashLoop,
    /// The state file couldn't be read, so the service can't tell whether it was paused.
    UnreadableState,
    /// The state file says paused; the reason isn't kept.
    Saved,
}

impl PauseReason {
    pub fn describe(self) -> &'static str {
        match self {
            PauseReason::User => "paused by the user",
            PauseReason::EmergencyStop => "paused by the emergency stop",
            PauseReason::CrashLoop => "paused after 3 abnormal exits within 5 minutes",
            PauseReason::UnreadableState => "paused: the state file couldn't be read",
            PauseReason::Saved => "paused (saved from an earlier session)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// Pass this node through to its device's virtual device (M0: `--test-grab`).
    PassThrough {
        device: DeviceId,
        node: NodeId,
    },
    /// The engine thread couldn't grab the node (another program holds it): it stays native,
    /// with no retry until it's asked again (`SPEC.md` §5.2).
    GrabFailed(NodeId),
    /// An event read from a node (after the reader's combo check and repeat filter).
    Event {
        node: NodeId,
        ty: u16,
        code: u16,
        value: i32,
    },
    /// The device was unplugged: its nodes are closed.
    DeviceGone(DeviceId),
    Pause,
    Resume,
    EmergencyStop,
    /// A clean exit: a full release, nothing saved.
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// Create the device's virtual device; ready before any of its nodes is grabbed.
    CreateVirtual(DeviceId),
    /// Grab the node once none of its keys is held (`SPEC.md` §5.2).
    Grab(NodeId),
    Emit {
        device: DeviceId,
        ty: u16,
        code: u16,
        value: i32,
    },
    Ungrab(NodeId),
    DestroyVirtual(DeviceId),
    /// Save the paused state in the state file.
    SavePaused(bool),
    /// A full release is complete (what the emergency stop's safety thread waits for).
    Released,
}

#[derive(Debug, Default)]
pub struct Engine {
    paused: Option<PauseReason>,
    /// Pass-throughs asked for, kept across a pause: node → device.
    wanted: BTreeMap<NodeId, DeviceId>,
    grabbed: BTreeSet<NodeId>,
    virtuals: BTreeSet<DeviceId>,
    /// Keys and buttons each virtual device holds pressed.
    held: BTreeMap<DeviceId, BTreeSet<u16>>,
}

impl Engine {
    /// `paused` comes from the state file and the crash-loop guard.
    pub fn new(paused: Option<PauseReason>) -> Engine {
        Engine {
            paused,
            ..Engine::default()
        }
    }

    pub fn paused(&self) -> Option<PauseReason> {
        self.paused
    }

    pub fn grabbed(&self) -> usize {
        self.grabbed.len()
    }

    pub fn handle(&mut self, input: Input) -> Vec<Output> {
        let mut out = Vec::new();
        match input {
            Input::PassThrough { device, node } => {
                self.wanted.insert(node, device);
                self.apply(&mut out);
            }
            Input::GrabFailed(node) => {
                self.grabbed.remove(&node);
                if let Some(device) = self.wanted.remove(&node)
                    && !self.wanted.values().any(|d| *d == device)
                    && self.virtuals.remove(&device)
                {
                    out.push(Output::DestroyVirtual(device));
                }
            }
            Input::Event {
                node,
                ty,
                code,
                value,
            } => self.event(node, ty, code, value, &mut out),
            Input::DeviceGone(device) => {
                self.release_held(Some(device), &mut out);
                let nodes: Vec<NodeId> = self
                    .wanted
                    .iter()
                    .filter(|(_, d)| **d == device)
                    .map(|(n, _)| *n)
                    .collect();
                for n in nodes {
                    self.wanted.remove(&n);
                    self.grabbed.remove(&n); // closed with the device: nothing to ungrab
                }
                if self.virtuals.remove(&device) {
                    out.push(Output::DestroyVirtual(device));
                }
            }
            Input::Pause => {
                self.full_release(&mut out);
                if self.paused.is_none() {
                    self.paused = Some(PauseReason::User);
                    out.push(Output::SavePaused(true));
                }
            }
            Input::Resume => {
                if self.paused.take().is_some() {
                    out.push(Output::SavePaused(false));
                    self.apply(&mut out);
                }
            }
            Input::EmergencyStop => {
                self.full_release(&mut out);
                self.paused = Some(PauseReason::EmergencyStop);
                out.push(Output::SavePaused(true));
                out.push(Output::Released);
            }
            Input::Exit => {
                self.full_release(&mut out);
                self.wanted.clear();
                out.push(Output::Released);
            }
        }
        out
    }

    /// Grabs what is wanted, unless paused. Each virtual device comes before its first grab.
    fn apply(&mut self, out: &mut Vec<Output>) {
        if self.paused.is_some() {
            return;
        }
        for (&node, &device) in &self.wanted {
            if self.grabbed.contains(&node) {
                continue;
            }
            if self.virtuals.insert(device) {
                out.push(Output::CreateVirtual(device));
            }
            self.grabbed.insert(node);
            out.push(Output::Grab(node));
        }
    }

    fn event(&mut self, node: NodeId, ty: u16, code: u16, value: i32, out: &mut Vec<Output>) {
        if !self.grabbed.contains(&node) {
            return; // the desktop gets it from the real device
        }
        let Some(&device) = self.wanted.get(&node) else {
            return;
        };
        if ty == EV_KEY {
            let held = self.held.entry(device).or_default();
            match value {
                1 => {
                    held.insert(code);
                }
                0 => {
                    held.remove(&code);
                }
                _ => return, // kernel repeat is never passed on (`SPEC.md` §5.2)
            }
        }
        out.push(Output::Emit {
            device,
            ty,
            code,
            value,
        });
    }

    /// Releases what the virtual devices hold: one device, or all of them.
    fn release_held(&mut self, only: Option<DeviceId>, out: &mut Vec<Output>) {
        let devices: Vec<DeviceId> = self
            .held
            .keys()
            .copied()
            .filter(|d| only.is_none_or(|o| o == *d))
            .collect();
        for device in devices {
            let codes = self.held.remove(&device).unwrap_or_default();
            if codes.is_empty() || !self.virtuals.contains(&device) {
                continue;
            }
            for code in codes {
                out.push(Output::Emit {
                    device,
                    ty: EV_KEY,
                    code,
                    value: 0,
                });
            }
            out.push(Output::Emit {
                device,
                ty: EV_SYN,
                code: SYN_REPORT,
                value: 0,
            });
        }
    }

    /// The full release (`SPEC.md` §5.2), as far as M0 goes: release what the virtual devices
    /// hold, ungrab every node, destroy the virtual devices. Macros, repeats, the G910, DPI and
    /// the helper join it in M1 and M2. Pass-throughs asked for are kept for a resume.
    fn full_release(&mut self, out: &mut Vec<Output>) {
        self.release_held(None, out);
        for node in std::mem::take(&mut self.grabbed) {
            out.push(Output::Ungrab(node));
        }
        for device in std::mem::take(&mut self.virtuals) {
            out.push(Output::DestroyVirtual(device));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: u16 = 30;
    const BTN_LEFT: u16 = 0x110;

    fn key(node: NodeId, code: u16, value: i32) -> Input {
        Input::Event {
            node,
            ty: EV_KEY,
            code,
            value,
        }
    }
    fn emit(device: DeviceId, code: u16, value: i32) -> Output {
        Output::Emit {
            device,
            ty: EV_KEY,
            code,
            value,
        }
    }
    const SYN: fn(DeviceId) -> Output = |device| Output::Emit {
        device,
        ty: EV_SYN,
        code: SYN_REPORT,
        value: 0,
    };

    #[test]
    fn pass_through_creates_the_virtual_device_before_the_grab() {
        let mut e = Engine::new(None);
        assert_eq!(
            e.handle(Input::PassThrough {
                device: 1,
                node: 10
            }),
            vec![Output::CreateVirtual(1), Output::Grab(10)]
        );
        // A second node of the same device reuses its virtual device.
        assert_eq!(
            e.handle(Input::PassThrough {
                device: 1,
                node: 11
            }),
            vec![Output::Grab(11)]
        );
        assert_eq!(e.handle(key(10, KEY_A, 1)), vec![emit(1, KEY_A, 1)]);
        // Kernel repeat is dropped; other nodes aren't touched.
        assert!(e.handle(key(10, KEY_A, 2)).is_empty());
        assert!(e.handle(key(99, KEY_A, 1)).is_empty());
    }

    #[test]
    fn pause_is_a_full_release_and_is_saved() {
        let mut e = Engine::new(None);
        e.handle(Input::PassThrough {
            device: 1,
            node: 10,
        });
        e.handle(key(10, KEY_A, 1));
        e.handle(key(10, BTN_LEFT, 1));
        e.handle(key(10, BTN_LEFT, 0));
        assert_eq!(
            e.handle(Input::Pause),
            vec![
                emit(1, KEY_A, 0),
                SYN(1),
                Output::Ungrab(10),
                Output::DestroyVirtual(1),
                Output::SavePaused(true),
            ]
        );
        assert_eq!(e.paused(), Some(PauseReason::User));
        assert_eq!(e.grabbed(), 0);
        // Paused: events pass natively, a new pass-through waits for the resume.
        assert!(e.handle(key(10, KEY_A, 1)).is_empty());
        assert!(
            e.handle(Input::PassThrough {
                device: 2,
                node: 20
            })
            .is_empty()
        );
        // Pausing again changes nothing.
        assert!(e.handle(Input::Pause).is_empty());
        assert_eq!(
            e.handle(Input::Resume),
            vec![
                Output::SavePaused(false),
                Output::CreateVirtual(1),
                Output::Grab(10),
                Output::CreateVirtual(2),
                Output::Grab(20),
            ]
        );
        assert!(e.handle(Input::Resume).is_empty());
    }

    #[test]
    fn emergency_stop_releases_pauses_and_signals_even_when_already_paused() {
        let mut e = Engine::new(None);
        e.handle(Input::PassThrough {
            device: 1,
            node: 10,
        });
        e.handle(key(10, KEY_A, 1));
        assert_eq!(
            e.handle(Input::EmergencyStop),
            vec![
                emit(1, KEY_A, 0),
                SYN(1),
                Output::Ungrab(10),
                Output::DestroyVirtual(1),
                Output::SavePaused(true),
                Output::Released,
            ]
        );
        assert_eq!(e.paused(), Some(PauseReason::EmergencyStop));
        let mut e = Engine::new(Some(PauseReason::Saved));
        assert_eq!(
            e.handle(Input::EmergencyStop),
            vec![Output::SavePaused(true), Output::Released]
        );
    }

    #[test]
    fn started_paused_grabs_nothing_until_resumed() {
        let mut e = Engine::new(Some(PauseReason::CrashLoop));
        assert!(
            e.handle(Input::PassThrough {
                device: 1,
                node: 10
            })
            .is_empty()
        );
        assert_eq!(e.grabbed(), 0);
        assert_eq!(
            e.handle(Input::Resume),
            vec![
                Output::SavePaused(false),
                Output::CreateVirtual(1),
                Output::Grab(10)
            ]
        );
    }

    #[test]
    fn exit_releases_without_saving() {
        let mut e = Engine::new(None);
        e.handle(Input::PassThrough {
            device: 1,
            node: 10,
        });
        assert_eq!(
            e.handle(Input::Exit),
            vec![
                Output::Ungrab(10),
                Output::DestroyVirtual(1),
                Output::Released
            ]
        );
        assert_eq!(e.paused(), None);
    }

    #[test]
    fn an_unplugged_device_releases_what_it_held() {
        let mut e = Engine::new(None);
        e.handle(Input::PassThrough {
            device: 1,
            node: 10,
        });
        e.handle(Input::PassThrough {
            device: 2,
            node: 20,
        });
        e.handle(key(10, KEY_A, 1));
        e.handle(key(20, KEY_A, 1));
        assert_eq!(
            e.handle(Input::DeviceGone(1)),
            vec![emit(1, KEY_A, 0), SYN(1), Output::DestroyVirtual(1)]
        );
        assert_eq!(e.grabbed(), 1);
        // The other device still holds its key until a full release.
        assert_eq!(e.handle(Input::Pause)[..2], [emit(2, KEY_A, 0), SYN(2)]);
    }

    #[test]
    fn a_failed_grab_leaves_the_node_native() {
        let mut e = Engine::new(None);
        e.handle(Input::PassThrough {
            device: 1,
            node: 10,
        });
        assert_eq!(
            e.handle(Input::GrabFailed(10)),
            vec![Output::DestroyVirtual(1)]
        );
        assert!(e.handle(key(10, KEY_A, 1)).is_empty());
        assert_eq!(e.grabbed(), 0);
        // Not retried by a pause and resume.
        e.handle(Input::Pause);
        assert_eq!(e.handle(Input::Resume), vec![Output::SavePaused(false)]);
    }
}
