//! The GUI's state and how it reaches the window: what the service said ([`Data`]) plus what
//! the user is looking at (the selected slot, view and button).

use std::collections::BTreeMap;
use std::rc::Rc;

use ic_definitions::{Kind, ShapeClass, Side};
use ic_ipc::{ErrorCode, Event, Reply, Request};
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::client::{Client, Incoming};
use crate::editor::{self, Memory};
use crate::view::{self, Data, Slot};
use crate::{
    BannerInfo, BehItem, Callout, ChangedItem, DeviceItem, DialogChoice, DialogInfo, EditorState,
    EntryRow, KeyRow, MainWindow, MarkerItem, MenuInfo, MenuRow, PanelChip, PresetListRow,
    PresetPage, ProfilePage, ProfileRow, SettingsState, ShapeItem, SpotItem,
};

/// The pointer speed hint's dismiss link (SPEC §5.2 Virtual devices).
const POINTER_HINT_OK: &str = "Got it";

/// What a pending request's answer is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pending {
    Config,
    Status,
    AllDevices,
    /// The GUI recorder's *Record*: a refusal ends the recording state.
    Record,
    /// *Read the cursor in 3 s*: a reading during the countdown, and the one at its end.
    CursorLive,
    CursorFinal,
    /// Settings → Backups.
    Backups,
    /// An import sent from the import dialog (SPEC §5.1 Import).
    Import,
    /// *Restore* (SPEC §5.1 Backups).
    Restore,
    Other,
}

/// A dialog; a slot is `<type-id>/<n>`.
#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    /// *Forget this slot* (SPEC §4.2).
    Forget(String),
    /// *Release this controller* (SPEC §4.2).
    Release(String),
    /// The first edit of a shared preset (SPEC §5.1 Profiles): the change waiting for an
    /// answer.
    Shared(SharedEdit),
    /// *Convert to…* (SPEC §5.1 Converting): the preset, and the target types offered.
    ConvertPick {
        type_id: String,
        id: String,
        targets: Vec<(String, String)>,
    },
    /// The preview of a conversion, before anything is created.
    ConvertPreview {
        type_id: String,
        id: String,
        target: String,
    },
    /// *Delete…* a preset, with its cascade (SPEC §5.2 Profiles and state, Deleting).
    DeletePreset { type_id: String, id: String },
    /// *Delete…* a profile.
    DeleteProfile(String),
    /// *Rename…* a preset: its type, id, and the text typed so far.
    RenamePreset {
        type_id: String,
        id: String,
        text: String,
    },
    /// "Unsaved changes" (SPEC §5.1 Macros): where the user was going.
    Leave(crate::macros::Leave),
    /// A macro's save was refused (it changed meanwhile): *Replace* or *Keep both*.
    MacroChanged(String),
    /// The draft a GUI left unsaved (SPEC §5.1 Macros: recovery file).
    RestoreDraft(Box<crate::recovery::Recovery>),
    /// *Delete…* a macro (SPEC §5.1 Macros: Deleting a macro).
    DeleteMacro(String),
    /// *Delete…* on several items of a list (SPEC §5.1 Profiles, Multi-select).
    BulkDelete(Vec<ic_model::delete::Item>),
    /// A file the import can't use (SPEC §5.1 Import): why, and whether it's from a newer
    /// version.
    ImportRefused { why: String, newer: bool },
    /// "Import finished".
    ImportFinished(Box<crate::sharing::Finished>),
    /// *Restore* a backup, by file name (SPEC §5.1 Backups).
    Restore(String),
    /// A dialog of installing, updating or uninstalling (SPEC §6.3): its screen is
    /// `App::install`'s.
    Install,
}

/// A window shortcut (SPEC §7.2) that works in every tab; the others belong to the list or the
/// macro editor that has the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Undo,
    Redo,
    Close,
    Find,
}

impl Shortcut {
    /// The character typed with Ctrl (lowercase), and whether Shift was held.
    pub fn from_key(letter: &str, shift: bool) -> Option<Shortcut> {
        match (letter, shift) {
            ("z", false) => Some(Shortcut::Undo),
            ("z", true) => Some(Shortcut::Redo),
            ("w", false) => Some(Shortcut::Close),
            ("f", false) => Some(Shortcut::Find),
            _ => None,
        }
    }
}

/// A button change to a preset that other profiles or slots use too.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedEdit {
    pub slot: String,
    pub input: String,
    pub mapping: ic_model::mapping::Mapping,
    pub label: String,
    /// The preset's other uses, as the dialog lists them.
    pub others: Vec<String>,
    pub uses: usize,
    /// What the copy's name ends with: the profile's name, or the slot's.
    pub suffix: String,
    pub copy_title: String,
    pub copy_detail: String,
    /// From the Presets tab: the copy is assigned nowhere.
    pub unassigned: bool,
    /// The preset is active only as the slot's temporary preset: the copy becomes the
    /// temporary preset, and the profile isn't changed.
    pub temporary: bool,
}

#[derive(Debug, Default)]
pub struct App {
    pub data: Data,
    /// The window's list models, kept across renders (see `rows`).
    pub rows: crate::rows::Rows,
    /// The selected slot (`<type-id>/<n>`).
    pub current: Option<String>,
    pub view: usize,
    pub selected: Option<String>,
    pub hovered: Option<String>,
    /// `None`: never connected yet; `Some(why)`: the service isn't usable.
    pub problem: Option<Option<String>>,
    /// The service runs another version (SPEC §6.3: *Finish update*).
    pub other_version: Option<String>,
    pending: BTreeMap<u64, Pending>,
    pub toast: String,
    /// What the toast's link does: `Undo` after a change, `Redo` after an undo.
    pub toast_action: String,
    /// When the toast goes away.
    pub toast_until: Option<std::time::Instant>,
    /// Settings remembered while switching *what it does* (SPEC §7.5).
    pub memory: Memory,
    /// The key field listening, if one is (SPEC §5.2 Keys and keyboard layout).
    pub capture: Option<crate::capture::Capture>,
    /// The service was told to capture, and hasn't said it stopped.
    capture_sent: bool,
    /// The key list's slot and input while it is open, its search and the modifiers to add
    /// (Ctrl, Shift, Alt, Super).
    pub keylist: Option<(String, String)>,
    /// The confirmation dialog open, if any.
    pub dialog: Option<Dialog>,
    /// The Preset menu, open for this slot, under (x, y).
    pub menu: Option<(String, f32, f32)>,
    /// The title bar's profile menu, open under (x, y), and its filter.
    pub profile_menu: Option<(f32, f32)>,
    /// The title bar's list of recent changes, open under its button (SPEC §5.2 Undo and redo).
    pub history_menu: Option<(f32, f32)>,
    pub menu_query: String,
    /// The tab shown (0 Devices, 1 Macros, 2 Presets, 3 Profiles, 4 Settings).
    pub tab: i32,
    /// The Presets tab: the selected preset (type id, preset id) and the list's filter.
    pub preset_sel: Option<(String, String)>,
    pub preset_filter: String,
    /// The Profiles tab: the selected profile and the list's filter.
    pub profile_sel: Option<String>,
    pub profile_filter: String,
    /// Shared presets edited everywhere without asking again, for this GUI session (SPEC §5.2
    /// GUI-only rules): (type id, preset id).
    pub dont_ask: std::collections::BTreeSet<(String, String)>,
    /// What the toast's change was about, to show it when the toast is clicked (SPEC §5.2
    /// Undo and redo): `<slot>|<input>`, `<slot>`, `profile|<id>`.
    pub toast_focus: Option<String>,
    /// The devices only *Show all devices* lists (SPEC §4.2), as last read.
    pub hidden: Vec<ic_ipc::ListedDevice>,
    /// The Key tile was picked for this slot and input, and no key is set yet: the editor
    /// shows an empty key field until one is captured or picked.
    pub key_pending: Option<(String, String)>,
    pub keylist_query: String,
    pub keylist_mods: [bool; 4],
    /// "Restored your previous … setting".
    pub restored: String,
    /// The last undo or redo sent: `true` undo.
    pub undoing: Option<bool>,
    /// The live strip: the button and what it did, or would do (SPEC §5.1 Feedback and testing).
    pub live: Option<(String, String, bool)>,
    /// The press the live strip shows: its slot, when, the keys the engine emitted for it since,
    /// and the behaviour's suffix (", repeating 9.8/s").
    live_press: Option<(String, std::time::Instant, Vec<String>, String)>,
    /// Slots whose physical Ctrl is held: a key with Ctrl is a GUI shortcut (SPEC §7.2).
    ctrl_held: std::collections::BTreeSet<String>,
    /// Slots whose physical Shift is held (Ctrl+Shift+Z).
    shift_held: std::collections::BTreeSet<String>,
    /// Slots whose physical Alt or Super is held: Ctrl+Alt+W is not Ctrl+W.
    alt_held: std::collections::BTreeSet<String>,
    /// A shortcut pressed on the physical keys while the drawing has the focus, for the caller
    /// to run: it may need the window (Ctrl+W).
    pub pending_shortcut: Option<Shortcut>,
    /// Bumped by Ctrl+F: the current list's filter takes the focus (SPEC §7.2).
    pub find_request: i32,
    /// Bumped to give the drawing the keyboard focus.
    pub focus_request: i32,
    /// The Test view (SPEC §5.1): the last lines of each stream, in memory only (ADR 0019).
    pub test_raw: std::collections::VecDeque<(String, String)>,
    pub test_emitted: std::collections::VecDeque<(String, String)>,
    pub test_all: bool,
    pub test_frozen: bool,
    started: Option<std::time::Instant>,
    /// The Macros tab (SPEC §5.1 Macros).
    pub mac: crate::macros::MacroTab,
    /// The multi-selections of the Profiles and Presets lists (SPEC §5.1 Profiles, Multi-select),
    /// and the item each one's last click was on.
    pub picked_profiles: Vec<String>,
    pub profile_anchor: Option<String>,
    pub picked_presets: Vec<(String, String)>,
    pub preset_anchor: Option<(String, String)>,
    /// The Settings tab (SPEC §6.5 Settings).
    pub prefs: crate::prefs::Prefs,
    /// Export, import and backups (SPEC §5.1 Export and import, Backups).
    pub sharing: crate::sharing::Sharing,
    /// First run, updates, *Fix device access*, uninstall (SPEC §6.3).
    pub install: crate::install::Install,
}

impl App {
    /// Runs a window shortcut; returns `true` for Ctrl+W, which the caller does with the
    /// window (it asks first when a macro draft has unsaved changes).
    pub fn run_shortcut(&mut self, client: &Client, s: Shortcut) -> bool {
        match s {
            Shortcut::Undo | Shortcut::Redo => {
                // A dialog or a listening key field comes first.
                if self.dialog.is_none() && self.capture.is_none() {
                    self.undo_redo(client, s == Shortcut::Undo);
                }
            }
            Shortcut::Close => return true,
            Shortcut::Find => {
                // The current list's filter, or, in a button's editor showing a key, the key list.
                let key_shown = self.tab == 0
                    && self.target().is_some_and(|(slot, input)| {
                        matches!(
                            view::mapping_for(&self.data.config, &slot, &input).0.action,
                            ic_model::mapping::Action::Key(_)
                        )
                    });
                if key_shown && self.keylist.is_none() {
                    self.capture = None;
                    self.keylist = self.target().map(|(slot, input)| (slot.key(), input));
                    self.keylist_query.clear();
                    self.keylist_mods = [false; 4];
                } else {
                    self.find_request += 1;
                }
            }
        }
        false
    }

    /// The slots shown, and the selected one (the first if none is).
    pub fn slots(&self) -> (Vec<Slot>, Option<usize>) {
        let slots = view::slots(&self.data);
        let at = self
            .current
            .as_ref()
            .and_then(|c| slots.iter().position(|s| &s.key() == c))
            .or((!slots.is_empty()).then_some(0));
        (slots, at)
    }

    /// The panel variant a view shows: the panel in use, else the definition's default one
    /// (SPEC §5.2 Naga side panels).
    fn variant(slot: &Slot) -> Option<String> {
        let def = slot.definition?;
        slot.panel.clone().or_else(|| {
            def.roles
                .keys()
                .find_map(|r| def.default_variant(r))
                .map(str::to_owned)
        })
    }

