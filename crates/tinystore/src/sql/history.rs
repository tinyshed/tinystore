//! A table's history: each row as it was before an edit changed it, kept in a
//! table of the program's own beside it.
//!
//! A handle says which table keeps the versions; from then on whoever in this
//! process writes the table leaves them, by hand, in a batch or a mirror, as
//! the handle's own edits do. What a statement changed is the capture's to
//! say ([`changes`](super::changes)); here each changed row becomes a past
//! version, in the statement's own savepoint.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rusqlite::types::ToSql;
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use super::changes::{Cell, Layout, Net, Row, Watched, key_cells};
use super::mark::Unit;
use super::pieces::{conditions_text, quote};
use super::run::Writer;
use super::statement::Sql;
use super::values::{Value, to_value};
use super::visible::own_name;
use crate::clock::{from_unix_millis, millis, unix_millis};
use crate::sqlite::{query_cached, quote_ident, sql_error};
use crate::{Clock, Error, Result};

/// Where a table's handle keeps the past versions of its rows, and how many:
/// `History::table("tasks_history").keep(50)`, for
/// [`Table::keep_history`](super::Table::keep_history).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct History {
    table: String,
    keep: Option<u64>,
    merge: Option<Duration>,
    by: Option<String>,
}

impl History {
    /// The table the program's migration made for them: every column of the
    /// table it is the history of, `changed_at`, an integer, and the primary
    /// key of that table with its version column last.
    pub fn table(name: impl Into<String>) -> History {
        History { table: name.into(), keep: None, merge: None, by: None }
    }

    /// The past versions kept of a row, the newest ones; every one unless said.
    #[must_use]
    pub fn keep(mut self, versions: u64) -> History {
        self.keep = Some(versions);
        self
    }

    /// Edits this close to a row's newest past version add none of their own,
    /// so that a person who saves every few seconds leaves one version and
    /// not fifty: with [`History::by`], only while the same one edits.
    #[must_use]
    pub fn merge(mut self, span: Duration) -> History {
        self.merge = Some(span);
        self
    }

    /// The table's column that names who made a version. An update and an
    /// upsert must set it: one that forgot would pass for the one before.
    #[must_use]
    pub fn by(mut self, column: impl Into<String>) -> History {
        self.by = Some(column.into());
        self
    }
}

/// A past version of a row: the row as it was, its version with it, and when
/// an edit replaced it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Past<T> {
    pub row: T,
    pub at: SystemTime,
}

/// The history a handle keeps, with the clock its edits read.
#[derive(Clone)]
pub(crate) struct Keeper {
    pub(crate) history: History,
    pub(crate) clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for Keeper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.history.fmt(f)
    }
}

impl Keeper {
    pub(crate) fn table(&self) -> &str {
        &self.history.table
    }

    pub(crate) fn keeps_none(&self) -> bool {
        self.history.keep == Some(0)
    }

    pub(crate) fn by(&self) -> Option<&str> {
        self.history.by.as_deref()
    }

    /// What one edit of `table` keeps, at the store's time now; `merges` is
    /// false for a delete and a restore, which name no one.
    pub(crate) fn keeping(&self, (table, version): (&str, &str), unit: Unit, merges: bool) -> Keeping {
        Keeping {
            table: table.to_owned(),
            history: self.history.table.clone(),
            version: version.to_owned(),
            keep: self.history.keep,
            merge: self.history.merge.filter(|_| merges).map(millis),
            by: self.history.by.clone(),
            now: unix_millis(self.clock.now()),
            unit,
        }
    }
}

/// What one write keeps of the rows it changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Keeping {
    pub(crate) table: String,
    pub(crate) history: String,
    pub(crate) version: String,
    pub(crate) keep: Option<u64>,
    /// In milliseconds; none for a write that merges with none before it.
    pub(crate) merge: Option<i64>,
    pub(crate) by: Option<String>,
    /// The store's time, unix milliseconds.
    pub(crate) now: i64,
    /// The unit `changed_at` counts in, the table's mark's.
    pub(crate) unit: Unit,
}

