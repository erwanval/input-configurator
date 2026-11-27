//! Spike T0 hello-world service.
//!
//! What it proves, not what the real service does:
//! - it links only glibc and the system `libudev.so.1` (ADR 0010): it lists input devices through
//!   libudev and logs hotplug events (counts and node names only, never input events);
//! - it runs as a systemd user unit (`Type=notify`, READY after its socket is bound);
//! - it owns the tray icon (ADR 0003) with *Open* (the GUI in its own `systemd-run --user` unit),
//!   and *Quit*;
//! - it answers the fixed IPC hello (SPEC §6.3) on `$XDG_RUNTIME_DIR/input-configurator/service.sock`,
//!   writes the before-update backup on request, and quits on request.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Set at build time so one source tree gives the "old" and the "new" release of the update test.
const VERSION: &str = match option_env!("T0_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
/// The fixed hello (SPEC §6.3): magic, IPC version, app version. Never changes shape.
const MAGIC: &str = "ICFG-HELLO";
const IPC_VERSION: u32 = 1;

fn runtime_dir() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("input-configurator")
}

fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("IC_T0_DATA") {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    base.join("input-configurator")
}

fn config_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    base.join("input-configurator")
}

fn log(msg: impl AsRef<str>) {
    eprintln!("{}", msg.as_ref());
}

fn list_input_devices() -> std::io::Result<()> {
    let mut en = udev::Enumerator::new()?;
    en.match_subsystem("input")?;
    let mut nodes = 0;
    let mut kinds = [0usize; 3];
    for d in en.scan_devices()? {
        if d.devnode().is_none() {
            continue;
        }
        nodes += 1;
        let has = |p: &str| d.property_value(p).is_some_and(|v| v == "1");
        kinds[0] += has("ID_INPUT_KEYBOARD") as usize;
        kinds[1] += has("ID_INPUT_MOUSE") as usize;
        kinds[2] += has("ID_INPUT_JOYSTICK") as usize;
    }
    log(format!("udev: {nodes} input nodes ({} keyboard, {} mouse, {} joystick)", kinds[0], kinds[1], kinds[2]));
    Ok(())
}

fn watch_hotplug() {
    std::thread::spawn(|| {
        let run = || -> std::io::Result<()> {
            let socket = udev::MonitorBuilder::new()?.match_subsystem("input")?.listen()?;
            let fd = std::os::fd::AsRawFd::as_raw_fd(&socket);
            loop {
                // Block until the monitor socket is readable, then drain it.
                let mut pfd = [libc_pollfd(fd)];
                if unsafe_poll(&mut pfd) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                for ev in socket.iter() {
                    if let Some(node) = ev.devnode() {
                        log(format!("udev: {:?} {}", ev.event_type(), node.display()));
                    }
                }
            }
        };
        if let Err(e) = run() {
            log(format!("udev monitor stopped: {e}"));
        }
    });
}

// Minimal poll(2) without pulling in the libc crate (keeps the dependency list honest: glibc only).
#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}
unsafe extern "C" {
    fn poll(fds: *mut PollFd, nfds: u64, timeout: i32) -> i32;
}
fn libc_pollfd(fd: i32) -> PollFd {
    PollFd { fd, events: 1, revents: 0 }
}
fn unsafe_poll(fds: &mut [PollFd]) -> i32 {
    // SAFETY: fds is a valid slice of pollfd structs for the duration of the call.
    unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, -1) }
}

struct Tray {
    quit: Arc<AtomicBool>,
}

