# Review: the metrics engine of the Blood port

Reviewed all 48 files of `blood/metrics/`, `blood/compress/`, `blood/store/`, and `blood/sqlite/file.blood` against `crates/tinystore/src/metrics/`, `CONTRACTS.md` (MET-01..MET-36), `AGENTS.md`, and `blood/notes/gaps.md`. Findings are ordered worst first within each section, with the highest-severity defects at the top.

---

## 1. Wrong numbers

### 1.1 `aggregate` mixes two different series across a portion boundary — wrong numbers and false `Corrupt` suspension
- **File and line:** `blood/metrics/aggregate.blood:165-177` (specifically line 170: `let current = place.index`)
- **Steps / input:** Ingest 1,001 series of one name (e.g. `cpu` with `host="h0"` .. `host="h1000"`, each with one sample at `t = 1_000_000`), then call `stats.aggregate(Query.of("cpu").from(0), Aggregation.of(.Sum))` (or any group whose series cross the 1,000-series `MOST_SERIES` or 500,000-sample `PORTION` boundary right between two series).
- **What goes wrong:** Portion 1 returns `series[0..1000]` and leaves `count` holding `series[999]` and `place.index = 1000`. On the next iteration of `while place.index < series.len()`, line 170 re-declares `let current = place.index` (`1000`), so when `portion[0]` (`taken.index == 1000`) arrives, `taken.index != current` is false. `series[999]` is never flushed into `groups`, and `series[1000]` is fed into `series[999]`'s `SeriesCount`. When `series[1000]` has any timestamp `<= series[999]`'s last timestamp (the normal case), `SeriesCount.check_order` fails with `Corrupt("samples out of the order of their times")` and `name_damage` permanently suspends the healthy `series[1000]` in `metrics.db`. If `series[1000]` happens to have strictly later timestamps, `Increase`/`Rate`/`Delta` carry `series[999]`'s last value across into `series[1000]`, and `First`/`Last` count two series as one.
- **Fix:** Declare `let current: u64 = 0` once before the `while place.index < series.len()` loop instead of resetting it to `place.index` on every iteration.
- **Confidence:** 100%

### 1.2 `read` returns samples past `query.to` when a series has 64+ groups and the 64th straddles `to`
- **File and line:** `blood/metrics/take_series.blood:33-36` and `blood/metrics/take_series.blood:63-64`
- **Steps / input:** Create one series with 64 packed groups in `[from, to)` where the 64th group has `start_ts < to <= end_ts` (for example, 64 1-block groups of 1-second samples where group 63 spans `[900_000, 1_100_000]`), then call `stats.read(Query.of("g").from(0).to(1_000_000))`.
- **What goes wrong:** `groups_between(..., GROUPS_AT_ONCE)` returns all 64 groups, including the straddling last block `[950_000, 1_050_000]`. Because `groups.len() == GROUPS_AT_ONCE` (64), line 64 returns `.Some(groups[63].row.end + 1)` (`1_100_001`), which is greater than `asked.to` (`1_000_000`). `take_packed` at line 34 unconditionally overwrites `taken.to = stopped_at` (`1_100_001`), and `unpack_taken` (`blood/metrics/read.blood:73`) filters samples against `taken.to`, returning out-of-range samples in `[1_000_000, 1_050_000]` to the caller.
- **Fix:** In `take_blocks`, return `.None` whenever `groups[groups.len() - 1].row.end.saturating_add(1) >= taken.to` (since no later group or head can overlap `[taken.from, taken.to)`).
- **Confidence:** 100%

