//! Spike T0, Slint build: the Devices tab with the button editor, and the Profiles tab.
//! All state lives in `t0_core::App`; `refresh` pushes it into the UI after every change.

use std::{cell::RefCell, rc::Rc, time::Duration};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel, platform::Key};
use t0_core::{ActionKind, App, Behaviour, DeviceKind, Interval, Palette, ProfileSort, Rgba, Side};

slint::include_modules!();

mod selftest;
mod settings;

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

/// Updates a model row by row when its length is unchanged, so the repeated elements (and the one
/// holding the keyboard focus) are kept; returns a new model otherwise.
fn sync<T: Clone + PartialEq + 'static>(cur: ModelRc<T>, v: Vec<T>) -> Option<ModelRc<T>> {
    use slint::Model;
    if let Some(vm) = cur.as_any().downcast_ref::<VecModel<T>>() {
        if vm.row_count() == v.len() {
            for (i, x) in v.into_iter().enumerate() {
                if vm.row_data(i).as_ref() != Some(&x) {
                    vm.set_row_data(i, x);
                }
            }
            return None;
        }
    }
    Some(model(v))
}

macro_rules! set_model {
    ($ui:expr, $get:ident, $set:ident, ($v:expr $(,)?)) => {
        if let Some(m) = sync($ui.$get(), $v) {
            $ui.$set(m);
        }
    };
}

fn col(c: Rgba) -> slint::Color {
    slint::Color::from_argb_u8(c.3, c.0, c.1, c.2)
}

fn apply_palette(ui: &AppWindow, p: &Palette) {
    let t = ui.global::<Theme>();
    t.set_bg(col(p.bg));
    t.set_panel(col(p.panel));
    t.set_panel2(col(p.panel2));
    t.set_panel3(col(p.panel3));
    t.set_line(col(p.line));
    t.set_line2(col(p.line2));
    t.set_text(col(p.text));
    t.set_muted(col(p.muted));
    t.set_faint(col(p.faint));
    t.set_accent(col(p.accent));
    t.set_accent_soft(col(p.accent_soft));
    t.set_on_accent(col(p.on_accent));
    t.set_mapped(col(p.mapped));
    t.set_mapped_soft(col(p.mapped_soft));
    t.set_rec(col(p.rec));
    t.set_rec_soft(col(p.rec_soft));
    t.set_rec_text(col(p.rec_text));
    t.set_ok(col(p.ok));
    t.set_body_fill(col(p.body_fill));
    t.set_body_stroke(col(p.body_stroke));
    t.set_well(col(p.well));
    t.set_hs_fill(col(p.hs_fill));
    t.set_hs_stroke(col(p.hs_stroke));
    t.set_hs_hover_fill(col(p.hs_hover_fill));
    t.set_hs_mapped_fill(col(p.hs_mapped_fill));
    t.set_hs_sel_fill(col(p.hs_sel_fill));
    t.set_lead(col(p.lead));
    t.set_lead_mapped(col(p.lead_mapped));
    t.set_anchor_dot(col(p.anchor_dot));
    t.set_callout_sel_bg(col(p.callout_sel_bg));
}

/// Picks the palette for the theme choice; "System" uses Slint's own reading of the portal setting.
fn apply_theme(ui: &AppWindow) {
    let dark = ui.global::<Theme>().get_dark();
    apply_palette(ui, if dark { &t0_core::DARK } else { &t0_core::LIGHT });
}

fn kind_index(k: ActionKind) -> i32 {
    ActionKind::ALL.iter().position(|x| *x == k).unwrap_or(0) as i32
}

fn beh_index(b: Behaviour) -> i32 {
    Behaviour::ALL.iter().position(|x| *x == b).unwrap_or(0) as i32
}

