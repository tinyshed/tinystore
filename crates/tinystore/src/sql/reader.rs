//! Several databases read by one statement: a reader whose connections attach
//! each by its name, and which takes no write.

use std::fmt;
use std::sync::Arc;

use serde::de::DeserializeOwned;

use super::database::Database;
use super::describe::Column;
use super::each::Each;
use super::engine::Databases;
use super::statement::Sql;
use crate::{Error, Result, Store};

impl Store {
    /// Reads several of the store's databases in one statement, each by its
    /// name as SQL's schema, up to ten. It only reads: what writes goes
    /// through a database of its own, and no transaction is over two.
    ///
    /// ```no_run
    /// # use tinystore::sql;
    /// # #[derive(serde::Deserialize)] struct Enrolled { user_id: i64, title: String }
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// # let user_id = 42;
    /// let lms = store.database("lms").open()?;
    /// let university = store.database("university").open()?;
    /// let both = store.reader([&lms, &university])?;
    /// let enrolled: Vec<Enrolled> = both.all(sql!(
    ///     "select e.user_id, c.title from lms.enrolments e
    ///      join university.courses c on c.id = e.course_id where e.user_id = ?",
    ///     user_id
    /// ))?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// Each database is read in a snapshot of its own, begun as the statement
    /// first reads it: a write to one that commits meanwhile may show where a
    /// write to the other before it does not. A name SQL reads as something
    /// else is quoted, `"my-app".notes`, and a table without its database's
    /// name is the first database's that has one.
    ///
    /// Its connections are its own, apart from each database's readers: open
    /// it once, beside the databases.
    pub fn reader<'a>(&self, databases: impl IntoIterator<Item = &'a Database>) -> Result<Reader> {
        let databases: Vec<&Database> = databases.into_iter().collect();
        for database in &databases {
            if database.store()?.dir() != self.dir() {
                return Err(Error::invalid(format!("{}: a reader reads its own store's databases", database.shown())));
            }
        }
        let bases = databases.iter().map(|database| Arc::clone(database.base())).collect();
        let base = Databases::of(self)?.join(self, bases)?;
        Ok(Reader { db: Database::over(base) })
    }
}

/// Several databases read by one statement, from [`Store::reader`]. Clones
/// share its connections, which close with the store.
#[derive(Clone)]
pub struct Reader {
    db: Database,
}

impl Reader {
    /// The rows a statement gives, as [`Database::all`] reads them.
    pub fn all<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<Vec<T>> {
        self.db.all(statement)
    }

    /// The one row a statement gives, or none, as [`Database::one`] reads it.
    pub fn one<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<Option<T>> {
        self.db.one(statement)
    }

    /// The one value of the one row a statement gives, as
    /// [`Database::scalar`] reads it.
    pub fn scalar<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<T> {
        self.db.scalar(statement)
    }

    /// The rows a statement gives, one at a time, as [`Database::each`]
    /// walks them: five seconds at most.
    pub fn each<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<Each<T>> {
        self.db.each(statement)
    }

    /// The columns a statement answers, as [`Database::describe`] says them.
    pub fn describe(&self, statement: impl Into<Sql>) -> Result<Vec<Column>> {
        self.db.describe(statement)
    }

    /// The reader as the wire and the async API read it: a database that
    /// takes no write.
    #[cfg(any(feature = "wire", feature = "async"))]
    pub(crate) fn database(&self) -> &Database {
        &self.db
    }
}

impl fmt::Debug for Reader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Reader({})", self.db.name())
    }
}

#[cfg(test)]
#[path = "reader_tests.rs"]
mod tests;