### 1.3 `Query.after` silently turns non-numeric cursor fields into `0` instead of failing `Invalid`
- **File and line:** `blood/metrics/page.blood:23-26`
- **Steps / input:** Take a valid page cursor `next = "<fp>:from:to:now:series:at"` and replace any numeric field with garbage, e.g. `"<fp>:abc:def:ghi:jkl:mno"`, then pass it to `Query.after(...)` with the same query and `limit`.
- **What goes wrong:** `std.num.parse_i64(parts[i]) ?? 0` catches the parse failure and substitutes `0`, so `numbers.len() == 5` and `parts[0] == query.fingerprint()` both succeed; the read silently executes with `from = 0, to = 0, now = 0, series = 0, at = 0` (or inverted `to < from` if only `to` was mangled) instead of failing `Invalid` (MET-17).
- **Fix:** Parse each of the five cursor fields with `std.num.parse_i64` in a loop and fail `base.Error.new(.Invalid, ...)` on any parse error or when `to < from`.
- **Confidence:** 100%

---

## 2. Ingest, packing and expiring at once

### 2.1 `maintain` enters an infinite loop if a series with more than one group waiting is suspended during `publish`
- **File and line:** `blood/metrics/maintain.blood:64`, `blood/metrics/maintain.blood:75`, `blood/metrics/maintain.blood:104`, and `blood/metrics/sql_series.blood:29-45`
- **Steps / input:** Have a series with > 32 blocks (more than one group) waiting in its head so `packed.has_more == true`, and corrupt an older packed group or clock of that series (so `merge_with_older` in `publish_series` fails `Corrupt`). Call `stats.maintain()`.
- **What goes wrong:** `pack_once` appends `id` to `have_more` at line 75 before `publish` runs. `publish_all` catches `Corrupt` from `merge_with_older`, suspends the series (`failed_at = now`), and increments `total.suspended`. `pack_once` still returns `[id]` in `have_more`, so `while !left.is_empty()` in `pack_all_ready` calls `pack_once([id])` again. Unlike Rust's `CANDIDATE` query (`crates/tinystore/src/metrics/pack.rs:97`), `pack_series` calls `state_of_series` (`sql_series.blood:41`), which does not check `failed_at is null`. It reads the same healthy head again, packs the same `has_more == true` group, hits the same corrupt older group, increments `total.suspended` again, and loops forever without ever returning.
- **Fix:** Return `.None` in `pack_series` when `state.failure.is_some()` (or filter `st.failed_at is null`), and only push `id` to `have_more` for series whose publication actually succeeded.
- **Confidence:** 100%

### 2.2 Concurrent packing (`maintain` racing with `ingest`/`add_in_pieces` or another `maintain`) can permanently suspend a healthy series as `Corrupt`
- **File and line:** `blood/metrics/publish.blood:24-26`, `blood/metrics/publish.blood:40`, and `blood/metrics/write.blood:71-74`
- **Steps / input:**
  1. Ingest samples `[200_000..400_000]` into a series (`sealed_before = None`, complete unit `[200_000..239_000]`).
  2. Thread A calls `maintain()` and packs `[200_000..239_000]` (`from.too_old == 0`, `group.start = 200_000`).
  3. Before Thread A publishes, Thread B calls `ingest()` with a legal unsealed late sample at `190_000` plus 16,384 newer samples, triggering `add_in_pieces` -> `pack_now`, which writes a group `[190_000..239_000]` and sets `sealed_before = 240_000`.
  4. Thread A runs `publish_series`: because `from.too_old == 0`, it skips the version check and calls `merge_with_older` *before* `take_from_head`. `last_group_before(series, 200_000)` returns `[190_000..239_000]`, and line 40 sees `older.end (239_000) >= group.start (200_000)` and fails `Corrupt("two groups of a series overlap")`.
