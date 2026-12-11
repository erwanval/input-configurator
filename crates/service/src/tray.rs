//! The tray icon, owned by the service (ADR 0003, `SPEC.md` §7.10): a StatusNotifierItem with
//! its menu (`ksni`, on its own small executor thread). What it shows is a [`View`] the control
//! thread builds from its state; what the user picks comes back as an [`Action`] on a channel.
//! Nothing here changes the service's state by itself.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ic_model::config::Config;
use ic_model::names::{NameKind, display_name};

use crate::tray_icon::{self, IconState};

const APP: &str = "Input Configurator";
/// How many profiles the menu lists (`SPEC.md` §5.1 Profiles).
const SHOWN_PROFILES: usize = 7;

/// A recording under way, as the tray shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recording {
    /// The GUI recorder's: only the GUI's Stop ends it.
    Gui,
    Quick,
}

/// What the tray shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    /// The profiles listed, in list order: (id, displayed name).
    pub profiles: Vec<(String, String)>,
    /// More profiles exist than are listed.
    pub more: bool,
    pub active: Option<String>,
    pub active_name: Option<String>,
    pub paused: bool,
    pub recording: Option<Recording>,
    /// A file can't be read, or device access is missing: what the tooltip says.
    pub error: Option<&'static str>,
}

impl View {
    pub fn new(
        config: &Config,
        active: Option<&str>,
        paused: bool,
        recording: Option<Recording>,
        error: Option<&'static str>,
    ) -> View {
        let order = config.profile_order();
        let name = |id: &str| {
            config.profiles.get(id).map_or_else(
                || id.to_owned(),
                |p| display_name(&p.name, NameKind::Profile),
            )
        };
        // The first 7; the active profile is always listed, last when it's further down.
        let mut shown: Vec<&str> = order.iter().copied().take(SHOWN_PROFILES).collect();
        if let Some(active) = active
            && order.contains(&active)
            && !shown.contains(&active)
        {
            shown.truncate(SHOWN_PROFILES - 1);
            shown.push(active);
        }
        View {
            more: order.len() > shown.len(),
            profiles: shown
                .into_iter()
                .map(|id| (id.to_owned(), name(id)))
                .collect(),
            active: active.map(str::to_owned),
            active_name: active.map(name),
            paused,
            recording,
            error,
        }
    }

    /// Error first, then recording, then paused (mockup v4).
    pub fn icon_state(&self) -> IconState {
        if self.error.is_some() {
            IconState::Error
        } else if self.recording.is_some() {
            IconState::Recording
        } else if self.paused {
            IconState::Paused
        } else {
            IconState::Normal
        }
    }

    /// The tooltip's text under the app's name: the state and the active profile
    /// (`SPEC.md` §7.10). While paused, the profile is the one that applies on resume.
    pub fn tooltip(&self) -> String {
        let profile = self.active_name.as_deref().unwrap_or("No profile");
        match self.icon_state() {
            // The error badge wins over the paused one; the tooltip still says paused.
            IconState::Error if self.paused => {
                format!("{} · Paused · {profile}", self.error.unwrap_or_default())
            }
            IconState::Error => format!("{} · {profile}", self.error.unwrap_or_default()),
            IconState::Recording => format!("Recording a macro · {profile}"),
            IconState::Paused => format!("Paused · {profile}"),
            IconState::Normal => profile.to_owned(),
        }
    }

    /// The menu, top to bottom (mockup v4).
    pub fn lines(&self) -> Vec<Line> {
        let mut lines = vec![Line::Profiles];
        if self.more {
            lines.push(Line::Item(
                "More profiles…".into(),
                Some(Action::MoreProfiles),
            ));
        }
        lines.push(Line::Separator);
        lines.push(if self.paused {
            Line::Item("Resume remapping".into(), Some(Action::Resume))
        } else {
            Line::Item("Pause remapping".into(), Some(Action::Pause))
        });
        // A menu item has no tooltip: why it's disabled is in its label (`SPEC.md` §5.1
        // Macros).
        lines.push(match self.recording {
            Some(Recording::Gui) => Line::Item("Stop recording (in the app)".into(), None),
            Some(Recording::Quick) => Line::Item("Stop recording".into(), Some(Action::Record)),
            None if self.paused => Line::Item("Record macro (paused)".into(), None),
            None => Line::Item("Record macro".into(), Some(Action::Record)),
        });
        lines.push(Line::Separator);
        lines.push(Line::Item(
            "Open Input Configurator".into(),
            Some(Action::Open),
        ));
        lines.push(Line::Item("Quit".into(), Some(Action::Quit)));
        lines
    }
}

