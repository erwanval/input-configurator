//! The Macros tab (SPEC §5.1 Macros): the macro list and its multi-select, the open draft
//! ([`Draft`]), the GUI recorder, the back-to-button flow, leaving with unsaved changes and the
//! recovery file. What the window shows is built here from the [`App`]'s state.

use std::time::{Duration, Instant};

use ic_codes::Code;
use ic_ipc::Request;
use ic_model::delete::{ButtonPlace, ButtonUse};
use ic_model::macros::{DelayMode, Macro, ScreenLayout, Step, StepAction};
use ic_model::mapping::{Action, PadButton, WheelDirection};
use ic_model::millis::Millis;
use slint::SharedString;

use crate::app::{App, Dialog};
use crate::client::Client;
use crate::draft::{self, Draft};
use crate::labels::code_label;
use crate::recovery::{self, Recovery};
use crate::view;
use crate::{GutLine, KeyChoice, MacroPage, MacroRow, MainWindow, StepEdit, StepRow, TimeBlock};

/// The recovery file is written about this long after the last change (SPEC §5.1 Macros).
const RECOVERY_DELAY: Duration = Duration::from_secs(1);
/// *Read the cursor in 3 s*: the wait, and how often the position shows meanwhile.
const CURSOR_WAIT: Duration = Duration::from_secs(3);
const CURSOR_POLL: Duration = Duration::from_millis(200);
/// The preview shows each step at least this long, so a 0 ms step can still be seen.
const PREVIEW_MIN: Duration = Duration::from_millis(150);

const MOUSE_BUTTONS: [(&str, &str); 5] = [
    ("Left button", "BTN_LEFT"),
    ("Right button", "BTN_RIGHT"),
    ("Middle button", "BTN_MIDDLE"),
    ("Back button", "BTN_SIDE"),
    ("Forward button", "BTN_EXTRA"),
];

const PAD_BUTTONS: [(&str, &str); 17] = [
    ("A", "BTN_SOUTH"),
    ("B", "BTN_EAST"),
    ("X", "BTN_NORTH"),
    ("Y", "BTN_WEST"),
    ("LB", "BTN_TL"),
    ("RB", "BTN_TR"),
    ("LT", "ABS_Z"),
    ("RT", "ABS_RZ"),
    ("View", "BTN_SELECT"),
    ("Menu", "BTN_START"),
    ("Xbox", "BTN_MODE"),
    ("L3", "BTN_THUMBL"),
    ("R3", "BTN_THUMBR"),
    ("D-pad up", "ABS_HAT0Y-"),
    ("D-pad down", "ABS_HAT0Y+"),
    ("D-pad left", "ABS_HAT0X-"),
    ("D-pad right", "ABS_HAT0X+"),
];

/// Where *Save & go back* and *Cancel and go back* return (SPEC §5.1 Macros: From a button).
#[derive(Clone, Debug, PartialEq)]
pub struct Return {
    /// 0 the Devices tab (on `slot`), 2 the Presets tab (on `preset`).
    pub tab: i32,
    pub slot: Option<String>,
    pub preset: Option<(String, String)>,
    pub input: String,
    /// "Side 3 (Razer Naga Trinity)", for the banner.
    pub button: String,
    /// The macro is new: *Save & go back* also assigns it to the button.
    pub new: bool,
}

/// Where the user was going when "Unsaved changes" asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Leave {
    Tab(i32),
    Macro(String),
    /// *+ New*.
    New,
    /// Closing the window.
    Close,
    /// *Cancel and go back*.
    CancelReturn,
    /// A "Used by" chip: that button.
    User(ButtonUse),
}

/// A save sent, waiting for the service's answer.
#[derive(Clone, Debug)]
pub struct Saving {
    pub req: u64,
    /// The macro's id and what was saved.
    pub id: String,
    pub saved: Macro,
    pub label: String,
    /// Where "Unsaved changes" was going.
    pub then: Option<Leave>,
    /// A new macro's assignment waits for the shared-preset question.
    pub assign_later: Option<crate::app::SharedEdit>,
}

/// *Read the cursor in 3 s* (SPEC §5.1 Mouse in macros): the step it's for, when it reads, and
/// whether the final reading was asked.
#[derive(Clone, Debug)]
pub struct CursorRead {
    pub step: usize,
    pub until: Instant,
    pub done: bool,
}

#[derive(Debug, Default)]
pub struct MacroTab {
    /// The macro shown.
    pub current: Option<String>,
    pub draft: Option<Draft>,
    /// The version of the macro's file the draft started from; `None`: a new macro.
    pub base: Option<u64>,
    /// The list's multi-selection (SPEC §5.1 Profiles, Multi-select).
    pub picked: Vec<String>,
    anchor: Option<String>,
    /// Copied steps, also for pasting into another macro.
    pub clip: Vec<Step>,
    pub ret: Option<Return>,
    /// A GUI recording runs for this macro id.
    pub recording: Option<String>,
    /// The window focus last told to the service while recording.
    focus_sent: Option<bool>,
    /// The preview: the step shown and when it ends.
    pub preview: Option<(usize, Instant)>,
    pub name_error: String,
    pub key_query: String,
    recovery_due: Option<Instant>,
    recovery_on_disk: bool,
    /// The save waiting for its answer.
    pub saving: Option<Saving>,
    /// A macro just created (*+ New*, *Duplicate*): opened once its file arrives.
    pub pending_open: Option<String>,
    /// The restore offer was checked (once, after the first configuration).
    pub restore_checked: bool,
    /// *Read the cursor in 3 s* running for a step.
    pub cursor: Option<CursorRead>,
    /// Where the cursor is, read about 5 times a second while a position step is the one
    /// selected (KDE), so the user can aim (SPEC §5.1 Mouse in macros); a reading is on its way.
    pub live: Option<(i32, i32)>,
    live_asked: bool,
    live_next: Option<Instant>,
    /// Close the window once the save is sent (*Save* in "Unsaved changes" on closing).
    pub quit: bool,
}

fn mouse_name(c: Code) -> String {
    MOUSE_BUTTONS
        .iter()
        .find(|(_, n)| c.name() == Some(*n))
        .map_or_else(|| code_label(c), |(l, _)| l.to_lowercase())
}

fn pad_name(b: &PadButton) -> String {
    let s = b.to_string();
    PAD_BUTTONS
        .iter()
        .find(|(_, n)| *n == s)
        .map_or(s, |(l, _)| (*l).to_owned())
}

fn icon(a: &StepAction) -> &'static str {
    match a {
        StepAction::KeyDown(_) | StepAction::MouseDown(_) | StepAction::ControllerDown(_) => {
            "M12 5v14m-6-6 6 6 6-6"
        }
        StepAction::KeyUp(_) | StepAction::MouseUp(_) | StepAction::ControllerUp(_) => {
            "M12 19V5m-6 6 6-6 6 6"
        }
        StepAction::KeyTap { .. } => {
            "M4 6h16a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2zM6 10h.01M10 10h.01M14 10h.01M18 10h.01M7 14h10"
        }
        StepAction::Click { .. } => "M12 3a6 6 0 0 1 6 6v6a6 6 0 0 1-12 0V9a6 6 0 0 1 6-6zM12 7v4",
        StepAction::Wheel { .. } => "M12 3v18m-5-5 5 5 5-5M7 8l5-5 5 5",
        StepAction::Move { .. } => "M5 19 19 5m-9 0h9v9",
        StepAction::MoveTo { .. } => {
            "M4 12a8 8 0 1 0 16 0a8 8 0 1 0-16 0M9 12a3 3 0 1 0 6 0a3 3 0 1 0-6 0M12 1v4M12 19v4M1 12h4M19 12h4"
        }
        StepAction::ControllerPress { .. } => {
            "M7 7h10a5 5 0 0 1 4.8 6.4l-1 3.4a2.5 2.5 0 0 1-4.3.9L14.5 15h-5l-2 2.7a2.5 2.5 0 0 1-4.3-.9l-1-3.4A5 5 0 0 1 7 7zM8 10v3M6.5 11.5h3"
        }
        StepAction::Delay => "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 7v5l3 2",
    }
}

fn sign(n: i32) -> String {
    if n >= 0 {
        format!("+{n}")
    } else {
        format!("−{}", n.unsigned_abs())
    }
}

/// What a step does, in words, and its details (mockup v4 `stepText`).
pub fn step_text(a: &StepAction) -> (String, String) {
    match a {
        StepAction::KeyDown(c) => (format!("Press {}", code_label(*c)), String::new()),
        StepAction::KeyUp(c) => (format!("Release {}", code_label(*c)), String::new()),
        StepAction::KeyTap { key, hold_ms } => (
            format!("Tap {}", code_label(*key)),
            format!("held {hold_ms} ms"),
        ),
        StepAction::MouseDown(c) => (format!("Press {}", mouse_name(*c)), String::new()),
        StepAction::MouseUp(c) => (format!("Release {}", mouse_name(*c)), String::new()),
        StepAction::Click {
            button,
            hold_ms,
            position,
        } => (
            format!("Click {}", mouse_name(*button)),
            match position {
                Some((x, y)) => format!("held {hold_ms} ms · at {x}, {y}"),
                None => format!("held {hold_ms} ms"),
            },
        ),
        StepAction::ControllerDown(b) => {
            (format!("Hold controller {}", pad_name(b)), String::new())
        }
        StepAction::ControllerUp(b) => {
            (format!("Release controller {}", pad_name(b)), String::new())
        }
        StepAction::ControllerPress { button, hold_ms } => (
            format!("Press controller {}", pad_name(button)),
            format!("held {hold_ms} ms"),
        ),
        StepAction::Wheel { direction, notches } => (
            format!(
                "Wheel {} ×{notches}",
                if *direction == WheelDirection::Up {
                    "up"
                } else {
                    "down"
                }
            ),
            String::new(),
        ),
        StepAction::Move { dx, dy } => (
            format!("Move mouse by {}, {}", sign(*dx), sign(*dy)),
            "units".into(),
        ),
        StepAction::MoveTo { x, y } => (format!("Move cursor to {x}, {y}"), String::new()),
        StepAction::Delay => ("Wait".into(), String::new()),
    }
}

