//! A statement run on a connection: a read's rows, a write's rows, a write's
//! counts.

use std::ops::Deref;
use std::sync::Arc;

#[cfg(any(feature = "search", feature = "records"))]
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, Statement, ToSql, params_from_iter};

use super::changes::Changes;
use super::database::Done;
use super::facts::{Commits, Facts, compiling, prepared};
use super::history;
#[cfg(feature = "search")]
use super::rows::Rows;
use super::rows::{Answer, Held, failure};
use super::statement::Sql;
#[cfg(feature = "search")]
use super::values::Value;
#[cfg(feature = "search")]
use crate::Memory;
#[cfg(any(feature = "search", feature = "records"))]
use crate::Reservation;
use crate::sqlite::{Tx, given, watching_inserts};
use crate::{Error, Result};

/// What a call wants of a statement's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wanted {
    All,
    /// One row or none.
    One,
    /// The one value of one row.
    Scalar,
}

impl Wanted {
    /// The shape a client asks for by name.
    #[cfg(feature = "wire")]
    pub(crate) fn named(name: &str) -> Option<Wanted> {
        match name {
            "all" => Some(Wanted::All),
            "one" => Some(Wanted::One),
            "scalar" => Some(Wanted::Scalar),
            _ => None,
        }
    }

    /// Rows to read before the call can tell it got too many. A write is
    /// stepped to its end whatever it returns, since its end is its effect.
    fn most(self, writes: bool) -> usize {
        match self {
            Wanted::All => usize::MAX,
            Wanted::One | Wanted::Scalar if writes => usize::MAX,
            Wanted::One | Wanted::Scalar => 2,
        }
    }

    fn check(self, rows: &impl Answer) -> Result<()> {
        match self {
            Wanted::All => Ok(()),
            Wanted::One if rows.len() > 1 => {
                Err(Error::invalid("one row asked for, and the statement gave several: ask all of them, with a limit"))
            }
            Wanted::One => Ok(()),
            Wanted::Scalar if rows.len() != 1 || rows.width() != 1 => Err(Error::invalid(format!(
                "a scalar is one value of one row, and the statement gave {} rows of {} columns",
                rows.len(),
                rows.width()
            ))),
            Wanted::Scalar => Ok(()),
        }
    }
}

/// The writer inside a transaction of a database, and what its file keeps of
/// the statements run there: each tells which tables its commit wrote.
#[derive(Clone, Copy)]
pub(crate) struct Writer<'w> {
    tx: &'w Tx<'w>,
    commits: &'w Commits,
}

impl<'w> Writer<'w> {
    pub(crate) fn new(tx: &'w Tx<'w>, commits: &'w Commits) -> Writer<'w> {
        Writer { tx, commits }
    }

    /// Runs `work`, which runs `statement` as one the store was given, and
    /// keeps what its tables' histories ask of the rows it changes.
    fn given<T>(&self, statement: &Sql, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let asked = self.changes().asked() || statement.keeping().is_some();
        let watched = if asked { history::before(self, statement)? } else { None };
        let (done, learned) = compiling(statement.text(), work);
        self.commits.ran(self, statement.text(), learned);
        let done = done?;
        if let Some(watched) = &watched {
            history::after(self, statement, watched)?;
        }
        Ok(done)
    }

    /// Runs a statement the store wrote, for a table of the program's, and
    /// says how many rows it changed.
    pub(crate) fn own(&self, text: &str, values: &[&dyn ToSql]) -> rusqlite::Result<usize> {
        let mut ran = Ok(0);
        let (told, learned) = compiling(text, || {
            ran = prepared(self, text).and_then(|mut statement| statement.execute(values));
            Ok(())
        });
        self.commits.ran(self, text, learned);
        // the store's own text is never one a given statement may not be
        debug_assert!(told.is_ok(), "{told:?}");
        ran
    }

    /// Who asks what the file's transactions change.
    pub(crate) fn changes(&self) -> &'w Changes {
        self.commits.changes()
    }

