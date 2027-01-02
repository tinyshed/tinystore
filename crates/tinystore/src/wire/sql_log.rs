//! Logs and a table's changes over the protocol: an append queued for the
//! next shared commit, a page, and a tail, each page of it read once the
//! client gave the last one back.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use super::following::{Following, Page};
use super::{Handles, cell_of, part_bound, value_of};
use crate::limits::ROW_BYTES;
use crate::sql::{
    Asked, Compacting, Database, LogCall, PAGE_ENTRIES, RawPage, Source, TableChanges, Tailing, Tx, Value, change_of,
    check_entry,
};
use crate::sync::lock;
use crate::wire::codec::{Cell, Message};
use crate::wire::protocol::{
    Empty, Failure, Handle, SqlDropped, SqlLogAppend, SqlLogAppended, SqlLogCompact, SqlLogDelete, SqlLogDrop,
    SqlLogEntry, SqlLogOpen, SqlLogPage, SqlLogRead, SqlLogReset, SqlTableChange, SqlTableChanges, SqlTableFollow,
    SqlTableRead, SqlTableUnfollow, method,
};
use crate::wire::{Answered, Link};
use crate::{Error, Result};

/// What a message takes beside an entry's value or a state's piece.
const ENVELOPE: usize = 64;

/// A log a connection opened, and its database.
#[derive(Clone)]
pub(super) struct LogHandle {
    database: Database,
    name: String,
}

fn log_of(handles: &Handles, handle: u64) -> Result<LogHandle, Failure> {
    handles.logs.get(handle, || format!("handle {handle} names no log this connection opened"))
}

fn changes_of_table(handles: &Handles, handle: u64) -> Result<TableChanges, Failure> {
    handles.followed.get(handle, || format!("handle {handle} names no table's changes this connection opened"))
}

/// Opens a log, or finds it there for a connection that only reads.
pub(super) fn open(handles: &Handles, body: &[u8], read_only: bool) -> Answered {
    let asked = SqlLogOpen::decode(body)?;
    let database = handles.read(asked.handle)?;
    if read_only {
        database.log_as_it_is(&asked.log)?;
    } else {
        database.takes_writes()?;
        let mut log = database.log::<Vec<u8>>(&asked.log);
        if let Some(keep) = asked.keep {
            log = log.keep(Duration::from_millis(keep));
        }
        log.open()?;
    }
    let handle = handles.logs.keep(LogHandle { database, name: asked.log });
    Ok(Handle { handle }.encode())
}

/// Queues a write of a key; `done` answers it once its commit ends.
pub(super) fn submit(handles: &Handles, (called, body): (u16, &[u8]), done: impl FnOnce(Answered) + Send + 'static) {
    match writing(handles, (called, body)) {
        Ok((database, call)) => database.write_log_then(call, move |wrote| {
            done(wrote.map(|wrote| wrote_as(called, wrote)).map_err(Failure::from));
        }),
        Err(failure) => done(Err(failure)),
    }
}

/// An append or a delete inside a transaction, which commits with it: of a
/// log kept in the transaction's database alone.
pub(super) fn write_in(tx: &Tx<'_>, handles: &Handles, (called, body): (u16, &[u8])) -> Answered {
    let (database, call) = writing(handles, (called, body))?;
    Ok(wrote_as(called, database.write_log_in(tx.transaction(), &call)?))
}

/// The write a call of a key asks for, and the database of its log.
fn writing(handles: &Handles, (called, body): (u16, &[u8])) -> Result<(Database, LogCall), Failure> {
    match called {
        method::SQL_LOG_APPEND => appending(handles, SqlLogAppend::decode(body)?),
        method::SQL_LOG_DELETE => deleting(handles, SqlLogDelete::decode(body)?),
        _ => compacting(handles, SqlLogCompact::decode(body)?),
    }
}

/// What a write of a key answers, from the number its call gave.
fn wrote_as(called: u16, wrote: u64) -> Vec<u8> {
    match called {
        method::SQL_LOG_APPEND => SqlLogAppended { seq: wrote }.encode(),
        method::SQL_LOG_DELETE => SqlDropped { dropped: wrote > 0 }.encode(),
        _ => Empty {}.encode(),
    }
}

fn deleting(handles: &Handles, asked: SqlLogDelete) -> Result<(Database, LogCall), Failure> {
    let LogHandle { database, name } = log_of(handles, asked.log)?;
    Ok((database, LogCall::Delete { log: name, key: asked.key }))
}

