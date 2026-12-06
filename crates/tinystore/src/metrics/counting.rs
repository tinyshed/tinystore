//! An aggregate counted: each series' samples folded into its buckets
//! exactly, in the order of their times, then joined into its group's, a
//! group at a time, so that the store's memory holds one group's sums.
//!
//! An aggregate walks its series, a snapshot's room of their bytes at a
//! time, whole (`walked.rs`) or a page (`paged.rs`). A comparison still
//! counts what one snapshot took of every series, within a query's bounds
//! (`windows.rs`), and that path answers an aggregate too, in the suites
//! alone, where the walk's answer is held to it.
//!
//! A timer's percentile joins a member at a time, its `+Inf` first: a bound
//! counts toward the group only where it counted as many samples as the
//! member's `+Inf`, which is where the member's set held it.

use std::collections::BTreeMap;

use super::aggregate::{Aggregate, Bucket, Op, Shape};
use super::bucket::{Joined, Open};
use super::buckets::bound_of;
use super::budget::Budget;
use super::codec::Point;
use super::directory::Block;
use super::engine::Engine;
use super::grid::Bin;
use super::held::Held;
use super::labels::BIN;
use super::matching::Found;
use super::page::{GroupPlace, Paging};
use super::query::Asked;
use super::read::PATIENCE;
use super::series::{Kind, Labels};
#[cfg(test)]
use super::snapshot::Want;
use super::snapshot::{Taken, TakenGroup, Window, decode_block};
use super::timer::Part;
use super::timestamp::rfc3339;
use crate::compress::frame::Zstd;
use crate::{Error, Reservation, Result};

/// What a bucket of a group holds of the store's memory while it is counted.
const BUCKET_HELD: u64 = 512;

mod paged;
mod walked;
mod windows;

pub(super) use walked::Cost;
use walked::GroupCounted;

impl Engine {
    /// The groups of an aggregate, whole; or those of a page, and the place
    /// the page after it begins, none on the last.
    pub(super) fn aggregate(
        &self,
        asked: &Asked,
        shape: &Shape,
        paging: Option<&Paging>,
    ) -> Result<(Vec<Aggregate>, Option<GroupPlace>)> {
        let Some(paging) = paging else {
            let whole = self.aggregate_whole(asked, shape);
            #[cfg(test)]
            self.held_to_at_once(asked, shape, &whole);
            return Ok((whole?.0, None));
        };
        let (groups, next, _) = self.aggregate_page(asked, shape, paging)?;
        Ok((groups, next))
    }

    /// The groups of an aggregate without pages, whole, whatever it reads on
    /// the way, and what it read: its series walked a group after another.
    /// The answer is held of the store's memory while it is built, which is
    /// what refuses one too large.
    pub(super) fn aggregate_whole(&self, asked: &Asked, shape: &Shape) -> Result<(Vec<Aggregate>, Cost)> {
        let finding = self.found_groups(asked, shape, None)?;
        let walk = (0, finding.series.as_slice());
        let (counted, cost) = self.count_walked((asked, shape), &finding, walk, (i64::MIN, asked.to))?;
        let mut held = self.memory.reserve_for_read(0, "metrics: an aggregate's answer", PATIENCE)?;
        let mut groups = Vec::with_capacity(counted.len());
        for GroupCounted { group, buckets, kept } in counted {
            if buckets.is_empty() {
                continue;
            }
            let filled = if shape.fills() { shape.buckets_in(kept.from, kept.to, usize::MAX - 1) } else { 0 };
            held.grow(Bucket::HELD.saturating_mul(filled.max(buckets.len()) as u64), "metrics: an aggregate's answer")?;
            let buckets = shape.filled(buckets, (kept.from, kept.to), kept.cutoff, asked.now);
            let (name, labels) = finding.groups[group].clone();
            groups.push(Aggregate { name, labels, buckets, more: false });
        }
        Ok((groups, cost))
    }