    /// What is known of `text`, compiled now where nothing is.
    pub(crate) fn facts_of(&self, text: &str) -> Option<Arc<Facts>> {
        self.commits.facts_of(self, text)
    }
}

impl Deref for Writer<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.tx
    }
}

/// A read's rows, or that its statement writes, which then goes to the writer.
pub(crate) enum Read<A> {
    Rows(A),
    Writes,
}

/// Runs `statement` on a reader, unless SQLite says it writes.
pub(crate) fn read<A: Answer>(connection: &Connection, statement: &Sql, wanted: Wanted, held: Held) -> Result<Read<A>> {
    given(statement.text(), || {
        let mut prepared = connection.prepare_cached(statement.text()).map_err(|error| failure("its text", error))?;
        if !prepared.readonly() {
            return Ok(Read::Writes);
        }
        answered(&mut prepared, statement, (wanted, false), held).map(Read::Rows)
    })
}

/// Runs `statement` on the writer and keeps its rows. Called in a savepoint,
/// so a write whose rows break the call's shape, two for `one`, rolls back.
pub(crate) fn write<A: Answer>(writer: &Writer<'_>, statement: &Sql, wanted: Wanted, held: Held) -> Result<A> {
    writer.given(statement, || {
        let mut prepared = prepared(writer, statement.text()).map_err(|error| failure("its text", error))?;
        let writes = !prepared.readonly();
        answered(&mut prepared, statement, (wanted, writes), held)
    })
}

/// The rows a compiled statement gives with its values, as `wanted` shapes
/// them; `writes` says it is a write, which is stepped to its end.
fn answered<A: Answer>(
    prepared: &mut Statement<'_>,
    statement: &Sql,
    (wanted, writes): (Wanted, bool),
    held: Held,
) -> Result<A> {
    statement.check(prepared.parameter_count())?;
    let rows = A::read(prepared, statement.values(), wanted.most(writes), held)?;
    wanted.check(&rows)?;
    Ok(rows)
}

/// The values of the one column `statement` gives, for a table's index's
/// `where`, on the connection of the search's snapshot, or a stream's, on a
/// reader of the database: every one, each held of the store's memory in
/// `held` before the next is read, which alone refuses them. It runs as a
/// read of the database runs, under the authorizer; one that writes, or
/// gives other than one column, is `invalid`.
#[cfg(any(feature = "search", feature = "records"))]
pub(crate) fn column_on(connection: &Connection, statement: &Sql, held: &mut Reservation) -> Result<Vec<SqlValue>> {
    given(statement.text(), || {
        let mut prepared = connection.prepare_cached(statement.text()).map_err(|error| failure("its text", error))?;
        if !prepared.readonly() {
            return Err(crate::reasons::SQL_WRITE_IN_READ.error("a where's statement reads, and this one writes"));
        }
        let columns = prepared.column_count();
        if columns != 1 {
            return Err(Error::invalid(format!("a where's statement gives one column, and this one gives {columns}")));
        }
        statement.check(prepared.parameter_count())?;
        let failed = |error| failure("its rows", error);
        let mut rows = prepared.query(params_from_iter(statement.values())).map_err(failed)?;
        let mut values = Vec::new();
        while let Some(row) = rows.next().map_err(failed)? {
            let value = row.get::<_, SqlValue>(0).map_err(failed)?;
            let bytes = match &value {
                SqlValue::Text(text) => text.len(),
                SqlValue::Blob(blob) => blob.len(),
                SqlValue::Null | SqlValue::Integer(_) | SqlValue::Real(_) => 0,
            };
            held.grow((size_of::<SqlValue>() + bytes) as u64, "a where's statement's values")?;
            values.push(value);
        }
        Ok(values)
    })
}

