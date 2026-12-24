# Review: answers to findings 4, 6, 10 and 11 (records engine)

Reviewed read-only against `blood/notes/reviews/records-neon.md` and "After the review" in `blood/notes/progress/records.md`. Findings are ordered worst first.

---

## 1. `LateWatch` still lets a packed row poison `newest` when two appends and a pack report out of order (Finding 11)

- **Where:** `blood/records/late.blood:46-56, 60-68` (`LateWatch.appended`, `LateWatch.emptied`), `blood/records/append.blood:33-34`, `blood/records/segments/pack.blood:100-101`.
- **Steps:**
  1. Stream `s` has no entry in `LateWatch` (`OnTime { newest: .None, last_row: 0, packed_to: 0 }`).
  2. Thread A appends an event at `now` (`t = 1000`), commits head row `1`, and pauses after `records.write` (`append.blood:33`) before calling `records.late.appended(s, NewestWritten { at: 1000, row: 1 })` (`append.blood:34`).
  3. Thread C (`pack_head`) reads row `1`, commits `.Publish` with `emptied = true` and `last_row = 1`, and pauses after `records.write` (`segments/pack.blood:100`) before calling `records.late.emptied(s, 1)` (`segments/pack.blood:101`).
  4. Thread B appends an event at `now - 20s` (`t = 980`). `LateWatch.newest(s)` is still `.None`, so it goes on time, commits head row `2`, and calls `appended(s, NewestWritten { at: 980, row: 2 })` -> `{ newest: .Some(980), last_row: 2, packed_to: 0 }`.
  5. Thread A resumes and calls `appended(s, NewestWritten { at: 1000, row: 1 })`. Because `1 > known.packed_to (0)`, `known` becomes `{ newest: .Some(1000), last_row: 2, packed_to: 0 }`.
  6. Thread C resumes and calls `emptied(s, 1)`. `packed_to` becomes `1`, but `known.last_row (2) <= 1` is false, so `known.newest` stays `.Some(1000)`.
  (With group commit in `sqlite/file.blood:116`, Thread A, Thread C and Thread B can even commit inside the same `commit_batch` and simply resume in order B -> A -> C.)
- **What goes wrong:** Row `1` is already packed and only row `2` (`t = 980`) waits on time, yet `LateWatch.newest(s)` stays stuck at `.Some(1000)` until the head is emptied again. Subsequent events at `t = 980..989` (on time with row `2`) are falsely classified as late (`980 < min(1000, 1000) - 10`, `late.blood:80`) and routed to the late head. `late_tests.blood` only checks `(append 1, append 2, emptied 1, emptied 2)` and `(emptied 5, append 5, append 6)`, not `(append 2, append 1, emptied 1)`.
- **Fix:** Update `LateWatch` inside the commit/after-commit hook while the SQLite writer lock is held so reports arrive in commit order.
- **Certainty:** 100%

## 2. `count(Query {})` still returns `Ok(N)` instead of `Corrupt` over a damaged block that `page` already met broken when the damage is outside `open_block` (Finding 4)

- **Where:** `blood/records/reads/count.blood:93-95, 115-126, 179` (`scan`, `scan_block`, `split_rows`), `blood/records/rows/block_read.blood:30-38` (`open_block`).
- **Steps:**
  1. Pack a segment with a block of 1024 events (with messages) whose checksum, `TIMES`, `SHAPES`, and `HOLES` columns are valid, but whose `MESSAGES` (or `NAMES`, `ARRIVALS`, `CONTEXTS`, `LEVELS`, `TRACES`, `SPANS`, `IDS`, `WHOLE`, or a field column) is corrupt.
  2. Call `api.page(Query {})`. `Block.events` (`block_read.blood:67-85`) fails `Corrupt`, and `Records.failed_at` (`reads/window.blood:181-185`) adds the segment id to `records.broken.segments`.
  3. Call `api.count(Query {})`.
- **What goes wrong:** `split_rows` (`count.blood:179`) sees `broken.has(row)` and returns `.None` to fall back to `scan` ("look into every row as a page does, and fail as it does"). However, `scan` (`count.blood:93-94`) still calls `scan_block` whenever `asked.filter.text.is_none()`. `scan_block` only calls `window.open` (`open_block` reads only header/keys, `TIMES`, `SHAPES`, and `HOLES`) and `block.narrow` (only `range.has(times[i])` when the filter is empty), then reports `each("", wanted)` without reading the damaged column. `api.count(Query {})` returns `Ok(1024)` instead of failing `Corrupt`. The tests in `count_tests.blood:177-187, 259-282` miss this because they zero out whole rows (`blocks.body`, `heads.body`, `segments.body`), which fail in `open_block`, `read_head`, or `read_shared`.
- **Fix:** In `scan`, call `scan_events` instead of `scan_block` whenever `broken.has(one.row)` is true.
- **Certainty:** 100%

## 3. A single head row with a bad `count` or `weight` stops its whole head from ever packing again (Findings 9 and 10)

