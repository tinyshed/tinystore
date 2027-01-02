# Reading

`read` gives series as they were written: each with its name, labels and
samples, every value bit for bit. `latest` gives each series' newest sample.
`names`, `labelNames` and `labelValues` list what a store holds, for the
menus of a dashboard, without reading a sample.

```ts
const { items: series } = await store.metrics.read({ name: 'cpu', where: { host: 'web-1' }, since: '1h' })
for (const { labels, times, values } of series) chart.line(labels.host, times, values)
```

```python
series = (await store.metrics.read(name="cpu", where={"host": "web-1"}, since="1h")).items
for s in series:
    chart.line(s.labels["host"], s.times, s.values)
```

```go
page, err := metrics.Read(ctx, store, metrics.Query{Name: "cpu", Where: metrics.Where{"host": "web-1"}, Since: time.Hour})
for _, s := range page.Items {
	chart.Line(s.Labels["host"], s.Samples)
}
```

```rust
let stats = store.metrics()?;
let series = stats.query().name("cpu").filter("host", "web-1").since(Duration::from_hours(1)).read()?.items;
```

A series comes back with its samples as two columns: `times`, unix
milliseconds in a `Float64Array`, which a chart and `new Date` take, and
`values`, a `Float64Array` whose bytes keep every value's bits. Python gives
the same two arrays; Go and Rust a slice of samples. A NaN in `values` is a
value that was stored, never a missing one.

## Conditions

```ts
const { items: failing } = await store.metrics.read({
	name: 'http_requests_total',
	since: '1h',
	where: { status: ['500', '502'], env: { not: 'dev' }, host: { prefix: 'api-' } },
})
const { items: host } = await store.metrics.read({ where: { host: 'web-1' }, since: '10m' }) // every name of one host
```

```python
failing = (await store.metrics.read(
    name="http_requests_total",
    since="1h",
    where={"status": ["500", "502"], "env": {"not": "dev"}, "host": {"prefix": "api-"}},
)).items
host = (await store.metrics.read(where={"host": "web-1"}, since="10m")).items
```

```go
failing, err := metrics.Read(ctx, store, metrics.Query{Name: "http_requests_total", Since: time.Hour,
	Where: metrics.Where{"status": metrics.OneOf("500", "502"), "env": metrics.Not("dev"), "host": metrics.Prefix("api-")}})
host, err := metrics.Read(ctx, store, metrics.Query{Where: metrics.Where{"host": "web-1"}, Since: 10 * time.Minute})
```

```rust
let failing = stats
    .query()
    .name("http_requests_total")
    .since(Duration::from_hours(1))
    .filter("status", ["500", "502"])
    .filter("env", Not("dev"))
    .filter("host", Prefix("api-"))
    .read()?
    .items;
```

| In a query           | Finds                                                  |
|----------------------|--------------------------------------------------------|
| `name`               | the series of this name; a timer's name, all it writes |
| `{ host: 'a' }`      | a label equal to this value                            |
| `['500', '502']`     | equal to one of these                                  |
| `{ not: 'dev' }`     | equal to none of these, or absent                      |
| `{ prefix: 'api-' }` | starting with this text                                |
| `since`              | the span before now, `'1h'`; or `from` and `to`        |

- Every condition holds. A query needs a `name`, or a label's value, list or
  prefix, to find its series: `not` alone is `invalid`, since it would read
  every series. There are no regular expressions.
- A number in `where` is its text: `{ status: 200 }` finds `"200"`.
- A condition given as `undefined` is `invalid`, never left out.
- A field a query does not take is `invalid` and named, never dropped:
  `names` on a metrics query says `` no field `names`; did you mean `name`? ``.
  A metrics query names one series name, `name`; a records query a list,
  `names`.
- A query is data: the same object is kept in a dashboard's settings, sent
  over the wire, and read the same in every language.

## The newest value

```ts
const cpu = await store.metrics.latest({ name: 'cpu', since: '5m' }) // [{ name, labels, at, value }, …]
```

```python
cpu = await store.metrics.latest(name="cpu", since="5m")
```

```go
cpu, err := metrics.Latest(ctx, store, metrics.Query{Name: "cpu", Since: 5 * time.Minute})
```

```rust
let cpu = stats.query().name("cpu").since(Duration::from_mins(5)).latest()?;
```