/// The history's own column: when its row was replaced.
pub(crate) const CHANGED_AT: &str = "changed_at";

/// Readies what `statement` is about to change for its tables' histories,
/// and refuses one that could not keep a row whole before anything is
/// written; none when nobody asks.
pub(crate) fn before(writer: &Writer<'_>, statement: &Sql) -> Result<Option<Watched>> {
    let changes = writer.changes();
    if let Some(keeping) = statement.keeping() {
        keeping.check_on(writer)?;
        changes.learn_history(keeping);
    }
    let facts = writer.facts_of(statement.text());
    for table in facts.iter().flat_map(|facts| facts.writes.keys()) {
        if let Some(kept) = changes.history_of(table) {
            kept.check_on(writer)?;
        }
    }
    changes.before(writer, statement.text(), facts)
}

/// Keeps a past version of each row that `statement`, which ran, changed in
/// a table with a history. Called in its savepoint: both or neither.
pub(crate) fn after(writer: &Writer<'_>, statement: &Sql, watched: &Watched) -> Result<()> {
    let changes = writer.changes();
    if watched.tables().any(|table| changes.history_of(table).is_some()) {
        let how = |kept: Keeping| match statement.keeping() {
            Some(own) if own.table.eq_ignore_ascii_case(&kept.table) => (own.clone(), false),
            // a write that names no author is nobody's, and not the last one's
            _ => {
                let unsaid = kept.by.as_deref().is_some_and(|by| !watched.sets(&kept.table, by));
                (kept, unsaid)
            }
        };
        changes.each_piece(writer, watched, |nets| keep_versions(writer, nets, how))?;
    }
    changes.done_with(writer, watched)
}

/// Keeps a past version of each of `nets` whose table has a history, and
/// takes the history of each row gone for good. `how` says how a table's
/// history keeps these, and whether nobody said who made the edit.
pub(crate) fn keep_versions(writer: &Writer<'_>, nets: &[Net], how: impl Fn(Keeping) -> (Keeping, bool)) -> Result<()> {
    let changes = writer.changes();
    let layouts = changes.layouts();
    for (number, layout) in layouts.iter().enumerate() {
        let Some(kept) = changes.history_of(&layout.table) else { continue };
        let (keeping, unsaid) = how(kept);
        let of_the_table = || nets.iter().filter(|net| net.layout == number && !net.changed_nothing());
        let versions = Versions::of(writer, &keeping, (layout, unsaid))?;
        let after = changes.last_step(writer)?;
        for net in of_the_table() {
            if let (Some(old), Some(new)) = (&net.old, &net.new) {
                versions.keep(old, new)?;
            }
        }
        if changes.records() {
            // a version stays when its edit is undone; one that went with its row comes back with it
            changes.forget(writer, after, Some(&keeping.history))?;
            changes.watch_deletes(writer, &keeping.history)?;
        }
        for net in of_the_table().filter(|net| net.new.is_none()) {
            versions.forget(&net.key(layout))?;
        }
    }
    Ok(())
}

const COLUMNS: &str = "select name, pk from pragma_table_info(?1) order by cid";
const MAY_BE_NULL: &str = "select \"notnull\" = 0 from pragma_table_info(?1) where name = ?2 collate nocase";

