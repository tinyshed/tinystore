//! One snapshot of the file, copied: the series a query finds and the bytes
//! their ranges touch.
//!
//! ```text
//! find the series ─► copy their directories, clocks, payloads and heads ─► reserve the store's memory ─► decode
//! └────────────────── one read of the file ────────────────┘   └────────────── after it ──────────────┘
//! ```
//!
//! A read transaction covers copying bytes, never decoding samples, so that a
//! heavy query is not itself a long reader: the write-ahead log's size is the
//! age of the oldest one. Every row's bytes are paid for before they are
//! copied, and what a call does not need is not copied: a block an aggregate
//! answers from its summary keeps its body in the file, and `latest` takes
//! one chunk of a head or one block's directory. The bodies of the blocks it
//! decodes are copied last, a statement for many of them in the order of
//! their ids: a statement a body took a quarter of a chart's read.

use rusqlite::{Connection, OptionalExtension, params};

use super::aggregate::{Op, Shape};
use super::budget::Budget;
use super::clock::{self, Times};
use super::codec::Point;
use super::directory::{Block, Group, Row};
use super::engine::Engine;
use super::head::{self, Chunk, Extent};
use super::matching::{self, Found};
use super::names::{KEEP, millis};
use super::query::Asked;
use super::timer;
use super::values;
use crate::compress::frame::Zstd;
use crate::sqlite::sql_error;
use crate::{Error, ErrorKind, Result};

mod chosen;
mod paging;
mod walked;
mod windows;

pub(super) use paging::TakenGroup;
pub(super) use walked::{AHEAD, Member, Walked};
pub(super) use windows::{GroupWindows, WindowsTaken};

/// The decoded clocks a snapshot keeps, since series written together share
/// theirs. Series written a second apart for a minute have sixty between
/// them: with eight kept, each series decoded its clock again.
const KEPT_CLOCKS: usize = 64;

/// What a call takes of each series.
#[derive(Clone, Copy, Debug)]
pub(super) enum Want<'a> {
    /// Every sample of the range: each block and each chunk of the head it
    /// touches.
    Samples,
    /// An aggregate's buckets: a block inside one by its summary, and for an
    /// `op` that counts steps the newest sample before the range.
    Buckets(&'a Shape),
    /// The newest sample of the range alone.
    Newest,
}

/// The times one series is read over.
#[derive(Clone, Copy, Debug)]
pub(super) struct Window {
    /// Where its samples count from: the query's start, or the oldest time
    /// its name keeps, whichever is later.
    pub(super) from: i64,
    pub(super) to: i64,
    /// The oldest time its name keeps: a sample before it is never read,
    /// whether or not it has left the file.
    pub(super) cutoff: i64,
}

impl Window {
    /// The times a series is read over for a query: from `at` on when a page
    /// goes on inside its range, and never before the oldest time its name
    /// keeps.
    pub(super) fn of(engine: &Engine, found: &Found, asked: &Asked, at: i64) -> Window {
        let keep = engine.names.get(found.kept.name()).map_or(KEEP, |name| name.keeps());
        let cutoff = asked.now.saturating_sub(millis(keep));
        Window { from: asked.from.max(cutoff).max(at), to: asked.to, cutoff }
    }
}

/// A series as one snapshot of the file held it.
#[derive(Debug)]
pub(super) struct Taken {
    pub(super) found: Found,
    pub(super) window: Window,
    /// Retention has taken samples of it, or the file still holds some its
    /// name keeps no longer: the step into its oldest sample began at one.
    pub(super) trimmed: bool,
    /// Its live blocks the call needs, in the order of their times.
    pub(super) blocks: Vec<Part>,
    pub(super) head: Option<TakenHead>,
    /// Where a page stopped taking it: its samples from here on are the next
    /// page's. The window's end when nothing stopped it.
    pub(super) until: i64,
}

