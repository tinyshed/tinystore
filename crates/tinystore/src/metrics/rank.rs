//! The exact counts a percentile's rank is found among.

use super::exact::Exact;
pub(super) use crate::rank::Rank;

/// A count, exact: a whole number while every count added is one, as every
/// count an instrument writes is, and every unit of it once one is not.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tally {
    Whole(u64),
    Units(Box<Exact>),
}

impl Default for Tally {
    fn default() -> Tally {
        Tally::Whole(0)
    }
}

impl Tally {
    pub(super) fn add(&mut self, more: &Exact) {
        if let (Tally::Whole(count), Some(whole)) = (&mut *self, more.whole())
            && let Some(sum) = count.checked_add(whole)
        {
            *count = sum;
            return;
        }
        let mut units = self.exact();
        units.add(more);
        *self = Tally::Units(Box::new(units));
    }

    pub(super) fn add_tally(&mut self, more: &Tally) {
        self.add(&more.exact());
    }

    pub(super) fn exact(&self) -> Exact {
        match self {
            Tally::Whole(count) => Exact::of_whole(*count),
            Tally::Units(units) => **units,
        }
    }

    pub(super) fn is_zero(&self) -> bool {
        match self {
            Tally::Whole(count) => *count == 0,
            Tally::Units(units) => units.whole() == Some(0),
        }
    }

    /// The count as the nearest float.
    pub(super) fn round(&self) -> f64 {
        match self {
            Tally::Whole(count) => *count as f64,
            Tally::Units(units) => units.round(),
        }
    }
}

/// Whether `count` values reach `rank` of `total`: `count` ≥ rank × `total`,
/// compared exactly.
pub(super) fn reached(rank: Rank, count: &Tally, total: &Tally) -> bool {
    match (count, total) {
        (Tally::Whole(count), Tally::Whole(total)) => {
            u128::from(*count) * u128::from(rank.whole) >= u128::from(*total) * u128::from(rank.parts)
        }
        _ => count.exact().times(rank.whole) >= total.exact().times(rank.parts),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_reaches_a_rank_compared_exactly_whole_or_not() {
        let whole = |count| Tally::Whole(count);
        let rank = Rank::of(95.0).unwrap();
        assert!(reached(rank, &whole(95), &whole(100)));
        assert!(!reached(rank, &whole(94), &whole(100)));
        let mut counted = Tally::default();
        counted.add(&Exact::of_whole(90));
        counted.add_tally(&whole(4));
        assert_eq!(counted, whole(94), "whole counts stay whole");
        let mut units = whole(94);
        let mut point_five = Exact::ZERO;
        point_five.add_float(0.5);
        units.add(&point_five);
        assert!(matches!(units, Tally::Units(_)));
        assert!(!reached(rank, &units, &whole(100)), "94.5 is below 95");
        units.add(&point_five);
        assert!(reached(rank, &units, &whole(100)), "95, though counted in units");
        assert_eq!((units.round(), units.is_zero(), Tally::default().is_zero()), (95.0, false, true));
    }

    #[test]
    fn a_whole_count_reads_back_and_a_fraction_or_a_negative_is_none() {
        for count in [0, 1, 7, 1 << 53, u64::MAX] {
            assert_eq!(Exact::of_whole(count).whole(), Some(count));
        }
        let mut fraction = Exact::of_whole(3);
        fraction.add_float(0.25);
        let mut negative = Exact::ZERO;
        negative.sub_float(2.0);
        let mut past = Exact::of_whole(u64::MAX);
        past.add(&Exact::of_whole(1));
        assert_eq!((fraction.whole(), negative.whole(), past.whole()), (None, None, None));
        assert_eq!(Exact::of_whole(1 << 60).times(1000).round(), (1_u64 << 60) as f64 * 1000.0);
    }
}
