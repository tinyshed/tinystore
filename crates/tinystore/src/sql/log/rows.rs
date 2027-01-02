//! A log's rows in its database's file: what an append, a page, a compaction
//! and a drop read and write, each inside a transaction or a snapshot its
//! caller holds.

use std::sync::Arc;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, ToSql};

use super::KeptLog;
use crate::clock::millis;
use crate::sql::rows::Held;
use crate::sql::values::Value;
use crate::sqlite::{Migration, sql_error};
use crate::{Error, ErrorKind, Memory, Result, reasons};

pub(super) const HISTORY: &str = "log";
pub(super) const MIGRATIONS: &[Migration] =
    &[Migration::of(1, "0001_log.sql", include_str!("migrations/0001_log.sql"))];

const IS_KEPT: &str = "select exists (select 1 from sqlite_schema where name = '_tinystore_logs')";
const FIND_LOG: &str = "select id, keep from _tinystore_logs where name = ?1";
const KEPT_LOGS: &str = "select coalesce(name, of_table), of_table is not null, keep from _tinystore_logs
    where name is not null or of_table is not null order by 2, 1";
const ADD_LOG: &str = "insert into _tinystore_logs (name, keep) values (?1, ?2)";
const SET_KEEP: &str = "update _tinystore_logs set keep = ?2 where id = ?1";
const FORGET_LOG: &str = "update _tinystore_logs set name = null where name = ?1";
const FIND_KEY: &str = "select id, gone, due from _tinystore_log_keys where log = ?1 and key = ?2";
const ADD_KEY: &str = "insert into _tinystore_log_keys (log, key, due) values (?1, ?2, ?3) returning id";
const SET_DUE: &str = "update _tinystore_log_keys set due = ?2 where id = ?1";
const SET_GONE: &str = "update _tinystore_log_keys set gone = ?2, due = ?3 where id = ?1";
const NEWEST: &str = "select max(seq) from _tinystore_log_entries where key = ?1";
const ADD_ENTRY: &str = "insert into _tinystore_log_entries (key, seq, at, value) values (?1, ?2, ?3, ?4)";
const READ_ENTRIES: &str = "select seq, at, op, value from _tinystore_log_entries
    where key = ?1 and seq > ?2 order by seq limit cast(?3 as integer)";
const READ_STATE: &str = "select value from _tinystore_log_states where key = ?1";
const DROP_ENTRIES: &str = "delete from _tinystore_log_entries where key = ?1";
const DROP_STATE: &str = "delete from _tinystore_log_states where key = ?1";
const EMPTY_KEY: &str = "update _tinystore_log_keys set gone = ?2, due = null where id = ?1";
const WRITE_STATE: &str = "insert into _tinystore_log_states (key, value) values (?1, ?2)
    on conflict (key) do update set value = excluded.value";

/// The bytes of entries a page holds at most, its first whatever its size.
const PAGE_BYTES: usize = 1 << 20;
/// The entries a page holds at most.
pub(crate) const PAGE_ENTRIES: usize = 1000;

pub(super) const KEEPS: &str = "a log opened with keep drops its entries by their age, and compacts none";

fn failed(error: rusqlite::Error) -> Error {
    sql_error("a log", error)
}

pub(super) fn run(connection: &Connection, text: &str, values: &[&dyn ToSql]) -> Result<usize> {
    connection.prepare_cached(text).and_then(|mut statement| statement.execute(values)).map_err(failed)
}

/// A number of an entry as SQLite keeps it, and back.
fn as_kept(seq: u64) -> i64 {
    i64::try_from(seq).unwrap_or(i64::MAX)
}

fn numbered(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<u64> {
    row.get::<_, i64>(at).map(i64::unsigned_abs)
}

/// Whether the file holds the tables logs are kept in.
pub(super) fn is_kept(connection: &Connection) -> Result<bool> {
    connection.prepare_cached(IS_KEPT).and_then(|mut kept| kept.query_row([], |row| row.get(0))).map_err(failed)
}

/// An append log as its row has it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Opened {
    pub(super) id: i64,
    pub(super) keep: Option<i64>,
}

