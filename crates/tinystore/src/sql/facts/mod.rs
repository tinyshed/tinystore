//! What a statement does, as SQLite itself says it: the tables and the
//! columns it reads and writes, and, from the statements of each commit, the
//! tables a commit wrote.
//!
//! SQLite's authorizer is asked about every table and column of a statement
//! as it compiles, those its views, its triggers and its foreign keys'
//! cascades reach among them, so nobody parses SQL here:
//!
//! ```text
//! delete from authors where id = ?      with on delete cascade from posts
//!   reads   authors (id), posts (author_id)
//!   writes  authors, posts
//! ```
//!
//! A statement taken compiled from its connection's cache is not asked about
//! again, so its facts are kept by its text, [`Known`]. What is not known is
//! every table ([`Tables::Every`]): whoever stands on it does too much rather
//! than miss a write.

pub(crate) mod answers;
mod commits;
mod compiled;
mod following;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;

pub(crate) use commits::{Commits, Listening};
pub(crate) use compiled::{compiling, prepared};
pub(crate) use following::Following;

use super::rows::failure;
use crate::Result;
use crate::sync::lock;

/// The statements whose facts are kept; past them all are forgotten, and
/// each is learned again as it next compiles.
const KEPT: usize = 1024;

/// What every table of the store's own engines is named with.
const ENGINES: &str = "_tinystore_";

/// What one statement does, or several together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    /// Each table or view it reads, by its name as the schema has it, with the
    /// columns read: none of a table only counted. A generated column is
    /// named itself, and not the columns it is made of.
    pub(crate) reads: BTreeMap<String, BTreeSet<String>>,
    /// Each table it writes.
    pub(crate) writes: BTreeMap<String, Written>,
    /// What it makes, changes or drops of the schema, by name: a table, an
    /// index, a view or a trigger.
    pub(crate) schema: BTreeSet<String>,
}

/// What a statement writes of a table's rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Written {
    pub(crate) inserts: bool,
    pub(crate) deletes: bool,
    /// The columns its updates set.
    pub(crate) updates: BTreeSet<String>,
}

impl Facts {
    /// The facts of `text`, compiled on `connection` now and not run, so that
    /// a statement that writes may be asked about on a reader. A text that
    /// does not compile fails as its run would.
    pub(crate) fn of(connection: &Connection, text: &str) -> Result<Facts> {
        see_the_schema(connection)?;
        let compile = || connection.prepare(text).map(drop).map_err(|error| failure("its text", error));
        let (compiled, learned) = compiling(text, compile);
        compiled.map(|()| learned.map(|learned| learned.facts).unwrap_or_default())
    }

    /// Takes in what another statement does.
    pub(crate) fn join(&mut self, other: &Facts) {
        for (table, columns) in &other.reads {
            self.reads.entry(table.clone()).or_default().extend(columns.iter().cloned());
        }
        for (table, written) in &other.writes {
            let into = self.writes.entry(table.clone()).or_default();
            into.inserts |= written.inserts;
            into.deletes |= written.deletes;
            into.updates.extend(written.updates.iter().cloned());
        }
        self.schema.extend(other.schema.iter().cloned());
    }

    /// The program's tables it may write rows of: every one for a statement
    /// that changes the schema, whose views and triggers may then mean
    /// something else.
    pub(crate) fn wrote(&self) -> Tables {
        if !self.schema.is_empty() {
            return Tables::Every;
        }
        Tables::Named(self.writes.keys().filter(|table| !is_an_engines(table)).cloned().collect())
    }

    /// The tables whose commits may change what the statement answers, as
    /// `connection` finds them: every one where it reads what no commit's
    /// tables tell of, a virtual table, which may keep its rows in others,
    /// or an engine's own table.
    pub(crate) fn answers_from(&self, connection: &Connection) -> Result<Tables> {
        let mut told = BTreeSet::new();
        for table in self.reads.keys().filter(|table| !reads_its_arguments_alone(table)) {
            if is_an_engines(table) || !is_ordinary(connection, table)? {
                return Ok(Tables::Every);
            }
            told.insert(table.clone());
        }
        Ok(Tables::Named(told))
    }
}

