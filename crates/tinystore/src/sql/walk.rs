//! A walk of a statement's rows, `each`: read a part at a time from one
//! statement on one reader, while the program takes the parts read before, so
//! that memory holds a few parts and not the rows (SQL-13).
//!
//! A part is read on the store's pool, or on the thread that asked over the
//! wire, and decoded by whoever takes it, outside the read: the snapshot
//! covers fetching the bytes alone. The parts waiting, the program's end and
//! the reader's turns are the store's [`walk`](crate::walk), which every
//! engine's long work is read by; what is here is what a statement's rows
//! are to it.
//!
//! A snapshot is the oldest the write-ahead log keeps, so a walk holds one
//! for [`BOUND`] at most. Ordered by a unique key, it reads on past that in a
//! snapshot of its own, after the last row it gave, as `list` pages; any other
//! walk fails `limit` there, naming `list`.

use std::marker::PhantomData;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rusqlite::{Connection, Statement, params_from_iter};

use super::database::Database;
use super::query::{Direction, read_on};
use super::rows::{Held, failure, named_columns};
use super::statement::Sql;
use super::values::Value;
use crate::pool::Pool;
use crate::sqlite::given;
#[cfg(test)]
use crate::walk::AHEAD;
use crate::walk::{Cut, Out, Reads};
use crate::{Error, Result};

/// How long a walk holds one snapshot at most, by the store's clock, as
/// `docs/operate/limits-and-promises.md` says of one `each` read.
pub(crate) const BOUND: Duration = Duration::from_millis(HELD.bound);
/// [`BOUND`] as a refusal names it, in milliseconds.
pub(crate) use crate::limits::SNAPSHOT_MILLIS as HELD;

/// A column a walk's rows are ordered by, named as the rows name it.
#[derive(Clone, Debug)]
pub(crate) struct Key {
    pub(crate) column: String,
    pub(crate) direction: Direction,
}

/// What a walk reads its rows into, a part at a time: the program's rows, or
/// the wire's message.
pub(crate) trait Part: Send + 'static {
    /// An empty part of rows of `columns`, of about `bound` bytes; the walk's
    /// first names its columns.
    fn begin(columns: &Arc<[String]>, first: bool, bound: usize, held: Held) -> Self;

    /// What a row takes of a part.
    fn weight(row: &[Value]) -> usize;

    /// Adds a row of `weight`, within the store's memory; a row no part
    /// takes is `limit`.
    fn push(&mut self, row: Vec<Value>, weight: usize) -> Result<()>;

    /// The weight of its rows.
    fn bytes(&self) -> usize;

    /// Makes the part what its taker reads, once its last row is in.
    fn seal(&mut self) {}
}

/// The statement a walk reads, and how.
pub(crate) struct Walking {
    pub(crate) database: Database,
    pub(crate) statement: Sql,
    /// The columns its rows are ordered by, a unique one last, when it says
    /// them: the walk then reads on past one snapshot.
    pub(crate) key: Option<Vec<Key>>,
    /// The bytes of a part.
    pub(crate) bound: usize,
}

/// A statement that turned out to write: it is no walk, and its rows come as
/// `all` reads them.
#[derive(Debug)]
pub(crate) struct Writes;

/// The program's end of a walk of a statement's rows.
pub(crate) type Walk<P> = crate::walk::Walk<StatementRows<P>>;
/// How a walk of rows ended, after its parts.
pub(crate) type End = crate::walk::End<Writes>;
/// What a taker of a walk's rows finds.
pub(crate) type Taken<P> = crate::walk::Taken<P, Writes>;
/// A walk's first answer over the wire.
#[cfg(feature = "wire")]
pub(crate) type First<P> = crate::walk::First<P, Writes>;

/// A statement's rows as a walk reads them, into parts of `P`.
pub(crate) struct StatementRows<P> {
    walking: Walking,
    part: PhantomData<fn() -> P>,
}

/// Where a walk of rows stands between two snapshots.
pub(crate) struct Standing {
    /// Its key's values in the last row it gave, which the next snapshot
    /// reads on after.
    after: Option<Vec<Value>>,
    /// No part was begun yet: the walk's first names its columns.
    first: bool,
}

/// A walk's columns, and where among them its key's columns are.
type Named = (Arc<[String]>, Option<Vec<usize>>);

/// How one statement's steps ended.
enum Stepped {
    Done,
    Writes,
    /// Its time passed: the walk reads on after these values of its key.
    At(Vec<Value>),
    Left,
}

impl<P: Part> Walk<P> {
    /// A walk of `walking`'s rows and its reader, which runs nothing yet.
    pub(crate) fn new(walking: Walking) -> Result<(Walk<P>, crate::walk::Reader<StatementRows<P>>)> {
        let pool = Pool::of(&walking.database.store()?)?;
        Ok(crate::walk::Walk::of(StatementRows { walking, part: PhantomData }, pool))
    }
}

impl<P: Part> Reads for StatementRows<P> {
    type Part = P;
    type Carried = Standing;
    type Other = Writes;

    fn begin(&self) -> Standing {
        Standing { after: None, first: true }
    }