/// A block of a snapshot.
#[derive(Debug)]
pub(super) struct Part {
    pub(super) block: Block,
    /// Answered from its directory: its body stayed in the file.
    pub(super) whole: bool,
}

/// A head of a snapshot: its bytes, and where the call decodes it from.
#[derive(Debug)]
pub(super) struct TakenHead {
    extent: Extent,
    bytes: Vec<u8>,
    /// The chunks that end at or after it are decoded.
    from: i64,
}

/// A series' state, and its head's bytes when the window touches it and they
/// fit what the call may still copy.
const STATE: &str = "select s.head_count, s.head_start, s.head_end,
    s.trimmed = 1 or (s.due is not null and s.due <= ?5), length(h.body),
    case when s.head_end >= ?2 and s.head_start < ?3 and length(h.body) <= ?4 then h.body end
    from series_state s left join heads h on h.series_id = s.series_id where s.series_id = ?1";
/// The groups that may hold samples of `[?2, ?3)`: from the last that starts
/// at or before `?2`, so that the index walks no older one.
const GROUPS: &str = "select start_ts, end_ts, clock, length(directory),
    case when length(directory) <= ?5 then directory end
    from groups where series_id = ?1
    and start_ts >= coalesce((select start_ts from groups where series_id = ?1 and start_ts <= ?2
        order by start_ts desc limit 1), ?2)
    and start_ts < ?3 and end_ts >= ?2 order by start_ts";
/// Those, and before them the last group that starts before `?2`, when the
/// name still keeps its end, `?4`: it holds the newest sample before the
/// range, which a first step begins at.
const GROUPS_AND_BEFORE: &str = "select start_ts, end_ts, clock, length(directory),
    case when length(directory) <= ?5 then directory end
    from groups where series_id = ?1
    and start_ts >= coalesce((select start_ts from groups where series_id = ?1 and start_ts < ?2
        order by start_ts desc limit 1), ?2)
    and start_ts < ?3 and end_ts >= ?4 order by start_ts";
/// The last group that starts before `?3`, when it ends in the range. The
/// group is found by its id first, so that one that ends before the range
/// costs no directory.
const NEWEST_GROUP: &str = "select start_ts, end_ts, clock, length(directory),
    case when length(directory) <= ?5 then directory end
    from groups where id = (select id from groups where series_id = ?1 and start_ts < ?3
        order by start_ts desc limit 1)
    and end_ts >= ?2";
/// The bodies of the payloads a JSON array of ids names, in the order of
/// their ids.
const PAYLOADS: &str = "select id, body from payloads where id in (select value from json_each(?1)) order by id";
/// The ids one statement of [`PAYLOADS`] is given at most, so that its array
/// stays small whatever a query copies.
const PAYLOADS_AT_ONCE: usize = 1024;
const HEAD: &str = "select body from heads where series_id = ?1 and length(body) <= ?2";

impl Engine {
    /// Copies what a call needs out of one snapshot of the file: the series
    /// its query finds, and of each the bytes the call takes.
    pub(super) fn take(&self, asked: &Asked, want: Want<'_>, budget: &mut Budget) -> Result<Vec<Taken>> {
        self.snapshot(asked, want, budget, |reading, asked| {
            let found = matching::find(reading.connection, asked, reading.budget)?;
            found.into_iter().map(|series| reading.series(self, series, asked, want)).collect()
        })
    }

    /// `take` of the series the query finds from the id `from` on, as many
    /// as a query finds, and the id the next of them are found from when
    /// there are more: an exposition goes past that bound this way, a
    /// snapshot a part.
    pub(super) fn take_from(
        &self,
        asked: &Asked,
        want: Want<'_>,
        from: i64,
        budget: &mut Budget,
    ) -> Result<(Vec<Taken>, Option<i64>)> {
        self.snapshot(asked, want, budget, |reading, asked| {
            let (found, next) = matching::find_from(reading.connection, asked, from, reading.budget)?;
            let taken = found.into_iter().map(|series| reading.series(self, series, asked, want));
            Ok((taken.collect::<Result<Vec<_>>>()?, next))
        })
    }

