//! A read's rows as a walk passes them, and the counts they answer: a block
//! or a head row says how many events it holds and what times they span, so
//! a count of a range takes a row's own count where the range holds the row
//! whole, and reads the times alone of a row the range cuts.
//!
//! ```text
//! the range          ├──────────────────────────────┤
//! blocks        [  1  ][  2  ][  3  ][  4  ][  5  ]   head rows [6][7]
//! their count           2, 3 and 4, and 6: from their rows, no byte read
//! their times    1 and 5, and 7: read, and those in the range counted
//! ```
//!
//! A row's count is its events' only while the range holds it whole, its
//! stream still keeps its first event, no delete left a hole in its segment,
//! which a block's count goes on counting, and no read met it damaged: a
//! count over a row that no longer reads must fail as a list over it does
//! (REC-06). Any other row is read.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use super::block;
use super::engine::Records;
use super::head::{self, Codec};
use super::read::{Asked, List};
use super::repair::Part;
use crate::limits::SNAPSHOT_MILLIS;
use crate::sqlite::{File, sql_error};
use crate::walk::fold::{Counted, Fold, Room, Source, Stretch, Weighs, run};
use crate::{Error, Result};

/// The rows of a range of the streams read, after a place in their order: a
/// row's place is where its first event lies and its id, which their index
/// seeks by.
macro_rules! rows_after {
    ($table:literal, $segment:literal) => {
        concat!(
            "select id, stream, first_at, last_at, count, ",
            $segment,
            " from ",
            $table,
            " where last_at >= ?1 and first_at <= ?2 and (?3 is null or stream in (select value from json_each(?3)))
               and (first_at, id) > (?4, ?5) order by first_at, id"
        )
    };
}

const BLOCKS_AFTER: &str = rows_after!("blocks", "segment");
const HEADS_AFTER: &str = rows_after!("heads", "0");
const BLOCK_BODY: &str = "select body from blocks where id = ?1";
const HEAD_BODY: &str = "select body from heads where id = ?1";
/// Whether a delete left a hole in a segment or in one merged into it.
const HOLED: &str = "select exists (select 1 from segments where (id = ?1 or holder = ?1) and erased > 0)";

/// What one snapshot of a count copies before the next: the rows a range
/// cuts are few, each a block's or a head row's bytes.
const ROOM: Room = Room { bytes: 4 << 20, time: std::time::Duration::from_millis(SNAPSHOT_MILLIS.bound) };

/// The rows a read's range reaches, the blocks and then the head rows: for a
/// fold whose answer no order of them changes.
pub(super) struct Rows<'r> {
    pub(super) records: &'r Records,
    pub(super) asked: &'r Asked,
}

/// What a row says of the events it holds.
pub(super) struct RowKept {
    pub(super) stream: i64,
    pub(super) first_at: i64,
    pub(super) last_at: i64,
    /// Its events, when [`RowKept::exact`]; a block's slots otherwise, the
    /// holes a delete left among them.
    pub(super) count: u64,
    /// Whether `count` is the events the row holds, and the row reads.
    pub(super) exact: bool,
}

/// A row's bytes.
pub(super) struct RowPiece {
    pub(super) head: bool,
    pub(super) id: i64,
    /// A block's segment, which names it when it no longer reads.
    pub(super) segment: i64,
    pub(super) stream: i64,
    pub(super) body: Vec<u8>,
}

impl Weighs for RowPiece {
    fn bytes(&self) -> usize {
        self.body.len()
    }
}

