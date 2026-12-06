# Rust async: the foundation (draft for the owner, 2026-10-24)

What every engine's async calls share. The owner chose the shape: redis-style,
an `aio` module beside the blocking API, behind a cargo feature, for 0.1.1.

## The shape

```toml
tinystore = { version = "0.1", features = ["async"] }
```

```rust
use tinystore::Options;
use tinystore::aio::Store;

let store = Store::open("data", Options::default())?;            // opening stays a plain call
let sessions = store.bucket::<Session>("sessions").open()?;     // so does opening a handle
let session = sessions.get("42").await?;                        // every call that reads or writes is awaited
sessions.set("42", &session).await?;
```

- `tinystore::aio` mirrors the blocking API: the same types by name
  (`aio::Store`, `aio::Bucket<T>`, `aio::Database`, `aio::Queue<T>`…), the
  same builders, the same verbs, each call an `async fn` or a `Stream`. A
  newcomer who knows one knows the other.
- The blocking API does not change. `aio` is a thin layer over it and the
  core's completions; the SDKs do not change either.
- `aio::Store::from(store)` and `store.blocking()` cross between the two, so a
  program can use both: a CLI tool blocking, its server async, one store.
- Feature `async` turns on `store`; each engine's async calls exist where its
  feature is on, as the blocking ones do.

## No runtime

- No tokio, async-std or smol dependency: the futures are hand-written and
  wake through `std::task::Waker`, so they run on any executor.
- One small dependency for streams: `futures-core`, for the `Stream` trait
  every runtime's stream helpers take (`tokio-stream`, `futures::StreamExt`).
  It has no code to run and no runtime. **Owner's call**: the alternative is
  an inherent `async fn next(&mut self)` with no trait, which works in
  `while let` but not with `StreamExt`.
- Nothing needs `spawn`: a worker is a future the program spawns on its own
  runtime (`tokio::spawn(worker)`), and it runs its jobs concurrently inside
  that future.

## Where the work runs

