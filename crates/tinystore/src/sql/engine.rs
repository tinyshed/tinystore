use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime};

use super::applying::{Applied, Applying};
use super::changes::Changes;
use super::database::Database;
use super::facts::{Commits, Tables};
use super::fork::Mark;
use super::live::Hub;
use super::log::Readers;
use super::tx::{BOUND, HELD};
use super::visible::Ruled;
use super::way_back::KeptCopies;
use crate::engine::{Claim, Engine, Forked, Guest, Host, SharedFile};
use crate::limits::READER_DATABASES;
use crate::sqlite::{Config, Drafts, File, Migrating, Migration, Settle, Tx};
use crate::sync::lock;
use crate::{Clock, Durability, Error, Memory, Result, Store};

/// The history a database's own migrations are kept under.
const HISTORY: &str = "migrations";

use crate::engine::database_file as file_of;
use crate::engine::{DATABASES, LOCAL};

/// Statements known to write that a database remembers; past them it forgets
/// them all and asks SQLite again.
const WRITES_KEPT: usize = 1024;

/// How often each database closes the readers it has left unused for a minute,
/// as kv and jobs do in their maintenance; a burst of reads otherwise kept
/// every reader it opened, and its memory, for good.
const SWEEP: Duration = Duration::from_secs(60);

/// The store's application databases, by name: one file and one writer each,
/// opened by the first handle and closed with the store.
pub(crate) struct Databases {
    open: Mutex<HashMap<String, Arc<Base>>>,
    /// Those connections that only read opened while no open that writes
    /// held them, each read through a file of its own that claims nothing and
    /// writes nothing: the program's own open still chooses its durability.
    read: Mutex<HashMap<String, Arc<Base>>>,
    /// Those read beside each other, by their names in the order given.
    joined: Mutex<HashMap<String, Arc<Base>>>,
    /// What the commits of each one open tell, by its file. Apart from `open`,
    /// which an open on a node's copy holds while it waits for the file to
    /// come: the thread that applies what the home sent tells these meanwhile,
    /// and would wait for the open that waits for it.
    told: Mutex<HashMap<String, Arc<Commits>>>,
}

/// What an open of a database asks: its name, whether backups take it, the
/// migrations it must have applied and how far its commits go.
pub(crate) struct Opening<'a> {
    pub(crate) name: &'a str,
    pub(crate) backup: bool,
    pub(crate) migrations: Option<Asked>,
    pub(crate) durability: Option<Durability>,
}

/// The migrations an open asks of a database, and the copies it keeps.
pub(crate) struct Asked {
    pub(crate) steps: Vec<Migration>,
    pub(crate) drafts: Drafts,
    /// The copies from before a migration that are kept, the newest so many.
    pub(crate) copies: Option<usize>,
}

impl<'a> Opening<'a> {
    /// An open that asks nothing of the file but that it opens.
    pub(super) fn as_it_is(name: &'a str, backup: bool) -> Opening<'a> {
        Opening { name, backup, migrations: None, durability: None }
    }
}

/// One application database: `sql/<name>.db`, or `local/<name>.db` for one
/// no backup takes, its writer and its readers, and the buckets and queues
/// kept in its file.
pub(crate) struct Base {
    pub(crate) name: String,
    /// Whether backups take it: its file lies in `sql/`, and in `local/` when not.
    pub(crate) backup: bool,
    pub(crate) shared: Arc<SharedFile>,
    clock: Arc<dyn Clock>,
    /// The store's memory, which a call's rows hold while it holds them.
    pub(crate) memory: Arc<Memory>,
    /// Statements known to write, by their text. SQLite says whether one
    /// writes when it compiles it, and a read call sends those to the writer.
    writes: Mutex<HashSet<String>>,
    /// What its statements do, and which tables its commits write.
    pub(crate) commits: Arc<Commits>,
    /// The statements followed for whoever reads their changes.
    pub(crate) live: Arc<Hub>,
    /// Who waits for the next entry of its logs.
    pub(crate) readers: Readers,
    /// The tables a handle gave a rule of who sees their rows.
    pub(crate) ruled: Ruled,
    durability: Durability,
    /// The databases it reads beside each other, where it is no database of
    /// its own: it keeps them open, and takes no write.
    joins: Vec<Arc<Base>>,
    /// What the file says of itself where it is a fork.
    pub(super) fork: Option<Mark>,
    /// Held by the database that writes its file; one read through a file
    /// of its own holds none, nor one that was dropped.
    claim: Mutex<Option<Claim>>,
}

impl Databases {
    /// The store's databases, opened with the first, their idle readers swept
    /// on the store's background thread.
    pub(crate) fn of(store: &Store) -> Result<Arc<Databases>> {
        store.engine(|store| {
            let databases = Arc::new(Databases {
                open: Mutex::default(),
                read: Mutex::default(),
                joined: Mutex::default(),
                told: Mutex::default(),
            });
            let weak = Arc::downgrade(&databases);
            store.every("sql: idle readers", SWEEP, move || {
                if let Some(databases) = weak.upgrade() {
                    databases.sweep();
                }
                Ok(())
            })?;
            let weak = Arc::downgrade(&databases);
            store.every("sql: undos past their time", SWEEP, move || {
                weak.upgrade().map_or(Ok(()), |databases| databases.expire_undos())
            })?;
            databases.end_forks(store);
            let (weak, of) = (Arc::downgrade(&databases), store.downgrade());
            store.every("sql: forks past their time", SWEEP, move || {
                if let (Some(databases), Some(store)) = (weak.upgrade(), of.upgrade()) {
                    databases.end_forks(&store);
                }
                Ok(())
            })?;
            let weak = Arc::downgrade(&databases);
            store.every("sql: logs past their time", SWEEP, move || {
                weak.upgrade().map_or(Ok(()), |databases| databases.expire_logs())
            })?;
            Ok(databases)
        })
    }

