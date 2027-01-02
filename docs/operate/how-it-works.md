# How it works

TinyStore puts one Rust core on top of bundled SQLite. This page explains how grouped writes, checkpoints, SQLite rules, the memory budget, and the wire pipe work.

```mermaid
flowchart TB
  sdk[Bun · Node · Python · Go program<br>SDK: one typed API per language]
  subgraph ways [Frames of the wire protocol]
    pipe[the pipe<br>in process]
    sidecar[a sidecar<br>socket or named pipe]
    server[a server<br>TCP and TLS, tokens]
  end
  session[session<br>decodes frames, answers them]
  rust[Rust program]
  core[(engines · store · SQLite)]
  sdk --> pipe & sidecar & server
  pipe & sidecar & server --> session
  session --> core
  rust ==>|direct calls| core
```

## Group writes with one writer per file

Every file has one write connection behind a mutex, and every transaction starts `immediate`. Writes known in advance (`set`, `add`, `exec`, `batch`) join a queue.

- The first caller to find no leader commits the whole queue in one `begin immediate` transaction. Callers take turns as leader instead of using a separate writer thread.
- Each write runs in its own savepoint, a small undo mark inside the transaction. If one write fails, only its savepoint rolls back and the others still commit.
- The leader waits up to a quarter of the last commit's time so nearby writes share one sync. Then it syncs the WAL (write-ahead log) once.
- If the sync fails, every write returns `outcome unknown`. The leader cannot know if the commit hit disk.
- Interactive transactions (`db.tx`, `store.tx`) hold the writer alone and never join a group.

## Run readers and checkpoints beside the writer

Reads use separate `query_only` connections, one per CPU (4 to 16). Extras close after a minute idle. Read transactions end as soon as bytes are fetched so old snapshots do not pin the WAL.

| `-wal` size         | What happens                                                       |
|---------------------|--------------------------------------------------------------------|
| up to 1,000 pages   | commits append normally                                            |
| 1,000 pages or more | the next answered caller runs a checkpoint beside the writer       |
| 32,000 pages        | the writer waits up to 100 ms for old readers and restarts the WAL |

`search.db` waits up to 16,000 pages while the WAL is smaller than an eighth of the file.

TinyStore compiles its own SQLite with FTS5, R*Tree, and JSON. An authorizer blocks statements that alter a shared connection. It refuses `attach`, `detach`, `begin`, `commit`, `rollback`, savepoints, write `pragma`, and temp objects. It also blocks writes to `sqlite_dbpage`. Read pragmas like `pragma table_info(...)` still work.

`records.db`, `metrics.db`, and `search.db` use `auto_vacuum = incremental`. They return pages free for 10 minutes at up to 4 MiB per pass. Older files without it are vacuumed once if 8 MiB or smaller. Larger ones keep their free pages. Nodes never vacuum logged files.

## Reserve memory before allocating

Every store shares one memory budget: 256 MiB default, or 1 GiB for `tinystore serve --listen`. TinyStore does not read container memory limits, so set `memory` (`--memory`) inside containers.

```ts
const store = await open('data', { memory: '1GiB' })
```

```python
store = await tinystore.open("data", memory="1GiB")
```

```go
store, err := tinystore.Open(ctx, "data", tinystore.Memory(1<<30))
```

```rust
let store = Store::open("data", Options { memory: Some(1 << 30), ..Options::default() })?;
```

- Work reserves bytes before allocating and releases them when done.
- Readers wait in order when memory is full (up to 10 seconds). Writers never wait for memory because waiting while others wait for the commit would deadlock. Instead, writers take memory or fail at once.
- The budget counts engine work buffers, not your app or SQLite page caches.

| Error `limit` field | Meaning                                         | Action                     |
|---------------------|-------------------------------------------------|----------------------------|
| `store memory`      | one call alone needs more than the whole budget | page reads or raise budget |
| `store memory, now` | does not fit beside active or waiting calls     | retry or lower concurrency |

## Speak one protocol and prove the sidecar

Non-Rust SDKs talk through a 12-byte frame header plus MessagePack body, whether embedded, sidecar, private child, or remote. Embedded mode uses four C functions: `tinystore_open`, `tinystore_send`, `tinystore_recv`, and `tinystore_close`.

When opening a sidecar, the SDK checks `<dir>/server/SERVE`, which holds the address and a secret. The `server/` folder has permissions `0700` on Linux and macOS, or an owner-only DACL on Windows. The SDK sends `HELLO` with a 16-byte random challenge. The server replies with an HMAC-SHA256 keyed by the secret in `SERVE`. The SDK verifies it before sending any request.

## Limits and defaults

| Setting                   | Value                             |
|---------------------------|-----------------------------------|
| Default memory budget     | 256 MiB (`1 GiB` with `--listen`) |
| Readers per file          | 4 to 16 (idle exit after 1 min)   |
| WAL background checkpoint | 1,000 pages (16,000 for `search`) |
| WAL forced restart        | 32,000 pages                      |
| Incremental vacuum rate   | 4 MiB/pass after 10 min free      |
| Wire frame header         | 12 bytes + MessagePack body       |

## See also

- [Limits and promises](limits-and-promises.md): every bound, error kind, and contract id.
- [Connect](../start/connect.md): open modes, directory layout, and durability.
- [Wire protocol](../wire.md): frame layout and methods.
