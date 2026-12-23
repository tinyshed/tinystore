# Review of `blood/kv/`

Ordered worst first within each section, and overall ordered by the prompt's
six categories.

## 1. Wrong results

### 1.1 Cross-store nested transactions write to the wrong `kv.db` and can repeat versions
- **Where:** `blood/kv/transaction.blood:25-36`, `blood/kv/transaction.blood:125-129`
- **Steps:** Open two stores `kv1` and `kv2`, each with a bucket `"a"` (both get `id = 1`). On one thread, run:
  ```blood
  kv1.transaction { mut tx1 =>
      try kv2.transaction { mut tx2 =>
          try b1.set_in(mut tx2, "k", 99)
      }
  }?
  ```
- **What goes wrong:** `Kv.check_transaction` only checks `kv.transaction_on == std.perf.thread_id()`, not whether `tx` belongs to `kv`. Because both `kv1.transaction_on` and `kv2.transaction_on` hold the current thread's id, the check passes and `b1.set_in(mut tx2, ...)` writes into `kv2.db` under `b1.scope.id` (overwriting whatever bucket has that id in `kv2.db`) with a version drawn from `kv1.revision`. When `kv2.transaction` commits, `kv2.revision.keep(mut tx2)` sees no version taken from `kv2.revision` and does not advance `kv2._tinystore_kv_meta`, so after reopening `kv2`, new writes will reuse those version numbers (violating KV-05).
- **Fix:** Wrap `mut sqlite.Connection` in an opaque `kv.Tx` carrying the `Kv` (or connection identity) it opened on, and verify `tx` matches `scope.kv` instead of checking only the thread id.
- **Confidence:** 100%

### 1.2 Stale `Renewal.now` lets a delayed renewal resurrect an expired idle key
- **Where:** `blood/kv/bucket.blood:149-174`, `blood/kv/cells.blood:178-187`
- **Steps:**
  1. Open an `Idle(30m)` bucket and `set("token", 1)` at `t = 0` (`expires = 1_800_000`).
  2. At `t = 1_799_999`, Thread A starts a `kv.transaction` that holds the writer for 3 ms.
  3. At `t = 1_799_999`, Thread B calls `bucket.get("token")`: `scope.look` succeeds (`1_800_000 > 1_799_999`), builds `Renewal { now: 1_799_999, seen: 1_800_000, expires: 3_599_999 }`, and queues `.Renew` behind Thread A.
  4. At `t = 1_800_001`, Thread C calls `bucket.get("token")` and observes `.None` (key expired, KV-03).
  5. At `t = 1_800_002`, Thread A finishes and Thread B's `.Renew` runs on the writer.