    /// What an aggregate takes over each of `ranges`, out of one snapshot of
    /// the file: each range's as a query of that range alone takes it. The
    /// series are found once and paid for once, and what every range copies
    /// and decodes is paid for on the one budget.
    pub(super) fn take_ranges(
        &self,
        asked: &Asked,
        shape: &Shape,
        ranges: &[(i64, i64)],
        budget: &mut Budget,
    ) -> Result<Vec<Vec<Taken>>> {
        let want = Want::Buckets(shape);
        self.snapshot(asked, want, budget, |reading, asked| {
            let found = matching::find(reading.connection, asked, reading.budget)?;
            let mut taken = Vec::with_capacity(ranges.len());
            for &(from, to) in ranges {
                crate::cancel::check(|| "a comparison".to_owned())?;
                let range = Asked { from, to, ..asked.clone() };
                let series = found.iter().map(|series| reading.series(self, series.clone(), &range, want));
                taken.push(series.collect::<Result<Vec<_>>>()?);
            }
            Ok(taken)
        })
    }

    /// `read` run on one snapshot of the file, the query read as a timer's
    /// series when it names one, and the bodies of the blocks it took copied
    /// in the same snapshot. A series whose bytes no longer read is suspended
    /// once the snapshot has ended, since a suspension writes.
    fn snapshot<T: Holds>(
        &self,
        asked: &Asked,
        want: Want<'_>,
        budget: &mut Budget,
        read: impl FnOnce(&mut Reading<'_, '_>, &Asked) -> Result<T>,
    ) -> Result<T> {
        let mut zstd = self.codecs.take();
        let mut met = None;
        let taken = self.file.read(|connection| {
            let read_as = timer::read_as(connection, asked, want)?;
            let asked = read_as.as_ref().unwrap_or(asked);
            let mut reading = Reading { connection, zstd: &mut zstd, budget, clocks: Vec::new(), met: &mut met };
            let mut taken = read(&mut reading, asked)?;
            reading.bodies(taken.taken())?;
            Ok(taken)
        });
        self.codecs.give_back(zstd);
        if let Some((id, failure)) = met {
            // the read's own error is what its caller needs
            self.suspend(id, &failure).ok();
        }
        taken
    }
}

/// What a snapshot hands back: the series it took, whose blocks' bodies it
/// copies once they are all known.
pub(super) trait Holds {
    fn taken(&mut self) -> Vec<&mut Taken>;
}

impl Holds for Vec<Taken> {
    fn taken(&mut self) -> Vec<&mut Taken> {
        self.iter_mut().collect()
    }
}

impl Holds for (Vec<Taken>, Option<i64>) {
    fn taken(&mut self) -> Vec<&mut Taken> {
        self.0.iter_mut().collect()
    }
}

impl Holds for Vec<Vec<Taken>> {
    fn taken(&mut self) -> Vec<&mut Taken> {
        self.iter_mut().flatten().collect()
    }
}

/// One snapshot being copied: its connection, the budget it pays from, the
/// clocks it decoded, and the series whose bytes it met no longer reading.
struct Reading<'r, 'c> {
    connection: &'c Connection,
    zstd: &'r mut Zstd,
    budget: &'r mut Budget,
    clocks: Vec<(i64, Vec<Times>)>,
    met: &'r mut Option<(i64, String)>,
}

/// A series' row of state, as a snapshot reads it.
struct State {
    extent: Extent,
    trimmed: bool,
    head_len: usize,
    head: Option<Vec<u8>>,
}

impl Reading<'_, '_> {
    fn series(&mut self, engine: &Engine, found: Found, asked: &Asked, want: Want<'_>) -> Result<Taken> {
        let mut taken = Taken::of(engine, found, asked, i64::MIN);
        match self.fill(&mut taken, asked.now, want) {
            Ok(()) => Ok(taken),
            Err(error) => Err(self.met(&taken.found, error)),
        }
    }

