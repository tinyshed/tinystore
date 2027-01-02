//! The SQLite every engine stands on: the pinned build, one writer a file with
//! grouped commits, a pool of `query_only` readers, checked migrations.
//!
//! Nothing here knows an engine's vocabulary. `unsafe` is allowed in this
//! module alone, and only in [`memory`], [`mutex`] and [`deferred`].

// Every engine stands on the adapter, and a build of a few of them leaves the
// rest of it unused: there the lint is quiet, while a build of every engine
// still finds what nothing calls.
#![cfg_attr(
    not(all(
        feature = "kv",
        feature = "locks",
        feature = "jobs",
        feature = "sql",
        feature = "blobs",
        feature = "records",
        feature = "metrics",
        feature = "search",
        feature = "backup",
        feature = "replication",
        feature = "wire"
    )),
    allow(dead_code, unused_imports)
)]

mod apply;
mod capture;
mod checkpoint;
mod config;
mod connection;
mod constraint;
mod deferred;
#[cfg(test)]
pub(crate) mod division;
mod drafts;
mod file;
mod given;
mod group;
mod inserted;
mod memory;
mod migrate;
mod moment;
mod mutex;
mod pages;
mod prefix;
mod readers;
#[cfg(feature = "sql")]
mod scratch;
mod settle;
mod vacuum;
#[cfg(feature = "sql")]
mod whole;

use std::cell::RefCell;
use std::fmt;
use std::ops::Deref;

use rusqlite::Connection;

pub(crate) use apply::{Applier, checkpoint_away};
pub(crate) use capture::{Commit, Observe, Position, answering, each_commit_past, own_work, wal_end, wal_of};
pub use config::Durability;
#[cfg(feature = "sql")]
pub(crate) use config::Join;
pub(crate) use config::{CatchUp, Config, GroupLimits};
#[cfg(any(feature = "kv", feature = "sql", all(feature = "blobs", feature = "client")))]
pub(crate) use connection::read_file;
#[cfg(test)]
pub(crate) use connection::refuse_the_next_commit;
pub(crate) use connection::{
    disk_full, execute_cached, given_sql_error, query_cached, quote_ident, read_copy, sql_error, unheard_warnings,
};
pub(crate) use constraint::named as name_constraint;
#[cfg(feature = "sql")]
pub(crate) use deferred::{broken as breaks_a_foreign_key, defer as defer_foreign_keys};
pub(crate) use drafts::Drafts;
#[cfg(feature = "replication")]
pub(crate) use file::Switch;
pub(crate) use file::{Begun, File, Mark, a_copy_takes_no_transaction, in_a_transaction, refuse_when_rolled_back};
pub(crate) use given::given;
#[cfg(feature = "sql")]
pub(crate) use given::given_telling;
pub(crate) use inserted::watching as watching_inserts;
#[cfg(test)]
pub(crate) use memory::used as memory_used;
pub(crate) use migrate::Migration;
#[cfg(feature = "sql")]
pub(crate) use migrate::{
    Migrating, apply as migrate_within, check_foreign_keys, compare as compare_migrations, run_whole,
};
#[cfg(feature = "sql")]
pub(crate) use moment::copy_one;
pub(crate) use moment::{Gate, Source, copy_at_one_moment};
pub(crate) use mutex::{give as give_mutexes, given as mutexes_given};
pub(crate) use pages::{Chunk, Pages, Snapshot};
pub(crate) use prefix::{TextBytes, prefix_end};
pub(crate) use readers::Readers;
#[cfg(feature = "sql")]
pub(crate) use scratch::{migrated, rehearsing, rehearsing_beside};
pub(crate) use settle::{Left, Settle, Settlers};

/// The writer inside a transaction: a grouped write's savepoint, or a
/// transaction of its own. It derefs to the connection, so an engine prepares
/// and runs its statements on it as on any connection.
pub(crate) struct Tx<'a> {
    connection: &'a Connection,
    committed: &'a Committed,
    settlers: &'a Settlers,
}

impl<'a> Tx<'a> {
    pub(crate) fn new(connection: &'a Connection, committed: &'a Committed, settlers: &'a Settlers) -> Self {
        Self { connection, committed, settlers }
    }

