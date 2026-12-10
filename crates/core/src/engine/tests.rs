use super::*;

const KEY_A: u16 = 30;
const KEY_B: u16 = 48;
const KEY_C: u16 = 46;
const KEY_LEFTCTRL: u16 = 29;
const KEY_R: u16 = 19;
const BTN_LEFT: u16 = 0x110;
const BTN_SIDE: u16 = 0x113;
const REL_X: u16 = 0;

fn ms(v: u64) -> Duration {
    Duration::from_millis(v)
}

/// An engine with a clock, and helpers that read its outputs.
struct T {
    e: Engine,
    now: Duration,
}

impl T {
    fn new() -> T {
        T {
            e: Engine::new(None, 7),
            now: Duration::ZERO,
        }
    }

    fn at(&mut self, t: u64) -> &mut T {
        assert!(ms(t) >= self.now, "time goes forward");
        self.now = ms(t);
        self
    }

    fn send(&mut self, input: Input) -> Vec<Output> {
        self.e.handle(input, self.now)
    }

    /// Plans node 10 of device 1 with these bindings, grabbed.
    fn plan(&mut self, bindings: &[(InputKey, Binding)]) -> Vec<Output> {
        self.plan_node(10, bindings)
    }

    fn plan_node(&mut self, node: NodeId, bindings: &[(InputKey, Binding)]) -> Vec<Output> {
        self.send(Input::Node {
            node,
            device: 1,
            plan: NodePlan {
                grab: true,
                bindings: bindings.iter().cloned().collect(),
                hires_wheel: true,
                hires_hwheel: true,
                vendor: false,
                pad: None,
            },
        })
    }

    /// One key event and its report.
    fn key(&mut self, code: u16, value: i32) -> Vec<Output> {
        self.key_on(10, code, value)
    }

    fn key_on(&mut self, node: NodeId, code: u16, value: i32) -> Vec<Output> {
        let mut o = self.send(ev(node, EV_KEY, code, value));
        o.extend(self.send(ev(node, EV_SYN, SYN_REPORT, 0)));
        o
    }

    /// Runs every deadline up to `t`: what was emitted, with its time in ms.
    fn run(&mut self, t: u64) -> Vec<(u64, Output)> {
        let mut log = Vec::new();
        while let Some(d) = self.e.next_deadline() {
            if d > ms(t) {
                break;
            }
            self.now = d.max(self.now);
            let at = self.now.as_millis() as u64;
            log.extend(self.send(Input::Tick).into_iter().map(|o| (at, o)));
        }
        self.now = ms(t);
        log
    }
}

