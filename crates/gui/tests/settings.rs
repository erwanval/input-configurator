//! Layer 3 (ADR 0012): the Settings tab (SPEC §5.1 Macros: Quick record, §6.3 Updates, §6.5
//! Settings, §7.10), wired to a fake service on a real socket, a fake systemd and a release mock
//! on a local port. A G910 slot is known from profile "Q"; settings.toml asks for the dark theme.

mod support;

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use ic_gui::app::App;
use ic_gui::client::{Client, Incoming};
use ic_ipc::Request;
use slint::ComponentHandle;

const SETTINGS: &str = "version = 1\ntheme = \"dark\"\n";

/// systemd as the test sees it: the unit's enabled state, and what was asked.
#[derive(Default)]
struct FakeSystem {
    enabled: Cell<bool>,
    calls: RefCell<Vec<String>>,
}

impl ic_gui::system::System for FakeSystem {
    fn login_enabled(&self) -> Option<bool> {
        Some(self.enabled.get())
    }
    fn set_login(&self, on: bool) -> Result<(), String> {
        self.enabled.set(on);
        self.calls.borrow_mut().push(format!("login {on}"));
        Ok(())
    }
    fn stop_service(&self) {
        self.calls.borrow_mut().push("stop".into());
    }
}

/// The release mock (ADR 0012): GitHub's latest-release answer, on a local port.
fn release_mock() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let mut s = s.unwrap();
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            let body =
                r#"{"tag_name":"v99.0.0","body":"• Naga Trinity: DPI is restored after resume."}"#;
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    format!("http://127.0.0.1:{port}/repos/test/releases/latest")
}

