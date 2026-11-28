//! sysfs capability bitmaps.

/// A sysfs capability bitmap (`capabilities/key` etc.): hex words, most significant first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bits(Vec<u64>);

impl Bits {
    pub fn parse(s: &str) -> Bits {
        let mut words: Vec<u64> = s
            .split_whitespace()
            .map(|w| u64::from_str_radix(w, 16).unwrap_or(0))
            .collect();
        words.reverse();
        Bits(words)
    }

    pub fn has(&self, code: u16) -> bool {
        let (w, b) = (usize::from(code / 64), code % 64);
        self.0.get(w).is_some_and(|word| word & (1 << b) != 0)
    }

    pub fn codes(&self) -> impl Iterator<Item = u16> + '_ {
        self.0.iter().enumerate().flat_map(|(w, word)| {
            (0..64u16)
                .filter(move |b| word & (1 << b) != 0)
                .map(move |b| w as u16 * 64 + b)
        })
    }

    pub fn count(&self) -> usize {
        self.0.iter().map(|w| w.count_ones() as usize).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::Bits;

    #[test]
    fn sysfs_bitmaps() {
        // A mouse's `capabilities/key`: BTN_LEFT..BTN_TASK (0x110..0x117), in word 4.
        let bits = Bits::parse("ff0000 0 0 0 0");
        assert!(bits.has(0x110) && bits.has(0x117) && !bits.has(0x118) && !bits.has(1));
        assert_eq!(bits.count(), 8);
        assert_eq!(bits.codes().next(), Some(0x110));
        assert_eq!(Bits::parse("").count(), 0);
    }
}
