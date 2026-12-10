//! The release archive (`SPEC.md` §2, §6.3): a `.tar.gz` holding one folder,
//! `input-configurator-<version>/`, with the release's files and nothing else.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::{Result, ctx, names};

/// The largest file an archive may hold (the GUI is about 20 MB).
const MAX_FILE: u64 = 200 * 1024 * 1024;

/// Packs the release folder `dir` (`cargo xtask release`): every file of [`names::ALL`] and
/// the manifest, with fixed times and owners, so the same files give the same archive.
pub fn pack(dir: &Path, version: &str) -> Result<Vec<u8>> {
    let folder = names::folder(version);
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    let mut tar = tar::Builder::new(gz);
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(tar::EntryType::Directory);
    h.set_mode(0o755);
    h.set_size(0);
    h.set_mtime(0);
    h.set_cksum();
    ctx(
        tar.append_data(&mut h, format!("{folder}/"), &[][..]),
        "tar",
    )?;
    for name in names::ALL.iter().chain([&names::MANIFEST]) {
        let data = ctx(std::fs::read(dir.join(name)), name)?;
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(if names::PROGRAMS.contains(name) {
            0o755
        } else {
            0o644
        });
        h.set_mtime(0);
        h.set_cksum();
        ctx(
            tar.append_data(&mut h, format!("{folder}/{name}"), data.as_slice()),
            "tar",
        )?;
    }
    let gz = ctx(tar.into_inner(), "tar")?;
    ctx(gz.finish(), "gzip")
}

/// Unpacks an archive of release `version` into `dest` (created, must not exist): only the
/// release's own files, regular files only, nothing outside the one folder.
pub fn unpack(data: &[u8], version: &str, dest: &Path) -> Result {
    let folder = names::folder(version);
    ctx(std::fs::create_dir(dest), dest.display())?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(data));
    let mut seen = Vec::new();
    for entry in ctx(tar.entries(), "the archive")? {
        let mut entry = ctx(entry, "the archive")?;
        let path = ctx(entry.path(), "the archive")?.into_owned();
        let path = path.to_string_lossy().into_owned();
        let kind = entry.header().entry_type();
        if path.trim_end_matches('/') == folder && kind.is_dir() {
            continue;
        }
        let name = path
            .strip_prefix(&format!("{folder}/"))
            .filter(|n| names::ALL.contains(n) || *n == names::MANIFEST)
            .ok_or_else(|| format!("the archive holds an unexpected entry: {path}"))?
            .to_owned();
        if !kind.is_file() || seen.contains(&name) {
            return Err(format!("the archive holds an unexpected entry: {path}"));
        }
        if entry.header().size().unwrap_or(u64::MAX) > MAX_FILE {
            return Err(format!("{path} is too large"));
        }
        let mut bytes = Vec::new();
        ctx(entry.read_to_end(&mut bytes), &path)?;
        write_file(
            &dest.join(&name),
            &bytes,
            names::PROGRAMS.contains(&name.as_str()),
        )?;
        seen.push(name);
    }
    Ok(())
}

/// Writes a file and syncs it, executable or not.
pub(crate) fn write_file(path: &Path, data: &[u8], program: bool) -> Result {
    let mut f = ctx(std::fs::File::create(path), path.display())?;
    ctx(f.write_all(data), path.display())?;
    let mode = if program { 0o755 } else { 0o644 };
    ctx(
        f.set_permissions(std::fs::Permissions::from_mode(mode)),
        path.display(),
    )?;
    ctx(f.sync_all(), path.display())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{check_folder, tests::fake_release};

    #[test]
    fn an_archive_round_trips_into_a_complete_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let m = fake_release(&tmp.path().join("src"), "0.5.0");
        let data = pack(&tmp.path().join("src"), "0.5.0").unwrap();
        // The same files give the same archive.
        assert_eq!(pack(&tmp.path().join("src"), "0.5.0").unwrap(), data);
        let out = tmp.path().join("out");
        unpack(&data, "0.5.0", &out).unwrap();
        assert_eq!(check_folder(&out), Ok(m));
        let mode = std::fs::metadata(out.join(names::SERVICE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
        // Another release's folder name is refused.
        assert!(unpack(&data, "0.6.0", &tmp.path().join("out2")).is_err());
    }

    #[test]
    fn entries_outside_the_folder_are_refused() {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        let mut h = tar::Header::new_gnu();
        h.set_size(1);
        h.set_mode(0o644);
        h.set_cksum();
        tar.append_data(&mut h, "input-configurator-0.5.0/evil", &b"x"[..])
            .unwrap();
        let data = tar.into_inner().unwrap().finish().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        assert!(
            unpack(&data, "0.5.0", &tmp.path().join("o"))
                .unwrap_err()
                .contains("unexpected entry")
        );
    }
}
