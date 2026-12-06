//! An aggregate counted as a walk passes its series: every series the query
//! finds, put in the order their groups join them; each series' buckets from
//! what one snapshot gave of it; a group closed once a series of the next
//! comes.
//!
//! ```text
//! find every series ─► order them by group ─► walk: a series ─► its buckets ─► its group's
//!                                                   a snapshot's room of them at a time
//! ```
//!
//! However many series a query finds and however many samples they hold, the
//! store's memory holds the series found, one snapshot's room of their
//! bytes, and the buckets of the group being joined.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::mem::size_of;

use super::{BUCKET_HELD, Buckets, Joining};
use crate::Result;
use crate::compress::frame::Zstd;
use crate::limits::SNAPSHOT_MILLIS;
use crate::metrics::aggregate::{Bucket, Shape};
use crate::metrics::bucket::Open;
use crate::metrics::budget::Budget;
use crate::metrics::codec::Point;
use crate::metrics::engine::Engine;
use crate::metrics::matching::{self, Found};
use crate::metrics::query::Asked;
use crate::metrics::read::PATIENCE;
use crate::metrics::series::Labels;
use crate::metrics::snapshot::{AHEAD, Member, Taken, Walked, Want, Window, decode_block};
use crate::metrics::timer;
use crate::walk::fold::{Counted, Fold, Keeps, Room, run, share};

/// What one snapshot of a walk copies of samples before the next: a week of
/// a thousand series a minute apart is two or three of them.
const ROOM: Room = Room { bytes: 4 << 20, time: std::time::Duration::from_millis(SNAPSHOT_MILLIS.bound), beside: 0 };

/// What a series found holds of the store's memory beside its labels.
const SERIES_HELD: usize = size_of::<Found>() + size_of::<usize>();
/// What an aggregate reserves for the series it finds before it finds one,
/// waiting for it as long as the store's patience.
const FOUND_FIRST: u64 = 64 << 10;

/// The series an aggregate found, in the order it joins them: a group after
/// another by name and labels, a timer's spread a member at a time.
pub(in crate::metrics) struct Finding {
    pub(in crate::metrics) groups: Vec<(String, Labels)>,
    pub(in crate::metrics) series: Vec<Found>,
    /// The group each series falls in, by its place among `groups`.
    group_of: Vec<usize>,
    /// What the series hold of memory, which each walk of them reserves
    /// with its room.
    held: u64,
}

impl Finding {
    /// The series of the groups from `first` up to `end`, which lie
    /// together, and where the first of them lies among the series.
    /// The group a series falls in, by the series' place among them.
    pub(in crate::metrics) fn group_at(&self, series: usize) -> usize {
        self.group_of[series]
    }

    /// What the series hold of memory, which a walk of them reserves.
    pub(in crate::metrics) fn held(&self) -> u64 {
        self.held
    }

    pub(in crate::metrics) fn members(&self, first: usize, end: usize) -> (usize, &[Found]) {
        let from = self.group_of.partition_point(|of| *of < first);
        let to = self.group_of.partition_point(|of| *of < end);
        (from, &self.series[from..to])
    }
}

/// One group counted over a walk's stretch of the range: its buckets with a
/// value, and the window of its series whose range begins first, which says
/// what retention keeps of the group.
pub(in crate::metrics) struct GroupCounted {
    pub(in crate::metrics) group: usize,
    pub(in crate::metrics) buckets: Vec<Bucket>,
    pub(in crate::metrics) kept: Window,
}

/// What a walk of an aggregate read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::metrics) struct Cost {
    /// The series answered from their directories alone, and those read.
    pub(in crate::metrics) kept: usize,
    pub(in crate::metrics) read: usize,
    /// The bytes of samples copied: heads, and the payloads of blocks decoded.
    pub(in crate::metrics) bytes: usize,
    pub(in crate::metrics) decoded: usize,
    /// The statements that copied payloads.
    pub(in crate::metrics) copies: usize,
    pub(in crate::metrics) snapshots: usize,
}

impl Cost {
    fn of(counted: Counted, read: Budget) -> Cost {
        let Counted { kept, read: copied, bytes, snapshots } = counted;
        Cost { kept, read: copied, bytes, decoded: read.decoded, copies: read.copies, snapshots }
    }

    pub(in crate::metrics) fn add(&mut self, more: Cost) {
        self.kept += more.kept;
        self.read += more.read;
        self.bytes += more.bytes;
        self.decoded += more.decoded;
        self.copies += more.copies;
        self.snapshots += more.snapshots;
    }
}