fn appending(handles: &Handles, asked: SqlLogAppend) -> Result<(Database, LogCall), Failure> {
    let LogHandle { database, name } = log_of(handles, asked.log)?;
    let value = check_entry(kept_of(asked.value)?)?;
    Ok((database, LogCall::Append { log: name, key: asked.key, value, if_seq: asked.if_seq }))
}

fn compacting(handles: &Handles, asked: SqlLogCompact) -> Result<(Database, LogCall), Failure> {
    let LogHandle { database, name } = log_of(handles, asked.log)?;
    let made = Compacting { gone: asked.began, through: asked.through, state: kept_of(asked.state)? };
    Ok((database, LogCall::Compact { log: name, key: asked.key, made }))
}

/// A value as a log keeps it: its JSON, which SQL reads too, or bytes.
fn kept_of(cell: Option<Cell>) -> Result<Value, Failure> {
    match value_of(cell.unwrap_or(Cell::Nil))? {
        Value::Text(json) if serde_json::from_str::<serde::de::IgnoredAny>(&json).is_ok() => Ok(Value::Text(json)),
        Value::Text(_) => Err(Failure::invalid("a log's value is its JSON as text, or bytes")),
        bytes @ Value::Blob(_) => Ok(bytes),
        _ => Err(Failure::invalid("a log's value is its JSON as text, or bytes")),
    }
}

pub(super) fn list(handles: &Handles, body: &[u8]) -> Answered {
    let asked = SqlLogRead::decode(body)?;
    let limit = usize::try_from(asked.limit).unwrap_or(PAGE_ENTRIES);
    let LogHandle { database, name } = log_of(handles, asked.log)?;
    let page = database.log_page(&name, &asked.key, Asked { after: asked.after, limit })?;
    let (next, newest) = (page.next(), page.newest);
    let reset = page.reset.map(|reset| {
        let (state, bytes) = reset.state.map_or((None, false), |state| {
            let (state, bytes) = bytes_of(state);
            (Some(state), bytes)
        });
        SqlLogReset { seq: reset.seq, state, bytes }
    });
    let entries = page.entries.into_iter().map(entry_of).collect();
    Ok(SqlLogPage { entries, next, newest, reset, more: false }.encode())
}

fn entry_of(entry: crate::sql::RawEntry) -> SqlLogEntry {
    SqlLogEntry { seq: entry.seq, at: entry.at, value: Some(cell_of(entry.value)) }
}

/// A state's bytes, and whether they are bytes to the program too.
fn bytes_of(state: Value) -> (Vec<u8>, bool) {
    match state {
        Value::Blob(bytes) => (bytes, true),
        Value::Text(json) => (json.into_bytes(), false),
        _ => (Vec::new(), true),
    }
}

/// Opens the tail a `sql.log.tail` or a `sql.table.tail` asks for, on stream
/// `number`.
pub(crate) fn tail(
    handles: &Handles,
    (number, called, body): (u32, u16, &[u8]),
    link: Link,
) -> Result<Arc<Following>, Failure> {
    let bound = part_bound(&link);
    let following = if called == method::SQL_LOG_TAIL {
        let asked = SqlLogRead::decode(body)?;
        let LogHandle { database, name } = log_of(handles, asked.log)?;
        let reader = database.log_reader(&name, &asked.key, asked.after)?;
        follow(link, reader, move |page| entry_parts(page, bound))
    } else {
        let asked = SqlTableRead::decode(body)?;
        let reader = changes_of_table(handles, asked.changes)?.reader(asked.after)?;
        follow(link, reader, move |page| change_parts(page, bound))
    };
    lock(&handles.followings).insert(number, Arc::clone(&following));
    Ok(following)
}

fn follow(
    link: Link,
    mut reader: Tailing,
    parts_of: impl Fn(RawPage) -> Result<VecDeque<Vec<u8>>> + Send + 'static,
) -> Arc<Following> {
    Following::of(link, move |waker| {
        reader.take(waker).map(|taken| {
            let mut page = taken?;
            let held = Box::new(std::mem::take(&mut page.held));
            Ok(Page { parts: parts_of(page)?, held })
        })
    })
}