fn refresh(ui: &AppWindow, app: &App) {
    let dev = app.dev();
    // Title bar
    ui.set_active_profile(app.active_profile_name().into());
    ui.set_remapping(app.remapping);
    ui.set_can_undo(!app.undo.is_empty());
    // Device list
    set_model!(ui, get_devices, set_devices, (
        app.devices
            .iter()
            .map(|d| DeviceItem {
                name: d.name.into(),
                preset: if d.id == "generic" { "No preset".into() } else { "Action games".into() },
                changed: app.changed_count(d.id) as i32,
                kind: match d.kind {
                    DeviceKind::Mouse => 0,
                    DeviceKind::Keyboard => 1,
                    DeviceKind::Controller => 2,
                },
            })
            .collect(),
    ));
    ui.set_device(app.device as i32);
    ui.set_dev_name(dev.name.into());
    ui.set_dev_connection(dev.connection.into());
    ui.set_dev_usb(dev.usb_id.into());
    let preset = if dev.id == "generic" { "Everyday" } else { "Action games" };
    ui.set_preset(preset.into());
    ui.set_capturing(app.capturing.is_some());
    set_model!(ui, get_mods, set_mods, (app.capturing.clone().unwrap_or_default().into_iter().map(SharedString::from).collect()));
    // Stage
    ui.set_has_drawing(dev.drawing.is_some());
    if let Some(d) = &dev.drawing {
        ui.set_dw(d.width as f32);
        ui.set_dh(d.height as f32);
        set_model!(ui, get_body, set_body, (d.body.iter().map(|b| ShapeItem { d: b.d.clone().into(), well: b.class == "well" }).collect()));
        set_model!(ui, get_hotspots, set_hotspots, (
            d.hotspots
                .iter()
                .map(|h| {
                    let (value, badge, mapped) = app.callout(&h.id);
                    let ls = h.lead_start();
                    HotspotItem {
                        id: h.id.clone().into(),
                        d: h.d.clone().into(),
                        lead: format!("M{} {} L{} {}", ls.x, ls.y, h.anchor.x, h.anchor.y).into(),
                        name: h.name.clone().into(),
                        value: value.into(),
                        badge: badge.unwrap_or("").into(),
                        mapped,
                        selected: app.selected.as_deref() == Some(&h.id),
                        hovered: app.hovered.as_deref() == Some(&h.id),
                        lx: h.label.x as f32,
                        ly: h.label.y as f32,
                        ax: h.anchor.x as f32,
                        ay: h.anchor.y as f32,
                        side: match h.side {
                            Side::Left => 0,
                            Side::Right => 1,
                            Side::Center => 2,
                        },
                    }
                })
                .collect(),
        ));
    } else {
        set_model!(ui, get_inputs, set_inputs, (
            dev.inputs()
                .into_iter()
                .map(|(id, name, _)| {
                    let (value, badge, mapped) = app.callout(&id);
                    InputItem {
                        selected: app.selected.as_deref() == Some(&id),
                        id: id.into(),
                        name: name.into(),
                        value: value.into(),
                        badge: badge.unwrap_or("").into(),
                        mapped,
                    }
                })
                .collect(),
        ));
    }
    ui.set_over_input(app.hovered.is_some());
    // Editor
    let entry = app.current_entry();
    ui.set_has_selection(entry.is_some());
    if let (Some(e), Some(id)) = (entry, app.selected.as_deref()) {
        let default = dev.input_default(id);
        ui.set_input_name(dev.input_name(id).into());
        ui.set_input_default(default.clone().into());
        ui.set_changed(e.is_changed());
        set_model!(ui, get_tiles, set_tiles, (
            ActionKind::ALL
                .iter()
                .filter(|k| **k != ActionKind::Dpi || dev.has_dpi || e.kind == ActionKind::Dpi)
                .map(|k| TileItem { label: k.label().into(), icon: k.icon().into(), on: e.kind == *k, kind: kind_index(*k) })
                .collect(),
        ));
        ui.set_kind(kind_index(e.kind));
        set_model!(ui, get_caps, set_caps, (e.key.as_deref().map(|k| t0_core::keycaps(k).into_iter().map(SharedString::from).collect()).unwrap_or_default()));
        match e.options() {
            Some((label, opts, cur)) => {
                ui.set_option_label(label.into());
                set_model!(ui, get_options, set_options, (opts.iter().map(|s| SharedString::from(*s)).collect()));
                ui.set_option(cur.into());
            }
            None => ui.set_option_label("".into()),
        }
        ui.set_default_text(match e.kind {
            ActionKind::Default => format!("Does what it does out of the box: {default}."),
            ActionKind::Disable => "This button won't do anything.".into(),
            _ => String::new(),
        }
        .into());
        let is_macro = e.kind == ActionKind::Macro;
        set_model!(ui, get_behaviours, set_behaviours, (
            Behaviour::ALL
                .iter()
                .filter(|b| !is_macro || b.for_macro())
                .map(|b| {
                    let (tl_in, tl_out) = b.timeline();
                    BehItem {
                        name: b.label(is_macro).into(),
                        desc: b.description(is_macro).into(),
                        on: e.behaviour == *b,
                        disabled: e.kind.normal_only() && *b != Behaviour::Normal,
                        tl_in: tl_in.into(),
                        tl_out: tl_out.into(),
                        value: beh_index(*b),
                    }
                })
                .collect(),
        ));
        ui.set_normal_only(e.kind.normal_only());
        let rep = matches!(e.behaviour, Behaviour::Repeat | Behaviour::ToggleRepeat) && !e.kind.normal_only();
        ui.set_show_interval(rep);
        ui.set_interval_title(if is_macro { "Pause between loops" } else { "Repeat every" }.into());
        ui.set_interval_fixed(e.interval == Interval::Fixed);
        // Number fields are only rewritten when the value differs, so typing isn't disturbed.
        for (get, set, v) in [
            (AppWindow::get_every_ms as fn(&AppWindow) -> SharedString, AppWindow::set_every_ms as fn(&AppWindow, SharedString), e.every_ms),
            (AppWindow::get_min_ms, AppWindow::set_min_ms, e.min_ms),
            (AppWindow::get_max_ms, AppWindow::set_max_ms, e.max_ms),
        ] {
            if get(ui).parse::<u32>().ok() != Some(v) {
                set(ui, v.to_string().into());
            }
        }
        ui.set_rate_hint(e.rate_hint().into());
    }
    // Profiles
    let q = ui_menu_filter(ui);
    set_model!(ui, get_menu_profiles, set_menu_profiles, (
        app.profiles
            .iter()
            .enumerate()
            .filter(|(_, p)| p.name.to_lowercase().contains(&q))
            .map(|(i, p)| ProfileItem { id: p.id as i32, index: i as i32, name: p.name.clone().into(), active: p.id == app.active_profile, selected: false })
            .collect(),
    ));
    set_model!(ui, get_profiles, set_profiles, (
        app.visible_profiles()
            .into_iter()
            .map(|(i, p)| ProfileItem {
                id: p.id as i32,
                index: i as i32,
                name: p.name.clone().into(),
                active: p.id == app.active_profile,
                selected: Some(p.id) == app.selected_profile,
            })
            .collect(),
    ));
    ui.set_profile_total(app.profiles.len() as i32);
    ui.set_custom_order(app.profile_sort == ProfileSort::Custom);
    let sel = app.profiles.iter().find(|p| Some(p.id) == app.selected_profile);
    ui.set_profile_name(sel.map(|p| p.name.clone()).unwrap_or_default().into());
    ui.set_profile_active(sel.is_some_and(|p| p.id == app.active_profile));
    ui.set_folder(app.export_folder.clone().unwrap_or_default().into());
    ui.set_toast(app.toast.clone().unwrap_or_default().into());
}

