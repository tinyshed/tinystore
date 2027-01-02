//! A store's SQLite files copied at one moment of them all, so that a row of
//! one file that names what another holds is copied with what it names, or
//! neither is. The commits of every file stop for the instant a read of each
//! begins, and each file is then copied from its read while they go on.
//!
//! ```text
//! shut the gate       a commit waits before it takes its writer, a transaction under way goes on
//! hold every writer   none waited for while another is held, nor long with the gate shut
//! begin every read    the moment
//! open the gate       the commits go on, and each file is copied from its read
//! ```

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, OpenFlags};

use super::Config;
use super::connection::{self, Role, execute, sql_error};
use super::given::own;
#[cfg(feature = "sql")]
use super::whole::{self, Descriptor, Standing};
use crate::sync::lock;
use crate::{Error, Result};

const BEGIN: &str = own!("begin");
const END: &str = own!("commit");
const PAGES: &str = "pragma page_count";
const ANY: &str = "select count(*) from sqlite_schema";

/// How long the moment waits, its gate shut, for a writer a transaction
/// keeps; past it the gate opens while the wait goes on.
const PATIENCE: Duration = Duration::from_millis(100);
/// How often a wait with the gate shut tries the writer again.
const RETRY: Duration = Duration::from_millis(1);

/// What holds a store's files still for an instant. While a snapshot keeps it
/// shut, a commit waits before it takes its file's writer, unless its thread
/// holds a writer in a transaction: that transaction may wait for another
/// file's writer, and the snapshot waits for it to end instead.
#[derive(Debug, Default)]
pub(crate) struct Gate {
    /// The snapshots that keep it shut.
    shut: AtomicUsize,
    waiting: Mutex<()>,
    opened: Condvar,
}

impl Gate {
    /// Waits while the gate is shut, unless this thread holds a writer.
    pub(crate) fn pass(&self) {
        if self.shut.load(Ordering::Acquire) == 0 || super::in_a_transaction() {
            return;
        }
        let mut waiting = lock(&self.waiting);
        while self.shut.load(Ordering::Acquire) > 0 {
            waiting = self.opened.wait(waiting).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn shut(&self) -> Shut<'_> {
        self.shut.fetch_add(1, Ordering::AcqRel);
        Shut(self)
    }
}

/// The gate kept shut, until it is dropped.
struct Shut<'a>(&'a Gate);

impl Drop for Shut<'_> {
    fn drop(&mut self) {
        let _waiting = lock(&self.0.waiting);
        self.0.shut.fetch_sub(1, Ordering::AcqRel);
        self.0.opened.notify_all();
    }
}

/// A file to copy at the moment, and the writer its commits take while an
/// engine has it open; none for a file no engine holds, which nothing writes,
/// and none for a copy, which its home writes.
pub(crate) struct Source {
    pub(super) path: PathBuf,
    pub(super) writer: Option<Arc<Mutex<Connection>>>,
    /// What its bytes are read through where they are copied as one file;
    /// none for a file no `File` of this process is known to hold.
    #[cfg(feature = "sql")]
    pub(super) descriptor: Option<Descriptor>,
}

impl Source {
    /// A file that lies in the store's directory with no engine holding it.
    pub(crate) fn unheld(path: PathBuf) -> Source {
        Source {
            path,
            writer: None,
            #[cfg(feature = "sql")]
            descriptor: None,
        }
    }

    /// The same file, its writer held by the caller already.
    #[cfg(feature = "sql")]
    pub(crate) fn writer_held(self) -> Source {
        Source { writer: None, ..self }
    }
}

/// Copies each file of `files` to its target, which is not there yet, at one
/// moment of them all; `at_the_moment` runs at it too, every writer held, and
/// what it gives back is handed back once the files are copied.
pub(crate) fn copy_at_one_moment<T>(
    gate: &Gate,
    files: &[(Source, PathBuf)],
    at_the_moment: impl FnOnce() -> T,
) -> Result<T> {
    let reads = files.iter().map(|(source, _)| Read::open(&source.path)).collect::<Result<Vec<_>>>()?;
    let writers: Vec<&Mutex<Connection>> = files.iter().filter_map(|(source, _)| source.writer.as_deref()).collect();
    let kept = {
        let _still = hold_still(gate, &writers);
        reads.iter().try_for_each(Read::begin)?;
        at_the_moment()
    };
    for (read, (_, target)) in reads.iter().zip(files) {
        read.copy_to(target)?;
    }
    Ok(kept)
}

