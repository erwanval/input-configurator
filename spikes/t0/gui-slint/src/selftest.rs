//! Spike-only self-test (T0_SLINT_SELFTEST=1): drives the real UI with synthetic window events
//! (Slint's public `Window::dispatch_event`), one step per timer tick, and prints what happened.
//! It checks the paths screenshots can't: hover and click hit-testing on the drawing, drag-to-reorder,
//! and key capture. No input device is opened.

use std::{cell::RefCell, rc::Rc, time::Duration};

use slint::{
    ComponentHandle, LogicalPosition, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use t0_core::App;

use crate::AppWindow;

type Step = Box<dyn Fn(&AppWindow, &Rc<RefCell<App>>, &mut Vec<String>)>;

fn mv(x: f32, y: f32) -> WindowEvent {
    WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) }
}
fn press(x: f32, y: f32) -> WindowEvent {
    WindowEvent::PointerPressed { position: LogicalPosition::new(x, y), button: PointerEventButton::Left }
}
fn release(x: f32, y: f32) -> WindowEvent {
    WindowEvent::PointerReleased { position: LogicalPosition::new(x, y), button: PointerEventButton::Left }
}

pub fn run(ui: &AppWindow, app: Rc<RefCell<App>>) -> slint::Timer {
    let mut steps: Vec<Step> = Vec::new();
    let size = ui.window().size().to_logical(ui.window().scale_factor());
    let (w, h) = (size.width, size.height);
    // 2. Click each hotspot by finding a point that hit-tests to it, converting drawing → window
    //    coordinates by probing: move until hovered == id, then click there.
    // Hover is reported through a `changed` handler on the next tick, so remember the previous point.
    let found: Rc<RefCell<Option<(f32, f32)>>> = Default::default();
    let last: Rc<RefCell<(f32, f32)>> = Default::default();
    let mut y = 150.0;
    while y < h - 40.0 {
        let mut x = 230.0;
        while x < w - 360.0 {
            let (xx, yy, f, l) = (x, y, found.clone(), last.clone());
            steps.push(Box::new(move |ui, app, _| {
                if f.borrow().is_some() {
                    return;
                }
                if app.borrow().hovered.as_deref() == Some("wclick") {
                    *f.borrow_mut() = Some(*l.borrow());
                    return;
                }
                *l.borrow_mut() = (xx, yy);
                ui.window().dispatch_event(mv(xx, yy));
            }));
            x += 12.0;
        }
        y += 12.0;
    }
    let f = found.clone();
    steps.push(Box::new(move |ui, _app, log| match *f.borrow() {
        Some((x, y)) => {
            ui.window().dispatch_event(press(x, y));
            ui.window().dispatch_event(release(x, y));
            log.push(format!("wheel click found at window ({x}, {y})"));
        }
        None => log.push("wheel click not found by probing".into()),
    }));
    steps.push(Box::new(|_ui, app, log| log.push(format!("selected after click: {:?}", app.borrow().selected))));
    // 3. Key capture: Ctrl held, then F.
    steps.push(Box::new(|ui, app, _| {
        app.borrow_mut().select_input(Some("left".into()));
        ui.invoke_start_capture();
    }));
    steps.push(Box::new(|ui, _, _| ui.window().dispatch_event(WindowEvent::KeyPressed { text: SharedString::from(Key::Control) })));
    steps.push(Box::new(|_, app, log| log.push(format!("capturing mods while Ctrl held: {:?}", app.borrow().capturing))));
    steps.push(Box::new(|ui, _, _| ui.window().dispatch_event(WindowEvent::KeyPressed { text: "f".into() })));
    steps.push(Box::new(|ui, _, _| {
        ui.window().dispatch_event(WindowEvent::KeyReleased { text: "f".into() });
        ui.window().dispatch_event(WindowEvent::KeyReleased { text: SharedString::from(Key::Control) });
    }));
    steps.push(Box::new(|_, app, log| log.push(format!("captured key: {:?} (capturing now {:?})", app.borrow().current_entry().and_then(|e| e.key), app.borrow().capturing))));
    // 4. Drag-to-reorder on the Profiles tab: find row 0 by clicking and checking the selection,
    //    then drag it down three rows.
    steps.push(Box::new(|ui, _, _| ui.invoke_set_tab(2)));
    let row0: Rc<RefCell<Option<f32>>> = Default::default();
    for i in 0..40 {
        let r = row0.clone();
        let y = 140.0 + i as f32 * 4.0;
        steps.push(Box::new(move |ui, app, _| {
            if r.borrow().is_some() {
                return;
            }
            if app.borrow().selected_profile == Some(1) {
                *r.borrow_mut() = Some(y - 4.0);
                return;
            }
            ui.window().dispatch_event(press(110.0, y));
            ui.window().dispatch_event(release(110.0, y));
        }));
    }
    let r = row0.clone();
    steps.push(Box::new(move |_, app, log| {
        let names: Vec<_> = app.borrow().profiles.iter().map(|p| p.name.clone()).collect();
        log.push(format!("row 0 found at y={:?}; order before drag: {names:?}", r.borrow()));
    }));
    let r = row0.clone();
    steps.push(Box::new(move |ui, _, _| {
        let y = r.borrow().unwrap_or(250.0) + 4.0;
        ui.window().dispatch_event(press(110.0, y));
    }));
    for k in 1..=12 {
        let r = row0.clone();
        steps.push(Box::new(move |ui, _, _| {
            let y = r.borrow().unwrap_or(250.0) + 4.0 + k as f32 * 8.0;
            ui.window().dispatch_event(mv(110.0, y));
        }));
    }
    let r = row0.clone();
    steps.push(Box::new(move |ui, _, _| {
        let y = r.borrow().unwrap_or(250.0) + 4.0 + 96.0;
        ui.window().dispatch_event(release(110.0, y));
    }));
    steps.push(Box::new(|_, app, log| {
        let names: Vec<_> = app.borrow().profiles.iter().map(|p| p.name.clone()).collect();
        log.push(format!("order after dragging row 0 down by 96 px: {names:?}"));
    }));
    // 5. Theme: manual Light, then back to System (the system scheme is read by Slint from the portal).
    steps.push(Box::new(|ui, _, log| {
        log.push(format!("theme System: dark={} bg={:?}", ui.global::<crate::Theme>().get_dark(), ui.global::<crate::Theme>().get_bg()));
        ui.invoke_set_theme(1);
    }));
    steps.push(Box::new(|ui, _, log| {
        log.push(format!("theme Light: dark={} bg={:?}", ui.global::<crate::Theme>().get_dark(), ui.global::<crate::Theme>().get_bg()));
        ui.invoke_set_theme(0);
    }));
    steps.push(Box::new(|_, _, _| {}));
    steps.push(Box::new(|ui, _, log| {
        log.push(format!("theme System again: dark={} bg={:?}", ui.global::<crate::Theme>().get_dark(), ui.global::<crate::Theme>().get_bg()));
    }));
    steps.push(Box::new(|_, _, log| {
        for l in log.iter() {
            println!("selftest: {l}");
        }
        let _ = slint::quit_event_loop();
    }));

    let weak = ui.as_weak();
    let log = Rc::new(RefCell::new(Vec::new()));
    let i = Rc::new(RefCell::new(0usize));
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
        let Some(ui) = weak.upgrade() else { return };
        let n = *i.borrow();
        if let Some(s) = steps.get(n) {
            s(&ui, &app, &mut log.borrow_mut());
            *i.borrow_mut() += 1;
        }
    });
    t
}

