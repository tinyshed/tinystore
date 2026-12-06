## Metrics, backup and the store

The handles: `aio::Store`, `aio::metrics::{Metrics, Query, List, Prometheus}`
and `aio::backup::BackupBuilder`. Each wraps its blocking handle and the
store's read pool. What a call takes and gives back, `Series`, `Op`,
`Aggregate`, `Latest`, `Plan`, the pages, `Description`, `Damage`, `Backup`,
is the blocking module's own type, re-exported by the aio module, so one `use`
serves.

### The store

```rust
use tinystore::{Options, Store};

let store = Store::open("data", Options::default())?;
let placed = store.tx(|tx| -> tinystore::Result<bool> {
    let left = tx.with(&stock).get("sku-1")?.unwrap_or(0);
    tx.with(&stock).set("sku-1", &(left - 1))?;
    Ok(left > 0)
})?;
store.close()?;
```

```rust
use tinystore::Options;
use tinystore::aio::Store;

let store = Store::open("data", Options::default())?;      // a plain call, as it is
let placed = store.tx(move |tx| -> tinystore::Result<bool> { // the same closure, on a pool thread
    let left = tx.with(&stock).get("sku-1")?.unwrap_or(0);
    tx.with(&stock).set("sku-1", &(left - 1))?;
    Ok(left > 0)
}).await?;
let tool: tinystore::Store = store.blocking();              // the same store, its blocking calls
store.close().await?;
```

- The read pool lives in the store: started by the first aio call that needs
  it, a thread a processor at most, an idle thread closed after a minute,
  stopped at `close`. An aio handle holds the pool and its store weakly, so it
  keeps nothing open, and one that outlives its store is `Closed` (STORE-03).
- `close().await` stops background work, closes every engine, the last opened
  first, and lets go of the directory, off the executor's thread. The last
  clone dropped still closes on the thread that drops it, blocking it as
  today: an async program awaits `close`.
- Inside `tx` the closure runs blocking, as today; what `tx.with` gives for an
  aio handle is kv's and jobs' section.

### Metrics

```rust
use std::time::SystemTime;
use tinystore::metrics::{Description, Series};

let stats = store.metrics()?;
let requests = stats.counter("http_requests_total").open()?;
requests.with(&[("route", "/notes")]).inc();
stats.ingest(&[Series::gauge("cpu").label("host", "web-1").sample(SystemTime::now(), 0.42)])?;
stats.describe("cpu", Description { unit: "%".into(), help: "Busy time of a core.".into() })?;
let held = stats.delete("cpu", [("host", "web-2")])?;
stats.flush()?;
```

```rust
use std::time::SystemTime;
use tinystore::aio::metrics::{Description, Series}; // the same values

let stats = store.metrics()?;                                // opening stays plain
let requests = stats.counter("http_requests_total").open()?; // instruments stay plain: memory only
requests.with(&[("route", "/notes")]).inc();
stats.ingest(&[Series::gauge("cpu").label("host", "web-1").sample(SystemTime::now(), 0.42)]).await?;
stats.describe("cpu", Description { unit: "%".into(), help: "Busy time of a core.".into() }).await?;
let held = stats.delete("cpu", [("host", "web-2")]).await?;
stats.flush().await?;
```

- `ingest` is a write: its checks, up to 10,000 samples, and the names it
  makes run on a pool thread, which queues it at `metrics.db`'s writer and
  returns; the future wakes at its commit. Once polled it commits, whether or
  not anyone still awaits it. Until the core has `ingest_then`, the pool
  thread runs today's blocking `ingest` and waits for the commit.
- `delete` and `flush` stay blocking calls on a pool thread: a delete waits
  for maintenance's pass to end, and a flush is several commits in turn.

### Query

```rust
let cpu = stats.query().name("cpu").filter("host", "web-1").since(Duration::from_hours(1)).read()?;
let p95 = stats.query().name("http_request_ms").since(Duration::from_hours(1))
    .every(Duration::from_mins(5)).aggregate(Op::Percentile(95.0))?;
let newest = stats.query().name("cpu").since(Duration::from_mins(5)).latest()?;
let month = stats.query().name("cpu").since(Duration::from_hours(30 * 24));
let plan = month.clone().every(Duration::from_hours(1)).explain(Op::Avg)?;
```

