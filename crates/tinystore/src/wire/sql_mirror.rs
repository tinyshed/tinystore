//! A mirror's calls over the protocol: its write through the shared commit,
//! its difference alone as a download, and both inside a transaction, where
//! a list past one DATA comes in parts that wait in the transaction's own
//! memory, which its five seconds bound, and the answer goes in parts too.

use std::collections::HashMap;
use std::sync::Arc;

use super::run::{diff_parts, downloaded, listed_of};
use super::{Handles, Inside, Queried, cell_of, part_bound, unit_named, value_of};
use crate::limits::ANSWER_BYTES;
use crate::sql::{Database, Fits, Found, Guard, Held, Listed, Mode, Prepared, Shape, Value};
use crate::wire::codec::{Cell, Message};
use crate::wire::protocol::{Empty, Failure, SqlDiff, SqlMirror, SqlMirrorPart, SqlTxAnswer, method};
use crate::wire::{Answered, Link};

/// Queues a mirror's write, its answer one message; `done` answers it on the
/// thread that commits it, or at once when it is refused before it is queued.
pub(super) fn submit(handles: &Handles, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    let prepared = SqlMirror::decode(body).and_then(|asked| {
        let prepared = prepared(&handles.database(asked.handle)?, asked, Sent::default())?;
        Ok(prepared.within(Fits::Whole(ANSWER_BYTES)).checked_on_a_reader()?)
    });
    match prepared {
        Ok(prepared) => {
            prepared.submit(move |found| done(found.map(|found| diff_of(found).encode()).map_err(Failure::from)));
        }
        Err(failure) => done(Err(failure)),
    }
}

/// What a replace would change, read and compared on this thread.
pub(super) fn diff(handles: &Handles, body: &[u8], link: &Link) -> Result<Queried, Failure> {
    let asked = SqlMirror::decode(body)?;
    refuse_upsert(&asked)?;
    let bound = part_bound(link);
    let prepared = prepared(&handles.database(asked.handle)?, asked, Sent::default())?;
    Ok(downloaded(prepared.within(Fits::Parts(ANSWER_BYTES.at(bound as u64))).diff()?, bound))
}

/// A mirror's write, or its difference alone, inside a transaction, with the
/// parts of its list sent before it: its answer, in as many as it takes.
pub(super) fn in_tx(
    inside: &mut Inside<'_>,
    called: u16,
    body: &[u8],
    link: &Link,
) -> Result<Vec<SqlTxAnswer>, Failure> {
    let asked = SqlMirror::decode(body)?;
    let sent = asked.parts.map(|number| inside.parts.take(number)).transpose()?.unwrap_or_default();
    let bound = part_bound(link);
    let transaction = inside.tx.transaction();
    let found = if called == method::SQL_MIRROR_DIFF {
        refuse_upsert(&asked)?;
        prepared(inside.database, asked, sent)?.within(Fits::Parts(ANSWER_BYTES.at(bound as u64))).diff_in(transaction)
    } else {
        prepared(inside.database, asked, sent)?.within(Fits::Parts(ANSWER_BYTES.at(bound as u64))).write_in(transaction)
    };
    let parts = diff_parts(found?, bound);
    let last = parts.len().saturating_sub(1);
    let answer = |(at, body)| SqlTxAnswer { body: Some(body), more: at < last, ..SqlTxAnswer::default() };
    Ok(parts.into_iter().enumerate().map(answer).collect())
}

/// Keeps a part of a list for the call that will name its number.
pub(super) fn part(inside: &mut Inside<'_>, body: &[u8]) -> Answered {
    let part = SqlMirrorPart::decode(body)?;
    inside.parts.add(part, || Held::of(inside.database.memory()))?;
    Ok(Empty {}.encode())
}

fn refuse_upsert(asked: &SqlMirror) -> Result<(), Failure> {
    if asked.mode == "replace" {
        return Ok(());
    }
    Err(Failure::invalid(format!("mirror {}: a difference of mode {:?}: it is of a replace", asked.table, asked.mode)))
}

/// The lists whose parts a transaction holds, by the numbers its client gave
/// them: none for one that a call took or a part's failure ended, so that no
/// call runs on the rest of a list.
#[derive(Default)]
pub(super) struct Parts(HashMap<u64, Option<Sent>>);

/// The rows and the gone keys of a list's parts, and the store's memory they
/// hold.
#[derive(Default)]
struct Sent {
    listed: Listed,
    gone: Vec<Vec<Value>>,
    bytes: usize,
    held: Held,
}

impl Parts {
    fn add(&mut self, part: SqlMirrorPart, held: impl FnOnce() -> Held) -> Result<(), Failure> {
        let number = part.parts;
        let list = self.0.entry(number).or_insert_with(|| Some(Sent { held: held(), ..Sent::default() }));
        let Some(mut sent) = list.take() else { return Err(ended(number)) };
        sent.add(listed_of(part.rows)?, values_of(part.gone_keys)?)?;
        *list = Some(sent);
        Ok(())
    }