fn millis_parts(d: Millis) -> (bool, String, String) {
    match d {
        Millis::Fixed(v) => (false, v.to_string(), String::new()),
        Millis::Range(a, b) => (true, a.to_string(), b.to_string()),
    }
}

/// The layout the status describes ("3840×1080: 1920×1080 at 0,0 (100 %), …", the service's
/// `kwin::Layout::describe`), for the screen layout chip and the layout of a position typed by
/// hand (SPEC §5.2 Macros).
pub fn parse_layout(s: &str) -> Option<ScreenLayout> {
    let (size, rest) = s.split_once(": ")?;
    let (w, h) = size.split_once('×')?;
    let screens = rest
        .split(", ")
        .map(|p| {
            let (dim, rest) = p.split_once(" at ")?;
            let (sw, sh) = dim.split_once('×')?;
            let (pos, scale) = rest.split_once(" (")?;
            let (x, y) = pos.split_once(',')?;
            let scale: f64 = scale.trim_end_matches(" %)").trim().parse().ok()?;
            Some(ic_model::macros::Screen {
                x: x.trim().parse().ok()?,
                y: y.trim().parse().ok()?,
                width: sw.trim().parse().ok()?,
                height: sh.trim().parse().ok()?,
                scale: scale / 100.0,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(ScreenLayout {
        width: w.trim().parse().ok()?,
        height: h.trim().parse().ok()?,
        screens,
    })
}

/// "3840×1080: 2 screens of 1920×1080 at 100 %" (mockup v4 `layoutText`).
pub fn layout_text(l: &ScreenLayout) -> String {
    let n = l.screens.len();
    let same = l.screens.windows(2).all(|w| {
        w[0].width == w[1].width && w[0].height == w[1].height && w[0].scale == w[1].scale
    });
    let detail = match l.screens.first() {
        Some(s) if same => format!(
            "{n} screen{} of {}×{} at {} %",
            if n == 1 { "" } else { "s" },
            s.width,
            s.height,
            (s.scale * 100.0).round()
        ),
        _ => l
            .screens
            .iter()
            .map(|s| {
                format!(
                    "{}×{} at {} %",
                    s.width,
                    s.height,
                    (s.scale * 100.0).round()
                )
            })
            .collect::<Vec<_>>()
            .join(", "),
    };
    format!("{}×{}: {detail}", l.width, l.height)
}

/// Whether a step's position is outside the layout's screens.
fn offscreen(a: &StepAction, now: Option<&ScreenLayout>) -> bool {
    let pos = match a {
        StepAction::MoveTo { x, y } => (*x, *y),
        StepAction::Click {
            position: Some(p), ..
        } => *p,
        _ => return false,
    };
    let Some(l) = now else {
        return false;
    };
    !l.screens.iter().any(|s| {
        pos.0 >= s.x
            && pos.1 >= s.y
            && i64::from(pos.0) < i64::from(s.x) + i64::from(s.width)
            && i64::from(pos.1) < i64::from(s.y) + i64::from(s.height)
    })
}

/// The steps a recording sent back, as a macro file's text (ADR 0015).
fn recorded_steps(toml: &str) -> Vec<Step> {
    Macro::parse(toml).map(|p| p.item.steps).unwrap_or_default()
}

impl App {
    /// Every macro file, readable or not, by name (A–Z, ignoring case).
    pub fn macro_ids(&self) -> Vec<String> {
        let mut ids: Vec<(String, String)> = self
            .data
            .items
            .keys()
            .filter_map(|p| p.strip_prefix("macros/")?.strip_suffix(".toml"))
            .map(|id| (self.macro_name(id).to_lowercase(), id.to_owned()))
            .collect();
        ids.sort();
        ids.into_iter().map(|(_, id)| id).collect()
    }

    pub fn macro_name(&self, id: &str) -> String {
        if let Some(d) = self.mac.draft.as_ref().filter(|d| d.id == id) {
            return d.current.name.clone();
        }
        self.data
            .config
            .macros
            .get(id)
            .map_or_else(|| id.to_owned(), |m| m.name.clone())
    }

    fn macro_version(&self, id: &str) -> Option<u64> {
        self.data
            .items
            .get(&ic_model::ids::ItemPath::Macro { id: id.to_owned() }.path())
            .map(|i| i.version)
    }

    /// Opens a macro's draft from the saved macro (SPEC §5.1 Macros). A broken macro has none:
    /// its page shows *Reset*.
    pub fn open_macro(&mut self, id: &str) {
        let saved = self.data.config.macros.get(id).map(|m| (**m).clone());
        self.mac.base = self.macro_version(id);
        self.mac.draft = saved.map(|m| Draft::open(id, Some(m), ""));
        self.mac.current = Some(id.to_owned());
        self.mac.name_error.clear();
        self.mac.preview = None;
        self.mac.key_query.clear();
        self.drop_recovery();
    }

    /// The draft has unsaved changes.
    pub fn macro_dirty(&self) -> bool {
        self.mac.draft.as_ref().is_some_and(Draft::dirty)
    }

    /// Keeps the tab showing a macro, and the draft in step with the files: a draft without
    /// unsaved changes follows its file (an undo of its save, a hand edit), and goes when the
    /// file does. A draft with unsaved changes stays as it is: its *Save* finds out.
    pub fn sync_macros(&mut self) {
        let ids = self.macro_ids();
        self.mac.picked.retain(|p| ids.contains(p));
        if let Some(id) = self.mac.pending_open.clone()
            && ids.contains(&id)
            && !self.macro_dirty()
            && self.mac.ret.is_none()
        {
            self.mac.pending_open = None;
            self.open_macro(&id);
            return;
        }
        let new_draft = self.mac.draft.as_ref().is_some_and(|d| d.saved.is_none());
        if let Some(id) = self.mac.current.clone()
            && !new_draft
            && !self.macro_dirty()
        {
            let saved = self.data.config.macros.get(&id).map(|m| (**m).clone());
            let same = self.mac.draft.as_ref().map(|d| d.saved.clone()) == Some(saved.clone());
            if !ids.contains(&id) {
                self.mac.current = None;
                self.mac.draft = None;
            } else if !same || self.mac.base != self.macro_version(&id) {
                let sel = self.mac.draft.as_ref().map(|d| d.sel.clone());
                self.open_macro(&id);
                if let (Some(d), Some(sel)) = (self.mac.draft.as_mut(), sel) {
                    d.sel = sel
                        .into_iter()
                        .filter(|&i| i < d.current.steps.len())
                        .collect();
                }
            }
        }
        if self.mac.current.is_none()
            && let Some(first) = ids.first()
        {
            self.open_macro(&first.clone());
        }
    }

    /// The buttons that use a macro, with their labels.
    pub fn macro_users(&self, id: &str) -> Vec<(String, ButtonUse)> {
        ic_model::delete::macro_uses(&self.data.config, id)
            .into_iter()
            .map(|u| (self.use_label(&u), u))
            .collect()
    }

    /// Goes somewhere else, after asking when the draft has unsaved changes.
    pub fn leave_macro(&mut self, client: &Client, to: Leave) {
        if self.macro_dirty() {
            self.dialog = Some(Dialog::Leave(to));
            return;
        }
        self.go(client, to);
    }

    /// Goes there now; the draft's unsaved changes, if any, are dropped.
    pub fn go(&mut self, client: &Client, to: Leave) {
        self.drop_recording(client);
        self.mac.preview = None;
        match to {
            Leave::Tab(t) => {
                // Back on the tab, the macro opens from its file again.
                if let Some(id) = self.mac.current.clone() {
                    if self.mac.draft.as_ref().is_some_and(|d| d.saved.is_none()) {
                        self.mac.current = None;
                        self.mac.draft = None;
                    } else {
                        self.open_macro(&id);
                    }
                }
                self.mac.ret = None;
                self.tab = t;
                self.drop_recovery();
                if t == 4 {
                    self.prefs_opened();
                }
            }
            Leave::Macro(id) => {
                self.mac.ret = None;
                self.open_macro(&id);
            }
            Leave::New => {
                self.mac.ret = None;
                self.mac.draft = None;
                let edit = crate::app::new_id().and_then(|id| {
                    self.mac.pending_open = Some(id.clone());
                    crate::edit::new_macro(&self.data, &id)
                });
                match edit {
                    Ok(e) => self.send_edit(client, e, "Macros"),
                    Err(e) => self.show_toast(e, ""),
                }
            }
            Leave::Close => self.mac.quit = true,
            Leave::CancelReturn => {
                self.back_to_button();
                self.drop_recovery();
            }
            Leave::User(u) => {
                self.mac.ret = None;
                self.drop_recovery();
                self.show_button(&u);
            }
        }
    }

    /// Shows a button that uses a macro: on the Devices tab when the active profile uses its
    /// preset (or it's a Global button), else on the Presets tab.
    fn show_button(&mut self, u: &ButtonUse) {
        let input = u.input.to_string();
        let slots = view::slots(&self.data);
        match &u.place {
            ButtonPlace::GlobalButton(slot) => {
                self.current = Some(format!("{}/{}", slot.type_id, slot.slot));
                self.tab = 0;
            }
            ButtonPlace::Preset { type_id, id } => {
                match slots
                    .iter()
                    .find(|s| s.slot.type_id == *type_id && s.preset_id == *id)
                {
                    Some(s) => {
                        self.current = Some(s.key());
                        self.tab = 0;
                    }
                    None => {
                        self.preset_sel = Some((type_id.clone(), id.clone()));
                        self.tab = 2;
                    }
                }
            }
        }
        self.selected = Some(input);
    }

    fn back_to_button(&mut self) {
        let Some(r) = self.mac.ret.take() else {
            return;
        };
        if self.mac.draft.as_ref().is_some_and(|d| d.saved.is_none()) {
            self.mac.draft = None;
            self.mac.current = None;
        }
        self.tab = r.tab;
        if let Some(s) = r.slot {
            self.current = Some(s);
        }
        if let Some(p) = r.preset {
            self.preset_sel = Some(p);
        }
        self.selected = Some(r.input);
    }

    /// *Edit ↗* or *Record a new macro for this button* in the button editor (SPEC §5.1
    /// Macros): the Macros tab with the back-to-button banner. A new macro has no file until
    /// *Save & go back*, which creates and assigns it in one step; recording starts at once.
    pub fn macro_from_button(&mut self, client: &Client, edit: Option<String>) {
        let Some((slot, input)) = self.target() else {
            return;
        };
        let button = format!(
            "{} ({})",
            view::input_name(slot.definition, &input),
            slot.name
        );
        let ret = Return {
            tab: self.tab,
            slot: (self.tab == 0).then(|| slot.key()),
            preset: (self.tab == 2).then(|| self.preset_sel.clone()).flatten(),
            input,
            button,
            new: edit.is_none(),
        };
        match edit {
            Some(id) => self.open_macro(&id),
            None => {
                let Ok(id) = crate::app::new_id() else {
                    return;
                };
                let taken = |n: &str| {
                    self.data
                        .config
                        .macros
                        .values()
                        .any(|m| ic_model::names::same_name(&m.name, n))
                };
                let name = ic_model::names::generate("New macro", None, taken);
                self.mac.draft = Some(Draft::open(&id, None, &name));
                self.mac.base = None;
                self.mac.current = Some(id);
                self.mac.name_error.clear();
            }
        }
        self.mac.ret = Some(ret);
        self.tab = 1;
        if edit_is_new(&self.mac) {
            self.record(client);
        }
    }

    /// One change to the draft (its own history, SPEC §5.1 Macros); the recovery file follows.
    pub fn macro_change(&mut self, f: impl FnOnce(&mut Draft) -> bool) -> bool {
        let Some(d) = self.mac.draft.as_mut() else {
            return false;
        };
        let changed = f(d);
        if changed {
            self.mac.preview = None;
            self.mac.name_error.clear();
            self.mac.recovery_due = Some(Instant::now() + RECOVERY_DELAY);
        }
        changed
    }

    /// Brings the recovery file up to date with the draft now: written while it has unsaved
    /// changes, removed otherwise.
    pub fn write_recovery(&mut self) {
        self.mac.recovery_due = None;
        match self.mac.draft.as_ref().filter(|d| d.dirty()) {
            Some(d) => {
                let r = Recovery {
                    id: d.id.clone(),
                    base: self.mac.base,
                    written: recovery::now(),
                    draft: d.current.clone(),
                };
                if recovery::write(&r).is_ok() {
                    self.mac.recovery_on_disk = true;
                }
            }
            None => self.drop_recovery(),
        }
    }

    /// The tray's *Quit* (SPEC §7.10): the window closes without asking; unsaved macro changes
    /// stay in the recovery file, which the next start offers to restore (SPEC §5.1 Macros).
    pub fn quit_from_tray(&mut self) {
        if self.macro_dirty() {
            self.write_recovery();
        }
    }

    pub fn drop_recovery(&mut self) {
        self.mac.recovery_due = None;
        if self.mac.recovery_on_disk {
            recovery::remove();
            self.mac.recovery_on_disk = false;
        }
    }

    /// *Save* (or *Save & go back*): the draft as one batch, plus the assignment of a new macro
    /// to its button when no shared-preset question comes first. Once the service has written
    /// it, the tab goes back to the button, or on to `then`.
    pub fn save_macro(&mut self, client: &Client, then: Option<Leave>) {
        let Some(d) = self.mac.draft.clone() else {
            return;
        };
        if self.mac.saving.is_some() {
            return;
        }
        self.drop_recording(client);
        let mut m = d.current.clone();
        m.name = m.name.trim().to_owned();
        if m.screen_layout.is_none() && m.has_absolute_positions() {
            m.screen_layout = self.screens_now();
        }
        let label = if d.saved.is_none() {
            format!("New macro “{}”", m.name)
        } else {
            format!("Save macro “{}”", m.name)
        };
        let mut edit = match crate::edit::save_macro(&self.data, &d.id, &m, self.mac.base, label) {
            Ok(e) => e,
            Err(e) => {
                self.mac.name_error = e.clone();
                self.show_toast(e, "");
                return;
            }
        };
        let mut assign_later = None;
        if let Some(r) = self.mac.ret.clone().filter(|r| r.new) {
            let slot = match (&r.slot, &r.preset) {
                (Some(s), _) => self.slot_by_key(s),
                (None, Some((t, p))) => Some(view::preset_slot(&self.data, t, p)),
                _ => None,
            };
            if let Some(slot) = slot {
                let (old, src) = view::mapping_for(&self.data.config, &slot, &r.input);
                let mapping = ic_model::mapping::Mapping {
                    action: Action::Macro(d.id.clone()),
                    // A macro has no plain toggle (SPEC §5.1 Behaviours).
                    behaviour: match old.behaviour {
                        ic_model::mapping::Behaviour::Toggle => {
                            ic_model::mapping::Behaviour::ToggleTurbo
                        }
                        b => b,
                    },
                    ..old
                };
                let global = src == view::Source::Global;
                let label = format!(
                    "{} → ▶ {}",
                    view::input_name(slot.definition, &r.input),
                    m.name
                );
                match (!global)
                    .then(|| self.shared_edit(&slot, &r.input, &mapping, &label))
                    .flatten()
                {
                    Some(shared) => assign_later = Some(shared),
                    None => {
                        match crate::edit::set_mapping(
                            &self.data, &slot, &r.input, mapping, global, label,
                        ) {
                            Ok(e) => {
                                edit.label = format!("New macro “{}” for {}", m.name, r.button);
                                edit.focus = e.focus;
                                edit.changes.extend(e.changes);
                            }
                            Err(e) => self.show_toast(e, ""),
                        }
                    }
                }
            }
        }
        let label = edit.label.clone();
        let Some(req) = self.send_edit_id(client, edit) else {
            self.show_toast("The service isn't running: nothing was saved".into(), "");
            return;
        };
        if let Some(dr) = self.mac.draft.as_mut() {
            dr.current = m.clone();
        }
        self.mac.saving = Some(Saving {
            req,
            id: d.id.clone(),
            saved: m,
            label,
            then,
            assign_later,
        });
    }

    /// The service answered a save: the draft starts again from the new version, and the tab
    /// goes where the save was taking it. Refused (the file changed meanwhile, or can't be
    /// written), the draft keeps its changes and asks what to do.
    pub fn macro_saved(
        &mut self,
        client: &Client,
        req: u64,
        result: Result<&[(String, Option<u64>)], &str>,
    ) {
        if self.mac.saving.as_ref().is_none_or(|s| s.req != req) {
            return;
        }
        let Some(s) = self.mac.saving.take() else {
            return;
        };
        let open = self.mac.draft.as_ref().is_some_and(|d| d.id == s.id);
        let path = ic_model::ids::ItemPath::Macro { id: s.id.clone() }.path();
        match result {
            Ok(versions) => {
                if open {
                    if let Some((_, v)) = versions.iter().find(|(p, _)| *p == path) {
                        self.mac.base = *v;
                    }
                    if let Some(d) = self.mac.draft.as_mut() {
                        d.saved_as(s.saved);
                    }
                    if !self.macro_dirty() {
                        self.drop_recovery();
                    }
                }
                self.show_toast(format!("{} · Macros", s.label), "Undo");
                if self.mac.ret.is_some() {
                    self.back_to_button();
                    if let Some(shared) = s.assign_later {
                        self.dialog = Some(Dialog::Shared(shared));
                    }
                } else if let Some(to) = s.then {
                    self.go(client, to);
                }
            }
            Err(why) if open => {
                if let Some(d) = self.mac.draft.as_mut() {
                    d.saved = self.data.config.macros.get(&d.id).map(|m| (**m).clone());
                }
                self.mac.recovery_due = Some(Instant::now());
                self.dialog = Some(Dialog::MacroChanged(why.to_owned()));
            }
            Err(why) => self.show_toast(format!("Couldn't save “{}”: {why}", s.saved.name), ""),
        }
    }

    /// *Replace* (true) or *Keep both* after a refused save, or for a restored draft whose macro
    /// changed meanwhile.
    pub fn resolve_changed(&mut self, replace: bool) {
        let Some(d) = self.mac.draft.as_mut() else {
            return;
        };
        if replace {
            self.mac.base = self
                .data
                .items
                .get(&ic_model::ids::ItemPath::Macro { id: d.id.clone() }.path())
                .map(|i| i.version);
            d.saved = self.data.config.macros.get(&d.id).map(|m| (**m).clone());
        } else if let Ok(id) = crate::app::new_id() {
            let taken = |n: &str| {
                self.data
                    .config
                    .macros
                    .values()
                    .any(|m| ic_model::names::same_name(&m.name, n))
            };
            let name = ic_model::names::generate(&d.current.name, Some("recovered"), taken);
            d.id = id.clone();
            d.saved = None;
            d.current.name = name;
            self.mac.base = None;
            self.mac.current = Some(id);
        }
        self.mac.recovery_due = Some(Instant::now());
    }

    /// The screen layout now, from the status (KDE only).
    pub fn screens_now(&self) -> Option<ScreenLayout> {
        self.data
            .status
            .as_ref()
            .and_then(|s| s.screens.as_deref())
            .and_then(parse_layout)
    }

    fn recording_blocked(&self) -> Option<&'static str> {
        let status = self.data.status.as_ref();
        if status.is_some_and(|s| s.paused.is_some()) {
            Some("Remapping is paused")
        } else if status.is_some_and(|s| s.recording.as_deref() == Some("quick")) {
            Some("A quick recording is running (tray or shortcut)")
        } else if !matches!(self.problem, Some(None)) {
            Some("The service isn't running")
        } else {
            None
        }
    }

    /// A recording runs, the GUI's or a quick one: the recorder options are locked (SPEC §5.1
    /// Macros: Recorder).
    fn recording_running(&self) -> bool {
        self.mac.recording.is_some()
            || self
                .data
                .status
                .as_ref()
                .is_some_and(|s| s.recording.is_some())
    }

    /// *Record* / *Stop* (SPEC §5.1 Macros: Recorder).
    pub fn record(&mut self, client: &Client) {
        if self.mac.recording.is_some() {
            self.stop_recording(client);
            return;
        }
        if let Some(why) = self.recording_blocked() {
            self.show_toast(why.into(), "");
            return;
        }
        let Some(id) = self.mac.draft.as_ref().map(|d| d.id.clone()) else {
            return;
        };
        if self.ask_tracked(client, Request::StartRecording, crate::app::Pending::Record) {
            self.mac.recording = Some(id);
            // The click on Record came from this window: it has the focus.
            self.mac.focus_sent = Some(true);
            client.send(Request::RecordFocus { focused: true });
        }
    }

    /// Stops a recording whose draft goes away (leaving the macro, *Discard*, *Save*): its
    /// steps are dropped, as the mockup does when going back to the button.
    pub fn drop_recording(&mut self, client: &Client) {
        if self.mac.recording.is_some() {
            self.stop_recording(client);
            self.mac.recording = None;
        }
    }

    pub fn stop_recording(&mut self, client: &Client) {
        if self.mac.recording.is_some() {
            client.send(Request::StopRecording);
            self.mac.focus_sent = None;
        }
    }

    /// The recorder refused to start.
    pub fn recording_refused(&mut self, why: String) {
        self.mac.recording = None;
        self.mac.focus_sent = None;
        self.show_toast(format!("Can't record: {why}"), "");
    }

    /// A recording's steps arrived (Stop, or the recording ended by itself): into the draft it
    /// was for, after the selected step or at the end, as one change.
    pub fn recorded(&mut self, toml: &str, why: Option<String>) {
        let for_id = self.mac.recording.take();
        self.mac.focus_sent = None;
        let steps = recorded_steps(toml);
        let open = self
            .mac
            .draft
            .as_ref()
            .is_some_and(|d| Some(&d.id) == for_id.as_ref());
        let n = steps.len();
        let layout = self.screens_now();
        if open && n > 0 {
            self.macro_change(|d| {
                let positions = steps.iter().any(|s| {
                    matches!(
                        s.action,
                        StepAction::MoveTo { .. }
                            | StepAction::Click {
                                position: Some(_),
                                ..
                            }
                    )
                });
                let mut changed = d.insert(steps);
                if positions && d.current.screen_layout.is_none() && layout.is_some() {
                    d.current.screen_layout = layout;
                    changed = true;
                }
                changed
            });
        }
        let what = if n == 0 {
            "Nothing was recorded".to_owned()
        } else if open {
            format!(
                "Recorded {n} step{}: Save to keep them",
                if n == 1 { "" } else { "s" }
            )
        } else {
            "Recording stopped: its steps were dropped, the macro isn't open".to_owned()
        };
        match why {
            Some(w) => self.show_toast(format!("Recording stopped ({w}). {what}"), ""),
            None => self.show_toast(what, ""),
        }
    }

    /// Every 30 ms: the preview, the recovery file, and the window focus while recording.
    /// Returns whether to render again.
    pub fn macro_tick(&mut self, client: &Client, focused: bool) -> bool {
        let now = Instant::now();
        let mut changed = false;
        if let Some((i, until)) = self.mac.preview
            && now >= until
        {
            changed = true;
            self.mac.preview = self.mac.draft.as_ref().and_then(|d| {
                let next = i + 1;
                let s = d.current.steps.get(next)?;
                let ms = draft::duration(&d.current, s);
                Some((
                    next,
                    now + PREVIEW_MIN.max(Duration::from_millis(ms.into())),
                ))
            });
        }
        if self.mac.recovery_due.is_some_and(|t| now >= t) {
            self.write_recovery();
        }
        let position_step = self.tab == 1
            && self.screens_now().is_some()
            && self.mac.draft.as_ref().is_some_and(|d| match d.sel[..] {
                [i] => matches!(
                    d.current.steps.get(i).map(|s| &s.action),
                    Some(StepAction::MoveTo { .. } | StepAction::Click { .. })
                ),
                _ => false,
            });
        if !position_step {
            if self.mac.live.take().is_some() {
                changed = true;
            }
            self.mac.live_next = None;
        } else if !self.mac.live_asked
            && self.mac.live_next.is_none_or(|t| now >= t)
            && self.ask_tracked(client, Request::Cursor, crate::app::Pending::CursorLive)
        {
            self.mac.live_asked = true;
            self.mac.live_next = Some(now + CURSOR_POLL);
        }
        if let Some(c) = self.mac.cursor.clone() {
            let same_step = self.mac.draft.as_ref().is_some_and(|d| d.sel == [c.step]);
            if !same_step {
                self.mac.cursor = None;
                changed = true;
            } else if now >= c.until && !c.done {
                if self.ask_tracked(client, Request::Cursor, crate::app::Pending::CursorFinal) {
                    if let Some(r) = self.mac.cursor.as_mut() {
                        r.done = true;
                    }
                } else {
                    self.mac.cursor = None;
                    self.show_toast(
                        "The service isn't running: the cursor can't be read".into(),
                        "",
                    );
                }
                changed = true;
            } else if !c.done {
                // The countdown's seconds.
                changed = true;
            }
        }
        if self.mac.recording.is_some() && self.mac.focus_sent != Some(focused) {
            self.mac.focus_sent = Some(focused);
            client.send(Request::RecordFocus { focused });
        }
        changed
    }

    /// *Read the cursor in 3 s*, or its Cancel.
    pub fn read_cursor(&mut self) {
        if self.mac.cursor.take().is_some() {
            return;
        }
        let Some([step]) = self
            .mac
            .draft
            .as_ref()
            .map(|d| d.sel.clone())
            .and_then(|s| <[usize; 1]>::try_from(s).ok())
        else {
            return;
        };
        let now = Instant::now();
        self.mac.cursor = Some(CursorRead {
            step,
            until: now + CURSOR_WAIT,
            done: false,
        });
    }

    /// A cursor reading arrived: during the countdown it only shows; at its end it becomes the
    /// step's position (a *Move cursor to* step's, or a click's).
    pub fn cursor_read(&mut self, last: bool, pos: Option<(i32, i32)>, error: Option<String>) {
        if !last {
            self.mac.live_asked = false;
            if self.mac.live_next.is_some() {
                self.mac.live = pos;
            }
            return;
        }
        let Some(c) = self.mac.cursor.as_ref() else {
            return;
        };
        let step = c.step;
        self.mac.cursor = None;
        let Some((x, y)) = pos else {
            self.show_toast(
                format!("Can't read the cursor: {}", error.unwrap_or_default()),
                "",
            );
            return;
        };
        let layout = self.screens_now();
        self.macro_change(|d| {
            let Some(s) = d.current.steps.get(step) else {
                return false;
            };
            let a = match s.action.clone() {
                StepAction::MoveTo { .. } => StepAction::MoveTo { x, y },
                StepAction::Click {
                    button, hold_ms, ..
                } => StepAction::Click {
                    button,
                    hold_ms,
                    position: Some((x, y)),
                },
                _ => return false,
            };
            let mut changed = d.set_action(step, a);
            if d.current.screen_layout.is_none() && layout.is_some() {
                d.current.screen_layout = layout;
                changed = true;
            }
            changed
        });
        self.show_toast(format!("Position read: {x}, {y}"), "");
    }

    /// Once, after the first configuration: a recovery file left by a GUI that closed without
    /// asking offers its draft (SPEC §5.1 Macros).
    pub fn check_recovery(&mut self) {
        if self.mac.restore_checked {
            return;
        }
        self.mac.restore_checked = true;
        let Some(r) = recovery::read() else {
            return;
        };
        // Nothing to restore when it's what the file has now.
        let saved = self.data.config.macros.get(&r.id);
        if saved.is_some_and(|m| **m == r.draft) {
            recovery::remove();
            return;
        }
        self.dialog = Some(Dialog::RestoreDraft(Box::new(r)));
    }

    /// The restore dialog's answer: `None` discards, `Some(true)` restores (replacing the macro
    /// if it changed), `Some(false)` keeps both.
    pub fn restore_draft(&mut self, r: Recovery, answer: Option<bool>) {
        let Some(replace) = answer else {
            recovery::remove();
            self.show_toast("Draft discarded".into(), "");
            return;
        };
        let now = self.macro_version(&r.id);
        let exists = self
            .data
            .items
            .contains_key(&ic_model::ids::ItemPath::Macro { id: r.id.clone() }.path());
        let saved = self.data.config.macros.get(&r.id).map(|m| (**m).clone());
        let mut d = Draft::open(&r.id, saved.clone(), &r.draft.name);
        d.current = r.draft.clone();
        self.mac.draft = Some(d);
        self.mac.current = Some(r.id.clone());
        self.mac.base = if r.base.is_some() { now } else { None };
        self.mac.recovery_on_disk = true;
        self.mac.ret = None;
        self.tab = 1;
        if r.base.is_some() && !exists {
            // Deleted meanwhile: it comes back as a new macro (SPEC §5.1 Macros).
            self.resolve_changed(false);
        } else if r.base.is_some() && now != r.base && !replace {
            self.resolve_changed(false);
        }
    }

    /// The list's click (SPEC §5.1 Profiles, Multi-select): alone it opens the macro; Ctrl adds
    /// or removes one; Shift the range from the last clicked; Ctrl+Shift adds that range.
    pub fn macro_click(&mut self, client: &Client, id: &str, ctrl: bool, shift: bool) {
        let order = self.macro_ids();
        let current = self.mac.current.clone();
        let id = id.to_owned();
        if crate::bulk::pick(
            &mut self.mac.picked,
            &mut self.mac.anchor,
            &order,
            current.as_ref(),
            &id,
            ctrl,
            shift,
        ) {
            return;
        }
        if current.as_ref() != Some(&id) {
            self.leave_macro(client, Leave::Macro(id));
        }
    }

    /// Ctrl and Alt shortcuts of the macro editor (SPEC §5.1 Macros, §5.2 Undo and redo: Ctrl+Z
    /// acts on the draft's own history here). Returns whether it was one.
    pub fn macro_key(&mut self, client: &Client, text: &str, ctrl: bool, shift: bool) -> bool {
        let key = text.to_lowercase();
        let blocked = |a: &mut App, r: Result<bool, &'static str>| {
            if let Err(e) = r {
                a.show_toast(e.into(), "");
            }
        };
        match (key.as_str(), ctrl, shift) {
            ("delete", _, _) => {
                self.macro_change(Draft::delete);
            }
            ("up" | "down", _, _) => {
                let mut r = Ok(false);
                self.macro_change(|d| {
                    r = d.move_by(key == "up");
                    matches!(r, Ok(true))
                });
                blocked(self, r);
            }
            ("a", true, false) => {
                if let Some(d) = self.mac.draft.as_mut() {
                    d.select_all();
                }
            }
            ("z", true, false) => {
                self.macro_change(Draft::undo);
            }
            ("z", true, true) | ("y", true, false) => {
                self.macro_change(Draft::redo);
            }
            ("c", true, false) => self.macro_copy(false),
            ("x", true, false) => self.macro_copy(true),
            ("v", true, false) => self.macro_paste(),
            ("d", true, false) => {
                self.macro_change(Draft::duplicate);
            }
            ("s", true, false) => self.save_macro(client, None),
            _ => return false,
        }
        true
    }

    pub fn macro_copy(&mut self, cut: bool) {
        let Some(d) = self.mac.draft.as_ref() else {
            return;
        };
        let clip = d.copy();
        if clip.is_empty() {
            return;
        }
        let n = clip.len();
        self.mac.clip = clip;
        if cut {
            self.macro_change(Draft::delete);
        } else {
            self.show_toast(
                format!("Copied {n} step{}", if n == 1 { "" } else { "s" }),
                "",
            );
        }
    }

    pub fn macro_paste(&mut self) {
        let clip = self.mac.clip.clone();
        self.macro_change(|d| d.insert(clip));
    }

    /// A field of the selected step's inline editor, or of the multi-selection.
    pub fn macro_field(&mut self, field: &str, value: &str) {
        let num = |v: &str| v.trim().parse::<i64>().ok();
        let Some(d) = self.mac.draft.as_ref() else {
            return;
        };
        if field == "multi-hold" {
            if let Some(v) = num(value) {
                let sel = d.sel.clone();
                self.macro_change(|d| d.set_hold(&sel, v.clamp(1, 10_000) as u32));
            }
            return;
        }
        let [i] = d.sel[..] else {
            return;
        };
        let Some(step) = d.current.steps.get(i) else {
            return;
        };
        let mut a = step.action.clone();
        let clamp = |v: i64| v.clamp(-100_000, 100_000) as i32;
        match (&mut a, field) {
            (
                StepAction::MouseDown(c)
                | StepAction::MouseUp(c)
                | StepAction::Click { button: c, .. },
                "button",
            ) => {
                if let Some((_, n)) = MOUSE_BUTTONS.iter().find(|(l, _)| *l == value)
                    && let Some(code) = Code::from_name(n)
                {
                    *c = code;
                }
            }
            (
                StepAction::ControllerDown(b)
                | StepAction::ControllerUp(b)
                | StepAction::ControllerPress { button: b, .. },
                "button",
            ) => {
                if let Some((_, n)) = PAD_BUTTONS.iter().find(|(l, _)| *l == value)
                    && let Some(p) = PadButton::parse(n)
                {
                    *b = p;
                }
            }
            (_, "hold") => {
                if let Some(v) = num(value) {
                    let sel = vec![i];
                    self.macro_change(|d| d.set_hold(&sel, v.clamp(1, 10_000) as u32));
                }
                return;
            }
            (StepAction::Click { position, .. }, "pos") => {
                let p: Vec<i64> = value.split(',').filter_map(&num).collect();
                *position = match p[..] {
                    [x, y] => Some((clamp(x), clamp(y))),
                    _ if value.trim().is_empty() => None,
                    _ => return,
                };
            }
            (StepAction::Wheel { direction, .. }, "dir") => {
                *direction = if value == "Up" {
                    WheelDirection::Up
                } else {
                    WheelDirection::Down
                };
            }
            (StepAction::Wheel { notches, .. }, "notches") => {
                if let Some(v) = num(value) {
                    *notches = v.clamp(1, 100) as u32;
                }
            }
            (StepAction::Move { dx, .. }, "x") | (StepAction::MoveTo { x: dx, .. }, "x") => {
                if let Some(v) = num(value) {
                    *dx = clamp(v);
                }
            }
            (StepAction::Move { dy, .. }, "y") | (StepAction::MoveTo { y: dy, .. }, "y") => {
                if let Some(v) = num(value) {
                    *dy = clamp(v);
                }
            }
            _ => return,
        }
        let layout = self.screens_now();
        self.macro_change(|d| {
            let mut changed = d.set_action(i, a);
            if d.current.has_absolute_positions()
                && d.current.screen_layout.is_none()
                && layout.is_some()
            {
                d.current.screen_layout = layout;
                changed = true;
            }
            changed
        });
    }

    /// A key picked for the selected step (captured or from the search).
    pub fn macro_step_key(&mut self, code: Code) {
        let Some(d) = self.mac.draft.as_ref() else {
            return;
        };
        let [i] = d.sel[..] else {
            return;
        };
        let a = match d.current.steps.get(i).map(|s| s.action.clone()) {
            Some(StepAction::KeyDown(_)) => StepAction::KeyDown(code),
            Some(StepAction::KeyUp(_)) => StepAction::KeyUp(code),
            Some(StepAction::KeyTap { hold_ms, .. }) => StepAction::KeyTap { key: code, hold_ms },
            _ => return,
        };
        self.mac.key_query.clear();
        self.macro_change(|d| d.set_action(i, a));
    }

    /// The Macros tab's models.
    pub fn render_macros(&self, w: &MainWindow) {
        let ids = self.macro_ids();
        let mut rows: Vec<MacroRow> = Vec::new();
        if let Some(d) = self.mac.draft.as_ref().filter(|d| d.saved.is_none()) {
            rows.push(MacroRow {
                id: d.id.clone().into(),
                name: d.current.name.clone().into(),
                sub: "new, not saved yet".into(),
                current: true,
                picked: false,
                unsafe_on: d.current.allow_unsafe,
                dirty: true,
                broken: false,
            });
        }
        for id in &ids {
            let item = self
                .data
                .items
                .get(&ic_model::ids::ItemPath::Macro { id: id.clone() }.path());
            let m = self.data.config.macros.get(id);
            let current = self.mac.current.as_deref() == Some(id.as_str());
            let draft = self.mac.draft.as_ref().filter(|d| d.id == *id);
            let broken = m.is_none() || item.is_some_and(|i| i.problem.is_some() && !i.last_good);
            let users = ic_model::delete::macro_uses(&self.data.config, id).len();
            let steps =
                draft.map_or_else(|| m.map_or(0, |m| m.steps.len()), |d| d.current.steps.len());
            rows.push(MacroRow {
                id: id.clone().into(),
                name: self.macro_name(id).into(),
                sub: if broken {
                    "can’t be read".into()
                } else {
                    format!(
                        "{steps} step{} · {}",
                        if steps == 1 { "" } else { "s" },
                        match users {
                            0 => "not used".to_owned(),
                            1 => "used by 1 button".to_owned(),
                            n => format!("used by {n} buttons"),
                        }
                    )
                    .into()
                },
                current,
                picked: self.mac.picked.contains(id),
                unsafe_on: draft.map_or_else(
                    || m.is_some_and(|m| m.allow_unsafe),
                    |d| d.current.allow_unsafe,
                ),
                dirty: draft.is_some_and(Draft::dirty),
                broken,
            });
        }
        w.set_macro_rows(self.rows.get("macro-rows", rows));
        w.set_macro_picked(self.mac.picked.len() as i32);
        w.set_macro_page(self.macro_page());
    }

    fn macro_page(&self) -> MacroPage {
        let Some(id) = self.mac.current.clone() else {
            return MacroPage::default();
        };
        let ret = self
            .mac
            .ret
            .as_ref()
            .map(|r| {
                format!(
                    "Editing the macro for {}. Save takes you back there{}.",
                    r.button,
                    if r.new { " and assigns it" } else { "" }
                )
            })
            .unwrap_or_default();
        let Some(d) = self.mac.draft.as_ref() else {
            let path = ic_model::ids::ItemPath::Macro { id: id.clone() }.path();
            let error = self
                .data
                .items
                .get(&path)
                .and_then(|i| i.problem.clone())
                .unwrap_or_default();
            return MacroPage {
                shown: true,
                id: id.clone().into(),
                name: id.clone().into(),
                ret: ret.into(),
                broken: format!("Macro “{id}” can’t be read. Buttons that use it act as Default until it’s fixed or reset.").into(),
                broken_path: path.into(),
                broken_error: error.into(),
                ..MacroPage::default()
            };
        };
        let m = &d.current;
        let status = self.data.status.clone().unwrap_or_default();
        let settings = &self.data.config.settings;
        let kde = status.screens.is_some();
        let now_layout = self.screens_now();
        let pairs = draft::pairs(&m.steps);
        let with = d.with_partners();
        let any_on = pairs
            .pairs
            .iter()
            .any(|(a, b, _)| d.sel.contains(a) || d.sel.contains(b));
        let total: u32 = m.steps.iter().map(|s| draft::duration(m, s)).sum();
        let playing = self.mac.preview.map(|(i, _)| i);
        // the steps
        let mut offscreen_steps = Vec::new();
        let steps: Vec<StepRow> = m
            .steps
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let (text, detail) = step_text(&s.action);
                let off = offscreen(&s.action, now_layout.as_ref());
                if off {
                    offscreen_steps.push(i + 1);
                }
                let lines: Vec<GutLine> = pairs
                    .pairs
                    .iter()
                    .filter(|(a, b, _)| *a <= i && i <= *b)
                    .map(|&(a, b, lane)| {
                        let on = d.sel.contains(&a) || d.sel.contains(&b);
                        GutLine {
                            lane: lane as i32,
                            part: if i == a {
                                1
                            } else if i == b {
                                2
                            } else {
                                3
                            },
                            on,
                            dim: any_on && !on,
                            cat: draft::category(&m.steps[a].action),
                        }
                    })
                    .collect();
                let unpaired = pairs.unpaired.contains(&i);
                let delay = draft::effective_delay(m, s);
                let (range, a, b) = millis_parts(delay);
                let tip = if off {
                    "Outside your current screens: the macro won’t run".to_owned()
                } else if matches!(s.action, StepAction::MoveTo { .. }) {
                    "A game that captures the pointer ignores this move: the click still happens wherever the game’s cursor is.".to_owned()
                } else if unpaired && m.allow_unsafe {
                    "Incomplete pair: this key stays held until its release or the end of the macro.".to_owned()
                } else if unpaired {
                    "Incomplete pair".to_owned()
                } else if let Some(p) = pairs.partner.get(&i) {
                    format!("Paired with step {}", p + 1)
                } else {
                    String::new()
                };
                let detail = match &s.action {
                    StepAction::ControllerDown(_)
                    | StepAction::ControllerUp(_)
                    | StepAction::ControllerPress { .. } => {
                        let t = self.pad_target(&id);
                        if detail.is_empty() { t } else { format!("{detail} · {t}") }
                    }
                    _ => detail,
                };
                StepRow {
                    index: i as i32,
                    cat: draft::category(&s.action),
                    icon: icon(&s.action).into(),
                    text: text.into(),
                    detail: detail.into(),
                    tip: tip.into(),
                    wait_shown: true,
                    wait_range: range,
                    wait_a: a.into(),
                    wait_b: b.into(),
                    wait_locked: m.delay_mode == DelayMode::SameForAll,
                    wait_text: delay.to_string().into(),
                    selected: d.sel.contains(&i),
                    pair_hl: with.contains(&i) && !d.sel.contains(&i),
                    unpaired,
                    unsafe_mark: unpaired && m.allow_unsafe,
                    offscreen: off,
                    playing: playing == Some(i),
                    lines: self.rows.nth("macro.step-lines", i, lines),
                }
            })
            .collect();
        let mut x = 0u32;
        let blocks: Vec<TimeBlock> = m
            .steps
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let dur = draft::duration(m, s);
                let t = total.max(1) as f32;
                let b = TimeBlock {
                    x: x as f32 / t,
                    w: (dur as f32 / t).max(0.004),
                    cat: draft::category(&s.action),
                    selected: d.sel.contains(&i),
                    playing: playing == Some(i),
                };
                x += dur;
                b
            })
            .collect();
        // the screen layout
        let has_abs = m.has_absolute_positions();
        let lay = m
            .screen_layout
            .clone()
            .or_else(|| has_abs.then(|| now_layout.clone()).flatten());
        let (layout, layout_now, layout_state, layout_warn) = match &lay {
            None if has_abs => (
                String::new(),
                String::new(),
                2,
                "Outside KDE this macro can’t run: the app can’t place the cursor.".to_owned(),
            ),
            None => Default::default(),
            Some(l) => {
                let same = now_layout.as_ref() == Some(l);
                let state = if !offscreen_steps.is_empty() || !kde {
                    2
                } else if !same {
                    1
                } else {
                    0
                };
                let warn = if !kde {
                    "Outside KDE this macro can’t run: the app can’t place the cursor.".to_owned()
                } else if !offscreen_steps.is_empty() {
                    format!(
                        "Step {} {} outside your current screens: the macro won’t run",
                        offscreen_steps
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", "),
                        if offscreen_steps.len() > 1 {
                            "are"
                        } else {
                            "is"
                        }
                    )
                } else if !same {
                    "Positions still fit, but may point at something else now.".to_owned()
                } else {
                    String::new()
                };
                (
                    format!("Positions for {}", layout_text(l)),
                    match (&now_layout, same) {
                        (Some(n), false) => format!("Your screens now: {}", layout_text(n)),
                        _ => String::new(),
                    },
                    state,
                    warn,
                )
            }
        };
        // the multi-selection
        let multi = d.sel.len() > 1;
        let first = d.sel.first().and_then(|&i| m.steps.get(i));
        let (multi_range, multi_a, multi_b) = first.map_or_else(
            || (false, String::new(), String::new()),
            |s| millis_parts(s.delay),
        );
        let all_hold = multi
            && d.sel.iter().all(|&i| {
                m.steps
                    .get(i)
                    .is_some_and(|s| draft::hold(&s.action).is_some())
            });
        let added = with.len().saturating_sub(d.sel.len());
        // the inline editor
        let edit = match d.sel[..] {
            [i] => m.steps.get(i).map(|s| self.step_edit(i, s, kde)),
            _ => None,
        }
        .unwrap_or_default();
        let users = self.macro_users(&id);
        let (same_range, same_a, same_b) = millis_parts(
            m.same_delay
                .unwrap_or(Millis::Fixed(draft::DEFAULT_DELAY_MS)),
        );
        let blocked = self.recording_blocked();
        let recording = self.mac.recording.is_some();
        let at = match d.sel.last() {
            Some(i) => format!("after step {}", i + 1),
            None => "at the end".into(),
        };
        let new = d.saved.is_none();
        MacroPage {
            shown: true,
            id: id.clone().into(),
            name: m.name.clone().into(),
            name_error: self.mac.name_error.clone().into(),
            dirty: d.dirty(),
            can_undo: d.can_undo(),
            can_redo: d.can_redo(),
            can_save: d.dirty() || new,
            save_text: if self.mac.ret.is_some() {
                "Save & go back"
            } else {
                "Save"
            }
            .into(),
            ret: ret.into(),
            used_by: self.rows.get("macro.used-by", 
                users
                    .iter()
                    .take(3)
                    .map(|(l, _)| SharedString::from(l.as_str()))
                    .collect::<Vec<_>>(),
            ),
            used_more: if users.len() > 3 {
                format!("+{}", users.len() - 3).into()
            } else {
                SharedString::new()
            },
            used_tip: users
                .iter()
                .skip(3)
                .map(|(l, _)| l.clone())
                .collect::<Vec<_>>()
                .join("\n")
                .into(),
            unsafe_on: m.allow_unsafe,
            recording,
            rec_enabled: recording || blocked.is_none(),
            rec_tip: if recording {
                SharedString::new()
            } else {
                blocked.unwrap_or_default().into()
            },
            rec_note: format!(
                "{} New steps go {at}. Stops by itself after 10 minutes.",
                if settings.record_ignore_own_window {
                    "Switch to your game and play, then come back and press Stop. Input while this window has focus is ignored."
                } else {
                    "Everything you type or click is recorded, here too."
                }
            )
            .into(),
            // An option is read when a recording starts: while one runs, it can't change.
            rec_options_enabled: !self.recording_running(),
            ignore_focus: settings.record_ignore_own_window,
            rec_move: settings.record_mouse_movement,
            rec_pos: settings.record_cursor_position,
            kde,
            per_step: m.delay_mode == DelayMode::PerStep,
            same_range,
            same_a: same_a.into(),
            same_b: same_b.into(),
            layout: layout.into(),
            layout_now: layout_now.into(),
            layout_state,
            layout_warn: layout_warn.into(),
            multi: if multi {
                format!("{} steps selected", d.sel.len()).into()
            } else {
                SharedString::new()
            },
            multi_note: if multi && added > 0 {
                format!(
                    "+{added} paired step{} included for delete, duplicate, copy and cut",
                    if added == 1 { "" } else { "s" }
                )
                .into()
            } else {
                SharedString::new()
            },
            multi_wait: multi && m.delay_mode == DelayMode::PerStep,
            multi_range,
            multi_a: multi_a.into(),
            multi_b: multi_b.into(),
            multi_hold: if all_hold {
                first
                    .and_then(|s| draft::hold(&s.action))
                    .map(|h| h.to_string())
                    .unwrap_or_default()
                    .into()
            } else {
                SharedString::new()
            },
            total: format!("{:.2} s", f64::from(total) / 1000.0).into(),
            blocks: self.rows.get("macro.blocks", blocks),
            steps: self.rows.get("macro.steps", steps),
            lanes: pairs.lanes() as i32,
            edit,
            add_at: format!("+ Add {at}").into(),
            paste: if self.mac.clip.is_empty() {
                SharedString::new()
            } else {
                format!("Paste {}", self.mac.clip.len()).into()
            },
            pad_note: if m.steps.iter().any(|s| draft::category(&s.action) == 2) {
                format!("Controller steps go {}.", self.pad_target(&id)).into()
            } else {
                SharedString::new()
            },
            broken: SharedString::new(),
            broken_path: SharedString::new(),
            broken_error: SharedString::new(),
        }
    }

    /// Where a macro's controller steps go (SPEC §5.1 Macros): a pad's own buttons send to its
    /// virtual pad, a keyboard's or mouse's to Controller 1.
    fn pad_target(&self, id: &str) -> String {
        let users = ic_model::delete::macro_uses(&self.data.config, id);
        let mut kinds = std::collections::BTreeSet::new();
        for u in &users {
            let type_id = match &u.place {
                ButtonPlace::Preset { type_id, .. } => type_id.clone(),
                ButtonPlace::GlobalButton(s) => s.type_id.clone(),
            };
            let kind = view::preset_slot(&self.data, &type_id, ic_model::ids::NO_PRESET).kind;
            kinds.insert(kind == ic_definitions::Kind::Controller);
        }
        match (kinds.contains(&true), kinds.contains(&false)) {
            (true, false) => "→ its own controller’s virtual pad".into(),
            (false, true) => format!("→ {}", view::controller1_label(&self.data)),
            (true, true) => format!("→ depends on the button ({})", users.len()),
            (false, false) => "where a Controller action on the same button would go".into(),
        }
    }

    fn step_edit(&self, i: usize, s: &Step, kde: bool) -> StepEdit {
        let types: Vec<SharedString> = draft::STEP_TYPES
            .iter()
            .enumerate()
            .filter(|(t, _)| *t != 8 || kde)
            .map(|(_, n)| SharedString::from(*n))
            .collect();
        let mut e = StepEdit {
            shown: true,
            index: i as i32,
            types: self.rows.get("step.types", types),
            type_name: draft::STEP_TYPES[draft::type_index(&s.action)].into(),
            kde,
            ..StepEdit::default()
        };
        if let Some(h) = draft::hold(&s.action) {
            e.has_hold = true;
            e.hold = h.to_string().into();
        }
        let names = |list: &[(&str, &str)]| {
            self.rows.get(
                "step.buttons",
                list.iter()
                    .map(|(l, _)| SharedString::from(*l))
                    .collect::<Vec<_>>(),
            )
        };
        match &s.action {
            StepAction::KeyDown(c) | StepAction::KeyUp(c) | StepAction::KeyTap { key: c, .. } => {
                e.kind = 1;
                e.key = code_label(*c).into();
                e.capturing = self.capture.as_ref().is_some_and(|c| c.slot == "macro");
                e.key_query = self.mac.key_query.clone().into();
                if !self.mac.key_query.trim().is_empty() {
                    let found: Vec<KeyChoice> = crate::keylist::search(&self.mac.key_query)
                        .into_iter()
                        .flat_map(|(_, keys)| keys)
                        .take(10)
                        .map(|k| KeyChoice {
                            label: k.label.into(),
                            code: k.code.name().unwrap_or_default().into(),
                        })
                        .collect();
                    e.key_choices = self.rows.get("step.key-choices", found);
                }
            }
            StepAction::MouseDown(c)
            | StepAction::MouseUp(c)
            | StepAction::Click { button: c, .. } => {
                e.kind = 2;
                e.buttons = names(&MOUSE_BUTTONS);
                e.button = MOUSE_BUTTONS
                    .iter()
                    .find(|(_, n)| c.name() == Some(*n))
                    .map_or_else(|| code_label(*c), |(l, _)| (*l).to_owned())
                    .into();
                if let StepAction::Click { position, .. } = &s.action {
                    e.has_pos = true;
                    e.pos = position
                        .map(|(x, y)| format!("{x}, {y}"))
                        .unwrap_or_default()
                        .into();
                }
            }
            StepAction::ControllerDown(b)
            | StepAction::ControllerUp(b)
            | StepAction::ControllerPress { button: b, .. } => {
                e.kind = 3;
                e.buttons = names(&PAD_BUTTONS);
                e.button = pad_name(b).into();
            }
            StepAction::Wheel { direction, notches } => {
                e.kind = 4;
                e.wheel_up = *direction == WheelDirection::Up;
                e.notches = notches.to_string().into();
            }
            StepAction::Move { dx, dy } => {
                e.kind = 5;
                e.x = dx.to_string().into();
                e.y = dy.to_string().into();
            }
            StepAction::MoveTo { x, y } => {
                e.kind = 6;
                e.x = x.to_string().into();
                e.y = y.to_string().into();
            }
            StepAction::Delay => {}
        }
        e.can_read = kde && (e.kind == 6 || e.has_pos);
        if e.can_read {
            e.live = self
                .mac
                .live
                .map(|(x, y)| format!("Cursor now: {x}, {y}"))
                .unwrap_or_default()
                .into();
        }
        if let Some(c) = self.mac.cursor.as_ref().filter(|c| c.step == i) {
            let left = c
                .until
                .saturating_duration_since(Instant::now())
                .as_secs_f32()
                .ceil() as u32;
            e.reading = if c.done {
                "Reading…".to_owned()
            } else {
                format!("Reading in {left} s")
            }
            .into();
        }
        e
    }
}

