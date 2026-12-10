//! Layer 3 (ADR 0012): the key field of the button editor, wired to a fake service on a real
//! socket (`SPEC.md` §5.2 Keys and keyboard layout): capture starts from the Key tile, and the
//! searchable key list writes a shortcut; a confirmed dialog sends its request.

mod support;

use std::cell::RefCell;
use std::os::unix::net::UnixListener;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use ic_gui::app::App;
use ic_gui::client::{Client, Incoming};
use ic_ipc::Request;
use slint::ComponentHandle;

#[test]
fn the_key_tile_captures_and_the_key_list_writes_a_shortcut() {
    let dir = std::env::temp_dir().join(format!("ic-gui-keys-{}", std::process::id()));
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
    std::thread::spawn(move || support::fake_service(listener, seen_tx));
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
    app.borrow_mut().selected = Some("side12/KEY_1".into());
    app.borrow().render(&w);

    // The Key tile: nothing is written until a key is captured; the field listens.
    support::activate(&w, "Action Key");
    assert_eq!(
        next(|r| matches!(r, Request::Capture { .. })),
        Request::Capture { on: true }
    );
    assert_eq!(
        support::find(&w, "Key or shortcut")
            .accessible_value()
            .as_deref(),
        Some("listening")
    );

    // The list closes capture, and finds keys by plain name.
    support::activate(&w, "List");
    assert_eq!(
        next(|r| matches!(r, Request::Capture { .. })),
        Request::Capture { on: false }
    );
    w.invoke_ed_keylist_search("volume".into());
    let labels = support::labels(&w);
    assert!(labels.contains(&"Key Volume up".to_owned()), "{labels:?}");
    assert!(!labels.contains(&"Key Esc".to_owned()));
    support::assert_snapshot(&w, 1320.0, 800.0, "editor-keylist");
    support::activate(&w, "With Ctrl");

    // Picking writes Ctrl + the key, and closes the list.
    support::activate(&w, "Key Volume up");
    let Request::Apply { changes, .. } = next(|r| matches!(r, Request::Apply { .. })) else {
        unreachable!()
    };
    let text = changes[0].text.as_deref().unwrap();
    assert!(
        text.contains("KEY_LEFTCTRL") && text.contains("KEY_VOLUMEUP"),
        "{text}"
    );
    assert!(!support::labels(&w).contains(&"Search keys".to_owned()));

    // A confirmed Forget this slot goes to the service (SPEC §4.2).
    app.borrow_mut().dialog = Some(ic_gui::app::Dialog::Forget("razer-naga-trinity/1".into()));
    w.invoke_dialog_confirm();
    assert_eq!(
        next(|r| matches!(r, Request::ForgetSlot { .. })),
        Request::ForgetSlot {
            slot: "razer-naga-trinity/1".into()
        }
    );
    assert!(app.borrow().dialog.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
