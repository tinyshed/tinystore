//! A fork: a database copied whole at one moment under a name of its own, to
//! try something on real data and throw it away. Nothing brings it back into
//! the database it was made of.
//!
//! ```text
//! data/local/trial.db      the copy, and in it, _tinystore_fork: whose it is and until when
//! data/local/trial.blobs/  the bytes of its files, linked
//! data/local/trial.fork    an empty file, made before them and gone after: a fork begun and not
//!                          finished, or dropped in part, is found by it and removed
//! ```
//!
//! A fork lies in `local/`, where no backup looks and which no node copies,
//! unless it is asked for in a backup. The jobs copied with it stay where
//! they are: each runs in the database it was added to.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

use super::copies::{self, Copied, Place, gone};
use super::database::{Database, check_new_name, holds_file};
use super::engine::{Base, Databases, Opening, folder_of};
use crate::clock::{millis, unix_millis};
use crate::engine::Host;
use crate::sqlite::{Config, File, Migration, in_a_transaction, migrate_within, read_file, sql_error};
use crate::{Error, ErrorKind, Result, Store};

const HISTORY: &str = "fork";
const MIGRATIONS: &[Migration] = &[Migration::of(1, "0001_fork.sql", include_str!("fork/0001_fork.sql"))];
const HAS_MARK: &str = "select exists (select 1 from sqlite_schema where name = '_tinystore_fork')";
const SELECT_MARK: &str = "select of, expires, runs_jobs from _tinystore_fork";
const WRITE_MARK: &str = "insert or replace into _tinystore_fork (one, of, made, expires, runs_jobs)
    values (1, ?1, ?2, ?3, ?4)";
const END_MARK: &str = "update _tinystore_fork set expires = 0";

/// How long a drop waits for the reads under way on another thread.
const READS_END_WITHIN: Duration = Duration::from_secs(5);

/// What a fork's file says of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    /// The database it is a copy of, and the first of them where that one
    /// was a fork: what its sealed values are bound to.
    pub(super) of: String,
    /// When it goes, in unix milliseconds; kept until dropped without one.
    expires: Option<i64>,
    /// Whether its queues' workers run the jobs copied with it.
    pub(super) runs_jobs: bool,
}

impl Mark {
    pub(super) fn of_file(file: &File) -> Result<Option<Mark>> {
        file.read(|connection| Mark::read(connection).map_err(|error| sql_error("a fork's mark", error)))
    }

    /// The mark of the file `connection` reads; none for one that is no fork.
    fn read(connection: &Connection) -> rusqlite::Result<Option<Mark>> {
        if !connection.query_row(HAS_MARK, [], |row| row.get::<_, bool>(0))? {
            return Ok(None);
        }
        let read = |row: &rusqlite::Row<'_>| Ok(Mark { of: row.get(0)?, expires: row.get(1)?, runs_jobs: row.get(2)? });
        connection.query_row(SELECT_MARK, [], read).optional()
    }

    pub(super) fn is_over(&self, now: i64) -> bool {
        self.expires.is_some_and(|expires| expires <= now)
    }
}

/// A fork about to be made, from [`Database::fork`].
#[derive(Debug)]
#[must_use = "a fork is made with `open`"]
pub struct ForkBuilder {
    of: Database,
    name: String,
    ttl: Option<Duration>,
    backup: bool,
    run_jobs: bool,
}

impl Database {
    /// Copies this database whole, as it stands at one moment, and opens the
    /// copy under `name`, a name the store does not hold yet: what is written
    /// to either after that, the other does not see.
    ///
    /// ```no_run
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// let db = store.database("app").migrations("migrations").open()?;
    /// let trial = db.fork("app-trial").ttl(std::time::Duration::from_secs(2 * 60 * 60)).open()?;
    /// trial.exec("delete from orders where paid = 0")?;
    /// trial.drop()?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// It is a full copy, made while the database is written and read as
    /// before: at once on a disk that shares blocks between files, XFS, btrfs
    /// or a Dev Drive, and else as long as writing the database once takes.
    /// One that would leave the disk less free than the store keeps, were
    /// every block its own, is a `Limit` before a byte is written. All that lives in the file
    /// comes along, its migrations, buckets, answers of `once`, files, logs
    /// and tables' indexes; the bytes of its files are linked where the disk
    /// can. A stream opened from a fork is the store's own.
    ///
    /// A fork is thrown away, never merged back: to keep what was tried, run
    /// the same statements on the database. Its queues' workers take no job,
    /// see [`ForkBuilder::run_jobs`]. Opened again after a restart, it is
    /// `store.database(name).backup(false)`.
    pub fn fork(&self, name: &str) -> ForkBuilder {
        ForkBuilder { of: self.clone(), name: name.to_owned(), ttl: None, backup: false, run_jobs: false }
    }

