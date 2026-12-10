//! Layer 3 (ADR 0012): the Preset menu and the shared-preset dialog (SPEC §5.1 Profiles), wired
//! to a fake service on a real socket. "Action" (`n`) is the Naga's preset in profile "P" and in
//! profile "Q" too, so it is shared.

mod support;

use std::cell::RefCell;
use std::os::unix::net::UnixListener;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use ic_gui::app::App;
use ic_gui::client::{Client, Incoming};
use ic_ipc::Request;
use slint::{ComponentHandle, Model};

#[test]
fn the_preset_menu_and_the_shared_preset_dialog() {
    let dir = std::env::temp_dir().join(format!("ic-gui-presets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("input-configurator")).unwrap();
    // SAFETY: this test binary has one test and sets the variables before any thread reads them.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &dir);
        // No recovery file from a real session offers its draft here.
        std::env::set_var("XDG_STATE_HOME", &dir);
    }
    let listener = UnixListener::bind(dir.join("input-configurator").join(ic_ipc::SOCKET)).unwrap();
    let (seen_tx, seen) = mpsc::channel();
    let extra = vec![
        support::item(
            "profiles/q.toml",
            "version = 1\nname = \"Q\"\n\n[entries]\n\"razer-naga-trinity/1\" = \"n\"\n",
        ),
        support::item(
            "presets/razer-naga-trinity/m.toml",
            "version = 1\nname = \"Menus\"\n",
        ),
    ];
    std::thread::spawn(move || support::fake_service_with(listener, seen_tx, extra));
    let next = |want: fn(&Request) -> bool| loop {
        let r = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        if want(&r) {
            break r;
        }
    };

    let (tx, rx) = mpsc::channel();
    let client = Client::start(move |m| {
        let _ = tx.send(m);
    });
    let app = Rc::new(RefCell::new(App::default()));
    for _ in 0..5 {
        let m = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let done = matches!(m, Incoming::Response { .. });
        let mut a = app.borrow_mut();
        a.incoming(m, &client);
        if done && a.data.status.is_some() && !a.data.items.is_empty() {
            break;
        }
    }

    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.global::<ic_gui::Theme>().set_motion(false);
    w.global::<ic_gui::Theme>().set_choice(2);
    ic_gui::app::wire(&w, app.clone(), client.clone());
    app.borrow().render(&w);

    // The menu: the slot's presets with their uses, then actions on the current one.
    w.invoke_open_presets_at(1300.0, 110.0);
    support::assert_snapshot(&w, 1320.0, 800.0, "presets-menu");
    for l in [
        "No preset",
        "Action",
        "Menus",
        "Duplicate preset “Action”",
        "New preset",
        "Rename…",
    ] {
        support::find(&w, l);
    }
    assert_eq!(
        support::find(&w, "Action")
            .accessible_description()
            .as_deref(),
        Some("2 uses")
    );
    // Picking a preset asks the service (it records the step).
    support::activate(&w, "Menus");
    assert_eq!(
        next(|r| matches!(r, Request::SetPreset { .. })),
        Request::SetPreset {
            slot: "razer-naga-trinity/1".into(),
            preset: "m".into()
        }
    );
    // Duplicate: "Action (copy)", active in the profile, one batch.
    w.invoke_open_presets_at(1300.0, 110.0);
    support::activate(&w, "Duplicate preset “Action”");
    let Request::Apply { label, changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "Duplicate preset “Action”");
    assert_eq!(changes.len(), 2);
    assert!(
        changes[0]
            .text
            .as_deref()
            .unwrap()
            .contains("Action (copy)")
    );
    assert_eq!(changes[1].path, "profiles/p.toml");
    // Rename: a name taken by another preset of the type is refused before sending.
    w.invoke_open_presets_at(1300.0, 110.0);
    support::activate(&w, "Rename…");
    w.invoke_dialog_field("menus".into());
    app.borrow().render(&w);
    let labels = support::labels(&w);
    assert!(
        labels
            .iter()
            .any(|l| l.contains("already a preset of this device")),
        "{labels:?}"
    );
    // Enter in the field confirms, as the button does, but not a refused name.
    let enter = || {
        use slint::platform::{Key, WindowEvent};
        let key: slint::SharedString = Key::Return.into();
        w.window()
            .dispatch_event(WindowEvent::KeyPressed { text: key.clone() });
        w.window()
            .dispatch_event(WindowEvent::KeyReleased { text: key });
    };
    enter();
    assert!(app.borrow().dialog.is_some(), "a refused name stays open");
    w.invoke_dialog_field("Action games".into());
    app.borrow().render(&w);
    enter();
    let Request::Apply { label, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "Rename preset “Action” → “Action games”");

    // A change to a button of the shared preset asks first.
    app.borrow_mut().selected = Some("side12/KEY_1".into());
    app.borrow().render(&w);
    support::activate(&w, "Action Disable");
    app.borrow().render(&w);
    support::assert_snapshot(&w, 1320.0, 800.0, "presets-shared-dialog");
    support::find(&w, "Apply everywhere it’s used (2)");
    // A copy for "P" only: "Action (P)" with the change, on this slot in P.
    support::activate(&w, "Make a copy for “P” only");
    let Request::Apply { changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    let preset = changes[0].text.as_deref().unwrap();
    assert!(
        preset.contains("Action (P)") && preset.contains("disabled"),
        "{preset}"
    );
    assert_eq!(changes[1].path, "profiles/p.toml");
    // "Everywhere" doesn't ask again for that preset.
    support::activate(&w, "Action Disable");
    support::activate(&w, "Apply everywhere it’s used (2)");
    let Request::Apply { changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(changes[0].path, "presets/razer-naga-trinity/n.toml");
    support::activate(&w, "Action Default");
    let Request::Apply { changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(changes[0].path, "presets/razer-naga-trinity/n.toml");

    // The Presets tab: every preset of the type, the selected one's header and drawing.
    w.invoke_tab_changed(2);
    w.invoke_pr_select("razer-naga-trinity".into(), "n".into(), false, false);
    app.borrow().render(&w);
    support::assert_snapshot(&w, 1320.0, 800.0, "presets-tab");
    let rows: Vec<String> = w
        .get_preset_rows()
        .iter()
        .map(|r| format!("{}{}", r.heading, r.name))
        .collect();
    assert_eq!(rows, ["Razer Naga Trinity", "No preset", "Action", "Menus"]);
    assert_eq!(
        support::find(&w, "Used by").accessible_value().as_deref(),
        Some("Used by: P, Q")
    );
    // New and Duplicate here are assigned nowhere.
    w.invoke_pr_new("razer-naga-trinity".into());
    let Request::Apply { changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(changes.len(), 1);
    assert!(changes[0].text.as_deref().unwrap().contains("New preset"));
    w.invoke_pr_select("razer-naga-trinity".into(), "n".into(), false, false);
    w.invoke_pr_duplicate();
    let Request::Apply { changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(changes.len(), 1);
    assert!(
        changes[0]
            .text
            .as_deref()
            .unwrap()
            .contains("Action (copy)")
    );
    // A change to the shared preset from here: a copy assigned nowhere, or everywhere.
    app.borrow_mut().dont_ask.clear();
    w.invoke_pr_select("razer-naga-trinity".into(), "n".into(), false, false);
    app.borrow_mut().selected = Some("side12/KEY_2".into());
    app.borrow().render(&w);
    support::activate(&w, "Action Disable");
    app.borrow().render(&w);
    support::activate(&w, "Make a copy");
    let Request::Apply { changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(changes.len(), 1);
    assert!(
        changes[0]
            .text
            .as_deref()
            .unwrap()
            .contains("Action (copy)")
    );
    // No other known mouse: nothing to convert to.
    w.invoke_pr_convert();
    assert!(app.borrow().toast.starts_with("No other known device"));
    // Delete the shared preset: both profiles' entries go, then its file; one batch.
    w.invoke_pr_select("razer-naga-trinity".into(), "n".into(), false, false);
    w.invoke_pr_delete();
    app.borrow().render(&w);
    support::assert_snapshot(&w, 1320.0, 800.0, "presets-delete-dialog");
    support::activate(&w, "Switch them to No preset and delete");
    let Request::Apply { label, changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "Delete preset “Action”");
    let paths: Vec<(&str, bool)> = changes
        .iter()
        .map(|c| (c.path.as_str(), c.text.is_some()))
        .collect();
    assert_eq!(
        paths,
        [
            ("profiles/p.toml", true),
            ("profiles/q.toml", true),
            ("presets/razer-naga-trinity/n.toml", false)
        ]
    );
    assert!(!changes[0].text.as_deref().unwrap().contains("razer"));
    let _ = std::fs::remove_dir_all(&dir);
}
