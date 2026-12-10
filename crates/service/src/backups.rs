//! Backups, and what an import and a restore write (`SPEC.md` §5.1 Import, Backups; ADR 0015,
//! Export and backups).
//!
//! A full backup holds every profile, preset, macro and slot's device settings the store can
//! read, the files it can't read (unchanged), the definition of every type they use, the active
//! profile and the profile order; a before-update backup also holds `settings.toml`. Backups go
//! to `backups/` in the configuration folder (not watched), named by their kind and time, and
//! each kind keeps its last 10.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use ic_ipc::{BackupInfo, Change};
use ic_model::icx::{self, Full, Icx, Kind, Stamp, TypeDef};
use ic_model::ids::{ItemPath, PathKind, classify};
use ic_model::settings::Settings;

use crate::config_files::{Store, write_config};

/// The folder where backups go.
pub fn dir(config_dir: &Path) -> PathBuf {
    config_dir.join("backups")
}

/// Now, in UTC (`SPEC.md` §5.1 Import: backup and export times are UTC).
pub fn now() -> Stamp {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    icx::stamp(i64::try_from(secs).unwrap_or(0), 0)
}

/// A full backup of the configuration as the store has it. `active`: the active profile.
/// `with_settings`: a before-update backup, which carries `settings.toml` too.
pub fn full(
    store: &Store,
    kind: Kind,
    created_by: Option<&str>,
    active: Option<&str>,
    with_settings: bool,
    stamp: &Stamp,
) -> Icx {
    let mut x = Icx::new(kind, &stamp.rfc3339, env!("CARGO_PKG_VERSION"));
    x.created_by = created_by.map(str::to_owned);
    let config = store.config();
    x.full = Some(Full {
        active_profile: active.map(str::to_owned),
        profile_order: config.settings.profile_order.clone(),
        profile_sort: config.settings.profile_sort,
    });
    let mut types = BTreeSet::new();
    for (rel, text, usable) in store.files() {
        let item = match classify(&rel) {
            PathKind::Item(i) => i,
            _ => continue,
        };
        match &item {
            ItemPath::Type { .. } => continue,
            ItemPath::Settings if !with_settings => continue,
            ItemPath::Preset { type_id, .. } => {
                types.insert(type_id.clone());
            }
            ItemPath::DeviceSettings(s) => {
                types.insert(s.type_id.clone());
            }
            _ => {}
        }
        if !usable {
            // Unchanged, bytes as they are on disk (`SPEC.md` §5.1 Backups).
            if let Ok(bytes) = fs::read(store.dir().join(&rel)) {
                x.unreadable.insert(rel, bytes);
            }
            continue;
        }
        match item {
            ItemPath::Settings => x.settings = Some(text),
            _ => {
                x.items.insert(rel, text);
            }
        }
    }
    for p in config.profiles.values() {
        types.extend(p.entries.keys().map(|s| s.type_id.clone()));
    }
    for t in types {
        if let Some((text, svg)) = ic_definitions::shipped_source(&t) {
            x.types.insert(
                t,
                TypeDef {
                    text: text.to_owned(),
                    drawing: svg.map(str::to_owned),
                },
            );
        } else if let Some(text) = store.text(&ItemPath::Type { type_id: t.clone() }.path())
            && store.type_file(&t).is_some_and(|f| !f.broken)
        {
            x.types.insert(
                t,
                TypeDef {
                    text,
                    drawing: None,
                },
            );
        }
    }
    x
}

/// Saves a backup in `dir` under its kind's name, never over another file, then deletes the
/// oldest of its kind beyond 10. Returns its file name.
pub fn save(
    dir: &Path,
    x: &Icx,
    versions: Option<(&str, &str)>,
    stamp: &Stamp,
) -> Result<String, String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = icx::backup_name(x.kind, stamp, versions, |n| dir.join(n).exists());
    write_config(&dir.join(&name), &x.to_text())?;
    prune(dir);
    Ok(name)
}

/// Deletes the app's own backups beyond the last 10 of each kind; other files stay.
pub fn prune(dir: &Path) {
    let names: Vec<String> = fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    for old in icx::prune(&names) {
        if let Err(e) = fs::remove_file(dir.join(&old)) {
            tracing::warn!("couldn't delete the old backup {old}: {e}");
        }
    }
}

/// The `.icx` files in `dir`, newest first.
pub fn list(dir: &Path) -> Vec<BackupInfo> {
    let mut out: Vec<(std::time::SystemTime, BackupInfo)> = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    for e in entries.flatten() {
        let Ok(file) = e.file_name().into_string() else {
            continue;
        };
        if !file.ends_with(".icx") || file.starts_with('.') {
            continue;
        }
        let path = e.path();
        let modified = e
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        let mut info = BackupInfo {
            file: file.clone(),
            path: path.to_string_lossy().into_owned(),
            kind: String::new(),
            created: String::new(),
            app_version: String::new(),
            created_by: None,
            full: false,
            problem: None,
        };
        match fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| Icx::parse(&t).map_err(|e| e.to_string()))
        {
            Ok(x) => {
                info.kind = x.kind.as_str().to_owned();
                info.created = x.created.clone();
                info.app_version = x.app_version.clone();
                info.full = x.is_full();
                info.created_by = x.created_by.clone();
            }
            Err(e) => info.problem = Some(e),
        }
        out.push((modified, info));
    }
    out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.file.cmp(&a.1.file)));
    out.into_iter().map(|(_, i)| i).collect()
}

