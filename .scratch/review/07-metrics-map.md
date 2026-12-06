# metrics: map

As read at commit 3e5ab4b, 18 October 2026.

## What it is

The metrics engine keeps numbers that move over time: series of samples, named and labelled, written by `Metrics::ingest` and by instruments (counters, gauges, timers, histograms), kept exactly in `metrics.db` and read back by `query().read`, `aggregate`, `latest` or `explain`. It stands on the store's file and SQLite adapter, its memory budget, clock and scheduler, and on the root's `compress` module (varints, bit packing, Zstd, CRC-32). It imports no other engine.

## Files

| File                                  | What it holds                                                                                                               |
|---------------------------------------|-----------------------------------------------------------------------------------------------------------------------------|
| `mod.rs`                              | module doc, the `pub use` list, `Store::metrics`, the `Metrics` handle with `ingest` and `query`                            |
| `engine.rs`                           | `Engine`: file, memory, clock, names, codecs, locks, totals, sessions; open, close, snapshot, the two periodic tasks        |
| `registry.rs`                         | series identity: `resolve`, `register`, the one-kind rule, label pairs, the 100,000-series bound                            |
| `names.rs`                            | the names cache and `settle` (keep rules), `describe`, `checked_keep`, `millis`, `span`                                     |
| `series.rs`                           | public `Series`, `Kind`, `Sample`, `Labels`                                                                                 |
| `labels.rs`                           | `Kept`: a series' sorted pairs with `__name__`, its bounds, identity hash, Prometheus `format`, label-id coding             |
| `timestamp.rs`                        | `rfc3339` for error text, `civil` (Howard Hinnant's algorithm)                                                              |
| `clock.rs`                            | a group's clock: block times and their step modes; `hold`, `let_go`, `load` on the `clocks` table                           |
| `budget.rs`                           | a query's `Budget` and its four bounds; the planning mode of `explain`                                                      |
| `binary.rs`                           | `distance` and `advance` on times; `put_float` and `read_float` (shortest token)                                            |
| `codec.rs`                            | the run codec: `Point`, `Head`, `encode` and `decode` of up to 240 points, Simple8b, XOR, decimal scales, the `Codecs` pool |
| `values.rs`                           | a block's values: ordinary, changes and grid ways, the body checksum                                                        |
| `residuals.rs`                        | the seven ways a grid's residuals are kept                                                                                  |
| `summary.rs`                          | a block's `Summary`, its exact sum and increase, `signed_least` and `signed_greatest`                                       |
| `exact.rs`                            | `Exact`: a 35-word fixed-point sum of floats, rounded once, with canonical bytes                                            |
| `grid.rs`                             | `Bin`: exponential grid intervals at schemas 0 to 3, their bounds and labels                                                |
| `spread.rs`                           | `Spread`: a timer's bounds and intervals across a group, and the percentile ladder                                          |
| `rank.rs`                             | `Rank` (a percentile as an exact decimal) and `Tally` (a whole or unit count)                                               |
| `ladder.rs`                           | the packing units from 200 ms to a day: `unit_of`, `unit_start`, `unit_end`                                                 |
| `buckets.rs`                          | public `Buckets`, `exponential_buckets`; `Bounds`, `le` (JavaScript number text), `bound_of`, `bucket_of`                   |
| `instruments.rs`                      | public handles `Counter`, `Gauge`, `Timer`, `Histogram`, `GaugeFunc`, `Builder`, `Timing`; instrument opening and checks    |
| `totals.rs`                           | the in-memory totals: `Totals`, `Instrument`, `Slot`, runs, grid intervals, reader gauges, `collect` and `settle`           |
| `flush.rs`                            | the totals write every 15 seconds: one savepoint per slot, zero placement                                                   |
| `recorder.rs`                         | the `metrics` crate's recorder over the handles                                                                             |
| `timer.rs`                            | a timer's parts `_count`, `_sum`, `_max`, `_bucket`; `read_as`, `wanted`                                                    |
| `ingest.rs`                           | `ingest`: gather, bounds, `batch`, the `series_state` row (`State`), `store`, head merge                                    |
| `publish.rs`                          | publication of packed groups in a savepoint per series; merging groups; `seal`                                              |
| `directory.rs`                        | a `Group`, its `Block`s, the directory bytes and checksum                                                                   |
| `pack.rs`                             | packing: candidate heads cut to complete units, encoded outside the writer                                                  |
| `retention.rs`                        | expiry: due series, expiring heads and blocks, `reclaim` of a series left with nothing                                      |
| `maintain.rs`                         | public `Maintenance`, `maintain(store)`, `Engine::pass`                                                                     |
| `head.rs`                             | a series' head: chunks of 240, `parse`, `decode`, `encode`, `merge`                                                         |
| `delete.rs`                           | `Metrics::delete` of one exact series and its groups                                                                        |
| `damage.rs`                           | public `Damage`, `Metrics::damaged`, `Engine::suspend`, `met`                                                               |
| `describe.rs`                         | `Metrics::describe`, `description`, `Description`                                                                           |
| `listing.rs`                          | `names`, `label_names`, `label_values` as pages (`List<P>`)                                                                 |
| `query.rs`                            | public `Query`, `Condition`, `Not`, `Prefix`, `Values`; `Asked` and the query checks                                        |
| `read.rs`                             | `Engine::read`: decoding a snapshot into series inside their windows                                                        |
| `snapshot.rs`                         | the one read transaction: `take`, `Reading`, `Window`, `Taken`, `Part`, `decode_block`                                      |
| `matching.rs`                         | series by postings: `find`, `sets`, `series_of`, `labelled`                                                                 |
| `latest.rs`                           | public `Latest`; `Engine::latest`                                                                                           |
| `explain.rs`                          | public `Plan`, `Exceeds`; `Engine::explain`                                                                                 |
| `aggregate.rs`                        | public `Op`, `Aggregate`, `Bucket`, `Value`; `Shape`: buckets, groups, what can be taken whole                              |
| `counting.rs`                         | `Engine::aggregate`: fold of each series into buckets, joins, groups                                                        |
| `bucket.rs`                           | `Open` (one series' bucket) and `Joined` (a group's bucket), with their exact sums                                          |
| `remote.rs`                           | wire sessions: `Metrics::remote`, `Remote::apply`, batch types, `measures`                                                  |
| `fuzzing.rs`                          | `runs` and `rows`, the fuzz entry points, and their seed tests                                                              |
| `migrations/0001_schema.sql`          | the `metrics.db` schema, one migration until v0.1.0                                                                         |
| `*_tests.rs` (21 files), `fixture.rs` | behaviour tests beside their modules; the fixture builds a store with a fake clock                                          |

## Types and functions

Signatures are as written. `path:line` is relative to `crates/tinystore/src`.

### The public handle and inputs

- `Metrics` (`mod.rs:106`), `{ engine: Arc<Engine> }`, clones cheaply. `ingest(&self, series: &[Series]) -> Result<()>` (`mod.rs:122`); `query(&self) -> Query` (`mod.rs:128`). `Store::metrics(&self) -> Result<Metrics>` (`mod.rs:99`) opens the engine on first call.
- `Metrics::counter(&self, name) -> Builder<Counter>` (`instruments.rs:99`), `gauge` (`:104`), `gauge_func<R: Reading>(&self, name, read) -> Builder<GaugeFunc>` (`:111`), `timer` (`:123`), `histogram` (`:128`), `flush(&self) -> Result<()>` (`:134`).
- `Metrics::names(&self) -> List<NamePage>` (`listing.rs:133`), `label_names(&self, name) -> List<LabelPage>` (`:138`), `label_values(&self, name, label) -> List<ValuePage>` (`:143`).
- `Metrics::describe(&self, name, Description) -> Result<()>` (`describe.rs:41`), `description(&self, name) -> Result<Description>` (`:48`).
- `Metrics::delete<K, V>(&self, name, labels) -> Result<bool>` (`delete.rs:50`), `damaged(&self) -> Result<Vec<Damage>>` (`damage.rs:59`), `recorder(&self) -> Recorder` (`recorder.rs:76`).
- `Series` (`series.rs:64`): `{ name, kind, labels, samples, keep }`. Constructors `gauge`, `counter`, `histogram(name)` (`:73`, `:77`, `:84`); builders `label(name, value)` (`:94`), `sample(at, value)` (`:99`), `keep(Duration)` (`:107`); getters `name`, `kind`, `labels`, `samples`.
- `Query` (`query.rs:132`): `{ engine, name, conditions, since, from, to, every, by, without, estimate }`. Builders `name` (`:192`), `filter(label, Into<Condition>)` (`:199`), `since` (`:205`), `from` (`:211`), `to` (`:218`), `every` (`:226`), `by(&[&str])` (`:234`), `without` (`:241`), `estimate` (`:249`). Calls `read(&self) -> Result<Vec<Series>>` (`:257`), `aggregate(&self, op: Op) -> Result<Vec<Aggregate>>` (`:268`), `latest(&self) -> Result<Vec<Latest>>` (`:276`), `explain(&self, op: impl Into<Option<Op>>) -> Result<Plan>` (`:296`).
- `Condition` (`query.rs:40`): `OneOf(Vec<String>)`, `NoneOf(Vec<String>)`, `Prefix(String)`. Helpers `Not<T>` (`:52`), `Prefix<T>` (`:56`) and the trait `Values` (`:60`).
- Instrument handles (`instruments.rs`): `Builder<T>` (`:68`) with `help`, `keep`, `unit`, `buckets`, `labels`, `open`. `Counter` (`:362`): `with(&self, labels)`, `inc`, `add(&self, f64)`. `Gauge` (`:399`): `with`, `set(f64)`, `add(f64)`, `inc`, `dec`. `Timer` (`:444`): `with`, `record(Duration)`, `start() -> Timing` (`:465`), `measure(work) -> T` (`:470`). `Histogram` (`:491`): `with`, `record(f64)`. `GaugeFunc` (`:515`), `Timing` (`:478`) records on drop. `Reading` (`:49`) is the gauge-function return trait.
- Buckets: `Buckets` (`buckets.rs:35`): `Bounds(Vec<f64>)` or `Exponential`. `exponential_buckets(start, factor, count) -> Vec<f64>` (`:145`).
- Results: `Aggregate` (`aggregate.rs:121`) `{ name, labels, buckets }`; `Bucket` (`:134`) `{ at, value, samples, resets, gap, partial }`; `Value` (`:160`) `Exact(f64)` or `Between { lower, upper, estimate }`; `Op` (`:54`) with `Percentile(f64)`; `Latest` (`latest.rs:22`); `Plan` (`explain.rs:23`) `{ series, bytes, decoded, exceeds }`; `Exceeds` (`:39`).
- Listing: `List<P>` (`listing.rs:109`) with `prefix`, `after`, `limit`, `page`; `NameInfo` (`:60`), `NamePage`, `LabelPage`, `ValuePage`. `Description` (`describe.rs:31`) `{ unit, help }`. `Damage` (`damage.rs:41`) `{ name, labels, error }`. `Maintenance` (`maintain.rs:12`) and `maintain(store: &Store) -> Result<Maintenance>` (`:28`).
- Wire (`remote.rs`, crate-visible): `Metrics::remote(&self, id, after) -> (Remote, Ack)` (`:126`); `Remote::apply(&mut self, Batch) -> Result<Ack>` (`:166`), `ack` (`:159`).

### The engine

- `Engine` (`engine.rs:43`), crate-visible: `file: File` (metrics.db), `memory: Arc<Memory>`, `clock`, `names: Names`, `codecs: Codecs`, `maintaining: Mutex<()>` (one pass or delete at a time), `pack_cursor: AtomicI64` (round robin over ready series), `wake: Mutex<Option<Wake>>`, `totals: Arc<Totals>`, `writing: Mutex<()>` (one totals write at a time), `sessions` (wire), `closed: AtomicBool`, `_claim: Claim`.
- `Engine::of(store: &Store) -> Result<Arc<Engine>>` (`:98`): claims `metrics.db`, opens it with `Durability::Os` unless the store says, migrates `MIGRATIONS` (`:28`), reads the names, and on a home (not a copy) registers the two periodic tasks.
- `now(&self) -> i64` (`:139`), `wake(&self)` (`:144`), `maintain_in_background` (`:151`).
- The `crate::engine::Engine` trait: `close` (`:70`), `snapshot(&self, into) -> Result<Vec<Copied>>` (`:81`), `applied(&self, name)` (`:90`).
- Helpers: `execute` (`:162`), `query_one` (`:168`), `lock` (`:173`).

### Names and series identity

- `Kept` (`labels.rs:40`): sorted `(label, value)` pairs with `__name__` among them. `of(name, labels) -> Result<Kept>` (`:45`), `held` (`:71`), `overflow(name)` (`:86`), `derived(&self, name, more)` (`:93`), `read(pairs)` (`:104`), `identity(&self) -> [u8; 32]` (`:160`), `pairs`, `name`, `labels`, `bytes`. `format` (`:181`), `encode_ids` (`:210`), `decode_ids` (`:222`).
- `registry::resolve(tx, batch) -> Result<(i64, bool)>` (`registry.rs:38`): finds the series by identity or `register` (`:57`), which also calls `settle_kind` (`:86`) and `pair` (`:101`). `MOST_SERIES` 100,000 (`:19`).
- `Names` (`names.rs:44`): `known: Mutex<HashMap<String, Name>>`; `Name { id, keep, said }` (`:27`). `read(file)` (`:71`), `read_again` (`:86`), `get(name)` (`:93`), `settle(file, wanted) -> Result<HashMap<String, Name>>` (`:100`, writes through `write` at `:161`), `describe(file, name, unit, help)` (`:122`). `changes` (`:138`) refuses a keep another than one said while open. `checked_keep` (`:186`), `millis` (`:194`), `span` (`:199`). `KEEP` 30 days (`:21`).

### Ingest

- `Batch` (`ingest.rs:45`): `{ kept, identity, kind, name (names.id), keep (ms), points }`; `Gathered` (`:57`).
- `State` (`:211`): `{ sealed_before, version, oldest, max_seen, ready, due, failure, extent, head }`. `State::read(tx, id)` (`:250`), `accepts(&self, points)` (`:282`).
- `Engine::ingest(&self, series) -> Result<()>` (`:66`); `write` (`:83`); `gather` (`:101`); `bounded` (`:141`); `wanted_names` (`:155`); `batch(series, names, now)` (`:172`); `ordered` (`:192`); `write_series` (`:301`); `store(tx, zstd, id, state, batch) -> Result<bool>` (`:309`); `next_head` (`:335`); `ready(extent, max_seen) -> bool` (`:355`).
- Bounds: 10,000 samples and 4 MiB per call (`:35-36`); `SAMPLE_BYTES` 16 (`:38`); `PATIENCE` 10 s (`:40`).

### Heads, runs, clocks, directories, values

- `head.rs`: `Extent { count, start, end }` (`:34`), `Chunk<'a> { head, body, stored }` (`:51`), `parse(series, extent, bytes) -> Result<Vec<Chunk>>` (`:67`, the one reader of the layout; `chunks_of` `:72`, `read_chunk` `:106`), `decode(zstd, chunks, from, to, out)` (`:124`), `samples_within` (`:132`), `kept_before` (`:144`), `encode(zstd, series, kept, points) -> Result<Vec<u8>>` (`:156`), `merge(existing, incoming)` (`:194`). `MOST_SAMPLES` 16,384 (`:23`), `MOST_BYTES` 1 MiB (`:25`).
- `codec.rs`: `Point { at, value }` (`:75`), `Head { start, end, count, first }` (`:83`), `Head::key` (`:97`), `Head::step` (`:108`). `Codecs` (`:132`): `take` (`:140`), `give_back` (`:145`), `rest` (`:153`). `encode(zstd, points) -> Result<(Head, Vec<u8>)>` (`:160`), `decode(zstd, head, body, out) -> Result<()>` (`:184`), `encode_values_alone(zstd, &[f64]) -> Result<Vec<u8>>` (`:221`), `decode_values_alone` (`:233`). Internal: `envelope` (`:254`), `stream_of` (`:277`), `encode_times` (`:292`), `decode_times` (`:318`), `encode_values` (`:359`), `encode_integers` (`:414`), `encode_decimals` (`:422`), `exact_scale` (`:443`), `pack_words` (`:479`), `decode_integers` (`:505`), `encode_xor` (`:566`), `decode_xor` (`:595`). `MOST_SAMPLES` 240 (`:39`).
- `clock.rs`: `Times { start, end, count, steps }` (`:41`), `Times::of(points)` (`:50`), `walk` (`:57`), `fill` (`:94`). `encode(blocks) -> Vec<u8>` (`:195`), `decode(body) -> Result<Vec<Times>>` (`:210`), `hold(conn, body) -> Result<i64>` (`:260`), `let_go(conn, id)` (`:278`), `load(conn, id, room)` (`:286`), `steps_of` (`:150`). `MOST_BLOCKS` 32 (`:30`), `MOST_BYTES` 65,536 (`:28`).
- `directory.rs`: `Block { times, first, summary, body_len, payload, body }` (`:45`), `Group { series, start, end, clock, live: u32, blocks }` (`:64`): `is_live(slot)` (`:75`), `checksum` (`:85`), `entries` (`:94`), `encode(zstd) -> Result<Vec<u8>>` (`:101`), `decode(zstd, row, clock) -> Result<Group>` (`:127`, the inner `decoded` at `:143`). `Row` (`:135`). `put_entry` (`:200`), `read_entry` (`:236`), `predictions` (`:196`). `INLINE` 16, `MOST_BYTES` 8192, `MOST_ENTRIES` 8064, `MOST_BODY` 8200 (`:30-38`).
- `values.rs`: `encode(zstd, points, times, hint) -> Result<(Option<Vec<u8>>, i64)>` (`:43`); `decode(zstd, first, times, body, run)` (`:70`); `checksum_of` (`:96`); `changes` (`:117`), `change_candidate` (`:127`), `change_integer` (`:156`), `read_changes` (`:171`); `grid` (`:227`), `read_grid` (`:254`). Hints `UNTRIED` −2 and `NO_GRID` −1 (`:33-35`).
- `residuals.rs`: `encode(zstd, &[i64]) -> Result<Vec<u8>>` (`:34`), `decode(zstd, bytes, count) -> Result<Vec<i64>>` (`:79`).
- `summary.rs`: `Summary` (`:13`) `{ last, min, max, sum, increase, resets: u16, valid, exact: Option<Sums> }`; `summarize(points, kind) -> Summary` (`:36`); `exact` (`:75`); `signed_least` (`:113`), `signed_greatest` (`:118`).
- `exact.rs`: `Exact([u64; 35])` (`:32`). `add_float` (`:57`), `sub_float` (`:68`), `of_whole` (`:73`), `whole` (`:80`), `times` (`:90`), `add` (`:103`), `sub` (`:112`), `round` (`:177`), `divided` (`:182`), `scaled(factor, divisor)` (`:188`), `put(out)` (`:207`), `read(reader, most_bits)` (`:221`). `BLOCK_BITS` 2106 (`:28`).
- `pack.rs`: `Candidate` (`:42`), `Staged { candidate, group, scale, left }` (`:56`), `Packed` (`:73`), `Engine::pack(now) -> Result<(Packed, bool)>` (`:95`); `ready_series` (`:118`), `stage` (`:136`), `candidate` (`:152`), `unready` (`:169`), `read_candidate` (`:186`), `complete_units` (`:218`), `encode(zstd, candidate) -> Result<Staged>` (`:229`), `cut` (`:276`), `mask(count) -> u32` (`:283`). `BATCH_SERIES` 8 (`:34`).

### Publication, expiry, deletion, damage

- `publish.rs`: `Engine::publish(staged, packed)` (`:55`), `publish_isolated` (`:79`), `publish_series` (`:107`), `merge_before` (`:136`), `group_row` (`:169`), `read_group` (`:188`), `give_payloads` (`:195`), `seal` (`:216`), `head_row` (`:250`), `without` (`:267`), `due` (`:290`), `oldest_block` (`:296`), `earlier` (`:304`).
- `retention.rs`: `PASS_SERIES` 64 (`:25`); `Due { id, cutoff, keep }` (`:29`); `Expired` (`:37`); `Engine::due(now)` (`:65`), `expire(due)` (`:82`), `expire_series` (`:105`), `expire_blocks` (`:146`), `expires(at, keep)` (`:182`), `reclaim(tx, id)` (`:233`), `series_row` (`:257`), `unlabel` (`:267`).
- `delete.rs`: `Metrics::delete` (`:50`), `Engine::delete` (`:69`, under `maintaining`), `remove` (`:91`), `remove_groups` (`:108`).
- `damage.rs`: `Metrics::damaged` (`:59`), `Engine::suspend(id, failure) -> Result<u64>` (`:67`), `met(found, error) -> Error` (`:83`), `damaged` (`:92`). `MOST_DAMAGED` 1000 (`:28`).

### Reads

- `snapshot.rs`: `Want` (`:40`): `Samples`, `Buckets(&Shape)`, `Newest`. `Window { from, to, cutoff }` (`:53`). `Taken { found, window, trimmed, blocks: Vec<Part>, head: Option<TakenHead> }` (`:65`); `Part { block, whole }` (`:78`); `TakenHead { extent, bytes, from }` (`:86`). `Engine::take(asked, want, budget) -> Result<Vec<Taken>>` (`:131`). `Reading` (`:152`): `series` (`:169`), `fill` (`:190`), `state` (`:216`), `head` (`:238`), `blocks` (`:261`), `newest_block` (`:290`), `part` (`:306`), `group_rows` (`:320`), `clock` (`:338`), `payload` (`:352`). `Taken::decode_head` (`:394`), `decode_block(zstd, block, out)` (`:403`), `from_the_chunk_before` (`:372`), `from_the_newest_chunk` (`:386`).
- `matching.rs`: `Found { id, kind, kept }` (`:24`); `find(conn, asked, budget) -> Result<Vec<Found>>` (`:46`); `sets` (`:54`), `pairs` (`:91`), `membership` (`:102`), `series_of` (`:127`), `labelled` (`:157`).
- `read.rs`: `Engine::read(asked) -> Result<Vec<Series>>` (`:23`), `answer` (`:36`), `in_order` (`:55`), `within` (`:63`). `SAMPLE_HELD` 32 (`:18`), `PATIENCE` (`:20`).
- `latest.rs`: `Engine::latest(asked)` (`:30`), `newest_of_each` (`:42`), `newest(zstd, series, points)` (`:60`).
- `explain.rs`: `Engine::explain(asked, shape) -> Result<Plan>` (`:51`).
- `query.rs`: `Asked { name, conditions, from, to, now }` (`:164`); `Query::asked` (`:328`); `check(label, condition)` (`:365`). `MOST_VALUES` 1000 (`:35`).
- `budget.rs`: `Budget` (`:28`) `{ series, bytes, decoded, answer, planning, passed }`; `planning()` (`:44`), `take_series` (`:64`), `take_bytes` (`:69`), `take_decoded` (`:80`), `take_answer` (`:85`), `take` (`:92`). Bounds `SERIES` 1000, `BYTES` 16 MiB, `DECODED` 1,048,576, `ANSWER` 100,000 (`:16-24`).
- `listing.rs`: `Engine::names` (`:254`), `label_names` (`:281`), `label_values` (`:301`); `paged` (`:206`), `name_info` (`:324`). `PAGE` 1000, `MOST_PAGE` 10,000 (`:38-39`).
- `timer.rs`: `Part` (`:26`): `Own`, `Count`, `Sum`, `Longest`, `Buckets`; `Part::of(series, name)` (`:49`); `read_as(conn, asked, want)` (`:63`); `wanted` (`:94`).

### Aggregation

- `aggregate.rs`: `Op` (`:54`): `Count`, `Sum`, `Avg`, `Min`, `Max`, `Increase`, `Rate`, `Delta`, `First`, `Last`, `Percentile(f64)`. `Op::is_of(kind)` (`:86`). `Asking` (`:200`). `Shape` (`:211`) `{ op, rank, every: Option<i64>, grouping, name, estimate }`; `Shape::of(op, asking) -> Result<Shape>` (`:222`); `series_op` (`:269`); `spreads` (`:280`); `steps` (`:286`); `holds(op, block, window) -> bool` (`:293`); `check` (`:300`); `group_of` (`:318`); `order_of` (`:346`); `bucket_of` (`:358`); `span` (`:367`); `cuts` (`:381`); `gap` (`:390`).
- `counting.rs`: `Engine::aggregate(asked, shape)` (`:34`); `Counting` (`:55`): `groups` (`:69`), `group` (`:88`), `series` (`:102`), `join` (`:124`). `Joining` (`:142`) `{ shape, joined: BTreeMap<i64, Joined>, part, counts, member, infinity }`: `begin` (`:179`), `holds` (`:205`), `join` (`:211`), `answer` (`:237`). `Counts` (`:158`): `AtMost(f64)`, `Within(Bin)`. `Fold` (`:248`): `new` (`:272`), `sample` (`:290`), `block` (`:315`), `follows` (`:330`), `check` (`:340`), `reach` (`:353`), `enter` (`:364`), `close` (`:388`). `BUCKET_HELD` 512 (`:31`).
- `bucket.rs`: `Open` (`:43`) `{ at, start, end, samples, resets, least, greatest, first, last, exact, values, before, gap, partial }`: `new` (`:66`), `step_from` (`:86`), `counted` (`:91`), `add(value, op)` (`:96`), `add_block(block, op) -> Result<()>` (`:112`), `widen` (`:136`), `step` (`:147`), `total(op)` (`:158`). `Joined` (`:187`) `{ start, end, samples, resets, least, greatest, alone, exact, series, gap, partial, values, timer, sum, longest, spread }`: `over(bucket)` (`:213`), `join(bucket, op, part) -> usize` (`:236`), `join_infinity` (`:280`), `join_bound` (`:296`), `join_bin` (`:306`), `answer(at, shape) -> Result<Option<Bucket>>` (`:322`), `value` (`:338`), `timed` (`:354`), `ranked` (`:375`), `per_second` (`:395`). `read(bytes)` (`:178`), `count_of` (`:402`), `tally_count` (`:406`).
- `spread.rs`: `Spread` (`:33`) `{ bounds: BTreeMap<u64, Held>, members, bins: BTreeMap<Bin, Tally> }`: `add_infinity` (`:60`), `add_bound` (`:66`), `add_bin` (`:76`), `answer(rank, estimate) -> Option<(Value, Tally)>` (`:84`), `ladder` (`:100`), `merged_bins` (`:128`); `interpolate` (`:175`). `ENTRY_HELD` 64 (`:29`).
- `rank.rs`: `Rank` (`:16`): `of(percent) -> Result<Rank>` (`:24`), `position(count)` (`:42`), `reached(count, total)` (`:49`), `approximately` (`:59`). `Tally` (`:67`) `Whole(u64) | Units(Box<Exact>)`: `add` (`:79`), `add_tally` (`:91`), `exact` (`:95`), `is_zero` (`:102`), `round` (`:110`).
- `grid.rs`: `Bin` (`:39`) `{ Zero, At { schema, index } }`: `of(value, schema)` (`:53`), `at(coarser)` (`:66`), `bounds` (`:85`), `label` (`:95`), `parse` (`:103`). `FINEST` 3 (`:21`). `lowest` (`:118`), `upper` (`:124`), `split` (`:133`), `times_two_to` (`:142`).
- `ladder.rs`: `UNITS` from 200 ms to one day (`:27-50`); `unit_of(count, start, end) -> i64` (`:56`), `unit_start` (`:64`), `unit_end` (`:69`).

### Totals and instruments (in memory, written by `flush`)

- `Totals` (`totals.rs:610`) `{ registry: Mutex<Registry>, described: Mutex<BTreeMap<String, Told>>, last_write: AtomicI64, next_owner }`: `new(started)` (`:635`), `instrument(name, form, bounds) -> Result<Arc<Instrument>>` (`:647`), `reader(name, labels, read)` (`:672`), `describe(name, Told)` (`:691`), `take_descriptions` (`:699`), `give_back_descriptions` (`:704`), `connect` (`:721`), `collect(now) -> Vec<Planned>` (`:731`), `settle(planned, outcomes)` (`:760`), `leave(owner)` (`:796`). `Registry` (`:624`) `{ instruments, readers, writers }`; `claim` (`:809`).
- `Instrument` (`:389`) `{ name, form, bounds, sets: Mutex<Sets>, said_overflow, said_labels }`: `new` (`:409`), `base` (`:421`), `with(parent, more)` (`:428`), `slot(labels)` (`:444`), `overflowed` (`:472`), `overflow` (`:477`), `made` (`:492`), `slots` (`:511`), `free(ended)` (`:519`).
- `Slot` (`:107`) `{ kept, series: Vec<Arc<Written>>, pending: AtomicU64, sent, absolute, owner, measured: Option<Mutex<Measured>>, detached, said, run: Mutex<Run> }`: `add(n) -> bool` (`:300`), `advance_to` (`:308`), `set` (`:314`), `shift` (`:321`), `measure(value, bounds)` (`:330`), `merge(measures)` (`:347`), `interval(bin)` (`:368`), `refuse(why)` (`:380`).
- `Run` (`:173`) `{ live, zero, total, count, sum, buckets, bins: Bins, active_at, refusal }`; `Bins` (`:190`) with `count` (`:219`), `past_bound` (`:244`), `lower` (`:252`), `written` (`:264`); `Counted` (`:205`); `Measured` (`:148`) with `take` (`:162`).
- `Form` (`:46`): `Counter`, `Gauge`, `Timer`, `Histogram`; `written(name, buckets) -> Vec<(String, Kind)>` (`:71`).
- `Told` (`:576`) `{ unit, help, buckets }`; `Planned` (`:584`) `{ slot, values, longest }`; `Value` (`:594`) `{ written, zero, value }`; `Outcome` (`:602`) `Written`, `Refused(Error)`, `Failed`; `Connection` (`:942`), whose drop unsets its gauges; `Reader` (`:536`) with `read` (`:547`).
- `instruments.rs`: `opened` (`:170`); `open_instrument<T>(&self, builder)` (`:283`); `check_kinds` (`:307`); `describe_written` (`:330`); `check_description` (`:350`); `open_declared` (`:271`, wire).
- Constants: `IDLE` one hour (`totals.rs:38`), `MOST_SETS` 2000 (`:35`), `LOCAL` and `NOBODY` (`:40-42`); `MOST_UNIT` 32 and `MOST_HELP` 1024 (`instruments.rs:40-41`).

### The totals write

- `flush.rs`: `Engine::write_totals()` (`:59`), `job` (`:77`), `write_jobs` (`:92`), `write_chunk` (`:131`), `write_slot(tx, zstd, samples, now, ready)` (`:169`), `refuses_the_series` (`:192`), `write_sample` (`:199`), `place(points, newest)` (`:230`). `SLOTS_A_WRITE` 256 (`:33`), `SAMPLE_BYTES` 64 (`:36`).

### Wire sessions

- `remote.rs`: `Sessions` (`:34`), `Session` (`:41`), `Declared` (`:50`), `Set` (`:64`), `Change` (`:73`), `Batch` (`:90`), `Ack` (`:102`), `Remote` (`:110`): `apply` (`:166`), `declare` (`:194`), `label` (`:218`), `slot_of` (`:241`), `change` (`:250`). `measures(bounds, change)` (`:282`). `FORGET` one hour (`:30`).

## How a write goes

### `ingest` (`mod.rs:122`)

1. `Engine::ingest` (`ingest.rs:66`) reads `now` (`engine.rs:139`).
2. `gather` (`ingest.rs:101`): per series, `bounded` (`:141`) writes a histogram's `le` as `le()` of its bound, `Kept::of` (`labels.rs:45`) refuses `__` labels and bad names, `checked_keep` (`names.rs:186`) checks the keep, and the call is bounded at 10,000 samples and 4 MiB. Samples are grouped by `Kept::identity()`.
3. `memory.reserve(bytes, "metrics: an ingest", PATIENCE)` (`:69`).
4. `names.settle(&file, &wanted_names(..))` (`names.rs:100`): cache checks in `changes` (`:138`), then one committed `write` (`:161`) that creates new names and moves keeps. This commit happens before step 5.
5. `batch(series, &names, now)` (`ingest.rs:172`): TooOld below `now - keep`, TooNew above `now + AHEAD` (10 minutes, `engine.rs:41`); `ordered` (`:192`) sorts, and of equal times keeps the later.
6. `Engine::write` (`ingest.rs:83`) runs one `File::write` over all batches. Each `write_series` (`:301`) calls `registry::resolve` (`registry.rs:38`; `register` `:57` makes the dictionary pairs, postings, name labels, the `series_state` row and the count), then `State::read` (`ingest.rs:250`), then `store` (`:309`). `store` runs `accepts` (`:282`), then `next_head` (`:335`: `head::parse`, `kept_before`, decode from the first touched chunk, `merge`, `head::encode`), then `ready` (`:355`). It rewrites only the `series_state` columns that changed (`:317-324`), then `SAVE_HEAD`, `SET_OLDEST` if earlier, and `SET_NEWEST` on the name.
7. `Engine::write` returns whether a series now holds a block's worth, and `wake` (`engine.rs:144`) asks maintenance to run soon.

### The totals write (`engine.rs:131`, or `flush`, `close`, `snapshot`)

1. `write_totals` (`flush.rs:59`) holds `writing` (`engine.rs:58`).
2. `Totals::collect(now)` (`totals.rs:731`): readers run first (`Reader::read`, `:547`, under `catch_unwind`). Then each slot: `gauge` (`:828`), `counted` (`:839`) or `measured` (`:860`) takes the pending add or the measurements into the run's totals. `begin` (`:893`) starts a run with `zero` set to the previous write's time. `end_if_idle` (`:905`) ends runs idle for an hour. `free` (`:519`) drops ended slots that no handle holds.
3. `take_descriptions` (`:699`) gives the units, helps and bounds for the first transaction.
4. `job` (`flush.rs:77`) turns each value into a `Sample` with the name's id and keep. `write_jobs` (`:92`) makes transactions of 256 slots, and `write_chunk` (`:131`) reserves memory and opens `file.write`.
5. `write_slot` (`:169`) runs one savepoint per slot. `write_sample` (`:199`) places the zero and the value (`place`, `:230`), then `resolve`, `State::read` and `store`, as in ingest.
6. `Totals::settle` (`totals.rs:760`) records `Written`, `Refused` (logged once per slot), or `Failed` (the longest is given back and the descriptions are restored).

### The maintenance pass (`engine.rs:126`, or `maintain(store)`)

1. `maintain_in_background` (`engine.rs:151`) calls `pass` (`maintain.rs:46`) under `maintaining`.
2. `due(now)` (`retention.rs:65`) lists up to 64 series whose `due` is at or before now (index `series_due`).
3. `expire(due)` (`:82`) runs in one write: `expire_series` (`:105`) drops samples before the cutoff from the head, `expire_blocks` (`:146`) drops whole blocks and their payloads and removes groups that hold no live block, and `reclaim` (`:233`) removes a series left with nothing. `SET_DUE` writes the next due time.
4. `pack(now)` (`pack.rs:95`): `ready_series` (`:118`) walks ready series round-robin. `stage` (`:136`) calls `candidate` (`:152`), which reads the row in a snapshot, then decodes the head outside it. `complete_units` (`:218`) keeps samples before the watermark in complete units. `encode` (`:229`) cuts runs of up to 240 (`cut`, `:276`), then calls `values::encode`, `summarize` and `Times::of`. It bounds a group at 32 blocks and the clock and directory sizes.
5. `publish` (`publish.rs:55`) writes up to eight series per transaction. `publish_isolated` (`:79`) gives each series a savepoint. `publish_series` (`:107`) checks the version (conflict if it moved), `merge_before` (`:136`) takes in earlier groups that fit, `clock::hold` (`clock.rs:260`), `give_payloads` (`:195`), `INSERT_GROUP`, then `seal` (`:216`). `seal` removes the packed samples from the head (`without`, `:267`, checks them bit for bit) and runs `SEAL`, which moves `sealed_before`, `ready` and `due`.
6. A Corrupt or Limit error suspends that series (`publish.rs:94-99`).
7. `codecs.rest()` (`codec.rs:153`) releases pooled zstd contexts at the end of each pass.

## How a read goes

### `read` (`query.rs:257`)

1. `Query::read` calls `plain("read")` (`:318`), which refuses aggregate-only options, and `asked()` (`:328`). `asked` fixes the range `[from, to)` (default end `now + 1 ms`) and checks conditions with `check` (`:365`).
2. `Engine::read` (`read.rs:23`) calls `Engine::take(asked, Want::Samples, budget)` (`snapshot.rs:131`) inside one `file.read`:
   a. `timer::read_as` (`timer.rs:63`) rewrites a timer's name to its parts.
   b. `matching::find` (`matching.rs:46`): `sets` (`:54`) orders the postings sets by size; `series_of` (`:127`) joins postings and applies the `NoneOf` sets with `not exists`; `labelled` (`:157`) reads the labels from the dictionary in one statement.
   c. For each series, `Reading::series` (`snapshot.rs:169`) sets the cutoff to `now - keep`, the window to `[max(from, cutoff), to)` (`:172`), and calls `fill` (`:190`). `state` (`:216`) reads one row with the head bytes if they fit. `head` (`:238`) takes the head bytes and the decode start. `blocks` (`:261`) reads `GROUPS` rows, decodes each directory (`Group::decode`, `directory.rs:127`), reads the clock (`clock`, `:338`) and keeps live slots. `part` (`:306`) fetches payload bytes through `payload` (`:352`) unless the block is whole.
   d. A Corrupt error marks the series. It is suspended after the snapshot ends (`snapshot.rs:131-146`, `Engine::suspend` in `damage.rs:67`).
3. After the transaction, `answer` (`read.rs:36`) decodes each series: `decode_block` (`snapshot.rs:403`: `Times::fill`, then `values::decode`) and `Taken::decode_head` (`:394`). `in_order` (`read.rs:55`) checks the times. `within` (`read.rs:63`) keeps `[window.from, window.to)`, and `budget.take_answer` counts the answer.

### `aggregate` (`query.rs:268`)

1. `Shape::of` (`aggregate.rs:222`) checks the op, the bucket width (whole milliseconds) and the grouping.
2. `Engine::aggregate` (`counting.rs:34`) calls `take(asked, Want::Buckets(shape))`. A block inside one bucket and inside the range is whole when `Shape::holds` (`aggregate.rs:293`) allows it, and then answered from its summary. Other blocks are decoded.
3. `Counting::groups` (`counting.rs:69`) puts series into groups by `Shape::group_of` (`aggregate.rs:318`). `group` (`counting.rs:88`) sorts members by `order_of` (`aggregate.rs:346`, `+Inf` first). `series` (`counting.rs:102`) folds each series: `Fold::block` (`:315`) for whole blocks, `Fold::sample` (`:290`) otherwise. `enter` (`:364`) opens and closes buckets.
4. `Counting::join` (`:124`) calls `Joining::join` (`:211`), which calls `Joined::join` (`bucket.rs:236`) for own parts, `join_infinity` (`:280`), `join_bound` (`:296`) and `join_bin` (`:306`) for percentile spreads. `Joined::answer` (`:322`) rounds once (`Exact::round`, `scaled`).

### `latest` and `explain`

- `latest` (`latest.rs:30`) runs `take(Want::Newest)`, then `newest` (`:60`) per series.
- `explain` (`explain.rs:51`) runs `take` with `Budget::planning()` (`budget.rs:44`) and reports `Budget::passed`. It decodes no sample.

## On disk

One file, `metrics.db`, in the store's directory (`engine.rs:31`). Its schema is `migrations/0001_schema.sql`, and the schema is changed in place until v0.1.0.

| Table          | Columns, keys and what a row holds                                                                                                                                                                                                                                                                       |
|----------------|----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `store_state`  | one row (`id = 1`): `series_count`, `next_payload_id`                                                                                                                                                                                                                                                    |
| `names`        | `id`; `name` unique; `kind` in gauge, counter, histogram; `keep` in ms, null for 30 days; `buckets` text; `unit` (32 bytes at most); `help` (1024 at most); `newest`                                                                                                                                     |
| `series`       | `id` autoincrement; `identity` 32 bytes, unique (SHA-256 of the canonical pairs); `name` to `names.id`; `label_ids` blob (count, then gap-coded ids)                                                                                                                                                     |
| `label_values` | `id`; `name`, `value` unique together; `posting_count`                                                                                                                                                                                                                                                   |
| `postings`     | `(label_id, series_id)` primary key, without rowid, no foreign key                                                                                                                                                                                                                                       |
| `name_labels`  | `(name, label, value)` primary key, without rowid; `series` count; store labels left out                                                                                                                                                                                                                 |
| `series_state` | one row per series: `oldest`, `max_seen`, `sealed_before`, `version`, `ready`, `due`, `trimmed`, `scale` in −2..15, `head_count`, `head_start`, `head_end`, `failed_at`, `failure` (1024 characters at most). Indexes `series_ready`, `series_due`, `series_failed`, and `series_by_name (name, oldest)` |
| `heads`        | `series_id` primary key; `body` up to 1 MiB, a head (below)                                                                                                                                                                                                                                              |
| `clocks`       | `id`; `digest` unique (SHA-256); `refs`; `body` up to 64 KiB, a clock (below)                                                                                                                                                                                                                            |
| `groups`       | `id`; `series_id`; `start_ts`, `end_ts`; `clock`; `directory` up to 8192 bytes; unique `(series_id, start_ts)`                                                                                                                                                                                           |
| `payloads`     | `id`; `body` up to 8200 bytes, a block's values when they are too long to keep inline                                                                                                                                                                                                                    |

Formats, each with its version:
- Head, version 1 (`head.rs:3-5`): `1 | count | chunks | crc-32`. A chunk is `start | span | count | first value (8 bytes) | body length | body`. The checksum covers the series id and all before it.
- Clock, version 1 (`clock.rs:6-12`): `1 | blocks | per block: start | end − start | samples | steps length | steps | crc-32`. Steps are one of plain, runs or exceptions, or nothing when the block is evenly spaced.
- Directory, version 5 (`directory.rs:9`): `5 | blocks | live u32 | given u32 | way | entries | crc-32`. The way is 0 raw or 1 zstd. An entry is first value, flags, the summary floats that miss their prediction, resets, the exact sum and increase, body length, then the body or the payload id. The checksum covers the series, start, end and clock.
- Run body, version 1 (`codec.rs:1-8`): `1 | flags | times length u16 | times | values | crc-32`. The flags are the times way (0 even, 1 deltas, 2 changes), the values way shifted by 2, and bit 5 for zstd. The checksum covers the head key (start, end, count, first) and all before it.
- Block values (`values.rs:12-14`): `way | bytes | crc-32` with ordinary 0, changes 1 or grid 2 as the way. The checksum covers the block's start, end, count, first value and clock steps.
- Grid residuals (`residuals.rs:6-14`): one of seven ways, from zero to zstd-compressed varints.
- Exact sum (`exact.rs:204-215`): count of bytes, then zeros shifted by 1 with the sign bit, then the magnitude in big-endian bytes, with no spelling but the canonical one accepted.
- Label ids (`labels.rs:210`): count, then ids as gaps from the one before.
- Payload ids are never reused (`store_state.next_payload_id`, `publish.rs:195-211`).

Totals are not on disk until a write takes them. The names' `buckets` column is written with them and read by no production query (see the report).

## Threads and background work

- The engine starts no thread of its own. On a home file it registers two periodic tasks with the store's scheduler (`store.every`, `engine.rs:126-133`): maintenance every minute, and totals every 15 seconds. Each closure holds a `Weak<Engine>` and does nothing once the engine is gone. On a copy (`is_copy`) it registers none (`engine.rs:121-124`).
- `wake()` (`engine.rs:144`) asks maintenance to run at once. Ingest and the totals write call it when a series reports a ready block (`ingest.rs:75-77`, `flush.rs:123-125`).
- Locks:
  - `maintaining` (`engine.rs:50`) serialises a pass and a `delete` (`delete.rs:70`).
  - `writing` (`engine.rs:58`) serialises totals writes (`flush.rs:60`).
  - `names.known` (`names.rs:45`) is held across the names write (`names.rs:105`).
  - `Totals.registry` (`totals.rs:611`), `Instrument.sets` (`totals.rs:393`), `Slot.measured` (`totals.rs:124`) and `Slot.run` (`totals.rs:130`) are each held briefly.
  - `Slot.pending` is an atomic compare-and-swap loop (`totals.rs:915-927`), so a call never waits.
  - The zstd pool is `Mutex<Vec<Zstd>>` (`codec.rs:131`).
  - Wire sessions: `Sessions.known` (`remote.rs:35`) and each session's mutex (`remote.rs:41`), which `apply` holds for the whole batch (`remote.rs:166-189`).
- Gauge functions run on the writing thread under `catch_unwind` (`totals.rs:547-553`) and must not block (`instruments.rs:108-110`).
- Memory waits: `memory.reserve(..., PATIENCE)` with a 10-second patience runs before each ingest (`ingest.rs:69`), read (`read.rs:27`), aggregate (`counting.rs:37`), latest (`latest.rs:33`) and totals chunk (`flush.rs:138`).
- Stop and copy: `close` writes totals (unless a copy) and closes the file (`engine.rs:70-78`). `snapshot` writes totals and copies the file (`engine.rs:81-86`). Dropping the `Claim` releases the file name (`engine.rs:64`).

## Invariants

1. A sample is kept bit for bit: `-0`, NaN payloads and infinities come back unchanged in every value way and in summaries. Keepers: the round-trip checks in `codec.rs:160-219`, `binary.rs:26-39`, `exact.rs:221-253` and `summary.rs:113-120`. Tests: `codec_tests.rs:33,49`, `values_tests.rs:27,45`, `exact_tests.rs:77,93`, `summary.rs:146-150`.
2. A call's series and heads commit together. Keepers: `file.write` savepoints (`ingest.rs:83-96`, `flush.rs:169-188`). Test: `ingest_tests.rs:72`. The names do not (see report, finding 1).
3. No byte is decoded before its checksum: head (`head.rs:76-79`), clock (`clock.rs:218-221`), directory (`directory.rs:150-153`), run body (`codec.rs:192-195`), block values (`values.rs:78-81`). Tests: `fuzzing.rs:117-154` flip every byte and cut each seed.
4. A refusal names what failed, with the series' labels and sample time. Keepers: `ingest.rs:172-184`, `labels.rs:45-82`, `budget.rs:92-111`. Tests: `ingest_tests.rs:89`, `:137`, `:147`, `:162`.
5. Bounds per call and per store: 1,000 series per query, 16 MiB read, 1 Mi samples decoded, 100,000 answers (`budget.rs:16-24`). 10,000 samples and 4 MiB per ingest (`ingest.rs:35-36`). 100,000 series per store (`registry.rs:19`). 128 labels, 16 KiB of labels, 256-byte label names, 4 KiB values (`labels.rs:32-35`). 2000 sets per instrument (`totals.rs:35`). 32 blocks per group (`clock.rs:30`). 240 samples per run (`codec.rs:39`). 16,384 samples and 1 MiB per head (`head.rs:23-25`). Tests: `query_tests.rs:101`, `ingest_tests.rs:137,147`, `head_tests.rs:94`, `aggregate_tests.rs:366`, `pack_tests.rs:172`.
6. A name has one kind while it has series. The last series to go frees the kind (`registry.rs:5-7`, `settle_kind` at `:86-93`, `FREE_KIND` at `retention.rs:223-224`). Test: `ingest_tests.rs:102`.
7. A name's keep belongs to the name. A call that gives another keep while the store is open is refused (`names.rs:4-7`, `changes` at `:138-157`). Test: `ingest_tests.rs:115-134`, which does not check a refused first call (report, finding 17).
8. A sample outside `[now − keep, now + 10 min]` is refused TooOld or TooNew (`ingest.rs:172-184`, `engine.rs:41`). Test: `ingest_tests.rs:89`.
9. A read starts at `max(from, cutoff)`, so what a name keeps no longer is never returned even before expiry removes it (`snapshot.rs:171-172`, `read.rs:63-78`). Tests: `listing_tests.rs:71`, `maintain_tests.rs:7`.
10. The sealed frontier moves only inside publication (`seal`, `publish.rs:216-246`). Ingest refuses samples behind it (`ingest.rs:282-291`). Packing takes only samples before the newest time seen, in complete units (`pack.rs:218-224`). Test: `pack_tests.rs:112`.
11. A publication whose series moved since packing is dropped and tried again (`publish.rs:110-112`, `without` at `:267-285`). Test: `pack_tests.rs:218`.
12. A series whose bytes no longer read is suspended: it takes no samples, packing and expiry pass it by, and reads fail Corrupt until `delete` (`publish.rs:94-99`, `damage.rs:67-90`, the `failed_at is null` guard in `SUSPEND`). Tests: `damage_tests.rs:69,101,117`.
13. Expiry removes a block once its last sample is before the cutoff, and a group once it holds no live block (`retention.rs:146-178`). Tests: `pack_tests.rs:240`, `maintain_tests.rs:7,23`.
14. Payload ids are never given twice (`store_state.next_payload_id`, `publish.rs:195-211`).
15. Exact sums and increases exist only when every sample is finite and a counter's samples are not below zero (`summary.rs:52-53,81-83`). A whole block is used only when it has exact sums (`aggregate.rs:293-298`). Test: `aggregate_tests.rs:252`.
16. A percentile never answers from a whole block (`aggregate.rs:296-297`). A gauge's percentile is the sample at its nearest rank, exact (`bucket.rs:375-391`). Tests: `aggregate_tests.rs:388`, `timer_tests.rs:136`.
17. A counter's increase counts a reset as its new value, and a bucket's first step begins at the sample before it (`bucket.rs:147-155`, `counting.rs:361-391`). Tests: `aggregate_tests.rs:73,97,132`.
18. A counter's run begins with a zero written at the previous write, so a reset reads as one (`totals.rs:893-901`, `flush.rs:9-14`). Tests: `instruments_tests.rs:55,98,119,140`.
19. A call refuses what no aggregate could take (NaN, an infinity, a negative counter add) and changes nothing, saying once per slot (`instruments.rs:387-421,504-510`, `totals.rs:380-384`). Test: `instruments_tests.rs:306`.
20. A timer's count, sum, longest and buckets move together (`totals.rs:329-363`, under one lock; `flush.rs` savepoint per slot). Test: `remote_tests.rs:101`.
21. A maintenance pass and a totals write never run at once (`engine.rs:50,58`, `maintain.rs:47`, `flush.rs:60`).
22. A group's clock is held by each group that names it and let go with the last (`clock.rs:260-283`, `publish.rs:119-122`, `retention.rs:168`). Test: `pack_tests.rs:127`.
23. A histogram's `le` has one canonical spelling (`buckets.rs:152-177`, `ingest.rs:138-151`, `bound_of` at `buckets.rs:134`). Tests: `buckets.rs:183-206`, `ingest_tests.rs:28`.
24. A grid keeps at most `MOST_BOUNDS`, 128, intervals per set of labels. This does not hold at schema 0 (`totals.rs:219-220,252-261`; report, finding 4). Tests cover schemas above 0 only (`instruments_tests.rs:502`).
25. The engine imports no other engine (`engine_tests.rs:23`).

## Edges

- Store: `Store::metrics` (`mod.rs:99`) calls `Engine::of` through `store.engine(...)`. `Engine::of` uses `store.claim(FILE)` (`engine.rs:100`), `store.open_file` (`:103`), `store.durability()`, `store.memory()`, `store.clock()`, `store.every` (`:126`, `:131`), and `store.now()`. Root items used: `crate::engine::{Claim, Host, Wake}` and `copy_file` (`engine.rs:24,85`), `crate::schedule::Wake`, `crate::sqlite::{Config, File, Migration, Tx, TextBytes, prefix_end, sql_error}`, `crate::{Clock, Durability, Memory, Reservation, Result, Store, unix_millis, Error, ErrorKind}`, `crate::clock::from_unix_millis`, and `crate::compress::{varint, bits, checksum, frame}`.
- Backup and replication: `Engine::snapshot` writes totals and copies `metrics.db` (`engine.rs:81-86`). `Engine::applied` reads the names again once a copy's home commits (`engine.rs:90-92`).
- Wire (feature `wire`): `Metrics::remote` (`remote.rs:126`) serves client batches. Also `open_declared` (`instruments.rs:270-278`), `Totals::connect`, `Instrument::overflowed`, `Slot::merge`, and the `pub(crate) use remote::...` at `mod.rs:90-91`. The callers are in `crates/tinystore/src/wire`, which was not read.
- CLI and SDKs reach the engine through the `pub` functions in `mod.rs` and the handles. Their callers were not read (inferred).
- Other engines: none imported. Helpers that other engines also write are in the report (`span`, `gcd`, `civil_from_days`).
- The `metrics` crate's global recorder calls `Recorder` (`recorder.rs:195-222`).
