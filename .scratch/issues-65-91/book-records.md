# Records: #82, #83, #84, the API book

Draft, 19 November 2026, before the code and before the owner read it. The
facts were read from `main` at 42ae041d. #79 (empty buckets) is in the
metrics book.

| #   | Change                                                       | Engines                 | Wire | Cost, not measured                     | Bug or feature    |
|-----|--------------------------------------------------------------|-------------------------|------|----------------------------------------|-------------------|
| #82 | `where` takes a list, `{ not }` and `{ prefix }`             | records, every SDK      | yes  | 3 days (the refusal alone: half a day) | bug, then feature |
| #84 | `largest(key)`: the events of a field's largest numbers      | records, every SDK      | yes  | 1.5 days                               | feature           |
| #84 | `top('message')` and `by: ['message']`                       | records                 | no   | half a day                             | feature           |
| #83 | `delete({ where })`: a person's events taken out of a stream | records, every SDK, cli | yes  | 7–9 days for the first step            | feature, format   |

Order: #82 first, because `delete` takes the same `where`, and a request to
delete five ids should be one call, not five.

## #82. A `where` with a list

### What is true today

It is a bug: a silent empty answer. A records `where` keeps a key and the
JSON text of one value, and compares that text with the event's value:

- `List::filter` serialises the value and pushes `(key, json)`
  (`crates/tinystore/src/records/read.rs:204-209`); `Query::keeps` and `has`
  compare text with text (`read.rs:86-95`, `107-110`).
- Packed blocks do the same in `Column::holding`
  (`records/block.rs:512-560`, through `values::values_equal`), and the
  block skip asks a bloom filter for the whole JSON (`read.rs:753-760`).
- The wire carries `9 where: {json}` (`protocol/records.wire:67`). Bun
  sends `jsonOf(value)` for each key (`sdk/js/src/records.ts:1010-1027`), so
  `['review.list', 'drafts.get']` goes as the text `["review.list","drafts.get"]`.
- That only matches an event whose `op` *is* that two-item list. The
  repro's `0` and `0` are correct for the code and wrong for the program.
  A test even pins it: `read_tests.rs:384`, `filter("cause", &["ECONNRESET"])`
  finds nothing.
- Metrics already have the shape the issue wants: `Condition::{OneOf,
  NoneOf, Prefix}` (`metrics/query.rs:43-50`), the wire's `metrics.Condition
  { values, not, prefix }` (`protocol/metrics.wire:10-14`), and in Bun
  `value | value[] | { not } | { prefix }` (`sdk/js/src/metrics.ts:76-80`).

### The call sites

```ts
await events.aggregate({ names: ['call'], since: '1d', by: ['op'], where: { op: ['grading.works', 'drafts.get'] } })
await events.list({ since: '1d', where: { userId: [7, 12, 31], route: { prefix: '/admin' }, env: { not: 'test' } } })
await events.list({ since: '1d', where: { tags: [['a', 'b']] } }) // the list value itself
```

```python
await events.aggregate(names=["call"], since="1d", by=["op"], where={"op": ["grading.works", "drafts.get"]})
await events.list(since="1d", where={"userId": [7, 12, 31], "route": {"prefix": "/admin"}, "env": {"not": "test"}})
```

```go
events.Aggregate(ctx, records.Query{Names: []string{"call"}, Since: 24 * time.Hour, By: []string{"op"},
	Where: records.Where{"op": records.OneOf("grading.works", "drafts.get")}})
events.List(ctx, records.Query{Since: 24 * time.Hour,
	Where: records.Where{"userId": []int{7, 12, 31}, "route": records.Prefix("/admin"), "env": records.Not("test")}})
