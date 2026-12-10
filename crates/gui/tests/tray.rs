//! Layer 3 (ADR 0012): what the GUI does for the service's tray (SPEC §7.10). *More
//! profiles…* opens the Profiles tab on the active profile, asking first when a macro draft has
//! unsaved changes; *Quit* closes without asking and keeps the draft in its recovery file
//! (SPEC §5.1 Macros).

mod support;

use std::cell::RefCell;
use std::os::unix::net::UnixListener;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use ic_gui::app::App;
use ic_gui::client::{Client, Incoming};
use slint::ComponentHandle;

const BUILD: &str = "version = 1\nname = \"Build order\"\nsteps = [\n  { type = \"key-tap\", key = \"KEY_A\", hold-ms = 80, delay-ms = 40 },\n]\n";

#[test]
fn more_profiles_and_quit() {
    let dir = std::env::temp_dir().join(format!("ic-gui-tray-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("input-configurator")).unwrap();
    // SAFETY: this test binary has one test and sets the variables before any thread reads them.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &dir);
        std::env::set_var("XDG_STATE_HOME", &dir);
    }
    // A draft with one more step than the file, from an earlier run.
    let mut left = ic_model::macros::Macro::parse(BUILD).unwrap().item;
    left.steps.push(left.steps[0].clone());
    ic_gui::recovery::write(&ic_gui::recovery::Recovery {
        id: "a".into(),
        base: Some(ic_ipc::version(BUILD)),
        written: ic_gui::recovery::now(),
        draft: left,
    })
    .unwrap();
    let listener = UnixListener::bind(dir.join("input-configurator").join(ic_ipc::SOCKET)).unwrap();
    let (seen_tx, _seen) = mpsc::channel();
    let extra = vec![support::item("macros/a.toml", BUILD)];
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
    ic_gui::app::wire(&w, app.clone(), client.clone());
    app.borrow().render(&w);
    support::activate(&w, "Restore");
    app.borrow().render(&w);
    assert_eq!(w.get_tab(), 1);
    assert!(w.get_macro_page().dirty);

    // *More profiles…* with unsaved changes: the Leave question, on the Macros tab.
    app.borrow_mut().show_tab(&client, "profiles");
    app.borrow().render(&w);
    assert_eq!(w.get_tab(), 1);
    support::find(&w, "Unsaved changes");

    // *Quit*: no question; the draft stays in its file for the next start.
    let _ = std::fs::remove_file(dir.join("input-configurator").join("macro-draft.toml"));
    app.borrow_mut().quit_from_tray();
    let kept = ic_gui::recovery::read().expect("the draft is kept");
    assert_eq!(kept.draft.steps.len(), 2);

    // The question's *Discard* goes on to the Profiles tab.
    w.invoke_dialog_choose(1);
    app.borrow().render(&w);
    assert_eq!(w.get_tab(), 3);
    // Without unsaved changes, straight there, on the active profile.
    app.borrow_mut().change_tab(&client, 0);
    app.borrow_mut().profile_sel = None;
    app.borrow_mut().show_tab(&client, "profiles");
    app.borrow().render(&w);
    assert_eq!(w.get_tab(), 3);
    assert_eq!(app.borrow().profile_sel.as_deref(), Some("p"));
    // An unknown tab changes nothing.
    app.borrow_mut().show_tab(&client, "nowhere");
    assert_eq!(app.borrow().tab, 3);
    let _ = std::fs::remove_dir_all(&dir);
}
