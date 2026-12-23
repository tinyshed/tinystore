# Review round 2: SQLite layer of the Blood port

Re-read `group.blood`, `commit.blood`, `file.blood`, `checkpoint.blood`,
`readers.blood`, `connection.blood`, `shim.c`, `lib.blood`, and
`blood/notes/gaps.md`.

Status of prior findings: **3, 6, 9, 10, 11, 12 are closed.** Remaining issues
and bugs introduced by the fixes, worst first.

---

### 1. Finding 1 is still open: a cancelled caller that is told to lead permanently strands `line.led = true` (deadlock)

- **Where:** `blood/sqlite/group.blood:58-70`, `blood/sqlite/group.blood:88-100`, `blood/sqlite/group.blood:136-139`
- **Steps (two ways):**
  - **Self-promoted in `Line.wait` (lines 66-69):**
    1. A cancelled caller enters `Line.wait(w2)`, pushes `w2` into `waiting`, and finds `led == false`.
    2. `line.try_lead()` sets `led = true` and calls `line.pass_lead()`.
    3. `pass_lead()` pops `w2` and calls `tell(caller2, .Lead { own: w2, bytes })`. Because `news` is still open and has capacity 1, `try_send` succeeds and returns `true`; `pass_lead()` returns with `line.led == true`.
    4. Line 69 calls `news.recv()`. Per `guide/concurrency.md`, `Channel.recv()` answers `ChannelClosed` in a cancelled scope. `defer release(move news)` drops the buffered `.Lead`, and `Line.wait` fails `OutcomeUnknown` without passing the lead on.
  - **Race with another leader's `pass_lead()` (lines 69, 92):**
    1. T1 holds the lead; T2 is waiting in `Line.wait(w2)` at `news.recv()`; T3 is waiting behind T2.
    2. T2's scope is cancelled, so `news.recv()` returns `ChannelClosed`. Before T2's `defer std.sync.Channel.release(move news)` closes `news`, T1 runs `pass_lead()`, pops `w2`, and calls `tell(caller2, .Lead { own: w2, bytes })`.
    3. Because `news` is not closed yet, `try_send` succeeds and `tell` returns `true`. T1 exits `pass_lead()` with `line.led == true`.
    4. T2 runs `defer release(move news)` (dropping `.Lead`) and fails `OutcomeUnknown`.
- **What goes wrong:** In both paths `line.led` stays `true` forever with nobody leading, so T3 and every future `File.write` wait forever. (The pure "cancelled while in line and dropped before `tell`" path is now fixed: `tell` returns `false`, `pass_lead()` loops to T3, and T2 honestly hears `OutcomeUnknown`.)
- **Fix:** Instead of `defer release(move news)` in `Line.wait`, on `ChannelClosed` drain `news` with `std.sync.Channel.close_drain(move news)` and call `line.pass_lead()` if it contained `.Lead` (and do the same clean release on `.Ok`).
- **Confidence:** 95% (the race between `news.recv()` returning `ChannelClosed` and `defer release` closing `news` does not depend on whether `Channel.recv()` checks cancellation before or after the buffer).

*(Minor related detail in `File.take_writer`, `file.blood:135`: if a caller does receive `.Lead` and then `file.writer.recv()` returns `ChannelClosed` due to cancellation, `File.lead` properly calls `pass_lead()` so nothing hangs, though the caller hears `Closed` even though the file is still open.)*

---

### 2. New bug from Finding 5's `broken` flag: `commit_batch` continues calling `c.begin()` on a `broken` connection

- **Where:** `blood/sqlite/commit.blood:17-19`, `blood/sqlite/connection.blood:158-160`, `blood/sqlite/file.blood:142-154`
- **Steps:**
  1. In a batch of 3 writes (`[w0, w1, w2]`), `w1`'s `undo_savepoint` or `keep_savepoint` fails.
  2. `apply_one` calls `c.roll_back()`, which fails and sets `c.broken = true`.
  3. `commit_from` sees `!c.in_transaction()`, calls `cancelled_by_last([ans0, ans1])`, and returns 2 answers. On exit, `defer c.roll_back()` runs a second time.
  4. `commit_batch` loops for `w2` (`answers.len() < writes.len()`) without checking `c.is_clean()`, and calls `c.begin()` on the `broken` connection.