/// A page of entries as messages of at most `bound` bytes: a state in pieces
/// first, then the entries.
fn entry_parts(mut page: RawPage, bound: usize) -> Result<VecDeque<Vec<u8>>> {
    let newest = page.newest;
    let mut parts = VecDeque::new();
    let mut part = SqlLogPage { newest, ..SqlLogPage::default() };
    let mut size = ENVELOPE;
    if let Some(reset) = page.reset.take() {
        let (state, bytes) = reset.state.map_or((None, false), |state| {
            let (state, bytes) = bytes_of(state);
            (Some(state), bytes)
        });
        let mut state = state;
        let piece = bound.saturating_sub(ENVELOPE).max(1);
        while let Some(rest) = state.as_mut().filter(|rest| rest.len() > piece) {
            let after = rest.split_off(piece);
            let first = std::mem::replace(rest, after);
            let reset = Some(SqlLogReset { seq: reset.seq, state: Some(first), bytes });
            parts.push_back(SqlLogPage { newest, reset, more: true, ..SqlLogPage::default() }.encode());
        }
        size += state.as_ref().map_or(0, Vec::len);
        part.reset = Some(SqlLogReset { seq: reset.seq, state, bytes });
    }
    for entry in page.entries {
        let weight = entry.value.size() + ENVELOPE;
        if weight + ENVELOPE > bound {
            return Err(past_a_message(weight, bound));
        }
        if size + weight > bound {
            parts.push_back(std::mem::replace(&mut part, SqlLogPage { newest, ..SqlLogPage::default() }).encode());
            size = ENVELOPE;
        }
        size += weight;
        part.entries.push(entry_of(entry));
    }
    parts.push_back(part.encode());
    Ok(parts)
}

fn past_a_message(weight: usize, bound: usize) -> Error {
    let refused = format!("an entry of {weight} bytes, past the {bound} one message of this connection carries");
    ROW_BYTES.at(bound as u64).refuse(weight as u64, refused)
}

/// Follows a table, or finds its changes for a connection that only reads,
/// which may not put back triggers a migration took.
pub(super) fn follow_table(handles: &Handles, body: &[u8], read_only: bool) -> Answered {
    let asked = SqlTableFollow::decode(body)?;
    let database = handles.read(asked.handle)?;
    let changes = if read_only {
        TableChanges::found(&database, &asked.table, false)?
    } else {
        database.takes_writes()?;
        let mut changes = database.changes(&asked.table);
        if let Some(keep) = asked.keep {
            changes = changes.keep(Duration::from_millis(keep));
        }
        changes.open()?
    };
    Ok(Handle { handle: handles.followed.keep(changes) }.encode())
}

pub(super) fn changes(handles: &Handles, body: &[u8]) -> Answered {
    let asked = SqlTableRead::decode(body)?;
    let limit = usize::try_from(asked.limit).unwrap_or(PAGE_ENTRIES);
    let page = changes_of_table(handles, asked.changes)?.raw_page(Asked { after: asked.after, limit })?;
    Ok(changes_of(page)?.encode())
}

fn changes_of(page: RawPage) -> Result<SqlTableChanges> {
    let (next, newest) = (page.next(), page.newest);
    let reset = page.reset.as_ref().map(|reset| reset.seq);
    let change = |entry| {
        let change = change_of(entry)?;
        let key = change.key.0.into_iter().map(cell_of).collect();
        Ok(SqlTableChange { seq: change.seq, op: change.op.name().to_owned(), key })
    };
    Ok(SqlTableChanges { changes: page.entries.into_iter().map(change).collect::<Result<_>>()?, next, newest, reset })
}

/// A page of changes as messages of at most `bound` bytes, the first with
/// the reset.
fn change_parts(page: RawPage, bound: usize) -> Result<VecDeque<Vec<u8>>> {
    let all = changes_of(page)?;
    let mut parts = VecDeque::new();
    let later = || SqlTableChanges { newest: all.newest, ..SqlTableChanges::default() };
    let (mut part, mut size) = (SqlTableChanges { reset: all.reset, ..later() }, ENVELOPE);
    for change in all.changes {
        let weight = change.encode().len() + 5;
        if weight + ENVELOPE > bound {
            return Err(past_a_message(weight, bound));
        }
        if size + weight > bound {
            parts.push_back(std::mem::replace(&mut part, later()).encode());
            size = ENVELOPE;
        }
        size += weight;
        part.changes.push(change);
    }
    parts.push_back(part.encode());
    Ok(parts)
}

pub(super) fn drop_log(handles: &Handles, body: &[u8]) -> Answered {
    let asked = SqlLogDrop::decode(body)?;
    Ok(SqlDropped { dropped: handles.database(asked.handle)?.drop_log(&asked.log)? }.encode())
}

pub(super) fn unfollow_table(handles: &Handles, body: &[u8]) -> Answered {
    let asked = SqlTableUnfollow::decode(body)?;
    Ok(SqlDropped { dropped: handles.database(asked.handle)?.drop_changes(&asked.table)? }.encode())
}

#[cfg(test)]
#[path = "sql_log_tests.rs"]
mod tests;
