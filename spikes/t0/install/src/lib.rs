//! Spike T0: self-install from the downloaded file, and the signed one-click update with rollback
//! (SPEC §6.3, ADR 0002). Toolkit-neutral: a GUI calls these and shows the result.
//!
//! **Download form tested here: a single file.** The release asset is the GUI executable with a tar
//! payload appended (service, helper, udev rule, their signatures, icon) and an 16-byte trailer
//! (`u64` LE payload offset, then the magic `ICT0PAY1`). An ELF ignores trailing data, so the file
//! runs as is. The whole file is signed with minisign; its trusted comment carries the version, so an
//! older signed file can't be passed off as a newer one.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub const APP_VERSION: &str = match option_env!("T0_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
/// Spike signing key (never a real release key), injected at build time.
pub const PUBLIC_KEY: &str = match option_env!("T0_PUBLIC_KEY") {
    Some(v) => v,
    None => "",
};
pub const MAGIC: &[u8; 8] = b"ICT0PAY1";
pub const ASSET: &str = "input-configurator-x86_64";
/// The GitHub API base; the spike points it at a local mock (`IC_T0_API`).
pub const DEFAULT_API: &str = match option_env!("T0_API") {
    Some(v) => v,
    None => "http://127.0.0.1:8765",
};
pub const REPO: &str = "owner/input-configurator";

pub const GUI: &str = "input-configurator";
pub const SERVICE: &str = "input-configurator-service";
pub const HELPER: &str = "input-configurator-helper";
pub const RULE: &str = "70-input-configurator.rules";
pub const ICON: &str = "input-configurator.svg";
pub const UNIT: &str = "input-configurator.service";
pub const INSTALLED_HELPER: &str = "/usr/local/libexec/input-configurator/input-configurator-helper";
pub const INSTALLED_RULE: &str = "/etc/udev/rules.d/70-input-configurator.rules";

pub type Result<T> = std::result::Result<T, String>;

fn ctx<T, E: std::fmt::Display>(r: std::result::Result<T, E>, what: impl std::fmt::Display) -> Result<T> {
    r.map_err(|e| format!("{what}: {e}"))
}

// ---------- paths ----------

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}
fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| home().join(fallback))
}

pub struct Paths {
    pub data: PathBuf,
    pub cache: PathBuf,
    pub applications: PathBuf,
    pub icons: PathBuf,
    pub units: PathBuf,
    pub runtime: PathBuf,
}

impl Paths {
    pub fn new() -> Self {
        Paths {
            data: xdg("XDG_DATA_HOME", ".local/share").join("input-configurator"),
            cache: xdg("XDG_CACHE_HOME", ".cache").join("input-configurator"),
            applications: xdg("XDG_DATA_HOME", ".local/share").join("applications"),
            icons: xdg("XDG_DATA_HOME", ".local/share").join("icons/hicolor/scalable/apps"),
            units: xdg("XDG_CONFIG_HOME", ".config").join("systemd/user"),
            runtime: std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp")).join("input-configurator"),
        }
    }
    pub fn versions(&self) -> PathBuf {
        self.data.join("versions")
    }
    pub fn current(&self) -> PathBuf {
        self.data.join("current")
    }
    pub fn desktop_file(&self) -> PathBuf {
        self.applications.join("input-configurator.desktop")
    }
    pub fn unit_file(&self) -> PathBuf {
        self.units.join(UNIT)
    }
}

impl Default for Paths {
    fn default() -> Self {
        Self::new()
    }
}

// ---------- versions ----------

