# sql and cli: map

As read at commit 3e5ab4b, 18 October 2026.

Paths are relative to `crates/tinystore/src` for `sql`, and to `crates/cli` for the command.

## What it is

`sql` gives a program its own SQLite databases, `sql/<name>.db`: one file and one writer
each, migrations checked at every open, typed reads and writes through serde, and a query
builder that writes the SQL a person would. It stands on the root `Store`, `engine`
(`Claim`, `SharedFile`), `Transaction` and `sqlite` (`File`, `Tx`, migrations, the
authorizer in `given.rs`), with rusqlite, serde and serde_json.

`cli` is the `tinystore` binary. `serve` runs on tokio (a Unix socket, a named pipe, TCP and
TLS, or a stdio child for an SDK). Commands that read beside a holder are `status`, `logs`,
`kv`, `sql` without `--write`, `schema`, `search list` and `mcp`. Commands that need the
directory alone are `sql --write`, `migrate`, `search drop`, `backup` and `restore`. The rest
are `node`, `witness`, `token`, `stop` and `help`. It stands on the library's `pipe`,
`replication`, `records`, `search`, `kv`, `jobs`, `backup` and `typos`, and on tokio,
tokio-rustls (ring), hmac, sha2, getrandom, toml, serde_json, jiff, tracing-subscriber and
nu-ansi-term.

## Files

sql (`sql/`):

| File                                                      | What it holds                                                                                                              |
|-----------------------------------------------------------|----------------------------------------------------------------------------------------------------------------------------|
| `mod.rs`                                                  | module doc, re-exports (wire-only and search-only), two test modules                                                       |
| `engine.rs`                                               | `Databases` (open databases by name, idle-reader sweep), `Base`, `open`, `config`                                          |
| `database.rs`                                             | `Store::database`, `DatabaseBuilder`, `Database` (reads, exec, batch, tx, wire completion forms), `check_name`, `is_query` |
| `tx.rs`                                                   | `Tx` (calls inside a transaction), `BOUND`                                                                                 |
| `statement.rs`                                            | `Sql` (text, values, refusal), the `sql!` macro                                                                            |
| `run.rs`                                                  | `Wanted`, `Read`, one statement on a reader or the writer, `exec`, `row_on`, `cells_on`                                    |
| `rows.rs`                                                 | `Rows`, `Held` (store memory), `Answer`, `Holds`, `step`, serde decoders, `failure`                                        |
| `values.rs`                                               | `Value`, `to_value`, `row_of`, the serializers that refuse shapes                                                          |
| `migrations.rs`                                           | `Migrations` (a directory or named files), numbering, `load`                                                               |
| `included.rs`                                             | the SQL literal form of included rows: `literal_of`, `names_of`, `literal_rows`                                            |
| `columns.rs`                                              | `Columns` (rows by column, packed numbers, NULL marks)                                                                     |
| `pieces.rs`                                               | condition builders, `checked`, `joined_with`, `quote`, `placeholders`, `stands_alone`, `grouped`                           |
| `query.rs`                                                | `Query`, `Table`, `Upsert`, `Page`, `Direction`; `render`; keyset cursors                                                  |
| `forward.rs`                                              | a copy's write passed to its home (`pass_on`), and the home's side (`run`)                                                 |
| `database_tests.rs`, `query_tests.rs`, `columns_tests.rs` | migrations, values, transactions, bounds, memory; inserts, pages, joins, includes, SDK vectors; packed columns             |

cli (`crates/cli/`):

