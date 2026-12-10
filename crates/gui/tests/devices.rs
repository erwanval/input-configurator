//! Layer 3 (ADR 0012): the Devices tab from fixture data, with no service.

mod support;

use ic_gui::app::App;
use ic_ipc::{ConfigItem, DeviceStatus, Status};
use slint::{ComponentHandle, Model};

fn item(path: &str, text: &str) -> ConfigItem {
    ConfigItem {
        path: path.into(),
        version: ic_ipc::version(text),
        text: Some(text.into()),
        problem: None,
        last_good: false,
    }
}

fn device(type_id: &str, slot: u32, status: &str, preset_id: &str, kind: &str) -> DeviceStatus {
    DeviceStatus {
        name: type_id.into(),
        type_id: type_id.into(),
        slot,
        status: status.into(),
        preset: String::new(),
        preset_id: Some(preset_id.into()),
        temporary: false,
        kind: kind.into(),
        shipped: true,
        ids: "usb".into(),
        ..DeviceStatus::default()
    }
}

fn app() -> App {
    let mut app = App::default();
    app.data.set_items(vec![
        item("profiles/p.toml", "version = 1\nname = \"Ember Knights\"\n[entries]\n\"razer-naga-trinity/1\" = \"n\"\n\"xbox-one-controller/2\" = \"gone\"\n"),
        item(
            "presets/razer-naga-trinity/n.toml",
            "version = 1\nname = \"Action games\"\n[mappings.\"main/BTN_MIDDLE\"]\naction = \"key\"\nkeys = [\"KEY_Q\"]\n[mappings.\"main/BTN_RIGHT\"]\naction = \"disabled\"\n",
        ),
        item(
            "device-settings/razer-naga-trinity/1.toml",
            "version = 1\n[global-buttons.\"main/BTN_SIDE\"]\naction = \"dpi\"\nmode = \"hold\"\nstage = 1\n",
        ),
    ]);
    app.data.status = Some(Status {
        profile: Some("Ember Knights".into()),
        profile_id: Some("p".into()),
        devices: vec![
            device("razer-naga-trinity", 1, "Remapped", "n", "mouse"),
            device("logitech-g910", 1, "Native", "none", "keyboard"),
            device(
                "xbox-one-controller",
                1,
                "Waiting for you to release KEY_A",
                "none",
                "controller",
            ),
        ],
        ..Status::default()
    });
    app.problem = Some(None);
    app
}

#[test]
fn the_devices_tab_shows_slots_statuses_and_the_drawing() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.global::<ic_gui::Theme>().set_motion(false);
    let mut a = app();
    a.selected = Some("main/BTN_MIDDLE".into());
    a.render(&w);
    // The list: headings, then each slot, the unplugged one included.
    let labels = support::labels(&w);
    for l in [
        "Razer Naga Trinity",
        "Logitech G910",
        "Xbox One controller 1",
        "Xbox One controller 2",
        "Wheel click",
        "Changed buttons",
    ] {
        assert!(
            labels.contains(&l.to_owned()),
            "{l} missing from {labels:?}"
        );
    }
    assert_eq!(
        support::find(&w, "Device name")
            .accessible_value()
            .as_deref(),
        Some("Razer Naga Trinity")
    );
    assert_eq!(
        support::find(&w, "Selected button")
            .accessible_value()
            .as_deref(),
        Some("Wheel click")
    );
    w.global::<ic_gui::Theme>().set_choice(2);
    support::assert_snapshot(&w, 1320.0, 800.0, "devices-naga-dark");
    // The editor of a changed button: its action, behaviours and the Global button switch.
    assert_eq!(
        support::find(&w, "Action Key").accessible_item_selected(),
        Some(true)
    );
    for l in [
        "Behaviour Normal",
        "Behaviour Toggle",
        "Behaviour Repeat while held",
        "Global button switch",
    ] {
        support::find(&w, l);
    }
    w.global::<ic_gui::Theme>().set_choice(1);
    support::assert_snapshot(&w, 1320.0, 800.0, "devices-naga-light");
    // The Device settings view: name, DPI stages, Global buttons, slot.
    w.global::<ic_gui::Theme>().set_choice(2);
    w.set_dev_view(1);
    for l in [
        "Device name field",
        "DPI stage 1",
        "+ Add stage",
        "Global button Button behind wheel (front)",
    ] {
        support::find(&w, l);
    }
    support::assert_snapshot(&w, 1320.0, 800.0, "devices-naga-settings");
}

