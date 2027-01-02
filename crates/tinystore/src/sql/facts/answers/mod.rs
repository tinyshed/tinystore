//! What a statement answers beyond the names SQLite gives: whether each of
//! its columns may be null, and which table's column it is.
//!
//! SQLite says which columns a table keeps from null, and nothing of an
//! answer: a left join, a `max` over no rows and a `case` without an `else`
//! make nulls of columns that hold none. So the statement's text, once
//! SQLite compiled it, is read as a query, [`parse`], and followed from what
//! its tables declare, [`nulls`]:
//!
//! ```text
//! select n.title, u.name, max(n.at) from notes n left join users u on … group by n.id
//!        never    may: the join finds no user
//!                         never: a group has a row
//! ```
//!
//! It is right rather than clever. What it says is never null is null in no
//! row, what may be null says why, and a text it cannot follow, or one whose
//! columns it counts otherwise than SQLite, says nothing.

mod declared;
mod expr;
mod functions;
mod nulls;
mod parse;
mod scope;

use rusqlite::Connection;

pub(crate) use declared::{Declared, columns_of};
pub(crate) use scope::Nulls;
pub use scope::Why;

use declared::Schema;
use parse::Read;
use scope::Column;

/// What a column of an answer is beside its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Answered {
    pub(crate) nulls: Nulls,
    /// The table whose own column it is, and the column; none for an
    /// expression.
    pub(crate) from: Option<(String, String)>,
}

/// What `text`, a statement SQLite compiled on `connection`, answers in each
/// of its columns: `compiled` is the name and the declared type SQLite gives
/// each.
pub(crate) fn answers(connection: &Connection, text: &str, compiled: &[(&str, Option<&str>)]) -> Vec<Answered> {
    match columns(connection, text).filter(|columns| agree(columns, compiled)) {
        Some(columns) => columns.into_iter().map(|Column { nulls, from, .. }| Answered { nulls, from }).collect(),
        None => vec![Answered { nulls: Nulls::Unknown, from: None }; compiled.len()],
    }
}

fn columns(connection: &Connection, text: &str) -> Option<Vec<Column>> {
    let schema = Schema::of(connection);
    match parse::read(text)? {
        Read::Query(query) => nulls::answered(&schema, &query),
        Read::Returning(select) => nulls::returned(&schema, &select),
    }
}

/// Whether the columns followed are those SQLite compiled: as many, of the
/// same names, and of the same declared types where a table's are.
fn agree(columns: &[Column], compiled: &[(&str, Option<&str>)]) -> bool {
    let same = |((name, declared), column): (&(&str, Option<&str>), &Column)| {
        let named = column.name.as_ref().is_none_or(|own| own.eq_ignore_ascii_case(name));
        named && (column.from.is_none() || same_type(column.declared.as_deref(), *declared))
    };
    compiled.len() == columns.len() && compiled.iter().zip(columns).all(same)
}

fn same_type(one: Option<&str>, other: Option<&str>) -> bool {
    one.unwrap_or_default().eq_ignore_ascii_case(other.unwrap_or_default())
}

#[cfg(test)]
#[path = "answers_tests.rs"]
mod tests;
