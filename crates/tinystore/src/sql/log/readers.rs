//! Who waits for the next entry of a key or the next change of a table, and
//! what wakes them: the commit that wrote it, never a look at the file now
//! and then.
//!
//! ```text
//! a reader    waits here ─ reads the file from its place ─ nothing there: sleeps
//! a commit    in the file ─ wakes whoever waits for what it wrote
//! ```
//!
//! A reader waits before it reads, so an entry its snapshot misses is one
//! whose commit finds it waiting. It holds its place and no entry, however
//! far behind it falls.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::sql::database::Database;
use crate::sql::facts::{Following, Tables};
use crate::sql::waiting::Waker;
use crate::sync::lock;
use crate::{Error, Result};

/// What a reader waits for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Of {
    /// The entries under a key of an append log.
    Key { log: String, key: String },
    /// The changes of a table, by its name in lower case.
    Table(String),
}

/// A database's readers of its logs.
#[derive(Default)]
pub(crate) struct Readers {
    waiting: Mutex<HashMap<Of, Vec<(u64, Waker)>>>,
    following: Following,
    closed: AtomicBool,
}

impl Readers {
    /// Begins to tell one more reader of `db`'s commits; gives its number.
    pub(super) fn begin(db: &Database) -> Result<u64> {
        static NUMBERS: AtomicU64 = AtomicU64::new(1);
        let base = std::sync::Arc::downgrade(db.base());
        db.base().readers.following.begin(db, move |wrote| {
            if let Some(base) = base.upgrade() {
                base.readers.told(wrote);
            }
        })?;
        Ok(NUMBERS.fetch_add(1, Ordering::Relaxed))
    }

    /// Calls `waker` once what the reader waits for may have come.
    pub(super) fn wait(&self, (of, number): (&Of, u64), waker: &Waker) -> Result<()> {
        let mut waiting = lock(&self.waiting);
        // under the lock the close takes: a reader it does not wake finds it closed
        if self.closed.load(Ordering::SeqCst) {
            return Err(Error::closed("the store closed"));
        }
        if !waiting.contains_key(of) {
            waiting.insert(of.clone(), Vec::new());
        }
        if let Some(readers) = waiting.get_mut(of) {
            readers.retain(|(held, _)| *held != number);
            readers.push((number, Waker::clone(waker)));
        }
        Ok(())
    }

    /// Lets go of a reader.
    pub(super) fn end(&self, (of, number): (&Of, u64)) {
        let mut waiting = lock(&self.waiting);
        if let Some(readers) = waiting.get_mut(of) {
            readers.retain(|(held, _)| *held != number);
            if readers.is_empty() {
                waiting.remove(of);
            }
        }
        drop(waiting);
        self.following.end();
    }

    /// Wakes whoever waits for `of`: its commit is in the file, its writer
    /// still held.
    pub(super) fn wake(&self, of: &Of) {
        let woken = lock(&self.waiting).remove(of);
        woken.into_iter().flatten().for_each(|(_, wake)| wake());
    }

    /// A commit wrote `wrote` of the program's tables. An append wakes its
    /// own readers, and one of another process or of a copy's home is told as
    /// every table.
    fn told(&self, wrote: &Tables) {
        match wrote {
            Tables::Every => self.wake_all(),
            Tables::Named(tables) => {
                tables.iter().for_each(|table| self.wake(&Of::Table(table.to_ascii_lowercase())));
            }
        }
    }

    fn wake_all(&self) {
        let all = std::mem::take(&mut *lock(&self.waiting));
        all.into_values().flatten().for_each(|(_, wake)| wake());
    }

    /// Ends every reader: the store closes.
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.wake_all();
    }

    #[cfg(test)]
    pub(super) fn waiting(&self) -> usize {
        lock(&self.waiting).values().map(Vec::len).sum()
    }
}