    fn take(&mut self, number: u64) -> Result<Sent, Failure> {
        self.0.get_mut(&number).and_then(Option::take).ok_or_else(|| ended(number))
    }
}

fn ended(number: u64) -> Failure {
    Failure::invalid(format!("no parts wait under {number}: none were sent, a call took them, or one of them failed"))
}

impl Sent {
    /// Takes more of the list, of the first rows' columns.
    fn add(&mut self, more: Listed, gone: Vec<Vec<Value>>) -> Result<(), Failure> {
        if !more.rows.is_empty() {
            if self.listed.rows.is_empty() {
                self.listed.columns = more.columns;
            } else if self.listed.columns != more.columns {
                return Err(Failure::invalid("a part's columns are not the first part's: give rows of one shape"));
            }
        }
        self.bytes += more.rows.iter().chain(&gone).flatten().map(Value::size).sum::<usize>();
        self.held.reach(self.bytes as u64)?;
        self.listed.rows.extend(more.rows);
        self.gone.extend(gone);
        Ok(())
    }
}

/// A mirror's call as the core takes it, its list after what was `sent` of it.
fn prepared(database: &Database, asked: SqlMirror, mut sent: Sent) -> Result<Prepared, Failure> {
    let gone = (asked.gone, asked.gone_unit);
    let (shape, describe) = mirror_named(database, (asked.table, asked.key), gone, asked.change_on)?;
    let guard = Guard { min_kept: asked.min_kept, if_same: asked.if_same };
    sent.add(listed_of(asked.rows)?, values_of(asked.gone_keys.unwrap_or_default())?)?;
    let mode = match asked.mode.as_str() {
        "replace" if sent.gone.is_empty() => replace_mode(&describe, (asked.scope, asked.scope_values), guard)?,
        "replace" => {
            return Err(Failure::invalid(format!(
                "{describe}: a replace takes no gone keys: its list says what is gone"
            )));
        }
        "upsert" if asked.scope.is_none() && guard.min_kept.is_none() && guard.if_same.is_none() => {
            Mode::Upsert { gone: sent.gone }
        }
        "upsert" => {
            return Err(Failure::invalid(format!("{describe}: an upsert takes no scope, no minKept and no ifSame")));
        }
        other => {
            return Err(Failure::invalid(format!("{describe}: a mirror's mode {other:?}: it is replace or upsert")));
        }
    };
    Ok(Prepared::new(database, Arc::new(shape), sent.listed, mode)?)
}

/// A mirror as a call names it, and as an error does.
pub(super) fn mirror_named(
    database: &Database,
    (table, key): (String, Vec<String>),
    (gone, unit): (Option<String>, Option<String>),
    change_on: Option<Vec<String>>,
) -> Result<(Shape, String), Failure> {
    let describe = format!("{}: mirror {table}", database.shown());
    let unit = unit_named(unit.as_deref())
        .map_err(|failure| Failure::invalid(format!("{describe}: gone {}", failure.message)))?;
    Ok((Shape { table, key, gone, unit, change_on }, describe))
}

/// A replace of the scope its columns and values name, with its guard.
pub(super) fn replace_mode(
    describe: &str,
    (columns, values): (Option<Vec<String>>, Option<Vec<Cell>>),
    guard: Guard,
) -> Result<Mode, Failure> {
    let (columns, values) = (columns.unwrap_or_default(), values.unwrap_or_default());
    if columns.len() != values.len() {
        let why = format!("{describe}: a scope of {} columns and {} values", columns.len(), values.len());
        return Err(Failure::invalid(why));
    }
    let values = values.into_iter().map(value_of).collect::<Result<Vec<_>, _>>()?;
    Ok(Mode::Replace { scope: columns.into_iter().zip(values).collect(), guard })
}

fn values_of(rows: Vec<Vec<Cell>>) -> Result<Vec<Vec<Value>>, Failure> {
    rows.into_iter().map(|row| row.into_iter().map(value_of).collect()).collect()
}

/// A mirror's answer as cells.
fn diff_of(found: Found) -> SqlDiff {
    let cells = |rows: Vec<Vec<Value>>| -> Vec<Vec<Cell>> {
        rows.into_iter().map(|row| row.into_iter().map(cell_of).collect()).collect()
    };
    let (before, after): (Vec<_>, Vec<_>) = found.changed.into_iter().unzip();
    SqlDiff {
        columns: found.columns,
        added: cells(found.added),
        before: cells(before),
        after: cells(after),
        gone: cells(found.gone),
        same: found.same,
        suspect: found.suspect,
        returned: cells(found.returned),
        tag: found.tag,
    }
}
