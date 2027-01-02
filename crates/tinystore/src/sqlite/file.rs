use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant, SystemTime};

use rusqlite::Connection;

#[cfg(feature = "sql")]
use super::Join;
use super::capture::{Capture, Logged, Observe, logged, own_work};
use super::checkpoint::Checkpoints;
use super::connection::{self, Role, execute, sql_error};
use super::deferred;
use super::given::own;
use super::group::{BEGIN, Done, Group, ROLLBACK, Work};
use super::migrate::{self, Migrating, Migration};
use super::readers::Readers;
use super::{Committed, Config, Left, Settle, Settlers, Tx, drafts, vacuum};
use crate::probe::FileProbe;
use crate::sync::lock;
use crate::{Error, ErrorKind, Result, reasons};

pub(super) const TRUNCATE: &str = super::given::own!("pragma wal_checkpoint(truncate)");
#[cfg(feature = "sql")]
const DATA_VERSION: &str = own!("pragma data_version");
const FOREIGN_KEYS_OFF: &str = own!("pragma foreign_keys = off");
const FOREIGN_KEYS_ON: &str = own!("pragma foreign_keys = on");
/// What a commit frees is written over with zeros, its pages freed whole
/// among it; where its page is written anyway; or left as it lay.
#[cfg(feature = "records")]
const ZEROED: &str = own!("pragma secure_delete = on");
#[cfg(feature = "records")]
const ZEROED_IN_PLACE: &str = own!("pragma secure_delete = fast");
#[cfg(feature = "records")]
const LEFT_AS_IT_LAY: &str = own!("pragma secure_delete = off");

/// The writer zeroing all its commits free, till it is dropped and goes back
/// to what its configuration says.
#[cfg(feature = "records")]
struct Zeroed<'f>(&'f File);

#[cfg(feature = "records")]
impl Drop for Zeroed<'_> {
    /// A writer left zeroing would only write more; a file closed meanwhile
    /// has no writer to tell.
    fn drop(&mut self) {
        let _ = self.0.set_on_writer(if self.0.config.zero_freed { ZEROED_IN_PLACE } else { LEFT_AS_IT_LAY });
    }
}