#[test]
fn press_to_find_selects_only_what_the_rules_allow() {
    let mut a = app();
    a.current = Some("razer-naga-trinity/1".into());
    // A side key: only while the drawing has the focus, and it switches to the Side panel view.
    assert!(!a.stream_input("razer-naga-trinity/1", "side12/KEY_4", 1, false, true));
    assert!(a.stream_input("razer-naga-trinity/1", "side12/KEY_4", 1, true, false));
    assert_eq!(a.selected.as_deref(), Some("side12/KEY_4"));
    assert_eq!(a.view, 1);
    // Releases, other devices, the left and right buttons and motion never select.
    assert!(!a.stream_input("razer-naga-trinity/1", "side12/KEY_5", 0, true, true));
    assert!(!a.stream_input("logitech-g910/1", "keys/KEY_A", 1, true, true));
    assert!(!a.stream_input("razer-naga-trinity/1", "main/BTN_LEFT", 1, true, true));
    // With Ctrl held a key is a GUI shortcut.
    a.stream_input("razer-naga-trinity/1", "side12/KEY_LEFTCTRL", 1, true, true);
    assert!(!a.stream_input("razer-naga-trinity/1", "side12/KEY_6", 1, true, true));
    a.stream_input("razer-naga-trinity/1", "side12/KEY_LEFTCTRL", 0, true, true);
    // The wheel and the middle button only over the drawing.
    assert!(!a.stream_input("razer-naga-trinity/1", "main/BTN_MIDDLE", 1, true, false));
    assert!(a.stream_input("razer-naga-trinity/1", "main/BTN_MIDDLE", 1, false, true));
    assert_eq!(a.view, 0);
    assert_eq!(
        a.live.clone().unwrap(),
        ("Wheel click".into(), "Q".into(), false)
    );
    // Not while a dialog is open.
    a.dialog = Some(ic_gui::app::Dialog::Forget("razer-naga-trinity/1".into()));
    assert!(!a.stream_input("razer-naga-trinity/1", "main/BTN_SIDE", 1, false, true));
    a.dialog = None;
    // A DPI action says what it would do.
    assert!(a.stream_input("razer-naga-trinity/1", "main/BTN_SIDE", 1, false, true));
    let (_, text, would) = a.live.clone().unwrap();
    assert!(would && text.contains("Hold for DPI stage 1"), "{text}");
}

#[test]
fn forget_this_slot_says_what_it_deletes() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.global::<ic_gui::Theme>().set_motion(false);
    w.global::<ic_gui::Theme>().set_choice(2);
    let mut a = app();
    a.current = Some("xbox-one-controller/2".into());
    a.dialog = Some(ic_gui::app::Dialog::Forget("xbox-one-controller/2".into()));
    a.render(&w);
    w.set_dev_view(1);
    for l in [
        "Forget Xbox One controller 2?",
        "Forget this slot",
        "Cancel",
        "You can undo this (a destroyed virtual pad isn’t recreated).",
    ] {
        support::find(&w, l);
    }
    let labels = support::labels(&w);
    assert!(
        labels
            .iter()
            .any(|l| l.contains("its entries in 1 profile.")),
        "{labels:?}"
    );
    support::assert_snapshot(&w, 1320.0, 800.0, "devices-forget-dialog");
}

#[test]
fn show_all_devices_lists_hidden_ones_read_only_and_a_kept_pad_can_be_released() {
    use ic_ipc::{ListedDevice, ListedKind};
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.global::<ic_gui::Theme>().set_motion(false);
    w.global::<ic_gui::Theme>().set_choice(2);
    let mut a = app();
    let mut items: Vec<ConfigItem> = a.data.items.values().cloned().collect();
    items.push(item(
        "settings.toml",
        "version = 1\nshow-all-devices = true\n",
    ));
    a.data.set_items(items);
    if let Some(s) = a.data.status.as_mut() {
        s.kept_pads = vec!["xbox-one-controller/2".into()];
    }
    let listed = |name: &str, label: &str, kind, node: &str| ListedDevice {
        name: name.into(),
        label: label.into(),
        kind,
        node: node.into(),
    };
    a.hidden = vec![
        listed(
            "Input Configurator pad",
            "Virtual pad of Xbox One controller 2 (Input Configurator)",
            ListedKind::Own,
            "event30",
        ),
        listed("Steam Virtual Gamepad", "", ListedKind::Other, "event31"),
        listed("Power Button", "", ListedKind::NonInput, "event2"),
    ];
    a.current = Some("xbox-one-controller/2".into());
    a.render(&w);
    w.set_dev_view(1);
    support::assert_snapshot(&w, 1320.0, 800.0, "devices-show-all");
    let labels = support::labels(&w);
    for l in [
        "Virtual pad of Xbox One controller 2 (Input Configurator)",
        "Steam Virtual Gamepad",
        "Power Button",
        "Release this controller…",
        "Forget this slot…",
    ] {
        assert!(
            labels.contains(&l.to_owned()),
            "{l} missing from {labels:?}"
        );
    }
}

