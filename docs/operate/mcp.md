# AI agents and MCP

`tinystore agents` points AI agents at your installed version's skill file. `tinystore mcp` gives them access to a live store over MCP (Model Context Protocol). It is read-only unless you turn on writes.

```sh
claude mcp add tinystore -- tinystore mcp ./data
claude mcp add tinystore -- tinystore mcp ./data --write kv_set,jobs_add
```

```sh
tinystore agents              # the current directory's AGENTS.md
tinystore agents ./api        # another project's
tinystore agents --check      # writes nothing, exits 1 when the lines are out of date
```

## Point agents to the right skill

Each TinyStore package ships a short `SKILL.md` describing the installed version's API and common mistakes. `tinystore agents` writes its path between two markers in `AGENTS.md` and leaves everything else alone.

- If `AGENTS.md` does not exist, it creates one.
- Run `tinystore agents --check` in CI after installing packages. It exits `1` if paths are out of date.
- No other command edits `AGENTS.md`. Run `tinystore help agents` for flags.

## Read a live store with `tinystore mcp`

`tinystore mcp` speaks Model Context Protocol `2026-07-28` and older versions back to `2024-11-05` on stdin and stdout. All read tools read beside the running process without taking its lock. The agent sees what they return, and `kv_get` and `kv_list` open encrypted buckets with the directory's key.

| Tool          | Purpose                                                                |
|---------------|------------------------------------------------------------------------|
| `status`      | store files, sizes, server, and node state                             |
| `logs`        | latest lines and events (50 default, 200 max)                          |
| `kv_get`      | read one key (pass `database` for `db.bucket`)                         |
| `kv_list`     | list keys in a branch (200 max, returns `next` when more follow)       |
| `jobs_list`   | list jobs by state, prefix, or `database` (200 max, returns `next`)    |
| `alerts_list` | clear, pending, or firing alerts and failed check errors               |
| `sql_query`   | read-only SQL query; refuses results over 200 rows so agents must page |
| `sql_preview` | run a write statement inside a rollback to show changed rows (200 max) |
| `search_list` | search indexes and document counts                                     |

`sql_preview` needs the writer briefly. It runs through the server holding the directory, or opens the store directly when none holds it.

## Allow specific writes with `--write`

By default, no write tools are offered. Text in a log line or a row can trick an agent into a write. So allow only the tools it needs. Pass `--write` with `all` or a comma-separated list of allowed names. The write tools are `kv_set`, `kv_delete`, `jobs_add`, `jobs_cancel`, `files_put`, `files_delete`, `events_append`, `channels_publish`, `config_update`, `config_reset`, and `sql_exec`.

- Tools not listed are absent from `tools/list` and refused if called.
- Each write tool is marked as writing (and destructive if it removes or replaces data). So a host can ask its person before each call. TinyStore itself does not ask.

> [!WARNING]
> **`--write` is not a sandbox**
> If the agent also has shell access, it can run `tinystore kv set` directly. Use `--write` only where the host controls what the agent can run.

## Build your own MCP server in Rust

The Rust `mcp` feature lets your app serve its own tools over stdin and stdout. You can also mount TinyStore's read tools.

```sh
cargo add tinystore --features mcp
cargo add serde_json
```

```rust
use serde_json::json;
use tinystore::mcp::{self, Tool};

let store = tinystore::Store::open("data", Default::default())?;
let write = std::env::args().skip_while(|arg| arg != "--write").nth(1); // your --write flag
let name = json!({ "type": "object", "properties": { "name": { "type": "string" } }, "required": ["name"] });

mcp::server("dashbin", env!("CARGO_PKG_VERSION"))
    .instructions("Read dashbin's dashboards and the store under them.")
    .tools(mcp::read_tools(&store).prefix("store_")) // store_logs, store_kv_get, …
    .tool(Tool::reads("dashboards_list", "The project's dashboards.", json!({ "type": "object" }), |_, _| {
        Ok(json!([{ "name": "latency" }]))
    }))
    .tool(Tool::writes("dashboard_save", "Saves a dashboard.", name.clone(), |args, _| {
        let name = args["name"].as_str().ok_or("dashboard_save takes name")?;
        Ok(json!({ "saved": name }))
    }))
    .tool(Tool::removes("dashboard_delete", "Deletes a dashboard.", name, |_, _| Ok(json!({ "deleted": true }))))
    .allow(write.as_deref()) // None, "all", or "dashboard_save,dashboard_delete"
    .serve()?; // answers stdin until it closes
```

- `Tool::reads`, `Tool::writes`, and `Tool::removes` set `readOnlyHint` and `destructiveHint`.
- `allow` takes your `--write` flag value. Unknown write tool names fail at startup with `Invalid` and suggest the nearest name.
- `mcp::read_tools(&store)` mounts `logs`, `kv_get`, `kv_list`, `jobs_list`, `alerts_list`, `sql_query`, and `search_list` (not `status`).
- Each blocking call runs on its own thread. Host cancellation cancels the `CancellationToken` and stops TinyStore reads (writes still run to completion).
- For async runtimes, use `tinystore::aio::mcp` with `--features mcp,async` (no SQLite linked if no engine features are enabled). Cancelling drops the tool's future.

```sh
cargo add tinystore --no-default-features --features mcp,async
```

```rust
use serde_json::json;
use tinystore::aio::mcp::{self, Tool};

let pool = sqlx::PgPool::connect(&url).await?;
let sql = json!({ "type": "object", "properties": { "sql": { "type": "string" } }, "required": ["sql"] });

mcp::server("dashbin", env!("CARGO_PKG_VERSION"))
    .tool(Tool::reads("query", "Rows of a read-only statement.", sql, move |args, _| {
        let pool = pool.clone();
        async move {
            let sql = args["sql"].as_str().ok_or("query takes sql")?;
            let rows = sqlx::query(sql).fetch_all(&pool).await?;
            Ok(json!({ "rows": rows.len() }))
        }
    }))
    .serve()
    .await?; // answers stdin until it closes
```

## Limits and defaults

| Setting                      | Value                                          |
|------------------------------|------------------------------------------------|
| Transport                    | stdin and stdout, one JSON-RPC 2.0 line each   |
| Protocol versions            | `2026-07-28`, and `2024-11-05` to `2025-11-25` |
| `logs` default / max         | 50 / 200 entries                               |
| `kv_list` / `jobs_list` page | 200 items max                                  |
| `sql_query` / `sql_preview`  | 200 rows max (refused if larger, never cut)    |
| JSON-RPC batch requests      | refused                                        |

## See also

- [Command line](cli.md): `Who writes`, `cli: true`, and `tinystore help`.
- [Running it](running.md): `status`, `alerts`, and `logs`.
- [Rust with async](../start/rust-async.md): `aio` and dropped futures.
- [Errors and their fixes](../reference/errors.md): stable `reason` and fixed `fix` fields.