thread_local! {
    /// The files whose writer this thread holds in a transaction, by address.
    static HELD: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// One SQLite file: one writer whose commits are grouped, and a pool of
/// readers. Every engine's file is one of these.
pub(crate) struct File {
    path: PathBuf,
    /// Shared with the file's log, which holds it to read where the file's
    /// commits stand while none is under way.
    writer: Arc<Mutex<Connection>>,
    group: Arc<Group>,
    readers: Arc<Readers>,
    closed: AtomicBool,
    settlers: Arc<Settlers>,
    capture: Logged,
    checkpoints: Arc<Checkpoints>,
    /// The file is a copy its home writes: what would write here runs on a
    /// reader, whose `query_only` refuses a write.
    copy: Arc<AtomicBool>,
    config: Arc<Config>,
    /// A vacuum of the file failed: it is not tried again till the file
    /// opens again, since it would write the whole file again each pass.
    vacuum_failed: AtomicBool,
    /// The free pages its writes did not need lately, which it may give back.
    unneeded: Mutex<vacuum::Unneeded>,
    /// The files its readers read beside each other, by address, which their
    /// owner keeps open for as long as this one.
    joins: Vec<usize>,
    /// Whether it was said that a newer program's additive steps are applied.
    beyond_said: AtomicBool,
    /// What its bytes are read through where it is copied as one file: last,
    /// so that it closes after every connection above.
    #[cfg(feature = "sql")]
    descriptor: super::whole::Descriptor,
}

/// What a node holds of an engine's file to change its mode as the file's
/// home moves, weakly, so that the file closes with its engine.
#[cfg(feature = "replication")]
pub(crate) struct Switch {
    path: PathBuf,
    config: Arc<Config>,
    writer: Weak<Mutex<Connection>>,
    capture: Weak<std::sync::RwLock<Option<Arc<Capture>>>>,
    copy: Weak<AtomicBool>,
    readers: Weak<Readers>,
}

impl File {
    pub(crate) fn open(path: impl Into<PathBuf>, config: Config) -> Result<Self> {
        Self::open_observed(path, config, None)
    }

    /// Opens a copy of a file another node writes: its engines read it, a
    /// migration only checks that its home applied the steps, and a write is
    /// refused as `Invalid`.
    ///
    /// Its writer, which nothing of a copy writes through, is in memory: the
    /// copy's file is then open only through its readers, which a snapshot
    /// taken again closes while it takes the file's place.
    pub(crate) fn open_copy(path: impl Into<PathBuf>, config: Config) -> Result<Self> {
        // a copy's applier checkpoints its WAL, once its position is synced,
        // and its pages, page 1 among them, say how its home made it
        let file = Self::open_observed(path, Config { keep_wal: true, incremental_vacuum: false, ..config }, None)?;
        file.checkpoints.stop();
        let writer = no_writer(&file.describe())?;
        Ok(Self { copy: Arc::new(AtomicBool::new(true)), writer: Arc::new(Mutex::new(writer)), ..file })
    }

    /// What a node holds of the file to change its mode, and to pause its
    /// readers, as its home moves.
    #[cfg(feature = "replication")]
    pub(crate) fn switch(&self) -> Switch {
        Switch {
            path: self.path.clone(),
            config: Arc::clone(&self.config),
            writer: Arc::downgrade(&self.writer),
            capture: Arc::downgrade(&self.capture),
            copy: Arc::downgrade(&self.copy),
            readers: Arc::downgrade(&self.readers),
        }
    }

    #[cfg(all(test, feature = "replication"))]
    pub(crate) fn become_home(&self, observer: Arc<dyn Observe>) -> Result<()> {
        self.switch().become_home(observer)
    }

    #[cfg(all(test, feature = "replication"))]
    pub(crate) fn become_copy(&self) -> Result<()> {
        self.switch().become_copy()
    }

    pub(crate) fn is_copy(&self) -> bool {
        self.copy.load(Ordering::SeqCst)
    }

    /// Whether an engine's background work has a file to work on here: a
    /// copy's is its home's, and a fork dropped while its handles are held
    /// has none.
    pub(crate) fn takes_upkeep(&self) -> bool {
        !self.is_copy() && !self.closed.load(Ordering::SeqCst)
    }

    /// How far its commits go, as its engine opened it.
    #[cfg(feature = "blobs")]
    pub(crate) fn durability(&self) -> super::Durability {
        self.config.durability
    }

    /// Opens the file with each commit handed to `observer`, which is first
    /// handed what the WAL holds past the observer's last position.
    pub(crate) fn open_observed(
        path: impl Into<PathBuf>,
        config: Config,
        observer: Option<Arc<dyn Observe>>,
    ) -> Result<Self> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| Error::io(path.display().to_string(), error))?;
        }
        let config = Arc::new(Config { keep_wal: config.keep_wal || observer.is_some(), ..config });
        let mut writer = connection::open(&path, &config, Role::Writer)?;
        let capture = observer
            .as_ref()
            .map(|observer| Capture::open(&path, &mut writer, Arc::clone(observer), &config).map(Arc::new))
            .transpose()?;
        let checkpoints = Arc::new(match &capture {
            Some(_) => Checkpoints::none(&path, &config),
            None => Checkpoints::of(&path, &config, &mut writer)?,
        });
        let writer = Arc::new(Mutex::new(writer));
        if let Some(observer) = &observer {
            observer.writer(Arc::downgrade(&writer));
        }
        let settlers = Arc::new(Settlers::default());
        let capture: Logged = Arc::new(std::sync::RwLock::new(capture));
        let readers = Arc::new(Readers::new(path.clone(), Arc::clone(&config)));
        if let Some(probe) = &config.probe {
            probe.opened(path.clone(), Arc::downgrade(&readers));
        }
        Ok(Self {
            group: Arc::new(Group::new(&config, Arc::clone(&settlers), Arc::clone(&capture), Arc::clone(&checkpoints))),
            readers,
            writer,
            path,
            closed: AtomicBool::new(false),
            settlers,
            capture,
            checkpoints,
            copy: Arc::new(AtomicBool::new(false)),
            config,
            vacuum_failed: AtomicBool::new(false),
            unneeded: Mutex::default(),
            joins: Vec::new(),
            beyond_said: AtomicBool::new(false),
            #[cfg(feature = "sql")]
            descriptor: super::whole::Descriptor::default(),
        })
    }

    /// Opens readers of several files at once, each attached by the name
    /// given with it, for a statement that reads them together. They are
    /// connections of their own, used for nothing else, and it takes no
    /// write. Each file is read in a snapshot of its own, begun as a
    /// statement first reads it: one read sees no one moment of them all.
    ///
    /// `label` names it in errors.
    #[cfg(feature = "sql")]
    pub(crate) fn open_joined(label: &str, files: &[(&str, &File)], config: Config) -> Result<Self> {
        let path = PathBuf::from(label);
        let joins = files.iter().map(|(name, file)| Join { name: (*name).to_owned(), path: file.path.clone() });
        let config = Arc::new(Config { keep_wal: true, joins: joins.collect(), ..config });
        let readers = Arc::new(Readers::new(path.clone(), Arc::clone(&config)));
        #[cfg(feature = "replication")]
        files.iter().for_each(|(_, file)| file.readers.join(&readers));
        let (settlers, capture, checkpoints) =
            (Arc::default(), Logged::default(), Arc::new(Checkpoints::none(&path, &config)));
        checkpoints.stop();
        Ok(Self {
            group: Arc::new(Group::new(&config, Arc::clone(&settlers), Arc::clone(&capture), Arc::clone(&checkpoints))),
            readers,
            writer: Arc::new(Mutex::new(no_writer(label)?)),
            path,
            closed: AtomicBool::new(false),
            settlers,
            capture,
            checkpoints,
            copy: Arc::new(AtomicBool::new(true)),
            config,
            vacuum_failed: AtomicBool::new(false),
            unneeded: Mutex::default(),
            joins: files.iter().map(|(_, file)| file.address()).collect(),
            beyond_said: AtomicBool::new(false),
            #[cfg(feature = "sql")]
            descriptor: super::whole::Descriptor::default(),
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Has every transaction of the file settle `settle` before it commits,
    /// from the next one on, until the engine is dropped.
    pub(crate) fn settle_with(&self, settle: Weak<dyn Settle>) {
        self.settlers.add(settle);
    }

    /// Runs `write` in a commit it may share with the writes queued beside it,
    /// and hands back its value once that commit is as durable as the file's
    /// configuration says.
    ///
    /// `write` runs on whichever caller leads the commit, so it owns what it
    /// writes; it is built before it waits, and no application code runs while
    /// the group does. `bytes` is what it adds to the commit.
    pub(crate) fn write<T, F>(&self, bytes: usize, write: F) -> Result<T>
    where
        F: FnOnce(&Tx<'_>) -> Result<T> + Send + 'static,
        T: Send + 'static,
    {
        self.refuse_when_closed("a write")?;
        self.refuse_inside_a_transaction("a write", "would wait for the writer the transaction holds")?;
        self.refuse_while_polled("a write")?;
        if self.is_copy() {
            return self.as_a_copy(write);
        }
        let _waiting = self.wait_for_the_writer("a write")?;
        let (work, slot) = keeping(write);
        self.group.write(&self.writer, bytes, work).map_err(|error| error.within(self.describe()))?;
        taken(&slot, &self.describe())
    }

    /// `write` without waiting: it queues the write and returns, and `done` is
    /// called with the value, or the error, on the thread that commits it; a
    /// write refused before it is queued is answered at once, on the caller's
    /// thread. For hosts whose one thread holds many writes in flight; `done`
    /// must not block, since the commits after it wait for it.
    ///
    /// When no commit runs, the caller's thread leads the queue's, as long as
    /// submitted writes keep arriving at its front. Inside
    /// `polled::leading_on`, as [`File::submit_on`] runs it, the lead goes to
    /// the scope's pool instead, and so does a copy's read in a write's place.
    /// A point read tried in a poll is refused it: run again on the pool, it
    /// would submit it twice.
    pub(crate) fn submit<T, F, D>(&self, bytes: usize, write: F, done: D)
    where
        F: FnOnce(&Tx<'_>) -> Result<T> + Send + 'static,
        T: Send + 'static,
        D: FnOnce(Result<T>) + Send + 'static,
    {
        let refused = self
            .refuse_when_closed("a write")
            .and_then(|()| {
                self.refuse_inside_a_transaction("a write", "would wait for the writer the transaction holds")
            })
            .and_then(|()| self.refuse_in_a_point_read("a write"));
        if let Err(error) = refused {
            return done(Err(error));
        }
        if self.is_copy() {
            return self.submit_as_a_copy(write, done);
        }
        let waiting = match self.wait_for_the_writer("a write") {
            Ok(waiting) => waiting,
            Err(error) => return done(Err(error)),
        };
        let (work, slot) = keeping(write);
        let describe = self.describe();
        let answered: Done = Box::new(move |answer| {
            done(answer.map_err(|error| error.within(&describe)).and_then(|()| taken(&slot, &describe)));
        });
        self.group.submit(&self.writer, bytes, work, answered);
        drop(waiting);
    }

    /// [`File::submit`], its commit led on `lead`, a thread of the store's
    /// pool, should this thread lead it: for a write an awaited future makes,
    /// whose poll must not sync the disk on the executor's thread.
    #[cfg(feature = "async")]
    #[allow(dead_code, reason = "the engines' async writes submit through it, or through aio's write")]
    pub(crate) fn submit_on<T, F, D>(&self, lead: &crate::polled::Lead, bytes: usize, write: F, done: D)
    where
        F: FnOnce(&Tx<'_>) -> Result<T> + Send + 'static,
        T: Send + 'static,
        D: FnOnce(Result<T>) + Send + 'static,
    {
        crate::polled::leading_on(lead, || self.submit(bytes, write, done));
    }

    /// Leads here the commit whose lead a write submitted in a poll handed to
    /// the store's pool, if no thread of the pool took it yet: for a caller
    /// that waits for that commit while every thread of the pool may wait
    /// for the caller. A thread inside a transaction of the file leads
    /// nothing, since it holds the writer the commit needs.
    #[cfg(feature = "async")]
    pub(crate) fn lead_handed(&self) {
        if !self.held_here() {
            self.group.lead_handed(&self.writer);
        }
    }

    /// Answers a write on a copy as `as_a_copy` does, on the scope's pool
    /// inside `polled::leading_on`, since the read in its place may wait for
    /// a reader.
    fn submit_as_a_copy<T, F, D>(&self, write: F, done: D)
    where
        F: FnOnce(&Tx<'_>) -> Result<T> + Send + 'static,
        T: Send + 'static,
        D: FnOnce(Result<T>) + Send + 'static,
    {
        let Some(lead) = crate::polled::lead() else {
            return done(self.as_a_copy(write));
        };
        let (readers, describe) = (Arc::clone(&self.readers), self.describe());
        lead(Box::new(move || done(on_a_copy(&readers, &describe, write))));
    }

    /// Runs `work` in a transaction that holds the writer alone, for reads that
    /// decide what to write. It commits when `work` succeeds and rolls back
    /// when it fails or panics, and it pays its own sync.
    ///
    /// A write to this file from inside `work`, other than through its `Tx`,
    /// would wait for the writer `work` holds: it fails `Invalid` instead.
    pub(crate) fn transaction<T, E: From<Error>>(&self, work: impl FnOnce(&Tx<'_>) -> Result<T, E>) -> Result<T, E> {
        self.refuse_when_closed("a transaction")?;
        self.refuse_inside_a_transaction("a transaction", "would wait for the writer the transaction holds")?;
        self.refuse_while_polled("a transaction")?;
        if self.is_copy() {
            return self.as_a_copy(work);
        }
        let queued = self.config.probe.as_ref().and_then(FileProbe::queued);
        let waiting = self.wait_for_the_writer("a transaction")?;
        let connection = self.take_writer();
        drop(waiting);
        let waited = queued.map(|queued| queued.elapsed());
        let outcome = self.transaction_on(&connection, waited, work);
        drop(connection);
        self.checkpoints.run_due();
        outcome
    }

    /// Runs what would write the file, on a copy, in one snapshot of a reader:
    /// what only reads, as finding a name already made, answers, and what
    /// writes fails, its home's to do.
    fn as_a_copy<T, E: From<Error>>(&self, work: impl FnOnce(&Tx<'_>) -> Result<T, E>) -> Result<T, E> {
        on_a_copy(&self.readers, &self.describe(), work)
    }

    /// `waited` is how long the transaction waited for the writer, when it
    /// is measured.
    fn transaction_on<T, E: From<Error>>(
        &self,
        connection: &Connection,
        waited: Option<Duration>,
        work: impl FnOnce(&Tx<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.refuse_when_unlogged()?;
        execute(connection, BEGIN).map_err(|error| sql_error(format!("{}: a transaction", self.describe()), error))?;
        let _held = Held::enter(self.address());
        let _holding = Holding::enter(self.address());
        let mut open = Open { connection, finished: false };
        let committed = Committed::default();
        let tx = Tx::new(connection, &committed, &self.settlers);
        tx.settle(Left::Before)?;
        let value = work(&tx)?;
        refuse_when_rolled_back(connection).map_err(|error| error.within(self.describe()))?;
        tx.settle(Left::Here)?;
        tx.settle(Left::All)?;
        open.finished = true;
        let handed = self.commit(connection, waited);
        committed.ended(&handed);
        self.settlers.ended(&handed);
        handed.map(|()| value).map_err(E::from)
    }

    /// Commits the transaction on `connection`; a commit that fails may or may
    /// not be in the file. One that waited `waited` for the writer is told to
    /// the probe.
    ///
    /// A foreign key the transaction deferred and left broken would fail the
    /// commit: it is asked for first, and the transaction rolls back whole,
    /// `invalid`, its outcome known.
    fn commit(&self, connection: &Connection, waited: Option<Duration>) -> Result<()> {
        if let Err(broken) = deferred::kept(connection, "a transaction") {
            let _ = execute(connection, ROLLBACK);
            return Err(broken.within(self.describe()));
        }
        let capture = logged(&self.capture);
        if let Some(Err(refused)) = capture.as_deref().map(Capture::refuse_a_commit) {
            let _ = execute(connection, ROLLBACK);
            return Err(refused.within(self.describe()));
        }
        match &capture {
            Some(capture) => capture.arm(!super::capture::is_own_work()),
            None => self.checkpoints.arm(),
        }
        let started = Instant::now();
        let committed = connection::commit(connection);
        if let (Some(probe), Some(waited), true) = (&self.config.probe, waited, committed.is_ok()) {
            probe.committed(started.elapsed(), &[waited]);
        }
        committed.map_err(|error| {
            if !connection.is_autocommit() {
                let _ = execute(connection, ROLLBACK);
            }
            reasons::STORE_OUTCOME_UNKNOWN
                .error(format!("{}: a transaction's commit", self.describe()))
                .with_source(error)
        })?;
        match &capture {
            Some(capture) => capture.committed(connection).map_err(|error| error.within(self.describe())),
            None => {
                self.checkpoints.committed(connection);
                Ok(())
            }
        }
    }

    /// Refuses a transaction once a commit of the file could not be logged.
    fn refuse_when_unlogged(&self) -> Result<()> {
        match logged(&self.capture) {
            Some(capture) => capture.refuse_a_write().map_err(|error| error.within(self.describe())),
            None => Ok(()),
        }
    }

    /// Marks this thread as inside a transaction of the file that has not
    /// begun yet, as the store's is until it takes its first handle in: a call
    /// on the file around the transaction is refused from here on.
    pub(crate) fn mark(&self) -> Result<Mark> {
        self.refuse_when_closed("a transaction")?;
        self.refuse_inside_a_transaction("a transaction", "would wait for the writer the transaction holds")?;
        Ok(Mark(Held::enter(self.address())))
    }

    /// Begins the transaction `mark` announced, which holds the writer alone
    /// until it commits, and rolls back when it is dropped before. `mark` is
    /// read for nothing: it is the proof that this thread said it is inside.
    pub(crate) fn begin(&self, _mark: &Mark) -> Result<Begun<'_>> {
        self.refuse_when_closed("a transaction")?;
        self.refuse_while_polled("a transaction")?;
        if self.is_copy() {
            return Err(a_copy_takes_no_transaction(&self.describe()));
        }
        let queued = self.config.probe.as_ref().and_then(FileProbe::queued);
        let waiting = self.wait_for_the_writer("a transaction")?;
        let connection = self.take_writer();
        drop(waiting);
        let holding = Holding::enter(self.address());
        let waited = queued.map(|queued| queued.elapsed());
        self.refuse_when_unlogged()?;
        execute(&connection, BEGIN).map_err(|error| sql_error(format!("{}: a transaction", self.describe()), error))?;
        let begun =
            Begun { file: self, _holding: holding, connection, hooks: Committed::default(), committed: false, waited };
        begun.tx().settle(Left::Before)?;
        Ok(begun)
    }

    /// Whether this thread holds the file's writer in a transaction, or that
    /// of a file it reads beside others.
    pub(crate) fn held_here(&self) -> bool {
        HELD.with(|held| held.borrow().iter().any(|file| *file == self.address() || self.joins.contains(file)))
    }

    /// Runs `read` on a reader, in one snapshot of the file. A read from inside
    /// a transaction of the file would not see what the transaction wrote: it
    /// fails `Invalid` instead.
    pub(crate) fn read<T>(&self, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.refuse_when_closed("a read")?;
        self.refuse_inside_a_transaction("a read", "would not see what the transaction wrote")?;
        self.readers.read(read)
    }

    /// Gives back to the disk up to `most` bytes of the pages the file held
    /// free at every call of a window that ends by `now`, and says how many
    /// pages it gave back: `vacuum` says which files can, and a file made
    /// before they could is vacuumed once while small.
    pub(crate) fn give_back(&self, most: usize, now: SystemTime) -> Result<u64> {
        if self.is_copy() {
            return Ok(0);
        }
        // read first: a file with nothing to give back commits nothing
        let found = self.read(vacuum::Occupancy::read)?;
        if !found.incremental {
            return if found.free > 0 && self.may_vacuum(&found) { self.vacuum() } else { Ok(0) };
        }
        let pages = lock(&self.unneeded).note(now, found.free).min(found.free_within(most));
        if pages == 0 {
            return Ok(0);
        }
        let given = self.write(most, move |tx| vacuum::give_back(tx, pages))?;
        lock(&self.unneeded).given(given);
        Ok(given)
    }

    /// Runs `work` with every row and page the file's commits free meanwhile
    /// written over with zeros, its own commits and those beside them; then
    /// gives back every free page, which may hold what commits before it
    /// freed whole, and empties the WAL into the file. Once it returns, what
    /// `work` deleted lies in no free page of a file made `incremental` and
    /// no frame of its WAL, and in no free space of a page that one zeroing
    /// in place wrote, as `zero_freed` does.
    ///
    /// A reader that still holds the WAL leaves its frames to the next
    /// checkpoint that empties it, said in the log. A file a node logs keeps
    /// its WAL for the log, which checkpoints it.
    #[cfg(feature = "records")]
    pub(crate) fn zeroing<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        self.refuse_inside_a_transaction("a delete", "would wait for the writer the transaction holds")?;
        self.refuse_while_polled("a delete")?;
        if self.is_copy() {
            return work();
        }
        self.set_on_writer(ZEROED)?;
        let zeroed = Zeroed(self);
        let done = work().and_then(|done| self.give_back_every_page().map(|()| done));
        drop(zeroed);
        if done.is_ok() && logged(&self.capture).is_none() {
            self.empty_wal()?;
        }
        done
    }

    /// Gives back every free page of a file made `incremental`, in one commit.
    #[cfg(feature = "records")]
    fn give_back_every_page(&self) -> Result<()> {
        let found = self.read(vacuum::Occupancy::read)?;
        if !found.incremental || found.free == 0 {
            return Ok(());
        }
        let free = found.free;
        let given = self.write(0, move |tx| vacuum::give_back(tx, free))?;
        lock(&self.unneeded).given(given);
        Ok(())
    }

    /// Sets a pragma of the adapter's own on the writer, between its
    /// commits, as the store's gate lets this thread take it.
    #[cfg(feature = "records")]
    fn set_on_writer(&self, pragma: &str) -> Result<()> {
        self.refuse_when_closed("a delete")?;
        let waiting = self.wait_for_the_writer("a delete")?;
        let writer = self.take_writer();
        drop(waiting);
        let set = writer.prepare_cached(pragma).and_then(|mut set| set.query_row([], |_| Ok(())));
        set.map_err(|error| sql_error(format!("{}: {pragma}", self.describe()), error))
    }

    /// Copies the whole WAL into the file and cuts it to nothing, on the
    /// writer held between its commits.
    #[cfg(feature = "records")]
    fn empty_wal(&self) -> Result<()> {
        self.refuse_when_closed("a checkpoint")?;
        let waiting = self.wait_for_the_writer("a checkpoint")?;
        let writer = self.take_writer();
        drop(waiting);
        let busy = writer.query_row(TRUNCATE, [], |row| row.get::<_, i64>(0));
        let busy = busy.map_err(|error| sql_error(format!("{}: a checkpoint", self.describe()), error))?;
        if busy != 0 {
            tracing::warn!(
                target: "tinystore",
                file = %self.describe(),
                "a reader held the WAL past a delete: its frames go at the next checkpoint that empties it",
            );
        }
        Ok(())
    }

    /// Whether a file made without `auto_vacuum` may be vacuumed now: its
    /// engine asked for files that give pages back, no node logs it, it is
    /// small enough, and no vacuum of it failed since it opened.
    fn may_vacuum(&self, found: &vacuum::Occupancy) -> bool {
        self.config.incremental_vacuum
            && logged(&self.capture).is_none()
            && found.in_use() <= vacuum::VACUUM_UP_TO
            && !self.vacuum_failed.load(Ordering::SeqCst)
    }

    /// Writes the whole file again as one that gives its free pages back,
    /// the writer held meanwhile: a failure is not tried again till the file
    /// opens again.
    fn vacuum(&self) -> Result<u64> {
        self.refuse_inside_a_transaction("a vacuum", "would wait for the writer the transaction holds")?;
        self.refuse_while_polled("a vacuum")?;
        let waiting = self.wait_for_the_writer("a vacuum")?;
        let _writing = self.take_writer();
        drop(waiting);
        // close takes the writer after it refuses new work
        self.refuse_when_closed("a vacuum")?;
        let vacuumed = vacuum::vacuum(&self.path, self.config.busy_timeout);
        if vacuumed.is_err() {
            self.vacuum_failed.store(true, Ordering::SeqCst);
        }
        vacuumed.map_err(|error| error.within(self.describe()))
    }

    /// A number that is another once a connection other than the one that
    /// reads it committed to the file: the writer's, so that the store's own
    /// commits leave it as it was, or, for a file another program writes,
    /// that of `reader`, opened at the first look and kept by the caller. A
    /// node's copy has none, since its home's commits are told as they come.
    #[cfg(feature = "sql")]
    pub(crate) fn data_version(&self, reader: &mut Option<Connection>) -> Result<Option<i64>> {
        self.refuse_when_closed("a look for commits beside the store")?;
        let read = |connection: &Connection| {
            let version = connection.prepare_cached(DATA_VERSION).and_then(|mut read| read.query_row([], |r| r.get(0)));
            version.map(Some).map_err(|error| sql_error(format!("{}: its version", self.describe()), error))
        };
        if self.config.beside {
            if reader.is_none() {
                *reader = Some(connection::open(&self.path, &self.config, Role::Reader)?);
            }
            return reader.as_ref().map_or(Ok(None), read);
        }
        if self.is_copy() {
            return Ok(None);
        }
        read(&self.take_writer())
    }

    /// The file as a snapshot copies it at the store's moment: its writer,
    /// which the moment holds, unless the file is a copy, which its home
    /// writes.
    pub(crate) fn source(&self) -> Result<super::Source> {
        self.refuse_when_closed("a snapshot")?;
        let writer = (!self.is_copy()).then(|| Arc::clone(&self.writer));
        Ok(super::Source {
            path: self.path.clone(),
            writer,
            #[cfg(feature = "sql")]
            descriptor: Some(self.descriptor.clone()),
        })
    }

    /// The writer, once the store's gate lets this thread take it.
    fn take_writer(&self) -> MutexGuard<'_, Connection> {
        if let Some(gate) = &self.config.gate {
            gate.pass();
        }
        lock(&self.writer)
    }

    pub(crate) fn migrate(&self, history: &str, migrations: &[Migration]) -> Result<()> {
        if self.is_copy() {
            return self.check_its_writer_migrated(history, migrations);
        }
        if self.migrated(history, migrations, None)? {
            return Ok(());
        }
        own_work(|| self.transaction(|tx| migrate::apply(tx, history, migrations)))
            .map_err(|error| error.within(self.describe()))
    }

    /// Whether the file holds every step of `history` already: a reader then
    /// answers, and no writer is taken, so that a file which takes no writes,
    /// as an old home's, still opens.
    fn migrated(&self, history: &str, migrations: &[Migration], redo: Option<&str>) -> Result<bool> {
        let compared = self.read(|connection| migrate::compare(connection, history, migrations, redo));
        let compared = compared.map_err(|error| error.within(self.describe()))?;
        self.say_what_lies_beyond(history, &compared.beyond);
        Ok(compared.behind(migrations).is_none())
    }

    /// Says once for the file that a newer program migrated it, each step of
    /// `beyond` additive, and that this one reads and writes it all the same.
    fn say_what_lies_beyond(&self, history: &str, beyond: &[String]) {
        if beyond.is_empty() || self.beyond_said.swap(true, Ordering::Relaxed) {
            return;
        }
        let (file, steps) = (self.describe(), beyond.join(", "));
        tracing::warn!(
            target: "tinystore",
            "{file}: {history}: the file applied {steps}, which this program does not have: additive, so it opens"
        );
    }

    /// The migrations of a file read without its writer are its writer's: a
    /// copy's home, whose steps arrive as pages, or the program that holds
    /// the store a store beside it reads. The file only checks that its
    /// writer applied these steps.
    ///
    /// A step missing from a copy may be on its way: a copy lags its home,
    /// and one whole from a snapshot read as the file was born lacks every
    /// step until the home's first commit arrives. The copy then reaches
    /// where its home stands now and checks again; a step still missing is
    /// the home's to run. Beside its holder, a file a release before wrote
    /// lacks this one's steps until the holder opens its engine.
    fn check_its_writer_migrated(&self, history: &str, migrations: &[Migration]) -> Result<()> {
        let behind = || {
            self.read(|connection| {
                let compared = migrate::compare(connection, history, migrations, None)?;
                self.say_what_lies_beyond(history, &compared.beyond);
                Ok(compared.behind(migrations))
            })
        };
        let mut found = behind();
        if let (Ok(Some(_)), Some(catch_up)) = (&found, &self.config.catch_up)
            && (catch_up.0)().is_ok()
        {
            found = behind();
        }
        let checked = match found {
            Ok(None) => Ok(()),
            Ok(Some(lacking)) => Err(self.lacking(history, lacking)),
            Err(error) => Err(error),
        };
        checked.map_err(|error| error.within(self.describe()))
    }

    /// Why a file read without its writer cannot be read yet, `Unavailable`
    /// till that writer applies the step, and said as the writer is: a store
    /// beside its holder speaks of no copy and no home, since it has none.
    fn lacking(&self, history: &str, lacking: migrate::Behind) -> Error {
        let said = match lacking {
            migrate::Behind::Shipped(name) => format!("{history}: {name} shipped since it was a draft"),
            migrate::Behind::Missing(name) if self.config.beside => format!(
                "{history}: {name} is not applied yet: the program that holds the store applies it when it opens \
                 {history}, unless that program runs an older release"
            ),
            migrate::Behind::Missing(name) => format!("{history}: {name} has not reached this copy from its home yet"),
        };
        Error::new(ErrorKind::Unavailable, said)
    }

    /// Applies migrations as `migrate` does, with foreign keys off while they
    /// run and checked before the commit, as SQLite's procedure for changing a
    /// table asks: with them on, rebuilding a parent table deletes its
    /// children through `on delete cascade`, and nothing says so.
    ///
    /// Before the first step that shipped, `how.keep_a_copy` keeps the file
    /// as it is, for a program of the version before to go back to.
    ///
    /// The newest may be drafts, named `….draft.sql`: the steps that
    /// shipped commit first, and the drafts after them once the file is
    /// copied to `drafts.copy`, unless one is applied already and the copy
    /// was made before it. A draft that changed since refuses the file,
    /// naming `drafts.command`, which asks `drafts.redo`: the file taken back
    /// to the copy, and its drafts applied again. A draft that shipped under
    /// its name without `.draft` has the copy removed.
    ///
    /// A file a node logs or copies takes no draft and keeps no copy: taking
    /// it back would write past the log, and its copies could not follow.
    pub(crate) fn migrate_checked(&self, history: &str, migrations: &[Migration], how: &Migrating<'_>) -> Result<()> {
        self.refuse_when_closed("a migration")?;
        self.refuse_inside_a_transaction("a migration", "would wait for the writer the transaction holds")?;
        self.refuse_while_polled("a migration")?;
        let drafted = migrations.iter().any(|migration| migrate::is_draft(&migration.name));
        if drafted {
            self.refuse_on_a_node(&format!("{history}: a draft"))?;
        }
        if how.keep_a_copy.is_some() {
            self.refuse_on_a_node(&format!("{history}: a copy from before each migration"))?;
        }
        if self.is_copy() {
            return self.check_its_writer_migrated(history, migrations);
        }
        let redo = how.drafts.is_some_and(|drafts| drafts.redo);
        if !redo && self.migrated(history, migrations, how.redo_command())? {
            return Ok(());
        }
        let waiting = self.wait_for_the_writer("a migration")?;
        let connection = self.take_writer();
        drop(waiting);
        let what = || format!("{}: {history}: foreign keys", self.describe());
        // foreign_keys cannot change inside a transaction, so it changes around one.
        execute(&connection, FOREIGN_KEYS_OFF).map_err(|error| sql_error(what(), error))?;
        let applied = own_work(|| self.apply_on(&connection, history, migrations, how));
        let restored = execute(&connection, FOREIGN_KEYS_ON).map_err(|error| sql_error(what(), error));
        applied.map_err(|error| error.within(self.describe())).and(restored)
    }

    /// The steps of `history` the file lacks applied on its writer, held:
    /// those that shipped in one transaction, the drafts in another.
    fn apply_on(
        &self,
        connection: &Connection,
        history: &str,
        migrations: &[Migration],
        how: &Migrating<'_>,
    ) -> Result<()> {
        let (busy, drafts) = (self.config.busy_timeout, how.drafts);
        // a list the open would refuse takes nothing back first
        migrate::check_order(history, migrations)?;
        if let Some(drafts) = drafts.filter(|drafts| drafts.redo)
            && migrate::drafts_applied(connection, history)?
        {
            drafts::take_back(&self.path, &drafts.copy, busy)?;
        }
        let compared = migrate::compare(connection, history, migrations, how.redo_command())?;
        // without a copy to keep, a draft is a step as any other
        let first_draft =
            drafts.and_then(|_| migrations.iter().position(|migration| migrate::is_draft(&migration.name)));
        let drafts_from = first_draft.unwrap_or(migrations.len()).max(compared.applied);
        if let Some(keep) = how.keep_a_copy
            && compared.applied < drafts_from
            && !migrate::is_empty(connection, history)?
        {
            keep(migrations[compared.applied].version)?;
        }
        if compared.applied < drafts_from || !compared.shipped.is_empty() {
            self.transaction_on(connection, None, |tx| {
                migrate::ship(tx, history, &compared.shipped)?;
                migrate::apply_steps(tx, history, &migrations[compared.applied..drafts_from], how.run)?;
                migrate::check_foreign_keys(tx, history)
            })?;
        }
        match (drafts, &migrations[drafts_from..]) {
            (Some(drafts), new) if !new.is_empty() => {
                if !compared.drafts_applied {
                    drafts::keep(&self.path, &drafts.copy, busy)?;
                }
                self.apply_drafts(connection, history, new, how)?;
                let names: Vec<&str> = new.iter().map(|migration| &*migration.name).collect();
                let (file, names, copy) = (self.describe(), names.join(", "), drafts.copy.display());
                tracing::warn!(
                    target: "tinystore",
                    "{file}: applied the drafts {names}; the file before them is {copy}"
                );
                Ok(())
            }
            // no draft is applied and none comes: a copy left from before is no one's
            (Some(drafts), _) if !compared.drafts_applied => drafts::remove(&drafts.copy),
            _ => Ok(()),
        }
    }

    /// Applies `new`, the drafts the file lacks, in a transaction of their own.
    fn apply_drafts(
        &self,
        connection: &Connection,
        history: &str,
        new: &[Migration],
        how: &Migrating<'_>,
    ) -> Result<()> {
        self.transaction_on(connection, None, |tx| {
            migrate::apply_steps(tx, history, new, how.run)?;
            migrate::check_foreign_keys(tx, history)
        })
    }

    /// Refuses `what` in a file a node logs or copies, which goes back to no
    /// earlier copy: that would write past the log, and its copies could not
    /// follow.
    fn refuse_on_a_node(&self, what: &str) -> Result<()> {
        if !self.is_copy() && logged(&self.capture).is_none() {
            return Ok(());
        }
        let refused = format!("{what} in a file a node keeps, whose copies would not follow it back");
        Err(reasons::SQL_WAY_BACK_ON_NODE.error(refused).within(self.describe()))
    }

    /// Takes the file back to `copy`, one kept of it before, its writer held
    /// meanwhile; the copy goes.
    #[cfg(feature = "sql")]
    pub(crate) fn take_back(&self, copy: &Path) -> Result<()> {
        self.refuse_when_closed("a way back")?;
        self.refuse_inside_a_transaction("a way back", "would wait for the writer the transaction holds")?;
        self.refuse_while_polled("a way back")?;
        self.refuse_on_a_node("a way back")?;
        let waiting = self.wait_for_the_writer("a way back")?;
        let _writing = self.take_writer();
        drop(waiting);
        own_work(|| drafts::take_back(&self.path, copy, self.config.busy_timeout))
            .map_err(|error| error.within(self.describe()))
    }

    /// Closes the readers left unused for too long; the store runs it now and
    /// then.
    pub(crate) fn sweep(&self) -> usize {
        let closed = self.readers.sweep();
        if closed > 0 {
            super::memory::give_back();
        }
        closed
    }

    /// The readers the file opens at once at most.
    #[cfg(any(feature = "records", all(test, feature = "search"), all(test, feature = "metrics", feature = "async")))]
    pub(crate) fn readers_at_most(&self) -> usize {
        self.config.readers
    }

    #[cfg(test)]
    pub(crate) fn readers_open(&self) -> usize {
        self.readers.open()
    }

    #[cfg(test)]
    pub(crate) fn readers_waiting(&self) -> usize {
        self.readers.waiting()
    }

    #[cfg(test)]
    pub(crate) fn commits(&self) -> u64 {
        self.group.commits()
    }

    /// The grouped writes queued, the one a leader leads among them.
    #[cfg(test)]
    pub(crate) fn writes_waiting(&self) -> usize {
        self.group.waiting()
    }

    #[cfg(test)]
    pub(crate) fn checkpoints(&self) -> &Checkpoints {
        &self.checkpoints
    }

    /// The writer, held as a commit holds it.
    #[cfg(test)]
    pub(crate) fn hold_writer(&self) -> MutexGuard<'_, Connection> {
        lock(&self.writer)
    }

    /// Refuses new work, answers the writes still queued, closes the readers
    /// and truncates the WAL. A commit under way finishes first.
    pub(crate) fn close(&self) -> Result<()> {
        if self.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.group.close();
        self.readers.close();
        self.checkpoints.stop();
        let connection = lock(&self.writer);
        if let Some(capture) = logged(&self.capture) {
            capture.close().map_err(|error| error.within(format!("{}: its log", self.describe())))?;
        }
        // A truncated WAL leaves the directory as small as its data.
        connection
            .query_row(TRUNCATE, [], |_| Ok(()))
            .map_err(|error| sql_error(format!("{}: its last checkpoint", self.describe()), error))
    }

    /// Closes the file and every connection of it, a read under way waited
    /// for up to `at_most`: says whether none is left, so that Windows lets
    /// the file be removed.
    #[cfg(feature = "sql")]
    pub(crate) fn close_to_remove(&self, at_most: Duration) -> Result<bool> {
        let closed = self.close();
        *lock(&self.writer) = no_writer(&self.describe())?;
        let deadline = Instant::now() + at_most;
        while self.readers.open() > 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        self.descriptor.close();
        closed.map(|()| self.readers.open() == 0)
    }

    fn refuse_when_closed(&self, what: &str) -> Result<()> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(reasons::STORE_CLOSED.error(format!("{}: {what}", self.describe())));
        }
        Ok(())
    }

    /// Notes that this thread waits for the file's writer, when it does from
    /// inside a transaction of another file, and refuses the wait when the
    /// transaction that holds this writer waits, itself or through others,
    /// for a writer this thread holds: neither would ever end.
    fn wait_for_the_writer(&self, what: &str) -> Result<Waiting> {
        if !in_a_transaction() {
            return Ok(Waiting(None));
        }
        let (thread, file) = (thread::current().id(), self.address());
        let mut waits = Waits::lock();
        if waits.closes_a_ring(thread, file) {
            return Err(reasons::TX_DEADLOCK.error(format!(
                "{}: {what} from inside a transaction would wait for the writer of a transaction that waits for this one",
                self.describe()
            )));
        }
        waits.waiting.push((thread, file));
        Ok(Waiting(Some((thread, file))))
    }

    /// Refuses `what`, which takes the writer and waits for its commit, on the
    /// thread that polls an awaited call: a point read runs again on the
    /// store's pool, where the write may wait, and a write's submit fails.
    fn refuse_while_polled(&self, what: &str) -> Result<()> {
        crate::polled::may_wait(|| format!("{}: {what}", self.describe()))
    }

    /// Refuses `what`, a write submitted, in a point read an awaited call
    /// tries in its poll, which may run again on the pool: there it is
    /// submitted once.
    fn refuse_in_a_point_read(&self, what: &str) -> Result<()> {
        if crate::polled::waits_refused() {
            return Err(crate::polled::refused(|| format!("{}: {what} in a point read", self.describe())));
        }
        Ok(())
    }

    fn refuse_inside_a_transaction(&self, what: &str, why: &str) -> Result<()> {
        if !self.held_here() {
            return Ok(());
        }
        Err(reasons::TX_BYPASSED
            .error(format!("{}: {what} from inside a transaction of the file {why}", self.describe())))
    }

    fn address(&self) -> usize {
        self as *const File as usize
    }

    fn describe(&self) -> String {
        self.path.display().to_string()
    }
}

/// This thread inside a transaction of a file, from before it begins.
pub(crate) struct Mark(
    #[cfg_attr(
        any(feature = "kv", feature = "jobs"),
        expect(dead_code, reason = "held for its drop, which lets the thread go")
    )]
    Held,
);

#[cfg(feature = "replication")]
impl Switch {
    /// Whether the file is still open.
    pub(crate) fn is_open(&self) -> bool {
        self.copy.strong_count() > 0
    }

    pub(crate) fn readers(&self) -> Option<Arc<Readers>> {
        self.readers.upgrade()
    }

    /// Makes a copy this node's own while it is open: a writer on the file,
    /// each commit handed to `observer`, the file's log, from now on. The copy's
    /// applier and readers are closed before, and what the applier left in the
    /// WAL is checkpointed first, so that the log takes no frame of it for a
    /// commit of its own.
    pub(crate) fn become_home(&self, observer: Arc<dyn Observe>) -> Result<()> {
        let (Some(held), Some(capture_cell), Some(copy)) =
            (self.writer.upgrade(), self.capture.upgrade(), self.copy.upgrade())
        else {
            return Err(Error::closed(format!("{}: its change of home", self.path.display())));
        };
        let describe = self.path.display().to_string();
        let config = Config { keep_wal: true, ..(*self.config).clone() };
        let mut writer = connection::open(&self.path, &config, Role::Writer)?;
        writer
            .query_row(TRUNCATE, [], |_| Ok(()))
            .map_err(|error| sql_error(format!("{describe}: the copy's last checkpoint"), error))?;
        let capture = Capture::open(&self.path, &mut writer, Arc::clone(&observer), &self.config)?;
        let mut writing = lock(&held);
        *writing = writer;
        observer.writer(Arc::downgrade(&held));
        *capture_cell.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(capture));
        copy.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// Makes this node's file a copy its new home writes, while it is open:
    /// what its log holds made durable, its WAL checkpointed, its writer
    /// closed. Its writes were refused before, so that none waits for a writer
    /// that is gone; one that still reached the group fails on the writer left.
    pub(crate) fn become_copy(&self) -> Result<()> {
        let (Some(held), Some(capture_cell), Some(copy)) =
            (self.writer.upgrade(), self.capture.upgrade(), self.copy.upgrade())
        else {
            return Err(Error::closed(format!("{}: its change of home", self.path.display())));
        };
        let describe = self.path.display().to_string();
        let mut writing = lock(&held);
        // The capture leaves its cell only once closed: one that fails to close
        // keeps the file a home whose commits are logged.
        if let Some(capture) = logged(&capture_cell) {
            capture.close().map_err(|error| error.within(format!("{describe}: its log")))?;
        }
        capture_cell.write().unwrap_or_else(PoisonError::into_inner).take();
        writing
            .query_row(TRUNCATE, [], |_| Ok(()))
            .map_err(|error| sql_error(format!("{describe}: its last checkpoint as a home"), error))?;
        copy.store(true, Ordering::SeqCst);
        *writing = no_writer(&describe)?;
        Ok(())
    }
}

/// The writer of a copy, which nothing of a copy writes through: a database
/// in memory that refuses a write, so that one which reached the group as the
/// file became a copy fails rather than vanish.
fn no_writer(describe: &str) -> Result<Connection> {
    let writer = Connection::open_in_memory().map_err(|error| sql_error(describe, error))?;
    writer.pragma_update(None, "query_only", true).map_err(|error| sql_error(describe, error))?;
    Ok(writer)
}

/// Runs what would write a copy's file in one snapshot of one of its
/// `readers`, as [`File::as_a_copy`] says.
fn on_a_copy<T, E: From<Error>>(
    readers: &Readers,
    describe: &str,
    work: impl FnOnce(&Tx<'_>) -> Result<T, E>,
) -> Result<T, E> {
    let mut outcome = None;
    readers
        .read(|connection| {
            let (committed, no_settlers) = (Committed::default(), Settlers::default());
            outcome = Some(work(&Tx::new(connection, &committed, &no_settlers)));
            Ok(())
        })
        .map_err(|error| error.within(describe))?;
    outcome.expect("the read ran")
}

/// A transaction begun on a file by [`File::begin`].
pub(crate) struct Begun<'f> {
    file: &'f File,
    /// Let go before the writer, so that no wait reads the writer as this
    /// thread's once another thread holds it.
    _holding: Holding,
    connection: MutexGuard<'f, Connection>,
    hooks: Committed,
    committed: bool,
    /// How long it waited for the writer, when it is measured.
    waited: Option<Duration>,
}

impl Begun<'_> {
    pub(crate) fn file(&self) -> &File {
        self.file
    }

    /// The writer inside the transaction.
    pub(crate) fn tx(&self) -> Tx<'_> {
        Tx::new(&self.connection, &self.hooks, &self.file.settlers)
    }

    /// Settles what the calls left, commits, then runs what they asked to
    /// run once it did, the writer still held.
    pub(crate) fn commit(mut self) -> Result<()> {
        refuse_when_rolled_back(&self.connection).map_err(|error| error.within(self.file.describe()))?;
        self.tx().settle(Left::Here)?;
        self.tx().settle(Left::All)?;
        self.committed = true;
        let handed = self.file.commit(&self.connection, self.waited);
        self.hooks.ended(&handed);
        self.file.settlers.ended(&handed);
        let file = self.file;
        drop(self);
        file.checkpoints.run_due();
        handed
    }
}

