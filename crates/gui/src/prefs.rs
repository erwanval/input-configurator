//! The Settings tab (SPEC §5.1 Macros: Quick record, §6.3 Updates, §6.5 Settings, §7.2, §7.10;
//! mockup v4): General, Quick record, Notifications, Emergency stop, Keyboard shortcuts, Updates
//! and About. Backup & sharing comes with ROADMAP M4 step 5, Uninstall with M5.
//!
//! Every stored setting is one batch on `settings.toml` (ADR 0022), so one undo step. "Start
//! remapping when I log in" isn't stored: it is whether the user unit is enabled (SPEC §6.5).

use std::cell::Cell;
use std::sync::mpsc;

use ic_codes::InputId;
use ic_definitions::Kind;
use ic_install::update::{self, Release};
use ic_model::settings::{QuickRecord, Settings, Theme};
use slint::{ComponentHandle, SharedString};

use crate::app::App;
use crate::client::Client;
use crate::{MainWindow, PrefsState};

/// Where the update check stands (SPEC §6.3 Updates).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    Latest,
    Available(Release),
    Failed(String),
}

#[derive(Debug)]
pub struct Prefs {
    pub sys: crate::system::Sys,
    /// Whether the user unit is enabled, read when the tab opens; `None`: systemd can't tell.
    pub login: Option<bool>,
    /// *Device button* picked while no button is set yet.
    pub button_mode: bool,
    /// Why the last captured combination was refused.
    pub quick_error: String,
    /// The release URL (ADR 0020: a build-time setting; tests point it at a mock).
    pub update_url: Option<String>,
    pub update: UpdateState,
    update_rx: Option<mpsc::Receiver<Result<Release, String>>>,
    /// The check at start ran (or wasn't wanted).
    pub start_check_done: bool,
    /// The theme last read in `settings.toml`: the window follows the file only when the file's
    /// theme changes (a switch in the window takes effect before the file says so, and a test's
    /// own choice stays).
    theme_seen: Cell<Theme>,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            sys: crate::system::Sys::default(),
            login: None,
            button_mode: false,
            quick_error: String::new(),
            update_url: update::releases_url(),
            update: UpdateState::Idle,
            update_rx: None,
            start_check_done: false,
            theme_seen: Cell::new(Theme::System),
        }
    }
}

/// A device button the quick-record shortcut can be, as the list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonChoice {
    pub label: String,
    pub type_id: String,
    pub input: String,
}

/// The Ctrl shortcuts, read-only (SPEC §7.2).
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+Z", "Undo (in the macro editor: undo in the draft)"),
    ("Ctrl+Shift+Z", "Redo"),
    ("Ctrl+A", "Select all (lists, macro steps)"),
    ("Ctrl+C / Ctrl+X / Ctrl+V", "Copy, cut, paste macro steps"),
    (
        "Alt+↑ / Alt+↓",
        "Move the selected macro steps (or drag them by their grip)",
    ),
    ("Ctrl+click", "Add or remove one item (macro steps, lists)"),
    ("Shift+click", "Select the range from the last clicked item"),
    ("Ctrl+Shift+click", "Add that range to the selection"),
    ("Ctrl+S", "Save the macro draft"),
    (
        "Ctrl+F",
        "Find: the filter of the current list, or the key list",
    ),
    ("Ctrl+W", "Close the window"),
];

impl App {
    /// The types the quick-record list offers: every keyboard or mouse slot's type, and the
    /// shortcut's own type (SPEC §5.1 Macros: controllers can't be the shortcut).
    fn quick_types(&self) -> Vec<String> {
        let mut types: Vec<String> = Vec::new();
        for s in crate::view::slots(&self.data) {
            let t = s.slot.type_id.clone();
            if !types.contains(&t) {
                types.push(t);
            }
        }
        if let Some(QuickRecord::Button { type_id, .. }) = &self.data.config.settings.quick_record
            && !types.contains(type_id)
        {
            types.push(type_id.clone());
        }
        types.retain(|t| {
            self.data
                .definition(t)
                .is_some_and(|d| matches!(d.kind, Kind::Keyboard | Kind::Mouse))
        });
        types
    }