/// Copies one file to `target`, which is not there yet, as it stands at one
/// moment, its free pages too, synced to the disk. `at_the_moment` runs as in
/// [`copy_at_one_moment`], and the file's commits go on meanwhile.
///
/// The file is copied as one file, which a disk that shares blocks does at
/// once, and else a page at a time through SQLite; written once either way,
/// where a backup's copy, which is sent and kept, is packed.
#[cfg(feature = "sql")]
pub(crate) fn copy_one<T>(gate: &Gate, source: &Source, target: &Path, at_the_moment: impl FnOnce() -> T) -> Result<T> {
    let what = || format!("copy {} to {}", source.path.display(), target.display());
    let (read, beside) = (Read::open(&source.path)?, Read::open(&source.path)?);
    let writers: Vec<&Mutex<Connection>> = source.writer.as_deref().into_iter().collect();
    let (kept, frames) = {
        let _still = hold_still(gate, &writers);
        let frames = read.begin_seeing(&beside)?;
        (at_the_moment(), frames)
    };
    drop(beside);
    let copied = match frames {
        Some(frames) => as_a_file(source, target, (frames, &read.connection)).or_else(|error| {
            let file = source.path.display();
            tracing::debug!(target: "tinystore", %error, "{file}: copied a page at a time");
            remove_copy(target)?;
            read.pages_into(target)
        }),
        None => read.pages_into(target),
    };
    let ended = execute(&read.connection, END).map_err(|error| sql_error(what(), error));
    let synced = copied.and(ended).and_then(|()| one_piece(target)).and_then(|connection| {
        drop(connection);
        let file = std::fs::OpenOptions::new().read(true).write(true).open(target);
        file.and_then(|file| file.sync_all()).map_err(|error| Error::io("its sync", error))
    });
    synced.map(|()| kept).map_err(|error| error.within(what()))
}

/// Copies the file `source` is, and the first `frames` of its WAL, whose
/// reader's moment they are, and has SQLite recover the copy from the two.
#[cfg(feature = "sql")]
fn as_a_file(source: &Source, target: &Path, moment: (u64, &Connection)) -> Result<()> {
    let frames = moment.0;
    let descriptor = source.descriptor.clone().unwrap_or_else(Descriptor::kept_for_good);
    whole::copy((&source.path, &descriptor), target, moment).map_err(|error| Error::io("as one file", error))?;
    let failed = |error| sql_error("recover the copy", error);
    let copy = Connection::open(target).map_err(failed)?;
    copy.query_row(ANY, [], |row| row.get::<_, i64>(0)).map_err(failed)?;
    if frames > 0 && !whole::recovered(&copy, frames).map_err(failed)? {
        return Err(Error::internal("the copy's WAL does not end where its moment does"));
    }
    Ok(())
}

/// Removes what a copy cut short left.
#[cfg(feature = "sql")]
fn remove_copy(target: &Path) -> Result<()> {
    for journal in ["", "-wal", "-shm"] {
        let mut file = target.as_os_str().to_owned();
        file.push(journal);
        match std::fs::remove_file(&file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(Error::io(format!("remove {}", target.display()), error));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Every writer held and the gate shut, until it is dropped: the writers
/// let go first.
struct Still<'a> {
    _writers: Vec<MutexGuard<'a, Connection>>,
    _shut: Shut<'a>,
}

/// Shuts the gate and holds every writer, waiting for none while it holds
/// another: a transaction that holds one writer may wait for another's,
/// which a wait holding that one would make it wait for ever.
///
/// With the gate shut only transactions under way take a writer, and a round
/// ends once they have. A transaction may also wait for a commit the gate
/// holds back, of a thread that holds no writer, as an SDK's transaction
/// awaits a write to another file: so a writer kept past [`PATIENCE`] is
/// waited for with the gate open, and the gate shut again once it is held.
fn hold_still<'a>(gate: &'a Gate, writers: &[&'a Mutex<Connection>]) -> Still<'a> {
    let mut shut = gate.shut();
    // the writer the last round found busy, held first once it was free
    let mut first: Option<(usize, MutexGuard<'a, Connection>)> = None;
    loop {
        let skipped = first.as_ref().map(|&(at, _)| at);
        let mut held: Vec<MutexGuard<'a, Connection>> = first.take().map(|(_, guard)| guard).into_iter().collect();
        let mut busy = None;
        for (at, writer) in writers.iter().enumerate().filter(|&(at, _)| Some(at) != skipped) {
            let Some(guard) = free(writer) else {
                busy = Some(at);
                break;
            };
            held.push(guard);
        }
        let Some(at) = busy else { return Still { _writers: held, _shut: shut } };
        drop(held);
        let guard = match patiently(writers[at]) {
            Some(guard) => guard,
            None => {
                drop(shut);
                let guard = lock(writers[at]);
                shut = gate.shut();
                guard
            }
        };
        first = Some((at, guard));
    }
}

/// The writer, when no thread holds it.
fn free<'a>(writer: &'a Mutex<Connection>) -> Option<MutexGuard<'a, Connection>> {
    match writer.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// The writer, once it is free within [`PATIENCE`].
fn patiently<'a>(writer: &'a Mutex<Connection>) -> Option<MutexGuard<'a, Connection>> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(guard) = free(writer) {
            return Some(guard);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(RETRY);
    }
}

/// A connection of the snapshot's own on a file, whose read, begun at the
/// moment, is what its copy holds.
struct Read {
    path: PathBuf,
    connection: Connection,
}

