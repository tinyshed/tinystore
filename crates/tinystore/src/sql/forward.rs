//! A write on a copy of a database, passed to the file's home: its
//! statements as their text and values, run there on the same database.
//!
//! ```text
//! name         the database's
//! u8 call      0 one statement, 1 a batch of them, 2 one that keeps the rows it changes
//! statements   each its text, then its values: u8 0 null, 1 integer,
//!              2 real, 3 text, 4 blob, and the value
//! keeping      call 2's: its table, history and version column, then keep,
//!              merge and by, each after u8 1, or 0 for none, then the time
//!              and u8 0 milliseconds, 1 seconds
//! ```
//!
//! An undo goes as call 3: its id, then u8 1 to take back all of it or none.
//! Its answer is the rows that went back, the rows that did not, each its
//! table, its key's values and its columns, and the id that redoes it.
//!
//! A write of a log goes as call 4, what it does in its first byte, and is
//! answered with one number: see [`log_out`].
//!
//! A home of an earlier release refuses calls 2, 3 and 4, having written
//! nothing: the bytes after the call are none it knows.

use std::time::Duration;

use super::changes::{Skipped, Undone};
use super::database::Done;
use super::history::Keeping;
use super::live::RowKey;
use super::log::{Compacting, LogCall};
use super::mark::Unit;
use super::statement::Sql;
use super::values::Value;
use crate::clock::millis;
use crate::replication::{In, Out};
use crate::{Error, ErrorKind, Result, Store};

pub(crate) use crate::engine::database_file as file_of;

/// The call that takes a transaction back.
const UNDO: u8 = 3;
/// The call that writes a log.
const LOG: u8 = 4;

/// Passes statements to the home of the copy the database `name` is, as
/// one statement or as a batch, and gives what each did.
pub(crate) fn pass_on(store: &Store, name: &str, statements: &[Sql], batch: bool) -> Result<Vec<Done>> {
    if let Some(why) = statements.iter().find_map(Sql::why_refused) {
        return Err(Error::invalid(why.to_owned()));
    }
    let mut out = Out(vec![crate::replication::SQL]);
    out.text(name);
    let keeping = statements.first().filter(|_| !batch).and_then(Sql::keeping);
    out.byte(match keeping {
        Some(_) => 2,
        None => u8::from(batch),
    });
    out.count(statements.len());
    for statement in statements {
        out.text(statement.text());
        out.count(statement.values().len());
        for value in statement.values() {
            value_out(&mut out, value);
        }
    }
    if let Some(keeping) = keeping {
        keeping_out(&mut out, keeping);
    }
    let answer = crate::replication::pass_on(store, &file_of(name), out.0)?;
    let mut at = In { bytes: &answer, at: 0 };
    (0..at.count()?).map(|_| Ok(Done { changes: at.long()?, last_insert_rowid: at.long()? as i64 })).collect()
}

/// Passes an undo to the home of the copy the database `name` is, and gives
/// what it took back.
pub(crate) fn pass_an_undo_on(store: &Store, name: &str, undo: &str, if_unchanged: bool) -> Result<Undone> {
    let mut out = Out(vec![crate::replication::SQL]);
    out.text(name).byte(UNDO).count(0).text(undo).byte(u8::from(if_unchanged));
    let answer = crate::replication::pass_on(store, &file_of(name), out.0)?;
    let mut at = In { bytes: &answer, at: 0 };
    let undone = at.long()?;
    let skipped = (0..at.count()?).map(|_| {
        let table = at.text()?;
        let key = (0..at.count()?).map(|_| value_in(&mut at)).collect::<Result<_>>()?;
        let columns = (0..at.count()?).map(|_| at.text()).collect::<Result<_>>()?;
        Ok(Skipped { table, key: RowKey(key), columns })
    });
    let skipped = skipped.collect::<Result<_>>()?;
    Ok(Undone { undone, skipped, redo: at.maybe_text()? })
}

/// Runs at the home an undo another node passed on.
fn run_an_undo(store: &Store, name: &str, at: &mut In<'_>) -> Result<Vec<u8>> {
    at.count()?;
    let (undo, if_unchanged) = (at.text()?, at.byte()? == 1);
    if !at.done() {
        return Err(corrupt("its undo"));
    }
    let back = store.database(name).open()?.undo_as(&undo, if_unchanged)?;
    let mut out = Out(Vec::new());
    out.long(back.undone).list(&back.skipped, |out, one| {
        out.text(&one.table).list(&one.key.0, value_out);
        out.list(&one.columns, |out, column| {
            out.text(column);
        });
    });
    out.maybe_text(back.redo.as_deref());
    Ok(out.0)
}

/// Passes a write of a log to the home of the copy the database `name` is.
pub(crate) fn pass_a_log_call_on(store: &Store, name: &str, call: &LogCall) -> Result<u64> {
    let mut out = Out(vec![crate::replication::SQL]);
    out.text(name).byte(LOG).count(0);
    log_out(&mut out, call);
    let answer = crate::replication::pass_on(store, &file_of(name), out.0)?;
    In { bytes: &answer, at: 0 }.long()
}

