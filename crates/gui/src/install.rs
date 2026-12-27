//! The GUI's side of installing, updating and uninstalling (`SPEC.md` §6.3): how this copy was
//! started, the dialogs of each flow, and the worker thread that runs `ic-install`'s flows.
//!
//! While a flow talks to the service, the window's own connection is paused: the flow uses
//! connections of its own ([`GuiHost`]), and nothing starts the service it stopped.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use ic_install::layout::{self, Launch, Paths};
use ic_install::setup::Installed;
use ic_install::uninstall::{self, Options};
use ic_install::update::{self, Finished, Outcome, Prepared, Release};
use ic_install::{Host, Root};
use ic_ipc::{Reply, Request};

use crate::{DialogCheck, DialogInfo};

/// Where a flow's dialog stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    /// First run: what gets installed, and *Install* (`SPEC.md` §6.3 First run).
    Setup,
    /// A downloaded copy newer than the installed one: update to it, or open the installed one.
    OfferUpdate { installed: String },
    /// *Update…* from Settings: the release, its notes and the warning (mockup v4 `dUpdate`).
    Update(Release),
    /// What the controller helper does, with *Install…* (mockup v4 `dHelperWhy`).
    HelperWhy,
    /// The uninstall dialog's two checkboxes.
    Uninstall { system: bool, config: bool },
    /// A flow is running: its title and its progress so far.
    Working { title: String, lines: Vec<String> },
    /// A flow's result that needs reading.
    Message(Message),
}

/// What happens when a message is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Close,
    /// This copy replaces itself with the installed GUI.
    Relaunch,
    /// The app is gone (uninstalled), or this copy has nothing left to do.
    Quit,
    /// *Fix device access* (the service details' button).
    FixAccess,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub title: String,
    pub summary: String,
    pub warn: String,
    pub code: String,
    pub notes: Vec<String>,
    /// The button that does `then`; empty: only Close (which does `then` too).
    pub confirm: String,
    pub close: String,
    pub then: Then,
}

/// A worker's progress and result.
enum Msg {
    Line(String),
    Done(Done),
}

enum Done {
    FirstRun(Result<Installed, String>),
    Update(Result<Outcome, String>),
    Finish(Result<Finished, String>),
    Root { helper: bool, result: Root },
    Uninstall(Result<uninstall::Done, String>),
}

#[derive(Debug)]
pub struct Install {
    pub paths: Paths,
    pub launch: Launch,
    pub screen: Option<Screen>,
    job: Option<mpsc::Receiver<Msg>>,
    /// Set when the flow wants the window's connection back.
    pub resume: bool,
    /// Set when the flow ended in [`Then::Relaunch`] or [`Then::Quit`], for the event loop.
    pub exit: Option<Then>,
    /// A toast to show.
    pub toast: Option<String>,
}

impl std::fmt::Debug for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Msg")
    }
}

impl Default for Install {
    fn default() -> Install {
        Install {
            paths: Paths::from_env(),
            launch: Launch::Dev,
            screen: None,
            job: None,
            resume: false,
            exit: None,
            toast: None,
        }
    }
}

/// How this copy was started, and what it does about it before the window opens (`SPEC.md`
/// §6.3 First run): the installed app repairs an incomplete `current`; a downloaded copy
/// offers to install or update, or opens the installed version when it isn't newer.
#[derive(Debug)]
pub enum Start {
    Normal(Box<Install>),
    /// Run this program instead (the installed GUI), with the same arguments.
    OpenInstalled(std::path::PathBuf),
}

pub fn start() -> Start {
    let paths = Paths::from_env();
    let exe = std::env::current_exe().unwrap_or_default();
    let launch = layout::launch(&paths, &exe);
    let mut i = Install {
        paths,
        launch,
        ..Install::default()
    };
    match &i.launch {
        Launch::Installed => {
            if let Err(e) = layout::repair_current(&i.paths) {
                eprintln!("input-configurator: {e}");
            }
        }
        Launch::Downloaded { manifest, .. } => match layout::installed_version(&i.paths) {
            None => i.screen = Some(Screen::Setup),
            Some(v) if update::is_newer(&manifest.version, &v) => {
                i.screen = Some(Screen::OfferUpdate { installed: v });
            }
            Some(_) => return Start::OpenInstalled(i.paths.installed_gui()),
        },
        Launch::Dev => {}
    }
    Start::Normal(Box::new(i))
}