| Call                                                          | Runs                                                             | Why                                                                                   |
|---------------------------------------------------------------|------------------------------------------------------------------|---------------------------------------------------------------------------------------|
| a write (set, exec, add, append, ingest, put…)                | queued at the file's writer; the future waits for its completion | the core already answers a grouped write through a callback: no thread waits          |
| a point read (a key's get, a counter, a setting)              | inline, on the polling thread                                    | microseconds and bounded, as the pipe answers them inline today                       |
| any other read (a query, a list page, an aggregate, a search) | on the store's read pool, a thread a call                        | SQLite is synchronous; a long read must not hold the executor's thread                |
| a wait (a lock, a once run under way, a job to claim)         | a waiter in the engine's queue; no thread                        | the engines already wake their waiters through callbacks                              |
| a transaction                                                 | its closure on the read pool's thread, blocking, as today        | a transaction holds the file's writer: it must not wait on the program's own `.await` |

- The read pool is the store's, started on first use, threads at most one a
  processor (as the records read-ahead), stopped with the store, idle threads
  closed after a minute as idle readers are. It is the store's own threads
  that AGENTS.md allows ("Only the store starts threads that outlive a call").

## Dropping a future

- **Lazy, as `async fn` is**: a call does nothing until its future is first
  polled. A future built and dropped unpolled reads and writes nothing.
- **A read that is dropped stops**: its `CancellationToken` is cancelled, the
  SQLite statement is interrupted, the reader goes back at once (STORE-09).
  This is what an HTTP handler wants when its client goes away.
- **A write that was polled commits** whether or not anyone still waits: a
  grouped write cannot leave a commit half-way. Its result is dropped. This is
  the one rule a program must know, said on the module page, as tokio says
  which of its calls are cancel-safe.
- A transaction that was polled runs to its end or its bound, like a write.

## Errors, bounds, timeouts

- The same `tinystore::Error` and `ErrorKind`; a dropped read's error is never
  seen, a cancelled one (`token.cancel()` from elsewhere) is `Cancelled`.
- A timeout is the runtime's (`tokio::time::timeout(d, db.all(q))`): dropping
  on expiry stops the read, as above. `CancellationToken::timeout` still works
  around an awaited call for the runtime-free way.

## What stays blocking

- `Store::open`, `close` (also offered as `close().await` on the pool),
  `*.open()` of a handle: fast or done once at start; a first open may
  migrate a file, which is why a program opens its handles at start.
- Instruments (`counter.add`, `gauge.set`, timers): memory only, no I/O.
- The logger and the console: lines go to a buffer, never awaited.

# Rust async: the decisions taken (2026-10-24, for the owner to read)

The eight engine drafts asked the same questions in different words. One
answer each, for every engine, so that the async API has one shape. Each is
easy to change later: say which.

| #  | Question                                      | Taken                                                                                                                                     | Why                                                                                        |                                                                                                    |                                                                 |
|----|-----------------------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------|--------------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------------------|-----------------------------------------------------------------|
| 1  | Where the types live                          | mirror the blocking modules: `tinystore::aio::Store`, `aio::kv::Bucket`, `aio::sql::Database`, `aio::metrics::Query`…                     | the blocking API has a module an engine; flat names clash (`Query`, `List`, `Page`, `All`) |                                                                                                    |                                                                 |
| 2  | A future's lifetime                           | `Send + 'static`: a call clones its handle and owns its arguments (a value is serialized when the call is made)                           | `tokio::spawn(db.all(q))` must compile                                                     |                                                                                                    |                                                                 |
| 3  | Who runs a commit an async write starts       | never the polling thread: the core gets a submit whose leader is a pool thread, so SQLite and the sync stay off the executor              | a commit is a sync of the disk: milliseconds the executor must not lose                    |                                                                                                    |                                                                 |
| 4  | A point read when no reader is free           | try an idle reader inline; none free, the call goes to the pool                                                                           | never park the executor's thread                                                           |                                                                                                    |                                                                 |
| 5  | A step in memory that must flush              | inline when it fits; a step that would flush goes to the pool                                                                             | counters and rate limits stay microseconds, a flush never blocks the executor              |                                                                                                    |                                                                 |
| 6  | The pool                                      | one pool of the store's threads: the wire's workers moved out of `wire`, shared by the pipe and `aio`, idle threads closed after a minute | one bound, one line of transactions per database for both                                  |                                                                                                    |                                                                 |
| 7  | A dropped transaction still in its line       | it runs: once polled, a write runs, whatever it is                                                                                        | one rule a program must know                                                               |                                                                                                    |                                                                 |
| 8  | A transaction's closure                       | blocking, `FnOnce(&Tx) -> Result<T, E> + Send + 'static`, run on the pool; a panic rolls back and resumes at `.await`                     | a transaction holds a writer: it must not wait for the program's awaits                    |                                                                                                    |                                                                 |
| 9  | `once.run`'s function                         | `impl FnOnce() -> F` where `F: Future<Output = Result<V, E>> + Send`: `panels.run(key,                                                    |                                                                                            | async { ... })`                                                                                    | async closures cannot say their future is `Send` on stable Rust |
| 10 | A hold of a lock                              | `lock.hold(                                                                                                                               | lease                                                                                      | async move { ... }).await`, the lease owned; a lost lease as blocking Rust: `lease.lost()` says so | same meaning in both APIs                                       |
| 11 | A setting and a publish                       | plain calls: `config.get()` reads memory, `channel.publish(&m)` queues in memory                                                          | nothing to wait for; as instruments                                                        |                                                                                                    |                                                                 |
| 12 | Loops over messages, events, settings         | `Stream`s: `channel.each()`, `events.tail()`, `config.watch()` (items `Snapshot<T>`); no handler form in `aio`                            | a program spawns its own task over a stream                                                |                                                                                                    |                                                                 |
| 13 | The `Stream` trait                            | `futures-core`, one small dependency with no runtime, behind `async` only                                                                 | works with `tokio_stream::StreamExt` and `futures::StreamExt`                              |                                                                                                    |                                                                 |
| 14 | A queue's worker                              | `queue.work(handler)` is a future the program spawns; it runs `concurrency` jobs at once inside it; `.until(signal)` stops it gracefully  | no runtime of our own                                                                      |                                                                                                    |                                                                 |
| 15 | A worker's handler                            | `Fn(V, Run) -> impl Future<Output = Result<(), E>> + Send`, the run by value                                                              | spawnable on a multi-threaded runtime                                                      |                                                                                                    |                                                                 |
| 16 | Rows                                          | decoded on the pool thread that read them; the row type `Send + 'static`                                                                  | decoding 64 MiB stays off the executor                                                     |                                                                                                    |                                                                 |
| 17 | Bytes of a file                               | `put` takes owned bytes; a read file is a `Stream` of 256 KiB pieces; an upload has `write(&[u8]).await` and `finish().await`             | `axum::body::Body::from_stream(file)` works; no I/O trait to choose between runtimes       |                                                                                                    |                                                                 |
| 18 | Handles crossing                              | every handle: `aio::kv::Bucket::from(bucket)` and `bucket.blocking()`, a clone of an `Arc`                                                | a CLI tool and a server share one store                                                    |                                                                                                    |                                                                 |
| 19 | Waits with their own timeout (`next_within`)  | none in `aio`: the runtime's `timeout(d, call)` drops the future, which stops a read                                                      | one way to time out                                                                        |                                                                                                    |                                                                 |
| 20 | Calls only tests make (`maintain`, `restore`) | blocking, as today                                                                                                                        | a store with background work never needs them                                              |                                                                                                    |                                                                 |
| 21 | A dropped backup                              | runs to its end, as a write                                                                                                               | one rule; a stop needs cancel points in the zip, later                                     |                                                                                                    |                                                                 |
| 22 | `close`                                       | `close().await` on a thread the call starts                                                                                               | no pool thread closes the pool it runs on                                                  |                                                                                                    |                                                                 |
| 23 | Streams of pages in sql                       | none in 0.1.1: `list` and `next` as in blocking Rust                                                                                      | the blocking API has none either                                                           |                                                                                                    |                                                                 |
| 24 | A memory wait                                 | a waiter in the store's memory, woken in order, its patience on the store's timer; no thread parks                                        | an async write must not park a thread for ten seconds                                      |                                                                                                    |                                                                 |

# The engines

Each section was drafted from the engine's public blocking API at 98a3242f. Where a section writes a flat name such as `aio::Bucket`, read it as decision 1 says: `aio::kv::Bucket`.

# kv: buckets, counters, limits, once and the store's transaction

Snapshot `98a3242f`. Every handle of kv has its `aio` twin of the same name,
opened the same way, with the same verbs; each call that reads, writes or
waits is awaited. Opening a handle stays a plain call, done once at start,
as the foundation says; `under`, `key` and the `KeyCall`'s options are plain
calls too, since they touch no file.

| A kv call                                                                | Runs                                                | Its future dropped                                  |
|--------------------------------------------------------------------------|-----------------------------------------------------|-----------------------------------------------------|
| a write of a key or a branch (`set`, `take`, `add`, `allow` of a quota…) | writer: queued, the future woken by its completion  | once polled, it commits; its answer is dropped      |
| a key's read (`get`, `entry`, `has`, a counter, a `peek`)                | inline, in the poll that starts it                  | nothing to stop: it answered in that poll           |
| what counts in memory (counters with `flush_every`, a rate limit)        | inline: a step in memory                            | nothing to stop                                     |
| a page (`list`, each page of `all`)                                      | pool                                                | the read stops and gives its reader back (STORE-09) |
| a `once` run waiting for the run under way                               | waiter in the engine's runs; no thread              | its waiter wakes nobody; nothing else changes       |
| `store.tx`                                                               | pool: its closure, blocking, holding kv.db's writer | runs to its end; its answer is dropped              |

A bucket opened from a database, `db.bucket(…)`, is the same `aio::Bucket`:
its writes queue at the database's writer through the same completions, since
a handle's file is the one it was opened in (`kv/scope.rs:147`).

## Bucket

Blocking, as `docs/guides/kv/README.md` shows it:

```rust
use std::time::Duration;
use tinystore::{Options, Store};

let store = Store::open("data", Options::default())?;
let sessions = store.bucket::<Session>("sessions").idle(Duration::from_hours(24 * 30)).open()?;
let codes = store.bucket::<i64>("sign-in-codes").ttl(Duration::from_mins(15)).open()?;

sessions.under(user_id).set(digest(&token), &session)?;
let session = sessions.under(user_id).get(digest(&token))?;
let user_id = codes.take(digest(&code))?; // read and delete in one write
sessions.under(user_id).clear()?; // signed out everywhere
```

`aio`:

```rust
use std::time::Duration;
use tinystore::Options;
use tinystore::aio::Store;

let store = Store::open("data", Options::default())?;
let sessions = store.bucket::<Session>("sessions").idle(Duration::from_hours(24 * 30)).open()?;
let codes = store.bucket::<i64>("sign-in-codes").ttl(Duration::from_mins(15)).open()?;

sessions.under(user_id).set(digest(&token), &session).await?;
let session = sessions.under(user_id).get(digest(&token)).await?;
let user_id = codes.take(digest(&code)).await?;
sessions.under(user_id).clear().await?;
```

A page and every key of a branch:

```rust
let page = targets.list(100, None)?;
let after = targets.list(100, page.next.as_deref())?;
for entry in sessions.under(user_id).all() {
    let entry = entry?;
    println!("{} until {:?}", entry.key, entry.expires_at);
}
```

```rust
use futures::StreamExt; // or tokio_stream::StreamExt: aio::All is a futures_core::Stream

let page = targets.list(100, None).await?;
let after = targets.list(100, page.next.as_deref()).await?;
let mut all = sessions.under(user_id).all();
while let Some(entry) = all.next().await {
    let entry = entry?;
    println!("{} until {:?}", entry.key, entry.expires_at);
}
```

`all` reads a page on the pool each time the one before is used up, and holds
no snapshot between pages (KV-13); dropping the stream stops the page under
way and reads no more.

An idle bucket's read can write: a key read in its last minute is renewed
before the read answers (KV-07, `kv/bucket.rs:703`). In `aio` that read runs
inline, queues the renewal at the writer, and answers once it commits; dropped
meanwhile, the renewal still commits. A renewal due later goes to the next
flush, as today.

| Call        | Blocking                                                               | aio                                                                          | Runs                                            | Built from                                                                            | A drop                                     |
|-------------|------------------------------------------------------------------------|------------------------------------------------------------------------------|-------------------------------------------------|---------------------------------------------------------------------------------------|--------------------------------------------|
| `bucket`    | `fn bucket<V: Value>(&self, name: &str) -> BucketBuilder<V>`           | the same on `aio::Store`, giving `aio::BucketBuilder<V>`                     | plain                                           | `kv/bucket.rs:63`                                                                     | -                                          |
| `ttl`       | `fn ttl(self, ttl: Duration) -> Self`                                  | the same                                                                     | plain                                           | `kv/bucket.rs:89`                                                                     | -                                          |
| `idle`      | `fn idle(self, idle: Duration) -> Self`                                | the same                                                                     | plain                                           | `kv/bucket.rs:95`                                                                     | -                                          |
| `encrypted` | `fn encrypted(self) -> Self`                                           | the same                                                                     | plain                                           | `kv/bucket.rs:114`                                                                    | -                                          |
| `open`      | `fn open(self) -> Result<Bucket<V>>`                                   | `fn open(self) -> Result<aio::Bucket<V>>`, not awaited                       | blocking, once at start                         | `kv/bucket.rs:119`                                                                    | -                                          |
| `under`     | `fn under(&self, owner: impl Key) -> Bucket<V>`                        | `fn under(&self, owner: impl Key) -> aio::Bucket<V>`                         | plain                                           | `kv/bucket.rs:367`                                                                    | -                                          |
| `key`       | `fn key(&self, key: impl Key) -> KeyCall<'_, V>`                       | `fn key(&self, key: impl Key) -> aio::KeyCall<'_, V>`                        | plain                                           | `kv/bucket.rs:261`                                                                    | -                                          |
| `set`       | `fn set(&self, key: impl Key, value: &V) -> Result<()>`                | `async fn set(&self, key: impl Key, value: &V) -> Result<()>`                | writer                                          | `put_raw_then`, `kv/bucket.rs:445`; the value encoded at the call, `kv/bucket.rs:321` | commits; answer dropped                    |
| `create`    | `fn create(&self, key: impl Key, value: &V) -> Result<bool>`           | `async fn create(&self, key: impl Key, value: &V) -> Result<bool>`           | writer                                          | `put_raw_then` with `Put::OnlyNew`, its `Stamp::written`                              | commits; answer dropped                    |
| `add`       | `fn add(&self, key: impl Key) -> Result<bool>`, `Bucket<()>`           | `async fn add(&self, key: impl Key) -> Result<bool>`                         | writer                                          | as `create`, `kv/bucket.rs:741`                                                       | commits; answer dropped                    |
| `get`       | `fn get(&self, key: impl Key) -> Result<Option<V>>`                    | `async fn get(&self, key: impl Key) -> Result<Option<V>>`                    | inline; writer for a renewal in its last minute | `read_cell`, `kv/bucket.rs:620`; the renewal blocks today, `kv/bucket.rs:711`         | nothing to stop; a renewal queued commits  |
| `entry`     | `fn entry(&self, key: impl Key) -> Result<Option<Entry<V>>>`           | `async fn entry(&self, key: impl Key) -> Result<Option<Entry<V>>>`           | as `get`                                        | `kv/bucket.rs:270`                                                                    | as `get`                                   |
| `has`       | `fn has(&self, key: impl Key) -> Result<bool>`                         | `async fn has(&self, key: impl Key) -> Result<bool>`                         | as `get`; inline alone outside an idle bucket   | `kv/bucket.rs:371`                                                                    | as `get`                                   |
| `take`      | `fn take(&self, key: impl Key) -> Result<Option<V>>`                   | `async fn take(&self, key: impl Key) -> Result<Option<V>>`                   | writer                                          | missing: `take_work`, `kv/bucket.rs:327`, through `Scope::submit`, `kv/scope.rs:160`  | commits, the key gone; the value dropped   |
| `delete`    | `fn delete(&self, key: impl Key) -> Result<bool>`                      | `async fn delete(&self, key: impl Key) -> Result<bool>`                      | writer                                          | `remove_then`, `kv/bucket.rs:526`                                                     | commits; answer dropped                    |
| `expire`    | `fn expire(&self, key: impl Key, ttl: Duration) -> Result<bool>`       | `async fn expire(&self, key: impl Key, ttl: Duration) -> Result<bool>`       | writer                                          | `expire_then`, `kv/bucket.rs:541`                                                     | commits; answer dropped                    |
| `clear`     | `fn clear(&self) -> Result<()>`                                        | `async fn clear(&self) -> Result<()>`                                        | writer                                          | `clear_then`, `kv/bucket.rs:416`                                                      | commits                                    |
| `list`      | `fn list(&self, limit: usize, after: Option<&str>) -> Result<Page<V>>` | `async fn list(&self, limit: usize, after: Option<&str>) -> Result<Page<V>>` | pool                                            | `Bucket::list`, `kv/bucket.rs:293`, inside `CancellationToken::run` on a pool thread  | the read stops, its reader back            |
| `all`       | `fn all(&self) -> All<V>`, an `Iterator`                               | `fn all(&self) -> aio::All<V>`, a `Stream<Item = Result<Entry<V>>>`          | pool, a page at a time                          | `list` a page, as `All::next` does, `kv/bucket.rs:919`                                | the page under way stops; no more are read |

`Entry`, `Page` and `Version` are the same types in both: answers, not
handles.

## A call with its options: `KeyCall`

```rust
loop {
    let entry = settings.entry("home")?.expect("home");
    let next = Settings { theme: "dark".into(), ..entry.value };
    match settings.key("home").if_version(entry.version).set(&next) {
        Err(err) if err.kind() == ErrorKind::Conflict => continue, // someone else wrote: read again
        other => break other?,
    }
}
codes.key(digest(&code)).ttl(Duration::from_hours(1)).set(&user_id)?;
```

```rust
loop {
    let entry = settings.entry("home").await?.expect("home");
    let next = Settings { theme: "dark".into(), ..entry.value };
    match settings.key("home").if_version(entry.version).set(&next).await {
        Err(err) if err.kind() == ErrorKind::Conflict => continue,
        other => break other?,
    }
}
codes.key(digest(&code)).ttl(Duration::from_hours(1)).set(&user_id).await?;
```

The options stay plain; only the last step is awaited. A ttl or a time on a
`take` or a `delete` is `Invalid` before anything is queued, as today
(`kv/key_call.rs:107`).

| Call         | Blocking                                        | aio                                                | Runs   | Built from                                                        | A drop                  |
|--------------|-------------------------------------------------|----------------------------------------------------|--------|-------------------------------------------------------------------|-------------------------|
| `ttl`        | `fn ttl(self, ttl: Duration) -> Self`           | the same                                           | plain  | `kv/key_call.rs:27`                                               | -                       |
| `expires_at` | `fn expires_at(self, time: SystemTime) -> Self` | the same                                           | plain  | `kv/key_call.rs:33`                                               | -                       |
| `if_version` | `fn if_version(self, version: Version) -> Self` | the same                                           | plain  | `kv/key_call.rs:40`                                               | -                       |
| `set`        | `fn set(self, value: &V) -> Result<()>`         | `async fn set(self, value: &V) -> Result<()>`      | writer | `put_raw_then` with the call's `WriteOptions`, `kv/bucket.rs:445` | commits; answer dropped |
| `create`     | `fn create(self, value: &V) -> Result<bool>`    | `async fn create(self, value: &V) -> Result<bool>` | writer | `put_raw_then`, `Put::OnlyNew`                                    | commits; answer dropped |
| `take`       | `fn take(self) -> Result<Option<V>>`            | `async fn take(self) -> Result<Option<V>>`         | writer | missing: the typed `take_then` of `Bucket::take`, with options    | commits, the key gone   |
| `delete`     | `fn delete(self) -> Result<bool>`               | `async fn delete(self) -> Result<bool>`            | writer | `remove_then`, `kv/bucket.rs:526`                                 | commits; answer dropped |
| `expire`     | `fn expire(self) -> Result<bool>`               | `async fn expire(self) -> Result<bool>`            | writer | `expire_then`, `kv/bucket.rs:541`                                 | commits; answer dropped |

## Counters

```rust
let attempts = store.counters("login-attempts").ttl(Duration::from_mins(15)).open()?;
let views = store.counters("page-views").flush_every(Duration::from_secs(1)).open()?;

let n: i64 = attempts.add(&client_ip, 1)?; // 1, 2, 3…
views.add("/notes", 1)?;
```

```rust
let attempts = store.counters("login-attempts").ttl(Duration::from_mins(15)).open()?;
let views = store.counters("page-views").flush_every(Duration::from_secs(1)).open()?;

let n: i64 = attempts.add(&client_ip, 1).await?; // a durable write, shared with others
views.add("/notes", 1).await?; // a number in memory: answered in its first poll
```

What the builder chose decides where a call runs, never the call: counters
written each add go to the writer, counters kept in memory answer inline.

| Call          | Blocking                                              | aio                                                         | Runs                              | Built from                                                                                                                       | A drop                  |
|---------------|-------------------------------------------------------|-------------------------------------------------------------|-----------------------------------|----------------------------------------------------------------------------------------------------------------------------------|-------------------------|
| `counters`    | `fn counters(&self, name: &str) -> CountersBuilder`   | the same on `aio::Store`, giving `aio::CountersBuilder`     | plain                             | `kv/counters.rs:34`                                                                                                              | -                       |
| `ttl`         | `fn ttl(self, ttl: Duration) -> Self`                 | the same                                                    | plain                             | `kv/counters.rs:42`                                                                                                              | -                       |
| `flush_every` | `fn flush_every(self, span: Duration) -> Self`        | the same                                                    | plain                             | `kv/counters.rs:50`                                                                                                              | -                       |
| `open`        | `fn open(self) -> Result<Counters>`                   | `fn open(self) -> Result<aio::Counters>`, not awaited       | blocking, once at start           | `kv/counters.rs:55`                                                                                                              | -                       |
| `under`       | `fn under(&self, owner: impl Key) -> Counters`        | `fn under(&self, owner: impl Key) -> aio::Counters`         | plain                             | `kv/counters.rs:91`                                                                                                              | -                       |
| `add`         | `fn add(&self, key: impl Key, n: i64) -> Result<i64>` | `async fn add(&self, key: impl Key, n: i64) -> Result<i64>` | writer; inline with `flush_every` | `add_then`, `kv/counters.rs:124`                                                                                                 | commits; answer dropped |
| `get`         | `fn get(&self, key: impl Key) -> Result<i64>`         | `async fn get(&self, key: impl Key) -> Result<i64>`         | inline                            | `kv/counters.rs:141`                                                                                                             | nothing to stop         |
| `delete`      | `fn delete(&self, key: impl Key) -> Result<bool>`     | `async fn delete(&self, key: impl Key) -> Result<bool>`     | writer; inline with `flush_every` | `delete_then`, `kv/counters.rs:133`                                                                                              | commits; answer dropped |
| `clear`       | `fn clear(&self) -> Result<()>`                       | `async fn clear(&self) -> Result<()>`                       | writer; pool with `flush_every`   | missing: a `clear_then`, `kv/counters.rs:174`; in memory the clear holds the memory's lock across its commit, `kv/buffer.rs:161` | commits                 |

## Rate limits

```rust
let api = store.rate_limit("api").rate(100, Duration::from_secs(1)).burst(20).open()?;

let answer = api.allow(&user_id)?; // Allowance { ok, left, retry_at, .. }
if !answer.ok {
    return Ok(too_many_requests(answer.retry_at));
}
```

```rust
let api = store.rate_limit("api").rate(100, Duration::from_secs(1)).burst(20).open()?;

let answer = api.allow(&user_id).await?; // decided in memory, in its first poll
if !answer.ok {
    return Ok(too_many_requests(answer.retry_at));
}
```

A rate limit's times live in memory and reach kv.db every second, so every
call is a step in memory, answered inline. It is awaited all the same: a key
memory does not hold yet is read from the file first, and a node that copies
kv.db asks the file's home.

| Call         | Blocking                                                        | aio                                                                   | Runs                    | Built from                             | A drop          |
|--------------|-----------------------------------------------------------------|-----------------------------------------------------------------------|-------------------------|----------------------------------------|-----------------|
| `rate_limit` | `fn rate_limit(&self, name: &str) -> RateLimitBuilder`          | the same on `aio::Store`, giving `aio::RateLimitBuilder`              | plain                   | `kv/rate_limit.rs:27`                  | -               |
| `rate`       | `fn rate(self, count: u64, per: Duration) -> Self`              | the same                                                              | plain                   | `kv/rate_limit.rs:34`                  | -               |
| `burst`      | `fn burst(self, burst: u64) -> Self`                            | the same                                                              | plain                   | `kv/rate_limit.rs:41`                  | -               |
| `open`       | `fn open(self) -> Result<RateLimit>`                            | `fn open(self) -> Result<aio::RateLimit>`, not awaited                | blocking, once at start | `kv/rate_limit.rs:46`                  | -               |
| `under`      | `fn under(&self, owner: impl Key) -> RateLimit`                 | `fn under(&self, owner: impl Key) -> aio::RateLimit`                  | plain                   | `kv/rate_limit.rs:81`                  | -               |
| `allow`      | `fn allow(&self, key: impl Key) -> Result<Allowance>`           | `async fn allow(&self, key: impl Key) -> Result<Allowance>`           | inline                  | `Buffer::step`, `kv/buffer.rs:94`      | nothing to stop |
| `allow_n`    | `fn allow_n(&self, key: impl Key, n: u64) -> Result<Allowance>` | `async fn allow_n(&self, key: impl Key, n: u64) -> Result<Allowance>` | inline                  | `kv/rate_limit.rs:92`                  | nothing to stop |
| `peek`       | `fn peek(&self, key: impl Key) -> Result<Allowance>`            | `async fn peek(&self, key: impl Key) -> Result<Allowance>`            | inline                  | `Buffer::get`, `kv/rate_limit.rs:121`  | nothing to stop |
| `reset`      | `fn reset(&self, key: impl Key) -> Result<()>`                  | `async fn reset(&self, key: impl Key) -> Result<()>`                  | inline                  | `Buffer::step`, `kv/rate_limit.rs:131` | nothing to stop |

## Quotas

```rust
let messages = store
    .quota("messages")
    .window("session", 100, Duration::from_hours(5))
    .window("weekly", 300, Duration::from_hours(24 * 7))
    .open()?;

let used = messages.allow(user_id)?;
if !used.ok {
    return Ok(too_many(used.retry_at, used.window("weekly")));
}
messages.refund(user_id)?; // the model failed: give the use back
```

```rust
let messages = store
    .quota("messages")
    .window("session", 100, Duration::from_hours(5))
    .window("weekly", 300, Duration::from_hours(24 * 7))
    .open()?;

let used = messages.allow(user_id).await?; // one durable write, in every window or none
if !used.ok {
    return Ok(too_many(used.retry_at, used.window("weekly")));
}
messages.refund(user_id).await?;
```

| Call       | Blocking                                                          | aio                                                                   | Runs                    | Built from                         | A drop                  |
|------------|-------------------------------------------------------------------|-----------------------------------------------------------------------|-------------------------|------------------------------------|-------------------------|
| `quota`    | `fn quota(&self, name: &str) -> QuotaBuilder`                     | the same on `aio::Store`, giving `aio::QuotaBuilder`                  | plain                   | `kv/quota.rs:36`                   | -                       |
| `window`   | `fn window(self, name: &str, limit: u64, span: Duration) -> Self` | the same                                                              | plain                   | `kv/quota.rs:45`                   | -                       |
| `open`     | `fn open(self) -> Result<Quota>`                                  | `fn open(self) -> Result<aio::Quota>`, not awaited                    | blocking, once at start | `kv/quota.rs:50`                   | -                       |
| `under`    | `fn under(&self, owner: impl Key) -> Quota`                       | `fn under(&self, owner: impl Key) -> aio::Quota`                      | plain                   | `kv/quota.rs:94`                   | -                       |
| `allow`    | `fn allow(&self, key: impl Key) -> Result<Allowance>`             | `async fn allow(&self, key: impl Key) -> Result<Allowance>`           | writer                  | `allow_n_then`, `kv/quota.rs:117`  | commits; answer dropped |
| `allow_n`  | `fn allow_n(&self, key: impl Key, n: u64) -> Result<Allowance>`   | `async fn allow_n(&self, key: impl Key, n: u64) -> Result<Allowance>` | writer                  | `allow_n_then`, `kv/quota.rs:117`  | commits; answer dropped |
| `peek`     | `fn peek(&self, key: impl Key) -> Result<Allowance>`              | `async fn peek(&self, key: impl Key) -> Result<Allowance>`            | inline                  | `kv/quota.rs:149`                  | nothing to stop         |
| `refund`   | `fn refund(&self, key: impl Key) -> Result<()>`                   | `async fn refund(&self, key: impl Key) -> Result<()>`                 | writer                  | `refund_n_then`, `kv/quota.rs:173` | commits                 |
| `refund_n` | `fn refund_n(&self, key: impl Key, n: u64) -> Result<()>`         | `async fn refund_n(&self, key: impl Key, n: u64) -> Result<()>`       | writer                  | `refund_n_then`, `kv/quota.rs:173` | commits                 |
| `reset`    | `fn reset(&self, key: impl Key) -> Result<()>`                    | `async fn reset(&self, key: impl Key) -> Result<()>`                  | writer                  | `reset_then`, `kv/quota.rs:212`    | commits                 |

`Allowance` and `Window` are the same types in both; `Allowance::window` is a
plain call on an answer.

## Once

```rust
let charges = store.once::<Receipt>("charges").keep(Duration::from_hours(24)).open()?;

let receipt = charges.run(&idempotency_key, || stripe.charge(&order, &order.id))?;
```

```rust
let charges = store.once::<Receipt>("charges").keep(Duration::from_hours(24)).open()?;

// stripe.charge is an async fn here: the closure gives its future, and run awaits it
let receipt = charges.run(&idempotency_key, || stripe.charge(&order, &order.id)).await?;
```

`run` is the one kv call that runs the program's own code, so its future is
built from four parts, each where the foundation puts it:

| Step                                         | Runs                                                       | Built from                                                               |
|----------------------------------------------|------------------------------------------------------------|--------------------------------------------------------------------------|
| read the kept answer                         | inline                                                     | `read_cell`, as `hand` reads it, `kv/once.rs:83`                         |
| claim the key, or wait for the run under way | waiter: a callback in the engine's runs wakes the task     | `Runs::claim_or_wait`, `kv/once.rs:286`, through `hand`, `kv/once.rs:82` |
| the program's function                       | the program's own future, polled inside `run`'s            | -                                                                        |
| keep its answer, then let the key go         | writer; the key let go in the completion, after the commit | missing: `Handed::keep` waits for `put_raw`, `kv/once.rs:113`            |

A waiter woken with no answer reads again, as `Claim::Ended` does today
(`kv/once.rs:169`); one woken with the answer its run could not keep returns
it (KV-11, an answer over 1 MiB).

Dropping a run's future:

- before it claimed the key, or while it waits: nothing is claimed; a waiter
  left behind is called when that run ends and wakes nobody;
- while the program's function runs: the key is let go and nothing is kept,
  so the next caller runs, as KV-11 says of an abandoned run;
- once the function answered: the keep was queued, so it commits and the key
  is let go after it, and the callers that waited read the kept answer.

A run of a key inside its own run is `Invalid` today because the run records
its thread (`kv/once.rs:229`). A task has no thread of its own, and the wire's
claim records none (`kv/once.rs:87`), so in `aio` that refusal needs the check
the questions and core describe; without it such a run waits for itself.

| Call     | Blocking                                                                                            | aio                                                                                                                              | Runs                                         | Built from                                                                       | A drop                  |
|----------|-----------------------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------------------------------------------------|----------------------------------------------|----------------------------------------------------------------------------------|-------------------------|
| `once`   | `fn once<V: Value>(&self, name: &str) -> OnceBuilder<V>`                                            | the same on `aio::Store`, giving `aio::OnceBuilder<V>`                                                                           | plain                                        | `kv/once.rs:33`                                                                  | -                       |
| `keep`   | `fn keep(self, keep: Duration) -> Self`                                                             | the same                                                                                                                         | plain                                        | `kv/once.rs:41`                                                                  | -                       |
| `open`   | `fn open(self) -> Result<Once<V>>`                                                                  | `fn open(self) -> Result<aio::Once<V>>`, not awaited                                                                             | blocking, once at start                      | `kv/once.rs:46`                                                                  | -                       |
| `under`  | `fn under(&self, owner: impl Key) -> Once<V>`                                                       | `fn under(&self, owner: impl Key) -> aio::Once<V>`                                                                               | plain                                        | `kv/once.rs:144`                                                                 | -                       |
| `run`    | `fn run<E: From<Error>>(&self, key: impl Key, work: impl FnOnce() -> Result<V, E>) -> Result<V, E>` | `async fn run<E: From<Error>, F: Future<Output = Result<V, E>>>(&self, key: impl Key, work: impl FnOnce() -> F) -> Result<V, E>` | inline, waiter, the program's future, writer | the table above                                                                  | as the list above says  |
| `get`    | `fn get(&self, key: impl Key) -> Result<Option<V>>`                                                 | `async fn get(&self, key: impl Key) -> Result<Option<V>>`                                                                        | inline                                       | `Bucket::get`, `kv/once.rs:211`; a ttl bucket, never renewed                     | nothing to stop         |
| `delete` | `fn delete(&self, key: impl Key) -> Result<bool>`                                                   | `async fn delete(&self, key: impl Key) -> Result<bool>`                                                                          | writer                                       | `remove_then`, `kv/bucket.rs:526`, as the wire's `forget` does, `wire/kv.rs:342` | commits; answer dropped |

## Writes together

Rust has no kv batch to call: separate writes already share commits. In
`aio` that holds within one task too, since a write queues at its first poll
and does not hold the task while it waits:

```rust
// blocking: one commit each unless other threads write meanwhile
sessions.set(digest(&token), &session)?;
let first = seen.add(event_id)?;
```

```rust
// aio: both are queued before either waits, so they may share one commit
let ((), first) = tokio::try_join!(sessions.set(digest(&token), &session), seen.add(event_id))?;
```

They share a commit, not an outcome: each write is its own savepoint and
fails alone. Writes that must commit together, or that a read decides, are a
transaction.

The wire's checked batch, `kv::Batch` (`kv/batch.rs`, crate-private, behind
`wire`), is what the SDKs' `store.tx` commits through. It is not a Rust call
today; it would become one only if the owner picks the SDKs' transaction for
`aio` (see the questions).

