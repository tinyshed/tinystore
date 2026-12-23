# Review: `blood/search`

Findings are ordered worst first. Everything below was checked against `blood/search/`, `blood/sqlite/`, `crates/tinystore/src/search/`, `CONTRACTS.md`, and `blood/notes/gaps.md`.

---

## 1. Purging a dense run can overflow `u16` block offsets and corrupt `search.db`

- **Where:** `blood/search/upkeep/purge.blood:119` (`purge_run`)
- **Input / steps:** Index ~220,000 consecutive documents holding a common word 1–2 times (`times_width = 1`, `gap_width = 0`, 19 bytes/block, ~1,725 blocks filling one 32 KiB run) — or ~1.4M consecutive documents holding it once (`3` bytes/block, ~10,923 blocks in one run) — merge into a packed segment, then delete 2 adjacent documents from every 128-document block (or 1 per block for the 3-byte case) and call `Search.maintain()` or `Search.optimize()`.
- **What goes wrong:** Deleting a posting widens the gap between neighbours, so `gap_width` grows from `0` to `1` or `2` and each block grows by 16–32 bytes (`19 -> 51` bytes, or `3 -> 19` bytes). The rewritten run expands past 65,535 bytes (`1,725 * 51 = 87,975` bytes), and `let place = blocks.len().to_u16()` silently truncates block offsets modulo 65,536, writing a corrupt directory to disk; every later search or merge on that word fails `Corrupt` (`a block placed past the next or past its run's end`). (Rust's `purge.rs:212` has the same `as u16` truncation.)
- **Fix:** When rewriting a run in `purge_runs`/`purge_run`, split into a fresh run (allocated via `next_run`) whenever adding the next block would push `blocks.len()` past `RUN_BYTES` (or `65535`).
- **Certainty:** 98%

---

## 2. `Search.maintain()` / `Search.optimize()` deletes `_tinystore_search_gone` for pre-0002 Rust indexes without purging their legacy lists

- **Where:** `blood/search/rows/indexes.blood:53` (`all_indexes`), `blood/search/upkeep/maintain.blood:18-20` (`Search.keep_up`)
- **Input / steps:** Open a Rust-written `search.db` that contains an unconverted pre-0002 index `old` (postings in `_tinystore_search_lists`/`_tinystore_search_blocks`/`_tinystore_search_head`, with deleted documents in `_tinystore_search_gone`) alongside another index, then call `Search.optimize()` (or `Search.maintain()` once `old`'s gone rows exceed 0.5%).
- **What goes wrong:** `all_indexes` returns every row with `dropping = 0`, including `old`. `Search.purge` runs on `old`, sees no segments in `_tinystore_search_segments`, removes nothing from the legacy tables, and then commits `ForgetGone`, deleting `old`'s rows from `_tinystore_search_gone`. When Rust later opens `search.db`, the deleted documents are no longer excluded by `gone` and searches on `old` fail `Corrupt` (`document D a search found is not kept`).
- **Fix:** Skip any index where `has_old_lists(mut c, index)` is true in `Search.keep_up`.
- **Certainty:** 99%

---

## 3. Deleting all live documents of a `(part, chunk)` between `pack_merge_step` and `write_merge_step` wedges maintenance with `Corrupt`

- **Where:** `blood/search/upkeep/merge.blood:178` (`postings_of_run`), `blood/search/rows/norms.blood:88-93` (`read_norms`), `blood/search/upkeep/maintain.blood:19-20`
- **Input / steps:** Set 17+ documents (`doc 1..17`) containing `"apple"` in `"title"` (`normed = 1`, no `_tinystore_search_norms` row for `(part=0, chunk=0)` yet). Start a merge: `pack_merge_step` reads snapshot `T1` while `1..17` are live and packs them into a `.Long` block. Before `MergeStep` commits, delete all 17 documents (removing their rows from `_tinystore_search_docs`). `MergeStep` commits: `write_new_norms` finds zero live docs for `(part=0, chunk=0)`, writes no norms row, advances `normed` to `18`, and writes the `.Long` piece containing `1..17`. Next, trigger another merge that includes that segment before `purge` runs (for example `optimize()` or a level-1 merge).
- **What goes wrong:** `postings_of_run` calls `s.norms.lengths_into(..., block.docs, ...)` before `push_kept` skips `s.is_gone`, and `read_norms` fails `Corrupt` (`lengths of part 0 chunk 0: none`) instead of treating a missing norms row as zeros (as Rust `merge.rs:653` does). Because `merge_segments` runs before `purge` in `keep_up`, maintenance stays stuck failing `Corrupt` before `purge` can clear the gone postings.
- **Fix:** Filter out `s.is_gone(doc)` before reading lengths in `postings_of_run`, or treat a missing `_tinystore_search_norms` row as length 0 during merges as Rust does.
- **Certainty:** 98%

---

## 4. Tiny valid field weights trap on underflow in `sure_floor` and make filtered vs unfiltered searches disagree

- **Where:** `blood/search/find/best.blood:26-29,41` (`Best.offer`, `sure_floor`), `blood/search/find/windows.blood:60` (`best_among`)
- **Input / steps:** Open an index with `Field { path: "body", weight: 1e-12 }` (accepted by `Options.check`, which allows `0.0 < weight <= 1000.0`).
  1. Set 130+ documents containing `"hello"`, call `optimize()` so the piece has 2+ blocks and 10 `best` entries whose `points` round to `0`, then search `"hello"` with `limit: 10`.
  2. With 32+ documents where 1 matches a filter, search `"hello"` with and without that filter.
- **What goes wrong:**
  1. In `sure_floor`, `points[points.len() - most]` is `0`, and `points[points.len() - most] - 1` traps the program on unsigned underflow (Rust `execute.rs:344` uses `saturating_sub(1)`).
  2. `Best.offer` accepts `scored.points == 0` whenever `best.found.len() < most`, while `best_among` guards `if points > 0`, so unfiltered searches return 0-point hits and narrow-filtered searches drop them (Rust's `Best::offer` drops `points <= floor` on both paths).
- **Fix:** Use `saturating_sub(1)` in `sure_floor` and return early on `scored.points <= best.floor` in `Best.offer`.
- **Certainty:** 100%

---

## 5. `u64` overflow traps in block bounds and window scoring — on valid data and on damaged directories

- **Where:** `blood/search/lists/score.blood:42-44` (`most_points`), `blood/search/lists/directory.blood:107` (`Directory.check`), `blood/search/find/windows.blood:142,154,167,174`, `blood/search/find/best.blood:36`, `blood/search/find/list.blood:121`
- **Input / steps:**
  - *Valid data:* Open an index with `Field { path: "body", weight: 1000.0 }`, index and merge 1-word documents (`packed_for = 1`, `bound ≈ 2.2`), then add many 65,535-word documents (`average ≈ 65,535`, `rarity ≈ 10`). Each word's `most_points` reaches `~6.2e18`; searching 3 such words sums `~1.86e19 > u64::MAX`.
  - *Damaged directory:* Put `bound = +Infinity` (`0x7F800000`) or `1e20` in a directory entry in `_tinystore_search_pieces.directory`. `Directory.check` only tests `!(block.bound >= 0.0)`, which accepts both.
- **What goes wrong:** In `most_points`, `.to_u64() + 2` traps on overflow when the float saturates to `u64::MAX`, and the unchecked `+`/`+=` in `count_helpers`, `prepare_helpers`, `finish_document`, `add_points`, and `sure_floor` trap on `u64` overflow (Rust `execute.rs` uses `saturating_add` throughout).
- **Fix:** Reject `!block.bound.is_finite()` (or `block.bound > 2.3`) in `Directory.check` and use `saturating_add` in `most_points` and all point/bound sums in `find/`.
- **Certainty:** 99%

---

## 6. Damaged rows trap the program instead of returning `Corrupt` (violates ERR-04)

Five places crash or hang on damaged SQLite rows instead of failing `Corrupt`:

1. **Empty short piece — `blood/search/find/list.blood:71-72` (`List.add_piece`):** A `_tinystore_search_pieces` row with `postings = x''` and `directory = NULL` decodes in `unpack_piece` to `[]`, and `postings[postings.len() - 1]` traps on `0 - 1` underflow (Rust `read.rs:956` skips empty lists).
   - **Fix:** Reject an empty `postings` blob as `Corrupt` in `piece_at` (or skip empty `postings` in `List.add_piece`). (**100%**)
2. **Block going backwards across segments — `blood/search/find/list.blood:119` (`List.add_points`):** If damaged `_tinystore_search_segments`/`_tinystore_search_pieces` give segment 1 doc `5000` (`first=1`) and segment 2 doc `20` (`first=2`), `add_window` advances from segment 1 into segment 2 during window `[4106, 8202)` via `list.doc()`, sees `20 < 8202`, and computes `20 - 4106`, trapping on unsigned underflow (Rust `execute.rs:536` uses `checked_sub` and fails `Corrupt`).
   - **Fix:** Fail `Corrupt` if `list.postings.docs[i] < start` in `List.add_points` and verify strictly increasing block ranges across pieces in `List.add_piece`. (**100%**)
3. **Negative or understated `count` — `blood/search/rows/pieces.blood:29`, `blood/search/upkeep/purge.blood:68,74`, `blood/search/upkeep/merge.blood:154,167`:** A corrupt negative `count` wraps to `u64::MAX` via `.to_u64()` and traps on `counted += each.row.count` in `merge_word`; a `count` smaller than the postings present or removed traps on unsigned underflow in `row.count - taken`, `row.count - kept`, and `counted - packed.count`.
   - **Fix:** Fail `Corrupt` on `row.int_at(1) < 0` in `piece_at` and whenever `taken > row.count`, `kept > row.count`, or `packed.count > counted`. (**100%**)
4. **Huge `level` in `_tinystore_search_segments` — `blood/search/upkeep/merge.blood:73,79` (`due_merge`):** A corrupt `level` of `1_000_000_000_000` hangs `for level in 0..=highest`, and `i64::MAX` traps on `highest + 1` (Rust `merge.rs:124` iterates only over distinct levels present).
   - **Fix:** Collect and deduplicate the levels actually present in `full` instead of looping `0..=highest`, and fail `Corrupt` on negative or extreme levels. (**100%**)
5. **`NaN` or `±Infinity` inside a stored vector blob — `blood/search/vectors/question.blood:58-68` (`Question.cosine`):** `Question.cosine` checks `vector.length.is_finite()` but never checks the decoded floats or the resulting `cosine`, so a corrupt `NaN` float leaks into `order_of` (breaking strict weak ordering in `insert_top_k`) and into `Hit.score`.
   - **Fix:** Fail `Corrupt` in `Question.cosine` if the computed cosine is not finite. (**98%**)

---

## 7. `set_many` silently skips validating earlier invalid documents when an `id` appears twice

- **Where:** `blood/search/batch.blood:56-65` (`Batch.of`)
- **Input / steps:** Call `index.set_many([Document { id: "a", value: bad }, Document { id: "a", value: good }])` where `bad` has a wrong field type (e.g., a number in a text field), a `NaN` or wrong-dimension vector, or JSON > 1 MiB.
- **What goes wrong:** `if last.get_cloned(document.id) != .Some(i) { continue }` skips `prepare` and `document.check()` for the first `"a"`, so `set_many` succeeds instead of refusing the batch (Rust `prepared_many` validates every document in the call, per SRCH-05).
- **Fix:** Validate every document in `Batch.of` (or check every document before deduplicating by `id`).
- **Certainty:** 100%

---

## 8. `Filter.Eq` / `Filter.In` accept `Value.Float(NaN)` and `Value.Float(±Infinity)` instead of failing `Invalid`

- **Where:** `blood/search/filter_terms.blood:46-51` (`term_of`)
- **Input / steps:** Search with `Filter.Eq { path: "price", value: .Float(std.f64.NAN) }` or `.Float(std.f64.INFINITY)`.
- **What goes wrong:** Unlike `Bounds.terms` (which rejects non-finite numbers via `finite`), `term_of` encodes `NaN`/`Infinity` as an `"r0:..."` range term and silently runs the search instead of returning `Invalid` (Rust rejects non-finite values because `serde_json::to_value` yields `Null`).
- **Fix:** Reject `!number.is_finite()` with `base.Error.new(.Invalid, ...)` at the start of the `.Float` arm in `term_of`.
- **Certainty:** 99%

---

## 9. `IndexWordsCache` keeps words from removed fields, which can hide real typo corrections

- **Where:** `blood/search/find/word_cache.blood:15-17`, `blood/search/index.blood:46` (`open_index`)
- **Input / steps:** Open `"docs"` with fields `["title", "body"]`, index documents where `"body"` contains 8+ words at edit distance 1 from `"helpo"` sorting before `"hello"` (which is in `"title"`), search `"helpo"` (populating `IndexWordsCache`), reopen `"docs"` with `fields: ["title"]` only, and search `"helpo"` again.
- **What goes wrong:** Reopening with fewer fields does not bump `words_version` and does not clear `search.words`, so `IndexWordsCache` still serves `"body"`'s words; `nearest.truncate(MOST_CANDIDATES)` fills all 8 candidate slots with `"body"` words (all having `documents_with == 0` in `"title"`) and misses `"hello"`, and even `maintain()` never drops the cache because `words_version` has not changed.
- **Fix:** Clear `search.words` for `row.id` in `open_index` whenever the index's field list changes.
- **Certainty:** 95%

---

## 10. `KeyCache.learn` drops its own batch whenever it hits `MOST_KEYS` and overcounts duplicate keys

- **Where:** `blood/search/key_cache.blood:53-63` (`KeyCache.learn`)
- **Input / steps:** Call `set` / `set_many` until `kept.count + learned.keys.len() > 65_536`.
- **What goes wrong:** Line 55 calls `cache.clear()`, which increments `kept.time`; line 57 immediately checks `if kept.time != learned.time { return }`, which is now always true, so the batch that triggered the reset (and any concurrent `Set` in flight) has its learned keys discarded. Also, line 59 adds `learned.keys.len()` to `kept.count` even when `known.insert` overwrites an existing key from a concurrent batch, causing premature resets.
- **Fix:** Check `kept.time != learned.time` first inside one lock acquisition, clear `of_index` and `count` without bumping `time` when evicting for size, and increment `count` only when inserting a key not already present.
- **Certainty:** 100%

---

## 11. Text analysis (Item 4)

Nothing found in the analyzer itself: `normalize.blood`, `normal_form.blood`, `cut.blood`, `russian.blood`, and `unicode.blood` match Rust's NFKC folding, UAX #29 word breaking (modulo the `unicode-segmentation` 1.12 emoji quirk already noted in `blood/notes/rust.md`), unspaced grapheme pairs, and Snowball Russian stemmer, with no input-driven overflows or out-of-bounds traps. (One tiny difference: `alphabet_of` in `find/correct.blood:45` places Cyrillic Extended blocks `0x1C80..0x1C8F`, `0x2DE0..0x2DFF`, `0xA640..0xA69F` in `.Cyrillic` while Rust's `correct.rs:76` puts them in `Other`, which is harmless.)

---

## 12. Hot-path speed: 3-word search and `set_many`

### 3-word search
- **Duplicate SQL work and needless dictionary builds — `blood/search/find/correct.blood:79`, `blood/search/find/word_cache.blood:15`, `blood/search/find/lists.blood:23-48`:**
  - With `typo_tolerance: true`, `correct_words` runs `find_key` and `s.holding` (`count_piece` per unfolded segment) for every form of every word, throws them away, and `lists_of` runs `find_key`, `s.holding`, and `read_piece` all over again (reading each unfolded segment's piece row three times instead of once).
  - If an unknown query word has `< 5` letters, `better_word` calls `known.nearest` before checking `char_count < 5`, scanning all keys in SQLite to build `IndexWords` only for `IndexWords.nearest` to return `[]`.
  - **Fix:** Check `char_count(word.text) >= 5` before touching `IndexWordsCache`, compute `holding` from the pieces `read_piece` already loads, and reuse the key/piece lookup between `correct_words` and `lists_of` (and cache decoded `.Long` directories by `lists_version` as Rust's `Kept` does). (**100%**)
- **Per-search allocations and full-run/full-block reads — `blood/search/find/snapshot.blood:26`, `blood/search/find/list.blood:174,204`, `blood/search/find/windows.blood:33-34,102`, `blood/search/find/best.blood:45`, `blood/search/find/filtering.blood:43`:**
  - `Snapshot.read` selects every row of `_tinystore_search_gone` into a fresh `Vec<u32>` on every search instead of caching it by `gone_version`.
  - `List.read_block` copies the entire 32 KiB run blob out of SQLite (`read_run`) even when only one ~100-byte block is needed, and `List.read_lengths` locks `NormCache` and copies all 128 lengths on every block even when a helper list scores a single posting via `points_here`.
  - `best_documents` allocates the 32 KiB `sums` buffer even when `lists` is empty, `go_through` scans all 64 words of `marked` per window without a summary bitmask, `passes` binary-searches the entire `passing` slice for every marked document despite ascending document order, and `documents_with_terms` runs one `find_key` SQL query per term (up to hundreds/thousands for a numeric `Range`) instead of one `json_each` query.
  - **Fix:** Cache `gone` by `gone_version`, read a single document's length in `points_here` using a per-search chunk reference, walk `passing` with a forward cursor, allocate `sums` lazily, and look up filter terms in one `json_each` statement. (**100%**)

### `set_many`
- **One SQL statement and one `Vec<u8>` per unique word, plus repeated JSON parsing — `blood/search/set.blood:67,78`, `blood/search/batch.blood:94-103,146`, `blood/search/index.blood:57`:**
  - `write_postings` allocates a separate `Vec<u8>` for every unique word in the batch (~12,000 allocations for 1,000 docs) and executes one `INSERT ... ON CONFLICT DO UPDATE` statement per unique word instead of multi-row batched inserts (Rust batches 64 pieces per statement).
  - `prepare` calls `texts_at` once per field and `filter_terms_at` once per filter, re-parsing each document's JSON from byte 0 once per field and filter (`document.blood:47`); `in_order` (`batch.blood:146`) clones every unique `IndexWord` string instead of moving them out; `set_many` clones every `id`, `json`, and `vector` into `Incoming` and `prepare` copies `id` and `json` a second time into `Prepared`.
  - **Fix:** Extract all fields and filters in a single pass over each document's JSON, pack and write postings in multi-row statements (e.g., 64 pieces per statement) reusing one buffer, and move strings instead of cloning in `set_many` and `in_order`. (**100%**)

---

## 13. Shape

- **`blood/search/find/snapshot.blood:20`:** Runs a raw SQL statement inside `find/`, breaking the boundary that keeps all SQL inside `rows/`. **Fix:** Move the index snapshot query into `rows/indexes.blood`. (**100%**)
- **`blood/search/rows/norms.blood` vs `blood/search/key_cache.blood` vs `blood/search/find/word_cache.blood`:** `rows/norms.blood` mixes two ideas (the concurrent in-memory `NormCache` and the SQL queries + `write_new_norms` writer), and the engine's three caches are scattered across three different directories with inconsistent filenames (`NormCache` in `rows/norms.blood`, `KeyCache` in `key_cache.blood`, `IndexWordsCache` in `find/word_cache.blood`). **Fix:** Split `NormCache` out of `rows/norms.blood` and keep the three caches together with parallel names. (**100%**)
- **`blood/search/lists/score.blood:66`:** `rounded_up` lives in the BM25 scoring file even though `vectors/vector.blood:63` depends on it. **Fix:** Move `rounded_up` to a small shared helper or give `vectors/` its own copy so `vectors/` does not depend on BM25 internals. (**100%**)
- **`blood/search/upkeep/purge.blood:20`:** `let s = gone_documents(mut c, index)?` names a `Vec<u32>` `s`, when `s` means `Snapshot` throughout the rest of the package. **Fix:** Rename `s` to `gone`. (**100%**)

---

## Overall

Yes — this is code I would gladly take over. The package is compact, cleanly split by responsibility (`text/`, `lists/`, `find/`, `vectors/`, `upkeep/`, `rows/`), reads directly without Rust-style ceremony, and its core algorithms (NFKC + UAX #29 + Snowball Russian, windowed MaxScore, quantized vector bounds, segmented merges) are straightforward to follow and verify. The first things I would change are: (1) fix the corruption and trap bugs in `purge_run` (run splitting before `u16` overflow), `all_indexes` (skipping pre-0002 indexes), `postings_of_run` (not failing `Corrupt` on missing norms of gone docs), and all unchecked arithmetic on scores, bounds, and damaged rows (`sure_floor`, `most_points`, `windows.blood`, `list.blood`, `pieces.blood`); and (2) remove the redundant SQL work on the two hot paths — deduplicating key/piece reads and caching `gone` on search, and batching `append_to_piece` + single-pass JSON extraction in `set_many` — before touching anything else.
