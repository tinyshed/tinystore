# Command line

The `tinystore` command serves a store, reads live data, writes through its server, and manages backups and nodes. Run `tinystore help <command>` for flags, or `tinystore help --all --json` for machine-readable help.

```sh
tinystore status ./data                        # what the store holds, who serves it
tinystore alerts ./data                        # which of the program's alerts fire
tinystore console ./data                       # the same and more, in the browser
tinystore logs ./data -f --level warn          # the application's warnings as they arrive
tinystore kv ./data get sessions 42            # one value
tinystore sql ./data chat "select count(*) from messages"
tinystore backup ./data backups/now.zip        # the whole store, while it runs
claude mcp add tinystore -- tinystore mcp ./data   # let an AI agent read the store
```

## Find the right command

| Group   | Commands                                                                                                                                                                                     |
|---------|----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| Look    | `status`, `alerts`, `console`, `logs`, `kv get/list`, `jobs list`, `files get/list`, `sql`, `search list`, `metrics read/names/aggregate/export/scrape`, `events list/export/count/sessions` |
| Write   | `kv set/delete`, `jobs add/cancel`, `files put/delete`, `config update/reset`, `channels publish`, `metrics ingest/replace`, `events append`                                                 |
| Run     | `serve`, `stop`, `backup`, `restore`, `verify`, `mcp`, `token new`, `lock hold`, `completion`                                                                                                |
| Nodes   | `node status`, `node promote`, `node demote`, `witness` (draft)                                                                                                                              |
| Develop | `migrate`, `rehearse`, `schema`, `types`, `agents`                                                                                                                                           |

- `tinystore console` opens a browser view of alerts, queues, schedules, last errors, and file sizes. It listens on loopback without a password, and any other address needs `--tokens`. It speaks no TLS, so reach it through an SSH tunnel or a TLS proxy. Whoever opens it can read the errors in your logs.
- `tinystore sql` runs read-only unless you pass `--write`. `--preview` shows changed rows without writing.
- `tinystore migrate` and `search drop` need a directory with no running holder.
- `tinystore rehearse` tests new migrations on a temporary copy before deploy and reports time, lost values, and rollback safety.
- `tinystore types` generates row types from migrations and checks SQL in CI with `--check`.
- `tinystore agents` links the installed package skill into `AGENTS.md`. See [AI agents and MCP](mcp.md).

## Shared rules for output, times, and paging

- **Reading never stops the store.** Read commands run beside the running process. They take no lock and write no byte.
- **Format matches output.** Terminals get colour, pipes get plain text, and `--json` prints JSON. An early pipe close exits `0`.
- **One time zone.** `--tz` or `TINYSTORE_TZ` sets the zone for display and input. Without either, commands use the machine zone. `--json` always outputs UTC.
- **Exit codes.** A typo suggests the nearest command and exits `2`. A runtime failure exits `1`.
- **Paging.** List commands return one page. Pass `--after` from stderr or the last `--json` line `{"next": "..."}` to continue. `events export` and `metrics export` walk all pages.
- **Tab completion.** Load `tinystore completion bash|zsh|fish|powershell` to complete commands, flags, and live store names.

## Know who writes

Write commands go through the process that holds the directory:

| Who holds `./data`                       | What a write does                               |
|------------------------------------------|-------------------------------------------------|
| `tinystore serve` or an SDK sidecar      | writes through it                               |
| nothing                                  | starts a sidecar (exits 30 s after last client) |
| an `embedded` store opened with `cli`    | writes through that program                     |
| an `embedded` store opened without `cli` | refuses and exits `1`                           |

`sql --write` opens the store directly when no program holds the directory. If a server holds it, it writes there and refuses queries that return rows. `migrate`, `search drop`, `node promote`, and `node demote` require no running holder.

## Let the CLI write to an embedded store

Open an embedded store with `cli` to allow one-off CLI writes or `tinystore mcp --write` while running. Only the same OS user can connect.

```ts
const store = await open('./data', { embedded: true, cli: true })
```

```python
store = await tinystore.open("./data", embedded=True, cli=True)
```

```go
store, err := tinystore.Open(ctx, "./data", tinystore.Embedded(), tinystore.CLI())
```

```rust
// with the library's `local` feature
let store = Store::open("./data", Options { cli: true, ..Options::default() })?;
```

- Up to four CLI commands can connect at once. A fifth is asked to retry.
- `tinystore stop` refuses to stop a `cli` store. It stops when your program closes.
- On close, the store sends `GOAWAY` and waits up to 2 seconds for running calls. Then it removes `SERVE` and releases the directory.
- A sidecar-mode `open` fails immediately with `in use` instead of waiting for a `cli` store.

## Limits and defaults

| Setting                   | Value                                           |
|---------------------------|-------------------------------------------------|
| Sidecar idle timeout      | 30 s after last client                          |
| Server wait on CLI write  | 15 s to start, 10 s to answer                   |
| Concurrent `cli` commands | 4                                               |
| `cli` close wait          | 2 s                                             |
| Console cap               | 50 queues/schedules, 1,000 jobs/queue, 3 s read |

## See also

- [Serve and deploy](serve-and-deploy.md): run `tinystore serve`, tokens, TLS, and containers.
- [AI agents and MCP](mcp.md): `tinystore agents` and `tinystore mcp`.
- [Running it](running.md): `status`, `alerts`, `logs`, and production checks.
- [Backup and encryption keys](backup-and-keys.md): `backup`, `restore`, and `verify`.
