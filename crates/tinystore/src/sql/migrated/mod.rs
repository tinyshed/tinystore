//! What a database's migrations make, read with no store: they are applied
//! to an empty database in memory as a store's open applies them, its drafts
//! too, and its tables say their columns. `tinystore types` prints a row
//! type of each and checks a program's statements against them.
//!
//! The command line alone calls it, and it promises a program nothing.

mod notes;
mod table;

use rusqlite::Connection;

pub use self::notes::Note;
pub use self::table::{Holds, Table, TableColumn};
use super::applying::Applying;
use super::describe::compiled_columns;
pub use super::facts::answers::Why;
use super::facts::answers::{Answered as Found, Nulls, answers};
use super::migrations::Migrations;
use super::rows::failure;
use crate::Result;
use crate::sqlite::{given, migrated, quote_ident, sql_error};

/// What a migration's failure is named under, as an open names it.
const HISTORY: &str = "migrations";

/// A database's migrations applied to an empty database in memory.
#[derive(Debug)]
pub struct Migrated {
    connection: Connection,
    notes: notes::Notes,
}

/// A comment beside a column that begins as a note and says none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread {
    pub table: String,
    pub column: String,
    pub comment: String,
}

/// A column a statement answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answered {
    pub name: String,
    pub nulls: Null,
    /// A table's own column that SQLite keeps as text, with no comment that
    /// says the text is JSON.
    pub plain_text: bool,
}

/// Whether an answer's column may be null.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Null {
    Never,
    /// The statement does not tell.
    Unknown,
    May(Why),
}

/// A column as SQLite compiles it: its name, and the type its table declares.
type Compiled = (String, Option<String>);

const CREATED: &str = "select name, sql from sqlite_schema where type = 'table' and sql is not null";

impl Migrated {
    /// Applies `migrations`, a directory or the files themselves, as
    /// [`DatabaseBuilder::migrations`](super::DatabaseBuilder::migrations)
    /// takes them: one a store would refuse fails here in the same words.
    pub fn of(migrations: impl Into<Migrations>) -> Result<Migrated> {
        let steps = migrations.into().load()?;
        let applying = Applying::of(HISTORY);
        let connection = migrated(HISTORY, &steps, &|tx, step| applying.run(tx, step))?;
        let mut notes = notes::Notes::default();
        for step in &steps {
            notes.follow(&step.sql);
        }
        for (table, create) in created(&connection)? {
            notes.take_created(&table, &create);
        }
        Ok(Migrated { connection, notes })
    }

    /// The application's own tables and views, in the order of their names,
    /// each with its columns as `select *` gives them.
    pub fn tables(&self) -> Result<Vec<Table>> {
        let mut tables = table::all(&self.connection, &self.notes)?;
        let (views, own): (Vec<usize>, Vec<usize>) = (0..tables.len()).partition(|at| tables[*at].view);
        for view in views {
            let (named, answered) = self.followed(&format!("select * from {}", quote_ident(&tables[view].name)))?;
            let columns = named.into_iter().zip(answered).map(|((name, _), Found { nulls, from })| {
                let listed = tables[view].columns.iter().find(|column| column.name == name).cloned();
                let of = from.and_then(|(table, column)| {
                    let table = own.iter().map(|at| &tables[*at]).find(|each| each.name == table)?;
                    table.columns.iter().find(|each| each.name == column)
                });
                table::of_a_view(listed, name, of, nulls)
            });
            tables[view].columns = columns.collect();
        }
        Ok(tables)
    }

    /// The columns `text` answers, compiled and not run: a write's are its
    /// `returning`'s, and none without one. A text that does not compile
    /// fails in the words its run would.
    pub fn answers(&self, text: &str) -> Result<Vec<Answered>> {
        let (compiled, answered) = self.followed(text)?;
        let columns = compiled.into_iter().zip(answered).map(|((name, declared), Found { nulls, from })| Answered {
            name,
            nulls: match nulls {
                Nulls::Never => Null::Never,
                Nulls::Unknown => Null::Unknown,
                Nulls::May(why) => Null::May(why),
            },
            plain_text: from.is_some_and(|(table, column)| {
                let note = self.notes.find(&table, &column);
                table::holds(declared.as_deref()) == Holds::Text && !matches!(note, Some(Note::Json(_)))
            }),
        });
        Ok(columns.collect())
    }

    /// The columns of `text` as SQLite compiles them, and what each answers.
    fn followed(&self, text: &str) -> Result<(Vec<Compiled>, Vec<Found>)> {
        let compiled = given(text, || {
            let prepared = self.connection.prepare(text).map_err(|error| failure("its text", error))?;
            compiled_columns(&prepared)
        })?;
        let named: Vec<(&str, Option<&str>)> =
            compiled.iter().map(|(name, declared)| (&**name, declared.as_deref())).collect();
        let answered = answers(&self.connection, text, &named);
        Ok((compiled, answered))
    }

    /// The comments that begin as a note and say none, `-- json: a list`:
    /// their columns are typed as if they had no comment.
    pub fn unread(&self) -> Vec<Unread> {
        let unread = self.notes.unread.iter().cloned();
        unread.map(|(table, column, comment)| Unread { table, column, comment }).collect()
    }
}

/// Each table with the statement that makes it as SQLite keeps it, its
/// comments and every column renamed since in it.
fn created(connection: &Connection) -> Result<Vec<(String, String)>> {
    let read = || -> rusqlite::Result<Vec<(String, String)>> {
        connection.prepare(CREATED)?.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect()
    };
    read().map_err(|error| sql_error(HISTORY, error))
}

#[cfg(test)]
#[path = "migrated_tests.rs"]
mod tests;
