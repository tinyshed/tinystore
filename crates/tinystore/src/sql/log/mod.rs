//! Logs kept in a database's file: entries appended under a key, numbered
//! 1, 2, 3 … within it, read from any number and on as they come, and folded
//! into a state once there are many. A table's changes are such a log, which
//! its own triggers write.
//!
//! ```text
//! append(7, edit) ─► 1 2 3 … 41 42          a number a key, and never a hole
//! tail(7, 40)     ─► 41, 42, then live      the rows, then each commit
//! compact(7, f)   ─► a state of 1 to 42     a reader at 40 is given the state first
//! ```

mod calls;
mod readers;
mod rows;
mod table;
mod tail;
mod upkeep;

use std::marker::PhantomData;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::Serialize;
use serde::de::DeserializeOwned;

use self::readers::Of;
use self::rows::Opened;
use super::database::Database;
use super::rows::Rows;
use super::values::{Value, to_value};
use super::waiting::Waiting;
use crate::clock::from_unix_millis;
use crate::limits::LOG_ENTRY_BYTES;
use crate::transaction::sealed::Sealed;
use crate::{Error, Key, Result, Transaction, TxHandle};

pub(crate) use calls::LogCall;
pub(crate) use readers::Readers;
pub(crate) use rows::{Asked, Compacting, PAGE_ENTRIES, RawEntry, RawPage, RawReset};
#[cfg(feature = "wire")]
pub(crate) use table::change_of;
#[cfg(feature = "async")]
pub(crate) use table::tailed_of;
pub use table::{TableChange, TableChangePage, TableChanges, TableChangesBuilder, TableTail, TableTailed};
pub(crate) use tail::Tail as Tailing;

/// An append-only log of values by key, from [`Database::log`]: clones are
/// the same log.
pub struct Log<V> {
    db: Database,
    name: Arc<str>,
    value: PhantomData<fn() -> V>,
}

/// An entry of a log.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry<V> {
    /// Its number among the entries of its key, 1, 2, 3 …, with never a hole.
    pub seq: u64,
    pub value: V,
    /// When it was appended, by the store's clock.
    pub at: SystemTime,
}

/// What stands for entries a log has no more, up to `seq`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reset<V> {
    /// The entries after this number follow.
    pub seq: u64,
    /// What [`Log::compact`] made of the entries up to `seq`; none where
    /// `keep` dropped them, [`Log::delete`] deleted them, or none were ever
    /// there.
    pub state: Option<V>,
}

/// What [`Log::tail`] gives.
#[derive(Clone, Debug, PartialEq)]
pub enum Tailed<V> {
    Entry(Entry<V>),
    /// Forget what you held of the key: the entries after the number asked
    /// about are not all there any more, and this stands for those up to its
    /// `seq`.
    Reset(Reset<V>),
}

/// A page of a key's entries, in their order.
#[derive(Clone, Debug, PartialEq)]
pub struct LogPage<V> {
    pub items: Vec<Entry<V>>,
    /// The next page's `after`; none once this holds the newest entry.
    pub next: Option<u64>,
    /// The number of the key's newest entry as the page was read; 0 before
    /// the first.
    pub newest: u64,
    /// Comes first, where the entries after the number asked about are not
    /// all there any more: what stands for them.
    pub reset: Option<Reset<V>>,
}

/// How a log opens; [`Database::log`] makes one.
#[must_use = "a log opens with `open`"]
pub struct LogBuilder<V> {
    db: Database,
    name: String,
    keep: Option<Duration>,
    value: PhantomData<fn() -> V>,
}

impl Database {
    /// A log of values by key, kept in this database's file: entries are
    /// appended and never changed, each key numbers its own from 1, and a
    /// reader follows one from any number on. The steps of an answer, a chat,
    /// an order's history, a document's edits.
    ///
    /// ```no_run
    /// # #[derive(serde::Serialize, serde::Deserialize)] struct Edit { by: i64 }
    /// # use tinystore::sql::Tailed;
    /// # fn main() -> tinystore::Result<()> {
    /// # let db = tinystore::Store::open("data", Default::default())?.database("app").open()?;
    /// # let page = 7;
    /// let edits = db.log::<Edit>("edits").open()?;
    /// let seq = edits.append(page, &Edit { by: 42 })?; // 1, 2, 3 … of this page
    /// for each in edits.tail(page, seq)? {
    ///     match each? {
    ///         Tailed::Entry(edit) => println!("{} by {}", edit.seq, edit.value.by),
    ///         Tailed::Reset(reset) => println!("begin again after {}", reset.seq),
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// A value is kept as JSON, and one that is bytes to serde as it is.
    pub fn log<V>(&self, name: &str) -> LogBuilder<V> {
        LogBuilder { db: self.clone(), name: name.to_owned(), keep: None, value: PhantomData }
    }

