//! What upkeep takes out of a file's logs, a bounded step a commit: entries
//! past what their log keeps, those a compaction put a state in the place of,
//! and the logs that were dropped.
//!
//! ```text
//! an append log   each entry has its time: a key is due once its oldest entry is past keep
//! a table's       a trigger knows no clock of the store's: a mark says how far it had come, and when
//! ```

use rusqlite::{Connection, OptionalExtension};

use super::rows::{KeyRow, LEFT, run};
use crate::sqlite::{Tx, sql_error};
use crate::touched;
use crate::{Error, Result};

/// The entries one commit takes out at most, so that none holds the writer
/// for long.
const STEP: i64 = 10_000;
/// A table's log is marked this often within the time it keeps, or each pass
/// of upkeep where that is longer: an entry outlives its time by as much.
const MARKS: i64 = 100;

const LOGS: &str = "select id, name is null and of_table is null, of_table, keep from _tinystore_logs order by id";
const DUE_KEY: &str = "select id, gone from _tinystore_log_keys
    where log = ?1 and due is not null and due <= ?2 order by due limit 1";
const ANY_KEY: &str = "select id from _tinystore_log_keys where log = ?1 limit 1";
const TABLES_KEY: &str = "select id, gone from _tinystore_log_keys where log = ?1";
/// The last of the oldest entries that are past their time, in a step of them:
/// the one before the first that is not, since a clock set back may have given
/// a later entry an earlier time.
const PAST: &str = "select coalesce(min(case when seq > ?2 and at > ?4 then seq end) - 1, max(seq)) from (
        select seq, at from _tinystore_log_entries where key = ?1 order by seq limit cast(?3 as integer)
    )";
const DROP_ENTRIES: &str = "delete from _tinystore_log_entries where key = ?1 and seq <= ?2";
const OLDEST: &str = "select seq, at from _tinystore_log_entries where key = ?1 order by seq limit 1";
const SET_GONE: &str = "update _tinystore_log_keys set gone = max(gone, ?2), due = ?3 where id = ?1";
const DROP_STATE: &str = "delete from _tinystore_log_states where key = ?1";
const DROP_MARKS: &str = "delete from _tinystore_log_marks where key = ?1 and seq <= ?2";
const DROP_KEY: &str = "delete from _tinystore_log_keys where id = ?1";
const DROP_LOG: &str = "delete from _tinystore_logs where id = ?1";
const LAST_MARK: &str = "select at, seq from _tinystore_log_marks where key = ?1 order by at desc limit 1";
const ADD_MARK: &str = "insert or replace into _tinystore_log_marks (key, at, seq) values (?1, ?2, ?3)";
const PAST_MARK: &str = "select max(seq) from _tinystore_log_marks where key = ?1 and at <= ?2";

fn failed(error: rusqlite::Error) -> Error {
    sql_error("a log's upkeep", error)
}

struct LogRow {
    id: i64,
    dropped: bool,
    of_table: Option<String>,
    keep: Option<i64>,
}

fn logs(connection: &Connection) -> Result<Vec<LogRow>> {
    let mut select = connection.prepare_cached(LOGS).map_err(failed)?;
    let rows = select.query_map([], |row| {
        Ok(LogRow { id: row.get(0)?, dropped: row.get(1)?, of_table: row.get(2)?, keep: row.get(3)? })
    });
    rows.and_then(Iterator::collect).map_err(failed)
}

fn two(connection: &Connection, text: &str, values: impl rusqlite::Params) -> Result<Option<(i64, i64)>> {
    let mut select = connection.prepare_cached(text).map_err(failed)?;
    select.query_row(values, |row| Ok((row.get(0)?, row.get(1)?))).optional().map_err(failed)
}

fn number(connection: &Connection, text: &str, values: impl rusqlite::Params) -> Result<Option<i64>> {
    let mut select = connection.prepare_cached(text).map_err(failed)?;
    select.query_row(values, |row| row.get(0)).optional().map(Option::flatten).map_err(failed)
}