    /// The groups of an aggregate without pages as one snapshot of every
    /// series it finds answers them, within the bounds of a query: what the
    /// walk's answer is held to.
    #[cfg(test)]
    pub(super) fn aggregate_at_once(&self, asked: &Asked, shape: &Shape) -> Result<Vec<Aggregate>> {
        let mut budget = Budget::default();
        let taken = grouped(self.take(asked, Want::Buckets(shape), &mut budget)?, shape)?;
        let mut held = self.memory.reserve_for_read(budget.bytes as u64, "metrics: an aggregate", PATIENCE)?;
        let mut zstd = self.codecs.take();
        let mut counting = Counting {
            engine: self,
            shape,
            asked,
            zstd: &mut zstd,
            budget: &mut budget,
            held: &mut held,
            points: Vec::new(),
        };
        let answer = counting.groups(taken);
        self.codecs.give_back(zstd);
        answer
    }

    /// Holds a walk's answer to what one snapshot of every series answers,
    /// bit for bit, wherever a query's bounds let one snapshot answer: every
    /// test that asks an aggregate asks both.
    #[cfg(test)]
    fn held_to_at_once(&self, asked: &Asked, shape: &Shape, walked: &Result<(Vec<Aggregate>, Cost)>) {
        match (walked, self.aggregate_at_once(asked, shape)) {
            (Ok((walked, _)), Ok(at_once)) => {
                assert_eq!(format!("{walked:?}"), format!("{at_once:?}"), "a walk answers as one snapshot does");
            }
            (Err(walked), Ok(_)) => panic!("a walk failed where one snapshot answers: {walked}"),
            (_, Err(_)) => {}
        }
    }
}

impl Engine {
    /// The groups of an aggregate without buckets over each of `ranges`, all
    /// from one snapshot, as many lists as ranges: each range is the one
    /// bucket of its groups, as a query of that range alone answers it.
    pub(super) fn aggregate_ranges(
        &self,
        asked: &Asked,
        shape: &Shape,
        ranges: &[(i64, i64)],
    ) -> Result<Vec<Vec<Aggregate>>> {
        let mut budget = Budget::comparing(false);
        let taken = self.take_ranges(asked, shape, ranges, &mut budget)?;
        let mut held = self.memory.reserve_for_read(budget.bytes as u64, "metrics: a comparison", PATIENCE)?;
        let mut zstd = self.codecs.take();
        let mut answers = Vec::with_capacity(ranges.len());
        let mut counted = Ok(());
        for (range_taken, &(from, to)) in taken.into_iter().zip(ranges) {
            let range = Asked { from, to, ..asked.clone() };
            let mut counting = Counting {
                engine: self,
                shape,
                asked: &range,
                zstd: &mut zstd,
                budget: &mut budget,
                held: &mut held,
                points: Vec::new(),
            };
            match grouped(range_taken, shape).and_then(|groups| counting.groups(groups)) {
                Ok(groups) => answers.push(groups),
                Err(error) => {
                    counted = Err(error);
                    break;
                }
            }
        }
        self.codecs.give_back(zstd);
        counted.map(|()| answers)
    }
}

/// What a snapshot took of an aggregate's series, by the group each falls
/// in, the groups in the order of their names and labels.
fn grouped(taken: Vec<Taken>, shape: &Shape) -> Result<Vec<TakenGroup>> {
    let mut groups: BTreeMap<(String, Labels), Vec<Taken>> = BTreeMap::new();
    for series in taken {
        shape.check(&series.found)?;
        let group = shape.group_of(&series.found).map_err(|error| error.within(&series.found.kept))?;
        groups.entry(group).or_default().push(series);
    }
    let group = |((name, labels), members)| TakenGroup { name, labels, members };
    Ok(groups.into_iter().map(group).collect())
}

