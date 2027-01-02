//! What the rows an undo puts back or takes out are tied to by foreign keys:
//! rows that refer to them, and rows they refer to.

use std::sync::Arc;

use rusqlite::{Connection, params_from_iter};

use super::{Cell, Layout, Row};
use crate::Result;
use crate::sqlite::{query_cached, quote_ident, sql_error};

/// Which tables and columns refer to a table, and which its own refer to.
#[derive(Debug, Default)]
pub(super) struct Ties {
    /// Each foreign key that refers to it: whether any row does, its own
    /// cells bound in the order of the places.
    pub(super) children: Vec<Tie>,
    /// Each foreign key of its own: whether the row it refers to is there.
    pub(super) parents: Vec<Tie>,
}

/// A statement that says whether a row at the other end of a foreign key is
/// there, and the places of the cells it is asked with.
#[derive(Debug)]
pub(super) struct Tie {
    pub(super) places: Vec<usize>,
    pub(super) ask: String,
}

const TIES: &str = "select child.name, tied.id, tied.\"table\", tied.\"from\", tied.\"to\"
    from main.sqlite_schema as child, pragma_foreign_key_list(child.name) as tied
    where child.type = 'table' order by child.name, tied.id, tied.seq";

/// A foreign key: the table and columns that refer, and those referred to.
struct Key {
    child: String,
    id: i64,
    parent: String,
    from: Vec<String>,
    /// Absent where the key names the parent alone, by its primary key.
    to: Vec<Option<String>>,
}

/// The ties of each of `layouts`, by its number.
pub(super) fn ties(connection: &Connection, layouts: &[Arc<Layout>]) -> Result<Vec<Ties>> {
    let mut ties: Vec<Ties> = layouts.iter().map(|_| Ties::default()).collect();
    for key in keys(connection)? {
        let Some(to) = key.referred_to(connection)? else { continue };
        for (layout, ties) in layouts.iter().zip(&mut ties) {
            if layout.table.eq_ignore_ascii_case(&key.parent) {
                ties.children.extend(Tie::to_children(layout, &to, (&key.child, &key.from)));
            }
            if layout.table.eq_ignore_ascii_case(&key.child) {
                ties.parents.extend(Tie::to(layout, &key.from, (&key.parent, &to)));
            }
        }
    }
    Ok(ties)
}

/// Every foreign key of the file's tables, its columns in their order.
fn keys(connection: &Connection) -> Result<Vec<Key>> {
    let columns: Vec<Key> = query_cached(connection, (TIES, "its foreign keys"), [], |row| {
        let (from, to) = (vec![row.get(3)?], vec![row.get(4)?]);
        Ok(Key { child: row.get(0)?, id: row.get(1)?, parent: row.get(2)?, from, to })
    })?;
    let mut keys: Vec<Key> = Vec::new();
    for column in columns {
        match keys.last_mut() {
            Some(key) if key.child == column.child && key.id == column.id => {
                key.from.extend(column.from);
                key.to.extend(column.to);
            }
            _ => keys.push(column),
        }
    }
    Ok(keys)
}

impl Key {
    /// The columns it refers to; none where the parent has not as many, which
    /// SQLite refuses at its first use.
    fn referred_to(&self, connection: &Connection) -> Result<Option<Vec<String>>> {
        if self.to.iter().all(Option::is_some) {
            return Ok(self.to.iter().cloned().collect());
        }
        let Some(parent) = Layout::of(connection, &self.parent)? else { return Ok(None) };
        let primary: Vec<String> = parent.key.iter().map(|at| parent.columns[*at].clone()).collect();
        Ok((primary.len() == self.from.len()).then_some(primary))
    }
}

impl Tie {
    /// The tie of `layout`'s `own` columns to the columns `theirs` of a table.
    fn to(layout: &Layout, own: &[String], (table, theirs): (&str, &[String])) -> Option<Tie> {
        let places: Option<Vec<usize>> = own.iter().map(|column| layout.place_of(column)).collect();
        let same: Vec<String> =
            theirs.iter().enumerate().map(|(at, column)| format!("{} = ?{}", quote_ident(column), at + 1)).collect();
        let ask = format!("select exists (select 1 from {} where {})", quote_ident(table), same.join(" and "));
        places.map(|places| Tie { places, ask })
    }

    /// The tie to the rows that refer to one of `layout`, other than itself.
    fn to_children(layout: &Layout, own: &[String], (table, theirs): (&str, &[String])) -> Option<Tie> {
        let tie = Tie::to(layout, own, (table, theirs))?;
        if !layout.table.eq_ignore_ascii_case(table) {
            return Some(tie);
        }
        let other = format!(" and not ({}))", layout.one_row(tie.places.len() + 1));
        let ask = format!("{}{other}", tie.ask.strip_suffix(')').unwrap_or(&tie.ask));
        Some(Tie { places: tie.places.iter().chain(&layout.key).copied().collect(), ask })
    }

    /// Whether the row with the cells of `row` is tied to one that is there;
    /// none where a cell is null, which refers to nothing.
    pub(super) fn holds(&self, connection: &Connection, row: &Row) -> Result<Option<bool>> {
        let cells: Vec<&Cell> = self.places.iter().filter_map(|at| row[*at].as_ref()).collect();
        if cells.len() < self.places.len() || cells.iter().any(|cell| matches!(cell, Cell::Null)) {
            return Ok(None);
        }
        let asked = connection.prepare_cached(&self.ask);
        let asked = asked.and_then(|mut ask| ask.query_row(params_from_iter(cells), |row| row.get(0)));
        asked.map(Some).map_err(|error| sql_error("look at a foreign key", error))
    }
}