    /// Drops the log `name` with every entry of it, whose rows upkeep takes
    /// out; says whether there was one.
    pub fn drop_log(&self, name: &str) -> Result<bool> {
        self.write_log(LogCall::Drop { log: name.to_owned() }).map(|dropped| dropped > 0)
    }

    /// The log `name` as the file keeps it, for a connection that may only
    /// read: one the file does not hold is refused rather than made.
    #[cfg(feature = "wire")]
    pub(crate) fn log_as_it_is(&self, name: &str) -> Result<()> {
        let held = self.held_log(name).and_then(|held| held.ok_or_else(|| Error::invalid(NOT_HELD)));
        held.map(drop).map_err(|error| error.within(format!("log {name}")).within(self.shown()))
    }

    /// A page of a log's entries as its rows hold them.
    pub(crate) fn log_page(&self, name: &str, key: &str, asked: Asked) -> Result<RawPage> {
        let page = self.file().read(|connection| {
            if !rows::is_kept(connection)? {
                return Err(Error::not_found("no such log: open it first"));
            }
            let log = Opened::find(connection, name)?;
            let row = rows::KeyRow::find(connection, log.id, key)?;
            rows::page(connection, row, asked, (self.memory(), self.file().is_copy()))
        });
        page.map_err(|error| error.within(calls::key_of(name, key)).within(self.shown()))
    }

    /// A reader of a key's entries after a number, and of those to come.
    pub(crate) fn log_reader(&self, name: &str, key: &str, after: u64) -> Result<Tailing> {
        let (db, log, text) = (self.clone(), name.to_owned(), key.to_owned());
        let of = Of::Key { log: log.clone(), key: text.clone() };
        Tailing::open(self, of, after, Box::new(move |asked| db.log_page(&log, &text, asked)))
            .map_err(|error| error.within(calls::key_of(name, key)).within(self.shown()))
    }
}

/// A log a database's file keeps, as `tinystore schema` names it: its own
/// name, or the table whose changes it lists. It promises a program nothing.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptLog {
    pub name: String,
    pub of_table: bool,
    pub keep: Option<Duration>,
}

impl Database {
    #[doc(hidden)]
    pub fn logs(&self) -> Result<Vec<KeptLog>> {
        self.file()
            .read(|connection| if rows::is_kept(connection)? { rows::kept_logs(connection) } else { Ok(Vec::new()) })
    }
}

#[cfg(feature = "wire")]
const NOT_HELD: &str = "no such log, and a connection that only reads makes none";

/// Refuses a time to keep entries for that keeps none.
pub(crate) fn check_keep(keep: Option<Duration>) -> Result<()> {
    if keep.is_some_and(|keep| keep.as_millis() == 0) {
        return Err(Error::invalid("a log keeps its entries for more than no time"));
    }
    Ok(())
}

impl<V> LogBuilder<V> {
    /// How long an entry is kept after it was appended, for the log itself
    /// and every program that opens it: for ever until an open says, and one
    /// that says none changes nothing. A log that drops its entries by their
    /// age compacts none.
    pub fn keep(mut self, keep: Duration) -> Self {
        self.keep = Some(keep);
        self
    }

    /// Opens the log, made the first time.
    pub fn open(self) -> Result<Log<V>> {
        let LogBuilder { db, name, keep, .. } = self;
        let call = LogCall::Open { log: name.clone(), keep };
        crate::text::check_name("a log's", &name).and_then(|()| check_keep(keep)).map_err(db.failed_log(&call))?;
        db.open_log(call, |connection| Ok(Opened::held(connection, &name)?.is_some_and(|log| log.keeps(keep))))?;
        Ok(Log { db, name: name.into(), value: PhantomData })
    }
}

impl<V> Log<V> {
    pub fn name(&self) -> &str {
        &self.name
    }

    #[cfg(feature = "async")]
    pub(crate) fn database(&self) -> &Database {
        &self.db
    }

    fn failed(&self, key: &str) -> impl Fn(Error) -> Error + Clone + Send + 'static + use<V> {
        let (what, database) = (calls::key_of(&self.name, key), self.db.shown());
        move |error| error.within(&what).within(&database)
    }
}