#[test]
fn the_settings_tab_edits_settings_as_batches() {
    let dir = std::env::temp_dir().join(format!("ic-gui-settings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("input-configurator")).unwrap();
    // SAFETY: this test binary has one test and sets the variables before any thread reads them.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &dir);
        std::env::set_var("XDG_STATE_HOME", &dir);
    }
    let listener = UnixListener::bind(dir.join("input-configurator").join(ic_ipc::SOCKET)).unwrap();
    let (seen_tx, seen) = mpsc::channel();
    let extra = vec![
        support::item(
            "profiles/q.toml",
            "version = 1\nname = \"Q\"\n\n[entries]\n\"logitech-g910/1\" = \"g\"\n",
        ),
        support::item("settings.toml", SETTINGS),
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
    let sys = Rc::new(FakeSystem::default());
    sys.enabled.set(true);
    {
        let mut a = app.borrow_mut();
        a.prefs.sys = ic_gui::system::Sys(sys.clone());
        a.prefs.update_url = Some(release_mock());
    }
    for _ in 0..5 {
        let m = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let done = matches!(m, Incoming::Response { .. });
        let mut a = app.borrow_mut();
        a.incoming(m, &client);
        if done && a.data.status.is_some() && !a.data.items.is_empty() {
            break;
        }
    }
    // The service took a batch: the file as it now reads.
    let took = |changes: &[ic_ipc::Change]| {
        let items: Vec<ic_ipc::ConfigItem> = changes
            .iter()
            .map(|c| support::item(&c.path, c.text.as_deref().unwrap()))
            .collect();
        app.borrow_mut().data.update_items(items, &[]);
    };
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.global::<ic_gui::Theme>().set_motion(false);
    ic_gui::app::wire(&w, app.clone(), client.clone());
    app.borrow().render(&w);
    // The theme comes from settings.toml.
    assert_eq!(w.global::<ic_gui::Theme>().get_choice(), 2);

    // The check at start finds a newer version, and says so outside the tab.
    let mut found = false;
    for _ in 0..100 {
        if app.borrow_mut().update_tick()
            && !matches!(
                app.borrow().prefs.update,
                ic_gui::prefs::UpdateState::Checking
            )
        {
            found = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(found, "the check never answered");
    assert!(
        app.borrow().toast.contains("Version 99.0.0 is available"),
        "{}",
        app.borrow().toast
    );

    // The tab: the unit's state is read when it opens.
    w.invoke_tab_changed(4);
    app.borrow_mut().toast.clear();
    app.borrow().render(&w);
    assert_eq!(w.get_prefs().login, 1);
    assert_eq!(w.get_prefs().update_available, "99.0.0");
    support::assert_snapshot(&w, 1320.0, 800.0, "settings-tab");
    // The section list scrolls to Updates and About (the Slint credit, ADR 0011).
    support::activate(&w, "Settings section About");
    support::assert_snapshot(&w, 1320.0, 800.0, "settings-about");
    support::activate(&w, "Settings section General");

    // "Start remapping when I log in" switches the unit, not a file.
    support::activate(&w, "Start remapping when I log in");
    app.borrow().render(&w);
    assert_eq!(*sys.calls.borrow(), ["login false"]);
    assert_eq!(w.get_prefs().login, 0);

    // The tray icon: one batch on settings.toml; hidden, the close setting gets its note.
    support::activate(&w, "Show the tray icon");
    let Request::Apply { label, changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "Hide the tray icon");
    assert_eq!(changes[0].path, "settings.toml");
    assert_eq!(changes[0].base, Some(ic_ipc::version(SETTINGS)));
    assert!(
        changes[0]
            .text
            .as_deref()
            .unwrap()
            .contains("tray-icon = false")
    );
    took(&changes);
    app.borrow().render(&w);
    support::find(
        &w,
        "With the tray icon hidden, remapping keeps running after you close the window, with nothing visible. Open the app to pause or quit.",
    );

    // Quick record as a device button: the G910's MR is suggested; its unlock note comes from
    // the definition, and G1–G9 aren't offered.
    let p = w.get_prefs();
    assert!(
        p.quick_suggest.contains("Logitech G910’s MR key"),
        "{}",
        p.quick_suggest
    );
    support::activate(&w, "Use MR");
    let Request::Apply { label, changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "Quick record: Logitech G910 · MR");
    assert!(
        changes[0]
            .text
            .as_deref()
            .unwrap()
            .contains("quick-record = { type = \"logitech-g910\", input = \"hidpp/MR\" }")
    );
    took(&changes);
    app.borrow().render(&w);
    let p = w.get_prefs();
    assert!(p.quick_button);
    assert!(
        p.quick_unlock
            .starts_with("M1, M2, M3, MR report only while"),
        "{}",
        p.quick_unlock
    );
    assert!(
        p.quick_note.contains("G1–G9 can’t either"),
        "{}",
        p.quick_note
    );
    let options: Vec<String> = {
        use slint::Model;
        p.quick_options.iter().map(|o| o.to_string()).collect()
    };
    assert!(options.iter().all(|o| !o.contains("G1")), "{options:?}");
    assert!(options.contains(&"Razer Naga Trinity · Side 1 (12-button panel)".to_owned()));
    assert!(!options.iter().any(|o| o.ends_with("(2-button panel)")));
    assert_eq!(w.get_quick_record(), "Logitech G910 · MR");

    // Back to a key combination: the button goes. The emergency stop is refused; Ctrl+R is set.
    w.invoke_st_quick_mode(0);
    let Request::Apply { label, changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "Clear the quick-record shortcut");
    took(&changes);
    app.borrow().render(&w);
    support::activate(&w, "Quick-record shortcut");
    assert_eq!(
        next(|r| matches!(r, Request::Capture { .. })),
        Request::Capture { on: true }
    );
    for (key, v) in [
        ("KEY_LEFTCTRL", 1),
        ("KEY_LEFTALT", 1),
        ("KEY_BACKSPACE", 1),
    ] {
        ic_gui::app::on_captured(&app, &client, &format!("kbd/{key}"), v);
    }
    app.borrow().render(&w);
    assert_eq!(
        w.get_prefs().quick_error,
        "Ctrl+Alt+Backspace is the emergency stop: it can’t be the shortcut."
    );
    support::activate(&w, "Quick-record shortcut");
    for (key, v) in [("KEY_LEFTCTRL", 1), ("KEY_R", 1)] {
        ic_gui::app::on_captured(&app, &client, &format!("kbd/{key}"), v);
    }
    let Request::Apply { changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert!(
        changes[0]
            .text
            .as_deref()
            .unwrap()
            .contains("quick-record = { keys = [\"KEY_LEFTCTRL\", \"KEY_R\"] }")
    );
    took(&changes);
    app.borrow().render(&w);
    assert_eq!(w.get_prefs().quick_error, "");

    // The theme switch writes the file too, and the window follows at once.
    w.invoke_set_theme(1);
    let Request::Apply { label, changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "Theme: Light");
    assert!(
        changes[0]
            .text
            .as_deref()
            .unwrap()
            .contains("theme = \"light\"")
    );
    assert_eq!(w.global::<ic_gui::Theme>().get_choice(), 1);
    took(&changes);
    app.borrow().render(&w);
    assert_eq!(w.global::<ic_gui::Theme>().get_choice(), 1);

    // Closing the window stops the service only with "Closing the window keeps remapping
    // running in the tray" off.
    app.borrow().window_closed();
    assert!(!sys.calls.borrow().contains(&"stop".to_owned()));
    support::activate(&w, "Closing the window keeps remapping running in the tray");
    let Request::Apply { changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    took(&changes);
    app.borrow().window_closed();
    assert_eq!(sys.calls.borrow().last().map(String::as_str), Some("stop"));

    // The window's Ctrl shortcuts (SPEC §7.2), listed read-only in the tab: Ctrl+Z and
    // Ctrl+Shift+Z go to the history; Ctrl+F puts the focus in the current list's filter.
    // Each answer says what was undone or redone, with the way back (SPEC §5.2 Undo and redo).
    let toast_after = || loop {
        let m = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let done = matches!(m, Incoming::Response { .. });
        let mut a = app.borrow_mut();
        a.incoming(m, &client);
        if done && !a.toast.is_empty() {
            break (a.toast.clone(), a.toast_action.clone());
        }
    };
    app.borrow_mut().toast.clear();
    assert!(w.invoke_shortcut("z".into(), false));
    assert_eq!(
        next(|r| matches!(r, Request::Undo | Request::Redo)),
        Request::Undo
    );
    assert_eq!(
        toast_after(),
        (format!("Undone: {}", support::UNDONE), "Redo".to_owned())
    );
    app.borrow_mut().toast.clear();
    assert!(w.invoke_shortcut("Z".into(), true));
    assert_eq!(
        next(|r| matches!(r, Request::Undo | Request::Redo)),
        Request::Redo
    );
    assert_eq!(
        toast_after(),
        (format!("Redone: {}", support::UNDONE), "Undo".to_owned())
    );
    assert!(!w.invoke_shortcut("q".into(), false));
    w.invoke_tab_changed(3);
    assert!(w.invoke_shortcut("f".into(), false));
    app.borrow().render(&w);
    assert_eq!(w.get_find_request(), 1);
    // While the drawing has the focus, shortcuts come from the physical keys: Ctrl held on the
    // same keyboard. Without Ctrl, Z is a key for press to find.
    {
        use ic_gui::app::Shortcut;
        let mut a = app.borrow_mut();
        a.stream_input("logitech-g910/1", "kbd/KEY_Z", 1, true, false);
        assert_eq!(a.pending_shortcut, None);
        a.stream_input("logitech-g910/1", "kbd/KEY_LEFTCTRL", 1, true, false);
        a.stream_input("razer-naga-trinity/1", "side12/KEY_W", 1, true, false);
        assert_eq!(a.pending_shortcut, None, "Ctrl of another device");
        a.stream_input("logitech-g910/1", "kbd/KEY_LEFTSHIFT", 1, true, false);
        a.stream_input("logitech-g910/1", "kbd/KEY_Z", 1, true, false);
        assert_eq!(a.pending_shortcut.take(), Some(Shortcut::Redo));
        a.stream_input("logitech-g910/1", "kbd/KEY_LEFTSHIFT", 0, true, false);
        a.stream_input("logitech-g910/1", "kbd/KEY_W", 1, true, false);
        assert_eq!(a.pending_shortcut.take(), Some(Shortcut::Close));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
