# Metrics

Count requests, track queue sizes, and time handlers in `metrics.db` without running a separate metrics server. You can also ingest samples from other tools and query exact totals or percentiles in your app.

```ts
const requests = store.metrics.counter<'route'>('http_requests_total')
const latency = store.metrics.timer('http_request_ms', { buckets: [5, 10, 25, 50, 100, 250, 500, 1000] })

requests.with({ route: '/notes' }).inc()
await latency.measure(() => handle(request))
const { items: p95 } = await store.metrics.aggregate({ name: 'http_request_ms', since: '1h', every: '5m', op: 'p95' })
```

```python
requests = store.metrics.counter("http_requests_total")
latency = store.metrics.timer("http_request_ms", buckets=[5, 10, 25, 50, 100, 250, 500, 1000])

requests.labels(route="/notes").inc()
async with latency.measure():
    await handle(request)
p95 = (await store.metrics.aggregate(name="http_request_ms", since="1h", every="5m", op="p95")).items
```

```go
requests, err := metrics.OpenCounter(store, "http_requests_total")
latency, err := metrics.OpenTimer(store, "http_request_ms", metrics.Buckets(5, 10, 25, 50, 100, 250, 500, 1000))

requests.With("route", "/notes").Inc()
timing := latency.Start()
handle(request)
timing.Stop()
p95, err := metrics.Aggregate(ctx, store, metrics.Query{
	Name: "http_request_ms", Since: time.Hour, Every: 5 * time.Minute, Op: metrics.Percentile(95),
})
```

```rust
let stats = store.metrics()?;
let requests = stats.counter("http_requests_total").open()?;
let latency = stats
    .timer("http_request_ms")
    .buckets(Buckets::Bounds(vec![5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0]))
    .open()?;

requests.with(&[("route", "/notes")]).inc();
latency.measure(|| handle(&request));
let p95 = stats.query().name("http_request_ms").since(Duration::from_hours(1)).every(Duration::from_mins(5)).aggregate(Op::Percentile(95.0))?.items;
```

Every sample is kept bit for bit, including `-0`, infinities, and NaN payloads, and aggregates are exact. The store's memory budget is the only query bound. Default retention is 30 days per metric name.

A series is one metric name with one combination of label values, such as `{ route: '/notes' }`.

## Measure with instruments

Instruments (counters, gauges, timers, and histograms) count in memory and never wait. Totals write to `metrics.db` every 15 seconds, on `flush()`, before `read`, `aggregate`, or `latest`, and on close.

```ts
const requests = store.metrics.counter<'route' | 'status'>('http_requests_total', { help: 'Requests served.' })
requests.with({ route: '/notes', status: 200 }).inc()

const depth = store.metrics.gauge('queue_depth', { unit: 'jobs' })
depth.set(12)
store.metrics.gaugeFunc('open_tickets', () => db.scalar`select count(*) from tickets where open`)

const latency = store.metrics.timer('http_request_ms', { buckets: [5, 10, 25, 50, 100, 250, 500, 1000] })
const user = await latency.with({ route: '/users' }).measure(() => users.get(id))
latency.with({ route: '/sync' }).record(performance.now() - started) // milliseconds
```

```python
requests = store.metrics.counter("http_requests_total", help="Requests served.")
requests.labels(route="/notes", status=200).inc()

depth = store.metrics.gauge("queue_depth", unit="jobs")
depth.set(12)
store.metrics.gauge_func("open_tickets", lambda: db.scalar("select count(*) from tickets where open"))

latency = store.metrics.timer("http_request_ms", buckets=[5, 10, 25, 50, 100, 250, 500, 1000])
async with latency.labels(route="/users").measure():
    user = await users.get(user_id)
latency.labels(route="/sync").record(elapsed)  # a timedelta
```

```go
requests, err := metrics.OpenCounter(store, "http_requests_total", metrics.Help("Requests served."))
requests.With("route", "/notes", "status", "200").Inc()

depth, err := metrics.OpenGauge(store, "queue_depth", metrics.Unit("jobs"))
depth.Set(12)
err = metrics.OpenGaugeFunc(store, "open_tickets", func(ctx context.Context) (float64, error) {
	return sqldb.Scalar[float64](ctx, db, `select count(*) from tickets where open`)
})

latency, err := metrics.OpenTimer(store, "http_request_ms", metrics.Buckets(5, 10, 25, 50, 100, 250, 500, 1000))
defer latency.With("route", "/users").Start().Stop() // records when the function returns
latency.With("route", "/sync").Record(time.Since(started))
```

