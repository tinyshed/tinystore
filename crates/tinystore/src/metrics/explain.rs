//! `explain`: what a `read` or an `aggregate` would read, and whether the
//! store's memory holds its answer, the one bound either meets. It walks
//! what the call would walk, the series, their directories and their heads,
//! and leaves every block's payload in the file, so that what a plan says
//! is what the call reads. What the call would answer it counts from the
//! times alone: a block's from its clock, and a head's chunk decoded only
//! where the range or a bucket cuts it.
//!
//! ```text
//! 30 days of 15-second samples, 40 series, every 1h
//!   avg    series 40, decoded 960         whole hours answer from their summaries
//!   read   series 40, decoded 6,912,000   exceeds: store memory, by a store of 128 MiB
//! ```

use std::cell::RefCell;
use std::collections::BTreeSet;

use super::aggregate::{Bucket, Shape};
use super::codec::Point;
use super::counting::Finding;
use super::engine::Engine;
use super::head;
use super::query::Asked;
use super::read::{SAMPLE_HELD, SERIES_HELD};
use super::snapshot::{Member, Sampled, Taken, Walked, Want};
use crate::Result;
use crate::compress::frame::Zstd;
use crate::limits::STORE_MEMORY;
use crate::walk::fold::{Fold, Keeps, Source, run};

/// What a call would read, and whether the store's memory holds its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Plan {
    /// The series the query finds.
    pub series: u64,
    /// The bytes the call reads from the file: directories, clocks, heads,
    /// and the payloads of the blocks it decodes.
    pub bytes: u64,
    /// The samples the call decodes; a block answered from its summary
    /// decodes none.
    pub decoded: u64,
    /// The store's memory, when the call's answer whole is more than it
    /// holds: the call would fail `limit`, and its pages, with `limit`,
    /// would answer.
    pub exceeds: Option<Exceeds>,
}

/// A bound a call would stop at, as its `limit` error would name it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Exceeds {
    /// `store memory`.
    pub limit: &'static str,
    /// The bytes the call's answer would hold.
    pub wanted: u64,
    /// The store's memory.
    pub bound: u64,
}

impl Engine {
    /// The plan of a read, or of the aggregate of `shape`.
    pub(super) fn explain(&self, asked: &Asked, shape: Option<&Shape>) -> Result<Plan> {
        let Some(shape) = shape else { return self.explain_read(asked) };
        let finding = self.found_groups(asked, shape, None)?;
        let (bytes, room) = self.walk_room(finding.held());
        let stretch = (i64::MIN, asked.to);
        let source = Walked::new(self, asked, Want::Buckets(shape), &finding.series, stretch, bytes).planning();
        let planned = Buckets { asked, shape, finding: &finding, zstd: self.zstd(), group: None, answered: 0 };
        let walked = run(&source, planned, room, &self.memory, "metrics: a plan");
        source.suspend_met();
        let (buckets, _) = walked?;
        let (series, read) = (finding.series.len() as u64, source.counted());
        Ok(self.plan(series, (read.bytes, read.decoded), buckets.saturating_mul(Bucket::HELD)))
    }

    fn explain_read(&self, asked: &Asked) -> Result<Plan> {
        let (bytes, room) = self.walk_room(0);
        let source = Sampled::new(self, asked, Want::Samples, None, bytes).planning();
        let planned = Samples { zstd: self.zstd(), series: 0, held: 0 };
        let walked = run(&source, planned, room, &self.memory, "metrics: a plan");
        source.suspend_met();
        let ((series, held), _) = walked?;
        let read = source.counted();
        Ok(self.plan(series, (read.bytes, read.decoded), held))
    }

    /// A zstd context of the engine's, given back when a plan's fold ends.
    fn zstd(&self) -> Scratch<'_> {
        Scratch { engine: self, zstd: RefCell::new(Some(self.codecs.take())) }
    }

    fn plan(&self, series: u64, (bytes, decoded): (usize, usize), held: u64) -> Plan {
        let bound = self.memory.limit();
        let exceeds = (held > bound).then_some(Exceeds { limit: STORE_MEMORY.name, wanted: held, bound });
        Plan { series, bytes: bytes as u64, decoded: decoded as u64, exceeds }
    }
}

/// A zstd context a plan decodes a head's cut chunk with.
struct Scratch<'a> {
    engine: &'a Engine,
    zstd: RefCell<Option<Zstd>>,
}

impl Scratch<'_> {
    fn with<T>(&self, run: impl FnOnce(&mut Zstd) -> T) -> T {
        let mut zstd = self.zstd.borrow_mut();
        run(zstd.get_or_insert_with(|| self.engine.codecs.take()))
    }
}

impl Drop for Scratch<'_> {
    fn drop(&mut self) {
        if let Some(zstd) = self.zstd.get_mut().take() {
            self.engine.codecs.give_back(zstd);
        }
    }
}

/// A read's plan: the series that answer a sample, and what their samples
/// and labels would hold of the store's memory.
struct Samples<'a> {
    zstd: Scratch<'a>,
    series: u64,
    held: u64,
}

impl Fold<Sampled<'_>> for Samples<'_> {
    /// What a series would hold in the answer; none when it answers no
    /// sample.
    type State = Option<u64>;
    type Answer = (u64, u64);

