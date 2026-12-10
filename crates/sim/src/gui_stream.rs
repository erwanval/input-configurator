//! `ic-sim gui-stream`: connects to the service as the GUI, subscribes to the keystroke streams
//! and prints them, so a scenario can check press to find and live feedback (ADR 0012, 0014),
//! and the configuration changes the GUI is told about.
//! Test VMs only: the streams carry keystrokes.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use ic_ipc::{
    ClientMessage, Decoder, Event, HELLO_MAX, Hello, Request, Role, ServiceMessage, StreamEvent,
};

/// Connects to the service as the GUI: the hello both ways.
pub fn connect_gui() -> Result<UnixStream, String> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR isn't set")?;
    let socket = std::path::Path::new(&dir)
        .join("input-configurator")
        .join(ic_ipc::SOCKET);
    let mut s = UnixStream::connect(&socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while !line.ends_with(b"\n") && line.len() < HELLO_MAX {
        s.read_exact(&mut byte).map_err(|e| e.to_string())?;
        line.push(byte[0]);
    }
    let theirs = Hello::parse(&String::from_utf8_lossy(&line))?;
    let ours = Hello::new(Role::Gui, env!("CARGO_PKG_VERSION"));
    if !ours.matches(&theirs) {
        return Err(format!("the service is version {}", theirs.app_version));
    }
    s.write_all(ours.to_line().as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(s)
}

pub fn gui_stream(for_ms: u64) -> Result<(), String> {
    let mut s = connect_gui()?;
    // A service that refuses this GUI (another one is connected) says so and closes: the
    // request may then meet a closed socket, and the refusal is still there to read.
    let sent = s.write_all(&ic_ipc::encode(&ClientMessage {
        id: 1,
        body: Request::Subscribe {
            inputs: true,
            outputs: true,
        },
    }));
    match sent {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
        other => other.map_err(|e| e.to_string())?,
    }
    let end = Instant::now() + Duration::from_millis(for_ms);
    let mut decoder = Decoder::new();
    let mut buf = [0u8; 4096];
    let out = std::io::stdout();
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        s.set_read_timeout(Some(left.max(Duration::from_millis(1))))
            .map_err(|e| e.to_string())?;
        let n = match s.read(&mut buf) {
            Ok(0) => return Err("the service closed the connection".into()),
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            Err(e) => return Err(e.to_string()),
        };
        decoder.push(&buf[..n]);
        while let Some(msg) = decoder.message::<ServiceMessage>()? {
            let text = match msg {
                ServiceMessage::Response { result: Ok(_), .. } => "subscribed".to_owned(),
                ServiceMessage::Response { result: Err(e), .. } => format!("error: {}", e.message),
                ServiceMessage::Event(Event::Stream(StreamEvent::Input { slot, input, value })) => {
                    format!("in {slot} {input} {value}")
                }
                ServiceMessage::Event(Event::Stream(StreamEvent::Output { slot, code, value })) => {
                    format!("out {slot} {code} {value}")
                }
                ServiceMessage::Event(Event::StreamOverflow) => "overflow".to_owned(),
                // What the GUI is told about configuration files (its lists follow these).
                ServiceMessage::Event(Event::ConfigChanged { items, removed }) => items
                    .iter()
                    .map(|i| format!("config-changed {}", i.path))
                    .chain(removed.iter().map(|p| format!("config-removed {p}")))
                    .collect::<Vec<_>>()
                    .join("\n"),
                ServiceMessage::Event(Event::Busy) => return Err("another GUI is connected".into()),
                ServiceMessage::Event(_) => continue,
            };
            let _ = writeln!(out.lock(), "{text}");
        }
    }
    Ok(())
}