```rust
let stats = store.metrics()?;
let requests = stats.counter("http_requests_total").help("Requests served.").open()?;
requests.with(&[("route", "/notes"), ("status", "200")]).inc();

let depth = stats.gauge("queue_depth").unit("jobs").open()?;
depth.set(12.0);

let latency = stats.timer("http_request_ms").buckets(&[5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0]).open()?;
let user = latency.with(&[("route", "/users")]).measure(|| users.get(id));
```

| Instrument | Stores                                                             |
|------------|--------------------------------------------------------------------|
| counter    | growing total shared across all processes connected to the store   |
| gauge      | value at each flush (use an `instance` label for multiple writers) |
| timer      | `_count`, `_sum`, `_max`, and optional `_bucket` series in ms      |
| histogram  | same series as a timer for non-duration numbers                    |

A crash loses at most 15 seconds in the store process, or about 1 second in a client SDK. Negative counter adds, NaN, and infinity fail with `invalid` on instruments.

Never put user IDs or request IDs in labels, because each unique label set creates a new series in `metrics.db`. Use [records](../records/README.md) for per-user details. Past 2,000 label sets per instrument between flushes, extra sets fold into `{ __overflow: 'true' }`.

A timer needs `buckets` (or `'exponential'`) to compute percentiles. `gaugeFunc` reads a live value at each flush, and in Rust it must not block.

```ts
await store.metrics.flush() // written now; before a short program exits
```

```python
await store.metrics.flush()
```

```go
err = metrics.Flush(ctx, store)
```

```rust
stats.flush()?;
```

## Ingest samples from elsewhere

Use `ingest` to write batches of `gauge`, `counter`, or `histogram` samples. It commits all or none and is visible to reads right away. A crash of the program loses none, but a power loss can take the last ones. Two programs that ingest the same series overwrite each other, so give each an `instance` label.

```ts
await store.metrics.ingest({
	name: 'cpu',
	kind: 'gauge',
	labels: { host: 'web-1' },
	samples: [[new Date('2026-10-11T09:00:00Z'), 0.42], [new Date('2026-10-11T09:00:15Z'), 0.47]],
})
await store.metrics.ingest([cpu, memory, disk]) // all or none
await store.metrics.ingest({ name: 'cpu', kind: 'gauge', labels, times, values }) // as two columns
await store.metrics.ingest({ name: 'signups_total', kind: 'counter', labels: {}, samples, keep: '730d' })
```

```python
await store.metrics.ingest(Series(name="cpu", kind="gauge", labels={"host": "web-1"}, samples=[(at, 0.42), (later, 0.47)]))
await store.metrics.ingest([cpu, memory, disk])  # all or none
await store.metrics.ingest(Series(name="cpu", kind="gauge", labels=labels, times=times, values=values))
await store.metrics.ingest(Series(name="signups_total", kind="counter", labels={}, samples=samples, keep="730d"))
```

```go
err := metrics.Ingest(ctx, store, metrics.Series{
	Name: "cpu", Kind: metrics.KindGauge, Labels: metrics.Labels{"host": "web-1"},
	Samples: []metrics.Sample{{At: at, Value: 0.42}, {At: later, Value: 0.47}},
})
err = metrics.Ingest(ctx, store, cpu, memory, disk) // all or none
```

```rust
let stats = store.metrics()?;
stats.ingest(&[Series::gauge("cpu").label("host", "web-1").sample(at, 0.42).sample(later, 0.47)])?;
```

Resending the exact same timestamps and bit patterns changes nothing, even after the store compresses older samples into blocks. A new value behind that series' packed watermark fails the whole call with `too old`. Packed counters cannot change.

Each name has one kind and one `keep` span. While the store is open, a second `keep` for the same name fails with `invalid`. Raise `maxSeries` when opening the store if you need more than 100,000 series. A series gives its place back only when all its samples have expired.

```ts
const store = await open('./data', { maxSeries: 1_000_000 })
```

```python
store = await tinystore.open("./data", max_series=1_000_000)
```

```go
store, err := tinystore.Open(ctx, "./data", tinystore.MaxSeries(1_000_000))
```

```rust
let store = Store::open("./data", Options { max_series: 1_000_000, ..Options::default() })?;
```

## Replace gauge ranges

Use `replace` to correct past gauge values after the store has packed them, such as yesterday's revenue after a refund.

```ts
const day = (back: number) => new Date(Date.UTC(2026, 10, 3 - back)) // midnight, `back` days before 3 November
// the last three days, read again from the shop's database: a refund took 100 off yesterday
const revenue = { name: 'revenue', kind: 'gauge', labels: { shop: 'msk' }, samples: [[day(3), 1000], [day(2), 1000], [day(1), 900]] } as const
await store.metrics.replace(revenue, { from: day(3), to: day(0) })
await store.metrics.replace(revenue, { from: day(3), to: day(0) }) // the next run reads the same: nothing changes
```