impl Opened {
    /// The log `name`, `NotFound` where the file holds none, as one dropped.
    pub(super) fn find(connection: &Connection, name: &str) -> Result<Opened> {
        Opened::held(connection, name)?.ok_or_else(|| Error::not_found("no such log: open it first"))
    }

    pub(super) fn held(connection: &Connection, name: &str) -> Result<Option<Opened>> {
        let mut find = connection.prepare_cached(FIND_LOG).map_err(failed)?;
        find.query_row([name], |row| Ok(Opened { id: row.get(0)?, keep: row.get(1)? })).optional().map_err(failed)
    }

    /// Whether an open that asks for `keep` has nothing left to write: one
    /// that asks for none changes nothing of what the log keeps.
    pub(super) fn keeps(&self, keep: Option<Duration>) -> bool {
        keep.is_none_or(|keep| self.keep == Some(millis(keep)))
    }
}

/// Every log of the file, the tables' changes last.
pub(super) fn kept_logs(connection: &Connection) -> Result<Vec<KeptLog>> {
    let mut select = connection.prepare_cached(KEPT_LOGS).map_err(failed)?;
    let rows = select.query_map([], |row| {
        let keep = row.get::<_, Option<i64>>(2)?.map(|keep| Duration::from_millis(keep.unsigned_abs()));
        Ok(KeptLog { name: row.get(0)?, of_table: row.get(1)?, keep })
    });
    rows.and_then(Iterator::collect).map_err(failed)
}

/// Makes the log `name` where the file holds none, and gives it `keep` when
/// one was asked.
pub(super) fn open(connection: &Connection, name: &str, keep: Option<Duration>) -> Result<()> {
    match Opened::held(connection, name)? {
        None => run(connection, ADD_LOG, &[&name, &keep.map(millis)]).map(drop),
        Some(log) if log.keeps(keep) => Ok(()),
        Some(log) => run(connection, SET_KEEP, &[&log.id, &keep.map(millis)]).map(drop),
    }
}

/// Drops the log `name`, so that its name may be another's at once; upkeep
/// takes its rows out. Says whether there was one.
pub(super) fn drop_log(connection: &Connection, name: &str) -> Result<bool> {
    run(connection, FORGET_LOG, &[&name]).map(|forgotten| forgotten > 0)
}

/// A key's row: entries up to `gone` were compacted or dropped.
#[derive(Clone, Copy, Debug)]
pub(super) struct KeyRow {
    pub(super) id: i64,
    pub(super) gone: u64,
    due: Option<i64>,
}

impl KeyRow {
    pub(super) fn at(id: i64, gone: i64) -> KeyRow {
        KeyRow { id, gone: gone.unsigned_abs(), due: None }
    }

    pub(super) fn find(connection: &Connection, log: i64, key: &str) -> Result<Option<KeyRow>> {
        let mut find = connection.prepare_cached(FIND_KEY).map_err(failed)?;
        find.query_row((log, key), |row| Ok(KeyRow { id: row.get(0)?, gone: numbered(row, 1)?, due: row.get(2)? }))
            .optional()
            .map_err(failed)
    }

    /// The number of its newest entry, or of the last it had.
    pub(super) fn newest(&self, connection: &Connection) -> Result<u64> {
        let mut newest = connection.prepare_cached(NEWEST).map_err(failed)?;
        let newest: Option<i64> = newest.query_row([self.id], |row| row.get(0)).map_err(failed)?;
        Ok(newest.unwrap_or(0).unsigned_abs().max(self.gone))
    }

    /// Lets go of its entries up to `gone`: they are read no more from here
    /// on, and upkeep takes their rows out.
    pub(super) fn let_go(&self, connection: &Connection, gone: u64) -> Result<()> {
        run(connection, SET_GONE, &[&self.id, &as_kept(gone), &LEFT]).map(drop)
    }
}