    /// Names an error a series met as the series; when its bytes no longer
    /// read, the series is kept for the suspension the snapshot's end makes.
    fn met(&mut self, found: &Found, error: Error) -> Error {
        if error.kind() == ErrorKind::Corrupt {
            *self.met = Some((found.id, error.to_string()));
        }
        error.within(&found.kept)
    }

    /// A series' state, and the head and blocks of it the call takes.
    fn fill(&mut self, taken: &mut Taken, now: i64, want: Want<'_>) -> Result<()> {
        let (id, window) = (taken.found.id, taken.window);
        let state = self.state(id, window, now, self.budget.bytes_left() as i64)?;
        self.fill_of(taken, state, want)
    }

    /// The head and the blocks a call takes of a series in `state`.
    fn fill_of(&mut self, taken: &mut Taken, state: State, want: Want<'_>) -> Result<()> {
        let (id, window) = (taken.found.id, taken.window);
        let extent = state.extent;
        taken.trimmed = state.trimmed;
        // every block is older than the head, so a head that ends before the
        // window leaves it nothing
        if extent.count > 0 && extent.end < window.from {
            return Ok(());
        }
        taken.head = self.head(&taken.found, state, window, want)?;
        taken.blocks = match want {
            Want::Newest if taken.head.is_some() => Vec::new(),
            Want::Newest => self.newest_block(id, window)?,
            Want::Samples => self.blocks(id, window, None, false)?,
            Want::Buckets(shape) => {
                // a head that starts before the range holds the sample a first step begins at
                let in_head = extent.count > 0 && extent.start < window.from;
                let op = shape.series_op(&taken.found);
                let before = Shape::steps(op) && window.from > window.cutoff && !in_head;
                self.blocks(id, window, Some((shape, op)), before)?
            }
        };
        Ok(())
    }

    fn state(&mut self, id: i64, window: Window, now: i64, room: i64) -> Result<State> {
        let state = self.state_if_kept(id, window, now, room)?;
        state.ok_or_else(|| Error::corrupt("a series without its state"))
    }

    /// A series' row of state, none when the file holds none for it.
    fn state_if_kept(&mut self, id: i64, window: Window, now: i64, room: i64) -> Result<Option<State>> {
        let row = self.connection.prepare_cached(STATE).and_then(|mut select| {
            let asked = params![id, window.from, window.to, room, now];
            let read = select.query_row(asked, |row| {
                let extent = (row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?, row.get::<_, Option<i64>>(2)?);
                Ok((extent, row.get::<_, bool>(3)?, row.get::<_, Option<i64>>(4)?, row.get::<_, Option<Vec<u8>>>(5)?))
            });
            read.optional()
        });
        let row = row.map_err(|error| sql_error("read a series' state", error))?;
        let Some(((count, start, end), trimmed, length, head)) = row else { return Ok(None) };
        let extent =
            Extent { count: usize::try_from(count).unwrap_or(0), start: start.unwrap_or(0), end: end.unwrap_or(0) };
        let head_len = usize::try_from(length.unwrap_or(0)).unwrap_or(usize::MAX);
        Ok(Some(State { extent, trimmed, head_len, head }))
    }

    /// A series' head when the window touches it, its bytes and the samples
    /// of the chunks the call decodes paid for.
    fn head(&mut self, found: &Found, state: State, window: Window, want: Want<'_>) -> Result<Option<TakenHead>> {
        let extent = state.extent;
        if extent.count == 0 || extent.end < window.from || extent.start >= window.to {
            return Ok(None);
        }
        self.budget.take_bytes(state.head_len)?;
        let bytes = state.head.ok_or_else(|| Error::corrupt("a head its state says it has"))?;
        let chunks = head::parse(found.id, extent, &bytes)?;
        let from = match want {
            Want::Buckets(shape) if Shape::steps(shape.series_op(found)) => from_the_chunk_before(&chunks, window),
            Want::Samples | Want::Buckets(_) => window.from,
            Want::Newest => from_the_newest_chunk(&chunks, window),
        };
        self.budget.take_decoded(head::samples_within(&chunks, from, window.to))?;
        Ok(Some(TakenHead { extent, bytes, from }))
    }