impl<V> Log<V> {
    /// Deletes every entry of `key` and its state in one commit, and says
    /// whether it had any: for a page that is deleted, or a person who asks.
    /// A reader of the key, one that holds its newest entry too, is given a
    /// [`Tailed::Reset`] without a state, whose number the delete took, and
    /// what is appended after it goes on from there. The key's name and that
    /// number stay, so that no number is given twice.
    pub fn delete(&self, key: impl Key) -> Result<bool> {
        self.db.write_log(self.deleting(&key)).map(|deleted| deleted > 0)
    }

    pub(crate) fn deleting(&self, key: &impl Key) -> LogCall {
        LogCall::Delete { log: self.name.to_string(), key: key.text().into_owned() }
    }
}

impl<V: Serialize> Log<V> {
    /// Appends `value` under `key` and gives its number, the next after the
    /// key's newest. Appends from many callers share a commit.
    pub fn append(&self, key: impl Key, value: &V) -> Result<u64> {
        self.db.write_log(self.appending(&key, value, None)?)
    }

    /// Appends only while the key's newest entry is the one numbered `seq`, 0
    /// for none yet: a `Conflict` when somebody was first.
    pub fn append_if_seq(&self, key: impl Key, value: &V, seq: u64) -> Result<u64> {
        self.db.write_log(self.appending(&key, value, Some(seq))?)
    }

    pub(crate) fn appending(&self, key: &impl Key, value: &V, if_seq: Option<u64>) -> Result<LogCall> {
        let key = key.text();
        let value = encoded(value).and_then(check_entry).map_err(self.failed(&key))?;
        Ok(LogCall::Append { log: self.name.to_string(), key: key.into_owned(), value, if_seq })
    }
}

impl<V: DeserializeOwned> Log<V> {
    /// A page of the entries after the number `after`, 0 for the first,
    /// `limit` at most and never more than 1000 or, past the first, a
    /// megabyte. It does not wait for more: the last entry's number is where
    /// [`tail`](Log::tail) goes on.
    pub fn list(&self, key: impl Key, limit: usize, after: u64) -> Result<LogPage<V>> {
        let key = key.text();
        let page = self.db.log_page(&self.name, &key, Asked { after, limit })?;
        page_of(page).map_err(self.failed(&key))
    }

    /// The entries after the number `after`, 0 for the first, and then each
    /// as its commit makes it, without end: no gap between the two, and none
    /// twice. The loop waits for the next until the store closes. A
    /// [`Tailed::Reset`] comes first where the entries after `after` were
    /// compacted or dropped. A reader slower than the writers holds its place
    /// and reads on from it, a page at a time.
    pub fn tail(&self, key: impl Key, after: u64) -> Result<Tail<V>> {
        let reader = self.db.log_reader(&self.name, &key.text(), after)?;
        Ok(Tail { waiting: Waiting::on(reader), ready: Vec::new().into_iter() })
    }

    /// Puts what `work` makes of a key's entries in their place: it is given
    /// the state made the last time, if there is one, and the entries after
    /// it, and gives the state with them in it. A long log comes in several
    /// runs of `work`, each given the state the one before made.
    ///
    /// The state is written and the entries let go in one commit, or neither.
    /// `work` holds nothing up: what is appended while it runs stays, and when
    /// somebody else compacted the key meanwhile this fails `Conflict` and
    /// writes nothing. Gives the state as it stands; a key without entries
    /// runs nothing.
    pub fn compact<E: From<Error>>(
        &self,
        key: impl Key,
        mut work: impl FnMut(Option<V>, Vec<Entry<V>>) -> Result<V, E>,
    ) -> Result<Reset<V>, E>
    where
        V: Serialize,
    {
        let mut folding = self.folding(&key)?;
        while let Some((state, entries)) = folding.next()? {
            folding.made(work(state, entries)?);
        }
        match folding.finished()? {
            Folded::Nothing(stands) => Ok(stands),
            Folded::Made(call, made) => {
                self.db.write_log(call)?;
                Ok(made)
            }
        }
    }

    /// A compaction of `key` a step at a time, for a caller that runs its
    /// work elsewhere.
    pub(crate) fn folding(&self, key: &impl Key) -> Result<Folding<V>> {
        let key = key.text().into_owned();
        let page = self.db.log_page(&self.name, &key, Asked { after: 0, limit: PAGE_ENTRIES })?;
        let log = Log { db: self.db.clone(), name: Arc::clone(&self.name), value: PhantomData };
        if self.db.held_log(&self.name)?.is_some_and(|log| log.keep.is_some()) {
            return Err(self.failed(&key)(crate::reasons::SQL_COMPACT_WITH_KEEP.error(rows::KEEPS)));
        }
        let newest = page.newest;
        let page = page_of(page).map_err(self.failed(&key))?;
        let began = page.reset.unwrap_or(Reset { seq: 0, state: None });
        Ok(Folding {
            log,
            key,
            gone: began.seq,
            through: began.seq,
            newest,
            state: began.state,
            ready: Some(page.items),
        })
    }
}

