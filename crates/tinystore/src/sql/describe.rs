//! What a statement answers, without its rows: its columns in its order, the
//! type each one's table declares, which table that is, and whether a row may
//! hold null there. A program that shows another's
//! statement, a console, a dashboard or an export, learns its columns here
//! and not from its first row, which a statement that answers none has not.

use std::panic::{AssertUnwindSafe, catch_unwind};

use rusqlite::{Connection, Statement};

use super::facts::answers::{Answered, Nulls, answers};
use super::rows::{NOT_UTF8, failure};
use super::statement::Sql;
use crate::sqlite::{given, quote_ident};
use crate::{Error, Result};

/// A column a statement answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    /// Its name as the statement's rows name it.
    pub name: String,
    /// The type its table declares for it where it is a table's own column,
    /// as SQLite keeps it: a type a strict table takes in capitals, `INTEGER`
    /// or `TEXT`, and any other as written, `varchar(80)`; `None` for an
    /// expression, and for a column its table declares no type for.
    pub declared: Option<String>,
    /// Whether a row may hold null there: `Some(false)` where none can,
    /// `Some(true)` where a table's column takes it or the statement may make
    /// it, as a left join that finds no row does, and `None` where the
    /// statement does not tell, as of a `?`.
    pub nullable: Option<bool>,
    /// The table whose own column it is, through any view or subquery
    /// between; `None` for an expression.
    pub table: Option<String>,
    /// The column of that table, whatever the statement calls it.
    pub column: Option<String>,
}

/// Compiles `statement` on a reader and says its columns: it runs nothing,
/// and reads none of the `?`s' values, which may be missing. One that writes
/// is `invalid`: it would run on the writer, and its columns are its
/// `returning`'s, which a read names as well.
///
/// `joins` names the databases the reader reads beside each other, none for
/// a database's own reader.
pub(crate) fn columns_on(connection: &Connection, joins: &[&str], statement: &Sql) -> Result<Vec<Column>> {
    see_the_schema(connection, SCHEMA_VERSION)?;
    for name in joins {
        see_the_schema(connection, &format!("select count(*) from {}.sqlite_schema", quote_ident(name)))?;
    }
    given(statement.text(), || {
        // Not kept: a kept statement compiled before a migration changed its
        // table names the old columns until it is stepped, and this is never
        // stepped.
        let prepared = connection.prepare(statement.text()).map_err(|error| failure("its text", error))?;
        if !prepared.readonly() {
            return Err(crate::reasons::SQL_WRITE_IN_READ.error(WRITES));
        }
        columns_of(connection, statement.text(), &prepared)
    })
}

const WRITES: &str = "a statement is described as a read, and this one writes";

/// Has the reader read the file's schema as it is now. SQLite compiles a
/// statement against the schema its connection read last, and notices that
/// another connection changed it only when a statement steps: a reader
/// another migration passed would describe the tables as they were.
fn see_the_schema(connection: &Connection, read: &str) -> Result<()> {
    let mut version = connection.prepare_cached(read).map_err(|error| failure("its schema", error))?;
    version.query_row([], |_| Ok(())).map_err(|error| failure("its schema", error))
}

/// A read of the schema's table, whose step checks the schema's cookie.
const SCHEMA_VERSION: &str = "select count(*) from sqlite_schema";

/// The columns of `text`, compiled as `prepared`.
fn columns_of(connection: &Connection, text: &str, prepared: &Statement<'_>) -> Result<Vec<Column>> {
    let columns = compiled_columns(prepared)?;
    let named: Vec<(&str, Option<&str>)> =
        columns.iter().map(|(name, declared)| (&**name, declared.as_deref())).collect();
    let answered = answers(connection, text, &named);
    let column = |((name, declared), Answered { nulls, from }): ((String, Option<String>), Answered)| {
        let (table, column) = from.unzip();
        let nullable = match nulls {
            Nulls::Never => Some(false),
            Nulls::May(_) => Some(true),
            Nulls::Unknown => None,
        };
        Column { name, declared, nullable, table, column }
    };
    Ok(columns.into_iter().zip(answered).map(column).collect())
}

/// Each column's name and declared type, as SQLite compiled them. A type
/// that is not UTF-8, which only a file another program wrote can hold, is
/// `invalid`: rusqlite panics on one rather than fail, so its panic is caught
/// here.
pub(super) fn compiled_columns(prepared: &Statement<'_>) -> Result<Vec<(String, Option<String>)>> {
    let columns = catch_unwind(AssertUnwindSafe(|| {
        prepared.columns().map(|column| (column.name().to_owned(), column.decl_type().map(str::to_owned))).collect()
    }));
    columns.map_err(|_| Error::invalid(NOT_UTF8))
}
