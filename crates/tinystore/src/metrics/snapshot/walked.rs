//! The series a call found, as a walk passes them: a series a stretch, in
//! the order the call joins them, each from one snapshot of the file.
//!
//! ```text
//! series, a group after another   a ────  b ────  c ────  d ────  e ────
//! snapshots                       └ a room of bytes ────┘ └ the next ──┘
//! ```
//!
//! What a series' rows say of it is its state and its directories: a block
//! an aggregate answers from its summary keeps its payload in the file, so a
//! series whose blocks all are, with no head in its window, is answered with
//! no sample of it read. Any other has the payloads of the blocks it decodes
//! copied, and a statement a series cost a chart of a day a third of its
//! time: a snapshot reads its series' rows some series ahead, and copies
//! their payloads in one statement.
//!
//! No bound of a query ends a walk: it holds one snapshot's room of the
//! store's memory whatever it reads, and counts what it read.

use std::cell::RefCell;

use rusqlite::{Connection, OptionalExtension};

use super::{Reading, Taken, Want};
use crate::compress::frame::Zstd;
use crate::metrics::budget::Budget;
use crate::metrics::engine::{Engine, query_one};
use crate::metrics::matching::Found;
use crate::metrics::query::Asked;
use crate::sqlite::File;
use crate::walk::fold::{Source, Stretch, Weighs};
use crate::{Error, Result};

const HELD: &str = "select exists (select 1 from series where id = ?1)";
/// Where a series' packed samples from `?2` on begin at the earliest: at
/// `?2` when a group reaches across it, else where its next group begins.
const PACKED_FROM: &str = "select case
    when exists (select 1 from groups where series_id = ?1 and start_ts < ?2 and end_ts >= ?2) then ?2
    else (select min(start_ts) from groups where series_id = ?1 and start_ts >= ?2) end";
/// A series' head, when it holds a sample at `?2` or after.
const HEAD_FROM: &str = "select max(head_start, ?2) from series_state
    where series_id = ?1 and head_count > 0 and head_end >= ?2";

/// The series whose rows a snapshot reads before it copies their payloads,
/// and the bytes of samples they copy, at most: one more series may pass the
/// bytes. A walk holds [`AHEAD`] beside its room, since what is read ahead
/// is not the walk's until it takes it.
const SERIES_AHEAD: usize = 256;
pub(in crate::metrics) const AHEAD: usize = 64 << 10;

/// The series of a call in the order it joins them, over a stretch of its
/// range.
pub(in crate::metrics) struct Walked<'a> {
    engine: &'a Engine,
    asked: &'a Asked,
    want: Want<'a>,
    series: &'a [Found],
    /// Where a page goes on in the range, and where it ends: each series is
    /// read from the first, never before its own window, up to the second.
    stretch: (i64, i64),
    /// What the snapshots read so far.
    counted: RefCell<Budget>,
    /// A series whose bytes no longer read, to suspend once the walk ended.
    met: RefCell<Option<(i64, String)>>,
}

/// One series as a snapshot took it, and its place among the call's.
#[derive(Debug)]
pub(in crate::metrics) struct Member {
    pub(in crate::metrics) at: usize,
    pub(in crate::metrics) taken: Taken,
}

impl Weighs for Member {
    /// The samples' bytes copied: its head and the payloads it decodes.
    fn bytes(&self) -> usize {
        let payloads = self.taken.blocks.iter().filter(|part| !part.whole).map(|part| part.block.body.len());
        payloads.sum::<usize>() + self.taken.head.as_ref().map_or(0, |head| head.bytes.len())
    }
}