/// "0.2.0" → (0, 2, 0). Anything unparsable compares as 0.0.0.
pub fn parse_version(v: &str) -> (u32, u32, u32) {
    let mut it = v.trim_start_matches('v').split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

/// The version `current` points to, if installed and complete.
pub fn installed_version(p: &Paths) -> Option<String> {
    let target = std::fs::read_link(p.current()).ok()?;
    let v = target.file_name()?.to_string_lossy().into_owned();
    is_complete(&p.versions().join(&v)).then_some(v)
}

fn is_complete(dir: &Path) -> bool {
    [GUI, SERVICE, HELPER, RULE].iter().all(|f| dir.join(f).is_file())
}

/// True when this process runs from an installed version folder.
pub fn running_installed(p: &Paths) -> bool {
    let Ok(versions) = p.versions().canonicalize() else { return false };
    std::env::current_exe().ok().and_then(|e| e.canonicalize().ok()).is_some_and(|e| e.starts_with(versions))
}

// ---------- payload ----------

pub struct Payload {
    pub gui: Vec<u8>,
    /// File name → bytes.
    pub files: Vec<(String, Vec<u8>)>,
}

impl Payload {
    /// Splits a single-file release (or this executable) into the GUI and its payload.
    pub fn split(bytes: &[u8]) -> Result<Payload> {
        if bytes.len() < 16 || &bytes[bytes.len() - 8..] != MAGIC {
            return Err("no payload in this file (not a release build)".into());
        }
        let off = u64::from_le_bytes(bytes[bytes.len() - 16..bytes.len() - 8].try_into().unwrap()) as usize;
        if off > bytes.len() - 16 {
            return Err("corrupt payload trailer".into());
        }
        let mut files = Vec::new();
        let mut ar = tar::Archive::new(&bytes[off..bytes.len() - 16]);
        for e in ctx(ar.entries(), "payload")? {
            let mut e = ctx(e, "payload")?;
            let name = ctx(e.path(), "payload")?.to_string_lossy().into_owned();
            if name.contains('/') {
                return Err(format!("unexpected payload entry {name}"));
            }
            let mut v = Vec::new();
            ctx(e.read_to_end(&mut v), "payload")?;
            files.push((name, v));
        }
        Ok(Payload { gui: bytes[..off].to_vec(), files })
    }

    pub fn from_self() -> Result<Payload> {
        Self::split(&ctx(std::fs::read("/proc/self/exe"), "read own executable")?)
    }

    pub fn file(&self, name: &str) -> Option<&[u8]> {
        self.files.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_slice())
    }

    pub fn version(&self) -> Result<String> {
        let v = self.file("VERSION").ok_or("payload has no VERSION")?;
        Ok(String::from_utf8_lossy(v).trim().to_owned())
    }

    /// Builds the single file: GUI + tar + trailer.
    pub fn join(gui: &[u8], files: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
        let mut out = gui.to_vec();
        let off = out.len() as u64;
        {
            let mut b = tar::Builder::new(&mut out);
            for (name, data) in files {
                let mut h = tar::Header::new_gnu();
                h.set_size(data.len() as u64);
                h.set_mode(0o644); // modes are set when the version folder is written
                h.set_mtime(0);
                h.set_cksum();
                ctx(b.append_data(&mut h, name, data.as_slice()), "tar")?;
            }
            ctx(b.finish(), "tar")?;
        }
        out.extend_from_slice(&off.to_le_bytes());
        out.extend_from_slice(MAGIC);
        Ok(out)
    }

    /// Writes the version folder: `versions/<v>.partial`, fsync, then rename to `versions/<v>`.
    fn write_version_dir(&self, p: &Paths) -> Result<(String, PathBuf)> {
        let v = self.version()?;
        let dir = p.versions().join(&v);
        if is_complete(&dir) {
            return Ok((v, dir));
        }
        let tmp = p.versions().join(format!("{v}.partial"));
        let _ = std::fs::remove_dir_all(&tmp);
        ctx(std::fs::create_dir_all(&tmp), tmp.display())?;
        let mut all: Vec<(&str, &[u8])> = vec![(GUI, &self.gui)];
        all.extend(self.files.iter().map(|(n, d)| (n.as_str(), d.as_slice())));
        for (name, data) in all {
            let f = tmp.join(name);
            let mut h = ctx(std::fs::File::create(&f), f.display())?;
            ctx(h.write_all(data).and_then(|_| h.sync_all()), f.display())?;
            let exec = [GUI, SERVICE, HELPER].contains(&name);
            ctx(std::fs::set_permissions(&f, std::fs::Permissions::from_mode(if exec { 0o755 } else { 0o644 })), f.display())?;
        }
        let _ = std::fs::remove_dir_all(&dir);
        ctx(std::fs::rename(&tmp, &dir), dir.display())?;
        Ok((v, dir))
    }
}

