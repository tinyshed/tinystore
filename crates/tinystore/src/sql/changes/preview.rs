//! What a transaction would change, and nothing of it kept.

use std::cell::RefCell;
use std::sync::Arc;

use serde::de::DeserializeOwned;

use super::{Cell, Layout, Net, Row, nets_of};
use crate::sql::database::Database;
use crate::sql::live::RowKey;
use crate::sql::rows::Rows;
use crate::sql::tx::Tx;
use crate::sql::values::Value;
use crate::{Error, Result};

/// What a transaction answered, and every row it would have changed.
#[derive(Clone, Debug)]
pub struct Preview<T> {
    pub value: T,
    /// One a row, in the order the transaction first touched each.
    pub changes: Vec<RowChange>,
}

/// What a transaction would do to one row.
#[derive(Clone, Debug, PartialEq)]
pub struct RowChange {
    pub table: String,
    /// Its primary key, or its rowid in a table without one.
    pub key: RowKey,
    pub op: RowOp,
    /// The columns an update changes as they are, or the whole row a delete
    /// takes; none of an insert.
    pub before: Option<RowValues>,
    /// The same columns as they would be, or the whole row an insert adds;
    /// none of a delete.
    pub after: Option<RowValues>,
}

/// Whether a row is added, changed or gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowOp {
    Insert,
    Update,
    Delete,
}

impl RowOp {
    /// `insert`, `update` or `delete`, as every language names it.
    pub fn name(self) -> &'static str {
        match self {
            RowOp::Insert => "insert",
            RowOp::Update => "update",
            RowOp::Delete => "delete",
        }
    }
}

/// Some of a row's columns, by name.
#[derive(Clone, Debug, PartialEq)]
pub struct RowValues {
    columns: Arc<[String]>,
    values: Vec<Value>,
}

impl RowValues {
    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    /// A column's value as the program's type, an `Option` where it may be
    /// null; `NotFound` for a column not among these.
    pub fn get<T: DeserializeOwned>(&self, column: &str) -> Result<T> {
        let found = self.columns.iter().position(|name| name == column);
        let at = found.ok_or_else(|| Error::not_found(format!("column {column}")))?;
        Rows::of(Arc::from([column.to_owned()]), vec![self.values[at].clone()]).scalar()
    }

    #[cfg(feature = "client")]
    pub(crate) fn of(columns: Vec<String>, values: Vec<Value>) -> RowValues {
        RowValues { columns: columns.into(), values }
    }

    #[cfg(feature = "mcp")]
    pub(crate) fn values(&self) -> &[Value] {
        &self.values
    }

    #[cfg(feature = "wire")]
    pub(crate) fn into_values(self) -> Vec<Value> {
        self.values
    }
}

impl Database {
    /// Runs `work` as a transaction, says every row it changed, by whatever
    /// statement, and rolls it back: what a large update or an import would
    /// do, before anybody lets it. Messages, jobs and events of handles in it
    /// never leave. What a virtual table keeps, and a change of the schema,
    /// run and are not among the changes.
    ///
    /// ```no_run
    /// # fn main() -> tinystore::Result<()> {
    /// # let db = tinystore::Store::open("data", Default::default())?.database("app").open()?;
    /// let preview = db.preview(|tx| tx.exec("update tasks set status = 'done' where list = 4"))?;
    /// for change in &preview.changes {
    ///     println!("{} {:?}: {:?} to {:?}", change.table, change.key, change.before, change.after);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// It holds the writer as [`Database::tx`] does, five seconds at most,
    /// and the changes it answers hold the store's memory while they are
    /// made.
    pub fn preview<T, E: From<Error>>(&self, work: impl FnOnce(&Tx<'_>) -> Result<T, E>) -> Result<Preview<T>, E> {
        self.preview_since(self.now(), work)
    }

    /// `preview`, its bound counted from `started`, as an awaited one's is.
    pub(crate) fn preview_since<T, E: From<Error>>(
        &self,
        started: std::time::SystemTime,
        work: impl FnOnce(&Tx<'_>) -> Result<T, E>,
    ) -> Result<Preview<T>, E> {
        let seen = RefCell::new(None);
        let ran = self.tx_since(started, |tx| -> Result<(), Rolled<E>> {
            tx.record_changes().map_err(Rolled::failed)?;
            let value = work(tx).map_err(Rolled::Failed)?;
            let changes = tx.changed().map_err(Rolled::failed)?;
            seen.replace(Some(Preview { value, changes }));
            Err(Rolled::Seen)
        });
        match (ran, seen.take()) {
            (Err(Rolled::Seen), Some(preview)) => Ok(preview),
            (Err(Rolled::Failed(error)), _) => Err(error),
            _ => Err(Error::internal("a preview that ended otherwise than it began").into()),
        }
    }
}

/// Why a preview's transaction rolled back: it was seen to its end, or it
/// failed on the way.
enum Rolled<E> {
    Seen,
    Failed(E),
}

impl<E: From<Error>> Rolled<E> {
    fn failed(error: Error) -> Rolled<E> {
        Rolled::Failed(E::from(error))
    }
}

impl<E: From<Error>> From<Error> for Rolled<E> {
    fn from(error: Error) -> Self {
        Rolled::failed(error)
    }
}

impl Tx<'_> {
    /// Keeps every row the transaction changes from here on, for
    /// [`changed`](Tx::changed) to say.
    pub(crate) fn record_changes(&self) -> Result<()> {
        let changes = self.base().commits.changes();
        self.transaction().call(|raw| changes.record(raw))
    }

    /// Every row the transaction changed since it began to be recorded.
    pub(crate) fn changed(&self) -> Result<Vec<RowChange>> {
        let changes = self.base().commits.changes();
        let (steps, _held) = self.transaction().call(|raw| changes.steps(raw))?;
        let layouts = changes.layouts();
        let nets = nets_of(&layouts, &steps).0;
        Ok(nets
            .iter()
            .filter(|net| !net.changed_nothing())
            .map(|net| RowChange::of(net, &layouts[net.layout]))
            .collect())
    }
}

impl RowChange {
    fn of(net: &Net, layout: &Layout) -> RowChange {
        let changed = net.changed();
        let op = match (&net.old, &net.new) {
            (Some(_), Some(_)) => RowOp::Update,
            (_, None) => RowOp::Delete,
            (None, _) => RowOp::Insert,
        };
        let values = |row: &Row| {
            let places = (0..layout.of_the_table().len()).filter(|at| op != RowOp::Update || changed.contains(at));
            let places: Vec<usize> = places.collect();
            let values = places.iter().map(|at| row[*at].as_ref().map_or(Value::Null, Cell::value)).collect();
            RowValues { columns: places.iter().map(|at| layout.columns[*at].clone()).collect(), values }
        };
        // an update is named by the key a reader finds the row by: the one it has
        let key = if op == RowOp::Update { net.old.as_ref() } else { net.new.as_ref().or(net.old.as_ref()) };
        let key = key.map(|row| super::key_cells(layout, row)).unwrap_or_default();
        RowChange {
            table: layout.table.clone(),
            key: RowKey(key.iter().map(Cell::value).collect()),
            op,
            before: net.old.as_ref().map(values),
            after: net.new.as_ref().map(values),
        }
    }
}