/// The work of a write, which keeps the value `write` gives in the slot
/// beside it, for its caller to take once the work committed.
fn keeping<T: Send + 'static>(
    write: impl FnOnce(&Tx<'_>) -> Result<T> + Send + 'static,
) -> (Work, Arc<Mutex<Option<T>>>) {
    let slot = Arc::new(Mutex::new(None));
    let filled = Arc::clone(&slot);
    let work: Work = Box::new(move |tx| {
        let value = write(tx)?;
        *lock(&filled) = Some(value);
        Ok(())
    });
    (work, slot)
}

/// The value a committed write kept in its slot.
fn taken<T>(slot: &Mutex<Option<T>>, file: &str) -> Result<T> {
    lock(slot).take().ok_or_else(|| Error::internal(format!("{file}: a write committed without its value")))
}

impl Drop for Begun<'_> {
    fn drop(&mut self) {
        if !self.committed && !self.connection.is_autocommit() {
            let _ = execute(&self.connection, ROLLBACK);
        }
    }
}

/// Why a transaction of a copy is refused: its code reads and decides on the
/// writer, which only the file's home holds, and code is not sent where a
/// write passes on.
pub(crate) fn a_copy_takes_no_transaction(owner: &str) -> Error {
    Error::new(
        ErrorKind::Unavailable,
        format!("{owner}: a transaction holds its file's writer, which a copy has not: run it at the file's home"),
    )
}

