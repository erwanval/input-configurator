//! The hide rules in `/run/udev/rules.d/` (`SPEC.md` §5.2 Ghost controller, ADR 0021), written
//! whole each time from the types the helper read itself.
//!
//! `72-…` comes after every rule that adds `uaccess` and before `73-seat-late.rules` applies it;
//! `99-zz-…` removes `uaccess` again after later rules (e.g. InputPlumber's `90-`), so logind
//! doesn't grant access back on a session switch (`spikes/README.md`, Root helper spike).

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use ic_helper_proto::PadType;

pub const DIR: &str = "/run/udev/rules.d";
const EARLY: &str = "72-input-configurator-hide.rules";
const LATE: &str = "99-zz-input-configurator-hide.rules";
/// What every rule file of the helper has in its name.
const MARK: &str = "input-configurator-hide";

const HEADER: &str = "# Input Configurator's controller helper (ADR 0001, 0021): controllers hidden while \
they have virtual pads.\n# Written by the helper and removed when they are restored. Don't edit.\n";

/// The two files' contents for these types (`simulated`: test builds also match simulated pads).
pub fn texts(types: &BTreeSet<PadType>, simulated: bool) -> (String, String) {
    let (mut early, mut late) = (HEADER.to_owned(), HEADER.to_owned());
    let hide = r#"TAG-="uaccess", MODE:="0000", GROUP:="root", OWNER:="root""#;
    for t in types {
        let (vid, pid) = (format!("{:04x}", t.vid), format!("{:04x}", t.pid));
        // The input device's own ids, never the USB device's (behind the xone adapter, the
        // adapter's): `id/` files exist on input devices only.
        let input = format!(
            r#"ACTION=="add|change", SUBSYSTEM=="input", KERNEL=="event*|js*", ENV{{ID_INPUT_JOYSTICK}}=="1", ATTRS{{id/vendor}}=="{vid}", ATTRS{{id/product}}=="{pid}""#
        );
        let mut matches = vec![format!(r#"{input}, DEVPATH!="/devices/virtual/*""#)];
        if simulated {
            matches.push(format!(r#"{input}, ATTRS{{phys}}=="ic-sim/*""#));
        }
        // The HID device's own ids, from its name (`0003:045E:02EA.0001`).
        matches.push(format!(
            r#"ACTION=="add|change", SUBSYSTEM=="hidraw", DEVPATH!="/devices/virtual/*", KERNELS=="*:{}:{}.*""#,
            vid.to_ascii_uppercase(),
            pid.to_ascii_uppercase()
        ));
        for m in matches {
            early.push_str(&format!("{m}, {hide}\n"));
            late.push_str(&format!("{m}, TAG-=\"uaccess\"\n"));
        }
    }
    (early, late)
}

/// Writes both files for these types (a temporary file, then a rename), or removes them when
/// there are none.
pub fn write(types: &BTreeSet<PadType>) -> Result<(), String> {
    if types.is_empty() {
        return remove_all();
    }
    let dir = Path::new(DIR);
    fs::create_dir_all(dir).map_err(|e| format!("{DIR}: {e}"))?;
    let (early, late) = texts(types, crate::sysfs::SIMULATED);
    for (name, text) in [(EARLY, early), (LATE, late)] {
        let path = dir.join(name);
        let tmp = dir.join(format!(".{name}.tmp"));
        let _ = fs::remove_file(&tmp);
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(&tmp)
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        f.write_all(text.as_bytes())
            .and_then(|()| f.sync_all())
            .and_then(|()| fs::rename(&tmp, &path))
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// The types in the rule files left by an earlier run (a crash or a stop), read before
/// [`remove_all`] so that only their nodes are announced again.
pub fn leftover_types() -> BTreeSet<PadType> {
    let text = fs::read_to_string(Path::new(DIR).join(EARLY)).unwrap_or_default();
    text.lines().filter_map(rule_type).collect()
}

/// The type a rule line of [`texts`] matches.
fn rule_type(line: &str) -> Option<PadType> {
    let after = |key: &str| line.split_once(key).and_then(|(_, rest)| rest.get(..4));
    PadType::parse(
        after(r#"ATTRS{id/vendor}==""#)?,
        after(r#"ATTRS{id/product}==""#)?,
    )
    .ok()
}

/// Removes every rule file of the helper's.
pub fn remove_all() -> Result<(), String> {
    let Ok(dir) = fs::read_dir(DIR) else {
        return Ok(());
    };
    for entry in dir.flatten() {
        if entry.file_name().to_string_lossy().contains(MARK) {
            fs::remove_file(entry.path())
                .map_err(|e| format!("{}: {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_texts() {
        let types = BTreeSet::from([PadType {
            vid: 0x045e,
            pid: 0x02ea,
        }]);
        let (early, late) = texts(&types, false);
        let lines: Vec<&str> = early.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(
            lines,
            [
                r#"ACTION=="add|change", SUBSYSTEM=="input", KERNEL=="event*|js*", ENV{ID_INPUT_JOYSTICK}=="1", ATTRS{id/vendor}=="045e", ATTRS{id/product}=="02ea", DEVPATH!="/devices/virtual/*", TAG-="uaccess", MODE:="0000", GROUP:="root", OWNER:="root""#,
                r#"ACTION=="add|change", SUBSYSTEM=="hidraw", DEVPATH!="/devices/virtual/*", KERNELS=="*:045E:02EA.*", TAG-="uaccess", MODE:="0000", GROUP:="root", OWNER:="root""#,
            ]
        );
        let lines: Vec<&str> = late.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|l| l.ends_with(r#", TAG-="uaccess""#)));
        assert!(!late.contains("MODE"));

        // Test builds also match simulated pads, never other virtual devices.
        let (early, _) = texts(&types, true);
        assert!(
            early.contains(r#"ATTRS{id/product}=="02ea", ATTRS{phys}=="ic-sim/*", TAG-="uaccess""#)
        );
        assert_eq!(early.lines().filter(|l| !l.starts_with('#')).count(), 3);
    }

    #[test]
    fn leftover_types_are_read_back() {
        let types = BTreeSet::from([
            PadType {
                vid: 0x045e,
                pid: 0x02ea,
            },
            PadType {
                vid: 0x054c,
                pid: 0x0ce6,
            },
        ]);
        let (early, _) = texts(&types, true);
        let read: BTreeSet<PadType> = early.lines().filter_map(rule_type).collect();
        assert_eq!(read, types);
        assert_eq!(
            rule_type(r#"ATTRS{id/vendor}=="045E", ATTRS{id/product}=="02ea""#),
            None
        );
    }

    #[test]
    fn no_types_no_rules() {
        let (early, late) = texts(&BTreeSet::new(), false);
        assert!(early.lines().all(|l| l.starts_with('#')));
        assert!(late.lines().all(|l| l.starts_with('#')));
    }
}