/// One aggregate being answered from what a snapshot took.
struct Counting<'a> {
    engine: &'a Engine,
    shape: &'a Shape,
    asked: &'a Asked,
    zstd: &'a mut Zstd,
    budget: &'a mut Budget,
    held: &'a mut Reservation,
    /// The samples of the block or the head being counted.
    points: Vec<Point>,
}

impl Counting<'_> {
    /// Every group's buckets, in the order taken; one without a bucket is
    /// left out.
    fn groups(&mut self, groups: Vec<TakenGroup>) -> Result<Vec<Aggregate>> {
        let mut answer = Vec::with_capacity(groups.len());
        for TakenGroup { name, labels, members } in groups {
            // what retention keeps of the group: where its name's keep begins, or the range
            let kept = members.iter().map(|series| series.window).min_by_key(|window| window.from);
            let buckets = self.group(members)?;
            let Some(kept) = kept.filter(|_| !buckets.is_empty()) else { continue };
            let held = buckets.len();
            let buckets = self.shape.filled(buckets, (kept.from, kept.to), kept.cutoff, self.asked.now);
            self.budget.take_answer(buckets.len() - held)?;
            answer.push(Aggregate { name, labels, buckets, more: false });
        }
        Ok(answer)
    }

    /// One group's buckets: each series' counted exactly and joined, a
    /// timer's spread a member at a time, its `+Inf` first.
    fn group(&mut self, mut members: Vec<Taken>) -> Result<Vec<Bucket>> {
        members.sort_by_cached_key(|series| self.shape.order_of(&series.found));
        let mut joining = Joining::new(self.shape);
        for series in &members {
            crate::cancel::check(|| "an aggregate".to_owned())?;
            let counted = joining.begin(&series.found).and_then(|()| self.series(series, &mut joining));
            counted.map_err(|error| self.engine.met(&series.found, error))?;
        }
        let buckets = joining.answer()?;
        self.held.shrink(self.budget.bytes as u64);
        Ok(buckets)
    }

    /// Counts one series into its group's buckets: its blocks, whole from
    /// their summaries or decoded, then its head.
    fn series(&mut self, series: &Taken, joining: &mut Joining<'_>) -> Result<()> {
        let mut fold = Buckets::new(self.shape, series, self.asked);
        for part in &series.blocks {
            if part.whole {
                fold.block(&part.block)?;
            } else {
                self.points.clear();
                decode_block(self.zstd, &part.block, &mut self.points)?;
                fold.samples(&self.points)?;
            }
            self.join(&mut fold, joining)?;
        }
        self.points.clear();
        series.decode_head(self.zstd, &mut self.points)?;
        fold.samples(&self.points)?;
        fold.close();
        self.join(&mut fold, joining)
    }

    /// Adds a series' closed buckets to its group's: a bucket new to the
    /// group counts against the answer's bound, and what each holds against
    /// the store's memory.
    fn join(&mut self, fold: &mut Buckets<'_>, joining: &mut Joining<'_>) -> Result<()> {
        for bucket in fold.closed.drain(..) {
            let mut more = 0;
            if !joining.holds(bucket.at) {
                self.budget.take_answer(1)?;
                more += BUCKET_HELD;
            }
            more += joining.join(bucket)? as u64;
            if more > 0 {
                self.held.grow(more, "metrics: an aggregate's buckets")?;
            }
        }
        Ok(())
    }
}

/// One group's buckets from series a program holds rather than a store: each
/// folded and joined as a query's series are, in the order a query takes them.
pub(super) fn count_held(shape: &Shape, members: &mut [Held], window: Window, asked: &Asked) -> Result<Vec<Bucket>> {
    members.sort_by_cached_key(|member| shape.order_of(&member.found));
    let mut joining = Joining::new(shape);
    for member in members.iter() {
        joining.begin(&member.found)?;
        let mut fold = Buckets::over(shape, &member.found, window, asked);
        fold.samples(&member.points).map_err(|error| error.within(&member.found.kept))?;
        fold.close();
        for bucket in fold.closed.drain(..) {
            joining.join(bucket)?;
        }
    }
    joining.answer()
}

