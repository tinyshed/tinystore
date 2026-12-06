//! A percentile's rank.
//!
//! A rank is the decimal the query wrote, `p99.9` as 999 in 1000, so that no
//! float's rounding decides which sample or bucket holds it: 0.07 × 100 is
//! 7.000000000000001 as floats, and its ceiling would take the eighth sample
//! where the seventh holds the rank.

use crate::{Error, Result};

/// The decimals a rank has at most: `p99.999999999999999` and no finer.
const MOST_DECIMALS: u32 = 15;

/// A rank above 0 and at most 1, as a fraction: `parts` of `whole`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rank {
    pub(crate) parts: u64,
    pub(crate) whole: u64,
}

impl Rank {
    /// The rank of `percent`, a number above 0 and at most 100, as the
    /// fewest digits that read back as it give it: `99.9` is 999 in 1000.
    pub(crate) fn of(percent: f64) -> Result<Rank> {
        if !(percent > 0.0 && percent <= 100.0) {
            return Err(Error::invalid(format!("p{percent}: a percentile above 0 and at most 100")));
        }
        // Rust writes a float's fewest digits, and never with an exponent
        let text = percent.to_string();
        let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
        let decimals = fraction.len() as u32;
        if decimals > MOST_DECIMALS {
            return Err(Error::invalid(format!("p{percent}: a percentile of {MOST_DECIMALS} decimals at most")));
        }
        let parts =
            format!("{whole}{fraction}").parse::<u64>().map_err(|_| Error::internal("a percentile's digits"))?;
        Ok(Rank { parts, whole: 10_u64.pow(decimals + 2) })
    }

    /// Where the sample at this rank stands among `count`, from 1: the
    /// nearest rank, ⌈rank × count⌉, and 1 at least.
    pub(crate) fn position(self, count: u64) -> u64 {
        let position = (u128::from(self.parts) * u128::from(count)).div_ceil(u128::from(self.whole));
        u64::try_from(position).unwrap_or(u64::MAX).max(1)
    }

    /// The rank as a float, for an estimate, which is no exact answer.
    #[cfg(feature = "metrics")]
    pub(crate) fn approximately(self) -> f64 {
        self.parts as f64 / self.whole as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rank_is_the_decimal_the_query_wrote_and_no_float_rounds_it() {
        let rank = |percent| Rank::of(percent).unwrap();
        assert_eq!(rank(95.0), Rank { parts: 95, whole: 100 });
        assert_eq!(rank(99.9), Rank { parts: 999, whole: 1000 });
        assert_eq!(rank(0.000_000_1), Rank { parts: 1, whole: 1_000_000_000 });
        // 0.07 × 100 is 7.000000000000001 as floats, whose ceiling is 8
        assert_eq!(rank(7.0).position(100), 7);
        assert_eq!((rank(95.0).position(20), rank(95.0).position(21), rank(100.0).position(21)), (19, 20, 21));
        assert_eq!(rank(0.001).position(3), 1, "the first sample at least");
        for refused in [0.0, -1.0, 100.5, f64::NAN, f64::INFINITY, 1e-16] {
            assert!(Rank::of(refused).is_err(), "{refused}");
        }
    }
}
