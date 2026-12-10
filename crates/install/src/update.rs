//! The update check (SPEC §6.3 Updates): the latest release of the public releases repository
//! (ADR 0020), read from GitHub's releases API. Downloading, verifying and installing it come
//! with ROADMAP M5.

use std::time::Duration;

use serde::Deserialize;

/// The release URL, a build-time setting (ADR 0020): the API's "latest release" URL of the
/// public releases repository. A build without it has no update source.
pub const RELEASES_URL: Option<&str> = option_env!("IC_RELEASES_URL");

/// This app's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The newest published release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Without the tag's `v`: `0.5.0`.
    pub version: String,
    /// The release notes (`CHANGELOG.md`'s section for that version, ADR 0020).
    pub notes: String,
}

#[derive(Deserialize)]
struct Raw {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
}

/// Reads the latest release at `url` (GitHub's `…/releases/latest`, or the test mock).
pub fn check_latest(url: &str) -> Result<Release, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let mut reply = match agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header(
            "User-Agent",
            concat!("input-configurator/", env!("CARGO_PKG_VERSION")),
        )
        .call()
    {
        Ok(r) => r,
        Err(ureq::Error::StatusCode(404)) => {
            return Err("no release has been published yet".into());
        }
        Err(ureq::Error::StatusCode(code)) => {
            return Err(format!("the releases page answered with HTTP {code}"));
        }
        Err(e) => return Err(format!("can't reach the releases page: {e}")),
    };
    let body = reply
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("can't read the releases page: {e}"))?;
    parse_release(&body)
}

/// The fields the check needs from GitHub's release JSON.
pub fn parse_release(json: &str) -> Result<Release, String> {
    let raw: Raw =
        serde_json::from_str(json).map_err(|e| format!("unexpected release format: {e}"))?;
    let version = raw.tag_name.trim().trim_start_matches('v').to_owned();
    if parse_version(&version).is_none() {
        return Err(format!(
            "the latest release's tag isn't a version: {}",
            raw.tag_name
        ));
    }
    Ok(Release {
        version,
        notes: raw.body.unwrap_or_default().trim().to_owned(),
    })
}

/// `major.minor.patch`, with an optional `-pre` part, which comes before the release itself.
fn parse_version(v: &str) -> Option<([u64; 3], Option<&str>)> {
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (v, None),
    };
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let n = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some((n, pre))
}

/// Whether `latest` is newer than `current`. An unreadable version is never newer.
pub fn is_newer(latest: &str, current: &str) -> bool {
    let (Some((a, ap)), Some((b, bp))) = (parse_version(latest), parse_version(current)) else {
        return false;
    };
    match a.cmp(&b) {
        std::cmp::Ordering::Equal => match (ap, bp) {
            (None, Some(_)) => true,
            (Some(x), Some(y)) => x > y,
            _ => false,
        },
        o => o.is_gt(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn versions_compare_numerically_and_a_pre_release_comes_first() {
        assert!(is_newer("0.10.0", "0.9.3"));
        assert!(is_newer("1.0.0", "1.0.0-rc2"));
        assert!(is_newer("1.0.0-rc2", "1.0.0-rc1"));
        assert!(!is_newer("0.4.0", "0.4.0"));
        assert!(!is_newer("0.3.9", "0.4.0"));
        assert!(!is_newer("1.0.0-rc1", "1.0.0"));
        assert!(!is_newer("latest", "0.1.0"));
        assert!(!is_newer("1.2", "0.1.0"));
    }

    #[test]
    fn a_release_reads_its_tag_and_notes() {
        let r = parse_release(r#"{"tag_name":"v0.5.0","body":"• Fixes.\n","assets":[]}"#);
        assert_eq!(
            r,
            Ok(Release {
                version: "0.5.0".into(),
                notes: "• Fixes.".into()
            })
        );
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
}
