//! Faults for the test VMs (Cargo feature `test-hooks`, never in release builds; ADR 0012, 0016):
//! the emergency stop's forced exit with a stuck engine, and the watchdog with a stuck reader.
//!
//! - `IC_TEST_STUCK_ENGINE=1`: the engine thread hangs when it gets the emergency stop.
//! - `IC_TEST_STUCK_READER=1`: the reader hangs 3 s after the service starts.
//! - `IC_TEST_RECORDING_LIMIT_MS=<n>`: a recording stops by itself after n ms instead of
//!   10 minutes (`SPEC.md` §5.1 Macros, recording limits).
//!
//! Each fires once per runtime folder (a `test-*` file there), so the service systemd restarts
//! runs normally and the test can check what follows.

use std::sync::OnceLock;
use std::time::Duration;

use crate::paths;
use crate::safety::Clock;

fn enabled(var: &'static str, cell: &'static OnceLock<bool>) -> bool {
    *cell.get_or_init(|| std::env::var_os(var).is_some_and(|v| v == "1"))
}

/// True the first time in this runtime folder.
fn once(name: &str) -> bool {
    let Ok(dir) = paths::runtime_dir() else {
        return false;
    };
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join(format!("test-{name}")))
        .is_ok()
}

fn hang(what: &str) -> ! {
    tracing::warn!("test hook: the {what} hangs now");
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

pub fn maybe_stick_engine() {
    static ON: OnceLock<bool> = OnceLock::new();
    if enabled("IC_TEST_STUCK_ENGINE", &ON) && once("stuck-engine") {
        hang("engine");
    }
}

pub fn maybe_stick_reader(clock: &Clock) {
    static ON: OnceLock<bool> = OnceLock::new();
    if enabled("IC_TEST_STUCK_READER", &ON)
        && clock.elapsed() > Duration::from_secs(3)
        && once("stuck-reader")
    {
        hang("reader");
    }
}

/// A shorter recording limit, for the test that a recording stops by itself.
pub fn recording_limit() -> Option<Duration> {
    std::env::var("IC_TEST_RECORDING_LIMIT_MS")
        .ok()?
        .parse()
        .ok()
        .map(Duration::from_millis)
}
