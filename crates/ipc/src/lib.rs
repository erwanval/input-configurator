//! GUI <-> service messages and their framing (ADR 0014).
//!
//! No I/O: framing works on byte buffers; the service and the GUI own the socket (ADR 0013).
//!
//! On a connection, the service sends its [`Hello`] line, the client answers with its own, and
//! from then on every message is a [frame](encode): a 4-byte little-endian length, then that
//! many bytes of JSON.

use serde::{Deserialize, Serialize};

/// Bumped whenever a message after the hello changes.
pub const IPC_VERSION: u32 = 1;
/// The app's version, which the GUI and the service share (`SPEC.md` §6.3). Test releases
/// (`cargo xtask release-test`, ADR 0020) set `IC_TEST_VERSION` at build time to play an update
/// between two versions of one source tree; `cargo xtask release` refuses to run with it set.
pub const APP_VERSION: &str = match option_env!("IC_TEST_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
/// The socket's name in `$XDG_RUNTIME_DIR/input-configurator/`.
pub const SOCKET: &str = "service.sock";
/// A hello line is at most this long, newline included.
pub const HELLO_MAX: usize = 128;
/// A larger frame closes the connection.
pub const FRAME_MAX: usize = 16 * 1024 * 1024;

const MAGIC: &str = "ICFG-HELLO";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Service,
    Gui,
    Cli,
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Role::Service => "service",
            Role::Gui => "gui",
            Role::Cli => "cli",
        }
    }
}

/// `ICFG-HELLO <ipc-version> <app-version> <role>\n`. Its shape never changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    pub ipc_version: u32,
    pub app_version: String,
    pub role: Role,
}

impl Hello {
    pub fn new(role: Role, app_version: &str) -> Hello {
        Hello {
            ipc_version: IPC_VERSION,
            app_version: app_version.to_owned(),
            role,
        }
    }

    pub fn to_line(&self) -> String {
        format!(
            "{MAGIC} {} {} {}\n",
            self.ipc_version,
            self.app_version,
            self.role.as_str()
        )
    }

    /// Parses one line, with or without its newline.
    pub fn parse(line: &str) -> Result<Hello, String> {
        if line.len() > HELLO_MAX {
            return Err("hello line too long".into());
        }
        let mut f = line.trim_end_matches('\n').split(' ');
        let (Some(MAGIC), Some(ipc), Some(app), Some(role), None) =
            (f.next(), f.next(), f.next(), f.next(), f.next())
        else {
            return Err("not an Input Configurator hello".into());
        };
        let role = match role {
            "service" => Role::Service,
            "gui" => Role::Gui,
            "cli" => Role::Cli,
            other => return Err(format!("unknown role `{other}`")),
        };
        Ok(Hello {
            ipc_version: ipc.parse().map_err(|_| "bad IPC version".to_string())?,
            app_version: app.to_owned(),
            role,
        })
    }

    /// Both sides run the same version: nothing after the hello is parsed across versions.
    pub fn matches(&self, other: &Hello) -> bool {
        self.ipc_version == other.ipc_version && self.app_version == other.app_version
    }
}

// ---------------------------------------------------------------------------------------------
// Messages