    /// The device buttons that can be the shortcut, from the definitions (ADR 0018): a mouse's
    /// buttons, a keyboard's buttons that need unlocking (its ordinary keys are a key
    /// combination), never one that sends a key of its own while locked (G1–G9).
    pub fn quick_choices(&self) -> Vec<ButtonChoice> {
        let mut out = Vec::new();
        for t in self.quick_types() {
            let Some(def) = self.data.definition(&t) else {
                continue;
            };
            for i in &def.inputs {
                if !i.can_be_quick_record() || (def.kind == Kind::Keyboard && !i.needs_unlock) {
                    continue;
                }
                let role = i.id.split_once('/').map_or("", |(r, _)| r);
                let variant = match def.variants.get(role) {
                    Some(v) if !v.supported => continue,
                    Some(v) => format!(" ({})", v.name),
                    None => String::new(),
                };
                out.push(ButtonChoice {
                    label: format!("{} · {}{variant}", def.name, i.name),
                    type_id: t.clone(),
                    input: i.id.clone(),
                });
            }
        }
        out
    }

    /// The notes a device button gets from its definition (SPEC §5.1 Macros): which of the
    /// type's buttons can't be the shortcut, and, for one that reports only while unlocked,
    /// that it works only then.
    fn quick_notes(&self, type_id: &str, input: &str) -> (String, String) {
        let Some(def) = self.data.definition(type_id) else {
            return (String::new(), String::new());
        };
        let group = def.unlock_name.as_deref().unwrap_or("special keys");
        let locked: Vec<&str> = def
            .inputs
            .iter()
            .filter(|i| !i.can_be_quick_record())
            .map(|i| i.name.as_str())
            .collect();
        let cant = match locked.as_slice() {
            [] => String::new(),
            [one] => {
                format!(" {one} can’t either: it exists only while a preset unlocks the {group}.")
            }
            [first, .., last] => format!(
                " {first}–{last} can’t either: they exist only while a preset unlocks the {group}."
            ),
        };
        let note = format!(
            "It works on every {}, and its drawing marks it “Quick record”. It never causes a grab: on a device that isn’t remapped it also does what it does natively. Controller buttons can’t be used.{cant}",
            def.name
        );
        let unlock = if def.inputs.iter().any(|i| i.id == input && i.needs_unlock) {
            let names: Vec<&str> = def
                .inputs
                .iter()
                .filter(|i| i.needs_unlock && i.can_be_quick_record())
                .map(|i| i.name.as_str())
                .collect();
            format!(
                "{} report only while a {} preset (or a Global button) unlocks the {group}: as the shortcut they work only then. Being the shortcut doesn’t unlock them.",
                names.join(", "),
                def.name
            )
        } else {
            String::new()
        };
        (note, unlock)
    }

    /// The suggestion while no shortcut is set: the first known type whose definition has one.
    fn quick_suggestion(&self) -> Option<(String, String, String)> {
        self.quick_types().into_iter().find_map(|t| {
            let def = self.data.definition(&t)?;
            let id = def.quick_record_suggestion.clone()?;
            let input = def.inputs.iter().find(|i| i.id == id)?;
            let mut text = format!("Suggestion: the {}’s {} key", def.name, input.name);
            if input.needs_unlock {
                text += &format!(
                    " (it works only while a {} preset unlocks the {})",
                    def.name,
                    def.unlock_name.as_deref().unwrap_or("special keys")
                );
            }
            Some((t, id, text + "."))
        })
    }

    /// The shortcut in words, for the status bar and the field.
    pub fn quick_label(&self) -> String {
        match &self.data.config.settings.quick_record {
            None => String::new(),
            Some(QuickRecord::Keys(keys)) => keys
                .iter()
                .map(|k| crate::labels::code_label(*k))
                .collect::<Vec<_>>()
                .join("+"),
            Some(QuickRecord::Button { type_id, input }) => {
                let def = self.data.definition(type_id);
                let name = crate::view::input_name(def, &input.to_string());
                match def {
                    Some(d) => format!("{} · {name}", d.name),
                    None => name,
                }
            }
        }
    }

