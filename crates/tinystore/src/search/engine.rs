//! The search engine: `search.db` in the store's directory, the indexes it
//! holds, and the work that keeps them fast and their settings as asked:
//! packing each head into blocks, purging the documents gone, building
//! again a dictionary of words that fell behind, keeping the clusters of
//! vectors, reading an index again beside itself and dropping what is
//! dropped. A table's indexes keep the same tables in a database's file,
//! beside the program's own, in an engine of their own.
//!
//! ```text
//! set ──► head, a grouped commit ── maintenance ──► blocks, a step a commit
//! search ◄── blocks and head, one snapshot
//! ```

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};

use super::legacy;
use super::open::{Beside, Current, Data, OpenIndex};
use super::read::{self, Answer, Asked, Query};
use super::rebuild;
use super::segments::OPEN_DOCS;
use super::settings::{Changed, Settings, Table, Wanted};
use super::table;
use super::write::{self, Prepared};
use crate::clock::Clock;
use crate::engine::{Claim, Engine, Host, Wake};
use crate::sqlite::{Config, File, Migration, Tx, sql_error};
use crate::sync::lock;
use crate::{Error, ErrorKind, Memory, Result, Store};

pub(super) const MIGRATIONS: &[Migration] = &[
    Migration::of(1, "0001_schema.sql", include_str!("migrations/0001_schema.sql")),
    Migration::of(2, "0002_segments.sql", include_str!("migrations/0002_segments.sql")),
    Migration::of(3, "0003_keys.sql", include_str!("migrations/0003_keys.sql")),
    Migration::of(4, "0004_synonyms.sql", include_str!("migrations/0004_synonyms.sql")),
    Migration::of(5, "0005_aliases.sql", include_str!("migrations/0005_aliases.sql")),
];

/// search's file in the store's directory.
pub(crate) const FILE: &str = "search.db";
/// Steps of writing a release's lists again into base segments a pass of
/// maintenance takes at most: about eight million postings.
const CONVERT_STEPS: usize = 16;
/// The WAL's frames at which a commit of a large search.db asks for a
/// checkpoint at most: a set of a thousand passages writes some 2,000
/// frames, and a checkpoint after each copied the keys' pages every set
/// rewrites again each time; one after 16,000, 64 MiB, copies them once for
/// several. A build of MS MARCO's first million passages took 51 s rather
/// than 58 so, and wrote 6.8 GB rather than 8.1.
const CHECKPOINT_AT: u32 = 16_000;
/// What a pass gives back at most of the pages the file holds free: a page
/// given back writes a few, so a pass's commit stays a few MiB.
const GIVE_BACK: usize = 4 << 20;
/// How often maintenance looks for work, unless a set wakes it sooner.
const MAINTENANCE: Duration = Duration::from_secs(10);
/// The bytes of JSON an awaited set makes the words of in its poll, on the
/// executor's thread. Making them takes time in proportion to the bytes, so
/// a larger set, a `set_many` of many documents above all, makes them on the
/// store's pool.
#[cfg(feature = "async")]
const ANALYZED_IN_A_POLL: usize = 4 << 10;

const WRITE_SETTINGS: &str = "update _tinystore_search_indexes set settings = ?2 where id = ?1";
const COUNT_DOCUMENTS: &str = "select documents from _tinystore_search_indexes where id = ?1";
const READ_VALUE: &str = "select value from _tinystore_search_docs where index_id = ?1 and id = ?2";

pub(crate) struct Search {
    pub(crate) file: Arc<File>,
    /// What search tells the store's own metrics.
    probe: Arc<crate::probe::Probe>,
    /// What the log calls a file another engine lends: `sql app`.
    pub(super) lent_by: Option<String>,
    pub(super) memory: Arc<Memory>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) indexes: Mutex<HashMap<String, Arc<OpenIndex>>>,
    /// The store, for the writes a copy passes to its home, and the async
    /// API's handles made from blocking ones.
    #[cfg(any(feature = "replication", feature = "async"))]
    store: crate::store::WeakStore,
    /// Held by a pass of maintenance, so that two never pack the same head.
    maintaining: Mutex<()>,
    wake: OnceLock<Wake>,
    /// Rows a settle set since maintenance last packed, and the indexes it
    /// set them in, which maintenance keeps whether or not this process
    /// opened them. A settle runs on the writer, so these are all it holds.
    table_sets: AtomicU64,
    reached: Mutex<HashSet<String>>,
    /// The keys of rows searches of a table's index met gone, by the index's
    /// name, which maintenance takes out of it: SQLite removes the row a
    /// `replace` takes the place of without the trigger that would say so.
    pub(super) gone_rows: Mutex<Vec<(String, rusqlite::types::Value)>>,
    _claim: Option<Claim>,
}

