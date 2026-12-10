//! Updates (`SPEC.md` §6.3 Updates): the check against GitHub's releases API (the source
//! repository's releases, ADR 0023), the download with its signature check, and the switch to
//! the new version, kept only once the new service answers, rolled back otherwise.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use crate::layout::{self, Paths};
use crate::manifest::{self, Manifest};
use crate::setup::{self, wait_for_service};
use crate::{Host, Result, Root, ctx, names, sign};

/// The release URL, a build-time setting (ADR 0020): the API's "latest release" URL. A build
/// without it has no update source.
pub const RELEASES_URL: Option<&str> = option_env!("IC_RELEASES_URL");

/// Where to check for updates: `IC_RELEASES_URL` at run time if set (so a real release can be
/// tested against the release mock before it is published, ADR 0020 amendment of 2026-12-10),
/// else the build-time [`RELEASES_URL`]. Signatures are checked the same either way.
pub fn releases_url() -> Option<String> {
    std::env::var("IC_RELEASES_URL")
        .ok()
        .filter(|u| !u.is_empty())
        .or_else(|| RELEASES_URL.map(str::to_owned))
}

pub use crate::{VERSION, is_newer};

/// The largest download accepted.
const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;

/// The newest published release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Without the tag's `v`: `0.5.0`.
    pub version: String,
    /// The release notes (`CHANGELOG.md`'s section for that version, ADR 0020).
    pub notes: String,
    /// The archive's and its signature's download URLs, when the release has them.
    pub archive_url: Option<String>,
    pub signature_url: Option<String>,
}

#[derive(Deserialize)]
struct Raw {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    browser_download_url: String,
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .build()
        .into()
}

fn get(agent: &ureq::Agent, url: &str, json: bool) -> Result<ureq::http::Response<ureq::Body>> {
    let mut req = agent
        .get(url)
        .header("User-Agent", format!("input-configurator/{VERSION}"));
    if json {
        req = req.header("Accept", "application/vnd.github+json");
    }
    match req.call() {
        Ok(r) => Ok(r),
        Err(ureq::Error::StatusCode(404)) if json => {
            Err("no release has been published yet".into())
        }
        Err(ureq::Error::StatusCode(code)) => Err(format!("the server answered with HTTP {code}")),
        Err(e) => Err(format!("can't reach the releases page: {e}")),
    }
}

/// Reads the latest release at `url` (GitHub's `…/releases/latest`, or the test mock).
pub fn check_latest(url: &str) -> Result<Release> {
    let mut reply = get(&agent(Duration::from_secs(20)), url, true)?;
    let body = reply
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("can't read the releases page: {e}"))?;
    parse_release(&body)
}

/// The fields the update needs from GitHub's release JSON.
pub fn parse_release(json: &str) -> Result<Release> {
    let raw: Raw =
        serde_json::from_str(json).map_err(|e| format!("unexpected release format: {e}"))?;
    let version = raw.tag_name.trim().trim_start_matches('v').to_owned();
    if !crate::is_version(&version) {
        return Err(format!(
            "the latest release's tag isn't a version: {}",
            raw.tag_name
        ));
    }
    let asset = |name: String| {
        raw.assets
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.browser_download_url.clone())
    };
    Ok(Release {
        archive_url: asset(names::archive(&version)),
        signature_url: asset(format!("{}.minisig", names::archive(&version))),
        version,
        notes: raw.body.unwrap_or_default().trim().to_owned(),
    })
}

fn download(url: &str) -> Result<Vec<u8>> {
    let mut r = get(&agent(Duration::from_secs(300)), url, false)?;
    r.body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD)
        .read_to_vec()
        .map_err(|e| format!("the download failed: {e}"))
}

/// A new version, checked and in its version folder, not in use yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    pub dir: PathBuf,
    pub manifest: Manifest,
}

/// Downloads `rel` into the download cache, checks its signature (the release key built into
/// the app) and unpacks it into `versions/<version>/`. Nothing in use changes.
pub fn download_release(p: &Paths, rel: &Release, log: &mut dyn FnMut(&str)) -> Result<Prepared> {
    let archive = names::archive(&rel.version);
    let (Some(url), Some(sig_url)) = (&rel.archive_url, &rel.signature_url) else {
        return Err(format!(
            "release {} has no {archive} with its signature",
            rel.version
        ));
    };
    log(&format!("Downloading version {}", rel.version));
    let data = download(url)?;
    let sig = String::from_utf8_lossy(&download(sig_url)?).into_owned();
    log("Checking the signature");
    let signed = sign::verify(&archive, &data, &sig)?;
    if signed != rel.version {
        return Err(format!(
            "the download is signed as version {signed}, not {}",
            rel.version
        ));
    }
    let cache = p.cache.join("downloads");
    let _ = std::fs::remove_dir_all(&cache);
    ctx(std::fs::create_dir_all(&cache), cache.display())?;
    ctx(std::fs::write(cache.join(&archive), &data), cache.display())?;
    ctx(
        std::fs::write(cache.join(format!("{archive}.minisig")), &sig),
        cache.display(),
    )?;
    unpack_checked(p, &data, &rel.version)
}

