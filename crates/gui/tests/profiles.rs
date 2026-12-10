//! Layer 3 (ADR 0012): the Profiles tab and the title bar's profile menu (SPEC §5.1 Profiles,
//! Long lists), wired to a fake service on a real socket. Profiles "P" (active) and "Q" both put
//! the Naga on "Action"; "Menus" is unused.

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
fn the_profiles_tab_edits_profiles_as_batches() {
    let dir = std::env::temp_dir().join(format!("ic-gui-profiles-{}", std::process::id()));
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
        // A known G910 slot, not connected, with a preset of its own type.
        support::item(
            "presets/logitech-g910/k.toml",
            "version = 1\nname = \"Keys\"\n",
        ),
        support::item(
            "device-settings/logitech-g910/1.toml",
            "version = 1\nname = \"Board\"\n",
        ),
        support::item(
            "settings.toml",
            "version = 1\nprofile-order = [\"q\", \"p\"]\n",
        ),
        ic_ipc::ConfigItem {
            problem: Some("line 2: expected a value".into()),
            ..support::item("profiles/z.toml", "version = 1\nname =\n")
        },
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
    w.invoke_tab_changed(3);
    app.borrow().render(&w);
    support::assert_snapshot(&w, 1320.0, 800.0, "profiles-tab");
    // The custom order; the active profile shown first.
    let names: Vec<String> = w
        .get_profiles()
        .iter()
        .map(|p| p.name.to_string())
        .collect();
    assert_eq!(names, ["Q", "P", "z"]);
    assert_eq!(w.get_profile_page().name, "P");
    assert_eq!(
        support::find(&w, "Preset of Razer Naga Trinity")
            .accessible_value()
            .as_deref(),
        Some("Action")
    );
    // Each device lists its own type's presets: every row has a list of its own.
    let rows = w.get_profile_page().rows;
    let options = |device: &str| {
        rows.iter()
            .find(|r| r.device == device)
            .map(|r| r.options.iter().map(|o| o.to_string()).collect::<Vec<_>>())
            .unwrap_or_else(|| panic!("no row for {device}"))
    };
    let (naga, board) = (options("Razer Naga Trinity"), options("Board"));
    assert!(
        naga.contains(&"Menus".into()) && !naga.contains(&"Keys".into()),
        "{naga:?}"
    );
    assert!(
        board.contains(&"Keys".into()) && !board.contains(&"Menus".into()),
        "{board:?}"
    );
    // Edit ↗ opens the preset in the Presets tab.
    support::activate(&w, "Edit the preset of Razer Naga Trinity");
    app.borrow().render(&w);
    assert_eq!(w.get_tab(), 2);
    assert_eq!(
        app.borrow().preset_sel,
        Some(("razer-naga-trinity".to_owned(), "n".to_owned()))
    );
    w.invoke_tab_changed(3);
    // Q's entry, from the page: one batch on Q's file.
    w.invoke_pf_select("q".into(), false, false);
    w.invoke_pf_set_entry("razer-naga-trinity/1".into(), "Menus".into());
    let Request::Apply { label, changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "Q: Razer Naga Trinity → Menus");
    assert_eq!(changes[0].path, "profiles/q.toml");
    assert!(changes[0].text.as_deref().unwrap().contains("= \"m\""));
    // No preset removes the entry.
    w.invoke_pf_set_entry("razer-naga-trinity/1".into(), "No preset".into());
    let Request::Apply { changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert!(!changes[0].text.as_deref().unwrap().contains("razer"));
    // Activate.
    support::activate(&w, "Activate");
    assert_eq!(
        next(|r| matches!(r, Request::SelectProfile { .. })),
        Request::SelectProfile {
            profile: "q".into()
        }
    );
    // New profile: its file, and the end of the custom order.
    w.invoke_pf_new();
    let Request::Apply { label, changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "New profile “New profile”");
    assert_eq!(changes[1].path, "settings.toml");
    assert!(
        changes[1]
            .text
            .as_deref()
            .unwrap()
            .contains("profile-order = [\"q\", \"p\", \"")
    );
    // Duplicate Q: right after Q.
    w.invoke_pf_select("q".into(), false, false);
    w.invoke_pf_duplicate();
    let Request::Apply { changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert!(changes[0].text.as_deref().unwrap().contains("Q (copy)"));
    assert!(
        changes[1]
            .text
            .as_deref()
            .unwrap()
            .contains("profile-order = [\"q\", \"")
    );
    // Rename refuses a name in use, ignoring case.
    w.invoke_pf_select("q".into(), false, false);
    w.invoke_pf_rename("p".into());
    app.borrow().render(&w);
    assert!(app.borrow().toast.contains("already a profile"));
    // Drag P above Q.
    w.invoke_pf_moved("p".into(), 0);
    let Request::Apply { label, changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "Move profile “P”");
    assert!(
        changes[0]
            .text
            .as_deref()
            .unwrap()
            .contains("profile-order = [\"p\", \"q\"]")
    );
    // The title bar's menu: filter, pick.
    w.invoke_open_profiles_at(1010.0, 44.0);
    support::find(&w, "Find a profile…");
    w.invoke_menu_filter("q".into());
    app.borrow().render(&w);
    let rows: Vec<String> = w
        .get_menu()
        .rows
        .iter()
        .map(|r| r.tag.to_string())
        .collect();
    assert_eq!(rows, ["profile:q", "", "manage"]);
    w.invoke_menu_pick("profile:q".into());
    assert_eq!(
        next(|r| matches!(r, Request::SelectProfile { .. })),
        Request::SelectProfile {
            profile: "q".into()
        }
    );
    // Multi-select: Ctrl+click adds Q to P; the last readable profile stays.
    w.invoke_pf_select("p".into(), false, false);
    w.invoke_pf_select("q".into(), true, false);
    app.borrow().render(&w);
    assert_eq!(w.get_profiles_picked(), 2);
    support::activate(&w, "Delete the selected profiles");
    app.borrow().render(&w);
    let notes: Vec<String> = w.get_dialog().notes.iter().map(|n| n.to_string()).collect();
    assert!(
        notes
            .iter()
            .any(|n| n.contains("stays: the last profile can’t be deleted")),
        "{notes:?}"
    );
    w.invoke_dialog_cancel();
    // Delete Q: its file, and out of the custom order.
    w.invoke_pf_select("q".into(), false, false);
    w.invoke_pf_delete();
    app.borrow().render(&w);
    support::activate(&w, "Delete");
    let Request::Apply { label, changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "Delete profile “Q”");
    assert_eq!(changes[0].path, "settings.toml");
    assert!(
        changes[0]
            .text
            .as_deref()
            .unwrap()
            .contains("profile-order = [\"p\"]")
    );
    assert_eq!(
        (changes[1].path.as_str(), changes[1].text.is_none()),
        ("profiles/q.toml", true)
    );
    // A profile file that can't be read: listed, read-only, and Reset asks the service.
    w.invoke_pf_select("z".into(), false, false);
    app.borrow().render(&w);
    assert!(w.get_profile_page().broken);
    support::activate(&w, "Reset profiles/z.toml");
    assert_eq!(
        next(|r| matches!(r, Request::Reset { .. })),
        Request::Reset {
            path: "profiles/z.toml".into()
        }
    );
    let _ = std::fs::remove_dir_all(&dir);
}
