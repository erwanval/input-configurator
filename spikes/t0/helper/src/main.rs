//! Spike T0 root helper: a fully static (musl) binary (ADR 0010).
//!
//! What it proves, not what the real helper does (no hiding here, that's M2):
//! - `serve`: runs from a socket-activated systemd **system** unit, reads the client's uid with
//!   `SO_PEERCRED`, and sends its fixed hello (protocol version and build hash, SPEC §6.3);
//! - `install <folder>`: the root step, run through `pkexec`. It reads the new helper and udev rule
//!   once (no symlinks followed), checks their minisign signatures with its built-in key, refuses a
//!   helper older than itself (signed trusted comment), and installs them with a temporary file and a
//!   rename, plus its units and the `uinput` module entry. A first run trusts the downloaded helper,
//!   as any first install does;
//! - `uninstall`: removes everything `install` wrote (the VM must be left clean).

use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Bumped only when the helper's code changes; independent of the app version (SPEC §6.3).
const HELPER_VERSION: u32 = match option_env!("T0_HELPER_VERSION") {
    Some(v) => parse_u32(v),
    None => 1,
};
const BUILD_HASH: &str = match option_env!("T0_BUILD_HASH") {
    Some(v) => v,
    None => "dev",
};
const PROTOCOL: u32 = 1;
/// Release signing key (spike key, never a real one), injected at build time.
const PUBLIC_KEY: &str = match option_env!("T0_PUBLIC_KEY") {
    Some(v) => v,
    None => "",
};

const BIN_DIR: &str = "/usr/local/libexec/input-configurator";
const BIN: &str = "/usr/local/libexec/input-configurator/input-configurator-helper";
const RULE: &str = "/etc/udev/rules.d/70-input-configurator.rules";
const SOCKET_UNIT: &str = "/etc/systemd/system/input-configurator-helper.socket";
const SERVICE_UNIT: &str = "/etc/systemd/system/input-configurator-helper.service";
const MODULES: &str = "/etc/modules-load.d/input-configurator.conf";
const SOCKET_PATH: &str = "/run/input-configurator-helper.sock";

const fn parse_u32(s: &str) -> u32 {
    let b = s.as_bytes();
    let mut i = 0;
    let mut n = 0u32;
    while i < b.len() {
        n = n * 10 + (b[i] - b'0') as u32;
        i += 1;
    }
    n
}

fn fail(msg: impl AsRef<str>) -> ! {
    eprintln!("input-configurator-helper: {}", msg.as_ref());
    std::process::exit(1)
}

// ---------- serve ----------

fn peer_uid(s: &UnixStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: valid fd, cred and len point to properly sized storage.
    let r = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut cred).cast(), &mut len) };
    (r == 0).then_some(cred.uid)
}

fn serve() {
    // Socket activation: systemd passes the listening socket as fd 3 (LISTEN_FDS=1).
    let listener = if std::env::var("LISTEN_FDS").as_deref() == Ok("1") {
        // SAFETY: systemd guarantees fd 3 is our listening socket when LISTEN_FDS=1.
        unsafe { UnixListener::from_raw_fd(3) }
    } else {
        let _ = std::fs::remove_file(SOCKET_PATH);
        UnixListener::bind(SOCKET_PATH).unwrap_or_else(|e| fail(format!("bind: {e}")))
    };
    listener.set_nonblocking(true).ok();
    eprintln!("helper {HELPER_VERSION} ({BUILD_HASH}) serving");
    let mut idle = Duration::ZERO;
    let step = Duration::from_millis(200);
    // With no client and nothing hidden, exit when idle; socket activation starts it again.
    while idle < Duration::from_secs(30) {
        match listener.accept() {
            Ok((mut s, _)) => {
                idle = Duration::ZERO;
                let uid = peer_uid(&s);
                eprintln!("client uid {uid:?}");
                let _ = writeln!(s, "ICFG-HELPER {PROTOCOL} {BUILD_HASH}");
                let mut buf = [0u8; 64];
                let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                if let Ok(n) = s.read(&mut buf) {
                    if buf[..n].starts_with(b"ping") {
                        let _ = writeln!(s, "pong uid={}", uid.map(|u| u.to_string()).unwrap_or_default());
                    }
                }
            }
            Err(_) => {
                std::thread::sleep(step);
                idle += step;
            }
        }
    }
    eprintln!("idle, exiting");
}

// ---------- install ----------

/// Reads a regular file once, refusing symlinks (O_NOFOLLOW) and anything that isn't a plain file.
fn read_plain(path: &Path) -> Vec<u8> {
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    let meta = f.metadata().unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    if !meta.is_file() {
        fail(format!("{}: not a regular file", path.display()));
    }
    let mut v = Vec::new();
    f.read_to_end(&mut v).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    v
}

/// Checks `data` against `sig` (minisign) with the built-in key and returns the trusted comment.
fn verify(name: &str, data: &[u8], sig: &[u8]) -> String {
    let pk = minisign_verify::PublicKey::from_base64(PUBLIC_KEY).unwrap_or_else(|_| fail("no built-in public key"));
    let sig = std::str::from_utf8(sig).ok().and_then(|s| minisign_verify::Signature::decode(s).ok()).unwrap_or_else(|| fail(format!("{name}: bad signature file")));
    pk.verify(data, &sig, false).unwrap_or_else(|_| fail(format!("{name}: signature does not match")));
    sig.trusted_comment().to_owned()
}