## The store's transaction

```rust
let stock = store.bucket::<i64>("stock").open()?;
let orders = store.bucket::<Order>("orders").open()?;

let placed = store.tx(|tx| -> Result<bool, ShopError> {
    let left = tx.with(&stock).get(&sku)?.unwrap_or(0);
    if left < 1 {
        return Ok(false);
    }
    tx.with(&stock).set(&sku, &(left - 1))?;
    tx.with(&orders).set(&order_id, &order)?;
    Ok(true)
})?;
```

```rust
let stock = store.bucket::<i64>("stock").open()?;
let orders = store.bucket::<Order>("orders").open()?;

// the closure runs on the store's pool, so it owns what it uses
let (stock, orders) = (stock.clone(), orders.clone());
let placed = store
    .tx(move |tx| -> Result<bool, ShopError> {
        let left = tx.with(&stock).get(&sku)?.unwrap_or(0); // no .await inside: the writer is held
        if left < 1 {
            return Ok(false);
        }
        tx.with(&stock).set(&sku, &(left - 1))?;
        tx.with(&orders).set(&order_id, &order)?;
        Ok(true)
    })
    .await?;
```

Inside, the calls are the blocking ones of `TxBucket` and `TxCounters`
(`kv/tx.rs:74`, `kv/tx.rs:146`): `tx.with(&stock)` takes an `aio::Bucket` as
it takes a `Bucket`, and gives the same `TxBucket`. The pool's thread is
marked inside the transaction as the blocking caller's is
(`transaction.rs:140`), so an `aio` call made around it from the closure, a
`block_on` there, is still `Invalid`, provided it reads that mark on the
calling thread before it hands anything to another (see core). Counters kept
in memory join no transaction, as today.

| Call   | Blocking                                                                                      | aio                                                                                                                                                   | Runs                        | Built from                                                 | A drop                          |
|--------|-----------------------------------------------------------------------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------------------|-----------------------------|------------------------------------------------------------|---------------------------------|
| `tx`   | `fn tx<T, E: From<Error>>(&self, work: impl FnOnce(&Tx<'_>) -> Result<T, E>) -> Result<T, E>` | `async fn tx<T: Send + 'static, E: From<Error> + Send + 'static>(&self, work: impl FnOnce(&Tx<'_>) -> Result<T, E> + Send + 'static) -> Result<T, E>` | pool: the closure, blocking | `Store::tx`, `transaction.rs:57`, run as a job of the pool | runs to its end; answer dropped |
| `with` | `fn with<'h, H: TxHandle>(&'h self, handle: &'h H) -> H::InTx<'h>`                            | the same, and `aio::Bucket` and `aio::Counters` are `TxHandle`s                                                                                       | inside the closure          | `TxHandle`, `transaction.rs:366`, sealed                   | -                               |

## A node that copies kv.db

On a copy, every write of kv passes to the file's home over a link, and the
core does that through a blocking `replication::pass_on`
(`replication/forward.rs:68`). Until that has a completion, `aio` runs a
copy's writes on the pool, and so a rate limit's and a once's calls there:
the program sees the same calls, each a pool job instead of a completion.

# Config, locks and channels

These three keep their state in the store's memory: a config's value, a
key's line of holders, a branch's log of messages. Only a config's change and
the first opening of the locks write kv.db. So their async calls are mostly
waits, a lock's line, a watch, a channel's loop, and none of them needs a
thread: each engine already answers through a callback. The writes are a
config's four.