// ---------- keyboard navigation check (T0_SLINT_SELFTEST=kbd) ----------

fn key(ui: &AppWindow, k: impl Into<SharedString>) {
    let t: SharedString = k.into();
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: t.clone() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: t });
}
fn focused(ui: &AppWindow) -> String {
    ui.global::<crate::FocusLog>().get_name().to_string()
}
fn snapshot(ui: &AppWindow, name: &str) -> String {
    let dir = std::env::var("T0_SLINT_KBD_DIR").unwrap_or_else(|_| ".".into());
    let path = format!("{dir}/slint-kbd-{name}.png");
    let buf = ui.window().take_snapshot().expect("snapshot");
    let file = std::fs::File::create(&path).expect("create");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), buf.width(), buf.height());
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(buf.as_bytes()).unwrap();
    path
}

/// Presses Tab (or Shift+Tab) until the focused control's label starts with `prefix`, logging the
/// order of focus stops. A repeated label means the focus went to a text field (they don't log).
fn tab_until(steps: &mut Vec<Step>, prefix: &'static str, max: usize) -> Rc<RefCell<bool>> {
    let done: Rc<RefCell<bool>> = Default::default();
    let done2 = done.clone();
    let trail: Rc<RefCell<Vec<String>>> = Default::default();
    for _ in 0..max {
        let (d, t) = (done.clone(), trail.clone());
        steps.push(Box::new(move |ui, _, _| {
            if *d.borrow() {
                return;
            }
            key(ui, Key::Tab);
            let f = focused(ui);
            if f.starts_with(prefix) {
                *d.borrow_mut() = true;
            }
            t.borrow_mut().push(f);
        }));
    }
    steps.push(Box::new(move |_, _, log| {
        let mut t = trail.borrow().clone();
        t.dedup();
        log.push(format!("Tab ×{} until '{prefix}': {}", trail.borrow().len(), t.join(" → ")));
        if !*done.borrow() {
            log.push(format!("  !! never reached '{prefix}'"));
        }
    }));
    done2
}