/// From a client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ClientMessage {
    pub id: u64,
    pub body: Request,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Request {
    Status,
    Pause,
    Resume,
    /// *Reset* a broken configuration file, named by its path in the configuration folder
    /// (`SPEC.md` §5.2 Emergency stop and failures).
    Reset {
        path: String,
    },
    /// Select a profile, by id or by name (`SPEC.md` §5.1 Profiles). Ends temporary presets.
    SelectProfile {
        profile: String,
    },
    /// Give a slot (`<type-id>/<slot>`) a preset in the active profile, by id or name, or
    /// `none` / `none-except-global-buttons` (the Preset menu). Ends its temporary preset.
    SetPreset {
        slot: String,
        preset: String,
    },
    /// Rumble a controller's slot (`<type-id>/<slot>`) twice, so the user can tell identical pads
    /// apart (`SPEC.md` §5.2 Controllers).
    Identify {
        slot: String,
    },
    /// Start or stop the keystroke streams: physical inputs (press to find, the Test view) and
    /// what the service emits (live feedback). GUI only; they stop when it disconnects.
    Subscribe {
        inputs: bool,
        outputs: bool,
    },
    /// Where the cursor is, in KDE's logical pixels, read through the KWin bridge (ADR 0017).
    /// An error outside KDE.
    Cursor,
    /// The GUI recorder's Record (`SPEC.md` §5.1 Macros): records what reaches the desktop
    /// until [`Request::StopRecording`], with the recorder options from the settings. GUI only.
    StartRecording,
    /// The GUI recorder's Stop: answered with [`Reply::Recorded`]. GUI only.
    StopRecording,
    /// The GUI window gained or lost focus ("Ignore input while this window has focus"). GUI
    /// only.
    RecordFocus {
        focused: bool,
    },
    /// Quick record, as the tray's *Record macro* / *Stop recording*: starts a recording, or
    /// stops the one running and saves it as "Quick recording N".
    QuickRecord,
    /// The whole configuration: every item file's text and version (ADR 0022).
    Config,
    /// One user action as a batch of whole item files (ADR 0022): refused as a whole if a
    /// file's version isn't the one given, or a new text can't be loaded. GUI only.
    Apply {
        /// For the history and its toast ("Side 3 → Ctrl+C").
        label: String,
        /// Opaque to the service: what the toast shows when clicked.
        #[serde(default)]
        focus: Option<String>,
        changes: Vec<Change>,
    },
    /// Undo the newest step of the history (`SPEC.md` §5.2 Undo and redo). GUI only.
    Undo,
    /// Redo the newest undone step. GUI only.
    Redo,
    /// A key field starts (`on`) or stops listening (`SPEC.md` §5.2 Keys and keyboard layout):
    /// the service grabs every keyboard node without pointer axes, and the keys of the nodes it
    /// captures reach the GUI as [`StreamEvent::Input`], subscribed or not. It ends by itself
    /// after 10 s ([`Event::CaptureEnded`]) and when the GUI disconnects. GUI only.
    Capture {
        on: bool,
    },
    /// *Forget this slot* (`<type-id>/<slot>`, `SPEC.md` §4.2), on a slot that isn't
    /// connected: its device settings, state and profile entries go, the slots above it move
    /// down one place unless one of them is connected, its kept virtual pad is destroyed, and
    /// the type file goes with a type left with nothing. One undo step. Answered with
    /// [`Reply::Applied`]. GUI only.
    ForgetSlot {
        slot: String,
    },
    /// *Release this controller* (`SPEC.md` §4.2): destroys the kept virtual pad of a slot that
    /// isn't connected; the slot keeps its settings and profile entries. Not an undo step.
    /// Answered with [`Reply::Status`]. GUI only.
    ReleaseController {
        slot: String,
    },
    /// The GUI showed a mouse's pointer speed hint and the user dismissed it (`SPEC.md` §5.2
    /// Virtual devices). Answered with [`Reply::Status`]. GUI only.
    PointerHintSeen {
        slot: String,
    },
    /// *Show all devices* (`SPEC.md` §4.2): every input device the device list hides, all
    /// read-only. Answered with [`Reply::AllDevices`].
    AllDevices,
    /// The panel in use, picked in the GUI (`SPEC.md` §5.2 Naga side panels): `variant` is one
    /// of the slot's definition variants (`side12`); not one marked unsupported. Saved in the
    /// state file. GUI only.
    SetPanel {
        slot: String,
        variant: String,
    },
    /// Puts a mouse on one of its DPI stages now (1 is the first), as a *Set DPI stage* button
    /// would: until the next DPI action or preset change (`SPEC.md` §5.1 DPI, mockup v4).
    /// GUI only.
    SetDpiStage {
        slot: String,
        stage: u32,
    },
    /// Makes a preset the connected slot's temporary preset, as a *this device's preset → X*
    /// button would; the profile doesn't change (`SPEC.md` §5.1 Profiles: the copy of a shared
    /// preset that is active only as a temporary preset). GUI only.
    SetTemporaryPreset {
        slot: String,
        preset: String,
    },
    /// The generic definitions the service knows (`SPEC.md` §6.5): every generic type with a
    /// connected device or a usable type file. Answered with [`Reply::Definitions`]; changes
    /// come as [`Event::DefinitionsChanged`]. The CLI may send it: it is read-only.
    Definitions,
    /// The `.icx` files in the backups folder (`SPEC.md` §5.1 Backups), newest first. Answered
    /// with [`Reply::Backups`]. Read-only.
    Backups,
    /// An import (`SPEC.md` §5.1 Import): the items the GUI's import dialog computed (ADR 0022:
    /// the merge rules run in the GUI), written as one batch like [`Request::Apply`], but not
    /// an undo step: an import is undone by restoring the backup made before it. With
    /// `backup`, a full backup (`before-import-…`) is saved first, its `created-by` the
    /// imported file's name, `source`. Type files (`types/<type-id>.toml`) may be in the
    /// batch: the definitions of imported types the app doesn't know yet. Answered with
    /// [`Reply::Imported`]. GUI only.
    Import {
        source: String,
        backup: bool,
        changes: Vec<Change>,
    },
    /// *Restore* a full backup of the backups folder, by file name (`SPEC.md` §5.1 Backups):
    /// saves a `before-restore-…` backup, then replaces the whole configuration with it.
    /// Answered with [`Reply::Restored`]. GUI only.
    Restore {
        file: String,
    },
    /// The update's before-update backup (`SPEC.md` §5.1 Backups, §6.3 Updates), written by
    /// this (old) service before the binaries are replaced: a full backup that also carries
    /// `settings.toml`, named `before-update-<this version>-<to>-…`. Answered with
    /// [`Reply::BackupSaved`]. GUI only.
    BackupBeforeUpdate {
        to: String,
    },
}