What stays a plain call here, as the foundation says of instruments: a read
of memory (`config.get()`, `explain`, a lease's `fence`), a builder, `open`,
and a publish, which never waits (question 2).

## Config

Blocking:

```rust
let config = store.config("chat", Settings::default()).file(File::optional("chat.toml")).open()?;

let rps = *config.get().limits.rps;
config.update(|s| *s.limits.rps = 200)?;
let shown = config.get().version();
config.if_version(shown).update(|s| *s.limits.rps = 300)?;
config.reset("limits.rps")?;

let watching = config.watch(move |next, _previous| limiter.set_rate(*next.limits.rps)); // stops when dropped
```

aio:

```rust
use futures::StreamExt; // next() on a Stream
use tinystore::aio::Store;

let config = store.config("chat", Settings::default()).file(File::optional("chat.toml")).open()?;

let rps = *config.get().limits.rps; // memory: not awaited
config.update(|s| *s.limits.rps = 200).await?; // kept in kv.db, seen by every handle
let shown = config.get().version();
config.if_version(shown).update(|s| *s.limits.rps = 300).await?; // conflict once changed since
config.reset("limits.rps").await?;

let mut watching = config.watch(); // the settings now, then after each change
while let Some(settings) = watching.next().await {
    limiter.set_rate(*settings.limits.rps);
}
```

- `update`'s closure and the config's `validate` run on the polling thread,
  before the write is queued, so no program code runs on kv.db's writer. The
  write is one of kv.db's grouped commits, answered by its completion.
- The change reaches every handle of the config before the future answers,
  as the blocking call promises. The handing over runs when the future is
  polled after its commit, not in the commit's completion: it runs each
  handle's `validate` and the blocking watchers, and the commits behind a
  completion wait for it.
- A conflict, another change first, runs the closure again on the settings
  it made, eight tries at most, as today; each try is a commit awaited.
- Whose thread leads kv.db's commit when none runs is question 9.
- `watch()` starts the watch when called, not when first polled, and its
  first item is the settings then. One that falls behind gets the newest,
  never every version between. It is Python's `async for settings in
  config.watch()` and Go's `range config.Watch(ctx)`. Its item is the
  settings alone (question 10); what it does at the store's close is
  question 8.

| Call                                | Blocking                                                                                                    | aio                                                                        | Runs                                                                                                                            | A drop                                                                                                             |
|-------------------------------------|-------------------------------------------------------------------------------------------------------------|----------------------------------------------------------------------------|---------------------------------------------------------------------------------------------------------------------------------|--------------------------------------------------------------------------------------------------------------------|
| `store.config`                      | `fn config<T>(&self, name: &str, declaration: T) -> ConfigBuilder<T>`                                       | `fn config<T>(&self, name: &str, declaration: T) -> aio::ConfigBuilder<T>` | plain call                                                                                                                      | —                                                                                                                  |
| `file`, `env`, `validate`, `strict` | `fn file(self, file: impl Into<File>) -> Self`, and so on                                                   | the same                                                                   | plain call                                                                                                                      | —                                                                                                                  |
| `open`                              | `fn open(self) -> Result<Config<T>>`                                                                        | `fn open(self) -> Result<aio::Config<T>>`                                  | plain call, once at start: reads the layers and kv.db's kept changes, may keep the declaration                                  | —                                                                                                                  |
| `get`                               | `fn get(&self) -> Snapshot<T>`                                                                              | `fn get(&self) -> Snapshot<T>`                                             | memory, plain call (question 1)                                                                                                 | —                                                                                                                  |
| `update`                            | `fn update(&self, change: impl FnMut(&mut T)) -> Result<()>`                                                | `async fn update(&self, change: impl FnMut(&mut T) + Send) -> Result<()>`  | `change` and `validate` inline; the commit at kv.db's writer, answered by its completion; a conflict tries again, eight at most | the try submitted commits and reaches every handle; a try after a conflict is made only while the future is polled |
| `if_version`                        | `fn if_version(&self, version: i64) -> IfVersion<'_, T>`                                                    | `fn if_version(&self, version: i64) -> aio::IfVersion<'_, T>`              | plain call                                                                                                                      | —                                                                                                                  |
| `IfVersion::update`                 | `fn update(self, change: impl FnMut(&mut T)) -> Result<()>`                                                 | `async fn update(self, change: impl FnMut(&mut T) + Send) -> Result<()>`   | as `update`, one try: `conflict` once the config moved                                                                          | once polled, it commits or finds the conflict                                                                      |
| `reset`                             | `fn reset(&self, path: &str) -> Result<()>`                                                                 | `async fn reset(&self, path: &str) -> Result<()>`                          | the path checked inline; the commit at the writer                                                                               | once polled, it commits                                                                                            |
| `reset_all`                         | `fn reset_all(&self) -> Result<()>`                                                                         | `async fn reset_all(&self) -> Result<()>`                                  | the commit at the writer                                                                                                        | once polled, it commits                                                                                            |
| `watch`                             | `fn watch(&self, watcher: impl Fn(&Snapshot<T>, Option<&Snapshot<T>>) + Send + Sync + 'static) -> Watching` | `fn watch(&self) -> aio::Watching<T>`, a `Stream<Item = Snapshot<T>>`      | a waiter: the config's delivery keeps the newest snapshot and wakes the stream; no thread                                       | the watch stops                                                                                                    |
| `explain`, `name`                   | `fn explain(&self) -> Explained`, `fn name(&self) -> &str`                                                  | the same                                                                   | memory, plain call                                                                                                              | —                                                                                                                  |
| `Snapshot::version`, `Deref`        | `fn version(&self) -> i64`                                                                                  | the same type                                                              | memory                                                                                                                          | —                                                                                                                  |

## Locks and semaphores

Blocking:

```rust
let invoices = store.lock("invoices").max_hold(Duration::from_secs(120)).open()?;

let receipt = invoices.hold(&invoice.id, |lease| charge(&invoice, lease.fence()))?;
let tried = invoices.try_hold(&invoice.id, |lease| charge(&invoice, lease.fence()))?; // None when held
invoices
    .key(&invoice.id)
    .wait(Duration::from_secs(30))
    .hold(|lease| charge(&invoice, lease.fence()))?;

let uploads = store.semaphore("uploads").limit(3).open()?;
uploads.hold(&user.id, |_permit| upload(&file))?;
```

aio:

```rust
let invoices = store.lock("invoices").max_hold(Duration::from_secs(120)).open()?;

let receipt = invoices.hold(&invoice.id, async |lease| charge(&invoice, lease.fence()).await).await?;
let tried = invoices.try_hold(&invoice.id, async |lease| charge(&invoice, lease.fence()).await).await?;
invoices
    .key(&invoice.id)
    .wait(Duration::from_secs(30))
    .hold(async |lease| charge(&invoice, lease.fence()).await)
    .await?;

let uploads = store.semaphore("uploads").limit(3).open()?;
uploads.hold(&user.id, async |_permit| upload(&file).await).await?;
```

- The ask is made at the first poll, inline, by the call the blocking `hold`
  makes. A free key is granted there and then; a held one puts a waiter in
  the key's line, and the future sleeps until a release gives it the key,
  the locks' timer ends its `wait` (`in use`), or the store closes
  (`closed`). The answer's callback only stores the answer and wakes the
  future: no thread waits, the locks' timer included.
- `work` runs inside the hold's future, on whatever thread polls it. The key
  goes to the next in line when `work`'s future ends, fails or is dropped;
  the hold answers `lost` when the lease ended meanwhile, as today
  (question 6).
- A hold inside a transaction's closure is `invalid`, as today: the closure
  runs on the pool and holds the writer. A hold of a key inside its own hold
  is question 7.
- Waiting is the engine's own line, first come first served; a dropped
  future leaves it, so a timeout of the runtime's,
  `tokio::time::timeout(d, invoices.hold(…))`, works beside `wait`.

| Call                                           | Blocking                                                                                                                  | aio                                                                                                                                       | Runs                                                                                                                       | A drop                                                                                                                                 |
|------------------------------------------------|---------------------------------------------------------------------------------------------------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------------------------------------------------------|
| `store.lock`, `max_hold`                       | `fn lock(&self, name: &str) -> LockBuilder`, `fn max_hold(self, bound: Duration) -> Self`                                 | `fn lock(&self, name: &str) -> aio::LockBuilder`, the same `max_hold`                                                                     | plain call                                                                                                                 | —                                                                                                                                      |
| `LockBuilder::open`                            | `fn open(self) -> Result<Lock>`                                                                                           | `fn open(self) -> Result<aio::Lock>`                                                                                                      | plain call; the first in a store writes the locks' epoch to kv.db and starts their timer                                   | —                                                                                                                                      |
| `store.semaphore`, `limit`, `max_hold`, `open` | `fn semaphore(&self, name: &str) -> SemaphoreBuilder`, `fn open(self) -> Result<Semaphore>`                               | `-> aio::SemaphoreBuilder`, `fn open(self) -> Result<aio::Semaphore>`                                                                     | plain call                                                                                                                 | —                                                                                                                                      |
| `Lock::hold`                                   | `fn hold<T, E: From<Error>>(&self, key: impl Key, work: impl FnOnce(&Lease) -> Result<T, E>) -> Result<T, E>`             | `async fn hold<T, E: From<Error>, F: Future<Output = Result<T, E>>>(&self, key: impl Key, work: impl FnOnce(Lease) -> F) -> Result<T, E>` | the ask inline; a waiter in the key's line, no thread, its `wait` ended by the locks' timer; `work` polled inside the hold | waiting: it leaves the line, and a grant that raced the drop is let go at once; holding: `work` stops at its await and the key goes on |
| `Lock::try_hold`                               | `fn try_hold<T, E: From<Error>>(&self, key: impl Key, work: impl FnOnce(&Lease) -> Result<T, E>) -> Result<Option<T>, E>` | `async fn try_hold<…>(&self, key: impl Key, work: impl FnOnce(Lease) -> F) -> Result<Option<T>, E>`                                       | the ask inline, never waits; then `work`                                                                                   | holding: as `hold`                                                                                                                     |
| `Lock::key`                                    | `fn key(&self, key: impl Key) -> LockKey<'_>`                                                                             | `fn key(&self, key: impl Key) -> aio::LockKey<'_>`                                                                                        | plain call                                                                                                                 | —                                                                                                                                      |
| `LockKey::wait`                                | `fn wait(self, wait: Duration) -> Self`                                                                                   | the same                                                                                                                                  | plain call                                                                                                                 | —                                                                                                                                      |
| `LockKey::hold`, `LockKey::try_hold`           | `fn hold<T, E: From<Error>>(self, work: impl FnOnce(&Lease) -> Result<T, E>) -> Result<T, E>`                             | `async fn hold<…>(self, work: impl FnOnce(Lease) -> F) -> Result<T, E>`, `try_hold` beside it                                             | as `Lock::hold`, `Lock::try_hold`                                                                                          | as `Lock::hold`                                                                                                                        |
| `Semaphore::hold`, `try_hold`, `key`           | as the lock's, `work` given `&Permit`                                                                                     | as the lock's, `work` given `Permit`                                                                                                      | as the lock's                                                                                                              | as the lock's                                                                                                                          |
| `SemaphoreKey::wait`, `hold`, `try_hold`       | as `LockKey`'s, with `&Permit`                                                                                            | as `aio::LockKey`'s, with `Permit`                                                                                                        | as the lock's                                                                                                              | as the lock's                                                                                                                          |
| `Lease::fence`, `Lease::lost`, `Permit::lost`  | `fn fence(&self) -> Fence`, `fn lost(&self) -> bool`                                                                      | the same, on `aio::Lease` and `aio::Permit`                                                                                               | memory                                                                                                                     | —                                                                                                                                      |
| `Fence::get`                                   | `fn get(self) -> u128`                                                                                                    | the same type                                                                                                                             | memory                                                                                                                     | —                                                                                                                                      |

## Channels

Blocking:

```rust
let events = store.channel::<ChatEvent>("chat-events").open()?;

for m in events.under(chat_id).each()? {
    save(&m?.value)?;
}
let sub = events.under(chat_id).on_missed(|_| reload()).subscribe(|m| send(m.value))?;
events.under(chat_id).publish(&event)?;
store.tx(|tx| -> tinystore::Result<()> {
    tx.with(&orders).set(&id, &order)?;
    tx.with(&events).under(&id).publish(&created)?;
    Ok(())
})?;
```

aio:

```rust
let events = store.channel::<ChatEvent>("chat-events").open()?;

let mut each = events.under(chat_id).on_missed(|_| reload()).each()?; // listens from here
while let Some(m) = each.next().await {
    save(&m?.value).await?;
}
events.under(chat_id).publish(&event)?; // memory: never waits
store
    .tx(|tx| -> tinystore::Result<()> {
        // the closure on the read pool, blocking, as today
        tx.with(&orders).set(&id, &order)?;
        tx.with(&events).under(&id).publish(&created)?; // handed over after the commit
        Ok(())
    })
    .await?;
```

- `each()` joins the branch's log when called, so a message published after
  it returns reaches the stream, polled yet or not: a program that publishes
  and must hear its own message makes the stream first, as today.
- A publish wakes the stream through the log's wake; a poll takes up to 64
  messages and decodes them on the polling thread. The log keeps what the
  stream has not read, 1,024 messages or 4 MiB, and a stream that falls
  behind is told through `on_missed` before its next message.
- The stream ends, `None`, once its stopper stops it or the store closes. A
  message that does not read as the channel's type is an `Err` item, and the
  next follows.
- A transaction's messages are the transaction's: its closure runs blocking
  on the pool, `tx.with(&events)` takes an `aio::Channel` as it takes a
  blocking one, and its messages go out after the commit.

| Call                                               | Blocking                                                                                        | aio                                                                                          | Runs                                                                                                         | A drop                                       |
|----------------------------------------------------|-------------------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------------|--------------------------------------------------------------------------------------------------------------|----------------------------------------------|
| `store.channel`, `open`                            | `fn channel<T>(&self, name: &str) -> ChannelBuilder<T>`, `fn open(self) -> Result<Channel<T>>`  | `-> aio::ChannelBuilder<T>`, `fn open(self) -> Result<aio::Channel<T>>`                      | plain call, memory                                                                                           | —                                            |
| `under`                                            | `fn under(&self, owner: impl Key) -> Channel<T>`                                                | `fn under(&self, owner: impl Key) -> aio::Channel<T>`                                        | plain call                                                                                                   | —                                            |
| `publish`                                          | `fn publish(&self, value: &T) -> Result<()>`                                                    | `fn publish(&self, value: &T) -> Result<()>` (question 2)                                    | inline: encoded, put in the logs of whoever listens, their streams woken; never waits                        | —                                            |
| `recursive`, `on_missed`, `on_error`               | `fn recursive(&self) -> Subscribing<T>`, and on `Subscribing` `-> Self`                         | `-> aio::Subscribing<T>`, the same on it                                                     | plain call                                                                                                   | —                                            |
| `each`, `Subscribing::each`                        | `fn each(&self) -> Result<Each<T>>`, an `Iterator<Item = Result<Message<T>>>`                   | `fn each(&self) -> Result<aio::Each<T>>`, a `Stream<Item = Result<Message<T>>>` (question 3) | joins the log at the call; a waiter, woken by a publish; up to 64 messages a poll, decoded inline; no thread | it leaves the log; what it had not read goes |
| `Each::stopper`, `Stopper::stop`                   | `fn stopper(&self) -> Stopper`, `fn stop(&self)`                                                | the same                                                                                     | plain call; `stop` wakes the stream, which ends                                                              | —                                            |
| `subscribe`, `Subscribing::subscribe`              | `fn subscribe(&self, handler: impl FnMut(Message<T>) + Send + 'static) -> Result<Subscription>` | none, or the same plain call (question 4)                                                    | the handler on the store's delivery threads                                                                  | a `Subscription` dropped goes on listening   |
| `Subscription::stop`                               | `fn stop(&self)`, waits for the handler's running call                                          | none, or the same (question 4)                                                               | a wait on a condition variable, on the caller's thread                                                       | —                                            |
| `tx.with(&channel)`, `TxChannel::under`, `publish` | `fn publish(&self, value: &T) -> Result<()>`                                                    | the same, inside an awaited transaction's closure                                            | the closure on the read pool, blocking; handed over after the commit                                         | as the transaction's: once polled, it ends   |
| `Message`, `Missed`                                | values: `value`, `branch`; `count`                                                              | the same types                                                                               | —                                                                                                            | —                                            |

## The types

| Blocking                                                       | aio                                                                                |
|----------------------------------------------------------------|------------------------------------------------------------------------------------|
| `ConfigBuilder<T>`, `Config<T>`, `IfVersion`                   | `aio::ConfigBuilder<T>`, `aio::Config<T>`, `aio::IfVersion`                        |
| `Watching`, a guard                                            | `aio::Watching<T>`, a `Stream` that stops when dropped                             |
| `LockBuilder`, `Lock`, `LockKey`                               | `aio::LockBuilder`, `aio::Lock`, `aio::LockKey`                                    |
| `SemaphoreBuilder`, `Semaphore`, `SemaphoreKey`                | `aio::SemaphoreBuilder`, `aio::Semaphore`, `aio::SemaphoreKey`                     |
| `Lease<'a>`, `Permit<'a>`, borrowed                            | `aio::Lease`, `aio::Permit`, owned (question 5)                                    |
| `ChannelBuilder<T>`, `Channel<T>`, `Subscribing<T>`, `Each<T>` | `aio::ChannelBuilder<T>`, `aio::Channel<T>`, `aio::Subscribing<T>`, `aio::Each<T>` |

The values are the blocking modules' own, not copied: `Snapshot`,
`Explained`, `Line`, `File`, `Env`, `Live`, `Secret`, `Required`, `Fence`,
`Message`, `Missed`, `Stopper` and `TxChannel`. A config's callback watch,
and a channel's handler if question 4 keeps it out, are the blocking
handle's, opened from `store.blocking()`.

## jobs

What a program awaits on its queues, schedules, workers and runs. Everything
follows the foundation; what is the jobs engine's own:

- **The handles** are `aio::Queue<V>`, `aio::Schedule`, their builders
  `aio::QueueBuilder<V>`, `aio::ScheduleBuilder` and `aio::Workers<'_, V>`,
  and what they hand out: `aio::JobCall<'_, V>`, `aio::Worker`, `aio::Run`,
  `aio::Claimed<V>`, `aio::Watch<V>` and `aio::All<V>`. The answers stay the
  blocking module's plain data: `jobs::Job<V>`, `Page<V>`, `Filter`, `State`,
  `LastRun`, `Outcome`, `When`, `Concurrency`, `Maintenance`, `PAGE_JOBS`.
  The names are written `aio::X` as the foundation writes them; question 1
  asks where they live, since `All` and `Page` are four engines' each.
- **Opening stays a plain call**: `store.queue::<V>(name)…open()?`,
  `db.queue::<V>(name)…open()?` and `store.schedule(name)…open()?`. A first
  open migrates jobs.db, gives back the leases a dead process held and
  registers the queue; a schedule's open writes its repeat.
- **A handler is async and runs inside the worker's future**, on the
  program's executor, as many at once as the worker's concurrency. It takes
  its `Run` by value (question 4). The claim loop, which leases due jobs and
  settles finished ones in one grouped write, stays on a thread of the
  store's, as a client's worker over the wire has it today
  (`start_remote`, work.rs:720): a hundred jobs still commit once.
- **A worker starts at its first poll** and is a future the program spawns:
  `tokio::spawn(queue.work(handler))`. It needs no runtime of its own.
- **Decoding stays strict.** A job whose value no longer reads as `V` is
  failed for good with that error by a worker or a claim, as today
  (work.rs:495, queue.rs:380), and a read of it fails `Corrupt`; no job is
  skipped silently. Its error is to name the job's id: `get` and `watch` do,
  a page of `list` or `all` does not name it yet (read.rs:350, queue.rs:293).
  The async reads say what the blocking core says.

### Queue: writes and reads

Blocking, as `docs/guides/jobs/ids.md` and `watching.md` show it today:

```rust
use std::time::Duration;
use tinystore::jobs::Filter;

let later = store.queue::<Draft>("later").open()?;

later.delay(Duration::from_secs(5)).add(&draft)?;
let added: bool = later.id(&id).at(nine_am).add(&draft)?;
later.set(&id, &draft)?;
let edited: bool = later.id(&id).at(ten_am).update(&draft)?;
let job = later.get(&id)?;
let page = later.list(&Filter::prefix("chat:42:"))?;
for job in later.all(Filter::prefix("chat:42:")) {
    show(job?);
}
for job in later.watch(&id) {
    send(job?.state);
}
let cancelled: bool = later.cancel(&id)?;
```

Async:

```rust
use std::time::Duration;
use tinystore::jobs::Filter;
use tokio_stream::StreamExt; // or futures::StreamExt: next() on any Stream

let later = store.queue::<Draft>("later").open()?; // a plain call, as today

later.delay(Duration::from_secs(5)).add(&draft).await?;
let added: bool = later.id(&id).at(nine_am).add(&draft).await?;
later.set(&id, &draft).await?;
let edited: bool = later.id(&id).at(ten_am).update(&draft).await?;
let job = later.get(&id).await?;
let page = later.list(&Filter::prefix("chat:42:")).await?;
let mut jobs = later.all(Filter::prefix("chat:42:"));
while let Some(job) = jobs.next().await {
    show(job?);
}
let mut watch = later.watch(&id);
while let Some(job) = watch.next().await {
    send(job?.state);
}
let cancelled: bool = later.cancel(&id).await?;
```

- The writes queue at jobs.db's writer through the completion forms the
  wire already uses, `Queue::write_then` (queue.rs:456) and
  `Queue::cancel_then` (queue.rs:249); the future wakes when the commit is
  durable, and the queue's workers and watchers are woken on the committing
  thread, as now.
- `get` and `list` run on the store's read pool: `get` counts the jobs ahead
  of a waiting one, up to 10,000 rows (read.rs:375), which is why the wire
  already sends `jobs.get` to a session worker rather than inline
  (wire/jobs.rs:64). Question 5.
- `all` and `watch` are streams, both `Unpin`, so `next()` needs no pin. `all`
  reads a page on the pool when the last one is used up, holding nothing
  between pages, as its iterator does. `watch` registers with the queue's
  watchers (`Subscription`, watch.rs:73), whose callback wakes the stream;
  each wake reads the job again on the pool, one read at a time, and a change
  heard meanwhile reads once more, as the wire's watch does
  (wire/jobs.rs:1009). It yields the job, each change, and ends with the
  job's end. Question 8 has the one difference.

### Workers and their handlers

Blocking:

```rust
fn send(email: Email, run: &Run) -> Result<(), AppError> {
    let body: String = run.step("render", || render(&email))?;
    smtp().send(&email.to, &body)
}

let worker = emails.work(send)?;            // handlers on threads the store starts
let four = emails.concurrency(4).work(send)?;
let ran: usize = emails.run_due(send)?;     // tests and scripts
worker.stop();                              // waits for the handlers under way
```

Async:

```rust
async fn send(email: Email, run: Run) -> Result<(), AppError> {
    let body: String = run.step("render", || render(&email)).await?;
    smtp().send(&email.to, &body).await
}

let worker = tokio::spawn(emails.work(send).until(tokio::signal::ctrl_c()));
let four = tokio::spawn(emails.concurrency(4).work(send));
let ran: usize = emails.run_due(send).await?;
worker.await??; // ctrl-c: no job more, the handlers under way finished and settled
four.abort();   // dropped: what it held goes back, what ran is retried
```

- `work` returns an `aio::Worker` at once, a `Future<Output = Result<()>>`
  that does nothing until polled. Its first poll starts the claim loop with a
  hand of the worker's own (the `Hand` trait, work.rs:113): the loop reads
  each claimed job's value on its own thread, as the wire's does
  (wire/jobs.rs:683), and hands it over; the worker begins the job
  (`Lease::begin`), polls its handler beside the others, and answers the loop
  (`Answers`, work.rs:661) with how the handler's result settles it: `Ok` is
  done, the run's `retry`, `snooze` and `fail` say otherwise, an error or a
  panic retries after the backoff, its text kept as the job's error.
- The handler is `Fn(V, Run) -> Fut`, with
  `Fut: Future<Output = Result<R, E>>`, `R: Into<Outcome>` and `E: Display`:
  the blocking one with an async answer. The worker is `Send` when the
  handler and its futures are.
- **Stopping one worker**: `until(signal)` takes any future; when it is ready
  the worker takes no job more, waits for the handlers under way, each within
  the queue's timeout and a grace, and returns once the loop wrote what they
  answered. Question 2 has the other shapes.
- **Dropping a worker** is the abort: the jobs handed and not started go back
  uncounted, and the jobs whose handler's future was dropped mid-run are
  retried after their backoff, the attempt counted, as a client's worker that
  ends with jobs in hand (wire/jobs.rs:536). Drop waits for nothing; the loop
  writes it and ends on its thread.
- **The store's close** stops every worker, as it does now; the worker's
  future then returns `Ok(())`.
- `run_due` is the same worker with the loop ending once nothing is due and
  nothing is held, `RemoteWork::until_idle` (work.rs:709); its answer is how
  many jobs ran.
- A cancel of a running job marks its lease (claim.rs:140): `run.stopped()`
  turns true and what the handler returns settles nothing, as now, and the
  lease's hook (`Lease::when_cancelled`, claim.rs:152) wakes the worker.
  Question 3 asks whether the worker should drop that handler's future.

### A run's steps

`aio::Run` has the blocking run's calls, every one plain, memory only, except
`step`, whose work is async:

```rust
// blocking
let found: Vec<Doc> = run.step("search", || search(&question.text))?;
// async
let found: Vec<Doc> = run.step("search", || search(&question.text)).await?;
```

- The kept answer is a point read by the job and the step's name
  (steps.rs:53), inline; a kept one comes back without running the work.
- The work's future runs inside the handler's. Its answer is kept at the
  writer, while the attempt's lease holds the job, and a lease another claim
  took is `Conflict`, as now; the keep lacks a completion form today
  (steps.rs:69).
- Dropped before the work answers, nothing is kept and the step runs again
  in the next attempt; dropped once the keep was queued, the keep commits.

### A loop of the program's own: claim and settle

Blocking:

```rust
while let Some(claimed) = imports.claim()? {
    let outcome = match import(&claimed.value) {
        Ok(()) => claimed.run().done(),
        Err(error) => claimed.run().fail(error),
    };
    claimed.settle(outcome)?;
}
```

Async:

```rust
while let Some(claimed) = imports.claim().await? {
    let outcome = match import(&claimed.value).await {
        Ok(()) => claimed.run().done(),
        Err(error) => claimed.run().fail(error),
    };
    claimed.settle(outcome).await?;
}
```

- `claim` never waits for a job, as today: `None` when nothing is due. Its
  lease is a write at the writer; a spilled value is read after the commit,
  inline, never inside the completion, whose thread leads the next commit.
  A value that no longer reads fails its job and the claim takes the next, as
  queue.rs:380 does now.
- `settle` is a write; the memory it changes after the commit (the lease let
  go, the watchers and the alarm woken) changes in the completion, so that a
  dropped future still releases the job.

### Schedules

Blocking, as `docs/guides/jobs/schedules.md` shows it:

```rust
let cleanup = store.schedule("cleanup").cron("10 3 * * *", "Europe/Berlin").work(|run| purge(run.at()))?;
let next = cleanup.get()?; // when it runs next, how the last run went
cleanup.stop();
cleanup.cancel()?; // until the program opens it again
```

Async:

```rust
let cleanup = store.schedule("cleanup").cron("10 3 * * *", "Europe/Berlin").open()?; // writes its repeat
let worker = tokio::spawn(cleanup.work(|run| purge(run.at())).until(tokio::signal::ctrl_c()));
let next = cleanup.get().await?;
cleanup.cancel().await?;

// or, for a program that never reads it, the builder's shortcut:
let worker = store.schedule("cleanup").cron("10 3 * * *", "Europe/Berlin").work(|run| purge(run.at()))?;
tokio::spawn(worker);
```

- A schedule's handler is `Fn(Run) -> Fut`. Its worker is a queue's worker
  of `()`, so it starts, stops and drops as one.
- `aio::Schedule` has no `stop`: it holds no worker, the program does.
  Question 7.

### In a database's transaction and batch

Blocking, as `docs/guides/jobs/your-database.md` shows it:

```rust
db.tx(|tx| -> tinystore::Result<()> {
    let note = tx.exec(sql!("insert into notes (body) values (?)", body))?;
    tx.with(&indexing).add(&Index { note_id: note.last_insert_rowid })?;
    Ok(())
})?;
db.batch([sql!("update notes set body = ? where id = ?", body, note_id).into(), indexing.adding(&Index { note_id })])?;
```

Async:

```rust
let queue = indexing.clone(); // the closure runs on the pool's thread: it owns what it takes
db.tx(move |tx| -> tinystore::Result<()> {
    let note = tx.exec(sql!("insert into notes (body) values (?)", body))?;
    tx.with(&queue).add(&Index { note_id: note.last_insert_rowid })?; // jobs::TxQueue, blocking, as today
    Ok(())
})
.await?;
db.batch([sql!("update notes set body = ? where id = ?", body, note_id).into(), indexing.adding(&Index { note_id })])
    .await?;
```

- Inside a transaction's closure every queue call is the blocking
  `jobs::TxQueue`'s, since the closure holds the writer on a pool thread and
  must not wait on the program's `.await`: `tx.with(&queue)` takes an
  `aio::Queue` and gives that `TxQueue`.
- `adding` checks the call and encodes its value, without I/O, so it stays
  plain; the batch is sql's and awaited there.

### Maintenance

```rust
let removed = tinystore::jobs::maintain(&store)?;              // blocking
let removed = tinystore::aio::jobs::maintain(&store).await?;   // async: the whole pass on the pool
```

A store opened with `background: false` leaves maintenance to the program,
a test mostly; the pass is batches of deletes, 10,000 rows a commit, and runs
to its end once polled. Question 9 asks whether it needs an async form.

### Every call

In the drop column, "commits" means that a polled future's write commits and
its answer is dropped; a future never polled does nothing.

| Blocking                                                   | Async                                                               | Runs                                                                               | A drop                                                  |
|------------------------------------------------------------|---------------------------------------------------------------------|------------------------------------------------------------------------------------|---------------------------------------------------------|
| `store.queue::<V>(name)`, `db.queue::<V>(name)`            | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `QueueBuilder` options: attempts … max_waiting             | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `QueueBuilder::open() -> Result<Queue<V>>`                 | the same, blocking (the foundation)                                 | the caller's thread: a first open migrates and registers                           | -                                                       |
| `queue.add(&V) -> Result<bool>`                            | `async fn add(&self, &V) -> Result<bool>`                           | writer, `write_then`, queue.rs:456                                                 | commits                                                 |
| `queue.set(id, &V) -> Result<()>`                          | `async fn set(&self, id, &V) -> Result<()>`                         | writer, `write_then`                                                               | commits                                                 |
| `queue.update(id, &V) -> Result<bool>`                     | `async fn update(&self, id, &V) -> Result<bool>`                    | writer, `write_then`                                                               | commits                                                 |
| `queue.cancel(id) -> Result<bool>`                         | `async fn cancel(&self, id) -> Result<bool>`                        | writer, `cancel_then`, queue.rs:249                                                | commits; a running handler is told to stop              |
| `queue.get(id) -> Result<Option<Job<V>>>`                  | `async fn get(&self, id) -> Result<Option<Job<V>>>`                 | pool (question 5)                                                                  | the read stops, its reader back                         |
| `queue.list(&Filter) -> Result<Page<V>>`                   | `async fn list(&self, &Filter) -> Result<Page<V>>`                  | pool                                                                               | the read stops                                          |
| `queue.all(Filter) -> All<V>`, an `Iterator`               | `fn all(&self, Filter) -> aio::All<V>`, a `Stream`                  | pool, a page when the last is used up                                              | stops; a page under way stops                           |
| `queue.watch(id) -> Watch<V>`, an `Iterator`               | `fn watch(&self, id) -> aio::Watch<V>`, a `Stream`                  | waiter: the queue's watchers, watch.rs:73; each read on the pool                   | stops watching; a read under way stops                  |
| `queue.work(F) -> Result<Worker>`                          | `fn work(&self, F) -> aio::Worker`, a `Future<Output = Result<()>>` | the claim loop on a store thread, work.rs:720; handlers inside the future          | no job more; held go back, in hand retried, counted     |
| `queue.run_due(F) -> Result<usize>`                        | `async fn run_due(&self, F) -> Result<usize>`                       | as `work`, until nothing is due, work.rs:709                                       | as a worker's                                           |
| `queue.claim() -> Result<Option<Claimed<V>>>`              | `async fn claim(&self) -> Result<Option<aio::Claimed<V>>>`          | writer, lacking a completion form, queue.rs:368; a spilled value inline            | commits; the job back when its lease ends (question 6)  |
| `queue.concurrency(n) -> Workers<'_, V>`                   | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `queue.id`, `at`, `delay`, `group` -> `JobCall<'_, V>`     | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `queue.adding(&V) -> sql::Write`                           | the same, plain                                                     | checks and encodes                                                                 | -                                                       |
| `workers.work(F) -> Result<Worker>`                        | `fn work(self, F) -> aio::Worker`                                   | as `queue.work`                                                                    | as a worker's                                           |
| `workers.run_due(F) -> Result<usize>`                      | `async fn run_due(self, F) -> Result<usize>`                        | as `queue.run_due`                                                                 | as a worker's                                           |
| `call.id`, `at`, `delay`, `group`, `every`, `cron`         | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `call.add(&V) -> Result<bool>`                             | `async fn add(self, &V) -> Result<bool>`                            | writer, `JobCall::write_then`, call.rs:121                                         | commits                                                 |
| `call.set(&V) -> Result<()>`                               | `async fn set(self, &V) -> Result<()>`                              | writer, `JobCall::write_then`                                                      | commits                                                 |
| `call.update(&V) -> Result<bool>`                          | `async fn update(self, &V) -> Result<bool>`                         | writer, `JobCall::write_then`                                                      | commits                                                 |
| `call.adding(&V) -> sql::Write`                            | the same, plain                                                     | checks and encodes                                                                 | -                                                       |
| `worker.stop()`                                            | `fn until(self, signal: impl Future) -> aio::Worker` (question 2)   | waiter: the signal, then the loop's `Ended`, work.rs:717                           | -                                                       |
| `run.step(name, FnOnce() -> Result<T, E>) -> Result<T, E>` | `async fn step(&self, name, FnOnce() -> Fut) -> Result<T, E>`       | kept read inline, steps.rs:53; the keep at the writer, lacking a form, steps.rs:69 | before the answer nothing kept; after, the keep commits |
| `run.id`, `at`, `attempt`, `group`, `stopped`              | the same, plain                                                     | memory                                                                             | -                                                       |
| `run.set_progress(&impl Serialize) -> Result<()>`          | the same, plain                                                     | memory; watchers' callbacks return at once                                         | -                                                       |
| `run.done`, `retry`, `snooze`, `fail` -> `Outcome`         | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `claimed.value`, `claimed.run() -> &Run`                   | the same, `&aio::Run`                                               | no I/O                                                                             | -                                                       |
| `claimed.settle(impl Into<Outcome>) -> Result<()>`         | `async fn settle(self, impl Into<Outcome>) -> Result<()>`           | writer, lacking a completion form, queue.rs:649                                    | commits; the job let go in memory                       |
| `store.schedule(name)`, `every`, `cron`, `attempts` …      | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `ScheduleBuilder::open() -> Result<Schedule>`              | the same, blocking (the foundation)                                 | the caller's thread: writes its repeat, schedule.rs:171                            | -                                                       |
| `ScheduleBuilder::work(F) -> Result<Schedule>`             | `fn work(self, F) -> Result<aio::Worker>` (question 7)              | opens, blocking; then as `queue.work`                                              | as a worker's                                           |
| -                                                          | `schedule.work(F) -> aio::Worker` (question 7)                      | as `queue.work`                                                                    | as a worker's                                           |
| `schedule.get() -> Result<Option<Job<()>>>`                | `async fn get(&self) -> Result<Option<Job<()>>>`                    | pool                                                                               | the read stops                                          |
| `schedule.run_due(F) -> Result<usize>`                     | `async fn run_due(&self, F) -> Result<usize>`                       | as `queue.run_due`                                                                 | as a worker's                                           |
| `schedule.cancel() -> Result<bool>`                        | `async fn cancel(&self) -> Result<bool>`                            | writer, `cancel_then`                                                              | commits                                                 |
| `schedule.stop()`                                          | none: the worker stops by `until` or a drop                         | -                                                                                  | -                                                       |
| `tx.with(&queue)`: add, set, update, cancel, get, id …     | the same blocking `jobs::TxQueue` calls, inside the closure         | pool: the transaction's closure                                                    | the transaction runs to its end                         |
| `jobs::maintain(&Store) -> Result<Maintenance>`            | `async fn maintain(&aio::Store) -> Result<Maintenance>`             | pool, the whole pass                                                               | runs to its end                                         |

## sql

The application's own databases under `tinystore::aio`. The handles are new
types with the blocking names, `aio::sql::Database`, `aio::sql::DatabaseBuilder`,
`aio::sql::Table<T>` and `aio::sql::Query<T>` (the module path is question 1);
everything else is `tinystore::sql`'s, used as it is: `Sql` and `sql!`, `Done`,
`Page<T>`, `Write`, `Upsert`, `Direction`, `Migrations`, the pieces
(`sql::eq`, `sql::or`, `sql::value`…) and the transaction's `sql::Tx`.

What holds for every call below:

- A call converts its arguments and clones its handle when it is made, so
  its future borrows nothing and is `Send + 'static`: `tokio::spawn(db.exec(q))`
  works, and so does a `join_all` of reads. Nothing runs before the first poll.
- A row type is `DeserializeOwned + Send + 'static`: a read's rows are decoded
  on the pool thread that read them, not on the executor (question 2).
- Every read of sql is a statement, so none is a point read: each runs on the
  store's read pool. A statement that turns out to write, one with
  `returning`, goes on from there to the writer's completion and frees the
  pool thread, as `rows_then` does for the wire today.
- A read dropped stops (STORE-09); a write polled commits; a transaction
  polled runs to its end or its five seconds (SQL-07).

### Database

Reads and writes, blocking:

```rust
use tinystore::{Store, sql};

let store = Store::open("data", Default::default())?;
let db = store.database("app").migrations("migrations").open()?;
let mine: Vec<Note> = db.all(sql!("select id, title, done from notes where author_id = ?", user_id))?;
let left: i64 = db.scalar(sql!("select count(*) from notes where author_id = ? and not done", user_id))?;
let done = db.exec(sql!("insert into notes (id, author_id, title) values (?, ?, ?)", id, user_id, "Buy milk"))?;
```

The same, aio:

```rust
use tinystore::aio::Store;
use tinystore::sql;

let store = Store::open("data", Default::default())?;
let db = store.database("app").migrations("migrations").open()?; // plain: a first open may migrate
let mine: Vec<Note> = db.all(sql!("select id, title, done from notes where author_id = ?", user_id)).await?;
let left: i64 = db.scalar(sql!("select count(*) from notes where author_id = ? and not done", user_id)).await?;
let done = db.exec(sql!("insert into notes (id, author_id, title) values (?, ?, ?)", id, user_id, "Buy milk")).await?;
```

A row and its job in one batch, blocking:

```rust
let indexing = db.queue::<Index>("indexing").open()?;
db.batch([
    sql!("update notes set body = ? where id = ?", body, note).into(),
    indexing.adding(&Index { note }), // written with the row, or not at all
])?;
```

aio:

```rust
let indexing = db.queue::<Index>("indexing").open()?; // an aio::jobs::Queue<Index>
db.batch([
    sql!("update notes set body = ? where id = ?", body, note).into(),
    indexing.adding(&Index { note }), // plain: it builds the write, the batch runs it
])
.await?;
```

A transaction, blocking:

```rust
let booked = db.tx(|tx| -> tinystore::Result<bool> {
    let left: i64 = tx.scalar(sql!("select seats_left from flights where id = ?", flight_id))?;
    if left == 0 {
        return Ok(false);
    }
    tx.exec(sql!("update flights set seats_left = seats_left - 1 where id = ?", flight_id))?;
    tx.with(&receipts).add(&Receipt { flight_id, user_id })?;
    Ok(true)
})?;
```

aio: the closure is the blocking one, word for word, made `move`:

```rust
let receipts = receipts.clone(); // an aio::jobs::Queue<Receipt>, moved into the closure
let booked = db
    .tx(move |tx| -> tinystore::Result<bool> {
        let left: i64 = tx.scalar(sql!("select seats_left from flights where id = ?", flight_id))?;
        if left == 0 {
            return Ok(false);
        }
        tx.exec(sql!("update flights set seats_left = seats_left - 1 where id = ?", flight_id))?;
        tx.with(&receipts).add(&Receipt { flight_id, user_id })?;
        Ok(true)
    })
    .await?;
```

- The closure gets the same `sql::Tx`, and calls on it are not awaited: it
  holds the file's writer, and an `.await` inside would hold it across the
  program's own waits. The handbook's rule stands: nothing that waits on the
  world inside a transaction.
- It is `FnOnce(&sql::Tx<'_>) -> Result<T, E> + Send + 'static`, with `T` and
  `E` `Send + 'static`: it runs on a store thread after `tx` returned, so it
  owns what it uses. A borrowing closure would be unsound once its future is
  forgotten (question 4).
- It runs on the database's line of the store's pool, `sql <name>`, the line
  the wire's transactions take already (wire/sql.rs:564): one transaction of a
  database at a time, in the order they were polled, across aio callers and
  wire clients. A hundred waiting hold one thread, not a hundred, which is
  what wire/workers.rs:89-95 says went wrong when each waited on its own
  thread for the writer's mutex.
- Its five seconds count from its first poll, the wait in the line included,
  as the blocking call's count from the call, the wait for the writer
  included.
- A bucket, a queue, a channel or a table's index joins as it does in a
  blocking transaction, `tx.with(&receipts)` with an aio handle (question 6).

A slow query whose caller left, blocking:

```rust
let token = CancellationToken::timeout(Duration::from_secs(2));
let totals: Vec<Total> = token.run(|| db.all("select user_id, sum(total) from orders group by user_id"))?;

let token = CancellationToken::new();
for query in queries {
    let (db, token) = (db.clone(), token.clone());
    tokio::task::spawn_blocking(move || token.run(|| db.all::<serde_json::Value>(query)));
}
token.cancel(); // every query still running stops with ErrorKind::Cancelled
```

aio: dropping the future is the cancel.

```rust
let totals = db.all::<Total>("select user_id, sum(total) from orders group by user_id");
let totals = tokio::time::timeout(Duration::from_secs(2), totals).await;
// Err(Elapsed): the future was dropped, its statement interrupted, its reader given back

let reads = queries.iter().map(|query| db.all::<serde_json::Value>(query.as_str()));
let panels = futures::future::join_all(reads).await;
// the handler dropped when its client leaves drops every panel's read, and each stops
```

| Blocking                                                                  | aio                                                                                                 | Runs                                                                      | A dropped future                                                                            |
|---------------------------------------------------------------------------|-----------------------------------------------------------------------------------------------------|---------------------------------------------------------------------------|---------------------------------------------------------------------------------------------|
| `Store::database(&self, name: &str) -> DatabaseBuilder`                   | `aio::Store::database(&self, name: &str) -> aio::sql::DatabaseBuilder`                              | plain                                                                     |                                                                                             |
| `DatabaseBuilder::migrations(self, impl Into<Migrations>) -> Self`        | the same                                                                                            | plain                                                                     |                                                                                             |
| `DatabaseBuilder::durability(self, Durability) -> Self`                   | the same                                                                                            | plain                                                                     |                                                                                             |
| `DatabaseBuilder::open(self) -> Result<Database>`                         | `open(self) -> Result<aio::sql::Database>`                                                          | stays blocking: a first open applies and checks the migrations            |                                                                                             |
| `Database::name(&self) -> &str`                                           | the same                                                                                            | plain                                                                     |                                                                                             |
| `all<T>(&self, statement: impl Into<Sql>) -> Result<Vec<T>>`              | `async fn all<T>(&self, statement: impl Into<Sql>) -> Result<Vec<T>>`                               | pool; a statement that writes goes on to the writer's completion          | a read stops: statement interrupted, reader back; one that writes commits, its rows dropped |
| `one<T>(&self, statement: impl Into<Sql>) -> Result<Option<T>>`           | `async fn one<T>(&self, statement: impl Into<Sql>) -> Result<Option<T>>`                            | as `all`                                                                  | as `all`                                                                                    |
| `scalar<T>(&self, statement: impl Into<Sql>) -> Result<T>`                | `async fn scalar<T>(&self, statement: impl Into<Sql>) -> Result<T>`                                 | as `all`                                                                  | as `all`                                                                                    |
| `exec(&self, statement: impl Into<Sql>) -> Result<Done>`                  | `async fn exec(&self, statement: impl Into<Sql>) -> Result<Done>`                                   | writer's completion                                                       | polled: commits, its `Done` dropped; unpolled: nothing                                      |
| `batch<I>(&self, writes: I) -> Result<Vec<Done>>`                         | `async fn batch<I>(&self, writes: I) -> Result<Vec<Done>>`                                          | writer's completion                                                       | polled: all of it commits or none, its `Done`s dropped                                      |
| `tx<T, E>(&self, work: impl FnOnce(&Tx) -> Result<T, E>) -> Result<T, E>` | `async fn tx<T, E>(&self, work: impl FnOnce(&Tx) -> Result<T, E> + Send + 'static) -> Result<T, E>` | pool, on the database's line                                              | polled: runs to its end or its bound, commits or rolls back, its value dropped              |
| `table<T>(&self, name: &str) -> Table<'static, T>`                        | `table<T>(&self, name: &str) -> aio::sql::Table<T>`                                                 | plain: costs nothing until its first call                                 |                                                                                             |
| `bucket<V>(&self, name: &str) -> kv::BucketBuilder<V>`                    | `bucket<V>(&self, name: &str) -> aio::kv::BucketBuilder<V>`                                         | plain; its `open` stays blocking, its calls are kv's section              |                                                                                             |
| `queue<V>(&self, name: &str) -> jobs::QueueBuilder<V>`                    | `queue<V>(&self, name: &str) -> aio::jobs::QueueBuilder<V>`                                         | plain; its `open` stays blocking, its calls are jobs' section             |                                                                                             |
| `search_index<T>(&self, name: &str) -> search::TableIndexBuilder<T>`      | `search_index<T>(&self, name: &str) -> aio::search::TableIndexBuilder<T>`                           | plain; its `open` stays blocking, its calls are search's section          |                                                                                             |
| `drop_search_index(&self, name: &str) -> Result<bool>`                    | `async fn drop_search_index(&self, name: &str) -> Result<bool>`                                     | pool, on the database's line: it is a transaction                         | polled: the triggers come off in one commit or not at all, the answer dropped               |
| `Queue::adding(&self, value: &V) -> Write`                                | `aio::jobs::Queue::adding(&self, value: &V) -> Write`                                               | plain: checks the call and encodes the value; the batch runs it           |                                                                                             |
| `JobCall::adding(self, value: &V) -> Write`                               | the aio job call's `adding(self, value: &V) -> Write`                                               | plain                                                                     |                                                                                             |
| none                                                                      | `From<sql::Database> for aio::sql::Database`, `blocking(&self) -> &sql::Database`                   | plain: one `Arc` either way, as `aio::Store::from` and `store.blocking()` |                                                                                             |

How each is built:

- `all`, `one`, `scalar`: a pool job runs `Database::rows_then`
  (sql/database.rs:247) under the future's token: its read branch reads on
  that thread (:254-261), its write branch hands the statement to
  `File::submit` (:263-266) and the pool thread is free. The future's drop
  cancels the token, which interrupts the reader (sqlite/readers.rs:341-346).
- `exec`, `batch`: `Database::exec_then` (sql/database.rs:214) and
  `batch_then` (:227), which queue the write through `File::submit`
  (sqlite/file.rs:200) and answer on the committing thread. Both lead the
  commit on the caller's thread when nobody leads (sqlite/group.rs:165),
  which an aio write must not do: see core.
- `tx`: `Database::tx` (sql/database.rs:190) as it is, run as a job of the
  database's line (wire/workers.rs:97); its value, error or panic go back to
  the future.
- `drop_search_index`: inside.rs:116, which takes the index's change lock and
  runs `File::transaction` (search/rebuild.rs:380-392): a line job, as `tx`.

### Table and Query

Blocking:

```rust
let orders = db.table::<Order>("orders");
let open = orders
    .filter(sql::eq("user_id", &user_id))
    .filter(sql::is_in("status", &["pending", "paid"]))
    .order_by("id", Direction::Desc)
    .limit(20)
    .all()?;
let newest = orders.filter(sql::eq("user_id", &user_id)).order_by("id", Direction::Desc);
let page = newest.list(50, None)?;
let order = orders.insert(&Order { id: 0, user_id, total, status: "pending".into(), created_at })?;
orders.filter(sql::eq("id", &order.id)).update([("status", sql::value("paid"))])?;
```

aio: the builder is the same and plain; the call that ends it is awaited.

```rust
let orders = db.table::<Order>("orders"); // an aio::sql::Table<Order>
let open = orders
    .filter(sql::eq("user_id", &user_id))
    .filter(sql::is_in("status", &["pending", "paid"]))
    .order_by("id", Direction::Desc)
    .limit(20)
    .all()
    .await?;
let newest = orders.filter(sql::eq("user_id", &user_id)).order_by("id", Direction::Desc);
let page = newest.list(50, None).await?;
let order = orders.insert(&Order { id: 0, user_id, total, status: "pending".into(), created_at }).await?;
orders.filter(sql::eq("id", &order.id)).update([("status", sql::value("paid"))]).await?;
```

Rows that include rows read the same way: `include` takes an
`&aio::sql::Query<C>`, and `.all().await` runs the one statement.

```rust
let latest = db
    .table::<Order>("orders as o")
    .select::<OrderLine>("o.id, o.total")
    .filter("o.user_id = u.id")
    .order_by("o.id", Direction::Desc)
    .limit(3);
let customers = db.table::<Customer>("users as u").include("orders", &latest).all().await?;
```

| Blocking                                                                 | aio                                                                        | Runs                                                | A dropped future                               |
|--------------------------------------------------------------------------|----------------------------------------------------------------------------|-----------------------------------------------------|------------------------------------------------|
| `Table::name(&self) -> &str`                                             | the same                                                                   | plain                                               |                                                |
| `Table::insert(&self, row: &T) -> Result<T>`                             | `async fn insert(&self, row: &T) -> Result<T>`                             | writer's completion; the row is encoded at the call | polled: commits, the row it gives back dropped |
| `Table::insert_all(&self, rows: &[T]) -> Result<Vec<T>>`                 | `async fn insert_all(&self, rows: &[T]) -> Result<Vec<T>>`                 | writer's completion                                 | polled: all of them commit or none             |
| `Table::upsert(&self, row: &T, upsert: Upsert) -> Result<Option<T>>`     | `async fn upsert(&self, row: &T, upsert: Upsert) -> Result<Option<T>>`     | writer's completion                                 | polled: commits                                |
| `Query`'s steps, `filter` to `offset`, each `(&self, …) -> Query`        | the same, each giving an `aio::sql::Query`                                 | plain: each builds the next query                   |                                                |
| `Query::to_sql(&self) -> Result<Sql>`                                    | the same                                                                   | plain                                               |                                                |
| `Query::all(&self) -> Result<Vec<T>>`                                    | `async fn all(&self) -> Result<Vec<T>>`                                    | pool                                                | stops: statement interrupted, reader back      |
| `Query::one(&self) -> Result<Option<T>>`                                 | `async fn one(&self) -> Result<Option<T>>`                                 | pool                                                | stops                                          |
| `Query::scalar<V>(&self) -> Result<V>`                                   | `async fn scalar<V>(&self) -> Result<V>`                                   | pool                                                | stops                                          |
| `Query::count(&self) -> Result<u64>`                                     | `async fn count(&self) -> Result<u64>`                                     | pool                                                | stops                                          |
| `Query::explain(&self) -> Result<Vec<String>>`                           | `async fn explain(&self) -> Result<Vec<String>>`                           | pool                                                | stops                                          |
| `Query::list(&self, limit: u64, after: Option<&str>) -> Result<Page<T>>` | `async fn list(&self, limit: u64, after: Option<&str>) -> Result<Page<T>>` | pool                                                | stops; no cursor was given out                 |
| `Query::update<I, S>(&self, sets: I) -> Result<Done>`                    | `async fn update<I, S>(&self, sets: I) -> Result<Done>`                    | writer's completion                                 | polled: commits                                |
| `Query::delete(&self) -> Result<Done>`                                   | `async fn delete(&self) -> Result<Done>`                                   | writer's completion                                 | polled: commits                                |

The steps are `filter`, `select`, `include`, `join`, `left_join`, `group_by`,
`having`, `order_by`, `order_by_sql`, `limit` and `offset`, and `select::<S>`
changes the row type, as in the blocking builder.

How each is built:

- The builder's steps clone `Parts` (sql/query.rs:130) as they do today; only
  the runner differs, an `aio::sql::Database` where the blocking query holds
  a `Runner` (:23).
- A read renders its statement on the calling thread (`render`, :631; a
  count's, :404-417; a page's keyset, :546-560), runs it as a pool job,
  and finishes there: decoding with the nesting (:524), or a page's cursor
  from its last row (:561-566). The blocking calls do the three in one
  function today; see core.
- A write renders its statement at the call (`insert_of`, :759; the upsert's
  text, :259-282; an update's, :431-453) and sends it to the writer: `exec_then`
  for `update` and `delete`, the write branch of `rows_then` for the inserts
  and the upsert, whose `returning *` gives the rows back. A builder's write
  is known to write, so it skips the reader's probe (sql/database.rs:254).

### The transaction's own calls

Inside the closure of `aio::sql::Database::tx` everything is the blocking
`sql::Tx`, unchanged: `tx.all`, `tx.one`, `tx.scalar`, `tx.exec`,
`tx.table(…)` and its queries, `tx.with(&handle)`. They run on the line's
thread, which holds the writer; none is awaited.

## Blobs

`tinystore::aio::blobs` mirrors `tinystore::blobs`: the same `Files`,
`FilesBuilder`, `FileCall`, `List`, `All`, `StoredFile` and `Upload`, the same
verbs, and the same answers, `FileInfo`, `Page`, `Usage` and `Maintenance`,
which are plain data and are not written twice. Opening a set stays a plain
call; every call that reads, writes or waits is awaited.

A blobs write is more than its commit:

| Step                              | Blocking today                                                   | aio                                           |
|-----------------------------------|------------------------------------------------------------------|-----------------------------------------------|
| take 16 KiB of `Options::memory`  | waits up to 10 s on a condvar                                    | a waiter, woken when memory comes back        |
| a new content id, 1 write in 1000 | a commit of its own, the caller waits                            | the writer's completion                       |
| the bytes past 16 KiB             | written to `uploads/`, synced and renamed on the caller's thread | the pool: file I/O never runs on the executor |
| the commit that names them        | `File::write`, the caller waits                                  | the writer's completion, `File::submit`       |
| removing the bytes it freed       | unlinked on the caller's thread after the commit                 | the pool, after the completion                |

A file of 16 KiB or less is kept inline in `blobs.db`, so its put is the
budget and the commit: no thread is taken, and without a memory budget
nothing waits but the commit. A larger one is the pool's until its bytes are
durable, then the writer's.

The ETag does not change: it is the quoted SHA-256 of the bytes, and
`if_match` compares bytes, not writes. A path written A, then B, then A
again matches the first A's ETag. A guard against that is a revision or a
generation of its own, decided apart from this book; the row already keeps
one, `files.revision`, which every write of it takes.

### Files: put, create, head, delete

```rust
// blocking
let avatars = store.files("avatars").max_file_size(5 << 20).open()?;
let info = avatars.key("42.png").content_type("image/png").put(&png)?;
let created = avatars.create("43.png", &png)?; // false: a file was there
let head = avatars.head("42.png")?; // Option<FileInfo>
avatars.key("42.png").if_match(&info.etag).delete()?;
```

```rust
// aio
use tinystore::aio::Store;

let store = Store::open("data", Options::default())?;
let avatars = store.files("avatars").max_file_size(5 << 20).open()?; // opening stays a plain call
let info = avatars.key("42.png").content_type("image/png").put(png).await?; // png: Vec<u8>, moved in
let created = avatars.create("43.png", other).await?;
let head = avatars.head("42.png").await?;
avatars.key("42.png").if_match(&info.etag).delete().await?;
```

The bytes are owned, `impl AsRef<[u8]> + Send + 'static` (a `Vec<u8>`, a
`Bytes`, a `String`): past 16 KiB a pool thread writes them while the future
may be dropped, so it cannot borrow them, and the future is `'static`, for
`tokio::spawn`.

### StoredFile: get, read_all, read_at, the bytes as a stream

```rust
// blocking
let Some(mut file) = avatars.get("42.png")? else { return Ok(not_found()) };
let info = file.info().clone();
let body = file.read_all()?; // checked against its SHA-256
let read = file.read_at(&mut chunk, start)?; // a range: not checked
std::io::copy(&mut file, &mut response)?; // Read: the whole file, checked
```

```rust
// aio
let Some(mut file) = avatars.get("42.png").await? else { return Ok(not_found()) };
let info = file.info().clone();
let body = file.read_all().await?;
let read = file.read_at(&mut chunk, start).await?;
let body = axum::body::Body::from_stream(file); // Stream: 256 KiB a piece, the last `corrupt` if a byte changed
```

`StoredFile` is a `Stream<Item = Result<Vec<u8>>>` where the blocking one is
`Read`, read from where `seek` put it: from the first byte it is checked and
its last piece is held back until the hash matches (BLOB-02), from anywhere
else it is a range. `seek` stays plain, since it only moves where the next
read begins. The file stays the version `get` opened through a replace or a
delete (BLOB-03), as it does now.

`read_at` reads into the pool's own buffer and copies into the caller's when
it is done, so that a future dropped mid-read never leaves a pool thread
writing into memory the program has taken back: one copy of the range.

### Upload: upload, write, commit

```rust
// blocking
let mut upload = reports.key("2026-10/report.csv").content_type("text/csv").upload()?;
std::io::copy(&mut rows, &mut upload)?;
let info = upload.commit()?; // dropped without it, the upload aborts
```

```rust
// aio
let mut upload = reports.key("2026-10/report.csv").content_type("text/csv").upload().await?;
while let Some(chunk) = rows.next().await {
    upload.write(&chunk?).await?;
}
let info = upload.commit().await?; // dropped without it, the upload aborts
```

`write` takes the whole piece, as Bun's and Python's `upload.write(chunk)`
do: in memory while the file may stay inline, then on the pool into its file
of `uploads/`. A `write` dropped after it was polled still writes its piece,
and the next call waits for it, so the upload's bytes are always the ones the
program gave in their order. `commit` syncs and renames on the pool, then
commits at the writer. `abort` and dropping stay plain: they remove one file
of `uploads/`.

### Folders: list, all, usage, clear

```rust
// blocking
let user = media.folder("users").folder(42);
let page = user.list().prefix("photos/").page()?;
let usage = user.usage()?;
for file in media.all() {
    println!("{}", file?.path);
}
user.clear()?;
```

```rust
// aio
let user = media.folder("users").folder(42);
let page = user.list().prefix("photos/").page().await?;
let usage = user.usage().await?;
let mut files = media.all(); // a Stream, a page read at a time
while let Some(file) = files.next().await {
    println!("{}", file?.path);
}
user.clear().await?;
```

### Copies and expiry

```rust
// blocking
docs.copy("notes.md", "notes (copy).md")?;
docs.key("final.md").if_match(&final_.etag).rename_from("draft.md")?;
reports.expire("report.csv", Duration::from_hours(1))?;
```

```rust
// aio
docs.copy("notes.md", "notes (copy).md").await?;
docs.key("final.md").if_match(&final_.etag).rename_from("draft.md").await?;
reports.expire("report.csv", Duration::from_hours(1)).await?;
```

### Maintenance

```rust
// blocking: a store opened with background: false
let done = tinystore::blobs::maintain(&store)?;
```

```rust
// aio
let done = tinystore::aio::blobs::maintain(&store).await?;
```

### Every call

Runs: plain, no I/O; inline, on the polling thread; pool, the store's read
pool; writer, the file's writer through its completion; waiter, a waker in a
queue and no thread. 25 calls are awaited; the rest are builders, options
and the open. On a node whose blobs.db is a copy, a write passes to its home
in a blocking round trip, so there every write runs on the pool.

| Blocking                                                      | aio                                                                         | Runs                                 | Dropped                                                  |
|---------------------------------------------------------------|-----------------------------------------------------------------------------|--------------------------------------|----------------------------------------------------------|
| `Store::files(name) -> FilesBuilder`                          | `aio::Store::files(name) -> FilesBuilder`                                   | plain                                | -                                                        |
| `FilesBuilder::ttl(Duration) -> Self`                         | the same                                                                    | plain                                | -                                                        |
| `FilesBuilder::max_file_size(u64) -> Self`                    | the same                                                                    | plain                                | -                                                        |
| `FilesBuilder::open() -> Result<Files>`                       | `open() -> Result<Files>`, not awaited                                      | blocking, at start                   | -                                                        |
| `Files::folder(impl Key) -> Files`                            | the same                                                                    | plain                                | -                                                        |
| `Files::key(&str) -> FileCall`                                | the same                                                                    | plain                                | -                                                        |
| `Files::put(path, impl AsRef<[u8]>) -> Result<FileInfo>`      | `async fn put(path, impl AsRef<[u8]> + Send + 'static) -> Result<FileInfo>` | waiter, pool past 16 KiB, writer     | polled, it commits; its answer is lost                   |
| `Files::create(path, impl AsRef<[u8]>) -> Result<bool>`       | `async fn create(path, impl AsRef<[u8]> + Send + 'static) -> Result<bool>`  | waiter, pool past 16 KiB, writer     | polled, it commits                                       |
| `Files::upload(path) -> Result<Upload>`                       | `async fn upload(path) -> Result<Upload>`                                   | waiter                               | leaves the queue, holds nothing                          |
| `Files::get(path) -> Result<Option<StoredFile>>`              | `async fn get(path) -> Result<Option<StoredFile>>`                          | inline, the pool to open a file      | stops; a file it opened is closed                        |
| `Files::head(path) -> Result<Option<FileInfo>>`               | `async fn head(path) -> Result<Option<FileInfo>>`                           | inline                               | answered in its first poll                               |
| `Files::delete(path) -> Result<()>`                           | `async fn delete(path) -> Result<()>`                                       | writer                               | polled, it commits                                       |
| `Files::copy(from, to) -> Result<FileInfo>`                   | `async fn copy(from, to) -> Result<FileInfo>`                               | writer                               | polled, it commits                                       |
| `Files::rename(from, to) -> Result<FileInfo>`                 | `async fn rename(from, to) -> Result<FileInfo>`                             | writer                               | polled, it commits                                       |
| `Files::expire(path, Duration) -> Result<bool>`               | `async fn expire(path, Duration) -> Result<bool>`                           | writer                               | polled, it commits                                       |
| `Files::list() -> List`                                       | the same                                                                    | plain                                | -                                                        |
| `Files::all() -> All`, an `Iterator`                          | `all() -> All`, a `Stream`                                                  | plain                                | -                                                        |
| `Files::usage() -> Result<Usage>`                             | `async fn usage() -> Result<Usage>`                                         | pool                                 | stops, its reader back (STORE-09)                        |
| `Files::clear() -> Result<()>`                                | `async fn clear() -> Result<()>`                                            | writer                               | polled, it commits                                       |
| `FileCall::content_type`, `meta`, `ttl`, `if_match`, `size`   | the same                                                                    | plain                                | -                                                        |
| `FileCall::put(impl AsRef<[u8]>) -> Result<FileInfo>`         | `async fn put(impl AsRef<[u8]> + Send + 'static) -> Result<FileInfo>`       | waiter, pool past 16 KiB, writer     | polled, it commits                                       |
| `FileCall::create(impl AsRef<[u8]>) -> Result<bool>`          | `async fn create(impl AsRef<[u8]> + Send + 'static) -> Result<bool>`        | waiter, pool past 16 KiB, writer     | polled, it commits                                       |
| `FileCall::upload() -> Result<Upload>`                        | `async fn upload() -> Result<Upload>`                                       | waiter                               | leaves the queue, holds nothing                          |
| `FileCall::delete() -> Result<()>`                            | `async fn delete() -> Result<()>`                                           | writer                               | polled, it commits                                       |
| `FileCall::copy_from(from) -> Result<FileInfo>`               | `async fn copy_from(from) -> Result<FileInfo>`                              | writer                               | polled, it commits                                       |
| `FileCall::rename_from(from) -> Result<FileInfo>`             | `async fn rename_from(from) -> Result<FileInfo>`                            | writer                               | polled, it commits                                       |
| `List::prefix`, `after`, `limit`                              | the same                                                                    | plain                                | -                                                        |
| `List::page() -> Result<Page>`                                | `async fn page() -> Result<Page>`                                           | pool                                 | stops, its reader back                                   |
| `All::next() -> Option<Result<FileInfo>>`                     | `Stream::poll_next`, the same item                                          | pool, a page at a time               | the page under way stops                                 |
| `StoredFile::info() -> &FileInfo`                             | the same                                                                    | plain                                | -                                                        |
| `StoredFile::read_all() -> Result<Vec<u8>>`                   | `async fn read_all() -> Result<Vec<u8>>`                                    | inline for an inline body, else pool | stops between pieces of 256 KiB                          |
| `StoredFile::read_at(&mut [u8], offset) -> io::Result<usize>` | `async fn read_at(&mut [u8], offset) -> io::Result<usize>`                  | inline for an inline body, else pool | its one read ends, its bytes dropped                     |
| `Read::read` on `StoredFile`                                  | `Stream<Item = Result<Vec<u8>>>` on `StoredFile`                            | inline for an inline body, else pool | the piece under way ends, the file closes                |
| `Seek::seek` on `StoredFile`                                  | `seek(SeekFrom) -> io::Result<u64>`                                         | plain                                | -                                                        |
| `Write::write` on `Upload`                                    | `async fn write(&[u8]) -> Result<()>`                                       | inline to 16 KiB, then pool          | polled, its piece is written; the next call waits for it |
| `Upload::commit() -> Result<FileInfo>`                        | `async fn commit() -> Result<FileInfo>`                                     | pool past 16 KiB, then writer        | polled, it commits; unpolled, the upload aborts          |
| `Upload::abort()`, and dropping it                            | the same, not awaited                                                       | plain: one file removed              | -                                                        |
| `blobs::maintain(&Store) -> Result<Maintenance>`              | `aio::blobs::maintain(&Store) -> Result<Maintenance>`, awaited              | pool                                 | polled, it runs to its end                               |

### Across the four

The SDKs do not change. Over the pipe every blobs call already runs on a
worker (`wire/blobs.rs:26`), a read and an upload as streams; aio is what a
Rust program gets in place of those workers, and its `upload.write(chunk)`
and the file as a stream are the words Bun and Python already use.

# Search

`tinystore::aio::search` mirrors `tinystore::search`: the same handles,
builders and answers by name, each call that reads, writes or waits awaited.
A set and a delete are writes, queued at the writer of `search.db` and answered
by its commit; a search, a status and a list read on the store's read pool;
`get` is a point read, answered on the polling thread; `ready` is a waiter.
Opening an index stays a plain call, as opening every handle does, and a
search inside a transaction stays blocking, inside the transaction's closure.

The answers are the same types, not copies: `Found`, `Hit`, `Status`,
`Listed`, `Maintenance`, `Rebuild`, `Condition` and the filters `eq`,
`is_in`, `range`, `missing`, `or` and `and` are re-exported from
`tinystore::search`, so a program moves to async by adding `aio::` to its
imports.

## An index of documents

Blocking:

```rust
use tinystore::search::{self, eq};

let articles = store.index::<Article>("articles").field("title", 2.0).field("body", 1.0).filters(["author_id"]).open()?;

articles.set("a-17", &bread)?;
articles.set_many([("a-18", &rye), ("a-19", &spelt)])?;
let found = articles.search("хлеба").filter(eq("author_id", &42)).run()?;
let one: Option<Article> = articles.get("a-17")?;
let gone: bool = articles.delete("a-17")?;
articles.ready()?;
```

aio:

```rust
use tinystore::aio::search::{self, eq};

let articles = store.index::<Article>("articles").field("title", 2.0).field("body", 1.0).filters(["author_id"]).open()?;

articles.set("a-17", &bread).await?;
articles.set_many([("a-18", &rye), ("a-19", &spelt)]).await?;
let found = articles.search("хлеба").filter(eq("author_id", &42)).run().await?;
let one: Option<Article> = articles.get("a-17").await?;
let gone: bool = articles.delete("a-17").await?;
articles.ready().await?;
```

A document with its vector, and a search by a vector or by both, the same way:

```rust
let docs = store.index::<Doc>("docs").fields(["title", "text"]).vectors(1024).open()?;

docs.id("d-1").vector(&embed("Bread at home …")).set(&bread)?;                // blocking
let found = docs.search(question).vector(&embed(question)).run()?;

docs.id("d-1").vector(&embed("Bread at home …")).set(&bread).await?;          // aio
let found = docs.search(question).vector(&embed(question)).run().await?;
```

A search an HTTP handler awaits stops when its client goes away or its time
runs out, its reader back at once:

```rust
let found = tokio::time::timeout(Duration::from_secs(2), articles.search(&text).run()).await;
```

- A set, a `set_many` or a delete that was polled commits, whether or not
  anyone still waits; its answer is dropped. Its JSON and its words are made
  at its first poll, and the next search sees it once the future is ready.
- A search that is dropped stops: its token is cancelled, its statement
  interrupted, and its reader goes back. Its text, its limit and offset, its
  filters and its vector's numbers are checked at the first poll, so a
  search refused for them never reaches the pool.
- `ready` waits for a rebuild without a thread: dropping it stops the wait,
  never the rebuild, which goes on in the background. On a store opened
  without background work, `ready` runs the maintenance itself, as today, on
  the pool's thread, and a pass it began runs to its end.

## A table's index

Blocking:

```rust
let db = store.database("blog").migrations("migrations").open()?;
let articles = db.search_index::<Article>("articles_search").table("articles").key("slug").field("title", 2.0).field("body", 1.0).open()?;
articles.ready()?;

let found = articles.search("хлеба").run()?;
let seen = db.tx(|tx| -> tinystore::Result<usize> {
    tx.exec(sql!("update articles set title = ? where slug = ?", "Хлеб без дрожжей", "bread"))?;
    Ok(tx.with(&articles).search("дрожжей").run()?.hits.len()) // 1: the transaction's own write
})?;
db.drop_search_index("articles_search")?;
```

aio:

```rust
let db = store.database("blog").migrations("migrations").open()?;
let articles = db.search_index::<Article>("articles_search").table("articles").key("slug").field("title", 2.0).field("body", 1.0).open()?;
articles.ready().await?;

let found = articles.search("хлеба").run().await?;
let seen = db.tx({
    let articles = articles.clone();
    move |tx| -> tinystore::Result<usize> {
        tx.exec(sql!("update articles set title = ? where slug = ?", "Хлеб без дрожжей", "bread"))?;
        Ok(tx.with(&articles).search("дрожжей").run()?.hits.len()) // blocking, as every call in a transaction
    }
}).await?;
db.drop_search_index("articles_search").await?;
```

- A table's index has no set or delete: its rows are the table's, written by
  the database's own calls, and the index changes in their commit.
- A hit's row is read in the snapshot its search read, on the pool's thread,
  as today.
- `tx.with(&articles)` takes the async handle and gives the blocking
  `TxTableIndex`, whose `run` steps the transaction's writer on the
  transaction's own thread. Whether the closure is `'static`, as here, is the
  sql section's call.

## The store's calls

Blocking:

```rust
let indexes = tinystore::search::list(&store)?;
store.drop_index("products")?;
let done = tinystore::search::maintain(&store)?;
```

aio:

```rust
let indexes = tinystore::aio::search::list(&store).await?;
store.drop_index("products").await?;
let done = tinystore::aio::search::maintain(&store).await?;
```

- A drop of an index is a transaction that waits for the sets in flight, on
  the pool's thread; once polled it runs to its end, and the index's rows go
  in the background as today.
- `maintain` is the store's maintenance run now, for a store opened without
  background work: a commit a step, on the pool's thread, to its end.

## Every call

Where a call runs: **none**, a builder that reads and writes nothing; **plain**,
a blocking call kept blocking; **inline**, on the polling thread; **pool**, on
the store's read pool; **writer**, queued at the file's writer and answered by
its commit; **waiter**, a waker kept in the engine; **tx**, inside a
transaction's closure on its thread.

| Blocking                                                                                                                                    | aio                                                                                  | Runs   | A drop                                                   |
|---------------------------------------------------------------------------------------------------------------------------------------------|--------------------------------------------------------------------------------------|--------|----------------------------------------------------------|
| `Store::index::<T>(&self, name) -> IndexBuilder<'_, T>`                                                                                     | `aio::Store::index::<T>(&self, name) -> aio::search::IndexBuilder<'_, T>`            | none   | —                                                        |
| `IndexBuilder::{field, fields, filters, typo_tolerance, vectors, recall, vector_weight, rerank, rebuild}(self, …) -> Self`                  | the same                                                                             | none   | —                                                        |
| `IndexBuilder::open(self) -> Result<Index<T>>`                                                                                              | `open(self) -> Result<aio::search::Index<T>>`                                        | plain  | —                                                        |
| `IndexBuilder::reindex(self) -> Result<Index<T>>`                                                                                           | `reindex(self) -> Result<aio::search::Index<T>>`                                     | plain  | —                                                        |
| `Index::name(&self) -> &str`                                                                                                                | the same                                                                             | none   | —                                                        |
| `Index::get(&self, id: impl Key) -> Result<Option<T>>`                                                                                      | `async fn get(&self, id: impl Key) -> Result<Option<T>>`                             | inline | answered at its first poll: nothing to stop              |
| `Index::set(&self, id: impl Key, value: &T) -> Result<()>`                                                                                  | `async fn set(&self, id: impl Key, value: &T) -> Result<()>`                         | writer | polled, it commits; its answer is dropped                |
| `Index::id(&self, id: impl Key) -> DocumentCall<'_, T>`                                                                                     | `id(&self, id: impl Key) -> aio::search::DocumentCall<'_, T>`                        | none   | —                                                        |
| `DocumentCall::vector(self, &[f32]) -> Self`, `without_vector(self) -> Self`                                                                | the same                                                                             | none   | —                                                        |
| `DocumentCall::set(self, value: &T) -> Result<()>`                                                                                          | `async fn set(self, value: &T) -> Result<()>`                                        | writer | polled, it commits; its answer is dropped                |
| `Index::set_many(&self, impl IntoIterator<Item = impl Document<'v, T>>) -> Result<()>`                                                      | `async fn set_many(&self, …) -> Result<()>`                                          | writer | polled, all of it commits or none; its answer is dropped |
| `Index::delete(&self, id: impl Key) -> Result<bool>`                                                                                        | `async fn delete(&self, id: impl Key) -> Result<bool>`                               | writer | polled, it commits; its answer is dropped                |
| `Index::search(&self, text: &str) -> SearchCall<'_, T>`                                                                                     | `search(&self, text: &str) -> aio::search::SearchCall<'_, T>`                        | none   | —                                                        |
| `Index::search_vector(&self, &[f32]) -> SearchCall<'_, T>`                                                                                  | `search_vector(&self, &[f32]) -> aio::search::SearchCall<'_, T>`                     | none   | —                                                        |
| `SearchCall::{vector, vector_weight, rerank, filter, limit, offset}(self, …) -> Self`                                                       | the same                                                                             | none   | —                                                        |
| `SearchCall::run(self) -> Result<Found<T>>`                                                                                                 | `async fn run(self) -> Result<Found<T>>`                                             | pool   | stops: its statement interrupted, its reader back        |
| `Index::status(&self) -> Result<Status>`                                                                                                    | `async fn status(&self) -> Result<Status>`                                           | pool   | stops                                                    |
| `Index::ready(&self) -> Result<()>`                                                                                                         | `async fn ready(&self) -> Result<()>`                                                | waiter | stops the wait; the rebuild goes on                      |
| `Store::drop_index(&self, name) -> Result<bool>`                                                                                            | `async fn drop_index(&self, name) -> Result<bool>`                                   | pool   | polled, it runs to its end                               |
| `search::list(&Store) -> Result<Vec<Listed>>`                                                                                               | `aio::search::list(&aio::Store) -> Result<Vec<Listed>>`, async                       | pool   | stops                                                    |
| `search::maintain(&Store) -> Result<Maintenance>`                                                                                           | `aio::search::maintain(&aio::Store) -> Result<Maintenance>`, async                   | pool   | polled, it runs to its end                               |
| `Database::search_index::<T>(&self, name) -> TableIndexBuilder<T>`                                                                          | `aio::Database::search_index::<T>(&self, name) -> aio::search::TableIndexBuilder<T>` | none   | —                                                        |
| `TableIndexBuilder::{table, key, field, fields, filters, typo_tolerance, vectors, recall, vector_weight, rerank, rebuild}(self, …) -> Self` | the same                                                                             | none   | —                                                        |
| `TableIndexBuilder::open(self) -> Result<TableIndex<T>>`                                                                                    | `open(self) -> Result<aio::search::TableIndex<T>>`                                   | plain  | —                                                        |
| `TableIndexBuilder::reindex(self) -> Result<TableIndex<T>>`                                                                                 | `reindex(self) -> Result<aio::search::TableIndex<T>>`                                | plain  | —                                                        |
| `TableIndex::name(&self) -> &str`                                                                                                           | the same                                                                             | none   | —                                                        |
| `TableIndex::search(&self, &str)`, `search_vector(&self, &[f32]) -> SearchCall<'_, T>`                                                      | the same, `aio::search::SearchCall<'_, T>`, whose `run` is async                     | pool   | stops                                                    |
| `TableIndex::status(&self) -> Result<Status>`                                                                                               | `async fn status(&self) -> Result<Status>`                                           | pool   | stops                                                    |
| `TableIndex::ready(&self) -> Result<()>`                                                                                                    | `async fn ready(&self) -> Result<()>`                                                | waiter | stops the wait; the table's rows are read on             |
| `Tx::with(&TableIndex<T>) -> TxTableIndex<'_, T>`                                                                                           | `Tx::with(&aio::search::TableIndex<T>) -> TxTableIndex<'_, T>`                       | tx     | as its transaction                                       |
| `TxTableIndex::search(&self, &str)`, `search_vector(&self, &[f32]) -> SearchCall<'a, T>`, then `run`                                        | the same, blocking                                                                   | tx     | as its transaction                                       |
| `Database::drop_search_index(&self, name) -> Result<bool>`                                                                                  | `async fn drop_search_index(&self, name) -> Result<bool>`                            | pool   | polled, it runs to its end                               |
| `search::{eq, is_in, range, missing, or, and}`                                                                                              | the same functions, re-exported                                                      | none   | —                                                        |

## How each is built

| Call                                   | From what the core has                                                                                                                               | What it lacks                                                                                                                                       |
|----------------------------------------|------------------------------------------------------------------------------------------------------------------------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------------------------|
| `set`, `set_many`, `DocumentCall::set` | `File::submit` (`sqlite/file.rs:200`), which kv's `put_raw_then` (`kv/bucket.rs:445`) and sql's `exec_then` (`sql/database.rs:214`) already stand on | `Search::set` (`search/engine.rs:340`) calls `File::write`, holding the index's rows still across the commit                                        |
| `delete`                               | `File::submit`                                                                                                                                       | `Search::delete` (`search/engine.rs:360`) calls `File::write` under the same hold                                                                   |
| a write on a copy                      | `replication::pass_on` (`replication/forward.rs:68`)                                                                                                 | it waits for the home's answer; kv's `pass_on_then` (`kv/bucket.rs:880`) and sql's `exec_then` (`sql/database.rs:216`) spawn a thread a call for it |
| `get`                                  | `Search::get` (`search/engine.rs:376`), one point read                                                                                               | nothing                                                                                                                                             |
| `run` of an index of documents         | `Search::search` (`search/engine.rs:386`) under a `CancellationToken` on the pool's thread                                                           | the read pool; a check of the token between blocks (`search/read.rs:498`)                                                                           |
| `run` of a table's index               | `Search::search_then` (`search/engine.rs:392`), rows read in the snapshot (`search/table_index.rs:348`)                                              | the read pool; a row made a `T` on the pool's thread needs `T: Send`                                                                                |
| `status`                               | `Search::status` (`search/rebuild.rs:350`)                                                                                                           | the read pool                                                                                                                                       |
| `ready`                                | `OpenIndex::settle` (`search/open.rs:159`), called at a switch, a failure, a drop and a first read                                                   | a waker list: `ready` (`search/rebuild.rs:364`) polls a `Condvar` every 100 ms (`search/open.rs:165`)                                               |
| `ready` on a copy                      | nothing settles it: maintenance skips a copy (`search/engine.rs:164`), and only today's 100 ms poll reads its status again                           | a wake when the copy applies pages of the index's file, or a look on the store's timer                                                              |
| `drop_index`, `drop_search_index`      | `Search::drop_index` (`search/rebuild.rs:380`), a transaction                                                                                        | the read pool                                                                                                                                       |
| `list`, `maintain`                     | `Search::list` (`search/rebuild.rs:426`), `search::maintain` (`search/mod.rs:116`)                                                                   | the read pool                                                                                                                                       |
| `tx.with(&index)`                      | `TxHandle for TableIndex` (`search/table_index.rs:300`)                                                                                              | the same impl for `aio::search::TableIndex`, through the sealed trait (`transaction.rs:366`)                                                        |

## Records

Records' handles under `tinystore::aio::records` keep the blocking names:
`Events`, `EventCall`, `AllEvents`, `List`, `All`, `Tail` and `Lines`. Its
values stay the blocking module's, re-exported unchanged: `Event`,
`NewEvent`, `Page`, `Aggregate`, `Row`, `Top`, `Stats`, `Number`,
`StreamInfo`, `PollBatch`, `TailBatch`, `Damage`, `Part`, `Level`,
`TraceId`, `SpanId`, `Fields`, `Maintenance`, `PAGE_EVENTS`.

What changes:

- An append is awaited and waits for its file's commit, as it does today.
- Every read goes to the store's read pool. Records has no point read: a
  page, a count, a poll, `streams` and `damaged` each read rows and decode
  blocks.
- `all` and `tail` are `Stream`s.
- Opening a stream, the logger, and `Lines::write` stay plain calls.

Each `async fn` below returns a future that is `Send + 'static`: when the
call is made it clones its handle and serializes its fields, and it reads or
writes nothing until it is first polled (see questions).

### Events

```rust
// blocking
use tinystore::Store;

let store = Store::open("data", Default::default())?;
let audit = store.events("audit").keep(Duration::from_hours(365 * 24)).open()?;
audit.append("role.changed", &RoleChanged { user: 42, role: "admin" })?;
audit.event("role.changed").at(changed_at).context(&actor).append(&change)?;
clicks.append_all(batch)?; // all or none
```

```rust
// aio
use tinystore::aio::Store;

let store = Store::open("data", Default::default())?;
let audit = store.events("audit").keep(Duration::from_hours(365 * 24)).open()?;
audit.append("role.changed", &RoleChanged { user: 42, role: "admin" }).await?;
audit.event("role.changed").at(changed_at).context(&actor).append(&change).await?;
clicks.append_all(batch).await?;
```

| Blocking                                                                              | aio                                                                                    | Runs                                                              | Dropped                                                          |
|---------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------|-------------------------------------------------------------------|------------------------------------------------------------------|
| `Store::events(&self, stream: &str) -> EventsBuilder<'_>`                             | `aio::Store::events(&self, stream: &str) -> EventsBuilder<'_>`                         | plain call                                                        | nothing to drop                                                  |
| `EventsBuilder::keep(self, keep: Duration) -> Self`                                   | the same                                                                               | plain call                                                        | nothing to drop                                                  |
| `EventsBuilder::open(self) -> Result<Events>`                                         | `EventsBuilder::open(self) -> Result<Events>`, stays plain                             | inline, blocking: may migrate records.db and write a stream's row | nothing to drop                                                  |
| `Events::append(&self, name: &str, fields: &impl Serialize) -> Result<()>`            | `async fn append(&self, name: &str, fields: &impl Serialize) -> Result<()>`            | checked and encoded inline, then the writer's completion          | unpolled: nothing; polled: the event commits, its answer is lost |
| `Events::event(&self, name: &str) -> EventCall<'_>`                                   | the same, `aio::records::EventCall<'_>`                                                | plain call                                                        | nothing to drop                                                  |
| `EventCall::at`, `level`, `message`, `context`, `trace`                               | the same                                                                               | plain call                                                        | nothing to drop                                                  |
| `EventCall::append(self, fields: &impl Serialize) -> Result<()>`                      | `async fn append(self, fields: &impl Serialize) -> Result<()>`                         | as `Events::append`                                               | as `Events::append`                                              |
| `Events::append_all(&self, events: impl IntoIterator<Item = NewEvent>) -> Result<()>` | `async fn append_all(&self, events: impl IntoIterator<Item = NewEvent>) -> Result<()>` | as `Events::append`: one commit, all or none                      | polled: all of them commit or none, its answer is lost           |
| `Events::list(&self) -> List`                                                         | `fn list(&self) -> aio::records::List`                                                 | plain call                                                        | nothing to drop                                                  |
| `Events::lines(&self) -> Result<Lines>`                                               | `fn lines(&self) -> Result<aio::records::Lines>`                                       | plain call: opens a buffer                                        | see Lines                                                        |

An append is checked, cut into rows and compressed on the polling thread,
as it is on the caller's thread today, at most 4 MiB an append. It is then
queued at records.db's writer. What follows the commit runs in the
completion, on the thread that commits: the events go to the tails open, the
stream's newest time moves on (what tells the next event whether it is
late), and the memory the append held is given back. So an append whose
future was dropped after its first poll still reaches every tail.

### List

```rust
// blocking
let page = store.all_events()?.list().since(Duration::from_hours(1)).min_level(Level::WARN).page()?;
for event in store.all_events()?.list().since(Duration::from_hours(24)).search("connection reset").all() {
    show(event?);
}
let errors = api.list().since(Duration::from_hours(1)).min_level(Level::ERROR).count()?;
let routes = api.list().since(Duration::from_hours(1)).top("route")?;
let hourly = api.list().since(DAY).aggregate(&Aggregate::new().every(Duration::from_hours(1)).by(["level"]))?;
let keys = api.list().since(Duration::from_hours(1)).field_names()?;
```

```rust
// aio
use futures::StreamExt; // or tokio_stream::StreamExt: `next` on a Stream

let page = store.all_events()?.list().since(Duration::from_hours(1)).min_level(Level::WARN).page().await?;
let mut found = store.all_events()?.list().since(Duration::from_hours(24)).search("connection reset").all();
while let Some(event) = found.next().await {
    show(event?);
}
let errors = api.list().since(Duration::from_hours(1)).min_level(Level::ERROR).count().await?;
let routes = api.list().since(Duration::from_hours(1)).top("route").await?;
let hourly = api.list().since(DAY).aggregate(&Aggregate::new().every(Duration::from_hours(1)).by(["level"])).await?;
let keys = api.list().since(Duration::from_hours(1)).field_names().await?;

// a request whose client left stops its count: the timeout drops the future
let errors = tokio::time::timeout(Duration::from_secs(2), api.list().since(DAY).count()).await;
```

| Blocking                                                               | aio                                                                       | Runs                                             | Dropped                                                    |
|------------------------------------------------------------------------|---------------------------------------------------------------------------|--------------------------------------------------|------------------------------------------------------------|
| every condition, `since` to `after`                                    | the same, on `aio::records::List`                                         | plain call                                       | nothing to drop                                            |
| `List::page(&self) -> Result<Page>`                                    | `async fn page(&self) -> Result<Page>`                                    | pool                                             | the read stops: its statement interrupted, its reader back |
| `List::all(self) -> All`, an `Iterator<Item = Result<Event>>`          | `fn all(self) -> aio::records::All`, a `Stream<Item = Result<Event>>`     | pool: one job a page's worth, one job at a time  | the job under way stops, as a dropped page                 |
| `List::count(&self) -> Result<u64>`                                    | `async fn count(&self) -> Result<u64>`                                    | pool: the walk of every page on one pool thread  | the walk stops at its next read (see core: reading ahead)  |
| `List::top(&self, key: &str) -> Result<Vec<Top>>`                      | `async fn top(&self, key: &str) -> Result<Vec<Top>>`                      | pool, as `count`                                 | as `count`                                                 |
| `List::aggregate(&self, aggregate: &Aggregate) -> Result<Vec<Row>>`    | `async fn aggregate(&self, aggregate: &Aggregate) -> Result<Vec<Row>>`    | pool, as `count`                                 | as `count`                                                 |
| `List::field_names(&self) -> Result<Vec<String>>`                      | `async fn field_names(&self) -> Result<Vec<String>>`                      | pool                                             | the read stops                                             |
| `List::field_names_prefix(&self, prefix: &str) -> Result<Vec<String>>` | `async fn field_names_prefix(&self, prefix: &str) -> Result<Vec<String>>` | pool                                             | the read stops                                             |
| `List::tail(&self) -> Result<Tail>`                                    | `fn tail(&self) -> Result<aio::records::Tail>`                            | plain call: checks the query, registers the tail | see Tail                                                   |

`count`, `top` and `aggregate` walk every page of their read, as they do
today, on one pool thread; while pages come back with few events they read
several at once on threads of their own (`ahead.rs`), as the blocking calls
do. `all` takes one page's worth when its consumer has used the last one,
never sooner, as the iterator does.

### Tail

```rust
// blocking
let mut tail = store.all_events()?.list().streams(["api"]).min_level(Level::WARN).tail()?;
while let Some(batch) = tail.next_within(Duration::from_secs(30))? {
    if batch.missed > 0 {
        send_skipped(batch.missed);
    }
    batch.events.iter().for_each(send);
}
```

```rust
// aio
let mut tail = store.all_events()?.list().streams(["api"]).min_level(Level::WARN).tail()?;
while let Ok(Some(batch)) = tokio::time::timeout(Duration::from_secs(30), tail.next()).await {
    let batch = batch?;
    if batch.missed > 0 {
        socket.send(skipped(batch.missed)).await?;
    }
    for event in &batch.events {
        socket.send(json(event)).await?;
    }
}
```

| Blocking                                                                    | aio                                                        | Runs                     | Dropped                            |
|-----------------------------------------------------------------------------|------------------------------------------------------------|--------------------------|------------------------------------|
| `Tail`, an `Iterator<Item = Result<TailBatch>>`                             | `aio::records::Tail`, a `Stream<Item = Result<TailBatch>>` | waiter; the batch inline | the tail closes and its waker goes |
| `Tail::next_within(&mut self, wait: Duration) -> Result<Option<TailBatch>>` | none: `timeout(wait, tail.next())`                         | as above                 | the wait ends; the tail stays open |

Both end when the store closes. A tail waits on no thread: each append
that brings events wakes it, from the thread that committed them, and the
batch is taken from the store's hold under its lock, memory only, at most
the last megabyte of events, each matched against the tail's conditions.
The pipe takes the same batch with `next_within(Duration::ZERO)` on its
workers; taking it inline here is a question below.

### AllEvents

```rust
// blocking
let events = store.all_events()?;
let streams = events.streams()?;
let mut cursor: Option<String> = shipping.get("cursor")?;
loop {
    let batch = events.poll(cursor.as_deref())?;
    if batch.events.is_empty() {
        break;
    }
    warehouse.insert(&batch.events)?;
    shipping.set("cursor", &batch.cursor)?;
    cursor = Some(batch.cursor);
}
for damage in events.damaged()? {
    events.drop(&damage)?;
}
```

```rust
// aio
let events = store.all_events()?;
let streams = events.streams().await?;
let mut cursor: Option<String> = shipping.get("cursor").await?;
loop {
    let batch = events.poll(cursor.as_deref()).await?;
    if batch.events.is_empty() {
        break;
    }
    warehouse.insert(&batch.events).await?;
    shipping.set("cursor", &batch.cursor).await?;
    cursor = Some(batch.cursor);
}
for damage in events.damaged().await? {
    events.drop(&damage).await?;
}
```

| Blocking                                                                                | aio                                                                                   | Runs                                                                            | Dropped                                                  |
|-----------------------------------------------------------------------------------------|---------------------------------------------------------------------------------------|---------------------------------------------------------------------------------|----------------------------------------------------------|
| `Store::all_events(&self) -> Result<AllEvents>`                                         | `aio::Store::all_events(&self) -> Result<aio::records::AllEvents>`, stays plain       | inline, blocking: the first opens and may migrate records.db                    | nothing to drop                                          |
| `AllEvents::list(&self) -> List`                                                        | `fn list(&self) -> aio::records::List`                                                | plain call                                                                      | nothing to drop                                          |
| `AllEvents::streams(&self) -> Result<Vec<StreamInfo>>`                                  | `async fn streams(&self) -> Result<Vec<StreamInfo>>`                                  | pool: a read a stream                                                           | the read under way stops                                 |
| `AllEvents::poll(&self, cursor: Option<&str>) -> Result<PollBatch>`                     | `async fn poll(&self, cursor: Option<&str>) -> Result<PollBatch>`                     | pool                                                                            | the read stops; the cursor the program kept is unchanged |
| `AllEvents::poll_limit(&self, cursor: Option<&str>, limit: usize) -> Result<PollBatch>` | `async fn poll_limit(&self, cursor: Option<&str>, limit: usize) -> Result<PollBatch>` | pool                                                                            | as `poll`                                                |
| `AllEvents::damaged(&self) -> Result<Vec<Damage>>`                                      | `async fn damaged(&self) -> Result<Vec<Damage>>`                                      | pool                                                                            | the read stops                                           |
| `AllEvents::drop(&self, damage: &Damage) -> Result<()>`                                 | `async fn drop(&self, damage: &Damage) -> Result<()>`                                 | pool: under maintenance's lock it reads the part again, then writes its removal | polled: runs to its end, as a write; its answer is lost  |

`poll` stays a call that returns at once with an empty batch when nothing
past the cursor is packed, as in every SDK; a `Stream` that waits for the
next packing is a question below.

### Lines

```rust
// blocking
let mut out = store.events("worker").open()?.lines()?;
std::io::copy(child.stdout.as_mut().unwrap(), &mut out)?; // dropped, it hands over what it holds
```

```rust
// aio, with tokio's child process
use tokio::io::AsyncReadExt;

let mut out = store.events("worker").open()?.lines()?;
let mut stdout = child.stdout.take().unwrap();
let mut piece = vec![0; 64 << 10];
loop {
    let read = stdout.read(&mut piece).await?;
    if read == 0 {
        break;
    }
    out.write(&piece[..read])?; // never waits
}
out.flush().await?; // the lines ended so far are written
```

| Blocking                                                                    | aio                                               | Runs                                                | Dropped                             |
|-----------------------------------------------------------------------------|---------------------------------------------------|-----------------------------------------------------|-------------------------------------|
| `<Lines as io::Write>::write(&mut self, bytes: &[u8]) -> io::Result<usize>` | `fn write(&mut self, bytes: &[u8]) -> Result<()>` | plain call: into the buffer, never waits            | nothing to drop                     |
| `<Lines as io::Write>::flush(&mut self) -> io::Result<()>`                  | `async fn flush(&mut self) -> Result<()>`         | pool: writes what the buffer holds and waits for it | polled: runs to its end, as a write |
| `Lines::dropped(&self) -> u64`                                              | the same                                          | plain call                                          | nothing to drop                     |
| `Drop for Lines`: hands over what it holds, a last line too                 | the same                                          | plain: the store's flush writes it within a second  | the lines are kept, as today        |

`aio::records::Lines` does not implement `std::io::Write`: its `flush`
would block the executor's thread. Whether it implements an async writer's
trait is a question below.

### The logger and maintenance

```rust
// blocking and aio alike: a line goes to a buffer and is never awaited
tracing_subscriber::registry().with(store.logger("api").layer()?).init();
tracing::info!(user = 42, "signed in");
```

```rust
// a store opened without background work, in a test
tinystore::records::maintain(&store)?;              // blocking
tinystore::aio::records::maintain(&store).await?;   // aio
```

| Blocking                                                                  | aio                                                                          | Runs                                    | Dropped                             |
|---------------------------------------------------------------------------|------------------------------------------------------------------------------|-----------------------------------------|-------------------------------------|
| `Store::logger(&self, stream: &str) -> LoggerBuilder<'_>` and its options | `aio::Store::logger`, the same `LoggerBuilder`                               | plain call                              | nothing to drop                     |
| `LoggerBuilder::layer(self) -> Result<Layer>`                             | the same `Layer`                                                             | inline, blocking: opens the stream      | nothing to drop                     |
| `Layer::flush(&self)`                                                     | the same, blocking                                                           | the caller's thread, at a program's end | not a future                        |
| `records::maintain(store: &Store) -> Result<Maintenance>`                 | `async fn aio::records::maintain(store: &aio::Store) -> Result<Maintenance>` | pool                                    | polled: runs to its end, as a write |

### How the core answers each

| Call                                                                             | The completion it has                                          | What is missing                                                                                  |
|----------------------------------------------------------------------------------|----------------------------------------------------------------|--------------------------------------------------------------------------------------------------|
| `append`, `event().append`, `append_all`                                         | `File::submit` (sqlite/file.rs:200)                            | records' own `append_then`: `write_checked` (records/events.rs:222) waits in `File::write` (237) |
| an append under a memory budget                                                  | none                                                           | `Memory::reserve` (memory.rs:74) parks the thread on a condvar for up to ten seconds             |
| `page`, `field_names`, `poll`, `streams`, `damaged`, `drop`, `flush`, `maintain` | the blocking call, run under a `CancellationToken` on the pool | the store's read pool, which only the wire has today (wire/workers.rs:26)                        |
| `count`, `top`, `aggregate`, `all` past their first page                         | the same                                                       | the threads that read ahead do not carry the caller's token (records/ahead.rs:143)               |
| `tail`                                                                           | the hold's wakers (records/tail.rs:46, 80-83)                  | `Tail::wake_with` exists only with the `wire` feature (records/tail.rs:140)                      |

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
