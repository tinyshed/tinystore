//! A table's history: each row as it was before a handle's edit changed it,
//! kept in a table of the program's own beside it.
//!
//! The edit's own statement cannot say which rows it changed, nor how an
//! upsert found them, so SQLite says it: for the length of the statement, in
//! its savepoint, the writer has a trigger that copies each old row. It is a
//! temporary one, gone before the write returns: one left in the file would
//! keep the edits of every other program too, and stop a migration that
//! drops a column.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rusqlite::Connection;
use serde::Serialize;

use super::mark::Unit;
use super::statement::Sql;
use super::values::{Value, to_value};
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
/// The trigger of the write under way.
const TRIGGER: &str = "\"__tinystore_history\"";

/// Runs `work`, which runs `statement`, with what the statement keeps of the
/// rows it changes. Called in a savepoint, so a write that fails keeps
/// nothing, and one whose rows cannot be kept writes nothing.
pub(crate) fn kept<T>(connection: &Connection, statement: &Sql, work: impl FnOnce() -> Result<T>) -> Result<T> {
    let Some(keeping) = statement.keeping() else {
        return work();
    };
    let trigger = keeping.trigger(connection, statement.text())?;
    let run = |sql: &str| connection.execute_batch(sql).map_err(|error| sql_error("a table's history", error));
    run(&trigger)?;
    let done = work();
    // a statement that rolled the whole transaction back took the trigger with it
    let dropped = if connection.is_autocommit() { Ok(()) } else { run(&format!("drop trigger if exists {TRIGGER}")) };
    done.and_then(|done| dropped.map(|()| done))
}

const COLUMNS: &str = "select name, pk from pragma_table_info(?1) order by cid";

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
    /// The trigger that keeps what `text`, a statement a table's handle
    /// wrote, changes: a delete for good takes the row's history with it, and
    /// any other write keeps each row it updates.
    fn trigger(&self, connection: &Connection, text: &str) -> Result<String> {
        let (columns, key) = columns_of(connection, &self.table)?;
        let (held, held_key) = columns_of(connection, &self.history)?;
        self.check((&columns, &key), (&held, &held_key))?;
        Ok(if text.starts_with("delete ") { self.on_delete(&key) } else { self.on_update(&columns, &key) })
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

    /// ```text
    /// create temp trigger … after update on main."tasks" when new."version" is not old."version" begin
    ///   delete from "tasks_history" where "id" = old."id" and "version" >= old."version";
    ///   insert into "tasks_history" ("id", "title", "version", "changed_at")
    ///     select old."id", old."title", old."version", 1795790506171;
    ///   delete from "tasks_history" where "id" = old."id" and "version" <= (
    ///     select "version" from "tasks_history" where "id" = old."id" order by "version" desc limit 1 offset 50);
    /// end
    /// ```
    ///
    /// Every edit of a handle raises the version, and only it does: a trigger
    /// of the program's own that updates the row again adds nothing. Its
    /// first statement clears what a row that had the key before left,
    /// whose versions the new row counts through again. A trigger binds no
    /// value, so the numbers in it are written out; they are the store's own.
    fn on_update(&self, columns: &[String], key: &[String]) -> String {
        let (table, history, version) =
            (quote_ident(&self.table), quote_ident(&self.history), quote_ident(&self.version));
        let quoted: Vec<String> = columns.iter().map(|column| quote_ident(column)).collect();
        let old: Vec<String> = quoted.iter().map(|column| format!("old.{column}")).collect();
        let row = of_the_row(key);
        let (now, changed_at) = (self.at(self.now), quote_ident(CHANGED_AT));
        let unless = self.merged(&row, &history, &version);
        let trimmed = self.keep.map_or_else(String::new, |keep| {
            format!(
                "delete from {history} where {row} and {version} <= (select {version} from {history} \
                 where {row} order by {version} desc limit 1 offset {keep}); "
            )
        });
        format!(
            "create temp trigger {TRIGGER} after update on main.{table} when new.{version} is not old.{version} begin \
             delete from {history} where {row} and {version} >= old.{version}; \
             insert into {history} ({}, {changed_at}) select {}, {now}{unless}; {trimmed}end",
            quoted.join(", "),
            old.join(", "),
        )
    }

    /// The condition under which an edit adds no version of its own: the
    /// row's newest past version is younger than the merge, by the clock the
    /// store has now, and the same one made the edit.
    fn merged(&self, row: &str, history: &str, version: &str) -> String {
        let Some(merge) = self.merge else { return String::new() };
        let same = self.by.as_deref().map_or_else(String::new, |by| {
            let by = quote_ident(by);
            format!("new.{by} is old.{by} and ")
        });
        let (changed_at, now, from) =
            (quote_ident(CHANGED_AT), self.at(self.now), self.at(self.now.saturating_sub(merge)));
        format!(
            " where not ({same}exists (select 1 from {history} where {row} \
             and {version} = (select max({version}) from {history} where {row}) \
             and {changed_at} > {from} and {changed_at} <= {now}))"
        )
    }

    fn on_delete(&self, key: &[String]) -> String {
        let (table, history) = (quote_ident(&self.table), quote_ident(&self.history));
        format!(
            "create temp trigger {TRIGGER} after delete on main.{table} begin \
             delete from {history} where {}; end",
            of_the_row(key)
        )
    }

    fn at(&self, time: i64) -> i64 {
        self.unit.of(from_unix_millis(time))
    }
}

/// `"course_id" = old."course_id" and "id" = old."id"`
fn of_the_row(key: &[String]) -> String {
    let same = |column: &String| format!("{0} = old.{0}", quote_ident(column));
    key.iter().map(same).collect::<Vec<_>>().join(" and ")
}

/// The columns of a table's primary key, by their place in it.
pub(crate) fn key_sql(table: &str) -> Sql {
    let text = "select name from pragma_table_info(?) where pk > 0 order by pk";
    Sql::piece(text.to_owned(), vec![Value::Text(table.to_owned())], false)
}

/// The past versions of the row whose primary key, `columns`, holds
/// `values`, the newest first.
pub(crate) fn past_sql(
    (table, keeper, version): (&str, &Keeper, &str),
    columns: &[String],
    values: Vec<Value>,
) -> Result<Sql> {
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
    let (history, version) = (quote_ident(keeper.table()), quote_ident(version));
    Ok(Sql::piece(
        format!("select * from {history} where {} order by {version} desc", row.join(" and ")),
        values,
        false,
    ))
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