```python
def day(back: int) -> datetime:  # midnight, `back` days before 3 November
    return datetime(2026, 11, 3, tzinfo=UTC) - timedelta(days=back)

# the last three days, read again from the shop's database: a refund took 100 off yesterday
samples = [(day(3), 1000), (day(2), 1000), (day(1), 900)]
revenue = Series(name="revenue", kind="gauge", labels={"shop": "msk"}, samples=samples)
await store.metrics.replace(revenue, from_=day(3), to=day(0))
await store.metrics.replace(revenue, from_=day(3), to=day(0))  # the next run reads the same: nothing changes
```

```go
day := func(back int) time.Time { return time.Date(2026, 11, 3-back, 0, 0, 0, 0, time.UTC) } // midnight, back days before 3 November
// the last three days, read again from the shop's database: a refund took 100 off yesterday
revenue := metrics.Series{Name: "revenue", Kind: metrics.KindGauge, Labels: metrics.Labels{"shop": "msk"},
	Samples: []metrics.Sample{{At: day(3), Value: 1000}, {At: day(2), Value: 1000}, {At: day(1), Value: 900}}}
err := metrics.Replace(ctx, store, revenue, day(3), day(0))
err = metrics.Replace(ctx, store, revenue, day(3), day(0)) // the next run reads the same: nothing changes
```

```rust
let stats = store.metrics()?;
let day = |back: u64| UNIX_EPOCH + Duration::from_secs(1_793_664_000 - back * 86_400); // midnight, `back` days before 3 November
// the last three days, read again from the shop's database: a refund took 100 off yesterday
let revenue = Series::gauge("revenue").label("shop", "msk");
let revenue = revenue.sample(day(3), 1000.0).sample(day(2), 1000.0).sample(day(1), 900.0);
stats.replace(&revenue, day(3)..day(0))?;
stats.replace(&revenue, day(3)..day(0))?; // the next run reads the same: nothing changes
```

`replace` swaps every sample in `[from, to)` in one atomic write. A sample in that range that you leave out is deleted. It works only on gauges. Counters and histograms fail with `invalid`.

## Ingest Prometheus text

Fetch an exporter's `/metrics` body in your app and pass it to `ingestPrometheus`. It accepts Prometheus text and OpenMetrics formats.

```ts
const text = await (await fetch('http://web-1:9100/metrics')).text()
await store.metrics.ingestPrometheus(text, { labels: { instance: 'web-1' } })
```

```python
text = httpx.get("http://web-1:9100/metrics").text
await store.metrics.ingest_prometheus(text, labels={"instance": "web-1"})
```

```go
resp, err := http.Get("http://web-1:9100/metrics")
body, err := io.ReadAll(resp.Body)
err = metrics.IngestPrometheus(ctx, store, body, metrics.Labels{"instance": "web-1"})
```

```rust
let stats = store.metrics()?;
let web = stats.prometheus().label("instance", "web-1");
web.ingest(&body)?; // body: the text of http://web-1:9100/metrics, from any HTTP client
```

The whole body is parsed before anything writes. If an added label already exists in the text, the call fails with `invalid`.

## Record from the Rust metrics crate

In Rust, install the store's recorder to capture `metrics` crate macros directly into `metrics.db`.

```rust
let stats = store.metrics()?;
metrics::set_global_recorder(stats.recorder().buckets("http_request_ms", &[5.0, 25.0, 100.0, 500.0]))?;

metrics::counter!("http_requests_total", "route" => "/notes").increment(1);
metrics::gauge!("queue_depth").set(12.0);
metrics::histogram!("http_request_ms").record(started.elapsed().as_secs_f64() * 1000.0);
```

A process allows only one global recorder. Its series flush with the store's own instruments.

## Limits and defaults

| What                      | Limit or default                    |
|---------------------------|-------------------------------------|
| Default `keep`            | 30 days                             |
| Instrument flush interval | 15 s (SDK sends every 1 s)          |
| Label sets per instrument | 2,000 max (`__overflow` past bound) |
| Series per store          | 100,000 default (`maxSeries`)       |
| One `ingest` or text body | 100,000 samples or 32 MiB           |
| One `replace`             | 10,000 samples or 4 MiB             |
| Sample time window        | `keep` ago to 10 minutes ahead      |

## See also

- [Reading metrics](reading.md): query samples, compute exact aggregates, and compare windows.
- [Prometheus and self-metrics](prometheus-and-self-metrics.md): export Prometheus text and read `tinystore_` series.
- [Counters, rate limits, and quotas](../kv/limits.md): durable totals and rate limits in KV.
- [API reference](../reference/api.md): every Metrics call in each language.
