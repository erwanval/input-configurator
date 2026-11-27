//! Settings tab: the "About and updates" card, wired to the spike's install/update library
//! (first run from the downloaded file, check, signed update, relaunch). Same logic as the iced build.

use std::cell::RefCell;

use slint::ComponentHandle;
use t0_install::{InstallOptions, Paths, Payload, ReleaseInfo, UpdateOutcome, parse_version};

use crate::AppWindow;

#[derive(Default)]
struct State {
    installed: Option<String>,
    from_install: bool,
    payload: Option<String>,
    latest: Option<ReleaseInfo>,
    busy: &'static str,
    log: Vec<String>,
    error: String,
}

impl State {
    fn load() -> Self {
        let p = Paths::new();
        let from_install = t0_install::running_installed(&p);
        State {
            installed: t0_install::installed_version(&p),
            from_install,
            payload: if from_install { None } else { Payload::from_self().ok().and_then(|x| x.version().ok()) },
            ..Default::default()
        }
    }
    fn first_run(&self) -> bool {
        self.payload.is_some() && !self.from_install
    }
    fn newer(&self) -> bool {
        self.latest.as_ref().zip(self.installed.as_deref()).is_some_and(|(r, i)| parse_version(&r.version) > parse_version(i))
    }
}

#[derive(Clone, Copy)]
enum Action {
    Install,
    OpenInstalled,
    Check,
    Update,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::load());
}

/// What the two buttons do in the current state.
fn actions(s: &State) -> (Option<(&'static str, Action)>, Option<(&'static str, Action)>) {
    if s.first_run() {
        match &s.installed {
            None => (Some(("Install", Action::Install)), None),
            Some(_) => (Some(("Open the installed app", Action::OpenInstalled)), None),
        }
    } else {
        (s.newer().then_some(("Update", Action::Update)), Some(("Check for updates", Action::Check)))
    }
}

fn render(ui: &AppWindow) {
    STATE.with_borrow(|s| {
        ui.set_upd_info(
            format!(
                "This GUI: {} · installed: {} · running from the install: {}",
                t0_install::APP_VERSION,
                s.installed.as_deref().unwrap_or("none"),
                if s.from_install { "yes" } else { "no" }
            )
            .into(),
        );
        let (msg, note) = if s.first_run() {
            let v = s.payload.as_deref().unwrap_or("?");
            match &s.installed {
                None => (format!("Install Input Configurator {v}? It copies itself to your home folder, adds a menu entry and starts the remapping service. One administrator prompt then installs the device access rule and the controller helper."), String::new()),
                Some(i) if parse_version(v) > parse_version(i) => (format!("Version {i} is installed. Open it and use Check for updates to get {v}."), String::new()),
                Some(i) => (format!("Version {i} is already installed."), String::new()),
            }
        } else if let Some(rel) = &s.latest {
            if s.newer() {
                (
                    format!("Version {} is available. {}", rel.version, rel.notes),
                    "Updating stops remapping for a moment while the service restarts, and controllers reconnect: best done outside a game.".to_owned(),
                )
            } else {
                (format!("You have the latest version ({}).", rel.version), String::new())
            }
        } else {
            (String::new(), String::new())
        };
        ui.set_upd_message(msg.into());
        ui.set_upd_note(note.into());
        let (a, b) = actions(s);
        ui.set_upd_primary(a.map(|x| x.0).unwrap_or("").into());
        ui.set_upd_secondary(b.map(|x| x.0).unwrap_or("").into());
        ui.set_upd_busy(s.busy.into());
        ui.set_upd_error(s.error.clone().into());
        ui.set_upd_log(s.log.iter().map(|l| format!("· {l}")).collect::<Vec<_>>().join("\n").into());
    });
}

/// Runs blocking work on a thread, then `done` on the UI thread.
fn blocking<T: Send + 'static>(ui: &AppWindow, f: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&AppWindow, T) + Send + 'static) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let r = f();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                done(&ui, r);
                render(&ui);
            }
        });
    });
}