| File                                | What it holds                                                                                                  |
|-------------------------------------|----------------------------------------------------------------------------------------------------------------|
| `Cargo.toml`                        | the binary and its dependencies                                                                                |
| `src/main.rs`                       | dispatch by first word, `meant` (nearest word), `version`, `help`                                              |
| `src/args.rs`                       | `serve`'s flags into `Serve`; `size`, `span`, `time`                                                           |
| `src/asked.rs`                      | `Asked`, `Refused`, `run`, `end` (exit 2 or 1), flags read against the help table, `dir_or_here`, `dir_needed` |
| `src/help.rs`                       | `Command` and `Flag` tables, groups, help text                                                                 |
| `src/serve.rs`                      | `run`, listeners (Unix socket, named pipe, TCP and TLS), `stdio`, idle and drain, `Visit`, `Console`           |
| `src/connection.rs`                 | one client over a byte stream: reads into the pipe, a writer task, drain                                       |
| `src/local.rs`                      | `<dir>/server`, `SERVE` publish and unpublish, socket path, proof key, base64url                               |
| `src/client.rs`                     | a hand-written protocol client: `found`, `connect` (HELLO and WELCOME proof), `stop`, MessagePack reader       |
| `src/remote.rs`                     | tokens file, admission, TLS acceptor, `Address`                                                                |
| `src/token.rs`                      | `token new`                                                                                                    |
| `src/status.rs`                     | the `status` report; `json_of` for MCP                                                                         |
| `src/stop.rs`                       | `stop`, waiting until SERVE is gone                                                                            |
| `src/logs.rs`                       | `logs`, `logs -f`, `Printed` (no repeats while following), pretty and JSON lines                               |
| `src/lines.rs`                      | `Terminal` (colour rules), line shapes, `LABELS`, the tracing `Visit`                                          |
| `src/kv.rs`                         | `kv get`, `kv list`, `Stored` (value shapes), `entries` for MCP                                                |
| `src/sql.rs`                        | `sql`, `sql --write`, `migrate`, `schema`, `rows_json` for MCP, `Row` and `Cell`                               |
| `src/search.rs`                     | `search list`, `search drop`                                                                                   |
| `src/mcp.rs`                        | MCP over stdio: seven read-only tools                                                                          |
| `src/node.rs`                       | `node status`, `promote`, `demote`, the promotion check                                                        |
| `src/node_config.rs`                | `NodeConfig` (`--node-config`), the token read                                                                 |
| `src/witness.rs`, `src/backup.rs`   | `witness`; `backup`, `restore`                                                                                 |
| `src/files.rs`, `src/banner.rs`     | a store's files and sizes; the banner `serve` shows                                                            |
| `tests/serve.rs`, `tests/backup.rs` | integration tests that run the binary                                                                          |

## Types and functions

sql, with line numbers:

- `Databases` (`engine.rs:29`): `open: Mutex<HashMap<String, Arc<Base>>>`. `of(&Store)` 51
  registers the sweep; `open(store, name, migrations, durability)` 78.
- `Base` (`engine.rs:35`): `name`, `shared: Arc<SharedFile>`, `clock`, `memory`,
  `writes: Mutex<HashSet<String>>` (statements known to write), `durability`, `_claim`.
  `file()` 143, `within_bound(started)` 153, `writes` 164, `remember_write` 168, `describe` 176.
- `DatabaseBuilder` (`database.rs:37`): `migrations` 49, `durability` 59, `open` 64.
- `Database` (`database.rs:77`): `base: Arc<Base>`. Public: `name` 91, `all<T>` 99, `one<T>` 106,
  `scalar<T>` 114, `exec` 121, `batch<I>` 137, `tx<T, E>` 157. Crate: `pass_on` 167, `shared()`
  175, `rows_of` 181, `exec_then` 187, `batch_then` 200, `rows_then` 216 (wire), `read` 241 (tests
  only), `rows` 258, `failed` 270, `failed_by` 276.
- `Done` (`database.rs:85`): `changes: u64`, `last_insert_rowid: i64`.
- `Tx<'t>` (`tx.rs:18`): `all`, `one`, `scalar`, `exec` (28-47), `with` 67; crate `rows_of` 72,
  `transaction()` 78, `rows` 82, `failed` 86. `BOUND` is five seconds (`tx.rs:13`).
- `Sql` (`statement.rs:22`): `text`, `values`, `refused`, `bare`. `new` 33, `bind` 50, `text` 80;
  crate `piece` 38, `refused` 43, `with_values` 64, `into_parts` 76, `weight` 89, `describe` 94,
  `check` 102. `sql!` at 136.
- `Value` (`values.rs:23`): `Null | Integer | Real | Text | Blob`. `of` 32 (lossy UTF-8 at 37),
  `size` 43. `to_value` 66; `row_of` 500.
- `Rows` (`rows.rs:32`): `columns`, `values` (row-major), `held` (never read; its drop returns the
  memory), `nested`. `decode<T>` 296, `scalar<T>` 314, `len` 286, `width` 290, `value_at` 282,
  `nesting` 253, `into_values` 263 (wire), `answered` 269 (test).