/// A backup in the backups folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct BackupInfo {
    /// Its file name in the backups folder.
    pub file: String,
    /// The whole path, for an import from it.
    pub path: String,
    /// `before-import`, `before-restore`, `before-update` or `export`; empty when unreadable.
    pub kind: String,
    /// When it was made, as written (`2026-12-02T21:14:02+01:00`).
    pub created: String,
    pub app_version: String,
    #[serde(default)]
    pub created_by: Option<String>,
    /// A full backup, which *Restore* can use.
    pub full: bool,
    /// Why it can't be read, if it can't ("made by a newer version…").
    #[serde(default)]
    pub problem: Option<String>,
}

/// A generic type's definition (ADR 0018), for the GUI's drawings, lists and *Convert to…*.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct TypeDefinition {
    pub type_id: String,
    /// The definition in the type file format (`ic_definitions::Definition::parse` reads it):
    /// the connected device's codes merged into its type file's, or the type file's alone.
    pub toml: String,
}

/// One file of an [`Request::Apply`] batch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Change {
    /// Relative to the configuration folder: `presets/<type-id>/<id>.toml`.
    pub path: String,
    /// The version the change is based on; `None`: the file must not exist.
    pub base: Option<u64>,
    /// The new text; `None` deletes the file.
    pub text: Option<String>,
}

/// One item file as the service has it (ADR 0022).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ConfigItem {
    pub path: String,
    /// [`version`] of its text.
    pub version: u64,
    /// The file's text; `None` when it couldn't be read as text.
    pub text: Option<String>,
    /// Why it can't be used now, if it can't.
    #[serde(default)]
    pub problem: Option<String>,
    /// It can't be used, but its last good version still is (`SPEC.md` §6.5).
    #[serde(default)]
    pub last_good: bool,
}

/// A file's version: a 64-bit FNV-1a hash of its bytes, the same on both sides (ADR 0022).
pub fn version(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

impl Request {
    /// What a `cli` connection may send (ADR 0014): everything but the keystroke streams.
    pub fn allowed_for_cli(&self) -> bool {
        !matches!(
            self,
            Request::Subscribe { .. }
                | Request::StartRecording
                | Request::StopRecording
                | Request::RecordFocus { .. }
                | Request::Apply { .. }
                | Request::Undo
                | Request::Redo
                | Request::Capture { .. }
                | Request::ForgetSlot { .. }
                | Request::ReleaseController { .. }
                | Request::PointerHintSeen { .. }
                | Request::SetPanel { .. }
                | Request::SetDpiStage { .. }
                | Request::SetTemporaryPreset { .. }
                | Request::Import { .. }
                | Request::Restore { .. }
                | Request::BackupBeforeUpdate { .. }
        )
    }
}

/// From the service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ServiceMessage {
    Response {
        id: u64,
        result: Result<Reply, ErrorReply>,
    },
    Event(Event),
}