    /// Removes this fork at once, its files with it: every handle of it fails
    /// `Closed` from then on, and the database it was made of is as it was. A
    /// database that is no fork is `Invalid`, and stays.
    pub fn drop(&self) -> Result<()> {
        let base = self.base();
        let dropped = base.shared.store().and_then(|store| {
            store.refuse_where_a_close_would_wait_for_itself()?;
            Databases::of(&store)?.drop_fork(&store, base)
        });
        dropped.map_err(|error| error.within(self.shown()))
    }
}

impl ForkBuilder {
    /// How long the fork is kept: once it is over, the store removes it
    /// within a minute, in use or not, and one closed meanwhile as its first
    /// database opens again. Without it the fork stays until it is dropped.
    pub fn ttl(mut self, ttl: Duration) -> Self {
        self.ttl = Some(ttl);
        self
    }

    /// Whether backups take the fork. They do not unless asked; on a node,
    /// whose copies a fork is not for, asking is `Invalid`.
    pub fn backup(mut self, backup: bool) -> Self {
        self.backup = backup;
        self
    }

    /// Whether the fork's queues run their jobs. Unless asked, a worker on
    /// one takes nothing: the jobs were copied, and run in the database they
    /// were added to as well.
    pub fn run_jobs(mut self, run_jobs: bool) -> Self {
        self.run_jobs = run_jobs;
        self
    }

    /// Makes the fork and opens it. A name the store holds is a `Conflict`.
    pub fn open(self) -> Result<Database> {
        let shown = self.of.shown();
        let what = format!("fork {}", self.name);
        self.made().map_err(|error| error.within(what).within(shown))
    }

    fn made(self) -> Result<Database> {
        let base = self.of.base();
        let store = base.shared.store()?;
        if store.is_beside() {
            return Err(Error::invalid("a store beside its holder writes nothing, a fork neither"));
        }
        base.takes_writes()?;
        check_new_name(store.dir(), folder_of(self.backup), &self.name)?;
        if in_a_transaction() {
            return Err(crate::reasons::TX_SLOW_CALL.error("from inside a transaction, which it would wait for"));
        }
        crate::polled::may_wait(|| format!("a fork of {}", base.name))?;
        let databases = Databases::of(&store)?;
        databases.end_forks(&store);
        databases.copy_as(&store, base, &self)?;
        let opening = Opening { durability: Some(base.durability()), ..Opening::as_it_is(&self.name, self.backup) };
        databases.open(&store, opening).map(Database::over)
    }
}

/// A fork's places in the store's directory.
struct Fork {
    place: Place,
    /// The empty file that says the other two are a fork's.
    sign: PathBuf,
}

impl Fork {
    fn of(dir: &Path, folder: &str, name: &str) -> Fork {
        Fork { place: Place::of(dir, folder, name), sign: dir.join(folder).join(format!("{name}.{SIGN}")) }
    }

    /// Puts up the sign, in its folder for good before anything it stands for.
    fn sign(&self) -> Result<()> {
        let failed = |error: io::Error| Error::io(self.sign.display().to_string(), error);
        let folder = self.sign.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(folder).map_err(failed)?;
        fs::write(&self.sign, b"").and_then(|()| crate::durable::sync_directory(folder)).map_err(failed)
    }

    /// Removes the fork, its sign last.
    fn remove(&self) -> Result<()> {
        self.place.remove()?;
        gone(&self.sign, |sign| fs::remove_file(sign))
    }
}

const SIGN: &str = "fork";

impl Databases {
    /// Copies the database `base` is under the fork's name, which nobody
    /// opens meanwhile.
    fn copy_as(&self, store: &Store, base: &Base, asked: &ForkBuilder) -> Result<()> {
        let (name, folder) = (&asked.name, folder_of(asked.backup));
        if let Some(held) = [true, false].map(folder_of).into_iter().find(|at| holds_file(store.dir(), at, name)) {
            let why = format!("the store holds a database of that name, {held}/{name}.db: fork under another");
            return Err(Error::new(ErrorKind::Conflict, why));
        }
        #[cfg(feature = "replication")]
        if asked.backup && store.node().is_some() {
            return Err(Error::invalid("a fork in backups on a node, whose copies it is not for: leave `backup` out"));
        }
        let _claims = [true, false].map(|backup| store.claim(&super::engine::file_in(name, backup)));
        let guests = base.shared.guests();
        for guest in &guests {
            // what it holds in memory goes into the file first
            drop(guest.snapshot()?);
        }
        let copied =
            Copied { name: &base.name, folder: folder_of(base.backup), source: base.file().source()?, guests: &guests };
        let copy = copies::copy(store, &copied)?;
        let now = unix_millis(store.now());
        let expires = asked.ttl.map(|ttl| now.saturating_add(millis(ttl)));
        let of = base.fork.as_ref().map_or(&base.name, |mark| &mark.of).clone();
        write_mark(copy.file(), now, &Mark { of, expires, runs_jobs: asked.run_jobs })?;
        let fork = Fork::of(store.dir(), folder, name);
        // what a fork cut short left under the name, whose file is not there
        fork.remove()?;
        fork.sign()?;
        copy.name(&fork.place).inspect_err(|_| {
            let _ = fork.remove();
        })
    }