impl Read {
    fn open(path: &Path) -> Result<Read> {
        // A file no engine holds may be a node's, whose WAL holds what its log
        // may lack: the last connection's close must not checkpoint it.
        let config = Config { keep_wal: true, ..Config::default() };
        let connection = connection::open(path, &config, Role::Reader)?;
        Ok(Read { path: path.to_owned(), connection })
    }

    /// Begins the read and pins its snapshot with a first read of the file.
    fn begin(&self) -> Result<()> {
        let what = || format!("{}: its snapshot", self.path.display());
        execute(&self.connection, BEGIN).map_err(|error| sql_error(what(), error))?;
        let pinned = self.connection.query_row(PAGES, [], |row| row.get::<_, i64>(0));
        pinned.map(drop).map_err(|error| sql_error(what(), error))
    }

    /// Begins the read, and says how many frames of the WAL a copy of the
    /// file needs beside it to be what the read sees; none where others
    /// commit so often that no look beside it tells.
    #[cfg(feature = "sql")]
    fn begin_seeing(&self, beside: &Read) -> Result<Option<u64>> {
        const LOOKS: usize = 20;
        let failed = |error| sql_error(format!("{}: where its WAL stands", self.path.display()), error);
        let look = || Standing::of(&self.path, &beside.connection).map_err(failed);
        for _ in 0..LOOKS {
            let before = look()?;
            self.begin()?;
            let after = look()?;
            if before.is_still(&after) {
                return Ok(Some(after.needed()));
            }
            execute(&self.connection, END).map_err(failed)?;
        }
        self.begin().map(|()| None)
    }

    /// Copies the read's pages beside `target`, then gives the copy its name
    /// as a file of one piece with no free page, as `vacuum into` writes one.
    fn copy_to(&self, target: &Path) -> Result<()> {
        let what = || format!("copy {} to {}", self.path.display(), target.display());
        let mut pages_name = target.as_os_str().to_owned();
        pages_name.push(".pages");
        let pages = PathBuf::from(pages_name);
        let copied = self.pages_into(&pages);
        let ended = execute(&self.connection, END).map_err(|error| sql_error(what(), error));
        let settled = copied.and(ended).and_then(|()| settle(&pages, target));
        let _ = std::fs::remove_file(&pages);
        settled.map_err(|error| error.within(what()))
    }

    /// Every page of the read, through SQLite's backup, which reads in the
    /// transaction its source has open rather than one of its own.
    fn pages_into(&self, pages: &Path) -> Result<()> {
        let failed = |error| sql_error(format!("copy the pages into {}", pages.display()), error);
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_EXRESCODE;
        let mut copy = Connection::open_with_flags(pages, flags).map_err(failed)?;
        // a copy cut short is removed, so nothing journals it: its maker syncs it once it is whole
        copy.execute_batch("pragma journal_mode = off; pragma synchronous = off").map_err(failed)?;
        let backup = Backup::new(&self.connection, &mut copy).map_err(failed)?;
        match backup.step(-1).map_err(failed)? {
            StepResult::Done => Ok(()),
            // -1 copies every page in one step, into a file nothing else opens
            other => Err(Error::internal(format!("the copy of the pages stopped short: {other:?}"))),
        }
    }
}

/// Opens copied pages and makes them a file of one piece. Page 1 says WAL,
/// as the file read had it: a first read opens the copy's WAL, and the
/// journal mode set back writes it a file of one piece.
fn one_piece(pages: &Path) -> Result<Connection> {
    let failed = |error: rusqlite::Error| sql_error(format!("settle {}", pages.display()), error);
    let connection = Connection::open(pages).map_err(failed)?;
    connection.query_row(ANY, [], |row| row.get::<_, i64>(0)).map_err(failed)?;
    connection.pragma_update(None, "journal_mode", "delete").map_err(failed)?;
    Ok(connection)
}

/// Makes the pages a file of one piece at `target`. Its free pages go where
/// the file gives them back; where it cannot, `vacuum into` writes it again
/// without.
fn settle(pages: &Path, target: &Path) -> Result<()> {
    let failed = |error: rusqlite::Error| sql_error(format!("settle {}", pages.display()), error);
    let connection = one_piece(pages)?;
    connection.execute_batch("pragma incremental_vacuum").map_err(failed)?;
    let free: i64 = connection.query_row("pragma freelist_count", [], |row| row.get(0)).map_err(failed)?;
    if free > 0 {
        let into =
            target.to_str().ok_or_else(|| Error::invalid(format!("{}: a path that is no UTF-8", target.display())))?;
        connection.execute("vacuum into ?1", [into]).map_err(failed)?;
        return Ok(());
    }
    drop(connection);
    std::fs::rename(pages, target).map_err(|error| Error::io(format!("settle {}", target.display()), error))
}

#[cfg(test)]
#[path = "moment_tests.rs"]
mod tests;
