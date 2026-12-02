//! Waits that count only the time the service was running.
//!
//! Around suspend the kernel freezes every process while devices suspend and resume, and the
//! monotonic clock keeps running meanwhile: 11 s on the reference machine, with deep sleep
//! (`spikes/README.md`). A plain timer that spans the freeze fires at once on thaw, before the
//! other threads have run, so a 1 s grace or a 2 s timeout would expire for nothing.

use std::time::{Duration, Instant};

use async_io::Timer;

/// The longest step of a wait.
const STEP: Duration = Duration::from_millis(100);
/// A step this much later than asked means the process was frozen.
const LATE: Duration = Duration::from_millis(500);

/// Waits until `d` of running time has passed. A step that took far longer than asked counts
/// only as asked.
pub async fn after(d: Duration) {
    let mut left = d;
    while !left.is_zero() {
        let step = left.min(STEP);
        let start = Instant::now();
        Timer::after(step).await;
        left = left.saturating_sub(counted(step, start.elapsed()));
    }
}

/// How much of a step's real duration counts as running time.
fn counted(step: Duration, took: Duration) -> Duration {
    if was_frozen(step, took) { step } else { took }
}

/// Whether a wait of `asked` that took `took` spanned a freeze.
pub fn was_frozen(asked: Duration, took: Duration) -> bool {
    took > asked + LATE
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn a_normal_step_counts_its_real_duration() {
        assert_eq!(counted(MS(100), MS(101)), MS(101));
        assert_eq!(counted(MS(100), MS(600)), MS(600));
    }

    #[test]
    fn a_step_across_a_freeze_counts_as_asked() {
        assert_eq!(counted(MS(100), MS(601)), MS(100));
        assert_eq!(counted(MS(100), MS(11_000)), MS(100));
    }

    #[test]
    fn a_short_wait_still_ends() {
        let start = Instant::now();
        async_io::block_on(after(MS(30)));
        let took = start.elapsed();
        assert!(took >= MS(30) && took < MS(530), "{took:?}");
    }
}