/// What one pass of maintenance did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Maintenance {
    /// Postings merges packed into blocks.
    pub packed: u64,
    /// Documents gone taken out of the blocks.
    pub purged: u64,
}

impl Engine for Search {
    /// Closes search.db; a database's file is the database's to close.
    fn close(&self) -> Result<()> {
        if self.lent_by.is_some() {
            return Ok(());
        }
        self.file.close()
    }

    /// Names search.db; a table's indexes are copied with their database.
    fn snapshot(&self) -> Result<crate::engine::Copying<'_>> {
        if self.lent_by.is_some() {
            return Ok(crate::engine::Copying::default());
        }
        crate::engine::to_copy(&self.file, FILE, "search")
    }
}

/// The search engines kept in the store's databases' files, which
/// [`maintain`](super::maintain) reaches as it does search.db.
#[derive(Default)]
pub(crate) struct InFiles(Mutex<Vec<Weak<Search>>>);

impl Engine for InFiles {
    fn close(&self) -> Result<()> {
        Ok(())
    }
}

impl InFiles {
    pub(crate) fn of(store: &Store) -> Result<Arc<InFiles>> {
        store.engine(|_| Ok(Arc::new(InFiles::default())))
    }

    #[cfg(feature = "sql")]
    pub(crate) fn keep(&self, search: &Arc<Search>) {
        lock(&self.0).push(Arc::downgrade(search));
    }

    pub(crate) fn engines(&self) -> Vec<Arc<Search>> {
        lock(&self.0).iter().filter_map(Weak::upgrade).collect()
    }
}

impl Search {
    /// The store's search engine, opened by its first index: its file
    /// claimed and migrated, its maintenance on the store's schedule.
    pub(crate) fn of(store: &Store) -> Result<Arc<Search>> {
        store.engine(|store| {
            let claim = store.claim(FILE)?;
            // A dropped index, a purge and a rebuild free pages the file gives back.
            let config = Config {
                incremental_vacuum: true,
                checkpoint_at: CHECKPOINT_AT,
                ..Config::committing(store.durability())
            };
            let file = Arc::new(store.open_file(claim.name(), config)?);
            Search::start(store, file, None, Some(claim))
        })
    }

    /// Makes search's tables in `file` when it has none, and starts its
    /// maintenance on the store's schedule.
    pub(super) fn start(
        store: &Store,
        file: Arc<File>,
        lent_by: Option<String>,
        claim: Option<Claim>,
    ) -> Result<Arc<Search>> {
        file.migrate("search", MIGRATIONS)?;
        let tasks = lent_by.as_ref().map_or_else(|| "search".to_owned(), |owner| format!("search in {owner}"));
        let search = Arc::new(Search {
            file,
            probe: Arc::clone(store.probe()),
            lent_by,
            memory: Arc::clone(store.memory()),
            clock: store.clock(),
            indexes: Mutex::default(),
            #[cfg(any(feature = "replication", feature = "async"))]
            store: store.downgrade(),
            maintaining: Mutex::default(),
            wake: OnceLock::new(),
            table_sets: AtomicU64::new(0),
            reached: Mutex::default(),
            gone_rows: Mutex::default(),
            _claim: claim,
        });
        let sampler: std::sync::Weak<dyn crate::probe::Sample> = Arc::downgrade(&search) as std::sync::Weak<Search>;
        store.probe().sampled(sampler);
        // A copy's packing and purges are its home's, and reach it as pages:
        // each turn asks, since a file's home may move while it is open.
        let weak = Arc::downgrade(&search);
        let wake = store.every(&format!("{tasks}: maintenance"), MAINTENANCE, move || {
            weak.upgrade().filter(|search| search.file.takes_upkeep()).map_or(Ok(()), |search| {
                // a burst of reads otherwise keeps its readers open for good
                search.file.sweep();
                search.maintain(false).map(drop)
            })
        })?;
        let _ = search.wake.set(wake);
        Ok(search)
    }