fn edit_is_new(mac: &MacroTab) -> bool {
    mac.ret.as_ref().is_some_and(|r| r.new)
}

/// A control's effect on the state.
type Control = Box<dyn Fn(&mut App, &Client)>;

/// The Macros tab's controls.
pub fn wire(
    w: &MainWindow,
    app: std::rc::Rc<std::cell::RefCell<App>>,
    client: Client,
    redraw: std::rc::Rc<dyn Fn()>,
) {
    type Shared = std::rc::Rc<std::cell::RefCell<App>>;
    // Most controls: one call on the state, then render.
    let on = |f: Control| {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        move || {
            f(&mut app.borrow_mut(), &client);
            redraw();
        }
    };
    let with = |app: &Shared| app.clone();
    w.on_mc_select({
        let (app, client, redraw) = (with(&app), client.clone(), redraw.clone());
        move |id, ctrl, shift| {
            app.borrow_mut().macro_click(&client, &id, ctrl, shift);
            redraw();
        }
    });
    w.on_mc_new(on(Box::new(|a, c| a.leave_macro(c, Leave::New))));
    w.on_mc_select_all(on(Box::new(|a, _| a.mac.picked = a.macro_ids())));
    w.on_mc_read_cursor(on(Box::new(|a, _| a.read_cursor())));
    w.on_mc_bulk_delete(on(Box::new(|a, _| {
        let items: Vec<ic_model::delete::Item> = a
            .macro_ids()
            .into_iter()
            .filter(|id| a.mac.picked.contains(id))
            .map(ic_model::delete::Item::Macro)
            .collect();
        if !items.is_empty() {
            a.dialog = Some(Dialog::BulkDelete(items));
        }
    })));
    w.on_mc_rename({
        let (app, redraw) = (with(&app), redraw.clone());
        move |t| {
            let mut a = app.borrow_mut();
            a.macro_change(|d| d.set_name(&t));
            let id = a.mac.current.clone().unwrap_or_default();
            a.mac.name_error = crate::edit::macro_name_issue(&a.data, &id, &t)
                .map(|e| e.replace("Can't save: ", ""))
                .unwrap_or_default();
            drop(a);
            redraw();
        }
    });
    w.on_mc_undo(on(Box::new(|a, _| {
        a.macro_change(Draft::undo);
    })));
    w.on_mc_redo(on(Box::new(|a, _| {
        a.macro_change(Draft::redo);
    })));
    w.on_mc_discard(on(Box::new(|a, c| {
        a.drop_recording(c);
        if let Some(d) = a.mac.draft.as_mut() {
            d.discard();
        }
        a.mac.name_error.clear();
        a.drop_recovery();
        a.show_toast("Changes discarded".into(), "");
    })));
    w.on_mc_save(on(Box::new(|a, c| a.save_macro(c, None))));
    w.on_mc_cancel_return(on(Box::new(|a, c| {
        // A new macro has nothing to keep; an edited one asks (SPEC §5.1: Cancel returns
        // without changes).
        if a.mac.ret.as_ref().is_some_and(|r| r.new) {
            a.drop_recovery();
            a.go(c, Leave::CancelReturn);
        } else {
            a.leave_macro(c, Leave::CancelReturn);
        }
    })));
    w.on_mc_duplicate(on(Box::new(|a, c| {
        let Some(src) = a.mac.current.clone() else {
            return;
        };
        if a.macro_dirty() {
            a.show_toast("Save or discard your changes first".into(), "");
            return;
        }
        match crate::app::new_id().and_then(|id| {
            a.mac.pending_open = Some(id.clone());
            crate::edit::duplicate_macro(&a.data, &src, &id)
        }) {
            Ok(e) => a.send_edit(c, e, "Macros"),
            Err(e) => a.show_toast(e, ""),
        }
    })));
    w.on_mc_delete(on(Box::new(|a, _| {
        if let Some(id) = a.mac.current.clone() {
            a.dialog = Some(Dialog::DeleteMacro(id));
        }
    })));
    w.on_mc_goto_user({
        let (app, client, redraw) = (with(&app), client.clone(), redraw.clone());
        move |i| {
            let mut a = app.borrow_mut();
            let id = a.mac.current.clone().unwrap_or_default();
            if let Some((_, u)) = a.macro_users(&id).into_iter().nth(i.max(0) as usize) {
                a.leave_macro(&client, Leave::User(u));
            }
            drop(a);
            redraw();
        }
    });
    w.on_mc_toggle_unsafe(on(Box::new(|a, _| {
        a.macro_change(|d| {
            let on = !d.current.allow_unsafe;
            d.set_unsafe(on)
        });
    })));
    w.on_mc_record(on(Box::new(|a, c| a.record(c))));
    w.on_mc_toggle_option({
        let (app, client, redraw) = (with(&app), client.clone(), redraw.clone());
        move |i| {
            let mut a = app.borrow_mut();
            if a.recording_running() {
                return;
            }
            let edit = crate::edit::set_settings(&a.data, "Recorder option".into(), |s| match i {
                0 => s.record_ignore_own_window = !s.record_ignore_own_window,
                1 => s.record_mouse_movement = !s.record_mouse_movement,
                _ => s.record_cursor_position = !s.record_cursor_position,
            });
            match edit {
                Ok(e) => a.send_edit(&client, e, "Settings"),
                Err(e) => a.show_toast(e, ""),
            }
            drop(a);
            redraw();
        }
    });
    w.on_mc_delay_mode({
        let (app, redraw) = (with(&app), redraw.clone());
        move |i| {
            app.borrow_mut().macro_change(|d| {
                d.set_delay_mode(if i == 0 {
                    DelayMode::PerStep
                } else {
                    DelayMode::SameForAll
                })
            });
            redraw();
        }
    });
    w.on_mc_set_delay({
        let (app, redraw) = (with(&app), redraw.clone());
        move |key, a_text, b_text| {
            let num = |t: &str| t.trim().parse::<u32>().ok();
            let Some(a) = num(&a_text) else {
                redraw();
                return;
            };
            let value = draft::delay_value(a, num(&b_text).filter(|_| !b_text.trim().is_empty()));
            let mut app = app.borrow_mut();
            let steps = delay_targets(&app, &key);
            app.macro_change(|d| d.set_delay(&steps, value));
            drop(app);
            redraw();
        }
    });
    w.on_mc_toggle_range({
        let (app, redraw) = (with(&app), redraw.clone());
        move |key| {
            let mut app = app.borrow_mut();
            let steps = delay_targets(&app, &key);
            let current = app.mac.draft.as_ref().map(|d| {
                let m = &d.current;
                match (key.as_str(), m.delay_mode) {
                    ("same", _) | (_, DelayMode::SameForAll) => m
                        .same_delay
                        .unwrap_or(Millis::Fixed(draft::DEFAULT_DELAY_MS)),
                    _ => steps
                        .first()
                        .and_then(|&i| m.steps.get(i))
                        .map_or(Millis::Fixed(0), |s| s.delay),
                }
            });
            if let Some(c) = current {
                let new = match c {
                    Millis::Fixed(v) => draft::delay_value(v, Some(v + 50)),
                    Millis::Range(a, _) => Millis::Fixed(a),
                };
                app.macro_change(|d| d.set_delay(&steps, new));
            }
            drop(app);
            redraw();
        }
    });
    w.on_mc_step_click({
        let (app, redraw) = (with(&app), redraw.clone());
        move |i, ctrl, shift| {
            let mut a = app.borrow_mut();
            if let Some(d) = a.mac.draft.as_mut() {
                d.click(i.max(0) as usize, ctrl, shift);
            }
            a.mac.key_query.clear();
            drop(a);
            redraw();
        }
    });
    w.on_mc_box_select({
        let (app, redraw) = (with(&app), redraw.clone());
        move |x0, x1, ctrl| {
            let mut a = app.borrow_mut();
            if let Some(d) = a.mac.draft.as_mut() {
                let m = &d.current;
                let total: u32 = m.steps.iter().map(|s| draft::duration(m, s)).sum();
                let t = total.max(1) as f32;
                let (lo, hi) = (x0.min(x1), x0.max(x1));
                let mut at = 0u32;
                let mut hit = Vec::new();
                for (i, s) in m.steps.iter().enumerate() {
                    let (a, b) = (at as f32 / t, (at + draft::duration(m, s)) as f32 / t);
                    let b = b.max(a + 0.004);
                    at += draft::duration(m, s);
                    if b >= lo && a <= hi {
                        hit.push(i);
                    }
                }
                if hi - lo < 0.003 {
                    // A click: the block under it.
                    if let Some(&i) = hit.last() {
                        d.click(i, ctrl, false);
                    }
                } else {
                    d.select_box(hit, ctrl);
                }
            }
            drop(a);
            redraw();
        }
    });
    w.on_mc_step_duplicate({
        let (app, redraw) = (with(&app), redraw.clone());
        move |i| {
            app.borrow_mut().macro_change(|d| {
                d.sel = vec![i.max(0) as usize];
                d.duplicate()
            });
            redraw();
        }
    });
    w.on_mc_step_delete({
        let (app, redraw) = (with(&app), redraw.clone());
        move |i| {
            app.borrow_mut().macro_change(|d| {
                d.sel = vec![i.max(0) as usize];
                d.delete()
            });
            redraw();
        }
    });
    w.on_mc_multi({
        let (app, redraw) = (with(&app), redraw.clone());
        move |op| {
            let mut a = app.borrow_mut();
            match op.as_str() {
                "Duplicate" => {
                    a.macro_change(Draft::duplicate);
                }
                "Copy" => a.macro_copy(false),
                "Cut" => a.macro_copy(true),
                _ => {
                    a.macro_change(Draft::delete);
                }
            }
            drop(a);
            redraw();
        }
    });
    w.on_mc_paste(on(Box::new(|a, _| a.macro_paste())));
    w.on_mc_add({
        let (app, redraw) = (with(&app), redraw.clone());
        move |kind| {
            let mut a = app.borrow_mut();
            let layout = a.screens_now();
            let kind = kind.max(0) as usize;
            let added = a.macro_change(|d| {
                let delay = match d.current.delay_mode {
                    DelayMode::SameForAll => d
                        .current
                        .same_delay
                        .unwrap_or(Millis::Fixed(draft::DEFAULT_DELAY_MS)),
                    DelayMode::PerStep => Millis::Fixed(draft::DEFAULT_DELAY_MS),
                };
                let mut changed = d.insert(vec![draft::new_step(kind, delay)]);
                if kind == 5 && d.current.screen_layout.is_none() && layout.is_some() {
                    d.current.screen_layout = layout;
                    changed = true;
                }
                changed
            });
            // A new key step listens for its key at once (mockup v4).
            if added && kind == 0 {
                let at = a.mac.draft.as_ref().and_then(|d| d.sel.first().copied());
                if let Some(i) = at {
                    a.capture = Some(crate::capture::Capture::new("macro", &i.to_string()));
                }
            }
            drop(a);
            redraw();
        }
    });
    w.on_mc_preview(on(Box::new(|a, _| {
        if a.mac.preview.is_some() {
            a.mac.preview = None;
            return;
        }
        a.mac.preview = a.mac.draft.as_ref().and_then(|d| {
            let s = d.current.steps.first()?;
            let ms = draft::duration(&d.current, s);
            Some((
                0,
                Instant::now() + PREVIEW_MIN.max(Duration::from_millis(ms.into())),
            ))
        });
    })));
    w.on_mc_drag({
        let (app, redraw) = (with(&app), redraw.clone());
        move |i, delta| {
            let mut a = app.borrow_mut();
            let mut result = Ok(false);
            a.macro_change(|d| {
                let i = i.max(0) as usize;
                if !d.sel.contains(&i) {
                    d.sel = vec![i];
                }
                let (first, last) = (d.sel[0], d.sel[d.sel.len() - 1]);
                let to = if delta < 0 {
                    first.saturating_sub(delta.unsigned_abs() as usize)
                } else if delta > 0 {
                    last + 1 + delta as usize
                } else {
                    return false;
                };
                result = d.move_to(to.min(d.current.steps.len()));
                matches!(result, Ok(true))
            });
            if let Err(e) = result {
                a.show_toast(e.into(), "");
            }
            drop(a);
            redraw();
        }
    });
    w.on_mc_set_type({
        let (app, redraw) = (with(&app), redraw.clone());
        move |name| {
            let mut a = app.borrow_mut();
            let Some(t) = draft::STEP_TYPES.iter().position(|n| *n == name.as_str()) else {
                return;
            };
            let layout = a.screens_now();
            a.macro_change(|d| {
                let [i] = d.sel[..] else {
                    return false;
                };
                let Some(s) = d.current.steps.get(i) else {
                    return false;
                };
                let new = draft::with_type(&s.action, t);
                let mut changed = d.set_action(i, new);
                if d.current.has_absolute_positions()
                    && d.current.screen_layout.is_none()
                    && layout.is_some()
                {
                    d.current.screen_layout = layout;
                    changed = true;
                }
                changed
            });
            drop(a);
            redraw();
        }
    });
    w.on_mc_set_field({
        let (app, redraw) = (with(&app), redraw.clone());
        move |f, v| {
            app.borrow_mut().macro_field(&f, &v);
            redraw();
        }
    });
    w.on_mc_capture(on(Box::new(|a, _| {
        if a.capture.as_ref().is_some_and(|c| c.slot == "macro") {
            a.capture = None;
            return;
        }
        let at = a.mac.draft.as_ref().and_then(|d| match d.sel[..] {
            [i] => Some(i),
            _ => None,
        });
        if let Some(i) = at {
            a.keylist = None;
            a.capture = Some(crate::capture::Capture::new("macro", &i.to_string()));
        }
    })));
    w.on_mc_key_search({
        let (app, redraw) = (with(&app), redraw.clone());
        move |q| {
            app.borrow_mut().mac.key_query = q.to_string();
            redraw();
        }
    });
    w.on_mc_pick_key({
        let (app, redraw) = (with(&app), redraw.clone());
        move |c| {
            if let Some(code) = Code::from_name(&c) {
                let mut a = app.borrow_mut();
                a.capture = None;
                a.macro_step_key(code);
            }
            redraw();
        }
    });
    w.on_mc_key({
        let (app, client, redraw) = (with(&app), client.clone(), redraw.clone());
        move |text, ctrl, shift, _alt| {
            let done = app.borrow_mut().macro_key(&client, &text, ctrl, shift);
            if done {
                redraw();
            }
            done
        }
    });
}