#[test]
fn the_status_shows_the_panel_in_use_the_dpi_and_the_player() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.global::<ic_gui::Theme>().set_motion(false);
    w.global::<ic_gui::Theme>().set_choice(2);
    let mut a = app();
    let mut items: Vec<ConfigItem> = a.data.items.values().cloned().collect();
    items.push(item(
        "device-settings/razer-naga-trinity/1.toml",
        "version = 1\ndpi-stages = [800, 1800, 3200]\n",
    ));
    // Values inside the side tiles are cut to the tile, never run into the next one.
    items.retain(|i| i.path != "presets/razer-naga-trinity/n.toml");
    items.push(item(
        "presets/razer-naga-trinity/n.toml",
        "version = 1\nname = \"Action games\"\n[mappings.\"side7/KEY_1\"]\naction = \"key\"\nkeys = [\"KEY_LEFTCTRL\", \"KEY_LEFTSHIFT\", \"KEY_ESC\"]\n[mappings.\"side7/KEY_2\"]\naction = \"key\"\nkeys = [\"KEY_A\"]\nbehaviour = \"turbo\"\ninterval-ms = 500\n",
    ));
    a.data.set_items(items);
    if let Some(s) = a.data.status.as_mut() {
        let naga = &mut s.devices[0];
        naga.panel = Some("side7".into());
        naga.dpi = Some(1800);
        naga.temporary = true;
        s.devices[2].player = Some(1);
    }
    a.view = 1;
    a.render(&w);
    support::assert_snapshot(&w, 1320.0, 800.0, "devices-naga-panel");
    assert_eq!(
        support::find(&w, "Panel 7-button panel").accessible_checked(),
        Some(true)
    );
    assert_eq!(
        support::find(&w, "Panel 2-button panel").accessible_enabled(),
        Some(false)
    );
    let labels = support::labels(&w);
    assert!(
        labels.iter().any(|l| l.starts_with("The profile uses “")),
        "{labels:?}"
    );
    w.set_dev_view(1);
    assert_eq!(
        support::find(&w, "Use DPI stage 2 now").accessible_checked(),
        Some(true)
    );
    // The pad's player number.
    a.current = Some("xbox-one-controller/1".into());
    a.view = 0;
    a.render(&w);
    w.set_dev_view(0);
    support::find(&w, "Player 1");
}

#[test]
fn a_generic_mouse_from_the_service_can_be_converted_to() {
    use slint::Model;
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.global::<ic_gui::Theme>().set_motion(false);
    w.global::<ic_gui::Theme>().set_choice(2);
    let mut a = app();
    // A connected MMO mouse with no type file yet: its definition comes from the service.
    if let Some(s) = a.data.status.as_mut() {
        s.devices.push(DeviceStatus {
            name: "MMO mouse".into(),
            ..device("usb-1234-5678", 1, "Native", "none", "mouse")
        });
    }
    a.data.set_service_definitions([(
        "usb-1234-5678".to_owned(),
        "version = 1\nname = \"MMO mouse\"\nkind = \"mouse\"\ngeneric = true\n\n[[match]]\nbus = \"usb\"\nvid = 0x1234\npid = 0x5678\n\n[[nodes]]\nrole = \"if0\"\ncodes = [\"BTN_LEFT\", \"BTN_RIGHT\", \"BTN_MIDDLE\", \"BTN_SIDE\", \"BTN_EXTRA\"]\n"
            .to_owned(),
    )]);
    a.tab = 2;
    a.preset_sel = Some(("razer-naga-trinity".into(), "n".into()));
    a.open_convert();
    a.render(&w);
    let choices: Vec<String> = w
        .get_dialog()
        .choices
        .iter()
        .map(|c| c.title.to_string())
        .collect();
    assert_eq!(choices, ["MMO mouse"]);
    w.invoke_dialog_choose(0);
    // Without a wired window, take the step the callback takes.
    a.dialog = Some(ic_gui::app::Dialog::ConvertPreview {
        type_id: "razer-naga-trinity".into(),
        id: "n".into(),
        target: "usb-1234-5678".into(),
    });
    a.render(&w);
    let d = w.get_dialog();
    assert_eq!(d.confirm, "Create “Action games (MMO mouse)”");
    let notes: Vec<String> = d.notes.iter().map(|n| n.to_string()).collect();
    assert_eq!(notes[0], "Converted (2): Wheel click, Right button");
    support::assert_snapshot(&w, 1320.0, 800.0, "presets-convert-preview");
}

