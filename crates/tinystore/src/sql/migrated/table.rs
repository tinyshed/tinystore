//! A table's own columns: what each one holds, and whether a row may hold
//! null there.

use rusqlite::Connection;

use super::super::facts::answers::{Declared, Nulls, columns_of};
use super::notes::{Note, Notes};
use crate::Result;
use crate::sqlite::sql_error;

/// A table or a view of the application's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    pub view: bool,
    pub columns: Vec<TableColumn>,
}

/// A column of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableColumn {
    pub name: String,
    /// Its type as its table declares it, `varchar(80)`; none for a column
    /// declared without one.
    pub declared: Option<String>,
    pub holds: Holds,
    /// SQLite refuses a null there: the column says `not null`, or is the
    /// rowid, or a key of a strict table or one without a rowid.
    pub not_null: bool,
    /// Part of the primary key. An ordinary table's key that says no `not
    /// null` takes nulls, an old fault of SQLite's that no program means.
    pub key: bool,
    /// Computed from the row's other columns, and written by no insert.
    pub generated: bool,
    /// What the comment beside it says its values are.
    pub note: Option<Note>,
}

/// What a column's declared type has SQLite keep there, by its rules: a
/// strict table's column holds nothing else, and any other's holds it where
/// the program wrote it so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Integer,
    Real,
    Text,
    Blob,
    /// A `numeric` of an ordinary table, as `decimal` and `datetime` are: a
    /// number where the value reads as one, text otherwise.
    Numeric,
    /// Anything: a column with no type, or one of type `any`.
    Any,
}

impl TableColumn {
    /// Whether a program should expect null there.
    pub fn nullable(&self) -> bool {
        !self.not_null && !self.key
    }
}

/// What a type declares, as SQLite decides a column's affinity.
///
/// ```text
/// varchar(80) → Text     bigint → Integer     double → Real     decimal(10, 2) → Numeric
/// ```
pub(super) fn holds(declared: Option<&str>) -> Holds {
    let declared = declared.unwrap_or_default().to_ascii_uppercase();
    let has = |words: &[&str]| words.iter().any(|word| declared.contains(word));
    match declared.as_str() {
        "" | "ANY" => Holds::Any,
        _ if has(&["INT"]) => Holds::Integer,
        _ if has(&["CHAR", "CLOB", "TEXT"]) => Holds::Text,
        _ if has(&["BLOB"]) => Holds::Blob,
        _ if has(&["REAL", "FLOA", "DOUB"]) => Holds::Real,
        _ => Holds::Numeric,
    }
}

/// The application's tables and views: SQLite's own, the store's and the
/// tables a virtual one keeps itself in are no program's to read.
const TABLES: &str = "select name, type = 'view' from pragma_table_list
    where schema = 'main' and type in ('table', 'view', 'virtual')
        and name not glob 'sqlite_*' and name not glob '_tinystore_*'
    order by name";

pub(super) fn all(connection: &Connection, notes: &Notes) -> Result<Vec<Table>> {
    let read = || -> rusqlite::Result<Vec<(String, bool)>> {
        connection.prepare(TABLES)?.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect()
    };
    let named = read().map_err(|error| sql_error("its tables", error))?;
    named.into_iter().map(|(name, view)| one(connection, notes, name, view)).collect()
}

fn one(connection: &Connection, notes: &Notes, name: String, view: bool) -> Result<Table> {
    let declared = columns_of(connection, "main", &name);
    let declared = declared.map_err(|error| sql_error(format!("the columns of {name}"), error))?;
    let column = |column: Declared| TableColumn {
        holds: holds(column.declared.as_deref()),
        note: notes.find(&name, &column.name).cloned(),
        name: column.name,
        declared: column.declared,
        not_null: column.not_null,
        key: column.key,
        generated: column.generated,
    };
    let columns = declared.into_iter().map(column).collect();
    Ok(Table { name, view, columns })
}

/// A view's column `name`, as `listed` among the view's: what the table's
/// own column `of` holds where the view answers one, and null as the view's
/// query makes it: a table's key it only passes on is a key still.
pub(super) fn of_a_view(
    listed: Option<TableColumn>,
    name: String,
    of: Option<&TableColumn>,
    nulls: Nulls,
) -> TableColumn {
    let declared = listed.and_then(|listed| listed.declared);
    TableColumn {
        name,
        holds: holds(declared.as_deref()),
        declared,
        not_null: nulls == Nulls::Never,
        key: nulls == Nulls::Unknown && of.is_some_and(|of| of.key),
        generated: true,
        note: of.and_then(|of| of.note.clone()),
    }
}