/// One line of the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// The listed profiles, the active one marked.
    Profiles,
    /// A label and what it does; `None`: disabled.
    Item(String, Option<Action>),
    Separator,
}

/// What the user picked in the tray menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Profile(String),
    /// *More profiles…*: opens the GUI on the Profiles tab.
    MoreProfiles,
    Pause,
    Resume,
    /// *Record macro*, or *Stop recording* of a quick recording.
    Record,
    Open,
    Quit,
}

/// An action and the XDG activation token the desktop gave with the click, which lets a GUI
/// started for it come to the front on Wayland.
pub type Picked = (Action, Option<String>);

/// The StatusNotifierItem.
pub struct Tray {
    pub view: View,
    actions: async_channel::Sender<Picked>,
    /// A StatusNotifierWatcher (the desktop's tray) has the icon.
    online: Arc<AtomicBool>,
}

impl Tray {
    pub fn new(view: View, actions: async_channel::Sender<Picked>) -> (Tray, Arc<AtomicBool>) {
        let online = Arc::new(AtomicBool::new(true));
        (
            Tray {
                view,
                actions,
                online: online.clone(),
            },
            online,
        )
    }

    fn pick(&self, action: Action) {
        // Opening the GUI needs the desktop's activation token, which may arrive just after
        // the click (KDE).
        let token = if matches!(action, Action::Open | Action::MoreProfiles) {
            (0..10).find_map(|i| {
                if i > 0 {
                    std::thread::sleep(Duration::from_millis(2));
                }
                ksni::current_xdg_activation_token()
            })
        } else {
            None
        };
        let _ = self.actions.try_send((action, token));
    }
}

/// dbusmenu reads `_` as an access-key marker: a name's own underscores are doubled.
fn label(text: &str) -> String {
    text.replace('_', "__")
}

impl ksni::Tray for Tray {
    /// Left click opens the GUI, or brings its window to the front; right click opens the menu
    /// (`SPEC.md` §7.10).
    fn activate(&mut self, _x: i32, _y: i32) {
        self.pick(Action::Open);
    }

    fn id(&self) -> String {
        "input-configurator".into()
    }