    fn kept(&self, _: &Taken) -> Option<Option<u64>> {
        None
    }

    fn fold(&self, piece: Taken) -> Result<Option<u64>> {
        let samples = self.zstd.with(|zstd| samples_answered(zstd, &piece))? as u64;
        let labels = piece.found.kept.bytes() as u64;
        Ok((samples > 0).then_some(SERIES_HELD + labels + SAMPLE_HELD * samples))
    }

    fn join(&mut self, state: Option<u64>, _: &mut Keeps<'_>) -> Result<()> {
        crate::cancel::check(|| "a plan".to_owned())?;
        self.series += 1;
        self.held += state.unwrap_or(0);
        Ok(())
    }

    fn finish(self) -> Result<(u64, u64)> {
        Ok((self.series, self.held))
    }
}

/// An aggregate's plan: the buckets its groups would answer, a group's
/// counted while its series pass, as the walk joins them.
struct Buckets<'a> {
    asked: &'a Asked,
    shape: &'a Shape,
    finding: &'a Finding,
    zstd: Scratch<'a>,
    /// The group whose series are passing, and the buckets they open.
    group: Option<(usize, BTreeSet<i64>)>,
    answered: u64,
}

impl<'a> Fold<Walked<'a>> for Buckets<'a> {
    /// A series' place among those found, and where its buckets begin.
    type State = (usize, Vec<i64>);
    type Answer = u64;

    fn kept(&self, _: &<Walked<'a> as Source>::Kept) -> Option<(usize, Vec<i64>)> {
        None
    }

    fn fold(&self, piece: Member) -> Result<(usize, Vec<i64>)> {
        let buckets = self.zstd.with(|zstd| buckets_answered(zstd, &piece.taken, self.asked, self.shape))?;
        Ok((piece.at, buckets))
    }

    fn join(&mut self, (at, buckets): (usize, Vec<i64>), _: &mut Keeps<'_>) -> Result<()> {
        crate::cancel::check(|| "a plan".to_owned())?;
        let group = self.finding.group_at(at);
        if self.group.as_ref().is_some_and(|(open, _)| *open != group) {
            self.answered += self.group.take().map_or(0, |(_, opened)| opened.len() as u64);
        }
        self.group.get_or_insert_with(|| (group, BTreeSet::new())).1.extend(buckets);
        Ok(())
    }

    fn finish(self) -> Result<u64> {
        Ok(self.answered + self.group.map_or(0, |(_, opened)| opened.len() as u64))
    }
}

/// The samples of a series in its window: a block or a head's chunk inside
/// it counted whole, one the window cuts by its times.
fn samples_answered(zstd: &mut Zstd, series: &Taken) -> Result<usize> {
    let window = series.window;
    let within = |at: i64| at >= window.from && at < window.to;
    let mut count = 0;
    for part in &series.blocks {
        let times = &part.block.times;
        if within(times.start) && within(times.end) {
            count += times.count;
        } else {
            times.walk(|_, at| count += usize::from(within(at)))?;
        }
    }
    let mut points = Vec::new();
    for chunk in series.head_chunks()? {
        if within(chunk.head.start) && within(chunk.head.end) {
            count += chunk.head.count;
            continue;
        }
        decode_chunk(zstd, chunk, &mut points)?;
        count += points.iter().filter(|point| within(point.at)).count();
    }
    Ok(count)
}

/// Where each bucket a series' samples fall in begins, as an aggregate's
/// fold opens them: a block answered whole in the bucket of its first
/// sample, and a run inside the window and one bucket in that bucket; any
/// other by the times of its samples in the window.
fn buckets_answered(zstd: &mut Zstd, series: &Taken, asked: &Asked, shape: &Shape) -> Result<Vec<i64>> {
    let window = series.window;
    let range_from = if asked.from == i64::MIN { window.cutoff } else { asked.from };
    let within = |at: i64| at >= window.from && at < window.to;
    let bucket = |at: i64| shape.bucket_of(at, range_from);
    let one_bucket = |start: i64, end: i64| within(start) && within(end) && bucket(start) == bucket(end);
    let mut buckets = Vec::new();
    let mut note = |at: i64| {
        if within(at) && buckets.last() != Some(&bucket(at)) {
            buckets.push(bucket(at));
        }
    };
    for part in &series.blocks {
        let times = &part.block.times;
        // a block answered whole before the window, where a first step begins, opens no bucket
        if part.whole || one_bucket(times.start, times.end) {
            note(times.start);
        } else {
            times.walk(|_, at| note(at))?;
        }
    }
    let mut points = Vec::new();
    for chunk in series.head_chunks()? {
        if one_bucket(chunk.head.start, chunk.head.end) {
            note(chunk.head.start);
            continue;
        }
        decode_chunk(zstd, chunk, &mut points)?;
        points.iter().for_each(|point| note(point.at));
    }
    Ok(buckets)
}

fn decode_chunk(zstd: &mut Zstd, chunk: head::Chunk<'_>, points: &mut Vec<Point>) -> Result<()> {
    points.clear();
    head::decode(zstd, &[chunk], i64::MIN, i64::MAX, points)
}

#[cfg(test)]
#[path = "explain_tests.rs"]
mod tests;