- `Held` (`rows.rs:54`): `reservation`, `bytes`. `of` 61 (counts only with a budget); `Default`
  counts nothing; `reach` 66, `give_back` 80, `settle` 86.
- `Answer` (`rows.rs:94`), implemented by `Rows` (235), `Kept<K>` (217, wire) and `Columns` (62).
  `Holds` (107): `declared` 120. `step` (148) steps a statement, feeds `keep`, is bounded by
  rows and bytes, and reserves memory through `Held::reach`.
- Decoders (`rows.rs`): `RowDecoder` 364, `Columns` 452, `NestedRows` 498, `ValueDecoder` 545,
  `failure` 331 (constraint codes to `Conflict` or `Invalid`).
- `Wanted` (`run.rs:14`): `All | One | Scalar`; `most` 36, `check` 44. `Read<A>` (62):
  `Rows | Writes`. `read` 68, `write` 80, `answered` 90, `row_on` 104, `cells_on` 113, `exec` 125,
  `exec_given` 129.
- `Columns` (`columns.rs:29`): `Column` (35) `Integers | Reals | Values`; `Taking` (90): `push`
  105, `after_nulls` 134, `into_values` 143, `end` 160; `mark` 189.
- `Keep` (`rows.rs:193`, wire) and `Kept<K>` (200, wire).
- `Query<'r, T>` (`query.rs:166`): `runner`, `parts`, `row`. Builder: `filter` 294, `select` 299,
  `include` 328, `join` 338, `left_join` 344, `group_by` 350, `having` 364, `order_by` 371,
  `order_by_sql` 385, `limit` 390, `offset` 395. Reads: `all` 505, `one` 509, `scalar` 514,
  `count` 406, `explain` 424, `to_sql` 400, `list(limit, after)` 521 (keyset). Writes: `update`
  433, `delete` 461. Private: `with` 468, `joined` 474, `refuse_every_row` 490, `render` 608,
  `selected` 639, `push_order_and_bounds` 662, `included` 689, `included_text` 710, `keyset` 768,
  `digest_of` 785, `cursor_of` 823.
- `Table<'r, T>` (`query.rs:175`): `name`, `query`; `Deref` to `Query`. `Database::table` 192,
  `Tx::table` 199, `new` 205, `insert` 241, `insert_all` 247, `upsert` 260; `insert_of` 736.
- `Upsert` (85), `Parts` (130), `Order` (114), `Included` (122), `Runner` (23, with `Recorder` for
  tests), `Page<T>` (77), `Direction` (60).
- Pieces (`pieces.rs`): public `or` 14, `and` 24, `eq` 33, `is_in` 48, `list` 62, `json` 70,
  `ident` 78, `has` 86, `value` 100; crate `group` 107, `checked` 127, `joined_with` 147,
  `quote` 164, `placeholders` 179, `stands_alone` 221, `grouped` 255.
- `Migrations` (`migrations.rs:27`): `load` 65, `read_dir` 82, `number` 99.
- Included rows (`included.rs`): `literal_of` 15, `names_of` 26, `literal_rows` 131, `Reader` 150.
- Forward (`forward.rs`): `file_of` 18 (a copy of `engine.rs:14`), `pass_on` 24 (copy side),
  `run` 46 (home side).

cli, with line numbers:

- `main` (`main.rs:47`); `meant` 36.
- `args::serve` (`args.rs:91`) returns `Serve` (30), built from `Transport` (83), `Remote` (75)
  and `Node` (59, `settings` 68). Helpers: `flags` 176, `refuse_an_unreachable_catalog` 183,
  `remote` 200, `size` 221, `span` 240, `time` 260, `days_from_civil` 279.
- `asked` (`asked.rs`): `Asked` 24, `Refused` 34, `wrong` 47, `failed` 51, `run` 65, `end` 82,
  `read` 104, `dir_or_here` 153, `dir_needed` 162, `span` 176.
- `help` (`help.rs`): `Command` 12, `Flag` 26, one const per command (46-236), `GROUPS` 258,
  `command` 266, `first_words` 271, `text` 283, `of_command` 320, `wrapped` 358.