    fn title(&self) -> String {
        APP.into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::Hardware
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        tray_icon::pixmaps(self.view.icon_state())
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: APP.into(),
            description: self.view.tooltip(),
            ..Default::default()
        }
    }

    fn watcher_online(&self) {
        tracing::info!("tray: the desktop's tray is back");
        self.online.store(true, Ordering::Relaxed);
    }

    fn watcher_offline(&self, reason: ksni::OfflineReason) -> bool {
        tracing::info!("tray: no desktop tray ({reason:?}); the icon shows when one appears");
        self.online.store(false, Ordering::Relaxed);
        // Keep running: the icon registers again when a tray appears.
        true
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::{RadioGroup, RadioItem, StandardItem};
        let mut items = Vec::new();
        for line in self.view.lines() {
            match line {
                Line::Profiles => {
                    let selected = self
                        .view
                        .profiles
                        .iter()
                        .position(|(id, _)| Some(id) == self.view.active.as_ref())
                        .unwrap_or(usize::MAX);
                    items.push(
                        RadioGroup {
                            selected,
                            select: Box::new(|this: &mut Self, i| {
                                if let Some((id, _)) = this.view.profiles.get(i) {
                                    this.pick(Action::Profile(id.clone()));
                                }
                            }),
                            options: self
                                .view
                                .profiles
                                .iter()
                                .map(|(_, name)| RadioItem {
                                    label: label(name),
                                    ..Default::default()
                                })
                                .collect(),
                        }
                        .into(),
                    );
                }
                Line::Separator => items.push(ksni::MenuItem::Separator),
                Line::Item(text, action) => items.push(
                    StandardItem {
                        label: label(&text),
                        enabled: action.is_some(),
                        activate: Box::new(move |this: &mut Self| {
                            if let Some(a) = &action {
                                this.pick(a.clone());
                            }
                        }),
                        ..Default::default()
                    }
                    .into(),
                ),
            }
        }
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ic_model::profile::Profile;

    fn config(names: &[&str]) -> Config {
        let mut c = Config::default();
        for (i, n) in names.iter().enumerate() {
            let id = format!("p{i}");
            c.profiles.insert(id.clone(), Profile::new(*n));
            c.settings.profile_order.push(id);
        }
        c
    }

    fn labels(v: &View) -> Vec<String> {
        v.lines()
            .into_iter()
            .map(|l| match l {
                Line::Profiles => "[profiles]".into(),
                Line::Separator => "---".into(),
                Line::Item(t, Some(_)) => t,
                Line::Item(t, None) => format!("{t} (disabled)"),
            })
            .collect()
    }

    #[test]
    fn the_first_seven_profiles_and_the_active_one() {
        let c = config(&["A", "B", "C", "D", "E", "F", "G", "H", "I"]);
        let v = View::new(&c, Some("p1"), false, None, None);
        let ids: Vec<&str> = v.profiles.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["p0", "p1", "p2", "p3", "p4", "p5", "p6"]);
        assert!(v.more);
        // Further down the list: still listed, last.
        let v = View::new(&c, Some("p8"), false, None, None);
        let ids: Vec<&str> = v.profiles.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["p0", "p1", "p2", "p3", "p4", "p5", "p8"]);
        assert!(v.more);
        assert_eq!(v.active_name.as_deref(), Some("I"));
        // Seven or fewer: no *More profiles…*.
        let c = config(&["A", "B", "C", "D", "E", "F", "G"]);
        let v = View::new(&c, Some("p6"), false, None, None);
        assert_eq!(v.profiles.len(), 7);
        assert!(!v.more);
        assert!(!labels(&v).contains(&"More profiles…".to_owned()));
    }

    #[test]
    fn menu_lines_follow_the_state() {
        let c = config(&["Desktop"]);
        let v = View::new(&c, Some("p0"), false, None, None);
        assert_eq!(
            labels(&v),
            [
                "[profiles]",
                "---",
                "Pause remapping",
                "Record macro",
                "---",
                "Open Input Configurator",
                "Quit"
            ]
        );
        let v = View::new(&c, Some("p0"), true, None, None);
        assert_eq!(
            labels(&v)[2..4],
            ["Resume remapping", "Record macro (paused) (disabled)"]
        );
        let v = View::new(&c, Some("p0"), false, Some(Recording::Quick), None);
        assert_eq!(labels(&v)[3], "Stop recording");
        let v = View::new(&c, Some("p0"), false, Some(Recording::Gui), None);
        assert_eq!(labels(&v)[3], "Stop recording (in the app) (disabled)");
    }

    #[test]
    fn tooltip_and_icon_state() {
        let c = config(&["Ember Knights"]);
        let v = View::new(&c, Some("p0"), false, None, None);
        assert_eq!(
            (v.icon_state(), v.tooltip()),
            (IconState::Normal, "Ember Knights".into())
        );
        let v = View::new(&c, Some("p0"), true, None, None);
        assert_eq!(
            (v.icon_state(), v.tooltip()),
            (IconState::Paused, "Paused · Ember Knights".into())
        );
        let v = View::new(&c, Some("p0"), true, Some(Recording::Quick), None);
        assert_eq!(
            (v.icon_state(), v.tooltip()),
            (
                IconState::Recording,
                "Recording a macro · Ember Knights".into()
            )
        );
        let v = View::new(&c, Some("p0"), false, None, Some("A file can’t be read"));
        assert_eq!(
            (v.icon_state(), v.tooltip()),
            (
                IconState::Error,
                "A file can’t be read · Ember Knights".into()
            )
        );
        let v = View::new(&c, Some("p0"), true, None, Some("A file can’t be read"));
        assert_eq!(
            (v.icon_state(), v.tooltip()),
            (
                IconState::Error,
                "A file can’t be read · Paused · Ember Knights".into()
            )
        );
    }

    #[test]
    fn underscores_are_doubled() {
        assert_eq!(label("my_profile"), "my__profile");
    }
}
