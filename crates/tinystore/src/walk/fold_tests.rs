//! A walk of stretches over a storage of the test's own: a table whose row
//! keeps a number of its stretch, or none, and its bytes.

use std::sync::Arc;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};

use super::{Counted, Fold, Keeps, Room, Source, Stretch, Weighs, run};
use crate::sqlite::{Config, Durability, File, sql_error};
use crate::{CancellationToken, Error, ErrorKind, Memory, Result};

const AFTER: &str = "select place, kept from stretches where place > ?1 order by place";
const BODY: &str = "select body from stretches where place = ?1";

struct Table {
    file: File,
}

struct Bytes(Vec<u8>);

impl Weighs for Bytes {
    fn bytes(&self) -> usize {
        self.0.len()
    }
}

impl Source for Table {
    type Place = i64;
    /// The number its row keeps of a stretch: its bytes' length, where it
    /// keeps one.
    type Kept = Option<i64>;
    type Piece = Bytes;

    fn file(&self) -> &File {
        &self.file
    }

    fn scan(
        &self,
        snapshot: &Connection,
        from: Option<&i64>,
        each: &mut dyn FnMut(Stretch<'_, Self>) -> Result<bool>,
    ) -> Result<()> {
        let failed = |error| sql_error("read the stretches", error);
        let mut select = snapshot.prepare_cached(AFTER).map_err(failed)?;
        let mut rows = select.query([from.copied().unwrap_or(i64::MIN)]).map_err(failed)?;
        while let Some(row) = rows.next().map_err(failed)? {
            let (place, kept): (i64, Option<i64>) = (row.get(0).map_err(failed)?, row.get(1).map_err(failed)?);
            let mut read = |_: Option<i64>| -> Result<Bytes> {
                let body: Option<Vec<u8>> = snapshot
                    .prepare_cached(BODY)
                    .and_then(|mut select| select.query_row([place], |row| row.get(0)).optional())
                    .map_err(failed)?;
                body.map(Bytes).ok_or_else(|| Error::corrupt("a stretch its row names"))
            };
            if !each(Stretch { place, kept, read: &mut read })? {
                break;
            }
        }
        Ok(())
    }
}

/// The bytes of every stretch together, and the places in the order joined.
#[derive(Default)]
struct Lengths {
    total: i64,
    joined: Vec<i64>,
}

impl Fold<Table> for Lengths {
    type State = i64;
    type Answer = (i64, Vec<i64>);

    fn kept(&self, kept: &Option<i64>) -> Option<i64> {
        *kept
    }

    fn fold(&self, piece: Bytes) -> Result<i64> {
        Ok(piece.0.len() as i64)
    }

    fn join(&mut self, state: i64, _: &mut Keeps<'_>) -> Result<()> {
        self.total += state;
        self.joined.push(state);
        Ok(())
    }

    fn finish(self) -> Result<(i64, Vec<i64>)> {
        Ok((self.total, self.joined))
    }
}

/// A table of stretches of `lengths` bytes, in that order; its row keeps the
/// length of each whose place `keeps` says.
fn table(lengths: &[usize], keeps: impl Fn(usize) -> bool) -> (tempfile::TempDir, Table) {
    let dir = tempfile::tempdir().unwrap();
    let config = Config { durability: Durability::Os, ..Config::default() };
    let file = File::open(dir.path().join("test.db"), config).unwrap();
    let rows: Vec<(usize, bool)> = lengths.iter().enumerate().map(|(at, length)| (*length, keeps(at))).collect();
    file.transaction(|tx| -> Result<()> {
        let failed = |error| sql_error("write the stretches", error);
        tx.execute_batch("create table stretches (place integer primary key, kept integer, body blob not null)")
            .map_err(failed)?;
        for (length, kept) in rows {
            let kept = kept.then_some(length as i64);
            tx.execute("insert into stretches (kept, body) values (?1, zeroblob(?2))", (kept, length as i64))
                .map_err(failed)?;
        }
        Ok(())
    })
    .unwrap();
    (dir, Table { file })
}

const WIDE: Room = Room { bytes: 1 << 20, time: Duration::from_secs(5), beside: 0 };

fn lengths_of(table: &Table, room: Room, memory: &Arc<Memory>) -> Result<((i64, Vec<i64>), Counted)> {
    run(table, Lengths::default(), room, memory, "a test's walk")
}

#[test]
fn a_stretch_its_row_answers_is_never_read_and_the_others_are_read_and_counted() {
    let (_dir, table) = table(&[10, 20, 30, 40], |at| at % 2 == 0);
    let memory = Memory::new(u64::MAX);
    let ((total, joined), counted) = lengths_of(&table, WIDE, &memory).unwrap();
    assert_eq!((total, joined), (100, vec![10, 20, 30, 40]), "each once, in the order of the places");
    assert_eq!(counted, Counted { kept: 2, read: 2, bytes: 60, snapshots: 1 });
    assert_eq!(memory.used(), 0, "what the walk held went back");

    let (_dir, kept) = table_of_kept(1000);
    let (_, counted) = lengths_of(&kept, WIDE, &memory).unwrap();
    assert_eq!((counted.read, counted.bytes), (0, 0), "a walk every row answers copies no byte");
}

fn table_of_kept(stretches: usize) -> (tempfile::TempDir, Table) {
    table(&vec![7; stretches], |_| true)
}

#[test]
fn a_snapshot_ends_at_its_room_and_the_next_goes_on_after_the_last_stretch_taken() {
    let (_dir, table) = table(&[100; 10], |_| false);
    let memory = Memory::new(u64::MAX);
    let narrow = Room { bytes: 250, ..WIDE };
    let ((total, joined), counted) = lengths_of(&table, narrow, &memory).unwrap();
    assert_eq!((total, joined.len()), (1000, 10), "each stretch once across the snapshots");
    assert_eq!(counted.snapshots, 4, "three stretches a snapshot pass 250 bytes: 3, 3, 3 and 1");

    let no_time = Room { time: Duration::ZERO, ..WIDE };
    let ((total, _), counted) = lengths_of(&table, no_time, &memory).unwrap();
    assert_eq!((total, counted.snapshots), (1000, 10), "a snapshot out of time takes one stretch and goes on");
}

#[test]
fn what_a_walk_holds_is_the_stores_memory_to_refuse_and_a_cancel_stops_it() {
    let (_dir, table) = table(&[4096], |_| false);
    let small = Memory::new(1024);
    let refused = lengths_of(&table, Room { bytes: 512, ..WIDE }, &small).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Limit, "{refused}");
    assert_eq!(refused.fact("limit"), Some(crate::limits::STORE_MEMORY.name), "{refused}");
    assert_eq!(small.used(), 0);

    let (_dir, rows) = self::table(&[100; 10], |_| false);
    let ((total, _), counted) = lengths_of(&rows, WIDE, &small).unwrap();
    assert_eq!(total, 1000, "a store of less memory than a walk's room still answers");
    assert_eq!(counted.snapshots, 4, "a snapshot takes a quarter of the store's memory, 256 bytes: 3, 3, 3 and 1");
    assert_eq!(small.used(), 0);

    let token = CancellationToken::new();
    token.cancel();
    let cancelled = token.run(|| lengths_of(&table, WIDE, &Memory::new(u64::MAX))).unwrap_err();
    assert_eq!(cancelled.kind(), ErrorKind::Cancelled, "{cancelled}");
}