- **What goes wrong:**
  - If the second rollback also failed, `c.begin()` fails with `"cannot start a transaction within a transaction"` instead of a clear rollback-failure error.
  - If the second rollback happened to succeed, `c.begin()` runs and commits `w2` on a connection already marked `broken = true` (which `put_back` then throws away).
  - Separately, in `File.put_back` (`file.blood:143`), `file.checkpoints.after_commit(mut c)` runs *before* `if c.is_clean()`, so when a rollback failed it can call `restart_wal` on the stuck connection and advance `not_before`.
- **Fix:** Check `if !c.is_clean()` in `commit_batch` (failing remaining writes directly, or in `Connection.begin`) and move `file.checkpoints.after_commit(mut c)` inside the `if c.is_clean()` branch in `File.put_back`.
- **Confidence:** 95%

---

### 3. New issue from Finding 2's `ts_prepare`: multi-statement or empty SQL fails as `.Internal: not an error`

- **Where:** `blood/sqlite/shim.c:63-66`, `blood/sqlite/connection.blood:126-133`, `blood/sqlite/result.blood:17-29`
- **Steps:** Call `c.batch("select 1; select 2")` or `c.batch("")`.
- **What goes wrong:** `ts_prepare` no longer drops trailing statements silently, but it returns `SQLITE_MISUSE` (21) while SQLite's `sqlite3_errmsg(db)` is still `"not an error"`. `checked` maps `21` to `.Internal`, so callers receive `<sql>: internal: not an error` instead of `.Invalid` with a reason (and trailing comments like `"select 1; -- ok"` are also rejected as `.Internal: not an error`).
- **Fix:** Check a distinct return value from `ts_prepare` (or a small helper error in `compile`) and fail `base.Error.new(.Invalid, ...)` saying whether the SQL was empty or held more than one statement.
- **Confidence:** 99%

---

### 4. Finding 15 Case B is still open: no `c.in_transaction()` check between `finish` and `c.commit()`

- **Where:** `blood/sqlite/commit.blood:41-44`
- **Steps:** `finish(mut c)` encounters a condition where SQLite rolls back the transaction and still returns `Ok(())`.
- **What goes wrong:** `commit_from` calls `c.commit()` without checking `c.in_transaction()` first, so `COMMIT` fails with `"cannot commit - no transaction is active"` and `Connection.commit` wraps it as `OutcomeUnknown` for every `Ok` write even though nothing was saved. (Case A — preserving earlier writes' own errors when `finish` returns `Err` — is closed.)
- **Fix:** Check `if !c.in_transaction()` between `finish(mut c)?` and `c.commit()?` and return `not_saved(move answers, ...)` with a known error instead of calling `c.commit()`.
- **Confidence:** 90% (rare outside `or rollback`, which is excluded in `gaps.md`, so mainly a 1-line hardening against any rollback inside `finish`).

---

### Summary of requested checks

- **Closed:** Finding 3 (`apply_one`), Finding 5 (reader disposal and writer replacement on failed rollback, savepoints, `broken` flag — aside from item 2 above), Finding 6 (`Connection.commit` -> `OutcomeUnknown`), Finding 9 (`PATIENCE_MS = 100` + `not_before` backoff), Finding 10 (`ts_take_wal_frames`), Finding 11 (`due` cleared inside `try_with`, `after_commit` under writer lock), Finding 12 (`file.writing` covers `lead` and `run_alone`), Finding 15 Case A (`not_saved` keeps failed writes' own errors).
- **Partially closed:** Finding 1 (cancelled-in-line fixed, cancelled-while-told-to-lead still hangs), Finding 2 (no longer drops statements, error code/message wrong), Finding 15 Case B (missing `c.in_transaction()` check after `finish`).