/// `helper-version=N` from a trusted comment.
fn helper_version_of(comment: &str) -> Option<u32> {
    comment.split_whitespace().find_map(|w| w.strip_prefix("helper-version=")).and_then(|v| v.parse().ok())
}

/// Writes `data` to `dest` through a temporary file in the same folder, fsync, then rename.
fn put(dest: &str, data: &[u8], mode: u32) {
    let dest = Path::new(dest);
    let dir = dest.parent().unwrap();
    std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(format!("{}: {e}", dir.display())));
    let tmp = dir.join(format!(".{}.tmp", dest.file_name().unwrap().to_string_lossy()));
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp)
        .unwrap_or_else(|e| fail(format!("{}: {e}", tmp.display())));
    f.write_all(data).and_then(|_| f.sync_all()).unwrap_or_else(|e| fail(format!("{}: {e}", tmp.display())));
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode)).ok();
    std::fs::rename(&tmp, dest).unwrap_or_else(|e| fail(format!("{}: {e}", dest.display())));
}

fn run(cmd: &[&str]) {
    match Command::new(cmd[0]).args(&cmd[1..]).status() {
        Ok(s) if s.success() => {}
        r => eprintln!("warning: {} -> {r:?}", cmd.join(" ")),
    }
}

/// SELinux: give the copied binary the label of its new place (no-op where SELinux is off).
fn restorecon(paths: &[&str]) {
    if Path::new("/usr/sbin/restorecon").exists() {
        let mut c = vec!["/usr/sbin/restorecon"];
        c.extend_from_slice(paths);
        run(&c);
    }
}

const SOCKET_UNIT_TEXT: &str = "[Unit]
Description=Input Configurator controller helper socket

[Socket]
ListenStream=/run/input-configurator-helper.sock
SocketMode=0666

[Install]
WantedBy=sockets.target
";

const SERVICE_UNIT_TEXT: &str = "[Unit]
Description=Input Configurator controller helper
Requires=input-configurator-helper.socket

[Service]
ExecStart=/usr/local/libexec/input-configurator/input-configurator-helper serve
NoNewPrivileges=yes
ProtectHome=yes
PrivateNetwork=yes
";

fn install(folder: &Path) {
    // SAFETY: getuid has no preconditions.
    if unsafe { libc::getuid() } != 0 {
        fail("install must run as root (through pkexec)");
    }
    let helper = read_plain(&folder.join("input-configurator-helper"));
    let helper_sig = read_plain(&folder.join("input-configurator-helper.minisig"));
    let rule = read_plain(&folder.join("70-input-configurator.rules"));
    let rule_sig = read_plain(&folder.join("70-input-configurator.rules.minisig"));
    let hc = verify("helper", &helper, &helper_sig);
    verify("udev rule", &rule, &rule_sig);
    let new_version = helper_version_of(&hc).unwrap_or_else(|| fail("helper signature has no helper-version"));
    // Never install a helper older than the one running this install: on an update that's the
    // installed helper; at first run it's the downloaded one, the same version. (Comparing our own
    // path with BIN doesn't work: on Bazzite /usr/local is a symlink to /var/usrlocal.)
    if new_version < HELPER_VERSION {
        fail(format!("refusing helper version {new_version}: older than {HELPER_VERSION}"));
    }
    put(BIN, &helper, 0o755);
    put(RULE, &rule, 0o644);
    put(SOCKET_UNIT, SOCKET_UNIT_TEXT.as_bytes(), 0o644);
    put(SERVICE_UNIT, SERVICE_UNIT_TEXT.as_bytes(), 0o644);
    put(MODULES, b"uinput\n", 0o644);
    restorecon(&[BIN_DIR, BIN, RULE, SOCKET_UNIT, SERVICE_UNIT, MODULES]);
    run(&["systemctl", "daemon-reload"]);
    // A running helper keeps the old binary until it exits; restart so the new one serves.
    run(&["systemctl", "stop", "input-configurator-helper.service"]);
    run(&["systemctl", "enable", "--now", "input-configurator-helper.socket"]);
    run(&["modprobe", "uinput"]);
    run(&["udevadm", "control", "--reload-rules"]);
    run(&["udevadm", "trigger", "--action=change", "--subsystem-match=input", "--subsystem-match=hidraw", "--subsystem-match=misc"]);
    println!("installed helper version {new_version}");
}

fn uninstall() {
    // SAFETY: getuid has no preconditions.
    if unsafe { libc::getuid() } != 0 {
        fail("uninstall must run as root (through pkexec)");
    }
    run(&["systemctl", "disable", "--now", "input-configurator-helper.socket", "input-configurator-helper.service"]);
    for p in [SOCKET_UNIT, SERVICE_UNIT, RULE, MODULES, BIN] {
        let _ = std::fs::remove_file(p);
    }
    let _ = std::fs::remove_dir(BIN_DIR);
    run(&["systemctl", "daemon-reload"]);
    run(&["udevadm", "control", "--reload-rules"]);
    run(&["udevadm", "trigger", "--action=change", "--subsystem-match=input", "--subsystem-match=hidraw", "--subsystem-match=misc"]);
    println!("uninstalled");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("serve") => serve(),
        Some("install") => install(&PathBuf::from(args.get(2).unwrap_or_else(|| fail("usage: install <folder>")))),
        Some("uninstall") => uninstall(),
        Some("version") => println!("{HELPER_VERSION} {BUILD_HASH} protocol {PROTOCOL}"),
        _ => fail("usage: input-configurator-helper serve | install <folder> | uninstall | version"),
    }
}