- **What goes wrong:** `renew_cell` guards against expiry with `where ... and expires = ?4 and expires > ?6`, binding `?6 = renewal.now`. Because `renewal.now` was captured *before* `scope.look` (which already proved `seen > now`), `expires > ?6` is a tautology whenever `expires = ?4`, so the delayed renewal updates `expires` to `3_599_999` and brings the expired key back for Thread C's next read. (The existing test in `bucket_tests.blood:229-240` did not catch this because it constructs `renewal_of` *after* advancing the clock.)
- **Fix:** Check `expires > store.now_millis()` on the writer inside `renew_cell` at write time (passing `std.sys.Clock` through `Kv.write` / `apply`, as Rust's `kv.now()` does) rather than using the `now` captured before the read.
- **Confidence:** 100%

### 1.3 `Once.save` conflates encode failure with save success — reports `kept: true` and re-runs `work()` for every waiter
- **Where:** `blood/kv/once.blood:65-67`, `blood/kv/once.blood:103-107`
- **Steps:** Open `let o = kv.once<Option<()>>("test")?` (or `Option<Option<i64>>`) and have two threads call `o.fetch("k") { => .Ok(.Some(())) }` at once (with the second waiting on the first).
- **What goes wrong:** `once.answers.set` fails `Invalid` in `Value.to_row`. `Once.save` swallows that error and evaluates `(try Value.to_row(value)).ok()`, which also fails and returns `.None`. `Once.fetch` then treats `unsaved.is_none()` as saved and returns `Fetched { value: .Some(()), age: 0, kept: true }` even though nothing is in `kv.db`, while `defer runs.release(place, .None)` wakes every waiter with `.Look`, causing each waiter to find nothing and run `work()` again (violating KV-11).
- **Fix:** Encode `value` once and have `Once.save` return a distinct result (`Saved` vs `Unsaved(Option<Row>)`) so `kept` is `false` whenever saving failed, and fail or propagate unencodable `Invalid` values instead of reporting them as kept.
- **Confidence:** 100%

### 1.4 `Bucket.take_in` / `get_in` / `entry_in` mutate an idle key's expiry on a `Corrupt` error, and `take_in` can skip deleting an expiring key
- **Where:** `blood/kv/transaction.blood:38-41`, `blood/kv/transaction.blood:66-70`, `blood/kv/transaction.blood:95-103`
- **Steps:**
  - *Part A:* Write a `str` under `"a"` in an `Idle(30m)` bucket, advance 20 minutes, open the same bucket name as `Bucket<i64>` with `Idle(30m)`, and inside `kv.transaction` call `try numbers.take_in(mut tx, "a")` (or `get_in`), catch `Corrupt`, and commit.
  - *Part B:* Put `"a"` expiring at `t = 1000`. Inside `kv.transaction`, call `take_in` when `get_in` reads `now = 999` and the clock reaches `1000` before `delete_in` runs.
- **What goes wrong:** In Part A, `read_in` executes `.Renew` in its own savepoint *before* `decode` runs, so when `decode` fails `Corrupt`, the failed call leaves the key's expiry extended inside the transaction (violating DUR-02); even on a valid key, `take_in` wastes a savepoint and an `UPDATE` renewing a key it immediately deletes. In Part B, `delete_in` reads `now = 1000`, treats `"a"` as expired, skips `remove_cell`, and returns `false`, which `take_in` discards (`let _ =`), leaving the row in `_tinystore_kv_cells` (so a 1 ms clock step back makes the already-taken key reappear).
- **Fix:** Implement `take_in` as one `tx.nested` step with a single `now_millis()` (`live_cell` -> `decode` -> `remove_cell`, without renewing), and in `get_in`/`entry_in` decode before calling `.Renew`.
- **Confidence:** 100%

### 1.5 Unchecked `i64` arithmetic traps on overflow in `Rate.decide`, `age_of`, and `renewal_due`
- **Where:** `blood/kv/rate_limit.blood:85,91-92`, `blood/kv/once.blood:96-100`, `blood/kv/expiry.blood:36`
- **Steps:**
  - `Rate { interval: 10, burst: 3 }.decide(std.i64.MAX, -100, 1)` (damaged `due` in file with pre-1970 clock): `most = -70`, `start = std.i64.MAX`, so `most - start` and `next - most` both overflow `i64` and trap. `now + rate.burst * rate.interval` on line 85 also traps when `now > std.i64.MAX - burst * interval` (`new_rate` permits `burst * interval` up to `std.i64.MAX / 4`).
  - Open `kv.once("x", std.time.nanos(std.i64.MAX))`: `to_millis(keep)` rounds up to `9_223_372_036_855` ms, and `9_223_372_036_855 * 1_000_000 > std.i64.MAX`, so if `left <= 0` (e.g., clock ticks between `entry` and `store.now_millis()` in `Once.kept`), `std.time.millis(whole)` overflows; likewise, a Rust-written `expires_at = i64::MAX` with `now < 0` overflows `expires_at - now` on line 98 (and in `expiry.blood:36`).
- **What goes wrong:** Blood traps on signed integer overflow, crashing the program instead of clamping/saturating cleanly (the damaged-file test in `rate_limit_tests.blood:127` only tested `now = 0`).
- **Fix:** Use `saturating_add` and `saturating_sub` for all timestamp arithmetic in `Rate.decide`, `age_of`, and `renewal_due`, and cap `whole` in `age_of` at `std.i64.MAX / 1_000_000` (computing from a single `now`).
- **Confidence:** 95%

### 1.6 `Scope.look_in` does not verify the transaction is still open after an involuntary rollback
- **Where:** `blood/kv/transaction.blood:105-111`
- **Steps:** Inside `kv.transaction`, trigger an error that causes SQLite to roll back the transaction (e.g., disk full or a failed savepoint release in `sqlite/nested.blood:21`), catch the error, and call `bucket.get_in(mut tx, "k")` or `counters.get_in(mut tx, "k")`.
- **What goes wrong:** Unlike `Kv.write_in` (which runs inside `tx.nested` and checks `c.in_transaction()`), `Scope.look_in` executes `live_cell` directly on `tx` in autocommit mode and succeeds, returning committed state instead of failing `Invalid` as DUR-02 requires.
- **Fix:** Expose `Connection.in_transaction` (or a `require_transaction` helper) from `sqlite` and check it at the start of `Scope.look_in`.
- **Confidence:** 95%

### 1.7 `Bucket.update` performs a second DB read when `change` returns `.None`
- **Where:** `blood/kv/update.blood:21-30`
- **Steps:** Put `"a" = 1`. Caller 1 calls `bucket.update("a") { move v => /* Caller 2 writes "a" = 2 or deletes "a" */; .None }`.
- **What goes wrong:** Line 30 calls `bucket.get(key)?`, hitting SQLite a second time and returning `.Some(2)` or `.None` rather than the `.Some(1)` that `change` inspected and chose to leave unchanged (and on an `Idle` bucket, potentially triggering a renewal).
- **Fix:** Keep the `Option<Cell>` read at the top of the loop and decode the value from that `Cell` when `change` returns `.None` instead of calling `bucket.get(key)`.
- **Confidence:** 100%

### 1.8 `Quota` clamps negative (pre-1970) reset times to `0`
- **Where:** `blood/kv/windows.blood:25`, `blood/kv/quota.blood:82-84`
- **Steps:** With a clock set before Unix epoch (`now = -10_000` ms) and a 1-second window (`resets = -9_000`), exhaust the quota and call `allow` once more.
- **What goes wrong:** `decide_use` computes `max(retry_at ?? 0, -9_000)` = `0` instead of `-9_000`, and `save_used` initializes `last = 0`, storing row `expires = 0` instead of `-9_000` (keeping the row alive 9 seconds past its window reset and diverging from Rust's `quota.rs:274,315`).
- **Fix:** Initialize `retry_at` from the first refusing window (not `0`) and `last` from `used[0].resets` (or `std.i64.MIN`).
- **Confidence:** 100%

## 2. Files that differ from the Rust's

Schema (`0001_schema.sql`), `_tinystore_migrations`, bucket roles, key/branch path encoding, value type tags, counters, rate limit rows, quota JSON (`{"name":[count,resets],...}` sorted by name), and `_tinystore_kv_meta` revisions all match Rust byte for byte, with only minor edge-case divergences:

- **Pre-1970 quota expiry:** `blood/kv/quota.blood:82` stores `expires = 0` instead of negative `max(resets)` (see 1.8 above).
- **Sub-millisecond quota window spans:** `blood/kv/windows.blood:56` calls `after(now, window.span)` which rounds up via `to_millis` (`expiry.blood:45`), whereas Rust's `quota.rs:44` truncates via `span.as_millis()` (e.g., a 1.5 ms span stores `now + 2` in Blood vs `now + 1` in Rust).
- **Non-blob/non-int `value` column in a tampered file:** `blood/kv/cells.blood:277-282` (`row_at`) reads SQLite `TEXT` or `REAL` as `.Bytes(select.bytes_at(at))` instead of failing on unexpected column type like Rust's `cells.rs:557-564`; a tampered `TEXT` cell beginning with `\x01` would decode as `str` rather than `Corrupt`.

Otherwise: **nothing found**.

## 3. Waiting forever

### 3.1 `Bucket.take` has an unbounded retry loop and can livelock under concurrent writers
- **Where:** `blood/kv/bucket.blood:99-112`
- **Steps:** Thread A updates key `"k"` in a tight loop (`bucket.set("k", n)`). Thread B calls `bucket.take("k")` (with `if_version: .None`).
- **What goes wrong:** `take` reads on a reader, decodes, and then sends `.Delete(if_version: cell.version)`. Whenever any `set` runs on the writer before that `Delete` (even in the same group-commit batch), `Delete` returns `Conflict` and `take` loops indefinitely with no bound, starving Thread B (unlike Rust's `take`, which runs atomically in one FIFO writer turn).
- **Fix:** Fall back to `kv.file.transaction` (reading, decoding, and deleting under the writer lock so a `Corrupt` decode still leaves the key intact) after a `Conflict` (or whenever `look` finds a row).
- **Confidence:** 95%

In `once` (`once.blood`, `runs.blood`) and `transaction` (`transaction.blood`): **nothing found**. Same-thread re-entry is refused in both `Runs.claim` and `File.refuse_inside_a_transaction`, `defer` unconditionally releases `Runs` entries and `transaction_on`, cancelled waiters unblock on `ChannelClosed`, and two-file transaction deadlocks are already documented in `gaps.md`.

## 4. Errors lost

- **`Once.save` swallows encode errors and reports `kept: true`** (`blood/kv/once.blood:66-67, 103-107`): covered in 1.3 above.
- **`last_revision` ignores missing `'revision'` row** (`blood/kv/names.blood:21-26`):
  - **Steps:** Open a damaged `kv.db` where the `'revision'` row was deleted from `_tinystore_kv_meta` while `_tinystore_kv_cells` holds existing rows.
  - **What goes wrong:** `let _ = select.step("the revision")?` discards `false` and `select.int_at(0)` silently returns `0`, causing subsequent writes to start at version `1` and repeat existing versions (KV-05) instead of failing `Corrupt`.
  - **Fix:** Fail `Corrupt` if `!select.step("the revision")?`.
  - **Confidence:** 100%
- **`Bucket.take_in` discards `delete_in`'s `bool` return** (`blood/kv/transaction.blood:68`): covered in 1.4 above.
- **`new_expiry` silently ignores `expires_at` when `ttl` is also set** (`blood/kv/expiry.blood:7-11`):
  - **Steps:** Call `bucket.set("k", 1, WriteOptions { ttl: .Some(MINUTE), expires_at: .Some(deadline) })`.
  - **What goes wrong:** `ttl` wins and `expires_at` is silently dropped with no error.
  - **Fix:** Replace the two `Option` fields on `WriteOptions` with a single `Option<Expires>` enum (or fail `Invalid` when both are `.Some`).
  - **Confidence:** 100%

## 5. Speed on the hot path

### 5.1 Extra heap allocations and full-payload copies on point reads
- **Where:** `blood/kv/cells.blood:45,277-282`, `blood/kv/value.blood:96,103,115,125,132`
- **Input:** Any `Bucket.get` of `str`, `Vec<u8>`, `f64`, `u64`, or `f32`.
- **What goes wrong:** `live_cell` calls `select.bytes_at(2)` (allocating and zero-filling a `Vec<u8>`, then copying from SQLite), and `Value.from_row` then allocates and copies the entire payload a *second* time for `str` (`from_utf8_slice`) and `Vec<u8>` (`.to_vec()`) just to strip the 1-byte tag (an extra 1 MiB copy on a 1 MiB blob). Fixed-width `f64`/`u64`/`f32` also heap-allocate a 5- or 9-byte `Vec<u8>` on every read, and `row_at` calls `sqlite3_column_type` twice (`is_int`, then `is_null`) for non-integer rows.
- **Fix:** Decode `Value` directly from the SQLite column bytes while the statement is still stepped (inside the `kv.read` closure) instead of materializing an intermediate `Row.Bytes(Vec<u8>)`.
- **Confidence:** 100%

### 5.2 Extra copies and allocations on small writes and `put` paths
- **Where:** `blood/kv/value.blood:123,131,136,156-168`, `blood/kv/cells.blood:141`, `blood/kv/put.blood:58-59`, `blood/kv/quota.blood:45`, `blood/kv/once.blood:105`
- **Input:** `Bucket.set` (`Json<T>`, `f64`, `u64`, `f32`), `Bucket.create`, `RateLimit.allow`, `Quota.allow`, `Once.save` on an oversized value.
- **What goes wrong:** `Json<T>.to_row` encodes JSON into a `str` and then copies it into a new `Vec<u8>` in `tagged` to prepend `0x03`; `write_cell` (`cells.blood:141`) clones `row` (`else { row.clone() }`) on every `create` and `if_version` write solely because of the `if` expression; `put_at` (`put.blood:58-59`) clones both `target.path` and `row` on every `RateLimit.allow`, `Quota.allow`, and `Quota.refund`; `Quota.allow` (`quota.blood:45`) clones `quota.windows` (and every window's `name`) on every call; and `Once.save` (`once.blood:105`) encodes an oversized (> 1 MiB) value twice.
- **Fix:** Branch around `bind_cell` in `write_cell` without cloning `row`, pass `put_at` by `move` (or call `replace_cell` directly), keep `Quota`'s windows behind a `Shared` or pass a slice, and encode once before saving in `Once.fetch`.
- **Confidence:** 100%

### 5.3 Redundant work in `Bucket.update` (idle), `Bucket.read` (idle), `Bucket.has_in`, and `Kv.id_of`
- **Where:** `blood/kv/update.blood:21,31`, `blood/kv/bucket.blood:151,168`, `blood/kv/transaction.blood:49`, `blood/kv/engine.blood:49`
- **Input:** `update` or `get` on an `Idle` bucket; `has_in` on a non-`Idle` bucket with a spilled value; repeated `kv.bucket("name")`.
- **What goes wrong:** `Bucket.update` on a due `Idle` key commits a `.Renew` inside `entry()` and then immediately commits `.Put` (two syncs for one update); `Bucket.read` builds `scope.path(key)` twice when renewing; `Bucket.has_in` runs `live_cell` (LEFT JOIN `_tinystore_kv_spilled` + full blob copy) instead of `has_cell` for non-`Idle` buckets; and `Kv.id_of` has no in-memory name cache so every handle open runs a SQLite read transaction.
- **Fix:** Use `scope.look` in `update` (skipping renewal when writing), pass `path` into `renewal_of`, use `has_cell` for non-`Idle` buckets in `has_in`, and cache `(name -> (id, kind))` in `Kv`.
- **Confidence:** 100%

## 6. Shape

### 6.1 `Kv.transaction` leaks `sqlite.Connection` into `kv`'s public API
- **Where:** `blood/kv/transaction.blood:19-23`
- **What goes wrong:** Every caller must name `sqlite.Connection`, can execute arbitrary SQL against `kv.db` bypassing `kv`'s invariants and revision tracking, and cannot be protected against cross-store `tx` mix-ups (finding 1.1).
- **Fix:** Introduce an opaque `kv.Tx` struct holding the connection and `Kv` identity, and take `mut tx: Tx` in `*_in` functions.
- **Confidence:** 100%

### 6.2 Misleading comment on `RateLimit`'s `allow`
- **Where:** `blood/kv/rate_limit.blood:64-65`
- **What goes wrong:** The comment states `"A refused request changes nothing, so it does not wait for the disk."`, but `RateLimit.allow` always goes through `kv.file.write`, so a refused request still waits behind earlier commits and waits for the fsync of any writes grouped into the same batch.
- **Fix:** Either say plainly that refused requests still queue through the writer (waiting on any writes in the same batch), or check `peek` first if you want refused calls off the writer.
- **Confidence:** 100%

### 6.3 Transaction API gaps and split clock reads
- **Where:** `blood/kv/transaction.blood:66`, `blood/kv/rate_limit.blood:47,53-55`, `blood/kv/once.blood:91-93`
- **What goes wrong:** `Bucket.take_in` lacks `if_version` (unlike `Bucket.take` and `Bucket.delete_in`) and `Bucket.list` has no `list_in` counterpart (neither is listed in `gaps.md`); `RateLimit.allow`, `RateLimit.peek`, and `Once.kept` each read the clock twice per call, allowing the ms expiry check and ns calculation (or `entry` and `age_of`) to observe different timestamps.
- **Fix:** Add `if_version` to `take_in` and a `list_in` helper, and read `store.now_nanos()` / `store.now_millis()` once per call and pass it down.
- **Confidence:** 100%

---

## Overall assessment

Yes, this is code I would happily take over: the module boundaries are crisp, every file stays well under 310 lines with a single clear purpose, the SQL and byte layouts stay faithfully aligned with the Rust core, and representing all mutations as one `Write` enum makes the concurrency model easy to reason about. The first thing I would change is wrapping `sqlite.Connection` in an opaque `kv.Tx` (closing the cross-store corruption bug, checking `in_transaction()` on reads, and fixing `take_in` to be one atomic step), right alongside threading the clock into `renew_cell` so delayed idle renewals cannot resurrect expired keys.