```

```rust
use tinystore::{Not, Prefix};
events.list().since(DAY).filter("op", &["grading.works", "drafts.get"]).aggregate(&Aggregate::new().by(["op"]))?;
events.list().since(DAY).filter("userId", &[7, 12, 31]).filter("route", Prefix("/admin")).filter("env", Not("test")).page()?;
```

Every read that takes a query gets it: `list`, `count`, `top`, `aggregate`,
`fieldNames`, a tail and, later, `delete` (#83).

### Semantics

- **One rule in four languages: the JSON a value writes decides.** A JSON
  list means one of its items. `{ not: v | [v…] }` means none of them, *or
  the key absent*, as in metrics. `{ prefix: 'text' }` means a string value
  that starts with it; a number or a bool never matches a prefix. Go and
  Rust spell the last two as `Not(…)` and `Prefix(…)`, Go also `OneOf(…)`,
  as in metrics.
- Items keep records' rule of exact JSON: `[42, "42"]` finds `42` and
  `"42"`, and not `42.0`.
- **A list or an object that is the value itself goes inside a list**:
  `[['a', 'b']]`, `[{ a: 1 }]`. Any other object (`{ a: 1 }`, `{ not: 1,
  prefix: 'x' }`) is `invalid`, as metrics refuse one.
- A list of 1 to 1000 values, each at most the metrics bound in bytes; an
  empty list is `invalid` (today it silently matched `[]`). A prefix of 1 to
  that bound.
- A key written twice is found by its last value, before packing and after
  (REC-12 stands).
- Block skipping: a one-of asks the bloom for each item and passes the block
  when none may be there; `not` and `prefix` cannot use the bloom, and `not`
  cannot skip a segment that lacks the key either, since an absent key
  matches. Such a read decodes more columns, never more events than it
  returns.
- **Wire: yes.** Field 9 keeps its meaning, exact JSON, for an older
  client. New: `14 conditions: {records.Condition}` with `message
  records.Condition { 1 values: [json]  2 not: bool  3 prefix: str? }`. An
  SDK sends a plain value in field 9, as today, and only a list, `not` or
  `prefix` in field 14, so a plain query still reaches an older remote
  server, and a condition there fails loudly as `unimplemented: field 14`
  rather than matching nothing. A key in both fields is `invalid`.
- Rust: `filter(key, impl Into<Condition>)`, where `&T: Serialize` converts
  by its JSON (so `filter("user", &42)` still compiles) and `Not`, `Prefix`
  convert as conditions. `Not` and `Prefix` move to the crate root, since
  engines never import each other; `metrics::Not` and `metrics::Prefix`
  stay as re-exports, so no metrics program changes.
- A changed meaning: a list in a `where` was a value and is now one of its
  items. That is `feat(records)!:`, under Changed names in the notes.
- Format: no. Contract **REC-15**: a `where` with a list MUST find what
  each item would find on its own, joined; `not` MUST find an event without
  the key; a `where` whose value it cannot take MUST be refused, never
  match nothing.

### Open

- **Smallest first step** if the owner wants the bug gone tonight: refuse a
  list or an object in a records `where` as `invalid`, naming the key and
  pointing at `[[…]]`. Half a day, no new wire field. I recommend going
  straight to the conditions: the refusal would be a `!` too, and a second
  `!` lands when the conditions come.
- Go: a bare slice means one of, the same as in TypeScript and Python,
  while a Go metrics `Where` refuses one. I'd let records take it, because
  records values are JSON and a Go user writes `[]int{…}` naturally. Then
  metrics could take one as well (a one-line change, not in this book).

Cost: 3 days, not measured. That covers the conditions in `Query::keeps`, in
the block path and its bloom, field 14 and its codecs, three SDKs, the
guide's query table, and a test per condition both waiting and packed.

## #84. The slowest events, and `top` by the message

### What is true today

- The issue is right. `top(key)` counts how often each JSON value of the
  key occurs, most frequent first (`records/count.rs:171-188`). That makes
  `top('ms')` a frequency table, so two values that occur once come back
  in JSON text order. No call gives events ordered by a field.
- `aggregate({ stats: ['ms'] })` already gives `max` for each row, but only
  the number, not the event (which has the `path`).
- `top` and `aggregate`'s `by` read a key through `value_of`
  (`count.rs:347-357`): `stream`, `name` and `level` are the event's own,
  and anything else is a field and then a context. The message is not
  reachable that way, so `top('message')` counts a *field* named `message`.

### The call sites

```ts
const slowest = await pages.largest('ms', { names: ['page-open'], since: '7d', limit: 20 }) // Event[], largest first
const errors = await clientErrors.top('message', { since: '1d' }) // [{ value: 'TypeError: …', count: 41 }, …]
```

```python
slowest = await pages.largest("ms", names=["page-open"], since="7d", limit=20)  # list[Event]
errors = await client_errors.top("message", since="1d")
```

```go
slowest, err := pages.Largest(ctx, "ms", records.Query{Names: []string{"page-open"}, Since: 7 * 24 * time.Hour, Limit: 20})
errors, err := clientErrors.Top(ctx, "message", records.Query{Since: 24 * time.Hour})
```

```rust
let slowest = pages.list().names(["page-open"]).since(WEEK).limit(20).largest("ms")?; // Vec<Event>
let errors = client_errors.list().since(DAY).top("message")?;
```

### Semantics of `largest`

- The events whose value at `key` is a JSON number, largest first. The key
  is a field's, else a context's, the last one where a key is written twice.
  An event without a number there is passed over, as `stats` passes it over.
- Ties keep the read's order: time, then arrival. An integer compares
  exactly against a float (no `i64 → f64` rounding at 2⁵³).
- `limit` gives how many: 10 by default, 1000 at most, as for `top`. It
  takes a query the way `top` does: no `newest`, no `after`, and no pages.
  The answer comes whole.
- It walks every event the query finds, the same cost as `top`, and holds
  only `limit` events (a heap). Those events count against the store's
  memory budget. An event can weigh up to 256 KiB, so 1000 of them can hold
  up to 256 MiB; past the budget the answer is `limit`, never a shorter list.
- Wire: yes. `read 0x050f records.largest(records.LargestAsked) ->
  records.Events`, with `LargestAsked { 1 query: records.Query  2 key: str }`
  and `Events { 1 events: [records.Event] }`. Format: no.
- Contract **REC-16**: `largest` MUST give the events that sorting every
  event the query finds by the key's number, largest first, would give
  first, ties in read order.

### Semantics of `message` as a key

- In `top`, `by` and `distinct`, `message` is the event's message. For an
  event with no message it falls back to a field, then a context, named
  `message`. A program that copied the message into a field named
  `message`, as polylms did, gets the same answer as before.
- This differs from `level`, which never falls back. The fallback is only
  there to keep old answers, so the guide states it as one line.
- Messages often carry ids. `top('message')` reaches the 64 MiB bound of
  different values sooner than a route does, and fails as `limit`, as
  today.
- Wire: no (the key is already text). Format: no. No contract of its own;
  the guide's key list grows by one.

### Open

- **The name.** I chose `largest` because it says what comes back: pandas
  has `nlargest`. I rejected these:
  - `list({ orderBy: 'ms' })` (the issue's ask): a list is pages in time
    order, and an option that turns it into a whole answer ordered by a
    value is a flag that changes what the call does.
  - `top('ms', { by: 'value' })`: the same objection.
  - `topk`: it would sit right next to `top` and mean something else.
  - `max`: the name of a stat, which is a number.
- `smallest` for the fastest events: not asked, and the same code. I'd add
  it only when someone asks.
- `message` as a key, against the issue's `$msg`: the store has no `$` keys,
  and `stream`, `name` and `level` already name the event's own parts
  without one.

Cost: 1.5 days for `largest` in the core, the wire and three SDKs, half a day
for `message`, not measured.

## #83. Deleting a person's events

### What is true today

- The issue is right. A stream only appends. Events leave only through
  `keep` (whole head rows and segments past the cutoff,
  `records/maintain.rs:157-180`) or through a `drop` of a damaged part
  (`records/repair.rs:111`, `238-250`). Nothing removes events by what
  they hold.
- Every other engine's word for this is `delete`: kv, sql's
  `query.delete()`, metrics' `delete` (MET-13), search, blobs. The issue's
  `erase` would be a second word for the same idea.
- Five facts about the format decide the design:
  1. **A poll's cursor is a place, not a time.** `"17:300"` means segment 17,
     its first 300 events given (`poll.rs:1-16`, `140-150`). A merged
     segment's events live in its holder, and the holder knows where they
     sit by the `start` and `count` columns of `segments`. The poll finds
     blocks by adding up `blocks.count` in block id order
     (`poll.rs:165-178`). **If an event is removed and the ones after it
     slide up, every cursor past it is now off by one: it either skips an
     event or gives one twice, and REC-07 breaks.**
  2. **A page's `next` is a time range** (`read.rs:875`), so pages do not
     care.
  3. **Arrival orders events that share a time.** Blocks of version 3 and
     4 store it. Version 2 blocks (v0.1.0) compute it from the block id and
     the event's position (`block.rs:24-33`), so rewriting a v2 block under
     a new id would change NOT-12's order unless the old arrivals are
     written down explicitly.
  4. **The segment row holds data shared by all its blocks**: names,
     *contexts*, shapes (`segment.rs:1-9`). A logger's `with({ userId })`
     is a context. Deleting only the events would leave the person's id in
     that row. The same goes for `segment_keys` and its counts (REC-14),
     and for the bloom filters of id-like values (`block_filters`).
  5. **Merges move events into the segment of lowest id** (`merge.rs:17-25`),
     under the engine's `maintaining` lock (`maintain.rs:90`), and rewrite
     the holder's row in place (`REWRITE_HOLDER`). That last part is a
     precedent: a segment's id can stay the same while its bytes change.
- `records.db` belongs to each node. No node copies it
  (`replication/mod.rs:148`), and a backup includes it.

### The call sites

```ts
const deleted = await store.events().delete({ streams: ['activity', 'client-errors', 'key-calls', 'oauth-steps'], where: { userId: 97516 } }) // 412
const gone = await activity.delete({ where: { userId: [97516, 97517] }, to: new Date('2026-06-01') }) // the list after #82
```

```python
deleted = await store.events().delete(streams=["activity", "client-errors"], where={"userId": 97516})  # 412
```

```go
deleted, err := events.Delete(ctx, records.Query{Streams: []string{"activity", "client-errors"}, Where: records.Where{"userId": 97516}})
```

```rust
let deleted = store.all_events()?.list().streams(["activity", "client-errors"]).filter("userId", &97516).delete()?; // u64
```

Rust follows sql's `orders.filter(…).delete()`. Every language returns how
many events were deleted.

### What a delete does, inside

```text
take maintenance's lock (no pack, merge or expiry runs meanwhile; appends and reads go on)
  → pack the stream's heads, on time and late, so that every event appended before the call is in a segment
  → find the holders that may hold a match: segment_keys, then blooms, then the where's column of each block
  → for each such holder, in its own commit:
       read its events slot by slot, each with its arrival (a v2 block's made explicit)
       drop the matches, leaving their slots as holes
       write the segment row again from the live events alone (contexts, shapes, keys and counts)
       write its blocks again under new ids, version 5, cut at the same slots, with blooms of the live values
  → let the lock go; say how many
```

**A hole is a slot that held an event and now holds nothing.** A version 5
block stores the positions of its holes in a column of its own. Its other
columns carry only the live events. `blocks.count`, a segment's `count` and
`start`, and its places all keep counting slots. A cursor such as `"17:300"`
therefore still means the same slot. The poll passes over holes, and a merge
copies them into the holder it writes, so the places of the merged members
still line up. Holes cost a varint each and leave when the segment expires.

### Semantics

- **What it removes**: every event appended before the call that matches
  the query, in the streams named. That includes the parts the store holds
  only for the event: its context's values, its keys and their counts, its
  values in the blooms. Events appended while the delete runs may or may
  not be removed. Running the delete again catches them.
- **The query** is a `list` query: `streams` (on every stream's handle),
  `names`, `from`/`to` or `since`, `minLevel`, `traceId`, and `where`.
  `where` is required and must have at least one key, as SQL-09 refuses
  an empty delete. `search` is refused (a phrase is too loose for a
  deletion), and so are `newest`, `limit` and `after`.
- **It is many commits, not one.** Each holder is its own commit, because a
  year of a stream fits in no single transaction under the memory budget. A
  read during a delete can still find events it has not reached yet. Once
  it returns, none of the events it matched are left.
- **It cannot be undone, and it can be repeated.** A crash, a cancel or a
  `Closed` store in the middle leaves the holders already rewritten
  rewritten and fails the call. Running it again finishes the job and
  counts only what it still finds. A program that must not lose the request
  runs it as a job.
- **Polls (REC-07)**: a poll ahead of the deleted events never sees them,
  and every other packed event still comes once. A batch never comes back
  empty just because its slots were holes: the poll reads on to the next
  segment. A copy that already polled them keeps them, and deleting them
  there is the program's job. Polls do not count deletions in `expired`,
  which keeps meaning what `keep` removed.
- **Order (REC-04, NOT-12)**: the events left keep their arrivals,
  including those of a v2 block, which are written down explicitly when
  the block is rewritten. Reads order them exactly as before.
- **Ids (REC-11)**: a deleted event's id stays in `event_ids` until `keep`
  passes its time, so a producer that sends the event again writes nothing.
  The id itself is therefore not deleted, and the guide says not to put
  personal data in one. REC-11 needs its wording changed to say this.
- **The bytes on disk.** Rewritten and freed pages of `records.db` still
  hold the old bytes until SQLite reuses them. The delete's own commits run
  with `secure_delete` on, set by the adapter's own statement, never by a
  given one, and switched back before the writer is let go. When it
  finishes, it runs a `TRUNCATE` checkpoint and an incremental vacuum. The
  goal: no freed page of the file and no frame of the WAL keeps a deleted
  event's bytes. The test proves it with an incompressible marker.
- **What a delete cannot reach**, said plainly in the guide:
  - a backup taken before it. A restore brings the events back, and the
    program deletes again (polylms's audit event of the request is the list
    to replay);
  - a backup taken while it runs, which may hold some of them;
  - another node's `records.db`, because each node keeps its own, so the
    program deletes on each node;
  - an event of a database's outbox (`db.events`) whose move to the stream
    had not run when the delete began (a crash between the commit and the
    move). A delete first runs the moves of the databases open in the
    process; a database not open keeps its outbox until it opens.
- **Damage**: a holder that no longer reads fails the delete as `corrupt`
  and names it. `damaged` and `drop` already resolve that, and the delete
  does not skip it silently.
- **Cost of a call**: the read is a filtered `list` over the range. The
  writes rewrite every holder that held a match, up to 4 MiB of events
  each. Deleting someone who was active all year can rewrite most of the
  stream: minutes on a large file, not measured. Packing waits for the
  whole run, but appends and reads do not.
- **Format: yes.** Block version 5 (holes, explicit arrivals, ids), one
  parser that branches on the version (`Opened::of`). Migration `0005`:
  `alter table segments add column erased integer not null default 0`
  counts a holder's holes, so `streams()` and REC-14's counts subtract
  them without reading blocks. Its comment also says that a release before
  it would read a v5 block as damage. Only a rewrite writes v5, as a merge
  writes v4 today. The `format-change` skill: old bytes kept in a test, a
  store rewritten the old way answers the same.
- **Wire: yes.** `write 0x0510 records.delete(records.Query) ->
  records.Count`. It is idempotent, so a lost connection may send it again.
  It takes the call's cancel, and the server's own timeout does not cut it
  short.
- **CLI and MCP**: `tinystore events delete --stream activity --where
  userId=97516` and an MCP tool marked `remove`, as #32 gave every engine's
  writes. Half a day after the core.
- Contracts:
  - **REC-17**: once a delete returns, no read, count, top, aggregate, poll,
    tail started after it, field list or later backup MUST find an event
    it matched. Nor may they find a value only those events held: in a
    context, among a stream's keys and their counts, or in a filter.
  - **REC-18**: a delete MUST NOT move what any cursor, place or order
    names. A poll from any cursor given before it MUST still give every
    other packed event once, and events of one time MUST keep their order,
    those v0.1.0 packed included.

### Open

1. **`delete`, not `erase`.** One concept, one word: five engines already
   say `delete`. I recommend `delete`. The newcomer check should still try
   Rust's `list()…delete()`, which reads as a read. If it trips them, the
   alternative is `events.delete().filter(…).run()`.
2. **The `erasable: true` flag on opening.** The issue wants an audit stream
   to stay append-only. A flag would be stored in `streams` and compared at
   each open, as `keep` is (REC-09), and a delete on a stream without it
   would be `invalid`.
   Against it: it costs nothing at write time, so it is pure policy. A
   delete across every stream would then have to either skip streams
   quietly or refuse.
   **I recommend no flag in the first step.** A delete is an explicit call
   with a required `where`, and `streams` names what it reaches. If the
   owner wants the promise, it should be its own word for the stronger
   thing (`appendOnly`, refused to every writer, the CLI included), not
   "erasable".
3. **Holes, or anonymising in place.** A smaller alternative needs no
   format change at all: keep each matched event as a husk (its name, time
   and level) and empty its fields, context, message, trace and id. Blocks
   stay version 4, there is no migration, and cursors hold trivially.
   Counts and aggregates still count the husks. That is a different promise
   ("anonymise"), it needs its own verb, and timestamps of one person's
   activity are still there. I recommend holes, because "delete my data"
   means the events go.
4. **The smallest safe first step**, which is what the 7–9 days buy:
   - block v5 and migration 0005;
   - `delete` on one stream and on every stream, with exact `where` values
     (conditions once #82 lands);
   - heads packed first, under maintenance's lock;
   - merges that carry holes. `made_of` takes slots, so merge and delete
     share one path. If that slips, a holder with holes is left out of
     merges for now: safe, only slower to read;
   - `secure_delete` for the delete's commits, plus the checkpoint;
   - wire, three SDKs, the guide's page, REC-17 and REC-18.

   Left for later: the CLI command and the MCP tool, a poll count of what
   was deleted ahead of a cursor (for copies that mirror deletions),
   reaching an outbox of a database not open, and a timing round on a real
   year of `activity`.
5. **`secure_delete` for the whole file instead.** It would zero every page
   freed by packing, merging and expiry too, roughly doubling the writes of
   those freed pages (not measured). Its `fast` mode skips overflow pages,
   which is where a 1 KiB-page file keeps its blocks. I recommend it only
   for the delete's own commits.

Cost: 7–9 days for the first step, not measured. The format and the rewrite
take about four, polls and merges with holes two, and the wire, SDKs, docs
and tests two or three.