/// A group's buckets being joined, and what the series being folded gives
/// them.
struct Joining<'s> {
    shape: &'s Shape,
    joined: BTreeMap<i64, Joined>,
    part: Part,
    /// The bound or the interval of a timer's spread the series counts.
    counts: Option<Counts>,
    /// The member of a timer's spread being joined, by its labels.
    member: Option<Labels>,
    /// How many samples the member's `+Inf` has in each bucket, by where the
    /// bucket begins: none where it counted no value, and the member takes
    /// no part.
    infinity: BTreeMap<i64, Option<u64>>,
}

/// What a series of a timer's spread counts.
#[derive(Clone, Copy, Debug)]
enum Counts {
    /// The values at most a bound, `+Inf` every value.
    AtMost(f64),
    /// The values of one interval of an exponential grid.
    Within(Bin),
}

impl<'s> Joining<'s> {
    fn new(shape: &'s Shape) -> Joining<'s> {
        Joining {
            shape,
            joined: BTreeMap::new(),
            part: Part::Own,
            counts: None,
            member: None,
            infinity: BTreeMap::new(),
        }
    }

    /// Takes the next series: what it is to the query, and for a timer's
    /// spread its member and what it counts.
    fn begin(&mut self, found: &Found) -> Result<()> {
        self.part = self.shape.part(found);
        self.counts = None;
        if !self.shape.spreads(found) {
            return Ok(());
        }
        let mut member = found.kept.labels();
        let (le, bin) = (member.remove("le"), member.remove(BIN));
        if self.member.as_ref() != Some(&member) {
            self.member = Some(member);
            self.infinity.clear();
        }
        self.counts = Some(match (le, bin) {
            (Some(le), None) => {
                let bound = bound_of(&le).ok_or_else(|| Error::invalid(format!("a bucket's le {le:?}, no bound")))?;
                Counts::AtMost(bound)
            }
            (None, Some(bin)) => Counts::Within(
                Bin::parse(&bin).ok_or_else(|| Error::corrupt(format!("an interval {bin:?} of no grid")))?,
            ),
            _ => return Err(Error::invalid("a histogram's bucket without its bound, `le`")),
        });
        Ok(())
    }

    fn holds(&self, at: i64) -> bool {
        self.joined.contains_key(&at)
    }

    /// Joins a series' closed bucket into its group's, and gives the bytes
    /// that holds more.
    fn join(&mut self, bucket: Open) -> Result<usize> {
        let at = bucket.at;
        let part = self.part;
        let joined = self.joined.entry(at).or_insert_with(|| Joined::over(&bucket));
        if joined.passes_over(&bucket) {
            if matches!(self.counts, Some(Counts::AtMost(bound)) if bound == f64::INFINITY) {
                // a +Inf of NaN alone counted no value: the member takes no part here
                self.infinity.insert(at, None);
            }
            return Ok(0);
        }
        Ok(match self.counts {
            None => joined.join(bucket, self.shape.op(), part),
            Some(Counts::AtMost(bound)) if bound == f64::INFINITY => {
                self.infinity.insert(at, bucket.counted().then_some(bucket.samples));
                joined.join_infinity(&bucket, part)
            }
            Some(Counts::AtMost(bound)) => match self.infinity.get(&at) {
                None => {
                    let at = rfc3339(at);
                    return Err(Error::invalid(format!(
                        "a histogram's buckets without `+Inf` in the bucket at {at}: its values are not all counted"
                    )));
                }
                Some(None) => joined.join_bound(&bucket, bound, false),
                Some(Some(samples)) => joined.join_bound(&bucket, bound, *samples == bucket.samples),
            },
            Some(Counts::Within(bin)) => joined.join_bin(&bucket, bin, part),
        })
    }

    /// The group's buckets in the order of their times, those an `op` has
    /// nothing to take from left out.
    fn answer(self) -> Result<Vec<Bucket>> {
        let mut buckets = Vec::with_capacity(self.joined.len());
        for (at, mut joined) in self.joined {
            buckets.extend(joined.answer(at, self.shape)?);
        }
        Ok(buckets)
    }
}

/// One series' samples counted into its buckets, in the order of their
/// times.
struct Buckets<'a> {
    shape: &'a Shape,
    /// What its buckets keep of its samples.
    op: Op,
    kind: Kind,
    window: Window,
    /// Where the query's range begins: where the name's `keep` does when the
    /// query says no start.
    range_from: i64,
    /// Retention has taken samples of the series, or hides some.
    trimmed: bool,
    /// The store's clock, as the query read it.
    now: i64,
    open: Option<Open>,
    /// Its last sample so far, which the next bucket's first step begins at;
    /// with `skip_nan` its last but a NaN.
    carried: Option<Point>,
    /// A NaN passed over before the range came with no sample before it, so
    /// that where the first step begins is not known.
    carried_nan: bool,
    /// Whether a sample of the range has come: until one does, what is
    /// carried came from before it and was not checked.
    entered: bool,
    newest: Option<i64>,
    closed: Vec<Open>,
}

