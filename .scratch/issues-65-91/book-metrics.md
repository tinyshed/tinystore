# Issues #77–#81: the metrics book, with records' half of #79

Draft, 19 November 2026, before the code and before the owner read it. Five
issues from polylms (TinyStore 0.10.0, Bun, embedded). Each one starts with
what is true today, read from `main` (42ae041d). Then come the call sites in
TypeScript, Python, Go and Rust. Every contract id below is the next free one
in its engine: MET-24 to MET-29 and REC-15 to REC-17.

| #   | Change                                                                 | Engines          | Wire | Cost, not measured | Kind                 |
|-----|------------------------------------------------------------------------|------------------|------|--------------------|----------------------|
| #77 | a read sees what the instruments counted before it, with no `flush`    | metrics, SDKs    | no   | 2–3 days           | feature (felt a bug) |
| #78 | a query field an SDK does not know is refused by name; a plain message | metrics, records | no   | 1 day              | bug                  |
| #78 | optional: `names` on metrics, `name` on records, the same pair in both | metrics, records | yes  | 1–2 days           | feature              |
| #79 | `fill`: a bucket or a row for every span of the range                  | metrics, records | yes  | 3–4 days           | feature              |
| #79 | `date`: a calendar bucket's local date, `'2026-11-19'`                 | metrics, records | yes  | 1 day              | feature              |
| #80 | a walk of pages gives each group whole, its parts joined               | metrics, SDKs    | no   | 1 day              | bug                  |
| #80 | a total for a range, and `by` merging timers: both exist, docs only    | metrics docs     | no   | ½ day              | docs                 |
| #80 | several ops in one read                                                | metrics          | yes  | 3–4 days           | feature, deferred    |
| #81 | the overflow said in the SDKs' own lines; `maxSeries` on an instrument | metrics, SDKs    | yes  | 2 days             | bug + feature        |

No change needs a migration. No change touches a released file's bytes.

## #77. A read sees what the instruments counted

**What is true today.** A call on an instrument changes a number in memory.
The store writes every total every 15 seconds (`WRITE_EVERY`,
`metrics/engine.rs:44`), at `flush`, and when it closes (`flush.rs:1`). An
SDK holds one more layer on top of that. Bun sends its pending changes every
second (`sendEvery`, `sdk/js/src/instruments.ts:61`), and the store keeps
them in its totals until the next write. So the repro is right. `inc` and
then `aggregate` reads nothing for up to 15 s, or 16 s through an SDK. This
is not a bug against any contract (MET-09 promises one total, not when it can
be read), but every reader trips on it.

The call sites do not change. The flush goes away:

```ts
calls.inc({ op: 'a' })
const { groups } = await store.metrics.aggregate({ name: 'calls', since: '1h', op: 'increase' }) // 1
```

```python
calls.inc(op="a")
groups = (await store.metrics.aggregate(name="calls", since="1h", op="increase")).groups  # 1
```

```go
calls.Inc("op", "a")
groups, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "calls", Since: time.Hour, Op: metrics.Increase})
```

```rust
calls.with(&[("op", "a")]).inc();
let groups = stats.query().name("calls").since(Duration::from_hours(1)).aggregate(Op::Increase)?.groups;
```

- **In the core.** Before `read`, `aggregate` or `latest`, the engine writes
  the instruments' totals, but only when an instrument whose name the query
  can find changed since the last write. A query with no name, found by its
  labels alone, counts every instrument as one it can find. The write is the
  one `flush` makes, of every live total at one time. It is not a write of
  only the names read: the totals share one clock (`last_write`,
  `totals.rs:744`), and series written together share their times
  (`flush.rs:1`). A narrower write would have to break both.
- **The first page only.** A query given `limit` writes before its first
  page. The pages after it keep that page's `now` (the cursor holds it), so a
  later write lies past their range and changes nothing they read (MET-17
  holds).
- **Through an SDK**, before the read call goes out, the SDK sends its own
  pending batch on the instruments' stream and waits for the store's answer.
  It does not ask the store to write. The store's write before the read then
  covers that batch. This costs one round trip, and only when changes are
  pending. Go and Python do the same. No message is new.
- **Other processes.** A second process sharing the store through a sidecar
  or a server sees what the first process's SDK has already sent, at most a
  second old. The contract promises a program its own changes, plus what
  other processes delivered.
- **The invariants hold.** The write adds samples at `now`, ahead of
  `sealed_before`, and seals nothing. It goes through the file's writer as a
  `flush` does, never through a reader (readers stay `query_only`). No answer
  is approximate, since the read sees real samples, blocks and the head from
  one snapshot. `explain` writes nothing, because it decodes nothing.