/// Tables of a file, by their names as its schema has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tables {
    Named(BTreeSet<String>),
    /// Any of them: which ones is not known.
    Every,
}

impl Default for Tables {
    fn default() -> Tables {
        Tables::Named(BTreeSet::new())
    }
}

impl Tables {
    pub(crate) fn join(&mut self, other: &Tables) {
        match (self, other) {
            (Tables::Every, _) => {}
            (Tables::Named(tables), Tables::Named(more)) => tables.extend(more.iter().cloned()),
            (tables, Tables::Every) => *tables = Tables::Every,
        }
    }

    /// Whether an answer read from these may be another once a commit wrote
    /// `wrote`: always when which were read, or written, is not known.
    pub(crate) fn touched_by(&self, wrote: &Tables) -> bool {
        match (self, wrote) {
            (Tables::Named(read), Tables::Named(wrote)) => !read.is_disjoint(wrote),
            _ => true,
        }
    }
}

/// The facts of a database's statements, by their texts.
#[derive(Default)]
pub(crate) struct Known(Mutex<HashMap<String, Arc<Facts>>>);

impl Known {
    /// The facts kept of `text`; none once they were forgotten.
    pub(crate) fn of(&self, text: &str) -> Option<Arc<Facts>> {
        lock(&self.0).get(text.trim()).cloned()
    }

    /// Takes in what SQLite told as `text` ran: all of it when the statement
    /// compiled whole, and otherwise only beside what is kept, since a
    /// virtual table compiles statements of its own while another's runs.
    fn learn(&self, text: &str, learned: compiled::Learned) {
        let mut known = lock(&self.0);
        // rusqlite keeps a statement by its text trimmed
        let text = text.trim();
        if let Some(kept) = known.get_mut(text) {
            return Arc::make_mut(kept).join(&learned.facts);
        }
        if !learned.whole {
            return;
        }
        if known.len() >= KEPT {
            known.clear();
        }
        known.insert(text.to_owned(), Arc::new(learned.facts));
    }

    #[cfg(test)]
    pub(crate) fn forget(&self) {
        lock(&self.0).clear();
    }
}

/// Whether `table` is one of the store's own engines'.
pub(crate) fn is_an_engines(table: &str) -> bool {
    table.starts_with(ENGINES)
}

/// SQLite's tables that answer from what they are given and read no file.
fn reads_its_arguments_alone(table: &str) -> bool {
    ["json_each", "json_tree"].iter().any(|own| table.eq_ignore_ascii_case(own))
}

/// Whether `table` is a table of rows, a view, or the schema itself: a
/// virtual table has no page of its own, and SQLite's own, `dbstat` or
/// `sqlite_sequence`, change with no statement that names them.
fn is_ordinary(connection: &Connection, table: &str) -> Result<bool> {
    if ["sqlite_master", "sqlite_schema"].iter().any(|schema| table.eq_ignore_ascii_case(schema)) {
        return Ok(true);
    }
    if table.get(..7).is_some_and(|start| start.eq_ignore_ascii_case("sqlite_")) {
        return Ok(false);
    }
    let ordinary = connection.prepare_cached(ORDINARY).and_then(|mut ask| ask.query_row([table], |row| row.get(0)));
    ordinary.map_err(|error| crate::sqlite::sql_error(format!("look for table {table}"), error))
}

const ORDINARY: &str = "select exists (select 1 from sqlite_schema where name = ?1 collate nocase
    and (type = 'view' or type = 'table' and rootpage > 0))";

/// Has the connection read the file's schema as it is now. SQLite compiles a
/// statement against the schema its connection read last, and notices that
/// another connection changed it only when a statement steps.
fn see_the_schema(connection: &Connection) -> Result<()> {
    let seen = connection.prepare_cached(SCHEMA).and_then(|mut seen| seen.query_row([], |_| Ok(())));
    seen.map_err(|error| failure("its schema", error))
}

const SCHEMA: &str = "select count(*) from sqlite_schema";

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