/// A table's columns in its order, and the columns of its primary key in the
/// key's order. A generated column is not among them: the table that copies
/// them has its own, or needs none.
fn columns_of(connection: &Connection, table: &str) -> Result<(Vec<String>, Vec<String>)> {
    let read: Vec<(String, i64)> =
        query_cached(connection, (COLUMNS, "a table's columns"), [table], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut key: Vec<&(String, i64)> = read.iter().filter(|(_, place)| *place > 0).collect();
    key.sort_by_key(|(_, place)| *place);
    let key = key.into_iter().map(|(name, _)| name.clone()).collect();
    Ok((read.into_iter().map(|(name, _)| name).collect(), key))
}

impl Keeping {
    /// [`Keeping::check`], of the tables as the file has them.
    fn check_on(&self, connection: &Connection) -> Result<()> {
        let (columns, key) = columns_of(connection, &self.table)?;
        let (held, held_key) = columns_of(connection, &self.history)?;
        self.check((&columns, &key), (&held, &held_key))
    }

    /// Refuses a history that could not keep a row of its table whole, before
    /// the edit writes: a migration that gave a column to the table alone is
    /// told at the first edit after it, rather than losing that column.
    fn check(&self, (columns, key): (&[String], &[String]), (held, held_key): (&[String], &[String])) -> Result<()> {
        let refused = |why: String| Err(Error::invalid(format!("table {}: {why}", self.table)));
        let history = &self.history;
        if columns.is_empty() || held.is_empty() {
            let missing = if columns.is_empty() { &self.table } else { history };
            return refused(format!("no table {missing}: a migration makes both the table and its history"));
        }
        if key.is_empty() {
            return refused("a history needs a primary key, which tells a row's versions from another's".to_owned());
        }
        if columns.iter().any(|column| column == CHANGED_AT) {
            return refused(format!("{CHANGED_AT} is its history's own column, and the table has one too"));
        }
        for column in columns.iter().map(String::as_str).chain([CHANGED_AT]) {
            if !held.iter().any(|held| held == column) {
                return refused(format!("its history {history} has no column {column}: add it in a migration"));
            }
        }
        let wanted: Vec<&str> = key.iter().map(String::as_str).chain([self.version.as_str()]).collect();
        if held_key.iter().map(String::as_str).ne(wanted.iter().copied()) {
            return refused(format!("its history {history} needs the primary key ({})", wanted.join(", ")));
        }
        Ok(())
    }

    fn at(&self, time: i64) -> i64 {
        self.unit.of(from_unix_millis(time))
    }
}

/// The versions of one table's rows as one write leaves them.
struct Versions<'v> {
    writer: &'v Writer<'v>,
    keeping: &'v Keeping,
    layout: &'v Layout,
    /// Where the version, and who made it, lie among the table's columns.
    version: usize,
    by: Option<usize>,
    /// Nobody said who made the edit.
    unsaid: bool,
    /// The row's author is to be taken out: unsaid, and its column may be null.
    unnames: bool,
    texts: Texts,
}

/// The statements a row's version is kept by, written once a write and bound
/// a row at a time: each names the row by its key's values, which come first.
///
/// ```text
/// clear   delete from "tasks_history" where "id" is ?1 and "version" >= ?2
/// insert  insert into "tasks_history" ("id", "title", "version", "changed_at") values (?1, ?2, ?3, ?4)
/// trim    delete from "tasks_history" where "id" is ?1 and "version" <= (… offset 50)
/// ```
struct Texts {
    /// Gives the row its next version.
    raise: String,
    /// The same, which takes out an author who did not make the edit too.
    raise_unnamed: String,
    /// Takes out what a row that had the key before left.
    clear: String,
    /// Keeps the old row.
    insert: String,
    /// When the row's newest past version was replaced.
    newest: String,
    /// Lets go of the versions past the newest the history keeps.
    trim: Option<String>,
    forget: String,
}

impl Texts {
    fn of(keeping: &Keeping, layout: &Layout) -> Texts {
        let (table, history) = (quote_ident(&layout.table), quote_ident(&keeping.history));
        let (version, changed_at) = (quote_ident(&keeping.version), quote_ident(CHANGED_AT));
        let (row, next) = (layout.one_row(1), layout.key.len() + 1);
        let columns: Vec<String> = layout.columns.iter().map(|column| quote_ident(column)).collect();
        let marks: Vec<String> = (1..=columns.len() + 1).map(|at| format!("?{at}")).collect();
        let (columns, marks) = (columns.join(", "), marks.join(", "));
        let by = keeping.by.as_deref().map(quote_ident).unwrap_or_default();
        let past =
            |keep| format!("select {version} from {history} where {row} order by {version} desc limit 1 offset {keep}");
        Texts {
            raise: format!("update {table} set {version} = ?{next} where {row}"),
            raise_unnamed: format!("update {table} set {version} = ?{next}, {by} = null where {row}"),
            clear: format!("delete from {history} where {row} and {version} >= ?{next}"),
            insert: format!("insert into {history} ({columns}, {changed_at}) values ({marks})"),
            newest: format!("select {changed_at} from {history} where {row} order by {version} desc limit 1"),
            trim: keeping
                .keep
                .map(|keep| format!("delete from {history} where {row} and {version} <= ({})", past(keep))),
            forget: format!("delete from {history} where {row}"),
        }
    }
}