    /// Reads one snapshot of the walk's rows, after the last row given when
    /// it reads on. The part it was reading when its rows ended goes once
    /// its reader is given back.
    fn snapshot(&self, standing: &mut Standing, out: &Out<'_, Self>) -> Result<Cut<Writes>> {
        let walking = &self.walking;
        let deadline = walking.database.now() + BOUND;
        let statement = match (&standing.after, &walking.key) {
            (Some(after), Some(key)) => read_on(&walking.statement, key, after)?,
            _ => walking.statement.clone(),
        };
        let first = &mut standing.first;
        let read = |connection: &Connection| {
            given(statement.text(), || self.step(connection, &statement, deadline, first, out))
        };
        let (stepped, last) = walking.database.file().read(read)?;
        if let Some(last) = last {
            queue(out, last, deadline);
        }
        Ok(match stepped {
            Stepped::Done => Cut::Done,
            Stepped::Writes => Cut::Other(Writes),
            Stepped::Left => Cut::Left,
            Stepped::At(after) => {
                standing.after = Some(after);
                Cut::Again
            }
        })
    }

    fn now(&self) -> SystemTime {
        self.walking.database.now()
    }

    fn failed(&self, error: Error) -> Error {
        self.walking.database.failed_by(&self.walking.statement)(error)
    }

    fn closed(&self) -> Error {
        let database = super::engine::described(self.walking.database.name());
        Error::closed(format!("{database}: a walk of its rows: the store closed"))
    }
}

/// Queues a part as its taker reads it.
fn queue<P: Part>(out: &Out<'_, StatementRows<P>>, mut part: P, deadline: SystemTime) {
    part.seal();
    out.push(part, deadline);
}

impl<P: Part> StatementRows<P> {
    /// Steps the statement, a part after another, until its rows end or its
    /// time passed at a part's end, and gives the part it was reading. Past
    /// forty lines: one loop over a cursor that borrows its statement.
    fn step(
        &self,
        connection: &Connection,
        statement: &Sql,
        deadline: SystemTime,
        first: &mut bool,
        out: &Out<'_, Self>,
    ) -> Result<(Stepped, Option<P>)> {
        let mut prepared = connection.prepare_cached(statement.text()).map_err(|error| failure("its text", error))?;
        if !prepared.readonly() {
            return Ok((Stepped::Writes, None));
        }
        statement.check(prepared.parameter_count())?;
        let mut rows =
            prepared.query(params_from_iter(statement.values())).map_err(|error| failure("its rows", error))?;
        let (mut named, mut part, mut last_key) = (None, None::<P>, None);
        loop {
            if out.left() {
                return Ok((Stepped::Left, None));
            }
            let Some(row) = rows.next().map_err(|error| failure("its rows", error))? else {
                break;
            };
            if named.is_none() {
                named = Some(self.named(row.as_ref())?);
            }
            let Some((columns, at)) = named.as_ref() else { continue };
            let values = (0..columns.len()).map(|index| row.get_ref(index).map(Value::of));
            let values =
                values.collect::<rusqlite::Result<Vec<Value>>>().map_err(|error| failure("its rows", error))?;
            let weight = P::weight(&values);
            if let Some(full) = part.take_if(|part| part.bytes() + weight > self.walking.bound) {
                queue(out, full, deadline);
                if self.walking.database.now() > deadline {
                    return Ok((self.cut(at.as_deref(), last_key, &values)?, None));
                }
            }
            let part = part.get_or_insert_with(|| self.begin(columns, first));
            if let Some(at) = at {
                last_key = Some(at.iter().map(|at| values[*at].clone()).collect::<Vec<_>>());
            }
            part.push(values, weight)?;
        }
        drop(rows);
        if part.is_none() && *first {
            // a walk of no rows still names its columns
            part = Some(self.begin(&named_columns(&prepared)?.0.into(), first));
        }
        Ok((Stepped::Done, part))
    }

    fn begin(&self, columns: &Arc<[String]>, first: &mut bool) -> P {
        let held = Held::of(self.walking.database.memory());
        let part = P::begin(columns, *first, self.walking.bound, held);
        *first = false;
        part
    }

    /// The rows' columns, and where among them each column of the walk's key
    /// is: none when the walk has no key, or its rows lack one of it.
    fn named(&self, statement: &Statement<'_>) -> Result<Named> {
        let columns: Arc<[String]> = named_columns(statement)?.0.into();
        let at = self.walking.key.as_ref().and_then(|key| {
            key.iter().map(|each| columns.iter().position(|column| *column == each.column)).collect::<Option<Vec<_>>>()
        });
        Ok((columns, at))
    }

    /// Where a walk whose snapshot's time passed goes on: after the last
    /// row's key, when the next row's differs. A walk without a key, or whose
    /// next row shares the last one's, fails `limit`: reading on after it
    /// would skip the rows that share it.
    fn cut(&self, at: Option<&[usize]>, last: Option<Vec<Value>>, next: &[Value]) -> Result<Stepped> {
        let (Some(at), Some(last)) = (at, last) else {
            return Err(HELD.run_out(format!(
                "its walk held one snapshot past its {BOUND:?}: order it by a unique key to read on past one \
                 snapshot, or read it a page at a time with list"
            )));
        };
        if at.iter().map(|at| &next[*at]).eq(last.iter()) {
            return Err(HELD.run_out(format!(
                "its walk held one snapshot past its {BOUND:?}, and two rows share its order's values: end the \
                 order with a unique column to read on past one snapshot, or read it a page at a time with list"
            )));
        }
        Ok(Stepped::At(last))
    }
}

#[cfg(test)]
#[path = "walk_tests.rs"]
mod tests;