- `serve` (`serve.rs`): `run` 60, `open` 136, `stdio` 145, `listen` 165, `accept_remote` 213,
  `idled` 281, `left` 299, `Visit` 305, `served` 311, `Listener` (Unix 341, Windows 394),
  `Console` 469 (`open` 475, `person` 518, `colours` 522, `fail` 528, `serving` 537).
- `connection` (`connection.rs`): `serve` 24, `read_frames` 47, `drain` 77, `write_frames` 85.
- `local` (`local.rs`): `Serve` 23, `new` 33, `json` 39, `prove` 56, `server_dir` 70, `publish` 82,
  `unpublish` 90, `patiently` 99, `hash` 113, `socket_path` 121, `pipe_name` 139, `base64url` 148.
- `client` (`client.rs`): `found` 43, `Found::connect` 80, `Connection::stop` 112, `dial` 129
  (Unix) and 139 (Windows), `send` 156, `receive` 168, `str_of` 182, `text_at` 192, `bin_at` 204,
  `value_at` 215, `past` 238, `base64url` 278.
- `remote` (`remote.rs`): `Ready::of` 31, `Tokens` 46 (`read` 49, `parse` 54, `admit` 71), `token`
  85, `same` 104, `acceptor` 109, `Address` 126 (`parse` 134, `endpoint` 151), `bind` 159.
- `status` (`status.rs`): `run` 31, `status` 35, `json_of` 53, `Report::of` 81, `text` 102,
  `node_line` 150, `json` 176, `role` 218, `age` 240, `now_millis` 250.
- `stop` (`stop.rs`): `stop` 20, `let_go` 45. `token` (`token.rs`): `token` 18.
- `logs` (`logs.rs`): `logs` 52, `follow` 92, `read<T>` 114, `level` 127, `narrowed` 140, `first` 159,
  `Printed` 173 (`add` 182, `forget_before` 197), `identity` 207, `Printer::pretty` 245,
  `value` 286, `json` 295.
- `lines` (`lines.rs`): `Terminal` 37 (`of_stderr` 46, `of_stdout` 50, `colours` 64), `level` 83,
  `LABELS` 100, `Lines` 118, `person_line` 152, `filled` 184, `json_line` 207, `logfmt_pairs` 224,
  `paint` 252, `Value` 258, `Fields` 295 (`Visit` 300).
- `kv` (`kv.rs`): `kv` 33, `get` 52, `list` 68, `entries` 102 (MCP), `read` 135, `opened` 161,
  `Stored` 173 (`json` 184, `Display` 199, `Deserialize` 235).
- `sql` (`sql.rs`): `query` 42, `write` 71, `held` 92, `opened` 104, `apply` 118, `applied` 144,
  `tables` 152, `rows_json` 196 (MCP), `print_rows` 215, `Row` 257, `Cell` 285.
- `search` (`search.rs`): `search` 24, `list` 44, `line` 64, `drop` 79.
- `mcp` (`mcp.rs`): `serve` 31, `answer` 51, `tools` 86, `call` 157, `tool` 166, `logs` 200, `jobs` 237.
- `node` (`node.rs`): `run` 34, `status` 54, `print_links` 97, `line` 135, `promote` 149,
  `refuse_a_second_home` 166, `demote` 207, `stopped_first` 228.
- `node_config` (`node_config.rs`): `NodeConfig` 25, `SETTINGS` 52, `read` 68, `parse` 86,
  `token` 98, `node_tls` 104.
- `witness` (`witness.rs`): `witness` 31, `banner` 80. `backup` (`backup.rs`): `back_up` 27,
  `put_back` 64.
- `files` (`files.rs`): `StoreFile` 9, `of` 19, `databases` 44, `size_of` 56, `tree_size` 65, `bytes` 80.
- `banner` (`banner.rs`): `Shown` 28, `of` 56, `capabilities` 83, `text` 91, `node_rows` 160,
  `files_line` 207, `local_name` 220.

