//! `ic-sim gui-request`: connects to the service as the GUI, sends requests given as JSON (the
//! IPC's own shapes, ADR 0014) one after the other, and prints each answer as one JSON line, so
//! a scenario can drive what only the GUI may ask (ADR 0012). Test VMs only.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use ic_ipc::{ClientMessage, Decoder, Event, Request, ServiceMessage};

pub fn gui_request(requests: &[&str]) -> Result<(), String> {
    let mut s = crate::gui_stream::connect_gui()?;
    let mut decoder = Decoder::new();
    let mut buf = [0u8; 65536];
    let out = std::io::stdout();
    for (i, text) in requests.iter().enumerate() {
        let body: Request = serde_json::from_str(text).map_err(|e| format!("{text}: {e}"))?;
        let id = i as u64 + 1;
        s.write_all(&ic_ipc::encode(&ClientMessage { id, body }))
            .map_err(|e| e.to_string())?;
        let end = Instant::now() + Duration::from_secs(10);
        'answer: loop {
            let left = end
                .checked_duration_since(Instant::now())
                .ok_or(format!("no answer to {text}"))?;
            s.set_read_timeout(Some(left)).map_err(|e| e.to_string())?;
            let n = s.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("the service closed the connection".into());
            }
            decoder.push(&buf[..n]);
            while let Some(msg) = decoder.message::<ServiceMessage>()? {
                match msg {
                    ServiceMessage::Response { id: got, result } if got == id => {
                        let line = match result {
                            Ok(r) => serde_json::to_string(&r),
                            Err(e) => serde_json::to_string(&e).map(|j| format!("error: {j}")),
                        }
                        .map_err(|e| e.to_string())?;
                        let _ = writeln!(out.lock(), "{line}");
                        break 'answer;
                    }
                    ServiceMessage::Event(Event::Busy) => {
                        return Err("another GUI is connected".into());
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}