- **The cost.** A read after a change costs one commit of metrics.db. With
  `background: false`, a test's `inc` followed by a read now sees the number.
  A page polled every second while calls keep counting writes a sample a
  second where it wrote one every 15 s, so the head grows up to 15 times
  denser for those series. The head packs well, but that number has not been
  measured.
- Contract **MET-24**: a `read`, an `aggregate` or a `latest` MUST see every
  change that the caller's own instruments made before the call, and every
  change other processes' instruments had delivered to the store before it,
  without a `flush`.

**Open.**
- The issue's `fresh: true` would be a flag that adds a write to a read.
  Making it the default is the better rule, and it is what a newcomer
  expects. I recommend no option.
- I rejected an overlay: adding the live totals to an answer without writing
  them. An overlay is a sample that no snapshot holds. A page would see it
  and the next page would not, and a timer's spread would have to be joined
  from memory.
- If the measurement shows the denser head costs real bytes, the one knob is
  a floor between two writes made for reads, say one a second. That floor
  would break the promise within its second, so I would rather not.

## #78. `name` and `names`, and the error that said `Not`

**What is true today.** A metrics query takes `name`, one name
(`metrics/query.rs:211`, `metrics.Query.name: str?`). A records query takes
`names`, a list (`records/read.rs:184`, `records.Query.names: [str]`). Bun's
`queryOf` (`sdk/js/src/metrics.ts:710`) copies the fields it knows and drops
the rest. The repro's `names` therefore never reaches the store, and the
query arrives with no condition at all. The core then refuses it with a
message written for a different case: "`Not` alone would read every series"
(`query.rs:512`). The check fires when every condition is `Not`, and zero
conditions trips it too. Python's `_query_of` (`metrics.py:639`) drops
unknown keys the same way, and so does `records.ts`'s. Go and Rust cannot
make this mistake, since their struct or builder refuses it at compile time.
Two bugs, then. The message is wrong, and the SDKs drop a field silently.

The fix, in the two dynamic SDKs:

```ts
await store.metrics.aggregate({ names: ['calls'], since: '1h', op: 'increase' } as never)
// InvalidError: metrics query: no field `names`; a query names one series by `name`
```

```python
await store.metrics.aggregate(names=["calls"], since="1h", op="increase")
# InvalidError: metrics query: no field `names`; a query names one series by `name`
```

- Bun and Python check a metrics query's and a records query's keys against
  the fields they know, before anything is sent. An unknown key is `invalid`
  and names the key. Where a known field differs from it only by an `s`, the
  message names that field: `names`/`name`, `stream`/`streams`.
- In the core, a query with no condition at all gets a message of its own:
  "a query finds its series by `name` or by a label's value, list or prefix:
  this one gives neither". The `Not` message stays for the case it was
  written for.
- Wire: no. Old servers are unaffected.
- Contracts **MET-25** and **REC-15**: a query field the SDK does not know
  MUST be refused `invalid`, naming the field, and never dropped.

**Optional, the same spelling in both engines.** Each engine also takes the
other's form, and both mean the same thing:

```ts
await store.metrics.aggregate({ names: ['http_requests', 'grpc_requests'], since: '1h', op: 'rate' })
await store.events('api').aggregate({ name: 'call', since: '6h', every: '1h' })
```

```python
await store.metrics.aggregate(names=["http_requests", "grpc_requests"], since="1h", op="rate")
await store.events("api").aggregate(name="call", since="6h", every="1h")
```

```go
metrics.Query{Names: []string{"http_requests", "grpc_requests"}, Since: time.Hour, Op: metrics.Rate}
records.Query{Name: "call", Since: 6 * time.Hour, Every: time.Hour}
```

```rust
stats.query().names(["http_requests", "grpc_requests"]).since(Duration::from_hours(1)).aggregate(Op::Rate)?;
api.list().name("call").since(Duration::from_hours(6)).aggregate(&Aggregate::new().every(Duration::from_hours(1)))?;
```

- `name` is one, `names` is any of a list. Both at once are `invalid`. The
  core already finds a metrics name as a condition on `__name__`
  (`query.rs:505`), which takes a list. A list of timers' names maps each
  name to the series its timer writes, as one name does today, and groups
  keep their name, as they do now.
- Wire: yes, `metrics.Query.names: [str]` and `records.Query.name: str?`. A
  server older than the SDK has no `names` and would answer with the
  no-condition error above. The SDK refuses `names` on a connection to an
  older server, the way it refuses other fields that version lacks.