Internal functions a change is most likely to touch: `sql/query.rs:433-466` (update, delete),
`:489-501` (`refuse_every_row`), `:521-544` (`list`), `:768-781` (`keyset`); `sql/run.rs:129-144`
(`exec_given`); `sql/database.rs:121-133` (`exec`), `:157-162` (`tx`), `:187-210` (completion
forms); `sql/pieces.rs:255-272` (`grouped`); `cli/src/serve.rs:165-209` (`listen`), `:213-245`
(`accept_remote`); `cli/src/args.rs:91-173` (`serve`), `:260-286` (`time`); `cli/src/client.rs:80-154`
(`connect`, `dial`); `cli/src/node.rs:164-205` (the promotion check).

## How a write goes

sql, `Database::exec(stmt)` (`database.rs:121`):

1. On a replication copy the statement goes to `pass_on` (167), then `forward::pass_on`
   (`forward.rs:24`) and the replication layer. The home runs it through `forward::run` (46).
2. Otherwise `file().write(weight, |tx| run::exec(tx, &running))` (`sqlite` `File::write`, a
   group commit). The write joins the next shared commit as one savepoint.
3. The savepoint runs `run::exec` (`run.rs:125`) inside `given(text, ..)` (`sqlite/given.rs:76`),
   which sets the authorizer's context for the statement.
4. `exec_given` (`run.rs:129`): `prepare_cached(text)`; `check` (`statement.rs:102`: refused values,
   placeholder count); `writes = !readonly()`; `last_insert_rowid` before and after; the query is
   stepped to its end; if `writes`, `Done { changes: connection.changes(), last_insert_rowid }`
   (`:143`).
5. Errors: `failure` (`rows.rs:331`) maps constraint codes to `Conflict` (unique, primary key,
   rowid) or `Invalid`; `Database::failed` (270) adds the statement and `sql <name>`.

`Database::tx` (`database.rs:157`) runs `Transaction::run` (`transaction.rs:108`), which calls
`File::transaction` (`sqlite/file.rs:222`): the writer lock (`:228`), `BEGIN IMMEDIATE` (`:253`),
then `work(&Tx)`. Each `Tx::exec` (`tx.rs:44`) is `Transaction::call` (`transaction.rs:153`):
the bound check, then a savepoint around `run::exec`. It commits at the end, or rolls back on
error, panic or the bound.

`Database::batch` (137) calls `batch_write` (302): one `file.write` with every statement in one
savepoint, so one failure rolls back all, and the error names its statement.

`Table::insert` (`query.rs:241`) builds `insert_of` (736) with `returning *`, runs it through
`Runner::rows_of` (33), `Database::rows_of` (181) and `rows` (258). The text is not known to
write, so a reader is tried first; `readonly()` is false, the text is remembered as a write, and
the statement runs on the writer.

cli: `sql --write` (`sql.rs:48-53`) takes the store with `Store::open` through `held` (92), runs
`write` (71) and closes it. `migrate` (`sql.rs:118-140`), `search drop` (`search.rs:79-96`) and
`backup` (`backup.rs:27-62`) take the store the same way, and `Store::open` creates a missing
directory (`store.rs:559-560`).

## How a read goes

sql, `Database::all(stmt)` (`database.rs:99`) calls `rows` (258). When the text is not known to
write, `file().read(|c| run::read(c, stmt, wanted, held))` runs on a pooled reader (`query_only`,
`run.rs:68`): `given`, `prepare_cached`, and if `readonly()` is false it returns `Read::Writes`.
Otherwise `answered` (90) runs `check`, then `Rows::read` (`rows.rs:235`), which calls `step`
(148). `step` queries, steps rows up to `most` and `MOST_READ` (64 MiB of values), and reserves
memory per row through `Held::reach` (66). `wanted.check` (`run.rs:44`) enforces the one-row and
scalar shapes. The snapshot ends once the bytes are fetched; decoding happens afterwards in
`Rows::decode` (296).

`Query::all` (`query.rs:505`) calls `render` (608): `selected` (639) for the columns and any
included lists, then joins, conditions (`conditions_text` 599, through `joined_with`), group,
having, order, and `limit cast(? as integer)` (`push_order_and_bounds`, 662). An included list
(`included_text`, 710-727) is a correlated `group_concat` that `literal_rows` (`included.rs:131`)
reads back at decode time through `NestedRows`.