```rust
let cpu = stats.query().name("cpu").filter("host", "web-1").since(Duration::from_hours(1)).read().await?;
let p95 = stats.query().name("http_request_ms").since(Duration::from_hours(1))
    .every(Duration::from_mins(5)).aggregate(Op::Percentile(95.0)).await?;
let newest = stats.query().name("cpu").since(Duration::from_mins(5)).latest().await?;
let month = stats.query().name("cpu").since(Duration::from_hours(30 * 24));
let plan = month.clone().every(Duration::from_hours(1)).explain(Op::Avg).await?;

match tokio::time::timeout(Duration::from_secs(2), month.read()).await {
    Ok(series) => draw(series?),
    Err(_) => {} // dropped on expiry: the read stopped where it was, its reader and memory back
}
```

- A query's checks run at its first poll, on the polling thread: `since`
  becomes its absolute start there, and an invalid range or condition fails
  without taking a pool thread. The read then runs on the pool under a token
  the future cancels when it is dropped (STORE-09).

### Pages and descriptions

```rust
let page = stats.names().prefix("http_").page()?;
let routes = stats.label_values("http_requests_total", "route").prefix("/api").page()?.values;
let Description { unit, help } = stats.description("cpu")?;
let broken = stats.damaged()?;
```

```rust
let page = stats.names().prefix("http_").page().await?;
let routes = stats.label_values("http_requests_total", "route").prefix("/api").page().await?.values;
let Description { unit, help } = stats.description("cpu").await?;
let broken = stats.damaged().await?;
```

- `description` reads one row by its key: inline, as a point read, when a
  reader is free; on the pool when every reader is busy.

### Prometheus

```rust
let web = stats.prometheus().label("instance", "web-1");
web.ingest(&body)?;
```

```rust
let web = stats.prometheus().label("instance", "web-1");
web.ingest(&body).await?; // parsed on a pool thread, then queued at the writer as `ingest` is
```

### Backup

```rust
let backup = store.backup().include("secret.key").write("backups/nightly.zip")?;
tinystore::backup::restore("backups/nightly.zip", "restored")?; // before Store::open
```

```rust
let backup = store.backup().include("secret.key").write("backups/nightly.zip").await?;
let sent = store.backup().write_to(upload).await?;             // upload: impl Write + Send + 'static
tinystore::backup::restore("backups/nightly.zip", "restored")?; // stays blocking: no store, no pool yet
```

- A backup runs on a pool thread, minutes on a large store, each engine
  copying its file while it keeps working, as today. It changes nothing of the
  store, so a dropped one stops as a read does: its `.part` and its snapshot
  are removed.

### Every call

