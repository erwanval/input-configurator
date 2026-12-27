//! Layer 3 (ADR 0012): the install, update and uninstall dialogs (SPEC §6.3) as the window shows
//! them. The flows themselves are `ic-install`'s unit tests and the system tests in the VMs
//! (layer 5).

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use ic_gui::app::{App, Dialog};
use ic_gui::client::Client;
use ic_gui::install::Screen;
use ic_install::layout::Launch;
use ic_install::manifest::Manifest;
use ic_install::names;
use slint::{ComponentHandle, Model};

#[test]
fn the_install_dialogs_show_what_they_do() {
    let dir = std::env::temp_dir().join(format!("ic-gui-install-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let release = dir.join("Downloads/input-configurator-0.5.0");
    std::fs::create_dir_all(&release).unwrap();
    for name in names::ALL {
        std::fs::write(release.join(name), name).unwrap();
    }
    let manifest = Manifest::of_folder(&release, "0.5.0", 1, 1).unwrap();
    // SAFETY: this test binary has one test and sets the variables before any thread reads them.
    unsafe {
        std::env::set_var("HOME", &dir);
        std::env::set_var("XDG_RUNTIME_DIR", &dir);
    }
    // No service: the window's connection is paused, as a downloaded copy's is.
    let client = Client::start_paused(true, |_| {});
    let app = Rc::new(RefCell::new(App::default()));
    {
        let mut a = app.borrow_mut();
        a.install.paths = ic_install::Paths::under(&dir);
        a.install.launch = Launch::Downloaded {
            dir: release.clone(),
            manifest,
        };
        a.install.screen = Some(Screen::Setup);
        a.dialog = Some(Dialog::Install);
    }
    support::init();
    let w = ic_gui::MainWindow::new().unwrap();
    w.global::<ic_gui::Theme>().set_motion(false);
    w.global::<ic_gui::Theme>().set_choice(2);
    ic_gui::app::wire(&w, app.clone(), client.clone());
    let render = || app.borrow().render(&w);
    render();
    let d = w.get_dialog();
    assert!(d.shown);
    assert_eq!(d.title, "Install Input Configurator 0.5.0");
    assert_eq!(d.confirm, "Install");
    support::assert_snapshot(&w, 1100.0, 760.0, "install-setup");

    // The uninstall dialog: two boxes, the note follows the second.
    {
        let mut a = app.borrow_mut();
        a.install.launch = Launch::Installed;
        a.install.screen = Some(Screen::Uninstall {
            system: true,
            config: false,
        });
        a.dialog = Some(Dialog::Install);
    }
    render();
    assert!(
        w.get_dialog()
            .notes
            .iter()
            .any(|n| n.contains("stays in ~/.config/input-configurator/")),
        "{:?}",
        w.get_dialog().notes.iter().collect::<Vec<_>>()
    );
    support::assert_snapshot(&w, 1100.0, 760.0, "install-uninstall");
    // Clicked with the pointer, with a render between the press and the release, as the service
    // streaming the user's own click causes: rebuilding the boxes on every render lost it.
    support::click_across(
        &w,
        "Also delete my configuration (presets, profiles, macros, settings and backups)",
        &render,
    );
    render();
    assert_eq!(
        app.borrow().install.screen,
        Some(Screen::Uninstall {
            system: true,
            config: true
        })
    );
    assert!(
        w.get_dialog()
            .notes
            .iter()
            .any(|n| n.contains("deleted for good"))
    );
    // Cancel closes it, and nothing ran.
    support::activate(&w, "Cancel");
    render();
    assert!(!w.get_dialog().shown);
    assert!(!app.borrow().install.busy());

    // A running flow has no buttons; Esc doesn't close it.
    {
        let mut a = app.borrow_mut();
        a.install.screen = Some(Screen::Working {
            title: "Updating Input Configurator".into(),
            lines: vec![
                "Downloading version 0.6.0".into(),
                "Checking the signature".into(),
            ],
        });
        a.dialog = Some(Dialog::Install);
    }
    render();
    let d = w.get_dialog();
    assert!(d.busy);
    assert!(d.code.ends_with("Checking the signature"));
    assert!(!support::labels(&w).iter().any(|l| l == "Cancel"));
    support::assert_snapshot(&w, 1100.0, 760.0, "install-working");
    let _ = std::fs::remove_dir_all(&dir);
}