/// Replaces this process with `program`, with this process's arguments. Returns only on error.
pub fn exec(program: &Path) -> String {
    use std::os::unix::process::CommandExt;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let e = std::process::Command::new(program).args(args).exec();
    format!("can't start {}: {e}", program.display())
}

/// The flows' view of the system and the service (`ic_install::Host`).
struct GuiHost;

impl Host for GuiHost {
    fn systemctl(&self, args: &[&str]) -> Result<(), String> {
        ic_install::host::systemctl_user(args)
    }
    fn pkexec(&self, program: &Path, args: &[&OsStr]) -> Root {
        ic_install::host::pkexec(program, args)
    }
    fn service_version(&self) -> Result<String, String> {
        crate::client::service_version()
    }
    fn backup_before_update(&self, to: &str) -> Result<String, String> {
        match crate::client::oneshot(
            Request::BackupBeforeUpdate { to: to.to_owned() },
            Duration::from_secs(30),
        )? {
            Reply::BackupSaved { file } => Ok(file),
            r => Err(format!("unexpected answer: {r:?}")),
        }
    }
    fn restore(&self, file: &str) -> Result<(), String> {
        match crate::client::oneshot(
            Request::Restore {
                file: file.to_owned(),
            },
            Duration::from_secs(60),
        )? {
            Reply::Restored { .. } => Ok(()),
            r => Err(format!("unexpected answer: {r:?}")),
        }
    }
}

