//! A statement: its text, and the values its placeholders take.

use std::sync::Arc;

use serde::Serialize;

use super::history::Keeping;
use super::values::{Value, to_value};
use crate::{Error, Result};

/// A statement's text and the values of its `?`s, which are always values and
/// never SQL, so a value cannot inject any. [`sql!`](crate::sql!) makes one:
///
/// ```no_run
/// # fn main() -> tinystore::Result<()> {
/// # let db = tinystore::Store::open("data", Default::default())?.database("app").open()?;
/// # let id = "0192f2a4";
/// let title: Option<String> = db.one(tinystore::sql!("select title from notes where id = ?", id))?;
/// # Ok(())
/// # }
/// ```
///
/// Text alone is a statement without values: `db.scalar("select count(*) from notes")`.
#[derive(Clone, Debug)]
pub struct Sql {
    text: String,
    values: Vec<Value>,
    /// Why a value could not be one, told when the statement runs.
    refused: Option<String>,
    /// Whether it stands beside others in an and or an or without
    /// parentheses: one column's comparison.
    bare: bool,
    /// What the write keeps of the rows it changes, on a handle with a history.
    keeping: Option<Arc<Keeping>>,
}

impl Sql {
    pub fn new(text: impl Into<String>) -> Sql {
        Sql { text: text.into(), values: Vec::new(), refused: None, bare: false, keeping: None }
    }

    /// A piece the builder made, its values made already.
    pub(crate) fn piece(text: String, values: Vec<Value>, bare: bool) -> Sql {
        Sql { text, values, refused: None, bare, keeping: None }
    }

    /// A piece that could not be one, told when its statement runs.
    pub(crate) fn refused(why: String) -> Sql {
        Sql { text: String::new(), values: Vec::new(), refused: Some(why), bare: true, keeping: None }
    }

    /// The value of the next `?`. A value SQLite would change, a NaN or an
    /// integer past `i64`, makes the statement `invalid` when it runs.
    #[must_use]
    pub fn bind<T: Serialize + ?Sized>(mut self, value: &T) -> Sql {
        match to_value(value) {
            Ok(value) => self.values.push(value),
            Err(why) => {
                self.refused.get_or_insert(format!("value {}: {why}", self.values.len() + 1));
                self.values.push(Value::Null);
            }
        }
        self
    }

    /// A statement whose values arrived as SQLite keeps them, from the wire
    /// or from a node that passed it on.
    #[cfg(any(feature = "wire", feature = "replication"))]
    pub(crate) fn with_values(text: String, values: Vec<Value>) -> Sql {
        Sql { text, values, refused: None, bare: false, keeping: None }
    }

    /// The write, which keeps the rows it changes as they were.
    pub(crate) fn keep(self, keeping: Option<Keeping>) -> Sql {
        Sql { keeping: keeping.map(Arc::new), ..self }
    }

    pub(crate) fn keeping(&self) -> Option<&Keeping> {
        self.keeping.as_deref()
    }

    pub(crate) fn is_bare(&self) -> bool {
        self.bare
    }

    pub(crate) fn why_refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    pub(crate) fn into_parts(self) -> (String, Vec<Value>, Option<String>) {
        (self.text, self.values, self.refused)
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn values(&self) -> &[Value] {
        &self.values
    }

    /// What the statement adds to a shared commit.
    pub(crate) fn weight(&self) -> usize {
        self.text.len() + self.values.iter().map(Value::size).sum::<usize>()
    }

    /// The statement as an error names it: its first words.
    pub(crate) fn describe(&self) -> String {
        let words: String = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let shown: String = words.chars().take(60).collect();
        if shown.len() < words.len() { format!("statement \"{shown}…\"") } else { format!("statement \"{shown}\"") }
    }

    /// Fails when a value could not be one, or when the statement's `?`s are
    /// not as many as its values: SQLite would read a missing one as `NULL`.
    pub(crate) fn check(&self, placeholders: usize) -> Result<()> {
        if let Some(why) = &self.refused {
            return Err(Error::invalid(why.clone()));
        }
        if placeholders != self.values.len() {
            return Err(crate::reasons::SQL_PLACEHOLDERS.error(format!(
                "{placeholders} placeholders and {} values: each `?` takes one value",
                self.values.len()
            )));
        }
        Ok(())
    }
}

/// A statement bound to the database that runs it, made by
/// [`Database::statement`](super::Database::statement): what a stream's
/// `where` keeps a key to, as SQL's `in (select …)` does. A stream lives in
/// records.db and belongs to no database, so the statement says whose it is.
/// Nothing runs until a query reads it.
#[derive(Clone)]
pub struct BoundStatement {
    file: std::sync::Arc<crate::engine::SharedFile>,
    sql: Sql,
}

impl std::fmt::Debug for BoundStatement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.describe())
    }
}

impl BoundStatement {
    pub(crate) fn in_file(file: std::sync::Arc<crate::engine::SharedFile>, sql: Sql) -> BoundStatement {
        BoundStatement { file, sql }
    }

    /// The statement as an error names it, with its database: `sql app:
    /// statement "select id from teachers"`.
    pub(crate) fn describe(&self) -> String {
        format!("{}: {}", self.file.owner(), self.sql.describe())
    }

    /// The values of its one column, held of the store's memory in `held`,
    /// on a reader of its database, as a read of the database runs it: one
    /// that writes, or gives other than one column, is `invalid`.
    #[cfg(feature = "records")]
    pub(crate) fn read_column(&self, held: &mut crate::Reservation) -> Result<Vec<rusqlite::types::Value>> {
        self.file.file().read(|connection| super::run::column_on(connection, &self.sql, held))
    }
}

impl From<&str> for Sql {
    fn from(text: &str) -> Sql {
        Sql::new(text)
    }
}

impl From<String> for Sql {
    fn from(text: String) -> Sql {
        Sql::new(text)
    }
}

impl From<&String> for Sql {
    fn from(text: &String) -> Sql {
        Sql::new(text.as_str())
    }
}

/// A statement and the values of its `?`s, in order:
/// `sql!("select * from notes where author_id = ? and done = ?", user_id, false)`.
#[macro_export]
macro_rules! sql {
    ($text:expr $(, $value:expr)* $(,)?) => {
        $crate::sql::Sql::new($text)$(.bind(&$value))*
    };
}
