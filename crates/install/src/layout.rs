//! Where the app lives once installed (`SPEC.md` §6.3 First run): each version in
//! `~/.local/share/input-configurator/versions/<version>/`, a `current` symlink to one of them,
//! the user unit, the menu entry and its icon.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::manifest::{self, Manifest};
use crate::{Result, ctx, names};

/// The user unit's template, shared with the test VMs (`data/systemd/`).
const UNIT_TEMPLATE: &str = include_str!("../../../data/systemd/input-configurator.service");

/// Every folder the app writes to as the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// `~/.local/share/input-configurator`.
    pub data: PathBuf,
    /// `~/.local/share/applications`.
    pub applications: PathBuf,
    /// `~/.local/share/icons/hicolor/scalable/apps`.
    pub icons: PathBuf,
    /// `~/.config/systemd/user`.
    pub units: PathBuf,
    /// `~/.config/input-configurator`: the configuration.
    pub config: PathBuf,
    /// `~/.cache/input-configurator`: the download cache.
    pub cache: PathBuf,
    /// `~/.local/state/input-configurator`.
    pub state: PathBuf,
    /// `$XDG_RUNTIME_DIR/input-configurator`.
    pub runtime: Option<PathBuf>,
}

impl Paths {
    /// From `$HOME` and the XDG variables.
    pub fn from_env() -> Paths {
        let var = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = var("HOME").unwrap_or_else(|| PathBuf::from("/"));
        let data_home = var("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
        let config_home = var("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let cache_home = var("XDG_CACHE_HOME").unwrap_or_else(|| home.join(".cache"));
        let state_home = var("XDG_STATE_HOME").unwrap_or_else(|| home.join(".local/state"));
        Paths {
            data: data_home.join("input-configurator"),
            applications: data_home.join("applications"),
            icons: data_home.join("icons/hicolor/scalable/apps"),
            units: config_home.join("systemd/user"),
            config: config_home.join("input-configurator"),
            cache: cache_home.join("input-configurator"),
            state: state_home.join("input-configurator"),
            runtime: var("XDG_RUNTIME_DIR").map(|d| d.join("input-configurator")),
        }
    }

    /// Everything under one folder, as a home: for tests.
    pub fn under(home: &Path) -> Paths {
        Paths {
            data: home.join(".local/share/input-configurator"),
            applications: home.join(".local/share/applications"),
            icons: home.join(".local/share/icons/hicolor/scalable/apps"),
            units: home.join(".config/systemd/user"),
            config: home.join(".config/input-configurator"),
            cache: home.join(".cache/input-configurator"),
            state: home.join(".local/state/input-configurator"),
            runtime: Some(home.join("run/input-configurator")),
        }
    }

    pub fn versions(&self) -> PathBuf {
        self.data.join("versions")
    }
    pub fn version(&self, v: &str) -> PathBuf {
        self.versions().join(v)
    }
    pub fn current(&self) -> PathBuf {
        self.data.join("current")
    }
    pub fn unit_file(&self) -> PathBuf {
        self.units.join(names::UNIT)
    }
    pub fn desktop_file(&self) -> PathBuf {
        self.applications.join(names::DESKTOP)
    }
    pub fn icon_file(&self) -> PathBuf {
        self.icons.join(names::ICON)
    }
    /// The installed GUI, which the menu entry runs.
    pub fn installed_gui(&self) -> PathBuf {
        self.current().join(names::GUI)
    }
}

/// How this GUI was started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launch {
    /// From a version folder: the installed app.
    Installed,
    /// From an extracted release folder: a download, which installs itself or offers to update
    /// the installed copy (`SPEC.md` §6.3 First run).
    Downloaded { dir: PathBuf, manifest: Manifest },
    /// Neither: a development build, which neither installs nor updates.
    Dev,
}

/// Tells how the program at `exe` was started.
pub fn launch(p: &Paths, exe: &Path) -> Launch {
    let exe = exe.canonicalize().unwrap_or_else(|_| exe.to_path_buf());
    if let Ok(versions) = p.versions().canonicalize()
        && exe.starts_with(versions)
    {
        return Launch::Installed;
    }
    let Some(dir) = exe.parent() else {
        return Launch::Dev;
    };
    if !manifest::looks_complete(dir) {
        return Launch::Dev;
    }
    match manifest::check_folder(dir) {
        Ok(manifest) => Launch::Downloaded {
            dir: dir.to_path_buf(),
            manifest,
        },
        Err(_) => Launch::Dev,
    }
}

/// The version `current` points to, when its folder is complete.
pub fn installed_version(p: &Paths) -> Option<String> {
    let target = std::fs::read_link(p.current()).ok()?;
    let v = target.file_name()?.to_string_lossy().into_owned();
    manifest::looks_complete(&p.version(&v)).then_some(v)
}

/// The newest complete version folder.
pub fn newest_complete(p: &Paths) -> Option<String> {
    std::fs::read_dir(p.versions())
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|v| crate::is_version(v) && manifest::looks_complete(&p.version(v)))
        .reduce(|a, b| if crate::is_newer(&b, &a) { b } else { a })
}

