//! What a transaction changed, over the protocol: an undo asked for inside
//! one and given back later, the rows a preview's calls changed, and what a
//! client's handles declare of their tables.

use super::{Handles, Inside, cell_of, keeping_of, part_bound};
use crate::limits::ANSWER_BYTES;
use crate::sql::{RowChange, RowValues, Tx};
use crate::wire::codec::{Cell, Message};
use crate::wire::protocol::{
    Empty, Failure, SqlRowChange, SqlRowChanges, SqlSkipped, SqlTrack, SqlTxAnswer, SqlUndo, SqlUndoId, SqlUndoable,
    SqlUndone,
};
use crate::wire::{Answered, Link};

/// Why a call that belongs to a transaction is refused outside one.
pub(super) fn inside_alone() -> Failure {
    Failure::invalid("what a transaction changes is asked inside it alone, as a call of its own")
}

/// Has the transaction's changes be taken back later.
pub(super) fn undoable(tx: &Tx<'_>, body: &[u8]) -> Answered {
    let asked = SqlUndoable::decode(body)?;
    let undo = tx.undoable(std::time::Duration::from_millis(asked.keep))?;
    Ok(SqlUndoId { undo }.encode())
}

/// Takes back what a transaction changed.
pub(super) fn undo(handles: &Handles, body: &[u8]) -> Answered {
    let asked = SqlUndo::decode(body)?;
    let back = handles.database(asked.handle)?.undo_as(&asked.undo, asked.if_unchanged)?;
    let skipped = back.skipped.into_iter().map(|one| SqlSkipped {
        table: one.table,
        key: one.key.0.into_iter().map(cell_of).collect(),
        columns: one.columns,
    });
    Ok(SqlUndone { undone: back.undone, skipped: skipped.collect(), redo: back.redo }.encode())
}

/// Takes in what a client's handles count and keep of their tables.
pub(super) fn track(handles: &Handles, body: &[u8]) -> Answered {
    let asked = SqlTrack::decode(body)?;
    let database = handles.read(asked.handle)?;
    for tracked in asked.tables {
        database.row_changes().count_versions(&tracked.table, &tracked.version);
        if let Some(keeping) = keeping_of(tracked.history, || database.now())? {
            database.row_changes().keep_history(keeping);
        }
    }
    Ok(Empty {}.encode())
}

/// The rows a preview's calls changed so far, in as many answers as they
/// take, each within one message.
pub(super) fn changed(inside: &Inside<'_>, link: &Link) -> Result<Vec<SqlTxAnswer>, Failure> {
    if !inside.preview {
        return Err(Failure::invalid("the rows a transaction changed are a preview's to ask: open it with preview"));
    }
    let bound = part_bound(link);
    let (mut parts, mut part, mut size) = (Vec::new(), SqlRowChanges::default(), 0);
    for change in inside.tx.changed()? {
        let change = change_of(change);
        let weight = change.encode().len() + 8;
        if weight > bound {
            let refused = format!("a changed row of {weight} bytes in {}, past one message's {bound}", change.table);
            return Err(Failure::from(ANSWER_BYTES.at(bound as u64).refuse(weight as u64, refused)));
        }
        if size + weight > bound {
            parts.push(std::mem::take(&mut part));
            size = 0;
        }
        size += weight;
        part.changes.push(change);
    }
    parts.push(part);
    let last = parts.len() - 1;
    let answer = |(at, part): (usize, SqlRowChanges)| SqlTxAnswer {
        body: Some(part.encode()),
        more: at < last,
        ..SqlTxAnswer::default()
    };
    Ok(parts.into_iter().enumerate().map(answer).collect())
}

fn change_of(change: RowChange) -> SqlRowChange {
    let columns = change.after.as_ref().or(change.before.as_ref()).map(|values| values.columns().to_vec());
    let cells = |values: RowValues| -> Vec<Cell> { values.into_values().into_iter().map(cell_of).collect() };
    SqlRowChange {
        table: change.table,
        key: change.key.0.into_iter().map(cell_of).collect(),
        op: change.op.name().to_owned(),
        columns: columns.unwrap_or_default(),
        before: change.before.map(cells),
        after: change.after.map(cells),
    }
}

/// A changed row as a server told it, for the command line.
#[cfg(feature = "client")]
pub(crate) fn row_change_of(change: SqlRowChange) -> RowChange {
    use crate::sql::{RowKey, RowOp, Value};
    let value = |cell: Cell| super::value_of(cell).unwrap_or(Value::Null);
    let columns = change.columns;
    let cells = |values: Option<Vec<Cell>>| {
        values.map(|values| RowValues::of(columns.clone(), values.into_iter().map(value).collect()))
    };
    let op = match change.op.as_str() {
        "insert" => RowOp::Insert,
        "delete" => RowOp::Delete,
        _ => RowOp::Update,
    };
    let key = RowKey(change.key.into_iter().map(value).collect());
    RowChange { table: change.table, key, op, before: cells(change.before), after: cells(change.after) }
}

#[cfg(test)]
#[path = "sql_undo_tests.rs"]
mod tests;