    /// One change to `settings.toml`: one batch, one undo step.
    pub fn set_setting(&mut self, client: &Client, label: &str, f: impl FnOnce(&mut Settings)) {
        match crate::edit::set_settings(&self.data, label.into(), f) {
            Ok(mut e) => {
                e.focus = Some("settings".into());
                self.send_edit(client, e, "Settings");
            }
            Err(e) => self.show_toast(format!("Settings can’t be changed: {e}"), ""),
        }
    }

    /// The window is closing (SPEC §7.10): with "Closing the window keeps remapping running in
    /// the tray" off, the service stops too, as the tray's *Quit* does. Not when the service
    /// isn't usable (nothing to stop) or settings.toml can't be read (its default, on, applies).
    pub fn window_closed(&self) {
        let connected = matches!(self.problem, Some(None));
        if connected && !self.data.config.settings.close_keeps_running {
            self.prefs.sys.0.stop_service();
        }
    }

    /// The Settings tab opened: reads whether the user unit is enabled.
    pub fn prefs_opened(&mut self) {
        self.prefs.login = self.prefs.sys.0.login_enabled();
        self.sharing.want_backups = true;
    }

    pub fn toggle_login(&mut self) {
        let Some(on) = self.prefs.login else {
            return;
        };
        match self.prefs.sys.0.set_login(!on) {
            Ok(()) => {
                self.prefs.login = self.prefs.sys.0.login_enabled();
                let text = if !on {
                    "Remapping starts when you log in"
                } else {
                    "Remapping starts when you open the app"
                };
                self.show_toast(text.into(), "");
            }
            Err(e) => self.show_toast(e, ""),
        }
    }

    /// A key combination captured for the shortcut (SPEC §5.1 Macros): the emergency stop and
    /// the console switches are refused, with a message.
    pub fn quick_captured(&mut self, client: &Client, keys: Vec<ic_codes::Code>) {
        if let Some(why) = ic_model::settings::refused_combination(&keys) {
            self.prefs.quick_error = format!("{why}: it can’t be the shortcut.");
            return;
        }
        self.prefs.quick_error.clear();
        self.prefs.button_mode = false;
        let label = format!(
            "Quick record: {}",
            keys.iter()
                .map(|k| crate::labels::code_label(*k))
                .collect::<Vec<_>>()
                .join("+")
        );
        self.set_setting(client, &label, |s| {
            s.quick_record = Some(QuickRecord::Keys(keys));
        });
    }

    pub fn quick_pick(&mut self, client: &Client, label: &str) {
        let Some(c) = self.quick_choices().into_iter().find(|c| c.label == label) else {
            return;
        };
        let Ok(input) = InputId::parse(&c.input) else {
            return;
        };
        self.prefs.quick_error.clear();
        self.set_setting(client, &format!("Quick record: {}", c.label), |s| {
            s.quick_record = Some(QuickRecord::Button {
                type_id: c.type_id,
                input,
            });
        });
    }

    pub fn quick_use_suggestion(&mut self, client: &Client) {
        if let Some((t, id, _)) = self.quick_suggestion()
            && let Some(c) = self
                .quick_choices()
                .into_iter()
                .find(|c| c.type_id == t && c.input == id)
        {
            self.quick_pick(client, &c.label);
        }
    }

    /// *Key combination* (0) or *Device button* (1). Choosing the other kind clears a shortcut
    /// of this kind; *Device button* then picks the suggestion, if there is one.
    pub fn quick_mode(&mut self, client: &Client, i: i32) {
        self.prefs.quick_error.clear();
        let button = i == 1;
        let now = &self.data.config.settings.quick_record;
        let is_button = matches!(now, Some(QuickRecord::Button { .. }));
        self.prefs.button_mode = button;
        if button == is_button {
            return;
        }
        self.capture = None;
        if button && self.quick_suggestion().is_some() && now.is_none() {
            self.quick_use_suggestion(client);
        } else if now.is_some() {
            self.set_setting(client, "Clear the quick-record shortcut", |s| {
                s.quick_record = None;
            });
        }
    }