`latest` gives one sample a series, the newest in the range. A series without
one is left out, so the range bounds how stale an answer may be: a host that
went down leaves the answer rather than showing its last value for ever. It
answers every series the query finds, however many, and reads one small
piece of each, however long the range.

## What a store holds

```ts
const page = await store.metrics.names({ prefix: 'http_' })
// { items: [{ name, kind, seriesCount, unit, help, keep, retainedFrom, newest }, …], next }
const { items: labels } = await store.metrics.labelNames('http_requests_total') // ['route', 'status']
const { items: routes } = await store.metrics.labelValues('http_requests_total', 'route', { prefix: '/api' })

await store.metrics.describe('cpu', { unit: '%', help: 'Busy time of a core.' })
```

```python
page = await store.metrics.names(prefix="http_")
labels = (await store.metrics.label_names("http_requests_total")).items
values = (await store.metrics.label_values("http_requests_total", "route", prefix="/api")).items

await store.metrics.describe("cpu", unit="%", help="Busy time of a core.")
```

```go
page, err := metrics.Names(ctx, store, metrics.Prefix("http_"))
labels, err := metrics.LabelNames(ctx, store, "http_requests_total")
values, err := metrics.LabelValues(ctx, store, "http_requests_total", "route", metrics.Prefix("/api"))

err = metrics.Describe(ctx, store, "cpu", metrics.Description{Unit: "%", Help: "Busy time of a core."})
```

```rust
let page = stats.names().prefix("http_").page()?;
let labels = stats.label_names("http_requests_total").page()?.items;
let routes = stats.label_values("http_requests_total", "route").prefix("/api").page()?.items;

stats.describe("cpu", Description { unit: "%".into(), help: "Busy time of a core.".into() })?;
```

None of them reads a sample: the file keeps what they give beside the series,
so a dashboard's menus stay fast however much the store holds. Pages are
1,000 entries unless `limit` says; `after: page.next` reads the next.

## Cost before it runs

```ts
const plan = await store.metrics.explain({ name: 'cpu', since: '30d', every: '1h', op: 'avg' })
// { series: 40, bytes: 1310720, decoded: 960 }
```

```python
plan = await store.metrics.explain(name="cpu", since="30d", every="1h", op="avg")
```

```go
plan, err := metrics.Explain(ctx, store, metrics.Query{Name: "cpu", Since: 30 * 24 * time.Hour, Every: time.Hour, Op: metrics.Avg})
```

```rust
let plan = stats.query().name("cpu").since(Duration::from_hours(30 * 24)).every(Duration::from_hours(1)).explain(Op::Avg)?;
```