    /// Whether the store's thread runs maintenance; without background work
    /// the program does, and a wait for a rebuild runs it itself.
    pub(super) fn runs_in_background(&self) -> bool {
        self.wake.get().is_some_and(crate::schedule::Wake::runs)
    }

    /// Counts a row a settle set in the index `name`, which maintenance
    /// then keeps, and wakes it once a segment's worth wait.
    pub(crate) fn table_set(&self, name: &str) {
        let mut reached = lock(&self.reached);
        if !reached.contains(name) {
            reached.insert(name.to_owned());
        }
        drop(reached);
        if self.table_sets.fetch_add(1, Ordering::Relaxed) + 1 == OPEN_DOCS {
            self.wake();
        }
    }

    /// Opens the index `name`, made the first time, with the settings
    /// `wanted`; an index that holds others is changed to them, and read
    /// again beside itself where they need it, or where `reindex` asks.
    pub(crate) fn open_index(&self, name: &str, wanted: &Wanted, reindex: bool) -> Result<Arc<OpenIndex>> {
        check_name(name)?;
        wanted.check()?;
        let mut indexes = lock(&self.indexes);
        let mut made = false;
        let open = match indexes.get(name) {
            Some(open) => Arc::clone(open),
            None => {
                let current = match self.file.read(|connection| rebuild::read_current(connection, name))? {
                    Some(current) => current,
                    None => {
                        made = true;
                        let settings = Settings::new(wanted);
                        // A table's index's triggers commit with it, so that
                        // the fill it wakes reads no row before its writes are noted.
                        let id = self.file.transaction(|tx| {
                            let id = rebuild::add_index(tx, name, &settings)?;
                            if let Some(followed) = &settings.table {
                                table::begin_fill(tx, id)?;
                                table::follow(tx, name, followed)?;
                            }
                            Ok::<i64, Error>(id)
                        })?;
                        self.wake();
                        Current { serving: Data::new(id, settings), beside: None }
                    }
                };
                let open = Arc::new(OpenIndex::new(name, current));
                indexes.insert(name.to_owned(), Arc::clone(&open));
                open
            }
        };
        drop(indexes);
        open.manual.store(wanted.manual, Ordering::Relaxed);
        self.change(&open, wanted, reindex)?;
        // the table the index serves, which another one asked of it is read
        // beside until it switches in
        if let Some(followed) = open.current().serving.settings.table.clone() {
            self.follow(&open, &followed, made)?;
        }
        self.opened(&open.name)?;
        Ok(open)
    }

    /// Puts a table's index's triggers on its table; when they were missing
    /// from an index it did not make now, as after a migration rebuilt the
    /// table, it reads the table again, said in the log.
    fn follow(&self, open: &OpenIndex, followed: &Table, made: bool) -> Result<()> {
        let id = open.id();
        let again = self.file.transaction(|tx| {
            let missing = table::follow(tx, &open.name, followed)?;
            if missing && !made {
                table::begin_again(tx, id)?;
            }
            Ok::<bool, Error>(missing && !made)
        })?;
        if again {
            tracing::warn!(target: "tinystore", "search {}: its triggers were missing from table {}, as a migration \
                that rebuilds the table leaves it; reading the table again", open.name, followed.name);
            self.wake();
        }
        Ok(())
    }

    /// The store search opened in, while it is open.
    #[cfg(any(feature = "replication", feature = "async"))]
    pub(crate) fn store(&self) -> Result<Store> {
        self.store.upgrade().ok_or_else(|| crate::reasons::STORE_CLOSED.error("the store"))
    }

