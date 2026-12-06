//! A page of an aggregate: `limit` buckets of the answer, the groups in
//! their order from where the page begins, and where the page after it
//! begins. What the page reads is what it answers: no bound of work ends it,
//! and no page reads what the pages before it did.
//!
//! Groups that fit the page whole, by the buckets their range has at most,
//! are walked together, to the range's end. The group that may not fit is
//! walked alone, a stretch of the range at a time, each begun where the
//! group's rows say its next samples are:
//!
//! ```text
//! limit 3, every 1m     samples at 10:00:10  10:00:40  10:07:05  10:09:30  10:12:00
//! the first stretch     [10:00 … 10:04)   four buckets of the grid, one with samples
//! the next, from 10:07  [10:07 … 10:15)   10:07, 10:09 and 10:12
//! the page              10:00, 10:07, 10:09; the page after it begins at 10:12
//! ```
//!
//! The first stretch spans one bucket more than the page has left, so that
//! dense samples are read once; each after it spans twice the one before, so
//! that sparse ones take a few stretches, up to [`WIDE`] buckets or twice
//! the page, which bounds what a page joins beyond what it answers. A
//! stretch without samples is passed over by its series' rows, whatever its
//! length, and never read. A group is cut only where the walk met a bucket
//! past the page, so a group that says `more` has more.
//!
//! An aggregate that fills counts its empty buckets too: the group's stretch
//! is the buckets the page has left, filled, once the group is known to
//! answer a bucket, on this page, after it, or on a page before it.

use super::walked::{Cost, Finding, GroupCounted};
use crate::metrics::aggregate::{Aggregate, Bucket, Shape};
use crate::metrics::engine::Engine;
use crate::metrics::page::{GroupPlace, Paging};
use crate::metrics::query::Asked;
use crate::metrics::snapshot::Window;
use crate::{Result, unix_millis};

/// The buckets a stretch spans at most, where that is more than twice the
/// page: a stretch joins its buckets before the page is cut from them, 512
/// bytes each, 16 MiB of these.
const WIDE: usize = 32_768;

/// One page being answered.
struct Page<'a> {
    engine: &'a Engine,
    asked: &'a Asked,
    shape: &'a Shape,
    finding: &'a Finding,
    groups: Vec<Aggregate>,
    /// The buckets the page may still hold.
    left: usize,
    cost: Cost,
}

impl Engine {
    /// The groups of a page of an aggregate, where the page after it begins,
    /// none on the last, and what the page read.
    pub(in crate::metrics) fn aggregate_page(
        &self,
        asked: &Asked,
        shape: &Shape,
        paging: &Paging,
    ) -> Result<(Vec<Aggregate>, Option<GroupPlace>, Cost)> {
        let begins = paging.group_from();
        let finding = self.found_groups(asked, shape, begins.map(|place| &place.group))?;
        let mut page = Page {
            engine: self,
            asked,
            shape,
            finding: &finding,
            groups: Vec::new(),
            left: paging.limit,
            cost: Cost::default(),
        };
        let mut group = 0;
        while group < finding.groups.len() {
            crate::cancel::check(|| "an aggregate".to_owned())?;
            let named = &finding.groups[group];
            let at = begins.filter(|place| place.group == *named).map_or(i64::MIN, |place| place.at);
            let next = |at| Some(GroupPlace { group: named.clone(), at });
            if page.left == 0 {
                return Ok((page.groups, next(at), page.cost));
            }
            let whole = if at == i64::MIN { page.fitting(group) } else { 0 };
            if whole > 0 {
                page.whole(group, group + whole)?;
                group += whole;
                continue;
            }
            if let Some(end) = page.cut(group, at)?.filter(|end| *end < asked.to) {
                return Ok((page.groups, next(end), page.cost));
            }
            group += 1;
        }
        Ok((page.groups, None, page.cost))
    }
}