    /// The live blocks of a series the window touches, in the order of their
    /// times, and with `before` the newest that ends before it, of which only
    /// the last sample counts, or its last finite one when a NaN that ends it
    /// is passed over. A block an aggregate's `shape` answers from
    /// its summary for the series' `op` is paid for by its directory alone;
    /// any other by its samples, and by its payload's bytes before they are
    /// copied.
    fn blocks(&mut self, id: i64, window: Window, shape: Option<(&Shape, Op)>, before: bool) -> Result<Vec<Part>> {
        let rows = self.group_rows(if before { GROUPS_AND_BEFORE } else { GROUPS }, id, window)?;
        let mut parts = Vec::new();
        let mut carried = None;
        for row in rows {
            let clock = self.clock(row.clock)?;
            let group = Group::decode(self.zstd, &row, clock)?;
            for (slot, block) in group.blocks.into_iter().enumerate() {
                if group.live >> slot & 1 == 0 || block.times.start >= window.to {
                    continue;
                }
                if block.times.end < window.from {
                    if before && block.times.end >= window.cutoff {
                        carried = Some(block);
                    }
                    continue;
                }
                let whole = shape.is_some_and(|(shape, op)| shape.holds(op, &block, window));
                parts.push(self.part(block, whole)?);
            }
        }
        if let Some(block) = carried {
            // a last NaN passed over: the step begins at its block's last finite sample
            let decoded = block.summary.last.is_nan() && shape.is_some_and(|(shape, _)| shape.skips_nan());
            parts.insert(0, self.part(block, !decoded)?);
        }
        Ok(parts)
    }

    /// The newest live block of a series that starts before the window's
    /// end, when it ends in the window: answered from its directory when its
    /// last sample is the newest of the range, decoded when the range ends
    /// inside it.
    fn newest_block(&mut self, id: i64, window: Window) -> Result<Vec<Part>> {
        let Some(row) = self.group_rows(NEWEST_GROUP, id, window)?.into_iter().next() else { return Ok(Vec::new()) };
        let clock = self.clock(row.clock)?;
        let group = Group::decode(self.zstd, &row, clock)?;
        let live = group.live;
        let mut blocks = group.blocks.into_iter().enumerate().rev();
        let newest = blocks.find(|(slot, block)| live >> slot & 1 == 1 && block.times.start < window.to);
        match newest {
            Some((_, block)) if block.times.end >= window.from => {
                let whole = block.times.end < window.to;
                Ok(vec![self.part(block, whole)?])
            }
            _ => Ok(Vec::new()),
        }
    }

    fn part(&mut self, block: Block, whole: bool) -> Result<Part> {
        if !whole {
            self.budget.take_decoded(block.times.count)?;
            // its body is copied with the others, by Reading::bodies
            if block.external() {
                self.budget.take_bytes(block.body_len)?;
            }
        }
        Ok(Part { block, whole })
    }

