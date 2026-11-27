//! Settings tab: only the "About and updates" card, wired to the spike's install/update library
//! (first run from the downloaded file, check, signed update, relaunch).

use iced::widget::{Space, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length, Task};
use t0_core::Palette;
use t0_install::{InstallOptions, Paths, Payload, ReleaseInfo, UpdateOutcome};

use crate::Message;
use crate::style::{self, c};

#[derive(Clone, Debug)]
pub enum Msg {
    Install,
    OpenInstalled,
    Check,
    Checked(Result<ReleaseInfo, String>),
    Update,
    /// Result of a long step: its log lines, then Ok(true) to relaunch, Ok(false) to stay.
    Done(Vec<String>, Result<bool, String>),
}

#[derive(Default)]
pub struct State {
    pub installed: Option<String>,
    pub from_install: bool,
    /// Version carried by this file's payload (a downloaded release), if any.
    pub payload: Option<String>,
    pub latest: Option<ReleaseInfo>,
    pub busy: Option<&'static str>,
    pub log: Vec<String>,
    pub error: Option<String>,
}

impl State {
    pub fn load() -> Self {
        let p = Paths::new();
        let from_install = t0_install::running_installed(&p);
        State {
            installed: t0_install::installed_version(&p),
            from_install,
            payload: if from_install { None } else { Payload::from_self().ok().and_then(|x| x.version().ok()) },
            ..Default::default()
        }
    }
    /// A downloaded release that isn't installed yet: the app opens on this tab.
    pub fn first_run(&self) -> bool {
        self.payload.is_some() && !self.from_install
    }
}

/// Spike test hook (agents can't click): T0_AUTO=install runs the first run, T0_AUTO=update checks.
pub fn auto(s: &State) -> Option<Msg> {
    match std::env::var("T0_AUTO").as_deref() {
        Ok("install") if s.first_run() && s.installed.is_none() => Some(Msg::Install),
        Ok("update") if s.from_install => Some(Msg::Check),
        _ => None,
    }
}

/// Runs blocking work off the UI thread.
fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static, done: impl Fn(T) -> Msg + Send + 'static) -> Task<Message> {
    Task::perform(async move { tokio::task::spawn_blocking(f).await.expect("worker") }, move |r| Message::Settings(done(r)))
}

pub fn update(s: &mut State, m: Msg) -> Task<Message> {
    match m {
        Msg::Install => {
            s.busy = Some("Installing…");
            s.error = None;
            blocking(
                || {
                    let mut log = Vec::new();
                    let r = Payload::from_self().and_then(|p| t0_install::first_run(&p, &InstallOptions { root_step: true }, &mut |l| log.push(l.to_owned())));
                    (log, r.map(|_| true))
                },
                |(log, r)| Msg::Done(log, r),
            )
        }
        Msg::OpenInstalled => {
            s.error = t0_install::relaunch(&[]).err();
            Task::none()
        }
        Msg::Check => {
            s.busy = Some("Checking…");
            s.error = None;
            blocking(t0_install::check_latest, Msg::Checked)
        }
        Msg::Checked(r) => {
            s.busy = None;
            match r {
                Ok(rel) => s.latest = Some(rel),
                Err(e) => s.error = Some(e),
            }
            // Spike test hook (agents can't click): T0_AUTO=update updates as soon as a newer one is found.
            let newer = s.latest.as_ref().zip(s.installed.as_deref()).is_some_and(|(r, i)| t0_install::parse_version(&r.version) > t0_install::parse_version(i));
            if newer && std::env::var("T0_AUTO").as_deref() == Ok("update") {
                return update(s, Msg::Update);
            }
            Task::none()
        }
        Msg::Update => {
            let Some(rel) = s.latest.clone() else { return Task::none() };
            s.busy = Some("Updating…");
            s.error = None;
            blocking(
                move || {
                    let mut log = Vec::new();
                    let r = t0_install::update(&rel, &mut |l| log.push(l.to_owned())).and_then(|o| match o {
                        UpdateOutcome::Updated { .. } => Ok(true),
                        UpdateOutcome::RolledBack { error } => Err(format!("The new version didn't start, so the previous one runs again: {error}")),
                    });
                    (log, r)
                },
                |(log, r)| Msg::Done(log, r),
            )
        }
        Msg::Done(log, r) => {
            s.busy = None;
            s.log.extend(log);
            match r {
                // Replace this process with the installed GUI (same systemd unit when the tray opened it).
                Ok(true) => s.error = t0_install::relaunch(&[]).err(),
                Ok(false) => {}
                Err(e) => s.error = Some(e),
            }
            *s = State { log: std::mem::take(&mut s.log), error: s.error.take(), latest: s.latest.take(), ..State::load() };
            Task::none()
        }
    }
}