// ---------- signatures ----------

/// Verifies a release file with the built-in key. Returns the version from the trusted comment.
pub fn verify_release(data: &[u8], sig: &str) -> Result<String> {
    let pk = minisign_verify::PublicKey::from_base64(PUBLIC_KEY).map_err(|_| "this build has no valid public key")?;
    let sig = minisign_verify::Signature::decode(sig).map_err(|_| "the signature file is malformed")?;
    pk.verify(data, &sig, false).map_err(|_| "the signature doesn't match: the download is damaged or not from us")?;
    let c = sig.trusted_comment();
    c.split_whitespace().find_map(|w| w.strip_prefix("version=")).map(str::to_owned).ok_or_else(|| "the signature carries no version".into())
}

// ---------- system steps ----------

fn run(cmd: &str, args: &[&str]) -> Result<()> {
    let s = ctx(Command::new(cmd).args(args).status(), cmd)?;
    if s.success() { Ok(()) } else { Err(format!("{cmd} {} failed ({s})", args.join(" "))) }
}

fn atomic_write(path: &Path, data: &[u8]) -> Result<bool> {
    if std::fs::read(path).ok().as_deref() == Some(data) {
        return Ok(false);
    }
    let dir = path.parent().unwrap();
    ctx(std::fs::create_dir_all(dir), dir.display())?;
    let tmp = dir.join(format!(".{}.tmp", path.file_name().unwrap().to_string_lossy()));
    let mut f = ctx(std::fs::File::create(&tmp), tmp.display())?;
    ctx(f.write_all(data).and_then(|_| f.sync_all()), tmp.display())?;
    ctx(std::fs::rename(&tmp, path), path.display())?;
    Ok(true)
}

/// Points `current` at `versions/<v>` in one rename.
fn switch_current(p: &Paths, v: &str) -> Result<()> {
    let tmp = p.data.join("current.tmp");
    let _ = std::fs::remove_file(&tmp);
    ctx(std::os::unix::fs::symlink(Path::new("versions").join(v), &tmp), tmp.display())?;
    ctx(std::fs::rename(&tmp, p.current()), "switch current")
}

fn unit_text(p: &Paths) -> String {
    let svc = p.current().join(SERVICE);
    format!(
        "[Unit]
Description=Input Configurator (remapping service)
PartOf=graphical-session.target
After=graphical-session.target

[Service]
Type=notify
ExecStart={}
Restart=on-failure

[Install]
WantedBy=graphical-session.target
",
        svc.display()
    )
}

fn desktop_text(p: &Paths) -> String {
    format!(
        "[Desktop Entry]
Type=Application
Name=Input Configurator
Comment=Remap keyboard, mouse and controller buttons
Exec={}
Icon=input-configurator
Categories=Settings;HardwareSettings;
StartupWMClass=input-configurator
",
        p.current().join(GUI).display()
    )
}

/// Writes the unit, the menu entry and the icon. Returns true if the unit changed.
fn write_integration(p: &Paths, version_dir: &Path) -> Result<bool> {
    let unit_changed = atomic_write(&p.unit_file(), unit_text(p).as_bytes())?;
    atomic_write(&p.desktop_file(), desktop_text(p).as_bytes())?;
    if let Ok(icon) = std::fs::read(version_dir.join(ICON)) {
        atomic_write(&p.icons.join(ICON), &icon)?;
    }
    Ok(unit_changed)
}

fn systemctl_user(args: &[&str]) -> Result<()> {
    let mut a = vec!["--user"];
    a.extend_from_slice(args);
    run("systemctl", &a)
}

// ---------- IPC with the service ----------

