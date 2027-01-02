//! A file one engine opened that others keep their tables in as well, and
//! where a handle opens.

use std::fmt;
use std::sync::{Arc, Mutex};

use super::Engine;
use crate::sqlite::File;
use crate::store::WeakStore;
use crate::{Result, Store, reasons};

#[cfg(feature = "wire")]
const COUNT_TABLES: &str = "select count(*) from sqlite_schema where type = 'table' and name = ?1";

/// A file one engine opened that others keep their tables in as well: a
/// database lends its file to the buckets and queues opened from it, which
/// share its writer and so commit with its rows. Each engine's tables are
/// named for it and its migrations kept apart, so that they never meet.
///
/// The owner closes the file. The engines kept in it open after the owner,
/// so the store closes them first, while the file is still open.
pub(crate) struct SharedFile {
    file: Arc<File>,
    /// What an error calls the file: `sql app`.
    owner: String,
    /// Weak, as an engine holds it, so that a handle never keeps it open.
    #[cfg_attr(
        not(any(
            feature = "kv",
            feature = "jobs",
            feature = "blobs",
            feature = "search",
            feature = "records",
            feature = "replication",
            feature = "async",
            feature = "sql"
        )),
        expect(
            dead_code,
            reason = "read by kv's, jobs', blobs', search's and records' guests, a copy's writes and a database's walks"
        )
    )]
    store: WeakStore,
    #[cfg_attr(
        not(any(
            feature = "kv",
            feature = "jobs",
            feature = "blobs",
            feature = "search",
            feature = "records",
            feature = "sql"
        )),
        expect(dead_code, reason = "only kv's, jobs', blobs', search's and records' handles are guests")
    )]
    guests: Mutex<crate::store::Engines>,
    /// The same guests as the store closes them, in the order they opened.
    #[cfg(feature = "sql")]
    attached: Mutex<Vec<Guest>>,
    /// What the engines kept in the file must know where it is a fork.
    #[cfg(feature = "sql")]
    forked: std::sync::OnceLock<Forked>,
}

/// A file copied whole from another, its guests' rows with it.
#[cfg(feature = "sql")]
#[cfg_attr(
    not(all(feature = "kv", feature = "jobs")),
    allow(dead_code, reason = "kv reads what its values are sealed as, and jobs whether its own run")
)]
#[derive(Clone, Debug)]
pub(crate) struct Forked {
    /// What the file its values were sealed in was called: `sql app`.
    pub(crate) sealed_as: String,
    /// Whether its queues' workers run the jobs copied with it, which run
    /// where they were added as well.
    pub(crate) runs_jobs: bool,
}

/// An engine kept in a file another lends.
#[cfg(feature = "sql")]
pub(crate) type Guest = Arc<dyn Engine>;

impl SharedFile {
    #[cfg(feature = "sql")]
    pub(crate) fn new(file: File, owner: String, store: &Store) -> SharedFile {
        SharedFile {
            file: Arc::new(file),
            owner,
            store: store.downgrade(),
            guests: Mutex::default(),
            attached: Mutex::default(),
            forked: std::sync::OnceLock::new(),
        }
    }

    /// Says the file is a fork, before an engine is kept in it.
    #[cfg(feature = "sql")]
    pub(crate) fn is_a_fork(&self, forked: Forked) {
        let _ = self.forked.set(forked);
    }

    #[cfg(all(feature = "blobs", feature = "sql"))]
    pub(crate) fn is_forked(&self) -> bool {
        self.forked.get().is_some()
    }

    /// What its values are sealed for: the file's owner, or, in a fork, that
    /// of the file it was copied from.
    #[cfg(feature = "kv")]
    pub(crate) fn sealed_as(&self) -> &str {
        #[cfg(feature = "sql")]
        if let Some(forked) = self.forked.get() {
            return &forked.sealed_as;
        }
        &self.owner
    }

    /// Whether its queues' workers take nothing.
    #[cfg(feature = "jobs")]
    pub(crate) fn jobs_rest(&self) -> bool {
        #[cfg(feature = "sql")]
        return self.forked.get().is_some_and(|forked| !forked.runs_jobs);
        #[cfg(not(feature = "sql"))]
        false
    }

    /// The engines kept in the file now.
    #[cfg(feature = "sql")]
    pub(crate) fn guests(&self) -> Vec<Guest> {
        crate::sync::lock(&self.attached).clone()
    }

    /// Stops and closes every engine kept in the file, the last opened first,
    /// and has the store forget them: the file is about to be removed.
    #[cfg(feature = "sql")]
    pub(crate) fn close_guests(&self, store: &Store) -> Result<()> {
        let attached = std::mem::take(&mut *crate::sync::lock(&self.attached));
        attached.iter().rev().for_each(|guest| guest.stop());
        let closed = attached.iter().rev().map(|guest| guest.close()).fold(Ok(()), Result::and);
        attached.iter().for_each(|guest| store.detach(guest));
        crate::sync::lock(&self.guests).clear();
        closed
    }

