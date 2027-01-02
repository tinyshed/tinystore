//! The changes of a live query's answer, one after another, each computed
//! once the one before it was taken.

use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::de::DeserializeOwned;

use super::followed::Followed;
use super::outline::{Difference, Outline};
use super::tag::Tagged;
use crate::sql::database::Database;
use crate::sql::history::key_sql;
use crate::sql::rows::{Nested, Rows};
use crate::sql::statement::Sql;
use crate::sql::values::Value;
use crate::sql::waiting::{Source, Waiting, Waker};
use crate::{Error, Result, reasons};

/// What changed of a live query's answer since the change before it, each
/// row found by its key. `tag` is the answer's with this change in it: give
/// it as `since` to go on from here.
#[derive(Clone, Debug, PartialEq)]
pub struct Change<T> {
    /// The rows whose keys the answer did not have; every row after a reset.
    pub added: Vec<T>,
    /// The rows of the same key that are not as they were, each as it is now.
    pub changed: Vec<T>,
    /// The keys of the rows the answer no longer has.
    pub gone: Vec<RowKey>,
    /// Forget what you held: `added` is the whole answer. So comes the first
    /// change, unless it goes on from the answer as it stands, and one that
    /// keys cannot tell: rows that only changed places, or other columns.
    pub reset: bool,
    pub tag: String,
}

/// The key of a row that is gone: the value of its column, or the values of
/// its columns in the order the key names them.
#[derive(Clone, Debug, PartialEq)]
pub struct RowKey(pub(crate) Vec<Value>);

impl RowKey {
    /// The key as the program's type: a value for a key of one column, a
    /// tuple for a key of several.
    pub fn get<K: DeserializeOwned>(&self) -> Result<K> {
        let columns = (1..=self.0.len()).map(|at| format!("key {at}")).collect();
        let key = Rows::of(columns, self.0.clone()).decode()?.into_iter().next();
        key.ok_or_else(|| Error::internal("a row's key of no column"))
    }
}

/// A change by its rows' places in the answer it came from, which holds them
/// within the store's memory.
pub(crate) struct Moved {
    pub(crate) answer: Arc<Tagged>,
    /// The columns whose values `gone` holds.
    #[cfg_attr(not(feature = "wire"), expect(dead_code, reason = "a client is told them"))]
    pub(crate) key: Vec<String>,
    pub(crate) added: Vec<usize>,
    pub(crate) changed: Vec<usize>,
    pub(crate) gone: Vec<Vec<Value>>,
    pub(crate) reset: bool,
}

impl Moved {
    fn whole(answer: Arc<Tagged>, key: Vec<String>) -> Moved {
        let added = (0..answer.digests.len()).collect();
        Moved { answer, key, added, changed: Vec::new(), gone: Vec::new(), reset: true }
    }

    fn by(answer: Arc<Tagged>, key: Vec<String>, difference: Difference) -> Moved {
        let Difference { added, changed, gone } = difference;
        Moved { answer, key, added, changed, gone, reset: false }
    }

    pub(crate) fn decode<T: DeserializeOwned>(self, nested: &[Nested]) -> Result<Change<T>> {
        let Moved { answer, added, changed, gone, reset, .. } = self;
        let rows = |places: Vec<usize>| {
            let values = places.into_iter().flat_map(|at| answer.row(at).iter().cloned()).collect();
            Rows::of(Arc::clone(&answer.columns), values).nesting(nested.to_vec()).decode()
        };
        let (added, changed) = (rows(added)?, rows(changed)?);
        Ok(Change { added, changed, gone: gone.into_iter().map(RowKey).collect(), reset, tag: answer.tag.clone() })
    }
}

/// What names one row of a live query's answer.
#[derive(Clone, Debug)]
pub(crate) enum RowsKey {
    Columns(Vec<String>),
    /// The primary key of this table, read as the first answer is taken.
    PrimaryOf(String),
}

impl RowsKey {
    fn columns(&self, db: &Database) -> Result<Vec<String>> {
        let table = match self {
            RowsKey::Columns(columns) => return Ok(columns.clone()),
            RowsKey::PrimaryOf(table) => table,
        };
        let columns: Vec<String> = db.all(key_sql(table))?;
        if columns.is_empty() {
            return Err(reasons::SQL_NO_ROW_KEY.error(format!("table {table} has no primary key: {NO_KEY}")));
        }
        Ok(columns)
    }
}

/// A subscription to a live query's changes, for whoever waits on a thread,
/// in a future or over a connection: [`take`](Subscription::take) waits for
/// nothing.
pub(crate) struct Subscription {
    pub(super) followed: Arc<Followed>,
    number: u64,
    key: RowsKey,
    /// The tag of the answer its reader holds already.
    since: Option<String>,
    last: Option<Outline>,
    /// The last run it took the answer of.
    seen: u64,
    db: Database,
}