/// Connects and reads the fixed hello: returns the service's app version.
pub fn service_hello(p: &Paths) -> Result<String> {
    let (_, hello) = connect(p, 2)?;
    Ok(hello)
}

/// Connects and reads the fixed hello line: magic, IPC version, app version.
fn connect(p: &Paths, timeout_s: u64) -> Result<(std::io::BufReader<UnixStream>, String)> {
    use std::io::BufRead;
    let s = ctx(UnixStream::connect(p.runtime.join("service.sock")), "service socket")?;
    ctx(s.set_read_timeout(Some(Duration::from_secs(timeout_s))), "socket")?;
    let mut r = std::io::BufReader::new(s);
    let mut line = String::new();
    ctx(r.read_line(&mut line), "service hello")?;
    let mut it = line.split_whitespace();
    match (it.next(), it.next(), it.next()) {
        (Some("ICFG-HELLO"), Some(_ipc), Some(v)) => Ok((r, v.to_owned())),
        _ => Err(format!("unexpected hello: {line:?}")),
    }
}

fn service_command(p: &Paths, cmd: &str) -> Result<()> {
    use std::io::BufRead;
    let (mut r, _) = connect(p, 5)?;
    ctx(r.get_mut().write_all(format!("{cmd}\n").as_bytes()), "service command")?;
    let mut reply = String::new();
    ctx(r.read_line(&mut reply), "service reply")?;
    if reply.trim() == "ok" { Ok(()) } else { Err(format!("service: {}", reply.trim())) }
}

/// Waits until the service answers the hello with `version`, then checks it is still running.
fn wait_for_service(p: &Paths, version: &str, timeout: Duration) -> Result<()> {
    let start = Instant::now();
    loop {
        match service_hello(p) {
            Ok(v) if v == version => break,
            Ok(v) if start.elapsed() > timeout => return Err(format!("service answers version {v}, expected {version}")),
            Err(e) if start.elapsed() > timeout => return Err(format!("the new service didn't answer within {}s: {e}", timeout.as_secs())),
            _ => std::thread::sleep(Duration::from_millis(200)),
        }
    }
    // "keeps running": still there a moment later.
    std::thread::sleep(Duration::from_secs(2));
    service_hello(p).map(|_| ()).map_err(|e| format!("the new service stopped after starting: {e}"))
}

// ---------- root step ----------

fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(data).into()
}

/// True when the installed helper or rule differs from the ones in `dir` (or is missing).
pub fn root_step_needed(dir: &Path) -> bool {
    let same = |installed: &str, new: &Path| match (std::fs::read(installed), std::fs::read(new)) {
        (Ok(a), Ok(b)) => sha256(&a) == sha256(&b),
        _ => false,
    };
    !(same(INSTALLED_HELPER, &dir.join(HELPER)) && same(INSTALLED_RULE, &dir.join(RULE)))
}

/// One pkexec prompt. At first run the downloaded helper installs itself; on update the installed
/// helper checks the new files' signatures (SPEC §6.3, install mode).
fn root_step(dir: &Path) -> Result<()> {
    // Spike: lets tests run without any pkexec prompt, and checks the "declined" path.
    if std::env::var_os("IC_T0_DECLINE_ROOT").is_some() {
        return Err("the administrator prompt was cancelled (IC_T0_DECLINE_ROOT)".into());
    }
    let installer = if Path::new(INSTALLED_HELPER).is_file() { PathBuf::from(INSTALLED_HELPER) } else { dir.join(HELPER) };
    let s = ctx(Command::new("pkexec").arg(&installer).arg("install").arg(dir).status(), "pkexec")?;
    match s.code() {
        Some(0) => Ok(()),
        Some(126) => Err("the administrator prompt was cancelled".into()),
        Some(127) => Err("not authorised".into()),
        _ => Err(format!("the root step failed ({s})")),
    }
}

// ---------- first run ----------

pub struct InstallOptions {
    /// Run the root step (helper and udev rule).
    pub root_step: bool,
}