    /// Takes out what each open database's logs keep no longer.
    pub(crate) fn expire_logs(&self) -> Result<()> {
        let open: Vec<Arc<Base>> = lock(&self.open).values().cloned().collect();
        open.into_iter().try_for_each(|base| {
            let shown = base.describe();
            Database::over(base).expire_logs().map_err(|error| error.within(shown))
        })
    }

    /// Closes each database's readers unused for long enough.
    fn sweep(&self) {
        let mut open: Vec<Arc<Base>> = lock(&self.open).values().cloned().collect();
        open.extend(lock(&self.read).values().cloned());
        open.extend(lock(&self.joined).values().cloned());
        for base in open {
            base.file().sweep();
        }
    }

    /// Takes out each open database's undos whose time ran out.
    pub(crate) fn expire_undos(&self) -> Result<()> {
        let open: Vec<Arc<Base>> = lock(&self.open).values().cloned().collect();
        open.into_iter().try_for_each(|base| {
            let shown = base.describe();
            Database::over(base).expire_undos().map_err(|error| error.within(shown))
        })
    }

    /// The database `name`, opened when it is not, after `migrations` are
    /// applied and checked; one already open applies what it lacks of them.
    /// Its commits go as far as `durability` says, or the store's options
    /// where it says nothing; a file has one, so one already open refuses
    /// another. Its file lies where `backup` says, and a name whose file lies
    /// in the other folder, open or not, is refused.
    pub(crate) fn open(&self, store: &Store, asked: Opening<'_>) -> Result<Arc<Base>> {
        self.open_applying(store, asked).map(|(base, _)| base)
    }

    /// [`open`](Self::open), and the migrations it applied.
    pub(crate) fn open_applying(&self, store: &Store, asked: Opening<'_>) -> Result<(Arc<Base>, Vec<Applied>)> {
        let Opening { name, backup, migrations, durability } = asked;
        let mut open = lock(&self.open);
        if let Some(base) = open.get(name) {
            let base = Arc::clone(base);
            drop(open);
            if base.backup != backup {
                return Err(Error::invalid(lies_elsewhere(name, backup)));
            }
            if let Some(asked) = durability.filter(|asked| *asked != base.durability) {
                let opened = base.durability;
                return Err(crate::reasons::STORE_OPENED_OTHERWISE
                    .error(format!("open with durability {opened}, and asked for {asked}")));
            }
            let Some(asked) = migrations else { return Ok((base, Vec::new())) };
            let migrated = migrate(store, (name, backup), base.file(), &asked, &base.shared.guests());
            // drafts taken back to their copy put the file's rows back beside its writer
            base.commits.tell(&Tables::Every);
            return Ok((base, migrated?));
        }
        refuse_the_other_folder(store, name, backup)?;
        let claim = store.claim(&file_in(name, backup))?;
        let config = config(durability.or(store.durability()));
        let durability = config.durability;
        let (file, fork) = self.open_file(store, (name, backup), &config)?;
        let applied = match &migrations {
            Some(asked) => migrate(store, (name, backup), &file, asked, &[])?,
            None => Vec::new(),
        };
        let base = Base { claim: Mutex::new(Some(claim)), backup, ..Base::opened(store, name, file, durability) };
        let base = Arc::new(base.forked(fork));
        lock(&self.told).insert(file_in(name, backup), Arc::clone(&base.commits));
        open.insert(name.to_owned(), Arc::clone(&base));
        Ok((base, applied))
    }