fn open_gui() {
    let gui = data_dir().join("current/input-configurator");
    // A unit of its own, never a child of the service (SPEC §7.10). A fixed unit name gives a
    // cheap single instance: a second start fails while the first GUI runs.
    let r = std::process::Command::new("systemd-run")
        .args(["--user", "--collect", "--quiet", "--unit=app-input-configurator-gui", "--description=Input Configurator"])
        .arg(&gui)
        .status();
    log(format!("tray: open {} -> {:?}", gui.display(), r.map(|s| s.code())));
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "input-configurator".into()
    }
    fn title(&self) -> String {
        "Input Configurator".into()
    }
    fn icon_name(&self) -> String {
        "input-gaming".into()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: format!("Input Configurator {VERSION} (spike)"), description: "Service running".into(), ..Default::default() }
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            StandardItem { label: format!("Input Configurator {VERSION} (spike T0)"), enabled: false, ..Default::default() }.into(),
            MenuItem::Separator,
            StandardItem { label: "Open".into(), icon_name: "window-new".into(), activate: Box::new(|_: &mut Self| open_gui()), ..Default::default() }.into(),
            StandardItem {
                label: "Quit".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|t: &mut Self| t.quit.store(true, Ordering::SeqCst)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// One line in one write, so a reader never sees half a line.
fn send(w: &mut UnixStream, line: &str) -> std::io::Result<()> {
    w.write_all(format!("{line}\n").as_bytes())
}

/// One IPC connection: hello first, then one command per line.
fn serve(stream: UnixStream, quit: &AtomicBool) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut w = stream.try_clone()?;
    send(&mut w, &format!("{MAGIC} {IPC_VERSION} {VERSION}"))?;
    for line in BufReader::new(stream).lines() {
        let line = line?;
        let mut it = line.splitn(2, ' ');
        match (it.next(), it.next()) {
            (Some("backup"), Some(name)) if !name.contains('/') && !name.is_empty() => {
                // The real one is a full .icx (SPEC §5.1 Backups); the spike writes a marker in the old format.
                let dir = config_dir().join("backups");
                std::fs::create_dir_all(&dir)?;
                std::fs::write(dir.join(name), format!("# before-update backup written by service {VERSION}\n"))?;
                log(format!("ipc: wrote backup {name}"));
                send(&mut w, "ok")?;
            }
            (Some("quit"), None) => {
                send(&mut w, "ok")?;
                quit.store(true, Ordering::SeqCst);
                return Ok(());
            }
            _ => send(&mut w, "error unknown command")?,
        }
    }
    Ok(())
}

fn main() {
    log(format!("input-configurator-service {VERSION} starting (spike T0)"));
    // Rollback test: a release built with T0_BROKEN=1 has a service that dies at start.
    if option_env!("T0_BROKEN").is_some() {
        log("broken build (T0_BROKEN): exiting");
        std::process::exit(1);
    }
    if let Err(e) = list_input_devices() {
        log(format!("udev enumerate failed: {e}"));
    }
    watch_hotplug();

    let quit = Arc::new(AtomicBool::new(false));
    for sig in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT] {
        signal_hook::flag::register(sig, quit.clone()).expect("signal handler");
    }

    let dir = runtime_dir();
    std::fs::create_dir_all(&dir).expect("runtime dir");
    let sock = dir.join("service.sock");
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).expect("bind service socket");
    listener.set_nonblocking(true).expect("nonblocking");

    let tray = {
        use ksni::blocking::TrayMethods;
        match (Tray { quit: quit.clone() }).spawn() {
            Ok(h) => Some(h),
            Err(e) => {
                log(format!("tray unavailable: {e}"));
                None
            }
        }
    };

    let _ = sd_notify::notify(&[sd_notify::NotifyState::Ready]);
    log("ready");

    while !quit.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((s, _)) => {
                let _ = s.set_nonblocking(false);
                if let Err(e) = serve(s, &quit) {
                    log(format!("ipc: {e}"));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => log(format!("ipc accept: {e}")),
        }
    }

    let _ = sd_notify::notify(&[sd_notify::NotifyState::Stopping]);
    if let Some(t) = tray {
        t.shutdown().wait();
    }
    let _ = std::fs::remove_file(&sock);
    log("clean exit");
}
