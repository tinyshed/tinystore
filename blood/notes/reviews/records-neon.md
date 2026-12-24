# Review: records engine (Blood port)

Ordered worst first. Every item where the port copied a bug that is also present in the released Rust library under `crates/tinystore/src/records/` calls that out plainly with the Rust file and line.

---

## 1. Damaged segment row with `WHOLE_FIELDS` and non-empty `keys` crashes the program (`bounds_check` trap)

- **Where:** `blood/records/rows/shared.blood:176-181` (`read_shared`), `blood/records/rows/block_read.blood:63-64, 145-156` (`Block.events`, `Block.fill_values`).
- **Also in Rust:** `crates/tinystore/src/records/segment.rs:219-231` (`Schema::parse`) also fails to reject a shape that sets `WHOLE_FIELDS` and has non-empty `keys`. In Rust, `Columns::event` (`crates/tinystore/src/records/block.rs:503-513`) avoids panicking because `if shape.has(WHOLE_FIELDS)` skips reading `self.values[column]`, but `Columns::read` (`block.rs:422-429`) still decodes that column for the shape while `event` does not advance its iterator, shifting column values onto later events in the block.
- **Input / steps:** A valid-checksum segment row whose shape `0` has `presence = 0x20` (`WHOLE_FIELDS`) and `keys = ["a"]` (so `shared.columns = 1`), paired with a valid-checksum block holding 1 event of shape `0` whose `WHOLE` column is `"{}"` and whose field column `0` holds `"42"`. Read the block via `open_block` and `Block.events`.
- **What goes wrong:** `read_shared` accepts the shape and assigns column `0` to it. `Block.events` first calls `fill_whole_fields` (line 63), which overwrites `events[0].event.fields` with `Fields.read("{}")` (length `0`), and then calls `fill_values` for column `0` (line 64). `having_column(0)` still matches shape `0`, `place_in[0]` is `0`, and line 153 executes `events[0].event.fields.all[0].json = ...` — trapping out of bounds and ending the program instead of returning `Corrupt` (ERR-04).
- **Fix:** Reject any shape with `presence & WHOLE_FIELDS != 0 && !keys.is_empty()` in `read_shared` (and in Rust's `Schema::parse`).
- **Certainty:** 100%

## 2. Merging segments whose events were all deleted crashes the program (`bounds_check` trap)

- **Where:** `blood/records/segments/make.blood:61-62, 83-99` (`make_segment`, `holes_of_blocks`), reached from `blood/records/segments/merge.blood:116-135` (`add_segment`, `merge_members`).
- **Input / steps:** Open a `records.db` written by Rust where a stream has four non-overlapping small segments of the same size class whose events were all deleted (`blocks` has no rows for them and `erased == held > 0`, e.g., `held = 4`), then merge that stream (e.g., via `Records.maintain` after packing another segment of that stream).
- **What goes wrong:** `add_segment` pushes `0..held` into `contents.holes` for each member while `contents.events` remains empty. `make_segment` calls `cut_into_rows([])` (returning `ends = []`) and passes that into `holes_of_blocks([], contents.holes)`. `blocks` is allocated with length `0`, and on the first hole line 96 executes `blocks[0].push(...)` — trapping out of bounds and crashing the program. (Rust avoids this in `crates/tinystore/src/records/pack.rs:368-370` with `if events.is_empty() { return Ok(made); }`.)
- **Fix:** Return `made` early from `make_segment` when `events.is_empty()` before calling `cut_into_rows` and `holes_of_blocks`.
- **Certainty:** 100%

## 3. Signed overflow crashes `push_stamp` on damaged bytes — copied from Rust

- **Where:** `blood/records/columns/stamp.blood:180-191` (`push_stamp`).
- **Also in Rust:** `crates/tinystore/src/records/stamp.rs:421-425` (`spell`). In Rust this is even easier to trigger because `seconds * pow10(digits)` runs *before* any year check, so any `digits >= 1` with `wall` near `i64::MIN` overflows (panicking in debug or `-C overflow-checks=yes` builds, and wrapping to a bogus fraction in release builds).
- **Input / steps:** A valid-checksum block with a `STAMPED` column where an event has `at = 0`, a stamp layout has a 9-digit fraction (`digits = 9`, `unit = 1_000_000_000`), and `behind = 9_223_372_036_854_775_807` (`i64::MAX`; any value giving `time` in `[-9_223_372_036_854_775_808, -9_223_372_036_000_000_001]` triggers it).
- **What goes wrong:** `time_behind(0, i64::MAX, 9)` returns `time = -9_223_372_036_854_775_807`. `seconds = time.div_floor(1_000_000_000) = -9_223_372_037`, whose calendar year is `1677` — passing `0 <= spelled.year <= 9999` on line 186. Line 191 then computes `seconds * unit = -9_223_372_037_000_000_000 < i64::MIN`, causing a signed `i64` multiplication overflow trap that kills the program (ERR-04).
- **Fix:** Compute the sub-second fraction with `time.rem_floor(unit)` (and `wall.rem_euclid(pow10(digits))` in Rust) instead of `time - seconds * unit`.
- **Certainty:** 100%

## 4. `count` returns a wrong answer instead of `Corrupt` over a row a read already met damaged (and its test was weakened)

- **Where:** `blood/records/reads/count.blood:184-199` (`split_rows`), `blood/records/reads/window.blood:148-156` (`Window.events_of`), `blood/records/tests/count_tests.blood:177-186`.
- **Input / steps:** Pack 3 blocks of 1024 events into segment 1 of `api`, overwrite block 2's body with zeros (`update blocks set body = zeroblob(length(body)) where id = 2`), call `api.page(Query {})` (fails `Corrupt`), then call `api.count(Query {})` over the full range.
- **What goes wrong:** Read paths never record damaged head rows or segments in `records.broken`, and `split_rows` never checks `records.broken` before taking `whole += row.events` on line 192. `api.count(Query {})` therefore trusts block 2's metadata count and returns `Ok(3072)` instead of failing `Corrupt`, violating REC-06 and REC-24 ("where ... no read met it damaged"). The ported test `a count over a row a read met damaged fails as the list does` (`count_tests.blood:183`) masks this by querying `from: start + 1500 * SECONDS` (which cuts block 2, bypassing the `whole` fast path), unlike Rust's `crates/tinystore/src/records/rows_tests.rs:204` which calls `api.list().count()`.
- **Fix:** Record corrupt head rows and segments in `records.broken` when reads encounter them, force rows in `records.broken` into `to_read` inside `split_rows`, and restore `count_tests.blood:183` to test `Query {}`.
- **Certainty:** 100%

## 5. Pre-1970 timestamps are accepted on `append`, then poison reads and packing as `Corrupt` — copied from Rust

- **Where:** `blood/records/events/check.blood:20-22, 65` (`AcceptedTimes.of`, `checked_event`) vs `blood/records/rows/head.blood:59` (`read_event`) and `blood/records/rows/block_read.blood:29` (`open_block`).
- **Also in Rust:** `crates/tinystore/src/records/events.rs:614-616, 800-805` (`window`, `check`) vs `crates/tinystore/src/records/head.rs:193-195` (`read_event`) and `crates/tinystore/src/records/block.rs:515` (`Columns::event`).
- **Input / steps:** Open a stream whose `keep` reaches before 1970 (e.g., `keep = 100 years` in 2026, or default 14d with a test clock near 0) and append an event with `at = -1_000_000_000` (in Rust: `UNIX_EPOCH - Duration::from_secs(1)`). Then call `page`, `count`, or `maintain`.
- **What goes wrong:** `oldest = now.saturating_sub(keep)` is negative, so `at >= oldest` passes and `append` commits the head row successfully. Every later read or pack calls `read_head`, which rejects `at < 0` with `Corrupt: "an event's time before 1970"`, permanently poisoning the head row.
- **Fix:** Clamp `AcceptedTimes.oldest` to `std.num.max(0, now.saturating_sub(keep))` (or reject `at < 0` in `checked_event` and Rust's `check`) so pre-1970 timestamps are refused at append time.
- **Certainty:** 100%

## 6. Expired segments whose events were all deleted are never removed and their `event_ids` stay forever — copied from Rust

- **Where:** `blood/records/tables/expiry.blood:14-22` (`count_expired`), `blood/records/segments/expire.blood:17-36` (`Records.expire`, `find_expired`).
- **Also in Rust:** `crates/tinystore/src/records/maintain.rs:38-41, 138` (`COUNT_EXPIRED`, `Records::expire`).
- **Input / steps:** A stream with `keep = 1d` has a packed segment whose events (carrying `id`s) were all deleted (`erased == count`, leaving no blocks, as Rust's `delete()` does). Advance the clock past `last_at + 1d`, call `maintain()`, and re-append one of those `id`s.
- **What goes wrong:** `count_expired` sums `count - erased`, which equals `0`. `find_expired` (line 32; Rust `maintain.rs:138`) skips the stream when `events == 0`, so `delete_expired` and `forget_ids` never run. The expired segment row and its places remain in `segments`, and its `event_ids` are never released — violating REC-11 (re-appending those ids after `keep` is still silently dropped). For the same reason, `forget_old_notes` (`delete from expired where at < ...`) never runs once no stream has non-zero live events expiring.
- **Fix:** Gate expiry on whether any head row or holder segment has `last_at < cutoff` (while still returning the live count `count - erased`), and run `forget_old_notes` whenever old notes exist in `expired`.
- **Certainty:** 100%

## 7. Last page returns `next: Some(...)` followed by an empty page when matches equal `limit` and non-matching rows follow — copied from Rust

- **Where:** `blood/records/reads/page.blood:63, 96-98` (`fill_page`, `cut_page`).
- **Also in Rust:** `crates/tinystore/src/records/read.rs:823-825, 1165-1170, 1176` (`Records::page`, `cut`, `whole`).
- **Input / steps:** Append 4 events with `user = 1` in 4 separate head rows (at `t = 1..4`) and 1 event with `user = 2` in a 5th row (at `t = 5`). Call `page(Query { conditions: [Condition.equals("user", "1")], limit: .Some(4) })`.
- **What goes wrong:** Window 1 reads the first 4 rows (`events == 4 >= limit`), stops at `edge = 5`, and yields `found.len() == 4` with `rest = Some(5..MAX)`. `fill_page` sees `found.len() >= limit` (line 63; Rust `read.rs:824`) and returns `cut_page`, which keeps `next = Some("5~...")` because `found.len() <= limit`. The caller then fetches a second page that returns `events: [], next: None`, violating REC-05 ("unless it is the last, which has no `next`").
- **Fix:** Continue reading windows until `found.len() > limit` or `rest` is `None` so `next` is only returned when another matching event actually follows.
- **Certainty:** 95%

## 8. Damaged `WHOLE` fields column fails with `Invalid` instead of `Corrupt`

- **Where:** `blood/records/rows/block_read.blood:192-199` (`Block.whole_fields`), calling `blood/records/events/fields.blood:20-23` (`Fields.read`).
- **Input / steps:** A valid-checksum block with a `WHOLE_FIELDS` shape whose `WHOLE` text column contains valid UTF-8 that is not a JSON object (e.g., `"[1]"` or `"not json"`).
- **What goes wrong:** `Block.whole_fields` propagates `Fields.read(objects[i])?` directly, returning `base.Kind.Invalid` instead of `base.Kind.Corrupt` (violating ERR-03 and ERR-04; Rust maps this to `Error::corrupt` in `crates/tinystore/src/records/block.rs:505, 853`).
- **Fix:** Catch `Fields.read` errors in `Block.whole_fields` and return `corrupt("a block's whole fields")`.
- **Certainty:** 100%

## 9. Damaged SQLite integer columns (`count`, `weight`, `size`, `erased`) trap with overflow

- **Where:** `blood/records/tables/heads.blood:88-89` (`select_rows_to_pack`), `blood/records/tables/picks.blood:96-97` (`step_to_row`) feeding `blood/records/reads/window.blood:84-85` (`pick_rows`) and `blood/records/reads/count.blood:192, 195` (`split_rows`), and `blood/records/segments/expire.blood:34` (`find_expired`).
- **Also in Rust (partial):** Rust clamps negative values with `.max(0)` in `read.rs:1049`, `pack.rs:218`, and `merge.rs:117`, but unchecked additions in `crates/tinystore/src/records/read.rs:845, 929` and `crates/tinystore/src/records/pack.rs:219` can still overflow on 3+ damaged rows of `i64::MAX` in overflow-checked builds.
- **Input / steps:** A damaged `records.db` where two rows in `heads` or `blocks` have `count = -1` (or `size = -1`, or `weight = i64::MAX`), or two streams have `segments` with `erased > count`.
- **What goes wrong:** `.to_u64()` converts negative `i64` values (like `-1`) to `u64::MAX`, and unchecked `+=` overflows and traps, crashing the process instead of returning `Corrupt`. In `select_rows_to_pack`, negative `count`/`weight` also bypasses segment bounds.
- **Fix:** Reject negative `count`/`weight`/`size`/`held` as `Corrupt` (or clamp to `>= 0`) and use `saturating_add` when summing row counters.
- **Certainty:** 100%

## 10. Unmerged small segments after a crash or error between `pack` and `merge` never merge until another pack — copied from Rust

- **Where:** `blood/records/maintain.blood:25-27` (`run_pass`), `blood/records/segments/pack.blood:41-50` (`Records.pack`).
- **Also in Rust:** `crates/tinystore/src/records/maintain.rs:110-111` (`expire_pack_and_merge`).
- **Input / steps:** Stream `api` has 3 small segments. `maintain` packs a 4th small segment and commits `.Publish`, then either the process crashes before `merge_stream` runs, or (in Blood) packing another head fails and aborts `run_pass` via `?`. Restart and call `maintain()` with no further appends to `api`.
- **What goes wrong:** `run_pass` only merges `packed.streams` (streams that packed a segment in that pass). The 4 small segments stay unmerged indefinitely until a new event is appended and packed in `api`. Additionally, unlike Rust (`crates/tinystore/src/records/pack.rs:154-156`), Blood's `Records.pack` aborts on the first failing head instead of recording the error and continuing to pack and merge the other streams.
- **Fix:** Find streams with mergeable small segments from `segments` (or iterate all streams) during `maintain`, and isolate per-head errors in `Records.pack` so other streams still pack and merge.
- **Certainty:** 95%

## 11. Race between `pack_head`'s `forget_newest` and concurrent `append`, plus duplicate-id appends poisoning `records.newest`

- **Where:** `blood/records/append.blood:31-38` (`append`), `blood/records/segments/pack.blood:91-92` (`pack_head`).
- **Also in Rust (the race):** `crates/tinystore/src/records/pack.rs:197-200` (`pack_one`) vs `crates/tinystore/src/records/events.rs:490-523` (`when_committed`, `written`).
- **Input / steps:**
  1. *Duplicate ID (Blood only):* Append and pack an event with `id = "dup"` at `t = now` (head empty, `newest = None`), re-append `id = "dup"` at `t = now` (`written == 0`), then append a new event at `t = now - 30s`.
  2. *Race (Blood and Rust):* Thread A's `pack_head` commits `.Publish` with `emptied = true` and releases the SQLite writer; before Thread A executes `forget_newest`, Thread B commits an on-time event at `t = now` and sets `newest[stream] = now`; Thread A then executes `forget_newest`.
- **What goes wrong:** In (1), `append.blood:38` updates `records.newest` to the skipped duplicate's time even though nothing was written, routing subsequent older-by-30s events into the late head. In (2), `forget_newest` clears `newest[stream]` while Thread B's event is waiting in the on-time head, so a subsequent event hours behind Thread B is placed in the on-time head and stretches the next on-time segment over hours. (In Blood, `saw_event_at` also runs outside the commit, allowing the reverse race where a stale `newest` is written after `pack_head` emptied the head.)
- **Fix:** Update `records.newest` (using only actually written on-time events, and forgetting on `emptied`) inside the commit/after-commit hook while the writer lock is still held.
- **Certainty:** 95%

## 12. Smaller correctness and decoder edge cases

- **Negative `Query.since` and `Query.to == i64::MIN`** (`blood/records/reads/query.blood:97-105`): `std.time.Duration.ns` is signed `i64`; a negative `since` silently shifts `range.first` into the future instead of failing `Invalid`, and `to = .Some(std.i64.MIN)` with `from = .None` produces `Range { first: i64::MIN, last: i64::MIN }` via `saturating_sub(1)`, matching `i64::MIN` despite `to` being exclusive. **Fix:** Refuse `span.ns < 0` as `Invalid` and return an empty range when `to == std.i64.MIN`. **Certainty:** 100%.
- **`open_block` skips validating the `HOLES` column** (`blood/records/rows/block_read.blood:25-33`): Unlike Rust (`crates/tinystore/src/records/block.rs:265`), `open_block` does not parse `HOLES`, so a valid-checksum block with corrupt holes is silently accepted by `page`, `count`, and `top` and only fails during `merge`. **Fix:** Call `block.holes()?` (or validate `HOLES`) inside `open_block`. **Certainty:** 100%.
- **Trailing non-zero padding in Rice columns is ignored** (`blood/records/columns/ints.blood:351-354`; also in Rust `crates/tinystore/src/records/ints.rs:94-97`): Checks `bits.is_short()` rather than `bits.is_finished()`, accepting extra trailing bytes or non-zero padding bits inside the counted Rice slice. **Fix:** Check `!bits.is_finished()` instead of `bits.is_short()`. **Certainty:** 95%.

## 13. Hot-path performance (copies, allocations, unnecessary work)

- **Full buffer `.clone()` on every compressed blob read** (`blood/records/columns/blob.blood:41-42`): `if expanded is .Ok(plain) { if plain.len() == length { return plain.clone() } }` copies the entire decompressed `Vec<u8>` (up to 4–8 MiB per block/shared row) because `is` borrows `expanded`. **Fix:** Match with `match move expanded` and return `plain` by move. **Certainty:** 100%.
- **Two string allocations per event on every `append` for unused error labels** (`blood/records/events/check.blood:34`; also in Rust `crates/tinystore/src/records/events.rs:424`): Formats `"event $place ${std.text.fmt_quoted(event.name)}"` for every event before `checked_event`, even on the happy path (200 allocations per 100-event append). **Fix:** Check `event` by borrow or keep `event.name` out of the happy path and format `"event $place ..."` only inside the `catch` arm. **Certainty:** 100%.
- **`Block.events` walks all events and allocates 4 `Vec`s per optional part and per segment column even when absent** (`blood/records/rows/block_read.blood:59-64, 172-185`): `Block.places_where` loops over all 1024 events and allocates `places`/`times`/`wanted`/`slots` for all 7 optional parts and every column `0..shared.columns` even when `answers` is all `false`. **Fix:** Return an empty `Having` immediately in `places_where` when `!answers.contains(true)`. **Certainty:** 100%.
- **Redundant clones and wasted column decodes in `top`** (`blood/records/rows/block_narrow.blood:102-120`, `blood/records/reads/count.blood:135-144`): `Block.values_of` clones every wanted `Option<str>` on line 120 (`[found[i].clone() ...]`), always reads `HAS_CONTEXT` even when every wanted event already has a field value, and `block_values` for `key == "message"` decodes field/whole/context `"message"` *before* reading `block.messages` only to overwrite it for every event that has a message. **Fix:** Move strings out of `found` with `std.mem.take`, skip `HAS_CONTEXT` when no wanted slot is `None`, and read `block.messages` first for `key == "message"`. **Certainty:** 100%.
- **Double copy in `put_in_a_row` and $O(\text{events} \times \text{columns})$ scan in `block_write`** (`blood/records/columns/strings.blood:65-83`, `blood/records/rows/block_write.blood:31-34, 91-101`): `put_in_a_row` copies every string into `bytes` and then allocates a second `lines` buffer copying every byte again to add `'\n'`; `block_row` scans all 1024 events once per segment column instead of bucketing by column in a single pass like Rust (`crates/tinystore/src/records/block.rs:128-137`). **Fix:** Check for `'\n'` before copying in `put_in_a_row` and collect all field columns in one pass over `part.events` in `block_row`. **Certainty:** 100%.
- **Unnecessary `StreamRow` clone on every `append`** (`blood/records/stream.blood:35-38`): `Stream.keep` calls `streams.get_cloned(stream.name)` (cloning `name`) just to compute an `i64`. **Fix:** Read `row.keep_nanos()` through `streams.get_view(stream.name)`. **Certainty:** 100%.

## 14. Shape

- **`blood/records/rows/block_narrow.blood` holds two ideas** (`blood/records/rows/block_narrow.blood:8-89` vs `99-149`): Filtering a block (`Block.narrow`) and extracting per-key values for `top` (`Block.values_of`, `Block.messages`, `Block.level_names`) live in the same file, which makes `top`'s column readers hard to find. **Fix:** Move `values_of`, `messages`, and `level_names` to `block_read.blood` or a small `block_values.blood`. **Certainty:** 95%.
- **Implicit mutable budget on `Expander`** (`blood/records/columns/blob.blood:12-19`, `reads/window.blood:160`, `reads/count.blood:116`, `segments/merge.blood:118`, `rows/shared.blood:166`): Callers must manually remember `expander.left = MOST_BLOCK_BYTES` before each block (and `Expander.take` initializes `left` to `0`), so forgetting one assignment turns valid rows into `Corrupt`. **Fix:** Pass the byte budget into a helper or scoped constructor (`expander.reset(MOST_BLOCK_BYTES)` / `open_block(..., MOST_BLOCK_BYTES)`). **Certainty:** 95%.
- **Two different JSON string encoders** (`blood/records/events/fields.blood:59` vs `blood/records/reads/count.blood:161`): `Fields.to_json` quotes keys with `std.text.push_quoted` while `count.blood` uses `std.json.encode<str>`. **Fix:** Use `std.json.encode<str>` (or `std.json.push_str_with`) in `Fields.to_json` so every JSON string goes through the JSON encoder. **Certainty:** 95%.
- **Cross-file dependency on `priv fn steps_of`** (`blood/records/rows/block_write.blood:44` calling `blood/records/columns/ints.blood:108`): Marking `steps_of` `priv` in `ints.blood` suggests it is local to that file when `block_write.blood` relies on it. **Fix:** Drop `priv` on `steps_of` in `columns/ints.blood`. **Certainty:** 100%.

---

## Overall assessment

Yes — this is code I would happily take over. The layout into `events/`, `columns/`, `rows/`, `segments/`, `reads/`, and `tables/` is crisp, files are short and readable, the comments are clear and grounded, and the Blood port even sidesteps Rust's multi-snapshot `fold.rs` double-counting bug by using time-bounded windows everywhere. What I would change first is the handful of trap-on-corrupt and trap-on-all-deleted crashes (rejecting `WHOLE_FIELDS` with keys, returning early from `make_segment` on empty `events`, replacing `time - seconds * unit` with `rem_floor`, and clamping/saturating SQLite row counts), followed immediately by wiring `records.broken` into `count`'s fast path and fixing the weakened test in `count_tests.blood`, then removing the per-blob decompression clone in `read_blob` and the per-event error-string formatting in `checked_events`.
