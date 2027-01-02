# Reading metrics

Fetch raw points to draw a chart, group samples into time buckets for dashboards, or compare now with normal traffic. `read` returns raw samples, `latest` returns newest values, and the store's memory budget is the only query bound.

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

## Query and filter series

Filter by `name`, label values, or time range (`since`, or `from` and `to`).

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

Every query requires `name` or a positive label filter. `{ not }` alone fails with `invalid`.

`latest` returns the newest sample per series within the range. `names`, `labelNames`, and `labelValues` inspect metadata without reading samples. Call `explain` first to see series count, bytes, and whether a query exceeds store memory.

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

## Compute exact aggregates

`aggregate` groups samples into time slices called buckets. Pass `every` for fixed UTC slices, or `calendar` with `timeZone` for local days, Monday weeks, or months. Omit `every` for one bucket across the whole range.

```ts
const { items: traffic } = await store.metrics.aggregate({
	name: 'http_requests_total',
	since: '24h',
	every: '1h',
	op: 'increase',
	by: ['route'],
})
// [{ name, labels: { route: '/notes' }, buckets: [{ at, value: 1840, samples: 240, resets: 0 }, …] }, …]

const { items: p95 } = await store.metrics.aggregate({ name: 'http_request_ms', since: '1h', every: '5m', op: 'p95' })
// [{ name, labels: {}, buckets: [{ at, lower: 25, upper: 50, samples: 3812 }, …] }]
```

```python
traffic = (await store.metrics.aggregate(name="http_requests_total", since="24h", every="1h", op="increase", by=["route"])).items
p95 = (await store.metrics.aggregate(name="http_request_ms", since="1h", every="5m", op="p95")).items
```

```go
traffic, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "http_requests_total", Since: 24 * time.Hour,
	Every: time.Hour, Op: metrics.Increase, By: []string{"route"}})
p95, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "http_request_ms", Since: time.Hour, Every: 5 * time.Minute, Op: metrics.Percentile(95)})
```

```rust
let stats = store.metrics()?;
let traffic = stats
    .query()
    .name("http_requests_total")
    .since(Duration::from_hours(24))
    .every(Duration::from_hours(1))
    .by(&["route"])
    .aggregate(Op::Increase)?.items;
let p95 = stats.query().name("http_request_ms").since(Duration::from_hours(1)).every(Duration::from_mins(5)).aggregate(Op::Percentile(95.0))?.items;
```

| `op`            | Kind                    | Answer                                                        |
|-----------------|-------------------------|---------------------------------------------------------------|
| `count`         | any                     | sample or duration count                                      |
| `sum`, `avg`    | gauge, timer            | exact sum rounded once, or sum over count                     |
| `min`, `max`    | gauge (`max` for timer) | least or greatest value                                       |
| `increase`      | counter                 | total growth including resets                                 |
| `rate`          | counter, timer          | growth per second of the bucket                               |
| `delta`         | gauge                   | last sample minus sample before first                         |
| `first`, `last` | gauge, counter          | first or last sample bit for bit (`last` sums across a group) |
| `p50` … `p99.9` | gauge, timer            | exact rank for gauges, `lower` to `upper` bucket for timers   |

Buckets of any width add up to the full range with no interpolation.

- Pass `calendar: 'day'`, `'week'`, or `'month'` with `timeZone` instead of `every` to align with local midnight and receive `date`.
- Pass `fill: true` (with `since` or `from`) to include empty buckets with `samples: 0` and no `value`.
- Pass `skipNaN` to skip NaN values from Prometheus summaries. Infinities still fail with `invalid`.
- Use `by` or `without` to group series. `avg` and percentiles merge exact counts and sums, never averages of averages.
- Query a timer's `_bucket` series with `op: 'increase'` and `by: ['le']` for a heatmap.

```ts
const { items: days } = await store.metrics.aggregate({ name: 'orders', since: '30d', op: 'sum', calendar: 'day', timeZone: 'Europe/Moscow' })
```

```python
days = (await store.metrics.aggregate(name="orders", since="30d", op="sum", calendar="day", time_zone="Europe/Moscow")).items
```

```go
days, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "orders", Since: 30 * 24 * time.Hour, Op: metrics.Sum,
	Calendar: tinystore.Day, TimeZone: "Europe/Moscow"})
```

```rust
let days = stats
    .query()
    .name("orders")
    .since(Duration::from_hours(30 * 24))
    .calendar(Calendar::Day, "Europe/Moscow")
    .aggregate(Op::Sum)?.items;
```

## Compute percentiles

A gauge percentile returns the exact nearest-rank sample, which picks a real recorded value instead of averaging two. A timer percentile returns exact bucket bounds `lower` and `upper`, with no `value`. Past the top bound, `upper` is `Infinity`.

