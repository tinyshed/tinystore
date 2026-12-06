//! The series of a read or of `latest` as a walk passes them: a series a
//! stretch in the order of their ids, found a part at a time in the snapshot
//! that reads them, so that a call holds no list of every series it finds.
//!
//! ```text
//! a snapshot     find the next series ─► their rows ─► their payloads, a statement ─► the walk
//!                └──────── again, until the snapshot's room is full or no series is left ────┘
//! ```
//!
//! A page takes each series as far as it has room: a group's directory and
//! a block's payload only once the page reaches them, and it stops at the
//! part that would pass its `limit`. The walk's fold cuts the page at the
//! sample, and the next page begins where either stopped.

use std::cell::RefCell;

use rusqlite::Connection;

use super::walked::{Ahead, Spent};
use super::{Reading, Taken, Want};
use crate::Result;
use crate::compress::frame::Zstd;
use crate::metrics::budget::Budget;
use crate::metrics::engine::Engine;
use crate::metrics::matching::{self, Found};
use crate::metrics::page::Place;
use crate::metrics::query::Asked;
use crate::metrics::timer;
use crate::sqlite::File;
use crate::walk::fold::{Source, Stretch, Weighs};

/// The series one statement finds for a walk, whose labels it reads together.
const FOUND_AT_ONCE: usize = 1000;

/// The series a read or `latest` finds, in the order of their ids.
pub(in crate::metrics) struct Sampled<'a> {
    engine: &'a Engine,
    asked: &'a Asked,
    want: Want<'a>,
    /// A page's samples at most; none for a call that takes every series whole.
    limit: Option<usize>,
    /// The first series the walk passes, and where it is read from.
    first: Place,
    /// The bytes of samples one snapshot of the walk takes, and those one
    /// statement copies ahead of it.
    room: (usize, usize),
    /// What the snapshots read so far.
    counted: RefCell<Budget>,
    /// Where a page stopped taking: the part its `limit` left for the next.
    stopped: RefCell<Option<Place>>,
    /// A series whose bytes no longer read, to suspend once the walk ended.
    met: RefCell<Option<(i64, String)>>,
}

impl Weighs for Taken {
    /// The samples' bytes copied: its head and the payloads it decodes.
    fn bytes(&self) -> usize {
        let payloads = self.blocks.iter().filter(|part| !part.whole).map(|part| part.block.body.len());
        payloads.sum::<usize>() + self.head.as_ref().map_or(0, |head| head.bytes.len())
    }
}

