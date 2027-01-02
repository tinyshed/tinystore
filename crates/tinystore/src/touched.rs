//! The keys of the rows a table's writes touch, noted by triggers the store
//! puts on the program's table: whichever statement, cascade, trigger or
//! process beside the store writes a row, a note of its key is in the same
//! commit.
//!
//! ```text
//! any write of orders ─ the follower's three triggers ─► a row in a table of the follower's own
//! ```
//!
//! Two stand on it: a table's search index, whose notes wait until the commit
//! settles them, and a database's `changes`, whose notes are the log itself.
//! Each says what a trigger writes ([`Notes`]); what is the same for both is
//! here, how triggers are made, compared and taken off, and how a row's key is
//! read and found again. The triggers name the key's columns and no other, so
//! that a migration may drop any other column.
//!
//! SQLite fires no delete trigger for a row it removes to make room for
//! another, as `replace into` does, and a migration that rebuilds a table by
//! SQLite's twelve steps takes its triggers with the old one: [`follow`] says
//! when it found them missing, and what was written meanwhile is not known.

#[cfg(feature = "sql")]
use rusqlite::Connection;
use rusqlite::OptionalExtension;

use crate::Result;
use crate::sqlite::{Tx, quote_ident, sql_error};

const READ_TRIGGER: &str = "select sql from sqlite_schema where type = 'trigger' and name = ?1";
#[cfg(feature = "sql")]
const COUNT_TRIGGERS: &str = "select count(*) from sqlite_schema where type = 'trigger' and name in (?1, ?2, ?3)";
#[cfg(feature = "sql")]
const HAS_TABLE: &str = "select exists (select 1 from sqlite_schema where type = 'table' and name = ?1)";
#[cfg(feature = "sql")]
const READ_COLUMNS: &str = "select name, pk from pragma_table_info(?1)";

const EVENTS: [&str; 3] = ["insert", "update", "delete"];

/// What a follower's triggers write as a row changes: statements, each ended
/// by its `;`, that name the row's key through [`ByKey::read_as`].
pub(crate) struct Notes {
    pub(crate) insert: String,
    pub(crate) update: String,
    pub(crate) delete: String,
}

/// The triggers of `follower` on `table`, each its name beside the statement
/// that makes it as SQLite keeps it: `CREATE TRIGGER` in capitals, so that one
/// already there compares equal. Files of released stores hold this text, and
/// another spelling of it would make every one of their triggers again.
pub(crate) fn triggers(follower: &str, table: &str, notes: Notes) -> [(String, String); 3] {
    let on = quote_ident(table);
    let made = |event: &str, body: String| {
        let trigger = trigger_of(follower, event);
        let sql = format!("CREATE TRIGGER {} after {event} on {on} begin {body} end", quote_ident(&trigger));
        (trigger, sql)
    };
    [made(EVENTS[0], notes.insert), made(EVENTS[1], notes.update), made(EVENTS[2], notes.delete)]
}

fn trigger_of(follower: &str, event: &str) -> String {
    format!("{follower}_{event}")
}

/// Puts a follower's `triggers` on `table`, made again where they read
/// otherwise; says whether one was missing, as when a migration rebuilt the
/// table and they went with the old one.
pub(crate) fn follow(tx: &Tx<'_>, table: &str, triggers: [(String, String); 3]) -> Result<bool> {
    let failed = |error| sql_error(format!("follow table {table}"), error);
    let mut missing = false;
    for (trigger, sql) in triggers {
        let kept: Option<String> = tx
            .prepare_cached(READ_TRIGGER)
            .and_then(|mut select| select.query_row([&trigger], |row| row.get(0)).optional())
            .map_err(failed)?;
        if kept.as_deref() == Some(sql.as_str()) {
            continue;
        }
        missing |= kept.is_none();
        let drop = format!("drop trigger if exists {}", quote_ident(&trigger));
        tx.execute_batch(&drop).and_then(|()| tx.execute_batch(&sql)).map_err(failed)?;
    }
    Ok(missing)
}

