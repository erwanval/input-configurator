//! The GUI's side of the IPC (ADR 0014): one connection to the service, kept up by a thread
//! that reconnects every second while the service is away. Messages reach the GUI through a
//! callback, which hands them to Slint's event loop.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ic_ipc::{ClientMessage, Decoder, Event, Hello, Reply, Request, Role, ServiceMessage};

const VERSION: &str = ic_ipc::APP_VERSION;

/// What the connection reports.
#[derive(Debug)]
pub enum Incoming {
    /// Connected; the service runs this version (ours: the GUI's).
    Connected {
        service_version: String,
        same: bool,
    },
    /// The service isn't reachable (not running, or the connection dropped).
    Lost(String),
    Response {
        id: u64,
        result: Result<Reply, ic_ipc::ErrorReply>,
    },
    Event(Event),
}

#[derive(Clone)]
pub struct Client {
    stream: Arc<Mutex<Option<UnixStream>>>,
    next: Arc<Mutex<u64>>,
    /// While set, the connection is down and not tried again: an install, update or uninstall
    /// talks to the service on its own connection then (SPEC §6.3), and the GUI must not start
    /// the service it stopped.
    paused: Arc<AtomicBool>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Client")
    }
}

/// `$XDG_RUNTIME_DIR/input-configurator/`.
pub fn runtime_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|d| !d.is_empty())
        .map(|d| PathBuf::from(d).join("input-configurator"))
}

impl Client {
    /// Starts the connection thread. `on` is called from that thread.
    pub fn start(on: impl Fn(Incoming) + Send + 'static) -> Client {
        Client::start_paused(false, on)
    }

    /// [`Client::start`], paused from the start when `paused` (a downloaded copy that isn't
    /// installed yet doesn't connect).
    pub fn start_paused(paused: bool, on: impl Fn(Incoming) + Send + 'static) -> Client {
        let client = Client {
            stream: Arc::new(Mutex::new(None)),
            next: Arc::new(Mutex::new(1)),
            paused: Arc::new(AtomicBool::new(paused)),
        };
        let shared = client.stream.clone();
        let pause = client.paused.clone();
        std::thread::Builder::new()
            .name("ipc".into())
            .spawn(move || {
                let mut reported = false;
                loop {
                    if pause.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(200));
                        continue;
                    }
                    match connect() {
                        Ok((stream, theirs)) => {
                            reported = false;
                            let same = theirs.matches(&Hello::new(Role::Gui, VERSION));
                            *lock(&shared) = stream.try_clone().ok();
                            on(Incoming::Connected {
                                service_version: theirs.app_version.clone(),
                                same,
                            });
                            let why = read_loop(stream, &on);
                            *lock(&shared) = None;
                            on(Incoming::Lost(why));
                        }
                        Err(e) if !reported => {
                            reported = true;
                            on(Incoming::Lost(e));
                        }
                        Err(_) => {}
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            })
            .expect("ipc thread");
        client
    }

    /// Drops the connection and stops reconnecting until [`Client::resume`].
    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        if let Some(s) = lock(&self.stream).take() {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
    }