impl<'a> Sampled<'a> {
    /// The series of `asked`: with a page, from where it begins and as far
    /// as its `limit` reaches.
    pub(in crate::metrics) fn new(
        engine: &'a Engine,
        asked: &'a Asked,
        want: Want<'a>,
        page: Option<(usize, Place)>,
        room: (usize, usize),
    ) -> Sampled<'a> {
        let (limit, first) = match page {
            Some((limit, first)) => (Some(limit), first),
            None => (None, Place { series: i64::MIN, at: i64::MIN }),
        };
        let (counted, stopped, met) = (RefCell::new(Budget::default()), RefCell::new(None), RefCell::new(None));
        Sampled { engine, asked, want, limit, first, room, counted, stopped, met }
    }

    /// The walk of a plan: it counts what the call would read, and leaves
    /// every payload in the file.
    pub(in crate::metrics) fn planning(self) -> Sampled<'a> {
        Sampled { counted: RefCell::new(Budget::planning()), ..self }
    }

    /// What the walk read: the bytes it copied and the samples it decodes.
    pub(in crate::metrics) fn counted(&self) -> Budget {
        *self.counted.borrow()
    }

    /// Where a page stopped taking, none when it took the rest of the range.
    pub(in crate::metrics) fn stopped(&self) -> Option<Place> {
        *self.stopped.borrow()
    }

    /// Suspends the series a snapshot met no longer reading, once the walk
    /// ended, since a suspension writes.
    pub(in crate::metrics) fn suspend_met(&self) {
        if let Some((id, failure)) = self.met.borrow_mut().take() {
            // the walk's own error is what its caller needs
            self.engine.suspend(id, &failure).ok();
        }
    }

    fn series_from(
        &self,
        snapshot: &Connection,
        mut from: i64,
        zstd: &mut Zstd,
        each: &mut dyn FnMut(Stretch<'_, Self>) -> Result<bool>,
    ) -> Result<()> {
        let (mut counted, mut met) = (self.counted.borrow_mut(), self.met.borrow_mut());
        let mut reading =
            Reading { connection: snapshot, zstd, budget: &mut counted, clocks: Vec::new(), met: &mut met };
        let read_as = timer::read_as(snapshot, self.asked, self.want)?;
        let asked = read_as.as_ref().unwrap_or(self.asked);
        let mut ahead = Ahead::default();
        loop {
            let (found, beyond) = matching::find_part(snapshot, asked, from, FOUND_AT_ONCE)?;
            let stopped = self.rows_of(&mut reading, found, asked, &mut ahead)?;
            while !ahead.read.is_empty() {
                let mut copied = ahead.next_to_copy(self.room);
                reading.bodies(copied.iter_mut().map(|(_, taken)| taken).collect())?;
                let mut copied = copied.into_iter();
                while let Some((spent, taken)) = copied.next() {
                    let mut read = |taken: Taken| -> Result<Taken> { Ok(taken) };
                    if !each(Stretch { place: taken.found.id, kept: taken, read: &mut read })? {
                        // the walk took neither this series nor those read after it: the next snapshot counts them
                        let left = std::iter::once(spent).chain(copied.map(|(spent, _)| spent));
                        let left = left.chain(ahead.read.iter().map(|(spent, _)| *spent));
                        left.for_each(|spent| spent.back(reading.budget));
                        return Ok(());
                    }
                }
            }
            if stopped.is_some() {
                *self.stopped.borrow_mut() = stopped;
                return Ok(());
            }
            let Some(next) = beyond else { return Ok(()) };
            from = next;
        }
    }

    /// Reads the rows of `found` for the walk to take, and says where a page
    /// stopped taking, the series it stopped in the last read.
    fn rows_of(
        &self,
        reading: &mut Reading<'_, '_>,
        found: Vec<Found>,
        asked: &Asked,
        ahead: &mut Ahead<Taken>,
    ) -> Result<Option<Place>> {
        for found in found {
            let before = *reading.budget;
            let (taken, stopped) = match self.limit {
                None => (reading.series(self.engine, found, asked, self.want)?, None),
                Some(limit) => {
                    let at = if found.id == self.first.series { self.first.at } else { i64::MIN };
                    let mut taken = Taken::of(self.engine, found, asked, at);
                    let stopped = reading.fill_lazily(&mut taken, asked.now, limit);
                    let stopped = stopped.map_err(|error| reading.met(&taken.found, error))?;
                    (taken, stopped)
                }
            };
            let series = taken.found.id;
            ahead.read.push_back((Spent::since(&before, reading.budget), taken));
            if let Some(at) = stopped {
                return Ok(Some(Place { series, at }));
            }
        }
        Ok(None)
    }
}

impl Source for Sampled<'_> {
    /// A series' id.
    type Place = i64;
    type Kept = Taken;
    type Piece = Taken;

    fn file(&self) -> &File {
        &self.engine.file
    }

    fn scan(
        &self,
        snapshot: &Connection,
        from: Option<&i64>,
        each: &mut dyn FnMut(Stretch<'_, Self>) -> Result<bool>,
    ) -> Result<()> {
        let from = from.map_or(self.first.series, |last| last.saturating_add(1));
        let mut zstd = self.engine.codecs.take();
        let scanned = self.series_from(snapshot, from, &mut zstd, each);
        self.engine.codecs.give_back(zstd);
        scanned
    }
}