**Open.** Renaming metrics' `name` to `names` with a `!` would put a list
around every metrics call ever written, and buy only symmetry. I reject it.
The pair above is the same word in both engines, and nothing written today
breaks. My recommendation is the bug fix now and the pair as the owner
chooses. If the owner wants no new surface, the bug fix alone answers the
issue.

## #79. `fill`, and a calendar bucket's `date`

**What is true today.** Both engines leave out what has nothing in it. In
metrics, a bucket with no samples is left out (`aggregate.rs:128`, MET-05's
`gap` marks the step across such a bucket). In records, "a span without
events has no row" (`docs/guides/records/reading.md`, `count.rs:192`). The
repro's 1 is right. A calendar bucket's `at` is the instant it begins
(`calendar.rs`), so drawing Moscow's day means doing the zone's math a second
time.

```ts
const { groups } = await store.metrics.aggregate({ name: 'op_calls', since: '1d', every: '1h', op: 'increase', fill: true })
// groups[0].buckets: 24 or 25 of them, an empty one { at, samples: 0, value: undefined, … }
const days = await store.events('api').aggregate({ names: ['call'], since: '30d', calendar: 'day', timeZone: 'Europe/Moscow', fill: true })
// [{ at, date: '2026-10-21', count: 0, by: {}, … }, …, { at, date: '2026-11-19', count: 14, … }]
```

```python
groups = (await store.metrics.aggregate(name="op_calls", since="1d", every="1h", op="increase", fill=True)).groups
days = await store.events("api").aggregate(names=["call"], since="30d", calendar="day", time_zone="Europe/Moscow", fill=True)
# Row(at=…, date=datetime.date(2026, 11, 19), count=14, …)
```

```go
groups, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "op_calls", Since: 24 * time.Hour, Every: time.Hour,
	Op: metrics.Increase, Fill: true})
days, err := api.Aggregate(ctx, records.Query{Names: []string{"call"}, Since: 30 * 24 * time.Hour,
	Calendar: tinystore.Day, TimeZone: "Europe/Moscow", Fill: true}) // row.Date == "2026-11-19"
```

```rust
let groups = stats.query().name("op_calls").since(Duration::from_hours(24)).every(Duration::from_hours(1))
    .fill().aggregate(Op::Increase)?.groups;
let days = api.list().names(["call"]).since(Duration::from_hours(30 * 24))
    .aggregate(&Aggregate::new().calendar(Calendar::Day, "Europe/Moscow").fill())?; // row.date: Some("2026-11-19")
```

**`fill`, the same in both engines.**
- With `fill`, the answer has every bucket of `every` or of the calendar that
  the range covers, the range's cut first and last included. The range here
  is what is left after retention clips it, meaning the name's `keep` in
  metrics or the stream's in records. Nothing is filled before what is kept,
  because nothing there is known (MET-12).
- **Metrics.** Every group the answer has gets all its buckets. A group with
  no sample in the range is still left out, since nothing names it. A filled
  bucket has `samples: 0`, no `value` under any op, and `partial` as its span
  gives it. The next bucket that holds samples keeps its own `gap`. There is
  no `value: 0`. An empty bucket's `increase` is unknown: the process may
  have been down, and the step across that bucket is counted in the next one
  (`gap`). A zero would be an approximate answer passed off as an exact one,
  which the invariants forbid. A chart writes `b.value ?? 0` and makes that
  choice itself. In TypeScript, `value` is optional in the type of an
  aggregate asked with `fill: true`, as `Bucket<O>` already varies by op. In
  Go, `Value` is already `*float64`.
- **Records.** With no `by`, there is one row per span, and an empty span's
  row has `count: 0`, an exact zero, since no event is zero events. With
  `by`, there is a row per span for every value combination the answer has,
  and an empty one is `count: 0`. Its `stats` and `distinct` read as those
  of a row whose events hold none of those fields.
- **Bounded before the read starts (MET-07).** `fill` needs a start, `since`
  or `from`. Without one it is `invalid`, since a range from 1970 has no
  first bucket to fill. A metrics group fills 100,000 buckets at most, the
  page's bound (`page.rs:44`). A range of more is `limit`, refused before
  any read, and names the bound. Records' rows keep their 10,000 bound
  (`count.rs:191`), filled rows included. With no `by`, that count is known
  before the read starts and refused then.
- **Pages, first step.** In metrics, `fill` together with `limit` is
  `invalid`. Without `limit`, an aggregate is whole or `limit` already.
  Records' aggregate has no pages.