/// A compaction under way: the state made so far, and the entries it is to be
/// given next. It ends with the page that holds the newest entry there was as
/// it began, however fast others come.
pub(crate) struct Folding<V> {
    log: Log<V>,
    key: String,
    /// The number the state it began from goes up to.
    gone: u64,
    through: u64,
    newest: u64,
    state: Option<V>,
    ready: Option<Vec<Entry<V>>>,
}

/// What a compaction came to: nothing to do, as the log stands, or the call
/// that writes what was made.
pub(crate) enum Folded<V> {
    Nothing(Reset<V>),
    Made(LogCall, Reset<V>),
}

/// What a run of a compaction's work is given.
pub(crate) type Given<V> = (Option<V>, Vec<Entry<V>>);

impl<V: DeserializeOwned + Serialize> Folding<V> {
    /// What the next run of the work is given; none once it had every entry.
    pub(crate) fn next(&mut self) -> Result<Option<Given<V>>> {
        let entries = match self.ready.take() {
            Some(first) => first,
            None if self.through >= self.newest => return Ok(None),
            None => {
                let page = self.log.list(&self.key, PAGE_ENTRIES, self.through)?;
                if page.reset.is_some() {
                    return Err(self.log.failed(&self.key)(rows::compacted_meanwhile()));
                }
                page.items
            }
        };
        let Some(last) = entries.last() else { return Ok(None) };
        self.through = last.seq;
        Ok(Some((self.state.take(), entries)))
    }

    pub(crate) fn made(&mut self, state: V) {
        self.state = Some(state);
    }

    pub(crate) fn finished(self) -> Result<Folded<V>> {
        let Folding { log, key, gone, through, state, .. } = self;
        let state = match state {
            Some(state) if through > gone => state,
            stands => return Ok(Folded::Nothing(Reset { seq: gone, state: stands })),
        };
        let made = encoded(&state).map_err(log.failed(&key))?;
        let call = LogCall::Compact { log: log.name.to_string(), key, made: Compacting { gone, through, state: made } };
        Ok(Folded::Made(call, Reset { seq: through, state: Some(state) }))
    }
}

/// A value as an entry keeps it: bytes as they are, anything else as JSON.
fn encoded<V: Serialize + ?Sized>(value: &V) -> Result<Value> {
    if let Ok(bytes @ Value::Blob(_)) = to_value(value) {
        return Ok(bytes);
    }
    let json = serde_json::to_string(value).map_err(|error| Error::invalid(format!("its value: {error}")))?;
    Ok(Value::Text(json))
}

/// Refuses an entry past what one holds.
pub(crate) fn check_entry(value: Value) -> Result<Value> {
    let size = value.size() as u64;
    if size > LOG_ENTRY_BYTES.bound {
        let refused =
            format!("an entry of {size} bytes, past 1 MiB: keep what is larger in files, and append its path");
        return Err(LOG_ENTRY_BYTES.refuse(size, refused));
    }
    Ok(value)
}

fn decoded<V: DeserializeOwned>(value: Value) -> Result<V> {
    match value {
        Value::Text(json) => serde_json::from_str(&json)
            .map_err(|error| Error::corrupt(format!("its value read as another type: {error}"))),
        bytes => {
            // as a row's one column, so that a list of bytes reads as the column and not as the row
            let read: Vec<(V,)> = Rows::of(Arc::from(["value".to_owned()]), vec![bytes]).decode()?;
            read.into_iter().next().map(|(value,)| value).ok_or_else(|| Error::internal("a value of no row"))
        }
    }
}

fn entry_of<V: DeserializeOwned>(entry: RawEntry) -> Result<Entry<V>> {
    let value = decoded(entry.value).map_err(|error| error.within(format!("entry {}", entry.seq)))?;
    Ok(Entry { seq: entry.seq, value, at: from_unix_millis(entry.at) })
}

fn reset_of<V: DeserializeOwned>(reset: RawReset) -> Result<Reset<V>> {
    let state = reset.state.map(decoded).transpose().map_err(|error| error.within("its state"))?;
    Ok(Reset { seq: reset.seq, state })
}

fn page_of<V: DeserializeOwned>(page: RawPage) -> Result<LogPage<V>> {
    let (next, newest) = (page.next(), page.newest);
    let entries = page.entries.into_iter().map(entry_of).collect::<Result<_>>()?;
    Ok(LogPage { items: entries, next, newest, reset: page.reset.map(reset_of).transpose()? })
}