impl Page<'_> {
    /// How many groups from `first` on the page holds whole whatever their
    /// series hold: those whose ranges together have no more buckets than
    /// the page has left.
    fn fitting(&self, first: usize) -> usize {
        let mut left = self.left;
        let mut fitting = 0;
        for group in first..self.finding.groups.len() {
            let most = match self.start(group, i64::MIN) {
                Some(start) => self.shape.buckets_in(start, self.asked.to, left),
                None => 0,
            };
            if most > left {
                break;
            }
            left -= most;
            fitting += 1;
        }
        fitting
    }

    /// Where a group's range begins from `at` on, where the first of its
    /// series' does; none when nothing of the range is left.
    fn start(&self, group: usize, at: i64) -> Option<i64> {
        let (_, members) = self.finding.members(group, group + 1);
        let windows = members.iter().map(|series| Window::of(self.engine, series, self.asked, at));
        windows.map(|window| window.from).min().filter(|start| *start < self.asked.to)
    }

    /// Answers the groups from `first` up to `end` whole, in one walk.
    fn whole(&mut self, first: usize, end: usize) -> Result<()> {
        let counted = self.walked((first, end), (i64::MIN, self.asked.to))?;
        for GroupCounted { group, buckets, kept } in counted {
            if buckets.is_empty() {
                continue;
            }
            let buckets = self.shape.filled(buckets, (kept.from, kept.to), kept.cutoff, self.asked.now);
            self.answer(group, buckets, false);
        }
        Ok(())
    }

    /// Answers the page's stretch of one group from `at` on, as many buckets
    /// as the page has left, and says where the stretch ends: at the range's
    /// end when the page holds the rest of the group. None for a group with
    /// no bucket left to answer.
    fn cut(&mut self, group: usize, at: i64) -> Result<Option<i64>> {
        let Some(start) = self.start(group, at) else { return Ok(None) };
        if self.shape.fills() {
            return self.cut_filled(group, at, start);
        }
        let (to, left) = (self.asked.to, self.left);
        let mut buckets = Vec::new();
        // a page that goes on in a group begins at a bucket the page before it met
        let mut sampled = if at == i64::MIN { self.sampled(group, start)? } else { Some(at) };
        let mut span = left.saturating_add(1);
        while let Some(time) = sampled {
            crate::cancel::check(|| "an aggregate".to_owned())?;
            let (from, end) = self.stretch(time, (start, at), span);
            buckets.extend(self.walked((group, group + 1), (from, end))?.into_iter().flat_map(|group| group.buckets));
            if buckets.len() > left || end >= to {
                break;
            }
            sampled = self.sampled(group, end)?;
            span = self.wider(span);
        }
        if buckets.is_empty() {
            return Ok(None);
        }
        // the first bucket past the page is where the page after it begins
        let end = buckets.get(left).map_or(to, |past| unix_millis(past.at));
        buckets.truncate(left);
        self.answer(group, buckets, end < to);
        Ok(Some(end))
    }

    /// `cut` for an aggregate that fills: the buckets the page has left from
    /// the group's start, an empty one too, for a group that answers a
    /// bucket somewhere in its range.
    fn cut_filled(&mut self, group: usize, at: i64, start: i64) -> Result<Option<i64>> {
        let to = self.asked.to;
        let end = self.shape.after_buckets(start, self.left, to);
        let Some(counted) = self.walked((group, group + 1), (at, end))?.into_iter().next() else { return Ok(None) };
        // a page before this one held the group only once it knew the same
        let answers = at != i64::MIN || !counted.buckets.is_empty() || self.answers_from(group, end)?;
        if !answers {
            return Ok(None);
        }
        let kept = counted.kept;
        let buckets = self.shape.filled(counted.buckets, (kept.from, end), kept.cutoff, self.asked.now);
        self.answer(group, buckets, end < to);
        Ok(Some(end))
    }

    /// Whether a group answers a bucket from `at` on, looked for a stretch
    /// at a time, each begun where its rows say its next samples are.
    fn answers_from(&mut self, group: usize, at: i64) -> Result<bool> {
        let mut span = self.left.saturating_add(1);
        let mut sampled = self.sampled(group, at)?;
        while let Some(time) = sampled {
            crate::cancel::check(|| "an aggregate".to_owned())?;
            let (from, end) = self.stretch(time, (at, at), span);
            if self.walked((group, group + 1), (from, end))?.iter().any(|group| !group.buckets.is_empty()) {
                return Ok(true);
            }
            sampled = self.sampled(group, end)?;
            span = self.wider(span);
        }
        Ok(false)
    }

    /// The span of the stretch after one of `span` buckets: twice it, up to
    /// [`WIDE`] or twice what the page has left, whichever is more.
    fn wider(&self, span: usize) -> usize {
        span.saturating_mul(2).min(self.left.saturating_add(1).saturating_mul(2).max(WIDE))
    }

    /// A time before which a group holds no sample from `from` on; none when
    /// it holds none before the range's end.
    fn sampled(&self, group: usize, from: i64) -> Result<Option<i64>> {
        let (_, members) = self.finding.members(group, group + 1);
        self.engine.sampled_from(self.asked, members, (from, self.asked.to))
    }

    /// The stretch of `span` buckets from the one that holds `time`: it
    /// begins at that bucket, or where the group's range does, `at`, when
    /// the bucket holds it, so that the range's first bucket is cut as one
    /// call cuts it.
    fn stretch(&self, time: i64, (start, at): (i64, i64), span: usize) -> (i64, i64) {
        let bucket = self.shape.bucket_of(time, start);
        let from = if bucket <= start { at } else { bucket };
        (from, self.shape.after_buckets(bucket.max(start), span, self.asked.to))
    }

    /// The groups from `first` up to `end` counted over a stretch of the
    /// range, their buckets as they were joined.
    fn walked(&mut self, (first, end): (usize, usize), stretch: (i64, i64)) -> Result<Vec<GroupCounted>> {
        let walk = self.finding.members(first, end);
        let (counted, cost) = self.engine.count_walked((self.asked, self.shape), self.finding, walk, stretch)?;
        self.cost.add(cost);
        Ok(counted)
    }

    fn answer(&mut self, group: usize, buckets: Vec<Bucket>, more: bool) {
        self.left = self.left.saturating_sub(buckets.len());
        let (name, labels) = self.finding.groups[group].clone();
        self.groups.push(Aggregate { name, labels, buckets, more });
    }
}