- Wire: yes. `fill: bool` on `metrics.AggregateAsked` and on
  `records.AggregateAsked`. An older server lacks the field, and the SDK
  refuses `fill` on a connection to one.
- Contracts **MET-26**: an aggregate given `fill` MUST answer, for every group
  it answers, every bucket of the range that retention keeps, an empty one
  with no samples and no value. **REC-16**: an aggregate given `fill` MUST
  answer a row for every span of the range the stream keeps, and for each
  value of `by` the answer has, an empty one counting 0.

**`date`, the same in both engines.**
- A bucket or a row of a calendar carries `date`, the local date its span
  begins on, in ISO 8601's `YYYY-MM-DD`. A day gives that day. A week gives
  its Monday. A month gives its first: `'2026-11-01'`. Without a calendar,
  `date` is absent, including for `every: '1d'`, which is UTC's day and
  needs no zone math.
- Types. TypeScript and Rust use text (a `Date` in TypeScript would be an
  instant again, and the public Rust API exposes no `jiff` type today).
  Python uses `datetime.date`. Go uses a `Date string`, since the standard
  library has no civil date.
- Wire: yes, `date: str?` on `metrics.Bucket` and `records.Row`.
- Contracts **MET-27** and **REC-17**: a bucket or a row of a calendar MUST
  carry the local date its span begins on, in the aggregate's time zone.

**Open.**
- The name `date`. The issue asks for `day`, but a week's bucket and a
  month's are not a day. I also weighed `local`, which says the zone but not
  what the text is.
- The format: one format, the start's date, for all three units. The other
  option is `'2026-W47'` and `'2026-11'`, which read more naturally but
  parse three ways. I recommend the one format.
- Paged `fill` in metrics, the second step: the buckets filled between two
  pages belong to the page after. Polylms's 816 series fit within one
  unpaged aggregate. A query past 1000 series needs `limit` (MET-20), so
  this step will be wanted. About 2 more days.

## #80. Totals, several ops, merged groups and pages

