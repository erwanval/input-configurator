//! The added latency (ADR 0016, `SPEC.md` §6.1 target < 1 ms): from an event's kernel timestamp
//! to the service's first uinput write for it, over the last 10,000 events. Kept in memory only.

/// How many recent samples are kept (40 KB).
const KEEP: usize = 10_000;

#[derive(Debug, Default)]
pub struct Latency {
    samples: Vec<u32>,
    next: usize,
    total: u64,
}

/// Median, 99th percentile and maximum of the kept samples, in µs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    pub total: u64,
    pub median: u32,
    pub p99: u32,
    pub max: u32,
}

impl Latency {
    pub fn record(&mut self, us: u64) {
        let us = u32::try_from(us).unwrap_or(u32::MAX);
        if self.samples.len() < KEEP {
            self.samples.push(us);
        } else {
            self.samples[self.next] = us;
        }
        self.next = (self.next + 1) % KEEP;
        self.total += 1;
    }

    pub fn summary(&self) -> Option<Summary> {
        if self.samples.is_empty() {
            return None;
        }
        let mut s = self.samples.clone();
        s.sort_unstable();
        let at = |q: f64| s[((s.len() - 1) as f64 * q).round() as usize];
        Some(Summary {
            total: self.total,
            median: at(0.5),
            p99: at(0.99),
            max: s[s.len() - 1],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_of_the_last_samples() {
        let mut l = Latency::default();
        assert_eq!(l.summary(), None);
        for us in 1..=100 {
            l.record(us);
        }
        let s = l.summary().unwrap();
        assert_eq!((s.total, s.median, s.p99, s.max), (100, 51, 99, 100));
        for _ in 0..KEEP {
            l.record(7);
        }
        let s = l.summary().unwrap();
        assert_eq!((s.total, s.median, s.max), (100 + KEEP as u64, 7, 7));
    }
}