/// The `due` of a key whose rows up to `gone` are still to be taken out.
pub(super) const LEFT: i64 = 0;

/// Appends `value` under `key` with the next number of the key, which it
/// gives; with `if_seq` only while that is the newest entry's number.
pub(super) fn append(
    connection: &Connection,
    (name, key): (&str, &str),
    (value, if_seq): (&Value, Option<u64>),
    now: i64,
) -> Result<u64> {
    let log = Opened::find(connection, name)?;
    let held = KeyRow::find(connection, log.id, key)?;
    let newest = held.map_or(Ok(0), |row| row.newest(connection))?;
    if let Some(expected) = if_seq.filter(|expected| *expected != newest) {
        let why = format!("its newest entry is {newest}, and {expected} was expected");
        return Err(reasons::SQL_APPEND_RACED.error(why));
    }
    let id = match held {
        Some(row) => {
            if row.due.is_none() {
                run(connection, SET_DUE, &[&row.id, &now])?;
            }
            row.id
        }
        None => {
            let mut add = connection.prepare_cached(ADD_KEY).map_err(failed)?;
            add.query_row((log.id, key, now), |row| row.get(0)).map_err(failed)?
        }
    };
    let seq = newest + 1;
    run(connection, ADD_ENTRY, &[&id, &as_kept(seq), &now, value])?;
    Ok(seq)
}

/// Takes out every entry of a key and its state; says whether it had any. The
/// rows go in this commit, those a compaction left for upkeep too, however
/// many they are: whoever asks for it is told they are gone.
///
/// The delete takes the key's next number itself, so that a reader that holds
/// the newest entry is given a reset as one behind it is, and an append that
/// expects that entry is a conflict. The key's row stays, which keeps a number
/// from being given twice.
pub(super) fn delete(connection: &Connection, (name, key): (&str, &str)) -> Result<bool> {
    let log = Opened::find(connection, name)?;
    let Some(row) = KeyRow::find(connection, log.id, key)? else { return Ok(false) };
    let newest = row.newest(connection)?;
    run(connection, DROP_ENTRIES, &[&row.id])?;
    let had_a_state = run(connection, DROP_STATE, &[&row.id])? > 0;
    let held = had_a_state || newest > row.gone;
    let gone = if held { newest + 1 } else { row.gone };
    run(connection, EMPTY_KEY, &[&row.id, &as_kept(gone)])?;
    Ok(held)
}

/// An entry as its row holds it; `op` is a table's change's.
#[derive(Clone, Debug)]
pub(crate) struct RawEntry {
    pub(crate) seq: u64,
    pub(crate) at: i64,
    pub(crate) op: Option<i64>,
    pub(crate) value: Value,
}

/// What stands for the entries a reader asked for that the log has no more.
#[derive(Clone, Debug)]
pub(crate) struct RawReset {
    /// Entries go on after this number.
    pub(crate) seq: u64,
    /// What the entries up to `seq` were compacted to; none where they were
    /// dropped.
    pub(crate) state: Option<Value>,
}

/// Entries of one key in their order, as one snapshot holds them.
#[derive(Debug, Default)]
pub(crate) struct RawPage {
    pub(crate) reset: Option<RawReset>,
    pub(crate) entries: Vec<RawEntry>,
    /// The number of the key's newest entry, or of the last it had; 0 for a
    /// key nothing was appended under.
    pub(crate) newest: u64,
    /// The store's memory the entries hold.
    pub(crate) held: Held,
}

impl RawPage {
    /// The number a reader goes on after; none once it holds the newest.
    pub(crate) fn next(&self) -> Option<u64> {
        self.entries.last().map(|entry| entry.seq).filter(|last| *last < self.newest)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.reset.is_none() && self.entries.is_empty()
    }
}

/// What a page is asked for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Asked {
    pub(crate) after: u64,
    pub(crate) limit: usize,
}

