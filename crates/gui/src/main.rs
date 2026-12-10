//! `input-configurator`: the GUI. Run it headless, in a virtual KWin or a test VM, never on the
//! author's desktop (AGENTS.md).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ic_gui::app::App;
use ic_gui::client::{Client, Incoming};
use slint::ComponentHandle;

fn main() -> Result<(), slint::PlatformError> {
    // `--tab profiles`: the tray's *More profiles…* (SPEC §7.10).
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `--install`, `--update`, `--fix-access`, `--uninstall`: the flows without a window.
    if let Some(code) = ic_gui::install::cli(&args) {
        std::process::exit(code);
    }
    ic_gui::layout::init();
    let tab = match args.as_slice() {
        [flag, tab] if flag == "--tab" => Some(tab.clone()),
        _ => None,
    };
    // A downloaded copy installs itself, offers to update, or opens the installed version
    // (SPEC §6.3 First run).
    let install = match ic_gui::install::start() {
        ic_gui::install::Start::OpenInstalled(gui) => {
            eprintln!("input-configurator: {}", ic_gui::install::exec(&gui));
            return Ok(());
        }
        ic_gui::install::Start::Normal(i) => i,
    };
    let downloaded = matches!(install.launch, ic_install::Launch::Downloaded { .. });
    let window = ic_gui::MainWindow::new()?;
    // A second launch brings this window to the front instead (SPEC §7.12), on its tab.
    let (raised_tx, raised_rx) = std::sync::mpsc::channel::<Option<String>>();
    if ic_gui::client::single_instance(tab.as_deref(), move |tab| {
        let _ = raised_tx.send(tab);
        let _ = slint::invoke_from_event_loop(|| {});
    })
    .is_none()
    {
        return Ok(());
    }
    let app = Rc::new(RefCell::new(App::default()));
    {
        let mut a = app.borrow_mut();
        if install.screen.is_some() {
            a.dialog = Some(ic_gui::app::Dialog::Install);
        }
        a.install = *install;
    }
    // Opened on that tab once the service's state is in.
    let pending_tab = Rc::new(RefCell::new(tab));
    // The window was hidden to be raised (`raise`): it shows again.
    let reshow = Rc::new(Cell::new(false));
    let weak = window.as_weak();
    // Messages from the connection thread are taken on the event loop.
    let (tx, rx) = std::sync::mpsc::channel::<Incoming>();
    let rx = Rc::new(RefCell::new(rx));
    // A downloaded copy doesn't talk to whatever service runs until it is installed.
    let client = Client::start_paused(downloaded, move |msg| {
        let _ = tx.send(msg);
        let _ = slint::invoke_from_event_loop(|| {});
    });
    {
        let (app, client, weak, rx) = (app.clone(), client.clone(), weak.clone(), rx.clone());
        let (pending_tab, reshow) = (pending_tab.clone(), reshow.clone());
        // After the tray's *Quit*, nothing more is done: the service isn't started again.
        let quitting = std::cell::Cell::new(false);
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(30),
            move || {
                if quitting.get() {
                    return;
                }
                let mut changed = app.borrow_mut().expire_toast();
                // The macro preview, the draft's recovery file, the window focus while the GUI
                // recorder runs ("Ignore input while this window has focus", SPEC §5.1 Macros).
                {
                    use slint::winit_030::WinitWindowAccessor as _;
                    let focused = weak
                        .upgrade()
                        .and_then(|w| w.window().with_winit_window(|ww| ww.has_focus()))
                        .unwrap_or(true);
                    changed |= app.borrow_mut().macro_tick(&client, focused);
                    if std::mem::take(&mut app.borrow_mut().mac.quit) {
                        app.borrow().window_closed();
                        let _ = slint::quit_event_loop();
                    }
                }
                // Another launch asked for this window (SPEC §7.12).
                while let Ok(tab) = raised_rx.try_recv() {
                    if let Some(w) = weak.upgrade() {
                        let _ = w.show();
                    }
                    if tab.is_some() {
                        *pending_tab.borrow_mut() = tab;
                    }
                }
                // `--tab`, or the tray's *More profiles…*, once the status is known.
                if app.borrow().data.status.is_some()
                    && let Some(tab) = pending_tab.borrow_mut().take()
                {
                    app.borrow_mut().show_tab(&client, &tab);
                    changed = true;
                }
                // The update check's answer (SPEC §6.3).
                changed |= app.borrow_mut().update_tick();
                // An install, update or uninstall flow's progress (SPEC §6.3).
                if app.borrow_mut().install.tick() {
                    changed = true;
                    let mut a = app.borrow_mut();
                    if std::mem::take(&mut a.install.resume) {
                        client.resume();
                    }
                    if let Some(t) = a.install.toast.take() {
                        a.show_toast(t, "");
                    }
                    if a.install.screen.is_some() {
                        a.dialog = Some(ic_gui::app::Dialog::Install);
                    }
                }
                let exit = app.borrow_mut().install.exit.take();
                match exit {
                    Some(ic_gui::install::Then::Relaunch) => {
                        // The installed (or updated) GUI takes over this process; an unsaved
                        // macro draft is offered again there (SPEC §5.1 Macros).
                        app.borrow_mut().quit_from_tray();
                        let gui = app.borrow().install.paths.installed_gui();
                        let why = ic_gui::install::exec(&gui);
                        let mut a = app.borrow_mut();
                        a.show_toast(why, "");
                        changed = true;
                    }
                    Some(ic_gui::install::Then::Quit) => {
                        quitting.set(true);
                        let _ = slint::quit_event_loop();
                        return;
                    }
                    _ => {}
                }
                // The file picker's answer, the backups list (SPEC §5.1 Export and import).
                changed |= app.borrow_mut().sharing_tick(&client);
                while let Ok(msg) = rx.borrow().try_recv() {
                    // Opening the GUI starts the service if it isn't running (SPEC §7.12); a
                    // copy that isn't installed doesn't.
                    if matches!(&msg, Incoming::Lost(_))
                        && app.borrow().problem.is_none()
                        && !downloaded
                    {
                        let _ = ic_gui::client::start_service();
                    }
                    if let Incoming::Event(ic_ipc::Event::Stream(ic_ipc::StreamEvent::Output {
                        slot,
                        code,
                        value,
                    })) = &msg
                    {
                        app.borrow_mut().test_line(
                            false,
                            slot,
                            format!("{code} {}", arrow(*value)),
                        );
                        app.borrow_mut().live_output(slot, code, *value);
                        changed = true;
                        continue;
                    }
                    if let Incoming::Event(ic_ipc::Event::Stream(ic_ipc::StreamEvent::Input {
                        slot,
                        input,
                        value,
                    })) = &msg
                    {
                        app.borrow_mut().test_line(
                            true,
                            slot,
                            format!("{input} {}", arrow(*value)),
                        );
                        changed = true;
                        // While a key field listens, keys go to it, not to press to find.
                        if app.borrow().capture.is_some() {
                            app.borrow_mut().track_ctrl(slot, input, *value);
                            ic_gui::app::on_captured(&app, &client, input, *value);
                            continue;
                        }
                        // The live strip, for any press on any device (SPEC §5.1 Feedback and
                        // testing); press to find below may then say "would switch".
                        app.borrow_mut().live_input(slot, input, *value);
                        if let Some(w) = weak.upgrade() {
                            // Press to find works only while the window has the focus (SPEC
                            // §7.2); headless there is no winit window, and it counts as focused.
                            use slint::winit_030::WinitWindowAccessor as _;
                            let active = w
                                .window()
                                .with_winit_window(|ww| ww.has_focus())
                                .unwrap_or(true);
                            if !active {
                                app.borrow_mut().track_ctrl(slot, input, *value);
                                continue;
                            }
                            let (focused, over) =
                                (w.get_drawing_focused(), w.get_pointer_over_drawing());
                            changed |= app
                                .borrow_mut()
                                .stream_input(slot, input, *value, focused, over);
                            // Ctrl+Z, Ctrl+Shift+Z, Ctrl+W, Ctrl+F on the physical keys.
                            let shortcut = app.borrow_mut().pending_shortcut.take();
                            if let Some(s) = shortcut
                                && app.borrow_mut().run_shortcut(&client, s)
                            {
                                ic_gui::app::close_window(&w);
                            }
                        }
                        continue;
                    }
                    // Another launch reached the service first: bring this window up. A GUI
                    // the service refuses (one is already connected) closes (SPEC §7.12).
                    match &msg {
                        Incoming::Event(ic_ipc::Event::RaiseWindow { token }) => {
                            raise(&weak, token.as_deref(), &reshow);
                            continue;
                        }
                        // The tray's *More profiles…* (SPEC §7.10).
                        Incoming::Event(ic_ipc::Event::ShowTab { tab, token }) => {
                            raise(&weak, token.as_deref(), &reshow);
                            *pending_tab.borrow_mut() = Some(tab.clone());
                            continue;
                        }
                        // The tray's *Quit*: closes without asking; the service stops (SPEC
                        // §7.10), so it isn't started again.
                        Incoming::Event(ic_ipc::Event::Quit) => {
                            app.borrow_mut().quit_from_tray();
                            quitting.set(true);
                            let _ = slint::quit_event_loop();
                            return;
                        }
                        Incoming::Event(ic_ipc::Event::Busy) => {
                            let _ = slint::quit_event_loop();
                            continue;
                        }
                        _ => {}
                    }
                    changed |= app.borrow_mut().incoming(msg, &client);
                }
                // A field whose button went away stops listening.
                app.borrow_mut().sync_capture(&client);
                if changed && let Some(w) = weak.upgrade() {
                    app.borrow().render(&w);
                }
            },
        );
        std::mem::forget(timer);
    }
    ic_gui::app::wire(&window, app.clone(), client);
    app.borrow().render(&window);
    window.show()?;
    // Hiding the window to raise it ends the event loop (it was the last window): it shows
    // again and the loop runs on.
    loop {
        slint::run_event_loop()?;
        if !reshow.take() {
            break;
        }
        window.show()?;
    }
    window.hide()
}

/// Brings the window to the front, minimized or behind others. With the tray click's activation
/// token, the compositor raises the window as it is (`ic_gui::activate`). Without one (a second
/// launch), or if that fails, the window is made again, which brings it back from minimized but
/// places and sizes it anew; with a token the compositor then activates the new window.
fn raise(weak: &slint::Weak<ic_gui::MainWindow>, token: Option<&str>, reshow: &Cell<bool>) {
    let Some(w) = weak.upgrade() else { return };
    if let Some(t) = token {
        match ic_gui::activate::activate(w.window(), t) {
            Ok(()) => return,
            Err(e) => eprintln!("raising the window: {e}; making it again"),
        }
    }
    if let Some(t) = token {
        // SAFETY: on the main thread, right before the window is made again, where Slint
        // itself reads the variable and then removes it; the GUI's other threads don't read
        // the environment.
        unsafe { std::env::set_var("XDG_ACTIVATION_TOKEN", t) };
    }
    reshow.set(true);
    let _ = w.hide();
}

/// A key or button event's value as the Test view shows it.
fn arrow(value: i32) -> String {
    match value {
        1 => "↓".into(),
        0 => "↑".into(),
        2 => "repeat".into(),
        v => v.to_string(),
    }
}