impl Install {
    /// Whether this copy is the installed app, which updates and uninstalls itself; otherwise
    /// why not, for Settings.
    pub fn installed(&self) -> Result<(), &'static str> {
        match self.launch {
            Launch::Installed => Ok(()),
            Launch::Downloaded { .. } => Err("This copy isn't installed yet."),
            Launch::Dev => {
                Err("This is a development build: it doesn't update or uninstall itself.")
            }
        }
    }

    /// Whether a flow is running.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn run(
        &mut self,
        title: &str,
        work: impl FnOnce(&GuiHost, &Paths, &mut dyn FnMut(&str)) -> Done + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let paths = self.paths.clone();
        let spawned = std::thread::Builder::new()
            .name("install".into())
            .spawn(move || {
                let line_tx = tx.clone();
                let mut log = move |l: &str| {
                    let _ = line_tx.send(Msg::Line(l.to_owned()));
                    let _ = slint::invoke_from_event_loop(|| {});
                };
                let done = work(&GuiHost, &paths, &mut log);
                let _ = tx.send(Msg::Done(done));
                let _ = slint::invoke_from_event_loop(|| {});
            });
        match spawned {
            Ok(_) => {
                self.job = Some(rx);
                self.screen = Some(Screen::Working {
                    title: title.to_owned(),
                    lines: Vec::new(),
                });
            }
            Err(e) => self.fail("Couldn't start", e.to_string(), Then::Close),
        }
    }

    fn fail(&mut self, title: &str, why: String, then: Then) {
        self.screen = Some(Screen::Message(Message {
            title: title.into(),
            summary: why,
            warn: String::new(),
            code: String::new(),
            notes: Vec::new(),
            confirm: String::new(),
            close: "Close".into(),
            then,
        }));
    }

    // -----------------------------------------------------------------------------------------
    // Starting flows

    /// *Install* in the setup dialog. The caller paused the window's connection.
    pub fn first_run(&mut self) {
        let Launch::Downloaded { dir, manifest } = self.launch.clone() else {
            return;
        };
        self.run("Installing Input Configurator", move |h, p, log| {
            Done::FirstRun(ic_install::setup::first_run(h, p, &dir, &manifest, log))
        });
    }

    /// *Update* to a downloaded copy (the offer at start), or to a release (Settings). The
    /// caller paused the window's connection.
    pub fn update(&mut self, release: Option<Release>) {
        let launch = self.launch.clone();
        self.run("Updating Input Configurator", move |h, p, log| {
            let prepared: Result<Prepared, String> = match (&release, &launch) {
                (Some(r), _) => update::download_release(p, r, log),
                (None, Launch::Downloaded { dir, manifest }) => {
                    update::prepare_folder(p, dir, manifest)
                }
                (None, _) => Err("nothing to update to".into()),
            };
            Done::Update(prepared.and_then(|new| update::apply(h, p, &new, log)))
        });
    }

    /// *Finish update* (the banner, `SPEC.md` §6.3).
    pub fn finish(&mut self) {
        self.run("Finishing the update", |h, p, _| {
            Done::Finish(update::finish(h, p, ic_ipc::APP_VERSION))
        });
    }

    /// *Fix device access*, or the controller helper's *Install…*: the same root step, which
    /// installs whichever of the rule and the helper is missing or different.
    pub fn root_step(&mut self, helper: bool) {
        let title = if helper {
            "Installing the controller helper"
        } else {
            "Fixing device access"
        };
        self.run(title, move |h, p, log| {
            log("Asking for your password");
            Done::Root {
                helper,
                result: ic_install::setup::fix_access(h, p).unwrap_or_else(Root::Failed),
            }
        });
    }

    /// *Uninstall* in its dialog. The caller paused the window's connection.
    pub fn uninstall(&mut self, opts: Options) {
        self.run("Uninstalling Input Configurator", move |h, p, log| {
            Done::Uninstall(uninstall::uninstall(h, p, opts, log))
        });
    }

    /// Takes the worker's progress; returns whether something changed.
    pub fn tick(&mut self) -> bool {
        let Some(rx) = &self.job else {
            return false;
        };
        let mut changed = false;
        loop {
            match rx.try_recv() {
                Ok(Msg::Line(l)) => {
                    if let Some(Screen::Working { lines, .. }) = &mut self.screen {
                        lines.push(l);
                    }
                    changed = true;
                }
                Ok(Msg::Done(d)) => {
                    self.job = None;
                    self.finished(d);
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => return changed,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.job = None;
                    self.resume = true;
                    self.fail(
                        "Something went wrong",
                        "The work stopped without a result.".into(),
                        Then::Close,
                    );
                    return true;
                }
            }
        }
    }

    fn finished(&mut self, d: Done) {
        let msg = |title: &str, summary: String| Message {
            title: title.into(),
            summary,
            warn: String::new(),
            code: String::new(),
            notes: Vec::new(),
            confirm: String::new(),
            close: "Close".into(),
            then: Then::Close,
        };
        self.screen = None;
        match d {
            Done::FirstRun(Ok(done)) => {
                let mut problems = Vec::new();
                match &done.root {
                    None | Some(Root::Done) => {}
                    Some(Root::Declined) => problems.push("You cancelled the password prompt, so the device access rule and the controller helper aren't installed. Devices the app can't open show “Fix device access”, and controllers are remapped with a visible ghost pad until you install the helper from the controller view.".to_owned()),
                    Some(Root::Failed(e)) => problems.push(format!("The device access rule and the controller helper couldn't be installed: {e}")),
                }
                if let Some(e) = &done.service_problem {
                    problems.push(format!("The remapping service didn't start: {e}"));
                }
                if problems.is_empty() {
                    self.exit = Some(Then::Relaunch);
                    return;
                }
                self.screen = Some(Screen::Message(Message {
                    confirm: "Open Input Configurator".into(),
                    close: "Quit".into(),
                    then: Then::Relaunch,
                    notes: vec!["You can delete the downloaded archive and its folder.".into()],
                    ..msg(
                        &format!("Input Configurator {} is installed", done.version),
                        problems.join("\n\n"),
                    )
                }));
            }
            Done::FirstRun(Err(e)) => {
                self.screen = Some(Screen::Message(Message {
                    then: Then::Quit,
                    close: "Quit".into(),
                    ..msg("The installation failed", e)
                }));
            }
            Done::Update(Ok(Outcome::Updated { .. })) => self.exit = Some(Then::Relaunch),
            Done::Update(Ok(Outcome::RolledBack { error, restored })) => {
                self.resume = true;
                let mut m = msg(
                    "The update didn’t work",
                    format!(
                        "The new version didn’t start, so the previous one runs again: {error}"
                    ),
                );
                if let Some(b) = restored {
                    m.notes
                        .push(format!("Your configuration was restored from {b}."));
                }
                self.screen = Some(Screen::Message(m));
            }
            Done::Update(Err(e)) => {
                self.resume = true;
                self.screen = Some(Screen::Message(msg("Nothing was updated", e)));
            }
            Done::Finish(Ok(Finished::Relaunch)) => self.exit = Some(Then::Relaunch),
            Done::Finish(Ok(Finished::Done)) => {
                self.toast = Some("The update is finished".into());
            }
            Done::Finish(Err(e)) => {
                self.screen = Some(Screen::Message(msg("The update couldn’t be finished", e)));
            }
            Done::Root { helper, result } => match result {
                Root::Done => {
                    self.toast = Some(if helper {
                        "The controller helper is installed".into()
                    } else {
                        "Device access is fixed".into()
                    });
                }
                Root::Declined => {}
                Root::Failed(e) => {
                    self.screen = Some(Screen::Message(msg("The system step failed", e)));
                }
            },
            Done::Uninstall(Ok(done)) => {
                let mut m = msg(
                    "Input Configurator is uninstalled",
                    "Remapping stopped, your devices are back to normal, and the app is removed."
                        .into(),
                );
                m.then = Then::Quit;
                if !done.left.is_empty() {
                    m.warn = match &done.root {
                        Some(Root::Declined) => "You cancelled the password prompt, so these system files stay. These commands remove them:".into(),
                        Some(Root::Failed(e)) => format!("The system files couldn’t be removed ({e}). These commands remove them:"),
                        _ => "These system files stay (another account may use them). These commands remove them:".into(),
                    };
                    m.code = done.commands.join("\n");
                }
                if done.root == Some(Root::Done) {
                    m.notes.push("Access to your devices granted by the removed rule may last until they're replugged or the computer restarts.".into());
                }
                self.screen = Some(Screen::Message(m));
            }
            Done::Uninstall(Err(e)) => {
                self.screen = Some(Screen::Message(Message {
                    then: Then::Quit,
                    ..msg("Parts of the app couldn’t be removed", e)
                }));
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // The dialog

    pub fn dialog_info(
        &self,
        notes: impl Fn(Vec<String>) -> slint::ModelRc<slint::SharedString>,
        checks: impl Fn(Vec<DialogCheck>) -> slint::ModelRc<DialogCheck>,
    ) -> DialogInfo {
        let Some(s) = &self.screen else {
            return DialogInfo::default();
        };
        // No notes or boxes until a screen sets them: filling the kept lists here, empty, and
        // again below would rebuild every box on each render and lose a click (`rows.rs`).
        let base = DialogInfo {
            shown: true,
            ..DialogInfo::default()
        };
        match s {
            Screen::Setup => {
                let v = match &self.launch {
                    Launch::Downloaded { manifest, .. } => manifest.version.clone(),
                    _ => String::new(),
                };
                DialogInfo {
                    title: format!("Install Input Configurator {v}").into(),
                    summary: "Copies the app into your home folder, adds it to the menu, and starts its remapping service with your session.".into(),
                    notes: notes(vec![
                        "Then one password prompt installs two system parts:".into(),
                        "• a device access rule, so the app can read your keyboards, mice and controllers and create its virtual devices (the same access as being in the “input” group);".into(),
                        "• the controller helper, a small program that runs as root and only hides a remapped controller from games, so they see only its virtual pad. It never reads what you press, never touches keyboards or mice, never uses the network, and stores nothing outside /run.".into(),
                        "If you cancel the prompt, the app still installs; it offers these parts again when a device needs them.".into(),
                    ]),
                    confirm: "Install".into(),
                    cancel: "Quit".into(),
                    ..base
                }
            }
            Screen::OfferUpdate { installed } => {
                let v = match &self.launch {
                    Launch::Downloaded { manifest, .. } => manifest.version.clone(),
                    _ => String::new(),
                };
                DialogInfo {
                    title: format!("Update to {v}?").into(),
                    summary: format!("Input Configurator {installed} is installed. This copy is version {v}.").into(),
                    warn: "Remapping stops for a moment while the service restarts, and controllers reconnect (games may renumber them). Best done outside a game.".into(),
                    notes: notes(vec![
                        "A backup of your configuration is saved first. If the update changes the device access rule or the controller helper, you’ll be asked for your password once; cancelling it cancels the whole update.".into(),
                    ]),
                    confirm: format!("Update to {v}").into(),
                    cancel: format!("Open version {installed}").into(),
                    ..base
                }
            }
            Screen::Update(r) => DialogInfo {
                title: format!("Update to {}", r.version).into(),
                summary: if r.notes.is_empty() {
                    "No release notes.".into()
                } else {
                    r.notes.clone().into()
                },
                warn: "Remapping stops for a moment while the service restarts, and controllers reconnect (games may renumber them). Best done outside a game.".into(),
                notes: notes(vec![
                    "A backup of your configuration is saved first. If this update changes the device access rule or the controller helper, you’ll be asked for your password once; cancelling it cancels the whole update. The signature is checked before anything is replaced.".into(),
                ]),
                confirm: "Update".into(),
                cancel: "Later".into(),
                ..base
            },
            Screen::HelperWhy => DialogInfo {
                title: "The controller helper".into(),
                summary: "A small program that runs as root, installed once with your password. It only hides a remapped controller from games, so they see only its virtual pad; gives the app that controller’s input, then forgets it; and shows the controller again when remapping stops, the app quits or crashes.".into(),
                notes: notes(vec![
                    "It never reads what you press, never touches keyboards or mice, never uses the network, and stores nothing outside /run.".into(),
                ]),
                confirm: "Install…".into(),
                cancel: "Close".into(),
                ..base
            },
            Screen::Uninstall { system, config } => DialogInfo {
                title: "Uninstall Input Configurator".into(),
                summary: "Stops remapping and restores every device (G910 hardware mode, mouse DPI, controllers visible again), then removes the app, its menu entry and its service.".into(),
                checks: checks(vec![
                    DialogCheck {
                        label: "Also remove the system parts (controller helper, device access rule)".into(),
                        hint: "Needs your password once. Uncheck it if another account on this computer uses the app.".into(),
                        on: *system,
                    },
                    DialogCheck {
                        label: "Also delete my configuration (presets, profiles, macros, settings and backups)".into(),
                        hint: "".into(),
                        on: *config,
                    },
                ]),
                notes: notes(vec![if *config {
                    "Your configuration will be deleted for good.".into()
                } else {
                    format!(
                        "Your configuration stays in {}, ready if you install again.",
                        home_relative(&self.paths.config)
                    )
                }]),
                confirm: "Uninstall".into(),
                danger: true,
                ..base
            },
            Screen::Working { title, lines } => DialogInfo {
                title: title.clone().into(),
                summary: "This takes a few seconds. A password prompt may appear.".into(),
                code: lines.join("\n").into(),
                busy: true,
                ..base
            },
            Screen::Message(m) => DialogInfo {
                title: m.title.clone().into(),
                summary: m.summary.clone().into(),
                warn: m.warn.clone().into(),
                code: m.code.clone().into(),
                notes: notes(m.notes.clone()),
                confirm: m.confirm.clone().into(),
                cancel: m.close.clone().into(),
                ..base
            },
        }
    }

    pub fn toggle(&mut self, i: i32) {
        if let Some(Screen::Uninstall { system, config }) = &mut self.screen {
            match i {
                0 => *system = !*system,
                1 => *config = !*config,
                _ => {}
            }
        }
    }
}

/// *Show details* (SPEC §7.12): the user unit's state and its last journal lines, which never
/// hold keystrokes (ADR 0019); with *Fix device access* when a device lacks access.
pub fn details(fix_access: bool) -> Screen {
    let unit = ic_install::names::UNIT;
    let status = std::process::Command::new("systemctl")
        .args([
            "--user",
            "status",
            unit,
            "--no-pager",
            "--full",
            "--lines=25",
        ])
        .output()
        .map(|o| {
            let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
            s.push_str(&String::from_utf8_lossy(&o.stderr));
            s
        })
        .unwrap_or_else(|e| format!("systemctl: {e}"));
    Screen::Message(Message {
        title: "Service details".into(),
        summary: format!(
            "The remapping service, {unit} (user). This window is version {}.",
            ic_ipc::APP_VERSION
        ),
        warn: String::new(),
        code: status.trim_end().to_owned(),
        notes: vec![format!(
            "Logs never contain keystrokes. Full log: journalctl --user -u {unit}"
        )],
        confirm: if fix_access {
            "Fix device access".into()
        } else {
            String::new()
        },
        close: "Close".into(),
        then: if fix_access {
            Then::FixAccess
        } else {
            Then::Close
        },
    })
}

/// `~/.config/input-configurator/` for a path under the home folder.
fn home_relative(p: &Path) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match home.and_then(|h| p.strip_prefix(h).ok().map(Path::to_path_buf)) {
        Some(rel) => format!("~/{}/", rel.display()),
        None => format!("{}/", p.display()),
    }
}

/// The flows without a window, for scripts and the system tests (layer 5, ADR 0012): the same
/// code the dialogs run. Returns the exit code when `args` asked for one of them.
///
/// - `--install`: first run, from a downloaded copy;
/// - `--update`: to the latest release (the installed app), or to this downloaded copy;
/// - `--fix-access`: *Fix device access*;
/// - `--uninstall [--keep-system-parts] [--delete-configuration]`.
pub fn cli(args: &[String]) -> Option<i32> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let flow = *args.first()?;
    if !matches!(
        flow,
        "--install" | "--update" | "--fix-access" | "--uninstall"
    ) {
        return None;
    }
    let paths = Paths::from_env();
    let exe = std::env::current_exe().unwrap_or_default();
    let launch = layout::launch(&paths, &exe);
    let mut log = |l: &str| println!("{l}");
    let fail = |e: String| {
        eprintln!("input-configurator: {e}");
        1
    };
    let host = GuiHost;
    let code = match (flow, &launch) {
        ("--install", Launch::Downloaded { dir, manifest }) => {
            match ic_install::setup::first_run(&host, &paths, dir, manifest, &mut log) {
                Ok(done) => {
                    match &done.root {
                        None => println!("The system parts were already installed."),
                        Some(Root::Done) => println!("Installed the system parts."),
                        Some(Root::Declined) => {
                            println!("The password prompt was cancelled: no system parts.")
                        }
                        Some(Root::Failed(e)) => println!("The system parts failed: {e}"),
                    }
                    match done.service_problem {
                        None => {
                            println!("Input Configurator {} is installed.", done.version);
                            0
                        }
                        Some(e) => fail(format!("installed, but the service: {e}")),
                    }
                }
                Err(e) => fail(e),
            }
        }
        ("--install", _) => fail("--install runs from a downloaded copy".into()),
        ("--update", Launch::Downloaded { dir, manifest }) => print_outcome(
            update::prepare_folder(&paths, dir, manifest)
                .and_then(|new| update::apply(&host, &paths, &new, &mut log)),
        ),
        ("--update", Launch::Installed) => {
            let Some(url) = update::releases_url() else {
                return Some(fail("this build has no update source".into()));
            };
            match update::check_latest(&url) {
                Ok(r) if update::is_newer(&r.version, update::VERSION) => print_outcome(
                    update::download_release(&paths, &r, &mut log)
                        .and_then(|new| update::apply(&host, &paths, &new, &mut log)),
                ),
                Ok(r) => {
                    println!("Version {} is the latest.", r.version);
                    0
                }
                Err(e) => fail(e),
            }
        }
        ("--fix-access", _) => match ic_install::setup::fix_access(&host, &paths) {
            Ok(Root::Done) => 0,
            Ok(Root::Declined) => fail("the password prompt was cancelled".into()),
            Ok(Root::Failed(e)) | Err(e) => fail(e),
        },
        ("--uninstall", Launch::Installed) => {
            let opts = Options {
                system: !args.contains(&"--keep-system-parts"),
                config: args.contains(&"--delete-configuration"),
            };
            match uninstall::uninstall(&host, &paths, opts, &mut log) {
                Ok(done) => {
                    if !done.left.is_empty() {
                        println!("System files left; these commands remove them:");
                        for c in done.commands {
                            println!("  {c}");
                        }
                    }
                    0
                }
                Err(e) => fail(e),
            }
        }
        (_, _) => fail(format!("{flow} runs from the installed app")),
    };
    Some(code)
}

fn print_outcome(r: Result<Outcome, String>) -> i32 {
    match r {
        Ok(Outcome::Updated { from, to }) => {
            println!("Updated from {from} to {to}.");
            0
        }
        Ok(Outcome::RolledBack { error, restored }) => {
            eprintln!("input-configurator: rolled back: {error}");
            if let Some(b) = restored {
                eprintln!("input-configurator: restored {b}");
            }
            3
        }
        Err(e) => {
            eprintln!("input-configurator: nothing was updated: {e}");
            1
        }
    }
}