    /// The index `name` as it is, made by no one: a read connection's, or
    /// what runs the writes a copy passed on.
    #[cfg(any(feature = "wire", feature = "replication"))]
    pub(crate) fn open_existing(&self, name: &str) -> Result<Arc<OpenIndex>> {
        check_name(name)?;
        let mut indexes = lock(&self.indexes);
        if let Some(open) = indexes.get(name) {
            return Ok(Arc::clone(open));
        }
        let Some(current) = self.file.read(|connection| rebuild::read_current(connection, name))? else {
            return Err(Error::invalid("no such index, and a connection that only reads makes none"));
        };
        let open = Arc::new(OpenIndex::new(name, current));
        indexes.insert(name.to_owned(), Arc::clone(&open));
        Ok(open)
    }

    /// Changes an index to `wanted`: what applies at once to its serving
    /// rows and to a rebuild's beside them, and a rebuild begun where the
    /// change needs one that none under way gives; each said in the log.
    fn change(&self, open: &OpenIndex, wanted: &Wanted, reindex: bool) -> Result<()> {
        let mut current = open.change(&self.file);
        let documents = self.file.read(|connection| count(connection, COUNT_DOCUMENTS, current.serving.id))?;
        let changed = current.serving.settings.change(wanted, documents)?;
        let why = rebuild_asked(&changed, wanted, reindex)?;
        let serving = self.changed_data(&current.serving, &changed)?;
        let target = Settings::new(wanted);
        let reads_as_asked = current.beside.as_ref().filter(|b| !b.failed && b.data.settings.reads_as(&target));
        let beside = match (reads_as_asked, why) {
            (Some(beside), _) => Some(self.change_beside(beside, wanted)?),
            (None, Some(why)) => Some(self.begin_beside(open, &current, (target, why))?),
            (None, None) => self.keep_beside(current.serving.id, current.beside.as_ref(), wanted)?,
        };
        for line in &changed.said {
            tracing::info!(target: "tinystore", "search {}: {line}", open.name);
        }
        *current = Arc::new(Current { serving, beside });
        Ok(())
    }

    /// Rows read by changed settings, written to their row when they differ.
    fn changed_data(&self, data: &Data, changed: &Changed) -> Result<Data> {
        if changed.settings == *data.settings {
            return Ok(data.clone());
        }
        let (id, json) = (data.id, changed.settings.to_json());
        self.file.write(json.len(), move |tx| write::execute(tx, WRITE_SETTINGS, (id, json), "write settings"))?;
        Ok(data.with(changed.settings.clone()))
    }

    /// A rebuild under way that no change asks again: a failed one kept to
    /// say why, one that can take `wanted` at once changed, and one that
    /// cannot dropped.
    fn keep_beside(&self, serving: i64, beside: Option<&Beside>, wanted: &Wanted) -> Result<Option<Beside>> {
        let Some(beside) = beside else { return Ok(None) };
        if beside.failed {
            return Ok(Some(beside.clone()));
        }
        match self.change_beside(beside, wanted) {
            Ok(changed) => Ok(Some(changed)),
            Err(error) => {
                tracing::info!(
                    target: "tinystore",
                    %error,
                    "search: a rebuild under way dropped, since the change asks another",
                );
                self.file.transaction(|tx| {
                    rebuild::mark_dropping(tx, beside.data.id)?;
                    table::unfollow(tx, &rebuild::beside_name(serving))
                })?;
                Ok(None)
            }
        }
    }

    /// A rebuild's rows with what of `wanted` applies at once.
    fn change_beside(&self, beside: &Beside, wanted: &Wanted) -> Result<Beside> {
        let documents = self.file.read(|connection| count(connection, COUNT_DOCUMENTS, beside.data.id))?;
        let changed = beside.data.settings.change(wanted, documents)?;
        Ok(Beside { data: self.changed_data(&beside.data, &changed)?, failed: beside.failed })
    }

    /// Sets the documents `documents` makes of the serving rows' settings,
    /// which hold still until they commit, all of them in one commit or
    /// none; a rebuild under way copies them in turn.
    pub(crate) fn set(&self, open: &OpenIndex, documents: impl FnOnce(&Data) -> Result<Vec<Prepared>>) -> Result<()> {
        let current = open.hold();
        open.refuse_dropped()?;
        let prepared = documents(&current.serving)?;
        let count = prepared.len() as u64;
        if count == 0 {
            return Ok(());
        }
        let bytes = prepared.iter().map(Prepared::bytes).sum();
        let known = Arc::clone(&current.serving.kept.known);
        let learned = self.file.write(bytes, move |tx| write::set_knowing(tx, prepared.iter(), &known))?;
        lock(&current.serving.kept.known).learn(learned);
        drop(current);
        self.count_sets(open, count);
        Ok(())
    }