thread_local! {
    static MENU_FILTER: RefCell<String> = const { RefCell::new(String::new()) };
}
fn ui_menu_filter(_ui: &AppWindow) -> String {
    MENU_FILTER.with(|f| f.borrow().to_lowercase())
}

/// Display name for a key event's text; `(name, is_modifier)`.
fn key_name(text: &str) -> Option<(String, bool)> {
    let is = |k: Key| SharedString::from(k) == text;
    let mods = [(Key::Control, "Ctrl"), (Key::ControlR, "Ctrl"), (Key::Shift, "Shift"), (Key::ShiftR, "Shift"), (Key::Alt, "Alt"), (Key::AltGr, "AltGr"), (Key::Meta, "Super"), (Key::MetaR, "Super")];
    for (k, n) in mods {
        if is(k) {
            return Some((n.into(), true));
        }
    }
    let named = [
        (Key::Escape, "Esc"),
        (Key::Return, "Enter"),
        (Key::Tab, "Tab"),
        (Key::Backtab, "Tab"),
        (Key::Backspace, "Backspace"),
        (Key::Delete, "Delete"),
        (Key::Insert, "Insert"),
        (Key::Home, "Home"),
        (Key::End, "End"),
        (Key::PageUp, "PageUp"),
        (Key::PageDown, "PageDown"),
        (Key::UpArrow, "Up"),
        (Key::DownArrow, "Down"),
        (Key::LeftArrow, "Left"),
        (Key::RightArrow, "Right"),
        (Key::Space, "Space"),
        (Key::CapsLock, "CapsLock"),
        (Key::Menu, "Menu"),
        (Key::Pause, "Pause"),
        (Key::ScrollLock, "ScrollLock"),
        (Key::SysReq, "PrintScreen"),
    ];
    for (k, n) in named {
        if is(k) {
            return Some((n.into(), false));
        }
    }
    let fkeys = [Key::F1, Key::F2, Key::F3, Key::F4, Key::F5, Key::F6, Key::F7, Key::F8, Key::F9, Key::F10, Key::F11, Key::F12];
    for (i, k) in fkeys.into_iter().enumerate() {
        if is(k) {
            return Some((format!("F{}", i + 1), false));
        }
    }
    let c = text.chars().next()?;
    if c.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&c) {
        return None; // another special key we don't name in the spike
    }
    Some((text.to_uppercase(), false))
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    // Wayland app id (and X11 WM class), set after the platform exists and before the window is shown.
    // The real app would use its desktop file's name.
    slint::set_xdg_app_id("input-configurator")?;
    let app = Rc::new(RefCell::new(App::new()));
    let toast_timer = Rc::new(slint::Timer::default());

    if std::env::var("T0_SLINT_NO_ANIM").is_ok() {
        ui.global::<Theme>().set_motion(false);
    }
    apply_theme(&ui);
    {
        let weak = ui.as_weak();
        ui.on_dark_changed(move || {
            if let Some(ui) = weak.upgrade() {
                apply_theme(&ui);
            }
        });
    }

    // Wraps a handler: run it on the app, then refresh the UI (and the toast timer).
    let wire = {
        let ui_weak = ui.as_weak();
        let app = app.clone();
        let toast_timer = toast_timer.clone();
        move |f: &dyn Fn(&mut App, &AppWindow)| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let had_toast = app.borrow().toast.clone();
            f(&mut app.borrow_mut(), &ui);
            let now = app.borrow().toast.clone();
            if now.is_some() && now != had_toast || now.is_some() && !toast_timer.running() {
                let (app2, weak2) = (app.clone(), ui_weak.clone());
                toast_timer.start(slint::TimerMode::SingleShot, Duration::from_secs(4), move || {
                    app2.borrow_mut().toast = None;
                    if let Some(ui) = weak2.upgrade() {
                        refresh(&ui, &app2.borrow());
                    }
                });
            }
            refresh(&ui, &app.borrow());
        }
    };
    let wire = Rc::new(wire);
    macro_rules! on {
        ($setter:ident, |$app:ident, $ui:ident $(, $arg:ident : $t:ty)*| $body:expr) => {{
            let w = wire.clone();
            ui.$setter(move |$($arg: $t),*| w(&|$app: &mut App, $ui: &AppWindow| { let _ = &$ui; $body; }));
        }};
    }

    on!(on_set_tab, |a, ui, i: i32| {
        a.capturing = None;
        ui.set_tab(i)
    });
    on!(on_set_theme, |_a, ui, i: i32| {
        ui.global::<Theme>().set_choice(i);
        apply_theme(ui)
    });
    on!(on_menu_filter, |_a, _ui, t: SharedString| MENU_FILTER.with(|f| *f.borrow_mut() = t.to_string()));
    on!(on_activate_profile, |a, _ui, id: i32| a.active_profile = id as u32);
    on!(on_toggle_remap, |a, _ui| a.remapping = !a.remapping);
    on!(on_undo, |a, _ui| a.undo());
    on!(on_select_device, |a, _ui, i: i32| a.select_device(i as usize));
    on!(on_hover, |a, _ui, x: f32, y: f32| {
        let h = a.dev().drawing.as_ref().and_then(|d| d.hit(x as f64, y as f64).map(|i| d.hotspots[i].id.clone()));
        a.hovered = h
    });
    on!(on_click, |a, _ui, x: f32, y: f32| {
        if let Some(h) = a.dev().drawing.as_ref().and_then(|d| d.hit(x as f64, y as f64).map(|i| d.hotspots[i].id.clone())) {
            a.select_input(Some(h))
        }
    });
    on!(on_pick, |a, _ui, id: SharedString| a.select_input(Some(id.to_string())));
    on!(on_choose_kind, |a, _ui, k: i32| {
        let k = ActionKind::ALL[k as usize];
        a.capturing = None;
        a.edit(|e| e.kind = k);
        // A key action without a key starts capturing at once.
        if k == ActionKind::Key && a.current_entry().is_some_and(|e| e.key.is_none()) {
            a.capturing = Some(vec![]);
        }
    });
    on!(on_start_capture, |a, ui| {
        a.capturing = Some(vec![]);
        ui.invoke_focus_capture()
    });
    on!(on_cancel_capture, |a, _ui| a.capturing = None);
    on!(on_set_option, |a, _ui, v: SharedString| a.edit(|e| e.set_option(&v)));
    on!(on_set_behaviour, |a, _ui, b: i32| a.edit(|e| e.behaviour = Behaviour::ALL[b as usize]));
    on!(on_set_interval_fixed, |a, _ui, f: bool| a.edit(|e| e.interval = if f { Interval::Fixed } else { Interval::Random }));
    on!(on_set_ms, |a, _ui, which: i32, t: SharedString| {
        if let Ok(v) = t.parse::<u32>() {
            let v = v.clamp(10, 60_000);
            a.edit(|e| match which {
                0 => {
                    e.every_ms = v;
                    e.interval = Interval::Fixed
                }
                1 => {
                    e.min_ms = v;
                    e.interval = Interval::Random
                }
                _ => {
                    e.max_ms = v;
                    e.interval = Interval::Random
                }
            })
        }
    });
    on!(on_reset, |a, _ui| a.reset_selected());
    on!(on_plist_filter, |a, _ui, t: SharedString| a.profile_filter = t.to_string());
    on!(on_set_custom_order, |a, _ui, c: bool| a.profile_sort = if c { ProfileSort::Custom } else { ProfileSort::Alpha });
    on!(on_select_profile, |a, _ui, id: i32| a.selected_profile = Some(id as u32));
    on!(on_move_profile, |a, _ui, from: i32, to: i32| a.move_profile(from as usize, to as usize));

    // Key capture: the window's key events, while capturing.
    {
        let w = wire.clone();
        ui.on_key_down(move |text, ctrl, shift, alt, meta| {
            let Some((name, is_mod)) = key_name(&text) else { return true };
            w(&|a: &mut App, ui: &AppWindow| {
                if !is_mod {
                    for (on, m) in [(ctrl, "Ctrl"), (shift, "Shift"), (alt, "Alt"), (meta, "Super")] {
                        if on {
                            a.capture_key(m, true);
                        }
                    }
                }
                a.capture_key(&name, is_mod);
                if a.capturing.is_none() {
                    // Capture finished: give focus back to the window, not the scope.
                    let _ = ui;
                }
            });
            true
        });
        let w = wire.clone();
        ui.on_key_up(move |text| {
            if let Some((name, true)) = key_name(&text) {
                w(&|a: &mut App, _ui: &AppWindow| a.capture_release(&name));
            }
            true
        });
    }

    // Folder picker through xdg-desktop-portal (rfd), as an async task on Slint's event loop.
    {
        let ui_weak = ui.as_weak();
        let app = app.clone();
        ui.on_choose_folder(move || {
            let ui_weak = ui_weak.clone();
            let app = app.clone();
            let ui = ui_weak.upgrade().unwrap();
            let mut dialog = rfd::AsyncFileDialog::new().set_title("Export to folder");
            dialog = dialog.set_parent(&ui.window().window_handle());
            let fut = dialog.pick_folder();
            slint::spawn_local(async move {
                if let Some(folder) = fut.await {
                    app.borrow_mut().export_folder = Some(folder.path().display().to_string());
                    if let Some(ui) = ui_weak.upgrade() {
                        refresh(&ui, &app.borrow());
                    }
                }
            })
            .expect("spawn_local");
        });
    }

    // Spike-only: start on a given tab/selection for screenshots (T0_SLINT_DEMO=capture|light|profiles|mapped).
    if let Ok(demo) = std::env::var("T0_SLINT_DEMO") {
        let mut a = app.borrow_mut();
        match demo.as_str() {
            "mapped" => a.select_input(Some("dpiup".into())),
            "capture" => {
                a.select_input(Some("dpiup".into()));
                a.capturing = Some(vec!["Ctrl".into(), "Shift".into()]);
            }
            "light" => {
                ui.global::<Theme>().set_choice(1);
                a.select_input(Some("right".into()));
            }
            "profiles" => ui.set_tab(2),
            "picker" => {
                ui.set_tab(2);
                let weak = ui.as_weak();
                slint::Timer::single_shot(Duration::from_millis(1000), move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.invoke_choose_folder();
                    }
                });
            }
            "xbox" => {
                a.select_device(1);
                a.select_input(Some("X".into()));
            }
            "generic" => a.select_device(2),
            _ => {}
        }
    }
    apply_theme(&ui);
    refresh(&ui, &app.borrow());
    if settings::setup(&ui) {
        ui.set_tab(3);
    }
    // Spike-only: save the window's own rendering and quit (screenshots without racing other windows).
    let snap_timer = slint::Timer::default();
    if let Ok(path) = std::env::var("T0_SLINT_SNAPSHOT") {
        let weak = ui.as_weak();
        snap_timer.start(slint::TimerMode::SingleShot, Duration::from_millis(1500), move || {
            let ui = weak.upgrade().unwrap();
            let buf = ui.window().take_snapshot().expect("snapshot");
            let file = std::fs::File::create(&path).expect("create");
            let mut enc = png::Encoder::new(std::io::BufWriter::new(file), buf.width(), buf.height());
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(buf.as_bytes()).unwrap();
            let _ = slint::quit_event_loop();
        });
    }
    let _selftest = std::env::var("T0_SLINT_SELFTEST").is_ok().then(|| {
        // Start after the window has its size.
        let (weak, app) = (ui.as_weak(), app.clone());
        let holder = Rc::new(RefCell::new(None));
        let h2 = holder.clone();
        slint::Timer::single_shot(Duration::from_millis(800), move || {
            if let Some(ui) = weak.upgrade() {
                *h2.borrow_mut() = Some(if std::env::var("T0_SLINT_SELFTEST").as_deref() == Ok("kbd") { selftest::run_keyboard(&ui, app) } else { selftest::run(&ui, app) });
            }
        });
        holder
    });
    ui.run()
}
