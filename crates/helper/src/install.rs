//! The root steps, run only through `pkexec` (`SPEC.md` §6.3):
//!
//! - `install <folder>`: first run, *Fix device access* and an update's root step. Reads the
//!   new helper and udev rule once (no symlinks followed), checks their minisign signatures with
//!   the built-in key, refuses a release older than the installed one (the signed trusted
//!   comments), and installs them, the helper's units and the `uinput` module entry, each with a
//!   temporary file and a rename. A first run has no installed helper yet, so the helper running
//!   it is the downloaded one, which the user chose to trust. A running helper keeps serving
//!   until it is idle, then exits so the next connection starts the new one (`server`).
//! - `uninstall`: stops the helper (its pads are shown again) and removes everything `install`
//!   wrote.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::Command;

use rustix::fs::OFlags;

/// The release key's public half (`build.rs`); empty in a build without one.
const PUBLIC_KEY: &str = env!("IC_PUBLIC_KEY");

pub const BIN_DIR: &str = "/usr/local/libexec/input-configurator";
const BIN: &str = "/usr/local/libexec/input-configurator/input-configurator-helper";
const BIN_SIG: &str = "/usr/local/libexec/input-configurator/input-configurator-helper.minisig";
const RULE: &str = "/etc/udev/rules.d/70-input-configurator.rules";
const RULE_SIG: &str = "/usr/local/libexec/input-configurator/70-input-configurator.rules.minisig";
const SOCKET_UNIT: &str = "/etc/systemd/system/input-configurator-helper.socket";
const SERVICE_UNIT: &str = "/etc/systemd/system/input-configurator-helper.service";
const MODULES: &str = "/etc/modules-load.d/input-configurator.conf";

/// The files of a release folder this mode reads (`ic-install` names them the same).
const HELPER_FILE: &str = "input-configurator-helper";
const RULE_FILE: &str = "70-input-configurator.rules";

const SOCKET_TEXT: &str = include_str!("../../../data/systemd/input-configurator-helper.socket");
const SERVICE_TEXT: &str = include_str!("../../../data/systemd/input-configurator-helper.service");

/// The largest file this mode reads: the helper is well under 2 MB.
const MAX_FILE: u64 = 16 * 1024 * 1024;

type Result<T = ()> = std::result::Result<T, String>;

fn root() -> Result {
    if rustix::process::getuid().is_root() {
        Ok(())
    } else {
        Err("this must run as root, through pkexec".into())
    }
}

/// `install <folder>`.
pub fn install(folder: &Path) -> Result {
    root()?;
    let helper = read_plain(&folder.join(HELPER_FILE))?;
    let helper_sig = read_plain(&folder.join(format!("{HELPER_FILE}.minisig")))?;
    let rule = read_plain(&folder.join(RULE_FILE))?;
    let rule_sig = read_plain(&folder.join(format!("{RULE_FILE}.minisig")))?;
    let version = verify(HELPER_FILE, &helper, &helper_sig)?;
    let rule_version = verify(RULE_FILE, &rule, &rule_sig)?;
    if rule_version != version {
        return Err(format!(
            "the helper is from release {version} and the udev rule from {rule_version}"
        ));
    }
    // No downgrade: the installed helper's signature says which release it came from. Its
    // file is root's, so its comment is read without checking it (a later key may differ).
    if let Some(installed) = fs::read(BIN_SIG)
        .ok()
        .and_then(|s| trusted_comment(&s))
        .and_then(|c| field(&c, "version"))
        && newer(&installed, &version)
    {
        return Err(format!(
            "refusing release {version}'s helper: release {installed}'s is installed"
        ));
    }
    put(BIN, &helper, 0o755)?;
    put(BIN_SIG, &helper_sig, 0o644)?;
    put(RULE, &rule, 0o644)?;
    put(RULE_SIG, &rule_sig, 0o644)?;
    put(SOCKET_UNIT, SOCKET_TEXT.as_bytes(), 0o644)?;
    put(
        SERVICE_UNIT,
        SERVICE_TEXT.replace("@HELPER@", BIN).as_bytes(),
        0o644,
    )?;
    put(MODULES, b"uinput\n", 0o644)?;
    restorecon(&[BIN_DIR, RULE, SOCKET_UNIT, SERVICE_UNIT, MODULES]);
    run(&["systemctl", "daemon-reload"]);
    run(&[
        "systemctl",
        "enable",
        "--now",
        "input-configurator-helper.socket",
    ]);
    run(&["modprobe", "uinput"]);
    reload_udev();
    println!("installed the controller helper and the udev rule of release {version}");
    Ok(())
}

/// `uninstall`.
pub fn uninstall() -> Result {
    root()?;
    // Stopping the service runs its `ExecStopPost=… cleanup`: pads shown again, rules gone.
    run(&[
        "systemctl",
        "disable",
        "--now",
        "input-configurator-helper.socket",
        "input-configurator-helper.service",
    ]);
    // In case the unit was already gone: the same cleanup, here.
    if let Err(e) = crate::cleanup() {
        eprintln!("warning: {e}");
    }
    for f in [
        SOCKET_UNIT,
        SERVICE_UNIT,
        RULE,
        MODULES,
        BIN,
        BIN_SIG,
        RULE_SIG,
    ] {
        match fs::remove_file(f) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => eprintln!("warning: {f}: {e}"),
        }
    }
    let _ = fs::remove_dir(BIN_DIR);
    run(&["systemctl", "daemon-reload"]);
    reload_udev();
    println!("removed the controller helper and the udev rule");
    Ok(())
}

