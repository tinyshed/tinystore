# kv and channels: map

As read at commit 3e5ab4b, 18 October 2026.

## What it is

kv keeps a program's current state: values of any serde type in buckets by key, with branches, expiry, versions and encryption, plus counters, rate limits, quotas, once-answers, and the locks and semaphores that live in the memory of the process holding the store. Its rows sit in `kv.db`, or in the file of an SQL database the application lends it. channels keeps published messages in memory, in one log per listened branch, delivered to subscribers listening at publish time, on four delivery threads (Rust handlers) or on the caller's thread (`each`).

It stands on the root: `Store`, `engine` (`Home`, `SharedFile`, `Engine`, `Host`, `copy_file`, `migrate_in`), `sqlite` (`File`, one writer, readers, `own_work`, `sql_error`, `in_a_transaction`), `memory` (`Memory`, `Reservation`), `encryption` (`EncryptionKey`, `random`), `clock` (`millis`, `from_unix_millis`), `transaction` (`Transaction`, `after_commit`), and `replication` only from kv's `forward.rs`, `bucket.rs`, `counters.rs` and `engine.rs` (see Edges).

## Files

Paths are relative to `crates/tinystore/src`. Line counts are from `Grep ^` counts.

| File                                 | What it holds                                                                                      |
|--------------------------------------|----------------------------------------------------------------------------------------------------|
| `kv/mod.rs` (77)                     | module root, re-exports, `pub fn maintain(store)`                                                  |
| `kv/engine.rs` (407)                 | `Kv`: the kv file, its name cache, buffers, renewals, once runs, start, maintenance, `Engine` impl |
| `kv/allowance.rs` (33)               | `Allowance` and `Window`: what a rate limit or quota answers                                       |
| `kv/renewals.rs` (83)                | renewals of idle keys, queued by reads, written in batches once a second                           |
| `kv/scope.rs` (204)                  | `Kind` (the six roles), `Scope` (a handle's engine, id, kind, branch), `check_name`                |
| `kv/path.rs` (218)                   | `Branch`, `Key` byte layout, `is_under`, escaping; inline `mod tests`                              |
| `kv/value.rs` (424)                  | serde to `Raw` row mapping (`Probe` serializer, `Row` deserializer), `Bytes`, `Value`              |
| `kv/cells.rs` (421)                  | every SQL statement and row function over `_tinystore_kv_*` tables                                 |
| `kv/tx.rs` (186)                     | `TxBucket`, `TxCounters`: calls made inside a `Transaction`                                        |
| `kv/key_call.rs` (120)               | `KeyCall`: one key's call with ttl, time, version; runs it at its last step                        |
| `kv/encrypted.rs` (120)              | `Encrypted`: seals and opens rows with the store's key; a bucket's key claim                       |
| `kv/batch.rs` (211)                  | `Batch`: checks and writes committed in one grouped write (`commit_then`)                          |
| `kv/counters.rs` (328)               | `Counters`: add, get, delete, clear; file or memory; replication queued adds                       |
| `kv/buffer.rs` (263)                 | `Buffer`: counters held in memory between flushes (`flush_every`, rate limits)                     |
| `kv/once.rs` (325)                   | `Once`: run-once answers, claims, `Hand`/`Handed` for the wire                                     |
| `kv/rate_limit.rs` (232)             | `RateLimit`: generic cell rate algorithm, one time per key                                         |
| `kv/quota.rs` (377)                  | `Quota`: windows per key, one JSON row per key                                                     |
| `kv/forward.rs` (718)                | replication pass-on codec and the home-side `run` (feature `replication`)                          |
| `kv/bucket.rs` (1015)                | `Bucket`: values by key; put, get, take, list, clear, expire, renewal, copy paths                  |
| `kv/migrations/0001_schema.sql` (82) | kv.db schema (outside the literal "directly in kv/", read for On disk)                             |
| `kv/locks/mod.rs` (475)              | `Lock`, `Semaphore`, keys, `Lease`, `Permit`, `Holding`, thread-local `HOLDING`                    |
| `kv/locks/engine.rs` (202)           | `Locks`: the state behind a mutex, the epoch, the timer thread, `Engine` impl                      |
| `kv/locks/lease.rs` (152)            | `Kind`, `Place`, `Fence`, `Ask`, `Granted`, `Ending`, `Watch`                                      |
| `kv/locks/state.rs` (425)            | `State`: lines, holders, waiters, due heap; pure transitions that return `Effects`                 |
| `channels/mod.rs` (530)              | `Channel`, `Subscribing`, `Subscription`, `Each`, `Stopper`, `TxChannel`; `check_name`             |
| `channels/hub.rs` (170)              | `Hub`: logs by key, memory reservation, `join`/`leave`, `Engine` impl                              |
| `channels/log.rs` (283)              | `Log`: one branch's messages and per-reader places; inline `mod tests`                             |
| `channels/deliver.rs` (259)          | `Deliverer` (4 threads) and `Subscriber` turn state machine                                        |
| `kv/value_tests.rs` (82)             | value mapping: primitives, floats, JSON, mismatch messages                                         |
| `kv/counters_tests.rs` (166)         | counters: adds, windows, overflow, flush, clear, bound                                             |
| `kv/encrypted_tests.rs` (203)        | sealing, keys, copies under other keys, lost key                                                   |
| `kv/bucket_tests.rs` (393)           | buckets: values, expiry, idle renewal, clears, pages, spill, versions                              |
| `kv/tx_tests.rs` (157)               | transactions: commit, rollback, conflicts, counters inside                                         |
| `kv/once_tests.rs` (129)             | once: keep, error, panic, waiting run, own error type                                              |
| `kv/quota_tests.rs` (142)            | quotas: windows, refund, peek, racing uses, sign-in                                                |
| `kv/rate_limit_tests.rs` (114)       | rate limits: burst, rate, restart, racing, peek and reset                                          |
| `kv/fixture.rs` (66)                 | shared test store on a moved clock, `rows`, `commits`                                              |
| `kv/locks/locks_tests.rs` (364)      | locks: hand-off, FIFO, in-use, max_hold, fences, semaphores, lease ttl                             |
| `channels/channels_tests.rs` (269)   | channels: order, branches, misses, transactions, stop, errors, memory                              |

Totals: 28 source files, 8,340 lines; 11 test files, 2,085 lines.

## Types and functions

### kv: buckets (`kv/bucket.rs`)

- `Store::bucket<V: Value>(&self, name: &str) -> BucketBuilder<V>` (63). `BucketBuilder`: `ttl(self, Duration)` (89), `idle(self, Duration)` (95), `encrypted(self)` (114), `open(self) -> Result<Bucket<V>>` (119). Fields: `home`, `name`, `expiry: Expiry`, `encrypted`.
- `Expiry` (52): `Never`, `Ttl(Duration)`, `Idle(Duration)`.
- `Bucket<V>` (130): `scope: Scope`, `expiry`, `encrypted: Option<Encrypted>`. Public: `set(&self, key: impl Key, value: &V) -> Result<()>` (248); `create(&self, key, value: &V) -> Result<bool>` (254); `key(&self, key) -> KeyCall<'_, V>` (261); `get(&self, key) -> Result<Option<V>>` (265); `entry(&self, key) -> Result<Option<Entry<V>>>` (270); `take(&self, key) -> Result<Option<V>>` (279); `list(&self, limit: usize, after: Option<&str>) -> Result<Page<V>>` (292); `all(&self) -> All<V>` (306); `under(&self, owner: impl Key) -> Bucket<V>` (366); `has(&self, key) -> Result<bool>` (370); `delete(&self, key) -> Result<bool>` (380); `expire(&self, key, ttl: Duration) -> Result<bool>` (386); `clear(&self) -> Result<()>` (402). `Bucket<()>::add(&self, key) -> Result<bool>` (738): a set.
- `Entry<V> { key, value, version: Version, expires_at: Option<SystemTime> }` (140). `Version(i64)` (149): compares for equality; `Page<V> { entries, next: Option<String> }` (180). `PAGE_KEYS = 1000` (32). `All<V>` (913): an iterator over pages.
- Internal, most likely to change: `put` (310), `put_work` (461), `put_work_as` (473), `remove_work` (558), `take_cell_work` (592), `expire_work` (606), `read_cell` (622), `read_cell_in` (633), `renew` (695), `renewal_due` (716), `page_rows` (669), `kept` (685), `clear_work` (954), `live_at` (987), `check_version` (993), `check_expiry` (1006).
- Copy paths (feature `replication`): `pass_on` (752), `sealed` (766), `take_at_home` (782), `unsealer` (789), `take_sealed` (799), `shared_key` (816), `put_sealed` (834), `once_claim` (848), `once_keep` (853), `pass_on_once` (857), `take_cell` (870), `pass_on_then` (881, a thread per call).
- Wire forms (feature `wire`): `put_raw` (430), `put_raw_then` (444), `remove_then` (528), `expire_then` (543), `take_cell_then` (573), `clear_then` (415), `list_rows` (650), `keyed` (663).
- `WriteOptions { expires: Option<Expires>, if_version: Option<Version> }` (189), `Expires::In(Duration) | At(SystemTime)` (195), `Put::Always | OnlyNew` (226), `Stamp { written, version, expires }` (234), `Work<T>` trait (241).
- Free: `decode<V>(raw) -> Result<V>` (980), `opened` (972), `clear_work` (954).

### kv: calls in a transaction (`kv/tx.rs`, `kv/key_call.rs`)

- `TxBucket<'a, V>` (69): `get`, `entry`, `has`, `set`, `create`, `take`, `delete`, `expire`, `key(&self, key) -> KeyCall<'a, V>` (114), `clear`, `list(&self, limit, after) -> Result<Page<V>>` (126).
- `TxCounters<'a>` (141): `add(&self, key, n: i64) -> Result<i64>`, `get`, `delete`.
- `call_on_key` (21), `call_on_branch` (32), `call` (40): take `tx.takes(file, place)` first, then run inside the transaction's savepoint.
- `KeyCall<'a, V> { bucket, tx: Option<&Transaction>, key: String, options: WriteOptions }` (14): `ttl(self, Duration)`, `expires_at(self, SystemTime)`, `if_version(self, Version)` (builders); `set(self, &V) -> Result<()>`, `create(self, &V) -> Result<bool>`, `take(self) -> Result<Option<V>>`, `delete(self) -> Result<bool>`, `expire(self) -> Result<bool>`. `refuse_expiry` (107) rejects a ttl on take and delete.

### kv: counters, rate limits, quotas, once

- `Store::counters(&self, name) -> CountersBuilder` (34); `CountersBuilder`: `ttl`, `flush_every(Duration)` (50), `open(self) -> Result<Counters>` (55). `Counters { scope, ttl, buffer: Option<Arc<Buffer>> }` (72): `under`, `add(&self, key, n: i64) -> Result<i64>` (87), `get(&self, key) -> Result<i64>` (130), `delete(&self, key) -> Result<bool>` (146), `clear(&self) -> Result<()>` (163). Internal: `add_work` (263), `delete_work` (272), `add_queued` (226), `add_queued_here` (194), `get_with_queued` (209), `pass_on` (254), `live` (312), `overflow` (322).
- `Store::rate_limit(&self, name) -> RateLimitBuilder` (27): `rate(count: u64, per: Duration)` (34), `burst(u64)` (41), `open` (46). `RateLimit { scope, buffer: Arc<Buffer>, interval: i64 (ns), burst: i64 }` (70). `allow(&self, key) -> Result<Allowance>` (86), `allow_n(&self, key, n: u64)` (92), `peek(&self, key)` (118), `reset(&self, key) -> Result<()>` (128), `under`. Internal: `decide(due, now, n)` (163), `check_rate` (202), `millis_after` (226).
- `Store::quota(&self, name) -> QuotaBuilder` (36): `window(self, name, limit: u64, span: Duration)` (45), `open` (50). `Quota { scope, windows: Arc<[Window]>, least: u64 }` (72). `allow`, `allow_n(&self, key, n: u64)` (106), `peek` (146), `refund(&self, key)` (154), `refund_n` (159), `reset(&self, key)` (198), `under`. Internal: `allow_work` (127), `refund_work` (180), `reset_work` (230), `decide(windows, held, now, n)` (267), `held` (321), `keep` (335), `check_windows` (342), `check_window` (355). Row: JSON `BTreeMap<String, (u64, i64)>` (`Held`, 89).
- `Store::once<V: Value>(&self, name) -> OnceBuilder<V>` (35): `keep(Duration)` (43), `open` (48). `Once<V> { answers: Bucket<V> }` (136): `run<E: From<Error>>(&self, key, work: impl FnOnce() -> Result<V, E>) -> Result<V, E>` (153), `get` (202), `delete` (208), `under` (142). Internal: `answers` (61), `hand` (84), `claim` (214), `run_at_home` (182), `Runs::claim_or_wait` (274), `Runs::release` (292), `Hand`/`Handed`/`Claimed` (71, 102, 312).
- `Allowance { ok, left, retry_at: Option<SystemTime>, windows: Vec<Window> }` (allowance.rs:6); `Window { name, used, limit, left, resets_at }` (18); `Allowance::window(&self, name)` (30).
- `Buffer` (buffer.rs:26): `bucket`, `every`, `held: Mutex<Held>`, `flushing: Mutex<()>`. `step(kv, path, now, change)` (93), `get` (123), `flush` (132), `clear(prefix, clear)` (160). `Counter { value, expires, absent, dirty }` (43), `Live` (53), `Change::Leave | Set(Live) | Remove` (61).

### kv: engine and scope (`kv/engine.rs`, `kv/scope.rs`, `kv/cells.rs`)

- `Kv` (engine.rs:36): `file: Arc<File>`, `lent_by: Option<String>` (the database that lends the file), `clock`, `store: WeakStore`, `revision: Arc<AtomicI64>`, `names: Mutex<HashMap<String, (i64, Kind)>>`, `counting: Mutex<HashMap<i64, Option<Arc<Buffer>>>>`, `renewals`, `runs: Runs`, `passed` and `configs` (feature-gated). `Kv::of(store)` (80), `Kv::at(home)` (91), `Kv::start` (103), `name(name, kind) -> Result<i64>` (214), `buffer(id, every, shown)` (251), `maintain` (279), `flush_buffers` (302), `drop_hidden` (317), `encryption_key(kept)` (189), `keep_passed`/`take_passed` (138, 150).
- `pub fn maintain(store) -> Result<Maintenance>` (mod.rs:74); `Maintenance { expired, cleared, renewed, flushed }` (engine.rs:67).
- `next_version(revision, tx) -> Result<i64>` (engine.rs:336): `fetch_add` then `cells::keep_revision`.
- `Scope { kv: Arc<Kv>, id: i64, name, kind: Kind, branch: Result<Branch, String> }` (scope.rs:63). `Scope::open(home, name, kind)` (74), `under` (87), `path(key)` (99), `write(key, bytes, work)` (133), `submit` (146, feature `wire`), `submit_made` (161), `read(key, read)` (175), `shown` (113), `shown_key` (117), `shown_branch` (124). `Kind`: `Values`, `Encrypted`, `Counters`, `RateLimit`, `Quota`, `Once`; `role()` (30) and `of_role` (43) define the row's role text.
- `Branch { prefix: Vec<u8>, owners: Vec<String> }` (path.rs:28): `under` (35), `path(key)` (57), `key_of(path)` (68), `own_keys_after(after)` (97), `everything()` (89), `prefix()` (83). Key layout: `owner-mark 01 · escaped owner · 00`, key mark `02`, escape `00` as `00 FF`, end of branch range `03`; `MAX_PATH = 1024` (16).
- `cells.rs` (the only module that writes kv's SQL): `Cell { version, expires, raw }` (110), `Current { version, expires, spill, live }` (118), `Mark { bucket, prefix, cleared }` (127). Functions: `live` (134), `has` (151), `current` (158), `put(connection, bucket, path, stamp, raw, spilled)` (173), `remove` (198), `set_expires` (206), `renew` (210), `add(connection, bucket, path, stamp, n, now)` (221), `page` (238), `delete_under` (259), `mark_cleared` (275), `expire` (279), `marks` (287), `drop_hidden` (297), `revision` (313), `keep_revision` (317), `find_bucket` (321), `queued_applied` (329), `keep_queued_applied` (338), `bucket` (350), `bucket_key` (367), `keep_bucket_key` (376), `raw_of` (382). `SPILL = 512` (13), `MAX_VALUE = 1 << 20` (16).
- `value.rs`: `Raw { None, Int(i64), Bytes(Vec<u8>) }` (27); `encode<V: Serialize>(&V) -> Result<Raw, Mismatch>` (107): a top-level scalar becomes a row, anything compound becomes JSON bytes; `decode<V>(&Raw)` (116). `Bytes(pub Vec<u8>)` (50) is raw bytes.
- `Encrypted { key, bucket: i64, place: Arc<[u8]> }` (encrypted.rs:42): `of(scope)` (54), `claim(connection)` (67), `seal(path, raw)` (86), `open(path, kept)` (96). Sealed value = tag (0 nothing, 1 integer, 2 bytes) then data, under the place `owner 00 name 00` + path.
- `Batch` (batch.rs:22): `check` (52), `put` (66), `take` (79), `remove` (86), `expire` (92), `clear` (110), `add` (120), `commit_then(self, done)` (134). `Outcome` (31); `Place::Check(usize) | Write(usize)` (45).
- `Renewals` (renewals.rs:18): `ask(bucket, path, Renewal)` (35), `flush(file)` (47). `Renewal { version, seen, until }` (25).

### channels (`channels/*.rs`)

- `Store::channel<T>(&self, name) -> ChannelBuilder<T>` (mod.rs:60); `open(self) -> Result<Channel<T>>` (66). `Channel<T> { hub: Arc<Hub>, name: Arc<str>, branch: Vec<String>, .. }` (74): `under(owner)` (98), `publish(&self, value: &T) -> Result<()>` (107), `recursive(&self) -> Subscribing<T>` (113), `on_missed(f)` (119), `on_error(f)` (125), `subscribe(handler) -> Result<Subscription>` (131), `each(&self) -> Result<Each<T>>` (136).
- `Subscribing<T> { channel, recursive, on_missed, on_error }` (166): `subscribe(self, handler)` (189), `each(self)` (209).
- `Subscription { subscriber: Arc<Subscriber> }` (229): `stop(&self)` (236). `Each<T> { hub, key, log, reader, signal, taken: VecDeque<Delivery>, told }` (245): `Iterator<Item = Result<Message<T>>>` (263), `stopper()` (258). `Stopper` (301): `stop(&self)` (304). `Message<T> { value, branch }` (84). `Missed { count }` (92).
- `TxChannel<'t, T>` (477, features `kv|jobs|sql`): `under`, `publish(&self, value)` (493): encodes now and hands over in `after_commit`.
- `Hub` (hub.rs:37): `held: Arc<Memory>` (channels' 64 MiB share), `store: Arc<Memory>`, `logs: Mutex<Logs>` (`by_key: HashMap<LogKey, Arc<Log>>`, `readers`), `next_reader`, `closed`, `deliverer`. `of(store)` (54), `publish(channel, branch, value)` (73), `logs_reached` (93), `reserve` (107), `shed` (121), `join(key, wake)` (128), `leave(key, reader)` (144). `LogKey { channel, branch, recursive }` (31).
- `Log` (log.rs:56): `state: Mutex<State>`; `State { first, messages: VecDeque<Arc<Released>>, bytes, places: HashMap<u64, Place> }` (61); `Place { next, missed, wake, woken }` (69). `join` (84), `leave` (91), `push(message) -> Vec<Wake>` (100), `shed` (118), `end` (127), `take(reader, most)` (145), `take_within(reader, most, most_bytes) -> (Taken, bool)` (152), `skip(reader)` (182), `holds_for(reader)` (195). Bounds: `MOST_MESSAGES = 1024`, `MOST_BYTES = 4 << 20` (26-27).
- `Deliverer { pool: Arc<Pool>, threads }` (deliver.rs:43): `subscribe(hub, key, run)` (83), `start` (105), `close` (123). `Subscriber { key, place: OnceLock<(Arc<Log>, u64)>, hub: Weak, pool: Weak, run: Mutex<Run>, turn: Mutex<Turn>, changed }` (61). `Turn::Idle | Queued | Running { on, again } | Stopped` (73). `wake` (171), `deliver` (188), `finish_turn` (211), `stop` (238).

### locks (`kv/locks/*.rs`)

- `Store::lock(&self, name) -> LockBuilder` (locks/mod.rs:62): `max_hold(Duration)` (75), `open` (80). `Store::semaphore(&self, name) -> SemaphoreBuilder` (67): `limit(u32)` (87, 1 to 1000), `max_hold` (92), `open` (97).
- `Lock { opened: Opened }` (108): `hold<T, E: From<Error>>(&self, key: impl Key, work: impl FnOnce(&Lease) -> Result<T, E>) -> Result<T, E>` (124); `try_hold` (130); `key(&self, key) -> LockKey<'_>` (139). `LockKey`: `wait(self, Duration)` (180), `hold` (185), `try_hold` (191). `Semaphore` (115): `hold` (145) with `Permit`, `try_hold`, `key` (157). `Lease`: `fence(&self) -> Fence` (223), `lost(&self) -> bool` (230). `Permit`: `lost` (241). `Fence(u128)` (lease.rs:48): `get(self) -> u128` (56).
- `Opened { locks: Arc<Locks>, kind: Kind, name: Arc<str>, limit: u32, max_hold }` (mod.rs:249): `open` (258), `place` (268), `hold` (277), `try_hold` (285), `ask(place, wait)` (291; checks `in_a_transaction` and the thread's own holds, then waits on a `sync_channel`).
- `Holding { locks: Weak<Locks>, place, granted: Granted, _mark: Mark }` (348): `run(work)` (363), drop releases. `HOLDING` thread-local (432) and `Mark` (452) record the holds of each thread.
- `remote_ask(store, &Remote) -> Result<(Arc<Locks>, Ask)>` (324): the wire's checked ask.
- `Locks { inner: Arc<Inner>, thread }` (engine.rs:33): `of(store)` (47), `ask(&self, Ask, Reply) -> Option<u64>` (69), `release(&self, &LeaseId) -> bool` (74), `renew(&self, &LeaseId, ttl) -> Result<i64>` (81, feature `wire`), `cancel(&self, waiter: u64)` (87). `Inner { mint: Mint, clock, state: Mutex<State>, timer: Timer }` (38); `change(work)` (106) runs `work` under the state lock, wakes the timer if `effects.sooner`, then runs `Effects` outside the lock. `run_timer` (119). `next_epoch(kv, now)` (155) writes `meta.epoch`.
- `State` (state.rs:130): `lines: HashMap<Place, Line>`, `leases: HashMap<LeaseId, Place>`, `requests: HashMap<RequestId, Asked>`, `waiting: HashMap<u64, Place>`, `due: BinaryHeap<Reverse<(i64, Place)>>`, `next_waiter`, `closed`. Transitions return through `Effects` (44): `ask` (152), `release` (288), `tick` (300), `renew` (365), `cancel` (348), `close` (410). Internal: `ask_again` (175), `grant_at_once` (195), `wait` (205), `settle` (230), `give_on` (247), `hold` (264), `keep_or_forget` (323), `compact` (338).
- `Mint { epoch: u64, count: AtomicU64 }` (21): `grant(&Ask, now) -> Result<Holder>` (27). `Ask` (lease.rs:83), `Granted { lease, fence, expires, revokes, watch }` (110), `Ending::Live | Lost | Closed` (122), `Watch` (134), `Place { kind, name, key }` (21).

## How a write goes

Bucket set (the common case, no transaction, no copy):

1. `Bucket::set` (bucket.rs:248) calls `Bucket::put` (310), which on a copy calls `pass_on` (752) and stops there.
2. `value::encode` (value.rs:107) turns `&V` into a `Raw`; a failure is `Invalid` naming the key.
3. `put_work` (461) to `put_work_as` (473): refuses a raw value over `MAX_VALUE` (481), takes `Scope::path(key)` (scope.rs:99, path.rs:57), `options.expires(now)` (216), `default_expires` (727) and seals with `kept` (685) when encrypted. It returns the bytes it adds and a closure.
4. `Scope::write` (scope.rs:133) runs the closure in `File::write` (sqlite) with the revision handle. Inside the transaction: `Encrypted::claim` (encrypted.rs:67) when encrypted; `cells::current` (cells.rs:158); `check_version` (bucket.rs:993); `Put::OnlyNew` returns early when live; the expiry is `given`, else the live key's (only for Never and Ttl buckets), else the default (bucket.rs:504-507); `next_version` (engine.rs:336) takes a number and records it in `meta` (`cells::keep_revision`, cells.rs:317); `cells::put` (cells.rs:173) moves a value over 512 bytes to `_tinystore_kv_spilled`, deletes the spill row of the value it replaces, and runs the upsert.
5. An error from the closure rolls the transaction back; the caller gets it `within` the key (`Scope::write`, scope.rs:140).

Grouped write (`Batch`, used by the wire): `Batch::put` (batch.rs:66) queues a closure; `commit_then` (134) runs the checks first (a live key at a version, else `Conflict` "changed since it was read", batch.rs:59), then the writes, in one `File::submit`. The first failure rolls all back and names its place.

Counters: `Counters::add` (87) for a file-backed counter runs `add_work` (263) in `Scope::write`: `next_version`, then the `ADD` statement (cells.rs:66-80), which adds, restarts a gone counter with the new ttl, and changes nothing when the sum leaves `i64` (returns `Limit`). For a buffered counter, `Buffer::step` (buffer.rs:93) updates memory first and returns the sum; `Buffer::flush` (132) writes changed counters in batches of 10,000 (`Buffer::write`, buffer.rs:195) on the store's timer.

Once: `Once::run` (153) returns a kept answer, else `claim` (214) makes this process the one run of the key (`Runs::claim_or_wait`, once.rs:274), runs `work`, writes the answer with `Put::Always`, and releases the claim on drop.

Lock: `Lock::hold` (124) to `LockKey::hold` (185) to `Opened::hold` (277) to `ask` (291): it refuses a hold inside a transaction or inside the same key on the same thread (`refuse_where_a_hold_would_wait_for_itself`, locks/mod.rs:439), records the hold, then `Locks::ask` (engine.rs:69) runs `State::ask` (state.rs:152) under the state lock. A free key is granted (`grant_at_once`), else the ask waits in line (`wait`, state.rs:205). `Effects::run` (state.rs:56) answers the reply channel outside the lock; `ask` receives the answer, `Holding::run` (363) runs the function and reports `Lost` or `Closed`, and `Drop` calls `Locks::release` (engine.rs:74) which settles the line (`give_on`).

Channel: `Channel::publish` (mod.rs:107) encodes (`encoded`, mod.rs:144: branch length, JSON, 1 MiB), then `Hub::publish` (hub.rs:73) finds the logs the branch reaches (`logs_reached`, 93: exact plus recursive ancestors), reserves the bytes (`reserve`, 107), pushes into each log (`Log::push`, log.rs:100, which drops past its bounds and collects wakes for readers not yet woken), and calls the wakes outside the lock. `Subscriber::wake` (deliver.rs:171) queues the subscriber; a pool thread runs `Subscriber::deliver` (188), which takes up to 64 messages (`Log::take`, log.rs:145) and calls the handler under `catch_unwind`.

## How a read goes

- `Bucket::get` (bucket.rs:265) to `entry` (270) to `read_cell` (622): `Scope::read` (scope.rs:175) on a reader connection runs `cells::live` (cells.rs:134: a live cell, not hidden by a clear mark) and `opened` (972) decrypts when encrypted. If `renewal_due` (716) says so, `renew` (695) writes the renewal now (under a minute left) or queues it (`Renewals::ask`, renewals.rs:35). `entry_of` (334) decodes with `decode` (980, value.rs:116).
- `Bucket::has` (370): for Idle buckets it reads the cell as `get` does; otherwise `cells::has` (cells.rs:151).
- `Bucket::list` (292) to `page_rows` (669): `Branch::own_keys_after` (path.rs:97) gives the range `(prefix 02 after, prefix 03)`; `cells::page` (cells.rs:238) reads `path > from and path < past` in one snapshot; `page_of` (344) turns paths back into keys with `Branch::key_of`. `All::next` (bucket.rs:920) repeats `list` with 1000 keys.
- Counters: `get` (130) reads memory for a buffered counter (`Buffer::get`, buffer.rs:123), else `counters::live` (counters.rs:312); a replication copy adds the queued sum (`get_with_queued`, 209).
- Rate limit and quota `peek` answer from the same state without writing (`RateLimit::peek` 118, `Quota::peek` 146).
- Channels: `Each::next` (mod.rs:266) takes from the log when its buffer is empty (`Log::take`, log.rs:145); a subscription gets the same batches on its thread.

## On disk

kv.db, one file per store, or the file of an SQL database that lends it (`lent_by`). The schema is one step, `0001_schema.sql`, edited until `v0.1.0` (engine.rs:17-19). The schema's comment says the file uses 4 KiB pages chosen at creation (inferred from the comment; not checked in `sqlite/config.rs`).

| Table                                    | Columns and keys                                                                | What a row holds                                                                                                                                                                                                 |
|------------------------------------------|---------------------------------------------------------------------------------|------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `_tinystore_kv_buckets`                  | `id` pk, `name` unique, `role`, `key`                                           | a name's kind (`values`, `encrypted values`, `counters`, `rate limit`, `quota`, `once`), and for encrypted buckets the id of the key their values are sealed with                                                |
| `_tinystore_kv_cells` (without rowid)    | pk `(bucket, path)`, `version`, `expires` (null: never), `value` (any), `spill` | one value per key: integer, blob, or null; `spill` names a row of `_tinystore_kv_spilled` when the value is over 512 bytes; index `_tinystore_kv_cells_expiry (expires, bucket, path) where expires is not null` |
| `_tinystore_kv_spilled`                  | `id` pk, `value` blob                                                           | a value over 512 bytes                                                                                                                                                                                           |
| `_tinystore_kv_branches` (without rowid) | pk `(bucket, prefix)`, `cleared`                                                | a clear marked on a branch too large to delete at once; cells under it with `version <= cleared` are hidden                                                                                                      |
| `_tinystore_kv_configs`                  | `name` pk, `version`, `declaration`                                             | config versions (written and read by kv/config; schema here)                                                                                                                                                     |
| `_tinystore_kv_config_changes`           | pk `(name, path)`, `value`, `version`, `at`                                     | live setting changes (kv/config)                                                                                                                                                                                 |
| `_tinystore_kv_queued` (without rowid)   | `node` pk, `applied`                                                            | the last op of each queuing node applied at a home (replication)                                                                                                                                                 |
| `_tinystore_kv_meta` (without rowid)     | `name` pk, `value`                                                              | `revision` (the high-water mark of versions) and `epoch` (locks' fence epoch)                                                                                                                                    |

Row formats: a value is a blob (bytes; or JSON for compound values, value.rs:107), an integer (any type that fits `i64`, bool included), or null with a spill (sealed or raw). `u64` and floats keep 8 bytes big-endian (value.rs:200-209). Keys: the path of a key is `01 owner 00 … 02 key`, owners escaped (`00` as `00 FF`), at most 1024 bytes (path.rs). A quota row is JSON `{window: [used, resets_at_ms]}` (quota.rs:89). A counter is an integer; a rate limit's time is an integer of unix nanoseconds (rate_limit.rs:150-ish, inferred from `decide`). An encrypted value is a ChaCha20-Poly1305 seal over a tag byte and the value, bound to `owner 00 name 00` and the path (encrypted.rs:4-6, 36-38, 86-93).

Versions: each write takes one number from `meta.revision`; a batch of buffered counters takes one number for all its rows (buffer.rs:196-197). Versions compare for equality only.

Store-level keys: the encryption key lives in its own file (store.rs:380, `encryption::FILE`), not in kv.db.

## Threads and background work

- The store's scheduler (`Host::every`): kv maintenance every 60 s (engine.rs:127), renewals flush every 1 s (engine.rs:131), each buffer every `flush_every` or 1 s for rate limits (engine.rs:271). Each of these returns quickly on a copy (engine.rs:126, 130) and does nothing for `Kv::maintain` on a copy.
- Maintenance order (engine.rs:279-298): renewals, buffers, expired cells in batches of 10,000 up to 100,000 a call, hidden cells dropped and marks removed, `file.sweep()`.
- `tinystore-locks` timer thread (locks/engine.rs:60-63): sleeps until the next due time, at most 60 s (`Timer::sleep`, engine.rs:189), or until woken by `Inner::change`, the clock move, or stop. Ended by `Locks::close` (engine.rs:138-148): it sets stopped, joins the thread unless the caller is that thread, and ignores the join's result.
- `tinystore-channels`: four delivery threads started by the first subscription (deliver.rs:105-119). Each runs `Pool::run` (139) on a condition variable over a queue of ready subscribers. `Deliverer::close` (123-135) clears the queue, sets stopped and joins the threads except the caller's.
- Caller threads that block: a Rust `hold` waits on a `sync_channel` (locks/mod.rs:298); `Once::claim` waits on an `mpsc` receiver (once.rs:226); `Subscription::stop` waits on the turn condition variable until another thread's running call ends (deliver.rs:238-254); `each` waits on `Signal` (mod.rs:324).
- Detached threads on the copy path: `Bucket::pass_on_then` (bucket.rs:890) and `Quota::{allow_n_then, refund_n_then, reset_then}` (quota.rs:121, 174, 213) start a thread per call. `Counters::add_then`/`delete_then` on a copy run the blocking forward on the caller (counters.rs:113-127). `claim_here` (forward.rs:557-577) waits up to 25 s on the home's serving thread.
- Stop: `Kv::close` (engine.rs:376-381) flushes renewals and buffers, then closes the file. `Hub::close` (hub.rs:161-169) sets `closed`, closes the deliverer, and ends every log, which wakes each reader.

## Invariants

- Versions never repeat across deletes and restarts: `next_version` plus the `revision` high-water mark (engine.rs:336-340, cells.rs:103, 317-319). Test: `bucket_tests.rs:87`.
- A branch's keys are one byte range, and a prefix of another owner is not under it: path.rs:1-11, 89-93, 140-142. Tests: `path.rs` `mod tests` (lines 158-193).
- A clear hides its branch at once and is deleted later; a key written after the clear is a new key: `clear_work` (bucket.rs:954-968), the `hidden!` predicate (cells.rs:20-27), `drop_hidden` (cells.rs:297-311). Test: `bucket_tests.rs:228`.
- A renewal extends only the cell its read saw: `Renewal` (renewals.rs:22-24) and the `RENEW` guard on version and expiry (cells.rs:85-86). Test: `bucket_tests.rs:178`.
- A counter's sum past `i64` changes nothing and returns `Limit`: cells.rs:63-65 (the `ADD` where clause), counters.rs:322-324. Test: `counters_tests.rs:46`.
- A value over 1 MiB is refused; over 512 bytes it lives in its own row: bucket.rs:481, cells.rs:13-16, 186. Tests: `bucket_tests.rs:281`, `:296`.
- An encrypted bucket keeps one key; a value copied under another place does not open; a lost key is never replaced: encrypted.rs:4-6, 67-77, 113-115. Tests: `encrypted_tests.rs:88`, `:111`, `:135`.
- A once answer is made by one run at a time in a process; a waiter gets the answer: once.rs:214-228, 274-297. Tests: `once_tests.rs:66`, `:84`, `:122`.
- Fences grow across restarts (epoch in `meta`, then the count): locks/engine.rs:23-25, 155-161; lease.rs:43-46. Test: `locks_tests.rs:165`.
- Lock waiters are served first come first served: state.rs:247-262 (`give_on`), `push_back` in `wait` (state.rs:223). Test: `locks_tests.rs:64`.
- A channel message reaches only the subscribers listening when it is published; each log holds unread messages within its bounds, and what a reader lost is counted: hub.rs:93-102, log.rs:100-114, 209-218. Tests: `channels_tests.rs:38`, `:88`.
- A transaction's channel message is handed over after its commit and never after a rollback: mod.rs:493-503. Test: `channels_tests.rs:105`.
- A handler's panic is caught and reported, and the next message follows: mod.rs:197-201, deliver.rs:206. Test: `channels_tests.rs:193`.
- Intended and not upheld: no call starts after `Subscription::stop` returns (deliver.rs:200 checks `Stopped`, but `stop` sets `Stopped` only after the running batch ends, deliver.rs:238-254). The test `channels_tests.rs:146` does not cover queued calls.
- Intended and not upheld: a copy's renewals are its home's (engine.rs:123-124 comment), but `Bucket::renew` queues them locally (bucket.rs:695-714).

## Edges

Into kv (verified by grep unless marked):

- `wire/kv.rs`: `put_raw_then`, `take_cell_then`, `remove_then`, `expire_then`, `clear_then`, `list_rows`, `keyed`, `add_then`, `delete_then`, `allow_n_then`, `reset_then`, `refund_n_then`, `Version::new`.
- `wire/locks.rs` (80-129): `remote_ask`, `Locks::of`, `Locks::ask` (returns the waiter id, recorded only when `Some`, :96), `renew` (:39), `release` (:44), `Answer`, `Granted`, `Remote`. `wire/session.rs:605`, `:1092`: `Locks::cancel`.
- `wire/channels.rs:190`, `:194`, `:230`: `Log::take_within`, `Log::skip`, `Log::holds_for`.
- `replication/forward.rs:137`, `:139`, `:282-291`, `:344-353`: `kv::forward::make`, `make_in`, `FILE`, `run`. `replication/forward.rs:255-269`: `enqueue` and `queued`, which `kv/counters.rs:201` and `:212` call. `replication/queue.rs:172`: `from_node` appends the node and op that `kv::forward::run` expects (`forward.rs:329`); replication's `In`/`Out` codec and `KV` tag are used by `kv/forward.rs:22`, `:147`.
- `engine.rs:240`, `bucket.rs:758`: `replication::database_of`; `forward.rs:272`, `:343`, `:352`, `:616`: `Lenders`, `database_file`, `replication::pass_on`.
- `kv::forward::run` is called by `replication/forward.rs:344` (above); `kv::forward::claim_here` runs on the serving thread of that call.
- SQL databases lend their file to kv through `engine::SharedFile` (`Home::Shared`, scope.rs:74-84) and `BucketBuilder::in_file` (bucket.rs:81-83). The SQL side (`sql/inside.rs`) was not read; this is from AGENTS (inferred).
- The config engine (`kv/config`, not reviewed here) keeps its rows in kv.db's `_tinystore_kv_configs` and `_tinystore_kv_config_changes`, and reaches kv through `Kv::of` and `Kv::name` (inferred from the schema comments).
- The CLI (`crates/cli/src/kv.rs`, not read) and the Bun SDK (`sdk/js`, not read) reach kv through the wire (inferred).
- Transactions: `Transaction::takes` and `call` (`tx.rs:42-43`), `after_commit` (`channels/mod.rs:497`), both in `transaction` (root; not read).
- Periodic work: `Store` calls `Host::every` for kv and buffers (engine.rs:127, 131, 271); `kv::maintain` (mod.rs:74) is also public for tests that run maintenance by hand (`fixture.rs`, `counters_tests.rs:90`).

Out of kv into the root: `sqlite::{File, Config, Migration, Tx, own_work, sql_error, in_a_transaction}`, `engine::{Engine, Host, Home, SharedFile, Claim, Copied, copy_file, migrate_in}`, `store::WeakStore`, `memory::{Memory, Reservation}`, `encryption::{EncryptionKey, random}`, `clock::{millis, from_unix_millis}`, `Store::{engine, claim, open_file, keep_file, encryption_key, encryption_key_there, clock, durability, every, memory, node}`.
