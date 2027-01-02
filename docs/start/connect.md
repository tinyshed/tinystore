# Connect

A TinyStore store is one directory with a file per engine, owned by one process. Most apps leave the default sidecar on so several processes can share the directory safely.

A sidecar is a small `tinystore` process that runs beside your app and holds the directory. All calls after `open` are the same in every mode.

```ts
import { connect, open } from '@tinyshed/tinystore'

const shared = await open('./data')                       // the directory's sidecar, shared with other processes
const alone = await open('./data', { private: true })     // a server for this process alone: tests and scripts
const inside = await open('./data', { embedded: true })   // the core inside this process: no sidecar
const remote = await connect('tls://db.internal:7443', { token })
```

```python
shared = await tinystore.open("data")                   # the directory's sidecar, shared with other processes
alone = await tinystore.open("data", private=True)      # a server for this process alone: tests and scripts
inside = await tinystore.open("data", embedded=True)    # the core inside this process: no sidecar
remote = await tinystore.connect("tls://db.internal:7443", token=token)
```

```go
shared, err := tinystore.Open(ctx, "data")                      // the directory's sidecar, shared with other processes
alone, err := tinystore.Open(ctx, "data", tinystore.Private())   // a server for this process alone: tests and scripts
inside, err := tinystore.Open(ctx, "data", tinystore.Embedded()) // the core inside this process: no sidecar
remote, err := tinystore.Connect(ctx, "tls://db.internal:7443", token)
```

```rust
// A Rust program always runs the core in its own process.
let store = Store::open("data", Options::default())?;
```

Pick one mode for each process.

| Mode             | Where the core runs                                                  | Use it for                                |
|------------------|----------------------------------------------------------------------|-------------------------------------------|
| sidecar, default | a `tinystore` process beside your app, via Unix socket or named pipe | web apps and workers in several processes |
| `private`        | a child process on stdin and stdout                                  | tests, scripts, and test clocks           |
| `embedded`       | inside your process via C library, Node addon, or Python module      | one process that wants the fastest calls  |
| `connect`        | a `tinystore serve` on another machine over TLS                      | programs on several machines with a token |
| Rust             | inside your process as direct Rust calls                             | Rust programs                             |

## Which mode should you pick?

Most web apps use the default sidecar. Several processes can open the same directory, and they all talk to one owner instead of fighting over SQLite locks.

- **Stay on the default sidecar** when a web server and workers run in separate processes on one machine. The first process starts the sidecar, and the others join it through `server/SERVE`.
- **Pick `embedded`** when only one process ever opens the directory and you want the fastest calls. There is no child process and no socket.
- **Pick `private`** for tests and scripts that must not touch a running sidecar. It lives and dies with your process and supports a test clock.
- **Pick `connect`** when programs on several machines need the same store over TLS with a token.

In Rust, the core always compiles into your program, so there is no sidecar. Only one process may hold a directory at a time.

## Know what is in the directory

```tree
data/
├── LOCK              held by the one process that owns the store
├── LOCK.pid          that process's id, which an open it refuses names
├── server/
│   └── SERVE         the sidecar's address, so other programs find it
├── kv.db             buckets, counters, limits, `once`, live settings
├── jobs.db           queues and schedules
├── sql/
│   └── chat.db       a database the application named, one file each
├── blobs/            uploaded files
├── search.db         search indexes
├── records.db        logs and events
├── metrics.db        metrics
├── encryption.key    the key of encrypted buckets, unless you keep it elsewhere
└── log/              a node's log of each file's commits, when the store is a node
```

Each `.db` file appears when its engine first opens. Channels and locks stay in memory and have no file. Any SQLite tool can read a `.db` file, but never edit it by hand.

## Choose durability per file

Every file has its own writer. A burst of logs in `records.db` never makes a sign-in in `kv.db` wait for its turn. Durability sets how far a write goes before the call returns.

| Durability | Write returns after              | Survives             | Default for                  | SQLite `synchronous` |
|------------|----------------------------------|----------------------|------------------------------|----------------------|
| `full`     | the disk has synced it           | crash and power loss | kv, jobs, sql, blobs, search | `FULL`               |
| `os`       | the OS has it, without disk sync | crash of the program | records, metrics             | `NORMAL`             |

With `os`, a power loss can take the last writes. You can override durability when opening a store or a single SQL database. For a whole store, `os` covers KV and jobs too. The defaults protect what your app decides and keep logs and metrics fast.

## Commit two engines together

An atomic write saves all of its changes or none of them. A write is atomic inside one file, never across two files. If a request writes to `sql/chat.db` and `jobs.db`, a crash between them leaves only one write.

| What                                                                    | Commits together                       |
|-------------------------------------------------------------------------|----------------------------------------|
| buckets of `kv.db`                                                      | yes, in `store.tx`                     |
| queues of `jobs.db`                                                     | yes, in `store.tx`                     |
| a database's rows and buckets, queues, files, or indexes opened from it | yes, in `db.tx`                        |
| a database's rows and events from `db.events`                           | yes, in `db.tx` (delivered at commit)  |
| a bucket of `kv.db` and a queue of `jobs.db`                            | no: `store.tx` refuses the second file |
| a blob, its KV metadata, and its search document                        | no: three separate files               |