// A reply is built once per request and serialised at once: its size in memory doesn't matter,
// and boxing the status would change every side that reads it.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reply {
    Status(Status),
    Cursor {
        x: i32,
        y: i32,
    },
    /// The recorded steps, as a macro file's text (ADR 0015) with an empty name.
    Recorded {
        macro_toml: String,
    },
    Config {
        items: Vec<ConfigItem>,
    },
    /// An [`Request::Apply`] was written: each changed path's new version (`None`: deleted).
    Applied {
        versions: Vec<(String, Option<u64>)>,
    },
    /// An undo or a redo: what it did, for the toast (`SPEC.md` §5.2).
    Undone {
        label: String,
        focus: Option<String>,
    },
    /// The devices only *Show all devices* lists.
    AllDevices {
        devices: Vec<ListedDevice>,
    },
    /// The answer to [`Request::Definitions`], sorted by type id.
    Definitions {
        types: Vec<TypeDefinition>,
    },
    /// The answer to [`Request::Backups`].
    Backups {
        backups: Vec<BackupInfo>,
    },
    /// An import was written: the backup saved first (its file name), and each changed path's
    /// new version.
    Imported {
        backup: Option<String>,
        versions: Vec<(String, Option<u64>)>,
    },
    /// A restore is done: the backup of the configuration before it (its file name).
    Restored {
        backup: String,
    },
    /// The answer to [`Request::BackupBeforeUpdate`]: the backup's file name.
    BackupSaved {
        file: String,
    },
}