    /// The database `name` while an open that writes holds it.
    pub(super) fn opened(&self, name: &str) -> Option<Arc<Base>> {
        lock(&self.open).get(name).cloned()
    }

    /// Forgets `base`, which is being dropped, and closes what reads its file
    /// beside it, so that nobody is given it again.
    pub(super) fn forget(&self, base: &Arc<Base>) {
        lock(&self.open).retain(|_, held| !Arc::ptr_eq(held, base));
        lock(&self.told).remove(&file_in(&base.name, base.backup));
        let mut reading: Vec<Arc<Base>> = lock(&self.read).remove(&base.name).into_iter().collect();
        lock(&self.joined).retain(|_, joined| {
            let reads_it = joined.joins.iter().any(|held| Arc::ptr_eq(held, base));
            if reads_it {
                reading.push(Arc::clone(joined));
            }
            !reads_it
        });
        for beside in reading {
            beside.stop();
            if let Err(error) = beside.file().close() {
                let beside = beside.describe();
                tracing::debug!(target: "tinystore", %error, "{beside}: closed as a database it reads was dropped");
            }
        }
    }

    /// The database `name` as the store holds it, for a connection that may
    /// only read: the one an open that writes holds, or else one read through
    /// a file of its own, as a store beside its holder reads it, which claims
    /// nothing, binds no durability and applies no migration, so that the
    /// program's own open after it chooses them. A file the store does not
    /// hold is `NotFound` rather than made.
    #[cfg(feature = "wire")]
    pub(crate) fn open_as_it_is(&self, store: &Store, name: &str, backup: bool) -> Result<Arc<Base>> {
        let found = |base: &Arc<Base>| match base.backup == backup {
            true => Ok(Arc::clone(base)),
            false => Err(Error::invalid(lies_elsewhere(name, backup))),
        };
        if let Some(base) = lock(&self.open).get(name) {
            return found(base);
        }
        let mut read = lock(&self.read);
        if let Some(base) = read.get(name) {
            return found(base);
        }
        refuse_the_other_folder(store, name, backup)?;
        let config = config(store.durability());
        let durability = config.durability;
        let file = store.open_to_read(&file_in(name, backup), config)?;
        let fork = Mark::of_file(&file)?;
        let base = Base { backup, ..Base::opened(store, name, file, durability) };
        let base = Arc::new(base.forked(fork));
        read.insert(name.to_owned(), Arc::clone(&base));
        Ok(base)
    }

    /// `databases` read beside each other, through connections of their own:
    /// the same ones for the same databases in the same order, however often
    /// a program asks.
    pub(crate) fn join(&self, store: &Store, databases: Vec<Arc<Base>>) -> Result<Arc<Base>> {
        let names: Vec<&str> = databases.iter().map(|base| base.name.as_str()).collect();
        let name = names.join(", ");
        check_joined(&names).map_err(|error| error.within(described(&name)))?;
        let mut joined = lock(&self.joined);
        let same = |held: &Arc<Base>| held.joins.iter().zip(&databases).all(|(held, asked)| Arc::ptr_eq(held, asked));
        if let Some(base) = joined.get(&name).filter(|held| same(held)) {
            return Ok(Arc::clone(base));
        }
        let files: Vec<(&str, &File)> = databases.iter().map(|base| (base.name.as_str(), base.file())).collect();
        let config = config(store.durability());
        let durability = config.durability;
        let file = File::open_joined(&name, &files, config)?;
        let base = Arc::new(Base { joins: databases, ..Base::opened(store, &name, file, durability) });
        joined.insert(name, Arc::clone(&base));
        Ok(base)
    }
}

/// Refuses names a connection cannot attach together, or as a schema.
fn check_joined(names: &[&str]) -> Result<()> {
    if names.is_empty() {
        return Err(Error::invalid("a reader reads one database at least, and none was given"));
    }
    if names.len() as u64 > READER_DATABASES.bound {
        let refused = format!("a reader of {} databases, and it takes {}", names.len(), READER_DATABASES.bound);
        return Err(READER_DATABASES.refuse(names.len() as u64, refused));
    }
    if let Some(twice) = names.iter().enumerate().find_map(|(at, name)| names[..at].contains(name).then_some(name)) {
        return Err(Error::invalid(format!("{twice} is given twice")));
    }
    if names.contains(&TEMPORARY) {
        return Err(Error::invalid(
            "SQLite calls a connection's temporary tables `temp`, so no database beside others is",
        ));
    }
    Ok(())
}

/// The schema of every connection's own temporary tables.
const TEMPORARY: &str = "temp";

impl Engine for Databases {
    /// Ends every live query's changes and every log's tail, before a file
    /// they read closes.
    fn stop(&self) {
        let mut open: Vec<Arc<Base>> = lock(&self.open).values().cloned().collect();
        open.extend(lock(&self.read).values().cloned());
        open.iter().for_each(|base| base.stop());
    }