    /// Sends a request; its answer comes back as [`Incoming::Response`] with this id. `None`
    /// when not connected.
    pub fn send(&self, body: Request) -> Option<u64> {
        let id = {
            let mut n = lock(&self.next);
            *n += 1;
            *n
        };
        let mut guard = lock(&self.stream);
        let stream = guard.as_mut()?;
        stream
            .write_all(&ic_ipc::encode(&ClientMessage { id, body }))
            .ok()?;
        Some(id)
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn connect() -> Result<(UnixStream, Hello), String> {
    let socket = runtime_dir()
        .ok_or("XDG_RUNTIME_DIR isn't set")?
        .join(ic_ipc::SOCKET);
    let mut stream =
        UnixStream::connect(&socket).map_err(|_| "the service isn't running".to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    let theirs = Hello::parse(&read_line(&mut stream)?)?;
    stream
        .write_all(Hello::new(Role::Gui, VERSION).to_line().as_bytes())
        .map_err(|e| e.to_string())?;
    stream.set_read_timeout(None).map_err(|e| e.to_string())?;
    Ok((stream, theirs))
}

fn read_loop(mut stream: UnixStream, on: &impl Fn(Incoming)) -> String {
    let mut decoder = Decoder::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match stream.read(&mut buf) {
            Ok(0) => return "the service closed the connection".into(),
            Ok(n) => n,
            Err(e) => return e.to_string(),
        };
        decoder.push(&buf[..n]);
        loop {
            match decoder.message::<ServiceMessage>() {
                Ok(Some(ServiceMessage::Response { id, result })) => {
                    on(Incoming::Response { id, result })
                }
                Ok(Some(ServiceMessage::Event(e))) => on(Incoming::Event(e)),
                Ok(None) => break,
                Err(e) => return e,
            }
        }
    }
}

fn read_line(stream: &mut UnixStream) -> Result<String, String> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while line.len() < ic_ipc::HELLO_MAX {
        match stream.read(&mut byte) {
            Ok(1) => {
                line.push(byte[0]);
                if byte[0] == b'\n' {
                    return String::from_utf8(line).map_err(|e| e.to_string());
                }
            }
            Ok(_) => return Err("the service closed the connection".into()),
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("hello line too long".into())
}

/// The running service's version, from its hello; an error when it doesn't answer. Says a
/// `cli` hello back, so the service ends the connection quietly.
pub fn service_version() -> Result<String, String> {
    let socket = runtime_dir()
        .ok_or("XDG_RUNTIME_DIR isn't set")?
        .join(ic_ipc::SOCKET);
    let mut stream =
        UnixStream::connect(&socket).map_err(|_| "the service isn't running".to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| e.to_string())?;
    let theirs = Hello::parse(&read_line(&mut stream)?)?;
    let _ = stream.write_all(Hello::new(Role::Cli, VERSION).to_line().as_bytes());
    Ok(theirs.app_version)
}

/// One request on a connection of its own, as the GUI, waiting for its answer: for the install
/// flows, while the window's connection is paused. The service must run this GUI's version.
pub fn oneshot(body: Request, timeout: Duration) -> Result<Reply, String> {
    let (mut stream, theirs) = connect()?;
    if !theirs.matches(&Hello::new(Role::Gui, VERSION)) {
        return Err(format!(
            "the service runs version {}, this window {VERSION}",
            theirs.app_version
        ));
    }
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(&ic_ipc::encode(&ClientMessage { id: 1, body }))
        .map_err(|e| e.to_string())?;
    let mut decoder = Decoder::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match stream.read(&mut buf) {
            Ok(0) => return Err("the service closed the connection".into()),
            Ok(n) => n,
            Err(e) => return Err(format!("no answer from the service: {e}")),
        };
        decoder.push(&buf[..n]);
        while let Some(msg) = decoder.message::<ServiceMessage>()? {
            match msg {
                ServiceMessage::Response { id: 1, result } => {
                    return result.map_err(|e| e.message);
                }
                ServiceMessage::Event(Event::Busy) => {
                    return Err("another window is connected to the service".into());
                }
                _ => {}
            }
        }
    }
}

/// Starts the service through systemd, as the banner's *Start* and a launch do (SPEC §7.12);
/// `reset-failed` first, so a crash-looped unit starts again (SPEC §5.2).
pub fn start_service() -> Result<(), String> {
    let unit = "input-configurator.service";
    let _ = std::process::Command::new("systemctl")
        .args(["--user", "reset-failed", unit])
        .status();
    let status = std::process::Command::new("systemctl")
        .args(["--user", "start", "--no-block", unit])
        .status()
        .map_err(|e| format!("systemctl: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("systemctl --user start {unit} failed ({status})"))
    }
}

/// Only one GUI runs at a time (SPEC §7.12, ADR 0014): the first binds `gui.sock`; a second one
/// finds it, asks the first to come to the front (on tab `tab`, as `--tab` names it), and gets
/// `None` (it then exits). A stale socket left by a crash is replaced.
pub fn single_instance(
    tab: Option<&str>,
    on_raise: impl Fn(Option<String>) + Send + 'static,
) -> Option<()> {
    use std::io::BufRead as _;
    use std::os::unix::net::UnixListener;
    let Some(dir) = runtime_dir() else {
        return Some(());
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("gui.sock");
    if let Ok(mut other) = UnixStream::connect(&path) {
        let line = match tab {
            Some(tab) => format!("raise {tab}\n"),
            None => "raise\n".to_owned(),
        };
        let _ = other.write_all(line.as_bytes());
        return None;
    }
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        return Some(());
    };
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for conn in listener.incoming().flatten() {
                let _ = conn.set_read_timeout(Some(std::time::Duration::from_secs(1)));
                let mut line = String::new();
                let _ = std::io::BufReader::new(conn.take(256)).read_line(&mut line);
                let tab = line
                    .trim()
                    .strip_prefix("raise ")
                    .map(str::to_owned)
                    .filter(|t| !t.is_empty());
                on_raise(tab);
            }
        })
        .ok()?;
    Some(())
}
