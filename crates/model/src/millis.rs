//! Durations in milliseconds: a fixed value, or a random range drawn uniformly each time
//! (`interval-ms = 100` or `interval-ms = [90, 110]`, ADR 0015).

use std::fmt;

use serde::de::{self, Deserializer, SeqAccess, Visitor};
use serde::ser::{SerializeSeq, Serializer};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Millis {
    Fixed(u32),
    /// `[min, max]`, both included.
    Range(u32, u32),
}

impl Millis {
    pub fn min(self) -> u32 {
        match self {
            Millis::Fixed(v) | Millis::Range(v, _) => v,
        }
    }

    pub fn max(self) -> u32 {
        match self {
            Millis::Fixed(v) | Millis::Range(_, v) => v,
        }
    }

    /// Clamps both ends into `[lo, hi]` and puts a reversed range in order. `None` when nothing
    /// changed, else the new value.
    pub fn clamped(self, lo: u32, hi: u32) -> Option<Millis> {
        let c = |v: u32| v.clamp(lo, hi);
        let new = match self {
            Millis::Fixed(v) => Millis::Fixed(c(v)),
            Millis::Range(a, b) => Millis::Range(c(a.min(b)), c(a.max(b))),
        };
        (new != self).then_some(new)
    }
}

impl Default for Millis {
    fn default() -> Millis {
        Millis::Fixed(0)
    }
}

impl fmt::Display for Millis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Millis::Fixed(v) => write!(f, "{v} ms"),
            Millis::Range(a, b) => write!(f, "{a}–{b} ms"),
        }
    }
}

impl Serialize for Millis {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match *self {
            Millis::Fixed(v) => s.serialize_u32(v),
            Millis::Range(a, b) => {
                let mut seq = s.serialize_seq(Some(2))?;
                seq.serialize_element(&a)?;
                seq.serialize_element(&b)?;
                seq.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for Millis {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Millis, D::Error> {
        d.deserialize_any(MillisVisitor)
    }
}

struct MillisVisitor;

impl<'de> Visitor<'de> for MillisVisitor {
    type Value = Millis;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("milliseconds: a whole number, or a [min, max] range")
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Millis, E> {
        u32::try_from(v)
            .map(Millis::Fixed)
            .map_err(|_| E::invalid_value(de::Unexpected::Signed(v), &self))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Millis, E> {
        u32::try_from(v)
            .map(Millis::Fixed)
            .map_err(|_| E::invalid_value(de::Unexpected::Unsigned(v), &self))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Millis, A::Error> {
        let a: u32 = seq
            .next_element()?
            .ok_or_else(|| de::Error::invalid_length(0, &self))?;
        let b: u32 = seq
            .next_element()?
            .ok_or_else(|| de::Error::invalid_length(1, &self))?;
        if seq.next_element::<u32>()?.is_some() {
            return Err(de::Error::invalid_length(3, &self));
        }
        Ok(Millis::Range(a, b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize, Serialize)]
    struct T {
        ms: Millis,
    }

    fn parse(s: &str) -> Result<Millis, String> {
        toml_edit::de::from_str::<T>(&format!("ms = {s}"))
            .map(|t| t.ms)
            .map_err(|e| e.to_string())
    }

    #[test]
    fn forms() {
        assert_eq!(parse("100"), Ok(Millis::Fixed(100)));
        assert_eq!(parse("[90, 110]"), Ok(Millis::Range(90, 110)));
        for bad in ["-1", "[1]", "[1, 2, 3]", "\"100\"", "1.5", "[1, -2]"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let t = T {
            ms: Millis::Range(90, 110),
        };
        assert_eq!(
            toml_edit::ser::to_string(&t).unwrap().trim(),
            "ms = [90, 110]"
        );
        let t = T {
            ms: Millis::Fixed(5),
        };
        assert_eq!(toml_edit::ser::to_string(&t).unwrap().trim(), "ms = 5");
    }

    #[test]
    fn clamping() {
        assert_eq!(Millis::Fixed(50).clamped(40, 10_000), None);
        assert_eq!(
            Millis::Fixed(20).clamped(40, 10_000),
            Some(Millis::Fixed(40))
        );
        assert_eq!(
            Millis::Range(110, 90).clamped(40, 10_000),
            Some(Millis::Range(90, 110))
        );
        assert_eq!(
            Millis::Range(10, 20_000).clamped(40, 10_000),
            Some(Millis::Range(40, 10_000))
        );
    }
}