- **Where:** `blood/records/tables/heads.blood:97-113` (`select_rows_to_pack`), `blood/records/segments/pack.blood:42-55, 75-91` (`Records.pack`, `pack_head`), and the same pattern in `blood/records/tables/segments.blood:78-92` (`select_small_segments`) / `blood/records/segments/merge.blood:67-79` (`merge_stream`).
- **Steps:**
  1. Stream `api` has a healthy head row 1, a damaged head row 2 with `count = -1` (or `weight = -1`, or either `> 2_147_483_647`), and a healthy head row 3 (or append new healthy events after setting `heads.count = -1` on row 1, as in `maintain_tests.blood:192`).
  2. Call `records.maintain()` repeatedly.
- **What goes wrong:** `select_rows_to_pack` (`tables/heads.blood:106-107`) calls `count_at` and fails `Corrupt` before returning to `pack_head`, so the bad row is never added to `records.broken.head_rows` (unlike a `read_head` failure on `row.body` at `pack.blood:89`). Other streams still pack and merge, **but** every subsequent `maintain()` hits the same row in `select_rows_to_pack`, fails `Corrupt`, and puts `head` in `stuck` (`pack.blood:49-51`), so neither the healthy rows before/after it nor any future appends in that head ever pack again. Likewise, one segment with `held = -1` or `> 2_147_483_647` stops all healthy small segments in that stream from merging in `merge_stream`. (`merge_all`'s error-isolation branch at `merge.blood:59` also has no test that makes `merge_stream` return `Err`: `merge_tests.blood:178` damages `segments.body`, which makes `read_members` return `.None` instead.)
- **Fix:** Skip rows rejected by `count_at` in `select_rows_to_pack` and `select_small_segments` (recording them as broken and reporting the error) so healthy rows in the same stream still pack and merge.
- **Certainty:** 100%

## 4. `count_expired` and `note_expired_segments` let `erased > count` cancel out across segments

- **Where:** `blood/records/tables/expiry.blood:23-31, 45-49` (`count_expired`, `note_expired_segments`).
- **Steps:** Stream `api` (`keep = 1d`) has two expired segments: segment 1 with `count = 4, erased = 0`, and damaged segment 2 with `count = 4, erased = 5`. Advance the clock past `last_at + 1d` and call `maintain()`.
- **What goes wrong:** `count_expired` sums `count - erased` in SQL (`4 + (-1) = 3`), which passes `total_at` (`expiry.blood:30`), and `note_expired_segments` (`expiry.blood:47`) silently writes `-1` into `expired.events` without failing `Corrupt`. The test at `maintain_tests.blood:198-211` has only one segment, so the negative difference cannot cancel out.
- **Fix:** Reject any segment with `erased < 0 || erased > count` per row instead of checking `total_at` only on `sum(count - erased)`.
- **Certainty:** 100%

---

## Summary by original finding

| Finding | Ends the problem? | New problem? | Test holds it? |
|---|---|---|---|
| **4** (`broken.blood`, `reads/count.blood`) | Partial: works for damaged whole bodies (`open_block`/`read_head`/`read_shared`), fails for valid-checksum blocks damaged in columns `open_block` does not read (Finding 2 above). | No false count failures found. | Partial: `count_tests.blood:177-187, 259-282` zero whole bodies only. |
| **6** (`segments/expire.blood`, `tables/expiry.blood`) | Yes: `has_expired` checks head rows and holder segments by `last_at < cutoff` regardless of `erased`, deletes expired all-deleted segments and their `event_ids`, and `has_old_notes` clears old `expired` notes even when nothing else expires. | No id let go too early: `has_expired` deletes only `last_at < cutoff`, and `forget_ids` keeps ids while any head or holder spans `event_ids.at`. (Pre-existing `erased > count` cancellation noted in Finding 4 above.) | Yes: `maintain_tests.blood:141-155, 157-166`. |
| **10** (`maintain.blood`, `segments/pack.blood`, `segments/merge.blood`) | Yes for unmerged small segments left after a crash and cross-stream isolation in `pack`/`merge_all`. | A single head row with bad `count`/`weight` (or segment with bad `held`) blocks its own stream forever (Finding 3 above). | Partial: `maintain_tests.blood:169-180, 182-196, 198-211` cover crash-left segments, pack isolation and expire isolation, but not `merge_stream` returning `Err` or re-packing a head with healthy rows beside a bad `count`. |
| **11** (`late.blood`, `append.blood`, `segments/pack.blood`) | Yes for skipped duplicate IDs; **no** for the concurrent append-vs-pack race (Finding 1 above). | Out-of-order `(append 2 older-time, append 1 newer-time, emptied 1)` leaves `newest` stuck at row 1's time and misclassifies on-time events as late. | Partial: `append_tests.blood:495-507` holds duplicate IDs; `late_tests.blood:5-25` misses the 3-step interleaving. |