/// The entries of a key after a number, `limit` of them at most and a
/// megabyte, past which the next page begins. A number before what was
/// compacted or dropped gives a reset first and what comes after it, and so
/// does one past the newest entry, which another copy of the file gave: in a
/// backup restored, say. A node's copy may be behind the home that gave the
/// number, and gives nothing yet.
pub(super) fn page(
    connection: &Connection,
    row: Option<KeyRow>,
    asked: Asked,
    (memory, is_copy): (&Arc<Memory>, bool),
) -> Result<RawPage> {
    let mut page = RawPage { held: Held::of(memory), ..RawPage::default() };
    let (gone, id) = row.map_or((0, None), |row| (row.gone, Some(row.id)));
    page.newest = row.map_or(Ok(0), |row| row.newest(connection))?;
    let ahead = asked.after > page.newest;
    if ahead && is_copy {
        return Ok(page);
    }
    let (mut after, mut bytes) = (asked.after, 0);
    if ahead || after < gone {
        let state = id.map_or(Ok(None), |id| state_of(connection, id))?;
        bytes = state.as_ref().map_or(0, Value::size);
        page.held.reach(bytes as u64)?;
        page.reset = Some(RawReset { seq: gone, state });
        after = gone;
    }
    let Some(id) = id else { return Ok(page) };
    let limit = asked.limit.clamp(1, PAGE_ENTRIES) as i64;
    let mut select = connection.prepare_cached(READ_ENTRIES).map_err(failed)?;
    let mut rows = select.query((id, as_kept(after), limit)).map_err(failed)?;
    let mut of_entries = 0;
    while let Some(row) = rows.next().map_err(failed)? {
        let value = Value::of(row.get_ref(3).map_err(failed)?);
        of_entries += value.size();
        if of_entries > PAGE_BYTES && !page.entries.is_empty() {
            break;
        }
        page.held.reach((bytes + of_entries) as u64)?;
        let entry = || Ok(RawEntry { seq: numbered(row, 0)?, at: row.get(1)?, op: row.get(2)?, value });
        page.entries.push(entry().map_err(failed)?);
    }
    Ok(page)
}

fn state_of(connection: &Connection, key: i64) -> Result<Option<Value>> {
    let mut read = connection.prepare_cached(READ_STATE).map_err(failed)?;
    read.query_row([key], |row| row.get_ref(0).map(Value::of)).optional().map_err(failed)
}

/// What a compaction writes: `state` in the place of every entry up to
/// `through`, made from the log as it stood with `gone` let go.
#[derive(Clone, Debug)]
pub(crate) struct Compacting {
    pub(crate) gone: u64,
    pub(crate) through: u64,
    pub(crate) state: Value,
}

/// Puts a state in the place of the entries it was made of: a `Conflict`
/// where the key was compacted since they were read. Entries appended
/// meanwhile stay.
pub(super) fn compact(connection: &Connection, (name, key): (&str, &str), made: &Compacting) -> Result<()> {
    let log = Opened::find(connection, name)?;
    refuse_keep(&log)?;
    let row = KeyRow::find(connection, log.id, key)?;
    let Some(row) = row.filter(|row| row.gone == made.gone) else {
        return Err(compacted_meanwhile());
    };
    if made.through <= row.gone || made.through > row.newest(connection)? {
        return Err(Error::invalid(format!("a state of entries up to {}, which the key has not", made.through)));
    }
    run(connection, WRITE_STATE, &[&row.id, &made.state])?;
    row.let_go(connection, made.through)
}

pub(super) fn compacted_meanwhile() -> Error {
    Error::new(ErrorKind::Conflict, "the key was compacted meanwhile, and nothing was written")
}

/// A log drops its entries by their age or folds them into a state: a state
/// would have to go with the entries it was made of.
pub(super) fn refuse_keep(log: &Opened) -> Result<()> {
    match log.keep {
        None => Ok(()),
        Some(_) => Err(reasons::SQL_COMPACT_WITH_KEEP.error(KEEPS)),
    }
}
