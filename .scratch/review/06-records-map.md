# records: map

As read at commit 3e5ab4b, 18 October 2026.

## What it is

Records keeps an application's logs and events: named streams of events in `records.db`, written whole, and read back by time and by what they hold (name, level, trace, fields, context, text). It also counts, polls, tails and repairs them: a head row or segment that no longer reads is recorded as damage and can be dropped. It stands on the root `engine` (Claim, Host, the Engine trait), `sqlite` (File, Config, Migration), `store` (weak handle, memory budget, durability), `compress` (zstd, bit packing, rice codes, varints, CRC-32) and `console` (line printing and JSON object parsing; console is not an engine).

## Files

| File                       | What it holds                                                                                  |
|----------------------------|------------------------------------------------------------------------------------------------|
| mod.rs                     | module doc; `Store::logger`, `Store::events`, `Store::all_events`; public re-exports           |
| engine.rs                  | `Records`: the file, the stream map, open and keep rules, the `Engine` impl, stream names      |
| events.rs                  | appends: `Events`, `EventsBuilder`, `EventCall`, `AllEvents`; check, window, lateness, rows    |
| event.rs                   | public `Event`, `Level`, `Fields`, `NewEvent`, `TraceId`, `SpanId`; internal `Kept`, `weight`  |
| logger.rs                  | `LoggerBuilder`: buffer size, keep, and the `tracing` layer                                    |
| buffer.rs                  | `Held` and `Buffer`: lines waiting for the one-second flush, drops counted, `flush_held`       |
| lines.rs                   | `Events::lines` and `Lines`: another program's output as events, joins, JSON and logfmt fields |
| level.rs                   | a line's level from its fields or text: pino, glog, Redis, logfmt, log4j, zerolog, Postgres    |
| logfmt.rs                  | logfmt pairs, kept only when they spell the line again; `spell`, `unquote`                     |
| head.rs                    | head row codec: version, count, zstd frame, CRC-32; `Codec`, `Row`, the row bounds             |
| segment.rs                 | segment row: names, contexts, shapes and their columns; `Schema`, `Shape`, `Ids`               |
| block.rs                   | block row: one column per kind of value and per key; `encode`, `parse`, `parse_wanted`         |
| ints.rs                    | integer columns: direct, steps, trend, dictionary, dominant value; width or rice code          |
| text.rs                    | text and byte-string columns: dictionary or whole; lines or lengths; zstd or stored            |
| values.rs                  | value columns: quotes, typed integers, uuids, hex, timed integers, stamped and text kinds      |
| stamp.rs                   | times spelled in text (eight layouts), read as UTC, kept as distance behind the event time     |
| bloom.rs                   | bloom filters over trace ids and id-like field values; `id_like`                               |
| pack.rs                    | packing a head into one segment and its blocks in one commit; `cut`, `settle`, `ready`         |
| merge.rs                   | merging four small segments of one size; holders and places                                    |
| maintain.rs                | `maintain()`: expire, pack, merge, release the append codec; `Maintenance`                     |
| read.rs                    | `List`, `page`, `all`, `tail`; `fetch` in one snapshot; `Passing`; `found`; `cut`              |
| count.rs                   | `count`, `top`, `aggregate`, `streams`, `field_names`; `Aggregate`, `Row`, `StreamInfo`        |
| tail.rs                    | `Recent` (last 1 MiB while tails are open), `Tail`, `TailBatch`                                |
| poll.rs                    | `poll` and `poll_limit`; cursor `segment:offset`; `expired_between`                            |
| repair.rs                  | `Part`, `Damage`; `met`, `damaged`, `drop`, `still_reads`                                      |
| fuzzing.rs                 | fuzz bodies: `lines` (writer round trip) and `rows` (decoders); seed tests inline              |
| fixture.rs                 | test fixture: a store with no background work on a moved clock; reopen; row counts             |
| migrations/0001_schema.sql | the tables and indexes of records.db                                                           |
| engine_tests.rs            | stream keeps and names, and the open rules                                                     |
| segment_tests.rs           | segment schema: names, contexts, shapes, columns, changed rows                                 |
| pack_tests.rs              | packing: due times, segment cuts, head totals, a head row gone while packing                   |
| stamp_tests.rs             | stamp layouts, distances, fractions, reach, when columns pay                                   |
| tail_tests.rs              | tails: batches, conditions, missed counts, close                                               |
| poll_tests.rs              | polls: order, cursors across merges, expired counts                                            |
| logger_tests.rs            | loggers: printing, buffers, drops, close, secrets, the flush wake                              |
| events_tests.rs            | appends: reads, refusals, windows, rows, damage, lateness, memory waits                        |
| repair_tests.rs            | damage: naming, drops, expired polls, said once                                                |
| maintain_tests.rs          | expiry, crash images, reads while packing and merging, block ids                               |
| read_tests.rs              | reads: order, pages, ranges, conditions, filters, search, block skips, index plans             |
| block_tests.rs             | block columns: round trip, refusals, narrowed reads; corpus and timings, ignored               |
| count_tests.rs             | counts, top, aggregates, sums, streams, field names, bounds                                    |
| merge_tests.rs             | merging: pick, overlap, places, expiry, a changed segment                                      |
| lines_tests.rs             | writer lines: traces, cuts, UTF-8, joins, flush, drops, logfmt and JSON lines                  |