/// What a restore writes: the changes that leave exactly the backup's items in the
/// configuration folder, and the unreadable files that aren't text, written as bytes.
#[derive(Debug, Default)]
pub struct Restore {
    pub changes: Vec<Change>,
    pub raw: Vec<(String, Vec<u8>)>,
}

/// The restore of `x` over what the store has (`SPEC.md` §5.1 Backups): every profile, preset,
/// macro and device-settings file not in the backup goes, the backup's are written (its
/// unreadable files unchanged), type files the backup brings are written where there is none,
/// and the profile order (or, from a before-update backup, all of `settings.toml`) comes back.
pub fn restore_plan(store: &Store, x: &Icx) -> Restore {
    let mut wanted: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut out = Restore::default();
    for (rel, text) in &x.items {
        wanted.insert(rel.clone(), Some(text.clone()));
    }
    for (rel, bytes) in &x.unreadable {
        match classify(rel) {
            PathKind::Item(ItemPath::Type { .. }) | PathKind::Item(ItemPath::Settings) => {}
            PathKind::Item(_) => match String::from_utf8(bytes.clone()) {
                Ok(text) => {
                    wanted.insert(rel.clone(), Some(text));
                }
                Err(_) => {
                    wanted.insert(rel.clone(), None);
                    out.raw.push((rel.clone(), bytes.clone()));
                }
            },
            _ => {}
        }
    }
    let current: BTreeMap<String, String> = store
        .files()
        .into_iter()
        .map(|(rel, text, _)| (rel, text))
        .collect();
    let base = |rel: &str| current.get(rel).map(|t| ic_ipc::version(t));
    for rel in current.keys() {
        let in_scope = matches!(
            classify(rel),
            PathKind::Item(
                ItemPath::Profile { .. }
                    | ItemPath::Preset { .. }
                    | ItemPath::Macro { .. }
                    | ItemPath::DeviceSettings(_)
            )
        );
        if in_scope && !wanted.contains_key(rel) {
            out.changes.push(Change {
                path: rel.clone(),
                base: base(rel),
                text: None,
            });
        }
    }
    for (rel, text) in wanted {
        match text {
            Some(t) if current.get(&rel) != Some(&t) => out.changes.push(Change {
                base: base(&rel),
                path: rel,
                text: Some(t),
            }),
            Some(_) => {}
            // Bytes: the old file is removed first so the raw write lands on a free name.
            None => {
                if current.contains_key(&rel) {
                    out.changes.push(Change {
                        base: base(&rel),
                        path: rel,
                        text: None,
                    });
                }
            }
        }
    }
    for (type_id, def) in &x.types {
        let rel = ItemPath::Type {
            type_id: type_id.clone(),
        }
        .path();
        let shipped = ic_definitions::shipped().iter().any(|d| d.id == *type_id);
        if !shipped
            && !current.contains_key(&rel)
            && ic_definitions::Definition::parse(type_id, &def.text).is_ok()
        {
            out.changes.push(Change {
                path: rel,
                base: None,
                text: Some(def.text.clone()),
            });
        }
    }
    let settings_rel = ItemPath::Settings.path();
    let settings_now = current.get(&settings_rel);
    let new_settings = match (&x.settings, &x.full) {
        (Some(text), _) => Some(text.clone()),
        (None, Some(full)) => match settings_now {
            Some(text) => Settings::parse(text).ok().map(|p| {
                let mut s = p.item;
                s.profile_order = full.profile_order.clone();
                s.profile_sort = full.profile_sort;
                s.to_toml(Some(text))
            }),
            None => {
                let s = Settings {
                    profile_order: full.profile_order.clone(),
                    profile_sort: full.profile_sort,
                    ..Settings::default()
                };
                (s != Settings::default()).then(|| s.to_toml(None))
            }
        },
        (None, None) => None,
    };
    if let Some(t) = new_settings
        && settings_now != Some(&t)
    {
        out.changes.push(Change {
            path: settings_rel.clone(),
            base: base(&settings_rel),
            text: Some(t),
        });
    }
    out
}

/// Writes an unreadable file's bytes back as they were.
pub fn write_raw(config_dir: &Path, rel: &str, bytes: &[u8]) -> Result<(), String> {
    let path = config_dir.join(rel);
    if let Some(d) = path.parent() {
        fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tmp = crate::paths::temp_path(&path);
    fs::write(&tmp, bytes)
        .and_then(|()| fs::rename(&tmp, &path))
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("{}: {e}", path.display())
        })
}