fn ev(node: NodeId, ty: u16, code: u16, value: i32) -> Input {
    Input::Event {
        node,
        ty,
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

fn syn(device: DeviceId) -> Output {
    Output::Emit {
        device,
        ty: EV_SYN,
        code: SYN_REPORT,
        value: 0,
    }
}

fn rel(code: u16, value: i32) -> Output {
    Output::Emit {
        device: 1,
        ty: EV_REL,
        code,
        value,
    }
}

/// Key emits only: (code, value).
fn keys(o: &[Output]) -> Vec<(u16, i32)> {
    o.iter()
        .filter_map(|o| match *o {
            Output::Emit {
                ty: EV_KEY,
                code,
                value,
                ..
            } => Some((code, value)),
            _ => None,
        })
        .collect()
}

/// Key emits with their time: (ms, code, value).
fn timed(log: &[(u64, Output)]) -> Vec<(u64, u16, i32)> {
    log.iter()
        .filter_map(|(t, o)| match *o {
            Output::Emit {
                ty: EV_KEY,
                code,
                value,
                ..
            } => Some((*t, code, value)),
            _ => None,
        })
        .collect()
}

fn bind(out: Out, behaviour: Behaviour, interval: Millis) -> Binding {
    Binding {
        out,
        behaviour,
        interval,
    }
}

fn to_keys(k: &[u16]) -> Binding {
    bind(Out::Keys(k.to_vec()), Behaviour::Normal, Millis::Fixed(100))
}

fn k(code: u16) -> InputKey {
    InputKey::key(code)
}

// --- From M0: pass-through, pause, the emergency stop, the full release ---------------------

#[test]
fn pass_through_creates_the_virtual_device_before_the_grab() {
    let mut t = T::new();
    assert_eq!(
        t.plan(&[]),
        vec![Output::CreateVirtual(1), Output::Grab(10)]
    );
    // A second node of the same device reuses its virtual device.
    assert_eq!(t.plan_node(11, &[]), vec![Output::Grab(11)]);
    assert_eq!(t.key(KEY_A, 1), vec![emit(1, KEY_A, 1), syn(1)]);
    // Kernel repeat is dropped; other nodes aren't touched.
    assert_eq!(t.key(KEY_A, 2), vec![]);
    assert_eq!(t.key_on(99, KEY_A, 1), vec![]);
}

#[test]
fn pause_is_a_full_release_and_is_saved() {
    let mut t = T::new();
    t.plan(&[]);
    t.key(KEY_A, 1);
    t.key(BTN_LEFT, 1);
    t.key(BTN_LEFT, 0);
    assert_eq!(
        t.send(Input::Pause),
        vec![
            emit(1, KEY_A, 0),
            syn(1),
            Output::Ungrab(10),
            Output::DestroyVirtual(1),
            Output::SavePaused(true),
        ]
    );
    assert_eq!(t.e.paused(), Some(PauseReason::User));
    assert_eq!(t.e.grabbed(), 0);
    // Paused: events pass natively, a new plan waits for the resume.
    assert_eq!(t.key(KEY_A, 1), vec![]);
    assert_eq!(
        t.send(Input::Node {
            node: 20,
            device: 2,
            plan: NodePlan::pass_through(true, true)
        }),
        vec![]
    );
    assert_eq!(
        t.send(Input::Pause),
        vec![],
        "pausing again changes nothing"
    );
    assert_eq!(
        t.send(Input::Resume),
        vec![
            Output::SavePaused(false),
            Output::CreateVirtual(1),
            Output::Grab(10),
            Output::CreateVirtual(2),
            Output::Grab(20),
        ]
    );
    assert_eq!(t.send(Input::Resume), vec![]);
    // The release of a key pressed before the pause was never seen as a press: dropped.
    assert_eq!(t.key(KEY_A, 0), vec![]);
}

#[test]
fn emergency_stop_releases_pauses_and_signals_even_when_already_paused() {
    let mut t = T::new();
    t.plan(&[]);
    t.key(KEY_A, 1);
    assert_eq!(
        t.send(Input::EmergencyStop),
        vec![
            emit(1, KEY_A, 0),
            syn(1),
            Output::Ungrab(10),
            Output::SavePaused(true),
            Output::Released,
            Output::DestroyVirtual(1),
        ],
        "the virtual devices are destroyed after the deadline's release"
    );
    assert_eq!(t.e.paused(), Some(PauseReason::EmergencyStop));
    let mut e = Engine::new(Some(PauseReason::Saved), 1);
    assert_eq!(
        e.handle(Input::EmergencyStop, Duration::ZERO),
        vec![Output::SavePaused(true), Output::Released]
    );
}

#[test]
fn started_paused_grabs_nothing_until_resumed() {
    let mut e = Engine::new(Some(PauseReason::CrashLoop), 1);
    let plan = Input::Node {
        node: 10,
        device: 1,
        plan: NodePlan::pass_through(true, true),
    };
    assert_eq!(e.handle(plan, Duration::ZERO), vec![]);
    assert_eq!(e.grabbed(), 0);
    assert_eq!(
        e.handle(Input::Resume, Duration::ZERO),
        vec![
            Output::SavePaused(false),
            Output::CreateVirtual(1),
            Output::Grab(10)
        ]
    );
}

#[test]
fn exit_releases_without_saving() {
    let mut t = T::new();
    t.plan(&[]);
    assert_eq!(
        t.send(Input::Exit),
        vec![
            Output::Ungrab(10),
            Output::DestroyVirtual(1),
            Output::Released
        ]
    );
    assert_eq!(t.e.paused(), None);
}

#[test]
fn an_unplugged_device_releases_what_it_held() {
    let mut t = T::new();
    t.plan(&[]);
    t.send(Input::Node {
        node: 20,
        device: 2,
        plan: NodePlan::pass_through(true, true),
    });
    t.key(KEY_A, 1);
    let mut o = t.send(ev(20, EV_KEY, KEY_A, 1));
    o.extend(t.send(ev(20, EV_SYN, SYN_REPORT, 0)));
    assert_eq!(o, vec![emit(2, KEY_A, 1), syn(2)]);
    assert_eq!(
        t.send(Input::DeviceGone(1)),
        vec![emit(1, KEY_A, 0), syn(1), Output::DestroyVirtual(1)]
    );
    assert_eq!(t.e.grabbed(), 1);
    // The other device still holds its key until a full release.
    assert_eq!(t.send(Input::Pause)[..2], [emit(2, KEY_A, 0), syn(2)]);
}

#[test]
fn a_failed_grab_stays_native_and_is_retried_on_resume() {
    let mut t = T::new();
    t.plan(&[]);
    assert_eq!(
        t.send(Input::GrabFailed(10)),
        vec![Output::DestroyVirtual(1)]
    );
    assert_eq!(t.key(KEY_A, 1), vec![]);
    assert_eq!(t.e.grabbed(), 0);
    assert_eq!(t.send(Input::Tick), vec![], "never retried in a loop");
    t.send(Input::Pause);
    assert_eq!(
        t.send(Input::Resume),
        vec![
            Output::SavePaused(false),
            Output::CreateVirtual(1),
            Output::Grab(10)
        ],
        "retried on resume (SPEC 5.2)"
    );
    t.send(Input::GrabFailed(10));
    assert_eq!(
        t.plan(&[]),
        vec![Output::CreateVirtual(1), Output::Grab(10)],
        "and with the next plan"
    );
}

// --- Keys, shortcuts and reports ------------------------------------------------------------

#[test]
fn a_key_mapped_to_another_key() {
    let mut t = T::new();
    t.plan(&[(k(KEY_A), to_keys(&[KEY_B]))]);
    // The press is written at once; the report ends with the device's own SYN_REPORT.
    assert_eq!(t.send(ev(10, EV_KEY, KEY_A, 1)), vec![emit(1, KEY_B, 1)]);
    assert_eq!(t.send(ev(10, EV_SYN, SYN_REPORT, 0)), vec![syn(1)]);
    assert_eq!(t.key(KEY_A, 0), vec![emit(1, KEY_B, 0), syn(1)]);
    // Other keys pass through.
    assert_eq!(keys(&t.key(KEY_C, 1)), [(KEY_C, 1)]);
}

#[test]
fn pointer_motion_keeps_its_report() {
    let mut t = T::new();
    t.plan(&[(k(BTN_SIDE), to_keys(&[KEY_B]))]);
    let mut o = t.send(ev(10, EV_REL, REL_X, 3));
    o.extend(t.send(ev(10, EV_REL, 1, -2)));
    o.extend(t.send(ev(10, EV_SYN, SYN_REPORT, 0)));
    assert_eq!(o, vec![rel(REL_X, 3), rel(1, -2), syn(1)]);
    // Scan codes aren't in the virtual devices' set.
    assert_eq!(t.send(ev(10, 4, 4, 0x90004)), vec![]);
}

#[test]
fn a_shortcut_presses_and_releases_5_ms_apart_in_separate_reports() {
    let mut t = T::new();
    t.plan(&[(k(BTN_SIDE), to_keys(&[KEY_LEFTCTRL, KEY_C]))]);
    assert_eq!(t.key(BTN_SIDE, 1), vec![emit(1, KEY_LEFTCTRL, 1), syn(1)]);
    let log = t.run(4);
    assert_eq!(log, vec![]);
    let log = t.run(5);
    assert_eq!(log, vec![(5, emit(1, KEY_C, 1)), (5, syn(1))]);
    t.at(100);
    assert_eq!(t.key(BTN_SIDE, 0), vec![emit(1, KEY_C, 0), syn(1)]);
    assert_eq!(timed(&t.run(200)), [(105, KEY_LEFTCTRL, 0)]);
}

#[test]
fn a_quick_tap_still_sends_the_whole_shortcut() {
    let mut t = T::new();
    t.plan(&[(k(BTN_SIDE), to_keys(&[KEY_LEFTCTRL, KEY_C]))]);
    t.key(BTN_SIDE, 1);
    t.at(1);
    assert_eq!(
        t.key(BTN_SIDE, 0),
        vec![],
        "the release waits for the presses"
    );
    assert_eq!(
        timed(&t.run(100)),
        [(5, KEY_C, 1), (10, KEY_C, 0), (15, KEY_LEFTCTRL, 0)]
    );
}

#[test]
fn a_late_wake_up_still_sends_separate_reports() {
    let mut t = T::new();
    t.plan(&[(k(BTN_SIDE), to_keys(&[KEY_LEFTCTRL, KEY_C]))]);
    t.key(BTN_SIDE, 1);
    t.at(1);
    t.key(BTN_SIDE, 0);
    t.at(50);
    assert_eq!(
        t.send(Input::Tick),
        vec![
            emit(1, KEY_C, 1),
            syn(1),
            emit(1, KEY_C, 0),
            syn(1),
            emit(1, KEY_LEFTCTRL, 0),
            syn(1)
        ]
    );
}

#[test]
fn outputs_are_reference_counted() {
    let mut t = T::new();
    t.plan(&[
        (k(KEY_A), to_keys(&[KEY_LEFTCTRL])),
        (k(KEY_B), to_keys(&[KEY_LEFTCTRL])),
    ]);
    assert_eq!(keys(&t.key(KEY_A, 1)), [(KEY_LEFTCTRL, 1)]);
    assert_eq!(keys(&t.key(KEY_B, 1)), []);
    assert_eq!(keys(&t.key(KEY_A, 0)), [], "Ctrl stays held");
    // A key passed through combines the same way.
    assert_eq!(keys(&t.key(KEY_LEFTCTRL, 1)), []);
    assert_eq!(keys(&t.key(KEY_B, 0)), []);
    assert_eq!(keys(&t.key(KEY_LEFTCTRL, 0)), [(KEY_LEFTCTRL, 0)]);
}

#[test]
fn disabled_swallows_the_input() {
    let mut t = T::new();
    t.plan(&[(
        k(KEY_A),
        bind(Out::Nothing, Behaviour::Normal, Millis::Fixed(100)),
    )]);
    assert_eq!(t.key(KEY_A, 1), vec![]);
    assert_eq!(t.key(KEY_A, 0), vec![]);
}

#[test]
fn a_release_goes_to_whatever_handled_the_press() {
    let mut t = T::new();
    t.plan(&[(k(KEY_A), to_keys(&[KEY_B]))]);
    t.key(KEY_A, 1);
    // The mapping changes while A is held: B stays held until A's release, then is released.
    t.plan(&[(k(KEY_A), to_keys(&[KEY_C]))]);
    assert_eq!(keys(&t.key(KEY_A, 0)), [(KEY_B, 0)]);
    assert_eq!(keys(&t.key(KEY_A, 1)), [(KEY_C, 1)]);
}

// --- Behaviours -----------------------------------------------------------------------------

#[test]
fn turbo_presses_at_once_then_on_a_fixed_schedule() {
    let mut t = T::new();
    t.plan(&[(
        k(KEY_A),
        bind(Out::Keys(vec![KEY_R]), Behaviour::Turbo, Millis::Fixed(100)),
    )]);
    assert_eq!(
        keys(&t.key(KEY_A, 1)),
        [(KEY_R, 1)],
        "the first press is immediate"
    );
    assert_eq!(
        timed(&t.run(320)),
        [
            (50, KEY_R, 0),
            (100, KEY_R, 1),
            (150, KEY_R, 0),
            (200, KEY_R, 1),
            (250, KEY_R, 0),
            (300, KEY_R, 1)
        ]
    );
    assert_eq!(
        keys(&t.key(KEY_A, 0)),
        [(KEY_R, 0)],
        "stops at once, releasing what it held"
    );
    assert_eq!(t.run(1000), vec![]);
    assert_eq!(t.e.next_deadline(), None);
}

#[test]
fn a_late_turbo_keeps_its_schedule() {
    let mut t = T::new();
    t.plan(&[(
        k(KEY_A),
        bind(Out::Keys(vec![KEY_R]), Behaviour::Turbo, Millis::Fixed(100)),
    )]);
    t.key(KEY_A, 1);
    // Woken 30 ms late for the release at 50, then on time.
    t.at(80);
    assert_eq!(keys(&t.send(Input::Tick)), [(KEY_R, 0)]);
    assert_eq!(
        timed(&t.run(200)),
        [(100, KEY_R, 1), (150, KEY_R, 0), (200, KEY_R, 1)]
    );
    // A wake-up after several missed cycles doesn't play them in a burst.
    t.at(560);
    assert_eq!(
        keys(&t.send(Input::Tick)),
        [(KEY_R, 0)],
        "only the release that was due"
    );
    assert_eq!(t.e.next_deadline(), Some(ms(600)));
}

#[test]
fn a_random_interval_is_drawn_for_every_repetition() {
    let mut t = T::new();
    t.plan(&[(
        k(KEY_A),
        bind(
            Out::Keys(vec![KEY_R]),
            Behaviour::Turbo,
            Millis::Range(90, 110),
        ),
    )]);
    t.key(KEY_A, 1);
    let log = timed(&t.run(5000));
    let downs: Vec<u64> = log.iter().filter(|e| e.2 == 1).map(|e| e.0).collect();
    let periods: Vec<u64> = std::iter::once(0)
        .chain(downs.iter().copied())
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| w[1] - w[0])
        .collect();
    assert!(
        periods.iter().all(|p| (90..=110).contains(p)),
        "{periods:?}"
    );
    assert!(periods.iter().any(|p| *p != periods[0]), "not all the same");
    // Each press lasts half of its period.
    let ups: Vec<u64> = log.iter().filter(|e| e.2 == 0).map(|e| e.0).collect();
    let starts: Vec<u64> = std::iter::once(0).chain(downs.iter().copied()).collect();
    for (i, up) in ups.iter().take(downs.len()).enumerate() {
        let half = (starts[i + 1] - starts[i]) / 2;
        assert!(
            up - starts[i] == half || up - starts[i] + 1 == half,
            "press {i}: {log:?}"
        );
    }
}

#[test]
fn a_turbo_shortcut_sends_each_repetition_as_a_shortcut() {
    let mut t = T::new();
    let ctrl_c = Out::Keys(vec![KEY_LEFTCTRL, KEY_C]);
    t.plan(&[(
        k(BTN_SIDE),
        bind(ctrl_c, Behaviour::Turbo, Millis::Fixed(50)),
    )]);
    t.key(BTN_SIDE, 1);
    assert_eq!(
        timed(&t.run(60)),
        [
            (5, KEY_C, 1),
            (25, KEY_C, 0),
            (30, KEY_LEFTCTRL, 0),
            (50, KEY_LEFTCTRL, 1),
            (55, KEY_C, 1)
        ]
    );
}

#[test]
fn toggle_holds_until_pressed_again() {
    let mut t = T::new();
    t.plan(&[(
        k(KEY_A),
        bind(
            Out::Keys(vec![KEY_R]),
            Behaviour::Toggle,
            Millis::Fixed(100),
        ),
    )]);
    assert_eq!(keys(&t.key(KEY_A, 1)), [(KEY_R, 1)]);
    assert_eq!(keys(&t.key(KEY_A, 0)), []);
    t.at(500);
    assert_eq!(keys(&t.key(KEY_A, 1)), [(KEY_R, 0)]);
    assert_eq!(keys(&t.key(KEY_A, 0)), []);
    assert_eq!(keys(&t.key(KEY_A, 1)), [(KEY_R, 1)], "and starts again");
}

#[test]
fn toggle_turbo_repeats_until_pressed_again() {
    let mut t = T::new();
    t.plan(&[(
        k(KEY_A),
        bind(
            Out::Keys(vec![KEY_R]),
            Behaviour::ToggleTurbo,
            Millis::Fixed(40),
        ),
    )]);
    t.key(KEY_A, 1);
    t.at(10);
    t.key(KEY_A, 0);
    assert_eq!(
        timed(&t.run(90)),
        [
            (20, KEY_R, 0),
            (40, KEY_R, 1),
            (60, KEY_R, 0),
            (80, KEY_R, 1)
        ]
    );
    assert_eq!(keys(&t.key(KEY_A, 1)), [(KEY_R, 0)]);
    assert_eq!(keys(&t.key(KEY_A, 0)), []);
    assert_eq!(t.run(1000), vec![]);
}

#[test]
fn default_with_turbo_repeats_the_input_itself() {
    let mut t = T::new();
    t.plan(&[(
        k(BTN_LEFT),
        bind(
            Out::Keys(vec![BTN_LEFT]),
            Behaviour::Turbo,
            Millis::Fixed(100),
        ),
    )]);
    assert_eq!(keys(&t.key(BTN_LEFT, 1)), [(BTN_LEFT, 1)]);
    assert_eq!(timed(&t.run(100)), [(50, BTN_LEFT, 0), (100, BTN_LEFT, 1)]);
}

#[test]
fn a_mapping_change_stops_toggles_and_repeats_but_not_a_held_press() {
    let mut t = T::new();
    let turbo = bind(Out::Keys(vec![KEY_R]), Behaviour::Turbo, Millis::Fixed(100));
    let toggle = bind(
        Out::Keys(vec![KEY_C]),
        Behaviour::Toggle,
        Millis::Fixed(100),
    );
    t.plan(&[
        (k(KEY_A), turbo.clone()),
        (k(KEY_B), toggle.clone()),
        (k(BTN_SIDE), to_keys(&[KEY_LEFTCTRL])),
    ]);
    t.key(KEY_A, 1);
    t.key(KEY_B, 1);
    t.key(KEY_B, 0);
    t.key(BTN_SIDE, 1);
    let o = t.plan(&[(k(BTN_SIDE), to_keys(&[KEY_B]))]);
    assert_eq!(keys(&o), [(KEY_R, 0), (KEY_C, 0)]);
    assert_eq!(t.run(1000), vec![]);
    assert_eq!(keys(&t.key(BTN_SIDE, 0)), [(KEY_LEFTCTRL, 0)]);
    // The toggle is off: its next press (with its mapping back) starts it again.
    t.plan(&[(k(KEY_B), toggle)]);
    assert_eq!(keys(&t.key(KEY_B, 1)), [(KEY_C, 1)]);
}

#[test]
fn a_new_interval_alone_applies_from_the_next_repetition() {
    let mut t = T::new();
    let at = |ms| bind(Out::Keys(vec![KEY_R]), Behaviour::Turbo, Millis::Fixed(ms));
    t.plan(&[(k(KEY_A), at(100))]);
    t.key(KEY_A, 1);
    t.at(10);
    assert_eq!(t.plan(&[(k(KEY_A), at(200))]), vec![], "not stopped");
    assert_eq!(
        timed(&t.run(420)),
        [
            (50, KEY_R, 0),
            (100, KEY_R, 1),
            (200, KEY_R, 0),
            (300, KEY_R, 1),
            (400, KEY_R, 0)
        ]
    );
}

#[test]
fn pause_and_unplug_stop_every_source() {
    let mut t = T::new();
    t.plan(&[(
        k(KEY_A),
        bind(
            Out::Keys(vec![KEY_R]),
            Behaviour::ToggleTurbo,
            Millis::Fixed(100),
        ),
    )]);
    t.key(KEY_A, 1);
    t.key(KEY_A, 0);
    assert_eq!(keys(&t.send(Input::Pause)), [(KEY_R, 0)]);
    assert_eq!(t.e.next_deadline(), None);
    t.send(Input::Resume);
    assert_eq!(
        keys(&t.key(KEY_A, 1)),
        [(KEY_R, 1)],
        "a toggle is off after a pause"
    );
    t.send(Input::DeviceGone(1));
    assert_eq!(t.e.next_deadline(), None);
}

// --- Wheel ----------------------------------------------------------------------------------

fn wheel(t: &mut T, lo: i32, hi: i32) -> Vec<Output> {
    let mut o = Vec::new();
    if lo != 0 {
        o.extend(t.send(ev(10, EV_REL, REL_WHEEL, lo)));
    }
    o.extend(t.send(ev(10, EV_REL, REL_WHEEL_HI_RES, hi)));
    o.extend(t.send(ev(10, EV_SYN, SYN_REPORT, 0)));
    o
}

fn up() -> InputKey {
    InputKey::wheel(REL_WHEEL, Sign::Plus)
}

#[test]
fn a_wheel_direction_left_alone_passes_both_codes() {
    let mut t = T::new();
    t.plan(&[(up(), to_keys(&[KEY_A]))]);
    assert_eq!(
        wheel(&mut t, -1, -120),
        vec![rel(REL_WHEEL, -1), rel(REL_WHEEL_HI_RES, -120), syn(1)]
    );
}

#[test]
fn a_wheel_step_mapped_to_a_key_is_a_30_ms_tap_and_taps_never_overlap() {
    let mut t = T::new();
    t.plan(&[(up(), to_keys(&[KEY_A]))]);
    // Both codes are suppressed; the tap starts at once.
    assert_eq!(wheel(&mut t, 1, 120), vec![emit(1, KEY_A, 1), syn(1)]);
    t.at(10);
    assert_eq!(
        wheel(&mut t, 2, 240),
        vec![],
        "two more steps wait their turn"
    );
    assert_eq!(
        timed(&t.run(500)),
        [
            (30, KEY_A, 0),
            (50, KEY_A, 1),
            (80, KEY_A, 0),
            (100, KEY_A, 1),
            (130, KEY_A, 0)
        ]
    );
}

#[test]
fn partial_hi_res_steps_add_up_per_direction() {
    let mut t = T::new();
    t.plan(&[(up(), to_keys(&[KEY_A]))]);
    assert_eq!(wheel(&mut t, 0, 60), vec![]);
    assert_eq!(
        keys(&wheel(&mut t, 1, 60)),
        [(KEY_A, 1)],
        "fires at 120 units"
    );
    t.run(100);
    assert_eq!(keys(&wheel(&mut t, 0, 90)), []);
    // Turning the other way passes through and resets the count.
    assert_eq!(
        wheel(&mut t, 0, -30),
        vec![rel(REL_WHEEL_HI_RES, -30), syn(1)]
    );
    assert_eq!(keys(&wheel(&mut t, 0, 90)), []);
}

#[test]
fn a_node_without_hi_res_codes() {
    let mut t = T::new();
    t.send(Input::Node {
        node: 10,
        device: 1,
        plan: NodePlan {
            grab: true,
            bindings: [(up(), to_keys(&[KEY_A]))].into_iter().collect(),
            hires_wheel: false,
            hires_hwheel: false,
            vendor: false,
            pad: None,
        },
    });
    // Each step counts as 120 units; passed-through steps get the hi-res code.
    let mut o = t.send(ev(10, EV_REL, REL_WHEEL, 1));
    o.extend(t.send(ev(10, EV_SYN, SYN_REPORT, 0)));
    assert_eq!(keys(&o), [(KEY_A, 1)]);
    let mut o = t.send(ev(10, EV_REL, REL_WHEEL, -1));
    o.extend(t.send(ev(10, EV_REL, REL_HWHEEL, 2)));
    o.extend(t.send(ev(10, EV_SYN, SYN_REPORT, 0)));
    assert_eq!(
        o,
        vec![
            rel(REL_WHEEL, -1),
            rel(REL_WHEEL_HI_RES, -120),
            rel(REL_HWHEEL, 2),
            rel(REL_HWHEEL_HI_RES, 240),
            syn(1)
        ]
    );
}

#[test]
fn a_wheel_action_sends_both_codes() {
    let mut t = T::new();
    let down = bind(
        Out::Wheel(WheelDirection::Down),
        Behaviour::Normal,
        Millis::Fixed(100),
    );
    t.plan(&[(k(BTN_SIDE), down.clone()), (up(), down)]);
    assert_eq!(
        t.key(BTN_SIDE, 1),
        vec![rel(REL_WHEEL, -1), rel(REL_WHEEL_HI_RES, -120), syn(1)],
        "one notch per press"
    );
    assert_eq!(t.key(BTN_SIDE, 0), vec![]);
    assert_eq!(
        wheel(&mut t, 1, 120),
        vec![rel(REL_WHEEL, -1), rel(REL_WHEEL_HI_RES, -120), syn(1)],
        "a wheel step mapped to a wheel fires at once"
    );
}

#[test]
fn a_turbo_wheel_scrolls_at_its_interval() {
    let mut t = T::new();
    t.plan(&[(
        k(BTN_SIDE),
        bind(
            Out::Wheel(WheelDirection::Up),
            Behaviour::Turbo,
            Millis::Fixed(50),
        ),
    )]);
    t.key(BTN_SIDE, 1);
    let notches = t
        .run(160)
        .iter()
        .filter(|(_, o)| *o == rel(REL_WHEEL, 1))
        .count();
    assert_eq!(notches, 3, "at 50, 100 and 150");
}

#[test]
fn waiting_taps_are_dropped_when_their_mapping_changes() {
    let mut t = T::new();
    t.plan(&[(up(), to_keys(&[KEY_A]))]);
    wheel(&mut t, 3, 360);
    assert_eq!(keys(&t.plan(&[(up(), to_keys(&[KEY_B]))])), [(KEY_A, 0)]);
    assert_eq!(t.run(1000), vec![]);
}

// --- Lost events ----------------------------------------------------------------------------

#[test]
fn lost_events_are_resynced_from_the_key_state() {
    let mut t = T::new();
    t.plan(&[(k(KEY_A), to_keys(&[KEY_B]))]);
    t.key(KEY_A, 1);
    t.key(KEY_C, 1);
    assert_eq!(
        t.send(ev(10, EV_SYN, SYN_DROPPED, 0)),
        vec![Output::Resync(10)]
    );
    // Dropped until the next report ends.
    assert_eq!(t.send(ev(10, EV_KEY, KEY_R, 1)), vec![]);
    assert_eq!(t.send(ev(10, EV_SYN, SYN_REPORT, 0)), vec![]);
    // A was released and R pressed meanwhile; C is still down.
    let o = t.send(Input::KeyState {
        node: 10,
        keys: vec![KEY_C, KEY_R],
    });
    assert_eq!(keys(&o), [(KEY_B, 0), (KEY_R, 1)]);
    assert_eq!(o.last(), Some(&syn(1)));
    // A late duplicate press or release from the buffer changes nothing.
    assert_eq!(t.key(KEY_R, 1), vec![]);
    assert_eq!(t.key(KEY_A, 0), vec![]);
}

#[test]
fn a_zero_interval_never_spins() {
    let mut t = T::new();
    t.plan(&[(
        k(KEY_A),
        bind(Out::Keys(vec![KEY_R]), Behaviour::Turbo, Millis::Fixed(0)),
    )]);
    t.key(KEY_A, 1);
    assert_eq!(
        t.run(10)
            .iter()
            .filter(|(_, o)| *o == emit(1, KEY_R, 1))
            .count(),
        5
    );
}

#[test]
fn leds_set_on_a_virtual_device_go_to_the_real_one() {
    let mut t = T::new();
    let led = Input::Led {
        device: 1,
        code: 1,
        value: 1,
    };
    assert_eq!(t.send(led.clone()), vec![], "no virtual device yet");
    t.plan(&[]);
    assert_eq!(
        t.send(led),
        vec![Output::SetLed {
            device: 1,
            code: 1,
            value: 1
        }]
    );
}

#[test]
fn suspend_releases_everything_but_keeps_grabs() {
    let mut t = T::new();
    t.plan(&[(
        k(KEY_A),
        bind(
            Out::Keys(vec![KEY_R]),
            Behaviour::ToggleTurbo,
            Millis::Fixed(100),
        ),
    )]);
    t.key(KEY_A, 1);
    t.key(KEY_A, 0);
    t.key(KEY_C, 1);
    let o = t.send(Input::Suspend);
    assert_eq!(keys(&o), [(KEY_R, 0), (KEY_C, 0)]);
    assert!(
        !o.iter()
            .any(|o| matches!(o, Output::Ungrab(_) | Output::DestroyVirtual(_)))
    );
    assert_eq!(t.e.grabbed(), 1);
    assert_eq!(t.e.next_deadline(), None);
    // A key held through the suspend: its release after resume ends nothing.
    assert_eq!(t.key(KEY_C, 0), vec![]);
    assert_eq!(
        keys(&t.key(KEY_A, 1)),
        [(KEY_R, 1)],
        "a toggle is off after suspend"
    );
}

#[test]
fn an_inactive_session_is_a_full_release_that_isnt_saved() {
    let mut t = T::new();
    t.plan(&[]);
    t.key(KEY_A, 1);
    let o = t.send(Input::SessionActive(false));
    assert_eq!(
        o,
        vec![
            emit(1, KEY_A, 0),
            syn(1),
            Output::Ungrab(10),
            Output::DestroyVirtual(1)
        ]
    );
    assert_eq!(t.e.paused(), None);
    assert_eq!(
        t.plan_node(11, &[]),
        vec![],
        "nothing grabbed while inactive"
    );
    assert_eq!(
        t.send(Input::SessionActive(true)),
        vec![Output::CreateVirtual(1), Output::Grab(10), Output::Grab(11)]
    );
    // Paused while inactive: resuming waits for the session.
    t.send(Input::SessionActive(false));
    t.send(Input::Pause);
    assert_eq!(t.send(Input::Resume), vec![Output::SavePaused(false)]);
}

// --- M3: macros (`SPEC.md` §5.1 Macros, §5.2 Macros) ----------------------------------------

const KEY_E: u16 = 18;
const KEY_SPACE: u16 = 57;
const BTN_SOUTH: u16 = 0x130;

fn mac(steps: &str) -> Arc<Macro> {
    mac_with("", steps)
}

fn mac_with(head: &str, steps: &str) -> Arc<Macro> {
    let text = format!("version = 1\nname = \"M\"\n{head}\nsteps = [\n{steps}\n]\n");
    Arc::new(Macro::parse(&text).unwrap().item)
}

fn macros(list: &[(&str, Arc<Macro>)]) -> BTreeMap<String, Arc<Macro>> {
    list.iter()
        .map(|(id, m)| (id.to_string(), m.clone()))
        .collect()
}

fn to_macro(id: &str, behaviour: Behaviour, interval: Millis) -> Binding {
    bind(
        Out::Macro {
            id: id.into(),
            pad: None,
        },
        behaviour,
        interval,
    )
}

impl T {
    /// A key event, with what it emitted at once stamped with the current time.
    fn key_t(&mut self, code: u16, value: i32) -> Vec<(u64, Output)> {
        let at = self.now.as_millis() as u64;
        self.key(code, value).into_iter().map(|o| (at, o)).collect()
    }
}

/// "Interact + dodge" from the mockup: recorded per-step delays, a mouse click at the end.
const INTERACT_DODGE: &str = r#"{ type = "key-down", key = "KEY_E", delay-ms = 32 },
{ type = "key-up", key = "KEY_E", delay-ms = 48 },
{ type = "key-down", key = "KEY_SPACE", delay-ms = 28 },
{ type = "key-up", key = "KEY_SPACE", delay-ms = 120 },
{ type = "click", button = "BTN_LEFT", delay-ms = 40 },"#;

#[test]
fn a_macro_played_once_plays_to_its_end_and_ignores_presses_meanwhile() {
    let mut t = T::new();
    t.e.set_macros(macros(&[("m", mac(INTERACT_DODGE))]));
    t.plan(&[(
        k(BTN_SIDE),
        to_macro("m", Behaviour::Normal, Millis::Fixed(0)),
    )]);
    let mut log = t.key_t(BTN_SIDE, 1);
    log.extend(t.run(10));
    log.extend(t.key_t(BTN_SIDE, 0)); // released early: it keeps playing
    log.extend(t.run(50));
    log.extend(t.key_t(BTN_SIDE, 1)); // pressed again while it plays: ignored
    log.extend(t.run(60));
    log.extend(t.key_t(BTN_SIDE, 0));
    log.extend(t.run(1000));
    assert_eq!(
        timed(&log),
        vec![
            (0, KEY_E, 1),
            (32, KEY_E, 0),
            (80, KEY_SPACE, 1),
            (108, KEY_SPACE, 0),
            (228, BTN_LEFT, 1),
            (258, BTN_LEFT, 0), // the click's 30 ms hold
        ]
    );
    assert_eq!(
        t.e.next_deadline(),
        None,
        "done: the last delay doesn't matter"
    );
    // Once it's over, a press plays it again.
    let again = t.key_t(BTN_SIDE, 1);
    assert_eq!(timed(&again), vec![(1000, KEY_E, 1)]);
}

#[test]
fn a_looping_macro_waits_its_pause_and_lasts_at_least_40_ms_per_loop() {
    let mut t = T::new();
    t.e.set_macros(macros(&[
        (
            "short",
            mac(r#"{ type = "key-tap", key = "KEY_A", hold-ms = 10 },"#),
        ),
        (
            "paused",
            mac(r#"{ type = "key-tap", key = "KEY_B", hold-ms = 10, delay-ms = 10 },"#),
        ),
    ]));
    t.plan(&[
        (
            k(BTN_SIDE),
            to_macro("short", Behaviour::Turbo, Millis::Fixed(0)),
        ),
        (
            k(BTN_LEFT),
            to_macro("paused", Behaviour::Turbo, Millis::Fixed(100)),
        ),
    ]);
    let mut log = t.key_t(BTN_SIDE, 1);
    log.extend(t.run(100));
    log.extend(t.key_t(BTN_SIDE, 0));
    assert_eq!(
        timed(&log),
        vec![
            (0, KEY_A, 1),
            (10, KEY_A, 0),
            (40, KEY_A, 1), // a 10 ms loop with no pause still lasts 40 ms
            (50, KEY_A, 0),
            (80, KEY_A, 1),
            (90, KEY_A, 0),
        ]
    );
    t.at(1000);
    let mut log = t.key_t(BTN_LEFT, 1);
    log.extend(t.run(1300));
    let downs: Vec<u64> = timed(&log)
        .into_iter()
        .filter(|(_, _, v)| *v == 1)
        .map(|(at, _, _)| at)
        .collect();
    assert_eq!(
        downs,
        vec![1000, 1120, 1240],
        "20 ms of steps + 100 ms pause"
    );
}

#[test]
fn stopping_a_loop_releases_everything_at_once() {
    let mut t = T::new();
    t.e.set_macros(macros(&[(
        "m",
        mac(r#"{ type = "key-down", key = "KEY_LEFTCTRL" },
{ type = "key-tap", key = "KEY_C", hold-ms = 50, delay-ms = 100 },
{ type = "key-up", key = "KEY_LEFTCTRL" },"#),
    )]));
    t.plan(&[(
        k(BTN_SIDE),
        to_macro("m", Behaviour::ToggleTurbo, Millis::Fixed(0)),
    )]);
    let mut log = t.key_t(BTN_SIDE, 1);
    log.extend(t.key_t(BTN_SIDE, 0)); // Toggle-turbo: the release does nothing
    log.extend(t.run(20));
    log.extend(t.key_t(BTN_SIDE, 1)); // pressed again: stops, Ctrl and C released at once
    log.extend(t.run(1000));
    assert_eq!(
        timed(&log),
        vec![
            (0, KEY_LEFTCTRL, 1),
            (0, KEY_C, 1),
            (20, KEY_C, 0),
            (20, KEY_LEFTCTRL, 0),
        ]
    );
    assert_eq!(t.e.next_deadline(), None);
}

#[test]
fn a_run_releases_what_it_still_holds_at_its_end_but_a_loop_keeps_it_held() {
    let mut t = T::new();
    let shift = mac(r#"{ type = "key-up", key = "KEY_B" },
{ type = "key-down", key = "KEY_LEFTCTRL", delay-ms = 10 },
{ type = "key-tap", key = "KEY_A", hold-ms = 10, delay-ms = 20 },"#);
    t.e.set_macros(macros(&[("m", shift)]));
    t.plan(&[
        (
            k(BTN_SIDE),
            to_macro("m", Behaviour::Normal, Millis::Fixed(0)),
        ),
        (
            k(BTN_LEFT),
            to_macro("m", Behaviour::Turbo, Millis::Fixed(0)),
        ),
    ]);
    // Unsafe: a key up before its key down does nothing; Ctrl, left down, goes at the end.
    let mut log = t.key_t(BTN_SIDE, 1);
    log.extend(t.run(500));
    assert_eq!(
        timed(&log),
        vec![
            (0, KEY_LEFTCTRL, 1),
            (10, KEY_A, 1),
            (20, KEY_A, 0),
            (20, KEY_LEFTCTRL, 0)
        ]
    );
    t.key(BTN_SIDE, 0);
    // Looping, Ctrl stays held across loops (ref-counted: one press on the device).
    let mut log = t.key_t(BTN_LEFT, 1);
    log.extend(t.run(600));
    log.extend(t.key_t(BTN_LEFT, 0));
    assert_eq!(
        timed(&log),
        vec![
            (500, KEY_LEFTCTRL, 1),
            (510, KEY_A, 1),
            (520, KEY_A, 0),
            (550, KEY_A, 1),
            (560, KEY_A, 0),
            (590, KEY_A, 1),
            (600, KEY_A, 0),
            (600, KEY_LEFTCTRL, 0),
        ]
    );
}

#[test]
fn a_saved_macro_applies_from_the_next_run_or_loop() {
    let mut t = T::new();
    let a = mac(
        r#"{ type = "key-tap", key = "KEY_A", hold-ms = 10, delay-ms = 90 },
{ type = "key-tap", key = "KEY_A", hold-ms = 10, delay-ms = 90 },"#,
    );
    let b = mac(r#"{ type = "key-tap", key = "KEY_B", hold-ms = 10, delay-ms = 190 },"#);
    t.e.set_macros(macros(&[("m", a)]));
    let binding = to_macro("m", Behaviour::Turbo, Millis::Fixed(0));
    t.plan(&[(k(BTN_SIDE), binding.clone())]);
    let mut log = t.key_t(BTN_SIDE, 1);
    log.extend(t.run(50));
    // Saved mid-loop: the session hands the macros over, then the same plans again.
    t.e.set_macros(macros(&[("m", b)]));
    log.extend(
        t.plan(&[(k(BTN_SIDE), binding)])
            .into_iter()
            .map(|o| (50, o)),
    );
    log.extend(t.run(450));
    let downs: Vec<(u64, u16)> = timed(&log)
        .into_iter()
        .filter(|(_, _, v)| *v == 1)
        .map(|(at, c, _)| (at, c))
        .collect();
    assert_eq!(
        downs,
        vec![(0, KEY_A), (100, KEY_A), (200, KEY_B), (400, KEY_B)]
    );
}

#[test]
fn a_switch_or_a_mapping_change_stops_a_macro_and_releases_it() {
    let mut t = T::new();
    t.e.set_macros(macros(&[(
        "m",
        mac(r#"{ type = "key-down", key = "KEY_A", delay-ms = 500 },
{ type = "delay" },"#),
    )]));
    t.plan(&[(
        k(BTN_SIDE),
        to_macro("m", Behaviour::Normal, Millis::Fixed(0)),
    )]);
    t.key(BTN_SIDE, 1);
    let mut out = Vec::new();
    t.e.stop_sources(None, &mut out);
    assert_eq!(out, vec![emit(1, KEY_A, 0), syn(1)]);
    t.at(10);
    t.key(BTN_SIDE, 0);
    t.key(BTN_SIDE, 1);
    assert_eq!(keys(&t.plan(&[])), vec![(KEY_A, 0)], "unbound: it stops");
    assert_eq!(t.e.next_deadline(), None);
}

#[test]
fn several_macros_run_at_once_and_share_outputs() {
    let mut t = T::new();
    t.e.set_macros(macros(&[
        (
            "long",
            mac(r#"{ type = "key-tap", key = "KEY_A", hold-ms = 100 },"#),
        ),
        (
            "short",
            mac(r#"{ type = "key-tap", key = "KEY_A", hold-ms = 20 },"#),
        ),
    ]));
    t.plan(&[
        (
            k(BTN_SIDE),
            to_macro("long", Behaviour::Normal, Millis::Fixed(0)),
        ),
        (
            k(BTN_LEFT),
            to_macro("short", Behaviour::Normal, Millis::Fixed(0)),
        ),
    ]);
    let mut log = t.key_t(BTN_SIDE, 1);
    t.at(10);
    log.extend(t.key_t(BTN_LEFT, 1));
    log.extend(t.run(500));
    // A stays down until the last macro holding it lets go.
    assert_eq!(timed(&log), vec![(0, KEY_A, 1), (100, KEY_A, 0)]);
}

#[test]
fn delays_can_be_random_or_the_same_for_all() {
    let mut t = T::new();
    t.e.set_macros(macros(&[
        (
            "random",
            mac(
                r#"{ type = "key-tap", key = "KEY_A", hold-ms = 1, delay-ms = [50, 100] },
{ type = "key-tap", key = "KEY_A", hold-ms = 1 },"#,
            ),
        ),
        (
            "same",
            mac_with(
                "delay-mode = \"same-for-all\"\nsame-delay-ms = 7",
                r#"{ type = "key-down", key = "KEY_B", delay-ms = 500 },
{ type = "key-up", key = "KEY_B", delay-ms = 500 },"#,
            ),
        ),
    ]));
    t.plan(&[
        (
            k(BTN_SIDE),
            to_macro("random", Behaviour::Normal, Millis::Fixed(0)),
        ),
        (
            k(BTN_LEFT),
            to_macro("same", Behaviour::Normal, Millis::Fixed(0)),
        ),
    ]);
    let mut gaps = BTreeSet::new();
    for i in 0..40 {
        let start = i * 1000;
        t.at(start);
        let mut log = t.key_t(BTN_SIDE, 1);
        log.extend(t.run(start + 500));
        t.key(BTN_SIDE, 0);
        let downs: Vec<u64> = timed(&log)
            .into_iter()
            .filter(|(_, _, v)| *v == 1)
            .map(|(at, _, _)| at)
            .collect();
        let gap = downs[1] - downs[0];
        assert!((51..=101).contains(&gap), "{gap}");
        gaps.insert(gap);
    }
    assert!(gaps.len() > 10, "drawn on every run: {gaps:?}");
    t.at(50_000);
    let mut log = t.key_t(BTN_LEFT, 1);
    log.extend(t.run(51_000));
    assert_eq!(timed(&log), vec![(50_000, KEY_B, 1), (50_007, KEY_B, 0)]);
}

#[test]
fn wheel_notches_go_one_per_report_5_ms_apart() {
    let mut t = T::new();
    t.e.set_macros(macros(&[(
        "m",
        mac(r#"{ type = "wheel", direction = "down", notches = 3 },"#),
    )]));
    t.plan(&[(
        k(BTN_SIDE),
        to_macro("m", Behaviour::Normal, Millis::Fixed(0)),
    )]);
    let mut log = t.key_t(BTN_SIDE, 1);
    log.extend(t.run(100));
    let wheel: Vec<(u64, Output)> = log
        .into_iter()
        .filter(|(_, o)| {
            matches!(
                o,
                Output::Emit {
                    ty: EV_REL | EV_SYN,
                    ..
                }
            )
        })
        .collect();
    let report = |at| {
        vec![
            (at, rel(REL_WHEEL, -1)),
            (at, rel(REL_WHEEL_HI_RES, -120)),
            (at, syn(1)),
        ]
    };
    assert_eq!(wheel, [report(0), report(5), report(10)].concat());
}

#[test]
fn moves_go_through_the_macro_pointers_made_ahead_of_any_run() {
    let mut t = T::new();
    let build = mac(r#"{ type = "move-to", x = 1240, y = 610 },
{ type = "click", button = "BTN_LEFT", position = [1240, 610], hold-ms = 10 },
{ type = "move", dx = 120, dy = -40 },"#);
    t.e.set_macros(macros(&[("m", build)]));
    t.send(Input::Layout(Some(Bounds {
        x: 0,
        y: 0,
        width: 3840,
        height: 1080,
    })));
    assert_eq!(
        t.plan(&[(
            k(BTN_SIDE),
            to_macro("m", Behaviour::Normal, Millis::Fixed(0))
        )]),
        vec![
            Output::CreateVirtual(MACRO_POINTER),
            Output::CreateVirtual(ABS_POINTER),
            Output::CreateVirtual(1),
            Output::Grab(10),
        ]
    );
    let mut log = t.key_t(BTN_SIDE, 1);
    log.extend(t.run(100));
    let ev = |device, ty, code, value| Output::Emit {
        device,
        ty,
        code,
        value,
    };
    let abs = |x, y| vec![ev(ABS_POINTER, EV_ABS, 0, x), ev(ABS_POINTER, EV_ABS, 1, y)];
    // The click's own position comes at once, then the click 5 ms later.
    let mut want = vec![];
    want.extend(abs(1240, 610).into_iter().map(|o| (0, o)));
    // The same position again: one pixel off first, in a report of its own.
    want.push((0, ev(ABS_POINTER, EV_ABS, 0, 1239)));
    want.push((0, syn(ABS_POINTER)));
    want.extend(abs(1240, 610).into_iter().map(|o| (0, o)));
    want.push((0, syn(ABS_POINTER)));
    want.push((5, emit(1, BTN_LEFT, 1)));
    want.push((5, syn(1)));
    want.push((15, emit(1, BTN_LEFT, 0)));
    want.push((15, ev(MACRO_POINTER, EV_REL, REL_X, 120)));
    want.push((15, ev(MACRO_POINTER, EV_REL, 1, -40)));
    let mut got: Vec<(u64, Output)> = log
        .into_iter()
        .filter(|(_, o)| {
            !matches!(
                o,
                Output::Emit {
                    device: 1,
                    ty: EV_KEY,
                    code: BTN_SIDE,
                    ..
                }
            )
        })
        .collect();
    // Report ends of the last instant come in device order.
    got.retain(|(at, o)| *at < 15 || !matches!(o, Output::Emit { ty: EV_SYN, .. }));
    assert_eq!(got, want);
}

#[test]
fn controller_steps_go_to_controller_1_or_to_the_pads_own_virtual_pad() {
    let mut t = T::new();
    let m = mac(
        r#"{ type = "controller-press", button = "BTN_SOUTH", hold-ms = 10 },
{ type = "controller-press", button = "ABS_HAT0Y-", hold-ms = 10 },"#,
    );
    t.e.set_macros(macros(&[("m", m)]));
    let pad = PAD_IDS;
    t.plan(&[(
        k(BTN_SIDE),
        bind(
            Out::Macro {
                id: "m".into(),
                pad: Some(pad),
            },
            Behaviour::Normal,
            Millis::Fixed(0),
        ),
    )]);
    let mut log = t.key_t(BTN_SIDE, 1);
    log.extend(t.run(100));
    let to_pad: Vec<(u64, u16, i32)> = log
        .iter()
        .filter_map(|(at, o)| match *o {
            Output::Emit {
                device,
                ty,
                code,
                value,
            } if device == pad && ty != EV_SYN => Some((*at, code, value)),
            _ => None,
        })
        .collect();
    assert_eq!(
        to_pad,
        vec![
            (0, BTN_SOUTH, 1),
            (10, BTN_SOUTH, 0),
            (10, ABS_HAT0Y, -1),
            (20, ABS_HAT0Y, 0)
        ]
    );
    // With no pad target, the steps send nothing.
    let mut t = T::new();
    t.e.set_macros(macros(&[(
        "m",
        mac(r#"{ type = "controller-press", button = "BTN_SOUTH" },"#),
    )]));
    t.plan(&[(
        k(BTN_SIDE),
        to_macro("m", Behaviour::Normal, Millis::Fixed(0)),
    )]);
    let mut log = t.key_t(BTN_SIDE, 1);
    log.extend(t.run(100));
    assert!(log.iter().all(|(_, o)| !matches!(
        o,
        Output::Emit {
            code: BTN_SOUTH,
            ..
        }
    )));
}

#[test]
fn a_wheel_step_starts_a_macro_once_and_ignores_steps_while_it_plays() {
    let mut t = T::new();
    t.e.set_macros(macros(&[(
        "m",
        mac(r#"{ type = "key-tap", key = "KEY_A", hold-ms = 50 },"#),
    )]));
    t.plan(&[(
        InputKey::wheel(REL_WHEEL, Sign::Minus),
        to_macro("m", Behaviour::Normal, Millis::Fixed(0)),
    )]);
    let step = |t: &mut T| {
        let at = t.now.as_millis() as u64;
        let mut o = t.send(ev(10, EV_REL, REL_WHEEL, -1));
        o.extend(t.send(ev(10, EV_REL, REL_WHEEL_HI_RES, -120)));
        o.extend(t.send(ev(10, EV_SYN, SYN_REPORT, 0)));
        o.into_iter().map(|o| (at, o)).collect::<Vec<_>>()
    };
    let mut log = step(&mut t);
    t.at(10);
    log.extend(step(&mut t));
    log.extend(t.run(60));
    log.extend(step(&mut t));
    log.extend(t.run(200));
    assert_eq!(
        timed(&log),
        vec![
            (0, KEY_A, 1),
            (50, KEY_A, 0),
            (60, KEY_A, 1),
            (110, KEY_A, 0)
        ]
    );
}

#[test]
fn absolute_positions_need_the_layout_and_must_be_inside_it() {
    let mut t = T::new();
    let m = mac(r#"{ type = "key-tap", key = "KEY_A", hold-ms = 10 },
{ type = "move-to", x = 3000, y = 500 },"#);
    t.e.set_macros(macros(&[("m", m)]));
    // No layout (not KDE): no absolute pointer, and the macro doesn't run at all.
    assert_eq!(
        t.plan(&[(
            k(BTN_SIDE),
            to_macro("m", Behaviour::Normal, Millis::Fixed(0))
        )]),
        vec![Output::CreateVirtual(1), Output::Grab(10)]
    );
    let o = t.key(BTN_SIDE, 1);
    assert_eq!(keys(&o), vec![]);
    assert!(o.contains(&Output::MacroRefused {
        id: "m".into(),
        reason: Refusal::NoLayout
    }));
    t.key(BTN_SIDE, 0);
    // A layout: the absolute pointer is made, and the macro runs.
    let wide = Bounds {
        x: 0,
        y: 0,
        width: 3840,
        height: 1080,
    };
    assert_eq!(
        t.send(Input::Layout(Some(wide))),
        vec![Output::CreateVirtual(ABS_POINTER)]
    );
    assert_eq!(keys(&t.key(BTN_SIDE, 1)), vec![(KEY_A, 1)]);
    t.run(100);
    t.key(BTN_SIDE, 0);
    // A smaller layout: the pointer is made again for it, and 3000,500 is off-screen.
    let narrow = Bounds {
        width: 1920,
        ..wide
    };
    assert_eq!(
        t.send(Input::Layout(Some(narrow))),
        vec![
            Output::DestroyVirtual(ABS_POINTER),
            Output::CreateVirtual(ABS_POINTER)
        ]
    );
    let o = t.key(BTN_SIDE, 1);
    assert_eq!(keys(&o), vec![]);
    assert!(o.contains(&Output::MacroRefused {
        id: "m".into(),
        reason: Refusal::OutsideLayout
    }));
}

// --- M4: key capture (`SPEC.md` §5.2 Keys and keyboard layout) ------------------------------

/// Node 20 of device 2: a keyboard no plan grabs.
fn native_keyboard(t: &mut T) {
    assert_eq!(
        t.send(Input::Node {
            node: 20,
            device: 2,
            plan: NodePlan::default(),
        }),
        vec![]
    );
}

fn capture(nodes: &[NodeId]) -> Input {
    Input::StartCapture(nodes.iter().copied().collect())
}

fn captured(node: NodeId, code: u16, value: i32) -> Output {
    Output::Captured { node, code, value }
}

#[test]
fn capture_grabs_a_native_keyboard_without_a_virtual_device_and_takes_its_keys() {
    let mut t = T::new();
    native_keyboard(&mut t);
    assert_eq!(t.send(capture(&[20])), vec![Output::CaptureGrab(20)]);
    // Keys go to capture only: no mapping, nothing to the desktop.
    assert_eq!(
        t.key_on(20, KEY_LEFTCTRL, 1),
        vec![captured(20, KEY_LEFTCTRL, 1)]
    );
    assert_eq!(t.key_on(20, KEY_A, 1), vec![captured(20, KEY_A, 1)]);
    assert_eq!(t.send(ev(20, EV_REL, REL_X, 3)), vec![]);
    // The field stops listening on the press: the grab ends once the keys are up, and their
    // releases are swallowed (they go to capture, which no longer listens).
    assert_eq!(
        t.send(Input::StopCapture { at_once: false }),
        vec![Output::UngrabWhenUp(20)]
    );
    assert_eq!(t.key_on(20, KEY_A, 0), vec![]);
    // A new press while the grab waits goes nowhere: the node has no virtual device.
    assert_eq!(t.key_on(20, KEY_B, 1), vec![]);
    assert_eq!(t.key_on(20, KEY_B, 0), vec![]);
    assert_eq!(t.key_on(20, KEY_LEFTCTRL, 0), vec![]);
    assert_eq!(t.send(Input::Ungrabbed(20)), vec![]);
    assert_eq!(t.e.grabbed(), 0);
    assert_eq!(t.e.next_deadline(), None, "capture is over");
}

#[test]
fn capture_works_while_paused_and_its_grab_never_outlives_10_s() {
    let mut t = T::new();
    t.send(Input::Pause);
    native_keyboard(&mut t);
    assert_eq!(t.send(capture(&[20])), vec![Output::CaptureGrab(20)]);
    assert_eq!(t.e.next_deadline(), Some(CAPTURE_LIMIT));
    t.key_on(20, KEY_A, 1);
    // Stopped with a key held: at the limit, the grab ends at once anyway.
    assert_eq!(
        t.send(Input::StopCapture { at_once: false }),
        vec![Output::UngrabWhenUp(20)]
    );
    assert_eq!(t.run(10_000), vec![(10_000, Output::Ungrab(20))]);
    assert_eq!(t.e.paused(), Some(PauseReason::User));
    assert_eq!(t.e.next_deadline(), None);
    // Its release, now native, does nothing here.
    assert_eq!(t.key_on(20, KEY_A, 0), vec![]);
}

#[test]
fn capture_times_out_with_an_event_for_the_gui() {
    let mut t = T::new();
    native_keyboard(&mut t);
    t.send(capture(&[20]));
    t.at(4000);
    // Listening again restarts the limit.
    assert_eq!(t.send(capture(&[20])), vec![]);
    assert_eq!(t.run(13_999), vec![]);
    assert_eq!(
        t.run(14_000),
        vec![
            (14_000, Output::Ungrab(20)),
            (14_000, Output::CaptureEnded { timed_out: true })
        ]
    );
    assert!(!t.e.listening());
}

#[test]
fn the_gui_going_away_ends_capture_at_once_without_an_event() {
    let mut t = T::new();
    native_keyboard(&mut t);
    t.send(capture(&[20]));
    t.key_on(20, KEY_A, 1);
    assert_eq!(
        t.send(Input::StopCapture { at_once: true }),
        vec![Output::Ungrab(20)]
    );
    assert_eq!(t.e.grabbed(), 0);
    // Again, or a stop with nothing running: nothing to do.
    assert_eq!(t.send(Input::StopCapture { at_once: true }), vec![]);
    assert_eq!(t.send(Input::StopCapture { at_once: false }), vec![]);
}

#[test]
fn capture_takes_the_keys_of_a_remapped_keyboard_and_its_releases_after_it() {
    let mut t = T::new();
    t.plan(&[(k(KEY_A), to_keys(&[KEY_B]))]);
    // Held before capture: its release ends its mapping (a release goes to what handled the
    // press).
    assert_eq!(keys(&t.key(KEY_C, 1)), vec![(KEY_C, 1)]);
    // Already grabbed for its plan: capture keeps that grab.
    assert_eq!(t.send(capture(&[10])), vec![]);
    assert_eq!(t.key(KEY_A, 1), vec![captured(10, KEY_A, 1)]);
    assert_eq!(keys(&t.key(KEY_C, 0)), vec![(KEY_C, 0)]);
    assert_eq!(t.send(Input::StopCapture { at_once: false }), vec![]);
    // Captured, released after capture: swallowed. The plan's grab stays.
    assert_eq!(t.key(KEY_A, 0), vec![]);
    assert_eq!(keys(&t.key(KEY_A, 1)), vec![(KEY_B, 1)]);
    assert_eq!(t.e.grabbed(), 1);
    assert_eq!(t.e.next_deadline(), None);
}

#[test]
fn a_full_release_or_suspend_ends_capture() {
    for input in [
        Input::Pause,
        Input::EmergencyStop,
        Input::Suspend,
        Input::Exit,
    ] {
        let mut t = T::new();
        native_keyboard(&mut t);
        t.send(capture(&[20]));
        let o = t.send(input.clone());
        assert!(o.contains(&Output::Ungrab(20)), "{input:?}");
        assert!(
            o.contains(&Output::CaptureEnded { timed_out: false }),
            "{input:?}"
        );
        assert!(!t.e.listening());
        assert_eq!(t.e.grabbed(), 0);
    }
}

#[test]
fn a_capture_grab_that_fails_destroys_nothing_and_is_not_retried() {
    let mut t = T::new();
    // Device 2's virtual device, made for another node of it.
    t.send(Input::Node {
        node: 21,
        device: 2,
        plan: NodePlan::pass_through(true, true),
    });
    native_keyboard(&mut t);
    assert_eq!(t.send(capture(&[20])), vec![Output::CaptureGrab(20)]);
    assert_eq!(t.send(Input::GrabFailed(20)), vec![]);
    assert_eq!(t.e.grabbed(), 1);
    // Not asked again during this capture (another plan change, say); the next one tries.
    assert_eq!(
        t.send(Input::Node {
            node: 21,
            device: 2,
            plan: NodePlan::pass_through(false, false),
        }),
        vec![]
    );
    assert_eq!(t.send(capture(&[20])), vec![Output::CaptureGrab(20)]);
}

#[test]
fn a_plan_that_wants_a_captured_node_grabs_it_once_capture_is_done_with_it() {
    let mut t = T::new();
    native_keyboard(&mut t);
    t.send(capture(&[20]));
    t.key_on(20, KEY_A, 1);
    let remapped = NodePlan {
        grab: true,
        bindings: [(k(KEY_A), to_keys(&[KEY_B]))].into_iter().collect(),
        ..NodePlan::default()
    };
    // While the field listens, the grab stays capture's.
    assert_eq!(
        t.send(Input::Node {
            node: 20,
            device: 2,
            plan: remapped.clone(),
        }),
        vec![]
    );
    assert_eq!(t.key_on(20, KEY_B, 1), vec![captured(20, KEY_B, 1)]);
    // Then it's released once the keys are up, and grabbed again for the plan, with its
    // virtual device, the usual way.
    assert_eq!(
        t.send(Input::StopCapture { at_once: false }),
        vec![Output::UngrabWhenUp(20)]
    );
    t.key_on(20, KEY_A, 0);
    t.key_on(20, KEY_B, 0);
    assert_eq!(
        t.send(Input::Ungrabbed(20)),
        vec![Output::CreateVirtual(2), Output::Grab(20)]
    );
    assert_eq!(keys(&t.key_on(20, KEY_A, 1)), vec![(KEY_B, 1)]);
}

#[test]
fn a_new_capture_keeps_a_grab_that_waits_to_end() {
    let mut t = T::new();
    native_keyboard(&mut t);
    t.send(capture(&[20]));
    t.key_on(20, KEY_A, 1);
    t.send(Input::StopCapture { at_once: false });
    assert_eq!(t.send(capture(&[20])), vec![Output::CaptureGrab(20)]);
    assert_eq!(t.key_on(20, KEY_B, 1), vec![captured(20, KEY_B, 1)]);
    // A plan that lets go of its node during capture leaves it grabbed for capture.
    let mut t = T::new();
    t.plan(&[]);
    t.send(capture(&[10]));
    assert_eq!(
        t.send(Input::Node {
            node: 10,
            device: 1,
            plan: NodePlan::default(),
        }),
        vec![Output::CaptureGrab(10)]
    );
    assert_eq!(t.key(KEY_A, 1), vec![captured(10, KEY_A, 1)]);
}