/// Refuses what would go on in a transaction that SQLite rolled back whole
/// before its end, as it does for a statement's `or rollback`, a trigger's
/// `raise(rollback)` or a disk that failed mid-statement: nothing of it is in
/// the file, and a statement run now would commit by itself.
pub(crate) fn refuse_when_rolled_back(connection: &Connection) -> Result<()> {
    if !connection.is_autocommit() {
        return Ok(());
    }
    Err(Error::invalid(
        "a statement in the transaction rolled it back, as `or rollback` does: nothing of it is in the file, \
         and it takes no more calls",
    ))
}

/// Whether this thread holds any file's writer in a transaction, or is marked
/// inside one that has not begun yet: what waits there holds a writer too.
pub(crate) fn in_a_transaction() -> bool {
    HELD.with(|held| !held.borrow().is_empty())
}

/// A file's writer this thread holds, from its transaction's start to its end.
struct Held(usize);

impl Held {
    fn enter(file: usize) -> Held {
        HELD.with(|held| held.borrow_mut().push(file));
        Held(file)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        HELD.with(|held| {
            let mut held = held.borrow_mut();
            if let Some(at) = held.iter().rposition(|&file| file == self.0) {
                held.remove(at);
            }
        });
    }
}

/// Which thread holds each file's writer in a transaction, and which file's
/// writer each thread inside a transaction waits for.
///
/// Two transactions that each write the other's file would each wait for the
/// writer the other holds, and neither would ever end. A wait that would
/// close such a ring is refused instead, so that its transaction rolls back
/// and the others go on. A thread outside a transaction holds no writer while
/// it waits, so it closes no ring and is not noted.
static WAITS: Mutex<Waits> = Mutex::new(Waits { holders: Vec::new(), waiting: Vec::new() });