| Blocking                                                                | aio                                                                                               | Runs                                                             | Dropped                                                          |
|-------------------------------------------------------------------------|---------------------------------------------------------------------------------------------------|------------------------------------------------------------------|------------------------------------------------------------------|
| `Store::open(dir, options) -> Result<Store>`                            | `aio::Store::open(dir, options) -> Result<aio::Store>`                                            | inline, a plain call                                             | no future                                                        |
| `Store::open_beside(dir) -> Result<Store>`                              | `aio::Store::open_beside(dir) -> Result<aio::Store>`                                              | inline, a plain call                                             | no future                                                        |
| none                                                                    | `aio::Store::from(store)`, `store.blocking() -> Store`                                            | inline                                                           | no future                                                        |
| `dir`, `now`, `memory`, `keep_free` and the other getters               | the same, plain                                                                                   | inline, no I/O                                                   | no future                                                        |
| `store.tx(work) -> Result<T, E>`                                        | `async fn tx(&self, work: impl FnOnce(&Tx<'_>) -> Result<T, E> + Send + 'static) -> Result<T, E>` | pool: the closure, blocking, holds the writer                    | polled: runs to its end or its bound                             |
| `store.close() -> Result<()>`                                           | `async fn close(&self) -> Result<()>`                                                             | pool, or a thread of its own                                     | polled: closes to its end                                        |
| the last clone dropped                                                  | the last clone dropped                                                                            | the dropping thread, blocking, as today                          | closes the store                                                 |
| `store.metrics() -> Result<Metrics>`                                    | `fn metrics(&self) -> Result<aio::metrics::Metrics>`                                              | inline, plain; the first migrates metrics.db                     | no future                                                        |
| `stats.ingest(series: &[Series]) -> Result<()>`                         | `async fn ingest(&self, series: &[Series]) -> Result<()>`                                         | writer, checked and queued from a pool thread                    | unpolled: nothing; polled: commits, its answer dropped           |
| `stats.prometheus() -> Prometheus`, `label`, `at`, `keep`               | `fn prometheus(&self) -> aio::metrics::Prometheus`, the same builder                              | inline                                                           | no future                                                        |
| `Prometheus::ingest(&self, text: impl AsRef<[u8]>) -> Result<()>`       | `async fn ingest(&self, text: impl AsRef<[u8]>) -> Result<()>`                                    | writer, parsed and queued from a pool thread                     | polled: commits                                                  |
| `stats.query() -> Query` and its builder                                | `fn query(&self) -> aio::metrics::Query`, the same builder                                        | inline                                                           | no future                                                        |
| `Query::read(&self) -> Result<Vec<Series>>`                             | `async fn read(&self) -> Result<Vec<Series>>`                                                     | checks at the first poll, the read on the pool                   | stops: statement interrupted, reader and memory back             |
| `Query::aggregate(&self, op: Op) -> Result<Vec<Aggregate>>`             | `async fn aggregate(&self, op: Op) -> Result<Vec<Aggregate>>`                                     | checks at the first poll, the read on the pool                   | stops                                                            |
| `Query::latest(&self) -> Result<Vec<Latest>>`                           | `async fn latest(&self) -> Result<Vec<Latest>>`                                                   | checks at the first poll, the read on the pool                   | stops                                                            |
| `Query::explain(&self, op: impl Into<Option<Op>>) -> Result<Plan>`      | `async fn explain(&self, op: impl Into<Option<Op>>) -> Result<Plan>`                              | checks at the first poll, the read on the pool                   | stops                                                            |
| `names()`, `label_names`, `label_values` and their builder              | the same, as `aio::metrics::List<P>`                                                              | inline                                                           | no future                                                        |
| `List<NamePage>::page(self) -> Result<NamePage>`                        | `async fn page(self) -> Result<NamePage>`                                                         | pool                                                             | stops                                                            |
| `List<LabelPage>::page(self) -> Result<LabelPage>`                      | `async fn page(self) -> Result<LabelPage>`                                                        | pool                                                             | stops                                                            |
| `List<ValuePage>::page(self) -> Result<ValuePage>`                      | `async fn page(self) -> Result<ValuePage>`                                                        | pool                                                             | stops                                                            |
| `stats.describe(name, description) -> Result<()>`                       | `async fn describe(&self, name: &str, description: Description) -> Result<()>`                    | writer; the pool, blocking, until `describe_then`                | polled: commits                                                  |
| `stats.description(name) -> Result<Description>`                        | `async fn description(&self, name: &str) -> Result<Description>`                                  | inline, one row by its key; the pool when no reader is free      | inline: answered in its poll; pool: stops                        |
| `stats.damaged() -> Result<Vec<Damage>>`                                | `async fn damaged(&self) -> Result<Vec<Damage>>`                                                  | pool                                                             | stops                                                            |
| `stats.delete(name, labels) -> Result<bool>`                            | `async fn delete(&self, name: &str, labels: impl IntoIterator<Item = (K, V)>) -> Result<bool>`    | pool, blocking: it waits for maintenance's pass                  | polled: runs to its end                                          |
| `stats.flush() -> Result<()>`                                           | `async fn flush(&self) -> Result<()>`                                                             | pool, blocking: commits in turn under the totals' lock           | polled: runs to its end                                          |
| `counter`, `gauge`, `timer`, … with `open`, and every instrument's call | the same types, plain                                                                             | inline: memory only; `open` reads kinds and may make names, once | no future                                                        |
| `stats.recorder()`, `Recorder::buckets`, the `metrics` crate's macros   | the same                                                                                          | inline; a name's first macro opens its instrument                | no future                                                        |
| `metrics::maintain(&store) -> Result<Maintenance>`                      | stays blocking                                                                                    | the caller's thread                                              | no future                                                        |
| `store.backup() -> BackupBuilder`, `include`, `include_encryption_key`  | `fn backup(&self) -> aio::backup::BackupBuilder`, the same builder                                | inline                                                           | no future                                                        |
| `BackupBuilder::write(self, path: impl AsRef<Path>) -> Result<Backup>`  | `async fn write(self, path: impl AsRef<Path>) -> Result<Backup>`                                  | pool                                                             | stops: its `.part` and its snapshot removed, the store unchanged |
| `BackupBuilder::write_to(self, out: impl Write) -> Result<Backup>`      | `async fn write_to(self, out: impl Write + Send + 'static) -> Result<Backup>`                     | pool; `out` is written on the pool thread                        | stops: what `out` holds is no backup                             |
| `backup::restore(archive, dir) -> Result<Backup>`                       | stays blocking                                                                                    | the caller's thread, before a store opens                        | no future                                                        |