Inline `mod tests` (read with their files): event.rs, level.rs, logfmt.rs, head.rs, text.rs, values.rs, ints.rs, bloom.rs, fuzzing.rs.

## Types and functions

Main types (fields that matter):

- `Records` (engine.rs:41): the engine. `file: File` (records.db), `memory: Arc<Memory>`, `clock`, `store: WeakStore`, `streams: Mutex<HashMap<String, Stream>>`, `codec: Mutex<Codec>` (zstd contexts for appends), `maintaining: Mutex<()>` (one pass at a time), `waiting: Mutex<HashMap<i64, i64>>` (newest on-time event per stream head), `recent: Recent`, `held: Mutex<Held>`, `damaged: Mutex<Damaged>`, `_claim: Claim`.
- `Records::of(store: &Store) -> Result<Arc<Records>>` (engine.rs:117): opens and migrates the file; registers maintenance unless the file is a copy (engine.rs:139-146).
- `Stream` (engine.rs:68): `id`, `name: Arc<str>`, `keep: Option<Duration>` (kept in the file), `said` (what this run's open gave). `keeps()` is the keep or 14 days (engine.rs:79-81).
- `Events` (events.rs:56): `records`, `stream`. `EventsBuilder` (events.rs:25) holds `keep`. `EventCall` (events.rs:104) holds one `NewEvent`. `AllEvents` (events.rs:145) reads every stream.
- `NewEvent` (event.rs:238): name, optional time, level, message, fields, context, trace and span ids, `refused`. `Kept` (event.rs:189): an event as the file keeps it (time in nanoseconds, no stream). `Event` (event.rs:170): an event as a read gives it.
- `Fields(Vec<(String, String)>)` (event.rs:105): keys in written order, each value as the JSON it was written as.
- `Level(i32)` (event.rs:20): slog numbers. `name()`, `bit()`, `bits_from()` serve the levels mask.
- `LoggerBuilder<'s>` (logger.rs:19): stream, console options (`told`), buffer size, keep.
- `Buffer` (buffer.rs:46): lines waiting for a flush, `most`, the drop counters, the last report. `Held` (buffer.rs:35): the buffers and writers the engine holds for the flush; the flush wake; `closed`.
- `Lines` (lines.rs:72) wraps `LineWriter` (lines.rs:130): `partial`, `pending` (the event still joining), `closed`, `room` (the largest text an event keeps).
- `Codec` (head.rs:41): two zstd contexts, created when first used: rows at level 3, packed text at level 7. `Row` (head.rs:76): first, last, levels, count, weight, body.
- `Schema` (segment.rs:72): names, contexts, shapes, columns. `Shape` (segment.rs:57): presence bits, keys, the column of each key. `Ids` (segment.rs:83): per-event name, shape and context ids.
- `Opened`, `Columns`, `Wanted`, `Column` (block.rs:108, 221, 341, 413): a block's checked columns, the rebuild, a read's wants, the holding test.
- `Head` (pack.rs:52), `Packing` (pack.rs:62), `Made` (pack.rs:69: first, last, events, weight, the shared row, keys, blocks, blooms), `Blooms` (pack.rs:86), `BlockRow` (pack.rs:92).
- `Small` (merge.rs:42): id, first, last, held, weight.
- `Maintenance` (maintain.rs:17): `expired`, `packed`, `segments`, `merged`.
- `List` (read.rs:121): records, stream, `Query` (read.rs:59). `Query`: since, from, to, streams, names, min_level, trace_id, filters, search, newest, limit, after, refused. `Page` (read.rs:52): events, next. `All` (read.rs:299). Private: `Asked` (332), `Kind` (362), `Picked` (368), `Fetched` (382), `Found` (388), `Passing` (562).
- `Tail` (tail.rs:99): records, streams, keeps, next place, number. `TailBatch` (tail.rs:118): events, missed. `Recent` (tail.rs:31): the held events and a condvar. `Held` (tail.rs:37).
- `PollBatch` (poll.rs:40): events, cursor, expired. `Fetched` (poll.rs:74): the holder's row and blocks for one batch.
- `Part` (repair.rs:33): `HeadRow`, `Segment`. `Damage` (repair.rs:50): part, id, stream, first, last, error. `Damaged` (repair.rs:70): a map from (part, id) to (stream, error).
- `Aggregate` (count.rs:93), `Row` (count.rs:78), `Top` (count.rs:41), `Number` (count.rs:49), `Stats` (count.rs:66), `StreamInfo` (count.rs:134).

Public functions:

- `Store::logger(&self, stream: &str) -> LoggerBuilder<'_>` (mod.rs:74); `Store::events(&self, stream: &str) -> EventsBuilder<'_>` (mod.rs:80); `Store::all_events(&self) -> Result<AllEvents>` (mod.rs:85).
- `maintain(store: &Store) -> Result<Maintenance>` (maintain.rs:29).
- `LoggerBuilder::buffer(self, lines: usize)`, `keep(self, keep: Duration)`, `layer(self) -> Result<Layer>` (logger.rs:42, 48, 55); console options come from `told_options!` (console/mod.rs:13).
- `EventsBuilder::keep(self, keep: Duration)`, `open(self) -> Result<Events>` (events.rs:40, 45).
- `Events::append(&self, name: &str, fields: &impl Serialize) -> Result<()>` (events.rs:71); `event(&self, name: &str) -> EventCall<'_>` (events.rs:85); `append_all(&self, events: impl IntoIterator<Item = NewEvent>) -> Result<()>` (events.rs:91); `list(&self) -> List` (events.rs:97); `lines(&self) -> Result<Lines>` (lines.rs:57).
- `EventCall::at`, `level`, `message`, `context`, `trace`, `append` (events.rs:112-140).
- `AllEvents::list(&self) -> List` (events.rs:158); `streams(&self) -> Result<Vec<StreamInfo>>` (count.rs:198); `poll(&self, cursor: Option<&str>) -> Result<PollBatch>` (poll.rs:50); `poll_limit(&self, cursor: Option<&str>, limit: usize)` (poll.rs:55); `damaged(&self) -> Result<Vec<Damage>>` (repair.rs:100); `drop(&self, damage: &Damage) -> Result<()>` (repair.rs:108).
- `List`: `since(Duration)`, `from(SystemTime)`, `to(SystemTime)`, `streams(…)`, `names(…)`, `min_level(Level)`, `trace_id(TraceId)`, `filter(&str, &impl Serialize)`, `search(&str)`, `newest()`, `limit(usize)`, `after(&str)` (read.rs:141-216); `page(&self) -> Result<Page>` (read.rs:221); `field_names(&self)`, `field_names_prefix(&self, &str)` (read.rs:229, 234); `count(&self) -> Result<u64>` (count.rs:146); `top(&self, key: &str) -> Result<Vec<Top>>` (count.rs:159); `aggregate(&self, &Aggregate) -> Result<Vec<Row>>` (count.rs:179); `tail(&self) -> Result<Tail>` (read.rs:273); `all(self) -> All` (read.rs:292).
- `Tail::next_within(&mut self, wait: Duration) -> Result<Option<TailBatch>>` (tail.rs:147); `Iterator for Tail` (tail.rs:186).
- `Lines::dropped(&self) -> u64` (lines.rs:85); `io::Write for Lines` (lines.rs:105-119); `take` and `end` exist only with the wire feature (lines.rs:91, 98).
- `Aggregate::new`, `every`, `by`, `stats`, `distinct` (count.rs:101-128); `NewEvent::new`, `at`, `level`, `message`, `fields`, `context`, `trace` (event.rs:253-304); `Fields::of`, `read`, `iter`, `json`, `get`, `to`, `len`, `is_empty` (event.rs:110-165); `Level::of`, `number`, `name` (event.rs:31-41).

Internal functions a change is most likely to touch (path:line):

- open: `Records::open_stream` (engine.rs:185), `read_streams` (engine.rs:216), `read_waiting` (engine.rs:230), `check_name` (engine.rs:264), `span` (engine.rs:255), `millis` (engine.rs:250).
- append: `Records::append` (events.rs:174), `append_held` (events.rs:193), `write_checked` (events.rs:223), `part_late` (events.rs:266), `rows_of` (events.rs:283), `window` (events.rs:301), `check` (events.rs:307).
- logger: `Buffer::open` (buffer.rs:85), `keep` (buffer.rs:183), `write_waiting` (buffer.rs:129), `say_drops` (buffer.rs:159), `flush_held` (buffer.rs:260), `held_wake` (buffer.rs:233), `event_of` (buffer.rs:216).
- lines: `LineWriter::write` (lines.rs:166), `add_to_line` (lines.rs:190), `feed` (lines.rs:214), `event_of` (lines.rs:261), `close` (lines.rs:247), `hand_over_idle` (lines.rs:235), `Pending::joins` (lines.rs:316), `continues` (lines.rs:330), `exact_fields` (lines.rs:378), `Brackets::scan` (lines.rs:351).
- levels: `level_of` (level.rs:29), `value_level` (level.rs:60), `glog_level` (level.rs:76), `redis_level` (level.rs:95), `logfmt_level` (level.rs:116), `word_level` (level.rs:134), `marked` (level.rs:162).
- head: `encode` (head.rs:87), `put_event` (head.rs:104), `parse` (head.rs:140), `read_event` (head.rs:163), `Codec::expand` (head.rs:64).
- segment: `Schema::of` (segment.rs:104), `columned_or_whole` (segment.rs:151), `Schema::encode` (segment.rs:166), `Schema::parse` (segment.rs:192).
- block: `encode` (block.rs:54), `Opened::of` (block.rs:115), `rebuild` (block.rs:207), `Columns::read` (block.rs:237), `Columns::event` (block.rs:296), `parse` (block.rs:200), `parse_wanted` (block.rs:359), `kept` (block.rs:375), `Column::holding` (block.rs:423).
- values, text, ints, stamp: `put_values` (values.rs:60), `put_typed` (values.rs:82), `read_values` (values.rs:189), `values_equal` (values.rs:217); `put_bytes` (text.rs:47), `put_blob` (text.rs:88), `read_blob` (text.rs:104), `read_column` (text.rs:173), `read_whole` (text.rs:205); `put_ints` (ints.rs:136), `put_direct` (ints.rs:150), `put_reduced` (ints.rs:51), `read_reduced` (ints.rs:76), `read_dictionary` (ints.rs:272), `read_dominant` (ints.rs:283); `put_stamped` (stamp.rs:295), `cut` (stamp.rs:320), `read_stamped` (stamp.rs:354), `next_stamp` (stamp.rs:225), `read_stamp` (stamp.rs:253), `spell` (stamp.rs:446).
- pack: `Records::pack` (pack.rs:124), `pack_one` (pack.rs:170), `oldest_rows` (pack.rs:200), `publish` (pack.rs:226), `made_of` (pack.rs:309), `cut` (pack.rs:365), `settle` (pack.rs:289), `ready` (pack.rs:303).
- merge: `merge` (merge.rs:75), `merge_stream` (merge.rs:88), `small` (merge.rs:103), `merge_run` (merge.rs:120), `publish_merge` (merge.rs:157), `pick` (merge.rs:198), `in_time_order` (merge.rs:218), `size_of` (merge.rs:211).
- maintain: `Records::maintain` (maintain.rs:65), `expire` (maintain.rs:78), `drop_past` (maintain.rs:113).
- read: `Records::page` (read.rs:432), `asked` (read.rs:469), `fetch` (read.rs:506), `Passing::may_find` (read.rs:576), `picked` (read.rs:641), `body_by` (read.rs:662), `range` (read.rs:669), `found` (read.rs:690), `cut` (read.rs:741), `field_names` (read.rs:444), `List::walk` (read.rs:242).
- count: `top` (count.rs:159), `aggregate` (count.rs:179), `Rows::add` (count.rs:317), `streams_held` (count.rs:208), `times_held` (count.rs:230), `value_of` (count.rs:268), `Summing::add` (count.rs:377).
- tail: `Recent::add` (tail.rs:65), `Recent::close` (tail.rs:87), `Tail::open` (tail.rs:124), `next_within` (tail.rs:147), `batch` (tail.rs:172), `Drop for Tail` (tail.rs:203).
- poll: `Records::poll` (poll.rs:99), `fetch_batch` (poll.rs:129), `expired_between` (poll.rs:175), `parse` (poll.rs:65).
- repair: `met` (repair.rs:116), `is_damaged` (repair.rs:129), `name_of` (repair.rs:134), `damaged` (repair.rs:141), `drop_damage` (repair.rs:171), `still_reads` (repair.rs:186), `drop_head_row` (repair.rs:213), `drop_segment` (repair.rs:230), `time_of` (repair.rs:245).

## How a write goes

1. `Store::events(name).open()` (mod.rs:80, events.rs:45) runs `Records::of` (engine.rs:117) and `open_stream` (engine.rs:185). A new name is one INSERT into `streams`; a keep given by an open is one UPDATE. A different keep while the store is open is refused (engine.rs:203-206).
2. `events.append(name, fields)` (events.rs:71) calls `event(name).append` (events.rs:138), which calls `NewEvent::fields` and then `Fields::of` (event.rs:110): serde writes JSON, and `object_pairs` (console) keeps each value's spelling. A failure is stored in `NewEvent.refused`.
3. `append_all` (events.rs:91) calls `Records::append` (events.rs:174). It takes one `now`; `window` (events.rs:301) gives `[now − keep, now + 10 min]`; `check` (events.rs:307) refuses an empty name, more than 128 keys, a refusal, a time outside the window (TooOld, TooNew), and an event weighing more than 256 KiB. The append's weight must stay within 4 MiB (events.rs:183).
4. `write_checked` (events.rs:223) reserves the weight from `Memory` (events.rs:228; "records: an append", 10 s). `part_late` (events.rs:266) splits off events more than ten seconds behind the newest on-time event (from `waiting`, or the clock). `rows_of` (events.rs:283) cuts rows at 1024 events or 256 KiB. `head::encode` (head.rs:87) writes each row as version, count, a zstd frame and CRC-32.
5. One `file.write` (events.rs:237) commits, for each row, an `INSERT_HEAD` into `heads` and an `ADD_TO_HEAD` into `head_state` (events.rs:163-169, 237-244).
6. After the commit: `recent.add` (events.rs:245) hands the events to open tails, and `waiting` moves to the newest on-time event (events.rs:246-249). A failed commit returns before either.

Logger path: `LoggerBuilder::layer` (logger.rs:55) opens the stream, a `Console`, a `Buffer` (buffer.rs:85) and the layer. Each `tracing` event is printed, then `Buffer::keep` (buffer.rs:183) holds the line, dropping and counting it past 1024 lines. `flush_held` (buffer.rs:260), run every second, calls `write_waiting` (buffer.rs:129), then `Buffer::append` (buffer.rs:142) and `Records::append_held` (events.rs:193). Lines that fail `check` are counted as lost; the rest are written in pieces of up to 4 MiB through `write_checked`.

Lines path: `Events::lines` (lines.rs:57) registers a `LineWriter` with the engine (`add_writer`, buffer.rs:251). `write` (lines.rs:166) cuts the bytes at `\n`; a line longer than `room` is dropped whole and counted (lines.rs:190-202). `feed` (lines.rs:214) joins a line to the pending event (`joins`, lines.rs:316: indentation, `continues` at lines.rs:330, an open JSON value) or starts a new one. `event_of` (lines.rs:261) makes a `json` event (exact object, `exact_fields` at lines.rs:378), a `logfmt` event (`logfmt_fields`, logfmt.rs:18), or a `log` event, and `level_of` (level.rs:29) finds the level.

## How a read goes

1. A `List` collects its conditions (read.rs:141-216). `page` (read.rs:221) calls `Records::page` (read.rs:432), which calls `asked` (read.rs:469): it refuses bad queries, checks the limit (1 to 10,000, default 1000), resolves the streams (`query.streams`, the stream itself, or all of them), gives each stream its cutoff `now − keep`, and takes the range from `range` (read.rs:669). An `after` token `first~last` is read as the range; otherwise since, from and to apply, and the default is all time.
2. `fetch` (read.rs:506) runs in one `file.read` snapshot. `HEADS_OLDEST` and `BLOCKS_OLDEST` (or the NEWEST forms) pick the rows whose span overlaps the range, with the level mask and the stream list (`json_each`). The two row streams merge by edge (`picked`, read.rs:641). The loop stops when the page is full (events at or past the limit, 1024 rows, or 16 MiB) unless the next row reaches over the range start (`reaches_over`, read.rs:354). `Passing::may_find` (read.rs:576) skips a block without its body when its segment lacks a wanted name or key, its trace bloom says no, or a field bloom says no. The segment rows of the taken blocks are read once each, and then the taken rows' bodies (read.rs:546-557).
3. Outside the snapshot, `page` reserves bytes plus 1 KiB per event (read.rs:437), and `found` (read.rs:690) parses: segments with `Schema::parse`; heads with `head::parse` (read.rs:712); blocks with `block::parse_wanted` (read.rs:716), which reads the time, name, level, trace and context columns first and rebuilds only the events they leave. `query.keeps` (read.rs:80) applies the rest: search and filters. Events are sorted by (time, place), and reversed for newest (read.rs:731-734).
4. `cut` (read.rs:741) keeps the limit's worth but never splits a time; more events than the limit at one time is `limit`. The next page's token is `first~last` past the last kept time, or the edge of the first row left behind.

`All` (read.rs:299) walks pages through `after`. `count`, `top` and `aggregate` walk with `List::walk` (read.rs:242) at 10,000 events a page (count.rs). `tail` (read.rs:273) calls `Tail::open` (tail.rs:124); events arrive through `Recent::add` (tail.rs:65) from `write_checked`, and `Tail::batch` (tail.rs:172) filters them by stream and `keeps`. `poll` (poll.rs:99) calls `fetch_batch` (poll.rs:129), which takes the first segment with id at or past the cursor (places included), counts expired events for the stretch before it (`expired_between`, poll.rs:175), and reads a place's events from its holder's blocks, using the offsets `start + skip` and `start + count` (poll.rs:146-147). `block::parse` then slices `[from, to)` (poll.rs:114-119).

## On disk

One file: `records.db`, opened with 1 KiB pages (engine.rs:122) and `Durability::Os` unless the store says otherwise (engine.rs:121). It is migrated by `migrations/0001_schema.sql` (engine.rs:24). Until v0.1.0 the schema changes inside `0001` (AGENTS). Tables:

- `streams`: `id` pk; `name` unique; `keep` in milliseconds, null until an open gives one (the engine then uses 14 days).
- `heads`: `id` autoincrement; `stream`; `late` (0 or 1); `first_at`, `last_at`; `levels` (a bit per level); `count`; `weight`; `size`; `written_at`; `body`. A row is version 1, the count, a zstd frame of the events, and a CRC-32. Indices: `heads_by_first` and `heads_by_last` (both covering), `heads_by_stream` (stream, late, id).
- `head_state`: pk (`stream`, `late`); `count`; `weight`; `since`, the `written_at` of the oldest row. Without rowid.
- `segments`: `id` autoincrement; `stream`; `first_at`, `last_at` (null for a place); `count` (its own events); `holder` (null for a holder, else the holder's id); `start`; `held` (events in its blocks: the total for a holder, 0 for a place); `weight`; `body` (the segment row for a holder, empty for a place). Indices: (stream, last_at) and (stream, held) where holder is null, and holder where holder is not null. Ids only grow (migration comment, 0001_schema.sql:49-51).
- `expired`: pk `segment`; `events`; `at`. What a removed segment held, kept 30 days (`FORGET_EXPIRED`, maintain.rs:48).
- `segment_keys`: pk (`segment`, `kind`, `key`); kind 0 is a name, 1 a field key, 2 a context key. Without rowid.
- `blocks`: `id` autoincrement; `segment`; `stream`; `first_at`, `last_at`; `levels`; `count`; `size`; `body` (a block row: version 2, the column count, each column's length, the columns, CRC-32). Up to 1024 events. Indices: by first and by last (both covering), and by segment.
- `block_traces`: pk `block`; `bloom` of the trace ids. `block_filters`: pk (`block`, `key`); `bloom` of the id-like values of a field. Without rowid.

Formats and versions: head row version 1 (head.rs:16); segment row version 1 (segment.rs:32); block version 2 (block.rs:35; a head row never starts with 2); zstd level 3 for head rows (head.rs:34) and level 7 for packed text (head.rs:37); CRC-32 on every row (head.rs:99-100, 147; segment.rs:186-187, 199; block.rs:93-94, 122). Bloom filters: 10 bits per distinct value, 7 hashes, FNV-1a and double hashing (bloom.rs:8-9, 36-42). Times are nanoseconds since 1970; `keep` is in milliseconds.

The meaning of `start` is fixed by the migration comment (0001_schema.sql:54-58) and read by poll.rs:147: for a place, where its events begin among the holder's events; for a holder, where its own events begin among its blocks. A merge that rebases a holder adds the holder's new begin to its old offset, which keeps the offset of its own events right (merge.rs:66-69; inferred from poll.rs:147).

## Threads and background work

- `records: maintenance`: `store.every`, once a minute (engine.rs:35, 144). `Records::maintain` (maintain.rs:65) takes `maintaining`, which `drop_damage` also takes (repair.rs:172). It runs expire, pack and merge, then `codec.rest()` (maintain.rs:71) drops the append zstd contexts. It is not registered for a copy (engine.rs:139-142).
- `records: loggers and lines`: `store.every`, once a second (buffer.rs:27, 243). The first buffer registers it (`held_wake`, buffer.rs:233). It runs `flush_held(false)` (buffer.rs:260). A buffer half full wakes it early (buffer.rs:196-198).
- Store close: `Records::close` (engine.rs:87-91) runs `flush_held(true)` (writers are closed, buffers are written, later lines are dropped and counted), `recent.close()` (wakes the tails), then `file.close()`.
- Tails have no thread: `next_within` waits on a condvar on the caller's thread (tail.rs:147-168). `Recent::add` runs the tails' wakers on the appending thread, outside the lock (tail.rs:80-83).
- Loggers print on the caller's thread through the console. `Lines` writes never wait (buffer.rs:111-125).
- Memory waits: appends (events.rs:228, 10 s), packing (pack.rs:172, weight times 4), merging (merge.rs:122, weight times 4), reads (read.rs:437, 10 s), polls (poll.rs:108, 10 s), repairs (repair.rs:205, weight times 4). A wait past its patience fails.

## Invariants

Each line names the code that keeps the invariant and, where one exists, the test that fails when it breaks.

1. A stream's events are ordered by event time, equal times in arrival order (AGENTS, Runtime). Kept by `part_late` (events.rs:266), the stable sort in `pack_one` (pack.rs:189), the block cut (pack.rs:365) and the sort in `found` (read.rs:731). Tests: read_tests `events_come_in_the_order_of_their_times…`, pack_tests `a_segment_holds_its_events…`.
2. An event is found once, before, during and after a pack or merge. `publish` commits the segment, blocks, keys and head removal in one commit (pack.rs:226-246); a merge moves places in one commit (merge.rs:172-192). Tests: maintain_tests `a_reader_finds_each_event_once…`, merge_tests `a_merged_segment_merges_again…`.
3. An append is all or none: checks before writes, one commit (events.rs:174-187, 237). Test: events_tests `a_list_is_written_whole_or_not_at_all…`.
4. A stream keeps what its first open gave it; a different keep while the store is open is refused (engine.rs:203-206). Test: engine_tests `another_keep_while_the_store_is_open_is_invalid…`.
5. An event's time is within [now − keep, now + 10 min] (events.rs:299-303, 324-329). Test: events_tests `an_events_time…`.
6. Bounds: 128 keys, 256 KiB per event, 4 MiB per append, 1024 events and 256 KiB per head row (event.rs:12-15; events.rs:18-19; head.rs:23-27). Tests: events_tests `an_event_and_an_append_have_the_bytes…`, `an_append_is_cut_into_rows…`.
7. An event more than ten seconds behind the newest on-time event, or behind the clock, waits in the late head (events.rs:253-279). Test: events_tests `an_event_more_than_ten_seconds_behind…`.
8. `head_state` totals equal the heads' totals; `since` is the oldest row's `written_at` (pack.rs:289-299). Test: pack_tests `what_each_head_holds_is_kept…`.
9. Expiry removes whole rows and segments once their newest event is past the cutoff, and a holder's places go with it (maintain.rs:78-132). Tests: maintain_tests `a_row_goes_once_its_newest_event_is_past…`, merge_tests `a_merged_segment_expires_whole_with_its_places`.
10. Lines are never waited for: a full buffer drops and counts (buffer.rs:186-190), and a line longer than an event's room is dropped whole (lines.rs:194-202). Tests: logger_tests `a_full_buffer_drops_a_line…`, lines_tests `a_writer_never_waits…`.
11. Only a corrupt error is recorded as damage (repair.rs:117), and `drop` refuses what still reads (repair.rs:173-175). Tests: repair_tests (four tests).
12. A poll reads each packed event once, in segment-id order, and a place's events come from its holder's blocks (poll.rs:96-127, 146-147). Tests: poll_tests `a_poll_gives_every_packed_event_once…`, `a_cursor_keeps_its_place_across_merges…`.
13. Events a stream's keep removed before a cursor reached them are counted for the poll: from `expired` for 30 days, then one per missing segment (poll.rs:183-190). Test: poll_tests `a_poll_counts_the_events_keep_removed…`.
14. A block's columns are read whole, and a narrowed read builds only the events its columns leave (block.rs:237-275, 359-371). Test: block_tests `a_read_rebuilds_only_the_events_its_columns_leave…`.
15. Every row carries a version and a CRC-32, and any changed or cut byte is `Corrupt` (head.rs:141-149; segment.rs:192-203; block.rs:115-124). Tests: head.rs `a_changed_or_missing_byte_is_refused`, segment_tests `a_segment_row_gives_back_its_schema…`, block_tests `a_changed_or_missing_byte_is_refused`.
16. Values, integers, text, byte strings and stamps come back byte for byte (values.rs:1-7; stamp.rs:1-18). Tests: the inline tests of text.rs, values.rs and ints.rs; stamp_tests `every_layout_spells_its_text_back`.
17. A bloom filter never says no for a value it holds (bloom.rs:1-4; read.rs:591-603). Tests: bloom.rs `a_filter_holds_every_value_it_was_made_of…`, read_tests `a_read_passes_a_block…`.
18. A page never splits a time (read.rs:741-758). Test: read_tests `a_page_never_splits_a_time…`.
19. A pack that finds one of its head rows gone fails whole and writes nothing (pack.rs:239-243). Test: pack_tests `a_head_row_that_left_while_it_was_packed…`.
20. A merge that finds a member changed fails whole (merge.rs:183-190). Test: merge_tests `a_merge_that_meets_a_changed_segment…`.
21. An append reserves its memory before it writes (events.rs:228). Reads, polls and packs reserve after they fetch (see the findings).
22. A holder's `start` accumulates when it is rebased (merge.rs:66-69). This is intended: the offset of a holder's own events moves with its blocks (0001_schema.sql:54-58; poll.rs:147).
23. Records imports no other engine (AGENTS, Crates). Its only outside import that AGENTS names is `log_config` (logger.rs:63-64), under the config feature.
24. Engine logs do not loop: a drop is said once in ten minutes per buffer (buffer.rs:28-30, 159-180), and damage is said once per part (repair.rs:118-124).
25. A stream nobody gave a keep keeps fourteen days (engine.rs:29-30, 79-81). Test: engine_tests `a_stream_nobody_gave_a_keep_keeps_fourteen_days`.

## Edges

- In: the root `Store` methods `logger`, `events` and `all_events` (mod.rs:74-88); `maintain(store)` (maintain.rs:29); `Engine::close`, `snapshot` and `applied`, called through the store (engine.rs:87-106; `Store::applied`, store.rs:321-326, under the replication feature).
- Wire (crates/tinystore/src/wire): session.rs:739, 753, 1186 and 1350 (`records::tail`, `records::lines`, `records::call`, `records::route`). records.rs uses `all_events()` (lines 237, 252, 262, 285, 294), `poll` (255), `tail` and `wake_with` (411, 415, under the wire feature), `next_within(Duration::ZERO)` (494), and `lines()` on an events handle (589). Metrics has its own `damaged()` (wire/metrics.rs:312).
- CLI (crates/cli): serve.rs, lines.rs, mcp.rs and logs.rs match records API names (inferred from the names; not read).
- Other engines: none imported. `inside.rs` and `engine::SharedFile` are not used.
- Root items used: `engine::{Claim, Engine, Host, Wake}` and `engine::copy_file` (engine.rs:19, 68-96); `sqlite::{Config, File, Migration, sql_error}` (engine.rs:20); `store::WeakStore`, `Store`, `Clock`, `Durability`, `Error`, `ErrorKind`, `Memory`, `Result`, `unix_nanos` (engine.rs:21-22); `Options` and `TestClock` in fixture.rs.
- compress: `bits` (ints.rs:28); `varint` (text.rs:17, segment.rs:29, head.rs:13); `frame::Zstd` (head.rs:12); `checksum::crc32` (head.rs:11, segment.rs:28, block.rs:30).
- console (not an engine): `Console`, `Layer`, `Keep`, `Line`, `own_line`, `quoted`, `object_pairs`, `Told`, `told_options` (logger.rs:15, buffer.rs:20, lines.rs:24, event.rs:9, logfmt.rs:16).
- config feature: `crate::log_config::follow` (logger.rs:63-64).
- Duplicated outside records (see the report): the poison-tolerant `lock` helper (about 25 modules), the 10-second `PATIENCE` (blobs/upload.rs:29, metrics/ingest.rs:40, metrics/read.rs:20), and calendar arithmetic (crates/cli/src/args.rs:279).
