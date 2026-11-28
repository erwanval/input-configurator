//! The emergency stop's deadline and the watchdog's heartbeats (ADR 0016).
//!
//! - The reader [arms](Safety::arm) the safety thread when the combo fires; the engine thread
//!   says when the full release is [done](Safety::released). If it isn't done within 200 ms
//!   (the engine is stuck), the safety thread saves the paused state and exits at once with
//!   [`EMERGENCY_EXIT`]: the kernel releases every grab, and systemd restarts the service paused.
//! - The reader and the engine store the time of each wake-up; the control thread feeds the
//!   systemd watchdog only while both are recent.
//!
//! Lock-free between the reader, the engine and the safety thread: atomics and `unpark`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::Thread;
use std::time::{Duration, Instant};

/// The exit status of the emergency stop's forced exit. systemd restarts on it
/// (`Restart=on-failure`), and the crash-loop guard counts it.
pub const EMERGENCY_EXIT: i32 = 3;
pub const DEADLINE: Duration = Duration::from_millis(200);

/// Milliseconds since the service started, shared by every thread.
#[derive(Debug)]
pub struct Clock(Instant);

impl Clock {
    pub fn new() -> Clock {
        Clock(Instant::now())
    }
    pub fn ms(&self) -> u64 {
        self.0.elapsed().as_millis() as u64
    }
    pub fn elapsed(&self) -> Duration {
        self.0.elapsed()
    }
}

/// The last wake-up of a thread.
#[derive(Debug, Default)]
pub struct Heartbeat(AtomicU64);

impl Heartbeat {
    pub fn beat(&self, clock: &Clock) {
        self.0.store(clock.ms(), Ordering::Relaxed);
    }
    /// Whether the thread woke up within `limit`.
    pub fn recent(&self, clock: &Clock, limit: Duration) -> bool {
        clock.ms().saturating_sub(self.0.load(Ordering::Relaxed)) < limit.as_millis() as u64
    }
}

#[derive(Debug)]
struct Shared {
    /// The deadline in [`Clock`] ms, 0 when not armed.
    deadline: AtomicU64,
    released: AtomicBool,
}

/// The handle the reader and the engine use.
#[derive(Clone, Debug)]
pub struct Safety {
    shared: Arc<Shared>,
    clock: Arc<Clock>,
    thread: Thread,
}

impl Safety {
    /// Starts the safety thread. `forced_exit` saves the paused state; it runs only on the
    /// safety thread, just before `_exit`.
    pub fn spawn(
        clock: Arc<Clock>,
        forced_exit: impl Fn() + Send + 'static,
    ) -> std::io::Result<Safety> {
        let shared = Arc::new(Shared {
            deadline: AtomicU64::new(0),
            released: AtomicBool::new(false),
        });
        let (s, c) = (shared.clone(), clock.clone());
        let handle = std::thread::Builder::new()
            .name("safety".into())
            .spawn(move || {
                loop {
                    let deadline = s.deadline.load(Ordering::Acquire);
                    if deadline == 0 || s.released.load(Ordering::Acquire) {
                        std::thread::park();
                        continue;
                    }
                    let now = c.ms();
                    if now < deadline {
                        std::thread::park_timeout(Duration::from_millis(deadline - now));
                        continue;
                    }
                    tracing::error!(
                        "emergency stop: the engine didn't release everything within 200 ms; \
                         saving the paused state and exiting"
                    );
                    forced_exit();
                    // SAFETY: `_exit` ends the process at once; nothing runs after it.
                    unsafe { libc::_exit(EMERGENCY_EXIT) };
                }
            })?;
        Ok(Safety {
            shared,
            clock,
            thread: handle.thread().clone(),
        })
    }

    /// The combo fired: the engine has 200 ms from now.
    pub fn arm(&self) {
        self.shared.released.store(false, Ordering::Release);
        let deadline = self.clock.ms() + DEADLINE.as_millis() as u64;
        self.shared
            .deadline
            .store(deadline.max(1), Ordering::Release);
        self.thread.unpark();
    }

    /// The full release is done.
    pub fn released(&self) {
        self.shared.released.store(true, Ordering::Release);
        self.shared.deadline.store(0, Ordering::Release);
        self.thread.unpark();
    }
}