/// A `current` that points to an incomplete folder goes to the newest complete version (`SPEC.md`
/// §6.3 Updates). Returns the version it now points to, if any.
pub fn repair_current(p: &Paths) -> Result<Option<String>> {
    if let Some(v) = installed_version(p) {
        return Ok(Some(v));
    }
    match newest_complete(p) {
        Some(v) => {
            switch_current(p, &v)?;
            Ok(Some(v))
        }
        None => Ok(None),
    }
}

/// Copies the release folder `src` into `versions/<version>/` (a `.partial` folder renamed at
/// the end), unless a complete copy that matches the manifest is already there. Returns it.
pub fn copy_version(p: &Paths, src: &Path, m: &Manifest) -> Result<PathBuf> {
    let dir = p.version(&m.version);
    if manifest::check_folder(&dir).is_ok_and(|have| have == *m) {
        return Ok(dir);
    }
    ctx(
        std::fs::create_dir_all(p.versions()),
        p.versions().display(),
    )?;
    let tmp = p.versions().join(format!("{}.partial", m.version));
    let _ = std::fs::remove_dir_all(&tmp);
    ctx(std::fs::create_dir(&tmp), tmp.display())?;
    for name in names::ALL.iter().chain([&names::MANIFEST]) {
        let data = ctx(std::fs::read(src.join(name)), src.join(name).display())?;
        crate::archive::write_file(&tmp.join(name), &data, names::PROGRAMS.contains(name))?;
    }
    if let Err(e) = manifest::check_folder(&tmp) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    place_version(p, &tmp, &m.version)
}

/// Moves a checked folder (`versions/<v>.partial`, or an unpacked download) to
/// `versions/<v>`, replacing an incomplete one.
pub(crate) fn place_version(p: &Paths, from: &Path, v: &str) -> Result<PathBuf> {
    let dir = p.version(v);
    if dir.exists() {
        // Never the folder `current` points to: that one is complete (checked by the caller).
        ctx(std::fs::remove_dir_all(&dir), dir.display())?;
    }
    ctx(std::fs::rename(from, &dir), dir.display())?;
    Ok(dir)
}

/// Points `current` at `versions/<v>` in one rename.
pub fn switch_current(p: &Paths, v: &str) -> Result {
    let tmp = p.data.join(".current.new");
    let _ = std::fs::remove_file(&tmp);
    ctx(
        std::os::unix::fs::symlink(Path::new("versions").join(v), &tmp),
        tmp.display(),
    )?;
    ctx(std::fs::rename(&tmp, p.current()), "switching `current`")
}

/// Writes `path` only if its content differs (a new file, then a rename). Returns whether it
/// changed.
pub(crate) fn write_if_changed(path: &Path, data: &[u8], mode: u32) -> Result<bool> {
    if std::fs::read(path).ok().as_deref() == Some(data) {
        return Ok(false);
    }
    let dir = path.parent().ok_or("no parent folder")?;
    ctx(std::fs::create_dir_all(dir), dir.display())?;
    let name = path.file_name().ok_or("no file name")?.to_string_lossy();
    let tmp = dir.join(format!(".{name}.new"));
    crate::archive::write_file(&tmp, data, false)?;
    ctx(
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode)),
        tmp.display(),
    )?;
    ctx(std::fs::rename(&tmp, path), path.display())?;
    Ok(true)
}

/// A path for a unit's `ExecStart=`: quoted when it holds spaces or quotes, `%` doubled.
fn unit_path(path: &Path) -> String {
    let s = path.to_string_lossy().replace('%', "%%");
    if s.chars()
        .any(|c| c.is_whitespace() || c == '"' || c == '\\' || c == '\'')
    {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        s
    }
}

/// A path for a menu entry's `Exec=` (the desktop entry spec's quoting).
fn desktop_path(path: &Path) -> String {
    let s = path.to_string_lossy().into_owned();
    let reserved = |c: char| c.is_whitespace() || "\"'\\><~|&;$*?#()`".contains(c);
    let s = if s.chars().any(reserved) {
        let inner: String = s
            .chars()
            .flat_map(|c| match c {
                '"' | '`' | '$' | '\\' => vec!['\\', c],
                c => vec![c],
            })
            .collect();
        format!("\"{inner}\"")
    } else {
        s
    };
    // `%` is a field code; a literal one is `%%`. The file format then escapes backslashes.
    s.replace('%', "%%").replace('\\', "\\\\")
}

