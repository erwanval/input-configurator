//! `manifest.toml`, in every release folder (ADR 0020): the release's version, the helper's
//! protocol, the configuration format version, and the SHA-256 of every other file. The archive's
//! signature covers it; a folder is complete only when every file matches it.

use std::path::Path;

use sha2::{Digest, Sha256};

use crate::{Result, ctx, names};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub version: String,
    /// The helper protocol the service speaks (`ic-helper-proto`).
    pub helper_protocol: u32,
    /// The configuration format version (ADR 0015): a rollback restores the before-update
    /// backup only when it differs (`SPEC.md` §6.3 Updates).
    pub format_version: u32,
    /// File name and SHA-256 (hex), in [`names::ALL`] order.
    pub files: Vec<(String, String)>,
}

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Manifest {
    /// The manifest of the files in `dir` (`cargo xtask release`).
    pub fn of_folder(
        dir: &Path,
        version: &str,
        helper_protocol: u32,
        format_version: u32,
    ) -> Result<Manifest> {
        let mut files = Vec::new();
        for name in names::ALL {
            let data = ctx(std::fs::read(dir.join(name)), name)?;
            files.push(((*name).to_owned(), sha256_hex(&data)));
        }
        Ok(Manifest {
            version: version.to_owned(),
            helper_protocol,
            format_version,
            files,
        })
    }

    pub fn to_text(&self) -> String {
        let mut s = format!(
            "# Input Configurator release (ADR 0020).\nversion = \"{}\"\nhelper-protocol = {}\nformat-version = {}\n\n[sha256]\n",
            self.version, self.helper_protocol, self.format_version
        );
        for (name, sum) in &self.files {
            s.push_str(&format!("\"{name}\" = \"{sum}\"\n"));
        }
        s
    }

    pub fn parse(text: &str) -> Result<Manifest> {
        let doc: toml_edit::DocumentMut = ctx(text.parse(), "the release manifest can't be read")?;
        let bad = |what: &str| format!("the release manifest has no valid `{what}`");
        let version = doc
            .get("version")
            .and_then(|v| v.as_str())
            .filter(|v| crate::is_version(v))
            .ok_or_else(|| bad("version"))?
            .to_owned();
        let int = |key: &str| {
            doc.get(key)
                .and_then(|v| v.as_integer())
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| bad(key))
        };
        let helper_protocol = int("helper-protocol")?;
        let format_version = int("format-version")?;
        let table = doc
            .get("sha256")
            .and_then(|t| t.as_table())
            .ok_or_else(|| bad("sha256"))?;
        let mut files = Vec::new();
        for name in names::ALL {
            let sum = table
                .get(name)
                .and_then(|v| v.as_str())
                .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or_else(|| bad(&format!("sha256.{name}")))?;
            files.push(((*name).to_owned(), sum.to_ascii_lowercase()));
        }
        Ok(Manifest {
            version,
            helper_protocol,
            format_version,
            files,
        })
    }

    /// The checksum of one file.
    pub fn sum(&self, name: &str) -> Option<&str> {
        self.files
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, s)| s.as_str())
    }
}

/// Reads `dir`'s manifest and checks every file against it.
pub fn check_folder(dir: &Path) -> Result<Manifest> {
    let text = ctx(
        std::fs::read_to_string(dir.join(names::MANIFEST)),
        dir.join(names::MANIFEST).display(),
    )?;
    let m = Manifest::parse(&text)?;
    for (name, sum) in &m.files {
        let path = dir.join(name);
        let data = ctx(std::fs::read(&path), path.display())?;
        if sha256_hex(&data) != *sum {
            return Err(format!(
                "{} doesn't match the release manifest",
                path.display()
            ));
        }
    }
    Ok(m)
}

/// Whether `dir` holds a complete release (cheap: only the manifest and the files' presence;
/// [`check_folder`] reads them all).
pub fn looks_complete(dir: &Path) -> bool {
    dir.join(names::MANIFEST).is_file() && names::ALL.iter().all(|n| dir.join(n).is_file())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A release folder with made-up files: (folder, manifest).
    pub fn fake_release(dir: &Path, version: &str) -> Manifest {
        std::fs::create_dir_all(dir).unwrap();
        for name in names::ALL {
            std::fs::write(dir.join(name), format!("{name} {version}\n")).unwrap();
        }
        let m = Manifest::of_folder(dir, version, 1, 1).unwrap();
        std::fs::write(dir.join(names::MANIFEST), m.to_text()).unwrap();
        m
    }

    #[test]
    fn a_manifest_round_trips_and_checks_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let m = fake_release(tmp.path(), "0.5.0");
        assert_eq!(Manifest::parse(&m.to_text()), Ok(m.clone()));
        assert_eq!(check_folder(tmp.path()), Ok(m));
        assert!(looks_complete(tmp.path()));
        std::fs::write(tmp.path().join(names::RULE), "changed").unwrap();
        assert!(
            check_folder(tmp.path())
                .unwrap_err()
                .contains("doesn't match")
        );
        std::fs::remove_file(tmp.path().join(names::ICON)).unwrap();
        assert!(!looks_complete(tmp.path()));
        assert!(Manifest::parse("version = \"x\"").is_err());
    }
}