impl<'v> Versions<'v> {
    fn of(writer: &'v Writer<'v>, keeping: &'v Keeping, (layout, unsaid): (&'v Layout, bool)) -> Result<Versions<'v>> {
        let lacks = |column: &str| Error::invalid(format!("table {}: no column {column}", layout.table));
        let place = |column: &str| layout.place_of(column).ok_or_else(|| lacks(column));
        let by = keeping.by.as_deref().map(place).transpose()?;
        let may_be_null = match &keeping.by {
            Some(by) if unsaid => {
                query_cached(writer, (MAY_BE_NULL, "a table's author"), [&layout.table, by], |row| {
                    row.get::<_, bool>(0)
                })?
            }
            _ => Vec::new(),
        };
        let (version, unnames) = (place(&keeping.version)?, may_be_null.contains(&true));
        Ok(Versions { writer, keeping, layout, version, by, unsaid, unnames, texts: Texts::of(keeping, layout) })
    }

    /// Keeps the row as it was, `old`, now that it is `new`, unless it merges
    /// into the version before it.
    fn keep(&self, old: &Row, new: &Row) -> Result<()> {
        self.raise(old, new)?;
        let key = key_cells(self.layout, old);
        if !self.merges(&key, old, new)? {
            let from = old[self.version].clone().unwrap_or(Cell::Null);
            self.run(&self.texts.clear, key.iter().chain([&from]))?;
            let now = Cell::Integer(self.keeping.at(self.keeping.now));
            let cells = old.iter().map(|cell| cell.as_ref().unwrap_or(&Cell::Null));
            self.run(&self.texts.insert, cells.chain([&now]))?;
        }
        self.texts.trim.as_ref().map_or(Ok(()), |trim| self.run(trim, &key))
    }

    /// Takes the whole history of a row deleted for good.
    fn forget(&self, key: &[Cell]) -> Result<()> {
        self.run(&self.texts.forget, key)
    }

    /// Gives the row the next version where its write left it no higher one,
    /// as a statement by hand does, and takes out an author who did not make
    /// this edit: two versions of one number would be one.
    fn raise(&self, old: &Row, new: &Row) -> Result<()> {
        let raised = match (&old[self.version], &new[self.version]) {
            (Some(Cell::Integer(old)), Some(Cell::Integer(new))) if new > old => None,
            (Some(Cell::Integer(old)), _) => Some(Cell::Integer(old.saturating_add(1))),
            _ => None,
        };
        let unnames = self.unnames && self.by.is_some_and(|by| new[by] != Some(Cell::Null));
        if raised.is_none() && !unnames {
            return Ok(());
        }
        let key = key_cells(self.layout, new);
        let version = raised.or_else(|| new[self.version].clone()).unwrap_or(Cell::Null);
        let text = if unnames { &self.texts.raise_unnamed } else { &self.texts.raise };
        self.run(text, key.iter().chain([&version]))
    }

    /// Whether the edit adds no version of its own: the row's newest past
    /// version is younger than the merge, by the clock the store has now, and
    /// the same one made this edit.
    fn merges(&self, key: &[Cell], old: &Row, new: &Row) -> Result<bool> {
        let Some(merge) = self.keeping.merge else { return Ok(false) };
        if self.by.is_some_and(|by| self.unsaid || old[by] != new[by]) {
            return Ok(false);
        }
        let newest: Option<i64> = self
            .writer
            .prepare_cached(&self.texts.newest)
            .and_then(|mut select| select.query_row(rusqlite::params_from_iter(key), |row| row.get(0)).optional())
            .map_err(failed)?;
        let (now, from) = (self.keeping.now, self.keeping.now.saturating_sub(merge));
        Ok(newest.is_some_and(|at| at > self.keeping.at(from) && at <= self.keeping.at(now)))
    }

    fn run<'c>(&self, text: &str, values: impl IntoIterator<Item = &'c Cell>) -> Result<()> {
        let values: Vec<&dyn ToSql> = values.into_iter().map(|cell| cell as &dyn ToSql).collect();
        self.writer.own(text, &values).map(drop).map_err(failed)
    }
}