A `read`, a `latest`, a comparison and an `aggregate` read any number of
series and samples. The store reads them a few megabytes at a time. The one
bound they meet is [the store's memory](../../handbook/inside/memory.md),
256 MiB unless `open` sets `memory`. A call whose whole answer is larger than
the store's memory fails with a `limit` error that names `store memory`. It
never gives a smaller answer instead. `explain` says how many series, bytes
and decoded samples a call would read. It sets `exceeds` to `store memory`
when the whole answer would be larger than the store's memory, with `wanted`
the bytes the answer would hold and `bound` the store's memory.

To read an answer larger than the store's memory, read in pages with
`limit`: see [Read a long range in pages](#read-a-long-range-in-pages), and
[aggregate in pages](aggregates.md#aggregate-in-pages) for an `aggregate`.

## Read a long range in pages

Thirty days of one sample per second is 2.6 million samples per series. A
`read` without `limit` holds its whole answer in the store's memory while it
builds it, 32 bytes per sample, so a few such series fill 256 MiB. Give
`limit`, and `read` returns a page of that many samples at most, with `next`
when there is more:

```ts
const query = { name: 'ping_rtt_ms', since: '30d', limit: 10_000 }
const page = await store.metrics.read(query)
const more = await store.metrics.read({ ...query, after: page.next })

for await (const part of page) chart.append(part.labels, part.times, part.values) // this page, then every page after it
```

```python
page = await store.metrics.read(name="ping_rtt_ms", since="30d", limit=10_000)
more = await store.metrics.read(name="ping_rtt_ms", since="30d", limit=10_000, after=page.next)

async for part in page:  # this page, then every page after it
    chart.append(part.labels, part.times, part.values)
```

```go
q := metrics.Query{Name: "ping_rtt_ms", Since: 30 * 24 * time.Hour, Limit: 10_000}
page, err := metrics.Read(ctx, store, q)
q.After = page.Next
more, err := metrics.Read(ctx, store, q)

for part, err := range page.All(ctx) { // this page, then every page after it
	chart.Append(part.Labels, part.Samples)
}
```

```rust
let month = stats.query().name("ping_rtt_ms").since(Duration::from_hours(30 * 24)).limit(10_000);
let page = month.read()?;
if let Some(next) = &page.next {
    let more = month.clone().after(next).read()?;
}
for part in page.all() {
    chart.append(&part?); // this page, then every page after it
}
```

- Without `limit`, `read` works as before: the whole answer, or a `limit`
  error that names `store memory`. With it, a page holds 1 to 100,000
  samples, and the pages together are the whole answer.
- The answer goes series by series, each series' samples in time order. A
  long series is split across pages. Its last part on a page has
  `more: true`, and the next page starts with the rest of it.
- A page can hold fewer samples than `limit` and still have `next`, since a
  block the range cuts counts whole toward the page, but never none: it
  skips the series with no
  samples in the range, however many come first. Only the last page has no
  `next`, and only the last can be empty.
- Walking a page reads the pages after it one at a time, so only one page is
  in memory. In async Rust, `page.all()` is a `Stream`.
- `next` keeps the range of the first page, so `since: '30d'` means the same
  30 days on every page. Pass `next` with the same query and `limit`: another
  query is refused as `invalid`.
- `aggregate` takes `limit` and `after` too, and its page holds buckets. See
  [Aggregates](aggregates.md#aggregate-in-pages).

Each page is read on its own, not from one snapshot. If samples are written
between pages, a page sees those written ahead of where the last page ended,
and misses those written behind it. A series deleted between pages is missing
from the pages after.

To export a range and resume after a crash, save `next` after you write each
page. The last page has no `next`, so also save that the export is done.
Otherwise a restart reads everything again:

```ts
let saved = await loadCursor() // { after: undefined, done: false } on the first run
while (!saved.done) {
	const page = await store.metrics.read({ name: 'ping_rtt_ms', since: '30d', limit: 10_000, after: saved.after })
	await writeOut(page.items)
	saved = { after: page.next, done: page.next === undefined }
	await saveCursor(saved)
}
```

```python
saved = load_cursor()  # {"after": None, "done": False} on the first run
while not saved["done"]:
    page = await store.metrics.read(name="ping_rtt_ms", since="30d", limit=10_000, after=saved["after"])
    write_out(page.items)
    saved = {"after": page.next, "done": page.next is None}
    save_cursor(saved)
```

```go
saved := loadCursor() // {After: "", Done: false} on the first run
for !saved.Done {
	page, err := metrics.Read(ctx, store, metrics.Query{Name: "ping_rtt_ms", Since: 30 * 24 * time.Hour, Limit: 10_000, After: saved.After})
	if err != nil {
		return err
	}
	writeOut(page.Items)
	saved = Saved{After: page.Next, Done: page.Next == ""}
	saveCursor(saved)
}
```

```rust
let mut saved = load_cursor(); // Saved { after: None, done: false } on the first run
while !saved.done {
    let mut query = stats.query().name("ping_rtt_ms").since(Duration::from_hours(30 * 24)).limit(10_000);
    if let Some(after) = &saved.after {
        query = query.after(after);
    }
    let page = query.read()?;
    write_out(&page.items);
    saved = Saved { done: page.next.is_none(), after: page.next };
    save_cursor(&saved);
}
```

## Removing a series

```ts
await store.metrics.delete({ name: 'cpu', labels: { host: 'web-1' } }) // true if it held that series
```

```python
await store.metrics.delete(name="cpu", labels={"host": "web-1"})
```

```go
held, err := metrics.Delete(ctx, store, "cpu", metrics.Labels{"host": "web-1"})
```

```rust
let held = stats.delete("cpu", [("host", "web-1")])?;
```

`delete` removes the one series of exactly these labels and all its samples.
The labels are always given, so a delete never reads as one of every series of
a name. A series whose bytes changed under it reads `corrupt`, stops taking
samples, and is listed by `damaged`; `delete` removes it.

## See also

- [Metrics](README.md): the engine's overview.
- [Aggregates](aggregates.md): rates, averages and percentiles by bucket.