    /// Starts the update check in a thread (SPEC §6.3: on demand, or when the app starts).
    pub fn check_updates(&mut self) {
        let Some(url) = self.prefs.update_url.clone() else {
            return;
        };
        if self.prefs.update == UpdateState::Checking {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.prefs.update_rx = Some(rx);
        self.prefs.update = UpdateState::Checking;
        let spawned = std::thread::Builder::new()
            .name("update-check".into())
            .spawn(move || {
                let _ = tx.send(update::check_latest(&url));
            });
        if let Err(e) = spawned {
            self.prefs.update = UpdateState::Failed(e.to_string());
            self.prefs.update_rx = None;
        }
    }

    /// Takes the check's answer once it comes; returns whether something changed. A newer
    /// version found by the check at start says so in a toast.
    pub fn update_tick(&mut self) -> bool {
        if !self.prefs.start_check_done && !self.data.items.is_empty() {
            self.prefs.start_check_done = true;
            if self.data.config.settings.check_updates {
                self.check_updates();
            }
        }
        let Some(rx) = &self.prefs.update_rx else {
            return false;
        };
        let Ok(result) = rx.try_recv() else {
            return false;
        };
        self.prefs.update_rx = None;
        self.prefs.update = match result {
            Ok(r) if update::is_newer(&r.version, update::VERSION) => {
                if self.tab != 4 {
                    self.show_toast(
                        format!("Version {} is available: Settings → Updates", r.version),
                        "",
                    );
                    self.toast_focus = Some("settings".into());
                }
                UpdateState::Available(r)
            }
            Ok(_) => UpdateState::Latest,
            Err(e) => UpdateState::Failed(e),
        };
        true
    }

    pub fn render_prefs(&self, w: &MainWindow) {
        let s = &self.data.config.settings;
        // The window follows the theme in `settings.toml` when it changes (SPEC §6.5).
        if self.prefs.theme_seen.get() != s.theme {
            self.prefs.theme_seen.set(s.theme);
            w.global::<crate::Theme>().set_choice(theme_index(s.theme));
        }
        let quick = self.quick_label();
        w.set_quick_record(quick.clone().into());
        if self.tab != 4 {
            return;
        }
        let item = self.data.items.get("settings.toml");
        let broken = item.and_then(|i| i.problem.clone());
        let is_button = matches!(s.quick_record, Some(QuickRecord::Button { .. }))
            || (s.quick_record.is_none() && self.prefs.button_mode);
        let choices = self.quick_choices();
        let (note, unlock) = match &s.quick_record {
            Some(QuickRecord::Button { type_id, input }) => {
                self.quick_notes(type_id, &input.to_string())
            }
            _ => (String::new(), String::new()),
        };
        let suggestion = s
            .quick_record
            .is_none()
            .then(|| self.quick_suggestion())
            .flatten();
        let keys: Vec<SharedString> = match &s.quick_record {
            Some(QuickRecord::Keys(k)) => k
                .iter()
                .map(|c| crate::labels::code_label(*c).into())
                .collect(),
            _ => Vec::new(),
        };
        let capturing = self.capture.as_ref().is_some_and(|c| c.slot == "settings");
        let mods = self
            .capture
            .as_ref()
            .filter(|c| c.slot == "settings")
            .map_or_else(String::new, |c| {
                c.held()
                    .iter()
                    .map(|k| crate::labels::code_label(*k))
                    .collect::<Vec<_>>()
                    .join("+")
            });
        let kde = self
            .data
            .status
            .as_ref()
            .is_some_and(|st| st.screens.is_some());
        let (update_text, available, notes) = match &self.prefs.update {
            _ if self.prefs.update_url.is_none() => (
                "Updates aren’t set up in this build: it has no releases page.".to_owned(),
                String::new(),
                String::new(),
            ),
            UpdateState::Idle => (String::new(), String::new(), String::new()),
            UpdateState::Checking => ("Checking…".into(), String::new(), String::new()),
            UpdateState::Latest => (
                "You have the latest version.".into(),
                String::new(),
                String::new(),
            ),
            UpdateState::Failed(e) => (
                format!("The check failed: {e}."),
                String::new(),
                String::new(),
            ),
            UpdateState::Available(r) => (String::new(), r.version.clone(), r.notes.clone()),
        };
        w.set_prefs(PrefsState {
            backups: self.rows.get("prefs.backups", self.backup_rows()),
            backups_note: self.sharing.backups_error.clone().into(),
            read_only: broken.is_some(),
            broken: broken.clone().unwrap_or_default().into(),
            login: match self.prefs.login {
                Some(true) => 1,
                Some(false) => 0,
                None => -1,
            },
            tray: s.tray_icon,
            close_keeps: s.close_keeps_running,
            theme: theme_index(s.theme),
            quick_button: is_button,
            quick_keys: self.rows.get("prefs.quick-keys", keys),
            quick_capturing: capturing,
            quick_mods: mods.into(),
            quick_error: self.prefs.quick_error.clone().into(),
            quick_options: self.rows.get("prefs.quick-options", 
                choices
                    .iter()
                    .map(|c| SharedString::from(c.label.as_str()))
                    .collect::<Vec<_>>(),
            ),
            quick_current: if is_button { quick.into() } else { "".into() },
            quick_note: note.into(),
            quick_unlock: unlock.into(),
            quick_suggest: suggestion
                .as_ref()
                .map(|(_, _, t)| t.clone())
                .unwrap_or_default()
                .into(),
            quick_suggest_action: suggestion
                .as_ref()
                .and_then(|(t, id, _)| {
                    let def = self.data.definition(t)?;
                    let name = &def.inputs.iter().find(|i| &i.id == id)?.name;
                    Some(format!("Use {name}"))
                })
                .unwrap_or_default()
                .into(),
            rec_notify: s.notify_recording,
            rec_options: format!(
                "Quick record uses the recorder’s options from the Macros tab: mouse movement {}, cursor position on clicks {}.",
                on_off(s.record_mouse_movement),
                on_off(s.record_cursor_position && kde)
            )
            .into(),
            notify_profile: s.notify_profile_switch,
            notify_dpi: s.notify_dpi_change,
            show_all: s.show_all_devices,
            version: update::VERSION.into(),
            update_text: update_text.into(),
            update_available: available.into(),
            update_notes: notes.into(),
            can_check: self.prefs.update_url.is_some()
                && self.prefs.update != UpdateState::Checking,
            check_updates: s.check_updates,
            installed: self.install.installed().is_ok(),
            not_installed: self.install.installed().err().unwrap_or_default().into(),
            shortcuts: self.rows.get("prefs.shortcuts", 
                SHORTCUTS
                    .iter()
                    .map(|(k, _)| SharedString::from(*k))
                    .collect::<Vec<_>>(),
            ),
            shortcut_texts: self.rows.get("prefs.shortcut-texts", 
                SHORTCUTS
                    .iter()
                    .map(|(_, t)| SharedString::from(*t))
                    .collect::<Vec<_>>(),
            ),
        });
    }
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

pub fn theme_index(t: Theme) -> i32 {
    match t {
        Theme::System => 0,
        Theme::Light => 1,
        Theme::Dark => 2,
    }
}

fn theme_from(i: i32) -> Theme {
    match i {
        1 => Theme::Light,
        2 => Theme::Dark,
        _ => Theme::System,
    }
}

/// One call on the state, then render.
type Control = Box<dyn Fn(&mut App, &Client)>;

/// The Settings tab's controls, and the theme switch in the title bar.
pub fn wire(
    w: &MainWindow,
    app: std::rc::Rc<std::cell::RefCell<App>>,
    client: Client,
    redraw: std::rc::Rc<dyn Fn()>,
) {
    let on = |f: Control| {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        move || {
            f(&mut app.borrow_mut(), &client);
            redraw();
        }
    };
    w.on_st_toggle({
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        move |key| {
            {
                let mut a = app.borrow_mut();
                let s = a.data.config.settings.clone();
                match key.as_str() {
                    "login" => a.toggle_login(),
                    "tray" => a.set_setting(
                        &client,
                        if s.tray_icon {
                            "Hide the tray icon"
                        } else {
                            "Show the tray icon"
                        },
                        |x| x.tray_icon = !s.tray_icon,
                    ),
                    "close" => {
                        a.set_setting(&client, "Closing the window keeps remapping running", |x| {
                            x.close_keeps_running = !s.close_keeps_running
                        })
                    }
                    "rec-notify" => a.set_setting(&client, "Recording notifications", |x| {
                        x.notify_recording = !s.notify_recording
                    }),
                    "notify-profile" => a.set_setting(&client, "Notify on profile switch", |x| {
                        x.notify_profile_switch = !s.notify_profile_switch
                    }),
                    "notify-dpi" => a.set_setting(&client, "Notify on DPI change", |x| {
                        x.notify_dpi_change = !s.notify_dpi_change
                    }),
                    "show-all" => a.set_setting(
                        &client,
                        if s.show_all_devices {
                            "Hide the hidden devices"
                        } else {
                            "Show all devices"
                        },
                        |x| x.show_all_devices = !s.show_all_devices,
                    ),
                    "check-updates" => a.set_setting(&client, "Check for updates at start", |x| {
                        x.check_updates = !s.check_updates
                    }),
                    _ => {}
                }
            }
            redraw();
        }
    });
    w.on_set_theme({
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        let weak = w.as_weak();
        move |i| {
            // The window switches at once; the file follows.
            if let Some(w) = weak.upgrade() {
                w.global::<crate::Theme>().set_choice(i);
            }
            let t = theme_from(i);
            {
                let mut a = app.borrow_mut();
                if a.data.config.settings.theme != t {
                    let label = match t {
                        Theme::System => "Theme: System",
                        Theme::Light => "Theme: Light",
                        Theme::Dark => "Theme: Dark",
                    };
                    a.set_setting(&client, label, |s| s.theme = t);
                }
            }
            redraw();
        }
    });
    w.on_st_quick_mode({
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        move |i| {
            app.borrow_mut().quick_mode(&client, i);
            redraw();
        }
    });
    w.on_st_quick_capture(on(Box::new(|a, _| {
        a.prefs.quick_error.clear();
        a.capture = if a.capture.as_ref().is_some_and(|c| c.slot == "settings") {
            None
        } else {
            Some(crate::capture::Capture::new("settings", "quick-record"))
        };
    })));
    w.on_st_quick_pick({
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        move |label| {
            app.borrow_mut().quick_pick(&client, &label);
            redraw();
        }
    });
    w.on_st_quick_clear(on(Box::new(|a, c| {
        a.prefs.button_mode = false;
        a.prefs.quick_error.clear();
        a.capture = None;
        if a.data.config.settings.quick_record.is_some() {
            a.set_setting(c, "Clear the quick-record shortcut", |s| {
                s.quick_record = None
            });
        }
    })));
    w.on_st_quick_suggest(on(Box::new(|a, c| a.quick_use_suggestion(c))));
    w.on_st_check_now(on(Box::new(|a, _| a.check_updates())));
    // *Update…* (SPEC §6.3 Updates): the update dialog, then the update itself.
    w.on_st_update_now(on(Box::new(|a, _| {
        if let UpdateState::Available(r) = &a.prefs.update
            && a.install.installed().is_ok()
            && !a.install.busy()
        {
            a.install.screen = Some(crate::install::Screen::Update(r.clone()));
            a.dialog = Some(crate::app::Dialog::Install);
        }
    })));
    // *Uninstall…* (SPEC §6.3 Uninstall): the system parts' box is unchecked when another
    // account here runs the app.
    w.on_st_uninstall(on(Box::new(|a, _| {
        if a.install.installed().is_ok() && !a.install.busy() {
            a.install.screen = Some(crate::install::Screen::Uninstall {
                system: !ic_install::uninstall::other_account_runs_it(),
                config: false,
            });
            a.dialog = Some(crate::app::Dialog::Install);
        }
    })));
}
