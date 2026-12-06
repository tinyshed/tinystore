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