/// First run from the downloaded file: version folder, `current`, menu entry, icon, user unit,
/// `enable --now`, then the root step.
pub fn first_run(payload: &Payload, opts: &InstallOptions, log: &mut dyn FnMut(&str)) -> Result<String> {
    let p = Paths::new();
    let (v, dir) = payload.write_version_dir(&p)?;
    log(&format!("copied version {v} to {}", dir.display()));
    switch_current(&p, &v)?;
    write_integration(&p, &dir)?;
    log("wrote the menu entry, icon and user unit");
    systemctl_user(&["daemon-reload"])?;
    systemctl_user(&["enable", "--now", UNIT])?;
    wait_for_service(&p, &v, Duration::from_secs(10))?;
    log("service started");
    if opts.root_step {
        if root_step_needed(&dir) {
            root_step(&dir)?;
            log("root step done (helper and udev rule)");
        } else {
            log("root step skipped: the installed helper and rule are the same");
        }
    }
    Ok(v)
}

// ---------- update ----------

#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    pub version: String,
    pub notes: String,
    pub asset_url: String,
    pub sig_url: String,
}

pub fn api_base() -> String {
    std::env::var("IC_T0_API").unwrap_or_else(|_| DEFAULT_API.to_owned())
}

/// Asks the (mock) GitHub Releases API for the latest release.
pub fn check_latest() -> Result<ReleaseInfo> {
    #[derive(serde::Deserialize)]
    struct Asset {
        name: String,
        browser_download_url: String,
    }
    #[derive(serde::Deserialize)]
    struct Rel {
        tag_name: String,
        body: Option<String>,
        assets: Vec<Asset>,
    }
    let url = format!("{}/repos/{REPO}/releases/latest", api_base());
    let body = ctx(ctx(ureq::get(&url).call(), &url)?.body_mut().read_to_string(), &url)?;
    let r: Rel = ctx(serde_json::from_str(&body), "release JSON")?;
    let find = |n: &str| r.assets.iter().find(|a| a.name == n).map(|a| a.browser_download_url.clone()).ok_or(format!("release has no {n}"));
    Ok(ReleaseInfo { version: r.tag_name.trim_start_matches('v').to_owned(), notes: r.body.unwrap_or_default(), asset_url: find(ASSET)?, sig_url: find(&format!("{ASSET}.minisig"))? })
}

fn download(url: &str) -> Result<Vec<u8>> {
    let mut r = ctx(ureq::get(url).call(), url)?;
    ctx(r.body_mut().with_config().limit(200 * 1024 * 1024).read_to_vec(), url)
}

pub enum UpdateOutcome {
    /// The new version runs; the GUI must relaunch itself from `current`.
    Updated { from: String, to: String },
    /// Something failed after the switch; the old version runs again.
    RolledBack { error: String },
}

