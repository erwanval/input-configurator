//! Talks to simulated devices as the service would, to check the fake firmware and force
//! feedback before the service speaks those protocols (ADR 0012). Simulated devices only:
//! a phys outside `ic-sim/` is refused, so nothing here ever reaches a real device.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn simulated(phys: &str) -> Result<(), String> {
    if phys.starts_with("ic-sim/") {
        Ok(())
    } else {
        Err(format!("`{phys}`: only simulated devices (phys ic-sim/…)"))
    }
}

/// Rumble may also go to the service's own virtual pads (`input-configurator/pad/…`), as a game
/// would send it.
fn rumble_target(phys: &str) -> Result<(), String> {
    if phys.starts_with("input-configurator/pad/") {
        Ok(())
    } else {
        simulated(phys)
    }
}

/// The hidraw node whose HID device has this phys.
fn hidraw(phys: &str) -> Result<PathBuf, String> {
    simulated(phys)?;
    let entries = fs::read_dir("/sys/class/hidraw").map_err(|e| e.to_string())?;
    for e in entries.flatten() {
        let uevent = fs::read_to_string(e.path().join("device/uevent")).unwrap_or_default();
        if uevent.lines().any(|l| l == format!("HID_PHYS={phys}")) {
            return Ok(PathBuf::from("/dev").join(e.file_name()));
        }
    }
    Err(format!("no hidraw node with phys {phys}"))
}

/// The evdev node with this phys that has force feedback.
fn ff_node(phys: &str) -> Result<PathBuf, String> {
    rumble_target(phys)?;
    let entries = fs::read_dir("/sys/class/input").map_err(|e| e.to_string())?;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("event") {
            continue;
        }
        let dev = e.path().join("device");
        let p = fs::read_to_string(dev.join("phys")).unwrap_or_default();
        let ff = fs::read_to_string(dev.join("capabilities/ff")).unwrap_or_default();
        if p.trim() == phys && ff.trim() != "0" {
            return Ok(PathBuf::from("/dev/input").join(name));
        }
    }
    Err(format!("no evdev node with phys {phys} and force feedback"))
}

fn hex(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{x:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn open(path: &PathBuf) -> Result<File, String> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Prints the input reports that arrive within `ms`.
fn read_reports(f: &mut File, ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    let mut buf = [0u8; 256];
    while Instant::now() < end {
        match f.read(&mut buf) {
            Ok(n) if n > 0 => println!("report {}", hex(&buf[..n])),
            _ => std::thread::sleep(Duration::from_millis(2)),
        }
    }
}

/// `ic-sim hid <phys> write <hex> | read | feature <hex>`.
pub fn hid(phys: &str, cmd: &str, data: Option<&[u8]>, read_ms: u64) -> Result<(), String> {
    let path = hidraw(phys)?;
    let mut f = open(&path)?;
    println!("{} ({phys})", path.display());
    match (cmd, data) {
        ("write", Some(d)) => {
            f.write_all(d).map_err(|e| format!("write: {e}"))?;
            read_reports(&mut f, read_ms);
        }
        ("read", None) => read_reports(&mut f, read_ms),
        // Set, then get, a feature report of the same length (report number first), as the
        // Razer protocol does.
        ("feature", Some(d)) => {
            let fd = f.as_raw_fd();
            let start = Instant::now();
            // SAFETY: HIDIOCSFEATURE reads `d.len()` bytes from `d`.
            let r = unsafe { libc::ioctl(fd, ioc(0x06, d.len()) as _, d.as_ptr()) };
            if r < 0 {
                return Err(format!(
                    "set feature: {} after {} ms",
                    std::io::Error::last_os_error(),
                    start.elapsed().as_millis()
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
            let mut reply = vec![0u8; d.len()];
            reply[0] = d[0];
            // SAFETY: HIDIOCGFEATURE writes at most `reply.len()` bytes into `reply`.
            let r = unsafe { libc::ioctl(fd, ioc(0x07, reply.len()) as _, reply.as_mut_ptr()) };
            if r < 0 {
                return Err(format!("get feature: {}", std::io::Error::last_os_error()));
            }
            println!("feature {}", hex(&reply[..r as usize]));
        }
        _ => return Err("hid: write <hex>, read or feature <hex>".into()),
    }
    Ok(())
}

/// `_IOC(_IOC_READ | _IOC_WRITE, 'H', nr, len)`.
fn ioc(nr: u32, len: usize) -> u32 {
    (3 << 30) | ((len as u32) << 16) | (u32::from(b'H') << 8) | nr
}

/// `ic-sim rumble <phys>`: uploads a rumble effect, plays it once, then erases it, as a game
/// would.
pub fn rumble(phys: &str, ms: u16) -> Result<(), String> {
    use evdev::{FFEffectData, FFEffectKind, FFReplay, FFTrigger};
    let path = ff_node(phys)?;
    let mut dev = evdev::Device::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let data = FFEffectData {
        direction: 0,
        trigger: FFTrigger::default(),
        replay: FFReplay {
            length: ms,
            delay: 0,
        },
        kind: FFEffectKind::Rumble {
            strong_magnitude: 0xc000,
            weak_magnitude: 0x4000,
        },
    };
    let mut effect = dev
        .upload_ff_effect(data)
        .map_err(|e| format!("upload: {e}"))?;
    println!("{}: uploaded effect {}", path.display(), effect.id());
    effect.play(1).map_err(|e| format!("play: {e}"))?;
    std::thread::sleep(Duration::from_millis(u64::from(ms) + 50));
    drop(effect);
    println!("played and erased");
    Ok(())
}
