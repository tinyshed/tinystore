//! Live queries over the protocol: an answer in parts with its tag, whether a
//! tag's answer stands, and the changes of one, each computed once the
//! client gave back the credit the last one took.

use std::collections::VecDeque;
use std::sync::Arc;

use super::following::{Following, Page};
use super::{Handles, Queried, cell_of, part_bound, row_parts, row_past_a_message, statement, weight_of};
use crate::Error;
use crate::sql::{Database, Moved, Rows, RowsKey, Source, Sql, Subscription, Tag, Tagged, Tx, Value, is_query};
use crate::sync::lock;
use crate::wire::codec::{Cell, Message};
use crate::wire::protocol::{Empty, Failure, SqlChange, SqlChanges, SqlCurrent, SqlExpect, SqlLive, SqlSeen};
use crate::wire::{Answered, Link};

/// What a message of an answer or of a change takes beside its rows and its
/// columns' names: its heads, a tag and its marks.
const ENVELOPE: usize = 96;

/// The query a client asks about, which a read connection may only read.
fn asked(
    handles: &Handles,
    (handle, text): (u64, String),
    values: Vec<Cell>,
    read_only: bool,
) -> Result<(Database, Sql), Failure> {
    let database = handles.read(handle)?;
    if read_only && !is_query(&text) {
        return Err(Failure::read_only("a read connection's SQL writes nothing"));
    }
    Ok((database, statement(text, values)?))
}

/// The answer as it stands, in parts, its tag in the last.
pub(super) fn read(handles: &Handles, body: &[u8], link: &Link, read_only: bool) -> Result<Queried, Failure> {
    let asking = SqlLive::decode(body)?;
    let (database, statement) = asked(handles, (asking.handle, asking.text), asking.values, read_only)?;
    let Tagged { columns, values, tag, held, .. } = database.tagged(&statement)?;
    let parts = row_parts(Rows::of(columns, values), part_bound(link).saturating_sub(ENVELOPE))?;
    let last = parts.len().saturating_sub(1);
    let tag_of = |at: usize| if at == last { tag.clone() } else { String::new() };
    let mut parts: VecDeque<Vec<u8>> =
        parts.into_iter().enumerate().map(|(at, rows)| SqlSeen { rows, tag: tag_of(at) }.encode()).collect();
    match parts.len() {
        1 => Ok(Queried::Whole(parts.pop_front().unwrap_or_default())),
        _ => Ok(Queried::Parts(parts, held)),
    }
}

/// Whether a tag's answer is the one that stands.
pub(super) fn current(handles: &Handles, body: &[u8], read_only: bool) -> Answered {
    let asking = SqlLive::decode(body)?;
    let (database, statement) = asked(handles, (asking.handle, asking.text), asking.values, read_only)?;
    Ok(SqlCurrent { same: database.tagged::<Tag>(&statement)?.tag == asking.tag }.encode())
}

/// Fails `conflict` inside a transaction when a query's answer there is not
/// the one of the tag.
pub(super) fn expect(tx: &Tx<'_>, body: &[u8]) -> Answered {
    let expected = SqlExpect::decode(body)?;
    tx.expect_tag(&statement(expected.text, expected.values)?, &expected.tag)?;
    Ok(Empty {}.encode())
}

/// Opens the changes a `sql.live.changes` asks for, on stream `number`: they
/// send nothing until [`Following::begin`], once its RESPONSE went out.
pub(crate) fn changes(
    handles: &Handles,
    (number, body): (u32, &[u8]),
    link: Link,
    read_only: bool,
) -> Result<Arc<Following>, Failure> {
    let asking = SqlChanges::decode(body)?;
    let (database, statement) = asked(handles, (asking.handle, asking.text), asking.values, read_only)?;
    let key = match asking.table {
        table if asking.key.is_empty() && !table.is_empty() => RowsKey::PrimaryOf(table),
        _ => RowsKey::Columns(asking.key),
    };
    let opened = Subscription::open(&database, &statement, key, asking.since);
    let bound = part_bound(&link);
    let mut subscription = opened.map_err(database.failed_by(&statement))?;
    let following = Following::of(link, move |waker| {
        subscription.take(waker).map(|taken| {
            let moved = taken?;
            let held = Box::new(Arc::clone(&moved.answer));
            Ok(Page { parts: parts_of(moved, bound)?, held })
        })
    });
    lock(&handles.followings).insert(number, Arc::clone(&following));
    Ok(following)
}

/// A change as its messages, each of at most `bound` bytes.
fn parts_of(moved: Moved, bound: usize) -> crate::Result<VecDeque<Vec<u8>>> {
    let Moved { answer, key, added, changed, gone, reset } = moved;
    let columns = answer.columns.to_vec();
    let size = ENVELOPE + columns.iter().chain(&key).map(|name| name.len() + 5).sum::<usize>();
    let first = SqlChange { columns, key, reset, ..SqlChange::default() };
    let mut parts = Parts { bound, whole: VecDeque::new(), part: first, size };
    for at in added {
        parts.push(answer.row(at), |part| &mut part.added)?;
    }
    for at in changed {
        parts.push(answer.row(at), |part| &mut part.changed)?;
    }
    for key in &gone {
        parts.push(key, |part| &mut part.gone)?;
    }
    parts.part.tag.clone_from(&answer.tag);
    parts.whole.push_back(parts.part);
    Ok(parts.whole.iter().map(SqlChange::encode).collect())
}

/// A change's messages as its rows fill them.
struct Parts {
    bound: usize,
    whole: VecDeque<SqlChange>,
    part: SqlChange,
    size: usize,
}

impl Parts {
    fn push(&mut self, row: &[Value], rows: impl Fn(&mut SqlChange) -> &mut Vec<Vec<Cell>>) -> Result<(), Error> {
        let weight = row.iter().map(weight_of).sum::<usize>() + 5;
        if ENVELOPE + weight > self.bound {
            return Err(row_past_a_message(weight, self.bound));
        }
        if self.size + weight > self.bound {
            let full = std::mem::take(&mut self.part);
            self.part.reset = full.reset;
            self.whole.push_back(SqlChange { more: true, ..full });
            self.size = ENVELOPE;
        }
        self.size += weight;
        rows(&mut self.part).push(row.iter().cloned().map(cell_of).collect());
        Ok(())
    }
}

#[cfg(test)]
#[path = "sql_live_tests.rs"]
mod tests;
