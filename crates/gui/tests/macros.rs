//! Layer 3 (ADR 0012): the Macros tab (SPEC §5.1 Macros), wired to a fake service on a real
//! socket. "Build order" (Shift held around a tap of A, then a wait) is used by the Naga's Side 1
//! in "Action"; "Combo" is unused. A recovery file from an earlier run offers a draft first.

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

const BUILD: &str = "version = 1\nname = \"Build order\"\nsteps = [\n  { type = \"key-down\", key = \"KEY_LEFTSHIFT\", delay-ms = 20 },\n  { type = \"key-tap\", key = \"KEY_A\", hold-ms = 80, delay-ms = [40, 60] },\n  { type = \"key-up\", key = \"KEY_LEFTSHIFT\", delay-ms = 20 },\n  { type = \"delay\", delay-ms = 300 },\n]\n";
const COMBO: &str = "version = 1\nname = \"Combo\"\nallow-unsafe = true\nsteps = [\n  { type = \"key-up\", key = \"KEY_B\" },\n]\n";
const USER: &str = "version = 1\nname = \"Action\"\n\n[mappings]\n\"side12/KEY_1\" = { action = \"macro\", macro = \"a\" }\n";

#[test]
fn the_macros_tab_edits_a_draft_and_saves_it_as_one_batch() {
    let dir = std::env::temp_dir().join(format!("ic-gui-macros-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("input-configurator")).unwrap();
    // SAFETY: this test binary has one test and sets the variables before any thread reads them.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &dir);
        std::env::set_var("XDG_STATE_HOME", &dir);
    }
    // A draft a GUI left unsaved: Build order with one more step.
    let mut left = ic_model::macros::Macro::parse(BUILD).unwrap().item;
    left.steps.push(left.steps[3].clone());
    let recovery = ic_gui::recovery::Recovery {
        id: "a".into(),
        base: Some(ic_ipc::version(BUILD)),
        written: ic_gui::recovery::now(),
        draft: left,
    };
    ic_gui::recovery::write(&recovery).unwrap();
    let listener = UnixListener::bind(dir.join("input-configurator").join(ic_ipc::SOCKET)).unwrap();
    let (seen_tx, seen) = mpsc::channel();
    let extra = vec![
        support::item("macros/a.toml", BUILD),
        support::item("macros/b.toml", COMBO),
        support::item("presets/razer-naga-trinity/n.toml", USER),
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
    // Takes the replies to what the GUI just sent.
    let pump = || {
        while let Ok(m) = rx.recv_timeout(Duration::from_millis(300)) {
            app.borrow_mut().incoming(m, &client);
        }
    };
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.global::<ic_gui::Theme>().set_motion(false);
    w.global::<ic_gui::Theme>().set_choice(2);
    ic_gui::app::wire(&w, app.clone(), client.clone());
    app.borrow().render(&w);
    // The restore offer: Restore opens the draft, unsaved.
    support::find(&w, "Restore your unsaved macro?");
    support::activate(&w, "Restore");
    app.borrow().render(&w);
    assert_eq!(w.get_tab(), 1);
    assert_eq!(w.get_macro_page().steps.row_count(), 5);
    assert!(w.get_macro_page().dirty);
    support::activate(&w, "Discard");
    app.borrow().render(&w);
    assert!(!w.get_macro_page().dirty);
    assert!(
        ic_gui::recovery::read().is_none(),
        "Discard removes the file"
    );

    // The list, by name; Build order's page shows who uses it.
    let names: Vec<String> = w
        .get_macro_rows()
        .iter()
        .map(|r| r.name.to_string())
        .collect();
    assert_eq!(names, ["Build order", "Combo"]);
    let page = w.get_macro_page();
    assert_eq!(page.name, "Build order");
    assert_eq!(page.used_by.row_count(), 1);
    assert_eq!(page.steps.row_count(), 4);
    assert_eq!(page.lanes, 1);
    app.borrow_mut().toast.clear();
    app.borrow().render(&w);
    support::assert_snapshot(&w, 1320.0, 800.0, "macros-tab");

    // Selecting one half of a pair highlights the other; Delete takes both.
    w.invoke_mc_step_click(0, false, false);
    app.borrow().render(&w);
    let steps = w.get_macro_page().steps;
    assert!(steps.row_data(2).unwrap().pair_hl);
    assert!(w.get_macro_page().edit.shown, "one step: its inline editor");
    support::assert_snapshot(&w, 1320.0, 800.0, "macros-step-editor");
    assert!(w.invoke_mc_key("delete".into(), false, false, false));
    app.borrow().render(&w);
    assert_eq!(w.get_macro_page().steps.row_count(), 2);
    support::find(&w, "Unsaved changes");
    // A move that puts a key up first is blocked; undo brings the pair back.
    w.invoke_mc_undo();
    app.borrow().render(&w);
    assert_eq!(w.get_macro_page().steps.row_count(), 4);
    w.invoke_mc_step_click(2, false, false);
    w.invoke_mc_key("up".into(), false, false, true);
    w.invoke_mc_key("up".into(), false, false, true);
    app.borrow().render(&w);
    assert!(app.borrow().toast.starts_with("Blocked"));
    // Ctrl+A, then a delay for all of them at once.
    w.invoke_mc_key("a".into(), true, false, false);
    app.borrow().render(&w);
    assert_eq!(w.get_macro_page().multi, "4 steps selected");
    w.invoke_mc_set_delay("multi".into(), "25".into(), "".into());
    app.borrow().render(&w);
    assert!(
        w.get_macro_page()
            .steps
            .iter()
            .all(|s| s.wait_a == "25" && !s.wait_range)
    );

    // Leaving with unsaved changes asks; Discard goes.
    w.invoke_tab_changed(0);
    app.borrow().render(&w);
    assert_eq!(w.get_tab(), 1, "still on the tab while it asks");
    support::find(&w, "Unsaved changes");
    w.invoke_dialog_choose(1);
    app.borrow().render(&w);
    assert_eq!(w.get_tab(), 0);
    w.invoke_tab_changed(1);
    app.borrow().render(&w);
    assert!(!w.get_macro_page().dirty);

    // Record, Stop: the steps go after the selected step, as one change.
    w.invoke_mc_step_click(1, false, false);
    support::activate(&w, "Record");
    next(|r| matches!(r, Request::StartRecording));
    assert_eq!(
        next(|r| matches!(r, Request::RecordFocus { .. })),
        Request::RecordFocus { focused: true }
    );
    pump();
    app.borrow().render(&w);
    assert!(w.get_macro_page().recording);
    // The recorder options were read when it started: they're locked until it stops.
    assert!(!w.get_macro_page().rec_options_enabled);
    support::activate(&w, "Mouse movement");
    w.invoke_mc_toggle_option(1);
    support::activate(&w, "Stop");
    // No settings change went to the service before Stop.
    assert_eq!(
        next(|r| matches!(r, Request::Apply { .. } | Request::StopRecording)),
        Request::StopRecording
    );
    pump();
    app.borrow().render(&w);
    assert!(w.get_macro_page().rec_options_enabled);
    let texts: Vec<String> = w
        .get_macro_page()
        .steps
        .iter()
        .map(|s| s.text.to_string())
        .collect();
    assert_eq!(texts[2..4], ["Tap W", "Click left button"]);
    assert!(app.borrow().toast.contains("Recorded 2 steps"));

    // *Read the cursor in 3 s* on a new "Move cursor to" step (KDE): the position shows while
    // it counts down, then becomes the step's, with the screens it was read on.
    app.borrow_mut().data.status.as_mut().unwrap().screens =
        Some("3840×1080: 1920×1080 at 0,0 (100 %), 1920×1080 at 1920,0 (100 %)".into());
    w.invoke_mc_add(5);
    support::activate(&w, "Read the cursor in 3 s");
    app.borrow_mut().macro_tick(&client, true);
    next(|r| matches!(r, Request::Cursor));
    pump();
    app.borrow().render(&w);
    let edit = w.get_macro_page().edit;
    assert_eq!(edit.live, "Cursor now: 1612, 448");
    assert_eq!(edit.reading, "Reading in 3 s");
    app.borrow_mut().mac.cursor.as_mut().unwrap().until = std::time::Instant::now();
    app.borrow_mut().macro_tick(&client, true);
    next(|r| matches!(r, Request::Cursor));
    pump();
    app.borrow().render(&w);
    let page = w.get_macro_page();
    assert_eq!(
        (page.edit.x.as_str(), page.edit.y.as_str()),
        ("1612", "448")
    );
    assert!(page.layout.contains("2 screens of 1920×1080"));

    // Save: the whole macro, based on the version the draft started from.
    support::activate(&w, "Save");
    let Request::Apply { label, changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "Save macro “Build order”");
    assert_eq!(changes[0].path, "macros/a.toml");
    assert_eq!(changes[0].base, Some(ic_ipc::version(BUILD)));
    assert!(changes[0].text.as_deref().unwrap().contains("KEY_W"));
    pump();
    app.borrow().render(&w);
    assert!(!w.get_macro_page().dirty);

    // Preview (SPEC §5.1 Macros): it walks through the steps on screen and sends nothing.
    while seen.try_recv().is_ok() {}
    w.invoke_mc_preview();
    assert_eq!(app.borrow().mac.preview.map(|(i, _)| i), Some(0));
    if let Some(p) = app.borrow_mut().mac.preview.as_mut() {
        p.1 = std::time::Instant::now();
    }
    app.borrow_mut().macro_tick(&client, true);
    assert_eq!(app.borrow().mac.preview.map(|(i, _)| i), Some(1));
    w.invoke_mc_preview();
    assert!(
        app.borrow().mac.preview.is_none(),
        "a second click stops it"
    );
    // (The selected "Move cursor to" step still polls the cursor position meanwhile.)
    let sent: Vec<Request> = seen.try_iter().filter(|r| *r != Request::Cursor).collect();
    assert!(sent.is_empty(), "the preview sends nothing: {sent:?}");

    // Multi-select in the list; the bulk delete unbinds Side 1 and deletes both, in one batch.
    w.invoke_mc_select("b".into(), true, false);
    app.borrow().render(&w);
    assert_eq!(w.get_macro_picked(), 2);
    w.invoke_mc_select("a".into(), false, false);
    w.invoke_mc_select_all();
    app.borrow().render(&w);
    assert_eq!(w.get_macro_picked(), 2, "Ctrl+A");
    support::activate(&w, "Delete the selected macros");
    app.borrow().render(&w);
    support::find(&w, "Delete 2 macros?");
    support::activate(&w, "Unbind and delete all");
    let Request::Apply { label, changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    assert_eq!(label, "Delete 2 macros");
    let paths: Vec<(&str, bool)> = changes
        .iter()
        .map(|c| (c.path.as_str(), c.text.is_some()))
        .collect();
    assert_eq!(
        paths,
        [
            ("presets/razer-naga-trinity/n.toml", true),
            ("macros/a.toml", false),
            ("macros/b.toml", false),
        ]
    );
    assert!(!changes[0].text.as_deref().unwrap().contains("macro"));
    let _ = std::fs::remove_dir_all(&dir);
}