/// A device that only *Show all devices* lists (`SPEC.md` §4.2). Read-only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ListedDevice {
    /// The name its node reports.
    pub name: String,
    /// What it is: for the app's own devices, e.g. "Macro pointer (Input Configurator)";
    /// otherwise its name.
    pub label: String,
    pub kind: ListedKind,
    /// Its event node (`event7`), for display only.
    pub node: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ListedKind {
    /// One of the app's own virtual devices: virtual keyboards and mice, controller companions,
    /// virtual pads, the macro pointer, the absolute pointer.
    Own,
    /// Another program's virtual device (Steam, InputPlumber…).
    Other,
    /// A node that isn't a keyboard, mouse or joystick node: the power button, the lid switch,
    /// audio jacks…
    NonInput,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ErrorReply {
    pub code: ErrorCode,
    /// For the user.
    pub message: String,
    /// The files concerned: changed meanwhile ([`ErrorCode::Conflict`]) or not loadable
    /// ([`ErrorCode::Invalid`]).
    #[serde(default)]
    pub paths: Vec<String>,
}

impl ErrorReply {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> ErrorReply {
        ErrorReply {
            code,
            message: message.into(),
            paths: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    NotAllowed,
    Internal,
    /// A file of the batch changed since the version given: reload it (ADR 0022).
    Conflict,
    /// A file of the batch can't be loaded.
    Invalid,
    /// Nothing to undo or redo.
    Empty,
}

// As for `Reply`: an event is built once and serialised at once.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Event {
    /// The pause state or the device list changed.
    State(Status),
    /// Another GUI is connected: this connection closes.
    Busy,
    /// The tray's *Open*, or a second GUI tried to connect: bring the window to the front.
    /// `token`: the tray click's XDG activation token, which lets the window take the focus
    /// on Wayland.
    RaiseWindow {
        #[serde(default)]
        token: Option<String>,
    },
    /// The tray's *More profiles…* (`SPEC.md` §7.10): bring the window to the front on that
    /// tab (`profiles`), as leaving the current tab does (unsaved macro changes ask first).
    ShowTab {
        tab: String,
        #[serde(default)]
        token: Option<String>,
    },
    /// The tray's *Quit* (`SPEC.md` §7.10): the service is stopping, and the GUI closes
    /// without asking. An unsaved macro draft stays in its recovery file for the next start.
    Quit,
    /// A keystroke stream event (GUI only, never logged, ADR 0014, 0019).
    Stream(StreamEvent),
    /// Stream events were dropped because the GUI didn't keep up.
    StreamOverflow,
    /// The GUI recorder's recording ended without its Stop (pause, the emergency stop, the
    /// service stopping, the 10-minute limit): its steps, and why, for the user.
    RecordingEnded { macro_toml: String, why: String },
    /// Item files changed or appeared (`items`) or were deleted (`removed`), by the GUI's own
    /// batch or elsewhere: a hand edit, quick record, an undo (ADR 0022).
    ConfigChanged {
        items: Vec<ConfigItem>,
        removed: Vec<String>,
    },
    /// Key capture ended by itself (`SPEC.md` §5.2 Keys and keyboard layout): after 10 s
    /// without the GUI's stop (`timed_out`), or with a full release or a suspend. Not sent
    /// when the GUI stopped it.
    CaptureEnded { timed_out: bool },
    /// The generic definitions changed (a generic device connected or went away, a type file
    /// was written, grown, deleted or edited by hand): the whole new list, as
    /// [`Reply::Definitions`] has it.
    DefinitionsChanged { types: Vec<TypeDefinition> },
}

/// One event of the keystroke streams.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StreamEvent {
    /// A physical input of a slot (`side12/KEY_1`, `main/REL_WHEEL+`): 1 pressed, 0 released,
    /// a wheel step's units.
    Input {
        slot: String,
        input: String,
        value: i32,
    },
    /// What the service sent on a slot's virtual device: a code (`KEY_C`, `REL_WHEEL`) and value.
    Output {
        slot: String,
        code: String,
        value: i32,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Status {
    /// `None` when remapping runs; otherwise why it's paused, for the user.
    pub paused: Option<String>,
    /// The active profile's name (while paused, the one that applies on resume).
    #[serde(default)]
    pub profile: Option<String>,
    /// Its id (ADR 0022: the GUI edits it).
    #[serde(default)]
    pub profile_id: Option<String>,
    /// Configuration files that can't be used, with why.
    #[serde(default)]
    pub problems: Vec<String>,
    /// The added latency of remapped events so far (ADR 0016), if any.
    #[serde(default)]
    pub latency: Option<Latency>,
    /// InputPlumber is running: it may take controllers (`SPEC.md` §6.3 Coexistence).
    #[serde(default)]
    pub inputplumber: bool,
    /// Why the controller helper is missing, when a controller needs it: the real pad stays
    /// visible next to its virtual pad (`SPEC.md` §5.2 Ghost controller).
    #[serde(default)]
    pub helper_missing: Option<String>,
    /// The screen layout from the KWin bridge (ADR 0017); `None`: unknown, so macros with
    /// absolute positions don't run.
    #[serde(default)]
    pub screens: Option<String>,
    /// A recording runs (the tray's recording state, `SPEC.md` §7.10): `quick` or `gui`.
    #[serde(default)]
    pub recording: Option<String>,
    pub devices: Vec<DeviceStatus>,
    /// Slots (`<type-id>/<slot>`) whose virtual pad is kept while their real pad isn't
    /// connected: known slots, shown *Not connected* with games still seeing their controller,
    /// and offered *Release this controller* (`SPEC.md` §4.2, §5.2 Controllers).
    #[serde(default)]
    pub kept_pads: Vec<String>,
    /// What Undo would undo next, newest first (at most 10 labels), and what Redo would redo
    /// (`SPEC.md` §5.2 Undo and redo). Empty: nothing to undo or redo.
    #[serde(default)]
    pub undo: Vec<String>,
    #[serde(default)]
    pub redo: Vec<String>,
}

/// From an event's kernel timestamp to the service's first output for it, over the last 10,000.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Latency {
    /// Every event measured since the service started.
    pub events: u64,
    pub median_us: u32,
    pub p99_us: u32,
    pub max_us: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct DeviceStatus {
    pub name: String,
    pub type_id: String,
    pub slot: u32,
    /// `Paused`, `Error: <why>`, `Waiting for you to release a key`, `Remapped` or `Native`
    /// (`SPEC.md` §5.2 Virtual devices, device status).
    pub status: String,
    /// The preset it's on, with "(temporary)" for one a button switched to.
    #[serde(default)]
    pub preset: String,
    /// The id of the preset it's on (`none`, `none-except-global-buttons` or a preset id), and
    /// whether a button switched to it for this session (`SPEC.md` §5.2 Profiles and state).
    #[serde(default)]
    pub preset_id: Option<String>,
    #[serde(default)]
    pub temporary: bool,
    /// `mouse`, `keyboard` or `controller` (ADR 0018).
    #[serde(default)]
    pub kind: String,
    /// Its definition is shipped with the app (else a generic type).
    #[serde(default)]
    pub shipped: bool,
    /// The bus and ids, for the GUI's tooltip: `USB 1532:0067`.
    #[serde(default)]
    pub ids: String,
    /// The player number games give its virtual pad (`SPEC.md` §5.2 Controllers, player
    /// order), while it drives one.
    #[serde(default)]
    pub player: Option<u32>,
    /// The panel in use (a definition variant, `side12`), for a device with panels (`SPEC.md`
    /// §5.2 Naga side panels).
    #[serde(default)]
    pub panel: Option<String>,
    /// The DPI the mouse is on now, once known (`SPEC.md` §5.1 DPI).
    #[serde(default)]
    pub dpi: Option<u32>,
    /// A node of it couldn't be opened for lack of access: the GUI offers *Fix device access*
    /// (`SPEC.md` §6.3).
    #[serde(default)]
    pub no_access: bool,
    /// A controller without standard gamepad roles (a wheel, a flight stick): never
    /// virtualised, shown "Not supported yet" (`SPEC.md` §5.2 Controllers).
    #[serde(default)]
    pub unsupported: bool,
    /// Its pointer node was grabbed for the first time: the GUI shows the one-time pointer
    /// speed hint until the user dismisses it (`SPEC.md` §5.2 Virtual devices).
    #[serde(default)]
    pub pointer_hint: bool,
}

// ---------------------------------------------------------------------------------------------
// Frames

/// One frame: the length, then the JSON.
pub fn encode<T: Serialize>(message: &T) -> Vec<u8> {
    let json = serde_json::to_vec(message).expect("IPC messages always serialise");
    let mut frame = Vec::with_capacity(4 + json.len());
    frame.extend_from_slice(&(json.len() as u32).to_le_bytes());
    frame.extend_from_slice(&json);
    frame
}

/// Collects bytes as they arrive and yields whole frames.
#[derive(Debug, Default)]
pub struct Decoder {
    buf: Vec<u8>,
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder::default()
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// The next whole message, if one has arrived. An error means the connection must close.
    pub fn message<T: for<'de> Deserialize<'de>>(&mut self) -> Result<Option<T>, String> {
        let Some(len) = self.buf.get(..4) else {
            return Ok(None);
        };
        let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
        if len > FRAME_MAX {
            return Err(format!("frame of {len} bytes"));
        }
        if self.buf.len() < 4 + len {
            return Ok(None);
        }
        let message = serde_json::from_slice(&self.buf[4..4 + len]).map_err(|e| e.to_string());
        self.buf.drain(..4 + len);
        message.map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_bytes_never_change() {
        assert_eq!(
            Hello::new(Role::Service, "0.4.0").to_line(),
            "ICFG-HELLO 1 0.4.0 service\n"
        );
        let h = Hello::parse("ICFG-HELLO 7 1.2.3 cli\n").unwrap();
        assert_eq!(
            (h.ipc_version, h.app_version.as_str(), h.role),
            (7, "1.2.3", Role::Cli)
        );
        assert!(!h.matches(&Hello::new(Role::Service, "1.2.3")));
        for bad in [
            "HELLO 1 0.1.0 gui",
            "ICFG-HELLO x 0.1.0 gui",
            "ICFG-HELLO 1 0.1.0 robot",
            "ICFG-HELLO 1 0.1.0 gui extra",
            &format!("ICFG-HELLO 1 {} gui", "9".repeat(200)),
        ] {
            assert!(Hello::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn frames_arrive_in_pieces() {
        let a = ClientMessage {
            id: 1,
            body: Request::Pause,
        };
        let b = ClientMessage {
            id: 2,
            body: Request::Status,
        };
        let mut bytes = encode(&a);
        bytes.extend(encode(&b));
        let mut d = Decoder::new();
        let mut got = Vec::new();
        for chunk in bytes.chunks(3) {
            d.push(chunk);
            while let Some(m) = d.message::<ClientMessage>().unwrap() {
                got.push(m);
            }
        }
        assert_eq!(got, vec![a, b]);
    }

    #[test]
    fn capture_is_gui_only_and_its_shapes_are_stable() {
        let on = Request::Capture { on: true };
        assert!(!on.allowed_for_cli());
        assert_eq!(
            serde_json::to_string(&on).unwrap(),
            r#"{"capture":{"on":true}}"#
        );
        assert_eq!(
            serde_json::to_string(&Event::CaptureEnded { timed_out: true }).unwrap(),
            r#"{"capture-ended":{"timed_out":true}}"#
        );
    }

    #[test]
    fn slot_requests_are_gui_only_and_their_shapes_are_stable() {
        let forget = Request::ForgetSlot {
            slot: "xbox-one-controller/2".into(),
        };
        let release = Request::ReleaseController {
            slot: "xbox-one-controller/2".into(),
        };
        assert!(!forget.allowed_for_cli() && !release.allowed_for_cli());
        assert!(Request::AllDevices.allowed_for_cli());
        assert_eq!(
            serde_json::to_string(&forget).unwrap(),
            r#"{"forget-slot":{"slot":"xbox-one-controller/2"}}"#
        );
        assert_eq!(
            serde_json::to_string(&release).unwrap(),
            r#"{"release-controller":{"slot":"xbox-one-controller/2"}}"#
        );
        assert_eq!(
            serde_json::to_string(&Request::AllDevices).unwrap(),
            r#""all-devices""#
        );
        let all = Reply::AllDevices {
            devices: vec![ListedDevice {
                name: "Power Button".into(),
                label: "Power Button".into(),
                kind: ListedKind::NonInput,
                node: "event2".into(),
            }],
        };
        assert_eq!(
            serde_json::to_string(&all).unwrap(),
            r#"{"all-devices":{"devices":[{"name":"Power Button","label":"Power Button","kind":"non-input","node":"event2"}]}}"#
        );
        // A status without kept pads still reads.
        let s: Status = serde_json::from_str(r#"{"paused":null,"devices":[]}"#).unwrap();
        assert!(s.kept_pads.is_empty());
    }

    #[test]
    fn definitions_shapes_are_stable() {
        assert!(Request::Definitions.allowed_for_cli());
        assert_eq!(
            serde_json::to_string(&Request::Definitions).unwrap(),
            r#""definitions""#
        );
        let types = vec![TypeDefinition {
            type_id: "usb-1234-5678".into(),
            toml: "version = 1\n".into(),
        }];
        assert_eq!(
            serde_json::to_string(&Reply::Definitions {
                types: types.clone()
            })
            .unwrap(),
            r#"{"definitions":{"types":[{"type-id":"usb-1234-5678","toml":"version = 1\n"}]}}"#
        );
        assert_eq!(
            serde_json::to_string(&Event::DefinitionsChanged { types: Vec::new() }).unwrap(),
            r#"{"definitions-changed":{"types":[]}}"#
        );
    }

    #[test]
    fn oversized_and_garbled_frames_are_errors() {
        let mut d = Decoder::new();
        d.push(&((FRAME_MAX as u32) + 1).to_le_bytes());
        assert!(d.message::<ClientMessage>().is_err());
        let mut d = Decoder::new();
        d.push(&3u32.to_le_bytes());
        d.push(b"{x}");
        assert!(d.message::<ClientMessage>().is_err());
    }

    #[test]
    fn responses_round_trip() {
        let m = ServiceMessage::Response {
            id: 9,
            result: Ok(Reply::Status(Status {
                paused: Some("paused by the user".into()),
                profile: Some("Games".into()),
                profile_id: Some("games".into()),
                problems: vec!["profiles/x.toml: line 2".into()],
                latency: Some(Latency {
                    events: 3,
                    median_us: 40,
                    p99_us: 90,
                    max_us: 120,
                }),
                inputplumber: true,
                helper_missing: Some("the controller helper isn't installed".into()),
                screens: Some(
                    "3840×1080: 1920×1080 at 0,0 (100 %), 1920×1080 at 1920,0 (100 %)".into(),
                ),
                recording: Some("quick".into()),
                devices: vec![DeviceStatus {
                    name: "Razer Naga Trinity".into(),
                    type_id: "razer-naga-trinity".into(),
                    slot: 1,
                    status: "Native".into(),
                    preset: "No preset".into(),
                    preset_id: Some("none".into()),
                    temporary: false,
                    kind: "mouse".into(),
                    shipped: true,
                    ids: "usb 1532:0067".into(),
                    ..DeviceStatus::default()
                }],
                kept_pads: vec!["xbox-one-controller/2".into()],
                undo: vec!["Side 1 → Ctrl+C".into()],
                redo: Vec::new(),
            })),
        };
        let mut d = Decoder::new();
        d.push(&encode(&m));
        assert_eq!(d.message::<ServiceMessage>().unwrap(), Some(m));
    }
}