    /// [`set`](Self::set) for an awaited set, which waits for nothing: the
    /// rows held still from the documents' analysis to their commit by a
    /// hold the commit drops on whichever thread it runs, and `done` called
    /// there with the answer. Documents of more than [`ANALYZED_IN_A_POLL`]
    /// bytes as JSON, `json`, are set on the store's pool instead, through
    /// [`elsewhere`], and so are any where a change holds the rows, since the
    /// set waits for it there.
    #[cfg(feature = "async")]
    pub(crate) fn set_then(
        self: &Arc<Self>,
        open: &Arc<OpenIndex>,
        json: usize,
        documents: impl FnOnce(&Data) -> Result<Vec<Prepared>> + Send + 'static,
        done: impl FnOnce(Result<()>) + Send + 'static,
    ) {
        let held = if json <= ANALYZED_IN_A_POLL { open.try_hold_submitted() } else { None };
        let Some(held) = held else {
            let (search, open) = (Arc::clone(self), Arc::clone(open));
            return elsewhere(move || done(search.set(&open, documents)));
        };
        if let Err(dropped) = open.refuse_dropped() {
            return done(Err(dropped));
        }
        let prepared = match documents(&held.current().serving) {
            Ok(prepared) => prepared,
            Err(refused) => return done(Err(refused)),
        };
        let count = prepared.len() as u64;
        if count == 0 {
            return done(Ok(()));
        }
        let bytes = prepared.iter().map(Prepared::bytes).sum();
        let search = Arc::clone(self);
        let known = Arc::clone(&held.current().serving.kept.known);
        let learning = Arc::clone(&known);
        let write = move |tx: &Tx<'_>| write::set_knowing(tx, prepared.iter(), &known);
        self.file.submit(bytes, write, move |written| {
            let open = Arc::clone(held.open());
            drop(held);
            let written = written.map(|learned| {
                search.count_sets(&open, count);
                lock(&learning).learn(learned);
            });
            done(written);
        });
        // a change waiting for the set may now take the lead that its submit handed to the pool
        open.queued();
    }

    /// Counts `count` documents set since maintenance last ran, waking it
    /// once a segment's worth wait, which may make a merge due.
    fn count_sets(&self, open: &OpenIndex, count: u64) {
        let before = open.sets.fetch_add(count, Ordering::Relaxed);
        if before < OPEN_DOCS && before + count >= OPEN_DOCS {
            self.wake();
        }
    }

    /// Deletes the document `id` from the serving rows and a rebuild's beside
    /// them, in one commit; says whether the serving rows held it.
    pub(crate) fn delete(&self, open: &OpenIndex, id: String) -> Result<bool> {
        let current = open.hold();
        open.refuse_dropped()?;
        let deleted = self.file.write(id.len(), deletes(&current, id));
        drop(current);
        deleted
    }

    /// [`delete`](Self::delete) for an awaited delete, which waits for
    /// nothing, as [`set_then`](Self::set_then) sets.
    #[cfg(feature = "async")]
    pub(crate) fn delete_then(
        self: &Arc<Self>,
        open: &Arc<OpenIndex>,
        id: String,
        done: impl FnOnce(Result<bool>) + Send + 'static,
    ) {
        let Some(held) = open.try_hold_submitted() else {
            let (search, open) = (Arc::clone(self), Arc::clone(open));
            return elsewhere(move || done(search.delete(&open, id)));
        };
        if let Err(dropped) = open.refuse_dropped() {
            return done(Err(dropped));
        }
        let bytes = id.len();
        let write = deletes(held.current(), id);
        self.file.submit(bytes, write, move |deleted| {
            drop(held);
            done(deleted);
        });
        open.queued();
    }