    /// Copies the bodies of the blocks the series took that keep theirs
    /// apart, [`PAYLOADS_AT_ONCE`] a statement in the order of their ids,
    /// each paid for already. A plan counts them by their directories and
    /// leaves them in the file.
    fn bodies(&mut self, mut taken: Vec<&mut Taken>) -> Result<()> {
        if self.budget.is_planning() {
            return Ok(());
        }
        let mut wanted: Vec<(i64, usize, usize)> = Vec::new();
        for (series, one) in taken.iter().enumerate() {
            for (at, part) in one.blocks.iter().enumerate() {
                if !part.whole && part.block.external() {
                    wanted.push((part.block.payload, series, at));
                }
            }
        }
        wanted.sort_unstable();
        for some in wanted.chunk_by(|a, b| a.0 == b.0).collect::<Vec<_>>().chunks(PAYLOADS_AT_ONCE) {
            let ids: Vec<i64> = some.iter().map(|same| same[0].0).collect();
            let mut found = self.payloads(&ids)?.into_iter().peekable();
            self.budget.copies += 1;
            for same in some {
                let mut body = found.next_if(|(id, _)| *id == same[0].0).map(|(_, body)| body);
                for (left, &(_, series, at)) in same.iter().enumerate().rev() {
                    let block = &mut taken[series].blocks[at].block;
                    if body.as_ref().is_none_or(|body| body.len() != block.body_len) {
                        let lost = Error::corrupt("a block's payload is missing or of another length");
                        return Err(self.met(&taken[series].found, lost));
                    }
                    // one id is one block's, but a block taken twice is given its body twice
                    block.body = if left == 0 { body.take() } else { body.clone() }.unwrap_or_default();
                }
            }
        }
        Ok(())
    }

    fn group_rows(&mut self, sql: &'static str, id: i64, window: Window) -> Result<Vec<Row>> {
        let failed = |error| sql_error("read a series' groups", error);
        let mut select = self.connection.prepare_cached(sql).map_err(failed)?;
        let room = self.budget.bytes_left() as i64;
        let mut rows = select.query(params![id, window.from, window.to, window.cutoff, room]).map_err(failed)?;
        let mut found = Vec::new();
        while let Some(row) = rows.next().map_err(failed)? {
            let length: i64 = row.get(3).map_err(failed)?;
            self.budget.take_bytes(usize::try_from(length).unwrap_or(usize::MAX))?;
            let directory: Option<Vec<u8>> = row.get(4).map_err(failed)?;
            let directory = directory.ok_or_else(|| Error::corrupt("a group's directory past its length"))?;
            let (start, end) = (row.get(0).map_err(failed)?, row.get(1).map_err(failed)?);
            found.push(Row { series: id, start, end, clock: row.get(2).map_err(failed)?, directory });
        }
        Ok(found)
    }

    /// A clock this snapshot decoded, or the file's, paid for.
    fn clock(&mut self, id: i64) -> Result<Vec<Times>> {
        if let Some((_, times)) = self.clocks.iter().find(|(kept, _)| *kept == id) {
            return Ok(times.clone());
        }
        let (length, body) = clock::load(self.connection, id, self.budget.bytes_left())?;
        self.keep_clock(id, length, &body.ok_or_else(|| Error::corrupt("a clock past its length"))?)
    }

    /// Pays for a clock read from the file and keeps it decoded, in place of
    /// the oldest kept when they are [`KEPT_CLOCKS`].
    fn keep_clock(&mut self, id: i64, length: usize, body: &[u8]) -> Result<Vec<Times>> {
        self.budget.take_bytes(length)?;
        let times = clock::decode(body)?;
        if self.clocks.len() == KEPT_CLOCKS {
            self.clocks.remove(0);
        }
        self.clocks.push((id, times.clone()));
        Ok(times)
    }

    /// The payloads of `ids`, sorted, that the file holds, in their order.
    fn payloads(&self, ids: &[i64]) -> Result<Vec<(i64, Vec<u8>)>> {
        let failed = |error| sql_error("read the values of blocks", error);
        let ids = serde_json::to_string(ids).map_err(|error| Error::internal("a list of ids").with_source(error))?;
        let mut select = self.connection.prepare_cached(PAYLOADS).map_err(failed)?;
        let rows = select.query_map(params![ids], |row| Ok((row.get(0)?, row.get(1)?))).map_err(failed)?;
        rows.collect::<rusqlite::Result<_>>().map_err(failed)
    }
}

