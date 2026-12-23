# Review: SQLite layer of the Blood port

Reviewed `blood/sqlite/` (excluding `vendor/`) and `blood/base/error.blood`
against `crates/tinystore/src/sqlite/{group,file,readers,checkpoint,migrate,connection}.rs`
and the Blood guides.

Worst first.

---

### 1. Cancelled waiter permanently strands the group-commit lead (deadlock) and can still have its write committed

- **Where:** `blood/sqlite/group.blood:56-62`, `blood/sqlite/group.blood:83-86`, `blood/sqlite/group.blood:127-130`
- **Steps:**
  1. Thread 1 calls `File.write(w1)`: `line.try_lead()` sets `led = true`, and T1 waits in `take_writer()` or commits `w1`.
  2. Thread 2 (inside a cancelled task/scope) calls `File.write(w2)`: `try_lead()` returns `false`, `line.waiting.try_send(w2)` succeeds (`waiting = [w2]`), `line.try_lead()` returns `false`, and `news.recv()` returns `ChannelClosed` (per `guide/concurrency.md`, `Channel.recv` answers closed in a cancelled scope). T2's `defer` releases `news` and T2 returns `Closed`.
  3. Thread 3 (uncancelled) calls `File.write(w3)`: pushes `w3` (`waiting = [w2, w3]`) and blocks in `news.recv()`.
  4. Thread 1 finishes and calls `line.pass_lead()`: `try_recv()` pops T2's `w2`, calls `tell()`, which runs `let _ = caller.try_send(move turn)` (ignoring the closed error), releases `caller`, and returns from `pass_lead()` with `line.led` still `true`.
  *(Variant without T3: if T1 pops `w2` inside `Line.batch` before returning, `w2` is committed to SQLite even though T2 was told `Closed`.)*
- **What goes wrong:** Thread 3 and every subsequent `File.write` on the file wait forever because nobody holds the lead and `led` stays `true` forever; alternatively, a write reported as `Closed` is saved. (For non-cancelled 2- and 3-thread interleavings, `Line.wait` + `Line.pass_lead` + `File.lead` + `File.transaction` look free of lost wakeups, assuming `Channel.len()` linearizes with `Channel.try_send()` under the channel lock.)
- **Fix:** Have `tell` return whether `try_send` succeeded, loop in `Line.pass_lead` to the next waiter when it fails (and skip closed callers in `Line.batch` if you also want cancelled writes never to commit).
- **Confidence:** 90% (exact behavior of `Channel.recv()` on a cancelled scope with an already-buffered `.Lead` item depends on `std.sync.Channel`, though `guide/concurrency.md` explicitly states cancelled `recv` answers closed; the `let _ = caller.try_send(...)` return with `led == true` is unambiguous).

---

### 2. `Connection.batch` and `Connection.statement` silently drop every statement after the first `;`