    /// The value of the document `id`, as JSON.
    pub(crate) fn get(&self, open: &OpenIndex, id: &str) -> Result<Option<Vec<u8>>> {
        open.refuse_dropped()?;
        let index = open.serving_id()?;
        self.file.read(|connection| {
            let failed = |error| sql_error("read a document", error);
            let mut select = connection.prepare_cached(READ_VALUE).map_err(failed)?;
            select.query_row((index, id), |row| row.get(0)).optional().map_err(failed)
        })
    }

    pub(crate) fn search(&self, open: &OpenIndex, query: Query) -> Result<Answer> {
        self.search_then(open, query, |_, _, _| Ok(())).map(|(answer, ())| answer)
    }

    /// Searches, then runs `then` on its answer in the same snapshot, told
    /// the settings it searched by, as a table's index reads its hits' rows.
    pub(crate) fn search_then<R>(
        &self,
        open: &OpenIndex,
        query: Query,
        then: impl FnOnce(&Connection, &Settings, &Answer) -> Result<R>,
    ) -> Result<(Answer, R)> {
        self.file.read(|connection| {
            let serving = open.current().serving.clone();
            self.search_on(connection, open, &serving, query, then)
        })
    }

    /// Searches each index by its query in one snapshot of the file, so that
    /// no write lands between two of them; one that fails is its own answer
    /// alone, and the snapshot goes on to the next. A cancel or a timeout of
    /// the call is no index's failure: it is looked for before each index, as
    /// a small search may run too few steps to see it, and fails the call.
    pub(crate) fn search_each(&self, asked: Vec<(&OpenIndex, Query)>) -> Result<Vec<Result<Answer>>> {
        self.file.read(|connection| {
            let mut answers = Vec::with_capacity(asked.len());
            for (at, (open, query)) in asked.into_iter().enumerate() {
                super::many::before_group(at);
                crate::cancel::check(|| format!("search index {}", open.name))?;
                let serving = open.current().serving.clone();
                let searched = self.search_on(connection, open, &serving, query, |_, _, _| Ok(()));
                match searched {
                    Err(stopped) if stopped.kind() == ErrorKind::Cancelled => return Err(stopped),
                    searched => answers.push(searched.map(|(answer, ())| answer)),
                }
            }
            Ok(answers)
        })
    }

    /// Searches on the writer of a transaction that holds the file, seeing
    /// what it wrote. The index is read from the transaction's rows, never
    /// from the lock a change of the index holds while it waits for this
    /// writer, and what searches keep is borrowed only as far as no
    /// transaction changes it.
    #[cfg(feature = "sql")]
    pub(crate) fn search_in<R>(
        &self,
        writer: &Connection,
        open: &OpenIndex,
        query: Query,
        then: impl FnOnce(&Connection, &Settings, &Answer) -> Result<R>,
    ) -> Result<(Answer, R)> {
        open.refuse_dropped()?;
        let current = rebuild::read_current(writer, &open.name)?;
        let serving = current.ok_or_else(|| Error::invalid("the index was dropped"))?.serving;
        let serving = Data { kept: Arc::new(open.kept_for_a_transaction(serving.id)), ..serving };
        self.search_on(writer, open, &serving, query, then)
    }

    /// Searches `serving` on `connection`, a reader's snapshot or the writer
    /// of a transaction that holds the file.
    fn search_on<R>(
        &self,
        connection: &Connection,
        open: &OpenIndex,
        serving: &Data,
        query: Query,
        then: impl FnOnce(&Connection, &Settings, &Answer) -> Result<R>,
    ) -> Result<(Answer, R)> {
        open.refuse_dropped()?;
        let started = self.probe.start();
        let asked =
            Asked { index: serving.id, settings: &serving.settings, kept: &serving.kept, memory: &self.memory, query };
        let answer = read::search(connection, asked)?;
        let then = then(connection, &serving.settings, &answer)?;
        if let Some(started) = started {
            self.probe.time("tinystore_search_ms", &[("index", &open.name)], started.elapsed());
        }
        if answer.behind {
            self.wake();
        }
        Ok((answer, then))
    }

    pub(crate) fn wake(&self) {
        if let Some(wake) = self.wake.get() {
            wake.wake();
        }
    }

