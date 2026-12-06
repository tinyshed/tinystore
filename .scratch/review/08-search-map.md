# search: map

As read at commit 3e5ab4b, 18 October 2026.

Paths are relative to `crates/tinystore/src`. `(inferred)` marks what was not checked line by line.

## What it is

The search engine. Named indexes live in `search.db`, or, for a table's index, in the file of a SQL database: documents set by id as JSON, found by their words (BM25 in whole points, typo correction, NFKC and Cyrillic stems, CJK pairs), by filters, by vectors (exact cosine from 8-bit codes, or RaBitQ clusters when `recall` is set), or by both. Maintenance packs each index's head into blocks, purges deleted documents, rebuilds word dictionaries and clusters, and reads an index again beside itself when a setting needs it.

It stands on the root `sqlite` adapter (`File`, `Tx`, `Settle`, `Left`, `sql_error`, `own_work`), the store's engine registry and scheduler (`engine`: `Claim`, `Engine`, `Host`, `Wake`, `SharedFile`; `store`), `compress::varint`, `typos::Dictionary`, the replication forward path (`replication::{In, Out, SEARCH, pass_on}`), and the crates `rusqlite`, `serde_json`, `sha2`, `rust_stemmers`, `unicode-normalization`, `unicode-segmentation`.

## Files

Non-test files (27, about 8,640 lines) and test files.