/// The restore marker (`SPEC.md` §6.5 Safe writes): it names the backup being restored, and a
/// restore that finds it at start runs again.
pub fn marker(state_dir: &Path) -> PathBuf {
    state_dir.join("restore-in-progress")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ic-backups-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(dir: &Path, rel: &str, text: &[u8]) {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    const NAGA: &str = "razer-naga-trinity";

    #[test]
    fn full_backup_then_restore_round_trips() {
        let dir = scratch("round");
        put(
            &dir,
            "profiles/a.toml",
            b"version = 1\nname = \"A\"\n\n[entries]\n\"razer-naga-trinity/1\" = \"p\"\n",
        );
        put(
            &dir,
            &format!("presets/{NAGA}/p.toml"),
            b"version = 1\nname = \"P\"\n",
        );
        put(&dir, "macros/m.toml", b"version = 1\nname = \"M\"\n");
        put(&dir, "macros/bad.toml", b"name = [");
        put(&dir, "macros/bin.toml", &[0xff, 0xfe]);
        put(
            &dir,
            "settings.toml",
            b"version = 1\nprofile-order = [\"a\"]\ntray-icon = false\n",
        );
        let mut store = Store::new(dir.clone());
        store.scan();
        let stamp = icx::stamp(1_796_242_442, 3600);
        let x = full(
            &store,
            Kind::BeforeRestore,
            Some("x"),
            Some("a"),
            false,
            &stamp,
        );
        assert_eq!(x.full.as_ref().unwrap().profile_order, ["a"]);
        assert_eq!(x.items.len(), 3);
        assert!(x.unreadable.contains_key("macros/bad.toml"));
        assert_eq!(x.unreadable["macros/bin.toml"], [0xff, 0xfe]);
        assert!(x.settings.is_none());
        assert!(x.types.contains_key(NAGA));
        let text = x.to_text();
        let back = Icx::parse(&text).unwrap();

        // Change everything, then restore.
        put(&dir, "profiles/b.toml", b"version = 1\nname = \"B\"\n");
        fs::remove_file(dir.join("macros/m.toml")).unwrap();
        fs::remove_file(dir.join("macros/bad.toml")).unwrap();
        fs::remove_file(dir.join("macros/bin.toml")).unwrap();
        put(
            &dir,
            "settings.toml",
            b"version = 1\nprofile-order = [\"b\", \"a\"]\ntray-icon = false\n",
        );
        store.scan();
        let plan = restore_plan(&store, &back);
        store.apply(&plan.changes, false).unwrap();
        for (rel, bytes) in &plan.raw {
            write_raw(store.dir(), rel, bytes).unwrap();
        }
        assert!(!dir.join("profiles/b.toml").exists());
        assert_eq!(
            fs::read_to_string(dir.join("macros/bad.toml")).unwrap(),
            "name = ["
        );
        assert_eq!(fs::read(dir.join("macros/bin.toml")).unwrap(), [0xff, 0xfe]);
        let m = fs::read_to_string(dir.join("macros/m.toml")).unwrap();
        assert!(ic_model::macros::Macro::parse(&m).is_ok());
        let s = fs::read_to_string(dir.join("settings.toml")).unwrap();
        // The order comes back; other settings stay.
        assert!(s.contains("profile-order = [\"a\"]"), "{s}");
        assert!(s.contains("tray-icon = false"), "{s}");
        // Nothing left to do.
        store.scan();
        let again = restore_plan(&store, &back);
        assert!(
            again.changes.iter().all(|c| c.path == "macros/bin.toml"),
            "{:?}",
            again.changes
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_never_overwrites_and_prunes_its_kind() {
        let dir = scratch("save");
        let b = dir.join("backups");
        fs::create_dir_all(&b).unwrap();
        for d in 1..=10 {
            fs::write(
                b.join(format!("before-import-2026-01-{d:02}-000000.icx")),
                "x",
            )
            .unwrap();
        }
        fs::write(b.join("before-restore-2020-01-01-000000.icx"), "x").unwrap();
        fs::write(b.join("friends.icx"), "x").unwrap();
        let stamp = icx::stamp(1_796_242_442, 0);
        let x = Icx::new(Kind::BeforeImport, &stamp.rfc3339, "0.1.0");
        let a = save(&b, &x, None, &stamp).unwrap();
        let c = save(&b, &x, None, &stamp).unwrap();
        assert_eq!(a, "before-import-2026-12-02-201402.icx");
        assert_eq!(c, "before-import-2026-12-02-201402-2.icx");
        assert!(!b.join("before-import-2026-01-01-000000.icx").exists());
        assert!(!b.join("before-import-2026-01-02-000000.icx").exists());
        assert!(b.join("before-import-2026-01-03-000000.icx").exists());
        assert!(b.join("before-restore-2020-01-01-000000.icx").exists());
        assert!(b.join("friends.icx").exists());
        let listed = list(&b);
        let ours = listed.iter().find(|i| i.file == a).unwrap();
        assert_eq!(ours.kind, "before-import");
        assert!(
            listed
                .iter()
                .find(|i| i.file == "friends.icx")
                .unwrap()
                .problem
                .is_some()
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
