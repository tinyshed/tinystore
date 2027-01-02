//! Which of the program's tables each commit of a database's file wrote,
//! told to whoever listens once the commit is in the file.
//!
//! ```text
//! begin ── update pages … ── a job added ── insert into log … ── commit ── told: pages, log
//! ```
//!
//! A statement's tables come from its facts, kept by its text, so a write
//! costs a look at whether anybody listens and no more while nobody does. A
//! transaction that began before anybody listened, a statement whose facts
//! cannot be had, a change of the schema, a copy's pages from its home and a
//! commit of another process are told as every table.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rusqlite::Connection;

use super::compiled::Learned;
use super::{Facts, Known, Tables};
use crate::Result;
use crate::engine::Host;
use crate::sql::changes::Changes;
use crate::sql::database::Database;
use crate::sql::engine::Base;
use crate::sqlite::{File, Left, Settle, Tx};
use crate::sync::lock;

/// How often a database is looked at for the commits of another process,
/// while somebody follows it.
const BESIDE: Duration = Duration::from_secs(1);

/// What is called with the tables of each commit, on the thread that
/// committed them, the file's writer still held: it waits for nothing, and
/// takes no lock that a thread waiting for the writer may hold. A commit that
/// wrote none of the program's tables is told with none.
type Listener = Arc<dyn Fn(&Tables) + Send + Sync>;

/// What is known of one database file's statements and commits.
pub(crate) struct Commits {
    known: Known,
    /// Who asks which rows a transaction changes.
    changes: Arc<Changes>,
    listeners: Mutex<Vec<(u64, Listener)>>,
    listening: AtomicUsize,
    /// Whether the file's transactions come here as they begin and end: from
    /// the first listener on.
    follows: AtomicBool,
    /// What the transaction under way wrote: a file has one writer.
    under_way: Mutex<Wrote>,
    beside: Mutex<Beside>,
    /// Whether the store looks at other connections' commits each second.
    looks: AtomicBool,
}

#[derive(Default)]
struct Wrote {
    /// Whether somebody listened as the transaction began, so that every
    /// statement of it was noted.
    noted: bool,
    tables: Tables,
}

/// Where the commits of other connections stood at the last look.
#[derive(Default)]
struct Beside {
    version: Option<i64>,
    /// What looks at a file this store only reads.
    reader: Option<Connection>,
}

/// A listener, which is told no more once this is dropped.
pub(crate) struct Listening {
    commits: Weak<Commits>,
    number: u64,
}

impl Commits {
    pub(crate) fn new(changes: Arc<Changes>) -> Commits {
        Commits {
            known: Known::default(),
            changes,
            listeners: Mutex::default(),
            listening: AtomicUsize::new(0),
            follows: AtomicBool::new(false),
            under_way: Mutex::default(),
            beside: Mutex::default(),
            looks: AtomicBool::new(false),
        }
    }

    /// Who asks which rows the file's transactions change.
    pub(crate) fn changes(&self) -> &Changes {
        &self.changes
    }

    /// What is known of the statements run on the file.
    #[cfg(test)]
    pub(crate) fn known(&self) -> &Known {
        &self.known
    }

    /// Calls `listener` with the tables of each commit of `file` from now on:
    /// what it is not told of, a read begun after this returns sees.
    pub(crate) fn listen(
        self: &Arc<Self>,
        file: &File,
        listener: impl Fn(&Tables) + Send + Sync + 'static,
    ) -> Listening {
        static NUMBERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
        let mut listeners = lock(&self.listeners);
        if !self.follows.swap(true, Ordering::SeqCst) {
            file.settle_with(Arc::downgrade(self) as Weak<dyn Settle>);
        }
        listeners.push((number, Arc::new(listener)));
        self.listening.store(listeners.len(), Ordering::SeqCst);
        Listening { commits: Arc::downgrade(self), number }
    }

    pub(crate) fn listened(&self) -> bool {
        self.listening.load(Ordering::SeqCst) > 0
    }

    /// Notes that `text` ran in the transaction under way on `connection`,
    /// its file's writer, with what SQLite told as it did.
    pub(crate) fn ran(&self, connection: &Connection, text: &str, learned: Option<Learned>) {
        if let Some(learned) = learned {
            self.known.learn(text, learned);
        }
        if !self.listened() {
            return;
        }
        let wrote = self.facts_of(connection, text).map_or(Tables::Every, |facts| facts.wrote());
        lock(&self.under_way).tables.join(&wrote);
    }

    /// The facts kept of `text`, or those of compiling it once more: a
    /// statement the connection keeps compiled tells nothing as it runs, and
    /// one forgotten would be told as every table for as long as it is kept.
    pub(crate) fn facts_of(&self, connection: &Connection, text: &str) -> Option<Arc<Facts>> {
        self.known.of(text).or_else(|| {
            let facts = Facts::of(connection, text).ok()?;
            self.known.learn(text, Learned { facts, whole: true });
            self.known.of(text)
        })
    }

    /// Tells whoever listens that a commit wrote `wrote`.
    pub(crate) fn tell(&self, wrote: &Tables) {
        if !self.listened() {
            return;
        }
        let listeners: Vec<Listener> = lock(&self.listeners).iter().map(|(_, listener)| Arc::clone(listener)).collect();
        for listener in listeners {
            listener(wrote);
        }
    }

    /// Has the store look at the commits of another process each second from
    /// the first that follows the database on.
    pub(crate) fn look_each_second(db: &Database) -> Result<()> {
        let store = db.store()?;
        if db.base().commits.looks.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let base = Arc::downgrade(db.base());
        let task = format!("{}: commits of another process", db.shown());
        store
            .every(&task, BESIDE, move || {
                base.upgrade().map_or(Ok(()), |base: Arc<Base>| base.commits.look_beside(base.file()))
            })
            .map(drop)
    }

    /// Tells whoever listens of every table when a connection of no store's,
    /// another process's among them, committed to `file` since the last look.
    /// The first look tells too, since what came before it is not known.
    pub(crate) fn look_beside(&self, file: &File) -> Result<()> {
        let mut beside = lock(&self.beside);
        if !self.listened() {
            *beside = Beside::default();
            return Ok(());
        }
        let version = file.data_version(&mut beside.reader)?;
        let moved = version.is_some() && version != beside.version;
        beside.version = version;
        drop(beside);
        if moved {
            self.tell(&Tables::Every);
        }
        Ok(())
    }
}

impl Settle for Commits {
    fn settle(&self, _: &Tx<'_>, left: Left) -> Result<()> {
        if left == Left::Before {
            *lock(&self.under_way) = Wrote { noted: self.listened(), tables: Tables::default() };
        }
        Ok(())
    }

    fn committed(&self) {
        let wrote = std::mem::take(&mut *lock(&self.under_way));
        self.tell(if wrote.noted { &wrote.tables } else { &Tables::Every });
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        let Some(commits) = self.commits.upgrade() else { return };
        let mut listeners = lock(&commits.listeners);
        listeners.retain(|(number, _)| *number != self.number);
        commits.listening.store(listeners.len(), Ordering::SeqCst);
    }
}

#[cfg(test)]
#[path = "commits_tests.rs"]
mod tests;
