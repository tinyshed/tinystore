//! `read`: the samples of each series a query finds, in its range, a series
//! after another in the order of their ids, on a walk: any number of series
//! and samples, a snapshot's room of their bytes at a time. Whole, the answer
//! is held of the store's memory while it is built; a page is `limit`
//! samples, and stops before what would pass them.

use std::cell::RefCell;

use super::budget::Budget;
use super::codec::Point;
use super::engine::Engine;
use super::page::{Paging, Place, Start};
use super::query::Asked;
use super::series::{Sample, Series};
use super::snapshot::{Sampled, Taken, Want, decode_block};
use crate::clock::from_unix_millis;
use crate::compress::frame::Zstd;
use crate::walk::fold::{Fold, Keeps, run};
use crate::{Error, Result, unix_millis};

/// What a read reserves of the store's memory for each sample it answers,
/// and for each series beside its labels.
pub(super) const SAMPLE_HELD: u64 = 32;
pub(super) const SERIES_HELD: u64 = 160;
pub(super) use crate::memory::PATIENCE;

/// The series of a read, and the place the page after them begins, none on
/// the last.
pub(super) type Page = (Vec<Series>, Option<Place>);

impl Engine {
    /// The series of a read, whole; or those of a page, and the place the
    /// page after it begins, none on the last. A page that holds no sample
    /// goes on from its `next`, as a walk of `next` would, so that only the
    /// last page may come back empty.
    pub(super) fn read(&self, asked: &Asked, paging: Option<&Paging>) -> Result<Page> {
        let Some(paging) = paging else { return self.read_walked(asked, None).map(|(read, _)| read) };
        let mut paging = paging.clone();
        loop {
            let began = paging.series_from();
            match self.read_walked(asked, Some(&paging))?.0 {
                // a next where the page began would read the same page for ever
                (series, Some(next)) if series.is_empty() && next != began => {
                    crate::cancel::check(|| "a read".to_owned())?;
                    paging.from = Start::Series(next);
                }
                page => return Ok(page),
            }
        }
    }

    /// The series of a read, whole, or those of a page, on one walk of the
    /// series the query finds, and what the walk read.
    pub(super) fn read_walked(&self, asked: &Asked, paging: Option<&Paging>) -> Result<(Page, Budget)> {
        let (bytes, room) = self.walk_room(0);
        let page = paging.map(|paging| (paging.limit, paging.series_from()));
        let source = Sampled::new(self, asked, Want::Samples, page, bytes);
        let scratch = RefCell::new((Some(self.codecs.take()), Vec::new()));
        let samples =
            Samples { engine: self, scratch, answer: Vec::new(), left: page.map(|(limit, _)| limit), cut: None };
        let walked = run(&source, samples, room, &self.memory, "metrics: a read");
        source.suspend_met();
        let ((series, cut), _) = walked?;
        Ok(((series, cut.or(source.stopped())), source.counted()))
    }
}

/// One series as a read answers it.
pub(super) struct SeriesRead {
    id: i64,
    /// Its samples in its window; none when it has none there.
    read: Option<Series>,
    /// A page stopped taking it before its window's end.
    more: bool,
    /// The bytes of its name and labels.
    labels: u64,
}

/// The series of a read, joined a series at a time on a walk of them.
struct Samples<'a> {
    engine: &'a Engine,
    /// A zstd context, given back at the end, and the samples of the series
    /// being decoded.
    scratch: RefCell<(Option<Zstd>, Vec<Point>)>,
    answer: Vec<Series>,
    /// The samples a page may still give; none for a read whole.
    left: Option<usize>,
    /// Where a page's `limit` cut a series: its first sample left out.
    cut: Option<Place>,
}

impl Drop for Samples<'_> {
    fn drop(&mut self) {
        if let Some(zstd) = self.scratch.get_mut().0.take() {
            self.engine.codecs.give_back(zstd);
        }
    }
}

impl Fold<Sampled<'_>> for Samples<'_> {
    type State = SeriesRead;
    type Answer = Page;

    /// A series the snapshot took nothing of has no sample to decode.
    fn kept(&self, kept: &Taken) -> Option<SeriesRead> {
        let empty = kept.blocks.is_empty() && kept.head.is_none();
        empty.then_some(SeriesRead { id: kept.found.id, read: None, more: kept.until < kept.window.to, labels: 0 })
    }

    /// Decodes what a snapshot took of one series and keeps its samples in
    /// its window, in the order of their times.
    fn fold(&self, piece: Taken) -> Result<SeriesRead> {
        let (zstd, points) = &mut *self.scratch.borrow_mut();
        let zstd = zstd.get_or_insert_with(|| self.engine.codecs.take());
        points.clear();
        let decoded = piece.blocks.iter().try_for_each(|part| decode_block(zstd, &part.block, points));
        let decoded = decoded.and_then(|()| piece.decode_head(zstd, points));
        decoded.and_then(|()| in_order(points)).map_err(|error| self.engine.met(&piece.found, error))?;
        let (more, labels) = (piece.until < piece.window.to, piece.found.kept.bytes() as u64);
        Ok(SeriesRead { id: piece.found.id, read: within(&piece, points), more, labels })
    }

    /// Adds a series to the answer, its samples reserved of the store's
    /// memory. A page takes its samples up to `limit`: the series it cuts
    /// says `more`, and the series after it are the next page's.
    fn join(&mut self, state: SeriesRead, keeps: &mut Keeps<'_>) -> Result<()> {
        crate::cancel::check(|| "a read".to_owned())?;
        let (Some(mut read), None) = (state.read, self.cut) else { return Ok(()) };
        read.more = state.more;
        if let Some(left) = &mut self.left {
            if read.samples.len() > *left {
                self.cut = Some(Place { series: state.id, at: unix_millis(read.samples[*left].at) });
                read.samples.truncate(*left);
                read.more = true;
            }
            *left -= read.samples.len();
        }
        if read.samples.is_empty() {
            return Ok(());
        }
        keeps.grow(SERIES_HELD + state.labels + SAMPLE_HELD * read.samples.len() as u64)?;
        self.answer.push(read);
        Ok(())
    }

    fn finish(mut self) -> Result<Self::Answer> {
        Ok((std::mem::take(&mut self.answer), self.cut))
    }
}

/// Refuses samples that a series' bytes gave out of the order of their
/// times.
fn in_order(points: &[Point]) -> Result<()> {
    if points.windows(2).any(|pair| pair[1].at <= pair[0].at) {
        return Err(Error::corrupt("samples out of the order of their times"));
    }
    Ok(())
}

/// A series' samples in its window, before where a page stopped taking it;
/// none when it has none there.
fn within(series: &Taken, points: &[Point]) -> Option<Series> {
    // The points are in order, so a search finds the window and its samples are allocated once.
    let first = points.partition_point(|point| point.at < series.window.from);
    let past = first + points[first..].partition_point(|point| point.at < series.until);
    let sample = |point: &Point| Sample { at: from_unix_millis(point.at), value: point.value };
    let within: Vec<Sample> = points[first..past].iter().map(sample).collect();
    if within.is_empty() {
        return None;
    }
    let kept = &series.found.kept;
    let mut read = Series::of(kept.name().to_owned(), series.found.kind);
    read.labels = kept.labels();
    read.samples = within;
    Some(read)
}
