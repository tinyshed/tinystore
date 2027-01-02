//! Live queries: a query whose answer can be asked about later. Its read
//! gives the rows and a tag, a digest of them; the tag says whether that is
//! the answer still, here, in a transaction or from a browser, and the
//! changes of the answer come as commits make them, by whatever statement.

mod changes;
mod followed;
mod outline;
mod tag;

use std::marker::PhantomData;
use std::sync::Arc;

use serde::de::DeserializeOwned;

use super::database::Database;
use super::rows::{Held, Nested, Rows};
use super::run::{self, Read, Wanted};
use super::statement::Sql;
use super::tx::Tx;
use crate::{Result, reasons};

#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use changes::Moved;
pub(crate) use changes::RowsKey;
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use changes::Subscription;
pub use changes::{Change, Changes, ChangesBuilder, RowKey};
pub(crate) use followed::Hub;
pub(crate) use tag::{Tag, Tagged};

/// Why a statement that writes is no live query.
const WRITES: &str = "a live query reads, and this statement writes";

/// A query whose answer can be asked about later, from
/// [`Database::live`] or a table's query: clones are the same query.
pub struct Live<T> {
    db: Database,
    statement: Sql,
    nested: Arc<[Nested]>,
    key: RowsKey,
    row: PhantomData<fn() -> T>,
}

/// An answer of a live query: its rows, and the tag that says later whether
/// this is the answer still.
#[derive(Clone, Debug)]
pub struct Seen<T> {
    pub rows: Vec<T>,
    /// A digest of the rows, their columns and their order, as text: the
    /// same for the same answer in every language, after a restart and in
    /// another process.
    pub tag: String,
}

/// So that [`Tx::expect_same`] takes a live query of the blocking API and of
/// the async one alike.
impl<T> AsRef<Live<T>> for Live<T> {
    fn as_ref(&self) -> &Live<T> {
        self
    }
}

impl Database {
    /// A query whose answer can be asked about later: its `read` gives the
    /// rows with a tag, `is_current` says whether a tag's answer stands, and
    /// `changes` waits for what changes of it, whichever statement, job or
    /// process wrote.
    ///
    /// ```no_run
    /// # use tinystore::sql;
    /// # #[derive(serde::Deserialize)] struct Page { id: i64, title: String }
    /// # fn main() -> tinystore::Result<()> {
    /// # let db = tinystore::Store::open("data", Default::default())?.database("app").open()?;
    /// # let (space, page) = (1, 7);
    /// let tree = db.live::<Page>(sql!("select id, title from pages where space = ? order by id", space));
    /// let seen = tree.read()?; // its rows, and its tag
    /// for change in tree.changes().key(["id"]).since(&seen.tag).open()? {
    ///     let change = change?; // added, changed, gone
    /// }
    /// db.tx(|tx| -> tinystore::Result<()> {
    ///     tx.expect_same(&tree, &seen.tag)?; // a conflict when the answer is another by now
    ///     tx.exec(sql!("delete from pages where id = ?", page))?;
    ///     Ok(())
    /// })?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn live<T>(&self, statement: impl Into<Sql>) -> Live<T> {
        Live::of(self, statement.into(), Arc::from([]), RowsKey::Columns(Vec::new()))
    }

    /// An answer as a wire's connection asks for it: its cells, tagged, or
    /// its tag alone.
    pub(crate) fn tagged<A: super::rows::Answer>(&self, statement: &Sql) -> Result<A> {
        let held = Held::of(self.memory());
        let read = self.file().read(|connection| run::read(connection, statement, Wanted::All, held));
        let answer = read.and_then(|read| match read {
            Read::Rows(answer) => Ok(answer),
            Read::Writes => Err(reasons::SQL_WRITE_IN_READ.error(WRITES)),
        });
        answer.map_err(self.failed_by(statement))
    }
}

impl<T> Live<T> {
    /// `nested` are the columns that hold included rows, and `key` what its
    /// changes tell its rows apart by unless they are given another.
    pub(crate) fn of(db: &Database, statement: Sql, nested: Arc<[Nested]>, key: RowsKey) -> Live<T> {
        Live { db: db.clone(), statement, nested, key, row: PhantomData }
    }

    /// Whether the query's answer is still the one `tag` is of: it is run
    /// again, and holds a row at a time.
    pub fn is_current(&self, tag: &str) -> Result<bool> {
        Ok(self.db.tagged::<Tag>(&self.statement)?.tag == tag)
    }

    /// The changes of the answer from now on, or since a tag: first the
    /// whole answer, unless it is the tag's still, then a change for each
    /// commit that moved it, those of a burst as one. The next is computed
    /// only once the last was taken, so a slow reader gets fewer and larger
    /// ones, and never a queue of old ones.
    pub fn changes(&self) -> ChangesBuilder<T> {
        ChangesBuilder {
            db: self.db.clone(),
            statement: self.statement.clone(),
            nested: Arc::clone(&self.nested),
            key: self.key.clone(),
            since: None,
            row: PhantomData,
        }
    }
}

impl<T: DeserializeOwned> Live<T> {
    /// The answer as it stands, its rows and its tag.
    pub fn read(&self) -> Result<Seen<T>> {
        let Tagged { columns, values, tag, held: _held, .. } = self.db.tagged(&self.statement)?;
        let rows = Rows::of(columns, values).nesting(self.nested.to_vec()).decode();
        let rows = rows.map_err(self.db.failed_by(&self.statement))?;
        Ok(Seen { rows, tag })
    }
}

impl Tx<'_> {
    /// Fails `Conflict` when a live query's answer is another now than the
    /// one `tag` is of, its own read's or one a browser sent back, which the
    /// transaction then rolls back for: the query runs again here, where
    /// nothing can change it before the commit, and it sees what the
    /// transaction wrote so far.
    pub fn expect_same<T>(&self, query: &impl AsRef<Live<T>>, tag: &str) -> Result<()> {
        let Live { db, statement, .. } = query.as_ref();
        if !std::ptr::eq(&**db.base(), self.base()) {
            return Err(reasons::TX_OTHER_FILE
                .error(format!("an answer of {}, expected in another database", db.shown()))
                .within(self.shown()));
        }
        self.expect_tag(statement, tag)
    }

    pub(crate) fn expect_tag(&self, statement: &Sql, tag: &str) -> Result<()> {
        let now = self.transaction().call(|raw| run::read(raw, statement, Wanted::All, Held::default()));
        let same = now.and_then(|now| match now {
            Read::Rows(Tag { tag: now, .. }) if now == tag => Ok(()),
            Read::Rows(_) => Err(reasons::SQL_STALE_ANSWER.error("its answer is another now than the one seen")),
            Read::Writes => Err(reasons::SQL_WRITE_IN_READ.error(WRITES)),
        });
        same.map_err(|error| self.base().failed(statement, error))
    }
}

impl<T> Clone for Live<T> {
    fn clone(&self) -> Self {
        Live::of(&self.db, self.statement.clone(), Arc::clone(&self.nested), self.key.clone())
    }
}

impl<T> std::fmt::Debug for Live<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Live({}, {})", self.db.shown(), self.statement.describe())
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