/// The steps a delay field sets: `same` (all, with *Same for all*), `multi` (the selection) or
/// `s<i>` (one step).
fn delay_targets(app: &App, key: &str) -> Vec<usize> {
    match key {
        "multi" => app
            .mac
            .draft
            .as_ref()
            .map(|d| d.sel.clone())
            .unwrap_or_default(),
        k => k
            .strip_prefix('s')
            .and_then(|i| i.parse().ok())
            .map(|i| vec![i])
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_layout_reads_back() {
        let l = parse_layout("3840×1080: 1920×1080 at 0,0 (100 %), 1920×1080 at 1920,0 (100 %)")
            .unwrap();
        assert_eq!((l.width, l.height, l.screens.len()), (3840, 1080, 2));
        assert_eq!(l.screens[1].x, 1920);
        assert_eq!(
            layout_text(&l),
            "3840×1080: 2 screens of 1920×1080 at 100 %"
        );
        assert!(offscreen(&StepAction::MoveTo { x: 3840, y: 5 }, Some(&l)));
        assert!(!offscreen(
            &StepAction::MoveTo { x: 3839, y: 1079 },
            Some(&l)
        ));
        assert_eq!(parse_layout("unknown"), None);
    }

    #[test]
    fn steps_read_as_the_mockup_says() {
        let k = |n: &str| Code::from_name(n).unwrap();
        assert_eq!(
            step_text(&StepAction::Click {
                button: k("BTN_LEFT"),
                hold_ms: 60,
                position: Some((1612, 448))
            }),
            (
                "Click left button".into(),
                "held 60 ms · at 1612, 448".into()
            )
        );
        assert_eq!(
            step_text(&StepAction::Move { dx: 120, dy: -40 }).0,
            "Move mouse by +120, −40"
        );
        assert_eq!(
            step_text(&StepAction::ControllerPress {
                button: PadButton::parse("ABS_HAT0Y-").unwrap(),
                hold_ms: 30
            })
            .0,
            "Press controller D-pad up"
        );
    }
}
