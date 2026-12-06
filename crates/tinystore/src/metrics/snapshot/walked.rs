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
//! time: a snapshot reads its series' rows some series ahead, in the order
//! of their ids, which is the order the file keeps them in, and copies their
//! payloads in one statement.
//!
//! ```text
//! the walk's order      c7  a2  a9  c1  b4 …       a group after another
//! their rows, read      a2  a9  b4  c1  c7 …       as the file keeps them
//! their payloads        one statement for as many as fill what is read ahead
//! handed to the walk    c7  a2  a9  c1  b4 …
//! ```
//!
//! No bound of a query ends a walk: it holds one snapshot's room of the
//! store's memory whatever it reads, and counts what it read.

use std::cell::RefCell;
use std::collections::VecDeque;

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
/// at most, and at first, before the walk knows what a series copies.
const SERIES_AHEAD: usize = 1024;
const SERIES_AHEAD_FIRST: usize = 64;
/// The bytes of samples one statement copies ahead of the walk, at most: one
/// more series may pass them. A walk holds what it reads ahead beside its
/// room, since that is not the walk's until it takes it.
pub(in crate::metrics) const AHEAD: usize = 1 << 20;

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
    /// The bytes of samples one snapshot of the walk takes, and those one
    /// statement copies ahead of it.
    room: (usize, usize),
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
    fn bytes(&self) -> usize {
        self.taken.bytes()
    }
}

impl<'a> Walked<'a> {
    pub(in crate::metrics) fn new(
        engine: &'a Engine,
        asked: &'a Asked,
        want: Want<'a>,
        series: &'a [Found],
        stretch: (i64, i64),
        room: (usize, usize),
    ) -> Walked<'a> {
        Walked {
            engine,
            asked,
            want,
            series,
            stretch,
            room,
            counted: RefCell::new(Budget::default()),
            met: RefCell::new(None),
        }
    }

    /// The walk of a plan: it counts what the call would read, and leaves
    /// every payload in the file.
    pub(in crate::metrics) fn planning(self) -> Walked<'a> {
        Walked { counted: RefCell::new(Budget::planning()), ..self }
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
        let (mut next, mut ahead) = (first, Ahead::default());
        while next < self.series.len() || !ahead.read.is_empty() {
            if ahead.read.is_empty() {
                self.rows_ahead(&mut reading, &mut next, &mut ahead)?;
            }
            let mut copied = ahead.next_to_copy(self.room);
            reading.bodies(copied.iter_mut().map(|(_, member)| &mut member.taken).collect())?;
            let mut copied = copied.into_iter();
            while let Some((spent, member)) = copied.next() {
                let mut read = |member: Member| -> Result<Member> { Ok(member) };
                if !each(Stretch { place: member.at, kept: member, read: &mut read })? {
                    // the walk took neither this series nor those read after it: the next snapshot counts them
                    let left = std::iter::once(spent).chain(copied.map(|(spent, _)| spent));
                    left.chain(ahead.read.iter().map(|(spent, _)| *spent)).for_each(|spent| spent.back(reading.budget));
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// Reads the rows of the series the walk passes next, in the order of
    /// their ids: as many as the room the snapshot has left holds, by what
    /// the series before them copied.
    fn rows_ahead(&self, reading: &mut Reading<'_, '_>, next: &mut usize, ahead: &mut Ahead<Member>) -> Result<()> {
        let left = self.room.0.saturating_sub(ahead.bytes);
        let most = match ahead.bytes.checked_div(ahead.series) {
            None => SERIES_AHEAD_FIRST,
            Some(each) => (left / each.max(1) + 1).min(SERIES_AHEAD),
        };
        let end = self.series.len().min(*next + most);
        let mut wanted: Vec<usize> = (*next..end).collect();
        *next = end;
        wanted.sort_unstable_by_key(|at| self.series[*at].id);
        let mut read = Vec::with_capacity(wanted.len());
        for at in wanted {
            let before = *reading.budget;
            let found = &self.series[at];
            if let Some(taken) = reading.walked(self.engine, found, self.asked, self.stretch, self.want)? {
                read.push((Spent::since(&before, reading.budget), Member { at, taken }));
            }
        }
        read.sort_unstable_by_key(|(_, member)| member.at);
        ahead.read.extend(read);
        Ok(())
    }
}

/// What a snapshot read ahead of its walk, each series a `T`.
pub(super) struct Ahead<T> {
    /// The series whose rows are read and whose payloads are not copied, in
    /// the walk's order, each with what its rows cost.
    pub(super) read: VecDeque<(Spent, T)>,
    /// The series whose payloads this snapshot copied, and their bytes.
    series: usize,
    bytes: usize,
}

impl<T> Default for Ahead<T> {
    fn default() -> Ahead<T> {
        Ahead { read: VecDeque::new(), series: 0, bytes: 0 }
    }
}

impl AsMut<Taken> for Member {
    fn as_mut(&mut self) -> &mut Taken {
        &mut self.taken
    }
}

impl AsMut<Taken> for Taken {
    fn as_mut(&mut self) -> &mut Taken {
        self
    }
}

impl<T: AsMut<Taken>> Ahead<T> {
    /// The next series whose payloads one statement copies: as many as copy
    /// what a statement reads ahead, or what the snapshot's room has left
    /// when that is less, and one at least.
    pub(super) fn next_to_copy(&mut self, (room, ahead): (usize, usize)) -> Vec<(Spent, T)> {
        let most = ahead.min(room.saturating_sub(self.bytes));
        let (mut copied, mut bytes) = (Vec::new(), 0);
        while let Some((spent, mut member)) = self.read.pop_front() {
            bytes += member.as_mut().copies();
            copied.push((spent, member));
            if bytes >= most {
                break;
            }
        }
        self.series += copied.len();
        self.bytes += bytes;
        copied
    }
}

/// What reading a series' rows cost the walk's count.
#[derive(Clone, Copy)]
pub(super) struct Spent {
    bytes: usize,
    decoded: usize,
}

impl Spent {
    pub(super) fn since(before: &Budget, now: &Budget) -> Spent {
        Spent { bytes: now.bytes - before.bytes, decoded: now.decoded - before.decoded }
    }

    /// Takes it back from `counted`, of a series the walk did not take.
    pub(super) fn back(self, counted: &mut Budget) {
        counted.bytes -= self.bytes;
        counted.decoded -= self.decoded;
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
        let state = self.state_if_kept(found.id, taken.window, asked.now, super::ANY);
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
