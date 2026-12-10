//! Layer 3 (ADR 0012): files that can't be read (SPEC §5.2 Emergency stop and failures, ROADMAP
//! M4 "Done when"), wired to a fake service on a real socket. A preset, a macro, the Naga's
//! device settings and `settings.toml` are broken: each shows its marker and *Reset*, stays
//! read-only, and *Reset* asks the service. The profile case is in `profiles.rs`; the service's
//! side, undo included, is the `broken-files.toml` scenario.

mod support;

use std::cell::RefCell;
use std::os::unix::net::UnixListener;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use ic_gui::app::App;
use ic_gui::client::{Client, Incoming};
use ic_ipc::{ConfigItem, Request};
use slint::{ComponentHandle, Model};

fn broken(path: &str, text: &str) -> ConfigItem {
    ConfigItem {
        problem: Some("line 3: expected a value".into()),
        ..support::item(path, text)
    }
}

#[test]
fn broken_files_are_marked_read_only_and_can_be_reset() {
    let dir = std::env::temp_dir().join(format!("ic-gui-broken-{}", std::process::id()));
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
        broken(
            "presets/razer-naga-trinity/b.toml",
            "version = 1\nname = \"Broken\"\nname = [\n",
        ),
        broken(
            "macros/m.toml",
            "version = 1\nname = \"Combo\"\nsteps = [\n",
        ),
        broken(
            "device-settings/razer-naga-trinity/1.toml",
            "version = 1\nname = \"Main mouse\"\nname = [\n",
        ),
        broken("settings.toml", "version = 1\ntray-icon = \n"),
    ];
    std::thread::spawn(move || support::fake_service_with(listener, seen_tx, extra));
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
    // Reset asks the service; nothing before it wrote over the broken file.
    let reset = |path: &str| {
        support::activate(&w, &format!("Reset {path}"));
        loop {
            let r = seen.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(
                !matches!(r, Request::Apply { .. }),
                "written over a broken file: {r:?}"
            );
            if matches!(r, Request::Reset { .. }) {
                assert_eq!(r, Request::Reset { path: path.into() });
                break;
            }
        }
    };

    // The preset: marked in the list, its header's actions off, Reset.
    w.invoke_tab_changed(2);
    app.borrow().render(&w);
    let row = w
        .get_preset_rows()
        .iter()
        .find(|r| r.id == "b")
        .expect("the broken preset is listed");
    assert!(row.broken);
    w.invoke_pr_select("razer-naga-trinity".into(), "b".into(), false, false);
    app.borrow().render(&w);
    assert!(w.get_preset_page().broken);
    assert!(w.get_preset_page().problem.contains("stays read-only"));
    assert_eq!(
        support::find(&w, "Export this preset…").accessible_enabled(),
        Some(false)
    );
    reset("presets/razer-naga-trinity/b.toml");

    // The macro: marked in the list; its page holds the marker instead of the steps.
    w.invoke_tab_changed(1);
    app.borrow().render(&w);
    let row = w
        .get_macro_rows()
        .iter()
        .find(|r| r.id == "m")
        .expect("the broken macro is listed");
    assert!(row.broken);
    w.invoke_mc_select("m".into(), false, false);
    app.borrow().render(&w);
    assert!(w.get_macro_page().broken.contains("can’t be read"));
    assert_eq!(w.get_macro_page().broken_path, "macros/m.toml");
    reset("macros/m.toml");

    // The Naga's device settings: the marker, the fields greyed, Reset.
    w.invoke_tab_changed(0);
    w.set_dev_view(1);
    app.borrow().render(&w);
    assert!(w.get_settings().problem.contains("stays read-only"));
    assert_eq!(
        support::find(&w, "Device name field").accessible_enabled(),
        Some(false)
    );
    reset("device-settings/razer-naga-trinity/1.toml");

    // settings.toml: every control read-only, Reset; a toggle sends nothing.
    w.set_dev_view(0);
    w.invoke_tab_changed(4);
    app.borrow().render(&w);
    assert!(w.get_prefs().read_only);
    assert_eq!(
        support::find(&w, "Show the tray icon").accessible_enabled(),
        Some(false)
    );
    support::activate(&w, "Show the tray icon");
    reset("settings.toml");
    let _ = std::fs::remove_dir_all(&dir);
}