- **What goes wrong:** `publish_all` (`write.blood:73`) treats `.Corrupt` as data damage rather than a concurrent race (`.Conflict`) and permanently suspends the completely healthy series. (The same ordering exists in Rust's `publish.rs:124-129`, and in Blood it is also reachable from two concurrent `maintain()` calls because `Metrics` holds no maintenance mutex.)
- **Fix:** Check `if state.sealed_before is .Some(sealed) && packed.group.start < sealed { fail conflict(...) }` (or run `take_from_head` before `merge_with_older`) so a stale publication always returns `.Conflict`.
- **Confidence:** 100%

### 2.3 Concurrent `ingest` race on `Keeps.claim` / `give_up` can erase a committed `keep` or falsely refuse a valid ingest
- **File and line:** `blood/metrics/ingest.blood:46-54` and `blood/metrics/keeps.blood:14-42`
- **Steps / input:**
  1. Thread A calls `ingest` for `"cpu"` with `keep_for(7d)` and a sample that will fail on the writer (e.g. `TooOld` or wrong `Kind`). `keeps.claim` records `"cpu" -> 7d` and returns `claimed = ["cpu"]`.
  2. Before Thread A's write fails, Thread B calls `ingest` for `"cpu"` with `keep_for(7d)` and valid samples. Because `"cpu"` is already in `Keeps.said`, Thread B's `claim` returns `claimed = []`, and Thread B's write commits `keep = 7d` to `metrics.db`.
  3. Thread A's write fails and its `catch` calls `keeps.give_up(["cpu"])`, deleting `"cpu"` from `Keeps.said`.
  4. Thread C calls `ingest` for `"cpu"` with `keep_for(1h)` while the store is still open and succeeds, changing `"cpu"`'s keep in violation of MET-12.
  (Conversely, if Thread B asked for `keep_for(1h)` while Thread A's invalid `keep_for(7d)` was in flight, Thread B is falsely refused with `Invalid` even though Thread A wrote nothing.)
- **What goes wrong:** `Keeps` mutates shared in-memory state before the write succeeds without serializing name-keep changes or reference-counting claims, allowing failed ingests to either block or undo concurrent successful ingests.
- **Fix:** Either serialize keep-changing ingests around the write (as Rust's `Settling` guard does) or commit the `Keeps` entry only after `metrics.write` succeeds (checking `keeps` inside the writer or under a lock held across keep-changing writes).
- **Confidence:** 100%

### 2.4 `add_in_pieces` fails with `Limit` when a full head receives an overlapping batch > 16,384 samples
- **File and line:** `blood/metrics/add_to_head.blood:41-61`
- **Steps / input:** Ingest 16,384 samples `[0, 1000, ..., 16_383_000]` for one series (head is now full at 16,384, `sealed_before = None`), then ingest 20,000 samples `[0, 1000, ..., 19_999_000]` (within MET-30 and MET-36, replaying the first 16,384 and adding 3,616 new ones).
- **What goes wrong:** `fits` returns `false` (merged length is 20,000 > 16,384). `add_in_pieces` computes `to = from + MOST_IN_HEAD.saturating_sub(16_384) = 0`, skips `add_to_head`, and calls `pack_now(..., before = samples.times[0] = 0)`. Because no sample in the head is `< 0`, `pack_now` packs nothing and returns `false`, and line 54 fails `Limit`, even though the first 16,384 samples are duplicates of the head and the head's whole units before `16_384_000` can be packed. (Rust's `store_in_pieces` shares this edge case.)
- **Fix:** When `count == MOST_IN_HEAD`, merge any prefix of `samples` whose timestamps already exist in the head first, or pack units before the first *new* timestamp not already in the head.
- **Confidence:** 95%

---

## 3. Files that differ from the Rust's

### 3.1 Counter and histogram block summaries write `first` for `min` and `max` instead of actual min/max
- **File and line:** `blood/metrics/summary.blood:34-36` and `blood/metrics/summary.blood:64-78` (compare `crates/tinystore/src/metrics/summary.rs:78-96`)
- **Steps / input:** Ingest a counter series with samples `[10.0, 20.0, 30.0]`, run `maintain()`, and inspect the `groups.directory` entry written by Blood versus Rust.
- **What goes wrong:** In Rust, `summary::exact()` computes `min` and `max` across all samples for valid counters/histograms too and writes `(summary.min, summary.max) = (min, max)` at `summary.rs:94` (so `max = 30.0` is stored in the directory). Blood only updates `summary.min`/`summary.max` when `!kind.counts()`, leaving `min = max = first` (`10.0`) on counters and histograms (and omitting `max` via flag bit 2). Rust can still open and aggregate Blood's file because counter queries never read `min`/`max`, but the stored `groups.directory` bytes differ from Rust's.
- **Fix:** Update `summary.min` and `summary.max` for all valid blocks regardless of `kind` (matching `summary.rs:94`) and fix the comment at `summary.blood:34`.
- **Confidence:** 100%

*(All other on-disk formats — migrations `0001_schema.sql` / `0002_formats.sql`, series identity SHA-256, gap-coded `label_ids`, head chunks and CRC-32, clock v1/v2 and step modes, run times/values/Simple8b/Rice/XOR, block value plain/changes/grid/residuals, zstd frame checksum stripping, and canonical `Exact` encoding — match Rust byte for byte.)*

---

## 4. Damaged bytes (and overflow traps)

### 4.1 Integer overflow traps on negative timestamps near `i64.MIN` (crashes the program on damaged rows or wide queries)
- **File and line:** `blood/metrics/ladder.blood:30` (`at.div_floor(unit) * unit`), `blood/metrics/shape.blood:53` (`at.div_floor(every) * every`), and `blood/metrics/count_series.blood:164` (`at.saturating_sub(end - start)`)
- **Steps / input:**
  1. A damaged head or clock row with `start = std.i64.MIN` (`-9223372036854775808`, which both `read_chunk` in `head.blood:84` and `read_block_times` in `clock.blood:60` accept as valid): running `maintain()` (calls `unit_start`) or `aggregate(..., every(seconds(1)))` (calls `Shape.bucket_of`) computes `(-9223372036854775808).div_floor(1000) * 1000 = -9223372036854776000 < i64.MIN`, trapping with integer overflow and terminating the process.
  2. A valid caller query on a counter/gauge with `from = -5_000_000_000_000_000_000`, `to = 5_000_000_000_000_000_000`, no `every`, `Op.Increase`/`Op.Delta`, and a sample before `from`: `count_series.blood:164` computes `end - start` (`10^19 > i64.MAX`) without `saturating_sub`, trapping with integer overflow (compare Rust `aggregate.rs:500`, which uses `span.1.saturating_sub(span.0)`).
- **What goes wrong:** Blood terminates the process on integer overflow; damaged rows or valid wide ranges crash instead of returning an error or valid result (ERR-04).
- **Fix:** Use `at.div_floor(unit).saturating_mul(unit)` in `ladder.blood:30`, `at.div_floor(every).saturating_mul(every)` in `shape.blood:53`, and `end.saturating_sub(start)` in `count_series.blood:164`.
- **Confidence:** 100%

### 4.2 Missing `heads` row while `series_state.head_count > 0` is silently ignored on reads instead of failing `Corrupt`
- **File and line:** `blood/metrics/sql_series.blood:79-91`, `blood/metrics/take_series.blood:36`, and `blood/metrics/latest.blood:64`
- **Steps / input:** Ingest samples into a series (so `series_state.head_count > 0` and `head_start`/`head_end` overlap the query range), then delete its row from `heads` in `metrics.db` to simulate damage, and call `read`, `aggregate`, or `latest`.
- **What goes wrong:** `samples_waiting` `left join`s `heads` and converts SQL `NULL` to an empty `Vec<u8>` via `select.bytes_at(4)`. Both `take_packed` (`take_series.blood:36`) and `newest_of` (`latest.blood:64`) only check `if !waiting.head.is_empty()`, so they silently pretend the head is empty and return a wrong answer (0 samples, or an older packed block's value in `latest`) instead of failing `Corrupt` and suspending the series (compare Rust `snapshot.rs:312`). Similarly, if a `series_state` row is missing while the `series` row still exists, `take_series` silently returns 0 samples instead of checking whether the series still exists and failing `Corrupt` (compare Rust `walked.rs:312-315`).
- **Fix:** When `waiting.extent.count > 0 && waiting.extent.end >= from && waiting.extent.start < to && waiting.head.is_empty()`, fail `corrupt("a head its state says it has")` in both `take_packed` and `newest_of`.
- **Confidence:** 100%

### 4.3 Minor decoder leniency on damaged blocks compared to Rust
- **File and line:** `blood/metrics/block_times.blood:33-49` and `blood/metrics/block_changes.blood:60-82`
- **Steps / input:**
  1. A damaged clock block with `count = 1`, `start == end`, and non-empty `steps = [0, 0]` (`PLAIN`, `unit = 0`): `BlockTimes.list` calls `unpack_steps([0, 0], 0)` which reads 0 steps and succeeds, whereas Rust `clock.rs:64-68` and `clock.rs:117` refuse both non-empty steps on a 1-sample block and `unit == 0`.
  2. A damaged block body with `way = CHANGES_ONLY (1)`, `kind = 0`, and zero change entries (`[1, 0, <valid crc>]`): `unpack_changes` accepts it and fills `count` copies of `first`, whereas Rust `values.rs:163-166` refuses a `CHANGES` body with no changes.
- **What goes wrong:** Malformed rows that Rust rejects as `Corrupt` are silently accepted as valid. Neither crashes.
- **Fix:** Reject `block.count == 1 && !block.steps.is_empty()` and `unit == 0` in `block_times.blood`, and reject `reader.left() == 0` before the first change in `unpack_changes`.
- **Confidence:** 100%

### 4.4 Minor query validation gaps (empty `name`, long filter values, empty `Query.any_name()` error text)
- **File and line:** `blood/metrics/query.blood:77-106` and `blood/metrics/aggregate.blood:110-115`
- **Steps / input:** Call `Query.of("").read()`, `Query.of("cpu").filter("host", .OneOf([long_5000_byte_str]))`, `Query.any_name().read()`, or `Aggregation.of(.Sum).by(list_of_129_labels)`.
- **What goes wrong:** `Query.of("")` is accepted (name is not checked for empty/length); `OneOf`/`NoneOf` values are not bounded by `MOST_LABEL_VALUE` (4096 bytes); `by`/`without` lists are not bounded by `MOST_LABELS` (128); and `Query.any_name()` with no filters produces `"leaving some out is not enough"` instead of distinguishing no conditions from `Not`-only (MET-25).
- **Fix:** Validate `name` (`1..=MOST_LABEL_VALUE`), `OneOf`/`NoneOf` value lengths (`<= MOST_LABEL_VALUE`), `by`/`without` lengths (`<= MOST_LABELS`), and check `conditions.is_empty()` separately from `NoneOf`-only.
- **Confidence:** 100%

---

## 5. Speed on the hot path

### 5.1 One SQLite statement per external block payload on reads and decoded aggregates
- **File and line:** `blood/metrics/take_series.blood:57` and `blood/metrics/stored_group.blood:9-13`
- **Steps / input:** A 6-hour read (e.g. 72 blocks for 1-second samples) or a multi-series read/aggregate that decodes external blocks.
- **What goes wrong:** Every external block runs its own `select body from payloads where id = ?1` in `take_blocks`. In Rust (`snapshot.rs:14-16`, `snapshot.rs:375-410`), switching from one statement per payload to batching up to 1,024 payload ids in `id` order (`where id in (select value from json_each(?1)) order by id`) saved roughly a quarter of a chart's read time.
- **Fix:** Collect the external blocks needing bodies across the portion and fetch their payloads at the end of `take_some` in batches of up to 1,024 sorted by `payload` id.
- **Confidence:** 100%

### 5.2 Grouped aggregates open one read transaction and discard the clock cache for every group
- **File and line:** `blood/metrics/aggregate.blood:88-96`, `blood/metrics/aggregate.blood:165-177`, and `blood/metrics/walk.blood:71`
- **Steps / input:** `stats.aggregate(Query.of("cpu").since(hour), Aggregation.of(.Sum).by(["host"]))` over 5,000 hosts (5,000 groups of 1 series each) that were scraped together and share the same clocks.
- **What goes wrong:** `count_groups` calls `count_group` per group, and each `count_group` calls `take_portion` with its own `metrics.file.read` transaction and a fresh empty `Copying.clocks` map. That executes 5,000 SQLite `begin`/`rollback` round-trips and re-reads and re-unpacks the exact same shared clock rows 5,000 times instead of once.
- **Fix:** Walk the grouped `series` slice across groups inside `take_portion` (switching `GroupBucket` maps when `keys[taken.index]` changes), so one snapshot and one `clocks` cache serve up to `MOST_SERIES` groups at once.
- **Confidence:** 100%

### 5.3 `ZstdPool` mutex locked and unlocked once per series instead of once per portion
- **File and line:** `blood/metrics/read.blood:27-30` (`unpack_taken` at line 63) and `blood/metrics/aggregate.blood:171-183` (`count_taken` at line 181)
- **Steps / input:** Any `read` or `aggregate` over 1,000 series.
- **What goes wrong:** `for taken in portion` calls `unpack_taken` / `count_taken`, each taking and returning a `Zstd` from `metrics.zstds` (acquiring the pool mutex twice per series — up to 2,000 lock/unlock operations per portion, plus an extra `Samples.new()` allocation in `SeriesCount.add` at `count_series.blood:48` even when every block uses its summary).
- **Fix:** Take one `Zstd` (and one reusable `Samples` scratch buffer) outside the `for taken in portion` loop and pass `mut zstd` into `unpack_taken` / `count.add`.
- **Confidence:** 100%

### 5.4 Steady-state `ingest` runs two unnecessary SELECTs on the writer per call, and `register` re-reads a 4-table join it just wrote
- **File and line:** `blood/metrics/store_batches.blood:33`, `blood/metrics/store_batches.blood:36`, and `blood/metrics/store_batches.blood:116`
- **Steps / input:** Ingest 100 samples into existing series (or register new series on first scrape).
- **What goes wrong:** Every `ingest` runs `find_name` for each name and `count_of_series` (`select series_count from store_state where id = 1`) on the writer even when all series already exist and zero series are registered. When registering a new series, `register` runs `state_of_series` (a 4-table join across `series`, `names`, `series_state`, `heads`) just to read back the initial fields it already holds in memory.
- **Fix:** Load `count_of_series` lazily on the first `register` call (as Rust's `Registering` does), construct the initial `SeriesState` directly in `register` without querying back, and cache known `NameRow`s alongside `Keeps`.
- **Confidence:** 100%

### 5.5 Unnecessary copies on `read`, `Head.with`, and `find_clock`
- **File and line:** `blood/metrics/read.blood:67-97`, `blood/metrics/head.blood:138`, and `blood/metrics/sql_blocks.blood:121`
- **Steps / input:** A 6-hour read whose first or last block is cut by `[from, to)`, a steady-state append to a head, or a shared clock hit during packing.
- **What goes wrong:**
  1. `unpack_taken` appends every block into `all` (without reserving capacity), copies the entire slice into a new `Samples` via `all.part(from, to)` whenever either end block is cut, and `Answered.add` copies every sample a third time into `Vec<Sample>`.
  2. `Head.with` calls `merge(open, more)` allocating two new vectors even on the common pure-append case (`open.len() == 0 || more.times[0] > open.times[open.len() - 1]`).
  3. `find_clock` (`sql_blocks.blood:121`) allocates a copy of up to 64 KiB via `clock.to_vec()` solely to compare bytes with `select.bytes_at(1)`.
- **Fix:** In `read.blood`, filter directly from `all[from..to]` into `Answered` without `all.part`; append in place in `Head.with` when `more` is strictly after `open`; and compare `select.bytes_at(1).view_of() != clock` in `find_clock`.
- **Confidence:** 100%

---

## 6. Shape

### 6.1 Raw SQL savepoints live in `write.blood` instead of `sqlite` or `sql_*.blood`
- **File and line:** `blood/metrics/write.blood:50-57`
- **Steps / input:** Inspect `alone` in `write.blood`.
- **What goes wrong:** `alone` calls `c.statement("savepoint one_series")`, `"rollback to one_series"`, and `"release one_series"` directly inside `write.blood`, breaking the rule in `blood-port/SKILL.md` that SQL lives only in `sqlite` and the engine's SQL statement file(s).
- **Fix:** Move savepoint isolation onto `sqlite.Connection` (e.g. `Connection.savepoint`) alongside `begin`/`commit`/`roll_back` so every engine shares it and `write.blood` has no SQL.
- **Confidence:** 100%

### 6.2 Overloaded naming (`groups` for time buckets, `count` for all aggregations) and minor stale code/comments
- **File and line:** `blood/metrics/aggregate.blood:166`, `blood/metrics/count_series.blood:11,146`, `blood/metrics/store_batches.blood:135`, `blood/metrics/summary.blood:34`, and `blood/metrics/exact.blood:55`
- **Steps / input:** Read `aggregate.blood`, `count_series.blood`, `store_batches.blood`, `summary.blood`, and `exact.blood` as a newcomer.
- **What goes wrong:**
  1. Inside `count_group` (`aggregate.blood:166`), the `Map<i64, GroupBucket>` of time buckets is named `groups` even though `Group` in `directory.blood`/`sql_blocks.blood` means a 32-block storage row and `count_groups` means series groups.
  2. `count` / `SeriesCount` / `count_group` / `count_taken` / `OpenBucket.count` are used for all aggregations (`Sum`, `Avg`, `Min`, `Max`, `Rate`, `Delta`), colliding with `Op.Count`, `count_before`, and `count_of_buckets` (`count_series.blood:146`).
  3. `write_counts` (`store_batches.blood:135`) takes an unused parameter `batches: [Batch]`.
  4. `exact.blood:55` says `// 2^43 * 320 is far below 2^63`, overlooking that `Exact.add_all` is also called on heads of up to 16,384 samples (still safe since `2^43 * 16,384 = 2^57 < 2^63`, but the comment is wrong about the upper bound).
- **Fix:** Rename the bucket map in `count_group` to `buckets`, use `fold`/`accumulate` (or `SeriesBuckets`) instead of `count` for general aggregation, drop the unused `batches` parameter from `write_counts`, and update the bound comment in `exact.blood:55` to reflect `MOST_IN_HEAD`.
- **Confidence:** 95%

---

## Overall assessment

Yes — this is code I would happily take over. The codec, exact arithmetic, bit/varint readers, schema compatibility, and write-as-value architecture are remarkably clean, short, and readable: every file is under 250 lines, the comments are clear and idiomatic, and the binary format matches Rust almost everywhere. Before taking it further, I would first fix the four correctness and liveness bugs (`aggregate.blood:170`'s portion-boundary `current` reset, `take_series.blood:64`'s `taken.to` overwrite, `maintain.blood`'s infinite loop on suspended `has_more` series, and `publish.blood`'s `merge_with_older`-before-`take_from_head` false suspension), add the missing-head corrupt check and overflow-safe `div_floor`/`end - start` arithmetic, and then eliminate the two big read-path bottlenecks (per-block payload queries and per-group read transactions/clock cache resets).