/// Unpacks a signed archive into its version folder and checks it against its manifest.
pub(crate) fn unpack_checked(p: &Paths, data: &[u8], version: &str) -> Result<Prepared> {
    ctx(
        std::fs::create_dir_all(p.versions()),
        p.versions().display(),
    )?;
    let tmp = p.versions().join(format!("{version}.partial"));
    let _ = std::fs::remove_dir_all(&tmp);
    let checked = crate::archive::unpack(data, version, &tmp)
        .and_then(|()| manifest::check_folder(&tmp))
        .and_then(|m| {
            if m.version == version {
                Ok(m)
            } else {
                Err(format!("the archive holds version {}", m.version))
            }
        });
    let m = match checked {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(e);
        }
    };
    let dir = layout::place_version(p, &tmp, version)?;
    Ok(Prepared { dir, manifest: m })
}

/// A downloaded copy the user ran, newer than the installed one: its folder becomes the new
/// version folder (`SPEC.md` §6.3: running a downloaded copy offers to update).
pub fn prepare_folder(p: &Paths, src: &Path, m: &Manifest) -> Result<Prepared> {
    let dir = layout::copy_version(p, src, m)?;
    Ok(Prepared {
        dir,
        manifest: m.clone(),
    })
}

/// How an update that got past the switch ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The new version runs: the GUI relaunches itself from `current`.
    Updated { from: String, to: String },
    /// The new service failed, and the old version runs again: `error` says why; `restored`
    /// names the before-update backup restored because the format version changed.
    RolledBack {
        error: String,
        restored: Option<String>,
    },
}

/// Removes a prepared version that won't be used.
fn discard(p: &Paths, new: &Prepared) {
    if layout::installed_version(p).as_deref() != Some(new.manifest.version.as_str()) {
        let _ = std::fs::remove_dir_all(&new.dir);
    }
}

/// The update itself (`SPEC.md` §6.3 Updates): the root step if the helper or the rule
/// changed (declined: the whole update is cancelled), the old service's before-update backup,
/// its clean stop, `current` switched, the unit, menu entry and icon rewritten, the new service
/// started and checked. An error means nothing was replaced.
pub fn apply(
    host: &dyn Host,
    p: &Paths,
    new: &Prepared,
    log: &mut dyn FnMut(&str),
) -> Result<Outcome> {
    let to = new.manifest.version.clone();
    let from = layout::installed_version(p).ok_or("the app isn't installed")?;
    if !is_newer(&to, &from) {
        return Err(format!("version {to} isn't newer than {from}"));
    }
    let old = manifest::check_folder(&p.version(&from))?;
    if setup::root_step_needed(&new.manifest) {
        log("The device access rule or the controller helper changed: asking for your password");
        match setup::root_step(host, &new.dir) {
            Root::Done => {}
            Root::Declined => {
                discard(p, new);
                return Err("the password prompt was cancelled, so nothing was updated".into());
            }
            Root::Failed(e) => {
                discard(p, new);
                return Err(format!(
                    "the system step failed, so nothing was updated: {e}"
                ));
            }
        }
    }
    // The old service writes the backup, so it's in the old format (`SPEC.md` §5.1 Backups).
    if host.service_version().is_err() {
        log("Starting the service for the backup");
        let _ = host.systemctl(&["reset-failed", names::UNIT]);
        host.systemctl(&["start", names::UNIT])?;
        wait_for_service(host, &from)
            .map_err(|e| format!("the backup before the update needs the service: {e}"))?;
    }
    log("Saving a backup of your configuration");
    let backup = host.backup_before_update(&to)?;
    log("Stopping the service");
    host.systemctl(&["stop", names::UNIT])?;
    layout::switch_current(p, &to)?;
    log(&format!("Starting version {to}"));
    let started = layout::write_integration(p, &new.dir)
        .and_then(|_| host.systemctl(&["daemon-reload"]))
        .and_then(|()| {
            let _ = host.systemctl(&["reset-failed", names::UNIT]);
            host.systemctl(&["start", names::UNIT])
        })
        .and_then(|()| wait_for_service(host, &to));
    if let Err(error) = started {
        log(&format!("Version {to} didn't start: going back to {from}"));
        let _ = host.systemctl(&["stop", names::UNIT]);
        layout::switch_current(p, &from)?;
        layout::write_integration(p, &p.version(&from))?;
        let _ = host.systemctl(&["daemon-reload"]);
        let _ = host.systemctl(&["reset-failed", names::UNIT]);
        host.systemctl(&["start", names::UNIT])?;
        wait_for_service(host, &from)?;
        // Files the new service migrated are unreadable to the old one (`SPEC.md` §6.3).
        let restored = if new.manifest.format_version == old.format_version {
            None
        } else {
            host.restore(&backup)?;
            Some(backup)
        };
        let _ = std::fs::remove_dir_all(&new.dir);
        return Ok(Outcome::RolledBack { error, restored });
    }
    // The previous version stays until the next update.
    layout::prune_versions(p, &[to.as_str(), from.as_str()]);
    Ok(Outcome::Updated { from, to })
}