/// Ends a long step: Ok(true) relaunches the installed GUI (same systemd unit when the tray opened it).
fn finish(ui: &AppWindow, log: Vec<String>, r: Result<bool, String>) {
    let _ = ui;
    STATE.with_borrow_mut(|s| {
        s.busy = "";
        s.log.extend(log);
        let error = match r {
            Ok(true) => t0_install::relaunch(&[]).err().unwrap_or_default(),
            Ok(false) => String::new(),
            Err(e) => e,
        };
        *s = State { log: std::mem::take(&mut s.log), latest: s.latest.take(), error, ..State::load() };
    });
}

fn run(ui: &AppWindow, a: Action) {
    STATE.with_borrow_mut(|s| s.error.clear());
    match a {
        Action::Install => {
            STATE.with_borrow_mut(|s| s.busy = "Installing…");
            blocking(
                ui,
                || {
                    let mut log = Vec::new();
                    let r = Payload::from_self().and_then(|p| t0_install::first_run(&p, &InstallOptions { root_step: true }, &mut |l| log.push(l.to_owned())));
                    (log, r.map(|_| true))
                },
                |ui, (log, r)| finish(ui, log, r),
            );
        }
        Action::OpenInstalled => {
            let e = t0_install::relaunch(&[]).err().unwrap_or_default();
            STATE.with_borrow_mut(|s| s.error = e);
        }
        Action::Check => {
            STATE.with_borrow_mut(|s| s.busy = "Checking…");
            blocking(ui, t0_install::check_latest, |ui, r| {
                let auto = STATE.with_borrow_mut(|s| {
                    s.busy = "";
                    match r {
                        Ok(rel) => s.latest = Some(rel),
                        Err(e) => s.error = e,
                    }
                    s.newer() && std::env::var("T0_AUTO").as_deref() == Ok("update")
                });
                // Spike test hook (agents can't click): T0_AUTO=update updates once a newer one is found.
                if auto {
                    run(ui, Action::Update);
                }
            });
        }
        Action::Update => {
            let Some(rel) = STATE.with_borrow(|s| s.latest.clone()) else { return };
            STATE.with_borrow_mut(|s| s.busy = "Updating…");
            blocking(
                ui,
                move || {
                    let mut log = Vec::new();
                    let r = t0_install::update(&rel, &mut |l| log.push(l.to_owned())).and_then(|o| match o {
                        UpdateOutcome::Updated { .. } => Ok(true),
                        UpdateOutcome::RolledBack { error } => Err(format!("The new version didn't start, so the previous one runs again: {error}")),
                    });
                    (log, r)
                },
                |ui, (log, r)| finish(ui, log, r),
            );
        }
    }
    render(ui);
}

/// Wires the callbacks. Returns true when this is a first run (open on the Settings tab).
pub fn setup(ui: &AppWindow) -> bool {
    let weak = ui.as_weak();
    ui.on_upd_primary_clicked(move || {
        let ui = weak.upgrade().unwrap();
        if let (Some((_, a)), _) = STATE.with_borrow(actions) {
            run(&ui, a);
        }
    });
    let weak = ui.as_weak();
    ui.on_upd_secondary_clicked(move || {
        let ui = weak.upgrade().unwrap();
        if let (_, Some((_, a))) = STATE.with_borrow(actions) {
            run(&ui, a);
        }
    });
    render(ui);
    // Spike test hook (agents can't click): T0_AUTO=install runs the first run, T0_AUTO=update checks.
    let auto = STATE.with_borrow(|s| match std::env::var("T0_AUTO").as_deref() {
        Ok("install") if s.first_run() && s.installed.is_none() => Some(Action::Install),
        Ok("update") if s.from_install => Some(Action::Check),
        _ => None,
    });
    if let Some(a) = auto {
        run(ui, a);
    }
    STATE.with_borrow(|s| s.first_run())
}
