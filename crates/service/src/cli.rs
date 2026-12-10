//! `input-configurator-service pause | resume | status | cursor`: a small client of the service's socket
//! (ADR 0014, `cli` role), so pause and resume work before the tray exists (ROADMAP M0, M4).

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::time::Duration;

use ic_ipc::{
    ClientMessage, Decoder, HELLO_MAX, Hello, Reply, Request, Role, ServiceMessage, Status,
};

use crate::paths;

const VERSION: &str = ic_ipc::APP_VERSION;

pub fn run(command: &str, args: &[&str]) -> ExitCode {
    let request = match (command, args) {
        ("pause", _) => Request::Pause,
        ("resume", _) => Request::Resume,
        ("reset", [path]) => Request::Reset {
            path: (*path).into(),
        },
        ("profile", [profile]) => Request::SelectProfile {
            profile: (*profile).into(),
        },
        ("preset", [slot, preset]) => Request::SetPreset {
            slot: (*slot).into(),
            preset: (*preset).into(),
        },
        ("identify", [slot]) => Request::Identify {
            slot: (*slot).into(),
        },
        ("cursor", _) => Request::Cursor,
        ("record", _) => Request::QuickRecord,
        ("definitions", _) => Request::Definitions,
        ("backups", _) => Request::Backups,
        _ => Request::Status,
    };
    match call(request) {
        Ok(Reply::Status(status)) => {
            print!("{}", render(&status));
            ExitCode::SUCCESS
        }
        Ok(Reply::Cursor { x, y }) => {
            println!("{x},{y}");
            ExitCode::SUCCESS
        }
        Ok(Reply::Recorded { macro_toml }) => {
            print!("{macro_toml}");
            ExitCode::SUCCESS
        }
        // The generic definitions the service knows, each headed by its type id.
        Ok(Reply::Definitions { types }) => {
            for (i, t) in types.iter().enumerate() {
                let gap = if i == 0 { "" } else { "\n" };
                print!("{gap}# {}\n{}", t.type_id, t.toml);
            }
            ExitCode::SUCCESS
        }
        // GUI requests (ADR 0022): the CLI never sends them. *Show all devices* is the GUI's
        // `--list --all`.
        Ok(
            Reply::Config { .. }
            | Reply::Applied { .. }
            | Reply::Undone { .. }
            | Reply::AllDevices { .. }
            | Reply::Imported { .. }
            | Reply::Restored { .. }
            | Reply::BackupSaved { .. },
        ) => ExitCode::SUCCESS,
        Ok(Reply::Backups { backups }) => {
            for b in backups {
                println!("{}", b.file);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("input-configurator-service: {e}");
            ExitCode::FAILURE
        }
    }
}

fn call(request: Request) -> Result<Reply, String> {
    let socket = paths::runtime_dir()?.join(ic_ipc::SOCKET);
    let mut stream =
        UnixStream::connect(&socket).map_err(|_| "the service isn't running".to_string())?;
    // A pause waits for the full release (2 s at most in the service).
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;

    let theirs = Hello::parse(&read_line(&mut stream)?)?;
    let ours = Hello::new(Role::Cli, VERSION);
    stream
        .write_all(ours.to_line().as_bytes())
        .map_err(|e| e.to_string())?;
    if !ours.matches(&theirs) {
        return Err(format!(
            "the running service is version {} (IPC {}), this command is version {VERSION} \
             (IPC {}): restart the service",
            theirs.app_version, theirs.ipc_version, ours.ipc_version
        ));
    }

    let id = 1;
    stream
        .write_all(&ic_ipc::encode(&ClientMessage { id, body: request }))
        .map_err(|e| e.to_string())?;
    let mut decoder = Decoder::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = stream.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("the service closed the connection".into());
        }
        decoder.push(&buf[..n]);
        while let Some(msg) = decoder.message::<ServiceMessage>()? {
            if let ServiceMessage::Response { id: got, result } = msg
                && got == id
            {
                return result.map_err(|e| e.message);
            }
        }
    }
}

fn read_line(stream: &mut UnixStream) -> Result<String, String> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while line.len() < HELLO_MAX {
        match stream.read(&mut byte) {
            Ok(0) => return Err("the service closed the connection".into()),
            Ok(_) => {}
            Err(e) => return Err(e.to_string()),
        }
        line.push(byte[0]);
        if byte[0] == b'\n' {
            return String::from_utf8(line).map_err(|e| e.to_string());
        }
    }
    Err("the service's hello is too long".into())
}

fn render(s: &Status) -> String {
    let mut out = format!("remapping: {}\n", s.paused.as_deref().unwrap_or("running"));
    if let Some(p) = &s.profile {
        out.push_str(&format!("profile: {p}\n"));
    }
    if let Some(l) = &s.latency {
        out.push_str(&format!(
            "added latency ({} events, the last 10,000 at most): median {} µs, 99% {} µs, max {} µs\n",
            l.events, l.median_us, l.p99_us, l.max_us
        ));
    }
    for p in &s.problems {
        out.push_str(&format!("can't use {p}\n"));
    }
    if s.inputplumber {
        out.push_str(
            "InputPlumber is running: it may take controllers; disable it or leave that controller alone\n",
        );
    }
    if let Some(r) = &s.recording {
        out.push_str(&format!("recording a macro ({r})\n"));
    }
    match &s.screens {
        Some(l) => out.push_str(&format!("screens: {l}\n")),
        None => out.push_str("screens: unknown (macros with absolute positions don't run)\n"),
    }
    if let Some(why) = &s.helper_missing {
        out.push_str(&format!(
            "controller helper missing ({why}): games see the real controller next to its virtual pad\n"
        ));
    }
    if s.devices.is_empty() {
        out.push_str("no keyboard, mouse or controller connected\n");
    }
    for d in &s.devices {
        out.push_str(&format!(
            "  {} ({}, slot {}): {}",
            d.name, d.type_id, d.slot, d.status
        ));
        if !d.preset.is_empty() && d.preset != "No preset" {
            out.push_str(&format!(", {}", d.preset));
        }
        if let Some(p) = d.player {
            out.push_str(&format!(", player {p}"));
        }
        if d.unsupported {
            out.push_str(", not supported yet");
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ic_ipc::DeviceStatus;

    #[test]
    fn status_text() {
        let s = Status {
            paused: Some("paused by the user".into()),
            profile: Some("Games".into()),
            problems: vec![],
            latency: None,
            inputplumber: false,
            helper_missing: None,
            screens: None,
            recording: None,
            devices: vec![DeviceStatus {
                name: "Logitech G910".into(),
                type_id: "logitech-g910".into(),
                slot: 1,
                status: "Paused".into(),
                preset: "No preset".into(),
                ..DeviceStatus::default()
            }],
            ..Status::default()
        };
        assert_eq!(
            render(&s),
            "remapping: paused by the user\nprofile: Games\nscreens: unknown (macros with absolute positions don't run)\n  Logitech G910 (logitech-g910, slot 1): Paused\n"
        );
        assert_eq!(
            render(&Status::default()),
            "remapping: running\nscreens: unknown (macros with absolute positions don't run)\nno keyboard, mouse or controller connected\n"
        );
    }
}