    /// Closes every database; the first that fails is the error, and the
    /// others close either way.
    fn close(&self) -> Result<()> {
        // first, so that a database's last checkpoint finds no reader of its file
        let mut open: Vec<Arc<Base>> = lock(&self.joined).drain().map(|(_, base)| base).collect();
        open.extend(lock(&self.open).drain().map(|(_, base)| base));
        open.extend(lock(&self.read).drain().map(|(_, base)| base));
        let mut first_failure = None;
        for base in open {
            if let Err(error) = base.file().close() {
                first_failure.get_or_insert(error.within(base.describe()));
            }
        }
        first_failure.map_or(Ok(()), Err)
    }

    /// A commit of its home reached a copy: which tables it wrote is not
    /// known here.
    fn applied(&self, file: &str) {
        let told = lock(&self.told).get(file).cloned();
        if let Some(commits) = told {
            commits.tell(&Tables::Every);
        }
    }

    /// Names each database open that backups take, the buckets and queues it
    /// keeps with it; one in `local/` is left out, file and all.
    fn snapshot(&self) -> Result<crate::engine::Copying<'_>> {
        let open: Vec<Arc<Base>> = lock(&self.open).values().filter(|base| base.backup).cloned().collect();
        let mut copying = crate::engine::Copying::default();
        for base in &open {
            copying.files.extend(crate::engine::to_copy(base.file(), &file_of(&base.name), "sql")?.files);
        }
        Ok(copying)
    }
}

impl Base {
    /// The database `name` in `file`, its commits going as far as
    /// `durability` says, holding no claim yet.
    fn opened(store: &Store, name: &str, file: File, durability: Durability) -> Base {
        let changes = Arc::new(Changes::new(store.clock(), Arc::clone(store.memory())));
        file.settle_with(Arc::downgrade(&changes) as Weak<dyn Settle>);
        Base {
            name: name.to_owned(),
            backup: true,
            shared: Arc::new(SharedFile::new(file, format!("sql {name}"), store)),
            clock: store.clock(),
            memory: Arc::clone(store.memory()),
            writes: Mutex::new(HashSet::new()),
            commits: Arc::new(Commits::new(changes)),
            live: Arc::default(),
            readers: Readers::default(),
            ruled: Ruled::default(),
            durability,
            joins: Vec::new(),
            fork: None,
            claim: Mutex::default(),
        }
    }

    /// The database as the fork `mark` says it is, and as it was without one.
    fn forked(self, mark: Option<Mark>) -> Base {
        if let Some(mark) = &mark {
            self.shared.is_a_fork(Forked { sealed_as: described(&mark.of), runs_jobs: mark.runs_jobs });
        }
        Base { fork: mark, ..self }
    }

    /// Ends its live queries' changes and its logs' tails.
    pub(super) fn stop(&self) {
        self.live.close();
        self.readers.close();
    }

    pub(super) fn durability(&self) -> Durability {
        self.durability
    }

    /// Gives back the name of a database that was dropped, whoever holds a
    /// handle of it still.
    pub(super) fn let_go(&self) {
        drop(lock(&self.claim).take());
    }

    /// The databases it reads beside each other, by name; none for a
    /// database of its own.
    pub(crate) fn joins(&self) -> Vec<&str> {
        self.joins.iter().map(|base| base.name.as_str()).collect()
    }

    /// Refuses a write of what reads several databases.
    pub(crate) fn takes_writes(&self) -> Result<()> {
        if self.joins.is_empty() {
            return Ok(());
        }
        Err(Error::invalid("a reader of several databases only reads: write each through its own"))
    }