/// The user unit, running the service that `current` points to.
pub fn unit_text(p: &Paths) -> String {
    UNIT_TEMPLATE.replace("@EXEC@", &unit_path(&p.current().join(names::SERVICE)))
}

/// The menu entry, running the GUI that `current` points to.
pub fn desktop_text(p: &Paths) -> String {
    format!(
        "[Desktop Entry]
Type=Application
Name=Input Configurator
GenericName=Button remapping
Comment=Remap keyboard, mouse and controller buttons
Exec={}
Icon=input-configurator
Terminal=false
Categories=Settings;HardwareSettings;
Keywords=keyboard;mouse;controller;gamepad;remap;macro;
StartupWMClass=input-configurator
",
        desktop_path(&p.installed_gui())
    )
}

/// Writes the unit, the menu entry and the icon from `version_dir`. Returns whether the unit
/// changed (then `systemctl --user daemon-reload` is needed).
pub fn write_integration(p: &Paths, version_dir: &Path) -> Result<bool> {
    let unit = write_if_changed(&p.unit_file(), unit_text(p).as_bytes(), 0o644)?;
    write_if_changed(&p.desktop_file(), desktop_text(p).as_bytes(), 0o644)?;
    let icon = ctx(
        std::fs::read(version_dir.join(names::ICON)),
        version_dir.join(names::ICON).display(),
    )?;
    write_if_changed(&p.icon_file(), &icon, 0o644)?;
    Ok(unit)
}

/// Deletes every version folder but `keep` (the previous version stays until the next update,
/// `SPEC.md` §6.3 Updates), and leftover `.partial` folders.
pub fn prune_versions(p: &Paths, keep: &[&str]) {
    let Ok(rd) = std::fs::read_dir(p.versions()) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !keep.contains(&name.as_str()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::tests::fake_release;

    #[test]
    fn a_copied_version_becomes_current_and_the_gui_knows_where_it_runs() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Paths::under(tmp.path());
        let dl = tmp.path().join("Downloads/input-configurator-0.5.0");
        let m = fake_release(&dl, "0.5.0");
        assert_eq!(
            launch(&p, &dl.join(names::GUI)),
            Launch::Downloaded {
                dir: dl.clone(),
                manifest: m.clone()
            }
        );
        assert_eq!(
            launch(&p, &tmp.path().join("target/release/x")),
            Launch::Dev
        );
        assert_eq!(installed_version(&p), None);

        let dir = copy_version(&p, &dl, &m).unwrap();
        switch_current(&p, "0.5.0").unwrap();
        assert_eq!(installed_version(&p).as_deref(), Some("0.5.0"));
        assert_eq!(launch(&p, &p.installed_gui()), Launch::Installed);
        assert!(write_integration(&p, &dir).unwrap());
        assert!(!write_integration(&p, &dir).unwrap(), "unchanged");
        let unit = std::fs::read_to_string(p.unit_file()).unwrap();
        assert!(unit.contains(&format!(
            "ExecStart={}",
            p.current().join(names::SERVICE).display()
        )));
        assert!(!unit.contains("@EXEC@"));
        assert!(p.icon_file().is_file());

        // An incomplete current falls back to the newest complete version.
        let m6 = fake_release(&tmp.path().join("dl6"), "0.6.0");
        copy_version(&p, &tmp.path().join("dl6"), &m6).unwrap();
        switch_current(&p, "0.7.0").unwrap();
        assert_eq!(installed_version(&p), None);
        assert_eq!(repair_current(&p).unwrap().as_deref(), Some("0.6.0"));
        prune_versions(&p, &["0.6.0"]);
        assert!(!p.version("0.5.0").exists());
    }

    #[test]
    fn paths_with_spaces_are_quoted() {
        assert_eq!(unit_path(Path::new("/home/a b/x")), "\"/home/a b/x\"");
        assert_eq!(unit_path(Path::new("/home/a%b/x")), "/home/a%%b/x");
        assert_eq!(desktop_path(Path::new("/home/ab/x")), "/home/ab/x");
        assert_eq!(desktop_path(Path::new("/home/a b/x")), "\"/home/a b/x\"");
        assert_eq!(
            desktop_path(Path::new("/home/a$b/x")),
            "\"/home/a\\\\$b/x\""
        );
    }
}
