//! A table's changes: a log of one key whose entries the table's own triggers
//! write, in the commit that changes a row, whichever statement or process
//! changes it.
//!
//! ```text
//! update orders set … where id = 7 ─ trigger ─► 1842, update, 7
//! ```

use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};

use super::calls::LogCall;
use super::readers::Of;
use super::rows::{self, Asked, KeyRow, RawEntry, RawPage, run};
use super::tail::Tail;
use crate::clock::millis;
use crate::sql::changes::RowOp;
use crate::sql::database::Database;
use crate::sql::live::RowKey;
use crate::sql::values::Value;
use crate::sql::waiting::Waiting;
use crate::sqlite::{Tx, sql_error};
use crate::touched::{self, ByKey, Notes};
use crate::{Error, ErrorKind, Result};

const REAL_NAME: &str = "select name from sqlite_schema where type = 'table' and name = ?1 collate nocase";
const FIND: &str = "select log.id, log.key_columns, log.keep, key.id, key.gone from _tinystore_logs log
    join _tinystore_log_keys key on key.log = log.id where log.of_table = ?1";
const ADD: &str = "insert into _tinystore_logs (of_table, key_columns, keep) values (?1, ?2, ?3) returning id";
const ADD_KEY: &str = "insert into _tinystore_log_keys (log, key) values (?1, '') returning id";
const SET: &str = "update _tinystore_logs set key_columns = ?2, keep = coalesce(?3, keep) where id = ?1";
const FORGET: &str = "update _tinystore_logs set of_table = null where id = ?1";

const INSERTED: i64 = 1;
const UPDATED: i64 = 2;
const DELETED: i64 = 3;
/// Added to what happened to a row whose key is several columns' values.
const OF_SEVERAL: i64 = 3;

fn failed(error: rusqlite::Error) -> Error {
    sql_error("a table's changes", error)
}

/// What the triggers of the log whose key's row is `key` are named after.
pub(super) fn follower(key: i64) -> String {
    format!("_tinystore_changes_{key}")
}

/// A table's log as its rows have it.
struct TableLog {
    id: i64,
    key_columns: String,
    keep: Option<i64>,
    row: KeyRow,
}

impl TableLog {
    fn find(connection: &Connection, table: &str) -> Result<Option<TableLog>> {
        let mut find = connection.prepare_cached(FIND).map_err(failed)?;
        find.query_row([table], |row| {
            Ok(TableLog {
                id: row.get(0)?,
                key_columns: row.get(1)?,
                keep: row.get(2)?,
                row: KeyRow::at(row.get(3)?, row.get(4)?),
            })
        })
        .optional()
        .map_err(failed)
    }
}

/// A table the program asked for, as the database holds it.
struct Followed {
    name: String,
    key: Vec<String>,
}

impl Followed {
    fn find(connection: &Connection, table: &str) -> Result<Followed> {
        let name: Option<String> = connection
            .prepare_cached(REAL_NAME)
            .and_then(|mut name| name.query_row([table], |row| row.get(0)).optional())
            .map_err(failed)?;
        let name = name.ok_or_else(|| Error::invalid(format!("the database has no table {table}")))?;
        let key = touched::columns_of(connection, &name)?.primary;
        if key.is_empty() {
            return Err(Error::invalid(format!("table {name} has no primary key, which its changes name a row by")));
        }
        Ok(Followed { name, key })
    }

    fn key_columns(&self) -> String {
        serde_json::Value::from(self.key.clone()).to_string()
    }
}

/// What the triggers of the log whose key's row is `log` write: the number
/// after the last it had, what happened, and the row's key. A row whose key
/// changed is a row gone and another in its place.
fn notes(log: i64, key: ByKey<'_>) -> Notes {
    // `quote` keeps a value of any kind apart from every other, a blob too, which JSON holds none of
    let read = |of: &str| key.read_as(of, |column| format!("quote({column})"));
    let (new, old) = (read("new."), read("old."));
    let note = |op: i64, of: &str, when: &str| {
        let op = if key.0.len() > 1 { op + OF_SEVERAL } else { op };
        format!(
            "insert into _tinystore_log_entries (key, seq, at, op, value) select {log}, 1 + max(gone, coalesce((select \
             max(seq) from _tinystore_log_entries where key = {log}), 0)), 0, {op}, {of} from _tinystore_log_keys \
             where id = {log}{when};"
        )
    };
    let (same, moved) = (format!(" and {new} is {old}"), format!(" and {new} is not {old}"));
    Notes {
        insert: note(INSERTED, &new, ""),
        update: [note(UPDATED, &new, &same), note(DELETED, &old, &moved), note(INSERTED, &new, &moved)].join(" "),
        delete: note(DELETED, &old, ""),
    }
}