    pub(crate) fn file(&self) -> &File {
        self.shared.file()
    }

    pub(crate) fn now(&self) -> SystemTime {
        self.clock.now()
    }

    pub(crate) fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock)
    }

    /// Fails once a transaction that started at `started` has held the writer
    /// past its bound, which then rolls back.
    pub(crate) fn within_bound(&self, started: SystemTime) -> Result<()> {
        let held = self.now().duration_since(started).unwrap_or_default();
        if held <= BOUND {
            return Ok(());
        }
        let refused =
            format!("{}: a transaction held the writer {held:?}, past its {BOUND:?}, and rolls back", self.describe());
        Err(HELD.refuse(held.as_millis() as u64, refused))
    }

    pub(crate) fn writes(&self, text: &str) -> bool {
        lock(&self.writes).contains(text)
    }

    /// What reads several databases has no writer to send a write to, and
    /// refuses each as it finds it.
    pub(crate) fn remember_write(&self, text: &str) {
        if !self.joins.is_empty() {
            return;
        }
        let mut writes = lock(&self.writes);
        if writes.len() >= WRITES_KEPT {
            writes.clear();
        }
        writes.insert(text.to_owned());
    }

    pub(crate) fn describe(&self) -> String {
        described(&self.name)
    }

    /// An error of `statement`, named by it and by the database.
    pub(super) fn failed(&self, statement: &super::statement::Sql, error: Error) -> Error {
        error.within(statement.describe()).within(self.describe())
    }
}

/// Applies and checks the migrations an open asks of the database in `file`,
/// whose engines open now are `guests`: each timed, and a copy kept from
/// before the first where the open asks for copies.
fn migrate(
    store: &Store,
    (name, backup): (&str, bool),
    file: &File,
    asked: &Asked,
    guests: &[Guest],
) -> Result<Vec<Applied>> {
    let applying = Applying::of(&described(name));
    let keep = asked.copies.map(|most| {
        let copies = KeptCopies { store, name, backup, most };
        let applying = &applying;
        move |version: u32| copies.keep(version, (file, guests), applying)
    });
    let run = |tx: &Tx<'_>, step: &Migration| applying.run(tx, step);
    let keep_a_copy = keep.as_ref().map(|keep| keep as &dyn Fn(u32) -> Result<()>);
    file.migrate_checked(HISTORY, &asked.steps, &Migrating { drafts: Some(&asked.drafts), keep_a_copy, run: &run })?;
    Ok(applying.into_applied())
}

/// The file a database's name keeps, by its path in the store's directory:
/// `sql/<name>.db`, or `local/<name>.db` for one no backup takes.
pub(crate) fn file_in(name: &str, backup: bool) -> String {
    if backup { file_of(name) } else { format!("{LOCAL}/{name}.db") }
}

/// The folder a database's file lies in: `sql`, or `local` for one no backup
/// takes.
pub(crate) fn folder_of(backup: bool) -> &'static str {
    if backup { DATABASES } else { LOCAL }
}

/// Refuses a database whose file lies in the other folder than the one
/// `backup` asks: a name lives in one folder, and nothing moves it, so a
/// program that changed its mind is told rather than given a second, empty
/// database of the same name. The folder's listing tells, not the file's
/// name, since Windows answers for a device by its name alone.
fn refuse_the_other_folder(store: &Store, name: &str, backup: bool) -> Result<()> {
    match super::database::holds_file(store.dir(), folder_of(!backup), name) {
        true => Err(Error::invalid(lies_elsewhere(name, backup))),
        false => Ok(()),
    }
}

/// Why an open asked another folder than the database's own, naming both:
///
/// ```text
/// local/uploads.db, left out of backups, asked where the database lies in sql/uploads.db, which backups take
/// ```
fn lies_elsewhere(name: &str, backup: bool) -> String {
    let says = |backup: bool| if backup { "which backups take" } else { "left out of backups" };
    let (asked, held) = (file_in(name, backup), file_in(name, !backup));
    format!(
        "{asked}, {}, asked where the database lies in {held}, {}: a name lives in one folder, and nothing moves it",
        says(backup),
        says(!backup)
    )
}

/// The database `name` as an error names it: `sql app`.
pub(super) fn described(name: &str) -> String {
    format!("sql {name}")
}

/// A database's connections: every file's, their cache of prepared statements
/// 128 deep, with room for an application's.
fn config(durability: Option<Durability>) -> Config {
    Config { statements: 128, plans_by_values: true, ..Config::committing(durability) }
}