/// What a page gives a tail's reader: its reset first.
pub(crate) fn entries_of<V: DeserializeOwned>(page: RawPage) -> Result<Vec<Tailed<V>>> {
    let reset = page.reset.into_iter().map(|reset| reset_of(reset).map(Tailed::Reset));
    reset.chain(page.entries.into_iter().map(|entry| entry_of(entry).map(Tailed::Entry))).collect()
}

/// A key's entries as commits append them, from [`Log::tail`]. Walked as an
/// iterator, each step waits for the next entry, as long as it takes, and the
/// walk ends when the store closes.
pub struct Tail<V> {
    waiting: Waiting<Tailing>,
    ready: std::vec::IntoIter<Tailed<V>>,
}

impl<V: DeserializeOwned> Tail<V> {
    /// The next entry, waiting up to `wait` for it: none when none came in
    /// that time, and `Closed` once the store has closed.
    pub fn next_within(&mut self, wait: Duration) -> Result<Option<Tailed<V>>> {
        if let Some(ready) = self.ready.next() {
            return Ok(Some(ready));
        }
        let Some(page) = self.waiting.next_within(wait)? else { return Ok(None) };
        self.ready = entries_of(page)?.into_iter();
        Ok(self.ready.next())
    }
}

impl<V: DeserializeOwned> Iterator for Tail<V> {
    type Item = Result<Tailed<V>>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(ready) = self.ready.next() {
            return Some(Ok(ready));
        }
        match self.waiting.next()?.and_then(entries_of) {
            Ok(ready) => self.ready = ready.into_iter(),
            Err(error) => return Some(Err(error)),
        }
        self.ready.next().map(Ok)
    }
}

impl<V> Sealed for Log<V> {}

impl<V: Serialize> TxHandle for Log<V> {
    type InTx<'h>
        = TxLog<'h, V>
    where
        Self: 'h;

    fn in_tx<'h>(&'h self, tx: &'h Transaction<'h>) -> TxLog<'h, V> {
        TxLog { log: self, tx }
    }
}

/// A log's appends and deletes inside a transaction of its database, from
/// `tx.with(&edits)`: they commit with the rows or not at all.
pub struct TxLog<'a, V> {
    log: &'a Log<V>,
    tx: &'a Transaction<'a>,
}

impl<V: Serialize> TxLog<'_, V> {
    /// Appends `value` under `key` and gives its number, as [`Log::append`]
    /// does, in the transaction's commit: a number a rollback gives back is
    /// the next append's.
    pub fn append(&self, key: impl Key, value: &V) -> Result<u64> {
        self.write(&self.log.appending(&key, value, None)?)
    }

    /// Appends only while the key's newest entry is the one numbered `seq`:
    /// a `Conflict` when somebody was first.
    pub fn append_if_seq(&self, key: impl Key, value: &V, seq: u64) -> Result<u64> {
        self.write(&self.log.appending(&key, value, Some(seq))?)
    }

    /// Deletes every entry of `key` and its state, as [`Log::delete`] does, in
    /// the transaction's commit: beside the row they belong to.
    pub fn delete(&self, key: impl Key) -> Result<bool> {
        self.write(&self.log.deleting(&key)).map(|deleted| deleted > 0)
    }

    fn write(&self, call: &LogCall) -> Result<u64> {
        self.log.db.write_log_in(self.tx, call)
    }
}

impl Database {
    /// Runs a call that writes a log inside a transaction of this database.
    pub(crate) fn write_log_in(&self, tx: &Transaction<'_>, call: &LogCall) -> Result<u64> {
        tx.takes(self.file(), &self.shown())?;
        tx.call(|raw| call.run(raw, self.base())).map_err(self.failed_log(call))
    }
}

impl<V> Clone for Log<V> {
    fn clone(&self) -> Self {
        Log { db: self.db.clone(), name: Arc::clone(&self.name), value: PhantomData }
    }
}

impl<V> std::fmt::Debug for Log<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Log({}, {})", self.db.shown(), self.name)
    }
}

impl<V> std::fmt::Debug for LogBuilder<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LogBuilder").field("name", &self.name).field("keep", &self.keep).finish_non_exhaustive()
    }
}

impl<V> std::fmt::Debug for Tail<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tail")
    }
}

impl<V> std::fmt::Debug for TxLog<'_, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TxLog({:?})", self.log)
    }
}

#[cfg(test)]
#[path = "log_tests.rs"]
mod tests;
