//! `ic-sim watch`: prints the key and button events of simulated devices or of the service's
//! own virtual devices, so a test can check what the service emits (ADR 0012: what the service
//! emits is read back by the harness). Test VMs only, where every key is simulated: it refuses
//! to run elsewhere, and to read any other device.

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

use ic_codes::{Code, EventType};

/// Only these `phys` prefixes may be watched: simulated nodes and the service's own devices.
const ALLOWED: [&str; 2] = ["ic-sim/", "input-configurator/"];
const EVENT_SIZE: usize = 24;

pub fn watch(prefix: &str, for_ms: u64) -> Result<(), String> {
    if !ALLOWED.iter().any(|a| prefix.starts_with(a)) {
        return Err(format!(
            "watch reads only phys prefixes {}",
            ALLOWED.join(" or ")
        ));
    }
    let mut nodes: Vec<(String, File)> = Vec::new();
    let dir = std::fs::read_dir("/sys/class/input").map_err(|e| e.to_string())?;
    for entry in dir.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("event") {
            continue;
        }
        let phys = std::fs::read_to_string(entry.path().join("device/phys")).unwrap_or_default();
        let phys = phys.trim();
        if !phys.starts_with(prefix) {
            continue;
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(format!("/dev/input/{name}"))
            .map_err(|e| format!("/dev/input/{name}: {e}"))?;
        nodes.push((phys.to_owned(), file));
    }
    if nodes.is_empty() {
        return Err(format!("no event node with phys {prefix}*"));
    }
    println!("watching {} nodes", nodes.len());
    let end = Instant::now() + Duration::from_millis(for_ms);
    let mut buf = [0u8; EVENT_SIZE * 64];
    while Instant::now() < end {
        for (phys, file) in &mut nodes {
            while let Ok(n) = file.read(&mut buf) {
                if n == 0 {
                    break;
                }
                for e in buf[..n].as_chunks::<EVENT_SIZE>().0 {
                    let ty = u16::from_ne_bytes([e[16], e[17]]);
                    let code = u16::from_ne_bytes([e[18], e[19]]);
                    let value = i32::from_ne_bytes([e[20], e[21], e[22], e[23]]);
                    if ty == EventType::Key as u16 {
                        let name = Code::new(EventType::Key, code).name().unwrap_or("?");
                        println!("{phys} {name} {value}");
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