/// Where a head is decoded from for a first step: the last chunk that starts
/// before the window, which holds the newest sample before it, when the name
/// still keeps its end.
///
/// ```text
/// chunks    [09:00 … 09:59] [10:00 … 10:59] [11:00 … 11:20]
/// window                                     11:00 ─────────
/// decoded                   [10:00 … 10:59] [11:00 … 11:20]
/// ```
fn from_the_chunk_before(chunks: &[Chunk<'_>], window: Window) -> i64 {
    let before = chunks.iter().rev().find(|chunk| chunk.head.start < window.from);
    let kept = before.filter(|chunk| chunk.head.end >= window.cutoff);
    kept.map_or(window.from, |chunk| chunk.head.end.min(window.from))
}

/// Where `latest` decodes a head from: the newest chunk the window touches,
/// alone.
///
/// ```text
/// chunks    [10:00 … 10:59] [11:00 … 11:59] [12:00 … 12:20]
/// window             10:30 ────── 11:10
/// decoded                   [11:00 … 11:59]
/// ```
fn from_the_newest_chunk(chunks: &[Chunk<'_>], window: Window) -> i64 {
    let newest = chunks.iter().rev().find(|chunk| chunk.overlaps(window.from, window.to));
    newest.map_or(window.from, |chunk| chunk.head.start.max(window.from))
}

impl Taken {
    /// A series to take over the query's window: from `at` on when a page
    /// goes on inside it, and never before the oldest time its name keeps.
    fn of(engine: &Engine, found: Found, asked: &Asked, at: i64) -> Taken {
        let window = Window::of(engine, &found, asked, at);
        Taken { found, window, trimmed: false, blocks: Vec::new(), head: None, until: window.to }
    }

    /// Whether the call is answered from its directories alone: every block
    /// it takes from its summary, and no head.
    pub(super) fn reads_none(&self) -> bool {
        self.head.is_none() && self.blocks.iter().all(|part| part.whole)
    }

    /// The bytes of samples the call copies of it: its head, and the
    /// payloads of the blocks it decodes that keep theirs apart.
    fn copies(&self) -> usize {
        let payloads = self.blocks.iter().filter(|part| !part.whole && part.block.external());
        payloads.map(|part| part.block.body_len).sum::<usize>() + self.head.as_ref().map_or(0, |head| head.bytes.len())
    }

    /// Decodes the chunks of its head the call asked for onto `out`, whole,
    /// in the order of their times.
    pub(super) fn decode_head(&self, zstd: &mut Zstd, out: &mut Vec<Point>) -> Result<()> {
        let Some(taken) = &self.head else { return Ok(()) };
        let chunks = head::parse(self.found.id, taken.extent, &taken.bytes)?;
        head::decode(zstd, &chunks, taken.from, self.until, out)
    }

    /// The chunks of its head the call decodes.
    pub(super) fn head_chunks(&self) -> Result<Vec<Chunk<'_>>> {
        let Some(taken) = &self.head else { return Ok(Vec::new()) };
        let chunks = head::parse(self.found.id, taken.extent, &taken.bytes)?;
        Ok(chunks.into_iter().filter(|chunk| chunk.overlaps(taken.from, self.window.to)).collect())
    }
}

/// A block's samples onto `out`: its times from its clock, its values from
/// its body.
pub(super) fn decode_block(zstd: &mut Zstd, block: &Block, out: &mut Vec<Point>) -> Result<()> {
    let base = out.len();
    out.resize(base + block.times.count, Point::default());
    let run = &mut out[base..];
    let decoded =
        block.times.fill(run).and_then(|()| values::decode(zstd, block.first, &block.times, &block.body, run));
    if decoded.is_err() {
        out.truncate(base);
    }
    decoded.map_err(|error| error.within(format!("a block from {}", block.times.start)))
}