fn failed(error: rusqlite::Error) -> Error {
    sql_error("a table's history", error)
}

/// The columns of a table's primary key, by their place in it.
pub(crate) fn key_sql(table: &str) -> Sql {
    let text = "select name from pragma_table_info(?) where pk > 0 order by pk";
    Sql::piece(text.to_owned(), vec![Value::Text(table.to_owned())], false)
}

/// The condition that names one row, in `table` and in its history alike: its
/// primary key, `columns`, holding `values`.
pub(crate) fn row_of_key(table: &str, columns: &[String], values: Vec<Value>) -> Result<Sql> {
    if columns.is_empty() {
        return Err(Error::invalid(format!("table {table}: a history needs a primary key, and the table has none")));
    }
    if columns.len() != values.len() {
        let (named, given) = (columns.join(", "), values.len());
        return Err(Error::invalid(format!(
            "table {table}: its key is ({named}), and history was given {given} values"
        )));
    }
    let row: Vec<String> = columns.iter().map(|column| format!("{} = ?", quote_ident(column))).collect();
    Ok(Sql::piece(row.join(" and "), values, true))
}

/// The past versions of `row`, the newest first. A table's `rule` of who sees
/// its rows is asked twice, of the row as it is now and of each version as it
/// was: a page opened today shows nothing of what it said while it was
/// closed, and one closed today nothing at all.
///
/// ```text
/// select * from "pages_history" as "pages" where "id" = ? and (rule)
///   and exists (select 1 from "pages" where "id" = ? and (rule)) order by "version" desc
/// ```
pub(crate) fn past_sql((table, keeper, version): (&str, &Keeper, &str), row: Sql, rule: Option<&Sql>) -> Result<Sql> {
    let (history, version) = (quote_ident(keeper.table()), quote_ident(version));
    let Some(rule) = rule else {
        let (row, values, _) = row.into_parts();
        return Ok(Sql::piece(format!("select * from {history} where {row} order by {version} desc"), values, false));
    };
    let (seen, mut values) = conditions_text(&[row, rule.clone()])?;
    values.extend(values.clone());
    let (now, was) = (quote(table).map_err(Error::invalid)?, quote_ident(own_name(table)));
    let text = format!(
        "select * from {history} as {was} where {seen} and exists (select 1 from {now} where {seen}) order by {version} desc"
    );
    Ok(Sql::piece(text, values, false))
}

/// A row's key as the values of its columns: a number or a text alone, or a
/// tuple of them in the key's order, `&(7, "a")`.
pub(crate) fn key_of<K: Serialize + ?Sized>(key: &K) -> Result<Vec<Value>> {
    let refused = |why: String| Error::invalid(format!("a row's key: {why}"));
    match serde_json::to_value(key) {
        Ok(serde_json::Value::Array(parts)) => {
            parts.iter().map(|part| to_value(part).map_err(refused)).collect::<Result<_>>()
        }
        _ => Ok(vec![to_value(key).map_err(refused)?]),
    }
}

/// When a past version was replaced, as `changed_at` keeps it in `unit`.
pub(crate) fn changed_at(kept: &Value, unit: Unit) -> Result<SystemTime> {
    let Value::Integer(kept) = kept else {
        return Err(Error::invalid(format!("a history's {CHANGED_AT} that is no integer")));
    };
    Ok(from_unix_millis(match unit {
        Unit::Millis => *kept,
        Unit::Seconds => kept.saturating_mul(1000),
    }))
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
