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
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ErrorReply {
    pub code: ErrorCode,
    /// For the user.
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    NotAllowed,
    Internal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Event {
    /// The pause state or the device list changed.
    State(Status),
    /// Another GUI is connected: this connection closes.
    Busy,
    /// A second GUI tried to connect: bring the window to the front.
    RaiseWindow,
    /// A keystroke stream event (GUI only, never logged, ADR 0014, 0019).
    Stream(StreamEvent),
    /// Stream events were dropped because the GUI didn't keep up.
    StreamOverflow,
    /// The GUI recorder's recording ended without its Stop (pause, the emergency stop, the
    /// service stopping, the 10-minute limit): its steps, and why, for the user.
    RecordingEnded { macro_toml: String, why: String },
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
                }],
            })),
        };
        let mut d = Decoder::new();
        d.push(&encode(&m));
        assert_eq!(d.message::<ServiceMessage>().unwrap(), Some(m));
    }
}
