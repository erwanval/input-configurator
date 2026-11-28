//! The crash-loop guard (`SPEC.md` §5.2 Emergency stop and failures, ADR 0016): after 3
//! abnormal exits within 5 minutes, the service starts paused.
//!
//! Files in `$XDG_RUNTIME_DIR/input-configurator/` (ADR 0015 runtime files, each with `version`
//! and the logind `session`; one of another session or version, or unreadable, is ignored):
//! - `running`: written at start, removed on a clean exit. Found at start, it means the previous
//!   run ended abnormally (crash, panic, watchdog kill, the emergency stop's forced exit).
//! - `abnormal-exits.toml`: the times of abnormal exits, in `CLOCK_BOOTTIME` seconds.
//!
//! Pure: the service reads and writes the files and passes the clock in. An abnormal exit is
//! timed when its marker is found, which is within seconds of the exit when systemd restarts the
//! service (`RestartSec=1s`).
#![cfg_attr(not(test), allow(dead_code))]

use serde::{Deserialize, Serialize};

pub const WINDOW_SECS: u64 = 5 * 60;
pub const LIMIT: usize = 3;
const VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct Marker {
    version: u32,
    session: String,
    pid: u32,
    started: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct Exits {
    version: u32,
    session: String,
    #[serde(default)]
    times: Vec<u64>,
}

/// What the service does at start, before opening any device.
#[derive(Debug, PartialEq, Eq)]
pub struct Decision {
    /// Start paused, save the paused state and say why.
    pub trip: bool,
    /// The abnormal exits still within the window, this start's included.
    pub recent: usize,
    /// The new `abnormal-exits.toml`.
    pub exits: String,
    /// The new `running` marker.
    pub marker: String,
}

/// `marker` and `exits` are the files' contents (`None` when missing); `now` is
/// `CLOCK_BOOTTIME` in seconds.
pub fn on_start(
    marker: Option<&str>,
    exits: Option<&str>,
    session: &str,
    pid: u32,
    now: u64,
) -> Decision {
    let ours = |v: u32, s: &str| v == VERSION && s == session;
    let mut times: Vec<u64> = exits
        .and_then(|t| toml_edit::de::from_str::<Exits>(t).ok())
        .filter(|e| ours(e.version, &e.session))
        .map(|e| e.times)
        .unwrap_or_default();
    let abnormal = marker
        .and_then(|t| toml_edit::de::from_str::<Marker>(t).ok())
        .is_some_and(|m| ours(m.version, &m.session));
    if abnormal {
        times.push(now);
    }
    // Keep the window; a time after `now` can't be from this boot.
    times.retain(|&t| t <= now && now - t < WINDOW_SECS);
    times.sort_unstable();

    let exits = toml_edit::ser::to_string(&Exits {
        version: VERSION,
        session: session.to_owned(),
        times: times.clone(),
    })
    .expect("serialises");
    let marker = toml_edit::ser::to_string(&Marker {
        version: VERSION,
        session: session.to_owned(),
        pid,
        started: now,
    })
    .expect("serialises");
    Decision {
        trip: abnormal && times.len() >= LIMIT,
        recent: times.len(),
        exits,
        marker,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "3";

    /// Runs `on_start` `n` times, `gap` seconds apart, each run ending abnormally.
    fn crash_loop(n: usize, gap: u64) -> Vec<Decision> {
        let (mut marker, mut exits) = (None::<String>, None::<String>);
        let mut out = Vec::new();
        for i in 0..n {
            let d = on_start(
                marker.as_deref(),
                exits.as_deref(),
                S,
                100 + i as u32,
                1000 + i as u64 * gap,
            );
            marker = Some(d.marker.clone()); // never removed: an abnormal exit
            exits = Some(d.exits.clone());
            out.push(d);
        }
        out
    }

    #[test]
    fn three_abnormal_exits_within_five_minutes_trip() {
        let runs = crash_loop(4, 10);
        let trips: Vec<bool> = runs.iter().map(|d| d.trip).collect();
        // The first start finds no marker; starts 2, 3 and 4 each find one.
        assert_eq!(trips, [false, false, false, true]);
        assert_eq!(runs[3].recent, 3);
    }

    #[test]
    fn slow_crashes_never_trip() {
        assert!(crash_loop(10, WINDOW_SECS / 2 + 1).iter().all(|d| !d.trip));
    }

    #[test]
    fn a_clean_exit_isnt_counted_but_earlier_ones_stay() {
        let runs = crash_loop(3, 10); // two abnormal exits recorded
        // The third run exits cleanly: its marker is removed.
        let d = on_start(None, Some(&runs[2].exits), S, 200, 1030);
        assert!(!d.trip);
        assert_eq!(d.recent, 2);
        // One more abnormal exit within the window trips.
        let d2 = on_start(Some(&d.marker), Some(&d.exits), S, 201, 1040);
        assert!(d2.trip);
    }

    #[test]
    fn other_sessions_versions_and_broken_files_are_ignored() {
        let runs = crash_loop(3, 10);
        let other = on_start(Some(&runs[2].marker), Some(&runs[2].exits), "7", 1, 1030);
        assert_eq!((other.trip, other.recent), (false, 0));
        let broken = on_start(Some("pid = "), Some("[[[ "), S, 1, 1030);
        assert_eq!((broken.trip, broken.recent), (false, 0));
        let newer = runs[2].exits.replace("version = 1", "version = 2");
        assert_eq!(on_start(None, Some(&newer), S, 1, 1030).recent, 0);
    }

    #[test]
    fn files_round_trip() {
        let d = on_start(None, None, S, 42, 1000);
        assert!(d.marker.contains("pid = 42"), "{}", d.marker);
        assert!(d.exits.contains("times = []"), "{}", d.exits);
    }
}
