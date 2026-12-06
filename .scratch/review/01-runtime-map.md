# runtime and SQLite adapter: map

As read at commit 3e5ab4b, 18 October 2026.

## What it is

The runtime is the root of the library. `Store` owns one directory through its `LOCK` file and keeps the engine registry (`Host`, `Engine`), the clock, the memory budget, the one background thread, the file-name claims and the shared `Error`. The SQLite adapter under `sqlite/` gives every engine one WAL-mode SQLite file: one writer with grouped commits, a pool of `query_only` readers, checked migrations, an authorizer that refuses given statements, and an optional capture of each commit's pages for replication. `compress/` holds the byte codecs records and metrics share.

It stands on the pinned rusqlite with SQLite bundled (AGENTS, Crates), `std` threads, mutexes and condvars, chacha20poly1305 and sha2 for sealed values, zstd for frames, fst and levenshtein_automata for `typos`, libc for `statvfs`, and tracing for logs.

## Files

Paths are relative to `crates/tinystore/src`. Test files are marked (test).

| File                    | What it holds                                                                                                                                                                 |
|-------------------------|-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| lib.rs                  | module tree, feature gates, the public re-exports                                                                                                                             |
| store.rs                | `Store`, `Options`: open with `LOCK`, `open_beside`, `open_file`, encryption-key access, close, `impl Host for Store`, `WeakStore`                                            |
| engine.rs               | `Engine`, `Host`, `Claim`, `Copied`; `copy_file`, `migrate_in` (what engines use of their store)                                                                              |
| engine/shared.rs        | `SharedFile` (a database's file lent to its guests), `Home`                                                                                                                   |
| error.rs                | `Error`, `ErrorKind` (17 kinds), `Constraint`, `ConstraintKind`, `Result`                                                                                                     |
| clock.rs                | `Clock`, `SystemClock`, `TestClock`, `unix_millis`, `unix_nanos`, crate-only `from_unix_millis`, `millis`                                                                     |
| memory.rs               | `Memory` budget and `Reservation`; `Limit` errors with facts                                                                                                                  |
| schedule.rs             | `Scheduler` (the one background thread) and `Wake`                                                                                                                            |
| durable.rs              | `sync_directory` (fsync a directory; Windows variant)                                                                                                                         |
| encryption.rs           | `EncryptionKey`: key file, XChaCha20-Poly1305 with the place as associated data, key id; `random` (locks)                                                                     |
| key.rs                  | `Key` trait: text or a decimal integer names a key                                                                                                                            |
| space.rs                | `available(path)`: free bytes by statvfs, statfs or GetDiskFreeSpaceExW                                                                                                       |
| transaction.rs          | `Store::tx`, `Tx`, `Transaction` (run, of_store, call), writers `OneFile` and `OfStore`, `TxHandle`, `Ended`, `in_savepoint`                                                  |
| inside.rs               | `Database::bucket`, `queue`, `search_index`, `drop_search_index`, and the row reader: where two engines meet                                                                  |
| inside_tests.rs         | (test) database-kept buckets, queues, transactions, encrypted buckets                                                                                                         |
| typos.rs                | `Dictionary`: nearest words by a Levenshtein automaton over an FST                                                                                                            |
| sqlite/mod.rs           | module notes, `Tx` (writer inside a transaction), `Committed` (hooks a transaction asked to run), re-exports, `#![allow(dead_code, unused_imports)]`                          |
| sqlite/file.rs          | `File`: one SQLite file (writer, group, readers, capture, copy flag); write, submit, transaction, begin, read, migrate, close; `Switch`, `Begun`, `Mark`, thread-local `HELD` |
| sqlite/config.rs        | `Config` (per-connection settings, reader count), `Durability` (full, os), `GroupLimits`                                                                                      |
| sqlite/connection.rs    | `Role`, `open` (pragmas per connection), `copy` (`vacuum into`), `read_copy`, `execute` (own statements only), `sql_error`, `kind_of`                                         |
| sqlite/given.rs         | the authorizer that refuses given statements; the `own!` macro; `given`                                                                                                       |
| sqlite/group.rs         | `Group`: leader-based grouped commits, submitted writes, `Work`, `Done`                                                                                                       |
| sqlite/capture.rs       | `Capture` (WAL hook, hands commits to an `Observe` in order, checkpoints after sync), WAL parsing, `own_work`, `in_the_file`, `Position`, `Commit`                            |
| sqlite/capture_tests.rs | (test) capture: handed once, refused commits, recovery, checkpoints, WAL gaps, copy and home switches                                                                         |
| sqlite/apply.rs         | `Applier`: a copy's writer, pages through `sqlite_dbpage`; `checkpoint_away`                                                                                                  |
| sqlite/readers.rs       | `Readers`: pool of query-only readers, ticketed waiters, fair turns, idle sweep, pause and resume                                                                             |
| sqlite/settle.rs        | `Settle`, `Settlers`, `Left`: engines kept in a file settle inside each transaction                                                                                           |
| sqlite/migrate.rs       | `Migration`, `apply`, `check_applied_by_home`, `check_foreign_keys`, the history table                                                                                        |
| sqlite/pages.rs         | `Pages`, `Snapshot`, `Chunk`: a file's pages by number, in chunks or one snapshot                                                                                             |
| sqlite/constraint.rs    | maps an extended constraint code and its message to facts (constraint, table, columns, name)                                                                                  |
| sqlite/memory.rs        | SQLite's byte counter, glibc `malloc_trim`, page-cache build check; `#![allow(unsafe_code)]`                                                                                  |
| sqlite/mutex.rs         | the mutexes SQLite is given before it starts: spinning then parking locks, a reentrant lock; FFI; `#![allow(unsafe_code)]`                                                    |
| sqlite/prefix.rs        | `TextBytes`, `prefix_end` (the range end of a text prefix)                                                                                                                    |
| sqlite/file_tests.rs    | (test) File: grouped commits, transactions, readers, migrations, durability, mutexes, authorizer, copy and home switch                                                        |
| compress/mod.rs         | module note; declares bits, checksum, frame, varint                                                                                                                           |
| compress/varint.rs      | integer counts, zigzag, `Reader` that bounds every length before taking it                                                                                                    |
| compress/bits.rs        | `BitWriter`, `BitReader` (a word at a time), `pack`, `unpack`, rice codes, `RiceCost`                                                                                         |
| compress/checksum.rs    | `crc32`, `Crc32` (slicing-by-16)                                                                                                                                              |
| compress/frame.rs       | `Zstd`: zstd contexts kept per level and window                                                                                                                               |

## Types and functions

### Store, options, errors, clock, memory (store.rs, error.rs, clock.rs, memory.rs, schedule.rs)

- `pub struct Store { inner: Arc<Inner> }` (store.rs:86). Clones share `Inner`. Closes at `close`, or when the last clone drops (`Drop for Inner`, store.rs:539).
  - `Inner` (store.rs:114) holds: `dir`, `lock: Mutex<Option<File>>` (the `LOCK` file), `clock`, `memory`, `scheduler`, `engines: Mutex<Vec<Arc<dyn Engine>>>` (attach order), `open: Mutex<HashMap<TypeId, Arc<dyn Any>>>` (one engine per type), `claims`, `files` (kv.db and jobs.db, for transactions), `durability`, `keep_free`, `encryption_key_file`, `encryption_key` (made lazily), `node` (replication), `beside`, `closed`.
  - `pub fn open(dir: impl AsRef<Path>, options: Options) -> Result<Store>` (store.rs:164)
  - `pub fn open_beside(dir: impl AsRef<Path>) -> Result<Store>` (store.rs:175)
  - `pub fn dir(&self) -> &Path` (218), `pub fn is_beside(&self) -> bool` (223), `pub fn now(&self) -> SystemTime` (391), `pub fn clock_moved(&self)` (398), `pub fn memory(&self) -> &Arc<Memory>` (405), `pub fn keep_free(&self) -> u64` (354), `pub fn close(&self) -> Result<()>` (413)
  - `pub fn tx<T, E: From<Error>>(&self, work: impl FnOnce(&Tx<'_>) -> Result<T, E>) -> Result<T, E>` (transaction.rs:57)
  - crate-only: `open_file(&self, name, config: sqlite::Config) -> Result<sqlite::File>` (store.rs:241); `encryption_key()` (362, makes the key) and `encryption_key_there()` (369, never makes it); `clock()` (430); `downgrade()` (434, cfg); `engine_files()` (447); `engines_open()` (454, backup); `log_of`, `node`, `node_notify`, `applied` (299-326, replication); `refuse_when_closed` (464)
- `pub struct Options` (store.rs:21): `memory: Option<u64>`, `clock`, `background: bool`, `durability`, `keep_free: u64` (1 GiB), `encryption_key_file`, `node` (replication). `Default` at store.rs:52.
- `impl Host for Store` (store.rs:472): `engine` (473, looks up or opens under the `open` lock and wraps the opener in `own_work`, 480), `attach` (486), `every` (492), `claim` (497).
- `pub struct Error { kind, what, source, facts }` (error.rs:71). Constructors `new`, `invalid`, `not_found`, `closed`, `limit`, `corrupt`, `internal`, `io(what, source)` (error.rs:127-157); `with_source` (159); `within(outer)` (166); `duplicate(&self)` (173); `fact(&self, name) -> Option<&str>` (192); `constraint(&self) -> Option<Constraint>` (217); `kind()` (228); `what()` (232). crate-only `naming` (184, store) and `facts()` (197, wire).
- `pub enum ErrorKind` (error.rs:8, `non_exhaustive`, 17 variants), `as_str` (41).
- `pub struct Constraint { kind, table, columns, name }` (84); `pub enum ConstraintKind { Unique, PrimaryKey, ForeignKey, Check, NotNull }` (97); `ConstraintKind::as_str` (107), `named` (117).
- `pub trait Clock: Send + Sync { fn now(&self) -> SystemTime }` (clock.rs:9). `SystemClock` (14). `TestClock { now: Mutex<SystemTime> }` (25): `new(start)` (30), `advance(by)` (34), `set(to) -> Result<()>` refuses a step back (39).
- `pub fn unix_millis(time: SystemTime) -> i64` (66), `pub fn unix_nanos` (74). crate-only: `from_unix_millis(millis: i64) -> SystemTime` (83, cfg kv, jobs, metrics; uses `SystemTime` `+` and `-`, which panic on overflow), `millis(span: Duration) -> i64` (92, cfg kv, jobs).
- `pub struct Memory { limit, used: Mutex<u64>, freed: Condvar }` (memory.rs:20). `new(limit) -> Arc<Self>` (27), `limit()` (31), `used()` (35), `bounded()` (41), `try_reserve(self: &Arc<Self>, bytes, what) -> Result<Reservation>` (46), `nothing(self: &Arc<Self>) -> Reservation` (52), `reserve(self: &Arc<Self>, bytes, what, patience) -> Result<Reservation>` (68). Internal: `take_now` (57), `refuse_past_limit` (83), `exhausted` (92), `give_back` (109).
- `pub struct Reservation { memory: Arc<Memory>, bytes }` (128): `bytes()` (134), `grow(&mut self, bytes, what) -> Result<()>` (139), `shrink(&mut self, to)` (146), Drop gives back (154).
- `pub trait Engine: Send + Sync + 'static` (engine.rs:21): `close` (required), `clock_moved`, `applied(file)`, `snapshot(into) -> Result<Vec<Copied>>` (defaults).
- `pub trait Host` (engine.rs:78): `engine` (81), `attach` (84), `every` (90), `claim` (94).
- `pub struct Claim { name, path, release }` (engine.rs:101): `name()`, `path()`; Drop releases the name (121).
- `pub(crate) fn copy_file(file, name, engine, into) -> Result<Copied>` (engine.rs:68). `pub(crate) fn migrate_in(store, file, history, migrations, lent_by) -> Result<()>` (engine.rs:139; five parameters).
- Background work: `pub(crate) struct Scheduler { shared, thread, background }` (schedule.rs:12): `new(background)` (69), `add(&self, name, period, work) -> Result<Wake>` (80), `stop(&self)` (123). `pub struct Wake { shared: Weak<Shared>, id }` (47): `wake(&self)` (53).
- `pub trait Key` (key.rs:8): `text(&self) -> Cow<str>`, implemented for `str`, `String`, `&K` and the twelve integer types.
- `pub(crate) fn sync_directory(dir: &Path) -> io::Result<()>` (durable.rs:8 unix, 15 Windows).
- `pub(crate) fn available(path: &Path) -> io::Result<u64>` (space.rs: 11 unix non-Apple, 28 Apple, 42 Windows, 64 other).

### Transactions and handles (transaction.rs, inside.rs)

- `pub struct Tx<'a> { transaction: &'a Transaction<'a> }` (transaction.rs:66, kv or jobs): `with<'h, H: TxHandle>(&'h self, handle: &'h H) -> H::InTx<'h>` (75). `transaction()` (80, wire and jobs).
- `pub struct Transaction<'t> { writer: &'t dyn Writer, bound: Option<&'t dyn Fn() -> Result<()>>, ended: &'t Ended }` (96). Functions: `run(file, owner, bound, work)` (108, sql; refuses a copy), `of_store(files, work)` (134), `call(&self, work)` (153, one savepoint per call), `after_commit` (174, channels), `takes` (181), `after` (188, jobs), `within_bound` (192).
- `pub trait TxHandle: sealed::Sealed { type InTx<'t>; fn in_tx<'t>(&'t self, tx: &'t Transaction<'t>) -> Self::InTx<'t>; }` (transaction.rs:361). Blanket impl for `&H` (372).
- `trait Writer` (204): `takes` (206), `on` (210), `after_commit` (213). `OneFile { raw, file, owner }` (220; a database's writer). `OfStore { files, begun: RefCell<Option<(Begun, String)>>, marks, early }` (258; the store's writer, begun on the first handle's file): `commit` (270), `takes` (283), `on` (303), `after_commit` (311).
- `Ended` (342): hooks told whether the transaction committed; Drop runs them as "not committed".
- `in_savepoint(raw, work)` (322).
- `impl Database` in inside.rs: `bucket<V: kv::Value>(&self, name) -> BucketBuilder<V>` (20, kv), `queue<V>(&self, name) -> QueueBuilder<V>` (32, jobs), `search_index<T>(&self, name) -> TableIndexBuilder<T>` (63, search), `drop_search_index(&self, name) -> Result<bool>` (71, search). `read_row<T>(connection, select, key)` (79, search) reads a hit's row.

### Engines' shared file (engine/shared.rs)

- `pub(crate) struct SharedFile { file: Arc<File>, owner: String, store: WeakStore, guests: Mutex<HashMap<TypeId, Arc<dyn Any>>> }` (shared.rs:21). `new(file, owner, store: &Store)` (40, sql), `store()` (46, replication and sql), `file()` (50), `owner()` (58), `engine<E: Engine>(&self, open) -> Result<Arc<E>>` (68): get or open the guest engine, attach it to the store.
- `pub(crate) enum Home { Store(Store), Shared(Arc<SharedFile>) }` (shared.rs:92, kv or jobs): where a handle opens.

### Configuration and durability (sqlite/config.rs)

- `pub(crate) struct Config` (config.rs:7): `durability`, `page_size` (4096), `cache_kib` (1024), `readers` (clamp(4, 16) of the core count, 63), `reader_idle` (60 s), `reader_patience` (10 s), `statements` (32), `busy_timeout` (5 s), `group: GroupLimits`, `keep_wal`. `Config::committing(durability: Option<Durability>) -> Config` (50).
- `pub enum Durability { Full, Os }` (config.rs:71), with Display (`full`, `os`, 83) and FromStr (93). Public.
- `pub(crate) struct GroupLimits { writes: usize (1024), bytes: usize (8 MiB), gather: Duration (2 ms) }` (110).

### The file (sqlite/file.rs)

- `pub(crate) struct File { path, writer: Arc<Mutex<Connection>>, group: Group, readers: Arc<Readers>, closed, settlers: Arc<Settlers>, capture: Logged, copy: Arc<AtomicBool>, config: Arc<Config> }` (file.rs:28).
  - `open(path, config) -> Result<Self>` (57); `open_copy(path, config)` (68; the writer is an in-memory connection that refuses writes); `open_observed(path, config, observer: Option<Arc<dyn Observe>>)` (105; creates the directory, opens the writer, `Capture::open` when observed); `switch(&self) -> Switch` (78, replication); `is_copy()` (99); `path()` (139)
  - `write<T, F>(&self, bytes, write: F) -> Result<T>` (156); `submit<T, F, D>(&self, bytes, write, done: D)` (183); `transaction<T, E>(&self, work) -> Result<T, E>` (222); `mark(&self) -> Result<Mark>` (300); `begin(&self, _mark: &Mark) -> Result<Begun<'_>>` (308); `held_here()` (322); `read<T>(&self, read) -> Result<T>` (329); `copy_into(&self, target)` (337); `migrate(&self, history, migrations)` (342); `migrate_checked(...)` (375); `settle_with(&self, Weak<dyn Settle>)` (145); `sweep(&self) -> usize` (400); `readers_open()` (408); `commits()` (417); `close(&self) -> Result<()>` (423)
  - internal: `as_a_copy` (235), `transaction_on` (247), `commit` (271), `refuse_when_unlogged` (290), `migrated` (356), `check_its_home_migrated` (366), `refuse_inside_a_transaction` (446), `address` (456)
- `pub(crate) struct Switch { path, config, writer: Weak, capture: Weak, copy: Weak, readers: Weak }` (file.rs:47, replication): `is_open()` (476), `readers()` (481), `become_home(observer)` (490), `become_copy()` (515).
- `pub(crate) struct Begun<'f> { file, connection: MutexGuard, hooks: Committed, committed }` (file.rs:546): `file()`, `tx()`, `commit(self)` (565). Drop rolls back unless committed (576).
- `pub(crate) struct Mark(Held)` (466); `Held` (601) is the thread-local marker in `HELD`; `Open` (622) is a rollback guard for `transaction_on`.
- `pub(crate) fn a_copy_takes_no_transaction(owner)` (587), `in_a_transaction()` (596).

### Connections and SQL errors (sqlite/connection.rs, given.rs, constraint.rs)

- `pub(crate) enum Role { Writer, Reader }` (connection.rs:13).
- `open(path, config, role) -> Result<Connection>` (connection.rs:20): busy timeout, statement cache, pragmas (`configure_writer` 83, `configure_reader` 101, `configure_shared` 106), `keep_to_its_file` (40: `SQLITE_LIMIT_ATTACHED` 0 and the authorizer).
- `copy(source, target) -> Result<()>` (123): `vacuum into` from a private reader connection. `read_copy<T>(path, read) -> Result<T>` (137): a private read-only connection.
- `execute(connection, sql) -> rusqlite::Result<()>` (146): debug-asserts the statement starts with `OWN`.
- `sql_error(what, error) -> Error` (161); `kind_of(code: ErrorCode) -> ErrorKind` (174).
- `given.rs`: macro `own!` (31); `OWN` (39); `guard(connection)` (70); `given<T>(text, work) -> Result<T>` (76: refuses text that starts with `OWN`, runs `work` with `GIVEN` set, returns the refusal reason); `authorize` (89); `refused` (100).
- `constraint.rs`: `named(error, failure) -> Error` (19); `broken(failure)` (24).

### Grouped commits (sqlite/group.rs)

- `pub(crate) struct Group { queue: Mutex<Queue>, grew: Condvar, limits, commits: AtomicU64, settlers, capture }` (group.rs:52). `Queue { waiting, leading, closed, gathering, expected, last_held, last_ended }` (61). `Write { bytes, for_a_caller, work, done, turn, changed }` (79). `Turn { Waiting, Leading, Answered }` (90).
- `new(limits, settlers, capture)` (104); `commits()` (109); `write(&self, writer, bytes, work: Work) -> Result<()>` (124); `submit(&self, writer, bytes, work, done: Done)` (136); `close(&self)` (147).
- internal: `enqueue` (160), `lead` (179), `gather` (204), `take` (221), `hand_off` (237), `Write::wait_for_turn` (276), `promote` (287), `answer` (297), `take_answer` (311), `answer_all` (338), `answer_in_halves` (355), `commit` (368), `run` (422), `undo` (444).
- `Work = Box<dyn FnOnce(&Tx<'_>) -> Result<()> + Send>` (15); `Done = Box<dyn FnOnce(Result<()>) + Send>` (18).

### Capture and the WAL (sqlite/capture.rs)

- `pub(crate) trait Observe: Send + Sync` (capture.rs:114): `last`, `begin`, `committed(&Commit)`, `gap`, `sync` (required); `writer` and `refuse` (defaults).
- `pub(crate) struct Position { checkpoints: u32, salts: [u32; 2], frame: u32 }` (83): `same_generation`, `followed_by` (97).
- `pub(crate) struct Commit<'a> { position, page_size, size, pages: Vec<(u32, &'a [u8])> }` (103).
- `pub(crate) struct Capture { observer: Arc<dyn Observe>, wal: PathBuf, state: Mutex<State>, broken: AtomicBool }` (164). `State { file, at, checkpointed, restart_expected }` (171).
  - `open(path, writer, observer) -> Result<Capture>` (187); `refuse_a_write(&self)` (198); `arm(&self, answering: bool)` (210); `committed(&self, writer) -> Result<()>` (218); `close(&self)` (237); `hand` (245); `checkpoint_when_long` (274); `recover` (293); `lock` (335).
- `Logged = Arc<RwLock<Option<Arc<Capture>>>>` (capture.rs:149).
- free functions: `own_work<T>(work) -> T` (60), `is_own_work()` (71), `answering()` (76), `in_the_file(&Result<()>) -> bool` (153), `logged(cell) -> Option<Arc<Capture>>` (158), `hook_wal(writer)` (343), `take_wal_end()` (348), `wal_at(path, frame)` (353), `wal_end(path)` (361), `commits_past(path, mark)` (368), `commits_in(path)` (377, reads the whole `-wal`), `wal_of(path)` (402), `remember_the_end` (397, the WAL hook).
- parsing: `Header::parse` (419), `Frame::parse` (457), `Committed` (472, the WAL's recovered commits; not the same type as mod.rs `Committed`), `commit_of` (537), `read_frames` (527), `checksum` (512), `read_header` (521).

### Copies (sqlite/apply.rs, pages.rs)

- `pub(crate) struct Applier { path, durability, connection: Mutex<Option<Connection>>, wal: Mutex<Wal> }` (apply.rs:41). `new(path, durability)` (59); `apply(&self, page_size, size, pages: &[(u32, &[u8])]) -> Result<Position>` (65); `is_long(&self)` (103); `checkpoint(&self)` (110); `close(&self)` (124). internal: `ended` (87), `connection` (128), `write` (187), `open` (166).
- `pub(crate) fn checkpoint_away(path: &Path) -> Result<()>` (146).
- `pub(crate) struct Pages { path, connection }` (pages.rs:27): `open(path) -> Result<Pages>` (49), `begin(&self) -> Result<Snapshot<'_>>` (68), `read(&self, first, count) -> Result<Chunk>` (82; `read_inside` 92). `Snapshot<'a> { pages, size }` (35): `each(&self, FnMut(u32, &[u8])) -> Result<()>` (109). `Chunk { page_size, size, pages: Vec<(u32, Vec<u8>)> }` (41).

### Readers and settlers (sqlite/readers.rs, settle.rs)

- `pub(crate) struct Readers { path, config: Arc<Config>, pool: Mutex<Pool> }` (readers.rs:25); `Pool { idle, open, waiting, handed, tickets, fair_from, closed, paused }` (31).
  - `new` (62); `read<T>(&self, read) -> Result<T>` (69); `sweep(&self) -> usize` (76); `close(&self)` (95); `open(&self) -> usize` (109); `pause(&self, at_most) -> Result<()>` (118, replication); `resume(&self)` (144, replication).
  - internal: `lease` (158), `take` (163), `open_one` (202), `give_back` (206), `discard` (221), `Pool::give` (240), `queue` (252), `leave` (259), `handed_to` (265), `Lease` Drop (284), `snapshot` (301).
- `pub(crate) enum Left { Before, Here }` (settle.rs:22). `pub(crate) trait Settle: Send + Sync { fn settle(&self, tx: &Tx<'_>, left: Left) -> Result<()>; }` (32). `pub(crate) struct Settlers(RwLock<Vec<Weak<dyn Settle>>>)` (41): `add` (44), `run(&self, tx, left)` (48).
- `pub(crate) struct Tx<'a> { connection, committed, settlers }` (mod.rs:55): `new` (62), `settle(&self, left)` (68), `after_commit` (79, channels), `committed()` (83); Deref to Connection (132). `pub(crate) struct Committed(RefCell<Vec<Box<dyn FnOnce()>>>)` (mod.rs:90): `push`, `take`, `mark` (105), `take_back` (110), `append`, `run` (124).

### Migrations (sqlite/migrate.rs)

- `pub(crate) struct Migration { version: u32, name: Cow<str>, sql: Cow<str> }` (migrate.rs:14); `const fn of(version, name, sql)` (22).
- `apply(tx: &Tx<'_>, history, migrations) -> Result<()>` (43): order check, create the history table, check recorded steps, run each new step through `given`, record it.
- `check_applied_by_home(connection, history, migrations) -> Result<()>` (62): Unavailable when a step has not arrived; also used by the home's own probe (file.rs:357).
- `check_foreign_keys(tx, history) -> Result<()>` (80). internal: `check_order` (94), `applied` (114), `check_applied` (124).

### Memory and mutex in SQLite (sqlite/memory.rs, mutex.rs, prefix.rs)

- `memory.rs`: `used() -> i64` (4); `give_back()` (14, glibc `malloc_trim`); `shares_page_cache() -> bool` (30).
- `mutex.rs`: `give()` (176, once per process, `sqlite3_config(SQLITE_CONFIG_MUTEX)`); `given() -> bool` (201). `Lock` (30: `enter` 53, `park_until_entered` 70, `leave` 79), `Reentrant` (89), `Slot` (138), `BY_NUMBER: [Slot; 12]` (168), `alloc` (219), `free` (233), `enter` (239), `try_enter` (244), `leave` (249), `slot` (262).
- `prefix.rs`: `TextBytes<'a>(pub &'a [u8])` (6; binds as text); `prefix_end(prefix: &str) -> Option<Vec<u8>>` (20).

### Codecs (compress/)

- `varint.rs`: `put_count(out, u64)` (7), `put_int(out, i64)` (20), `put_text(out, &str)` (25), `fold(i64) -> u64` (36), `unfold(u64) -> i64` (44). `Reader<'a> { data, broken }` (52): `new` (58), `fail` (62), `byte` (67), `take` (71), `counted` (86), `rest` (96), `remaining` (105), `uvarint` (110), `count(most)` (127), `int` (142), `word` (148), `text(most)` (154), `check` (167), `finish(self)` (172).
- `checksum.rs`: `crc32(&[u8]) -> u32` (7); `Crc32(u32)` (14): `new` (17), `update(self, &[u8]) -> Self` (26), `finish(self) -> u32` (37).
- `frame.rs`: `Zstd { level, window_log, compressor, decompressor }` (8): `new(level)` (20, const), `windowed(level, window_log)` (26, const), `squeeze(&mut self, plain) -> Result<Vec<u8>>` (31), `expand(&mut self, frame, most) -> Result<Vec<u8>>` (46).
- `bits.rs`: `packed_len(count, width)` (6), `pack(out, values, width)` (12), `unpack(data, count, width) -> Vec<u64>` (20; drops `BitReader::short`). `BitWriter` (26): `onto` (33), `write(value, width)` (38), `finish(self)` (50). `BitReader` (61): `of` (69), `read(width)` (75), `refill` (90), `short` (108), `finished` (115). `write_rice(writer, value, k)` (131), `read_rice(reader, k)` (144), `RiceCost` (155): `of(values)` (166), `bits(k)` (180), `cheapest()` (197).

## How a write goes

A single write through an engine's `File` (kv, jobs, search and blobs use this path):

1. `File::write` (sqlite/file.rs:156) refuses a closed file (161) and a call from inside a transaction of this same file on this thread (162, via `held_here`, file.rs:322). A copy goes to `as_a_copy` (164) and is refused there.
2. The closure is wrapped in a `Work` that stores its value in a shared slot (166-172).
3. `Group::write` (group.rs:124) builds a `Write` (`Write::new` 261: `for_a_caller` is `!own_work`) and calls `enqueue` (160). The caller that finds no leader becomes the leader (`queue.leading`, 172); the others call `wait_for_turn` (276).
4. The leader runs `lead` (group.rs:179): takes the writer mutex (181), `gather` (204) waits up to `min(last_held / 4, gather)` for the writes the last commit expected, `take` (221) cuts a batch by count (`writes`, 1024) and bytes (`bytes`, 8 MiB; a heavier write goes alone), reads the capture while holding the writer (185), then calls `commit`.
5. `commit` (group.rs:368): refuses when the capture is broken (377), `BEGIN` (380, `begin immediate`), `settle(Left::Before)` (385), then `run` (422) for each write: SAVEPOINT, the closure and `settle(Left::Here)` under `catch_unwind` (429), then RELEASE, or `undo` (439) which rolls back to the savepoint. Then `capture.arm` (391), `COMMIT` (394). A failed COMMIT rolls back and answers every write `OutcomeUnknown` (410-416).
6. After COMMIT, `Capture::committed` (capture.rs:218) takes the WAL end the hook recorded (219). `hand` (245) reads the new frames from the `-wal` file, builds a `Commit` and passes it to `Observe::committed` (263). `checkpoint_when_long` (274) syncs and checkpoints when 1000 frames have grown. A failure marks the capture `broken` (224-227), and `refuse_a_write` (198) refuses later writes. The hooks run when `in_the_file` says the commit is there (`committed.run()`, group.rs:396).
7. `hand_off` (group.rs:237) records `expected` and `last_held`, then keeps leading for a submitted write at the front, promotes the next waiting caller, or clears `leading`. `answer_all` (338) answers submitted writes through their `done` and wakes callers in two halves (`answer_in_halves` 355).
8. The caller's `take_answer` (311) returns its own result; `File::write` takes the value from the slot (174-176).

A transaction on one file (`File::transaction`, file.rs:222 to `transaction_on`, 247): refuses a closed file and a nested call (223-224), goes to `as_a_copy` for a copy, locks the writer, then `BEGIN` (253), `Held::enter` (254), the `Open` rollback guard (255), `settle(Left::Before)` (258), the work (259), `settle(Left::Here)` (260), `commit` (262, same as step 5-6), hooks (263-265).

A store transaction (`Store::tx`, transaction.rs:57): refuses a closed store (58), collects the store's files (59), and calls `Transaction::of_store` (134). That marks the thread inside each file (`File::mark` 300, `Held`). A handle's call goes through `TxHandle::in_tx`, then `Transaction::call` (153) and `OfStore::on` (303). The first handle's file is begun by `OfStore::takes` (283) and `File::begin` (308: `BEGIN` 315, `settle(Before)` 317). Each call runs in a savepoint (`in_savepoint`, 322). A handle on another file is refused (`takes`, 289 and 293). `OfStore::commit` (270) runs `Begun::commit` (565): `settle(Here)`, `File::commit` (271), hooks.

A migration at engine open: `migrate_in` (engine.rs:139) calls `File::migrate` (342). A copy checks the home's steps (344, `check_its_home_migrated` 366). A home reads `migrated` (346, true when every step is recorded), and otherwise runs `migrate::apply` inside `own_work` (349). sql calls `migrate_checked` (375) instead: foreign keys off (387), apply and `check_foreign_keys` (388-393), foreign keys on (394).

## How a read goes

1. `File::read` (sqlite/file.rs:329) refuses a closed file and a read from inside a transaction of the same file (330-331).
2. `Readers::read` (readers.rs:69) calls `lease` (158) and `take` (163). `take` returns an idle reader (`idle.pop`, 175); opens one when fewer than `readers` are open (179-183, `open_one` 202, `connection::open(Role::Reader)`); or parks on a ticket (`park_timeout`, 197) until a reader is handed to it, failing after `reader_patience` (186-191).
3. `snapshot` (readers.rs:301): `BEGIN` (deferred, own statement), the closure, then `COMMIT` (own statement) ends the snapshot. Decoding happens after this returns (AGENTS: a snapshot covers fetching bytes).
4. `Lease::drop` (284-296): a connection left inside a transaction, or dropped while panicking, is discarded (`discard` 221). Otherwise `give_back` (206) calls `Pool::give` (240): the reader goes to the oldest waiter when a fair turn is due (`FAIR_EVERY`, 1 ms, line 19), else to the idle list, and the first waiter is woken.
5. `sweep` (76) closes readers idle longer than `reader_idle` (60 s) and keeps the most recently used one. Engines call `File::sweep` from their periodic work (kv/engine.rs:296, sql/engine.rs:69, jobs/maintain.rs:61).

Beside a holder (`Store::open_beside`, store.rs:175): `open_file` (243-248) returns `File::open_copy` (file.rs:68), which keeps its writer in memory, so writes are refused and reads see the holder's commits.

## On disk

- `LOCK` (store.rs:571 `take_lock`): opened and locked with `File::try_lock` (581). Released by `Inner::close` (530).
- `encryption.key` (encryption.rs:31): 64 hex digits and a newline, created with `create_new` and mode 0600 on unix (160-169), then fsync'd, and the directory synced (168). Made by `read_or_make` (57) when a non-beside store is asked for a key (store.rs:384). Asked by `Store::encryption_key` for an encrypted bucket that holds nothing sealed yet (kv/engine.rs:185-192). A file named in the options is only read (store.rs:382-383).
- `<name>.db` SQLite files, WAL mode (connection.rs:86 `journal_mode=wal`). `synchronous` is `full` or `normal` from `Durability` (87-90). On macOS `fullfsync` and `checkpoint_fullfsync` are set (92-95). Writer only: `page_size` (85). Every connection: `cache_size` = -cache_kib (115), `foreign_keys=1`, `trusted_schema=0` (107-108), `SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE` when `keep_wal` (109-113), `SQLITE_LIMIT_ATTACHED` = 0 and the authorizer (44-45). Copies and read copies bypass this setup (see report).
- `<name>.db-wal` (capture.rs parsing): header of 32 bytes. The first word is the magic `0x377f0682` or `0x377f0683` (`word(0) & !1`, line 421). Its low bit says big-endian checksums. Page size at byte 8 (512 to 65536, a power of two). Checkpoint count at 12, salts at 16 and 20, checksum at 24 and 28 over the first 24 bytes (419-435). A frame is a 24-byte header (page number and size_after at 0 and 4; size_after is non-zero only on the last frame of a commit; salts at 8 and 12; checksums at 16 and 20, all big-endian, 457-466) and one page. Checksums are SQLite's two running sums over 32-bit words (512-519).
- `_tinystore_migrations` (migrate.rs:27-33): `history text not null, version integer not null, name text not null, sql text not null, primary key (history, version)`, `strict, without rowid`. One row per applied step. Each step's SQL is kept and compared word for word on every open (`check_applied`, 124-143).
- Copies write `sqlite_dbpage` rows (apply.rs:29-31); a snapshot is `vacuum into` a new file (connection.rs:130).
- Sealed value (encryption.rs:6-11, 87-100): byte 0 is the format, 1; bytes 1-4 are the key id, the first 4 bytes of SHA-256 over `tinystore encryption key id` followed by the key (79-82); bytes 5-28 are a fresh XChaCha20 nonce; the rest is the ciphertext with its 16-byte tag. The place bytes are the AEAD associated data. Overhead: 45 bytes (`HEAD` 29 + `TAG` 16).
- Versions: `FORMAT` = 1 for sealed values (encryption.rs:33). The history table has no version of its own. Nothing is released, so schemas change inside `0001` (AGENTS, Status).

## Threads and background work

- `tinystore-background` (schedule.rs:113-116): started by the first `add` when `background` is true (80-104, 108-120). It runs due tasks one at a time (`run` 137-146), each under `own_work` and `catch_unwind` (151). A task's failure is logged once and its recovery once (`Task::report` 180-192). It waits on a condvar (162-171), woken by `add`, `stop` and `Wake::wake` (53-65).
- `stop` (schedule.rs:122-133) sets `stopped`, notifies, and joins unless the caller is that thread (a task that drops the last handle). `Inner::close` calls it (store.rs:519), before engines close.
- No other thread is started here. Callers do the work:
  - Group commit: the leader commits the queue on its own thread; submitted writes' `done` runs there (group.rs:179-198, 338-348). The leader waits up to `gather` on `grew` (group.rs:215).
  - Readers: a caller waits with `park_timeout` (readers.rs:197) until a reader is handed over or `reader_patience` ends. `pause` polls every 5 ms (readers.rs:137).
  - SQLite mutexes: `Lock::enter` spins 300 times (mutex.rs:27, 53-61) then parks on a condvar (70-77).
  - `Memory::reserve` waits on its `freed` condvar for `patience` (memory.rs:67-81).
- Shutdown order (`Inner::close`, store.rs:511-532): stop the node (replication), stop the scheduler (join), close each engine in reverse attach order (520-526), clear the open map and the transaction files, release `LOCK` (530). `Drop for Inner` calls close again, logging a warning on failure (539-547).

## Invariants

| Invariant                                                                                                                                                               | Kept by                                                                  | Test                                                                                                                            |
|-------------------------------------------------------------------------------------------------------------------------------------------------------------------------|--------------------------------------------------------------------------|---------------------------------------------------------------------------------------------------------------------------------|
| One store per directory: `LOCK` by `try_lock`; a second store in this process is `InUse` too                                                                            | store.rs:571-588                                                         | store.rs `a_directory_opens_in_one_store_at_a_time` (636-646)                                                                   |
| Engines close last-opened first                                                                                                                                         | store.rs:520-526                                                         | store.rs `engines_close_the_last_opened_first` (657-668)                                                                        |
| A store beside its holder takes no lock, runs no background work, reads only, and refuses writes with `Invalid`; a missing file is `NotFound`, never made               | store.rs:175-181, 243-248; file.rs:68-73, 163                            | store.rs `a_store_opened_beside_its_holder_...` (611-634)                                                                       |
| One writer per file; writer transactions are `begin immediate`; readers are `query_only`; a read is one snapshot                                                        | group.rs:32; file.rs:253, 315; connection.rs:101-104; readers.rs:298-311 | file_tests `a_reader_cannot_write` (266-273); `a_read_sees_one_snapshot_...` (245-262)                                          |
| A call on a file from inside its own transaction, on the same thread, fails `Invalid` instead of waiting                                                                | file.rs:446-454, `Held` 601-619                                          | inside_tests `a_transaction_refuses_a_handle_kept_in_another_file` (133-150)                                                    |
| Given statements cannot attach, end a transaction, set a pragma, or start with the adapter's own prefix; the authorizer is on every connection `connection::open` makes | given.rs:56-113; connection.rs:44-45                                     | file_tests `no_connection_attaches_a_file_whoever_wrote_the_statement` (490-498); `a_given_statement_that_starts_...` (501-509) |
| A failing write rolls back its savepoint alone; a failing COMMIT answers every write `OutcomeUnknown`                                                                   | group.rs:422-442; 394-416                                                | file_tests `a_failing_write_rolls_back_alone` (143-160); `a_panicking_write_fails_alone...` (162-176)                           |
| Each commit is handed to the log once, in commit order; the WAL restarts only after the observer synced                                                                 | capture.rs:218-233, 245-269, 274-288                                     | capture_tests `every_commit_of_every_kind_is_handed_once...` (105-156); `the_wal_is_checkpointed_only_after_...` (224-243)      |
| A commit in the file but not in the log is `CommittedLocally` and its hooks run; `OutcomeUnknown` otherwise                                                             | capture.rs:151-155; group.rs:396-412                                     | capture_tests `a_commit_its_observer_refuses_...` (159-186)                                                                     |
| A copy's writes arrive as whole commits: pages in one transaction, page 1 last, a truncation last                                                                       | apply.rs:1-17, 65-84, 187-219                                            | capture_tests `a_file_open_becomes_a_copy_and_a_home_again...` (288-318)                                                        |
| The key file is 0600 and durable; a sealed value opens only with its key and its place                                                                                  | encryption.rs:105-122, 160-169                                           | encryption.rs `a_value_opens_only_at_its_place...` (181-197); `a_key_is_made_once_and_read_after` (206-219)                     |
| A reservation never takes the used total past the limit; a refused growth keeps what was held                                                                           | memory.rs:56-65, 138-143                                                 | memory.rs tests (174-239)                                                                                                       |
| A clock never moves back                                                                                                                                                | clock.rs:39-50                                                           | clock.rs `a_test_clock_moves_only_forward` (104-114)                                                                            |
| Migration steps are numbered from 1 with no gap; a recorded step's name and SQL equal the program's                                                                     | migrate.rs:94-143                                                        | file_tests `migrations_apply_once_in_order` (371-385); `a_migration_the_program_does_not_have_...` (387-404)                    |
| `migrate_checked` runs with foreign keys off and checks `foreign_key_check` before commit                                                                               | file.rs:375-396                                                          | none in this area (capture_tests use it only as setup)                                                                          |
| The scheduler runs one task at a time and none after stop                                                                                                               | schedule.rs:137-146, 133                                                 | schedule.rs `work_runs_every_period_until_the_scheduler_stops` (221-231)                                                        |
| Readers: one stays open, the others idle out after `reader_idle`                                                                                                        | readers.rs:76-91                                                         | file_tests `idle_readers_close_but_one` (277-299)                                                                               |
| Errors name what failed: `within` prepends context; each kind has one spelling                                                                                          | error.rs:41-61, 166-169                                                  | error.rs tests (266-279)                                                                                                        |
| A compressed row's lengths are bounded before anything is taken for them                                                                                                | varint.rs:81-89, 126-136                                                 | varint.rs `what_is_written_reads_back...` (186-203); `a_length_past_its_bound...` (206-224)                                     |
| CRC-32 equals zlib's and the bitwise reference                                                                                                                          | checksum.rs:21-35                                                        | checksum.rs `the_checksum_is_zlibs` (73-86)                                                                                     |
| zstd `expand` refuses output past `most`                                                                                                                                | frame.rs:44-57                                                           | frame.rs `a_frame_reads_back_within_its_bound...` (71-79)                                                                       |
| `prefix_end` is the first text past every text with the prefix                                                                                                          | prefix.rs:14-29                                                          | prefix.rs `a_prefix_ends_at_the_first_text_past_it` (36-40)                                                                     |
| `typos::within` caps edits at `MOST_EDITS`                                                                                                                              | typos.rs:71-73                                                           | typos.rs tests (136-175)                                                                                                        |
| `alloc` gives one mutex per static number, never freed; a fast or recursive mutex per call                                                                              | mutex.rs:216-237                                                         | mutex.rs `sqlite_is_given_a_mutex_by_its_kind...` (334-354)                                                                     |

## Edges

Calls out:
- replication: `Store` reads `replication::State`, `Node`, `Notify`, `Claimed`, `is_copy`, `database_of`, `tag_of`, `database_file`, `make_in` (store.rs:213, 249-263, 277-293, 299-326; engine.rs:154). `space::available` (replication/log.rs:615). `durable::sync_directory` (log.rs:434, 667; copy.rs:222; queue.rs:200; promote.rs:97; witness.rs:181; snapshot.rs:137). `Pages::open` (replication/snapshot.rs:193; verify.rs:51). `commits_past` (copy.rs:252), `wal_end` (handover.rs:225), `checkpoint_away` (promote.rs:88), `answering()` (log.rs:576), `Switch` (node.rs:755-790), `is_beside` (forward.rs:74).
- backup: `engines_open` (store.rs:453), `sqlite::copy` (backup/snapshot.rs:113), `sync_directory` (backup/restore.rs:142).
- blobs: `read_copy` (blobs/engine.rs:57, 76, 114), `space::available` (engine.rs:204), `copy_file` (engine.rs:113), `sync_directory` (blobs/disk.rs:135).
- kv, jobs, sql, records, metrics, search, locks, channels: `Host` through `Store::engine` (for example kv/engine.rs:80-81, jobs/engine.rs:47-48); `open_file` and `Config::committing` (kv/engine.rs:83, jobs/engine.rs:50, search/engine.rs:125, metrics/engine.rs:103, blobs/engine.rs:160, records/engine.rs:122, sql/engine.rs:184); `File` methods; `Transaction::run` (sql); `Database::bucket`, `queue`, `search_index` (inside.rs); `settle_with` (search/table_index.rs:42); `SharedFile::engine` (kv/engine.rs:94, jobs/engine.rs:61, search/table_index.rs:39); `migrate_checked` (sql/engine.rs:94, 103); `migrate_in` (kv/engine.rs:104, jobs/engine.rs:72); `Memory::bounded` (search/kept.rs:118, sql/rows.rs:62); `name_constraint` (sql/rows.rs:338); `prefix_end`, `TextBytes` (jobs/read.rs:265, metrics/listing.rs:257, metrics/matching.rs:66); `compress` (records, metrics, search, backup/zip.rs); `clock::millis` and `from_unix_millis` (jobs, kv, metrics); `encryption::random` (kv/locks/state.rs:13, 28); `in_a_transaction` (kv/locks/mod.rs:440).
- wire: `Error::facts()` (error.rs:197); `Store::clock_moved` (wire/session.rs:1150); `Transaction` and `Tx::transaction()` (wire/jobs.rs:183, wire/sql.rs:665); `from_unix_millis` on client values (wire/kv.rs:510-516, `expires_at`).
- cli (inferred from docs, not grepped): `Durability::from_str` (config.rs:93), `Store::open` and `open_beside`.
- console: none in this area.

Called by: the engines through `Host`, the wire, backup and replication as listed above, and the SQL and search features through `inside.rs` and `engine::SharedFile`.

Not in this area, but read as edges: `typos` is used by config and search (AGENTS, Crates; not grepped).