    /// Removes the fork `base` is: marked over first, so that one cut short
    /// is removed at the next open, then closed and gone.
    fn drop_fork(&self, store: &Store, base: &Arc<Base>) -> Result<()> {
        if base.fork.is_none() {
            return Err(Error::invalid("it is no fork: drop removes one that `fork` made, and nothing else"));
        }
        base.file()
            .transaction(|tx| tx.execute(END_MARK, []).map(drop).map_err(|error| sql_error("end a fork", error)))?;
        let fork = Fork::of(store.dir(), folder_of(base.backup), &base.name);
        self.forget(base);
        base.stop();
        let closed = base.shared.close_guests(store);
        let alone = base.file().close_to_remove(READS_END_WITHIN)?;
        let removed = if alone { fork.remove() } else { Err(Error::internal("a read of it goes on")) };
        base.let_go();
        if let Err(error) = removed {
            let fork = base.describe();
            tracing::warn!(target: "tinystore", %error, "{fork}: closed for good, its file removed within a minute");
        }
        closed
    }

    /// Removes every fork whose time is over, and what one cut short left;
    /// one that will not go now goes at a later turn, which the log says.
    pub(super) fn end_forks(&self, store: &Store) {
        if store.is_beside() {
            return;
        }
        let now = unix_millis(store.now());
        for (name, backup) in signed(store.dir()) {
            if let Err(error) = self.end_fork(store, (&name, backup), now) {
                tracing::warn!(target: "tinystore", %error, "a fork past its time stays for now: sql {name}");
            }
        }
    }

    /// Removes the fork `name` when it is over, or was never whole.
    fn end_fork(&self, store: &Store, (name, backup): (&str, bool), now: i64) -> Result<()> {
        if let Some(base) = self.opened(name) {
            return match base.fork.as_ref().is_some_and(|mark| mark.is_over(now)) {
                true => self.drop_fork(store, &base),
                false => Ok(()),
            };
        }
        // claimed, it is being made or opened
        let Ok(_claim) = store.claim(&super::engine::file_in(name, backup)) else { return Ok(()) };
        let fork = Fork::of(store.dir(), folder_of(backup), name);
        let whole = fork.place.file.is_file();
        let mark = if whole { read_file(&fork.place.file, Mark::read)? } else { None };
        match mark {
            None if whole => gone(&fork.sign, |sign| fs::remove_file(sign)),
            Some(mark) if !mark.is_over(now) => Ok(()),
            _ => fork.remove(),
        }
    }

    /// Refuses a name that is no fork's the store holds, `NotFound`, once
    /// those past their time are gone.
    pub(super) fn holds_fork(&self, store: &Store, name: &str, backup: bool) -> Result<()> {
        self.end_forks(store);
        match holds_file(store.dir(), folder_of(backup), name) {
            true => Ok(()),
            false => Err(Error::not_found("a fork that was dropped, or whose time is over")),
        }
    }

    /// Opens the file `name` of a database, one that is a fork past its time
    /// removed first, as though it were not there; and the fork's mark.
    pub(super) fn open_file(
        &self,
        store: &Store,
        (name, backup): (&str, bool),
        config: &Config,
    ) -> Result<(File, Option<Mark>)> {
        loop {
            let file = store.open_file(&super::engine::file_in(name, backup), config.clone())?;
            let mark = Mark::of_file(&file)?;
            if !mark.as_ref().is_some_and(|mark| mark.is_over(unix_millis(store.now()))) || file.is_copy() {
                return Ok((file, mark));
            }
            file.close_to_remove(READS_END_WITHIN)?;
            drop(file);
            Fork::of(store.dir(), folder_of(backup), name).remove()?;
        }
    }
}

/// Writes in the copy at `file`, which has no name yet, that it is a fork.
fn write_mark(file: &Path, now: i64, mark: &Mark) -> Result<()> {
    let copy = File::open(file, Config::default())?;
    copy.transaction(|tx| {
        migrate_within(tx, HISTORY, MIGRATIONS)?;
        tx.execute(WRITE_MARK, params![mark.of, now, mark.expires, mark.runs_jobs])
            .map(drop)
            .map_err(|error| sql_error("mark a fork", error))
    })?;
    copy.close()
}

/// The forks a store's directory has the sign of, by name, and whether
/// backups take each.
fn signed(dir: &Path) -> Vec<(String, bool)> {
    let in_folder = |backup: bool| {
        let entries = fs::read_dir(dir.join(folder_of(backup))).into_iter().flatten().flatten();
        let names = entries.filter_map(move |entry| {
            let name = entry.file_name().into_string().ok()?;
            Some((name.strip_suffix(SIGN)?.strip_suffix('.')?.to_owned(), backup))
        });
        names.collect::<Vec<_>>()
    };
    [true, false].into_iter().flat_map(in_folder).collect()
}

#[cfg(all(test, feature = "kv", feature = "jobs", feature = "blobs", feature = "search"))]
#[path = "fork_tests.rs"]
mod tests;