- **Where:** `blood/sqlite/connection.blood:72-77`, `blood/sqlite/connection.blood:64-69`, `blood/sqlite/connection.blood:116-120`
- **Steps:** Call `c.batch("insert into t values (1); insert into t values (2)")` or `c.statement("insert into t values (1); insert into t values (2)")`.
- **What goes wrong:** `compile` calls `sqlite3_prepare_v3` with `tail: .None` and never inspects the unparsed tail. SQLite compiles only the first statement and the call succeeds, silently losing the second write. This also clashes with the name `batch`, which in `rusqlite` (`execute_batch`) and SQLite idioms means multiple statements, whereas Blood uses `script` for multiple statements.
- **Fix:** Pass a `tail` pointer to `sqlite3_prepare_v3` and fail `Invalid` when non-empty SQL remains after the first statement (matching Rust's `connection.rs:341-343`), and consider renaming `batch` to `exec`/`run`.
- **Confidence:** 99%

---

### 3. `apply_one` commits a failed write's partial changes when `rollback to one` or `release one` fails

- **Where:** `blood/sqlite/commit.blood:62-70`
- **Steps:**
  - Case A: Inside a multi-write batch, `apply` makes SQL changes and returns `Err(e)`; `c.is_idle()` is `false`; `rollback to one` then fails (e.g., I/O error or busy).
  - Case B: `apply` makes SQL changes and returns `Ok(v)`; `release one` fails (e.g., disk full or error on release).
- **What goes wrong:** The `?` exits `apply_one` returning the error without rolling back the savepoint or the outer transaction. `commit_from` checks `c.is_idle()` (still `false`), continues running the remaining writes, and commits the transaction — saving the failed write's SQL changes while telling its caller the write failed. (Compare Rust `group.rs:494-499, 579-591`, which tracks `undone` and rolls back the whole batch.)
- **Fix:** On failure of either `rollback to one` or `release one`, mark the batch tainted (or roll back the whole transaction immediately) so `commit_from` never commits a partially applied write.
- **Confidence:** 95%

---

### 4. No `commit_hook` guard against `OR ROLLBACK` / `RAISE(ROLLBACK)` lets later statements autocommit

- **Where:** `blood/sqlite/connection.blood:40-53`, `blood/sqlite/commit.blood:41-46`, `blood/sqlite/commit.blood:115-121`
- **Steps:** A grouped write or `File.transaction` runs `insert or rollback into t values (1)` (violating a constraint so SQLite rolls back the whole transaction and enters autocommit) followed by `insert into t values (2)` before returning.
- **What goes wrong:** Unlike Rust (`connection.rs:88-100`), Blood installs no `sqlite3_commit_hook` to block non-adapter commits. The second statement executes in autocommit and is permanently saved even though `commit_from` sees `c.is_idle()` and reports the transaction as cancelled/failed (and the same happens in `File.transaction` if `body` returns `Err` after that second statement).
- **Fix:** Install a `sqlite3_commit_hook` that refuses any commit not initiated by `Connection.commit` (matching Rust's `commit_only_through_commit`).
- **Confidence:** 98%

---

### 5. `Readers.read` and writer rollback swallow errors and return poisoned connections still inside a transaction

- **Where:** `blood/sqlite/connection.blood:153-157`, `blood/sqlite/readers.blood:30-34`, `blood/sqlite/commit.blood:38, 48, 52, 117`
- **Steps:** Trigger a `rollback` failure (e.g., `SQLITE_BUSY` or I/O error) when ending a read in `Readers.read` or when aborting a write/transaction in `commit_from`/`run_transaction`.
- **What goes wrong:** `Connection.roll_back` runs `c.batch("rollback") ?? ()`, ignoring the failure.
  - In `Readers.read`, `defer readers.give_back(move c)` returns the reader to `idle` still in an open transaction, pinning the WAL snapshot and causing every later read that pops it to fail `begin` with `"cannot start a transaction within a transaction"`. (Rust `readers.rs:377-382` discards any reader where `!connection.is_autocommit()`.)
  - On the writer, `put_back(move c)` returns the writer still in an open transaction, poisoning every subsequent write and transaction on the file until `close`.
- **Fix:** Discard/close any reader where `!c.is_idle()` instead of putting it back in `idle`, and surface or recover (close and reopen, or fail permanently) when a writer rollback leaves `!c.is_idle()`.
- **Confidence:** 95%

---

### 6. `File.transaction` reports a failed `COMMIT` as a raw SQLite error instead of `OutcomeUnknown`

- **Where:** `blood/sqlite/commit.blood:115-122` (compare Rust `file.rs:430-436`)
- **Steps:** Run `file.transaction { ... }` and hit an I/O error or disk full during `c.commit()`.
- **What goes wrong:** `run_transaction` propagates the raw SQLite kind (`.Io`, `.Limit`, `.Internal`, etc.) instead of `.OutcomeUnknown`, unlike `commit_from` and Rust's `File::commit`. Callers matching on `base.Kind.OutcomeUnknown` cannot tell that the transaction may or may not have been saved.
- **Fix:** Catch `c.commit()` errors in `run_transaction` and wrap them as `base.Error.new(.OutcomeUnknown, ...).because(...)` (after ensuring `c.roll_back()` runs if `!c.is_idle()`).
- **Confidence:** 99%

---

### 7. No deferred foreign-key check turns one write's bad FK into `OutcomeUnknown` for the whole batch

- **Where:** `blood/sqlite/commit.blood:51-52`, `blood/sqlite/commit.blood:62-70`, `blood/sqlite/commit.blood:115-122` (compare Rust `group.rs:562-565`, `file.rs:413-417`)
- **Steps:** Create a `DEFERRABLE INITIALLY DEFERRED` foreign key. Submit a batch containing Write A (breaks the FK) and Write B (valid).
- **What goes wrong:** Both writes return `Ok` from `apply`. Then `c.commit()` fails with `SQLITE_CONSTRAINT_FOREIGNKEY`. Both Write A and innocent Write B are rolled back and told `OutcomeUnknown`, even though nothing was committed and Write B did nothing wrong. In `File.transaction`, the same error fails at `COMMIT` instead of rolling back cleanly as `Invalid` with known outcome.
- **Fix:** Run `pragma foreign_key_check` before releasing each savepoint in `apply_one` (rolling back that write alone) and before `c.commit()` in `run_transaction`.
- **Confidence:** 95%

---

### 8. On macOS, `Durability.Full` omits `fullfsync` and `checkpoint_fullfsync`

- **Where:** `blood/sqlite/connection.blood:129-139` (compare Rust `connection.rs:190-194`)
- **Steps:** Open a file with default `Config { durability: .Full }` on macOS and commit.
- **What goes wrong:** `Durability.Full` promises survival across power loss (`connection.blood:13`), yet without `pragma fullfsync = on` and `pragma checkpoint_fullfsync = on`, macOS `fsync` leaves written data in the drive's write cache.
- **Fix:** Enable `pragma fullfsync = on` and `pragma checkpoint_fullfsync = on` on macOS in `configure_writer` (matching Rust).
- **Confidence:** 98%

---

### 9. `wal_checkpoint(restart)` stalls all writers for 5 seconds on every commit past `NOW` with no backoff

- **Where:** `blood/sqlite/checkpoint.blood:33-41`, `blood/sqlite/file.blood:156-162`, `blood/sqlite/connection.blood:44` (compare Rust `checkpoint.rs:148-158, 199-214`)
- **Steps:** Hold one read transaction open while writes grow the WAL past `NOW` (32,000 frames).
- **What goes wrong:** `File.checkpoint_if_due` calls `take_writer()` and runs `pragma wal_checkpoint(restart)` using the connection's 5,000 ms `busy_timeout` instead of Rust's 100 ms `RESTART_WAIT`. Worse, there is no `restart_from` backoff, so every subsequent commit past 32,000 frames repeats the 5-second stall while holding the writer connection.
- **Fix:** Temporarily set `busy_timeout` to 100 ms around `wal_checkpoint(restart)`, inspect its `busy` result, and back off exponentially (`restart_from`) before retrying restart.
- **Confidence:** 98%

---

### 10. `ts_wal_frames` is never cleared before a commit, so failed/rolled-back commits return stale WAL sizes

- **Where:** `blood/sqlite/shim.c:29-49`, `blood/sqlite/commit.blood:25`, `blood/sqlite/commit.blood:122` (compare Rust `checkpoint.rs:116-120`)
- **Steps:** Commit #1 leaves the WAL at `>= SOON` (or `>= NOW`) frames; Commit #2 (or a transaction) then fails or rolls back without committing.
- **What goes wrong:** Because `keep_frames` only overwrites the cached `int` on commit and nothing clears it beforehand, `c.wal_pages()` still returns Commit #1's frame count. Commit #2 feeds that stale value to `checkpoints.after_commit()`, triggering spurious passive checkpoints (or repeated 5-second `restart` stalls if the previous count was `>= NOW`).
- **Fix:** Clear the stored frame count before each commit (`ts_take_wal_frames` semantics) so a commit that does not finish reports 0.
- **Confidence:** 98%

---

### 11. `Checkpoints.run_due` clears `due` before acquiring `own`, and `after_commit` can overwrite `NOW` with a smaller count

- **Where:** `blood/sqlite/checkpoint.blood:25-41` (compare Rust `checkpoint.rs:163-173`)
- **Steps:**
  - Lost checkpoint: Thread 1 holds `checkpoints.own` inside a passive checkpoint. Thread 2 finishes a commit past `SOON`, stores `due = 1500`, enters `run_due()`, calls `due.swap(0, .AcqRel)`, and calls `try_with`, which immediately returns because Thread 1 is busy. The new checkpoint request is discarded even if Thread 1 stops at an earlier frame and no more writes arrive.
  - Lost `NOW`: Thread 2 commits at `1500` frames and releases the writer; Thread 1 takes the writer, commits to `32_000`, releases the writer, and calls `after_commit(32_000)`; Thread 2 then calls `after_commit(1500)` and overwrites `due` with `1500`, suppressing the restart.
- **Fix:** Acquire `checkpoints.own` with `try_with` before clearing `due`, and update `due` with a monotonic max (or store `due` while holding the writer) so a smaller stale frame count cannot overwrite `NOW`.
- **Confidence:** 95%

---

### 12. Calling `File.write` or `File.transaction` from `File.write`'s `apply` or `finish` deadlocks

- **Where:** `blood/sqlite/file.blood:111-120`, `blood/sqlite/file.blood:129-132`, `blood/sqlite/file.blood:148-152`
- **Steps:** Pass an `apply` or `finish` closure to `File.write` that calls `file.write(...)` or `file.transaction(...)` (Blood's `from {}` closures can borrow `file`, as `file_tests.blood:99` does).
- **What goes wrong:** `File.lead` does not set `file.in_transaction` while running `commit_batch`. `refuse_inside_a_transaction` passes, so a nested `file.write` waits forever for the leader (itself) and a nested `file.transaction` waits forever in `take_writer()` for the connection it already holds. (Also, a nested `file.read` succeeds instead of failing `Invalid`, even though it cannot see the batch's uncommitted writes.)
- **Fix:** Store `std.perf.thread_id()` in `file.in_transaction` around `commit_batch` in `File.lead` and reset it to `0` before putting the writer back.
- **Confidence:** 90% (same caveat as Rust's `group.rs` not entering `Held`, though Blood's closure capture makes it easier to hit accidentally).

---

### 13. No cross-file transaction deadlock detection

- **Where:** `blood/sqlite/file.blood:17`, `blood/sqlite/file.blood:148-152` (compare Rust `file.rs:865-965`)
- **Steps:** Thread 1 inside `file_a.transaction` calls `file_b.write` (or `file_b.transaction`), while Thread 2 inside `file_b.transaction` calls `file_a.write` (or `file_a.transaction`).
- **What goes wrong:** `in_transaction` is tracked per `File`, so neither call detects the cycle and both threads wait forever in `take_writer()` instead of failing `Unavailable`.
- **Fix:** Track active writer-holder and waiter edges across files per thread and fail `Unavailable` when a wait would close a cycle (matching Rust's `Waits::closes_a_ring`).
- **Confidence:** 95%

---

### 14. `File.migrate` keeps foreign keys enabled and skips the post-migration check

- **Where:** `blood/sqlite/migrate.blood:25-31` (compare Rust `file.rs:733-744`, `migrate.rs:144-156`)
- **Steps:** Run a migration that rebuilds a parent table (create new, copy, drop old, rename) when child rows reference it with `ON DELETE CASCADE`.
- **What goes wrong:** `File.migrate` runs inside a regular transaction with `foreign_keys = on`, so dropping the old parent table silently deletes child rows (or fails the migration with a constraint error instead of validating references after the schema change).
- **Fix:** Execute `pragma foreign_keys = off` before the migration transaction (holding the writer), run `pragma foreign_key_check` before commit, and restore `pragma foreign_keys = on` afterward (matching Rust's `migrate_checked`).
- **Confidence:** 95%

---

### 15. `finish` error overwrites earlier writes' own errors; missing `c.is_idle()` check after `finish`

- **Where:** `blood/sqlite/commit.blood:20-23`, `blood/sqlite/commit.blood:51-52` (compare Rust `group.rs:500-503`)
- **Steps:**
  - Case A: Write 0 fails with `Conflict`, Write 1 succeeds, then `finish(mut c)` returns `Err(e)`. `commit_batch` calls `same_error(e, writes.len() - from)`, so Write 0 hears `e` instead of `Conflict`.
  - Case B: `finish(mut c)` causes SQLite to roll back the transaction and returns `Ok(())`. `commit_from` skips checking `c.is_idle()` and calls `c.commit()`, which fails with `"cannot commit - no transaction is active"` and reports `OutcomeUnknown` for every write even though nothing was saved.
- **Fix:** Keep failed writes' own errors when `finish` fails (only overwriting `Ok` entries), and check `c.is_idle()` after `finish(mut c)?` before calling `c.commit()`.
- **Confidence:** 98%

---

### 16. `Line.batch` checks `MOST_BYTES` before adding `next.bytes` (and `total += size` can trap)

- **Where:** `blood/sqlite/group.blood:66-77` (compare Rust `group.rs:329-335`)
- **Steps:** Queue a 100-byte write followed by a 20 MiB write (or a write with `bytes` near `u64::MAX`).
- **What goes wrong:** Because `Line.batch` checks `total < MOST_BYTES` *before* pulling `next` from `line.waiting`, the 20 MiB write is merged into the 100-byte write's batch instead of committing alone, contradicting `MOST_BYTES`'s doc comment (`group.blood:11`). If `total + size` overflows `u64`, Blood traps while the leader holds `led = true` and the writer connection, hanging all future callers.
- **Fix:** Peek or track a pending oversized item and break when `total` would exceed `MOST_BYTES` (using saturating addition).
- **Confidence:** 95% (99% on merging oversized writes; trap behavior depends on default overflow checks).

---

### 17. Behavioral differences from Rust in `Connection.open`, `File.open`, and `File.migrate`

- **`Connection.open` runs `pragma auto_vacuum = incremental` on every open** (`blood/sqlite/connection.blood:131` vs Rust `connection.rs:172-180`): writes page 1 on already-populated files instead of preparing the pragma only when `page_count == 0`. **Confidence:** 98%.
- **`File.open` does not create missing parent directories** (`blood/sqlite/file.blood:23-35` vs Rust `file.rs:155-157`): opening `"missing/a.db"` fails `Io` where Rust creates `missing/`. **Confidence:** 99%.
- **Migration SQL errors map to `Internal` instead of `Invalid`** (`blood/sqlite/migrate.blood:49`, `blood/sqlite/result.blood:17-29` vs Rust `migrate.rs:102`, `connection.rs:319-321`): `checked` maps `SQLITE_ERROR` (1) to `.Internal`, so a syntax error or missing table in a migration is misclassified. **Confidence:** 99%.
- **`File.migrate` always takes the writer lock and starts a write transaction** (`blood/sqlite/migrate.blood:30` vs Rust `file.rs:647-652`): even when all migrations are already applied, it runs `create table if not exists _tinystore_migrations` on the writer instead of checking on a reader first. **Confidence:** 99%.
- **`migrate.blood:42-47` does not check `applied[i].version == i + 1`** (vs Rust `migrate.rs:212-216`): a gap in `_tinystore_migrations.version` yields a misleading mismatch or tries to re-insert an existing version. **Confidence:** 98%.
- **`Connection.open` does not set `SQLITE_LIMIT_ATTACHED = 0`** (`blood/sqlite/connection.blood:40-53` vs Rust `connection.rs:109`): statements can still `ATTACH DATABASE` another file. **Confidence:** 95%.
- **Fix:** Match Rust for each: guard and prepare `auto_vacuum` on `page_count == 0`, call `make_dir_all` on parent in `File.open`, map `SQLITE_ERROR` in `migrate` to `.Invalid`, check applied steps on a reader first in `File.migrate`, verify `applied[i].version == i.to_i64() + 1`, and set `SQLITE_LIMIT_ATTACHED = 0`.

---

### 18. Confusing names and comments for newcomers

- **`Connection.batch` vs `Connection.script`** (`blood/sqlite/connection.blood:72-83`): `batch` runs one statement and `script` runs several — the opposite of `rusqlite::execute_batch`. **Fix:** Rename `batch` to `exec` (or `run_sql`) and keep `script` for multi-statement SQL. **Confidence:** 99%.
- **`wal_pages` / "in pages"** (`blood/sqlite/connection.blood:97`, `blood/sqlite/checkpoint.blood:8, 24`): SQLite's WAL hook reports **frames**, not unique database pages (overwriting the same page 10 times adds 10 frames). **Fix:** Rename `wal_pages` to `wal_frames` and say "frames" in the comments. **Confidence:** 99%.
- **`File.write` doc comment** (`blood/sqlite/file.blood:50-54`): "`apply` may run on another caller's thread and carry out their write, so always pass the same one for a file" has an ambiguous pronoun and does not say the same rule applies to `finish`, nor what `bytes` measures, nor that a failing `finish` rolls back every write in the batch. **Fix:** Rewrite the two sentences to state that any caller's `apply` and `finish` can run any other caller's write in the same commit, define `bytes` as the estimated WAL/commit size used for batching, and note that a failing `finish` rolls back the batch. **Confidence:** 95%.
- **Duplicate `"a commit"` in `OutcomeUnknown` errors** (`blood/sqlite/commit.blood:96`, `blood/sqlite/connection.blood:149`): interpolating `cause` produces `"<path>: a commit: outcome unknown: a commit: <kind>: ..."`. **Fix:** Store SQLite's message (or omit `"a commit"` from the inner `what`) instead of duplicating the prefix. **Confidence:** 90%.
- **Comment on `tell`** (`blood/sqlite/group.blood:126`): `"The caller is waiting for exactly this message, so there is always room."` is false once a waiter cancels (finding 1). **Fix:** Update the comment when `tell` handles closed channels. **Confidence:** 95%.
- **`Statement` is `@derive(Copy)` with an unbounded cache** (`blood/sqlite/statement.blood:7`, `blood/sqlite/connection.blood:64-69`): nothing prevents a caller from calling `c.statement(same_sql)` while an earlier copy is still stepping, clobbering the cursor and bindings. **Fix:** Document the single-active-use rule on `Connection.statement` (or bound/checkout statements as `rusqlite` does). **Confidence:** 90%.
