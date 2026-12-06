# config, console, backup, pipe and FFI: map

As read at commit 3e5ab4b, 18 October 2026.

## What it is

Five parts a program reaches through the core's public types. `config` (kv/config/, exported as `tinystore::config`, with log_config.rs for the store's own `log` config) turns settings from code, files and the environment into one typed value, and keeps live changes in kv.db shared by every handle in the process. `console` prints a logger's lines with no store; `backup` writes and restores a whole store as one zip; `pipe.rs` is the wire session in memory, with one store per directory in a process-wide registry; `crates/ffi` is the C ABI over the pipe. Config stands on the kv engine's SQLite file (inferred from the kv calls, not read); console stands on tracing, jiff and serde_json and no store; backup stands on the engines' snapshot copies, sha2 and a zip writer and reader written here; the pipe stands on `wire::Session`, which is not read here.

## Files

| File                           | What it holds                                                                                                                                 |
|--------------------------------|-----------------------------------------------------------------------------------------------------------------------------------------------|
| kv/config/mod.rs               | `Store::config`, `ConfigBuilder` (file, env, validate, strict, open), `Sent` and `config_sent` for SDK and store-logger opens                 |
| kv/config/handle.rs            | `Config<T>` and its handle state: get, update, if_version, reset, reset_all, watch, explain; opening, change, follow, watchers                |
| kv/config/hub.rs               | `Hub`, one per config name per process: kept changes and version in kv.db, change, reset, remember, publish to followers                      |
| kv/config/declaration.rs       | the core's declaration: groups, settings, kinds, rules, marks, from a marked Rust value; its JSON form                                        |
| kv/config/marks.rs             | `Secret`, `Required`, `Live`; the READING switch that makes serde write marks for the core                                                    |
| kv/config/layers.rs            | `Layer`, `Source`, `Base` (each setting's values by layer), `set`, `givers`, `utc`, `civil`                                                   |
| kv/config/resolve.rs           | `Making`: the layered value, kept changes applied, the Rust and data views, culprits                                                          |
| kv/config/rules.rs             | value checks (kind, bounds, one_of, whole numbers, spans, lists); variable text parsing; `span`, `spelled`                                    |
| kv/config/files.rs             | `File`: TOML, YAML and JSON(C) reading, `without_comments`, `walk` against the declaration                                                    |
| kv/config/env.rs               | `Env`: prefix, `var`, `files`, `from`; names, variables, NAME_FILE, dotenv, `upper_snake`, unused variables                                   |
| kv/config/data.rs              | the SDK form: declaration and layers sent as JSON                                                                                             |
| kv/config/explain.rs           | `Explained` and `Line`, and the table Display                                                                                                 |
| kv/config/config_tests.rs      | end-to-end handle tests: layers, changes, watchers, bounds, the kept declaration                                                              |
| kv/config/declaration_tests.rs | Rust declaration kinds, marks, paths, refused marks, `unmarked`                                                                               |
| kv/config/data_tests.rs        | SDK declaration and layers as data; sent files; a read-only connection keeps no declaration                                                   |
| kv/config/env_tests.rs         | variable names and dotenv against shared vectors; kinds of variables; NAME_FILE; dotenv precedence                                            |
| kv/config/files_tests.rs       | TOML, YAML and JSON give the same settings; unknown keys; empty keys; missing files; comments                                                 |
| kv/config/rules_tests.rs       | spans against shared vectors; whole numbers; one_of; list items; variable text                                                                |
| log_config.rs                  | the store's `log` config: level (live), format and time; the env layer; `follow` sets the console's level                                     |
| log_config_tests.rs            | a level change reaches the logger; a store's logger follows `log`; env over code (names only)                                                 |
| console/mod.rs                 | `logger`, `LoggerBuilder`, `Format`, the `told_options!` macro shared with the store's logger                                                 |
| console/layer.rs               | `Layer` (tracing layer), `Console` (level, printer, redaction), event and span collection, `float`                                            |
| console/line.rs                | a line as JSON or pretty text; `quote`, `quoted`, `object_pairs`; levels; `Time`                                                              |
| console/env.rs                 | `LOG_LEVEL`, `LOG_FORMAT`, `LOG_TIME`, colour variables; `Said`; the LEVELS, FORMATS, TIMES tables                                            |
| console/redact.rs              | `SECRETS`; the redactor: key words, nested JSON rewrite, URL passwords                                                                        |
| console/fixture.rs             | test helper `Printed`: a writer the tests read back                                                                                           |
| console/layer_tests.rs         | span context, trace ids, levels, subscribers, redaction, env precedence, float spelling, threads                                              |
| console/vectors_tests.rs       | every line equals testdata/console/console.json (names only)                                                                                  |
| backup/mod.rs                  | `Backup`, `BackupBuilder`, `Store::backup`, `write`, `write_to`, `taken`, `check_file`, `is_inside`, `OWN`                                    |
| backup/snapshot.rs             | `Snapshot`: each engine's files copied into `.snapshot-*`; unopened SQLite files; blob links                                                  |
| backup/zip.rs                  | the zip format: `Writer`, `entries`, `open`, `Checked`; ZIP64 fields                                                                          |
| backup/manifest.rs             | the manifest JSON, format 1: `Manifest`, `Listed`, `read`, `engine`                                                                           |
| backup/restore.rs              | `restore`: read the zip, check the manifest, take LOCK, write each file beside its name, check, rename, sync                                  |
| backup/zip_tests.rs            | round trips, ZIP64 fields, a changed byte, a cut-short zip, a file that changes as it is read                                                 |
| backup/backup_tests.rs         | backup and restore of every engine, an unopened engine, a changed byte, program files, failures, the key, a concurrent writer, a SHA mismatch |
| pipe.rs                        | `Pipe` and its calls, `Connect`, `Capability`, the store registry, `asked`, `join`, `leave`                                                   |
| pipe_tests.rs                  | pipes sharing a store, options, read connections, the key file, in-flight kv writes, host reads into its own bytes                            |
| pipe_fixture.rs                | test `Client` over a pipe: hello, write, read, bucket, run (names only)                                                                       |
| crates/ffi/src/lib.rs          | `tinystore_open`, `tinystore_send`, `tinystore_recv`, `tinystore_close`; `HostWake`; `host_bytes`; inline tests                               |
| crates/ffi/Cargo.toml          | crate types cdylib and staticlib; depends on `tinystore` only; `tempfile` for tests                                                           |

## Types and functions

Paths are relative to crates/tinystore/src unless noted.

### Config (kv/config/)

- `ConfigBuilder<T>` (mod.rs:71) holds store, name, declaration, layers, validate, strict. `Store::config(&self, name: &str, declaration: T) -> ConfigBuilder<T>` (mod.rs:85). Builder: `file(self, impl Into<File>)` (106), `env(self, impl Into<Env>)` (113), `validate(self, impl Fn(&T) -> Result<(), String>)` (120), `strict(self)` (130), `open(self) -> Result<Config<T>>` (135, calls `handle::open`).
- `Config<T>` (handle.rs:36) wraps `Arc<Inner<T>>`; clones share it. `get(&self) -> Snapshot<T>` (202); `update(&self, impl FnOnce(&mut T)) -> Result<()>` (210); `if_version(&self, i64) -> IfVersion<'_, T>` (216); `reset(&self, path: &str) -> Result<()>` (222); `reset_all(&self) -> Result<()>` (237); `watch(&self, impl Fn(&Snapshot<T>, Option<&Snapshot<T>>) + Send + Sync + 'static) -> Watching` (245); `explain(&self) -> Explained` (259); `name(&self) -> &str` (263). `update_data(&self, version: i64, changes: &Value)` (271) is `pub(crate)`, for the wire and tests.
- `Snapshot<T>` (handle.rs:42): `value: Arc<T>`, `version: i64`; `version()` (49); Deref to T. `IfVersion<'a, T>` (76): `update(self, impl FnOnce(&mut T))` (305). `Watching` (83): a stop closure; its Drop removes the watcher (599-605).
- `Inner<T>` (handle.rs:92): name, `hub: Arc<Hub>`, `declaration: Declaration`, `base: Base`, `layered: (Arc<T>, Value)`, validate, view, `current: Mutex<Current<T>>` (version, resolved), `watchers: Watchers<T>`, `warned`.
  - Internal, most likely to change: `open_with` (143), `change` (283), `leaves` (342), `checked` (359), `candidate` (385), `join` (326), `follow` (491), `explain` (422), `snapshot` (314), `state` (319), `warn_ignored` (450), `warn_differences` (463).
  - `Watchers<T>` (529): `add` (556), `remove` (562), `deliver` (570), `round` (584).
- `Hub` (hub.rs:69): `kv: Arc<Kv>`, `name`, `state: Mutex<State>` where State is `{kept: Arc<Kept>, remembered: Option<String>, followers: Vec<Weak<dyn Follower>>}` (75). `Hub::of(kv, name) -> Result<Arc<Hub>>` (90, reuses the live hub or reads kv.db); `kept` (104); `join` (108); `followers` (115); `change(expected: i64, leaves: Vec<(String, Value)>) -> Result<Arc<Kept>>` (122); `reset(path: &str) -> Result<bool>` (150); `remember(&Declaration)` (169); `publish` (184, private).
- `Kept` (hub.rs:37): `version: i64`, `changes: BTreeMap<String, Change>`; `Change` (43): `value: Value`, `version: i64`, `at: i64` (unix ms). `Kept::in_order` (53). `Follower` trait (61): `declaration()`, `follow(&Arc<Kept>)`.
- `Declaration` (declaration.rs:75): `root: Group` (`BTreeMap<String, Node>`, line 16). `Node` (19) is `Group` or `Setting`; `Setting` (25) is `kind`, `rules: Rules`, `default: Option<Value>`, `required`, `live`, `secret`. `Kind` (39), `Item` (53), `Rules` (61: min, max, one_of). `Declaration::of_marked(&Value) -> Result<Declaration, String>` (81); `node(&self, path)` (89); `setting(&self, path)` (105); `settings(&self)` (113); `to_json(&self) -> Value` (101). Internal: `group` (221), `setting` (282), `kind` (314), `Marks::take` (263), `unmarked` (340), `shown` (353).
- Marks (marks.rs): `Secret<T>` (56): `new` (63), `reveal` (68); Debug, Display and serde write `***` unless READING is set (79-99). `Required<T>(T)` (109) and `Live<T>(T)` (125): `new`, `into_inner`, Deref. `marked<T: Serialize>(&T) -> serde_json::Result<Value>` (30) sets READING for its call; keys SECRET, SECRET_REQUIRED, REQUIRED, LIVE (19-22).
- Layers (layers.rs): `Layer` (18) is `Object{place, value}`, `File(File)` or `Env(Env)`. `Base` (95): `stacks: BTreeMap<String, Vec<Given>>`, `absent`, `unused`. `Base::read(&Declaration, &[Layer]) -> Result<Base, Vec<String>>` (107); `take` (124); `missing` (163); `tree(&self) -> Value` (175). `Given` (88): `value`, `from: Source`. `Source` (33): Declaration, Object, File, Variable, Change.
- Resolve (resolve.rs): `Making<'a, T>` (34): declaration, validate, view. `layered(&self, &Base) -> Result<(T, Value), Vec<String>>` (58); `resolve(&self, (&Arc<T>, &Value), &Kept) -> Resolved<T>` (69); `applied_to` (89); `built(&self, &Value) -> Result<T, String>` (108); `culprits` (118). `Resolved<T>` (42): value, tree, applied, ignored, foreign. `View` (23): Rust or Data.
- Rules (rules.rs): `check(&Setting, &Value) -> Result<Value, String>` (15); `check_kind` (21); `whole` (46); `check_group` (74); `check_rules` (99); `described` (135); `parse(&Setting, &str) -> Result<Value, String>` (150); `span(&str) -> Result<u64, String>` (200); `spelled(u64) -> String` (229).
- Files (files.rs): `File` (22: path, optional, sent); `optional(path)` (33); `From` for &str, String, &Path, PathBuf (57-79). `read(&File, &Declaration) -> Result<Read, Vec<String>>` (89); `walk` (265); `without_comments(&str) -> String` (203).
- Env (env.rs): `Env` (20: prefix, names, files, from, sent). Builder: `prefix(impl Into<String>)` (46), `var(self, path, name)` (51), `files(self, files)` (58), `from(self, variables)` (65), `From<&str>` (92). `read(&Env, &Declaration) -> Result<Read, Vec<String>>` (139); `Read` (112) holds `given: Vec<(String, Value, String, Origin)>` and `unused`. Internal: `names` (168), `variables` (230), `variable` (256), `parsed` (160), `prefixed` (190), `upper_snake` (202), `dotenv` (318), `assignment` (338), `quoted` (366).
- `Explained` (explain.rs:8): `settings: Vec<Line>`, `notes: Vec<String>`; `Line` (17): path, value, from, over.
- data.rs: `declaration(&Value) -> Result<Declaration, String>` (26); `layers(&Value) -> Result<Vec<Layer>, String>` (126).
- log_config.rs: `follow(store: &Store, console: &Arc<Console>) -> Result<Arc<dyn Any + Send + Sync>>` (29).

### Console (console/)

- `logger(stream: &str) -> LoggerBuilder` (mod.rs:125); `LoggerBuilder` (130) gets the `told_options!` methods (mod.rs:13-87): `level`, `console(Format)`, `time(Time)`, `hide_stream`, `to(writer)`, `redact(names)`, `keep_url_passwords`, `replace(Fn)`, `source`, `env(prefix)`, `no_env`. `layer(self) -> Layer` (145).
- `Format { Pretty, Json, Off }` (mod.rs:153). `Time { Clock, Full, Off }` (line.rs:43). `SECRETS` (redact.rs:17). `Replace` (layer.rs:46).
- `Told` (layer.rs:63): the options a logger is given. `Console::new(stream: &str, told: Told) -> Console` (151). `Console` (117): `stream`, `least: AtomicI32`, `printer: Option<Printer>`, `redactor`, `replace`, `source`, `refused: AtomicU64`, `declared` (cfg).
- `Layer` (layer.rs:276): `Layer::new(Arc<Console>, Option<Arc<dyn Keep>>)` (293); `flush` (310); `dropped` (321); `event(&self, name: &str, fields: &impl Serialize)` (328). It implements `tracing_subscriber::Layer<S>` (406): `on_new_span` (410), `on_record` (421), `on_event` (431).
- `Keep` trait (layer.rs:49): `keep(Line)`, `now()`, `flush()`, `dropped()`.
- `Line` (line.rs:25): at, stream, name, level, message, context, fields, trace, span. `json(&Line) -> String` (77); `pretty(&Line, &Look) -> String` (125); `quote` (290), `quoted` (310), `object_pairs` (319); `stamp` (263), `clock` (277), `shown` (205), `short_source` (230), `level_name` (248).
- env.rs: `Environment { prefix, lookup }` (18); `said(&self) -> Said` (50); `Said` (31: level, format, time, ignored); `level(&str)` (95); `colors` (127); `forced` (136); `first_said` (111, a process-wide Mutex).
- redact.rs: `Redactor { names, urls }` (40): `new` (47), `fields(&mut [(String, String)])` (54), `hides` (74), `value` (84), `json` (94), `rewrite` (108); `hide_url_passwords` (296), `hide_url_text_passwords` (320), `find_password` (339), `words` (160).

### Backup (backup/)

- `Backup { files, bytes, key_left_out }` (mod.rs:46). `Store::backup(&self) -> BackupBuilder` (76). `BackupBuilder` (59): `include(self, &str)` (85), `include_encryption_key(self)` (93), `write(self, path) -> Result<Backup>` (100), `write_to(self, impl Write) -> Result<Backup>` (118).
- `restore(archive, dir) -> Result<Backup>` (restore.rs:22), re-exported at mod.rs:39.
- Internal: `taken` (140), `check_file` (196), `is_inside` (220, pub(crate)), `add` (182), `beside` (227), `hex` (233, pub(crate)), `encryption_key_file` (171), `OWN` (215).
- `Snapshot` (snapshot.rs:37): `dir`, `files: Vec<Copied>`; `Drop` removes the directory (42-49); `take(&Store) -> Result<Snapshot>` (53); `made_dir` (65); `Unopened` (76): `copy` (86), `database` (107), `blobs` (119), `names_in` (141), `target` (161); `link` (171).
- zip.rs: `Entry { name, crc, size, offset }` (46). `Writer<W>` (55): `new` (64), `add(&mut self, name, size, bytes, seen) -> io::Result<()>` (70), `finish(self) -> io::Result<(W, u64)>` (90), `local_header` (110), `central_header` (121). `entries(&mut R) -> Result<Vec<Entry>, String>` (212, pub(crate)); `open(&mut R, &Entry) -> Result<impl Read, String>` (307, pub(crate)); `Checked` (322); `end_of` (229); `end64_of` (243); `central_entry` (264); `widened` (289); `read_at` (348); `copy` (152).
- manifest.rs: `Manifest { created, files: Vec<Listed>, key_left_out }` (23); `Listed { name, engine: &'static str, size, sha256 }` (32); `to_json` (42); `read(&[u8]) -> Result<Manifest, String>` (54); `summary` (69); `listed` (78); `engine` (94). Consts MANIFEST (15), FORMAT (18), MOST_BYTES (20, 64 MiB).
- restore.rs: `read` (43), `claim_empty` (65), `put` (78), `owned_file` (123), `synced` (133), `empty` (149).

### Pipe (pipe.rs)

- `Pipe { session: Session, dir: Option<PathBuf> }` (90). `open(dir: impl AsRef<Path>, options: &[u8], wake: Option<Wake>) -> Result<Pipe>` (105); `connect(store: &Store, connect: Connect) -> Result<Pipe>` (119); `send(&self, &[u8]) -> Vec<u8>` (124); `push(&self, &[u8])` (132); `recv(&self, Duration) -> Vec<u8>` (137); `send_into(&self, &[u8], &mut [u8]) -> usize` (149); `recv_into(&self, Duration, &mut [u8]) -> usize` (157); `go_away` (164); `streams` (169); `welcomed` (175); `finished` (181); Drop (186).
- `Connect` (56): `wake`, `prove`, `stop`, `clock: Option<Arc<TestClock>>`, `admit`, `greeted`. `Capability { Admin, Data, Read }` (44). Type aliases: `Prove` (27), `Stop` (30), `Greeted` (34), `Admit` (39). `pub use crate::wire::Wake` (13).
- `stores()` (20): the process registry, `HashMap<PathBuf, (Store, usize)>` behind a Mutex in a OnceLock. `asked(&[u8]) -> Result<Asked>` (214) decodes `StoreOptions`; `Asked` (206). `join(dir, Asked) -> Result<Store>` (257); `leave(dir)` (296).

### FFI (crates/ffi/src/lib.rs; paths relative to crates/ffi)

- `Connection { pipe: Pipe }` (22).
- `tinystore_open(dir, dir_len, options, options_len, wake, context, connection, error, error_room) -> usize` (66-105); `tinystore_send(connection, frames, len, into, room) -> usize` (123); `tinystore_recv(connection, wait_ms: u32, into, room) -> usize` (146); `tinystore_close(connection)` (167).
- `HostWake` (28): `wake` and `context`; `call` (41); `unsafe impl Send, Sync` (36, 38). `host_bytes(bytes, room) -> &mut [u8]` (184, unsafe fn).

## How a write goes

### A config change (`update`, `if_version`)

1. `Config::update` (handle.rs:210) calls `change(None, f)` (283). `Inner::leaves(f)` (342) takes `snapshot()` (314), makes the before and after values plain with `plain` (519), and for each declared setting that differs calls `checked` (359): refused if secret, if not live, if over MOST_VALUE, 16 KiB (:367), or if `rules::check` (rules.rs:15) fails; then each open handle's declaration is checked (`hub.followers()`, :371-379). The leaves are computed once, before the loop.
2. Up to ATTEMPTS, 8 (:30): `state()` (319) gives version and tree; `candidate` (385) sets the leaves into a copy (`set`, layers.rs:200), builds the value (`built`, resolve.rs:108) and runs `validate` if one was given.
3. `Hub::change(expected, leaves)` (hub.rs:122) calls `kv.file().write(bytes, closure)`. Inside the transaction the closure `read`s the kept rows (hub.rs:200); a version other than `expected` returns Moved; otherwise `next_version` (kv/engine.rs:336), one UPSERT_CHANGE per leaf (value as JSON text), `refuse_past_bound` (220), KEEP_VERSION, and a second read gives the kept set (Made).
4. Made: `publish(kept)` (184) moves `state.kept` forward only, then calls `Follower::follow` (handle.rs:491) on each live handle. Each handle builds its value with `Making::resolve` outside its lock (resolve.rs:69), takes it if newer, calls `warn_ignored` (450) and `deliver` (445), which runs `Watchers::deliver` (570) and `round` (584). Moved: publish, then Conflict. `update` retries on Conflict (handle.rs:293); `if_version` returns it.
5. `reset(path)` (handle.rs:222) and `reset_all` (237) call `Hub::reset` (hub.rs:150): DELETE_UNDER, a new version if rows went, publish.
6. `remember` (hub.rs:169) writes the declaration JSON to `_tinystore_kv_configs`, once per open, unless the connection may only read (`Opening.remember`, handle.rs:125).

### A backup

1. `Store::backup()` (mod.rs:76), then `write(path)` (100): `beside(path)` (227) names `<file>.<pid>.part`; `fs::File::create_new`; `write_to(BufWriter)` (118).
2. `write_to`: `taken()` (140) runs `check_file` (196) on each included name (`is_inside` 220, OWN 215), finds the encryption key (171) and records whether it is left out.
3. `snapshot::take(&store)` (snapshot.rs:53): `store.engines_open()` (store.rs:454) and `made_dir` (65); each open engine's `snapshot(&dir)` (engine code, not read); then `Unopened::copy` (86): `database` (107) for the five FILES, then `sql/*.db`, then `blobs` (119): blobs.db copied, and every file under `blobs/objects` hard-linked (`link`, 171).
4. `zip::Writer::new(out)` (zip.rs:64). For each snapshot file and each program or key file, `add(&mut zip, path, name, engine)` (mod.rs:182) opens the file, checks `is_file`, and calls `Writer::add` (zip.rs:70): local header (110), then `copy` in 64 KiB pieces, with CRC-32 and SHA-256 fed through `seen`; the size is checked against the header (:75-77); the data descriptor follows (:78-83); the entry is pushed.
5. The manifest (manifest.rs:42, format 1) is added as `manifest.json`, then `finish` (zip.rs:90) writes central headers (121), a ZIP64 end when needed (:96-102), the end record, and flushes (:106).
6. `write` syncs, renames the part to the path (mod.rs:105-107), and removes the part on error (110-112). The snapshot directory goes when the Snapshot drops (snapshot.rs:42-49).

### A console line

1. A tracing event reaches `Layer::on_event` (layer.rs:431): level and own-target check (433-437), `Fields` records the event (440) into a `Spanned` collector, `add_scope` (355) adds the span context, trace and span ids.
2. `write(line, kept)` (370): `Console::fields` (230) runs `replace` if given, then `Redactor::fields` (redact.rs:54), which hides by key words (`hides`, 74) and rewrites nested JSON and URL passwords (`value` 84, `json` 94, `rewrite` 108).
3. `Console::say` (199) calls `Printer::print` (layer.rs:104): `pretty` (line.rs:125) or `json` (line.rs:77), written whole under the Mutex.
4. If kept, `Keep::keep(line)` (the store's logger, records/logger.rs; not read).
`Layer::event(name, fields)` (328) follows the same path; its fields come through `object_pairs` (line.rs:319).

### A pipe send

1. `Pipe::send_into(frames, into)` (pipe.rs:149) calls `Session::receive(frames)` and `take_ready_into(into)` (wire session, not read). `Pipe::open` runs `asked` (214), then `join` (257), which calls `Store::open` (store.rs, not read) and records the store in the registry.
2. `tinystore_send` (crates/ffi lib.rs:123) calls `send_into` under `catch_unwind`.

## How a read goes

### A config open (`ConfigBuilder::open`, handle.rs:135 and 129)

1. `declared` (handle.rs:182) marks the declaration value, then `Declaration::of_marked` (declaration.rs:81).
2. `Base::read(&declaration, &layers)` (layers.rs:107) starts from the defaults. Each layer goes through `take` (124): a file through `files::read` (files.rs:89), which reads text (`text`, 119), parses TOML, YAML or JSON (`parse`, 132) and `walk`s the tree (265) with `rules::check`; the environment through `env::read` (env.rs:139), which gets variables (`variables`, 230), names (`names`, 168) and each variable (`variable`, 256, then `parsed`, 160, then `rules::parse`). `missing` (163) names required settings with no value.
3. `Making::layered(&base)` (resolve.rs:58): `base.tree()` (layers.rs:175), `built` (108), `validate`. On failure `culprits` (118) names the layer that broke the value.
4. `Hub::of(&Kv::of(store), name)` (hub.rs:90) reuses the live hub or reads kv.db (`read`, hub.rs:200). `Making::resolve` (resolve.rs:69) applies the kept changes in version order (`applied_to`, 89); changes of undeclared settings go to `foreign`, failing ones to `ignored`.
5. `strict` refuses on any ignored change (handle.rs:157); `hub.remember` (169) keeps the declaration; `Inner::join` (326) calls `hub.join` (108) and `follow` (491) with the current kept, logs absent files and unused variables (handle.rs:330-335), and `warn_ignored` (336) and `warn_differences` (463).

### Reading a value

`Config::get` (202) calls `Inner::snapshot` (314): a clone of the Arc under the handle's Mutex. kv.db is not read. `Config::explain` (259) calls `Inner::explain` (422): per setting, the base stack plus the applied change, through `line` (509).

### A restore

`restore(archive, dir)` (restore.rs:22) opens a BufReader and calls `read` (43): `zip::entries` (zip.rs:212) reads `end_of` (229), then `end64_of` (243) if a count, size or offset is saturated, then the central directory and `central_entry` (264) per file. `zip::open` (307) reads the manifest (at most 64 MiB), `Manifest::read` (manifest.rs:54) parses it, and `listed` (78) plus the checks: `is_inside`, no MANIFEST or LOCK, present in the zip. Then `claim_empty` (65), `store::take_lock(dir)` (store.rs:571), and `put` (78) per file: size against the manifest, `owned_file` (123) for `<name>.partial`, copy through `zip::open` with the `Checked` CRC (zip.rs:322-346), SHA-256 against the manifest (restore.rs:113), `sync_all`, rename. Then `synced` (133) syncs directories. On error, `empty` (149) removes what was written.

### A pipe receive

`Pipe::recv(wait)` (137) and `recv_into` (157) call `Session::take` and `take_into` (wire). `tinystore_recv` (crates/ffi lib.rs:146) calls `recv_into` under `catch_unwind`.

## On disk

kv.db (the kv engine's SQLite file; schema in kv/migrations/0001_schema.sql:51-65):

- `_tinystore_kv_configs (name text primary key, version integer not null, declaration text)`, strict and without rowid. `declaration` is the JSON from `Declaration::to_json` (declaration.rs:101), written by `Hub::remember`.
- `_tinystore_kv_config_changes (name text, path text, value text not null, version integer, at integer, primary key (name, path))`. One row per changed live setting. `value` is the JSON text of the value; `version` is the kv revision from `next_version` (kv/engine.rs:336); `at` is unix milliseconds. `reset` deletes by path prefix (`DELETE_UNDER`, hub.rs:26-27). `refuse_past_bound` keeps the rows' total under 256 KiB, measured with `length()` (hub.rs:28-29, 224).

Backup zip (written by zip.rs; no compression):

- Local header: signature 0x04034b50, flags 0x0808 (data descriptor, UTF-8 name), method 0, DOS date 1980-01-01 (zip.rs:32), zero CRC and sizes; ZIP64 extra (20 bytes) when a size or offset passes 32 bits.
- Data descriptor: signature 0x08074b50, CRC-32, then two sizes of 4 bytes or 8 bytes when ZIP64.
- Central directory: made by 3.45 (zip.rs:36), external attributes 0o100600 << 16 (zip.rs:34); ZIP64 end record and locator when count, size or offset passes its field; end record.
- `manifest.json`: `{"format": 1, "created": unix ms, "keyLeftOut": bool, "files": [{"name", "engine", "size", "sha256"}]}` (manifest.rs:42-50). A reader refuses any other format (manifest.rs:57-61).
- Names: engine files as kv.db, jobs.db, records.db, metrics.db, search.db, `sql/<name>.db`, `blobs/blobs.db` and `blobs/objects/...`; program files by their path; `encryption.key` only when asked.
- Engine labels written: kv, jobs, records, metrics, search, sql, blobs, program, key (mod.rs:147, 152; manifest.rs:33-36). `KNOWN` on read lacks "search" (manifest.rs:95).

Filesystem during backup and restore:

- Snapshot: `<store>/.snapshot-<hex unix nanos>-<hex counter>/` (snapshot.rs:65-71), removed on drop.
- Backup file: `<path>.<pid>.part` beside the target (mod.rs:227-231), renamed on success.
- Restore: `<dir>/<name>.partial`, opened with `create_new` and mode 0600 on Unix (restore.rs:94-96, 123-129), then renamed to `<name>`. The store's LOCK is taken by `take_lock` (store.rs:571) for the restore.

The console writes nothing to disk; it prints to stderr or to the writer it is told. The pipe writes nothing of its own. The FFI writes nothing.

## Threads and background work

- config: no thread of its own. A change's watchers run on the thread that made the change, inside `publish`, `follow` and `deliver` (handle.rs:445-447, 570-596). `Watchers.delivering` (a Mutex, :573) allows one delivery at a time per config; the `pending` flag (:533, :571) makes a request raised during a delivery run in the running one, including a watcher's own change. A watcher stops when its `Watching` drops (599-605). Locks: `Inner.current` and `Hub.state` briefly (`lock` at handle.rs:632, hub.rs:239); the `kv.configs()` registry is held across the kv.db read in `Hub::of` (hub.rs:90-102).
- console: no thread. `Printer.out` is a Mutex that serialises whole lines (layer.rs:94-108). `first_said` is a process-wide Mutex over a set of ignored-variable messages (env.rs:111-115), which lives for the process.
- backup: no thread. `write` and `restore` run on the caller. `Snapshot`'s Drop removes its directory and logs a warning if that fails (snapshot.rs:42-49). Restore holds the store's LOCK from `take_lock` until `drop(lock)` (restore.rs:28-31).
- pipe: the registry Mutex (pipe.rs:20-23) is held across `Store::open` inside `join` (258-293), and is released before `Store::close` in `leave` (297-310). The session's workers and the calls that run `Wake` belong to the wire session (inferred).
- FFI: none of its own. `HostWake::call` (lib.rs:41-45) runs on whichever thread the core calls `Wake` from; the host promises that is allowed (lib.rs:33-35).
- log_config: no thread. Its watch runs on the thread that changes `log` and sets the console's level (log_config.rs:47-51).

## Invariants

- One hub per config name per process: the registry lock covers the lookup and the insert (hub.rs:90-102). A handle never takes an older version (handle.rs:491-505; hub.rs:184-196).
- A change is kept only if the version it was made on is still current; the check and the write share one kv transaction (hub.rs:125-138). Every committed version reaches every live handle before `update` returns (hub.rs:139-146, 184-196).
- A secret, a setting not marked live, and a value over 16 KiB are refused before anything is written (handle.rs:359-368). Every open handle's declaration is checked too (handle.rs:371-379).
- A kept change that no longer fits is ignored and said, never applied (resolve.rs:77-83); `strict` refuses to open on it (handle.rs:157-160).
- Kept rows stay under 256 KiB (hub.rs:220-229), measured in characters, not bytes (see findings).
- Precedence: each layer over the one before (layers.rs:107-122); the process environment over `.env` files (env.rs:244-250); kept changes over every layer (resolve.rs:69-86).
- A required setting needs a non-empty value from some layer (layers.rs:163-172).
- A secret's text is not printed: Debug, Display and serde (outside READING) write `***` (marks.rs:79-99). Errors about a secret say so instead of quoting it (files.rs:286; resolve.rs:140-142; env.rs:164).
- READING is set only for the duration of `marked` and restored on drop, panics included (marks.rs:30-42).
- `get` keeps working after the store closes; a write after close fails `Closed`, because `Kv::close` closes the kv file (kv/engine.rs:376-381; sqlite/file.rs:423-443). Hubs hold `Arc<Kv>`, not the Store.
- `if_version` and `update_data` validate against the handle's own tree, not the tree of the version the caller names (handle.rs:283-292, 271-281). This matters only for a snapshot taken on another handle of a config with `validate`. SDK configs have no validate (mod.rs:165 passes None) (inferred impact).
- Backup: each entry's written size equals its header size (zip.rs:75-77); each read checks the CRC at the end (zip.rs:333-342); a restored file's SHA-256 equals the manifest's (restore.rs:113-115); a restore writes only into an empty directory (restore.rs:65-74) and removes what it wrote on failure (restore.rs:32-38).
- Backup refuses OWN names, the snapshot prefix, LOCK, the manifest and any path that is not plain (backup/mod.rs:196-224); the encryption key is left out unless asked (mod.rs:149-154).
- Each engine's files in a snapshot are one moment of that engine; two engines are two moments (snapshot.rs:1-6, which states it).
- The pipe keeps one store per directory and counts its pipes; the store closes with the last one (pipe.rs:257-293, 296-311). A pipe that asks for another durability or key file than the open store is refused (pipe.rs:257-279).
- A console line's JSON keys come in a fixed order and its time is UTC to the millisecond (line.rs:72-76), checked against testdata/console/console.json (vectors_tests.rs).
- A float prints as Go's shortest `'g'` (layer.rs:544-559; layer_tests.rs).

## Edges

Calls out:

- kv engine: `Kv::of` (kv/engine.rs:80), `Kv::file` (160), `Kv::now` (173), `Kv::revision` (181), `Kv::configs` (208), `next_version` (336), `Kv::close` (376). `kv::scope::check_name` (handle.rs:27; used at 134 and 149).
- sqlite: `sql_error` (hub.rs:14, root sqlite module); `sqlite::copy` (sqlite/connection.rs:123, called from snapshot.rs:113).
- root: `Store` (store.rs), `Store::engines_open` (store.rs:454), `Store::clock`, `Store::dir`, `Store::encryption_key_file` (store.rs:349), `store::take_lock` (store.rs:571), `unix_millis` and `unix_nanos` (clock.rs:66, 74), `durable::sync_directory` (durable.rs:8, 15), `engine::Copied` (engine.rs:21 in snapshot.rs), `compress::checksum::Crc32` (zip.rs:15), `typos::Dictionary` (declaration.rs:213).
- wire (inferred from grep): pipe.rs uses `wire::Session`, `wire::Wake`, `wire::codec::Message` and `wire::protocol::StoreOptions` (pipe.rs:12-15). The SDK config path is in wire/config.rs (`Config`, `Sent`, `Snapshot`, `Watching`, `update_data`, `reset`, `reset_all`, `explain`, `watch`; lines 17, 44, 51, 53, 72, 90, 185) and wire/session.rs (`config::Configs`, `config::call` at 1190, `config::follow` at 796).
- replication: pipe.rs:233 builds `replication::Node` under the `replication` feature.
- log_config.rs uses `crate::config::Sent` (kv/config/mod.rs:143), `crate::console::{Console, FORMATS, LEVELS, TIMES}` (console/mod.rs:105) and `store.config_sent`.
- Exports: `crate::config` is `kv::config` (lib.rs:35); `crate::console` (lib.rs:17); `crate::pipe` (lib.rs:43); `crate::backup` (lib.rs:8); `crate::log_config` is private (lib.rs:33).
- External crates: serde, serde_json, toml, yaml-rust2 (files.rs), jiff (console/line.rs:12-13), tracing and tracing-subscriber (console/layer.rs:19-25), sha2 (backup), rusqlite through the kv modules.

Called from:

- records/logger.rs (the store's logger, inferred from grep): `console::{Console, Layer, Told, told_options}` (line 15), `crate::log_config::follow(self.store, &console)` (line 64), `Layer::new(console, Some(buffer))` (line 66).
- crates/cli (inferred from grep): `src/connection.rs:10-32` (`Pipe::connect` with `Connect { wake }`); `src/serve.rs:13, 147, 182, 192, 318-325` (`Connect` fields stop, clock, prove, admit, greeted); `src/local.rs:16` (`Prove`); `src/remote.rs:9, 25, 32, 71` (`Admit`, `Capability`, `Tokens::admit`); `src/backup.rs` and `src/main.rs` (the backup and restore commands).
- wire/backup.rs and wire/session.rs (inferred from grep): the backup stream and the session that serves it.
- crates/ffi reaches the pipe only through `tinystore::pipe::{Pipe, Wake}` (crates/ffi/src/lib.rs:18). The host languages call the three functions through the C ABI.
- Engines and imports: config is a child of kv and imports kv internals, which AGENTS allows ("config turns on kv"). log_config.rs is the one file that names two engines besides the root (AGENTS lists it). backup uses only root modules and the engines' `snapshot` entry point.