/// The whole update (SPEC §6.3 Updates). Nothing is replaced if anything fails before the switch.
pub fn update(rel: &ReleaseInfo, log: &mut dyn FnMut(&str)) -> Result<UpdateOutcome> {
    let p = Paths::new();
    let old = installed_version(&p).ok_or("no installed version")?;
    if parse_version(&rel.version) <= parse_version(&old) {
        return Err(format!("{} is not newer than {old}", rel.version));
    }
    log(&format!("downloading {}", rel.version));
    let data = download(&rel.asset_url)?;
    let sig = String::from_utf8_lossy(&download(&rel.sig_url)?).into_owned();
    let signed_version = verify_release(&data, &sig)?;
    if signed_version != rel.version {
        return Err(format!("the signed version {signed_version} doesn't match the release {}", rel.version));
    }
    log("signature OK");
    let cache = p.cache.join("downloads");
    ctx(std::fs::create_dir_all(&cache), cache.display())?;
    ctx(std::fs::write(cache.join(format!("{ASSET}-{}", rel.version)), &data), "cache")?;

    let payload = Payload::split(&data)?;
    if payload.version()? != rel.version {
        return Err("payload version mismatch".into());
    }
    let (new, dir) = payload.write_version_dir(&p)?;
    log(&format!("unpacked to {}", dir.display()));

    if root_step_needed(&dir) {
        log("the helper or the udev rule changed: asking for the administrator password");
        if let Err(e) = root_step(&dir) {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(format!("update cancelled, nothing was replaced: {e}"));
        }
    }

    let stamp = Command::new("date").arg("+%Y-%m-%d-%H%M%S").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default();
    service_command(&p, &format!("backup before-update-{old}-{new}-{stamp}.icx"))?;
    log("the old service wrote the before-update backup");

    systemctl_user(&["stop", UNIT])?;
    switch_current(&p, &new)?;
    let unit_changed = write_integration(&p, &dir)?;
    if unit_changed {
        systemctl_user(&["daemon-reload"])?;
    }
    let started = systemctl_user(&["start", UNIT]).and_then(|_| wait_for_service(&p, &new, Duration::from_secs(10)));
    if let Err(e) = started {
        log(&format!("the new version failed: {e}; rolling back"));
        let _ = systemctl_user(&["stop", UNIT]);
        switch_current(&p, &old)?;
        write_integration(&p, &p.versions().join(&old))?;
        let _ = systemctl_user(&["daemon-reload"]);
        let _ = systemctl_user(&["reset-failed", UNIT]);
        systemctl_user(&["start", UNIT])?;
        let _ = std::fs::remove_dir_all(&dir);
        return Ok(UpdateOutcome::RolledBack { error: e });
    }
    // Keep the previous version until the next update; drop older ones.
    if let Ok(rd) = std::fs::read_dir(p.versions()) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n != new && n != old {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    log(&format!("updated {old} → {new}"));
    Ok(UpdateOutcome::Updated { from: old, to: new })
}

/// Replaces this process with the GUI that `current` points to (after an update). Staying the same
/// process keeps the GUI in its systemd unit, so a GUI opened from the tray stays out of the
/// service's cgroup.
pub fn relaunch(args: &[&str]) -> Result<std::convert::Infallible> {
    use std::os::unix::process::CommandExt;
    let gui = Paths::new().current().join(GUI);
    Err(format!("relaunch {}: {}", gui.display(), Command::new(&gui).args(args).exec()))
}

/// Removes the user-level parts (SPEC §6.3 Uninstall, steps 1 and 3; the root step is separate).
pub fn uninstall_user(log: &mut dyn FnMut(&str)) -> Result<()> {
    let p = Paths::new();
    let _ = service_command(&p, "quit");
    let _ = systemctl_user(&["disable", "--now", UNIT]);
    for f in [p.unit_file(), p.desktop_file(), p.icons.join(ICON)] {
        let _ = std::fs::remove_file(f);
    }
    let _ = systemctl_user(&["daemon-reload"]);
    let _ = systemctl_user(&["reset-failed", UNIT]);
    for d in [&p.data, &p.cache, &p.runtime] {
        let _ = std::fs::remove_dir_all(d);
    }
    log("removed the user unit, menu entry, icon and version folders (configuration kept)");
    Ok(())
}

/// The root half of the uninstall: one pkexec prompt.
pub fn uninstall_root() -> Result<()> {
    if !Path::new(INSTALLED_HELPER).is_file() {
        return Ok(());
    }
    run("pkexec", &[INSTALLED_HELPER, "uninstall"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_roundtrip_and_versions() {
        let files = vec![("VERSION".to_string(), b"0.2.0\n".to_vec()), (SERVICE.to_string(), b"svc".to_vec())];
        let all = Payload::join(b"\x7fELF-gui", &files).unwrap();
        let p = Payload::split(&all).unwrap();
        assert_eq!(p.gui, b"\x7fELF-gui");
        assert_eq!(p.version().unwrap(), "0.2.0");
        assert_eq!(p.file(SERVICE).unwrap(), b"svc");
        assert!(parse_version("0.10.0") > parse_version("0.9.9"));
    }
}