    /// The store the file is open in, while it is open.
    #[cfg(feature = "sql")]
    pub(crate) fn store(&self) -> Result<Store> {
        self.store.upgrade().ok_or_else(|| reasons::STORE_CLOSED.error(format!("{}: the store closed", self.owner)))
    }

    pub(crate) fn file(&self) -> &Arc<File> {
        &self.file
    }

    #[cfg_attr(
        not(any(
            feature = "kv",
            feature = "jobs",
            feature = "blobs",
            feature = "search",
            feature = "records",
            feature = "sql"
        )),
        expect(
            dead_code,
            reason = "named by kv's, jobs', blobs', search's and records' guests and a database's statements"
        )
    )]
    pub(crate) fn owner(&self) -> &str {
        &self.owner
    }

    /// Refuses a file without the table `table`, as a name it does not hold:
    /// the engine that keeps `what` there never made its tables, which an
    /// open by a connection that only reads would.
    #[cfg(feature = "wire")]
    pub(crate) fn keeps(&self, table: &str, what: &str) -> Result<()> {
        let tables: i64 = self.file.read(|connection| {
            connection
                .prepare_cached(COUNT_TABLES)
                .and_then(|mut count| count.query_row([table], |row| row.get::<_, i64>(0)))
                .map_err(|error| crate::sqlite::sql_error(format!("{}: its tables", self.owner), error))
        })?;
        if tables == 0 {
            return Err(super::not_held(what));
        }
        Ok(())
    }

    /// The engine of type `E` kept in this file, or the one `open` makes; every
    /// handle opened from the file shares it.
    #[cfg_attr(
        not(any(feature = "kv", feature = "jobs", feature = "blobs", feature = "search", feature = "records")),
        expect(dead_code, reason = "only kv's, jobs', blobs', search's and records' handles are guests")
    )]
    pub(crate) fn engine<E: Engine>(&self, open: impl FnOnce(&Store) -> Result<Arc<E>>) -> Result<Arc<E>> {
        let store = self
            .store
            .upgrade()
            .ok_or_else(|| reasons::STORE_CLOSED.error(format!("{}: the store closed", self.owner)))?;
        store.kept_or_opened(&self.guests, |store| {
            let engine = open(store)?;
            #[cfg(feature = "sql")]
            crate::sync::lock(&self.attached).push(Arc::clone(&engine) as Guest);
            Ok(engine)
        })
    }
}

impl fmt::Debug for SharedFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SharedFile({})", self.owner)
    }
}

/// Where a handle opens: in its engine's own file of the store, `kv.db` or
/// `jobs.db`, or in a file another engine lends, as a database does.
#[cfg(any(feature = "kv", feature = "jobs"))]
#[derive(Clone, Debug)]
pub(crate) enum Home {
    Store(Store),
    #[cfg_attr(
        not(any(feature = "sql", feature = "wire")),
        expect(dead_code, reason = "only a database lends its file, and the wire opens a handle in one")
    )]
    Shared(Arc<SharedFile>),
}

/// A write of a handle kept in a file another engine lends, which the
/// lender's batch runs in its own savepoint: a queue's add in a database's
/// batch, which commits with the batch's rows and shares the batch's commit.
#[cfg(all(feature = "sql", any(feature = "jobs", feature = "records")))]
pub(crate) struct LentWrite {
    /// The file the handle is kept in, which must be the batch's.
    pub(crate) file: Arc<File>,
    /// The file as an error names it: `jobs.db`, or `sql app`.
    pub(crate) place: String,
    /// The handle and what it writes, as an error names them: `jobs queue
    /// indexing: id "n-7"`.
    pub(crate) describe: String,
    /// What the write adds to a shared commit.
    pub(crate) weight: usize,
    pub(crate) write: LentWork,
}

/// What a lent write runs on the writer, inside the batch's savepoint.
#[cfg(all(feature = "sql", any(feature = "jobs", feature = "records")))]
pub(crate) type LentWork = Box<dyn FnOnce(&crate::sqlite::Tx<'_>) -> Result<Wrote> + Send>;

#[cfg(all(feature = "sql", any(feature = "jobs", feature = "records")))]
impl fmt::Debug for LentWrite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LentWrite({})", self.describe)
    }
}

/// What a lent write did: the jobs or events it changed, and what runs once
/// its commit is durable.
#[cfg(all(feature = "sql", any(feature = "jobs", feature = "records")))]
pub(crate) struct Wrote {
    pub(crate) changes: u64,
    /// Runs on the thread that committed, and waits for nothing: a queue's
    /// workers woken for the job it added.
    pub(crate) committed: Option<Box<dyn FnOnce() + Send>>,
    /// Runs before the batch answers, off the thread that committed, and may
    /// wait for another file: a stream's events moved into records.db.
    pub(crate) before_answer: Option<Box<dyn FnOnce() + Send>>,
}