/// Follows `table` from this commit on, if it was not followed, and keeps its
/// changes for `keep` where one is given. Triggers that were gone, as after a
/// migration rebuilt the table, missed what was written meanwhile: whoever
/// holds a place in the log is told to begin again.
pub(super) fn follow(tx: &Tx<'_>, table: &str, keep: Option<Duration>) -> Result<()> {
    let followed = Followed::find(tx, table)?;
    let (columns, keep) = (followed.key_columns(), keep.map(millis));
    let held = TableLog::find(tx, &followed.name)?;
    let key = match &held {
        Some(log) => {
            run(tx, SET, &[&log.id, &columns, &keep])?;
            log.row.id
        }
        None => {
            let id: i64 = tx
                .prepare_cached(ADD)
                .and_then(|mut add| add.query_row((&followed.name, &columns, keep), |row| row.get(0)))
                .map_err(failed)?;
            tx.prepare_cached(ADD_KEY).and_then(|mut add| add.query_row([id], |row| row.get(0))).map_err(failed)?
        }
    };
    let triggers = touched::triggers(&follower(key), &followed.name, notes(key, ByKey(&followed.key)));
    let missing = touched::follow(tx, &followed.name, triggers)?;
    let Some(log) = held.filter(|log| missing || log.key_columns != columns) else { return Ok(()) };
    let newest = log.row.newest(tx)?;
    tracing::warn!(target: "tinystore", "changes of {}: its triggers were missing, as a migration that rebuilds a \
        table leaves it: its readers begin again", followed.name);
    log.row.let_go(tx, newest + 1)
}

/// Takes the triggers off `table` and forgets its changes; says whether it
/// was followed.
pub(super) fn unfollow(tx: &Tx<'_>, table: &str) -> Result<bool> {
    let name: Option<String> = tx
        .prepare_cached("select of_table from _tinystore_logs where of_table = ?1 collate nocase")
        .and_then(|mut name| name.query_row([table], |row| row.get(0)).optional())
        .map_err(failed)?;
    let Some(log) = name.map_or(Ok(None), |name| TableLog::find(tx, &name))? else { return Ok(false) };
    touched::unfollow(tx, &follower(log.row.id))?;
    run(tx, FORGET, &[&log.id])?;
    Ok(true)
}

/// A page of the table's changes; none where its triggers are gone, so that
/// what its log holds may not be all of them.
fn page(connection: &Connection, table: &str, asked: Asked, db: &Database) -> Result<Option<RawPage>> {
    if !rows::is_kept(connection)? {
        return Ok(None);
    }
    let Some(log) = TableLog::find(connection, table)? else { return Ok(None) };
    if !touched::is_followed(connection, &follower(log.row.id))? {
        return Ok(None);
    }
    rows::page(connection, Some(log.row), asked, (db.memory(), db.file().is_copy())).map(Some)
}

/// What was written of a table's rows since a number, kept from the day it
/// was first opened: [`Database::changes`](Database::changes) opens it.
/// Clones read the same log.
#[derive(Clone)]
pub struct TableChanges {
    db: Database,
    table: String,
    /// Whether it may put back triggers it finds gone.
    opens: bool,
}

/// A change of one row: what happened to it, and its primary key.
#[derive(Clone, Debug, PartialEq)]
pub struct TableChange {
    /// Its number, 1, 2, 3 … of this table, in the order of the commits:
    /// give it as `after` to go on from here.
    pub seq: u64,
    pub op: RowOp,
    /// The row's primary key; read the row by it, as it is now.
    pub key: RowKey,
}

/// What [`TableChanges::tail`] gives.
#[derive(Clone, Debug, PartialEq)]
pub enum TableTailed {
    Change(TableChange),
    /// The changes after the number asked about are not all there any more:
    /// read the table again. Those after `seq` follow.
    Reset {
        seq: u64,
    },
}

/// A page of a table's changes, in their order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableChangePage {
    pub items: Vec<TableChange>,
    /// The next page's `after`; none once this holds the newest change.
    pub next: Option<u64>,
    /// The number of the newest change there was as the page was read.
    pub newest: u64,
    /// Changes after the number asked about are gone: read the table again.
    /// The page's are those after this one.
    pub reset: Option<u64>,
}

/// How a table's changes open; [`Database::changes`](Database::changes) makes
/// one.
#[derive(Debug)]
#[must_use = "a table's changes open with `open`"]
pub struct TableChangesBuilder {
    db: Database,
    table: String,
    keep: Option<Duration>,
}