    /// The panel chooser of a view that shows panels (SPEC §5.2 Naga side panels): each
    /// variant of the slot's definition, the one in use marked.
    fn panel_chips(slot: &Slot, view: Option<&ic_definitions::View>) -> Vec<PanelChip> {
        let (Some(def), Some(view)) = (slot.definition, view) else {
            return Vec::new();
        };
        let Some(shown) = view.inputs.iter().find_map(|i| i.variant.clone()) else {
            return Vec::new();
        };
        let in_use = Self::variant(slot);
        def.roles
            .values()
            .find_map(|r| r.variants.clone().filter(|v| v.contains(&shown)))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| {
                let info = def.variants.get(&v)?;
                Some(PanelChip {
                    name: info.name.clone().into(),
                    on: in_use.as_deref() == Some(v.as_str()),
                    supported: info.supported,
                    variant: v.into(),
                })
            })
            .collect()
    }

    /// Fills every property of the window from the state.
    pub fn render(&self, w: &MainWindow) {
        let usable = matches!(self.problem, Some(None)) && self.other_version.is_none();
        w.set_usable(usable || self.problem.is_none());
        w.set_connecting(self.problem.is_none());
        w.set_banner(self.banner());
        let status = self.data.status.clone().unwrap_or_default();
        w.set_paused(status.paused.is_some());
        w.set_profile(status.profile.unwrap_or_default().into());
        // The service's history (SPEC §5.2 Undo and redo); the macro editor's draft has its own.
        w.set_can_undo(!status.undo.is_empty());
        w.set_can_redo(!status.redo.is_empty());
        w.set_undo_label(
            status
                .undo
                .first()
                .map(|l| format!("Undo: {l}"))
                .unwrap_or_default()
                .into(),
        );
        w.set_redo_label(
            status
                .redo
                .first()
                .map(|l| format!("Redo: {l}"))
                .unwrap_or_default()
                .into(),
        );
        w.set_toast(self.toast.clone().into());
        w.set_show_all(self.data.config.settings.show_all_devices);
        w.set_dialog(self.dialog_info());
        w.set_menu(self.menu_info());
        self.render_profiles(w);
        self.render_macros(w);
        self.render_prefs(w);
        self.render_sharing(w);
        // The window follows the app's tab (a click on a tab tells the app first).
        if w.get_tab() != self.tab {
            w.set_tab(self.tab);
        }

        let (slots, at) = self.slots();
        let mut items = Vec::new();
        let mut last: Option<Kind> = None;
        for s in &slots {
            if last.is_none_or(|k| !view::same_group(k, s.kind)) {
                items.push(DeviceItem {
                    heading: view::kind_heading(s.kind).into(),
                    ..DeviceItem::default()
                });
                last = Some(s.kind);
            }
            items.push(device_item(s));
        }
        if self.data.config.settings.show_all_devices {
            items.extend(hidden_items(&self.hidden));
        }
        w.set_devices(self.rows.get("devices", items));
        let _ = at;
        self.render_presets(w);
        let edited = self.edited_slot();
        let Some(slot) = edited.as_ref() else {
            w.set_current_device(SharedString::new());
            w.set_dev_name("No device".into());
            w.set_spots(ModelRc::default());
            w.set_shapes(ModelRc::default());
            w.set_changed(ModelRc::default());
            w.set_editor(EditorState {
                empty: true,
                ..EditorState::default()
            });
            return;
        };
        w.set_current_device(slot.key().into());
        w.set_dev_name(slot.name.clone().into());
        w.set_dev_tech_name(slot.tech_name.clone().into());
        w.set_dev_status_kind(slot.status as i32);
        w.set_dev_status(slot.status_text.clone().into());
        w.set_dev_status_why(slot.status_why.clone().into());
        w.set_unsupported(slot.unsupported);
        w.set_dev_connection(slot.connection.clone().into());
        w.set_preset_label(slot.preset_label.clone().into());
        w.set_preset_temporary(slot.temporary);
        let mut markers = Vec::new();
        if slot.temporary {
            let profile_uses = status
                .profile_id
                .as_ref()
                .and_then(|id| self.data.config.profiles.get(id))
                .and_then(|p| p.entries.get(&slot.slot))
                .map(|e| match e {
                    ic_model::profile::Entry::Preset(id) => id.clone(),
                    ic_model::profile::Entry::NoPresetExceptGlobal => {
                        ic_model::ids::NO_PRESET_EXCEPT_GLOBAL.to_owned()
                    }
                })
                .unwrap_or_else(|| ic_model::ids::NO_PRESET.to_owned());
            markers.push(MarkerItem {
                tone: 1,
                // The Preset button already says "temporary".
                text: format!(
                    "The profile uses “{}”",
                    view::preset_label(&self.data.config, &slot.slot.type_id, &profile_uses)
                )
                .into(),
                tooltip: "A button switched this device's preset for this session. Selecting a profile ends it.".into(),
            });
        }
        if slot.missing_preset {
            markers.push(MarkerItem {
                tone: 3,
                text: "Preset missing".into(),
                tooltip: "The profile names a preset that no longer exists (its file was deleted by hand). Pick a preset in the Preset menu to replace the entry.".into(),
            });
        }
        let last_good = |path: String, what: String| -> Option<MarkerItem> {
            let i = self.data.items.get(&path)?;
            (i.problem.is_some() && i.last_good).then(|| MarkerItem {
                tone: 2,
                text: format!("Using the last good version of {what}").into(),
                tooltip: format!("The file changed on disk and can't be read: {}. The last good version stays in use until you fix or reset it.", i.problem.clone().unwrap_or_default()).into(),
            })
        };
        markers.extend(last_good(
            format!("presets/{}/{}.toml", slot.slot.type_id, slot.preset_id),
            format!("“{}”", slot.preset_label),
        ));
        markers.extend(last_good(
            format!(
                "device-settings/{}/{}.toml",
                slot.slot.type_id, slot.slot.slot
            ),
            "its device settings".into(),
        ));
        if slot.kind == Kind::Controller
            && slot.status == view::StatusKind::Remapped
            && let Some(why) = status.helper_missing.clone()
        {
            markers.push(MarkerItem {
                tone: 2,
                text: "Ghost pad visible".into(),
                tooltip: format!(
                    "Games also see the real controller, silent, next to the remapped one: {why}"
                )
                .into(),
            });
        }
        // Who else uses the preset in effect (SPEC §5.1 Profiles: "Shared with …").
        if let Some(active) = status.profile_id.as_ref() {
            let names = view::slots(&self.data);
            let others: Vec<String> =
                view::preset_users(&self.data.config, &slot.slot.type_id, &slot.preset_id)
                    .into_iter()
                    .filter(|(p, s)| !(p == active && *s == slot.slot))
                    .map(|(p, s)| {
                        if p == *active {
                            names
                                .iter()
                                .find(|x| x.slot == s)
                                .map_or_else(|| s.to_string(), |x| x.name.clone())
                        } else {
                            self.data
                                .config
                                .profiles
                                .get(&p)
                                .map_or(p, |x| x.name.clone())
                        }
                    })
                    .collect();
            if !others.is_empty() {
                let shown = if others.len() > 3 {
                    format!("{} +{}", others[..3].join(", "), others.len() - 3)
                } else {
                    others.join(", ")
                };
                markers.push(MarkerItem {
                    tone: 1,
                    text: format!("Shared with {shown}").into(),
                    tooltip:
                        "Changes here also apply there. You’ll be asked before the first change."
                            .into(),
                });
            }
        }
        if let Some(p) = slot.player {
            markers.push(MarkerItem {
                tone: 0,
                text: format!("Player {p}").into(),
                tooltip: "Games number controllers in the order their virtual pads were created."
                    .into(),
            });
        }
        w.set_dev_markers(self.rows.get("dev-markers", markers));
        w.set_dev_fix_access(slot.no_access && self.install.installed().is_ok());
        w.set_dev_helper_offer(
            slot.kind == Kind::Controller
                && slot.status == view::StatusKind::Remapped
                && status.helper_missing.is_some()
                && self.install.installed().is_ok(),
        );

        let drawing = view::drawing_for(slot);
        let views: Vec<SharedString> = drawing
            .views
            .iter()
            .map(|v| v.name.clone().into())
            .collect();
        let at_view = self.view.min(drawing.views.len().saturating_sub(1));
        w.set_views(
            self.rows
                .get("views", if views.len() > 1 { views } else { Vec::new() }),
        );
        w.set_view(at_view as i32);
        w.set_draw_width(drawing.width as f32);
        w.set_draw_height(drawing.height as f32);
        w.set_generic_drawing(view::generic_drawing(slot));
        let variant = Self::variant(slot);
        let (shapes, spots) = view::view_spots(&self.data, slot, at_view, variant.as_deref());
        w.set_panels(self.rows.get(
            "panels",
            Self::panel_chips(slot, drawing.views.get(at_view)),
        ));
        w.set_shapes(
            self.rows.get(
                "shapes",
                shapes
                    .into_iter()
                    .map(|(d, c)| ShapeItem {
                        d: d.into(),
                        class: match c {
                            ShapeClass::Body => 0,
                            ShapeClass::Well => 1,
                            ShapeClass::Outline => 2,
                        },
                    })
                    .collect::<Vec<_>>(),
            ),
        );
        w.set_spots(
            self.rows.get(
                "spots",
                spots
                    .into_iter()
                    .map(|s| SpotItem {
                        selected: self.selected.as_ref().is_some_and(|sel| {
                            *sel == s.input || sel.ends_with(&format!("/{}", s.input))
                        }),
                        hovered: self.hovered.as_ref() == Some(&s.input),
                        key: s.input.into(),
                        d: s.d.into(),
                        lead: s.lead.into(),
                        name: s.name.into(),
                        value: s.value.into(),
                        badge: s.badge.into(),
                        state: s.state,
                        inside: s.inside,
                        lx: s.label.0 as f32,
                        ly: s.label.1 as f32,
                        lw: s.width as f32,
                        side: match s.side {
                            Side::Left => 0,
                            Side::Right => 1,
                            Side::Center => 2,
                        },
                    })
                    .collect::<Vec<_>>(),
            ),
        );
        w.set_changed(
            self.rows.get(
                "changed",
                view::changed(&self.data, slot)
                    .into_iter()
                    .map(|(key, name, value, badge, state)| ChangedItem {
                        selected: self.selected.as_ref() == Some(&key),
                        key: key.into(),
                        name: name.into(),
                        value: value.into(),
                        badge: badge.into(),
                        state,
                    })
                    .collect::<Vec<_>>(),
            ),
        );
        w.set_settings(self.settings_state(slot, &slots));
        let key = slot.key();
        let lines = |k: &'static str, l: &std::collections::VecDeque<(String, String)>| {
            self.rows.get(
                k,
                l.iter()
                    .filter(|(s, _)| self.test_all || *s == key)
                    .map(|(_, t)| SharedString::from(t.as_str()))
                    .collect::<Vec<_>>(),
            )
        };
        w.set_test_raw(lines("test.raw", &self.test_raw));
        w.set_test_emitted(lines("test.emitted", &self.test_emitted));
        w.set_test_all(self.test_all);
        w.set_test_frozen(self.test_frozen);
        w.set_find_on(slot.connected);
        w.set_takes_keys(
            slot.kind == Kind::Keyboard
                || slot
                    .definition
                    .is_some_and(|d| d.roles.values().any(|r| r.variants.is_some())),
        );
        w.set_focus_request(self.focus_request);
        w.set_find_request(self.find_request);
        match &self.live {
            Some((name, text, would)) => {
                w.set_live_name(name.clone().into());
                w.set_live_text(text.clone().into());
                w.set_live_would(*would);
            }
            None => w.set_live_name(SharedString::new()),
        }
        w.set_find_hint(
            if slot.connected {
                "Press a button on the device to select it"
            } else {
                "Not connected: click a button to edit it"
            }
            .into(),
        );
        w.set_toast_action(self.toast_action.clone().into());
        w.set_editor(match &self.selected {
            None => EditorState {
                empty: true,
                footer: format!("Changes apply instantly · preset “{}”", slot.preset_label).into(),
                ..EditorState::default()
            },
            Some(input) => self.editor_state(slot, input),
        });
    }

    /// The Device settings view (SPEC §4.2, §5.1 DPI).
    fn settings_state(&self, slot: &Slot, all: &[Slot]) -> SettingsState {
        let config = &self.data.config;
        let ds = config.device_settings.get(&slot.slot);
        let dpi = slot.definition.and_then(|d| d.dpi.as_ref());
        let custom = ds.and_then(|d| d.dpi_stages.clone());
        // The automatic first stage shows the DPI read from the mouse when the service reports
        // it (ROADMAP M4 step 1c); 1800 until then.
        let stages: Vec<i32> = custom
            .clone()
            .unwrap_or_else(|| vec![1800])
            .into_iter()
            .map(|v| i32::try_from(v).unwrap_or(0))
            .collect();
        let n = stages.len();
        let preset = (slot.preset_id != ic_model::ids::NO_PRESET
            && slot.preset_id != ic_model::ids::NO_PRESET_EXCEPT_GLOBAL)
            .then(|| config.preset(&slot.slot.type_id, &slot.preset_id))
            .flatten();
        let start = preset.and_then(|p| p.start_dpi_stage);
        let mut start_options = vec!["Mouse's own DPI".to_owned()];
        start_options.extend((1..=n.max(start.unwrap_or(0) as usize)).map(|i| {
            if i > n {
                format!("Stage {i} (missing: uses the last stage)")
            } else {
                format!("Stage {i}")
            }
        }));
        let globals: Vec<ChangedItem> = ds
            .map(|d| {
                d.global_buttons
                    .iter()
                    .map(|(k, m)| {
                        let key = k.to_string();
                        let default = view::default_label(slot.definition, &key);
                        ChangedItem {
                            name: view::input_name(slot.definition, &key).into(),
                            value: crate::labels::action_label(&m.action, &default, &|_, id| {
                                id.to_owned()
                            })
                            .into(),
                            key: key.into(),
                            badge: SharedString::new(),
                            state: 2,
                            selected: false,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let inactive: Vec<String> = config
            .profiles
            .values()
            .filter(|p| !p.entries.contains_key(&slot.slot))
            .map(|p| format!("{} (No preset)", p.name))
            .collect();
        let path = format!(
            "device-settings/{}/{}.toml",
            slot.slot.type_id, slot.slot.slot
        );
        let error = self
            .data
            .items
            .get(&path)
            .and_then(|i| i.problem.clone())
            .unwrap_or_default();
        let problem = if error.is_empty() {
            String::new()
        } else {
            "This device’s settings file can’t be read: its name, Global buttons and DPI stages can’t be used. It stays read-only here.".to_owned()
        };
        let _ = all;
        SettingsState {
            can_export: ds.is_some_and(|d| !d.is_default()),
            name: ds.and_then(|d| d.name.clone()).unwrap_or_default().into(),
            placeholder: if slot.tech_name.is_empty() { slot.name.clone() } else { slot.tech_name.clone() }.into(),
            identify: slot.connected && slot.kind == Kind::Controller,
            dpi_shown: dpi.is_some(),
            dpi_custom: custom.is_some(),
            dpi_now: slot.dpi.map_or(0, |d| i32::try_from(d).unwrap_or(0)),
            connected: slot.connected,
            stages: self.rows.get("settings.stages", stages),
            dpi_min: dpi.map_or(100, |d| i32::try_from(d.min).unwrap_or(100)),
            dpi_max: dpi.map_or(16000, |d| i32::try_from(d.max).unwrap_or(16000)),
            dpi_step: dpi.map_or(50, |d| i32::try_from(d.step).unwrap_or(50)),
            dpi_note: "One automatic stage: the DPI read from the mouse when it connected. It isn't saved until you edit the stages.".into(),
            start_shown: dpi.is_some() && preset.is_some(),
            start_title: preset.map(|p| format!("Starting stage for preset “{}”", p.name)).unwrap_or_default().into(),
            start_options: self.rows.get("settings.start-options", start_options.iter().map(|o| SharedString::from(o.as_str())).collect::<Vec<_>>()),
            start: match start {
                None => "Mouse's own DPI".into(),
                Some(i) => start_options.get(i as usize).cloned().unwrap_or_default().into(),
            },
            globals_note: if globals.is_empty() || inactive.is_empty() { SharedString::new() } else { format!("Not active in: {}", editor::limit_names(&inactive, 3)).into() },
            globals: self.rows.get("settings.globals", globals),
            slot_text: format!(
                "Slot {} of {}. Identical devices are told apart by connection order: the first one connected fills slot 1.{}",
                slot.slot.slot,
                slot.definition.map_or_else(|| slot.name.clone(), |d| d.name.clone()),
                if slot.connected {
                    ""
                } else if self.pad_kept(slot) {
                    " Its virtual pad is kept while it is away: games still see its controller."
                } else {
                    " Known through its device settings or profile entries."
                }
            )
            .into(),
            can_forget: !slot.connected,
            can_release: !slot.connected && self.pad_kept(slot),
            problem: problem.into(),
            problem_path: path.clone().into(),
            problem_error: error.into(),
        }
    }

    fn editor_state(&self, slot: &Slot, input: &str) -> EditorState {
        let mut e = editor::state(&self.data, slot, input);
        if self
            .key_pending
            .as_ref()
            .is_some_and(|(s, i)| *s == slot.key() && i == input)
        {
            e.tile = 1;
            e.keys.clear();
        }
        let (m, _) = view::mapping_for(&self.data.config, slot, input);
        let model = |k: &'static str, v: Vec<String>| {
            self.rows
                .get(k, v.into_iter().map(SharedString::from).collect::<Vec<_>>())
        };
        let (iv_title, iv_fixed, iv_ms, iv_min, iv_max, iv_hint) =
            e.interval.clone().unwrap_or_default();
        EditorState {
            empty: false,
            title: e.title.into(),
            default_text: e.default_text.into(),
            footer: e.footer.into(),
            mode: e.mode,
            lock_text: e.lock_text.into(),
            // Devices tab only: the Presets tab edits the preset, not a slot.
            global_shown: e.global_shown && self.tab != 2,
            global_on: e.global_on,
            action: e.tile as i32,
            dpi_allowed: e.dpi_allowed,
            no_macros: self.data.config.macros.is_empty(),
            can_reset: e.can_reset,
            keys: model("editor.keys", e.keys),
            capturing: self
                .capture
                .as_ref()
                .is_some_and(|c| c.slot != "macro" && c.slot != "settings"),
            capture_mods: self
                .capture
                .as_ref()
                .map_or_else(String::new, |c| {
                    c.held()
                        .iter()
                        .map(|k| crate::labels::code_label(*k))
                        .collect::<Vec<_>>()
                        .join("+")
                })
                .into(),
            keylist: self.keylist.is_some(),
            keylist_rows: self.rows.get(
                "editor.keylist-rows",
                if self.keylist.is_some() {
                    crate::keylist::search(&self.keylist_query)
                        .into_iter()
                        .flat_map(|(g, keys)| {
                            std::iter::once(KeyRow {
                                group: g.to_uppercase().into(),
                                ..KeyRow::default()
                            })
                            .chain(keys.into_iter().map(|k| KeyRow {
                                group: SharedString::new(),
                                label: k.label.into(),
                                alias: k.alias.into(),
                                code: k.code.name().unwrap_or_default().into(),
                            }))
                        })
                        .collect::<Vec<_>>()
                } else {
                    Vec::new()
                },
            ),
            keylist_mods: self
                .rows
                .get("editor.keylist-mods", self.keylist_mods.to_vec()),
            value_label: e.value_label.into(),
            options: model("editor.options", e.options),
            option: e.option.into(),
            global_note: e.global_note.clone().into(),
            replaced: e.replaced.clone().into(),
            scope: e.scope,
            switch_modes: model("editor.switch-modes", e.modes),
            switch_mode: e.mode_label.into(),
            fixed_shown: !e.targets.is_empty(),
            target_options: model("editor.targets", e.targets),
            target: e.target.into(),
            cycle_shown: e.cycle.is_some(),
            cycle: model("editor.cycle", e.cycle.unwrap_or_default()),
            cycle_add: model("editor.cycle-add", e.cycle_add),
            restored: self.restored.clone().into(),
            behaviours: self.rows.get(
                "editor.behaviours",
                e.behaviours
                    .into_iter()
                    .map(|(b, on)| {
                        let (name, desc) = editor::behaviour_text(b, &m.action);
                        let (tl_in, tl_out) = editor::timeline(b);
                        BehItem {
                            name: name.into(),
                            desc: desc.into(),
                            on,
                            info: b.repeats(),
                            tl_in: tl_in.into(),
                            tl_out: tl_out.into(),
                            value: b as i32,
                        }
                    })
                    .collect::<Vec<_>>(),
            ),
            interval_shown: e.interval.is_some(),
            interval_title: iv_title.into(),
            interval_fixed: iv_fixed,
            interval_ms: iv_ms.into(),
            interval_min: iv_min.into(),
            interval_max: iv_max.into(),
            interval_hint: iv_hint.into(),
            trigger_shown: e.trigger.is_some(),
            trigger: e.trigger.as_ref().map_or(50, |t| i32::from(t.0)),
            trigger_hint: e.trigger.map(|t| t.1).unwrap_or_default().into(),
            callouts: self.rows.get(
                "editor.callouts",
                e.callouts
                    .into_iter()
                    .map(|(tone, text)| Callout {
                        tone,
                        text: text.into(),
                        action: SharedString::new(),
                    })
                    .chain(slot.pointer_hint.then(|| Callout {
                        tone: 1,
                        text: editor::pointer_hint(slot).into(),
                        action: POINTER_HINT_OK.into(),
                    }))
                    .collect::<Vec<_>>(),
            ),
        }
    }

    /// The selected slot, and the slots shown.
    pub fn target_slot(&self) -> Option<(Slot, Vec<Slot>)> {
        let (slots, at) = self.slots();
        Some((slots.get(at?)?.clone(), slots))
    }

    /// What the drawing and the editor work on: the selected device, or in the Presets tab the
    /// selected preset as a slot that is never connected.
    pub fn edited_slot(&self) -> Option<Slot> {
        if self.tab == 2 {
            let (t, id) = self.preset_sel.as_ref()?;
            return Some(view::preset_slot(&self.data, t, id));
        }
        let (slots, at) = self.slots();
        slots.into_iter().nth(at?)
    }

    /// A slot by key: the edited one (maybe the Presets tab's stand-in), else a known slot.
    pub fn slot_by_key(&self, key: &str) -> Option<Slot> {
        self.edited_slot()
            .filter(|s| s.key() == key)
            .or_else(|| view::slots(&self.data).into_iter().find(|s| s.key() == key))
    }

    /// The edited slot and the selected button.
    pub fn target(&self) -> Option<(Slot, String)> {
        Some((self.edited_slot()?, self.selected.clone()?))
    }

    /// Sends one user action to the service (ADR 0022), without a toast: its request id.
    pub fn send_edit_id(&mut self, client: &Client, edit: crate::edit::Edit) -> Option<u64> {
        self.toast_focus = edit.focus.clone();
        client.send(Request::Apply {
            label: edit.label,
            focus: edit.focus,
            changes: edit.changes,
        })
    }

    /// Sends one user action to the service (ADR 0022) and shows its toast.
    pub fn send_edit(&mut self, client: &Client, edit: crate::edit::Edit, place: &str) {
        let label = edit.label.clone();
        let sent = self.send_edit_id(client, edit);
        if sent.is_some() {
            self.show_toast(format!("{label} · {place}"), "Undo");
        } else {
            self.show_toast("The service isn't running: nothing was changed".into(), "");
        }
    }

    pub fn undo_redo(&mut self, client: &Client, undo: bool) {
        self.undoing = Some(undo);
        client.send(if undo { Request::Undo } else { Request::Redo });
    }

    pub fn show_toast(&mut self, text: String, action: &str) {
        self.toast = text;
        self.toast_action = action.into();
        self.toast_until = Some(std::time::Instant::now() + std::time::Duration::from_millis(4500));
    }

    /// Clears the toast once its time is up; returns whether it did.
    pub fn expire_toast(&mut self) -> bool {
        if self
            .toast_until
            .is_some_and(|t| std::time::Instant::now() >= t)
        {
            self.toast.clear();
            self.toast_action.clear();
            self.toast_until = None;
            return true;
        }
        false
    }

    /// The connected devices that lack access (SPEC §6.3 *Fix device access*), by name.
    fn no_access(&self) -> Vec<String> {
        view::slots(&self.data)
            .into_iter()
            .filter(|s| s.no_access)
            .map(|s| s.name)
            .collect()
    }

    pub fn banner(&self) -> BannerInfo {
        if let Some(v) = &self.other_version {
            return BannerInfo {
                shown: true,
                warning: false,
                title: format!(
                    "The service runs another version ({v}); this window is {}.",
                    ic_ipc::APP_VERSION
                )
                .into(),
                detail:
                    "An update didn't finish. Nothing here applies until both run the same version."
                        .into(),
                action: "Finish update".into(),
            };
        }
        match &self.problem {
            Some(Some(_)) => BannerInfo {
                shown: true,
                warning: false,
                title: "The remapping service isn't running.".into(),
                detail: "Your devices behave as without the app, and nothing you change here applies until it runs.".into(),
                action: "Start".into(),
            },
            _ => {
                let names = self.no_access();
                if names.is_empty() || self.install.installed().is_err() {
                    return BannerInfo::default();
                }
                BannerInfo {
                    shown: true,
                    warning: true,
                    title: format!("The app can’t access some devices: {}.", names.join(", "))
                        .into(),
                    detail: "Device access needs a system rule, installed once with your password."
                        .into(),
                    action: "Fix device access".into(),
                }
            }
        }
    }

    /// Takes what the connection reports; returns whether to render again.
    pub fn incoming(&mut self, msg: Incoming, client: &Client) -> bool {
        match msg {
            Incoming::Connected {
                service_version,
                same,
            } => {
                self.problem = Some(None);
                self.other_version = (!same).then_some(service_version);
                if same {
                    self.ask(client, Request::Config, Pending::Config);
                    self.ask(client, Request::Status, Pending::Status);
                    // Generic types' definitions (SPEC §6.5), also pushed when they change.
                    self.ask(client, Request::Definitions, Pending::Other);
                    // Press to find and the live strip (SPEC §5.1, §7.2); never logged (ADR 0019).
                    self.ask(
                        client,
                        Request::Subscribe {
                            inputs: true,
                            outputs: true,
                        },
                        Pending::Other,
                    );
                }
            }
            Incoming::Lost(why) => {
                self.problem = Some(Some(why));
                // The service ends a GUI recording with the connection.
                self.mac.recording = None;
                // The service ends capture with the connection.
                self.capture = None;
                self.capture_sent = false;
            }
            Incoming::Response { id, result } => {
                let what = self.pending.remove(&id).unwrap_or(Pending::Other);
                match &result {
                    Ok(Reply::Applied { versions }) => {
                        self.macro_saved(client, id, Ok(versions.as_slice()))
                    }
                    Err(e) => self.macro_saved(client, id, Err(e.message.as_str())),
                    _ => {}
                }
                if what == Pending::Record
                    && let Err(e) = &result
                {
                    self.recording_refused(e.message.clone());
                    return true;
                }
                if what == Pending::Import {
                    self.imported(client, result.as_ref());
                    return true;
                }
                if what == Pending::Restore {
                    self.restored(client, result.as_ref());
                    return true;
                }
                if matches!(what, Pending::CursorLive | Pending::CursorFinal) {
                    self.cursor_read(
                        what == Pending::CursorFinal,
                        result.as_ref().ok().and_then(|r| match r {
                            Reply::Cursor { x, y } => Some((*x, *y)),
                            _ => None,
                        }),
                        result.as_ref().err().map(|e| e.message.clone()),
                    );
                    return true;
                }
                match result {
                    Ok(Reply::Config { items }) => {
                        self.data.set_items(items);
                        self.refresh_hidden(client);
                        self.sync_macros();
                        self.check_recovery();
                    }
                    Ok(Reply::Recorded { macro_toml }) => self.recorded(&macro_toml, None),
                    Ok(Reply::Status(s)) => self.data.status = Some(s),
                    Ok(Reply::AllDevices { devices }) => self.hidden = devices,
                    Ok(Reply::Backups { backups }) => {
                        self.sharing.backups = backups;
                        self.sharing.backups_error.clear();
                    }
                    Err(e) if what == Pending::Backups => self.sharing.backups_error = e.message,
                    Ok(Reply::Definitions { types }) => self
                        .data
                        .set_service_definitions(types.into_iter().map(|t| (t.type_id, t.toml))),
                    // SPEC §5.2: each undo or redo says what it did.
                    Ok(Reply::Undone { label, focus }) => {
                        self.toast_focus = focus;
                        match self.undoing.take() {
                            Some(false) => self.show_toast(format!("Redone: {label}"), "Undo"),
                            _ => self.show_toast(format!("Undone: {label}"), "Redo"),
                        }
                    }
                    Ok(_) => {}
                    Err(e) if e.code == ErrorCode::Conflict => {
                        self.show_toast(e.message, "");
                        self.ask(client, Request::Config, Pending::Config);
                    }
                    Err(e) => self.show_toast(e.message, ""),
                }
                let _ = what;
            }
            // Devices come and go with a new state: the hidden ones too.
            Incoming::Event(Event::State(s)) => {
                self.data.status = Some(s);
                self.refresh_hidden(client);
            }
            Incoming::Event(Event::DefinitionsChanged { types }) => self
                .data
                .set_service_definitions(types.into_iter().map(|t| (t.type_id, t.toml))),
            Incoming::Event(Event::ConfigChanged { items, removed }) => {
                self.data.update_items(items, &removed);
                self.refresh_hidden(client);
                self.sync_macros();
            }
            Incoming::Event(Event::RecordingEnded { macro_toml, why }) => {
                self.recorded(&macro_toml, Some(why));
            }
            Incoming::Event(Event::CaptureEnded { timed_out }) => {
                if self.capture_sent {
                    self.capture = None;
                    self.capture_sent = false;
                    self.show_toast(
                        if timed_out {
                            "No key captured"
                        } else {
                            "Key capture stopped"
                        }
                        .into(),
                        "",
                    );
                }
            }
            Incoming::Event(_) => return false,
        }
        true
    }

    /// A preset edit that needs the shared-preset dialog first (SPEC §5.1 Profiles): the
    /// preset in effect has other uses, and wasn't answered "everywhere" in this session.
    pub fn shared_edit(
        &self,
        slot: &Slot,
        input: &str,
        mapping: &ic_model::mapping::Mapping,
        label: &str,
    ) -> Option<SharedEdit> {
        let type_id = &slot.slot.type_id;
        if self
            .dont_ask
            .contains(&(type_id.clone(), slot.preset_id.clone()))
        {
            return None;
        }
        let active = self.data.status.as_ref()?.profile_id.clone()?;
        let users = view::preset_users(&self.data.config, type_id, &slot.preset_id);
        let others: Vec<&(String, ic_model::ids::SlotRef)> = users
            .iter()
            .filter(|(p, s)| !(*p == active && *s == slot.slot))
            .collect();
        if others.is_empty() {
            return None;
        }
        let slots = view::slots(&self.data);
        let slot_name = |s: &ic_model::ids::SlotRef| {
            slots
                .iter()
                .find(|x| x.slot == *s)
                .map_or_else(|| s.to_string(), |x| x.name.clone())
        };
        let profile_name = |id: &str| {
            self.data
                .config
                .profiles
                .get(id)
                .map_or_else(|| id.to_owned(), |p| p.name.clone())
        };
        // The Presets tab: no profile or slot in view (SPEC §5.1).
        if self.tab == 2 {
            let listed: Vec<String> = users
                .iter()
                .map(|(p, s)| format!("{} ({})", profile_name(p), slot_name(s)))
                .collect();
            return Some(SharedEdit {
                slot: slot.key(),
                input: input.to_owned(),
                mapping: mapping.clone(),
                label: label.to_owned(),
                others: listed,
                uses: users.len(),
                suffix: "copy".into(),
                copy_title: "Make a copy".into(),
                copy_detail: format!(
                    "Creates “{} (copy)” with your change, assigned nowhere. Every profile keeps the original.",
                    slot.preset_label
                ),
                unassigned: true,
                temporary: false,
            });
        }
        // Active only as a temporary preset (SPEC §5.1 Profiles).
        if slot.temporary {
            let listed: Vec<String> = others
                .iter()
                .map(|(p, s)| format!("{} ({})", profile_name(p), slot_name(s)))
                .collect();
            return Some(SharedEdit {
                slot: slot.key(),
                input: input.to_owned(),
                mapping: mapping.clone(),
                label: label.to_owned(),
                others: listed,
                uses: users.len(),
                suffix: "copy".into(),
                copy_title: "Make a copy".into(),
                copy_detail: format!(
                    "Creates “{} (copy)” with your change and makes it the temporary preset. The profile isn’t changed.",
                    slot.preset_label
                ),
                unassigned: true,
                temporary: true,
            });
        }
        let same_profile_only = others.iter().all(|(p, _)| *p == active);
        let listed: Vec<String> = others
            .iter()
            .map(|(p, s)| {
                if *p == active {
                    slot_name(s)
                } else {
                    let twice = users.iter().filter(|(q, _)| q == p).count() > 1;
                    if twice {
                        format!("{} ({})", profile_name(p), slot_name(s))
                    } else {
                        profile_name(p)
                    }
                }
            })
            .collect();
        let active_name = profile_name(&active);
        let (suffix, copy_title, copy_detail) = if same_profile_only {
            (
                slot.name.clone(),
                format!("Make a copy for {} only", slot.name),
                format!(
                    "Creates “{} ({})” with your change, used only by {} in “{active_name}”. The other uses keep the original.",
                    slot.preset_label, slot.name, slot.name
                ),
            )
        } else {
            (
                active_name.clone(),
                format!("Make a copy for “{active_name}” only"),
                format!(
                    "Creates “{} ({active_name})” with your change, used only by {} in this profile. The other uses keep the original.",
                    slot.preset_label, slot.name
                ),
            )
        };
        Some(SharedEdit {
            slot: slot.key(),
            input: input.to_owned(),
            mapping: mapping.clone(),
            label: label.to_owned(),
            others: listed,
            uses: users.len(),
            suffix,
            copy_title,
            copy_detail,
            unassigned: false,
            temporary: false,
        })
    }

    fn profile_name(&self, id: &str) -> String {
        self.data
            .config
            .profiles
            .get(id)
            .map_or_else(|| id.to_owned(), |p| p.name.clone())
    }

    pub(crate) fn slot_name(&self, slot: &ic_model::ids::SlotRef) -> String {
        view::slots(&self.data)
            .into_iter()
            .find(|s| s.slot == *slot)
            .map_or_else(|| slot.to_string(), |s| s.name)
    }

    /// "Side 3 · Action games" or "M1 · Global button of G910" for a button that points at a
    /// deleted item.
    pub(crate) fn use_label(&self, u: &ic_model::delete::ButtonUse) -> String {
        use ic_model::delete::ButtonPlace;
        let input = u.input.to_string();
        match &u.place {
            ButtonPlace::Preset { type_id, id } => {
                let def = view::preset_slot(&self.data, type_id, id).definition;
                format!(
                    "{} · {}",
                    view::input_name(def, &input),
                    view::preset_label(&self.data.config, type_id, id)
                )
            }
            ButtonPlace::GlobalButton(slot) => {
                let def = view::preset_slot(&self.data, &slot.type_id, ic_model::ids::NO_PRESET)
                    .definition;
                format!(
                    "{} · Global button of {}",
                    view::input_name(def, &input),
                    self.slot_name(slot)
                )
            }
        }
    }

    /// The open dialog's texts (mockup v4 `dForget`, `dRelease`, `dShared`, rename).
    fn dialog_info(&self) -> DialogInfo {
        let Some(d) = &self.dialog else {
            return DialogInfo::default();
        };
        if matches!(d, Dialog::Install) {
            return self.install.dialog_info(
                |v| {
                    self.rows.get(
                        "dialog.notes",
                        v.into_iter().map(SharedString::from).collect::<Vec<_>>(),
                    )
                },
                |v| self.rows.get("dialog.checks", v),
            );
        }
        if let Some(info) = self.sharing_dialog(d) {
            return info;
        }
        // One dialog at a time: its notes are one list.
        let model = |v: Vec<String>| {
            self.rows.get(
                "dialog.notes",
                v.into_iter().map(SharedString::from).collect::<Vec<_>>(),
            )
        };
        match d {
            Dialog::Shared(e) => {
                let preset = self
                    .slot_by_key(&e.slot)
                    .map(|s| s.preset_label)
                    .unwrap_or_default();
                return DialogInfo {
                    shown: true,
                    title: if e.temporary {
                        format!("“{preset}” is a temporary preset used elsewhere")
                    } else {
                        format!("“{preset}” is used in {} places", e.uses)
                    }
                    .into(),
                    summary: format!(
                        "Your change to {} would also apply to: {}.",
                        e.label.split(" → ").next().unwrap_or_default(),
                        e.others.join(", ")
                    )
                    .into(),
                    choices: self.rows.get("dialog.choices", vec![
                        DialogChoice {
                            title: e.copy_title.clone().into(),
                            badge: "safest".into(),
                            detail: e.copy_detail.clone().into(),
                        },
                        DialogChoice {
                            title: format!("Apply everywhere it’s used ({})", e.uses).into(),
                            badge: SharedString::new(),
                            detail: format!("Edits “{preset}” itself. You won’t be asked again for this preset until you close the window.").into(),
                        },
                    ]),
                    foot: "Cancel discards the change.".into(),
                    notes: model(Vec::new()),
                    ..DialogInfo::default()
                };
            }
            Dialog::ConvertPick {
                id,
                type_id,
                targets,
            } => {
                let name = view::preset_label(&self.data.config, type_id, id);
                return DialogInfo {
                    shown: true,
                    title: format!("Convert “{name}” to…").into(),
                    summary: "Creates a new preset for the device you pick; the original doesn’t change. Inputs are matched by their standard role.".into(),
                    choices: self.rows.get("dialog.choices", 
                        targets
                            .iter()
                            .map(|(_, n)| DialogChoice {
                                title: n.clone().into(),
                                badge: SharedString::new(),
                                detail: SharedString::new(),
                            })
                            .collect::<Vec<_>>(),
                    ),
                    notes: model(Vec::new()),
                    ..DialogInfo::default()
                };
            }
            Dialog::ConvertPreview {
                type_id,
                id,
                target,
            } => {
                let from = view::preset_slot(&self.data, type_id, id);
                let to = view::preset_slot(&self.data, target, ic_model::ids::NO_PRESET);
                let names = |def: Option<&ic_definitions::Definition>, ids: &[String]| {
                    let n: Vec<String> = ids.iter().map(|i| view::input_name(def, i)).collect();
                    if n.len() > 6 {
                        format!("{} +{}", n[..6].join(", "), n.len() - 6)
                    } else {
                        n.join(", ")
                    }
                };
                return match self.conversion(type_id, id, target) {
                    Ok(c) => {
                        let converted: Vec<String> =
                            c.converted.iter().map(|(a, _)| a.clone()).collect();
                        let group = |title: &str, list: String, n: usize| {
                            format!(
                                "{title} ({n}): {}",
                                if n == 0 { "none".to_owned() } else { list }
                            )
                        };
                        DialogInfo {
                            shown: true,
                            title: format!("Convert “{}” to {}", from.preset_label, to.name).into(),
                            summary: format!(
                                "Creates “{}” for {}. Mappings, behaviours, intervals and trigger press points carry over.",
                                c.preset.name, to.name
                            )
                            .into(),
                            warn: if c.not_on_new.is_empty() {
                                SharedString::new()
                            } else {
                                group(
                                    "Not on the new device, dropped",
                                    names(from.definition, &c.not_on_new),
                                    c.not_on_new.len(),
                                )
                                .into()
                            },
                            notes: model(vec![
                                group("Converted", names(from.definition, &converted), converted.len()),
                                group(
                                    "New on this device, at Default",
                                    names(to.definition, &c.new_on_device),
                                    c.new_on_device.len(),
                                ),
                                group(
                                    "Reset to Default",
                                    names(from.definition, &c.reset),
                                    c.reset.len(),
                                ),
                            ]),
                            confirm: format!("Create “{}”", c.preset.name).into(),
                            ..DialogInfo::default()
                        }
                    }
                    Err(e) => DialogInfo {
                        shown: true,
                        title: "Can’t convert".into(),
                        summary: e.into(),
                        notes: model(Vec::new()),
                        ..DialogInfo::default()
                    },
                };
            }
            Dialog::DeletePreset { type_id, id } => {
                let config = &self.data.config;
                let uses = ic_model::delete::preset_uses(config, type_id, id);
                let name = view::preset_label(config, type_id, id);
                let mut list: Vec<String> = uses
                    .profiles
                    .iter()
                    .map(|(p, slot)| {
                        let globals = config
                            .device_settings
                            .get(slot)
                            .is_some_and(|d| !d.global_buttons.is_empty());
                        format!(
                            "Profile “{}” ({}) → {}",
                            self.profile_name(p),
                            self.slot_name(slot),
                            if globals {
                                "No preset (except Global buttons)"
                            } else {
                                "No preset"
                            }
                        )
                    })
                    .collect();
                list.extend(
                    uses.fixed
                        .iter()
                        .map(|u| format!("{} switches to it → unbound", self.use_label(u))),
                );
                list.extend(uses.cycles.iter().map(|u| {
                    format!(
                        "{} cycles through it → removed from the list",
                        self.use_label(u)
                    )
                }));
                let more = list.len().saturating_sub(6);
                list.truncate(6);
                if more > 0 {
                    list.push(format!("+{more} more"));
                }
                let mut notes = list;
                let temp: Vec<String> = view::slots(&self.data)
                    .into_iter()
                    .filter(|s| s.temporary && s.slot.type_id == *type_id && s.preset_id == *id)
                    .map(|s| s.name)
                    .collect();
                if !temp.is_empty() {
                    notes.push(format!(
                        "It is the temporary preset of {}: deleting it ends that, and the device goes back to the profile’s preset.",
                        temp.join(", ")
                    ));
                }
                notes.push(
                    "A list left empty is flagged by the “no way back” warning. You can undo this."
                        .into(),
                );
                return DialogInfo {
                    shown: true,
                    title: format!("Delete preset “{name}”?").into(),
                    summary: if uses.in_use() {
                        "It is in use:"
                    } else {
                        "It isn’t used anywhere."
                    }
                    .into(),
                    notes: model(notes),
                    confirm: if !uses.profiles.is_empty() {
                        "Switch them to No preset and delete"
                    } else if uses.in_use() {
                        "Unbind from all buttons and delete"
                    } else {
                        "Delete"
                    }
                    .into(),
                    danger: true,
                    ..DialogInfo::default()
                };
            }
            Dialog::DeleteProfile(id) => {
                let config = &self.data.config;
                let uses = ic_model::delete::profile_uses(config, id);
                let active = self.data.status.as_ref().and_then(|s| s.profile_id.clone());
                let mut summary = "Its presets are kept.".to_owned();
                if active.as_deref() == Some(id.as_str())
                    && let Some(next) = ic_model::delete::profile_after(config, id)
                {
                    summary.push_str(&format!(
                        " It is the active profile: the app switches to the next one in the list, “{}”.",
                        self.profile_name(&next)
                    ));
                }
                let mut notes: Vec<String> = uses
                    .fixed
                    .iter()
                    .map(|u| format!("{} → unbound", self.use_label(u)))
                    .collect();
                notes.extend(
                    uses.cycles
                        .iter()
                        .map(|u| format!("{} → removed from its cycle list", self.use_label(u))),
                );
                let last = ic_model::delete::delete_profile(config, id, active.as_deref()).is_err();
                if last {
                    notes.push("The last profile can’t be deleted.".into());
                }
                return DialogInfo {
                    shown: true,
                    title: format!("Delete profile “{}”?", self.profile_name(id)).into(),
                    summary: summary.into(),
                    notes: model(notes),
                    confirm: if last {
                        SharedString::new()
                    } else if uses.in_use() {
                        "Unbind from all buttons and delete".into()
                    } else {
                        "Delete".into()
                    },
                    danger: true,
                    ..DialogInfo::default()
                };
            }
            Dialog::RenamePreset { type_id, id, text } => {
                let error = if text.trim().is_empty() {
                    "The name can't be empty.".to_owned()
                } else {
                    crate::edit::rename_preset(&self.data, type_id, id, text)
                        .err()
                        .unwrap_or_default()
                };
                return DialogInfo {
                    shown: true,
                    title: "Rename preset".into(),
                    field: "Preset name".into(),
                    field_text: text.clone().into(),
                    field_error: error.into(),
                    notes: model(vec![
                        "Names are unique (ignoring case), at most 64 characters.".into(),
                        "Renaming a shared preset never asks: it renames it everywhere.".into(),
                    ]),
                    confirm: "Rename".into(),
                    ..DialogInfo::default()
                };
            }
            Dialog::Leave(_) => {
                let name = self
                    .mac
                    .draft
                    .as_ref()
                    .map(|d| d.current.name.clone())
                    .unwrap_or_default();
                return DialogInfo {
                    shown: true,
                    title: "Unsaved changes".into(),
                    summary: format!("“{name}” has unsaved changes. Save them before leaving?")
                        .into(),
                    choices: self.rows.get(
                        "dialog.choices",
                        vec![
                            DialogChoice {
                                title: "Save".into(),
                                badge: SharedString::new(),
                                detail: "Saves the macro, then goes on.".into(),
                            },
                            DialogChoice {
                                title: "Discard".into(),
                                badge: SharedString::new(),
                                detail: "Drops the changes made since it was last saved.".into(),
                            },
                        ],
                    ),
                    cancel: "Keep editing".into(),
                    notes: model(Vec::new()),
                    ..DialogInfo::default()
                };
            }
            Dialog::MacroChanged(why) => {
                let name = self
                    .mac
                    .draft
                    .as_ref()
                    .map(|d| d.current.name.clone())
                    .unwrap_or_default();
                return DialogInfo {
                    shown: true,
                    title: "The macro changed since you opened it".into(),
                    summary: format!("{why}. Replace it with your draft, or keep both?").into(),
                    choices: self.rows.get("dialog.choices", vec![
                        DialogChoice {
                            title: "Replace".into(),
                            badge: SharedString::new(),
                            detail: "Your draft replaces the macro as it is now, when you save.".into(),
                        },
                        DialogChoice {
                            title: "Keep both".into(),
                            badge: SharedString::new(),
                            detail: format!("Your draft becomes a new macro, “{name} (recovered)”, when you save.").into(),
                        },
                    ]),
                    cancel: "Keep editing".into(),
                    notes: model(Vec::new()),
                    ..DialogInfo::default()
                };
            }
            Dialog::RestoreDraft(r) => {
                let path = ic_model::ids::ItemPath::Macro { id: r.id.clone() }.path();
                let now = self.data.items.get(&path).map(|i| i.version);
                let n = r.draft.steps.len();
                let (note, choices) = match (r.base, now) {
                    (Some(_), None) => (
                        format!("The macro was deleted since: your draft comes back as a new macro, “{} (recovered)”.", r.draft.name),
                        vec![("Restore", "Opens the draft. Save it to keep it.")],
                    ),
                    (Some(b), Some(v)) if b != v => (
                        "The macro was changed since (e.g. by an import). Replace it with your draft, or keep both?".to_owned(),
                        vec![
                            ("Replace", "Opens your draft in place of the macro. Save it to keep it."),
                            ("Keep both", "Opens your draft as a new macro. Save it to keep it."),
                        ],
                    ),
                    _ => (String::new(), vec![("Restore", "Opens the draft. Save it to keep it.")]),
                };
                return DialogInfo {
                    shown: true,
                    title: "Restore your unsaved macro?".into(),
                    summary: format!(
                        "The app closed while “{}” had unsaved changes ({n} step{}, changed {}).",
                        r.draft.name,
                        if n == 1 { "" } else { "s" },
                        r.age(crate::recovery::now())
                    )
                    .into(),
                    notes: model(if note.is_empty() {
                        Vec::new()
                    } else {
                        vec![note]
                    }),
                    choices: self.rows.get(
                        "dialog.choices",
                        choices
                            .into_iter()
                            .map(|(t, d)| DialogChoice {
                                title: t.into(),
                                badge: SharedString::new(),
                                detail: d.into(),
                            })
                            .collect::<Vec<_>>(),
                    ),
                    cancel: "Discard".into(),
                    ..DialogInfo::default()
                };
            }
            Dialog::DeleteMacro(id) => {
                let users = self.macro_users(id);
                let mut notes: Vec<String> = users.iter().map(|(l, _)| l.clone()).collect();
                let more = notes.len().saturating_sub(6);
                notes.truncate(6);
                if more > 0 {
                    notes.push(format!("+{more} more"));
                }
                if !users.is_empty() {
                    notes.push("Unbinding resets those buttons to Default; a Global button is turned off instead. You can undo this.".into());
                }
                return DialogInfo {
                    shown: true,
                    title: format!("Delete macro “{}”?", self.macro_name(id)).into(),
                    summary: if users.is_empty() {
                        "No button uses it."
                    } else {
                        "Used by:"
                    }
                    .into(),
                    notes: model(notes),
                    confirm: if users.is_empty() {
                        "Delete"
                    } else {
                        "Unbind from all buttons and delete"
                    }
                    .into(),
                    danger: true,
                    ..DialogInfo::default()
                };
            }
            Dialog::BulkDelete(items) => return self.bulk_dialog(items),
            _ => {}
        }
        let slots = view::slots(&self.data);
        let (Dialog::Forget(key) | Dialog::Release(key)) = d else {
            return DialogInfo::default();
        };
        let Some(slot) = slots.iter().find(|s| s.key() == *key) else {
            return DialogInfo::default();
        };
        let notes = model;
        match d {
            Dialog::Forget(_) => {
                let entries = self
                    .data
                    .config
                    .profiles
                    .values()
                    .filter(|p| p.entries.contains_key(&slot.slot))
                    .count();
                let above: Vec<&Slot> = slots
                    .iter()
                    .filter(|s| s.slot.type_id == slot.slot.type_id && s.slot.slot > slot.slot.slot)
                    .collect();
                let mut n = Vec::new();
                if !above.is_empty() {
                    n.push(if above.iter().any(|s| s.connected) {
                        "A slot above it is connected, so nothing moves.".to_owned()
                    } else {
                        "The slots above it move down one place, with their settings.".to_owned()
                    });
                }
                n.push("You can undo this (a destroyed virtual pad isn’t recreated).".into());
                DialogInfo {
                    shown: true,
                    title: format!("Forget {}?", slot.name).into(),
                    summary: format!(
                        "Deletes this slot’s name, Global buttons and DPI stages, its saved state, and its entries in {entries} profile{}. Presets are kept: they belong to the device type.",
                        if entries == 1 { "" } else { "s" }
                    )
                    .into(),
                    warn: if self.pad_kept(slot) {
                        "Its virtual pad is destroyed: games lose that controller.".into()
                    } else {
                        SharedString::new()
                    },
                    notes: notes(n),
                    confirm: "Forget this slot".into(),
                    danger: true,
                    ..DialogInfo::default()
                }
            }
            Dialog::Release(_) => DialogInfo {
                shown: true,
                title: format!("Release {}?", slot.name).into(),
                summary: "Destroys the virtual pad kept for it while it is away. The slot keeps its settings and profile entries.".into(),
                warn: "Games lose that controller. When the pad comes back, it gets a new virtual pad, maybe with another player number.".into(),
                notes: notes(Vec::new()),
                confirm: "Release this controller".into(),
                danger: true,
                ..DialogInfo::default()
            },
            _ => DialogInfo::default(),
        }
    }

    /// The Preset menu (mockup v4 `rPresetMenu`): the slot's presets, then what to do with the
    /// current one.
    fn menu_info(&self) -> MenuInfo {
        if let Some((x, y)) = self.profile_menu {
            return self.profile_menu_info(x, y);
        }
        if let Some((x, y)) = self.history_menu {
            return self.history_menu_info(x, y);
        }
        let Some((key, x, y)) = &self.menu else {
            return MenuInfo::default();
        };
        let Some(slot) = view::slots(&self.data)
            .into_iter()
            .find(|s| s.key() == *key)
        else {
            return MenuInfo::default();
        };
        // The profile's choice is checked; a temporary preset is noted below.
        let chosen = self
            .data
            .status
            .as_ref()
            .and_then(|s| s.profile_id.as_ref())
            .and_then(|id| self.data.config.profiles.get(id))
            .and_then(|p| p.entries.get(&slot.slot))
            .map_or(ic_model::ids::NO_PRESET.to_owned(), |e| match e {
                ic_model::profile::Entry::Preset(id) => id.clone(),
                ic_model::profile::Entry::NoPresetExceptGlobal => {
                    ic_model::ids::NO_PRESET_EXCEPT_GLOBAL.to_owned()
                }
            });
        let row = |tag: String, label: String| MenuRow {
            tag: tag.into(),
            label: label.into(),
            enabled: true,
            ..MenuRow::default()
        };
        let mut rows: Vec<MenuRow> = view::preset_choices(&self.data, &slot.slot)
            .into_iter()
            .map(|p| MenuRow {
                mark: if p.id == chosen { "✓" } else { "" }.into(),
                sub: if p.locked {
                    "read-only".to_owned()
                } else if p.broken {
                    "can’t be read".to_owned()
                } else if p.uses == 0 {
                    "unused".to_owned()
                } else {
                    format!("{} use{}", p.uses, if p.uses == 1 { "" } else { "s" })
                }
                .into(),
                locked: p.locked,
                warn: p.broken,
                ..row(format!("use:{}", p.id), p.name)
            })
            .collect();
        if slot.temporary {
            rows.push(MenuRow {
                note: true,
                ..row(
                    String::new(),
                    format!(
                        "“{}” is temporary (set by a button). Picking a preset here changes the profile and ends it.",
                        slot.preset_label
                    ),
                )
            });
        }
        let locked = slot.preset_id == ic_model::ids::NO_PRESET
            || slot.preset_id == ic_model::ids::NO_PRESET_EXCEPT_GLOBAL;
        rows.push(MenuRow {
            separator: true,
            ..MenuRow::default()
        });
        rows.push(MenuRow {
            mark: "⧉".into(),
            enabled: !locked,
            ..row(
                "dup".into(),
                format!("Duplicate preset “{}”", slot.preset_label),
            )
        });
        rows.push(MenuRow {
            mark: "+".into(),
            ..row("new".into(), "New preset".into())
        });
        rows.push(MenuRow {
            mark: "✎".into(),
            enabled: !locked,
            ..row("rename".into(), "Rename…".into())
        });
        rows.push(MenuRow {
            mark: "🗑".into(),
            enabled: !locked,
            ..row("delete".into(), "Delete…".into())
        });
        rows.push(MenuRow {
            mark: "⇄".into(),
            enabled: !locked && slot.definition.is_some(),
            sub: "opens the Presets tab".into(),
            ..row("convert".into(), "Convert to…".into())
        });
        rows.push(MenuRow {
            separator: true,
            ..MenuRow::default()
        });
        rows.push(MenuRow {
            mark: "↑".into(),
            enabled: !locked && !slot.preset_id.is_empty(),
            ..row("export".into(), "Export this preset…".into())
        });
        rows.push(MenuRow {
            mark: "↓".into(),
            ..row("import".into(), "Import…".into())
        });
        MenuInfo {
            shown: true,
            title: format!("{} presets", slot.name).to_uppercase().into(),
            rows: self.rows.get("menu.rows", rows),
            x: *x,
            y: *y,
            ..MenuInfo::default()
        }
    }

    /// The title bar's profile menu (mockup v4 `rProfileMenu`): the profiles in list order,
    /// filtered, the active one checked.
    /// The history kept by the service, newest first: undone changes on top, greyed (mockup v4
    /// `rHistMenu`).
    fn history_menu_info(&self, x: f32, y: f32) -> MenuInfo {
        let status = self.data.status.clone().unwrap_or_default();
        let mut rows: Vec<MenuRow> = status
            .redo
            .iter()
            .rev()
            .map(|l| MenuRow {
                mark: "↷".into(),
                label: l.into(),
                sub: "undone".into(),
                enabled: false,
                ..MenuRow::default()
            })
            .chain(status.undo.iter().map(|l| MenuRow {
                mark: "•".into(),
                label: l.into(),
                enabled: true,
                ..MenuRow::default()
            }))
            .collect();
        if rows.is_empty() {
            rows.push(MenuRow {
                note: true,
                label: "No changes yet in this session.".into(),
                ..MenuRow::default()
            });
        }
        rows.push(MenuRow {
            separator: true,
            ..MenuRow::default()
        });
        rows.push(MenuRow {
            note: true,
            label: "Macro drafts keep their own Undo / Redo. Imports and restores are undone with backups (Settings → Backups).".into(),
            ..MenuRow::default()
        });
        MenuInfo {
            shown: true,
            title: "HISTORY · LAST 100 CHANGES, KEPT UNTIL THE SERVICE RESTARTS".into(),
            rows: self.rows.get("menu.rows", rows),
            x,
            y,
            width: 340.0,
            filter: SharedString::new(),
        }
    }

    fn profile_menu_info(&self, x: f32, y: f32) -> MenuInfo {
        let status = self.data.status.clone().unwrap_or_default();
        let q = self.menu_query.trim().to_lowercase();
        let mut rows: Vec<MenuRow> = self
            .profile_list()
            .into_iter()
            .filter(|(_, name, _)| q.is_empty() || name.to_lowercase().contains(&q))
            .map(|(id, name, broken)| MenuRow {
                mark: if status.profile_id.as_deref() == Some(id.as_str()) {
                    "✓"
                } else {
                    ""
                }
                .into(),
                warn: broken,
                enabled: !broken,
                tag: format!("profile:{id}").into(),
                label: name.into(),
                ..MenuRow::default()
            })
            .collect();
        if status.paused.is_some() {
            rows.push(MenuRow {
                note: true,
                label: "Remapping is paused: the profile you pick applies when you resume.".into(),
                ..MenuRow::default()
            });
        }
        rows.push(MenuRow {
            separator: true,
            ..MenuRow::default()
        });
        rows.push(MenuRow {
            tag: "manage".into(),
            label: "Manage profiles…".into(),
            mark: "⚙".into(),
            enabled: true,
            ..MenuRow::default()
        });
        MenuInfo {
            shown: true,
            title: SharedString::new(),
            rows: self.rows.get("menu.rows", rows),
            x,
            y,
            width: 280.0,
            filter: "Find a profile…".into(),
        }
    }

    /// The profiles in list order (SPEC §5.1 Long lists): (id, name, can't be read). A file
    /// that can't be read is listed too, by its id.
    pub fn profile_list(&self) -> Vec<(String, String, bool)> {
        let broken = |id: &str| {
            self.data
                .items
                .get(&format!("profiles/{id}.toml"))
                .is_some_and(|i| i.problem.is_some())
        };
        let mut out: Vec<(String, String, bool)> = self
            .data
            .config
            .profile_order()
            .into_iter()
            .map(|id| {
                let name = self
                    .data
                    .config
                    .profiles
                    .get(id)
                    .map_or("", |p| p.name.as_str());
                (
                    id.to_owned(),
                    ic_model::names::display_name(name, ic_model::names::NameKind::Profile),
                    broken(id),
                )
            })
            .collect();
        for (path, i) in &self.data.items {
            if let Some(id) = path
                .strip_prefix("profiles/")
                .and_then(|p| p.strip_suffix(".toml"))
                && i.problem.is_some()
                && !out.iter().any(|(x, _, _)| x == id)
            {
                out.push((id.to_owned(), id.to_owned(), true));
            }
        }
        out
    }

    /// Shows tab `t` (0 Devices … 4 Settings). Leaving the Macros tab asks first when the draft
    /// has unsaved changes.
    pub fn change_tab(&mut self, client: &Client, t: i32) {
        if self.tab == t {
            return;
        }
        if self.tab == 1 {
            self.leave_macro(client, crate::macros::Leave::Tab(t));
        } else {
            self.tab = t;
        }
        if self.tab == t {
            // Each tab picks its own button.
            self.selected = None;
            self.view = 0;
        }
        if t == 1 {
            self.sync_macros();
        }
        if self.tab == 4 {
            self.prefs_opened();
        }
    }

    /// The tray's *More profiles…* (SPEC §7.10), or `--tab` at launch: `profiles` opens the
    /// Profiles tab on the active profile. Unknown names are ignored.
    pub fn show_tab(&mut self, client: &Client, tab: &str) {
        let t = match tab {
            "devices" => 0,
            "macros" => 1,
            "presets" => 2,
            "profiles" => 3,
            "settings" => 4,
            _ => return,
        };
        if t == 3 {
            self.profile_filter.clear();
            self.profile_sel = self.data.status.as_ref().and_then(|s| s.profile_id.clone());
        }
        self.change_tab(client, t);
    }

    /// The profile the Profiles tab shows: the one picked there, else the active one, else the
    /// first.
    pub fn shown_profile(&self) -> Option<String> {
        let list = self.profile_list();
        self.profile_sel
            .clone()
            .filter(|id| list.iter().any(|(x, _, _)| x == id))
            .or_else(|| {
                self.data
                    .status
                    .as_ref()
                    .and_then(|s| s.profile_id.clone())
                    .filter(|id| list.iter().any(|(x, _, _)| x == id))
            })
            .or_else(|| list.first().map(|(id, _, _)| id.clone()))
    }

    /// The types the Presets tab lists (SPEC §5.1 Converting: known types): connected now, or
    /// with a preset, a slot setting or a profile entry. (type id, name, kind, connected.)
    pub fn known_types(&self) -> Vec<(String, String, Kind, bool)> {
        let slots = view::slots(&self.data);
        let mut ids: Vec<String> = slots.iter().map(|s| s.slot.type_id.clone()).collect();
        ids.extend(self.data.config.presets.keys().cloned());
        ids.sort();
        ids.dedup();
        let mut out: Vec<(String, String, Kind, bool)> = ids
            .into_iter()
            .map(|t| {
                let s = view::preset_slot(&self.data, &t, ic_model::ids::NO_PRESET);
                let connected = slots.iter().any(|x| x.slot.type_id == t && x.connected);
                (t, s.name, s.kind, connected)
            })
            .collect();
        out.sort_by_key(|(_, n, k, _)| (*k as u8, n.to_lowercase()));
        out
    }

    /// The presets the Presets tab lists that can be deleted, in list order (filtered as shown):
    /// what a Shift+click range covers.
    pub fn preset_order(&self) -> Vec<(String, String)> {
        let q = self.preset_filter.trim().to_lowercase();
        self.known_types()
            .into_iter()
            .flat_map(|(type_id, ..)| {
                let probe = ic_model::ids::SlotRef::new(type_id.clone(), u32::MAX);
                view::preset_choices(&self.data, &probe)
                    .into_iter()
                    .filter(|c| !c.locked)
                    .filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q))
                    .map(move |c| (type_id.clone(), c.id))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The Presets tab (mockup v4 `rPresetSide`, `rPresetCenter`).
    fn render_presets(&self, w: &MainWindow) {
        let q = self.preset_filter.trim().to_lowercase();
        let mut rows = Vec::new();
        for (type_id, name, kind, connected) in self.known_types() {
            rows.push(PresetListRow {
                heading: name.clone().into(),
                type_id: type_id.clone().into(),
                tip: if connected {
                    String::new()
                } else {
                    "No device of this type is connected".to_owned()
                }
                .into(),
                ..PresetListRow::default()
            });
            let _ = kind;
            // Built-ins: No preset, and No preset (except Global buttons) when a slot of the
            // type has Global buttons.
            let with_globals = self
                .data
                .config
                .device_settings
                .iter()
                .any(|(k, d)| k.type_id == type_id && !d.global_buttons.is_empty());
            let probe = ic_model::ids::SlotRef::new(type_id.clone(), u32::MAX);
            let mut choices = view::preset_choices(&self.data, &probe);
            if with_globals
                && !choices
                    .iter()
                    .any(|c| c.id == ic_model::ids::NO_PRESET_EXCEPT_GLOBAL)
            {
                choices.insert(
                    1,
                    view::PresetChoice {
                        id: ic_model::ids::NO_PRESET_EXCEPT_GLOBAL.into(),
                        name: "No preset (except Global buttons)".into(),
                        locked: true,
                        broken: false,
                        uses: 0,
                    },
                );
            }
            for c in choices {
                if !q.is_empty() && !c.name.to_lowercase().contains(&q) {
                    continue;
                }
                rows.push(PresetListRow {
                    selected: self.preset_sel.as_ref() == Some(&(type_id.clone(), c.id.clone())),
                    picked: self
                        .picked_presets
                        .contains(&(type_id.clone(), c.id.clone())),
                    type_id: type_id.clone().into(),
                    sub: if c.locked {
                        "built-in".to_owned()
                    } else if c.broken {
                        "can’t be read".to_owned()
                    } else if c.uses == 0 {
                        "unused".to_owned()
                    } else {
                        format!("{} use{}", c.uses, if c.uses == 1 { "" } else { "s" })
                    }
                    .into(),
                    id: c.id.into(),
                    name: c.name.into(),
                    locked: c.locked,
                    broken: c.broken,
                    ..PresetListRow::default()
                });
            }
        }
        w.set_preset_rows(self.rows.get("preset-rows", rows));
        w.set_presets_picked(self.picked_presets.len() as i32);
        let Some((type_id, id)) = self.preset_sel.clone() else {
            w.set_preset_page(PresetPage::default());
            return;
        };
        let slot = view::preset_slot(&self.data, &type_id, &id);
        let locked = id == ic_model::ids::NO_PRESET || id == ic_model::ids::NO_PRESET_EXCEPT_GLOBAL;
        let path = format!("presets/{type_id}/{id}.toml");
        let problem = self.data.items.get(&path).and_then(|i| i.problem.clone());
        let slots = view::slots(&self.data);
        let users: Vec<String> = view::preset_users(&self.data.config, &type_id, &id)
            .into_iter()
            .map(|(p, s)| {
                let pname = self
                    .data
                    .config
                    .profiles
                    .get(&p)
                    .map_or_else(|| p.clone(), |x| x.name.clone());
                let several = slots.iter().filter(|x| x.slot.type_id == type_id).count() > 1;
                if several {
                    let sname = slots
                        .iter()
                        .find(|x| x.slot == s)
                        .map_or_else(|| s.to_string(), |x| x.name.clone());
                    format!("{pname} ({sname})")
                } else {
                    pname
                }
            })
            .collect();
        let used_by = if locked {
            String::new()
        } else if users.is_empty() {
            "Used by: no profile".to_owned()
        } else if users.len() > 3 {
            format!("Used by: {} +{}", users[..3].join(", "), users.len() - 3)
        } else {
            format!("Used by: {}", users.join(", "))
        };
        let connected = slots
            .iter()
            .any(|x| x.slot.type_id == type_id && x.connected);
        let kind = match slot.kind {
            Kind::Mouse => "mouse",
            Kind::Keyboard => "keyboard",
            Kind::Controller => "controller",
        };
        let can_convert = self
            .known_types()
            .iter()
            .any(|(t, _, k, _)| *t != type_id && *k == slot.kind)
            && slot.definition.is_some();
        w.set_preset_page(PresetPage {
            shown: true,
            type_id: type_id.clone().into(),
            id: id.clone().into(),
            name: slot.preset_label.clone().into(),
            tag: format!("{} · {kind}", slot.name).into(),
            locked,
            broken: problem.is_some(),
            problem: problem
                .as_ref()
                .map(|_| format!("Preset “{}” can’t be read. Profiles that use it put the device on No preset until it’s fixed or reset. It stays read-only here.", slot.preset_label))
                .unwrap_or_default()
                .into(),
            problem_path: path.clone().into(),
            problem_error: problem.clone().unwrap_or_default().into(),
            used_by: used_by.into(),
            used_by_tip: users.join(", ").into(),
            note: if connected || locked {
                String::new()
            } else {
                format!("No {} is connected: edit it here, on its drawing.", slot.name)
            }
            .into(),
            explain: if id == ic_model::ids::NO_PRESET {
                "No preset is the device’s own behaviour: nothing grabbed, no device state changed, Global buttons off. It can’t be edited, renamed or exported. Picking it in a profile removes the device’s entry."
            } else if id == ic_model::ids::NO_PRESET_EXCEPT_GLOBAL {
                "No preset (except Global buttons) keeps the device’s defaults but lets its Global buttons work. Offered for devices that have Global buttons."
            } else {
                ""
            }
            .into(),
            can_convert,
        });
    }

    /// The Profiles tab (mockup v4 `rProfileSide`, `rProfilesPage`).
    fn render_profiles(&self, w: &MainWindow) {
        let status = self.data.status.clone().unwrap_or_default();
        let shown = self.shown_profile();
        let q = self.profile_filter.trim().to_lowercase();
        let rows: Vec<ProfileRow> = self
            .profile_list()
            .into_iter()
            .filter(|(_, name, _)| q.is_empty() || name.to_lowercase().contains(&q))
            .map(|(id, name, broken)| ProfileRow {
                picked: self.picked_profiles.contains(&id),
                active: status.profile_id.as_deref() == Some(id.as_str()),
                selected: shown.as_deref() == Some(id.as_str()),
                id: id.into(),
                name: name.into(),
                broken,
            })
            .collect();
        w.set_profiles(self.rows.get("profiles", rows));
        w.set_profiles_picked(self.picked_profiles.len() as i32);
        let settings_broken = self
            .data
            .items
            .get("settings.toml")
            .is_some_and(|i| i.problem.is_some());
        w.set_settings_broken(settings_broken);
        w.set_profiles_az(
            settings_broken
                || self.data.config.settings.profile_sort == ic_model::settings::ProfileSort::AZ,
        );
        let Some(id) = shown else {
            w.set_profile_page(ProfilePage::default());
            return;
        };
        let profile = self.data.config.profiles.get(&id);
        let problem = self
            .data
            .items
            .get(&format!("profiles/{id}.toml"))
            .and_then(|i| i.problem.clone());
        let slots = view::slots(&self.data);
        let slot_name = |s: &ic_model::ids::SlotRef| {
            slots
                .iter()
                .find(|x| x.slot == *s)
                .map_or_else(|| s.to_string(), |x| x.name.clone())
        };
        let profile_name = |pid: &str| {
            self.data
                .config
                .profiles
                .get(pid)
                .map_or_else(|| pid.to_owned(), |p| p.name.clone())
        };
        let entry_rows: Vec<EntryRow> = slots
            .iter()
            .enumerate()
            .map(|(n, s)| {
                let entry = profile.and_then(|p| p.entries.get(&s.slot));
                let pid = match entry {
                    None => ic_model::ids::NO_PRESET.to_owned(),
                    Some(ic_model::profile::Entry::NoPresetExceptGlobal) => {
                        ic_model::ids::NO_PRESET_EXCEPT_GLOBAL.to_owned()
                    }
                    Some(ic_model::profile::Entry::Preset(x)) => x.clone(),
                };
                let choices = view::preset_choices(&self.data, &s.slot);
                let missing = !choices.iter().any(|c| c.id == pid);
                let mut options: Vec<SharedString> =
                    choices.iter().map(|c| c.name.clone().into()).collect();
                options.push("+ New preset…".into());
                let option = if missing {
                    "⚠ Preset missing".to_owned()
                } else {
                    view::preset_label(&self.data.config, &s.slot.type_id, &pid)
                };
                let builtin = pid == ic_model::ids::NO_PRESET
                    || pid == ic_model::ids::NO_PRESET_EXCEPT_GLOBAL;
                let others: Vec<String> = if builtin {
                    Vec::new()
                } else {
                    view::preset_users(&self.data.config, &s.slot.type_id, &pid)
                        .into_iter()
                        .filter(|(p, x)| !(*p == id && *x == s.slot))
                        .map(|(p, x)| {
                            if p == id {
                                slot_name(&x)
                            } else {
                                profile_name(&p)
                            }
                        })
                        .collect()
                };
                let also = if pid == ic_model::ids::NO_PRESET {
                    "the device’s own behaviour".to_owned()
                } else if pid == ic_model::ids::NO_PRESET_EXCEPT_GLOBAL {
                    "only its Global buttons".to_owned()
                } else if others.is_empty() {
                    "—".to_owned()
                } else if others.len() > 3 {
                    format!("{} +{}", others[..3].join(", "), others.len() - 3)
                } else {
                    others.join(", ")
                };
                let globals = self
                    .data
                    .config
                    .device_settings
                    .get(&s.slot)
                    .map_or(0, |d| d.global_buttons.len());
                let mut sub = Vec::new();
                if !s.connected {
                    sub.push("not connected".to_owned());
                }
                if globals > 0 {
                    sub.push(format!(
                        "{globals} Global button{}",
                        if globals == 1 { "" } else { "s" }
                    ));
                }
                EntryRow {
                    slot: s.key().into(),
                    device: s.name.clone().into(),
                    sub: sub.join(" · ").into(),
                    connected: s.connected,
                    icon: match s.kind {
                        Kind::Mouse => 0,
                        Kind::Keyboard => 1,
                        Kind::Controller => 2,
                    },
                    options: self.rows.nth("profile.slot-options", n, options),
                    option: option.into(),
                    also: also.into(),
                    also_tip: others.join(", ").into(),
                    edit: if builtin || missing {
                        SharedString::new()
                    } else {
                        pid.clone().into()
                    },
                }
            })
            .collect();
        let active = status.profile_id.as_deref() == Some(id.as_str());
        w.set_profile_page(ProfilePage {
            shown: true,
            name: profile
                .map_or_else(|| id.clone(), |p| p.name.clone())
                .into(),
            active,
            paused: status.paused.is_some(),
            broken: problem.is_some(),
            problem_path: format!("profiles/{id}.toml").into(),
            problem_error: problem.clone().unwrap_or_default().into(),
            problem: problem
                .map(|_| {
                    format!(
                        "Profile “{id}” can’t be read. {} It stays read-only here.",
                        if active {
                            "The service uses the first readable profile instead."
                        } else {
                            "It can’t be activated until it’s fixed or reset."
                        }
                    )
                })
                .unwrap_or_default()
                .into(),
            can_delete: self.data.config.profiles.len() > 1,
            rows: self.rows.get("profile.entries", entry_rows),
            id: id.into(),
        });
    }

    /// The slot's virtual pad is kept while its pad is away (SPEC §5.2 Controllers).
    pub fn pad_kept(&self, slot: &Slot) -> bool {
        self.data
            .status
            .as_ref()
            .is_some_and(|s| s.kept_pads.contains(&slot.key()))
    }

    /// Starts listening for the key of a slot's input (SPEC §5.2 Keys and keyboard layout).
    pub fn start_capture(&mut self, slot: &Slot, input: &str) {
        self.capture = Some(crate::capture::Capture::new(&slot.key(), input));
    }

    /// Tells the service to start or stop capturing, as the field listens or not. A field
    /// whose button is no longer selected stops listening.
    pub fn sync_capture(&mut self, client: &Client) {
        if let Some(c) = &self.capture {
            let keep = if c.slot == "settings" {
                // The quick-record field: while the Settings tab shows it.
                self.tab == 4
            } else if c.slot == "macro" {
                // A macro step's key field: while that step is the only one selected.
                self.tab == 1
                    && self
                        .mac
                        .draft
                        .as_ref()
                        .is_some_and(|d| d.sel.len() == 1 && d.sel[0].to_string() == c.input)
            } else {
                self.target()
                    .is_some_and(|(slot, input)| slot.key() == c.slot && input == c.input)
            };
            if !keep {
                self.capture = None;
            }
        }
        let here = self.target().map(|(slot, input)| (slot.key(), input));
        if self.keylist.is_some() && self.keylist != here {
            self.keylist = None;
        }
        if self.key_pending.is_some() && self.key_pending != here {
            self.key_pending = None;
        }
        let on = self.capture.is_some();
        if on && !self.capture_sent {
            if client.send(Request::Capture { on }).is_some() {
                self.capture_sent = true;
            } else {
                self.capture = None;
                self.show_toast(
                    "The service isn't running: no key can be captured".into(),
                    "",
                );
            }
        } else if !on && self.capture_sent {
            client.send(Request::Capture { on });
            self.capture_sent = false;
        }
    }

    /// A confirmed dialog's action.
    fn confirm(&mut self, client: &Client, dialog: Dialog) {
        let req = match dialog {
            // Answered by `install_answer`.
            Dialog::Install => return,
            Dialog::Forget(slot) => Request::ForgetSlot { slot },
            Dialog::Release(slot) => Request::ReleaseController { slot },
            Dialog::RenamePreset { type_id, id, text } => {
                match crate::edit::rename_preset(&self.data, &type_id, &id, &text) {
                    Ok(e) => self.send_edit(client, e, "Presets"),
                    Err(e) => {
                        // Stays open with the problem shown.
                        self.dialog = Some(Dialog::RenamePreset { type_id, id, text });
                        self.show_toast(e, "");
                    }
                }
                return;
            }
            Dialog::ConvertPreview {
                type_id,
                id,
                target,
            } => {
                let result = self
                    .conversion(&type_id, &id, &target)
                    .and_then(|c| Ok((c, new_id()?)));
                match result {
                    Ok((c, new)) => {
                        let path = ic_model::ids::ItemPath::Preset {
                            type_id: target.clone(),
                            id: new.clone(),
                        }
                        .path();
                        let edit = crate::edit::Edit {
                            label: format!("Convert to “{}”", c.preset.name),
                            focus: None,
                            changes: vec![ic_ipc::Change {
                                base: None,
                                path,
                                text: Some(c.preset.to_toml(None)),
                            }],
                        };
                        self.preset_sel = Some((target, new));
                        self.selected = None;
                        self.send_edit(client, edit, "Presets");
                    }
                    Err(e) => self.show_toast(e, ""),
                }
                return;
            }
            Dialog::DeletePreset { type_id, id } => {
                let name = view::preset_label(&self.data.config, &type_id, &id);
                let d = ic_model::delete::delete_preset(&self.data.config, &type_id, &id);
                let edit = crate::edit::deletion(&self.data, d, format!("Delete preset “{name}”"));
                if self.preset_sel == Some((type_id, id)) {
                    self.preset_sel = None;
                    self.selected = None;
                }
                self.send_edit(client, edit, "Presets");
                return;
            }
            Dialog::DeleteProfile(id) => {
                let active = self.data.status.as_ref().and_then(|s| s.profile_id.clone());
                let name = self.profile_name(&id);
                match ic_model::delete::delete_profile(&self.data.config, &id, active.as_deref()) {
                    Ok(d) => {
                        let edit = crate::edit::deletion(
                            &self.data,
                            d,
                            format!("Delete profile “{name}”"),
                        );
                        if self.profile_sel.as_deref() == Some(id.as_str()) {
                            self.profile_sel = None;
                        }
                        self.send_edit(client, edit, "Profiles");
                    }
                    Err(e) => self.show_toast(e.to_string(), ""),
                }
                return;
            }
            Dialog::DeleteMacro(id) => {
                let name = self.macro_name(&id);
                let d = ic_model::delete::delete_macro(&self.data.config, &id);
                let edit = crate::edit::deletion(&self.data, d, format!("Delete macro “{name}”"));
                if self.mac.current.as_deref() == Some(id.as_str()) {
                    self.mac.current = None;
                    self.mac.draft = None;
                }
                self.send_edit(client, edit, "Macros");
                return;
            }
            Dialog::BulkDelete(items) => {
                self.bulk_delete(client, &items, false);
                return;
            }
            d @ (Dialog::ImportRefused { .. } | Dialog::ImportFinished(_) | Dialog::Restore(_)) => {
                self.sharing_confirm(client, d);
                return;
            }
            Dialog::Shared(_)
            | Dialog::ConvertPick { .. }
            | Dialog::Leave(_)
            | Dialog::MacroChanged(_)
            | Dialog::RestoreDraft(_) => return,
        };
        let forget = matches!(req, Request::ForgetSlot { .. });
        if client.send(req).is_none() {
            self.show_toast("The service isn't running: nothing was changed".into(), "");
        } else if forget {
            // The slot is gone: the list's first device is shown instead.
            self.current = None;
            self.selected = None;
            self.show_toast("Slot forgotten".into(), "Undo");
        } else {
            self.show_toast("Controller released: games no longer see it".into(), "");
        }
    }

    /// A choice in the Preset menu (SPEC §5.1 Profiles): a preset for the slot in the active
    /// profile, or an action on the current preset.
    pub fn menu_pick(&mut self, client: &Client, tag: &str) {
        if self.history_menu.take().is_some() {
            return;
        }
        if self.profile_menu.take().is_some() {
            self.menu_query.clear();
            if let Some(id) = tag.strip_prefix("profile:") {
                client.send(Request::SelectProfile {
                    profile: id.to_owned(),
                });
            } else if tag == "manage" {
                self.tab = 3;
            }
            return;
        }
        let Some((key, _, _)) = self.menu.take() else {
            return;
        };
        let Some(slot) = view::slots(&self.data).into_iter().find(|s| s.key() == key) else {
            return;
        };
        let profile = self.data.status.as_ref().and_then(|s| s.profile_id.clone());
        if let Some(id) = tag.strip_prefix("use:") {
            // The service changes the profile and records the step (ADR 0022).
            let name = view::preset_label(&self.data.config, &slot.slot.type_id, id);
            self.toast_focus = Some(key.clone());
            if client
                .send(Request::SetPreset {
                    slot: key,
                    preset: id.to_owned(),
                })
                .is_some()
            {
                let text = match view::xbox_pick_warning(&self.data, &slot, id) {
                    Some(w) => format!("{} → {name}. {w}", slot.name),
                    None => format!("{} → {name}", slot.name),
                };
                self.show_toast(text, "Undo");
            }
            return;
        }
        let edit = match tag {
            "dup" => profile
                .ok_or_else(|| "No profile is active.".to_owned())
                .and_then(|p| Ok((p, new_id()?)))
                .and_then(|(p, id)| {
                    crate::edit::duplicate_preset(&self.data, &slot, &p, &slot.preset_id, &id)
                }),
            "new" => profile
                .ok_or_else(|| "No profile is active.".to_owned())
                .and_then(|p| Ok((p, new_id()?)))
                .and_then(|(p, id)| crate::edit::new_preset(&self.data, &slot, &p, &id)),
            "delete" => {
                self.dialog = Some(Dialog::DeletePreset {
                    type_id: slot.slot.type_id.clone(),
                    id: slot.preset_id.clone(),
                });
                return;
            }
            "convert" => {
                self.preset_sel = Some((slot.slot.type_id.clone(), slot.preset_id.clone()));
                self.selected = None;
                self.tab = 2;
                self.open_convert();
                return;
            }
            "rename" => {
                self.dialog = Some(Dialog::RenamePreset {
                    type_id: slot.slot.type_id.clone(),
                    id: slot.preset_id.clone(),
                    text: slot.preset_label.clone(),
                });
                return;
            }
            // SPEC §5.1 Export and import, from the Preset menu (mockup v4).
            "export" => {
                self.open_export(&format!("preset:{}/{}", slot.slot.type_id, slot.preset_id));
                return;
            }
            "import" => {
                self.pick_import();
                return;
            }
            _ => return,
        };
        match edit {
            Ok(e) => self.send_edit(client, e, "Presets"),
            Err(e) => self.show_toast(e, ""),
        }
    }

    /// Shows what the toast's change was about (SPEC §5.2 Undo and redo): its device and
    /// button, or its profile.
    pub fn show_toast_item(&mut self) {
        let Some(focus) = self.toast_focus.clone() else {
            return;
        };
        if let Some(id) = focus.strip_prefix("profile|") {
            self.profile_sel = Some(id.to_owned());
            self.tab = 3;
            return;
        }
        if focus == "settings" {
            if !(self.tab == 1 && self.macro_dirty()) {
                self.tab = 4;
                self.prefs_opened();
            }
            return;
        }
        if let Some(id) = focus.strip_prefix("macro|") {
            if !self.macro_dirty() && self.mac.ret.is_none() {
                self.open_macro(id);
                self.tab = 1;
            }
            return;
        }
        let (slot, input) = match focus.split_once('|') {
            Some((s, i)) => (s.to_owned(), Some(i.to_owned())),
            None => (focus, None),
        };
        if view::slots(&self.data).iter().any(|s| s.key() == slot) {
            self.current = Some(slot);
            self.selected = input;
            self.tab = 0;
        }
    }

    /// *Convert to…* on the selected preset (SPEC §5.1 Converting): the other known types of the
    /// same kind. A type without a definition (a generic device) can't be converted to or from
    /// yet: its definition isn't built in the GUI.
    pub fn open_convert(&mut self) {
        let Some((type_id, id)) = self.preset_sel.clone() else {
            return;
        };
        let from = view::preset_slot(&self.data, &type_id, &id);
        let targets: Vec<(String, String)> = self
            .known_types()
            .into_iter()
            .filter(|(t, _, k, _)| *t != type_id && *k == from.kind)
            .filter(|(t, _, _, _)| view::preset_slot(&self.data, t, &id).definition.is_some())
            .map(|(t, n, _, _)| (t, n))
            .collect();
        if targets.is_empty() {
            self.show_toast(
                "No other known device of this kind to convert to.".into(),
                "",
            );
            return;
        }
        self.dialog = Some(Dialog::ConvertPick {
            type_id,
            id,
            targets,
        });
    }

    /// The conversion a preview shows (pure, SPEC §5.1 Converting).
    fn conversion(
        &self,
        type_id: &str,
        id: &str,
        target: &str,
    ) -> Result<ic_definitions::Conversion, String> {
        let from = view::preset_slot(&self.data, type_id, id);
        let to = view::preset_slot(&self.data, target, ic_model::ids::NO_PRESET);
        let (Some(fd), Some(td)) = (from.definition, to.definition) else {
            return Err("This device's definition isn't known.".into());
        };
        let preset = self
            .data
            .config
            .preset(type_id, id)
            .ok_or("The preset can't be read.")?;
        let taken: Vec<String> = self
            .data
            .config
            .presets
            .get(target)
            .map(|ps| ps.values().map(|p| p.name.clone()).collect())
            .unwrap_or_default();
        ic_definitions::convert(preset, fd, td, &taken)
    }

    /// Reads the hidden devices again while *Show all devices* is on.
    fn refresh_hidden(&mut self, client: &Client) {
        if self.data.config.settings.show_all_devices {
            self.ask(client, Request::AllDevices, Pending::AllDevices);
        }
    }

    fn ask(&mut self, client: &Client, req: Request, what: Pending) {
        self.ask_tracked(client, req, what);
    }

    /// Sends a request whose answer matters; whether it could be sent.
    pub(crate) fn ask_tracked(&mut self, client: &Client, req: Request, what: Pending) -> bool {
        match client.send(req) {
            Some(id) => {
                self.pending.insert(id, what);
                true
            }
            None => false,
        }
    }

    /// Follows the physical Ctrl of each slot, also while a key field listens. Returns whether
    /// the input is a Ctrl.
    pub fn track_ctrl(&mut self, slot_key: &str, input: &str, value: i32) -> bool {
        let code = input.split_once('/').map_or(input, |(_, c)| c);
        if matches!(code, "KEY_LEFTSHIFT" | "KEY_RIGHTSHIFT") {
            if value == 0 {
                self.shift_held.remove(slot_key);
            } else {
                self.shift_held.insert(slot_key.to_owned());
            }
            // Shift alone is still a key for press to find.
            return false;
        }
        if matches!(
            code,
            "KEY_LEFTALT" | "KEY_RIGHTALT" | "KEY_LEFTMETA" | "KEY_RIGHTMETA"
        ) {
            if value == 0 {
                self.alt_held.remove(slot_key);
            } else {
                self.alt_held.insert(slot_key.to_owned());
            }
            return false;
        }
        if !matches!(code, "KEY_LEFTCTRL" | "KEY_RIGHTCTRL") {
            return false;
        }
        if value == 0 {
            self.ctrl_held.remove(slot_key);
        } else {
            self.ctrl_held.insert(slot_key.to_owned());
        }
        true
    }

    /// A physical input from the service's stream (press to find, SPEC §7.2). `focused`: the
    /// drawing has the keyboard focus; `over`: the pointer is over it. Returns whether to redraw.
    pub fn stream_input(
        &mut self,
        slot_key: &str,
        input: &str,
        value: i32,
        focused: bool,
        over: bool,
    ) -> bool {
        if self.track_ctrl(slot_key, input, value) {
            return false;
        }
        // Not while a dialog is open (SPEC §7.2).
        if self.dialog.is_some() {
            return false;
        }
        let code = input.split_once('/').map_or(input, |(_, c)| c);
        // While the drawing has the focus, a key with a physical Ctrl of the same keyboard is a
        // GUI shortcut, read by the character it types in the user's layout (SPEC §7.2).
        if focused
            && value == 1
            && self.ctrl_held.contains(slot_key)
            && !self.alt_held.contains(slot_key)
        {
            let letter = ic_codes::Code::from_name(code)
                .and_then(|c| crate::layout::label(c.code))
                .map(str::to_lowercase)
                // No layout read: the key's own letter.
                .or_else(|| {
                    code.strip_prefix("KEY_")
                        .filter(|k| k.len() == 1)
                        .map(str::to_lowercase)
                });
            if let Some(s) = letter
                .as_deref()
                .and_then(|l| Shortcut::from_key(l, self.shift_held.contains(slot_key)))
            {
                self.pending_shortcut = Some(s);
                return true;
            }
        }
        let (slots, at) = self.slots();
        let Some(slot) = at.map(|i| &slots[i]) else {
            return false;
        };
        // Only the selected device; only presses; never the left and right buttons or motion.
        if slot.key() != slot_key
            || value == 0
            || matches!(code, "BTN_LEFT" | "BTN_RIGHT")
            || code.starts_with("REL_X")
            || code.starts_with("REL_Y")
        {
            return false;
        }
        let pointer_only = code.starts_with("REL_WHEEL") || code == "BTN_MIDDLE";
        if pointer_only && !over {
            return false;
        }
        if code.starts_with("KEY_") && (!focused || self.ctrl_held.contains(slot_key)) {
            return false;
        }
        let input = input.to_owned();
        if let Some(v) = Self::view_showing(slot, &input) {
            self.view = v;
        }
        let (name, text, suffix, would) = self.live_label(slot, &input);
        // Profile, preset and DPI actions only say what they would do (SPEC §7.2).
        let text = if would {
            format!("switch: {text}{suffix}")
        } else {
            format!("{text}{suffix}")
        };
        self.live = Some((name, text, would));
        self.selected = Some(input);
        self.restored.clear();
        true
    }

    /// What a press does, for the live strip: the input's name, the action, the behaviour's
    /// suffix, and whether it is a profile, preset or DPI action.
    fn live_label(&self, slot: &Slot, input: &str) -> (String, String, String, bool) {
        let (m, _) = view::mapping_for(&self.data.config, slot, input);
        if view::quick_record_input(&self.data, slot).as_deref() == Some(input) {
            return (
                view::input_name(slot.definition, input),
                "Quick record".into(),
                String::new(),
                false,
            );
        }
        let default = view::default_label(slot.definition, input);
        let text = crate::labels::action_label(&m.action, &default, &|kind, id| match kind {
            "macro" => self
                .data
                .config
                .macros
                .get(id)
                .map_or_else(|| id.to_owned(), |x| x.name.clone()),
            "profile" => self
                .data
                .config
                .profiles
                .get(id)
                .map_or_else(|| id.to_owned(), |p| p.name.clone()),
            _ => view::preset_label(&self.data.config, &slot.slot.type_id, id),
        });
        use ic_model::mapping::{Action, Behaviour};
        let would = matches!(
            m.action,
            Action::Profile(_) | Action::Preset(_) | Action::Dpi(_)
        );
        let suffix = match m.behaviour {
            Behaviour::Turbo | Behaviour::ToggleTurbo => {
                let per_second = match m.interval() {
                    ic_model::millis::Millis::Fixed(v) => 1000.0 / f64::from(v.max(1)),
                    ic_model::millis::Millis::Range(a, b) => 2000.0 / f64::from((a + b).max(1)),
                };
                format!(", repeating {per_second:.1}/s")
            }
            Behaviour::Toggle => " (toggle)".into(),
            Behaviour::Normal => String::new(),
        };
        (
            view::input_name(slot.definition, input),
            text,
            suffix,
            would,
        )
    }

    /// Any press on any device, while the window is open, shows in the live strip (SPEC §5.1
    /// Feedback and testing): what the button is set to do, until the engine says what it
    /// emitted ([`App::live_output`]). Another device than the one shown is named. Motion and
    /// releases don't count. Returns whether to redraw.
    pub fn live_input(&mut self, slot_key: &str, input: &str, value: i32) -> bool {
        let code = input.split_once('/').map_or(input, |(_, c)| c);
        if value != 1
            || code.starts_with("REL_X")
            || code.starts_with("REL_Y")
            || code.starts_with("ABS_")
        {
            return false;
        }
        let slots = view::slots(&self.data);
        let Some(slot) = slots.iter().find(|s| s.key() == slot_key) else {
            return false;
        };
        let (name, text, suffix, _) = self.live_label(slot, input);
        let name = if self.current.as_deref() == Some(slot_key) {
            name
        } else {
            format!("{} · {name}", slot.name)
        };
        // A key or a button is replaced by what was actually sent; a macro keeps its name.
        let (m, _) = view::mapping_for(&self.data.config, slot, input);
        let shows_output = !matches!(
            m.action,
            ic_model::mapping::Action::Macro(_)
                | ic_model::mapping::Action::Profile(_)
                | ic_model::mapping::Action::Preset(_)
                | ic_model::mapping::Action::Dpi(_)
                | ic_model::mapping::Action::Disabled
        );
        self.live = Some((name, format!("{text}{suffix}"), false));
        self.live_press = shows_output.then(|| {
            (
                slot_key.to_owned(),
                std::time::Instant::now(),
                Vec::new(),
                suffix,
            )
        });
        true
    }

    /// What the engine emitted for the press the live strip shows: its keys and buttons, in
    /// order, replace the configured text (SPEC §5.1: the engine reports what it emits).
    pub fn live_output(&mut self, slot_key: &str, code: &str, value: i32) -> bool {
        let Some((key, at, out, suffix)) = self.live_press.as_mut() else {
            return false;
        };
        if key != slot_key || value != 1 || at.elapsed() > std::time::Duration::from_millis(300) {
            return false;
        }
        let label = ic_codes::Code::from_name(code)
            .map(crate::labels::code_label)
            .unwrap_or_else(|| code.to_owned());
        if out.contains(&label) {
            return false;
        }
        out.push(label);
        let text = format!("{}{suffix}", out.join("+"));
        match self.live.as_mut() {
            Some(live) if !live.2 => live.1 = text,
            _ => return false,
        }
        true
    }

    /// One line of the Test view (`raw`: what a device sent; else what the app sent).
    pub fn test_line(&mut self, raw: bool, slot: &str, what: String) {
        if self.test_frozen {
            return;
        }
        let t = self
            .started
            .get_or_insert_with(std::time::Instant::now)
            .elapsed();
        let line = format!("{:>8.3}  {what}", t.as_secs_f64());
        let list = if raw {
            &mut self.test_raw
        } else {
            &mut self.test_emitted
        };
        list.push_back((slot.to_owned(), line));
        while list.len() > 500 {
            list.pop_front();
        }
    }

    /// The first view of the slot's drawing that shows `input`.
    fn view_showing(slot: &Slot, input: &str) -> Option<usize> {
        let wanted = |k: &ic_definitions::InputKey| {
            let s = view::spot_input(slot.definition, k);
            s == input || input.ends_with(&format!("/{s}"))
        };
        view::drawing_for(slot)
            .views
            .iter()
            .position(|v| v.inputs.iter().any(|i| wanted(&i.key)))
    }

    /// A button picked by name (the Changed list, a Global button): selected, and the drawing
    /// turns to a view that shows it when the current one doesn't.
    pub fn pick(&mut self, input: &str) {
        self.selected = Some(input.to_owned());
        let Some(slot) = self.edited_slot() else {
            return;
        };
        let here = view::drawing_for(&slot)
            .views
            .get(self.view)
            .is_some_and(|v| {
                v.inputs
                    .iter()
                    .any(|i| view::spot_input(slot.definition, &i.key) == input)
            });
        if !here && let Some(v) = Self::view_showing(&slot, input) {
            self.view = v;
        }
    }

    /// The drawing was clicked at a point in drawing units.
    pub fn hit(&mut self, x: f64, y: f64) -> bool {
        let Some(edited) = self.edited_slot() else {
            return false;
        };
        let slot = &edited;
        let drawing = view::drawing_for(slot);
        let Some(v) = drawing.views.get(self.view) else {
            return false;
        };
        let variant = Self::variant(slot);
        match v.hit(x, y, variant.as_deref()) {
            Some(i) => {
                self.selected = Some(view::spot_input(slot.definition, &i.key));
                true
            }
            None => false,
        }
    }

    pub fn hover(&mut self, x: f64, y: f64) -> bool {
        let Some(edited) = self.edited_slot() else {
            return false;
        };
        let slot = &edited;
        let drawing = view::drawing_for(slot);
        let Some(v) = drawing.views.get(self.view) else {
            return false;
        };
        let variant = Self::variant(slot);
        let now = v
            .hit(x, y, variant.as_deref())
            .map(|i| view::spot_input(slot.definition, &i.key));
        if now == self.hovered {
            return false;
        }
        self.hovered = now;
        true
    }
}

fn device_item(s: &Slot) -> DeviceItem {
    DeviceItem {
        heading: SharedString::new(),
        key: s.key().into(),
        name: s.name.clone().into(),
        detail: [s.tech_name.as_str(), s.connection.as_str()]
            .iter()
            .filter(|x| !x.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" · ")
            .into(),
        preset: if s.temporary {
            format!("{} (temporary)", s.preset_label)
        } else {
            s.preset_label.clone()
        }
        .into(),
        icon: match s.kind {
            Kind::Mouse => 0,
            Kind::Keyboard => 1,
            Kind::Controller => 2,
        },
        status_kind: s.status as i32,
        status: s.status_text.clone().into(),
        status_why: s.status_why.clone().into(),
        connected: s.connected,
        read_only: false,
    }
}

/// Ctrl+W: closes the window as its close button does (SPEC §7.2), so unsaved macro changes
/// ask first.
pub fn close_window(w: &MainWindow) {
    let _ = w
        .window()
        .dispatch_event_with_result(slint::platform::WindowEvent::CloseRequested);
}

/// A key from the service while a key field listens (SPEC §5.2 Keys and keyboard layout):
/// once capture completes, the key or shortcut is written and the field stops listening.
/// Returns whether the window needs redrawing.
pub fn on_captured(
    app: &Rc<std::cell::RefCell<App>>,
    client: &Client,
    input: &str,
    value: i32,
) -> bool {
    let done = {
        let mut a = app.borrow_mut();
        let Some(c) = a.capture.as_mut() else {
            return false;
        };
        c.feed(input, value)
    };
    if let Some(keys) = done {
        if app
            .borrow()
            .capture
            .as_ref()
            .is_some_and(|c| c.slot == "settings")
        {
            // The quick-record shortcut (SPEC §5.1 Macros).
            let mut a = app.borrow_mut();
            a.capture = None;
            a.sync_capture(client);
            a.quick_captured(client, keys);
            return true;
        }
        let for_macro = app
            .borrow()
            .capture
            .as_ref()
            .is_some_and(|c| c.slot == "macro");
        if for_macro {
            // A macro step takes one key: the last one pressed (SPEC §5.1 Macros).
            let mut a = app.borrow_mut();
            a.capture = None;
            a.sync_capture(client);
            if let Some(k) = keys.last() {
                a.macro_step_key(*k);
            }
            return true;
        }
        let target = {
            let mut a = app.borrow_mut();
            a.capture = None;
            a.sync_capture(client);
            a.target()
        };
        if let Some((slot, input)) = target {
            let (m, _) = view::mapping_for(&app.borrow().data.config, &slot, &input);
            apply_mapping(
                app,
                client,
                ic_model::mapping::Mapping {
                    action: ic_model::mapping::Action::Key(keys),
                    ..m
                },
            );
        }
    }
    true
}

/// The rows *Show all devices* adds (SPEC §4.2, mockup v4): the app's own virtual devices,
/// then the others, greyed and read-only.
fn hidden_items(hidden: &[ic_ipc::ListedDevice]) -> Vec<DeviceItem> {
    use ic_ipc::ListedKind;
    let mut out = Vec::new();
    for (heading, own) in [("INPUT CONFIGURATOR’S OWN", true), ("OTHER", false)] {
        let rows: Vec<DeviceItem> = hidden
            .iter()
            .filter(|d| (d.kind == ListedKind::Own) == own)
            .map(|d| DeviceItem {
                key: format!("hidden/{}", d.node).into(),
                name: if own { &d.label } else { &d.name }.clone().into(),
                detail: if own {
                    "Input Configurator creates it. It can't be remapped.".into()
                } else if d.kind == ListedKind::Other {
                    "Another program's virtual device: remapping it would mean two remappers fighting over it.".into()
                } else {
                    "Not a keyboard, mouse or controller.".into()
                },
                status: if own {
                    "read-only".to_owned()
                } else {
                    format!("{} · read-only", d.node)
                }
                .into(),
                icon: 4,
                connected: true,
                read_only: true,
                ..DeviceItem::default()
            })
            .collect();
        if !rows.is_empty() {
            out.push(DeviceItem {
                heading: heading.into(),
                ..DeviceItem::default()
            });
            out.extend(rows);
        }
    }
    out
}

/// The Presets tab's controls (SPEC §5.1 Presets tab).
fn wire_presets(
    w: &MainWindow,
    app: Rc<std::cell::RefCell<App>>,
    client: Client,
    redraw: Rc<dyn Fn()>,
) {
    fn send(
        app: &Rc<std::cell::RefCell<App>>,
        client: &Client,
        edit: Result<crate::edit::Edit, String>,
    ) {
        let mut a = app.borrow_mut();
        match edit {
            Ok(e) => a.send_edit(client, e, "Presets"),
            Err(e) => a.show_toast(e, ""),
        }
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        let client = client.clone();
        w.on_tab_changed(move |t| {
            app.borrow_mut().change_tab(&client, t);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_pr_select(move |t, id, ctrl, shift| {
            let mut a = app.borrow_mut();
            let k = (t.to_string(), id.to_string());
            let builtin =
                k.1 == ic_model::ids::NO_PRESET || k.1 == ic_model::ids::NO_PRESET_EXCEPT_GLOBAL;
            // Multi-select (SPEC §5.1 Profiles); built-ins can't be deleted, so never picked.
            if !builtin && (ctrl || shift) {
                let order = a.preset_order();
                let current = a.preset_sel.clone().filter(|(_, p)| {
                    p != ic_model::ids::NO_PRESET && p != ic_model::ids::NO_PRESET_EXCEPT_GLOBAL
                });
                let (mut picked, mut anchor) = (
                    std::mem::take(&mut a.picked_presets),
                    a.preset_anchor.take(),
                );
                crate::bulk::pick(
                    &mut picked,
                    &mut anchor,
                    &order,
                    current.as_ref(),
                    &k,
                    ctrl,
                    shift,
                );
                a.picked_presets = picked;
                a.preset_anchor = anchor;
                drop(a);
                redraw();
                return;
            }
            a.picked_presets.clear();
            a.preset_anchor = Some(k);
            a.preset_sel = Some((t.to_string(), id.to_string()));
            a.selected = None;
            a.view = 0;
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_pr_select_all({
            let (app, redraw) = (app.clone(), redraw.clone());
            move || {
                let mut a = app.borrow_mut();
                a.picked_presets = a.preset_order();
                drop(a);
                redraw();
            }
        });
        w.on_pr_bulk_delete(move || {
            let mut a = app.borrow_mut();
            let items: Vec<ic_model::delete::Item> = a
                .preset_order()
                .into_iter()
                .filter(|k| a.picked_presets.contains(k))
                .map(|(type_id, id)| ic_model::delete::Item::Preset { type_id, id })
                .collect();
            if !items.is_empty() {
                a.dialog = Some(Dialog::BulkDelete(items));
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_pr_filter(move |q| {
            app.borrow_mut().preset_filter = q.to_string();
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_pr_new(move |t| {
            let edit = new_id().and_then(|id| {
                app.borrow_mut().preset_sel = Some((t.to_string(), id.clone()));
                crate::edit::new_preset_unassigned(&app.borrow().data, &t, &id)
            });
            send(&app, &client, edit);
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_pr_rename(move |name| {
            let sel = app.borrow().preset_sel.clone();
            let edit = sel
                .ok_or_else(|| "No preset.".to_owned())
                .and_then(|(t, id)| crate::edit::rename_preset(&app.borrow().data, &t, &id, &name));
            send(&app, &client, edit);
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_pr_duplicate(move || {
            let sel = app.borrow().preset_sel.clone();
            let edit = sel
                .ok_or_else(|| "No preset.".to_owned())
                .and_then(|(t, id)| Ok((t, id, new_id()?)))
                .and_then(|(t, id, new)| {
                    let e =
                        crate::edit::duplicate_preset_unassigned(&app.borrow().data, &t, &id, &new);
                    app.borrow_mut().preset_sel = Some((t, new));
                    e
                });
            send(&app, &client, edit);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_pr_delete(move || {
            let mut a = app.borrow_mut();
            if let Some((type_id, id)) = a.preset_sel.clone() {
                a.dialog = Some(Dialog::DeletePreset { type_id, id });
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_pf_delete(move || {
            let mut a = app.borrow_mut();
            if let Some(id) = a.shown_profile() {
                a.dialog = Some(Dialog::DeleteProfile(id));
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_pr_convert(move || {
            app.borrow_mut().open_convert();
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_pf_edit_preset(move |key| {
            let mut a = app.borrow_mut();
            let Some(pid) = a.shown_profile() else { return };
            let entry = a.data.config.profiles.get(&pid).and_then(|p| {
                p.entries
                    .iter()
                    .find(|(s, _)| s.to_string() == key.as_str())
                    .map(|(s, e)| (s.type_id.clone(), e.clone()))
            });
            if let Some((t, ic_model::profile::Entry::Preset(id))) = entry {
                a.preset_sel = Some((t, id));
                a.selected = None;
                a.tab = 2;
            }
            drop(a);
            redraw();
        });
    }
}

/// The Profiles tab's controls (SPEC §5.1 Profiles); each change is one batch (ADR 0022).
fn wire_profiles(
    w: &MainWindow,
    app: Rc<std::cell::RefCell<App>>,
    client: Client,
    redraw: Rc<dyn Fn()>,
) {
    fn send(
        app: &Rc<std::cell::RefCell<App>>,
        client: &Client,
        edit: Result<crate::edit::Edit, String>,
    ) {
        let mut a = app.borrow_mut();
        match edit {
            Ok(e) => a.send_edit(client, e, "Profiles"),
            Err(e) => a.show_toast(e, ""),
        }
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_pf_select(move |id, ctrl, shift| {
            let mut a = app.borrow_mut();
            let q = a.profile_filter.trim().to_lowercase();
            let order: Vec<String> = a
                .profile_list()
                .into_iter()
                .filter(|(_, n, _)| q.is_empty() || n.to_lowercase().contains(&q))
                .map(|(x, _, _)| x)
                .collect();
            let current = a.shown_profile();
            let (mut picked, mut anchor) = (
                std::mem::take(&mut a.picked_profiles),
                a.profile_anchor.take(),
            );
            let id = id.to_string();
            let only_selection = crate::bulk::pick(
                &mut picked,
                &mut anchor,
                &order,
                current.as_ref(),
                &id,
                ctrl,
                shift,
            );
            a.picked_profiles = picked;
            a.profile_anchor = anchor;
            if !only_selection {
                a.profile_sel = Some(id);
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_pf_select_all({
            let (app, redraw) = (app.clone(), redraw.clone());
            move || {
                let mut a = app.borrow_mut();
                let q = a.profile_filter.trim().to_lowercase();
                a.picked_profiles = a
                    .profile_list()
                    .into_iter()
                    .filter(|(_, n, _)| q.is_empty() || n.to_lowercase().contains(&q))
                    .map(|(x, _, _)| x)
                    .collect();
                drop(a);
                redraw();
            }
        });
        w.on_pf_bulk_delete(move || {
            let mut a = app.borrow_mut();
            let items: Vec<ic_model::delete::Item> = a
                .profile_list()
                .into_iter()
                .filter(|(id, _, _)| a.picked_profiles.contains(id))
                .map(|(id, _, _)| ic_model::delete::Item::Profile(id))
                .collect();
            if !items.is_empty() {
                a.dialog = Some(Dialog::BulkDelete(items));
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_pf_filter(move |t| {
            app.borrow_mut().profile_filter = t.to_string();
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_pf_new(move || {
            let edit = new_id().and_then(|id| {
                app.borrow_mut().profile_sel = Some(id.clone());
                crate::edit::new_profile(&app.borrow().data, &id)
            });
            send(&app, &client, edit);
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_pf_sort(move |az| {
            let edit = crate::edit::set_profile_sort(&app.borrow().data, az);
            send(&app, &client, edit);
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_pf_moved(move |id, to| {
            // `to` is a place in the list as shown (maybe filtered): the profile shown there.
            let edit = {
                let a = app.borrow();
                let q = a.profile_filter.trim().to_lowercase();
                let shown: Vec<String> = a
                    .profile_list()
                    .into_iter()
                    .filter(|(_, n, _)| q.is_empty() || n.to_lowercase().contains(&q))
                    .map(|(x, _, _)| x)
                    .collect();
                let full: Vec<String> = a.profile_list().into_iter().map(|(x, _, _)| x).collect();
                let target = shown.get(to.max(0) as usize).cloned();
                let at = target
                    .and_then(|t| full.iter().position(|x| *x == t))
                    .unwrap_or(full.len().saturating_sub(1));
                let from = full.iter().position(|x| x.as_str() == id.as_str());
                if from == Some(at) {
                    return;
                }
                crate::edit::move_profile(&a.data, &id, at)
            };
            send(&app, &client, edit);
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_pf_rename(move |t| {
            let edit = {
                let a = app.borrow();
                a.shown_profile()
                    .ok_or_else(|| "No profile.".to_owned())
                    .and_then(|id| crate::edit::rename_profile(&a.data, &id, &t))
            };
            send(&app, &client, edit);
            redraw();
        });
    }
    {
        let (app, client) = (app.clone(), client.clone());
        w.on_pf_activate(move || {
            if let Some(id) = app.borrow().shown_profile() {
                client.send(Request::SelectProfile { profile: id });
            }
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_pf_duplicate(move || {
            let source = app.borrow().shown_profile();
            let edit = source
                .ok_or_else(|| "No profile.".to_owned())
                .and_then(|src| Ok((src, new_id()?)))
                .and_then(|(src, id)| {
                    let e = crate::edit::duplicate_profile(&app.borrow().data, &src, &id);
                    app.borrow_mut().profile_sel = Some(id);
                    e
                });
            send(&app, &client, edit);
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_pf_set_entry(move |key, option| {
            let edit = {
                let a = app.borrow();
                let Some(pid) = a.shown_profile() else { return };
                let Some(slot) = view::slots(&a.data)
                    .into_iter()
                    .find(|s| s.key() == key.as_str())
                else {
                    return;
                };
                let pname = a
                    .data
                    .config
                    .profiles
                    .get(&pid)
                    .map_or_else(|| pid.clone(), |p| p.name.clone());
                if option.as_str() == "+ New preset…" {
                    new_id().and_then(|id| crate::edit::new_preset(&a.data, &slot, &pid, &id))
                } else {
                    match view::preset_choices(&a.data, &slot.slot)
                        .into_iter()
                        .find(|c| c.name == option.as_str())
                    {
                        Some(c) => crate::edit::set_entry(
                            &a.data,
                            &pid,
                            &slot.slot,
                            &c.id,
                            format!("{pname}: {} → {}", slot.name, c.name),
                        ),
                        None => return,
                    }
                }
            };
            send(&app, &client, edit);
            redraw();
        });
    }
}

/// Wires the window's callbacks to the state and the connection.
pub fn wire(w: &MainWindow, app: Rc<std::cell::RefCell<App>>, client: Client) {
    let weak = w.as_weak();
    let redraw = {
        let app = app.clone();
        let weak = weak.clone();
        let client = client.clone();
        move || {
            app.borrow_mut().sync_capture(&client);
            // "Unsaved changes" answered on closing: the window closes now.
            if std::mem::take(&mut app.borrow_mut().mac.quit) {
                app.borrow().window_closed();
                let _ = slint::quit_event_loop();
                return;
            }
            if let Some(w) = weak.upgrade() {
                app.borrow().render(&w);
            }
        }
    };
    let redraw: Rc<dyn Fn()> = Rc::new(redraw);
    {
        // Closing the window with unsaved macro changes asks first (SPEC §5.1 Macros).
        let (app, r) = (app.clone(), redraw.clone());
        w.window().on_close_requested(move || {
            let mut a = app.borrow_mut();
            if a.macro_dirty() && a.mac.saving.is_none() {
                a.dialog = Some(Dialog::Leave(crate::macros::Leave::Close));
                drop(a);
                r();
                return slint::CloseRequestResponse::KeepWindowShown;
            }
            a.window_closed();
            slint::CloseRequestResponse::HideWindow
        });
    }
    {
        let (app, r) = (app.clone(), redraw.clone());
        w.on_select_device(move |k| {
            {
                let mut a = app.borrow_mut();
                a.current = Some(k.to_string());
                a.selected = None;
                a.view = 0;
                a.live = None;
                // The drawing takes the focus back (SPEC §7.2).
                a.focus_request += 1;
            }
            r();
        });
    }
    {
        let (app, r) = (app.clone(), redraw.clone());
        w.on_select_view(move |i| {
            app.borrow_mut().view = i.max(0) as usize;
            r();
        });
    }
    {
        let (app, r) = (app.clone(), redraw.clone());
        w.on_pick(move |k| {
            app.borrow_mut().pick(&k);
            r();
        });
    }
    {
        let (app, r) = (app.clone(), redraw.clone());
        w.on_hit(move |x, y| {
            if app.borrow_mut().hit(f64::from(x), f64::from(y)) {
                r();
            }
        });
    }
    {
        let (app, r) = (app.clone(), redraw.clone());
        w.on_hover(move |x, y| {
            if app.borrow_mut().hover(f64::from(x), f64::from(y)) {
                r();
            }
        });
    }
    {
        let (app, client, r) = (app.clone(), client.clone(), redraw.clone());
        w.on_toggle_show_all(move || {
            let mut a = app.borrow_mut();
            let on = !a.data.config.settings.show_all_devices;
            let label = if on {
                "Show all devices"
            } else {
                "Hide the hidden devices"
            };
            match crate::edit::set_settings(&a.data, label.into(), |s| s.show_all_devices = on) {
                Ok(e) => a.send_edit(&client, e, "Settings"),
                Err(e) => a.show_toast(e, ""),
            }
            drop(a);
            r();
        });
    }
    {
        let client = client.clone();
        let app = app.clone();
        w.on_toggle_pause(move || {
            let paused = app
                .borrow()
                .data
                .status
                .as_ref()
                .is_some_and(|s| s.paused.is_some());
            client.send(if paused {
                Request::Resume
            } else {
                Request::Pause
            });
        });
    }
    {
        let (client, app) = (client.clone(), app.clone());
        w.on_undo(move || app.borrow_mut().undo_redo(&client, true));
    }
    {
        let (client, app) = (client.clone(), app.clone());
        w.on_redo(move || app.borrow_mut().undo_redo(&client, false));
    }
    wire_editor(w, app.clone(), client.clone(), redraw.clone());
    wire_settings(w, app.clone(), client.clone(), redraw.clone());
    {
        let (app, r) = (app.clone(), redraw.clone());
        w.on_test_set_all(move |all| {
            app.borrow_mut().test_all = all;
            r();
        });
    }
    {
        let (app, r) = (app.clone(), redraw.clone());
        w.on_test_freeze(move || {
            let mut a = app.borrow_mut();
            a.test_frozen = !a.test_frozen;
            drop(a);
            r();
        });
    }
    {
        let (app, r) = (app.clone(), redraw.clone());
        w.on_test_clear(move || {
            let mut a = app.borrow_mut();
            a.test_raw.clear();
            a.test_emitted.clear();
            drop(a);
            r();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_banner_act(move || {
            let action = app.borrow().banner().action;
            let mut a = app.borrow_mut();
            match action.as_str() {
                "Finish update" if a.install.installed().is_ok() => a.install.finish(),
                "Finish update" => a.show_toast(
                    "This copy isn’t installed: start the installed app from the menu.".into(),
                    "",
                ),
                "Fix device access" => a.install.root_step(false),
                _ => {
                    if let Err(e) = crate::client::start_service() {
                        a.show_toast(e, "");
                    }
                }
            }
            if a.install.screen.is_some() {
                a.dialog = Some(Dialog::Install);
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_banner_details(move || {
            let mut a = app.borrow_mut();
            let fix = !a.no_access().is_empty() && a.install.installed().is_ok();
            a.install.screen = Some(crate::install::details(fix));
            a.dialog = Some(Dialog::Install);
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_dev_fix_access_act(move || {
            let mut a = app.borrow_mut();
            if !a.install.busy() {
                a.install.root_step(false);
                a.dialog = Some(Dialog::Install);
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_dev_helper_act(move || {
            let mut a = app.borrow_mut();
            if !a.install.busy() {
                a.install.screen = Some(crate::install::Screen::HelperWhy);
                a.dialog = Some(Dialog::Install);
            }
            drop(a);
            redraw();
        });
    }
}

/// A button of an install, update or uninstall dialog (SPEC §6.3): its action (`confirm`), or
/// Cancel / Close. A flow that talks to the service pauses the window's connection first.
pub fn install_answer(a: &mut App, client: &Client, confirm: bool) {
    use crate::install::{Screen, Then};
    let screen = a.install.screen.take();
    match (screen, confirm) {
        (Some(Screen::Setup), true) => {
            client.pause();
            a.install.first_run();
        }
        (Some(Screen::Setup), false) => a.install.exit = Some(Then::Quit),
        (Some(Screen::OfferUpdate { .. }), true) => {
            client.pause();
            a.install.update(None);
        }
        // "Open version …": the installed one.
        (Some(Screen::OfferUpdate { .. }), false) => a.install.exit = Some(Then::Relaunch),
        (Some(Screen::Update(r)), true) => {
            client.pause();
            a.install.update(Some(r));
        }
        (Some(Screen::HelperWhy), true) => a.install.root_step(true),
        (Some(Screen::Uninstall { system, config }), true) => {
            client.pause();
            a.install
                .uninstall(ic_install::uninstall::Options { system, config });
        }
        // Nothing interrupts a running flow.
        (Some(s @ Screen::Working { .. }), _) => a.install.screen = Some(s),
        (Some(Screen::Message(m)), true) if m.then == Then::FixAccess => {
            a.install.root_step(false);
        }
        (Some(Screen::Message(m)), c) => {
            a.install.exit = match (m.then, c) {
                // A downloaded copy's "Quit" next to "Open Input Configurator".
                (Then::Relaunch, false) => Some(Then::Quit),
                (Then::Close | Then::FixAccess, _) => None,
                (t, _) => Some(t),
            };
        }
        _ => {}
    }
    if a.install.screen.is_some() {
        a.dialog = Some(Dialog::Install);
    }
}

/// A new item id: a random (v4) UUID (ADR 0015).
pub fn new_id() -> Result<String, String> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .map_err(|e| format!("/dev/urandom: {e}"))?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    ))
}

/// Writes a new mapping for the selected button, as its Global button when it is one.
fn apply_mapping(
    app: &Rc<std::cell::RefCell<App>>,
    client: &Client,
    new: ic_model::mapping::Mapping,
) {
    let mut a = app.borrow_mut();
    a.key_pending = None;
    let Some((slot, input)) = a.target() else {
        return;
    };
    let (_, src) = view::mapping_for(&a.data.config, &slot, &input);
    let global = src == view::Source::Global;
    let default = view::default_label(slot.definition, &input);
    let value = crate::labels::action_label(&new.action, &default, &|kind, id| match kind {
        "macro" => a
            .data
            .config
            .macros
            .get(id)
            .map_or_else(|| id.to_owned(), |m| m.name.clone()),
        "profile" => a
            .data
            .config
            .profiles
            .get(id)
            .map_or_else(|| id.to_owned(), |p| p.name.clone()),
        _ => view::preset_label(&a.data.config, &slot.slot.type_id, id),
    });
    let label = format!("{} → {value}", view::input_name(slot.definition, &input));
    let place = if global {
        "Global button".to_owned()
    } else {
        format!("preset “{}”", slot.preset_label)
    };
    if !global && let Some(shared) = a.shared_edit(&slot, &input, &new, &label) {
        a.dialog = Some(Dialog::Shared(shared));
        return;
    }
    match crate::edit::set_mapping(&a.data, &slot, &input, new, global, label) {
        Ok(edit) => a.send_edit(client, edit, &place),
        Err(e) => a.show_toast(e, ""),
    }
}

/// The answer to the shared-preset dialog: 0 a copy for this slot only, 1 everywhere.
fn answer_shared(app: &Rc<std::cell::RefCell<App>>, client: &Client, e: SharedEdit, choice: i32) {
    let mut a = app.borrow_mut();
    let Some(slot) = a.slot_by_key(&e.slot) else {
        return;
    };
    if choice == 1 {
        a.dont_ask
            .insert((slot.slot.type_id.clone(), slot.preset_id.clone()));
        let place = format!("preset “{}”", slot.preset_label);
        match crate::edit::set_mapping(&a.data, &slot, &e.input, e.mapping, false, e.label) {
            Ok(edit) => a.send_edit(client, edit, &place),
            Err(err) => a.show_toast(err, ""),
        }
        return;
    }
    let profile = a.data.status.as_ref().and_then(|s| s.profile_id.clone());
    let copy_id = new_id();
    let result = profile
        .ok_or_else(|| "No profile is active.".to_owned())
        .and_then(|p| Ok((p, copy_id.clone()?)))
        .and_then(|(p, id)| {
            crate::edit::copy_with_change(
                &a.data,
                &slot,
                (!e.unassigned).then_some(p.as_str()),
                &id,
                &e.suffix,
                &e.input,
                e.mapping,
                e.label,
            )
        });
    match result {
        Ok(edit) => {
            a.send_edit(client, edit, "a copy for this slot only");
            // The copy becomes the temporary preset; the profile stays as it is.
            if e.temporary
                && let Ok(id) = copy_id
            {
                client.send(Request::SetTemporaryPreset {
                    slot: e.slot.clone(),
                    preset: id,
                });
            }
        }
        Err(err) => a.show_toast(err, ""),
    }
}

/// The editor's controls (SPEC §5.1 Remapping model, §7.4: changes apply at once).
pub fn wire_editor(
    w: &MainWindow,
    app: Rc<std::cell::RefCell<App>>,
    client: Client,
    redraw: Rc<dyn Fn()>,
) {
    use ic_model::mapping::{Behaviour, Mapping};
    let current = |app: &Rc<std::cell::RefCell<App>>| -> Option<(Slot, String, Mapping)> {
        let a = app.borrow();
        let (slot, input) = a.target()?;
        let (m, _) = view::mapping_for(&a.data.config, &slot, &input);
        Some((slot, input, m))
    };
    macro_rules! on {
        ($setter:ident, |$($arg:ident),*| $body:expr) => {{
            let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
            w.$setter(move |$($arg),*| {
                let new: Option<Mapping> = (|| -> Option<Mapping> {
                    let (slot, input, m) = current(&app)?;
                    let _ = (&slot, &input);
                    ($body)(&app, slot, input, m)
                })();
                if let Some(new) = new {
                    apply_mapping(&app, &client, new);
                }
                redraw();
            });
        }};
    }
    on!(on_ed_action, |tile| {
        |app: &Rc<std::cell::RefCell<App>>, slot: Slot, input: String, m: Mapping| {
            let mut a = app.borrow_mut();
            a.key_pending = None;
            a.capture = None;
            a.memory.remember(&slot, &input, &m);
            let (new, restored) =
                editor::with_tile(&a.data, &slot, &input, &m, tile.max(0) as usize, &a.memory);
            a.restored = if restored {
                format!(
                    "Restored your previous {} setting",
                    editor::TILES[tile.max(0) as usize].to_lowercase()
                )
            } else {
                String::new()
            };
            if matches!(&new.action, ic_model::mapping::Action::Key(k) if k.is_empty()) {
                // A key needs capturing first: nothing is written until one is captured.
                a.key_pending = Some((slot.key(), input.clone()));
                a.start_capture(&slot, &input);
                return None;
            }
            Some(new)
        }
    });
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_ed_macro_edit(move || {
            let id = current(&app).and_then(|(_, _, m)| match m.action {
                ic_model::mapping::Action::Macro(id) => Some(id),
                _ => None,
            });
            if let Some(id) = id {
                app.borrow_mut().macro_from_button(&client, Some(id));
            }
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_ed_macro_new(move || {
            app.borrow_mut().macro_from_button(&client, None);
            redraw();
        });
    }
    on!(on_ed_behaviour, |b| {
        |_app: &Rc<std::cell::RefCell<App>>, _s: Slot, _i: String, m: Mapping| {
            let behaviour = [
                Behaviour::Normal,
                Behaviour::Toggle,
                Behaviour::Turbo,
                Behaviour::ToggleTurbo,
            ][b.clamp(0, 3) as usize];
            Some(Mapping { behaviour, ..m })
        }
    });
    on!(on_ed_option, |o| |app: &Rc<std::cell::RefCell<App>>,
                           _s: Slot,
                           _i: String,
                           m: Mapping| {
        editor::with_option(&app.borrow().data, &m, &o)
    });
    on!(on_ed_target, |o| |app: &Rc<std::cell::RefCell<App>>,
                           slot: Slot,
                           _i: String,
                           m: Mapping| {
        let device = matches!(m.action, ic_model::mapping::Action::Preset(_));
        editor::with_target(&app.borrow().data, &slot, &m, device, &o)
    });
    on!(on_ed_switch_mode, |o| {
        |app: &Rc<std::cell::RefCell<App>>, _s: Slot, _i: String, m: Mapping| {
            editor::with_switch_mode(&app.borrow().data, &m, &o)
        }
    });
    on!(on_ed_cycle_add, |o| {
        |app: &Rc<std::cell::RefCell<App>>, slot: Slot, _i: String, m: Mapping| {
            editor::with_cycle(&app.borrow().data, &slot, &m, editor::CycleEdit::Add(&o))
        }
    });
    on!(on_ed_cycle_move, |i, d| {
        |app: &Rc<std::cell::RefCell<App>>, slot: Slot, _i: String, m: Mapping| {
            let edit = editor::CycleEdit::Move(usize::try_from(i).ok()?, d);
            editor::with_cycle(&app.borrow().data, &slot, &m, edit)
        }
    });
    on!(on_ed_cycle_remove, |i| {
        |app: &Rc<std::cell::RefCell<App>>, slot: Slot, _i: String, m: Mapping| {
            let edit = editor::CycleEdit::Remove(usize::try_from(i).ok()?);
            editor::with_cycle(&app.borrow().data, &slot, &m, edit)
        }
    });
    {
        // The callouts' one action: the pointer speed hint's *Got it*.
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_ed_callout(move |_| {
            let slot = app.borrow().current.clone();
            if let Some(slot) = slot {
                client.send(Request::PointerHintSeen { slot });
            }
            redraw();
        });
    }
    on!(on_ed_scope, |i| |app: &Rc<std::cell::RefCell<App>>,
                          slot: Slot,
                          _i: String,
                          m: Mapping| {
        let device = i == 1;
        let target = if device { "No preset" } else { "Next profile" };
        editor::with_target(&app.borrow().data, &slot, &m, device, target)
    });
    on!(on_ed_interval, |k, t| {
        |_app: &Rc<std::cell::RefCell<App>>, _s: Slot, _i: String, m: Mapping| {
            editor::with_interval(&m, k, &t).filter(|n| *n != m)
        }
    });
    on!(on_ed_interval_mode, |fixed| {
        |_app: &Rc<std::cell::RefCell<App>>, _s: Slot, _i: String, m: Mapping| {
            Some(editor::with_interval_mode(&m, fixed))
        }
    });
    on!(on_ed_trigger, |v| |_app: &Rc<std::cell::RefCell<App>>,
                            _s: Slot,
                            _i: String,
                            m: Mapping| {
        let p = u8::try_from(v.clamp(10, 90)).unwrap_or(50);
        Some(Mapping {
            press_point: Some(p),
            ..m
        })
    });
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_ed_reset(move || {
            if current(&app).is_some() {
                apply_mapping(&app, &client, Mapping::default());
            }
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_ed_global(move || {
            let mut a = app.borrow_mut();
            let Some((slot, input)) = a.target() else {
                return;
            };
            let (m, src) = view::mapping_for(&a.data.config, &slot, &input);
            let on = src != view::Source::Global;
            let name = view::input_name(slot.definition, &input);
            let label = format!("{name}: Global button {}", if on { "on" } else { "off" });
            match crate::edit::set_global(&a.data, &slot, &input, on, m, label) {
                Ok(e) => a.send_edit(&client, e, &slot.name),
                Err(e) => a.show_toast(e, ""),
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_ed_create_preset(move || {
            let mut a = app.borrow_mut();
            let Some((slot, _)) = a.target() else { return };
            let profile = a.data.status.as_ref().and_then(|s| s.profile_id.clone());
            let result = profile
                .ok_or_else(|| "No profile is active.".to_owned())
                .and_then(|p| Ok((p, new_id()?)))
                .and_then(|(p, id)| crate::edit::new_preset(&a.data, &slot, &p, &id));
            match result {
                Ok(e) => a.send_edit(&client, e, "from the device's defaults"),
                Err(e) => a.show_toast(e, ""),
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_ed_capture(move || {
            let mut a = app.borrow_mut();
            if a.capture.take().is_none()
                && let Some((slot, input)) = a.target()
            {
                a.start_capture(&slot, &input);
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, client) = (app.clone(), client.clone());
        w.on_pick_panel(move |v| {
            if let Some((slot, _)) = app.borrow().target_slot() {
                client.send(Request::SetPanel {
                    slot: slot.key(),
                    variant: v.to_string(),
                });
            }
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_dialog_choose(move |i| {
            let d = app.borrow_mut().dialog.take();
            match d {
                Some(Dialog::Shared(e)) => answer_shared(&app, &client, e, i),
                Some(Dialog::ConvertPick {
                    type_id,
                    id,
                    targets,
                }) => {
                    if let Some((target, _)) = targets.get(i.max(0) as usize).cloned() {
                        app.borrow_mut().dialog = Some(Dialog::ConvertPreview {
                            type_id,
                            id,
                            target,
                        });
                    }
                }
                Some(Dialog::Leave(to)) => {
                    let mut a = app.borrow_mut();
                    if i == 0 {
                        a.save_macro(&client, Some(to));
                    } else {
                        a.drop_recovery();
                        a.go(&client, to);
                    }
                }
                Some(Dialog::MacroChanged(_)) => app.borrow_mut().resolve_changed(i == 0),
                Some(Dialog::RestoreDraft(r)) => app.borrow_mut().restore_draft(*r, Some(i == 0)),
                Some(Dialog::BulkDelete(items)) => {
                    app.borrow_mut().bulk_delete(&client, &items, true)
                }
                _ => {}
            }
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_dialog_field(move |t| {
            if let Some(Dialog::RenamePreset { text, .. }) = app.borrow_mut().dialog.as_mut() {
                *text = t.to_string();
            }
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_open_presets_at(move |x, y| {
            let mut a = app.borrow_mut();
            a.menu = match a.menu.take() {
                Some(_) => None,
                None => a.target_slot().map(|(s, _)| (s.key(), x, y)),
            };
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_menu_close(move || {
            let mut a = app.borrow_mut();
            a.menu = None;
            a.profile_menu = None;
            a.history_menu = None;
            a.menu_query.clear();
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_menu_filter(move |t| {
            app.borrow_mut().menu_query = t.to_string();
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_open_profiles_at(move |x, y| {
            let mut a = app.borrow_mut();
            a.menu = None;
            a.history_menu = None;
            a.profile_menu = match a.profile_menu.take() {
                Some(_) => None,
                None => Some((x, y)),
            };
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_open_history_at(move |x, y| {
            let mut a = app.borrow_mut();
            a.menu = None;
            a.profile_menu = None;
            a.history_menu = match a.history_menu.take() {
                Some(_) => None,
                None => Some((x, y)),
            };
            drop(a);
            redraw();
        });
    }
    {
        let (app, client, redraw, weak) =
            (app.clone(), client.clone(), redraw.clone(), w.as_weak());
        w.on_shortcut(move |text, shift| {
            let Some(s) = Shortcut::from_key(&text.to_lowercase(), shift) else {
                return false;
            };
            let close = app.borrow_mut().run_shortcut(&client, s);
            if close && let Some(w) = weak.upgrade() {
                close_window(&w);
            }
            redraw();
            true
        });
    }
    wire_profiles(w, app.clone(), client.clone(), redraw.clone());
    wire_presets(w, app.clone(), client.clone(), redraw.clone());
    crate::macros::wire(w, app.clone(), client.clone(), redraw.clone());
    crate::prefs::wire(w, app.clone(), client.clone(), redraw.clone());
    crate::sharing::wire(w, app.clone(), client.clone(), redraw.clone());
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_reset_file(move |path| {
            // The service writes a fresh file, keeps the broken one and records the step.
            let mut a = app.borrow_mut();
            if client
                .send(Request::Reset {
                    path: path.to_string(),
                })
                .is_some()
            {
                a.toast_focus = None;
                a.show_toast(format!("Reset {path}"), "Undo");
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_toast_show(move || {
            app.borrow_mut().show_toast_item();
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_menu_pick(move |tag| {
            app.borrow_mut().menu_pick(&client, &tag);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        let client = client.clone();
        w.on_dialog_cancel(move || {
            let mut a = app.borrow_mut();
            match a.dialog.take() {
                // Cancel on the restore offer discards the draft (SPEC §5.1 Macros).
                Some(Dialog::RestoreDraft(r)) => a.restore_draft(*r, None),
                Some(Dialog::Install) => install_answer(&mut a, &client, false),
                _ => {}
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_dialog_confirm(move || {
            let mut a = app.borrow_mut();
            match a.dialog.take() {
                Some(Dialog::Install) => install_answer(&mut a, &client, true),
                Some(d) => a.confirm(&client, d),
                None => {}
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_dialog_toggle(move |i| {
            app.borrow_mut().install.toggle(i);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_ed_toggle_keylist(move || {
            let mut a = app.borrow_mut();
            // The list and capture are two ways to pick: opening one closes the other.
            a.capture = None;
            a.keylist = match a.keylist.take() {
                Some(_) => None,
                None => a.target().map(|(slot, input)| (slot.key(), input)),
            };
            a.keylist_query.clear();
            a.keylist_mods = [false; 4];
            drop(a);
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_ed_keylist_search(move |q| {
            app.borrow_mut().keylist_query = q.to_string();
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_ed_keylist_mod(move |i| {
            if let Some(m) = app.borrow_mut().keylist_mods.get_mut(i.max(0) as usize) {
                *m = !*m;
            }
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_ed_pick_key(move |code| {
            let picked = {
                let mut a = app.borrow_mut();
                let mods = [
                    "KEY_LEFTCTRL",
                    "KEY_LEFTSHIFT",
                    "KEY_LEFTALT",
                    "KEY_LEFTMETA",
                ];
                let keys: Option<Vec<ic_codes::Code>> = mods
                    .iter()
                    .zip(a.keylist_mods)
                    .filter(|(_, on)| *on)
                    .map(|(m, _)| ic_codes::Code::from_name(m))
                    .chain(std::iter::once(ic_codes::Code::from_name(&code)))
                    .collect();
                a.keylist = None;
                keys.zip(a.target())
            };
            if let Some((keys, (slot, input))) = picked {
                let (m, _) = view::mapping_for(&app.borrow().data.config, &slot, &input);
                apply_mapping(
                    &app,
                    &client,
                    ic_model::mapping::Mapping {
                        action: ic_model::mapping::Action::Key(keys),
                        ..m
                    },
                );
            }
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_toast_act(move || {
            let mut a = app.borrow_mut();
            let undo = a.toast_action == "Undo";
            a.undo_redo(&client, undo);
            drop(a);
            redraw();
        });
    }
}

/// The Device settings view's controls (SPEC §4.2, §5.1 DPI).
pub fn wire_settings(
    w: &MainWindow,
    app: Rc<std::cell::RefCell<App>>,
    client: Client,
    redraw: Rc<dyn Fn()>,
) {
    fn current(app: &App) -> Option<(Slot, Vec<Slot>)> {
        let (slots, at) = app.slots();
        Some((slots.get(at?)?.clone(), slots))
    }
    fn send(
        app: &Rc<std::cell::RefCell<App>>,
        client: &Client,
        edit: Result<crate::edit::Edit, String>,
        place: &str,
    ) {
        let mut a = app.borrow_mut();
        match edit {
            Ok(e) => a.send_edit(client, e, place),
            Err(e) => a.show_toast(e, ""),
        }
    }
    fn stages(app: &App, slot: &Slot) -> Vec<u32> {
        app.data
            .config
            .device_settings
            .get(&slot.slot)
            .and_then(|d| d.dpi_stages.clone())
            .unwrap_or_else(|| vec![1800])
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_st_name(move |name| {
            let edit = {
                let a = app.borrow();
                let Some((slot, all)) = current(&a) else {
                    return;
                };
                let same = a
                    .data
                    .config
                    .device_settings
                    .get(&slot.slot)
                    .and_then(|d| d.name.clone())
                    .unwrap_or_default();
                if same == name.trim() {
                    return;
                }
                crate::edit::set_slot_name(&a.data, &slot, &all, &name)
            };
            send(&app, &client, edit, "device settings");
            redraw();
        });
    }
    {
        let (app, client) = (app.clone(), client.clone());
        w.on_st_identify(move || {
            if let Some((slot, _)) = current(&app.borrow()) {
                client.send(Request::Identify { slot: slot.key() });
            }
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_st_stage(move |i, v| {
            let edit = {
                let a = app.borrow();
                let Some((slot, _)) = current(&a) else { return };
                let mut st = stages(&a, &slot);
                let Some(x) = st.get_mut(i.max(0) as usize) else {
                    return;
                };
                *x = u32::try_from(v).unwrap_or(*x);
                crate::edit::set_dpi_stages(
                    &a.data,
                    &slot,
                    Some(st),
                    format!("DPI stage {}: {v}", i + 1),
                )
            };
            send(&app, &client, edit, "device settings");
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_st_add_stage(move || {
            let edit = {
                let a = app.borrow();
                let Some((slot, _)) = current(&a) else { return };
                let max = slot
                    .definition
                    .and_then(|d| d.dpi.as_ref())
                    .map_or(16000, |d| d.max);
                let mut st = stages(&a, &slot);
                let last = *st.last().unwrap_or(&800);
                st.push((last + 800).min(max));
                crate::edit::set_dpi_stages(&a.data, &slot, Some(st), "Add a DPI stage".into())
            };
            send(&app, &client, edit, "device settings");
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_st_delete_stage(move |i| {
            let edit = {
                let a = app.borrow();
                let Some((slot, _)) = current(&a) else { return };
                let mut st = stages(&a, &slot);
                if (i.max(0) as usize) < st.len() {
                    st.remove(i.max(0) as usize);
                }
                crate::edit::set_dpi_stages(
                    &a.data,
                    &slot,
                    Some(st),
                    format!("Delete DPI stage {}", i + 1),
                )
            };
            send(&app, &client, edit, "device settings");
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_st_own_dpi(move || {
            let edit = {
                let a = app.borrow();
                let Some((slot, _)) = current(&a) else { return };
                crate::edit::set_dpi_stages(&a.data, &slot, None, "Use the mouse's own DPI".into())
            };
            send(&app, &client, edit, "device settings");
            redraw();
        });
    }
    {
        let (app, client, redraw) = (app.clone(), client.clone(), redraw.clone());
        w.on_st_start(move |o| {
            let edit = {
                let a = app.borrow();
                let Some((slot, _)) = current(&a) else { return };
                let stage = o
                    .strip_prefix("Stage ")
                    .and_then(|r| r.split(' ').next())
                    .and_then(|n| n.parse().ok());
                crate::edit::set_start_dpi(&a.data, &slot, stage)
            };
            send(&app, &client, edit, "preset");
            redraw();
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_st_forget(move || {
            let mut a = app.borrow_mut();
            if let Some((slot, _)) = current(&a) {
                a.dialog = Some(Dialog::Forget(slot.key()));
            }
            drop(a);
            redraw();
        });
    }
    {
        let (app, client) = (app.clone(), client.clone());
        w.on_st_use_stage(move |n| {
            let a = app.borrow();
            if let Some((slot, _)) = current(&a) {
                client.send(Request::SetDpiStage {
                    slot: slot.key(),
                    stage: n.max(1) as u32,
                });
            }
        });
    }
    {
        let (app, redraw) = (app.clone(), redraw.clone());
        w.on_st_release(move || {
            let mut a = app.borrow_mut();
            if let Some((slot, _)) = current(&a) {
                a.dialog = Some(Dialog::Release(slot.key()));
            }
            drop(a);
            redraw();
        });
    }
}
