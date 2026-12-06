## Crates

One library crate, `tinystore`, so that a Rust program writes `tinystore::kv`
and one library is published (decision 14), with `tinystore-cli` beside it for
`cargo install`. A crate of its own exists only for a
separate artifact: `crates/ffi`, whose feature `python` builds the Python
SDK's extension module from the same pipe and a later `node` Node's addon,
`crates/cli`, and `crates/protocol`, a tool that writes code and ships in
nothing. Only `crates/cli` runs tokio; the library runs no async
runtime.

- **Each engine is a cargo feature**, `kv`, `config`, `locks`, `channels`, `jobs`, `sql`, `blobs`, `records`, `metrics` and `search` the defaults today, with `system`, the machine among the store's own metrics, which turns on `metrics`, and `backup`, `replication` and `replication-tls` beside them. A program links
  the engines it opens and nothing else. Each turns on `store`, the store and
  the SQLite under it; `config` turns on kv, whose file keeps its changes,
  and `locks` kv too, whose file keeps their epoch;
  `console`, a logger's lines printed, turns on neither,
  so a program that only logs links no SQLite. `typos`, the words nearest a
  misspelt one, stands on no store; `config` and `search` turn it on, and
  the command line uses it through config. `wire`, the protocol's session
  and the pipe that the server, the FFI and every SDK speak, is a default
  feature that turns on kv, and a Rust program that calls the engines
  directly leaves it out. `just lint` builds the library with each engine,
  the console and the wire alone, and every engine without the wire. An
  engine adds its calls to `Store` from its own module
  (`impl Store { pub fn bucket… }`): the store's own code names no engine.
- **Engines never import each other.** They use the root, `engine`,
  `sqlite` and `compress`, and nothing of another engine: what two engines
  would both write goes to the root, as `compress` holds the bytes records
  and metrics both pack with. A file one engine lends another,
  a database's to its buckets and queues, goes through `engine::SharedFile`,
  and three files alone name two engines: `inside.rs`, `db.bucket`,
  `db.queue` and `db.search_index`; `log_config.rs`, a store's logger
  reading the config `log`; and `replication/forward.rs`, which runs the
  writes another node passed on through kv's, sql's, search's, jobs' and blobs' handles.
- **`unsafe` lives in four places**: `sqlite::memory`, `sqlite::mutex`,
  `space`, which asks the system for the disk's free space, and
  `crates/ffi`. The
  workspace denies `unsafe_code` everywhere else, and clippy's
  `undocumented_unsafe_blocks` makes every block carry a `SAFETY:` comment
  saying what it relies on.
- **A dependency is a decision**, and every program linking TinyStore pays for
  it: rusqlite pinned to one release with SQLite bundled, serde, serde_json,
  tracing, tracing-subscriber's registry for a logger's layer, jiff for a
  cron's zone and a console line's time, sha2 for blobs' hashes, a key's id,
  a series' identity, a backup's files, a table's row in its index and a log's entries, rustls, with `replication-tls` alone, for a node's links,
  chacha20poly1305 for the values of encrypted
  buckets, zstd for the rows of records, the runs of metrics and a node's links, the
  `metrics` facade, whose recorder the metrics engine is, toml and
  yaml-rust2, without its encodings, for a config's files, fst and
  levenshtein_automata for a misspelt name's nearest words, sysinfo, with `system` alone, for the machine among a store's own metrics,
  unicode-normalization, unicode-segmentation and rust-stemmers, pinned, for
  a search's words, and libc on Unix for the disk's free space.
  Anything a measurement needs belongs in research, not here.
- **The toolchain is pinned** in `rust-toolchain.toml`; `rust-version` is the
  floor a user needs, raised only for a feature in use.