/// A click on a device in the list whose press and release straddle a render (a streamed event
/// from the mouse that clicks, ROADMAP M4 walkthrough) still selects it: the list keeps its
/// model, so its rows aren't rebuilt between the two.
#[test]
fn a_click_survives_a_render_between_press_and_release() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.window().set_size(slint::LogicalSize::new(1320.0, 800.0));
    let picked = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let p = picked.clone();
    w.on_select_device(move |k| p.borrow_mut().push(k.to_string()));
    let a = app();
    a.render(&w);
    let click = |between: &dyn Fn()| support::click_across(&w, "Logitech G910", between);
    click(&|| a.render(&w));
    assert_eq!(*picked.borrow(), ["logitech-g910/1"]);
    // What the GUI did before: a new model on every render loses the click.
    click(&|| {
        let rows: Vec<_> = slint::Model::iter(&w.get_devices()).collect();
        w.set_devices(slint::ModelRc::new(slint::VecModel::from(rows)));
    });
    assert_eq!(
        *picked.borrow(),
        ["logitech-g910/1"],
        "the old way loses it"
    );
}

#[test]
fn the_dpi_slider_takes_the_value_under_the_pointer() {
    use slint::platform::{PointerEventButton, WindowEvent};
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.window().set_size(slint::LogicalSize::new(1320.0, 800.0));
    let got = std::rc::Rc::new(std::cell::RefCell::new(Vec::<(i32, i32)>::new()));
    let g = got.clone();
    w.on_st_stage(move |i, v| g.borrow_mut().push((i, v)));
    let mut a = app();
    let mut items: Vec<ConfigItem> = a.data.items.values().cloned().collect();
    items.push(item(
        "device-settings/razer-naga-trinity/1.toml",
        "version = 1\ndpi-stages = [800, 1800, 3200]\n",
    ));
    a.data.set_items(items);
    w.set_dev_view(1);
    a.render(&w);
    let st = w.get_settings();
    let (min, max, step) = (st.dpi_min, st.dpi_max, st.dpi_step);
    let slider = support::find(&w, "DPI stage 1");
    let (at, size) = (slider.absolute_position(), slider.size());
    let press = |fraction: f32| {
        // The knob is 16 px wide: its centre runs from 8 px to the width less 8 px.
        let x = at.x + 8.0 + (size.width - 16.0) * fraction;
        let position = slint::LogicalPosition::new(x, at.y + size.height / 2.0);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    press(0.0);
    // Released, it keeps showing the dropped value while the service hasn't answered yet (the
    // stage is still 800 here), instead of jumping back first.
    assert_eq!(
        slider.accessible_value().as_deref(),
        Some(min.to_string().as_str())
    );
    press(1.0);
    press(0.5);
    let half = min + ((max - min) as f32 / 2.0 / step as f32).round() as i32 * step;
    assert_eq!(*got.borrow(), [(0, min), (0, max), (0, half)]);
}

#[test]
fn window_shortcuts_need_ctrl_without_alt_and_work_after_a_tab_switch() {
    use slint::platform::{Key, WindowEvent};
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.window().set_size(slint::LogicalSize::new(1320.0, 800.0));
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let s = seen.clone();
    // Letters only: the modifier keys' own presses come too, and the app ignores them.
    w.on_shortcut(move |t, _| {
        let letter = t.chars().all(|c| c.is_ascii_alphabetic());
        if letter {
            s.borrow_mut().push(t.to_string());
        }
        letter
    });
    w.on_tab_changed({
        let w = w.as_weak();
        move |i| w.unwrap().set_tab(i)
    });
    app().render(&w);
    // A click on the drawing gives it the focus; the Presets tab then removes it.
    {
        use slint::platform::PointerEventButton;
        let list = support::find(&w, "Changed buttons").absolute_position();
        let position = slint::LogicalPosition::new(list.x - 60.0, list.y + 500.0);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    }
    assert!(w.get_drawing_focused(), "the drawing has the focus");
    support::click(&w, "Presets");
    assert_eq!(w.get_tab(), 2);
    let keys = |held: &[Key], letter: &str| {
        let win = w.window();
        for k in held {
            win.dispatch_event(WindowEvent::KeyPressed { text: (*k).into() });
        }
        win.dispatch_event(WindowEvent::KeyPressed {
            text: letter.into(),
        });
        win.dispatch_event(WindowEvent::KeyReleased {
            text: letter.into(),
        });
        for k in held.iter().rev() {
            win.dispatch_event(WindowEvent::KeyReleased { text: (*k).into() });
        }
    };
    // Ctrl+Alt+W is not Ctrl+W (a desktop shortcut of its own).
    keys(&[Key::Control, Key::Alt], "w");
    assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
    // Ctrl+F works before anything in the new tab is clicked.
    keys(&[Key::Control], "f");
    assert_eq!(*seen.borrow(), ["f"]);
}

#[test]
fn a_button_picked_in_the_changed_list_turns_the_drawing_to_its_view() {
    let mut a = app();
    a.current = Some("razer-naga-trinity/1".into());
    a.view = 0;
    a.pick("side12/KEY_1");
    assert_eq!((a.selected.as_deref(), a.view), (Some("side12/KEY_1"), 1));
    a.pick("main/BTN_MIDDLE");
    assert_eq!(
        (a.selected.as_deref(), a.view),
        (Some("main/BTN_MIDDLE"), 0)
    );
}

#[test]
fn undo_and_redo_follow_the_service_history() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    let mut a = app();
    a.render(&w);
    assert!(!w.get_can_undo() && !w.get_can_redo());
    if let Some(s) = a.data.status.as_mut() {
        s.undo = vec!["Wheel click → Q".into(), "New preset".into()];
    }
    a.render(&w);
    assert!(w.get_can_undo() && !w.get_can_redo());
    assert_eq!(
        support::find(&w, "Undo")
            .accessible_description()
            .as_deref(),
        Some("Undo: Wheel click → Q")
    );
}