cli: `kv`, `logs`, `status`, `sql` without `--write`, `schema`, `search list`, `mcp` and `backup`
(when a holder exists) use `Store::open_beside` (`store.rs:175`), which returns `NotFound` for a
missing directory and never creates one, and refuses writes.

## On disk

sql:

- `sql/<name>.db`, name `[a-z0-9][a-z0-9_-]{0,63}` (`database.rs:290-298`), with its `-wal`.
  Opened with the store's durability unless the builder names one (`engine.rs:89-100`); a
  statement cache of 128 (`engine.rs:183-185`).
- `_tinystore_migrations (history, version, name, sql, ...)` (`sqlite/migrate.rs:27`): one row per
  applied migration. History `migrations` for the database's own files (`engine.rs:11`); rows with
  histories `kv` and `jobs` when buckets or queues live in the file (`engine.rs:139-159`).
- Tables the program makes; `_tinystore_kv_cells` and `_tinystore_jobs` when buckets and queues
  live in the file (`inside_tests.rs:61`).
- Values (`values.rs:1-12`): bool as 0 or 1; integers as INTEGER; floats as REAL (NaN refused);
  text; BLOB; `SystemTime` as unix milliseconds; NULL for `None` and unit; lists, maps and structs
  as JSON TEXT. A non-empty `Vec<u8>` is a BLOB; an empty one is the JSON text `[]`.
- Included rows: SQL literals `(v,v),(v,v)`; text holding a NUL as `T'...'` hex (`included.rs:1-9`),
  the same text the Bun SDK writes.
- Keyset cursor: hex of `{"q": <FNV-1a 32-bit digest of the statement>, "v": [values]}`
  (`query.rs:785-836`); a blob inside is `{"bytes": [...]}`.
- Replication message (`forward.rs:1-9`): tag `SQL` (2), name, batch byte, then statements as text
  and typed values.

cli:

- `<dir>/server/`, mode 0700 on Unix (`local.rs:70-79`). `SERVE` is JSON: `protocol` 2, `server`,
  `pid`, `instance` (16 bytes) and `secret` (32 bytes) in base64url, `endpoints`, `sidecar` when
  set (`local.rs:39-52`). Written to `SERVE.<4 bytes hex>.tmp`, then renamed (`:82-86`).
- Socket `<dir>/server/tinystore.sock` when the path fits 104 or 108 bytes. Otherwise
  `$XDG_RUNTIME_DIR` (or the temp directory) `/tinystore-<8 bytes of the store path's SHA-256, hex>/`
  (`local.rs:117-135`). Windows: the pipe `\\.\pipe\tinystore-<hash>` (`:137-141`).
- Tokens file: one `admin`, `data` or `read` and a 43-character base64url token per line; `#`
  comments (`remote.rs:38-44`).
- File names `files::of` reports (`files.rs:17-41`): `kv.db`, `jobs.db`, `search.db`,
  `blobs/blobs.db`, `sql/<name>.db`, `records.db`, `metrics.db`, `catalog.db`.
- `--log-file`: JSON lines appended to the file (`serve.rs:488`; `lines.rs:117-123`).

## Threads and background work

sql:

- `Databases::of` registers `"sql: idle readers"` every 60 s on the store's scheduler
  (`engine.rs:51-61`); `sweep` (66) closes each file's unused readers. The closure holds a
  `Weak`, so it does not keep the store open.
- The writer mutex and group commit belong to `sqlite::File`. `Database::tx` holds the writer for
  at most five seconds, checked at each call and at the end.
- Replication copies: `exec_then` and `batch_then` (`database.rs:187-210`) start one thread per
  call (`:191`, `:204`) that runs the blocking `exec` or `batch`. That waits up to 30 s for the
  home's answer (`replication/forward.rs:47`). The store does not own these threads or join them.
- Close: `Databases::close` (`engine.rs:123-132`) closes each file; the first failure is returned
  after all have closed.

cli:

- `serve` builds a multi-thread tokio runtime (`serve.rs:110`); `witness` a current-thread one
  (`witness.rs:71-72`).
- Each client gets a writer task (`connection.rs:37`); accepted connections are spawned
  (`serve.rs:227`, `:380`, `:439`). `served` and `Visit` count them (`:303-338`).