/// Reads a regular file once, refusing symlinks and anything that isn't a plain file.
fn read_plain(path: &Path) -> Result<Vec<u8>> {
    let name = path.display();
    let mut f: File = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::CLOEXEC).bits() as i32)
        .open(path)
        .map_err(|e| format!("{name}: {e}"))?;
    let meta = f.metadata().map_err(|e| format!("{name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name}: not a regular file"));
    }
    if meta.len() > MAX_FILE {
        return Err(format!("{name}: too large"));
    }
    let mut v = Vec::new();
    f.read_to_end(&mut v).map_err(|e| format!("{name}: {e}"))?;
    Ok(v)
}

/// Checks `data` against its minisign signature with the built-in key; returns the release
/// version from the trusted comment, which must also name this file.
fn verify(name: &str, data: &[u8], sig: &[u8]) -> Result<String> {
    let pk = minisign_verify::PublicKey::from_base64(PUBLIC_KEY)
        .map_err(|_| "this helper has no valid built-in public key".to_owned())?;
    let sig = std::str::from_utf8(sig)
        .ok()
        .and_then(|s| minisign_verify::Signature::decode(s).ok())
        .ok_or_else(|| format!("{name}: the signature file can't be read"))?;
    pk.verify(data, &sig, false)
        .map_err(|_| format!("{name}: the signature doesn't match"))?;
    let comment = sig.trusted_comment();
    if field(comment, "file").as_deref() != Some(name) {
        return Err(format!("{name}: the signature is for another file"));
    }
    field(comment, "version").ok_or_else(|| format!("{name}: the signature names no release"))
}

fn trusted_comment(sig: &[u8]) -> Option<String> {
    let sig = minisign_verify::Signature::decode(std::str::from_utf8(sig).ok()?).ok()?;
    Some(sig.trusted_comment().to_owned())
}

/// `key=value` in a trusted comment.
pub fn field(comment: &str, key: &str) -> Option<String> {
    comment
        .split_whitespace()
        .find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
        .map(str::to_owned)
}

/// `major.minor.patch`, with an optional `-pre` part that comes before the release itself.
fn parse_version(v: &str) -> Option<([u64; 3], Option<&str>)> {
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (v, None),
    };
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let n = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some((n, pre))
}

/// Whether `a` is newer than `b`. An unreadable version is never newer.
pub fn newer(a: &str, b: &str) -> bool {
    let (Some((x, xp)), Some((y, yp))) = (parse_version(a), parse_version(b)) else {
        return false;
    };
    match x.cmp(&y) {
        std::cmp::Ordering::Equal => match (xp, yp) {
            (None, Some(_)) => true,
            (Some(p), Some(q)) => p > q,
            _ => false,
        },
        o => o.is_gt(),
    }
}

/// Writes `data` to `dest` through a new temporary file in the same folder, then a rename;
/// nothing when `dest` already holds it (`SPEC.md` §6.3: parts whose checksum matches what is
/// installed are skipped).
fn put(dest: &str, data: &[u8], mode: u32) -> Result {
    let dest = Path::new(dest);
    if let Ok(meta) = fs::symlink_metadata(dest)
        && meta.is_file()
        && meta.permissions().mode() & 0o7777 == mode
        && read_plain(dest).is_ok_and(|have| have == data)
    {
        return Ok(());
    }
    let dir = dest.parent().ok_or("no parent folder")?;
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = dest.file_name().ok_or("no file name")?.to_string_lossy();
    let tmp = dir.join(format!(".{name}.new"));
    let _ = fs::remove_file(&tmp);
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .custom_flags((OFlags::NOFOLLOW | OFlags::CLOEXEC).bits() as i32)
        .open(&tmp)
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    f.write_all(data)
        .and_then(|()| f.set_permissions(fs::Permissions::from_mode(mode)))
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    fs::rename(&tmp, dest).map_err(|e| format!("{}: {e}", dest.display()))
}

fn run(cmd: &[&str]) {
    match Command::new(cmd[0]).args(&cmd[1..]).status() {
        Ok(s) if s.success() => {}
        r => eprintln!("warning: `{}`: {r:?}", cmd.join(" ")),
    }
}

/// SELinux: the files get the labels of their new places (nothing to do where it's off).
fn restorecon(paths: &[&str]) {
    if Path::new("/usr/sbin/restorecon").exists() {
        let mut c = vec!["/usr/sbin/restorecon", "-R"];
        c.extend_from_slice(paths);
        run(&c);
    }
}

/// Reloads the rules and replays them for input, hidraw and `uinput` (misc), so access
/// granted or removed applies now (`SPEC.md` §6.3 udev rule).
fn reload_udev() {
    run(&["udevadm", "control", "--reload-rules"]);
    run(&[
        "udevadm",
        "trigger",
        "--action=change",
        "--subsystem-match=input",
        "--subsystem-match=hidraw",
        "--subsystem-match=misc",
    ]);
    run(&["udevadm", "settle", "--timeout=10"]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_comment_fields() {
        assert!(newer("0.10.0", "0.9.3"));
        assert!(newer("1.0.0", "1.0.0-rc2"));
        assert!(!newer("0.4.0", "0.4.0"));
        assert!(!newer("x", "0.4.0"));
        let c = "version=0.3.0 file=input-configurator-helper";
        assert_eq!(field(c, "version").as_deref(), Some("0.3.0"));
        assert_eq!(field(c, "file").as_deref(), Some(HELPER_FILE));
        assert_eq!(field("versions=1", "version"), None);
    }
}