impl<'a> Walked<'a> {
    pub(in crate::metrics) fn new(
        engine: &'a Engine,
        asked: &'a Asked,
        want: Want<'a>,
        series: &'a [Found],
        stretch: (i64, i64),
    ) -> Walked<'a> {
        Walked {
            engine,
            asked,
            want,
            series,
            stretch,
            counted: RefCell::new(Budget::walking()),
            met: RefCell::new(None),
        }
    }

    /// What the walk read: the bytes it copied, directories and clocks among
    /// them, and the samples it decodes.
    pub(in crate::metrics) fn counted(&self) -> Budget {
        *self.counted.borrow()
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
        first: usize,
        zstd: &mut Zstd,
        each: &mut dyn FnMut(Stretch<'_, Self>) -> Result<bool>,
    ) -> Result<()> {
        let (mut counted, mut met) = (self.counted.borrow_mut(), self.met.borrow_mut());
        let mut reading =
            Reading { connection: snapshot, zstd, budget: &mut counted, clocks: Vec::new(), met: &mut met };
        let mut next = first;
        while next < self.series.len() {
            let mut ahead = self.ahead(&mut reading, &mut next)?;
            reading.bodies(ahead.iter_mut().map(|(_, member)| &mut member.taken).collect())?;
            for (before, member) in ahead {
                let mut read = |member: Member| -> Result<Member> { Ok(member) };
                if !each(Stretch { place: member.at, kept: member, read: &mut read })? {
                    // the walk took neither this series nor those read after it: the next snapshot counts them
                    *reading.budget = before;
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// The series from `next` on whose payloads one statement copies, each
    /// with what the walk had counted before it: their rows read, as many
    /// series as copy [`AHEAD`] bytes of samples together.
    fn ahead(&self, reading: &mut Reading<'_, '_>, next: &mut usize) -> Result<Vec<(Budget, Member)>> {
        let (mut members, mut bytes) = (Vec::new(), 0);
        while *next < self.series.len() && members.len() < SERIES_AHEAD && bytes < AHEAD {
            let (at, before) = (*next, *reading.budget);
            *next += 1;
            let found = &self.series[at];
            if let Some(taken) = reading.walked(self.engine, found, self.asked, self.stretch, self.want)? {
                bytes += taken.copies();
                members.push((before, Member { at, taken }));
            }
        }
        Ok(members)
    }
}

impl Engine {
    /// A time before which none of `series` holds a sample of the query's
    /// range from `from` on, read from their rows alone: where the first
    /// group or head that reaches `from` begins. None when none begins
    /// before `to`. A page goes straight to it over a stretch without
    /// samples, whatever the stretch's length.
    pub(in crate::metrics) fn sampled_from(
        &self,
        asked: &Asked,
        series: &[Found],
        (from, to): (i64, i64),
    ) -> Result<Option<i64>> {
        self.file.read(|connection| {
            let mut earliest = None::<i64>;
            for found in series {
                let from = super::Window::of(self, found, asked, from).from;
                let packed: Option<i64> =
                    query_one(connection, PACKED_FROM, [found.id, from], "find a series' groups")?;
                let failed = |error| crate::sqlite::sql_error("read a series' state", error);
                let head: Option<i64> = connection
                    .prepare_cached(HEAD_FROM)
                    .and_then(|mut select| select.query_row([found.id, from], |row| row.get(0)).optional())
                    .map_err(failed)?;
                earliest = [earliest, packed, head].into_iter().flatten().min();
            }
            Ok(earliest.filter(|at| *at < to))
        })
    }
}

impl Source for Walked<'_> {
    /// A series' place among the call's.
    type Place = usize;
    type Kept = Member;
    type Piece = Member;

    fn file(&self) -> &File {
        &self.engine.file
    }

    fn scan(
        &self,
        snapshot: &Connection,
        from: Option<&usize>,
        each: &mut dyn FnMut(Stretch<'_, Self>) -> Result<bool>,
    ) -> Result<()> {
        let mut zstd = self.engine.codecs.take();
        let scanned = self.series_from(snapshot, from.map_or(0, |last| last + 1), &mut zstd, each);
        self.engine.codecs.give_back(zstd);
        scanned
    }
}

impl Reading<'_, '_> {
    /// A series a walk passes, over its window from `at` up to `to`: its
    /// state, its head and the directories of its blocks, their payloads
    /// left in the file. None for a series deleted since the call found it.
    fn walked(
        &mut self,
        engine: &Engine,
        found: &Found,
        asked: &Asked,
        (at, to): (i64, i64),
        want: Want<'_>,
    ) -> Result<Option<Taken>> {
        let mut taken = Taken::of(engine, found.clone(), asked, at);
        (taken.window.to, taken.until) = (to, to);
        let state = self.state_if_kept(found.id, taken.window, asked.now, self.budget.bytes_left() as i64);
        let filled = state.and_then(|state| match state {
            Some(state) => self.fill_of(&mut taken, state, want).map(|()| true),
            None if query_one(self.connection, HELD, [found.id], "find a series")? => {
                Err(Error::corrupt("a series without its state"))
            }
            None => Ok(false),
        });
        match filled {
            Ok(true) => Ok(Some(taken)),
            Ok(false) => Ok(None),
            Err(error) => Err(self.met(&taken.found, error)),
        }
    }
}