    /// Packs each index's heads, purges their documents gone, builds again
    /// their dictionaries of words and keeps their clusters when they are
    /// due, for its serving rows and a rebuild's beside them; goes on with
    /// each rebuild, and drops what is dropped. `everything` takes each as
    /// due once it has any work, as a store without background work asks.
    pub(crate) fn maintain(&self, everything: bool) -> Result<Maintenance> {
        let _one = lock(&self.maintaining);
        let mut done = Maintenance::default();
        self.keep_reached()?;
        // One index that fails keeps no other from its maintenance, nor do
        // the rows searches met gone that fail to settle; the first failure
        // is the pass's error, which the scheduler says once, and each index
        // keeps its own for its status until a pass of it passes.
        let mut failed = self.settle_gone_rows().err();
        self.table_sets.store(0, Ordering::Relaxed);
        let indexes: Vec<Arc<OpenIndex>> = lock(&self.indexes).values().cloned().collect();
        // Lists a release before wrote go into their base segments before
        // any merge would join every segment into one.
        self.convert_legacy(everything)?;
        for open in indexes {
            let maintained = self.maintain_one(&open, everything, &mut done);
            open.maintained(&maintained);
            if let Err(error) = maintained {
                failed.get_or_insert(error.within(format!("index {}", open.name)));
            }
        }
        self.drop_rows()?;
        self.file.give_back(GIVE_BACK, self.clock.now())?;
        failed.map_or(Ok(done), Err)
    }

    /// Writes again into base segments, a step a commit, the lists and heads
    /// a release before 0002 wrote, `CONVERT_STEPS` steps a pass unless
    /// `everything`, so that a pass that meets a large file still comes back
    /// to its merges soon.
    fn convert_legacy(&self, everything: bool) -> Result<()> {
        if !self.file.read(legacy::any)? {
            return Ok(());
        }
        let steps = if everything { usize::MAX } else { CONVERT_STEPS };
        for _ in 0..steps {
            if !self.file.transaction(|tx| legacy::convert_step(tx, legacy::CONVERT_POSTINGS))? {
                break;
            }
        }
        Ok(())
    }

    fn maintain_one(&self, open: &OpenIndex, everything: bool, done: &mut Maintenance) -> Result<()> {
        self.fill(open)?;
        let current = open.current();
        for data in current.written() {
            done.packed += self.merge(data, everything)?;
            if data.id == current.serving.id {
                open.sets.store(0, Ordering::Relaxed);
            }
            done.purged += self.purge(data, everything)?;
            self.build_dictionary(data, everything)?;
            self.cluster(open, data, everything)?;
        }
        self.rebuild(open)
    }

