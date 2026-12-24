# Review: `Rush` (`group.blood`) and `keep_short` (`checkpoint.blood`)

Checked `blood/sqlite/group.blood`, `file.blood`, `commit.blood`, `checkpoint.blood` (plus `connection.blood`, `shim.c`, and `blood/notes/gaps.md`) against `crates/tinystore/src/sqlite/group.rs` and `checkpoint.rs`.

## Findings (worst first)

### 1. `checkpoint.blood:36-38` (with `file.blood:147`, `connection.blood:98`, `shim.c:48-54`) — No-commit calls return `0` frames and erase the `restart_wal` backoff
- **Steps:**
  1. A long read holds the WAL past `NOW` (`32_000` frames). Commit A ends at `33_000` frames; `restart_wal(PATIENCE_MS)` times out and `empty_wal` stores `not_before = 34_000`.
  2. Before the WAL reaches `34_000`, any call that leaves `c.is_clean() == true` without committing runs through `File.put_back` -> `checkpoints.after_commit` -> `writer.take_wal_frames()` -> `ts_take_wal_frames`: a read-only `file.transaction`, a `file.transaction` that returns `Err`, a failed `commit_batch`, or a lone failed `file.write` (`alone && answers[0].is_err()` in `commit.blood`).
  3. Because SQLite did not invoke `wal_hook`, `ts_take_wal_frames` returns `0`.
  4. `keep_short` enters `if frames < NOW` and executes `checkpoints.not_before.store(0, .Relaxed)`.
  5. The next commit (at `33_001` frames) calls `empty_wal` and blocks the writer for up to `100 ms` again instead of waiting until `34_000`.
- **What goes wrong:** Instead of backing off exponentially while a long read persists, any failed/read-only transaction or lone failed write resets `not_before` to `0` and stalls the next commit for up to `100 ms`. Rust's `Checkpoints::committed` avoids this because `take_wal_end()` returns `Option<u32>` and exits early on `None`.
- **Fix:** Return `Option<u32>` from `take_wal_frames` (distinguishing "no commit ran" from a frame count) and return early in `after_commit` on `.None` without touching `not_before`.
- **Certainty:** 99%

### 2. `group.blood:112-118` — `Line.next` wakes the leader on every arriving write instead of once when `expected` arrive
- **Steps:**
  1. 64 callers write in waves, so `Line.committed` sets `expected = 64` and `until = now + 2 ms`.
  2. Caller 1 leads with `have = 1`, calls `Line.next(1)`, finds `line.waiting` empty, and sleeps in `line.waiting.recv_timeout(left)`.
  3. Caller 2 sends into `line.waiting`, which wakes the leader immediately. The leader pops 1 write, loops to `Line.next(2)`, calls `try_recv()` (empty), calls `std.perf.now_ns()`, and sleeps in `recv_timeout(left)` again.
  4. This repeats up to `63` times per batch.
- **What goes wrong:** Extra wake-ups and `now_ns()` calls on every arriving write in a batch. Rust (`Group::enqueue` / `Group::gather`) only calls `grew.notify_all()` when `queue.waiting.len() >= wanted` (or wakes on timeout), so the leader wakes at most once per gather. Correctness is unaffected (no lost/doubled answer, no hang).
- **Fix:** Sleep on a notification that `Line.wait` signals only once `line.waiting.len() + have >= expected` (or until `until`), then drain available writes with `try_recv()`.
- **Certainty:** 98%

### 3. `file.blood:119-122` — `line.committed` runs before `put_back`, `pass_lead`, and `answer_all`
- **Steps:**
  1. `commit_batch` finishes in `400 µs` (`took_ns / WAIT_SHARE = 100 µs`).
  2. `File.lead` calls `file.line.committed(writes.len(), std.perf.now_ns() - began)`, setting `until = T0 + 100 µs`.
  3. `File.lead` then calls `file.put_back(move c)` (which runs `checkpoints.after_commit`, and on a broken connection closes and reopens SQLite), and only after that calls `file.line.pass_lead()` and `answer_all`.