/// Takes the triggers of `follower` off whichever table they are on.
pub(crate) fn unfollow(tx: &Tx<'_>, follower: &str) -> Result<()> {
    let failed = |error| sql_error("stop following a table", error);
    for event in EVENTS {
        let drop = format!("drop trigger if exists {}", quote_ident(&trigger_of(follower, event)));
        tx.execute_batch(&drop).map_err(failed)?;
    }
    Ok(())
}

/// Whether every trigger of `follower` is there, so that no write of its
/// table went by without a note.
#[cfg(feature = "sql")]
pub(crate) fn is_followed(connection: &Connection, follower: &str) -> Result<bool> {
    let names = EVENTS.map(|event| trigger_of(follower, event));
    let found: rusqlite::Result<i64> =
        connection.prepare_cached(COUNT_TRIGGERS).and_then(|mut count| count.query_row(names, |row| row.get(0)));
    found.map(|found| found == 3).map_err(|error| sql_error("look for a table's triggers", error))
}

#[cfg(feature = "sql")]
pub(crate) fn has_table(connection: &Connection, table: &str) -> Result<bool> {
    let failed = |error| sql_error(format!("look for table {table}"), error);
    let mut select = connection.prepare_cached(HAS_TABLE).map_err(failed)?;
    select.query_row([table], |row| row.get(0)).map_err(failed)
}

/// A table's columns as the database holds them, and those of its primary
/// key in the key's order; no column for a table that is not there.
#[cfg(feature = "sql")]
pub(crate) struct TableColumns {
    #[cfg_attr(
        not(feature = "search"),
        allow(dead_code, reason = "an index alone reads other columns than the key's")
    )]
    pub(crate) all: Vec<String>,
    pub(crate) primary: Vec<String>,
}

#[cfg(feature = "sql")]
pub(crate) fn columns_of(connection: &Connection, table: &str) -> Result<TableColumns> {
    let failed = |error| sql_error(format!("read table {table}"), error);
    let mut select = connection.prepare_cached(READ_COLUMNS).map_err(failed)?;
    let rows = select.query_map([table], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)));
    let columns: Vec<(String, i64)> = rows.and_then(Iterator::collect).map_err(failed)?;
    let mut primary: Vec<(i64, String)> =
        columns.iter().filter(|(_, place)| *place > 0).map(|(name, place)| (*place, name.clone())).collect();
    primary.sort_unstable();
    Ok(TableColumns {
        all: columns.into_iter().map(|(name, _)| name).collect(),
        primary: primary.into_iter().map(|(_, name)| name).collect(),
    })
}

/// Rows told apart by the columns of their key.
#[derive(Clone, Copy)]
pub(crate) struct ByKey<'k>(pub(crate) &'k [String]);

impl ByKey<'_> {
    /// The key of the row `of`, `new.`, `old.` or none, as a statement reads
    /// it: its one column, or its columns' values as a JSON array, `[1,6]` or
    /// `["NW",6]`, each of them read as `each` says. Two rows never give the
    /// same.
    pub(crate) fn read_as(self, of: &str, each: impl Fn(String) -> String) -> String {
        match self.0 {
            [one] => format!("{of}{}", quote_ident(one)),
            columns => {
                let each: Vec<String> =
                    columns.iter().map(|column| each(format!("{of}{}", quote_ident(column)))).collect();
                format!("json_array({})", each.join(", "))
            }
        }
    }

    /// The key with each of several columns' values as JSON holds it.
    #[cfg(any(feature = "search", test))]
    pub(crate) fn read_of(self, of: &str) -> String {
        self.read_as(of, |column| column)
    }

    /// That a row is the one whose key `?1` binds, as
    /// [`read_of`](ByKey::read_of) writes it: each column of several equal to
    /// its place in the array, so that SQLite still finds the row by its
    /// primary key's index.
    #[cfg(feature = "search")]
    pub(crate) fn is_bound(self) -> String {
        match self.0 {
            [one] => format!("{} = ?1", quote_ident(one)),
            columns => {
                let each =
                    columns.iter().enumerate().map(|(at, column)| format!("{} = (?1 ->> {at})", quote_ident(column)));
                each.collect::<Vec<_>>().join(" and ")
            }
        }
    }
}

#[cfg(test)]
#[path = "touched_tests.rs"]
mod tests;