    /// Opens, for maintenance, each table's index a settle set rows in that
    /// this process has not opened.
    fn keep_reached(&self) -> Result<()> {
        let names = std::mem::take(&mut *lock(&self.reached));
        for name in &names {
            // Held across the read, as an open holds them, so that a drop
            // that commits meanwhile finds what the read made, and takes it out.
            let mut indexes = lock(&self.indexes);
            if indexes.contains_key(name) {
                continue;
            }
            match self.file.read(|connection| rebuild::read_current(connection, name)) {
                Ok(Some(current)) => {
                    indexes.insert(name.clone(), Arc::new(OpenIndex::new(name, current)));
                }
                Ok(None) => {}
                Err(error) => {
                    drop(indexes);
                    // The names not opened yet wait for the next pass.
                    lock(&self.reached).extend(names.iter().skip_while(|left| *left != name).cloned());
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    /// Reads a table's index's rows the first time, a step a commit, and
    /// wakes whoever waits for it once they are read.
    fn fill(&self, open: &OpenIndex) -> Result<()> {
        if open.current().serving.settings.table.is_none() {
            return Ok(());
        }
        let mut stepped = false;
        while !self.file.transaction(|tx| self.fill_step(tx, &open.name))? {
            stepped = true;
        }
        if stepped {
            open.settle();
        }
        Ok(())
    }
}

/// The write of a delete of the document `id` from the rows `current` holds:
/// says whether the serving rows held it.
fn deletes(current: &Current, id: String) -> impl FnOnce(&Tx<'_>) -> Result<bool> + Send + 'static {
    let indexes: Vec<i64> = current.written().map(|data| data.id).collect();
    move |tx| {
        let mut deleted = Vec::with_capacity(indexes.len());
        for index in indexes {
            deleted.push(write::delete(tx, index, &id)?);
        }
        Ok(deleted.first().copied().unwrap_or(false))
    }
}

/// Runs `work`, which may wait, off the thread that polls an awaited write:
/// on the store's pool inside the write's submit, as `File::submit` answers
/// a copy's write there; here, outside one.
#[cfg(feature = "async")]
pub(crate) fn elsewhere(work: impl FnOnce() + Send + 'static) {
    match crate::polled::lead() {
        Some(lead) => lead(Box::new(work)),
        None => work(),
    }
}

/// Why a change needs an index read again, if it does: a change that needs
/// it to serve what was asked, a field or a filter removed whose keys it
/// drops, or `reindex`'s asking. An index rebuilt by hand refuses the first
/// until `reindex`, and leaves the second for its next rebuild.
fn rebuild_asked(changed: &Changed, wanted: &Wanted, reindex: bool) -> Result<Option<String>> {
    match &changed.rebuild {
        Some(asked) if wanted.manual && !reindex && asked.needed => Err(Error::invalid(format!(
            "{}: the index needs reading again, which an index rebuilt by hand waits for reindex to ask",
            asked.why
        ))),
        Some(_) if wanted.manual && !reindex => Ok(None),
        Some(asked) => Ok(Some(asked.why.clone())),
        None if reindex => Ok(Some("read again as reindex asked".to_owned())),
        None => Ok(None),
    }
}

#[cfg(test)]
impl Search {
    /// Reads search.db in a snapshot, as a search does.
    pub(crate) fn file_read<T>(&self, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.file.read(read)
    }

    /// Writes search.db in a transaction of its own.
    pub(crate) fn file_write<T>(&self, write: impl FnOnce(&crate::sqlite::Tx<'_>) -> Result<T>) -> Result<T> {
        self.file.transaction(write)
    }

    /// Keeps every pass of maintenance waiting while it is held, so that a
    /// test moves a rebuild on itself, with [`rebuild`](Self::rebuild).
    #[cfg(feature = "async")]
    pub(crate) fn hold_maintenance(&self) -> std::sync::MutexGuard<'_, ()> {
        lock(&self.maintaining)
    }

    /// One step of merging an index's segments, as maintenance takes them.
    pub(crate) fn merge_step(&self, open: &OpenIndex, most: usize, all: bool) -> Result<super::merge::Merged> {
        let id = open.id();
        self.file.transaction(|tx| super::merge::step(tx, id, most, all))
    }

    /// Purges what an index has gone now, `most_keys` keys a step, calling
    /// `after` once each step commits.
    pub(crate) fn purge_in_steps(&self, open: &OpenIndex, most_keys: usize, mut after: impl FnMut()) -> Result<()> {
        let id = open.id();
        let mut purge = self.file.read(|connection| super::purge::begin(connection, id))?;
        loop {
            let known = &open.current().serving.kept.known;
            let at = self.file.transaction(|tx| {
                lock(known).clear();
                purge.step(tx, id, most_keys)
            })?;
            after();
            if purge.advance(at) {
                return Ok(());
            }
        }
    }
}

/// A count an index's row or rows give.
pub(crate) fn count(connection: &Connection, sql: &str, index: i64) -> Result<u64> {
    let failed = |error| sql_error("read an index", error);
    let mut select = connection.prepare_cached(sql).map_err(failed)?;
    let count: i64 = select.query_row([index], |row| row.get(0)).map_err(failed)?;
    Ok(count.max(0) as u64)
}

pub(crate) fn check_name(name: &str) -> Result<()> {
    crate::text::check_name("an index's", name)
}

impl crate::probe::Sample for Search {
    /// The documents each open index was set since maintenance last ran.
    fn sample(&self, probe: &crate::probe::Probe) {
        let indexes: Vec<Arc<OpenIndex>> = lock(&self.indexes).values().cloned().collect();
        for index in indexes {
            let sets = index.sets.load(std::sync::atomic::Ordering::Relaxed);
            probe.set("tinystore_search_head_sets", &[("index", &index.name)], sets as f64);
        }
    }
}
