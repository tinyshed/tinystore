# Prometheus and self-metrics

If you already run Prometheus or VictoriaMetrics, export the newest sample of each series in Prometheus text format for scraping. Turn on `selfMetrics` to record the store's own commits, memory, disk, and jobs in `metrics.db`.

## Export Prometheus text

Only Rust has the library `exposition()` call. Bun, Node, Python, and Go programs use the command line beside the running store.

```rust
let stats = store.metrics()?;
let mut body = Vec::new();
let written = stats.exposition().only_prefix("shop_").write(&mut body)?; // Written { names, series, skipped }
```

```sh
tinystore metrics ./data export --only-prefix shop_
```

The output uses Prometheus text format `0.0.4`, which Prometheus 2 and VictoriaMetrics scrape.

- Every family includes `# HELP`, `# TYPE`, and each series' newest value with its millisecond timestamp.
- Pass `timestamps(false)` (or `--no-timestamps`) for node_exporter's textfile collector and Pushgateway.
- Pass `only_prefix` to select names and `since` to skip stale series.
- Characters outside letters, digits, `_`, and `:` become `_`. Colliding names or labels are omitted and counted in `skipped`.
- Values keep `-0`, `+Inf`, `-Inf`, and `NaN` (without NaN payloads).
- The exposition flushes your program's instruments first, then reads names and series 1,000 at a time to bound memory.

```rust
let live = stats.exposition().since(Duration::from_mins(5)).write(&mut body)?;
```

## Record the store's own metrics

Self-metrics are off by default. Enable them when opening the store to record `tinystore_` series in `metrics.db`.

```ts
const store = await open('./data', { selfMetrics: true })
const alone = await open('./data', { selfMetrics: { system: false } }) // the machine left out
```

```python
store = await tinystore.open("./data", self_metrics=True)
alone = await tinystore.open("./data", self_metrics={"system": False})
```

```go
store, err := tinystore.Open(ctx, "./data", tinystore.SelfMetrics())
alone, err := tinystore.Open(ctx, "./data", tinystore.SelfMetrics(tinystore.WithoutSystem()))
```

```rust
let store = Store::open("./data", Options { self_metrics: Some(SelfMetrics::default()), ..Options::default() })?;
let alone = SelfMetrics { system: false };
```

```sh
tinystore serve ./data --self-metrics
```

Query them like any other series.

```ts
const { items: slow } = await store.metrics.aggregate({ name: 'tinystore_commit_ms', since: '1h', every: '1m', op: 'max', by: ['file'] })
```

```python
slow = (await store.metrics.aggregate(name="tinystore_commit_ms", since="1h", every="1m", op="max", by=["file"])).items
```

```go
slow, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "tinystore_commit_ms", Since: time.Hour, Every: time.Minute,
	Op: metrics.Max, By: []string{"file"}})
```

```rust
let slow = store
    .metrics()?
    .query()
    .name("tinystore_commit_ms")
    .since(Duration::from_hours(1))
    .every(Duration::from_mins(1))
    .by(&["file"])
    .aggregate(Op::Max)?.items;
```

| Area      | Key series                                                                                                     |
|-----------|----------------------------------------------------------------------------------------------------------------|
| Store     | `tinystore_commits_total`, `_commit_ms`, `_writer_wait_ms`, `_file_bytes`, `_wal_bytes`, `_readers_open`       |
| Resources | `tinystore_memory_used_bytes`, `_memory_limit_bytes`, `_disk_free_bytes`, `_background_failures_total`         |
| Machine   | `tinystore_process_memory_bytes`, `_process_cpu_percent`, `_system_memory_*`, `_system_cpu_percent`, `_load`   |
| Jobs      | `tinystore_jobs_completed_total`, `_failed_total`, `_retried_total`, `_run_ms`, `_claim_delay_ms`, `_waiting`  |
| KV / Once | `tinystore_kv_expired_total`, `tinystore_once_builds_total`, `_build_failures_total`, `_stale_total`           |
| Other     | `tinystore_records_events_total`, `_lines_dropped_total`, `tinystore_blobs_damaged_total`, `tinystore_locks_*` |

Self-metrics record through memory instruments and flush every 15 seconds. They never open a transaction on a write path and never fail a write.

- Set `system: false` to omit process and OS series. CPU series start 15 seconds after open.
- Only the first 32 databases or engine label values get named labels. The rest fold into `__overflow`.
- Names starting with `tinystore_` are reserved. Writing one with your own instrument or `ingest` fails with `invalid`.

## Limits and defaults

| What                  | Value                          |
|-----------------------|--------------------------------|
| Exposition format     | Prometheus text `0.0.4`        |
| Exposition read batch | 1,000 names and 1,000 series   |
| `selfMetrics` default | off                            |
| Self-metric label cap | 32 values (`__overflow` after) |
| Flush interval        | 15 seconds                     |

## See also

- [Metrics](README.md): instruments and ingesting Prometheus text.
- [Reading metrics](reading.md): query and aggregate `tinystore_` series.
- [Running in production](../operate/running.md): alerting on store health.
- [API reference](../reference/api.md): every Metrics call in each language.
