//! `latest`: the newest sample of each series a query finds, when it has one
//! in the range, so that the range bounds how stale an answer may be. It
//! reads one small piece of each series however long the range: a chunk of
//! its head, or its newest block's directory.

use std::cell::RefCell;
use std::time::SystemTime;

use super::budget::Budget;
use super::codec::Point;
use super::engine::Engine;
use super::query::Asked;
use super::read::PATIENCE;
use super::series::Labels;
use super::snapshot::{Sampled, Taken, Want, decode_block};
use crate::Result;
use crate::clock::from_unix_millis;
use crate::compress::frame::Zstd;
use crate::walk::fold::{Fold, Keeps, run};

/// What one answer of `latest` holds of the store's memory beside its
/// labels.
const LATEST_HELD: u64 = 128;

/// A series' newest sample.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Latest {
    pub name: String,
    pub labels: Labels,
    pub at: SystemTime,
    pub value: f64,
}

impl Engine {
    /// The newest sample of every series the query finds, on a walk of
    /// them: any number of series, the answer held of the store's memory
    /// while it is built.
    pub(super) fn latest(&self, asked: &Asked) -> Result<Vec<Latest>> {
        let (bytes, room) = self.walk_room(0);
        let source = Sampled::new(self, asked, Want::Newest, None, bytes);
        let scratch = RefCell::new((Some(self.codecs.take()), Vec::new()));
        let newest = Newest { engine: self, scratch, answer: Vec::new() };
        let walked = run(&source, newest, room, &self.memory, "metrics: the newest samples");
        source.suspend_met();
        walked.map(|(answer, _)| answer)
    }

    /// `latest` of the series the query finds from the id `from` on, as many
    /// as a query finds, and the id the next part starts from when there are
    /// more: a part a snapshot, so that a name of any count of series is read
    /// whole.
    pub(super) fn latest_from(&self, asked: &Asked, from: i64) -> Result<(Vec<Latest>, Option<i64>)> {
        let mut budget = Budget::default();
        let (taken, next) = self.take_from(asked, Want::Newest, from, &mut budget)?;
        let _held = self.memory.reserve_for_read(budget.bytes as u64, "metrics: the newest samples", PATIENCE)?;
        let mut zstd = self.codecs.take();
        let mut points = Vec::new();
        let newest = taken.iter().filter_map(|series| self.newest_of(&mut zstd, series, &mut points).transpose());
        let answer: Result<Vec<Latest>> = newest.collect();
        self.codecs.give_back(zstd);
        answer.map(|answer| (answer, next))
    }

    /// A series' newest sample in its window, none when it has none there.
    fn newest_of(&self, zstd: &mut Zstd, series: &Taken, points: &mut Vec<Point>) -> Result<Option<Latest>> {
        let newest = newest(zstd, series, points).map_err(|error| self.met(&series.found, error))?;
        let kept = &series.found.kept;
        Ok(newest.map(|newest| Latest {
            name: kept.name().to_owned(),
            labels: kept.labels(),
            at: from_unix_millis(newest.at),
            value: newest.value,
        }))
    }
}

/// The newest samples of the series a walk passes, in the order of their
/// ids, which is the order a read gives series in.
struct Newest<'a> {
    engine: &'a Engine,
    /// A zstd context, given back at the end, and the samples of the piece
    /// being decoded.
    scratch: RefCell<(Option<Zstd>, Vec<Point>)>,
    answer: Vec<Latest>,
}

impl Drop for Newest<'_> {
    fn drop(&mut self) {
        if let Some(zstd) = self.scratch.get_mut().0.take() {
            self.engine.codecs.give_back(zstd);
        }
    }
}

impl Fold<Sampled<'_>> for Newest<'_> {
    type State = Option<Latest>;
    type Answer = Vec<Latest>;

    /// A series whose newest block ends in its window is answered from the
    /// block's directory, and one the snapshot took nothing of has none.
    fn kept(&self, kept: &Taken) -> Option<Option<Latest>> {
        let from_its_row = kept.head.is_none() && kept.blocks.first().is_none_or(|part| part.whole);
        from_its_row.then(|| self.fold_of(kept).ok()).flatten()
    }

    fn fold(&self, piece: Taken) -> Result<Option<Latest>> {
        self.fold_of(&piece)
    }

    fn join(&mut self, state: Option<Latest>, keeps: &mut Keeps<'_>) -> Result<()> {
        crate::cancel::check(|| "the newest samples".to_owned())?;
        let Some(latest) = state else { return Ok(()) };
        let labels: usize = latest.labels.iter().map(|(name, value)| name.len() + value.len()).sum();
        keeps.grow(LATEST_HELD + (latest.name.len() + labels) as u64)?;
        self.answer.push(latest);
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<Latest>> {
        Ok(std::mem::take(&mut self.answer))
    }
}

impl Newest<'_> {
    fn fold_of(&self, series: &Taken) -> Result<Option<Latest>> {
        let (zstd, points) = &mut *self.scratch.borrow_mut();
        let zstd = zstd.get_or_insert_with(|| self.engine.codecs.take());
        self.engine.newest_of(zstd, series, points)
    }
}

/// A series' newest sample in its window: its head's when the window touches
/// the head, since every block is older; else its newest block's, from the
/// directory alone when the block ends in the window.
fn newest(zstd: &mut Zstd, series: &Taken, points: &mut Vec<Point>) -> Result<Option<Point>> {
    points.clear();
    match series.blocks.first() {
        Some(part) if part.whole => {
            return Ok(Some(Point { at: part.block.times.end, value: part.block.summary.last }));
        }
        Some(part) => decode_block(zstd, &part.block, points)?,
        None => series.decode_head(zstd, points)?,
    }
    let window = series.window;
    Ok(points.iter().rev().find(|point| point.at >= window.from && point.at < window.to).copied())
}

#[cfg(test)]
#[path = "latest_tests.rs"]
mod tests;