/// What *Finish update* did (`SPEC.md` §6.3: the GUI and the service run different versions).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finished {
    /// This GUI is older than the installed version: it replaces itself with the installed one.
    Relaunch,
    /// The service now runs the installed version, which is this GUI's.
    Done,
}

/// *Finish update*: compares the GUI's and the service's versions with the installed one
/// (`current`, repaired first if incomplete). An older service is restarted; an older GUI
/// relaunches the installed one.
pub fn finish(host: &dyn Host, p: &Paths, gui_version: &str) -> Result<Finished> {
    let installed = layout::repair_current(p)?.ok_or("the app isn't installed")?;
    let dir = p.version(&installed);
    if layout::write_integration(p, &dir)? {
        host.systemctl(&["daemon-reload"])?;
    }
    if installed != gui_version {
        return Ok(Finished::Relaunch);
    }
    if host.service_version().ok().as_deref() != Some(installed.as_str()) {
        let _ = host.systemctl(&["reset-failed", names::UNIT]);
        host.systemctl(&["restart", names::UNIT])?;
        wait_for_service(host, &installed)?;
    }
    Ok(Finished::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::tests::fake_release;
    use crate::setup::tests::Fake;
    use std::io::{Read, Write};

    #[test]
    fn a_release_reads_its_tag_notes_and_assets() {
        let r = parse_release(
            r#"{"tag_name":"v0.5.0","body":"• Fixes.\n","assets":[
              {"name":"input-configurator-0.5.0.tar.gz","browser_download_url":"https://x/a"},
              {"name":"input-configurator-0.5.0.tar.gz.minisig","browser_download_url":"https://x/s"}]}"#,
        )
        .unwrap();
        assert_eq!(r.version, "0.5.0");
        assert_eq!(r.notes, "• Fixes.");
        assert_eq!(r.archive_url.as_deref(), Some("https://x/a"));
        assert_eq!(r.signature_url.as_deref(), Some("https://x/s"));
        assert!(parse_release(r#"{"tag_name":"nightly"}"#).is_err());
        assert!(parse_release("<html>").is_err());
    }

    /// One HTTP answer on a local socket, as the release mock gives (ADR 0012).
    fn serve_once(status: &str, body: &'static str) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let status = status.to_owned();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        });
        format!("http://127.0.0.1:{port}/repos/x/releases/latest")
    }

    #[test]
    fn the_check_reads_the_mock_and_names_a_missing_release() {
        let url = serve_once("200 OK", r#"{"tag_name":"v9.0.0","body":"Notes"}"#);
        assert_eq!(check_latest(&url).unwrap().version, "9.0.0");
        let url = serve_once("404 Not Found", r#"{"message":"Not Found"}"#);
        assert_eq!(
            check_latest(&url),
            Err("no release has been published yet".into())
        );
    }

    /// 0.5.0 installed and running, 0.6.0 prepared.
    fn installed(tmp: &Path) -> (Paths, Prepared) {
        let p = Paths::under(tmp);
        let m5 = fake_release(&tmp.join("dl5"), "0.5.0");
        let dir5 = layout::copy_version(&p, &tmp.join("dl5"), &m5).unwrap();
        layout::switch_current(&p, "0.5.0").unwrap();
        layout::write_integration(&p, &dir5).unwrap();
        let m6 = fake_release(&tmp.join("dl6"), "0.6.0");
        let new = prepare_folder(&p, &tmp.join("dl6"), &m6).unwrap();
        (p, new)
    }

    #[test]
    fn an_update_backs_up_switches_and_keeps_the_previous_version() {
        let tmp = tempfile::tempdir().unwrap();
        let (p, new) = installed(tmp.path());
        let host = Fake::new(&p);
        *host.service.borrow_mut() = Some("0.5.0".into());
        let out = apply(&host, &p, &new, &mut |_| {}).unwrap();
        assert_eq!(
            out,
            Outcome::Updated {
                from: "0.5.0".into(),
                to: "0.6.0".into()
            }
        );
        assert_eq!(layout::installed_version(&p).as_deref(), Some("0.6.0"));
        assert!(p.version("0.5.0").is_dir());
        let calls = host.calls();
        let at = |c: &str| calls.iter().position(|x| x == c).unwrap();
        assert!(
            at("backup 0.5.0 0.6.0") < at("systemctl stop input-configurator.service"),
            "{calls:?}"
        );
    }

    #[test]
    fn a_new_service_that_dies_is_rolled_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (p, new) = installed(tmp.path());
        let mut host = Fake::new(&p);
        host.broken = vec!["0.6.0".into()];
        *host.service.borrow_mut() = Some("0.5.0".into());
        let out = apply(&host, &p, &new, &mut |_| {}).unwrap();
        assert!(
            matches!(&out, Outcome::RolledBack { restored: None, .. }),
            "{out:?}"
        );
        assert_eq!(layout::installed_version(&p).as_deref(), Some("0.5.0"));
        assert_eq!(host.service_version().as_deref(), Ok("0.5.0"));
        assert!(!p.version("0.6.0").exists());
    }

    #[test]
    fn a_rollback_across_a_format_change_restores_the_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let (p, mut new) = installed(tmp.path());
        new.manifest.format_version = 2;
        let mut host = Fake::new(&p);
        host.broken = vec!["0.6.0".into()];
        *host.service.borrow_mut() = Some("0.5.0".into());
        let out = apply(&host, &p, &new, &mut |_| {}).unwrap();
        assert_eq!(
            out,
            Outcome::RolledBack {
                error: "the service didn't answer within 0 s: not running".into(),
                restored: Some("before-update-0.5.0-0.6.0-x.icx".into())
            }
        );
        assert!(
            host.calls()
                .contains(&"restore before-update-0.5.0-0.6.0-x.icx".into())
        );
    }

    #[test]
    fn a_declined_root_step_cancels_the_whole_update() {
        let tmp = tempfile::tempdir().unwrap();
        let (p, new) = installed(tmp.path());
        let host = Fake::new(&p);
        *host.service.borrow_mut() = Some("0.5.0".into());
        *host.root.borrow_mut() = Some(Root::Declined);
        // The fake release's helper never matches the system's: a root step is needed.
        let e = apply(&host, &p, &new, &mut |_| {}).unwrap_err();
        assert!(e.contains("nothing was updated"), "{e}");
        assert_eq!(layout::installed_version(&p).as_deref(), Some("0.5.0"));
        assert!(!host.calls().iter().any(|c| c.starts_with("backup")));
        assert!(!p.version("0.6.0").exists());
    }

    #[test]
    fn finish_restarts_an_older_service_and_relaunches_an_older_gui() {
        let tmp = tempfile::tempdir().unwrap();
        let (p, _) = installed(tmp.path());
        let host = Fake::new(&p);
        *host.service.borrow_mut() = Some("0.4.0".into());
        assert_eq!(finish(&host, &p, "0.5.0"), Ok(Finished::Done));
        assert_eq!(host.service_version().as_deref(), Ok("0.5.0"));
        assert_eq!(finish(&host, &p, "0.4.0"), Ok(Finished::Relaunch));
    }

    #[test]
    fn a_signed_archive_unpacks_into_its_version_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Paths::under(tmp.path());
        fake_release(&tmp.path().join("src"), "0.6.0");
        let data = crate::archive::pack(&tmp.path().join("src"), "0.6.0").unwrap();
        let prepared = unpack_checked(&p, &data, "0.6.0").unwrap();
        assert_eq!(prepared.dir, p.version("0.6.0"));
        assert!(unpack_checked(&p, &data, "0.7.0").is_err());
        assert!(!p.versions().join("0.7.0.partial").exists());
    }
}
