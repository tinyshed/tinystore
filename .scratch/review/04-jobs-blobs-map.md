# jobs and blobs: map

As read at commit 3e5ab4b, 18 October 2026.

Paths are relative to `crates/tinystore/src`. Line numbers are from the files as read. Items marked (inferred) were not checked against a caller.

## What it is

`jobs` keeps queues of JSON jobs in `jobs.db` (or in a database's file): add, set, update and cancel by id; due-time ordering; workers and claims that lease jobs and settle them by the handler's answer; retries, repeats (interval or cron), steps, dedupe, rate and concurrency limits, watches. `blobs` keeps named sets of files by path in `blobs/blobs.db`, with bytes inline up to 16 KiB and otherwise in `blobs/objects/` files. Both stand on `sqlite::File` (one writer, readers), `engine` (migrations, claims, `every`, `copy_file`, `SharedFile`) and the root (`Clock`, `Error`, `Memory`). Both have replication forward modules that pass writes from a copy to its home.

## Files

### jobs

| File                              | What it holds                                                                                                                                                                 |
|-----------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `jobs/mod.rs`                     | module doc with the queue example; declares modules; re-exports the public types; `pub(crate)` re-exports for the wire                                                        |
| `jobs/migrations/0001_schema.sql` | `jobs.db` schema: queues, jobs, keys, leases, failed, done, spilled, steps, meta; triggers and the parked index                                                               |
| `jobs/engine.rs`                  | `Jobs` engine: opens the file (store's or a database's), `queue()` registration, close, snapshot, maintenance registration                                                    |
| `jobs/state.rs`                   | `QueueState`: id, policy, alarm, rate, watchers, held leases; `Quiet` logger for repeated events                                                                              |
| `jobs/values.rs`                  | JSON encode and decode of values; inline (<= 512 bytes) or spilled; `MAX_VALUE` 1 MiB                                                                                         |
| `jobs/tx.rs`                      | `TxQueue`: a queue's calls inside a store transaction (`tx.with(&queue)`)                                                                                                     |
| `jobs/write.rs`                   | what add, set, update and cancel do to one id, by the id's current state; the table is in the module doc                                                                      |
| `jobs/rows.rs`                    | one SQL constant per statement and the helpers that run them: insert, renew, update, ask_again, cancel, move_to, follow, unpark_one, keep_group_bound, next_id, parked bounds |
| `jobs/read.rs`                    | `get`, `page` (listing), `job_of` (state from file and memory), `ahead`; `Filter`, `Page`, `Job`, `State`, `LastRun`                                                          |
| `jobs/queue.rs`                   | `Store::queue`, `QueueBuilder`, `Queue<V>` public calls, `write_now`, `claim`, `cancel`, `Claimed::settle`, `All` iterator                                                    |
| `jobs/work.rs`                    | workers: `Inbox`, `Feed`, `Loop` (cycle, write, drain), handler threads (`serve`, `run_one`), `Running::stop`, `start`, `start_remote`, `run_due`                             |
| `jobs/claim.rs`                   | leases and settlements: `Lease`, `Claimed`, `claim` (room, in_order, by_group), `due`, `settle`/`write`, done/retry/fail/run_again, `backoff`, `bounded`; two unit tests      |
| `jobs/run.rs`                     | `Run` (what a handler gets), `When`, `Outcome`/`Answer`                                                                                                                       |
| `jobs/steps.rs`                   | `Run::step`: a handler's answers kept per job across attempts (`kept`, `keep_encoded`)                                                                                        |
| `jobs/policy.rs`                  | `Concurrency` (total, group) and `Policy` (attempts 10, backoff 1 s to 1 h, timeout 1 min, keep 1 week, max_waiting 10 M) with `check`                                        |
| `jobs/rate.rs`                    | `RateLog`: in-memory starts per span; `room`, `take`, `give_back`; one unit test                                                                                              |
| `jobs/schedule.rs`                | `Store::schedule`, `ScheduleBuilder`, `Schedule`; `keep_repeat` and `register` keep the code's repeat on the schedule's one job                                               |
| `jobs/repeat.rs`                  | `Asked` (what the caller asked: every/cron), `Repeat` (kept text: `@every`, cron), `phase_of`, `fnv1a`, `spell`, `parse_interval`; four unit tests                            |
| `jobs/cron.rs`                    | five-field cron parse and `next` on a zone's wall clock, DST handling; seven unit tests                                                                                       |
| `jobs/alarm.rs`                   | `Alarm`: the queue's next due time in memory, `Read` tokens for claims, `wake` of subscribed waiters                                                                          |
| `jobs/call.rs`                    | `JobCall`: the chain `id/at/delay/group/every/cron` then `add/set/update`; `Asked` (what the call asked) and its replication encoding                                         |
| `jobs/watch.rs`                   | `Watch` iterator, `Watchers`, `Subscription`, `Seen` (report on change only), `Woken` flag                                                                                    |
| `jobs/forward.rs` (replication)   | codec and handler for writes passed from a copy to its home: add, set, update, cancel, open, schedule                                                                         |
| `jobs/maintain.rs`                | `maintain(store)`: deletes expired failed rows, done ids past dedupe, orphan key rows; 10,000 rows per transaction                                                            |
| `jobs/fixture.rs` (test)          | `fixture()`, `TestClock` (`now`, `advance`, `reopen`)                                                                                                                         |
| `jobs/queue_tests.rs` (test)      | 26 tests: queue semantics, get/list, dedupe, set/update/cancel, schedules, cron, transactions, sync settings                                                                  |
| `jobs/work_tests.rs` (test)       | 18 tests: handlers, retries, panics, stops, claims, concurrency, rate, steps, parked jobs                                                                                     |
| `jobs/watch_tests.rs` (test)      | 5 tests: watches to their end, cancelled, absent id, clock moves, store close                                                                                                 |

### blobs

| File                               | What it holds                                                                                                                                                                                                                            |
|------------------------------------|------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `blobs/mod.rs`                     | module doc with the avatars example; declares modules; `Store::files`; re-exports                                                                                                                                                        |
| `blobs/migrations/0001_schema.sql` | `blobs.db` schema: sets, files, contents, bodies, cleared, meta, scrub; index on expiry and unnamed contents                                                                                                                             |
| `blobs/engine.rs`                  | `Blobs` engine: open (dirs, migrate, recover), `room` (free disk), `take_id`, `set_id`, `resolve`, `next_revision`, `settle`, `let_files_go`, `snapshot`, `objects_missing`/`objects_after`/`is_object` (replication), `lock`, `rows_of` |
| `blobs/ids.rs`                     | `Ids`: content ids handed out from a block of 1000 reserved in `meta`; holds and doubts; `settled_mark`                                                                                                                                  |
| `blobs/paths.rs`                   | `Folder` (prefix and depth), path and segment checks, `past` (first text after a prefix); four unit tests                                                                                                                                |
| `blobs/info.rs`                    | `FileInfo`, `Usage`, `Page`, `FileRow` (columns and `info`), `etag_of`, `matches`, `meta_of`, `meta_text`                                                                                                                                |
| `blobs/files.rs`                   | `FilesBuilder`, `Files` (folder, put, get, head, copy, rename, delete, expire), `Options`, `FileCall` (the verbs); `check_name`                                                                                                          |
| `blobs/upload.rs`                  | `Upload`: buffers inline up to 16 KiB, spills to `uploads/`, hashes as it goes, `finish` publishes or removes its bytes                                                                                                                  |
| `blobs/change.rs`                  | `Change`: one write's statements in its transaction (`current`, `write`, `name`, `remove`, `release`, `release_all`, `deleted`); `Condition::holds`; the `hidden!` clear predicate                                                       |
| `blobs/read.rs`                    | `StoredFile`: opens by lookup (three tries), checked whole reads, `read_at`, `Read` and `Seek`, `check` (incremental SHA-256)                                                                                                            |
| `blobs/list.rs`                    | `List` pages, `All` iterator, `usage`, `clear` (inline delete up to 10,000 files or a marked clear); `PAST_EVERY`                                                                                                                        |
| `blobs/scrub.rs`                   | scrub: one slice a minute of stored bytes, 1 MiB buffer, `judge` marks a content damaged and logs it                                                                                                                                     |
| `blobs/disk.rs`                    | files on disk: `uploads/` and `objects/` by id (`fan` = id >> 12), `place` (rename and sync), `remove_object`, `link_object` (snapshot), `sweep_uploads`, `DirSync` (grouped directory syncs), Windows helpers                           |
| `blobs/maintain.rs`                | `maintain(store)`: expire, drop cleared, remove unnamed contents, sweep, resolve doubtful ids, settle, scrub                                                                                                                             |
| `blobs/forward.rs` (replication)   | codec and handler for writes passed from a copy to its home: put, create, delete, copy, rename, expire                                                                                                                                   |
| `blobs/fixture.rs` (test)          | `fixture`, `Fixture` (`files`, `blobs`, `objects`, `uploads`, `rows`), `bytes`, `flip`                                                                                                                                                   |
| `blobs/upload_tests.rs` (test)     | 6 tests: commit visibility, inline, abort or drop, size, bound, free disk                                                                                                                                                                |
| `blobs/read_tests.rs` (test)       | 5 tests: whole read checked, ranges unchecked, inline corruption, reader across replace or delete, `read_at` from threads                                                                                                                |
| `blobs/maintain_tests.rs` (test)   | 5 tests: expiry, bytes left by a failed removal, open after a death, scrub finds changed bytes                                                                                                                                           |
| `blobs/list_tests.rs` (test)       | 4 tests: folder segments, prefix text, pages in byte order, clear past its bound                                                                                                                                                         |
| `blobs/files_tests.rs` (test)      | 13 tests: put, type and etag, create, etag conflicts, copy shares bytes, copy and rename, expiry, path refusal, error text, reopen                                                                                                       |

## Types and functions

### jobs

- `Jobs` (engine.rs:28) `pub(crate)`. Fields: `file: Arc<File>`, `lent_by: Option<String>`, `clock`, `queues: Mutex<HashMap<String, Arc<QueueState>>>`, `workers: Mutex<Vec<Arc<Running>>>`, `closed`, `maintaining`, `_claim: Option<Claim>`.
  - `of(store: &Store) -> Result<Arc<Jobs>>` (engine.rs:47); `at(home: &Home) -> Result<Arc<Jobs>>` (engine.rs:58)
  - `start(store, file, lent_by, claim) -> Result<Arc<Jobs>>` (engine.rs:71): migrates, `end_dead_leases` (not on copies), registers maintenance every 60 s
  - `queue(&self, name, kind, policy) -> Result<Arc<QueueState>>` (engine.rs:141): name check, policy check, one registration per process, kind and options must match on a second open
- `QueueState` (state.rs:35): `id`, `name`, `kind`, `policy`, `alarm: Alarm`, `rate: Option<RateLog>`, `watchers`, `held: Mutex<HashMap<i64, Arc<Lease>>>`, `keys_after`, four `Quiet` loggers. `new(id, name, kind, policy, lent_by)` (state.rs:57), `hold`, `release`, `held(id)`, `running_before(next, id, now)`, `room_made(now)`.
- `Queue<V>` (queue.rs:127): `jobs: Arc<Jobs>`, `state: Arc<QueueState>`. Public: `add(&V) -> Result<bool>`, `set(id, &V) -> Result<()>`, `update(id, &V) -> Result<bool>`, `cancel(id) -> Result<bool>`, `get(id) -> Result<Option<Job<V>>>`, `list(&Filter) -> Result<Page<V>>`, `all(Filter) -> All<V>`, `id/at/delay/group` (return `JobCall`), `work(handler) -> Result<Worker>`, `run_due(handler) -> Result<usize>`, `concurrency(u32) -> Workers`, `claim() -> Result<Option<Claimed<V>>>`, `watch(id) -> Watch<V>`.
  - Internal: `write_now(change, asked, value, tx)` (queue.rs:410), `change_of` (queue.rs:435), `cancel_in(id, tx)` (queue.rs:218), `cancel_then` (queue.rs:252, wire), `write_then` (queue.rs:453, wire), `prepared` (queue.rs:489), `run_in(tx, work)` (queue.rs:502), `wake(at, tx)` (queue.rs:510), `fail`, `named`.
- `QueueBuilder<V>` (queue.rs:28): `attempts(u32)`, `backoff(initial, max)`, `timeout(Duration)`, `concurrency(impl Into<Concurrency>)`, `rate(u32, Duration)`, `dedupe(Duration)`, `keep(Duration)`, `max_waiting(u64)`, `open() -> Result<Queue<V>>`.
- `JobCall<'a, V>` (call.rs:27): `id`, `at`, `delay`, `group`, `every`, `cron`, then `add`, `set`, `update`. `Asked` (call.rs:36): `id`, `when`, `group`, `repeat`, `refused`; `prepare(self, value, now) -> Result<Prepared>` (call.rs:210) checks and encodes.
- `Prepared` (write.rs:21): `key`, `at`, `timed`, `repeat`, `group`, `value: Kept`, `now`.
- `write::add/set/update/cancel` (write.rs:52, 74, 106, 133): one id's write inside a transaction; `Cancelled` (write.rs:124).
- `rows::*` (rows.rs): constants per statement; `PARKED_BY = 2^60` (rows.rs:19), `PARKED_FROM = 2^59` (rows.rs:20); `next_id` (rows.rs:169); `insert` (rows.rs:227); `renew` (rows.rs:239); `update` (rows.rs:247); `ask_again` (rows.rs:270); `drop_failed` (rows.rs:285); `cancel` (rows.rs:308); `unpark_one` (rows.rs:328); `move_to` (rows.rs:342); `follow` (rows.rs:352); `keep_group_bound` (rows.rs:157); `check_room` (rows.rs:214); `end_dead_leases` (rows.rs:175).
- `Lease` (claim.rs:75): `next`, `id`, `attempt` (the token), `at`, `key`, `spill`, `group`, `inline`; in-memory state: `until`, `began`, `settled`, `lost`, `cancelled`, `progress`. `begin(now)`, `running(now)`, `cancel()`, `apply(&Settled, extension)`, `last_run(now)`.
- `Claiming` (claim.rs:210) `{queue, now, until, limit}`; `Claimed` (claim.rs:220) `{leases, abandoned, more}`.
- `claim(c, claiming) -> Result<Claimed>` (claim.rs:235); `room` (claim.rs:255); `in_order` (claim.rs:268); `by_group` (claim.rs:279); `due` (claim.rs:336); `Claimed::lease` (claim.rs:360); `abandon` (claim.rs:396); `next_claim` (claim.rs:412).
- `How` (claim.rs:433): `Done`, `Retry { at, cause }`, `Fail { cause }`, `Snooze { at }`, `GiveBack`, `Extend { until }`. `Settled` (claim.rs:458).
- `settle(c, queue, lease, how, now) -> Result<Settled>` (claim.rs:469); `write` (claim.rs:476); `done_alone` (claim.rs:522); `held` (claim.rs:546); `done` (claim.rs:562); `retry` (claim.rs:588); `fail` (claim.rs:616); `next_run` (claim.rs:630); `move_job` (claim.rs:655); `backoff(policy, attempt, id)` (claim.rs:676); `run_again` (claim.rs:693); `bounded` (claim.rs:713).
- `Run` (run.rs:23): `id`, `at`, `attempt`, `group`, `stopped`, `set_progress(&impl Serialize)`, `step(name, work)`, `done`, `retry(when)`, `snooze(when)`, `fail(reason)`. `When` (run.rs:140): `After(Duration)`, `At(SystemTime)`. `Outcome` (run.rs:169).
- Workers (work.rs): `Inbox` (work.rs:43), `Feed` (work.rs:124), `Loop` (work.rs:173: `cycle` 255, `wanted` 289, `write` 346, `settled` 382, `dispatch` 414, `wait` 437, `drain` 233), `Running` (work.rs:546: `stop` 568), `Worker` (work.rs:541: `stop`), `start(jobs, queue, local, handler)` (work.rs:606), `run_loop` (work.rs:732), `run_one` (work.rs:480), `read_value` (work.rs:517, `pub(crate)`), `serve` (work.rs:465), `start_remote` (work.rs:717, wire), `run_due` (work.rs:767).
- `Policy` (policy.rs:37), `Concurrency` (policy.rs:12), `RateLog` (rate.rs:21), `Kept`/`encode`/`decode` (values.rs).
- Schedules: `ScheduleBuilder` (schedule.rs:24), `Schedule` (schedule.rs:122), `keep_repeat(queue, repeat)` (schedule.rs:171), `register` (schedule.rs:189).
- Repeats: `Asked` enum (repeat.rs:25: `Every(Duration)`, `Cron { expr, zone }`), `Repeat` enum (repeat.rs:32: `Every { every, phase }`, `Cron { cron, zone, name }`), `of`, `parse` (repeat.rs:81), `text`, `next(after)` (repeat.rs:108). `Cron` (cron.rs:15), `parse` (cron.rs:59), `next(zone, after)` (cron.rs:90).
- `Alarm` (alarm.rs:26): `lower(at)`, `rung(now) -> Option<Read>`, `set(read, next)`, `forget(read)`, `sleep(now)`, `subscribe(weak)`, `wake()`.
- `Watch<V>` (watch.rs:151, iterator of `Result<Job<V>>`); `Seen::read` (watch.rs:119); `Watchers` (watch.rs:24).
- `Filter` (read.rs:74): `prefix(..)`, `state(State)`, `limit(usize)`, `after(next)`; `Page<V>` (read.rs:107); `Job<V>` (read.rs:42); `State` (read.rs:26); `get` (read.rs:194); `page` (read.rs:215); `rows` (read.rs:252); `job_of` (read.rs:329); `ahead` (read.rs:373).
- `maintain(store) -> Result<Maintenance>` (maintain.rs:46); `run(jobs)` (maintain.rs:51); `batches` (maintain.rs:67); `expire` (maintain.rs:83); `drop_keys_left` (maintain.rs:99).
- Replication forward (forward.rs): `pass_on_write` (forward.rs:40), `pass_on_cancel` (62), `pass_on_schedule` (70), `pass_on_open` (87), `run(store, lenders, bytes)` (forward.rs:109), `head`, `answered`, `corrupt`.

### blobs

- `Blobs` (engine.rs:31) `pub(crate)`: `file: File`, `disk: Disk`, `ids: Ids`, `memory: Arc<Memory>`, `scrubbing: Mutex<Option<Scrubbing>>`, `clock`, `keep_free: u64`, `revision: AtomicI64`, `sets: Mutex<HashMap<String, i64>>`, `_claim`.
  - `of(store) -> Result<Arc<Blobs>>` (engine.rs:152): creates `blobs/`, `uploads/`, `objects/`, migrates, runs `recover` on non-copies, registers maintenance every 60 s.
  - `room(coming) -> Result<()>` (engine.rs:200), `recover` (engine.rs:222), `remove_unnamed_in` (engine.rs:241), `settle` (engine.rs:259), `take_id` (engine.rs:272), `resolve(id)` (engine.rs:287), `next_revision(tx)` (engine.rs:304), `set_id(name)` (engine.rs:311), `now`, `time(millis)`, `let_files_go(ids)` (engine.rs:345).
  - Replication helpers: `objects_missing(store_dir)` (engine.rs:52), `objects_after(store_dir, after)` (engine.rs:71), `is_object(path)` (engine.rs:88).
- `Ids` (ids.rs:16): `start(reserved)`, `take(reserve)` (ids.rs:43), `let_go`, `doubt`, `holds`, `doubtful`, `settled_mark` (ids.rs:80).
- `Disk` (disk.rs:28): `fan(id)` (disk.rs:59), `span(fan)`, `upload_path`, `object_path(id)` (disk.rs:72), `create_upload` (disk.rs:81), `place(id)` (disk.rs:95, rename into `objects/` and sync), `make_fan`, `sync_dir` (disk.rs:130), `remove_object` (disk.rs:140), `hold_removals` (disk.rs:146), `link_object` (disk.rs:154), `remove_upload`, `sweep_uploads(ids)` (disk.rs:182), `ids_in`, `names_in`; `DirSync::run` (disk.rs:248); `read_at` (disk.rs:302, 307).
- `Files` (files.rs:73) `pub`: `folder(segment)`, `key(path) -> FileCall`, `put`, `create`, `upload`, `get -> Option<StoredFile>`, `head -> Option<FileInfo>`, `delete`, `copy(from, to)`, `rename(from, to)`, `expire(path, after) -> bool`, `list() -> List`, `all() -> All`, `usage() -> Usage`, `clear()`. Internal: `whole` (files.rs:192), `publish(whole, options, content, condition)` (files.rs:235), `copy_to(from, to, options, rename)` (files.rs:263), `delete_at` (files.rs:299), `expire_after` (files.rs:323), `head_of` (files.rs:216), `expiry` (files.rs:212), `fail`.
- `FileCall<'f>` (files.rs:378): `content_type`, `meta`, `ttl`, `if_match`, `size`, then `put`, `create`, `upload`, `delete`, `copy_from`, `rename_from`; `write_all` (files.rs:467) is the path every `put` takes through `Upload`.
- `Options` (files.rs:348), `check_name` (files.rs:477).
- `Upload` (upload.rs:34) `pub`: `start(files, path, options)` (upload.rs:63), `take(bytes)` (upload.rs:92; also `io::Write`), `commit(self) -> Result<FileInfo>` (upload.rs:130), `abort`, `finish(condition)` (upload.rs:144), `content()` (upload.rs:173), `pass_on` (upload.rs:207, replication), `bound`, `keep_room` (upload.rs:245), `spill` (upload.rs:260), `write_file` (upload.rs:268), `remove_bytes` (upload.rs:291). `INLINE = 16 KiB` (upload.rs:19).
- `Change<'t, 'c>` (change.rs:138): `current(set, path)` (change.rs:151), `write(set, path, version, condition) -> Result<bool>` (change.rs:175), `name(content)` (change.rs:206), `remove(set, path)` (change.rs:228), `release(id, count)` (change.rs:242), `release_all(contents)` (change.rs:267), `deleted(sql, params)` (change.rs:276), `execute`. `Condition::holds` (change.rs:101). `Version::info` (change.rs:49).
- `StoredFile` (read.rs:33) `pub`: `info()`, `read_all()`, `read_at(&self, bytes, offset)`; `Read` and `Seek` impls. `open(files, whole)` (read.rs:74), `of` (read.rs:89), `check` (read.rs:176), `error_of` (read.rs:195), `lookup` (read.rs:233).
- `List<'f>` (list.rs:47) `pub`: `prefix`, `after`, `limit`, `page()`. `All` (list.rs:183) iterator. `Files::usage` (list.rs:69), `Files::clear` (list.rs:91), `page` (list.rs:126).
- `FileInfo` (info.rs:13), `Usage` (info.rs:27), `Page` (info.rs:35), `FileRow` (info.rs:44), `etag_of` (info.rs:89), `matches` (info.rs:101), `meta_of` (info.rs:105), `meta_text` (info.rs:112).
- `Folder` (paths.rs:19): `folder(segment)` (paths.rs:27), `path(path)` (paths.rs:38), `relative`, `range(text)` (paths.rs:60). `check_segment` (paths.rs:72), `past` (paths.rs:101). `MAX_PATH = 1 KiB`, `MAX_SEGMENTS = 16`.
- `Scrubbing` (scrub.rs:33); `scrub()` (scrub.rs:51); `scrub_place` (scrub.rs:102); `next_to_scrub` (scrub.rs:119); `read_on` (scrub.rs:141); `judge` (scrub.rs:177).
- Maintenance (maintain.rs): `maintain(store)` (maintain.rs:52), `Blobs::maintain` (maintain.rs:60), `expire` (maintain.rs:80), `drop_cleared` (maintain.rs:87), `batches` (maintain.rs:110), `remove_unnamed` (maintain.rs:136).
- Replication forward (forward.rs): `Call<'a>` enum (forward.rs:27), `Set<'a>` (forward.rs:35), `pass_on(store, set, call)` (forward.rs:43), `run(store, bytes)` (forward.rs:78), `options_out`/`options_in`, optional helpers (forward.rs:157-177).

## How a write goes

jobs, `Queue::add(&V)`:
1. `add` (queue.rs:191) -> `add_asked(Asked::default(), value, None)` (queue.rs:395) -> `write_now(Change::Add, asked, value, None)` (queue.rs:410).
2. `write_now`: `named` for errors; on a copy, `pass_on` (queue.rs:171) and return. Otherwise `prepared` (queue.rs:489) -> `Asked::prepare` (call.rs:210): refused check, id and group length, `repeat.of(id)`, the due time, the years 1 to 9999, `values::encode` (values.rs:45) to JSON, `Kept::of` (512-byte line). Result: `Prepared` (write.rs:21).
3. `self.jobs.file().write(bytes, change_of(...))` (queue.rs:422): the closure runs in the file's writer under a savepoint. `change_of` (queue.rs:435) maps `Change::Add` to `write::add` (write.rs:52).
4. `write::add`: `job_by_key`, `failed_key`, and `done_key` when dedupe is set (any hit returns false); `rows::check_room` (rows.rs:214, against `max_waiting`); `rows::next_id` (rows.rs:169: `meta.ids` + 1 in the same transaction); `rows::insert` (rows.rs:227): spills the value past 512 bytes to `_tinystore_jobs_spilled`, `INSERT_JOB`, `INSERT_KEY`.
5. Triggers update `_tinystore_jobs_queues.waiting`. The file commits.
6. `wake(due, tx)` (queue.rs:510): `alarm.lower(at)` and `watchers.changed()`, now or at the end of the enclosing transaction (`tx.after`).

Inside a transaction, `TxQueue::add` -> `run_in(tx, ..)` (queue.rs:502: `tx.takes(file, place)`, `tx.call(work)`). Over the wire, `write_then` (queue.rs:453) uses `file.submit`.

Settlement, `claim::write` (claim.rs:476), run from `work::Loop::write` (work.rs:346) for worker jobs and from `Claimed::settle` (queue.rs:620) for manual claims:
1. `DROP_LEASE where id and attempt = token` (claim.rs:481); zero rows changed -> `Conflict`, which becomes `settled.lost` (claim.rs:469).
2. `unpark_one` for a group job (claim.rs:483).
3. `done_alone` fast path for a done job without repeat or again (claim.rs:487, 522).
4. `held(c, queue, lease)` reads the row or returns `lost`, then `How` decides: `done` (repeat or again -> `run_again`; dedupe -> `KEEP_DONE`; else `DELETE_JOB`), `retry` (backoff, or `fail` past attempts; `move_job`), `fail` (`FAIL_JOB` then `DROP_JOB_ROW`), `snooze` and `give_back` (`move_job`).
5. The write returns `Settled`; in memory the loop applies it (`Lease::apply`, `alarm.lower`).

Blobs, `Files::put(path, bytes)`:
1. `key(path).put(bytes)` -> `FileCall::put` (files.rs:418) -> `write_all` (files.rs:467): `whole` (files.rs:192), `Options::check`, `Upload::start` (upload.rs:63; memory reserve, declared-size check).
2. `Upload::take(bytes)` (upload.rs:92): bytes stay in `buffer` while `fits_inline` (<= 16 KiB). Past that: `keep_room` (upload.rs:245 -> `Blobs::room`, engine.rs:200), `spill` (upload.rs:260: `take_id`, `create_upload` in `uploads/`), `write_file`.
3. `upload.finish(condition)` (upload.rs:144): `check_size`; `content()` (upload.rs:173): inline takes an id, a file is synced and `disk.place(id)` renames it into `objects/` (disk.rs:95).
4. `Files::publish` (files.rs:235) -> `blobs.file.write(bytes, closure)`: `Change::new` (change.rs:147), `Change::write` (change.rs:175): `current`, `Condition::holds`, `next_revision` (engine.rs:304, `meta.revision`), `name(content)` (INSERT_CONTENT and INSERT_BODY, or NAME_CONTENT for shared bytes), `UPSERT_FILE`, `release(existing.content, 1)`.
5. After commit: `let_files_go(freed)` (engine.rs:345) removes the object files of contents left without names. On success `ids.let_go(id)`; on `OutcomeUnknown` with a placed file, `resolve(id)` (engine.rs:287); otherwise `remove_bytes` (upload.rs:291).

Copies: `Upload::finish` (upload.rs:149) passes the buffered bytes to the home (`Files::pass_on`, files.rs:180) and then reads the file back with `head_here`.

## How a read goes

jobs, `Queue::get(id)` (queue.rs:283):
1. `now` from the clock; `file().read(|c| read::get(c, state, id, now))` (read.rs:194).
2. Three lookups in one snapshot: `GET_JOB` (keys joined to jobs, left-joined to live leases), `GET_FAILED`, `GET_DONE`. All three run every time because of how `or` is written (read.rs:201-203; see findings).
3. `job_of` (read.rs:329): state from the row and memory (`held` gives Running and the live attempt), spilled value via `SPILLED` (read.rs:169), `values::decode` (values.rs:54; error rewritten as `corrupt`, read.rs:349), `LastRun`.
4. `ahead` (read.rs:373) for Waiting jobs: `running_before` in memory and `ROWS_BEFORE` capped at `MAX_AHEAD` (10,000).

`Queue::list(&filter)` -> `read::page` (read.rs:215): limit 1 to 1000; `rows` (read.rs:252) uses `PAGE_FAILED` for failed-only listings without a prefix and `PAGE_BY_KEY` otherwise (a union of queue rows and failed rows ordered by key); `job_of` for each row; the state filter is applied after reading; `PAGE_BYTES` (4 MiB) cuts the page; the cursor is `cursor_of`.

`Watch` (watch.rs:206): `Seen::read` re-reads with `get` and reports only a change in state, ahead, attempt, time, progress or error; `Woken::wait` sleeps up to 60 s.

blobs, `Files::get(path)` -> `StoredFile::open` (read.rs:74): `lookup` (read.rs:233, `SELECT_OPEN`: files left-joined to contents and bodies, hidden rows excluded); `StoredFile::of` (read.rs:89) checks the row, inline bodies by SHA-256, or `File::open(object_path)` (`Gone` on NotFound, retried up to three times). `Read` (read.rs:207) hashes whole reads incrementally through `check` (read.rs:176) and returns an error before the last byte if the hash differs. Ranges via `read_at` (read.rs:150) are not hashed. `Files::head` -> `head_of` (files.rs:216). `Files::list`/`all` -> `page` (list.rs:126).

## On disk

### jobs: `jobs.db` (or the database's file), schema 0001 (`migrations/0001_schema.sql`)

Pages of 4 KiB (the schema's comment says so; set by `sqlite`, not checked here).

- `_tinystore_jobs_queues` (id PK, name unique, kind 'queue'|'schedule', waiting >= 0 kept by triggers, in_group).
- `_tinystore_jobs` (queue, next, id; PK (queue, next, id); `without rowid`): `key`, `at`, `attempt` (attempts counted before the live lease), `again` (a set asked a run more), `repeat` (text), `error`, `value` (inline JSON) or `spill` (= job id), `ran`/`took` (last run started, and its ms), `grp`. A due row whose group is full is parked at `next + 2^60`; the partial index `_tinystore_jobs_parked` covers `next >= 2^59`.
- `_tinystore_jobs_keys` (queue, key; PK): `next`, `id`. A key left behind after its job left names no row (the join in `JOB_BY_KEY` ignores it).
- `_tinystore_jobs_leases` (id PK): queue, `next`, `attempt` (the token), `until` (unix ms).
- `_tinystore_jobs_failed` (queue, id PK): key, `at`, `attempt`, `failed`, `error`, value or spill, `ran`, `took`, `grp`; unique index on (queue, key) where key is set; index on (queue, failed, id).
- `_tinystore_jobs_done` (queue, key PK): `until`, `at`, `attempt`, value or spill, `ran`, `took`, `grp`; index on `until`.
- `_tinystore_jobs_spilled` (id PK, value blob): values past 512 bytes; id is the job id.
- `_tinystore_jobs_steps` (job, name PK): `answer` (JSON), `at`. Trigger `_tinystore_jobs_steps_go` deletes a job's steps when its row is deleted.
- `_tinystore_jobs_meta` (name PK, value): `'ids'` high-water mark of job ids.
- Triggers: `_tinystore_jobs_count_insert` / `_count_delete` keep `waiting`.

Values are JSON (`values.rs`); repeats are text (`@every 30s +6178ms`, or `10 3 * * * Europe/Berlin`); steps are JSON.

### blobs: `blobs/blobs.db` and `blobs/`, schema 0001 (`migrations/0001_schema.sql`)

- `sets` (id PK, name unique).
- `files` (set_id, path; PK (set_id, path); `without rowid`): `revision`, `content` (content id), `size`, `sha256` (blob), `type`, `modified`, `expires` (null for never), `meta` (JSON object). Index `files_by_expiry` on (expires, set_id, path) where expires is not null.
- `contents` (id PK): `names` (files naming it; 0 once none does), `size`, `sha256`, `inline` (0/1), `damaged`. Index `contents_unnamed` on (id) where names = 0.
- `bodies` (id PK, bytes): inline bodies.
- `cleared` (set_id, prefix; PK): a marked clear; files under `prefix` at revision <= mark are hidden by `hidden!` (change.rs:16).
- `meta` (name PK): `revision` (high-water of write revisions), `ids` (block high-water), `settled` (every id at or below it is committed or has no file).
- `scrub` (content, pace): where the scrub is and how many bytes this pass reads.

Files:
- `blobs/uploads/<hex id>`: an upload's bytes until its commit; emptied at open.
- `blobs/objects/<hex fan>/<hex id>`: content id's bytes; `fan = id >> 12` (disk.rs:59); a directory per 4,096 ids; renamed in once, never changed.

Constants: inline up to 16 KiB (upload.rs:19); ids reserved 1000 at a time (ids.rs:13); sync every 256 MiB, room check every 64 MiB (upload.rs:23, 26); scrub slices of 1/43,200 of named bytes and at least 1 MiB (scrub.rs:16-19); `MAX_PATH` 1 KiB, 16 segments (paths.rs:12-15); `MAX_TYPE` 256 bytes, `MAX_META` 2 KiB (files.rs:20-22).

## Threads and background work

jobs:
- Maintenance: `store.every("jobs: maintenance", 60 s)` (engine.rs:93) runs `maintain::run`, which holds `maintaining` for its length. It stops with the store.
- Workers (`work::start`, work.rs:606): one loop thread `tinystore-jobs-<queue>` (work.rs:741, `run_loop`) and `local` handler threads `tinystore-jobs-<queue>-<n>` (work.rs:631). The loop owns claims and settlements; handlers run `serve` (work.rs:465). The inbox (`Inbox`, work.rs:43) is the handler-to-loop channel and the alarm's `Wake` target. Stop: `Running::stop` (work.rs:568) sets `stopping`, joins the loop, waits up to GRACE (10 s) for handlers, joins them if they ended. `Jobs::close` stops every worker (engine.rs:239).
- `run_due` (work.rs:767) uses `thread::scope` and returns when the work is done; nothing outlives the call.
- Replication copies: `cancel_then` and `write_then` on a copy `std::thread::spawn` one thread per call that blocks on the home (queue.rs:258, 466). The loop thread count is not bounded.
- Watches block the caller's thread in `Watch::next` (watch.rs:206).
- Locks held: `held` and `rate` mutexes are short; the file writer is held only inside each write closure.

blobs:
- Maintenance: `store.every("blobs: maintenance", 60 s)` (engine.rs:185) runs `Blobs::maintain` (maintain.rs:60).
- `recover` runs once on open for non-copies (engine.rs:181-183): reads marks, `Ids::start`, `sweep_uploads` (every file in `uploads/`), removes unnamed files below the settled mark, `settle`.
- `Disk::removals` (RwLock): `remove_object` takes read; `snapshot` takes write (`hold_removals`, engine.rs:112).
- `DirSync` (disk.rs:234) groups directory syncs on the calling thread.
- The scrub reserves `BUFFER` (1 MiB) from the store's memory with `try_reserve`; if the memory is busy the slice is skipped (scrub.rs:52).
- `Ids` holds its mutex while `take` waits for the writer to reserve a block (ids.rs:43-49), so a writer that needs `Ids` would deadlock; I did not find one (inferred).

## Invariants

jobs
- A settlement applies only to the lease whose token it names: `DROP_LEASE ... and attempt = ?2` (claim.rs:50, 481); zero rows -> `Conflict`. Test: `a_job_whose_lease_ended_runs_again_and_its_stale_lease_settles_nothing` (work_tests.rs:111).
- An id is never given twice: `meta.ids` is incremented inside the transaction that inserts the row (rows.rs:41, 169); a rolled-back write leaves no id. Test: `add_adds_only_to_an_id_that_is_free` (queue_tests.rs:70).
- A key row names its job, or names nothing once its job left (join in `JOB_BY_KEY`, rows.rs:48). Test: `an_id_a_done_job_left_behind_names_nothing_and_maintenance_drops_it` (queue_tests.rs:363).
- `waiting` is maintained by triggers and bounded by `max_waiting` (schema.sql:15, 51-56; rows.rs:214). Test: `a_queue_past_max_waiting_refuses_the_next_job` (queue_tests.rs:307).
- A parked row sits at `next >= 2^59`, `due = next - 2^60` (rows.rs:19-30, `due_of` rows.rs:28; schema.sql:45-49). Tests: `an_update_of_a_parked_job_gives_it_back_its_time` (work_tests.rs:340), `a_group_bounds_its_running_jobs_and_holds_back_no_other_group` (work_tests.rs:256).
- A step is removed with its job's row (schema.sql:136-138). Test: `a_run_that_ends_takes_its_steps_along_and_a_repeats_next_run_starts_without_them` (work_tests.rs:321).
- A job that runs out of attempts is failed, not run again (claim.rs:370-377). Test: `a_job_that_kills_its_process_fails_after_its_attempts` (work_tests.rs:92).
- Totals and groups bound what runs: total from the live lease count (claim.rs:255-265), groups from the running map and parking (claim.rs:279-311). Tests: `a_total_holds_a_queue_to_its_places_across_claims` (work_tests.rs:242), `a_group_bounds...` (work_tests.rs:256).
- Rate: `RateLog` never lets more than its count start in a span (rate.rs:110 test; `a_rate_lets_no_more_than_its_count_start_in_a_span` work_tests.rs:271).
- Backoff doubles up to the maximum with +/-10% jitter (claim.rs:676-689; test claim.rs:745).
- A kept error is at most 4096 bytes, cut on a character (claim.rs:713-722; test claim.rs:756).
- Progress is at most 4 KiB (run.rs:19, 66-78; test queue_tests.rs:452).
- Copies run no workers, maintenance or schedules (engine.rs:94, schedule.rs:85-92).

blobs
- A content id is never given twice: ids come from a block reserved in `meta.ids` inside a write (engine.rs:272-282; ids.rs:43-54). Test: `an_id_is_never_given_twice_and_the_mark_stays_below_what_is_held` (ids.rs:91).
- The settled mark is below every held id (ids.rs:80-83; same test).
- Revisions are not repeated: `next_revision` bumps memory and writes `meta.revision` in the transaction, so a rollback leaves a gap (engine.rs:304).
- A file's bytes are renamed and synced into `objects/` before a commit names them (upload.rs:173-188; disk.rs:95-109 with `make_fan`/`sync_dir`).
- Upload leftovers are removed at open (`sweep_uploads`, disk.rs:182; engine.rs:230). Test: `an_open_removes_what_a_process_that_died_left` (maintain_tests.rs:48).
- A content left without names is removed after commit (change.rs:242-263; engine.rs:345). Test: `bytes_no_file_names_are_removed_when_their_removal_failed_before` (maintain_tests.rs:24).
- Whole reads are checked against SHA-256; ranges are not (read.rs:29-32, 176-188). Tests: `a_whole_read_of_a_changed_byte_fails_before_its_end` (read_tests.rs:10), `a_range_is_not_checked` (read_tests.rs:35), `an_inline_file_whose_bytes_changed_is_corrupt_when_read` (read_tests.rs:52).
- Inline bodies are at most 16 KiB (upload.rs:19, `fits_inline` 254). Test: `a_small_upload_stays_inline` (upload_tests.rs:23).
- A write never leaves less than `keep_free` on the disk (engine.rs:198-214). Test: `a_file_that_would_leave_less_free_disk_than_the_store_keeps_is_refused_and_leaves_nothing` (upload_tests.rs:82).
- A marked clear hides files at or below its revision under its prefix (change.rs:14-21; list.rs:38-45). Test: `a_clear_past_its_bound_hides_every_file_at_once_and_maintenance_removes_them` (list_tests.rs:56).
- Paths: segments are non-empty, not `.` or `..`, no control characters, at most 16 segments and 1 KiB (paths.rs:27-91). Tests: paths.rs:118-137.
- A copy shares its source's bytes (`Place::Shared`, change.rs:208-216). Test: `a_copy_shares_the_bytes_and_outlives_its_source` (files_tests.rs:62).

## Edges

Calls into other modules:
- `crate::engine`: `Claim`, `Copied`, `Engine`, `Home`, `Host`, `copy_file`, `migrate_in` (jobs), `SharedFile` (queue.rs:22 under sql or wire).
- `crate::sqlite`: `File`, `Config`, `Migration`, `Tx`, `own_work`, `sql_error`, `prefix_end`, `TextBytes`, `read_copy` (blobs engine.rs:57).
- `crate::clock`: `millis`, `from_unix_millis`, `unix_millis`. `crate::space::available` (blobs engine.rs:204). `crate::durable::sync_directory` (blobs disk.rs:16). `crate::Reservation` and `memory.reserve` / `try_reserve` (blobs upload.rs:64, scrub.rs:52).
- `crate::replication`: `In`, `Out`, `JOBS`, `BLOBS`, `pass_on`, `database_of`, `database_file`, `Lenders` (jobs `forward.rs`, `engine.rs:194`, `queue.rs:180`; blobs `forward.rs`). Jobs and blobs import replication; AGENTS says engines never import each other (see findings).
- `crate::store::WeakStore` (jobs and blobs keep a weak store for copies).

Called from:
- The public API: `Store::queue`, `Store::schedule` (queue.rs:38, schedule.rs:34), `Store::files` (blobs mod.rs:48), `maintain(store)` for each engine.
- `crate::wire` (inferred from `pub(crate)` re-exports, jobs mod.rs:61-69): `Answers`, `Remote`, `RemoteWork`, `start_remote`, `read_value`, `Hears`, `Report`, `Seen`, `Subscription`, `Lease`, `How`, `Change`, `keep_encoded`, `kept`, and `Queue::cancel_then`, `write_then`, `JobCall::write_then`. Blobs' wire path calls `Files::call`, `FileCall::written`, `Upload::publish` (cfg wire).
- `replication`: calls the forward handlers (`jobs::forward::run`, `blobs::forward::run`), `objects_missing`, `objects_after`, `is_object`, `FILE_IN_STORE`, `snapshot` (inferred from the names; not checked).
- The CLI (`crates/cli`): not read; `maintain` and the public types are the likely edges (inferred).
- Another engine through `inside.rs` or `engine::SharedFile`: jobs opens its file through `Home::Shared` (`Jobs::at`, engine.rs:58-66), which is how `db.queue(...)` lives in a SQL database's file. `SharedFile::engine` keeps one `Jobs` per process per file (engine/shared.rs:68-79), so `end_dead_leases` runs once per shared file. I did not read `inside.rs`.