/// A write of a log, each text as `text` writes it and a number as `long`:
///
/// ```text
/// 0 open      the log, its keep
/// 1 append    the log, the key, the value, the number expected
/// 2 compact   the log, the key, the state, the number it began after, the number it goes up to
/// 3 drop      the log
/// 4 follow    the table, its keep
/// 5 unfollow  the table
/// 6 delete    the log, the key
/// ```
fn log_out(out: &mut Out, call: &LogCall) {
    let kept = |keep: &Option<Duration>| keep.map(|keep| millis(keep).unsigned_abs());
    match call {
        LogCall::Open { log, keep } => out.byte(0).text(log).maybe_long(kept(keep)),
        LogCall::Append { log, key, value, if_seq } => {
            out.byte(1).text(log).text(key);
            value_out(out, value);
            out.maybe_long(*if_seq)
        }
        LogCall::Compact { log, key, made } => {
            out.byte(2).text(log).text(key);
            value_out(out, &made.state);
            out.long(made.gone).long(made.through)
        }
        LogCall::Drop { log } => out.byte(3).text(log),
        LogCall::OpenChanges { table, keep } => out.byte(4).text(table).maybe_long(kept(keep)),
        LogCall::DropChanges { table } => out.byte(5).text(table),
        LogCall::Delete { log, key } => out.byte(6).text(log).text(key),
    };
}

fn log_in(at: &mut In<'_>) -> Result<LogCall> {
    let keep = |at: &mut In<'_>| Ok::<_, Error>(at.maybe_long()?.map(Duration::from_millis));
    Ok(match at.byte()? {
        0 => LogCall::Open { log: at.text()?, keep: keep(at)? },
        1 => LogCall::Append { log: at.text()?, key: at.text()?, value: value_in(at)?, if_seq: at.maybe_long()? },
        2 => {
            let (log, key, state) = (at.text()?, at.text()?, value_in(at)?);
            LogCall::Compact { log, key, made: Compacting { state, gone: at.long()?, through: at.long()? } }
        }
        3 => LogCall::Drop { log: at.text()? },
        4 => LogCall::OpenChanges { table: at.text()?, keep: keep(at)? },
        5 => LogCall::DropChanges { table: at.text()? },
        6 => LogCall::Delete { log: at.text()?, key: at.text()? },
        _ => return Err(corrupt("a log's write of no kind known")),
    })
}

/// Runs at the home a write of a log another node passed on.
fn run_a_log_call(store: &Store, name: &str, at: &mut In<'_>) -> Result<Vec<u8>> {
    at.count()?;
    let call = log_in(at)?;
    if !at.done() {
        return Err(corrupt("a log's write"));
    }
    let wrote = store.database(name).open()?.write_log_of_a_copy(call)?;
    let mut out = Out(Vec::new());
    out.long(wrote);
    Ok(out.0)
}

/// Runs at the home statements another node passed on, and gives the
/// answer's bytes and the file they wrote.
pub(crate) fn run(store: &Store, bytes: &[u8]) -> Result<(Vec<u8>, String)> {
    let mut at = In { bytes, at: 0 };
    let name = at.text()?;
    let call = at.byte()?;
    if call == UNDO {
        return run_an_undo(store, &name, &mut at).map(|answer| (answer, file_of(&name)));
    }
    if call == LOG {
        return run_a_log_call(store, &name, &mut at).map(|answer| (answer, file_of(&name)));
    }
    let batch = call == 1;
    let mut statements = Vec::new();
    for _ in 0..at.count()? {
        let text = at.text()?;
        let values = (0..at.count()?).map(|_| value_in(&mut at)).collect::<Result<Vec<_>>>()?;
        statements.push(Sql::with_values(text, values));
    }
    if call == 2 {
        let keeping = keeping_in(&mut at)?;
        statements = statements.into_iter().map(|statement| statement.keep(Some(keeping.clone()))).collect();
    }
    if !at.done() || (!batch && statements.len() != 1) {
        return Err(corrupt("its statements"));
    }
    let db = store.database(&name).open()?;
    let done = if batch { db.batch(statements)? } else { vec![db.exec(statements.remove(0))?] };
    let mut out = Out(Vec::new());
    out.list(&done, |out, one| {
        out.long(one.changes).long(one.last_insert_rowid as u64);
    });
    Ok((out.0, file_of(&name)))
}

fn keeping_out(out: &mut Out, keeping: &Keeping) {
    out.text(&keeping.table).text(&keeping.history).text(&keeping.version);
    out.maybe_long(keeping.keep).maybe_long(keeping.merge.map(|merge| merge as u64)).maybe_text(keeping.by.as_deref());
    out.long(keeping.now as u64).byte(u8::from(keeping.unit == Unit::Seconds));
}

fn keeping_in(at: &mut In<'_>) -> Result<Keeping> {
    Ok(Keeping {
        table: at.text()?,
        history: at.text()?,
        version: at.text()?,
        keep: at.maybe_long()?,
        merge: at.maybe_long()?.map(|merge| merge as i64),
        by: at.maybe_text()?,
        now: at.long()? as i64,
        unit: if at.byte()? == 1 { Unit::Seconds } else { Unit::Millis },
    })
}

fn value_out(out: &mut Out, value: &Value) {
    match value {
        Value::Null => out.byte(0),
        Value::Integer(n) => out.byte(1).long(*n as u64),
        Value::Real(x) => out.byte(2).long(x.to_bits()),
        Value::Text(text) => out.byte(3).text(text),
        Value::Blob(bytes) => out.byte(4).bytes(bytes),
    };
}

fn value_in(at: &mut In<'_>) -> Result<Value> {
    Ok(match at.byte()? {
        0 => Value::Null,
        1 => Value::Integer(at.long()? as i64),
        2 => Value::Real(f64::from_bits(at.long()?)),
        3 => Value::Text(at.text()?),
        4 => Value::Blob(at.bytes()?.to_vec()),
        _ => return Err(corrupt("a value")),
    })
}

fn corrupt(what: &str) -> Error {
    Error::new(ErrorKind::Corrupt, format!("a sql write passed on: {what}"))
}