impl Rows<'_> {
    /// Gives `each` the rows of one table after `(first_at, id)`.
    fn table(
        &self,
        snapshot: &Connection,
        head: bool,
        after: (i64, i64),
        each: &mut dyn FnMut(Stretch<'_, Self>) -> Result<bool>,
    ) -> Result<bool> {
        let failed = |error| sql_error("pick the rows of a count", error);
        let (first, last, only) = self.asked.range();
        let mut select = snapshot.prepare_cached(if head { HEADS_AFTER } else { BLOCKS_AFTER }).map_err(failed)?;
        let mut rows = select.query(params![first, last, only, after.0, after.1]).map_err(failed)?;
        let mut holed: HashMap<i64, bool> = HashMap::new();
        while let Some(row) = rows.next().map_err(failed)? {
            let (id, stream): (i64, i64) = (row.get(0).map_err(failed)?, row.get(1).map_err(failed)?);
            let (first_at, last_at): (i64, i64) = (row.get(2).map_err(failed)?, row.get(3).map_err(failed)?);
            let (count, segment): (i64, i64) = (row.get(4).map_err(failed)?, row.get(5).map_err(failed)?);
            let exact = if head {
                !self.records.is_damaged(Part::HeadRow, id)
            } else {
                !self.records.is_damaged(Part::Segment, segment) && !self.holed(snapshot, segment, &mut holed)?
            };
            let kept = RowKept { stream, first_at, last_at, count: count.max(0) as u64, exact };
            let mut read = || -> Result<RowPiece> {
                let body: Option<Vec<u8>> = snapshot
                    .prepare_cached(if head { HEAD_BODY } else { BLOCK_BODY })
                    .and_then(|mut select| select.query_row([id], |row| row.get(0)).optional())
                    .map_err(|error| sql_error("read a row of a count", error))?;
                let body = body.ok_or_else(|| Error::corrupt("a row its index names is gone"))?;
                Ok(RowPiece { head, id, segment, stream, body })
            };
            if !each(Stretch { place: (head, first_at, id), kept, read: &mut read })? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn holed(&self, snapshot: &Connection, segment: i64, known: &mut HashMap<i64, bool>) -> Result<bool> {
        if let Some(holed) = known.get(&segment) {
            return Ok(*holed);
        }
        let holed: bool = snapshot
            .prepare_cached(HOLED)
            .and_then(|mut select| select.query_row([segment], |row| row.get(0)))
            .map_err(|error| sql_error("read a segment's holes", error))?;
        known.insert(segment, holed);
        Ok(holed)
    }
}

impl Source for Rows<'_> {
    /// Whether it is a head row, which come after every block; where its
    /// first event lies; its id.
    type Place = (bool, i64, i64);
    type Kept = RowKept;
    type Piece = RowPiece;

    fn file(&self) -> &File {
        &self.records.file
    }

    fn scan(
        &self,
        snapshot: &Connection,
        from: Option<&Self::Place>,
        each: &mut dyn FnMut(Stretch<'_, Self>) -> Result<bool>,
    ) -> Result<()> {
        let start = (i64::MIN, i64::MIN);
        let (blocks, heads) = match from {
            None => (Some(start), start),
            Some((false, first_at, id)) => (Some((*first_at, *id)), start),
            Some((true, first_at, id)) => (None, (*first_at, *id)),
        };
        if let Some(after) = blocks
            && !self.table(snapshot, false, after, each)?
        {
            return Ok(());
        }
        self.table(snapshot, true, heads, each).map(drop)
    }
}

/// How many events of a range its rows hold.
struct Count<'a> {
    records: &'a Records,
    asked: &'a Asked,
    events: u64,
}

impl Fold<Rows<'_>> for Count<'_> {
    type State = u64;
    type Answer = u64;

    fn kept(&self, kept: &RowKept) -> Option<u64> {
        let Some((from, to)) = self.asked.kept_range(kept.stream) else { return Some(0) };
        (kept.exact && kept.first_at >= from && kept.last_at <= to).then_some(kept.count)
    }

    fn fold(&self, piece: RowPiece) -> Result<u64> {
        let Some((from, to)) = self.asked.kept_range(piece.stream) else { return Ok(0) };
        let times = if piece.head {
            head::parse(&piece.body, &mut Codec::default()).map(|events| events.iter().map(|event| event.at).collect())
        } else {
            block::times(&piece.body).map_err(|error| error.within(format!("block {}", piece.id)))
        };
        let part = if piece.head { (Part::HeadRow, piece.id) } else { (Part::Segment, piece.segment) };
        let times: Vec<i64> = times.map_err(|error| self.records.met(part, self.asked.name_of(piece.stream), error))?;
        Ok(times.iter().filter(|at| (from..=to).contains(*at)).count() as u64)
    }

    fn join(&mut self, events: u64) -> Result<()> {
        self.events += events;
        Ok(())
    }

    fn finish(self) -> Result<u64> {
        Ok(self.events)
    }
}

impl List {
    /// How many events a read that asks a range alone finds, from its rows,
    /// and what the count read of them.
    pub(super) fn count_by_rows(&self) -> Result<(u64, Counted)> {
        let Some(asked) = self.asked()? else { return Ok((0, Counted::default())) };
        let records = self.records();
        let count = Count { records, asked: &asked, events: 0 };
        run(&Rows { records, asked: &asked }, count, ROOM, &records.memory, "records: a count")
    }
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