- Timers: `idled` (281) waits 15 s before the first client, then the idle span; `left` (299) waits
  10 s; the TLS handshake is 10 s (`serve.rs:31`, `:233`); HELLO is 5 s (`connection.rs:18`, `:70`);
  drain polls every 10 ms (`connection.rs:20`, `:69`, `:80`).
- Stopping: `server.stop`, Ctrl+C or idling sends `closing` on a watch channel (`serve.rs:195-204`,
  `:247-252`). Each client gets GOAWAY (`connection.rs:47-53`). SERVE and the listener are removed
  (`serve.rs:206-207`) before `store.close` (`:122`).
- Synchronous commands: `logs -f` polls every 500 ms on the main thread (`logs.rs:92-108`); `stop`
  polls SERVE every 50 ms for at most 15 s (`stop.rs:44-54`); Windows `dial` retries a busy pipe 50
  times at 20 ms (`client.rs:143-153`); `local::patiently` sleeps up to 127 ms in total on the
  caller's thread (`local.rs:99-109`).
- Sockets: Unix client streams have a 10 s read timeout (`client.rs:132`); Windows pipe handles
  have none (`client.rs:139-154`).

## Invariants

sql:

- Writes that share a commit each run in a savepoint; one failure rolls back alone
  (`database.rs:119-120`; `database_tests.rs:266`, `:367`).
- A transaction holds its file's writer; a call into the same file from inside it fails `Invalid`
  (`sqlite/file.rs:220-221`; `database_tests.rs:443`).
- A statement given to the store cannot attach, begin, end, roll back or change a pragma of the
  connection (`sqlite/given.rs`; `database_tests.rs:583`, `:605`, `:619`, `:630`).
- Values are bound, never spliced; a value SQLite would change is refused when the statement runs
  (`values.rs:64-75`, `statement.rs:47-48`; `database_tests.rs:208`). Placeholders equal values
  (`statement.rs:102-113`).
- Names: database names are checked (`database.rs:290-298`; `database_tests.rs:453`); identifiers
  are quoted per dotted part (`pieces.rs:164-169`); table references are alphanumeric
  (`query.rs:572-589`).
- A call's rows reserve from the store's memory budget as read, and give it back when the `Rows`
  drops; past 64 MiB the read is `limit` (`rows.rs:19-21`, `:49-76`, `:321-327`;
  `database_tests.rs:471`, `:489`).
- `Done.last_insert_rowid` is 0 when the write inserted no row (`run.rs:143`;
  `database_tests.rs:226-239`).
- Migrations apply once, in one transaction, and are refused when edited, renamed, missing or out
  of order (`migrations.rs:65-77`; `database_tests.rs:120`; `sqlite/file_tests.rs:373-402`).
- Durability is fixed at a database's first open; another request is `Invalid` (`engine.rs:89-92`;
  `database_tests.rs:522-537`).
- Included rows read back as kept, and in the text the Bun SDK writes (`included.rs:1-9`;
  `query_tests.rs:135`, which reads `testdata/sql/queries.json`).
- A keyset cursor from another query is refused by its digest (`query.rs:823-836`;
  `query_tests.rs:296`).
- `update` and `delete` refuse no condition and refuse joins (`query.rs:489-501`;
  `query_tests.rs:251-253`).
- Engines do not import each other: `sql` uses `engine::SharedFile` (`database.rs:14-15`) and
  `engine` root items only.

cli:

- SERVE is written after the listener binds and removed before the store closes
  (`serve.rs:179-183`, `:206-207`, `:122`; `local.rs:1-5`; `tests/serve.rs:169`, `:293`).
- Exit codes: 2 for a wrong command line (`asked.rs:94`), 1 for a failure (`asked.rs:98`), 3 when
  the directory is held (`serve.rs:138`; `tests/serve.rs:151`).
- Proof: the server answers a HELLO with HMAC-SHA256 of the client's challenge, keyed by SERVE's
  secret; the client verifies it (`client.rs:102-105`; `local.rs:54-63`; `tests/serve.rs:162-163`).
- Tokens are compared in full, every token checked (`remote.rs:69-82`, `:103-106`). A bad token
  file or certificate leaves no files (`serve.rs:70-78`; `tests/serve.rs:265`).
- Read commands open beside the holder and cannot write (`store.rs:175-178`). Write commands need
  the directory alone (`sql.rs:48-53`, `:92-100`).