/// Takes the next step at `now`, unix milliseconds; says whether another is
/// due at once.
pub(super) fn step(tx: &Tx<'_>, now: i64) -> Result<bool> {
    for log in logs(tx)? {
        let more = match &log.of_table {
            _ if log.dropped => take_out_dropped(tx, &log)?,
            Some(table) => keep_a_tables(tx, &log, table, now)?,
            None => keep_an_append_logs(tx, &log, now)?,
        };
        if more {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a step at `now` has anything to do, read on a reader, so that an
/// idle file is not written each minute.
pub(super) fn is_due(connection: &Connection, now: i64) -> Result<bool> {
    for log in logs(connection)? {
        let due = match &log.of_table {
            _ if log.dropped => true,
            Some(table) => is_a_tables_due(connection, &log, table, now)?,
            None => two(connection, DUE_KEY, (log.id, cutoff(&log, now)))?.is_some(),
        };
        if due {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The time up to which a log's entries are past what it keeps; for one that
/// keeps them all, the one that says rows are left to take out.
fn cutoff(log: &LogRow, now: i64) -> i64 {
    log.keep.map_or(LEFT, |keep| now.saturating_sub(keep).max(LEFT))
}

fn keep_an_append_logs(tx: &Tx<'_>, log: &LogRow, now: i64) -> Result<bool> {
    let cutoff = cutoff(log, now);
    let Some((key, gone)) = two(tx, DUE_KEY, (log.id, cutoff))? else { return Ok(false) };
    // an entry of the time 0 is no older than one that is kept for ever
    let past_time = if log.keep.is_some() { cutoff } else { i64::MIN };
    let past = number(tx, PAST, (key, gone, STEP, past_time))?.unwrap_or(gone);
    run(tx, DROP_ENTRIES, &[&key, &past])?;
    if past > gone {
        // dropped by age past what the state was made of: it says nothing of them
        run(tx, DROP_STATE, &[&key])?;
    }
    let due = two(tx, OLDEST, [key])?.map(|(seq, at)| if seq <= gone { LEFT } else { at });
    run(tx, SET_GONE, &[&key, &past, &due])?;
    Ok(true)
}

/// Whether a table's log has a mark to make, entries to take out, or a table
/// that is gone.
fn is_a_tables_due(connection: &Connection, log: &LogRow, table: &str, now: i64) -> Result<bool> {
    let Some((key, gone)) = two(connection, TABLES_KEY, [log.id])? else { return Ok(false) };
    let row = KeyRow::at(key, gone);
    if number(connection, "select min(seq) from _tinystore_log_entries where key = ?1", [key])?
        .is_some_and(|oldest| oldest <= gone)
    {
        return Ok(true);
    }
    if !touched::has_table(connection, table)? {
        let newest = row.newest(connection)? as i64;
        return Ok(newest > gone || touched::is_followed(connection, &super::table::follower(key))?);
    }
    let Some(keep) = log.keep else { return Ok(false) };
    Ok(number(connection, PAST_MARK, (key, now.saturating_sub(keep)))?.is_some()
        || is_mark_due(connection, &row, (keep, now))?)
}

fn is_mark_due(connection: &Connection, row: &KeyRow, (keep, now): (i64, i64)) -> Result<bool> {
    let newest = row.newest(connection)? as i64;
    Ok(match two(connection, LAST_MARK, [row.id])? {
        Some((at, seq)) => newest > seq && now.saturating_sub(at) >= keep / MARKS,
        None => newest > row.gone as i64,
    })
}

fn keep_a_tables(tx: &Tx<'_>, log: &LogRow, table: &str, now: i64) -> Result<bool> {
    let Some((key, mut gone)) = two(tx, TABLES_KEY, [log.id])? else { return Ok(false) };
    let row = KeyRow::at(key, gone);
    if !touched::has_table(tx, table)? {
        // whoever held a place in it has none in the table that comes back
        touched::unfollow(tx, &super::table::follower(key))?;
        let newest = row.newest(tx)? as i64;
        gone = if newest > gone { newest + 1 } else { gone };
    } else if let Some(keep) = log.keep {
        gone = gone.max(number(tx, PAST_MARK, (key, now.saturating_sub(keep)))?.unwrap_or(gone));
        if is_mark_due(tx, &row, (keep, now))? {
            run(tx, ADD_MARK, &[&key, &now, &(row.newest(tx)? as i64)])?;
        }
    }
    run(tx, DROP_MARKS, &[&key, &gone])?;
    run(tx, SET_GONE, &[&key, &gone, &None::<i64>])?;
    take_out(tx, key, gone)
}

/// Takes out a step of the rows of a key up to `gone`; says whether more may
/// be left.
fn take_out(tx: &Tx<'_>, key: i64, gone: i64) -> Result<bool> {
    let Some(last) = number(tx, PAST, (key, gone, STEP, i64::MIN))? else { return Ok(false) };
    run(tx, DROP_ENTRIES, &[&key, &last]).map(|removed| removed as i64 >= STEP)
}

/// A step of taking out a log nobody can open again.
fn take_out_dropped(tx: &Tx<'_>, log: &LogRow) -> Result<bool> {
    let Some(key) = number(tx, ANY_KEY, [log.id])? else {
        return run(tx, DROP_LOG, &[&log.id]).map(|_| true);
    };
    if !take_out(tx, key, i64::MAX)? {
        run(tx, DROP_STATE, &[&key])?;
        run(tx, DROP_MARKS, &[&key, &i64::MAX])?;
        run(tx, DROP_KEY, &[&key])?;
    }
    Ok(true)
}