struct Waits {
    /// A file, by address, and the thread that holds its writer in a transaction.
    holders: Vec<(usize, ThreadId)>,
    /// A thread inside a transaction, and the file whose writer it waits for.
    waiting: Vec<(ThreadId, usize)>,
}

impl Waits {
    fn lock() -> MutexGuard<'static, Waits> {
        WAITS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `thread` waiting for the writer of `file` closes a ring: the
    /// thread that holds that writer waits, itself or through others, for a
    /// writer `thread` holds.
    fn closes_a_ring(&self, thread: ThreadId, file: usize) -> bool {
        let mut wanted = file;
        // a ring passes each thread that waits once at most
        for _ in 0..=self.waiting.len() {
            let Some(&(_, holder)) = self.holders.iter().find(|(held, _)| *held == wanted) else {
                return false;
            };
            if holder == thread {
                return true;
            }
            let Some(&(_, next)) = self.waiting.iter().find(|(waiter, _)| *waiter == holder) else {
                return false;
            };
            wanted = next;
        }
        false
    }
}

/// This thread holding a file's writer in a transaction, until it is dropped.
struct Holding(usize, ThreadId);

impl Holding {
    fn enter(file: usize) -> Holding {
        let thread = thread::current().id();
        Waits::lock().holders.push((file, thread));
        Holding(file, thread)
    }
}

impl Drop for Holding {
    fn drop(&mut self) {
        let mut waits = Waits::lock();
        if let Some(at) = waits.holders.iter().position(|&held| held == (self.0, self.1)) {
            waits.holders.swap_remove(at);
        }
    }
}

/// This thread, inside a transaction, waiting for a file's writer, until it
/// is dropped; nothing for a thread outside one.
struct Waiting(Option<(ThreadId, usize)>);

impl Drop for Waiting {
    fn drop(&mut self) {
        let Some(waits_for) = self.0 else { return };
        let mut waits = Waits::lock();
        if let Some(at) = waits.waiting.iter().rposition(|&waiting| waiting == waits_for) {
            waits.waiting.remove(at);
        }
    }
}

/// A transaction of its own, rolled back unless it finished.
struct Open<'a> {
    connection: &'a Connection,
    finished: bool,
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        if !self.finished && !self.connection.is_autocommit() {
            let _ = execute(self.connection, ROLLBACK);
        }
    }
}

#[cfg(test)]
#[path = "file_tests.rs"]
mod tests;