/// Slint has no tooltips of its own: the hovered control's text shows after a delay, and goes
/// when the pointer leaves (SPEC §4.2, §5.2 and others name what they say).
#[test]
fn tooltips_show_on_hover_and_go_on_leave() {
    use slint::platform::WindowEvent;
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.window().set_size(slint::LogicalSize::new(1320.0, 800.0));
    let mut a = app();
    if let Some(s) = a.data.status.as_mut() {
        s.undo = vec!["Wheel click → Q".into()];
    }
    a.render(&w);
    assert_eq!(support::tooltip(&w), None);
    assert_eq!(
        support::hover(&w, "Undo").as_deref(),
        Some("Undo: Wheel click → Q")
    );
    support::assert_snapshot(&w, 1320.0, 800.0, "tooltip-undo");
    // Away from it: gone at once.
    let position = slint::LogicalPosition::new(660.0, 400.0);
    w.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    assert_eq!(support::tooltip(&w), None);
    // A behaviour card with the online-games warning (SPEC §5.2 Behaviours).
    a.current = Some("razer-naga-trinity/1".into());
    a.selected = Some("main/BTN_MIDDLE".into());
    a.render(&w);
    assert_eq!(
        support::hover(&w, "Behaviour Repeat while held").as_deref(),
        Some(
            "Turbo and macros may break the rules of online competitive games, and some games detect them from input timing."
        )
    );
}

/// SPEC §5.1 Remapping model: a profile switch can cycle through a list picked and ordered in
/// the editor; ▲ ▼ ✕ and *Add* change the list as one mapping change each.
#[test]
fn a_cycle_list_is_edited_in_the_button_editor() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.window().set_size(slint::LogicalSize::new(1320.0, 800.0));
    let mut a = app();
    let mut items: Vec<ConfigItem> = a.data.items.values().cloned().collect();
    items.push(item("profiles/q.toml", "version = 1\nname = \"Desktop\"\n"));
    items.push(item(
        "profiles/r.toml",
        "version = 1\nname = \"Streaming\"\n",
    ));
    items.push(item(
        "presets/razer-naga-trinity/n.toml",
        "version = 1\nname = \"Action games\"\n[mappings.\"main/BTN_MIDDLE\"]\naction = \"profile\"\nmode = \"cycle\"\ntargets = [\"p\", \"q\"]\n",
    ));
    a.data.set_items(items);
    a.current = Some("razer-naga-trinity/1".into());
    a.selected = Some("main/BTN_MIDDLE".into());
    a.render(&w);
    assert_eq!(
        support::find(&w, "Switch to").accessible_value().as_deref(),
        Some("Cycle through a list")
    );
    support::find(&w, "Cycle 1: Ember Knights");
    support::find(&w, "Cycle 2: Desktop");
    assert_eq!(
        support::find(&w, "Move Ember Knights up").accessible_enabled(),
        Some(false)
    );
    assert_eq!(
        support::find(&w, "Add to the cycle")
            .accessible_value()
            .as_deref(),
        Some("+ Add…")
    );
    support::assert_snapshot(&w, 1320.0, 800.0, "editor-cycle");
}