/// The rows of a table's search index's hits as `T`s, each the one row
/// `select` gives with its hit's key, or none: in the search's snapshot, and
/// within the store's memory and one call's bound together, as `db.all`
/// reads its rows.
#[cfg(feature = "search")]
pub(crate) fn rows_on<T: serde::de::DeserializeOwned>(
    connection: &Connection,
    memory: &Arc<Memory>,
    (select, keys): (&str, &[SqlValue]),
) -> Result<Vec<Option<T>>> {
    hit_rows(connection, memory, (select, keys), |rows| Ok(rows.decode()?.into_iter().next()))
}

/// A row as its columns' names and its values.
#[cfg(all(feature = "search", feature = "wire"))]
pub(crate) type Cells = (Vec<String>, Vec<Value>);

/// The rows of a table's index's hits as [`rows_on`] reads them, each as its
/// cells: the wire sends them so.
#[cfg(all(feature = "search", feature = "wire"))]
pub(crate) fn cells_on(
    connection: &Connection,
    memory: &Arc<Memory>,
    (select, keys): (&str, &[SqlValue]),
) -> Result<Vec<Option<Cells>>> {
    hit_rows(connection, memory, (select, keys), |rows| {
        Ok((rows.len() > 0).then(|| (rows.columns().to_vec(), rows.into_values())))
    })
}

/// Each hit's row, read by a statement of its own and made what the caller
/// keeps by `read`, while every row read so far holds the store's memory
/// and counts toward one call's bound: a thousand hits of large rows are
/// `limit`, not gigabytes the store does not know of.
#[cfg(feature = "search")]
fn hit_rows<R>(
    connection: &Connection,
    memory: &Arc<Memory>,
    (select, keys): (&str, &[SqlValue]),
    read: impl Fn(Rows) -> Result<Option<R>>,
) -> Result<Vec<Option<R>>> {
    let mut held = Held::of(memory);
    let mut bytes = 0;
    let mut found = Vec::with_capacity(keys.len());
    for key in keys {
        let key = match key {
            SqlValue::Integer(number) => Value::Integer(*number),
            SqlValue::Text(text) => Value::Text(text.clone()),
            _ => return Err(Error::internal("a row's key of neither an integer nor text")),
        };
        let one = Sql::piece(select.to_owned(), vec![key], false);
        let Read::Rows(rows) = self::read::<Rows>(connection, &one, Wanted::One, Held::default())? else {
            return Err(Error::internal("a hit's row read by a statement that writes"));
        };
        bytes += rows.bytes();
        held.reach(bytes as u64)?;
        found.push(read(rows)?);
    }
    Ok(found)
}

/// Runs `statement` on the writer to its end and says what it changed.
pub(crate) fn exec(writer: &Writer<'_>, statement: &Sql) -> Result<Done> {
    writer.given(statement, || exec_given(writer, statement))
}

fn exec_given(connection: &Connection, statement: &Sql) -> Result<Done> {
    let mut prepared = prepared(connection, statement.text()).map_err(|error| failure("its text", error))?;
    statement.check(prepared.parameter_count())?;
    let writes = !prepared.readonly();
    // The writer is shared by every write of a commit: a rowid left by
    // another write is not this one's.
    let before = connection.last_insert_rowid();
    // SQLite counts `changes` only for an insert, update or delete: a schema
    // change or a pragma would report another write's count otherwise.
    let total = connection.total_changes();
    let (ran, again) = watching_inserts(before, || run_to_end(&mut prepared, statement));
    ran?;
    if !writes {
        return Ok(Done::default());
    }
    let after = connection.last_insert_rowid();
    let changes = if connection.total_changes() == total { 0 } else { connection.changes() };
    let inserted = after != before || again;
    Ok(Done { changes, last_insert_rowid: if inserted { after } else { 0 } })
}

fn run_to_end(prepared: &mut Statement<'_>, statement: &Sql) -> Result<()> {
    let mut rows = prepared.query(params_from_iter(statement.values())).map_err(|error| failure("its run", error))?;
    while rows.next().map_err(|error| failure("its run", error))?.is_some() {}
    Ok(())
}