impl Engine {
    /// What a walk of series takes: the bytes of samples one snapshot of it
    /// copies and those one statement copies ahead of it, the less the less
    /// memory the store has; and the room the walk reserves for them, with
    /// what its caller holds `beside`.
    pub(in crate::metrics) fn walk_room(&self, beside: u64) -> ((usize, usize), Room) {
        let bytes = ROOM.bytes.min(share(&self.memory));
        let ahead = AHEAD.min(bytes / 4);
        ((bytes, ahead), Room { beside: beside + ahead as u64, ..ROOM })
    }

    /// Every series an aggregate finds, from one read of the file, in the
    /// order their groups join them; with `begins`, those of the groups from
    /// it on, where a page begins. Each is checked against the `op`.
    pub(in crate::metrics) fn found_groups(
        &self,
        asked: &Asked,
        shape: &Shape,
        begins: Option<&(String, Labels)>,
    ) -> Result<Finding> {
        // The first series found wait for the store's memory, as a read's room does, so that an aggregate
        // asked while the memory is taken waits its turn; past them it holds what is free or fails.
        let first = FOUND_FIRST.min(self.memory.limit() / 64);
        let mut held = self.memory.reserve_for_read(first, "metrics: an aggregate's series", PATIENCE)?;
        let mut found_hold = 0_u64;
        let mut groups: BTreeMap<(String, Labels), Vec<Found>> = BTreeMap::new();
        self.file.read(|connection| {
            let read_as = timer::read_as(connection, asked, Want::Buckets(shape))?;
            matching::find_every(connection, read_as.as_ref().unwrap_or(asked), |found| {
                crate::cancel::check(|| "an aggregate".to_owned())?;
                for series in found {
                    shape.check(&series)?;
                    let group = shape.group_of(&series).map_err(|error| error.within(&series.kept))?;
                    if begins.is_some_and(|begins| group < *begins) {
                        continue;
                    }
                    found_hold += (SERIES_HELD + series.kept.holds()) as u64;
                    held.grow(found_hold.saturating_sub(held.bytes()), "metrics: an aggregate's series")?;
                    groups.entry(group).or_default().push(series);
                }
                Ok(())
            })
        })?;
        // each walk of the series holds them from here on
        let mut finding = Finding { groups: Vec::new(), series: Vec::new(), group_of: Vec::new(), held: found_hold };
        for (group, mut members) in groups {
            members.sort_by_cached_key(|series| shape.order_of(series));
            finding.group_of.extend(std::iter::repeat_n(finding.groups.len(), members.len()));
            finding.series.extend(members);
            finding.groups.push(group);
        }
        Ok(finding)
    }

    /// The buckets of each group of `series`, which lie a group after
    /// another, over the stretch of the range from `stretch.0` on up to
    /// `stretch.1`; a group none of whose series the file still holds is
    /// left out.
    pub(in crate::metrics) fn count_walked(
        &self,
        (asked, shape): (&Asked, &Shape),
        finding: &Finding,
        (first, series): (usize, &[Found]),
        stretch: (i64, i64),
    ) -> Result<(Vec<GroupCounted>, Cost)> {
        let (bytes, room) = self.walk_room(finding.held);
        let source = Walked::new(self, asked, Want::Buckets(shape), series, stretch, bytes);
        let scratch = RefCell::new((Some(self.codecs.take()), Vec::new()));
        let groups =
            Groups { engine: self, shape, asked, finding, first, scratch, open: None, done: Vec::new(), answered: 0 };
        let walked = run(&source, groups, room, &self.memory, "metrics: an aggregate");
        source.suspend_met();
        let (done, counted) = walked?;
        Ok((done, Cost::of(counted, source.counted())))
    }
}

/// One series' closed buckets, as its group joins them.
pub(in crate::metrics) struct SeriesCounted {
    /// Its place among the series the walk passes.
    at: usize,
    window: Window,
    closed: Vec<Open>,
}

/// The group a walk is joining.
struct OpenGroup<'a> {
    group: usize,
    joining: Joining<'a>,
    kept: Window,
}

