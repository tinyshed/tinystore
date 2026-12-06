//! A comparison's windows counted: each window's aggregate of each group, as
//! a query of that window alone answers it. The series are found once, in
//! the order their groups join them, and walked once a window, so that a
//! comparison reads any number of series and samples as an aggregate does.
//!
//! ```text
//! find every series ─► order them by group ─► a walk of them a window ─► a group's bucket of each
//! ```

use super::walked::{Finding, GroupCounted};
use crate::Result;
use crate::metrics::aggregate::{Aggregate, Bucket, Shape};
use crate::metrics::engine::Engine;
use crate::metrics::page::{GroupPlace, Paging};
use crate::metrics::query::Asked;
use crate::metrics::read::PATIENCE;
use crate::metrics::series::Labels;

/// A group, and each window's one bucket of it, the newest first: none
/// where the window held no sample.
pub(in crate::metrics) type Windowed = ((String, Labels), Vec<Option<Bucket>>);

/// What a group of a comparison's answer holds of the store's memory beside
/// its windows' buckets and its labels.
const GROUP_HELD: u64 = 128;

impl Engine {
    /// The groups of an aggregate without buckets over each of `ranges`, as
    /// many lists as ranges: each range is the one bucket of its groups, as
    /// a query of that range alone answers it.
    pub(in crate::metrics) fn aggregate_ranges(
        &self,
        asked: &Asked,
        shape: &Shape,
        ranges: &[(i64, i64)],
    ) -> Result<Vec<Vec<Aggregate>>> {
        let finding = self.found_groups(asked, shape, None)?;
        let every = (0, finding.groups.len());
        let windows = ranges.iter().map(|&range| {
            let counted = self.window_walked(asked, shape, &finding, every, range)?;
            let answered = counted.into_iter().filter(|group| !group.buckets.is_empty());
            let named = answered.map(|GroupCounted { group, buckets, .. }| {
                let (name, labels) = finding.groups[group].clone();
                Aggregate { name, labels, buckets, more: false }
            });
            Ok(named.collect())
        });
        windows.collect()
    }

    /// The groups of a comparison over each of `ranges`, whole; or those of
    /// a page, `limit` groups that hold a sample in some window, and where
    /// the page after it begins, none on the last. A group without a sample
    /// in any window is left out, and the page goes on past it.
    pub(in crate::metrics) fn compare_groups(
        &self,
        asked: &Asked,
        shape: &Shape,
        ranges: &[(i64, i64)],
        paging: Option<&Paging>,
    ) -> Result<(Vec<Windowed>, Option<GroupPlace>)> {
        let begins = paging.and_then(Paging::group_from).map(|place| &place.group);
        let finding = self.found_groups(asked, shape, begins)?;
        let most = paging.map_or(usize::MAX, |paging| paging.limit);
        let mut held = self.memory.reserve_for_read(0, "metrics: a comparison's groups", PATIENCE)?;
        let (mut answer, mut first) = (Vec::new(), 0);
        while first < finding.groups.len() && answer.len() < most {
            let end = finding.groups.len().min(first.saturating_add(most - answer.len()));
            for windowed in self.windows_walked(asked, shape, &finding, (first, end), ranges)? {
                let ((name, labels), buckets) = &windowed;
                let named: usize = labels.iter().map(|(label, value)| label.len() + value.len()).sum();
                let weighs = GROUP_HELD + (name.len() + named) as u64 + Bucket::HELD * buckets.len() as u64;
                held.grow(weighs, "metrics: a comparison's groups")?;
                answer.push(windowed);
            }
            first = end;
        }
        let after = finding.groups.get(first).filter(|_| paging.is_some());
        Ok((answer, after.map(|group| GroupPlace { group: group.clone(), at: i64::MIN })))
    }

    /// Each window's one bucket of each group from `first` up to `end`; a
    /// group without a sample in any window is left out.
    fn windows_walked(
        &self,
        asked: &Asked,
        shape: &Shape,
        finding: &Finding,
        (first, end): (usize, usize),
        ranges: &[(i64, i64)],
    ) -> Result<Vec<Windowed>> {
        let mut windows = vec![vec![None; ranges.len()]; end - first];
        for (window, &range) in ranges.iter().enumerate() {
            for GroupCounted { group, buckets, .. } in self.window_walked(asked, shape, finding, (first, end), range)? {
                windows[group - first][window] = buckets.into_iter().next();
            }
        }
        let answered = windows.into_iter().enumerate().filter(|(_, buckets)| buckets.iter().any(Option::is_some));
        Ok(answered.map(|(group, buckets)| (finding.groups[first + group].clone(), buckets)).collect())
    }

    /// The groups from `first` up to `end` counted over one window, the
    /// window their one bucket.
    fn window_walked(
        &self,
        asked: &Asked,
        shape: &Shape,
        finding: &Finding,
        (first, end): (usize, usize),
        (from, to): (i64, i64),
    ) -> Result<Vec<GroupCounted>> {
        crate::cancel::check(|| "a comparison".to_owned())?;
        let window = Asked { from, to, ..asked.clone() };
        let walk = finding.members(first, end);
        self.count_walked((&window, shape), finding, walk, (i64::MIN, to)).map(|(counted, _)| counted)
    }
}
