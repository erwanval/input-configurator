//! Who may hide: a user with an active local session, from logind's session files, which is what
//! systemd's own `sd-login` reads (ADR 0021; no D-Bus library in the helper, ADR 0013).

use std::fs;

pub const DIR: &str = "/run/systemd/sessions";

/// Whether `uid` has an active local session on a seat.
pub fn active_local(uid: u32) -> bool {
    let Ok(dir) = fs::read_dir(DIR) else {
        return false;
    };
    dir.flatten()
        .filter(|e| !e.file_name().to_string_lossy().contains('.'))
        .filter_map(|e| fs::read_to_string(e.path()).ok())
        .any(|text| is_active_local(&text, uid))
}

/// One session file: `UID=` is `uid`, `ACTIVE=1`, `REMOTE=0` and a `SEAT=`. systemd's own
/// `manager` session for the user has no seat, so it never counts (`ADR 0021`, Consequences).
pub fn is_active_local(text: &str, uid: u32) -> bool {
    let get = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
            .unwrap_or("")
    };
    get("UID") == uid.to_string()
        && get("ACTIVE") == "1"
        && get("REMOTE") == "0"
        && !get("SEAT").is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: &str = "# This is private data. Do not parse.\nUID=1000\nUSER=someone\nACTIVE=1\n\
        IS_DISPLAY=1\nSTATE=active\nREMOTE=0\nTYPE=wayland\nCLASS=user\nSEAT=seat0\nVTNR=2\n";

    #[test]
    fn session_files() {
        assert!(is_active_local(USER, 1000));
        assert!(!is_active_local(USER, 1001));
        assert!(!is_active_local(
            &USER.replace("ACTIVE=1", "ACTIVE=0"),
            1000
        ));
        assert!(!is_active_local(
            &USER.replace("REMOTE=0", "REMOTE=1"),
            1000
        ));
        assert!(!is_active_local(&USER.replace("SEAT=seat0\n", ""), 1000));
        assert!(!is_active_local(
            &USER.replace("UID=1000", "UID=10000"),
            1000
        ));
        // systemd's own manager session: active and local, but on no seat.
        let manager = "UID=1000\nUSER=someone\nACTIVE=1\nSTATE=active\nREMOTE=0\nCLASS=manager\n";
        assert!(!is_active_local(manager, 1000));
        assert!(!is_active_local("", 0));
    }
}
