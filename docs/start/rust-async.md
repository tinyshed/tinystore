# Rust with async

The `async` feature adds `tinystore::aio` so Rust programs can await TinyStore on tokio, async-std, smol, or any executor. This page is for Rust only. Bun, Node, and Python are already async, and Go calls block cheap goroutines.

```toml
[dependencies]
tinystore = { version = "0.16", features = ["async"] }
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

```rust
use tinystore::Options;
use tinystore::aio::Store;

#[tokio::main]
async fn main() -> tinystore::Result<()> {
    let store = Store::open("data", Options::default())?; // a plain call, made once at start
    let stock = store.bucket::<i64>("stock").open()?; // so is opening a handle

    stock.set("sku-1", &10).await?;
    assert_eq!(stock.get("sku-1").await?, Some(10));

    let taking = stock.clone(); // the closure owns its handle
    let left = store
        .tx(move |tx| -> tinystore::Result<i64> {
            let left = tx.with(&taking).get("sku-1")?.unwrap_or(10);
            tx.with(&taking).set("sku-1", &(left - 1))?;
            Ok(left - 1)
        })
        .await?; // 9: the transaction ran on the store's own threads
    println!("{left} left");

    store.close().await // closes on a thread of its own
}
```

`Store::open` and opening handles stay plain blocking calls made once at startup. Every read, write, transaction, and `close` returns a future. Most futures are `Send + 'static`, except borrowed calls like `run.step`, upload `write`, and `read_at`.

## Know where work runs and what drop does

No call commits, syncs the disk, or waits on your executor's thread. TinyStore runs blocking work on a pool of up to 16 threads, plus one thread per running worker. If all 16 threads are busy, a commit gets a new thread so it can free memory.

| Call                                          | Where it runs                                          | If dropped after first poll       |
|-----------------------------------------------|--------------------------------------------------------|-----------------------------------|
| writes (`set`, `add`, `exec`)                 | queued in first poll, committed on store threads       | still commits                     |
| point reads (`get`, `head`)                   | first poll if a reader is idle, else store threads     | stops or already answered         |
| pages and queries (`list`, `all`, search)     | store threads                                          | stops and releases reader         |
| waits (`once` waiting, tail batch)            | engine waiter, no thread                               | stops waiting                     |
| `index.ready()`                               | waiter plus status check on store threads every 100 ms | stops waiting, rebuild continues  |
| holds (`lock.hold`, `semaphore.hold`)         | non-blocking queue, then function in future            | leaves queue or releases key      |
| streams (`each`, `watch`, `all`)              | event wakeups or page reads on store threads           | stops                             |
| workers (`queue.work`)                        | handlers in future, claims on own thread               | stops at once, running jobs retry |
| transactions (`store.tx`, `db.tx`)            | blocking closure on store threads                      | runs to its end                   |
| metrics ingest and backup                     | blocking on store threads                              | runs to its end                   |
| plain calls (`config.get`, `channel.publish`) | memory, not awaited                                    | —                                 |
| `store.close()`                               | new thread started by the call                         | still closes                      |

- A future does nothing until polled.
- Dropping a polled read stops its SQLite query and frees its reader. `tokio::time::timeout` stops reads the same way.
- Dropping a polled write or transaction does not cancel it. It finishes in the background, and only its return value is lost. A rate limit's `allow` that still waits for its turn is different: it leaves the line and uses nothing.
- On a copy node, writes and `once` claims wait for the home on a dedicated thread. They never hold the store's pool.
- A `CancellationToken` cancels reads inside `token.run(...)` with `ErrorKind::Cancelled`.

## Write blocking transactions

```rust
let taking = stock.clone();
let placed = store
    .tx(move |tx| -> tinystore::Result<bool> {
        let left = tx.with(&taking).get("sku-1")?.unwrap_or(0);
        if left < 1 {
            return Ok(false); // sold out: nothing is written
        }
        tx.with(&taking).set("sku-1", &(left - 1))?;
        Ok(true)
    })
    .await?;
```

Transactions hold the file's writer, so their closure is blocking and runs on a store thread. If the closure returns an error or panics, the transaction rolls back. Do not await other tasks or call `block_on` on an awaited TinyStore call inside the closure. Calling `block_on` there fails with `ErrorKind::Invalid`.

## Read streams

```rust
use futures::StreamExt; // next() on a Stream

let events = store.channel::<String>("chat-events").open()?;
let mut each = events.under("chat-7").each()?; // listens from here
while let Some(message) = each.next().await {
    println!("{}", message?.value);
}
```

Channels, config watches, queue watches, record tails, file downloads, and `all` walks return a `futures_core::Stream`. Each item is a `Result`. To handle channel messages in the background, spawn a task that loops over `each`.

## Mix blocking and async

```rust
let store = Store::open("data", Options::default())?;
let tool = store.blocking(); // the same store, for blocking calls
let again = Store::from(tool.clone()); // the same store, its calls awaited
```

Both methods return cheap handles to the same store, never a second store.

## Close without blocking the executor

Always call `store.close().await`. It runs on its own thread and waits for background work and running handlers. If you drop the last handle instead, the store closes on the dropping thread, which may block your executor.

Calls made after close, or waiting for store threads when close starts, fail with `ErrorKind::Closed`.

## Engines in async Rust

| Engine   | Guide                                   | Awaited calls                               |
|----------|-----------------------------------------|---------------------------------------------|
| KV       | [KV](../kv/README.md)                   | keys, counters, rate limits, quotas, `once` |
| Config   | [Config](../config/README.md)           | config changes, watch stream                |
| Locks    | [Locks](../locks/README.md)             | lock and semaphore holds                    |
| Channels | [Channels](../channels/README.md)       | message stream                              |
| Jobs     | [Jobs](../jobs/README.md)               | adds, claims, steps, schedules, worker      |
| SQL      | [SQL](../sql/README.md)                 | queries, writes, transactions, `each`       |
| Blobs    | [Blobs](../blobs/README.md)             | files, uploads, byte stream                 |
| Search   | [Search](../search/README.md)           | sets, searches, `ready`, table index        |
| Records  | [Records](../records/README.md)         | appends, reads, counts, tail stream         |
| Metrics  | [Metrics](../metrics/README.md)         | ingest, queries, pages, descriptions        |
| Backup   | [Backup](../operate/backup-and-keys.md) | backup write                                |
| MCP      | [MCP](../operate/mcp.md)                | MCP server and tool handlers                |

## Limits and defaults

| Setting                       | Value                      |
|-------------------------------|----------------------------|
| Store worker pool             | up to 16 threads           |
| Idle thread exit              | 1 minute                   |
| Extra threads per worker      | 1 thread for claims        |
| Extra thread for busy commits | 1 thread when pool is full |

## See also

- [Connect](connect.md): opening, durability, and closing rules.
- [Once](../kv/once.md): passing `spawn` for `fresh` builds in async Rust.
- [API reference](../reference/rust/store.md): `aio::Store` and its calls.