Pass `estimate: true` to add an interpolated `estimate` field alongside `lower` and `upper`. A timer without `buckets` fails with `invalid`.

| Kept as                 | `p95` of `0.8, 41, 42, 43, 44` ms             |
|-------------------------|-----------------------------------------------|
| gauge                   | `value: 44`                                   |
| timer `[1,5,10,25,50]`  | `lower: 25`, `upper: 50`                      |
| timer, `estimate: true` | `lower: 25`, `upper: 50`, `estimate: 48.4375` |

## Page long reads and aggregates

Without `limit`, an answer larger than store memory fails with `limit`. Pass `limit` to stream a long range in pages.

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

- `read` pages hold 1 to 100,000 samples. A split series sets `more: true`.
- `aggregate` pages hold up to `limit` buckets and never split a bucket.
- `next` keeps the first page's `since` range. Pass the exact same query and `limit` with `after`.
- Each page reads its own snapshot, so writes behind the cursor are skipped and writes ahead appear.

## Compare now with usual

To spot slowdowns, `compare` checks the newest window against the median of earlier windows under one clock. For example, compare the last 15 minutes against the same time over the past week.

```ts
const now = await store.metrics.compare({
	name: 'moodle_call_ms',
	where: { source: 'server' },
	op: 'p50',
	window: '15m',
	against: '7d',
	sameHour: true,
})
// { value: 840, usual: 310, ratio: 2.7, samples: 412, windows: 7 }
```

```python
now = await store.metrics.compare(
    "moodle_call_ms", op="p50", window="15m", where={"source": "server"}, against="7d", same_hour=True
)
# Compared(value=840.0, usual=310.0, ratio=2.7, samples=412, windows=7)
```

```go
now, err := metrics.Compare(ctx, store, metrics.Comparison{
	Name: "moodle_call_ms", Where: metrics.Where{"source": "server"}, Op: metrics.Percentile(50),
	Window: 15 * time.Minute, Against: 7 * 24 * time.Hour, SameHour: true,
})
// now.Value, now.Usual and now.Ratio are *float64: nil when there is none
```

```rust
let now = store
    .metrics()?
    .query()
    .name("moodle_call_ms")
    .filter("source", "server")
    .compare(Op::Percentile(50.0), Duration::from_mins(15))
    .against(Duration::from_hours(7 * 24))
    .same_hour()
    .run()?;
// Compared { value: Some(840.0), usual: Some(310.0), ratio: Some(2.7), samples: 412, windows: 7 }
```

- Up to 1,000 earlier windows. More fails with `invalid`.
- `sameHour` compares against the same 24-hour offset each day (ignoring daylight saving shifts).
- Empty and partial windows are excluded from the median.
- Timer percentiles require `estimate: true` to compare as one number.
- Use `compareGroups` with `by` and `limit` to compare and page each group separately.

## Delete a series or aggregate in memory

`delete` removes one exact series and all its samples. Use it to drop a corrupted series listed by `damaged`.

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

In Rust, you can aggregate in-memory `Series` without opening a store. Use `ExactSum` to sum floats with one rounding step.

```rust
use tinystore::metrics::{self, ExactSum, Op, Series};

let requests = Series::counter("requests").sample(t0, 100.0).sample(t0 + Duration::from_secs(10), 150.0)
    .sample(t0 + Duration::from_secs(20), 20.0); // the process restarted
let minute = requests.query().from(t0).to(t0 + Duration::from_mins(1)).aggregate(Op::Increase)?;
// minute.buckets[0]: value 70, resets 1, as a store's query of these samples gives

let fleet = metrics::query(&[web1, web2]).calendar(Calendar::Day, "Europe/Moscow").aggregate(Op::Sum)?;
// one group: each series summed exactly, then the group, rounded once

let total: ExactSum = amounts.iter().copied().collect();
let paid = total.value(); // 1.0 for ten amounts of 0.1, where a float sum gives 0.9999999999999999
```

## Limits and defaults

| What                      | Limit or default             |
|---------------------------|------------------------------|
| Query memory bound        | 256 MiB default store memory |
| `read` page `limit`       | 1 to 100,000 samples         |
| `names` / label page size | 1,000 default                |
| `compare` earlier windows | 1,000 max                    |

## See also

- [Metrics](README.md): instruments, ingest, and `replace`.
- [Prometheus and self-metrics](prometheus-and-self-metrics.md): export Prometheus text and read `tinystore_` series.
- [Schedules and alerts](../jobs/schedules-and-alerts.md): run `compare` inside an alert.
- [API reference](../reference/api.md): every Metrics call in each language.