pub fn view<'a>(s: &'a State, p: Palette) -> Element<'a, Message> {
    let btn = |label: &'a str, m: Msg, primary: bool| {
        let b = button(text(label).font(style::BOLD)).padding([7, 11]).on_press_maybe(s.busy.is_none().then_some(Message::Settings(m)));
        if primary { b.style(style::primary(p)) } else { b.style(style::clickable(p, p.panel3, p.line2, false, 8.0)) }
    };
    let mut body = column![
        text("About and updates").size(14).font(style::BOLD).color(c(p.text)),
        text(format!(
            "This GUI: {} · installed: {} · running from the install: {}",
            t0_install::APP_VERSION,
            s.installed.as_deref().unwrap_or("none"),
            if s.from_install { "yes" } else { "no" }
        ))
        .size(12.5)
        .color(c(p.muted)),
    ]
    .spacing(10);

    if s.first_run() {
        let v = s.payload.as_deref().unwrap_or("?");
        body = match &s.installed {
            None => body
                .push(text(format!("Install Input Configurator {v}? It copies itself to your home folder, adds a menu entry and starts the remapping service. One administrator prompt then installs the device access rule and the controller helper.")).size(12.5).color(c(p.text)))
                .push(row![Space::new().width(Length::Fill), btn("Install", Msg::Install, true)]),
            Some(i) if t0_install::parse_version(v) > t0_install::parse_version(i) => body
                .push(text(format!("Version {i} is installed. Open it and use Check for updates to get {v}.")).size(12.5).color(c(p.text)))
                .push(row![Space::new().width(Length::Fill), btn("Open the installed app", Msg::OpenInstalled, true)]),
            Some(i) => body
                .push(text(format!("Version {i} is already installed.")).size(12.5).color(c(p.text)))
                .push(row![Space::new().width(Length::Fill), btn("Open the installed app", Msg::OpenInstalled, true)]),
        };
    } else {
        let mut r = row![Space::new().width(Length::Fill)].spacing(8).align_y(Alignment::Center);
        if let Some(rel) = &s.latest {
            let newer = s.installed.as_deref().is_some_and(|i| t0_install::parse_version(&rel.version) > t0_install::parse_version(i));
            body = body.push(
                text(if newer { format!("Version {} is available. {}", rel.version, rel.notes) } else { format!("You have the latest version ({}).", rel.version) })
                    .size(12.5)
                    .color(c(p.text)),
            );
            if newer {
                body = body.push(
                    text("Updating stops remapping for a moment while the service restarts, and controllers reconnect: best done outside a game.")
                        .size(12)
                        .color(c(p.muted)),
                );
                r = r.push(btn("Update", Msg::Update, true));
            }
        }
        body = body.push(r.push(btn("Check for updates", Msg::Check, false)));
    }
    if let Some(b) = s.busy {
        body = body.push(text(b).color(c(p.accent)));
    }
    if let Some(e) = &s.error {
        body = body.push(text(e).color(c(p.rec)));
    }
    if !s.log.is_empty() {
        body = body.push(text(s.log.iter().map(|l| format!("· {l}")).collect::<Vec<_>>().join("\n")).size(12).color(c(p.muted)));
    }
    let card = container(body).padding([14, 16]).max_width(720).style(move |_| style::boxed(p.panel, p.line, 10.0));
    scrollable(container(card).padding([16, 18])).height(Length::Fill).into()
}