- **What goes wrong:** Time spent in `put_back` is excluded from `took_ns` and consumed from the `until` window before the next leader starts or the answered callers are woken, so a passive checkpoint or writer reopen can shorten or exhaust the rush window. In Rust (`Group::lead` / `Group::hand_off`), `held` covers `commit_part` (including `checkpoints.committed`) and `last_ended` is stamped in `hand_off` right before promoting the next leader and answering callers. (One upside of Blood's order: after a `100 ms` `restart_wal` in `put_back`, Blood does not wait an extra `2 ms` on the next commit.)
- **Fix:** Stamp `file.line.committed(writes.len(), std.perf.now_ns() - began)` after `file.put_back(move c)`, immediately before `file.line.pass_lead()`.
- **Certainty:** 95%

### 4. `group.blood:43-47, 105-118` — `Rush` stores `expected` and `until` as two separate `Atomic<u64>`s that do not form a snapshot
- **Steps:**
  1. `Line.committed` stores `expected` (`.Release`) and then `until` (`.Release`).
  2. `Line.next` loads `expected` (`.Acquire`) and then `until` (`.Acquire`).
  3. **Today in `File`, there is no live race**: `file.writer` holds the single `Connection` across both `line.batch()` and `line.committed()` in `File.lead`, so no two threads call `committed` and `next` concurrently.
  4. If `Line.committed` and `Line.next` were ever called concurrently without `file.writer` held while transitioning from `(expected = 64, until = expired)` to `(expected = 1, until = now + 2 ms)`, the reader could pair the old `expected = 64` with the new `until = now + 2 ms`.
- **What goes wrong:** Latent mismatch where a lone caller would wait up to `2 ms` for 63 callers that do not exist; the current `.Release`/`.Acquire` ordering on two separate atomics in the same order suggests lock-free synchronization that it does not provide.
- **Fix:** Document that `file.writer` serializes `Rush` and drop the misleading `.Release`/`.Acquire` pairing (or protect both fields with a `Mutex` if `Line` is to stand alone).
- **Certainty:** 90%

### 5. `checkpoint.blood:73-74` (and `connection.blood:98`) — `frames + more` is unchecked `u32` addition
- **Steps:**
  1. `empty_wal` runs with `frames > (u32::MAX + NOW) / 2` (around `2.147` billion frames, ~8 TiB at `4 KiB` pages — or if C `int` `ts_take_wal_frames` ever wrapped negative and `.to_u32()` turned it into `>= 2^31`).
  2. `let more = std.num.max(frames - NOW, SOON)` is followed by `frames + more`.
- **What goes wrong:** `u32` overflow traps instead of saturating. Rust's `restart_again_at` uses `end.saturating_add(end.saturating_sub(HARD).max(SOFT))`.
- **Fix:** Use `std.u32.saturating_add(frames, more)` (and `std.u32.saturating_sub(frames, NOW)` for parity with Rust).
- **Certainty:** 85%

## Checked and clean / minor diffs from Rust

- **Lone caller never waits:** After a lone commit (`answered = 1`, `line.len() = 0`), `expected = 1`, so the next lone caller sees `have (1) >= expected (1)` and returns `.None` immediately.
- **No infinite wait in `Line.next`:** `left` is `saturating_sub(until, now_ns())` and `until` is at most `now_ns() + MOST_WAIT_NS` (`2 ms`), returning `.None` when `left == 0`.
- **Cancellation during `Line.next`'s wait:** A queued caller cancelled while in `news.recv()` closes `news`, runs `line.leave` (which passes the lead on if `.Lead` arrived), and returns `OutcomeUnknown` once; the leader commits its write, ignores `tell` returning `false`, and releases the `Sink` with no lost or doubled answer for anyone else. A leader cancelled during `recv_timeout` gets `.None` from `.ok()`, still commits its `batch`, calls `pass_lead`, and answers all.
- **Shared numbers in `checkpoint.blood`:** `not_before` is only read and written in `after_commit` while holding `file.writer`, so `.Relaxed` is synchronized; `due` uses `.Release`/`.Acquire`/`.AcqRel` properly.
- **Unbounded WAL growth:** None found beyond what Rust permits (a reader that never ends forces exponential backoff in `empty_wal` with `passive` checkpoints in between).
- **Small differences from Rust (non-blocking):**
  - `file.blood:119` uses plain `std.perf.now_ns() - began`, whereas `group.blood:115` uses `std.u64.saturating_sub`.
  - `checkpoint.blood` has no `later_bound` / `Config.checkpoint_at` (always asks for a side checkpoint at `SOON = 1000`).
  - `group.blood:125` checks `total < MOST_BYTES` before calling `line.next`, so a write that pushes `total` past `MOST_BYTES` is still included in the current batch (Rust checks `bytes.saturating_add(next.bytes) > self.limits.bytes` before popping).

## Comments (for a newcomer)

Overall the comments are clear, short, and explain *why* (`Rush`'s 64-into-32 explanation, `keep_short`'s passive-checkpoint explanation). Four spots can mislead or leave a reader guessing:
- `checkpoint.blood:37` (`// The WAL started over, so no read is in the way any more.`) is false today because of finding 1 (`frames == 0` also means no commit ran).
- `group.blood:43-47` (`Rush`) does not say that `file.writer` serializes `committed` and `next`, making the `.Release`/`.Acquire` atomics look self-synchronizing.
- `group.blood:49-51` (`WAIT_SHARE = 4`, `MOST_WAIT_NS = 2_000_000`) does not state inline that `WAIT_SHARE = 4` means one quarter (`took_ns / 4`) or that `MOST_WAIT_NS` is `2 ms`.
- `checkpoint.blood:69-70` (`has grown a lot more`) accurately describes the intent, though naming the doubling (`max(frames - NOW, SOON)`) would save reading line 73 to confirm.