pub fn run_keyboard(ui: &AppWindow, app: Rc<RefCell<App>>) -> slint::Timer {
    let mut steps: Vec<Step> = Vec::new();
    // Devices tab, DPI up selected (T0_SLINT_DEMO=mapped). Walk the Tab order to the first tile.
    let _ = tab_until(&mut steps, "tile ", 40);
    steps.push(Box::new(|ui, _, log| log.push(format!("snapshot: {}", snapshot(ui, "tile")))));
    // Arrow focus moves run on the next event-loop pass (`changed` handlers), so read one tick later.
    steps.push(Box::new(|ui, _, _| key(ui, Key::RightArrow)));
    steps.push(Box::new(|ui, _, log| log.push(format!("Right arrow → {}", focused(ui)))));
    steps.push(Box::new(|ui, _, _| key(ui, Key::DownArrow)));
    steps.push(Box::new(|ui, _, log| log.push(format!("Down arrow → {}", focused(ui)))));
    steps.push(Box::new(|ui, app, log| {
        key(ui, Key::Return);
        log.push(format!("Enter → kind {:?}", app.borrow().current_entry().map(|e| e.kind)));
    }));
    steps.push(Box::new(|ui, _, log| log.push(format!("snapshot: {}", snapshot(ui, "tile-moved")))));
    steps.push(Box::new(|ui, _, log| {
        ui.window().dispatch_event(WindowEvent::KeyPressed { text: SharedString::from(Key::Shift) });
        key(ui, Key::Tab);
        ui.window().dispatch_event(WindowEvent::KeyReleased { text: SharedString::from(Key::Shift) });
        log.push(format!("Shift+Tab → {}", focused(ui)));
    }));
    // Right then Down from Default lands on Controller (index 1 + 4 = 5 is DPI on the Naga; see log).
    // The chosen kind now shows a Combo; reach it and open it.
    let ok = tab_until(&mut steps, "combo ", 40);
    steps.push(Box::new(move |ui, _, log| {
        if !*ok.borrow() { return; }
        key(ui, Key::Return);
        log.push(format!("Enter on combo → focus {}", focused(ui)));
    }));
    steps.push(Box::new(|ui, _, log| log.push(format!("snapshot: {}", snapshot(ui, "combo-open")))));
    steps.push(Box::new(|ui, _, log| {
        key(ui, Key::Tab);
        log.push(format!("Tab inside the popup → {}", focused(ui)));
    }));
    steps.push(Box::new(|ui, _, log| {
        key(ui, Key::Tab);
        log.push(format!("Tab again → {}", focused(ui)));
    }));
    steps.push(Box::new(|ui, app, log| {
        key(ui, Key::Return);
        log.push(format!("Enter → DPI action {:?}, focus {}", app.borrow().current_entry().map(|e| e.dpi), focused(ui)));
    }));
    // Key field: Key tile, then Tab to the field, Enter starts the capture, "x" is captured.
    steps.push(Box::new(|ui, _, _| ui.invoke_choose_kind(1)));
    let ok = tab_until(&mut steps, "key field", 40);
    steps.push(Box::new(move |ui, app, log| {
        if !*ok.borrow() { return; }
        key(ui, Key::Return);
        log.push(format!("Enter on the key field → capturing {:?}", app.borrow().capturing));
    }));
    steps.push(Box::new(|ui, _, _| key(ui, "x")));
    steps.push(Box::new(|_, app, log| log.push(format!("then 'x' → key {:?}", app.borrow().current_entry().and_then(|e| e.key)))));
    let ok = tab_until(&mut steps, "behaviour ", 40);
    steps.push(Box::new(move |ui, app, log| {
        if !*ok.borrow() { return; }
        let f = focused(ui);
        key(ui, Key::Space);
        log.push(format!("Space on {f} → behaviour {:?}", app.borrow().current_entry().map(|e| e.behaviour)));
    }));
    // Device list: Shift+Tab back up is long; check the rows by focusing from the start (Tab wraps).
    let _ = tab_until(&mut steps, "device ", 60);
    steps.push(Box::new(|ui, _, _| key(ui, Key::DownArrow)));
    steps.push(Box::new(|ui, _, log| {
        let f = focused(ui);
        key(ui, Key::Return);
        log.push(format!("Down then Enter on the device list → {f}, selected device {}", ui.get_device()));
    }));
    // Profiles: arrows and Alt+Down reorder.
    steps.push(Box::new(|ui, _, _| ui.invoke_set_tab(2)));
    let _ = tab_until(&mut steps, "profile ", 40);
    steps.push(Box::new(|ui, _, _| key(ui, Key::DownArrow)));
    steps.push(Box::new(|ui, _, log| log.push(format!("Down → {}", focused(ui)))));
    steps.push(Box::new(|ui, app, log| {
        let before: Vec<_> = app.borrow().profiles.iter().take(4).map(|p| p.name.clone()).collect();
        ui.window().dispatch_event(WindowEvent::KeyPressed { text: SharedString::from(Key::Alt) });
        key(ui, Key::DownArrow);
        ui.window().dispatch_event(WindowEvent::KeyReleased { text: SharedString::from(Key::Alt) });
        let after: Vec<_> = app.borrow().profiles.iter().take(4).map(|p| p.name.clone()).collect();
        log.push(format!("Alt+Down: {before:?} → {after:?}"));
    }));
    steps.push(Box::new(|ui, _, log| log.push(format!("focus after the move (next tick): {}", focused(ui)))));
    steps.push(Box::new(|ui, _, log| log.push(format!("snapshot: {}", snapshot(ui, "profiles")))));
    steps.push(Box::new(|_, _, log| {
        for l in log.iter() {
            println!("kbd: {l}");
        }
        let _ = slint::quit_event_loop();
    }));

    let weak = ui.as_weak();
    let log = Rc::new(RefCell::new(Vec::new()));
    let i = Rc::new(RefCell::new(0usize));
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_millis(30), move || {
        let Some(ui) = weak.upgrade() else { return };
        let n = *i.borrow();
        if let Some(s) = steps.get(n) {
            s(&ui, &app, &mut log.borrow_mut());
            *i.borrow_mut() += 1;
        }
    });
    t
}