**What is true today, item by item.**
1. **A total for a range already exists.** Without `every`, the range is one
   bucket (`query.rs:244`, `AggregateQuery.every`'s doc), so
   `{ name, since: '30d', op: 'increase' }` answers one bucket for each
   group. Polylms sums the buckets because the guide never shows this call.
   Docs only: a "total for a range" example at the top of
   `docs/guides/metrics/aggregates.md`.
2. **Several ops in one read do not exist.** Two calls read the same samples
   twice, from two snapshots, and their buckets may differ when a sample
   lands between the calls.
3. **`by` merging a timer's series is exact and already built.** A group adds
   its members' bucket counts and then ranks (`spread.rs:1`). That is what
   the issue's weighted merge tries to compute, and gets wrong.
   `{ by: ['fn'] }` drops `cached` and merges both values exactly. Docs only,
   one sentence under the guide's "groups".
4. **A walk yields a group once per page it spans.** That is a bug. A page
   may cut a group between two buckets (`more: true`, MET-17). Bun joins the
   parts within one page (`metrics.ts:476`) but not across pages. `for await`
   yields the group again from the next page, and so do Python's
   `async for` (`metrics.py:262`), Go's iterator, and Rust's `all()`
   (`page.rs:96`). MET-17 promises that the pages give what one unpaged call
   gives, yet a walk hands back one group twice.

```ts
for await (const group of await store.metrics.aggregate({ name: 'moodle_call', since: '1d', every: '1h', op: 'p95', by: ['fn'], limit: 10_000 })) {
	// each fn once, its buckets whole, group.more false
}
```

```python
async for group in await store.metrics.aggregate(name="moodle_call", since="1d", every="1h", op="p95", by=["fn"], limit=10_000):
    ...  # each fn once
```

```go
for group, err := range metrics.AggregateAll(ctx, store, metrics.Query{Name: "moodle_call", Since: 24 * time.Hour, Every: time.Hour, Op: metrics.P(95), By: []string{"fn"}, Limit: 10_000}) {
}
```

```rust
for group in stats.query().name("moodle_call").since(Duration::from_hours(24)).every(Duration::from_hours(1))
    .by(&["fn"]).limit(10_000).aggregate(Op::Percentile(95.0))?.all() { let group = group?; }
```

- A walk joins a group's parts across pages and yields each group once,
  whole. A page read by hand keeps `more` as it is today. No new verb: `all`
  and `for await` are the walk the issue's `collect()` asks for.
- The walk then holds one group's buckets while it joins them. That is what
  the reader built by hand anyway, and it is bounded by the range's buckets.
- A read's walk of series stays as it is. A series is what paging exists to
  bound, and a million samples joined in memory defeats the bound. The two
  walks then differ, and the guide says why.
- Wire: no. Each SDK walks the pages itself.
- Contract **MET-28**: a walk of an aggregate's pages MUST yield each group
  once, its buckets whole and in order.
- Whether this is a `!`: it changes what a walk yields. A program that joined
  parts itself still gets the right groups, only already joined. The release
  notes list it under Fixed, without a `!`.

**Several ops, deferred.** The call it would need:

```ts
await store.metrics.aggregate({ name: 'moodle_call', since: '1d', every: '1h', ops: ['p50', 'p95', 'count'], by: ['fn'] })
// bucket.values: { p50: { lower, upper }, p95: { … }, count: { value } }
```

The bucket would change shape, from one value to a map keyed by op whose
entries each have the shape of their op. Rust's `aggregate(op)` would need a
second verb or an `Ops` type. The reward is one decode in place of two. I
recommend deferring it and saying so on the issue. Items 1, 3 and 4 remove
most of polylms's code. A join of two calls by `at` within one group is
short once item 4 lands.

## #81. A label that grows a value per user

**What is true today.** The bound the issue asks for already exists, and only
its warning is missing. An instrument holds 2000 sets of labels at a time
(`MOST_SETS`, `totals.rs:35`; `mostSets`, `instruments.ts:60`). A new set
past that counts into the name's `__overflow` series, and groups still add up
(MET-11). The core logs this once in `tracing` (`totals.rs:488`). An embedded
SDK installs no `tracing` subscriber (`crates/ffi` has none), so in Bun,
Python or Go in-process, that line goes nowhere. Bun's own `setOf` says
nothing either. The repro writes 2000 user series plus `__overflow`, prints
`ok`, and nothing is said. That part is a bug. Two more facts matter:
- The 2000 counts live sets. A set idle for an hour is freed (`IDLE`,
  `totals.rs:38`). A label per user who comes and goes therefore piles up far
  more than 2000 stored series a day and never overflows. The 816 series
  that failed polylms's read never reached the bound.
- The store already counts a name's stored series: `names()` gives
  `seriesCount` (`listing.rs:63`, `NameInfo.seriesCount`).

```ts
const calls = store.metrics.counter('op_people', { keep: '90d', maxSeries: 200 })
// past 200 live sets: __overflow, and once, in TinyStore's own lines:
// warn "metrics op_people: past 200 sets of labels, counting into __overflow"
```

```python
calls = store.metrics.counter("op_people", keep="90d", max_series=200)
```

```go
calls, err := metrics.OpenCounter(store, "op_people", metrics.Keep(90*24*time.Hour), metrics.MaxSeries(200))
```

```rust
let calls = stats.counter("op_people").keep(Duration::from_hours(90 * 24)).max_series(200).open()?;
```

- **Said where a program sees it.** The first overflow of an instrument is
  logged once in TinyStore's own lines, through the SDK's `FailureLog`/`Say`
  (`sdk/js/src/background.ts`), the same channel a failed flush uses, at
  `warn`. Python and Go do the same. In Rust the core's `tracing` line stays.
- **`maxSeries`** is the sets of labels an instrument holds at once, from 1
  to 2000. The default is 2000, which is today's behaviour. A timer's set is
  one, even though it writes several series. It is a choice made where the
  handle opens, as `maxSize` is on a set of files. The SDK applies it on its
  side and the store applies it on its own, since the instruments of several
  processes count into one total there. A second declaration with another
  `maxSeries` is `invalid`, as other options are today ("other options than
  it has while the store is open").
- The invariants hold. Nothing is sampled down or dropped, and what passes
  the bound is visible as the `__overflow` series. Reads and groups add up.
- Wire: yes, `maxSeries: uint?` on the instruments' declaration.
- Contract **MET-29**: an instrument given `maxSeries` MUST count a new set of
  labels past it into `__overflow`, and the first overflow MUST be said once
  where the program's TinyStore lines go, in every SDK.

**Open.**
- The issue's "warn the first time a name passes some number of stored
  series" would be a check in upkeep over `seriesCount`. It would need the
  core's lines to reach an embedded program. Routing the core's `tracing`
  into the SDK's lines is the logger's area, and worth its own issue. Until
  then, `names()`'s `seriesCount` is the check an admin page can run.
- The issue's `other` as the bucket's name: `__overflow` exists and is the
  store's own label (MET-02). I would not rename it.
- The smallest step that answers the issue is the warning alone, about
  ½ day. `maxSeries` is the rest.