impl TableChangesBuilder {
    /// How long a change is kept, for the log itself and every program that
    /// opens it: for ever until an open says, and one that says none changes
    /// nothing.
    pub fn keep(mut self, keep: Duration) -> Self {
        self.keep = Some(keep);
        self
    }

    /// Follows the table: the first time it puts three triggers on it, which
    /// stay there until [`Database::drop_changes`].
    pub fn open(self) -> Result<TableChanges> {
        let TableChangesBuilder { db, table, keep } = self;
        let call = LogCall::OpenChanges { table: table.clone(), keep };
        let fail = db.failed_log(&call);
        super::check_keep(keep).map_err(&fail)?;
        db.open_log(call, |connection| is_followed(connection, &table, keep))?;
        TableChanges::found(&db, &table, true)
    }
}

/// Whether an open of the table's changes has nothing left to write.
fn is_followed(connection: &Connection, table: &str, keep: Option<Duration>) -> Result<bool> {
    let followed = Followed::find(connection, table)?;
    let Some(log) = TableLog::find(connection, &followed.name)? else { return Ok(false) };
    Ok(log.key_columns == followed.key_columns()
        && keep.is_none_or(|keep| log.keep == Some(millis(keep)))
        && touched::is_followed(connection, &follower(log.row.id))?)
}

impl Database {
    /// What is written of `table`'s rows, kept: each row inserted, updated
    /// or deleted, in the order of the commits, by any statement, batch,
    /// trigger, cascade or process, from the first time this opens on.
    ///
    /// ```no_run
    /// # use std::time::Duration;
    /// # use tinystore::sql::TableTailed;
    /// # fn main() -> tinystore::Result<()> {
    /// # let db = tinystore::Store::open("data", Default::default())?.database("app").open()?;
    /// # let cursor = 0;
    /// let orders = db.changes("orders").keep(Duration::from_secs(7 * 86400)).open()?;
    /// for change in orders.tail(cursor)? {
    ///     match change? {
    ///         TableTailed::Change(change) => println!("{} {:?}", change.op.name(), change.key.get::<i64>()?),
    ///         TableTailed::Reset { seq } => println!("read the whole table, then go on after {seq}"),
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn changes(&self, table: &str) -> TableChangesBuilder {
        TableChangesBuilder { db: self.clone(), table: table.to_owned(), keep: None }
    }

    /// Takes the triggers of [`Database::changes`] off `table` and forgets
    /// its changes; says whether there were any.
    pub fn drop_changes(&self, table: &str) -> Result<bool> {
        self.write_log(LogCall::DropChanges { table: table.to_owned() }).map(|dropped| dropped > 0)
    }
}

impl TableChanges {
    /// The changes of `table` as the file keeps them; one that `opens` them
    /// puts back triggers it finds gone, which a connection that only reads
    /// may not.
    pub(crate) fn found(db: &Database, table: &str, opens: bool) -> Result<TableChanges> {
        let found = db.file().read(|connection| Followed::find(connection, table));
        let found = found.map_err(|error| error.within(format!("changes of {table}")).within(db.shown()))?;
        Ok(TableChanges { db: db.clone(), table: found.name, opens })
    }

    pub fn table(&self) -> &str {
        &self.table
    }

    /// A page of the changes after the number `after`, 0 for the first kept,
    /// `limit` at most and never more than 1000. It does not wait: the
    /// newest page's last number is where [`tail`](TableChanges::tail) goes on.
    pub fn list(&self, limit: usize, after: u64) -> Result<TableChangePage> {
        let page = self.raw_page(Asked { after, limit })?;
        let (next, newest, reset) = (page.next(), page.newest, page.reset.as_ref().map(|reset| reset.seq));
        let changes = page.entries.into_iter().map(change_of).collect::<Result<_>>().map_err(self.failed())?;
        Ok(TableChangePage { items: changes, next, newest, reset })
    }

    /// The changes after the number `after`, 0 for the first kept, and then
    /// each as its commit makes it, without end: the loop waits for the next
    /// until the store closes. A [`TableTailed::Reset`] comes first where the
    /// changes after `after` are not all there any more.
    pub fn tail(&self, after: u64) -> Result<TableTail> {
        Ok(TableTail { waiting: Waiting::on(self.reader(after)?), ready: Vec::new().into_iter() })
    }

    pub(crate) fn reader(&self, after: u64) -> Result<Tail> {
        let log = self.clone();
        let read = Box::new(move |asked| log.raw_page(asked));
        Tail::open(&self.db, Of::Table(self.table.to_ascii_lowercase()), after, read).map_err(self.failed())
    }