impl Subscription {
    pub(crate) fn open(db: &Database, statement: &Sql, key: RowsKey, since: Option<String>) -> Result<Subscription> {
        static NUMBERS: AtomicU64 = AtomicU64::new(1);
        if matches!(&key, RowsKey::Columns(columns) if columns.is_empty()) {
            return Err(reasons::SQL_NO_ROW_KEY.error(NO_KEY));
        }
        let followed = db.base().live.follow(db, statement)?;
        let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
        Ok(Subscription { followed, number, key, since, last: None, seen: 0, db: db.clone() })
    }

    fn moved_to(&mut self, answer: Arc<Tagged>) -> Result<Option<Moved>> {
        if self.last.as_ref().is_some_and(|last| last.tag == answer.tag) {
            return Ok(None);
        }
        let key = match &self.last {
            Some(last) => last.key.clone(),
            None => self.key.columns(&self.db)?,
        };
        let next = Outline::of(&answer, key, self.db.memory())?;
        let moved = match (&self.last, self.since.take()) {
            (None, Some(since)) if since == answer.tag => None,
            (None, _) => Some(Moved::whole(answer, next.key.clone())),
            (Some(last), _) => Some(match last.to(&next) {
                Some(difference) => Moved::by(answer, next.key.clone(), difference),
                None => Moved::whole(answer, next.key.clone()),
            }),
        };
        self.last = Some(next);
        Ok(moved)
    }
}

impl Source for Subscription {
    type Item = Moved;

    fn take(&mut self, waker: &Waker) -> Option<Result<Moved>> {
        loop {
            let (answer, run) = match self.followed.after(self.number, self.seen, waker)? {
                Ok(taken) => taken,
                Err(error) => return Some(Err(error)),
            };
            self.seen = run;
            match self.moved_to(answer) {
                Ok(None) => {}
                Ok(Some(moved)) => return Some(Ok(moved)),
                Err(error) => return Some(Err(error.within(self.db.shown()))),
            }
        }
    }
}

const NO_KEY: &str = "a live query's changes tell its rows apart by a key, and it was given none";

impl Drop for Subscription {
    fn drop(&mut self) {
        self.followed.leave(self.number);
    }
}

/// How a live query's changes open; [`Live::changes`](super::Live::changes)
/// makes one.
#[derive(Debug)]
#[must_use = "changes open with `open`"]
pub struct ChangesBuilder<T> {
    pub(super) db: Database,
    pub(super) statement: Sql,
    pub(super) nested: Arc<[Nested]>,
    pub(super) key: RowsKey,
    pub(super) since: Option<String>,
    pub(super) row: PhantomData<fn() -> T>,
}

impl<T> ChangesBuilder<T> {
    /// The column whose value names one row of the answer, or the columns
    /// that do together, `["space", "n"]`: a table's live query knows its
    /// primary key.
    pub fn key<I: IntoIterator<Item = S>, S: Into<String>>(mut self, columns: I) -> Self {
        self.key = RowsKey::Columns(columns.into_iter().map(Into::into).collect());
        self
    }

    /// The tag of the answer you hold already, from a read or the last
    /// change: nothing comes first while that is the answer still, and the
    /// whole of it with `reset` when it is not.
    pub fn since(mut self, tag: &str) -> Self {
        self.since = Some(tag.to_owned());
        self
    }

    pub(crate) fn subscribe(self) -> Result<(Subscription, Arc<[Nested]>)> {
        let subscription = Subscription::open(&self.db, &self.statement, self.key, self.since);
        subscription.map(|open| (open, self.nested)).map_err(self.db.failed_by(&self.statement))
    }

    /// Opens the changes; the first run of the query follows once the first
    /// is asked for.
    pub fn open(self) -> Result<Changes<T>> {
        let (subscription, nested) = self.subscribe()?;
        Ok(Changes { waiting: Waiting::on(subscription), nested, row: PhantomData })
    }
}

/// The changes of a live query's answer as commits make them. Walked as an
/// iterator, each step waits for the next change, as long as it takes, and
/// the walk ends when the store closes.
pub struct Changes<T> {
    pub(super) waiting: Waiting<Subscription>,
    nested: Arc<[Nested]>,
    row: PhantomData<fn() -> T>,
}

impl<T: DeserializeOwned> Changes<T> {
    /// The next change, waiting up to `wait` for it: none when the answer
    /// did not change in that time, and `Closed` once the store has closed.
    pub fn next_within(&mut self, wait: Duration) -> Result<Option<Change<T>>> {
        self.waiting.next_within(wait)?.map(|moved| moved.decode(&self.nested)).transpose()
    }
}

impl<T: DeserializeOwned> Iterator for Changes<T> {
    type Item = Result<Change<T>>;

    fn next(&mut self) -> Option<Self::Item> {
        Some(self.waiting.next()?.and_then(|moved| moved.decode(&self.nested)))
    }
}

impl<T> std::fmt::Debug for Changes<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Changes").finish_non_exhaustive()
    }
}