- The help table is the parser's table: `serve`'s flags come from `help::SERVE` (`args.rs:176-178`),
  and each command's flags from its `Command` (`asked.rs:114-127`). Tests: `help.rs:409-418`,
  `args.rs:297-309`.
- `token new` prints 32 random bytes as base64url, and `Tokens::parse` reads the line back
  (`token.rs:36-42`).
- Log lines: a person's terminal gets short lines; a file gets one JSON object per line
  (`lines.rs:1-13`; `logs.rs:293-317`).
- Promotion refuses when a `--from` node still serves the file, unless `--force`
  (`node.rs:164-205`; `help.rs:209-210`). The report covers the cases it does not refuse.

## Edges

sql calls into:

- `crate::engine`: `Claim`, `Engine`, `Host`, `SharedFile` (`engine.rs:6`); `copy_file` (`:137`);
  `migrate_in` (`:139-159`, used by `kv` and `jobs`).
- `crate::sqlite`: `Config`, `File`, `Migration`, `Tx`, `given` (`sqlite/given.rs:76`),
  `name_constraint`, `sql_error` (`rows.rs:338-341`).
- Crate root: `Clock`, `Durability`, `Error`, `Memory`, `Reservation`, `Result`, `Store`,
  `Transaction`, `TxHandle`; `Transaction::run`, `call`, `within_bound` (`transaction.rs:108-194`).
- `crate::replication`: `In`, `Out`, `SQL`, `pass_on` (`forward.rs:14`, `:39`); `database_of`,
  `tag_of`, `make_in`, `database_file` (`engine.rs:151-154`).

sql is called by:

- `wire/sql.rs`: `exec_then` (149), `batch_then` (162), `rows_then` (221), `tx.rows_of` (675),
  `Sql::with_values` (691), `TX_BOUND` (29, 651), and `Kept`, `Columns`, `Held`, `Keep`, `Answer`,
  `Value`, `Wanted`.
- `wire/search.rs:279` (`cells_on`); `inside.rs:90` (`row_on`, a table index reading a hit's row).
- `kv`, `jobs` and `search` through `Database::shared()` (`database.rs:174-177`) for buckets and
  queues in a database's file; `engine::migrate_in` with histories `kv` and `jobs`.
- `replication/forward.rs:346` (`sql::forward::run`).

cli calls into the library:

- `pipe`: `Connect`, `Greeted`, `Stop`, `Pipe`, `Prove`, `Admit`, `Capability`.
- `replication`: `status`, `links`, `promote`, `demote`, `served_at`, `FileStatus`, `Links`, `Node`,
  `NodeTls` (`status.rs:23`, `node.rs:28`, `node_config.rs:23`, `witness.rs:19`).
- `records` (`logs.rs:22`), `search` (`search.rs:14`, `mcp.rs:189`), `kv::Bucket` (`kv.rs:21`),
  `jobs::{Filter, State}` (`mcp.rs:16`), `backup::restore` (`backup.rs:68`), `typos::Dictionary`
  (`main.rs:42`), `Store`, `Options`, `Clock`, `TestClock`, `Durability`, `ErrorKind`.

cli is called by:

- SDKs start `tinystore serve --local` (a sidecar) or `--stdio` (a private child) (`args.rs:1-12`).
- `witness.rs:25` uses `serve::{Console, interrupted}`.
- MCP calls `status::json_of` (`mcp.rs:173`), `kv::entries` (`:180`, `:184`), `sql::rows_json`
  (`:187`) and `logs::json` (`:233`).

Seen outside this area, by grep only: `sqlite/mod.rs:9` has `#![allow(dead_code, unused_imports)]`,
a module-wide allow that AGENTS.md forbids. `sql` depends on that module.

Open questions, inferred and not checked against std or the wire:

- `local::patiently` retries only on `PermissionDenied` (`local.rs:103`). A Windows sharing
  violation may come back as another kind, and then publish and unpublish do not retry.
- `client::past` has no arm for float32 (0xca) or extension types (`client.rs:257-275`).
- `Holds::declared` reads NUMERIC as reals, as `columns_tests.rs:130` asserts (`rows.rs:131`);
  SQLite gives NUMERIC its own affinity.