/// SPEC §5.1 Profiles: the editor of a Global button lists the profiles where it is off (No
/// preset there), and shows the preset's own mapping it replaces.
#[test]
fn a_global_button_says_where_it_is_off_and_what_it_replaces() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.window().set_size(slint::LogicalSize::new(1320.0, 800.0));
    let mut a = app();
    let mut items: Vec<ConfigItem> = a.data.items.values().cloned().collect();
    items.push(item("profiles/q.toml", "version = 1\nname = \"Desktop\"\n"));
    items.push(item(
        "presets/razer-naga-trinity/n.toml",
        "version = 1\nname = \"Action games\"\n[mappings.\"main/BTN_SIDE\"]\naction = \"key\"\nkeys = [\"KEY_Q\"]\n",
    ));
    a.data.set_items(items);
    a.current = Some("razer-naga-trinity/1".into());
    a.selected = Some("main/BTN_SIDE".into());
    a.render(&w);
    assert_eq!(
        support::find(&w, "Not active in")
            .accessible_value()
            .as_deref(),
        Some("Not active in: Desktop (No preset)")
    );
    let q = ic_gui::labels::code_label(ic_codes::Code::from_name("KEY_Q").unwrap());
    assert_eq!(
        support::find(&w, "Replaced mapping")
            .accessible_value()
            .map(|v| v.to_string()),
        Some(format!(
            "This preset’s own mapping, {q}, is “replaced by the Global button” and comes back when you turn it off."
        ))
    );
}

/// SPEC §5.1 Macros: the quick-record button is marked on the drawing and in Changed buttons;
/// its editor keeps the mapping it replaces and links to Settings.
#[test]
fn the_quick_record_button_is_marked_and_keeps_its_mapping() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.window().set_size(slint::LogicalSize::new(1320.0, 800.0));
    let mut a = app();
    let mut items: Vec<ConfigItem> = a.data.items.values().cloned().collect();
    items.push(item(
        "settings.toml",
        "version = 1\nquick-record = { type = \"razer-naga-trinity\", input = \"main/BTN_MIDDLE\" }\n",
    ));
    a.data.set_items(items);
    a.current = Some("razer-naga-trinity/1".into());
    a.selected = Some("main/BTN_MIDDLE".into());
    a.render(&w);
    let q = ic_gui::labels::code_label(ic_codes::Code::from_name("KEY_Q").unwrap());
    assert_eq!(
        support::find(&w, "Replaced mapping")
            .accessible_value()
            .map(|v| v.to_string()),
        Some(format!(
            "Its mapping here, {q}, is kept: “replaced by Quick record”."
        ))
    );
    support::find(&w, "Change in Settings");
    support::assert_snapshot(&w, 1320.0, 800.0, "editor-quick-record");
    support::click(&w, "Change in Settings");
    assert_eq!(w.get_tab(), 4);
}

/// SPEC §5.1 Feedback and testing: any press on any device shows in the live strip, another
/// device's named; what the engine emitted replaces the configured text; a macro keeps its
/// name; motion and releases don't count.
#[test]
fn the_live_strip_shows_any_press_and_what_was_sent() {
    let mut a = app();
    a.current = Some("razer-naga-trinity/1".into());
    assert!(a.live_input("razer-naga-trinity/1", "main/BTN_MIDDLE", 1));
    assert_eq!(
        a.live.clone().unwrap(),
        ("Wheel click".into(), "Q".into(), false)
    );
    // The engine sent Q: the same, said by the engine.
    let q = ic_gui::labels::code_label(ic_codes::Code::from_name("KEY_Q").unwrap());
    assert!(a.live_output("razer-naga-trinity/1", "KEY_Q", 1));
    assert_eq!(a.live.clone().unwrap().1, q);
    // Another device: named; its native key is what it sends.
    assert!(a.live_input("logitech-g910/1", "keys/KEY_A", 1));
    let (name, _, would) = a.live.clone().unwrap();
    assert!(name.starts_with("Logitech G910 · ") && !would, "{name}");
    let ctrl = ic_gui::labels::code_label(ic_codes::Code::from_name("KEY_LEFTCTRL").unwrap());
    let c = ic_gui::labels::code_label(ic_codes::Code::from_name("KEY_C").unwrap());
    assert!(a.live_output("logitech-g910/1", "KEY_LEFTCTRL", 1));
    assert!(a.live_output("logitech-g910/1", "KEY_C", 1));
    assert_eq!(a.live.clone().unwrap().1, format!("{ctrl}+{c}"));
    // Another slot's output, a release, motion: nothing changes.
    assert!(!a.live_output("razer-naga-trinity/1", "KEY_B", 1));
    assert!(!a.live_input("razer-naga-trinity/1", "main/REL_X", 1));
    assert!(!a.live_input("razer-naga-trinity/1", "main/BTN_MIDDLE", 0));
    // A DPI action (a Global button here) never takes the output's place.
    assert!(a.live_input("razer-naga-trinity/1", "main/BTN_SIDE", 1));
    assert!(!a.live_output("razer-naga-trinity/1", "KEY_B", 1));
}