    /// A page as its rows hold it. Triggers that are gone are put back first,
    /// and the page then says to begin again.
    pub(crate) fn raw_page(&self, asked: Asked) -> Result<RawPage> {
        let read = || self.db.file().read(|connection| page(connection, &self.table, asked, &self.db));
        if let Some(page) = read().map_err(self.failed())? {
            return Ok(page);
        }
        if !self.opens {
            let why = "its triggers are not on the table: the program that follows it puts them there as it opens it";
            return Err(self.failed()(Error::new(ErrorKind::Unavailable, why)));
        }
        self.db.open_log(LogCall::OpenChanges { table: self.table.clone(), keep: None }, |_| Ok(false))?;
        let gone = || Error::new(ErrorKind::Unavailable, "its triggers were taken off as it was read");
        read().and_then(|page| page.ok_or_else(gone)).map_err(self.failed())
    }

    fn failed(&self) -> impl Fn(Error) -> Error + use<> {
        let (table, database) = (self.table.clone(), self.db.shown());
        move |error| error.within(format!("changes of {table}")).within(&database)
    }
}

pub(crate) fn change_of(entry: RawEntry) -> Result<TableChange> {
    let noted = entry.op.unwrap_or_default();
    let several = noted > OF_SEVERAL;
    let op = match if several { noted - OF_SEVERAL } else { noted } {
        INSERTED => RowOp::Insert,
        UPDATED => RowOp::Update,
        DELETED => RowOp::Delete,
        _ => return Err(Error::corrupt(format!("change {} of no kind known", entry.seq))),
    };
    let key = if several { key_of_several(&entry.value) } else { Some(RowKey(vec![entry.value])) };
    let key = key.ok_or_else(|| Error::corrupt(format!("change {}: its key does not read", entry.seq)))?;
    Ok(TableChange { seq: entry.seq, op, key })
}

/// A key of several columns from its note, a JSON array of each column's
/// value as SQL writes it: `["1","'NW'"]`.
fn key_of_several(noted: &Value) -> Option<RowKey> {
    let Value::Text(text) = noted else { return None };
    let each: Vec<String> = serde_json::from_str(text).ok()?;
    each.iter().map(|literal| value_of(literal)).collect::<Option<_>>().map(RowKey)
}

/// A value as SQLite's `quote` writes it.
fn value_of(literal: &str) -> Option<Value> {
    if literal == "NULL" {
        return Some(Value::Null);
    }
    if let Some(text) = literal.strip_prefix('\'') {
        return Some(Value::Text(text.strip_suffix('\'')?.replace("''", "'")));
    }
    if let Some(hex) = literal.strip_prefix("X'") {
        let hex = hex.strip_suffix('\'')?;
        let byte = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
        return (0..hex.len()).step_by(2).map(byte).collect::<Option<_>>().map(Value::Blob);
    }
    literal.parse().map(Value::Integer).or_else(|_| literal.parse().map(Value::Real)).ok()
}

/// A table's changes as commits make them, from
/// [`TableChanges::tail`]. Walked as an iterator, each step waits for the
/// next change, as long as it takes, and the walk ends when the store closes.
pub struct TableTail {
    waiting: Waiting<Tail>,
    ready: std::vec::IntoIter<TableTailed>,
}

/// What a page gives a tail's reader: its reset first.
pub(crate) fn tailed_of(page: RawPage) -> Result<Vec<TableTailed>> {
    let reset = page.reset.into_iter().map(|reset| Ok(TableTailed::Reset { seq: reset.seq }));
    reset.chain(page.entries.into_iter().map(|entry| change_of(entry).map(TableTailed::Change))).collect()
}

impl TableTail {
    /// The next change, waiting up to `wait` for it: none when none came in
    /// that time, and `Closed` once the store has closed.
    pub fn next_within(&mut self, wait: Duration) -> Result<Option<TableTailed>> {
        if let Some(ready) = self.ready.next() {
            return Ok(Some(ready));
        }
        let Some(page) = self.waiting.next_within(wait)? else { return Ok(None) };
        self.ready = tailed_of(page)?.into_iter();
        Ok(self.ready.next())
    }
}

impl Iterator for TableTail {
    type Item = Result<TableTailed>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(ready) = self.ready.next() {
            return Some(Ok(ready));
        }
        match self.waiting.next()?.and_then(tailed_of) {
            Ok(ready) => self.ready = ready.into_iter(),
            Err(error) => return Some(Err(error)),
        }
        self.ready.next().map(Ok)
    }
}

impl std::fmt::Debug for TableChanges {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TableChanges({}, {})", self.db.shown(), self.table)
    }
}

impl std::fmt::Debug for TableTail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TableTail")
    }
}