impl<'a> Buckets<'a> {
    fn new(shape: &'a Shape, series: &Taken, asked: &Asked) -> Buckets<'a> {
        Buckets { trimmed: series.trimmed, ..Buckets::over(shape, &series.found, series.window, asked) }
    }

    /// A fold of a series no retention has taken samples of.
    fn over(shape: &'a Shape, found: &Found, window: Window, asked: &Asked) -> Buckets<'a> {
        Buckets {
            shape,
            op: shape.series_op(found),
            kind: found.kind,
            window,
            range_from: if asked.from == i64::MIN { window.cutoff } else { asked.from },
            trimmed: false,
            now: asked.now,
            open: None,
            carried: None,
            carried_nan: false,
            entered: false,
            newest: None,
            closed: Vec::new(),
        }
    }

    /// Counts samples in the order of their times. The one that opens a
    /// bucket is checked against the range and the bucket found for it; those
    /// after it up to the bucket's end need neither, which is nearly every
    /// sample of a chart: checking each against the range and finding its
    /// bucket again took more than counting it.
    fn samples(&mut self, points: &[Point]) -> Result<()> {
        let mut rest = points;
        while let Some((first, after)) = rest.split_first() {
            self.sample(*first)?;
            rest = &after[self.run(after)..];
        }
        Ok(())
    }

    /// Counts the samples at the start of `points` that lie in the open
    /// bucket and that every aggregate takes, and says how many they were:
    /// the first that ends the bucket, breaks the order of the times, or is
    /// no finite value a counter may have, is left to [`Buckets::sample`].
    fn run(&mut self, points: &[Point]) -> usize {
        let (Some(open), Some(mut newest)) = (self.open.as_mut(), self.newest) else { return 0 };
        let (op, counts) = (self.op, self.kind != Kind::Gauge);
        let mut taken = 0;
        for point in points {
            let refused = !point.value.is_finite() || (counts && point.value < 0.0);
            if !open.ends_after(point.at) || point.at <= newest || refused {
                break;
            }
            open.add(point.value, op);
            newest = point.at;
            taken += 1;
        }
        if let Some(last) = points[..taken].last() {
            (self.newest, self.carried) = (Some(last.at), Some(*last));
        }
        taken
    }

    fn sample(&mut self, point: Point) -> Result<()> {
        if point.at >= self.window.to {
            return Ok(());
        }
        if point.at < self.window.cutoff {
            // one its name keeps no longer, not out of the file yet
            self.trimmed = true;
            return Ok(());
        }
        self.follows(point.at)?;
        let passed_over = point.value.is_nan() && self.shape.skips_nan();
        if point.at < self.window.from {
            // before the range: the first step of its first bucket begins at the newest such
            if passed_over {
                // the finite sample before it may lie in what the snapshot did not take
                self.carried_nan |= self.carried.is_none();
            } else {
                (self.carried, self.carried_nan) = (Some(point), false);
            }
            return Ok(());
        }
        self.reach()?;
        if passed_over {
            // a step goes from the sample before it to the one after
            self.enter(point.at).pass_over();
            return Ok(());
        }
        self.check(point)?;
        let op = self.op;
        self.enter(point.at).add(point.value, op);
        self.carried = Some(point);
        Ok(())
    }

    /// A block answered from its directory: one before the range, of which
    /// only the last sample counts, or one inside a bucket.
    fn block(&mut self, block: &Block) -> Result<()> {
        self.follows(block.times.start)?;
        self.newest = Some(block.times.end);
        let last = Point { at: block.times.end, value: block.summary.last };
        if last.at < self.window.from {
            (self.carried, self.carried_nan) = (Some(last), false);
            return Ok(());
        }
        self.reach()?;
        let op = self.op;
        self.enter(block.times.start).add_block(block, op)?;
        self.carried = Some(last);
        Ok(())
    }

    fn follows(&mut self, at: i64) -> Result<()> {
        if self.newest.is_some_and(|newest| at <= newest) {
            return Err(Error::corrupt("samples out of the order of their times"));
        }
        self.newest = Some(at);
        Ok(())
    }

    /// Refuses a sample no aggregate takes: none takes a value for a missing
    /// one, unless it passes NaN over, nor a counter below zero for a count.
    fn check(&self, point: Point) -> Result<()> {
        let refused = if !point.value.is_finite() {
            "an aggregate over a NaN or an infinity"
        } else if self.kind != Kind::Gauge && point.value < 0.0 {
            "an aggregate over a counter below zero"
        } else {
            return Ok(());
        };
        Err(Error::invalid(refused).within(format!("sample at {}", rfc3339(point.at))))
    }

    /// Reaches the range: of the samples before it only the newest counts,
    /// as where a first step begins, so it alone is checked.
    fn reach(&mut self) -> Result<()> {
        let first = !std::mem::replace(&mut self.entered, true);
        match self.carried {
            Some(before) if first && Shape::steps(self.op) => self.check(before),
            _ => Ok(()),
        }
    }

    /// The open bucket once it is the one that holds `at`, the one before it
    /// closed. A bucket's first step begins at the sample the series carried
    /// into it.
    fn enter(&mut self, at: i64) -> &mut Open {
        // times only grow, so a sample before the open bucket's end is in it:
        // finding a calendar's bucket for each sample cost more than counting it
        if self.open.as_ref().is_some_and(|open| !open.ends_after(at)) {
            self.close();
        }
        let key = match &self.open {
            Some(open) => open.at,
            None => self.shape.bucket_of(at, self.range_from),
        };
        let (shape, window, range_from, steps) = (self.shape, self.window, self.range_from, Shape::steps(self.op));
        let (trimmed, carried_nan, before, now) = (self.trimmed, self.carried_nan, self.carried, self.now);
        self.open.get_or_insert_with(|| {
            let span = shape.span(key, range_from, window.to);
            let mut open = Open::new(key, span);
            open.partial = shape.cuts(key, span, window.cutoff, now);
            match before {
                Some(before) if steps => {
                    open.step_from(before.value);
                    open.gap = shape.gap(before.at, key, span);
                }
                // the step into a series' oldest sample began at one retention took, or after a NaN
                None if steps => open.partial |= trimmed || carried_nan,
                _ => {}
            }
            open
        })
    }

    fn close(&mut self) {
        self.closed.extend(self.open.take().map(Open::settled));
    }
}