/// SPEC §5.2 Undo and redo: the title bar lists the recent changes, undone ones on top.
#[test]
fn the_title_bar_lists_the_recent_changes() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.window().set_size(slint::LogicalSize::new(1320.0, 800.0));
    let mut a = app();
    if let Some(s) = a.data.status.as_mut() {
        s.undo = vec!["Wheel click → Q".into(), "New preset".into()];
        s.redo = vec!["Right button → Disabled".into()];
    }
    a.history_menu = Some((1220.0, 44.0));
    a.render(&w);
    let rows: Vec<String> = w
        .get_menu()
        .rows
        .iter()
        .map(|r| r.label.to_string())
        .collect();
    assert_eq!(
        rows[..3],
        ["Right button → Disabled", "Wheel click → Q", "New preset"]
    );
    assert!(!w.get_menu().rows.row_data(0).unwrap().enabled);
    support::assert_snapshot(&w, 1320.0, 800.0, "history-menu");
}

/// SPEC §5.2 Controllers: a controller without standard gamepad roles is listed, greyed, "Not
/// supported yet" with why, and read-only; it is never Controller 1.
#[test]
fn a_controller_without_standard_roles_is_not_supported_yet() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.window().set_size(slint::LogicalSize::new(1320.0, 800.0));
    let mut a = app();
    if let Some(s) = a.data.status.as_mut() {
        s.devices.push(DeviceStatus {
            unsupported: true,
            ..device("usb-1209-0003", 1, "Native", "none", "controller")
        });
    }
    a.current = Some("usb-1209-0003/1".into());
    a.render(&w);
    assert!(w.get_unsupported());
    assert_eq!(w.get_dev_status().as_str(), "Not supported yet");
    assert!(w.get_dev_status_why().contains("standard gamepad buttons"));
    assert_eq!(
        ic_gui::view::controller1_label(&a.data),
        "Controller 1 (Xbox One controller 1)"
    );
}

/// SPEC §7.12: when the service isn't usable, a banner says so with the way out; nothing
/// pretends to work meanwhile.
#[test]
fn a_banner_says_when_the_service_isnt_usable() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    let mut a = app();
    a.render(&w);
    assert!(!w.get_banner().shown);
    a.problem = Some(Some("connection refused".into()));
    a.render(&w);
    let b = w.get_banner();
    assert!(b.shown);
    assert_eq!(
        (b.title.as_str(), b.action.as_str()),
        ("The remapping service isn't running.", "Start")
    );
    a.problem = Some(None);
    a.other_version = Some("0.0.9".into());
    a.render(&w);
    let b = w.get_banner();
    assert!(b.shown && b.title.contains("another version (0.0.9)"));
    assert_eq!(b.action.as_str(), "Finish update");
}

/// SPEC §5.2 Profiles and state: deleting the active profile says the app goes on with the next
/// profile in list order.
#[test]
fn deleting_the_active_profile_names_the_next_one() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    let mut a = app();
    let mut items: Vec<ConfigItem> = a.data.items.values().cloned().collect();
    items.push(item("profiles/q.toml", "version = 1\nname = \"Desktop\"\n"));
    items.push(item(
        "profiles/r.toml",
        "version = 1\nname = \"Streaming\"\n",
    ));
    items.push(item(
        "settings.toml",
        "version = 1\nprofile-order = [\"q\", \"p\", \"r\"]\n",
    ));
    a.data.set_items(items);
    a.dialog = Some(ic_gui::app::Dialog::DeleteProfile("p".into()));
    a.render(&w);
    assert!(
        w.get_dialog().summary.contains(
            "It is the active profile: the app switches to the next one in the list, “Streaming”."
        ),
        "{}",
        w.get_dialog().summary
    );
    a.dialog = Some(ic_gui::app::Dialog::DeleteProfile("q".into()));
    a.render(&w);
    assert!(!w.get_dialog().summary.contains("active profile"));
}