| File                                      | What it holds                                                                                                                                                            |
|-------------------------------------------|--------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `search/mod.rs` (126)                     | Module doc, submodule list, `Store::index`, `Store::drop_index`, `search::list`, `search::maintain`.                                                                     |
| `search/engine.rs` (541)                  | `Search` (one per file): open, change, set, delete, get, search, maintain, fill. `InFiles`, `check_name`, `count`.                                                       |
| `search/index.rs` (666)                   | Public `Index<T>`, `IndexBuilder`, `SearchCall`, `DocumentCall`, `Document` trait, `Found`, `Hit`; query limits; JSON and id checks.                                     |
| `search/open.rs` (169)                    | In-memory `OpenIndex`, `Current`, `Data`, `Beside`; `Status`; the settle condvar.                                                                                        |
| `search/settings.rs` (675)                | `Settings` (kept as JSON in the index row), `Wanted` (what an open asks), change rules, `reads_as`, validation.                                                          |
| `search/hybrid.rs` (76)                   | Words-and-vector sum (`fuse`), `rerank`, `HALF`.                                                                                                                         |
| `search/score.rs` (121)                   | `Part` keys, BM25 points (2^32 per score unit), `idf`, `average`.                                                                                                        |
| `search/kept.rs` (135)                    | Kept norm chunks and the gone-set cache; memory reservation; the `lock` helper.                                                                                          |
| `search/analyzer.rs` (207)                | `normalize`, script cuts, `words`, `words_of`, Russian `stem`, `VERSION`.                                                                                                |
| `search/document.rs` (116)                | `analyze` (a document's terms and part lengths), `texts`.                                                                                                                |
| `search/correct.rs` (104)                 | `Corrector`: one dictionary per script, `candidates` (1 or 2 edits).                                                                                                     |
| `search/forward.rs` (120)                 | A copy passes its writes to the home: `pass_on_set`, `pass_on_delete`, `run`.                                                                                            |
| `search/write.rs` (194)                   | `Prepared`, `set`, `delete`, `forget`, key and count bookkeeping, `execute`.                                                                                             |
| `search/postings.rs` (235)                | Codecs: directory, block payload, inline list, document keys, document lengths.                                                                                          |
| `search/pack.rs` (232)                    | Head packing: `step`, `norm`, `write_norms`, `append`, `read_list`, `read_block`.                                                                                        |
| `search/purge.rs` (167)                   | Purge of gone documents: `due`, `begin`, `Purge::step`, `take_out`.                                                                                                      |
| `search/upkeep.rs` (199)                  | Per-index maintenance: `pack`, `purge`, `build_dictionary`, `cluster`, `assign`, `calibrate`.                                                                            |
| `search/rebuild.rs` (535)                 | Beside rows: `begin_beside`, `rebuild`, `switch`, `fail`, `renumber`, `status`, `ready`, `drop_index`, `drop_rows`, `list`.                                              |
| `search/table.rs` (534)                   | Table index: triggers, `follow`, `unfollow`, fill and sweep, `settle_pending`, `read_row`, row reads and digests.                                                        |
| `search/table_index.rs` (417)             | `TableIndexBuilder`, `TableIndex`, `TxTableIndex`, the per-file `in_file` engine, `resolve`, `found`, wire helpers.                                                      |
| `search/read.rs` (570)                    | A search in one snapshot: `moment`, `mode`, `correct`, `passing`, `by_words`, `by_vector`, `by_clusters`, `list`, `Source`.                                              |
| `search/execute.rs` (459)                 | Block-max MaxScore over windows of 4,096 documents: `best`, `best_of`, `List` cursor, `every` (test oracle).                                                             |
| `search/filter.rs` (526)                  | `eq`, `is_in`, `range`, `missing`, `or`, `and`; term encoding; numeric prefixes; `Reader`; wire `from_json`.                                                             |
| `search/vectors.rs` (475)                 | Vector bytes and length, 8-bit code, `Question`, `bounds`, exact `best`, `cosines`, `every` (test).                                                                      |
| `search/rabitq.rs` (195)                  | RaBitQ member code (`code`) and the question estimate (`Turned`).                                                                                                        |
| `search/clusters.rs` (665)                | Cluster state, k-means++ training, `assign`, `split`, `drop_step`, probe `best`, `calibrate`.                                                                            |
| `search/migrations/0001_schema.sql` (179) | Every table and index of `search.db`.                                                                                                                                    |
| `search/fixture.rs` (64, test)            | `fixture`, `open`, `articles`, `Random` (helpers only; names read).                                                                                                      |
| `search/execute_tests.rs` (118, test)     | 3 tests: bounds give the every-posting answer; filter paths; equal scores.                                                                                               |
| `search/vectors_tests.rs` (166, test)     | 5 tests: code ranges, dot products at extremes, refused vectors, codes against every vector, unreadable code named.                                                      |
| `search/filter_tests.rs` (100, test)      | 6 tests: terms by type, lists and none, number places, range blocks, union and intersection, condition count.                                                            |
| `search/clusters_tests.rs` (267, test)    | 7 tests and 1 ignored timing: k-means, exact until serving, head, split, recall removed, reopen mid-build.                                                               |
| `search/index_tests.rs` (1361, test)      | About 50 tests, 2 ignored timings: search, set, get, set_many, typos, weights, fields, packing and purging, threads, crash, vectors, filters, rebuilds, numbering, drop. |
| `search/table_tests.rs` (416, test)       | 13 tests: every way a row changes, transactions, rollback, unreadable vector, beside writes, follow, migrations. One test read in full (lines 353-369).                  |

## Types and functions

Paths `search/<file>:<line>`.

**Engine and store entry points**

- `Search` (engine.rs:45): `file: Arc<File>`, `lent_by: Option<String>`, `memory`, `clock`, `indexes: Mutex<HashMap<String, Arc<OpenIndex>>>`, `maintaining: Mutex<()>`, `wake: OnceLock<Wake>`, `table_sets: AtomicU64`, `reached: Mutex<HashSet<String>>`, `_claim: Option<Claim>`. Internal: `of(store) -> Result<Arc<Search>>` (122), `start(...)` (132), `open_index(&self, name, wanted: &Wanted, reindex) -> Result<Arc<OpenIndex>>` (182), `set(&self, open, documents: impl FnOnce(&Data) -> Result<Vec<Prepared>>) -> Result<()>` (324), `delete(&self, open, id: String) -> Result<bool>` (344), `get(&self, open, id: &str) -> Result<Option<Vec<u8>>>` (360), `search(&self, open, query) -> Result<Answer>` (370), `search_then` (376), `search_on` (387), `maintain(&self, everything: bool) -> Result<Maintenance>` (417), `table_set(&self, name)` (168), `wake(&self)` (406).
- `Maintenance { pub packed: u64, pub purged: u64 }` (engine.rs:68). `InFiles` (95): the search engines of SQL database files, held weakly, so maintenance reaches them.
- `Store::index<T>(&self, name) -> IndexBuilder<'_, T>` (mod.rs:84); `Store::drop_index(&self, name) -> Result<bool>` (mod.rs:93); `pub fn list(store) -> Result<Vec<Listed>>` (mod.rs:108); `pub fn maintain(store) -> Result<Maintenance>` (mod.rs:116).
- `Search::start` registers `store.every("<owner>: maintenance", 10 s, …)` (engine.rs:157-161) calling `maintain(false)`; copies are skipped (`!search.file.is_copy()`).

**Public index handles** (index.rs)

- `IndexBuilder<'s, T>` (43): `field(path, weight)` (65), `fields(paths)` (71), `filters(paths)` (79), `typo_tolerance(on)` (86), `vectors(dimensions)` (94), `recall(f64)` (104), `vector_weight(f64)` (112), `rerank()` (119), `rebuild(Rebuild)` (127), `open(self) -> Result<Index<T>>` (140), `reindex(self) -> Result<Index<T>>` (147).
- `Index<T>` (182): `name(&self) -> &str` (229), `status(&self) -> Result<Status>` (236), `ready(&self) -> Result<()>` (244), `search(&self, text) -> SearchCall<'_, T>` (253), `search_vector<'i>(&'i self, vector: &'i [f32]) -> SearchCall<'i, T>` (271), `set(&self, id: impl Key, value: &T) -> Result<()>` (290), `id(&self, id: impl Key) -> DocumentCall<'_, T>` (296), `set_many<'v>(&self, documents: impl IntoIterator<Item = impl Document<'v, T>>) -> Result<()>` (316), `delete(&self, id: impl Key) -> Result<bool>` (353), `get(&self, id: impl Key) -> Result<Option<T>>` (379).
- `DocumentCall<'a, T>` (391): `vector(self, &'a [f32])` (406), `without_vector(self)` (412), `set(self, value: &T) -> Result<()>` (419).
- `SearchCall<'i, T>` (473): `vector(self, &'i [f32])` (518), `vector_weight(self, f64)` (526), `rerank(self)` (534), `filter(self, Condition)` (544), `limit(self, usize)` (557), `offset(self, usize)` (563), `run(self) -> Result<Found<T>>` (568). Internal: `query(&self) -> Result<Query>` (588), `question(&self)` (617), `asked(self)` (582, wire only).
- `Found<T> { pub hits: Vec<Hit<T>>, pub corrected: Option<String> }` (496); `Hit<T> { pub id, pub value: T, pub score: f64 }` (504); `Document<'v, T>` trait with `parts(self)` (426); `enum Rebuild { Automatic, Manual }` (index.rs:172, default Automatic).
- Internal: `set_given` (300), `set_all` (325), `prepared(index, &Given, &Settings) -> Result<Prepared>` (634), `json` (641), `decode` (650), `checked(id)` (654); `Given` (458); `open_as_it_is` (162, wire and replication).
- `TableIndexBuilder<T>` (table_index.rs:114): `table(self, &str)` (135), `key(self, &str)` (142), `field(self, &str, f64)` (149), `fields` (155), `filters` (162), `typo_tolerance` (169), `vectors(self, column: &str, dimensions: usize)` (178), `recall` (185), `vector_weight` (191), `rerank` (197), `rebuild` (203), `open(self) -> Result<TableIndex<T>>` (212), `reindex` (218). `TableIndex<T>` (243): `name` (260), `search` (266), `search_vector` (271), `status` (277), `ready` (283). `TxTableIndex<'a, T>` (313): `search` (325), `search_vector` (329).

**Settings** (settings.rs)

- `Settings` (39): `fields: Vec<Field>`, `next_field`, `filters: Vec<Filter>`, `next_filter`, `typo_tolerance`, `analysis: u32`, `vectors: Option<Vectors>`, `hybrid: Hybrid`, `table: Option<Table>`. `Field { path, weight, number }` (24), `Filter { path, number }` (33), `Table { name, key, vector }` (55), `Vectors { dimensions, recall }` (82), `Hybrid { vector_weight, rerank }` (91).
- `Wanted` (99): what an open asks; `Default` typo tolerance on.
- `Changed { settings, said, rebuild: Option<Asked> }` (131); `Asked { why, needed }` (142). Private `Rebuild` (149) gathers reasons.
- Functions: `Settings::new(&Wanted)` (266), `change(&self, &Wanted, documents: u64) -> Result<Changed>` (295), `reads_as(&self, &Settings) -> bool` (338), `to_json(&self) -> String` (493), `from_json(&str) -> Result<Settings>` (516), `weight(&self, number) -> Option<f64>` (489), `filter(&self, path) -> Option<&Filter>` (395); `Wanted::check` (186), `check_table` (210), `check_vectors` (225); `check_path` (246), `check_hybrid` (255), `shown` (565); internal `change_filters` (370), `change_vectors` (399), `change_recall` (433), `change_hybrid` (443), `change_column` (456).

**In-memory rows** (open.rs)

- `Data { id, settings: Arc<Settings>, kept: Arc<Kept>, purge: Arc<Mutex<Option<Purge>>> }` (24); `Current { serving: Data, beside: Option<Beside> }` (51); `Beside { data, failed }` (57); `Current::written()` (65) yields serving then non-failed beside.
- `OpenIndex` (86): `name`, `current: RwLock<Arc<Current>>`, `sets: AtomicU64`, `manual: AtomicBool`, `dropped: AtomicBool`, `began: Mutex<Option<Instant>>`, `settled: (Mutex<()>, Condvar)`. Functions: `current()` (121), `hold()` (126, read guard), `change()` (131, write guard), `id()` (136), `refuse_dropped()` (146), `mark_dropped()` (153), `settle()` (159), `wait_settled(span)` (165).
- `enum Status { Ready, Rebuilding { done: f64 }, Failed { error: String } }` (74).

**Keys, counts, codecs**

- `Part(u32)` (score.rs:24): field n written = 2n, stems = 2n+1, filter n = 2^30 + n. `points(scale, tf, len, average) -> u64` (79): rounded to 2^-32. `score(points) -> f64` (85). `idf(documents, holding)` (66). `average(tokens, documents)` (90).
- `Kept` (kept.rs:30): `norms` cache, `gone` cache, `corrector`, `clusters`. `Kept::gone(connection, Moment) -> Result<Arc<Gone>>` (73); `Kept::chunk(connection, memory, Moment, (Part, u32)) -> Result<Arc<Chunk>>` (86); `Chunk::length(doc) -> u32` (52); `Moment { index, normed, gone_version }` (65); `lengths_of` (125), `bytes_of` (129), `lock` (133).
- `Prepared` (write.rs:56): `index, id, value: Vec<u8>, analyzed: Analyzed, vector: Option<Vector>, clustered: bool`; `new(index, Incoming, &Settings) -> Result<Prepared>` (80), `bytes(&self) -> usize` (98). `Incoming<'v>` (69).
- `Analyzed` (document.rs:19): `terms: Vec<(Part, String, u32)>`, `lengths: Vec<(Part, u32)>`; `length(part) -> u32` (28). `analyze(&Value, &[Field], &[Filter]) -> Result<Analyzed>` (35).
- `Corrector` (correct.rs:25): `version`, `built: Instant`, three `Dictionary` scripts; `build(connection, index, version, &[Part]) -> Result<Corrector>` (40); `candidates(&self, word) -> Vec<String>` (57).
- Postings (postings.rs): `Posting { doc, tf, len }` (28), `Entry { first, last, most_tf, least_len }` (37), `entry_of` (44), `encode_directory` (53), `decode_directory` (66), `pack` (82), `unpack` (94), `pack_inline` (107), `unpack_inline` (119), `encode_keys` (133), `decode_keys` (143), `encode_lengths` (160), `decode_lengths` (169). `BLOCK = 128` (23), `INLINE = 16` (25).
- Words (analyzer.rs): `normalize(&str) -> String` (92), `words(&str) -> Vec<Word>` (64), `words_of(&str) -> Vec<Word>` (69), `cut` (120), `spaced` (147), `pairs` (157), `stem(&str) -> Option<String>` (80). `Word { text, stem, at }` (31). `VERSION = 1` (26).

**Search internals** (read.rs, execute.rs, filter.rs, vectors.rs, rabitq.rs)

- `Query` (read.rs:58), `Asked<'a>` (71), `Answer { hits: Vec<(String, Vec<u8>, f64)>, corrected, behind }` (82), `Mode { Words, Vector, Sum(f64), Rerank }` (91), `Held` (167), `Stats` (282), `Source<'a>` (486; `impl Fetch`). Functions: `search(connection, Asked) -> Result<Answer>` (100), `mode` (129), `passing` (175), `narrow(passing, documents, share)` (187), `by_words` (202), `by_clusters` (219), `by_vector` (246), `moment` (271), `lists` (289), `forms` (342), `find` (361), `held` (369), `correct` (380), `corrector` (416), `list` (429), `push_held` (460), `head` (468), `hit` (476).
- `Block` (execute.rs:40), `List` (49; `new` 70, `in_hand` 75, `stored` 83, `doc` 96, `open` 110, `seek` 128, `bound_at` 148, `block_at` 152, `bound_over` 159, `points` 173, `stored_after` 180, `in_order` 190), `trait Fetch` (64), `Best` (212), `Run` (315; `start` 334, `window` 347, `passive` 380, `add` 396, `complete` 414). `best(lists, source, k, passing) -> Result<Vec<(u64, u32)>>` (248), `best_of(lists, source, docs, k)` (269), `every` (434, test).
- `Condition` (filter.rs:60), `Node` (63), `Asked` (188: `Terms`, `Or`, `And`), `Docs { All, Only(Vec<u32>) }` (372), `Reader<'a>` (378; `passing` 387, `holding` 417, `as_kept` 434, `find` 442, `docs_of` 449). Public: `eq` (88), `is_in` (95), `range` (105), `missing` (115), `or` (120), `and` (126). Internal: `asked` (202), `Condition::asked` (215), `held` (248), `term` (272), `sortable` (300), `precise` (307), `range_terms` (312), `blocks` (334), `meant` (481), `union` (491), `intersection` (508), `from_json` (140, wire).
- `Vector` (vectors.rs:55; `new(&[f32], dimensions) -> Result<Vector>` 63, `size` 70), `Question` (78; `new(&[f32]) -> Result<Question>` 89, `dimensions` 106, `direction` 111, `bounds` 126, `cosine` 146), `Scan<'a>` (179), `Among<'a> { Every, Crossed, Only }` (188), `Candidates` (264; `offer` 276, `finish` 296). Functions: `keep` (154), `forget` (162), `join_head` (172), `best` (200), `best_counted` (205), `candidates` (228), `cosines` (304), `scored` (320), `values` (335), `code_of` (343), `key` (352), `doc_of` (356), `checked` (363), `code` (383), `largest` (404), `dot` (410), `ranked` (425), `every` (450, test).
- `Turned` (rabitq.rs:21; `new(&[f32]) -> Turned` 102, `estimate(&self, toward: f32, code: &[u8]) -> f32` 123). `code(direction, centroid) -> Vec<u8>` (78), `rotate` (46), `turned_dimensions` (35), `code_size` (40).

**Clusters** (clusters.rs)

- `Phase { None, Building, Serving, Dropping }` (80); `State` (89); `Clusters { version, ids, centroids, dimensions }` (105; `read` 151, `nearest` 177, `nearest_one` 184); `Assigned` (334); `Probe<'a>` (481); `Estimate(f32)` (542). Functions: `state(connection, index) -> Result<State>` (112), `write_state` (137), `trained` (283), `begin` (317), `assigned` (341), `assign(tx, index, &Assigned) -> Result<Option<Vec<i64>>>` (363), `read_vectors` (385), `head_vectors` (399), `members` (413), `too_large` (422), `split` (431), `drop_step(tx, index) -> Result<bool>` (467), `best(connection, &Probe) -> Result<Vec<(f64, u32)>>` (498), `rescored` (531), `calibrate(connection, index, &Clusters, recall) -> Result<(usize, usize)>` (565), `sample_questions` (606), `calibrated` (636), `kept` (649).

**Rebuild and maintenance** (rebuild.rs, upkeep.rs, purge.rs, pack.rs, table.rs)

- `Progress` (rebuild.rs:101; `share`), `Copy` (146), `Listed` (466, pub). Functions: `read_current` (116), `progress` (133), `copied` (154), `copy` (186), `begin_beside(&self, open, &Current, (Settings, String)) -> Result<Beside>` (209), `rebuild(&self, open)` (237), `switch` (266), `fail` (300), `renumber` (320), `status(&self, open) -> Result<Status>` (341), `ready(&self, open)` (358), `drop_index(&self, name) -> Result<bool>` (371), `drop_rows` (393), `opened` (408), `list` (417), `listed_status` (475), `numbers` (487), `drop_step` (494), `mark_dropping` (509), `add_index` (514), `wanted_of` (523).
- `Search::pack(&self, data, everything) -> Result<u64>` (upkeep.rs:40), `purge` (63), `build_dictionary` (86), `cluster` (109), `assign` (134), `calibrate` (175).
- `Purge { docs, keys, at }` (purge.rs:37): `due(connection, index, any) -> Result<bool>` (45), `begin(connection, index) -> Result<Purge>` (55), `Purge::step(&self, tx, index, most_keys) -> Result<usize>` (74), `advance` (89), `take_out` (104), `take_out_of_blocks` (127).
- Packing (pack.rs): `step(tx, index, most_rows) -> Result<Packed>` (56), `norm` (76), `write_norms` (102), `head_rows` (121), `whole_keys` (130), `append` (156), `append_inline` (182), `write_blocks` (191), `Stored { Blocks, Inline, Nothing }` (201), `read_list` (210), `read_block` (223).
- Table index (table.rs): `Target<'a>` (290), `Targets` (298), `Row` (424), `triggers(name, &Table)` (61), `quoted` (78), `follow(tx, name, &Table) -> Result<bool>` (85), `unfollow` (105), `begin_fill` (115), `begin_again` (122), `filling(connection, index, &Settings)` (135), `impl Settle for Search` (149), `settle_pending` (160), `read_row` (188), `fill_step(&self, tx, name) -> Result<bool>` (216), `read_step` (240), `sweep_step` (261), `read_pending` (310), `next_keys` (318), `key_id` (332), `sql_key` (342), `said_left_out` (350), `kept_value` (356), `prepared_row` (364), `prepared_again` (380), `hit_row` (397, sql or test), `key_json` (406), `sql_value` (414), `read` (433), `row_of` (460), `json_of` (486), `floats` (496).
- Table index engine (table_index.rs): `Search::in_file(&SharedFile) -> Result<Arc<Search>>` (38), `settle_beside` (54), `place` (62), `resolve(connection, &Table, &[&str]) -> Result<Table>` (70), `found<T, R>(index, read_row, query, tx) -> Result<Found<R>>` (348), `drop_in_file` (375), `found_by` (383, wire), `table_as_it_is` (393, wire), `by_cells` (406, wire), `ReadRow<T>` (110), `RowReader` (342).

**Schema-facing helpers**: `write.rs` `set` (105), `delete` (142), `forget` (148), `join_key` (177), `leave_key` (184), `execute` (191).

## How a write goes

1. `Index::set(id, value)` (index.rs:290) → `set_given` (300). A copy passes the write to its home here (`pass_on_set`, 367-376).
2. `prepared` (634) → `json` (641: `to_value`, `to_vec`, 1 MiB bound) → `checked` (654: id non-empty, at most 1 KiB).
3. `Prepared::new` (write.rs:80) → `analyze` (document.rs:35) → `texts` (64) → `analyzer::words` (analyzer.rs:64) → `words_of` (69) → `cut` (120), `spaced` (147), `pairs` (157); `stem` (80) for Cyrillic. Each filter path → `filter::held` (filter.rs:248). A vector → `Vector::new` (vectors.rs:63) → `checked` (363), `code` (383), `largest` (404). Vector presence is checked against `settings.vectors` (write.rs:82-92).
4. `Search::set` (engine.rs:324): `open.hold()` (open.rs:126), `refuse_dropped` (open.rs:146), `Prepared::bytes` (write.rs:98) for the commit's size, then `self.file.write(bytes, …)` (sqlite file, outside this area), whose closure calls `write::set` per document.
5. `write::set` (write.rs:105), one transaction: `forget` (148) for the old document of the same id (FIND_DOC; `leave_key` per key; DROP_HEAD; negative ADD_TOKENS; MARK_GONE; DROP_DOC; `vectors::forget` (162); LEAVE_INDEX); NEXT_DOC; for each term `join_key` (177) (JOIN_KEY, then ADD_HEAD: a posting into the head); ADD_TOKENS per part; KEEP_DOC (value, keys blob, lengths blob); `vectors::keep` (vectors.rs:154) and, for an index with clusters, `vectors::join_head` (172); JOIN_INDEX (counts, `words_version`, `next_doc`).
6. Back in `Search::set`: `open.sets` is bumped, and maintenance is woken at `PACK_AT` = 1000 (engine.rs:333-338, upkeep.rs:23).
7. A table index: a row change fires a trigger (table.rs:61-75) that inserts a `_tinystore_search_pending` row. Before each commit of the file, `Settle::settle` → `settle_pending` (table.rs:160) → `read_row` (188) → `prepared_row` (364) → `read` (433) → `row_of` (460) → `Prepared::new`, then `write::set` or `write::delete`; `table_set` (engine.rs:168) counts the rows. Pending rows are dropped up to the last one read (DROP_PENDING).
8. Packing, in maintenance (`maintain`, engine.rs:417 → `Search::pack`, upkeep.rs:40 → `pack::step`, pack.rs:56): `norm` (76) writes lengths for documents since `normed` into `norms` chunks; `head_rows` (121) and `whole_keys` (130) choose the keys to pack; `append` (156) fills a list's last block or `append_inline` (182) keeps a short list in its row; `write_blocks` (191) writes new blocks; DROP_HEAD removes the packed postings.
9. Purge (upkeep.rs:63 → `purge::begin` purge.rs:55 → `Purge::step` 74 → `take_out` 104 / `take_out_of_blocks` 127): the last step FORGET_GONE and NOTE_PURGED.
10. Dictionary (upkeep.rs:86): rebuilt when `words_version` changed and the old one is 60 s old, via `Corrector::build` (correct.rs:40).
11. Clusters (upkeep.rs:109 `cluster`): `trained` (clusters.rs:283) samples codes; `begin` (317) writes centroids, phase Building; `assign` (upkeep.rs:134) with `assigned` (341) and `assign` (363), STEP = 1,024 vectors a commit; `split` (431) when `too_large` (422); then `calibrate` (upkeep.rs:175 → clusters.rs:565).
12. Rebuild: a change that needs it (engine.rs:267 `change` → `begin_beside`, rebuild.rs:209) gives the beside rows. Maintenance `rebuild` (rebuild.rs:237) copies 256 documents a step (`copied` 154, `copy` 186), and `switch` (266) renames the beside to serving in one commit.

## How a read goes

1. `Index::search(text)` (index.rs:253) → setters → `run` (568) → `query` (588: text ≤ 1 KiB, hits ≤ 1,000, words truncated to 32, `analyzer::normalize`, `words_of`, `filter::asked` (filter.rs:202), `question` (617) → `Question::new` (vectors.rs:89)).
2. `Index::found` (index.rs:276) → `Search::search` (engine.rs:370) → `search_then` (376) → `file.read` (a snapshot) → `search_on` (387): `refuse_dropped`, clone of the serving `Data`, `read::search`.
3. `read::search` (read.rs:100): `moment` (271: documents, normed, gone_version, words_version); `mode` (129: Words, Vector, Sum, Rerank from the query, the index's `hybrid`, and weight 0 or 1); `correct` (380) reads a typo as a candidate with `corrector` (416) → `Corrector::candidates`; `passing` (175) → `Reader::passing` (filter.rs:387) → `holding` (417) → `find` (442) and `docs_of` (449).
4. Words: `by_words` (202) → `tokens` → `lists` (289) → `list` (429): `find` the key; weight by `Settings::weight`; `read_list` (pack.rs:210) → `decode_directory` (postings.rs:66) and `push_held`; `head` (468). Then `best` (execute.rs:248) or `best_of` (269) → `Run::window` (347) → `Source::block` (read.rs:497) → `payloads` (525) and `postings` (546), which drop gone documents and take lengths from `Kept::chunk` (kept.rs:86).
5. Vectors: `by_vector` (246) → `by_clusters` (219: phase Serving and probes > 0 → `clusters::best`, clusters.rs:498 with RaBitQ `Turned::estimate` (rabitq.rs:123) and exact rescoring by `vectors::cosines` (vectors.rs:304)); otherwise `vectors::best` (200) → `candidates` (228) → `Candidates::offer` (276) with `Question::bounds` (126) → survivors `scored` (320) → `Question::cosine` (146).
6. Both: `hybrid::fuse` (hybrid.rs:16) or `hybrid::rerank` (42).
7. Hits: `hit` (read.rs:476, READ_HIT) → `Found`; `Index::found` decodes values with `decode` (index.rs:650).
8. A table index: `SearchCall::run` (568) → `table_index::found` (348) → `table::hit_row` (table.rs:397) → `read_row` callback (`ReadRow`), inside the same snapshot; hits whose rows are gone are left out (table_index.rs:369-371).

## On disk

Files: `search.db` (FILE, engine.rs:37), or the SQL database's file for a table index (table_index.rs, `in_file`). One migration: `Migration::of(1, "0001_schema.sql", …)` (engine.rs:34). Versions: `analyzer::VERSION = 1` (analyzer.rs:26), stored per index as the settings JSON field `analysis`; a lower value makes a rebuild needed (settings.rs:329-331). Codecs carry no version byte (inferred: none in postings.rs).

Tables (0001_schema.sql; keys are primary keys unless said):
- `_tinystore_search_indexes` (21-47): `id` (autoincrement), `name` (unique), `settings` (JSON), `documents`, `next_doc` (starts at 1), `normed`, `gone_version`, `words_version`, `vectors`, `clusters` (0 none, 1 building, 2 serving, 3 dropping), `built_through`, `probes`, `rescored`, `calibrated_vectors`, `calibrated_recall`, `clusters_version`, `beside_of`, `copy_until`, `copied_through`, `why`, `failed`, `dropping`, `opened_at` (ms), `filling`, `filled_through`.
- `_tinystore_search_parts` (51-56): (`index_id`, `part`) → `tokens` (words in all documents).
- `_tinystore_search_keys` (60-68): `id` (autoincrement), `index_id`, `part`, `term`, `documents`; unique (`index_id`, `part`, `term`).
- `_tinystore_search_lists` (72-76): `key` → `directory` blob or `inline` blob.
- `_tinystore_search_blocks` (79-84): (`key`, `first`) → `payload`.
- `_tinystore_search_head` (88-95): (`index_id`, `key`, `doc`) → `tf`, `len`.
- `_tinystore_search_norms` (99-105): (`index_id`, `part`, `chunk`) → `lengths` (u16 LE, one per document of a 65,536-document chunk).
- `_tinystore_search_docs` (110-120): (`index_id`, `doc`) → `id`, `keys` blob, `lengths` blob, `value` blob; unique (`index_id`, `id`). Documents: value = JSON. Table index: value = 16-byte SHA-256 digest then key JSON (table.rs:372-373).
- `_tinystore_search_gone` (124-129): (`index_id`, `doc`) → `keys` blob.
- `_tinystore_search_vectors` (134-138): `key` = index_id × 2^32 + doc → `length` (real), `vector` (f32 LE).
- `_tinystore_search_codes` (143-146): `key` → `code`: f32 scale, f32 error, one i8 level per dimension.
- `_tinystore_search_clusters` (150-155): (`index_id`, `cluster`) → `centroid` (f32 LE).
- `_tinystore_search_members` (161-169): (`index_id`, `cluster`, `doc`); unique (`index_id`, `doc`) → `code`: f32 length, f32 factor, sign bits. Cluster −1 is the head; its code is empty.
- `_tinystore_search_pending` (176-179): `name`, `key` (any). No key, no index.
- Triggers on a table index's table: `_tinystore_search_{index}_{insert|update|delete}` (table.rs:61-75).

Formats (postings.rs header): block payload = varints (doc − previous doc, tf); directory = per block (first − previous last, last − first, most_tf, least_len); inline list = (doc − previous, tf, len); document keys = (key − previous); document lengths = (part, length). Bound by `BLOCK = 128`, `INLINE = 16`.

## Threads and background work

- No thread is started here. Three scheduler tasks, registered with `store.every`: maintenance every 10 s per search engine (engine.rs:157-161, `maintain(false)`); per database file with a table index, "search in <owner>: pending keys" every 1 s (table_index.rs:45-47, `settle_beside`: an empty transaction when `any_pending`, table_index.rs:54-58).
- `wake()` (engine.rs:406) asks the scheduler to run maintenance early: sets reaching PACK_AT, a search that found a dictionary behind (read.rs `behind`), a table index's first open, a rebuild begun, a drop.
- Locks: `Search.maintaining` allows one maintenance pass at a time (engine.rs:418). `Search.indexes` is held while an index opens (engine.rs:185). `OpenIndex.current` (RwLock): read for set, search, delete, get; write for change, switch, fail, renumber, drop (open.rs:121-133). `Data.purge` is held across all steps of a purge (upkeep.rs:65-81). `Kept` mutexes guard the norms, gone, corrector and clusters caches (kept.rs:31-34). `OpenIndex.settled` condvar: `ready` polls with a 100 ms wait (rebuild.rs:358-366).
- Stop: `Engine::close` closes the file unless it is lent (engine.rs:77-82). Background tasks end with the store. (inferred: `_claim` releases the store's claim on drop.)

## Invariants

- Scores are whole points, so packing and purging change no score (score.rs:1-11; test `packing_and_purging_change_no_answer`, index_tests.rs:558).
- Counts (documents, key documents, part tokens, `words_version`) change only in `write.rs` (module doc 13-16; `forget` 148, `set` 105).
- A block's bound is never below its postings (score.rs:8-11; test `a_bound_from_a_blocks_largest_frequency…`, score.rs:99-114).
- A block's directory `first` is its row's key: written by `write_blocks` (pack.rs:191-197) and `append` (pack.rs:175-177), kept by `take_out_of_blocks` (purge.rs:155-161); read back with a check (read.rs:538-541; pack.rs:223-232).
- Document numbers start at 1 and only grow; `LAST_DOC = u32::MAX − 1` (write.rs:51), `END = u32::MAX` (execute.rs:34). A rebuild renumbers only past 2×documents and 4,096 (rebuild.rs:96-97, 320-339).
- A document's lengths are written (norms) before its postings reach a block (pack.rs:6-9; `norm` 76-99).
- A gone document leaves searches at once (`push_held` and `postings` drop it, read.rs:460-466, 546-560); purge removes its postings before forgetting it (purge.rs:74-86).
- Searches answer what scoring every document gives: `every` oracles (execute.rs:434; vectors.rs:450); the tests compare the answers under sets, deletes, packing and purging (index_tests.rs:519, 558).
- Setting changes apply at once or by rebuild as settings.rs:285-294 says; tests settings.rs:600-618, 645-674.
- Index names match `[a-z0-9][a-z0-9_-]{0,63}` (engine.rs:533-541).
- A table index's triggers name only the key (table.rs:9-10). A settle runs before each commit that wrote the table (table.rs:156-159; test table_tests.rs:83). A row a settle cannot read fails the write that changed it and is left out when a process beside the store changed it (table.rs:188-210).
- Vectors match the index's dimensions, are finite and not all zero (vectors.rs:363-378; test vectors_tests.rs:61-63). A code's bounds contain the cosine (vectors.rs:126-140; test vectors_tests.rs:35-52).
- Clusters are searched only in phase Serving; before that a search is exact (read.rs:227-229; clusters.rs:6-10).

## Edges

- Callers in: `crates/tinystore/src/wire/search.rs` (`follows_table` index.rs:206 at lines 43 and 228; `search::list` 85; `open_as_it_is` 96; `TableIndexBuilder::in_file`, `by_cells` 131-134; `found_by` table_index.rs:383 at 281; `conditions` filter.rs:140 at 261). `crates/cli/src/search.rs` (46, 88, 125) and `crates/cli/src/mcp.rs:189` use `search::list` and `search::maintain`. Replication: `forward.rs` is called by `index.rs` (`pass_on_delete` 360, `pass_on_set` 375); the tests `replication/node_tests.rs:47` and `replication/link_tests.rs:570` call `maintain`.
- Calls out: `crate::sqlite` (`File`, `Tx`, `Settle`, `Left`, `sql_error`, `own_work`, `Config`, `Migration`); `crate::engine` (`Claim`, `Engine`, `Host` through `store.every`, `Wake`, `SharedFile`, `copy_file`); `crate::store` (`engine`, `claim`, `open_file`, `every`, `memory`, `clock`, `durability`, `downgrade`); `crate::typos::Dictionary` (correct.rs:19; filter.rs:487); `crate::compress::varint` (postings.rs:20); `crate::replication` (forward.rs:15); root `Transaction`, `TxHandle` and `transaction::sealed::Sealed` (index.rs:22, table_index.rs:20-21, 298-309).
- Another engine: `engine::InFiles` (engine.rs:95-117) lists the search engines of SQL database files so that maintenance reaches them (engine.rs:119). `table_index::in_file` (table_index.rs:38-50) attaches to a database file through `SharedFile` and `settle_with`. The search files import no other engine by name (inferred from the imports of each file read).
