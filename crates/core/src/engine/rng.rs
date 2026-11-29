//! Random intervals: a small deterministic generator (xorshift64*), seeded by the engine thread,
//! so tests can replay a sequence. Not for anything secret.

use super::Millis;

#[derive(Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// A fixed value, or one drawn uniformly in a range, both ends included.
    pub fn draw(&mut self, m: Millis) -> u32 {
        match m {
            Millis::Fixed(v) => v,
            Millis::Range(lo, hi) if hi > lo => {
                let span = u64::from(hi - lo) + 1;
                lo + (self.next() % span) as u32
            }
            Millis::Range(lo, _) => lo,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_cover_the_range_and_stay_in_it() {
        let mut r = Rng::new(42);
        let draws: Vec<u32> = (0..2000).map(|_| r.draw(Millis::Range(90, 110))).collect();
        assert!(draws.iter().all(|d| (90..=110).contains(d)));
        assert!(draws.contains(&90) && draws.contains(&110));
        assert_eq!(r.draw(Millis::Fixed(7)), 7);
        assert_eq!(r.draw(Millis::Range(5, 5)), 5);
    }
}