    /// Brings the engines kept in the file up to date with what `left`'s
    /// writes left them, before the transaction commits.
    pub(crate) fn settle(&self, left: Left) -> crate::Result<()> {
        self.settlers.run(self, left)
    }

    /// Runs `hook` once the transaction's commit is in the file, while its
    /// writer is still held, so that what two commits of a file hand over
    /// comes in the order they committed: returning from them on two threads
    /// could hand B's over before A's. A rollback runs nothing, and a call
    /// whose savepoint rolled back takes back what it asked for. The hook
    /// must not block: every commit after it waits.
    #[cfg(any(feature = "channels", feature = "records", feature = "blobs"))]
    pub(crate) fn after_commit(&self, hook: Box<dyn FnOnce()>) {
        self.committed.push(hook);
    }

    /// Runs `hook` as [`after_commit`](Tx::after_commit) does, told the
    /// commit is in the file, and also once a commit whose outcome is
    /// unknown, told that: what the call placed beside the file may be named
    /// by a row that committed after all. A rollback runs nothing.
    #[cfg(feature = "sql")]
    pub(crate) fn after_commit_or_unknown(&self, hook: Hook) {
        self.committed.push_told(hook);
    }

    pub(crate) fn committed(&self) -> &Committed {
        self.committed
    }
}

/// How a commit ended, as the hooks its calls asked for are told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// It is in the file.
    Committed,
    /// It failed with its outcome unknown: it may be in the file or not.
    Unknown,
}

/// What a call asked to run once its transaction commits, told how it ended.
pub(crate) type Hook = Box<dyn FnOnce(Ended)>;

/// What a transaction's calls asked to run once it commits, in their order.
#[derive(Default)]
pub(crate) struct Committed(RefCell<Vec<Hook>>);

impl Committed {
    #[cfg(any(feature = "channels", feature = "records", feature = "blobs"))]
    pub(crate) fn push(&self, hook: Box<dyn FnOnce()>) {
        self.push_told(Box::new(move |ended| {
            if ended == Ended::Committed {
                hook();
            }
        }));
    }

    #[cfg(any(feature = "channels", feature = "records", feature = "blobs", feature = "sql"))]
    fn push_told(&self, hook: Hook) {
        self.0.borrow_mut().push(hook);
    }

    /// The hooks asked for so far, taken out.
    #[cfg(feature = "channels")]
    pub(crate) fn take(&self) -> Committed {
        Committed(RefCell::new(std::mem::take(&mut *self.0.borrow_mut())))
    }

    /// Where the next call's hooks begin, to take them back if it fails.
    pub(crate) fn mark(&self) -> usize {
        self.0.borrow().len()
    }

    /// Takes back the hooks asked for since `mark`: their call rolled back.
    pub(crate) fn take_back(&self, mark: usize) {
        self.0.borrow_mut().truncate(mark);
    }

    /// Adds the hooks of another, after its own: a transaction that began on a
    /// file once calls before it had asked for some.
    #[cfg(feature = "channels")]
    pub(crate) fn append(&self, earlier: Committed) {
        let mut hooks = earlier.0.into_inner();
        hooks.append(&mut self.0.borrow_mut());
        *self.0.borrow_mut() = hooks;
    }

    /// Runs the hooks as the commit's `outcome` says: once it is in the file,
    /// and once its outcome is unknown, told so, which a hook asked for with
    /// `after_commit` ignores as it would a rollback; a commit known to have
    /// failed rolled back, and runs none.
    pub(crate) fn ended(&self, outcome: &crate::Result<()>) {
        if capture::in_the_file(outcome) {
            return self.run();
        }
        if outcome.as_ref().is_err_and(|error| error.kind() == crate::ErrorKind::OutcomeUnknown) {
            self.tell(Ended::Unknown);
        }
    }

    /// Runs the hooks, once the commit is in the file.
    pub(crate) fn run(&self) {
        self.tell(Ended::Committed);
    }

    /// Tells the hooks the commit failed with its outcome unknown.
    pub(crate) fn unknown(&self) {
        self.tell(Ended::Unknown);
    }

    fn tell(&self, ended: Ended) {
        let hooks = std::mem::take(&mut *self.0.borrow_mut());
        for hook in hooks {
            hook(ended);
        }
    }
}

impl Deref for Tx<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.connection
    }
}

impl fmt::Debug for Tx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tx")
    }
}