/// The groups of an aggregate being counted on a walk of their series.
struct Groups<'a> {
    engine: &'a Engine,
    shape: &'a Shape,
    asked: &'a Asked,
    finding: &'a Finding,
    /// Where the walk's first series lies among the finding's.
    first: usize,
    /// A zstd context, given back at the end, and the samples of the block
    /// or the head being counted.
    scratch: RefCell<(Option<Zstd>, Vec<Point>)>,
    open: Option<OpenGroup<'a>>,
    done: Vec<GroupCounted>,
    /// What the buckets of the groups done hold of the store's memory,
    /// beside those of the group being joined.
    answered: u64,
}

impl Drop for Groups<'_> {
    fn drop(&mut self) {
        if let Some(zstd) = self.scratch.get_mut().0.take() {
            self.engine.codecs.give_back(zstd);
        }
    }
}

impl<'a> Groups<'a> {
    /// One series counted into its buckets: its blocks, whole from their
    /// summaries or decoded, then its head.
    fn counted(&self, at: usize, series: &Taken) -> Result<SeriesCounted> {
        let (zstd, points) = &mut *self.scratch.borrow_mut();
        let zstd = zstd.get_or_insert_with(|| self.engine.codecs.take());
        let mut buckets = Buckets::new(self.shape, series, self.asked);
        for part in &series.blocks {
            if part.whole {
                buckets.block(&part.block)?;
            } else {
                points.clear();
                decode_block(zstd, &part.block, points)?;
                buckets.samples(points)?;
            }
        }
        points.clear();
        series.decode_head(zstd, points)?;
        buckets.samples(points)?;
        buckets.close();
        Ok(SeriesCounted { at, window: series.window, closed: buckets.closed })
    }

    /// Joins a series' buckets into its group's, what each holds reserved
    /// of the store's memory.
    fn joined(&mut self, group: usize, found: &Found, counted: SeriesCounted, keeps: &mut Keeps<'_>) -> Result<()> {
        let shape = self.shape;
        let open =
            self.open.get_or_insert_with(|| OpenGroup { group, joining: Joining::new(shape), kept: counted.window });
        if counted.window.from < open.kept.from {
            open.kept = counted.window;
        }
        open.joining.begin(found)?;
        for bucket in counted.closed {
            let mut more = 0;
            if !open.joining.holds(bucket.at) {
                more += BUCKET_HELD;
            }
            more += open.joining.join(bucket)? as u64;
            if more > 0 {
                keeps.grow(more)?;
            }
        }
        Ok(())
    }

    /// Closes the group being joined: its buckets are the answer's now, and
    /// go on being held as that.
    fn close(&mut self, keeps: Option<&mut Keeps<'_>>) -> Result<()> {
        let Some(open) = self.open.take() else { return Ok(()) };
        let buckets = open.joining.answer()?;
        self.answered += Bucket::HELD * buckets.len() as u64;
        if let Some(keeps) = keeps {
            keeps.shrink(self.answered);
        }
        self.done.push(GroupCounted { group: open.group, buckets, kept: open.kept });
        Ok(())
    }
}

impl Fold<Walked<'_>> for Groups<'_> {
    type State = SeriesCounted;
    type Answer = Vec<GroupCounted>;

    /// A series whose blocks all answer from their summaries, with no head
    /// in its window: its buckets with no sample read. One that fails is
    /// read, to fail where a suspension may be written.
    fn kept(&self, kept: &Member) -> Option<SeriesCounted> {
        if !kept.taken.reads_none() {
            return None;
        }
        self.counted(kept.at, &kept.taken).ok()
    }

    fn fold(&self, piece: Member) -> Result<SeriesCounted> {
        let counted = self.counted(piece.at, &piece.taken);
        counted.map_err(|error| self.engine.met(&piece.taken.found, error))
    }

    fn join(&mut self, state: SeriesCounted, keeps: &mut Keeps<'_>) -> Result<()> {
        crate::cancel::check(|| "an aggregate".to_owned())?;
        let finding = self.finding;
        let at = self.first + state.at;
        let (group, found) = (finding.group_of[at], &finding.series[at]);
        if self.open.as_ref().is_some_and(|open| open.group != group) {
            self.close(Some(keeps))?;
        }
        self.joined(group, found, state, keeps).map_err(|error| self.engine.met(found, error))
    }

    fn finish(mut self) -> Result<Self::Answer> {
        // the walk gives back what it held once it ends
        self.close(None)?;
        Ok(std::mem::take(&mut self.done))
    }
}

#[cfg(test)]
#[path = "walked_tests.rs"]
mod tests;