/// SPEC §5.1 Profiles: the shared-preset dialog for two slots of one profile (the copy is for
/// this slot only) and for a temporary preset (the copy becomes the temporary preset).
#[test]
fn the_shared_preset_dialog_names_slots_and_temporary_presets() {
    let mut a = app();
    let mut items: Vec<ConfigItem> = a.data.items.values().cloned().collect();
    items.push(item(
        "profiles/p.toml",
        "version = 1\nname = \"Ember Knights\"\n[entries]\n\"xbox-one-controller/1\" = \"x\"\n\"xbox-one-controller/2\" = \"x\"\n",
    ));
    items.push(item(
        "presets/xbox-one-controller/x.toml",
        "version = 1\nname = \"Co-op\"\n",
    ));
    a.data.set_items(items);
    if let Some(s) = a.data.status.as_mut() {
        s.devices[2] = device("xbox-one-controller", 1, "Remapped", "x", "controller");
    }
    let m = ic_model::mapping::Mapping {
        action: ic_model::mapping::Action::Disabled,
        ..ic_model::mapping::Mapping::default()
    };
    let slot = ic_gui::view::slots(&a.data)
        .into_iter()
        .find(|s| s.key() == "xbox-one-controller/1")
        .unwrap();
    let e = a
        .shared_edit(&slot, "pad/BTN_SOUTH", &m, "A → Disabled")
        .unwrap();
    assert_eq!(e.others, ["Xbox One controller 2"]);
    assert_eq!(e.copy_title, "Make a copy for Xbox One controller 1 only");
    assert!(!e.temporary && !e.unassigned);
    // The same preset, picked by a button for this session only.
    if let Some(s) = a.data.status.as_mut() {
        s.devices[2].temporary = true;
    }
    let slot = ic_gui::view::slots(&a.data)
        .into_iter()
        .find(|s| s.key() == "xbox-one-controller/1")
        .unwrap();
    let e = a
        .shared_edit(&slot, "pad/BTN_SOUTH", &m, "A → Disabled")
        .unwrap();
    assert!(e.temporary && e.unassigned);
    assert!(
        e.copy_detail.contains("makes it the temporary preset"),
        "{}",
        e.copy_detail
    );
}

/// Long preset names (a temporary preset, "Shared with …") never make the header wider than
/// the window: the markers and the Preset button shrink, cut with "…", and their tooltip
/// shows the whole text (the author's round-2 walkthrough).
#[test]
fn long_names_never_push_the_header_out_of_the_window() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.window().set_size(slint::LogicalSize::new(1320.0, 800.0));
    let mut a = app();
    let long = "M3 keyboard (Logitech Wireless Keyboard PID:4023) for the long evenings";
    let mut items: Vec<ConfigItem> = a.data.items.values().cloned().collect();
    items.push(item(
        "presets/razer-naga-trinity/t.toml",
        &format!("version = 1\nname = \"{long} (copy)\"\n"),
    ));
    items.push(item(
        "presets/razer-naga-trinity/n.toml",
        &format!(
            "version = 1\nname = \"{long}\"\n[mappings.\"main/BTN_RIGHT\"]\naction = \"disabled\"\n"
        ),
    ));
    items.push(item(
        "profiles/q.toml",
        "version = 1\nname = \"A profile with a rather long name too\"\n[entries]\n\"razer-naga-trinity/1\" = \"t\"\n",
    ));
    a.data.set_items(items);
    if let Some(s) = a.data.status.as_mut() {
        s.devices[0].preset_id = Some("t".into());
        s.devices[0].temporary = true;
    }
    a.current = Some("razer-naga-trinity/1".into());
    a.render(&w);
    let preset = support::find(&w, "Preset");
    let right = preset.absolute_position().x + preset.size().width;
    assert!(right <= 1320.0, "the Preset button ends at {right}");
    support::assert_snapshot(&w, 1320.0, 800.0, "devices-long-names");
    // Hovered, what's cut shows whole.
    assert_eq!(support::hover(&w, "Preset"), Some(format!("{long} (copy)")));
    let row = support::hover(&w, "Razer Naga Trinity").unwrap_or_default();
    assert!(
        row.starts_with(&format!("Razer Naga Trinity\nPreset: {long} (copy)")),
        "{row}"
    );
}

/// A dropdown with many choices stays a dozen rows tall and scrolls, opened on the current
/// choice (the quick-record list ran off the screen, round-2 walkthrough).
#[test]
fn a_long_dropdown_scrolls() {
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.window().set_size(slint::LogicalSize::new(1320.0, 800.0));
    let mut a = app();
    let mut items: Vec<ConfigItem> = a.data.items.values().cloned().collect();
    items.push(item(
        "presets/razer-naga-trinity/n.toml",
        "version = 1\nname = \"Action games\"\n[mappings.\"main/BTN_MIDDLE\"]\naction = \"controller\"\nbutton = \"BTN_THUMBR\"\n",
    ));
    a.data.set_items(items);
    a.current = Some("razer-naga-trinity/1".into());
    a.selected = Some("main/BTN_MIDDLE".into());
    a.render(&w);
    let combo = support::find(&w, "Sent to Controller 1 (Xbox One controller 1)");
    combo.invoke_accessible_default_action();
    // R3 is the 13th of 17: the list opens scrolled so that it shows.
    let r3: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&w, "R3")
        .filter(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::ListItem))
        .collect();
    assert_eq!(r3.len(), 1);
    assert_eq!(r3[0].accessible_item_selected(), Some(true));
    support::assert_snapshot(&w, 1320.0, 800.0, "dropdown-long");
}