To commit a row and a job together, open the queue from the database:

```ts
const db = await store.database('chat', { migrations: './migrations' })
const replies = db.queue<Reply>('replies') // kept in sql/chat.db, not in jobs.db
```

```python
db = await store.database("chat", migrations="migrations")
replies = db.queue("replies", Reply)  # kept in sql/chat.db, not in jobs.db
```

```go
db, err := sqldb.Open(ctx, store, "chat", sqldb.Migrations(os.DirFS("migrations")))
replies, err := jobs.OpenQueue[Reply](db, "replies") // kept in sql/chat.db, not in jobs.db
```

```rust
let db = store.database("chat").migrations("migrations").open()?;
let replies = db.queue::<Reply>("replies").open()?; // kept in sql/chat.db, not in jobs.db
```

When two engines cannot share a file, write the file first, then metadata, then the search index. A crash then leaves a file that nothing names, or metadata that the index misses. TinyStore does not look for these, so repair them with a job of your own.

## Connect over a network

```sh
tinystore token new data >> tokens.txt
tinystore serve ./data --listen tls://0.0.0.0:7443 --tls-cert cert.pem --tls-key key.pem --tokens tokens.txt
```

`connect` checks the server's TLS certificate before sending the token. `tcp://` sends the token in plain text, so only use it on a trusted network. If a connection drops, the SDK reconnects. Subscriptions report gaps via `onMissed`, and active worker jobs return to the queue. See [Serve and deploy](../operate/serve-and-deploy.md) for tokens and containers.

## Close the store

```ts
await store.close()
```

```python
await store.close()
```

```go
err := store.Close()
```

```rust
store.close()?;
```

`close` stops workers and subscriptions, then waits for running handlers to finish. All engines stay open while handlers finish. Then `close` flushes logs and metrics and closes engines in reverse order. Any call after close fails with `closed`.

> [!WARNING]
> **Calling `close` inside a handler**
> In Rust, calling `close` inside a worker, schedule, or subscription handler fails with `invalid`. It would wait for itself. Call `stop()` on the worker or subscription instead, and close the store outside.

In Bun and Node, an open store keeps the process alive only while work runs. That includes calls, workers, subscriptions, watches, tails, and locks. It closes stores automatically before normal exit. `process.exit()` and signals skip that, so call `close` first.

## Good to know: open waits and start errors

During a deploy, the old process may still hold the directory for a moment. If it uses `embedded` or `private`, a default `open` retries for up to 15 seconds. Then it fails with `in use` and names the process id. In Rust, `open` fails at once unless you set `wait`. Pass a timeout or signal to stop waiting sooner.

```ts
import { open, withSignal } from '@tinyshed/tinystore'

// the old process of a deploy may still hold ./data: wait two seconds at most
const store = await withSignal(AbortSignal.timeout(2000), () => open('./data'))
```

```python
async with asyncio.timeout(2):  # the old process of a deploy may still hold data
    store = await tinystore.open("data")
```

```go
// the old process of a deploy may still hold data: wait two seconds at most
ctx, cancel := context.WithTimeout(ctx, 2*time.Second)
defer cancel()
store, err := tinystore.Open(ctx, "data")
```

```rust
// the old process may still hold data: wait five seconds at most, then ErrorKind::InUse.
// Without `wait`, a directory another process holds fails at once.
let options = Options { wait: Some(Duration::from_secs(5)), ..Options::default() };
let store = Store::open("data", options)?;
```

Cancelling `open` stops new attempts right away. A sidecar that already started may still claim the directory and exit later when idle.

**When `open` fails right away:**

- A program running `embedded` with `cli` makes a sidecar `open` fail at once with `in use`.
- A second `embedded` or `private` open on a held directory fails with `in use`.
- A second `open` with other options in the same process fails with `invalid`. Open the store once and share it.
- A path that is a file fails before anything starts. The error says `store /srv/data is a file, not a directory`.
- A missing `tinystore` binary fails with `closed`.
- If a sidecar exits before serving, the error shows its stderr lines. If stderr is empty, it shows the end of `<dir>/server/serve.log`.

After its last client leaves, a sidecar stays alive for 30 seconds by default so quick restarts reuse it. It never exits sooner than 15 seconds after start. Run `tinystore stop <dir>` to close it sooner.

## Limits and defaults

| Setting                        | Value                               |
|--------------------------------|-------------------------------------|
| Sidecar idle timeout           | 30 s default, 15 s minimum lifetime |
| `open` retry wait for `in use` | 15 s default                        |
| Remote transport               | TLS recommended; `tcp://` plaintext |
| Default durability (data)      | `full`                              |
| Default durability (obs)       | `os`                                |

## See also

- [Quickstart](quickstart.md): install and run a first program.
- [Testing](testing.md): `openTemp`, test clocks, and finding races.
- [Serve and deploy](../operate/serve-and-deploy.md): run `tinystore serve`, tokens, and containers.
- [Command line](../operate/cli.md): `cli: true` and `tinystore stop`.
