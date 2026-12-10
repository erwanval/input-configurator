//! The GUI's connection against a fake service on a real socket (ADR 0012 layer 3, ADR 0014):
//! the hello, the configuration, an edit sent as a batch (ADR 0022) and key capture.

use std::os::unix::net::UnixListener;
use std::sync::mpsc;
use std::time::Duration;

use ic_gui::app::App;
use ic_gui::client::{Client, Incoming};
use ic_ipc::Request;

mod support;

use support::{PRESET, fake_service};

#[test]
fn the_gui_reads_the_configuration_and_sends_an_edit_as_a_batch() {
    let dir = std::env::temp_dir().join(format!("ic-gui-ipc-{}", std::process::id()));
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
    std::thread::spawn(move || fake_service(listener, seen_tx));

    let (tx, rx) = mpsc::channel();
    let client = Client::start(move |m| {
        let _ = tx.send(m);
    });
    let mut app = App::default();
    // Connected, then the answers to config, status and the stream subscription.
    for _ in 0..5 {
        let m = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a message from the connection");
        let done = matches!(m, Incoming::Response { .. });
        app.incoming(m, &client);
        if done && app.data.status.is_some() && !app.data.items.is_empty() {
            break;
        }
    }
    assert_eq!(
        seen.recv_timeout(Duration::from_secs(5)).unwrap(),
        Request::Config
    );
    let slots = app.slots().0;
    assert_eq!(slots[0].preset_label, "Action");

    // Disable Side 1: one batch, based on the version the GUI read.
    app.selected = Some("side12/KEY_1".into());
    let (slot, input) = app.target().unwrap();
    let m = ic_model::mapping::Mapping {
        action: ic_model::mapping::Action::Disabled,
        ..Default::default()
    };
    let edit = ic_gui::edit::set_mapping(
        &app.data,
        &slot,
        &input,
        m,
        false,
        "Side 1 → Disabled".into(),
    )
    .unwrap();
    app.send_edit(&client, edit, "preset");
    assert!(app.toast.starts_with("Side 1 → Disabled"));
    let apply = loop {
        if let r @ Request::Apply { .. } = seen.recv_timeout(Duration::from_secs(5)).unwrap() {
            break r;
        }
    };
    let Request::Apply { label, changes, .. } = apply else {
        unreachable!()
    };
    assert_eq!(label, "Side 1 → Disabled");
    assert_eq!(changes[0].path, "presets/razer-naga-trinity/n.toml");
    assert_eq!(changes[0].base, Some(ic_ipc::version(PRESET)));
    assert!(changes[0].text.as_deref().unwrap().contains("disabled"));

    // Key capture (SPEC §5.2 Keys and keyboard layout): the field asks the service to capture,
    // Ctrl+S completes it, the shortcut is written and capture stops.
    let next = |want: fn(&Request) -> bool| loop {
        let r = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        if want(&r) {
            break r;
        }
    };
    let app = std::rc::Rc::new(std::cell::RefCell::new(app));
    app.borrow_mut().start_capture(&slot, &input);
    app.borrow_mut().sync_capture(&client);
    assert_eq!(
        next(|r| matches!(r, Request::Capture { .. })),
        Request::Capture { on: true }
    );
    for (key, value) in [("KEY_LEFTCTRL", 1), ("KEY_S", 1)] {
        ic_gui::app::on_captured(&app, &client, &format!("kbd/{key}"), value);
    }
    assert!(app.borrow().capture.is_none());
    assert_eq!(
        next(|r| matches!(r, Request::Capture { .. })),
        Request::Capture { on: false }
    );
    let Request::Apply { changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    let text = changes[0].text.as_deref().unwrap();
    assert!(
        text.contains("KEY_LEFTCTRL") && text.contains("KEY_S"),
        "{text}"
    );

    // Capture that ends by itself says no key was captured.
    app.borrow_mut().start_capture(&slot, &input);
    app.borrow_mut().sync_capture(&client);
    app.borrow_mut().incoming(
        Incoming::Event(ic_ipc::Event::CaptureEnded { timed_out: true }),
        &client,
    );
    assert!(app.borrow().capture.is_none());
    assert_eq!(app.borrow().toast, "No key captured");
    let _ = std::fs::remove_dir_all(&dir);
}
