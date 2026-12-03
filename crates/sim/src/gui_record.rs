//! `ic-sim gui-record`: connects to the service as the GUI and drives its recorder (ROADMAP M3:
//! the recorder behind an IPC API, which the GUI's Record button uses in M4). Record, an optional
//! stretch with the window focused, then Stop (or, with `--close`, the GUI going away), and the
//! recorded macro printed. Test VMs only: a recording captures keystrokes.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use ic_ipc::{
    ClientMessage, Decoder, Event, HELLO_MAX, Hello, Reply, Request, Role, ServiceMessage,
};

#[derive(Debug)]
pub struct Plan {
    /// Stop after this long.
    pub for_ms: u64,
    /// The window has focus between these times (ms from Record).
    pub focus: Option<(u64, u64)>,
    /// Disconnect instead of pressing Stop.
    pub close: bool,
}

pub fn gui_record(plan: &Plan) -> Result<(), String> {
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
    let mut next_id = 0u64;
    let mut send = |s: &mut UnixStream, body: Request| {
        next_id += 1;
        s.write_all(&ic_ipc::encode(&ClientMessage { id: next_id, body }))
            .map_err(|e| e.to_string())
    };
    let start = Instant::now();
    send(&mut s, Request::StartRecording)?;
    // (time, request) still to send.
    let mut todo: Vec<(u64, Option<Request>)> = Vec::new();
    if let Some((a, b)) = plan.focus {
        todo.push((a, Some(Request::RecordFocus { focused: true })));
        todo.push((b, Some(Request::RecordFocus { focused: false })));
    }
    todo.push((plan.for_ms, (!plan.close).then_some(Request::StopRecording)));
    todo.sort_by_key(|(t, _)| *t);
    let mut todo = todo.into_iter().peekable();
    let mut decoder = Decoder::new();
    let mut buf = [0u8; 4096];
    let out = std::io::stdout();
    let mut stopped = false;
    // After Stop, wait up to 3 s for its answer.
    let mut deadline = None;
    loop {
        let elapsed = start.elapsed().as_millis() as u64;
        while let Some((t, _)) = todo.peek() {
            if *t > elapsed {
                break;
            }
            let Some((_, req)) = todo.next() else { break };
            match req {
                Some(r) => {
                    if matches!(r, Request::StopRecording) {
                        deadline = Some(Instant::now() + Duration::from_secs(3));
                    }
                    send(&mut s, r)?;
                }
                // `--close`: the GUI goes away.
                None => return Ok(()),
            }
        }
        if stopped || deadline.is_some_and(|d| Instant::now() > d) {
            return if stopped {
                Ok(())
            } else {
                Err("no answer to Stop".into())
            };
        }
        s.set_read_timeout(Some(Duration::from_millis(5)))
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
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        decoder.push(&buf[..n]);
        while let Some(msg) = decoder.message::<ServiceMessage>()? {
            let mut o = out.lock();
            match msg {
                ServiceMessage::Response {
                    result: Ok(Reply::Recorded { macro_toml }),
                    ..
                } => {
                    let _ = writeln!(o, "recorded:\n{macro_toml}");
                    stopped = true;
                }
                ServiceMessage::Response { result: Ok(_), .. } => {}
                ServiceMessage::Response { result: Err(e), .. } => {
                    let _ = writeln!(o, "error: {}", e.message);
                }
                ServiceMessage::Event(Event::RecordingEnded { macro_toml, why }) => {
                    let _ = writeln!(o, "ended: {why}\n{macro_toml}");
                    stopped = true;
                }
                ServiceMessage::Event(Event::Busy) => {
                    return Err("another GUI is connected".into());
                }
                ServiceMessage::Event(_) => {}
            }
        }
    }
}
