# Issues #85–#91 (small area): the API book

Draft, 19 November 2026, before any code and before the owner read it. Six
issues filed by polylms against 0.10.0, each its call sites first in
TypeScript, Python, Go and Rust where something is built. Facts read from
`main` 42ae041d. Costs are guesses, not measured.

| #   | Change                                                       | Engines                | Wire | Cost         | Bug or feature                                   |
|-----|--------------------------------------------------------------|------------------------|------|--------------|--------------------------------------------------|
| #91 | `bucket.count()`; the count in `status` exists already       | kv                     | yes  | 1.5 days     | feature                                          |
| #85 | `permit.waited` and `lease.waited`; gauges of waiters        | locks, metrics (own)   | no   | 1.5 days     | feature, a small doc bug                         |
| #85 | a hold without a key; a breaker                              | locks                  | —    | —            | declined                                         |
| #90 | an Error's causes kept; `logger` refuses a stream not a text | console (JS)           | no   | 0.5 day      | small bug; `named` and `error(unknown)` declined |
| #86 | `ms` and `spelled` exported from the JS root                 | JS SDK                 | no   | 0.5 day      | feature                                          |
| #87 | `subscribers()` on a branch, then `presence`                 | channels               | yes  | 1.5 + 3 days | feature                                          |
| #88 | an embedded store serving the command line, `cli: true`      | store, wire, cli, SDKs | yes  | 6–8 days     | feature, a design change                         |

## #91 How many keys a bucket holds

**What is true today.** `Bucket` has `list`, `all` and `clear`, no count
(`crates/tinystore/src/kv/bucket.rs`: `list` at 395, `clear` at 516; JS
`sdk/js/src/kv.ts` 168–301). The repro is right. The second half of the
issue already exists: `tinystore status ./data --names` prints every bucket
with its live keys and their bytes, read beside the program that holds the
store (`crates/cli/src/names.rs` `buckets_held` at 202, from
`SELECT_HELD` in `kv/cells.rs` at 143, which leaves out expired and cleared
keys; help in `crates/cli/src/help.rs` at 52). It is hidden behind
`--names`, which is why polylms did not find it.

```ts
const sessions = store.bucket<Session>('sessions')
const left = await sessions.count()              // 1834
const mine = await sessions.under(userId).count() // the sessions of one user
```

```python
left = await sessions.count()
mine = await sessions.under(user_id).count()
```

```go
left, err := sessions.Count(ctx)           // int64
mine, err := sessions.Under(userID).Count(ctx)
```

```rust
let left = sessions.count()?; // u64
let mine = sessions.under(user_id).count()?;
```

- `count` is the number of keys `all` would walk now: this branch's own live
  keys, as `list` sees them. An expired key not yet swept is **not** counted
  (the filter `expires > now` is the one every read has), so the issue's
  caveat is not needed. A cleared branch's rows waiting for maintenance are
  not counted either.
- `count` of the root does not include the branches below it, as `list` does
  not. `status --names` counts the whole bucket, every branch. The guide says
  both in one line.
- Cost: a range scan of the bucket's primary key, one row a key. To keep a
  big bucket from holding a reader open, it counts in reads of 64 Ki keys
  each, so it is not one snapshot: a key written meanwhile may or may not be
  counted, as with `all`. No migration, nothing kept on write.
- Every kind of bucket: values and encrypted values (nothing is opened to
  count). `counters` keep their own `get`; a count of them is not in this
  change. An idle key is counted without being renewed.
- Inside `tx` it is not offered in this step: Go's `In(tx)` bucket and the
  Rust transaction refuse it `invalid`, naming the call.
- A copy node counts its own copy, which may lag its home, as `get` does. A
  closed store is `closed`.
- Wire: `read 0x010c kv.count(kv.Branch) -> kv.Count`, reusing
  `kv.Count { value }`. An older server answers `unknown method`.
- `tinystore status` without `--names`: unchanged. Its help line gets a hint
  that `--names` shows each bucket's keys.
- Contract **KV-15**: `count` MUST equal the number of keys `all` walks when
  nothing writes the branch meanwhile, and MUST NOT count an expired or a
  cleared key.

Open: own keys or the whole bucket. Own keys keeps `count == all().length`,
which a newcomer expects, and makes `under(user).count()` the admin page's
number. Recommended. Counting every branch would need its own word.

## #85 A permit's wait, the semaphore's own metrics

**What is true today.** A permit carries only `signal`/`lost`
(`kv/locks/mod.rs` 245; JS `sdk/js/src/locks.ts` 54; Python `Permit` is
empty, `locks.py` 72; Go's `Lease` holds a `Fence` only). The store's own
metrics already time every ask: `tinystore_locks_wait_ms` and
`tinystore_locks_busy_total`, labelled `lock` with the name, locks and
semaphores alike (`kv/locks/engine.rs` 97–100, `metrics/own.rs` 355). So
"wait time" exists when `selfMetrics` is on; "waiting now" does not. A small
doc bug: the guide says `tinystore_locks_lost_total` is by `lock`, but the
code counts it with no label (`engine.rs` 155).

```ts
await moodle.hold('requests', async permit => {
	queue.record(permit.waited) // '22ms', a Duration
	return fetchMoodle(permit.signal)
})
```

```python
async with moodle.hold("requests") as permit:
    queue.record(permit.waited)  # timedelta
```

```go
err = moodle.Hold(ctx, "requests", func(ctx context.Context, lease *locks.Lease) error {
	queue.Record(lease.Waited) // time.Duration
	return fetch(ctx)
})
```

```rust
moodle.hold("requests", |permit| {
    queue.record(permit.waited()); // Duration
    fetch()
})?;
```

- `waited` is from the call of `hold` to the grant, as the caller saw it. In
  Rust in process the core measures it; through a connection, the pipe
  included, the SDK measures from its call to the `locks.Held` answer, so it
  includes the round trip. No wire change.
- A lock's `Lease` gets the same `waited`: one concept, one word. Go already
  shares `*Lease` between the two.
- `tryHold` that acquired: `waited` is the round trip, near zero.
- TypeScript gives it as `DurationText` like every duration the SDK hands
  back (`keep` of a stream or a metric), which `timer.record` takes and
  `ms()` (#86) turns into a number. Not `waitedMs`: a bare number breaks the
  typed-time rule.
- New gauges among the store's own metrics, by `lock`: `tinystore_locks_waiting`
  (asks in line now) and `tinystore_locks_held` (leases held now), as jobs
  have `tinystore_jobs_waiting` and `_running`. They are written with the
  other gauges every 15 s; the first 32 names, then `__overflow`.
- `tinystore_locks_lost_total` gets its `lock` label, as the guide says.
- Contract **LOCK-08**: a holding's `waited` MUST be at least the time its
  ask stood in line.

**Declined: a hold without a key.** The guide already says "for one bound
over everything, use one key: `uploads.hold('all', …)`". `hold(fn)` would
make the lock's and the semaphore's calls two shapes in TypeScript and
Python, and Go and Rust have no optional first argument, so they would need
a second verb or a magic empty key. A word saved is not worth it.

**Declined: a breaker.** It is a policy about the downstream's health (two
timeouts of moodle in a row), not about the semaphore, which only sees
whether `fn` threw. The recipe is a key with a ttl, which every process of
the store shares, unlike polylms's in-memory breaker:

```ts
if (await breakers.has('moodle')) throw new Unavailable()
try { return await moodle.hold('requests', call) } catch (e) {
	if (isTimeout(e) && (await strikes.add('moodle')) >= 2) await breakers.set('moodle', true, { ttl: '30s' })
	throw e
}
```

The locks guide gets this recipe. Cost: 1.5 days for `waited` in four
languages, the gauges and the label.

## #90 Logger: a dotted component, errors of any type

**What is true today.**

- `with` replaces a key where it stood (`sdk/js/src/logger.ts` 479,
  `onceEach`), and that is a contract, **LOG-10**, in every language. The
  repro shows the promised behaviour, not a bug.
- `error(message, attrs)` already takes a value of any type under any key:
  `log.error('sync failed', { err: thrown })` writes an `Error` as its stack,
  a string as itself, an object as JSON, and a cycle as its text
  (`encodeFields` 658–680, `jsonOf` in `console.ts` 459). There is no
  separate "error fields" of an event: an error is a field like another.
- Python has `log.exception(msg)`, which keeps the exception being handled
  under `error` (`logger.py` 292); its stdlib bridge keeps a `logging`
  logger's dotted name under the context key `logger` (`take_record`, 349).
  Go's handler is `slog`'s: `WithGroup` prefixes keys, it names no
  component. Rust's layer keeps no `tracing` target.
- Two small gaps in JS. An `Error`'s `cause` is lost, since `stack` does not
  carry it, while Python's traceback keeps the chain. And an `Error` nested
  in an object is written `{}`.
- A small bug the repro shows: its output says `"stream":{"console":{}}`, an
  options object taken as the stream. `logger(stream)` checks only `''`
  (`sharedOf`, 220), so a JavaScript caller that passes something other than
  text gets a stream of it. It should be `invalid`.

**Declined: `log.named('queue')`.** It would make the store own a context key
(`component`) and a separator (`.`), which are the program's vocabulary, and
it exists in no other SDK: Go's `slog.Logger` cannot read its own attributes
back, Rust's targets are static, and Python has `logging.getLogger("moodle").getChild("queue")`
already. The guide shows the two lines a program keeps:

```ts
const named = (log: Logger, path: string) => log.with({ component: path })
const queue = named(log, 'moodle.queue')
```

**Declined: `log.error(msg, err: unknown)`.** The second argument is the
fields. A thrown plain object and a fields object cannot be told apart, so
the overload would guess. `log.error(msg, { err })` takes `unknown` today.

**Built:**

```ts
log.error('sync failed', { err: new Error('moodle 502', { cause: timeout }) })
// err: Error: moodle 502\n    at …\nCaused by: Error: timeout\n    at …
```

- An `Error`'s value is its stack, then `Caused by: ` and each cause's stack,
  as deep as the chain goes, ten at most and a cycle stopped. An `AggregateError`
  writes its `errors` the same way. An `Error` at any depth of an object is
  written as its text, not `{}`.
- `logger(stream)` with a stream that is not non-empty text is `invalid`.
- Bytes: a new vector in `testdata/console` with a value of several lines
  that holds a `Caused by:` line, which every SDK already prints the same
  way (LOG-03). No language's printing changes, only what JS puts in the
  value.
- Wire: no. Contract: none new; LOG-03 holds.

Cost: half a day.

## #86 `ms` and `spelled` from the JS root

**What is true today.** `sdk/js/src/time.ts` has `ms` (75) and `spelled`
(107). `index.ts` 243 exports only the types `Calendar`, `Duration`,
`DurationText`, `Time`, and `package.json` exports only `.`. So `dist/time.d.ts`
declares them, yet a program cannot import them. The repro is right.
`metrics.ts` 925 and `records.ts` 1136 each keep their own `spelled`, which
spells a keep in its largest whole unit (`'90s'`, not `'1m30s'`), a
different function under the same name.

```ts
import { ms, spelled } from '@tinyshed/tinystore'

ms('60d')          // 5184000000
ms(config.pass.lifetime) // a duration() setting gives text: '60d'
spelled(5_400_000) // '1h30m'
```

- Both are the functions the SDK itself uses, so `'60d'` means one thing to
  the program and to the store. `ms` throws `InvalidError` on text it cannot
  read and on a negative or non-finite number.
- The two private copies are renamed `keepSpelled` so the public name means
  one thing.
- Not done: a `duration()` setting that gives milliseconds. TypeScript's
  config gives a duration as its text on purpose; `ms(setting)` is the
  number. Changing it would be a `!` change for every program.

**What Python, Go and Rust have.** Each language's config gives its own
duration type: Python a `timedelta` (`config.py` 590), Go a `time.Duration`
(`config_json.go` 139), Rust a `Duration`. Each has its parser of the text
privately: Python `tinystore._time.ms` and `spelled` (`_time.py` 27, 45), Go
`internal/core.ParseSpan` and `Spelled` (`internal/core/store.go` 237–263),
Rust `config::rules::span` and `spelled` (crate-private, `rules.rs` 239,
268). They need no export for config. The one real gap is Go: `time.ParseDuration`
does not take `d` or `w`, so a Go program that parses `'60d'` from somewhere
other than its config has nothing. Recommendation: export nothing more now,
and add `tinystore.ParseDuration` to Go only when someone asks.

Wire: no. Contract: none. Cost: half a day with the reference page.

## #87 Who listens on a branch, across processes

**What is true today.** Channels live in the memory of the process that
holds the store (`channels/mod.rs` 1–5). Every other process reaches them
through a connection, a sidecar or a server, so all subscriptions of a store
are in one `Hub`, whatever process they came from: `join` and `leave` keep a
log a branch (and a recursive log a branch), each with its readers
(`channels/hub.rs` 135, 153), and `logs_reached` (100) already finds the logs
a publish on a branch reaches. A count is a sum over those logs. The handle
has no call for it (the repro is right). polylms's fear, "wrong the day
there are two processes", does not hold as long as both reach the store
through its sidecar or server: two processes cannot hold it embedded at once.
A node is different: I found nothing in `replication/` that carries
channels, so each node counts its own process's subscribers.

### Step 1, the smallest: `subscribers()`

```ts
const live = store.channel<Change>('live')
const watched = (await live.under(courseId).subscribers()) > 0
setTimeout(sync, watched ? 15_000 : 300_000)
```

```python
watched = await live.under(course_id).subscribers() > 0
```

```go
n, err := live.Under(courseID).Subscribers(ctx) // int
```

```rust
let watched = live.under(course_id).subscribers()? > 0; // usize
```

- It is how many subscriptions a message published on this branch now would
  reach: those of this branch, and the `recursive` ones of it and of every
  branch above it, in every process that reaches the store. An `each()` loop
  is a subscription. A presence watcher (step 2) is not.
- Without `under` it counts the root's, not every branch's.
- A subscription ends when its connection does: at once for a closed socket
  or pipe; for a peer that vanished over TCP, when the session notices. An
  SDK that reconnects subscribes again, so the count dips for that moment.
- Over the wire: `read 0x0a03 channels.subscribers(channels.Branch) ->
  channels.Count`, with `channels.Branch { name, under }` and
  `channels.Count { subscribers: uint }`. A closed store is `closed`.
- The word: `subscribers`, the guide's own word ("every subscriber listening
  at that moment"), and Redis's `PUBSUB NUMSUB`. Not `listeners`, which the
  guide does not use.
- Contract **CHAN-05**: `subscribers` MUST count every subscription that a
  publish on that branch at that moment would reach, of every process that
  reaches the store, and none that stopped.

This answers polylms in full: their sync already runs on a timer, so it asks
at each tick, and the ref-count map in `live.ts` goes. Cost: 1.5 days.

### Step 2: `presence`, the first and the last subscriber

For a program that must act at once when a page opens, not at the next tick.

```ts
const watch = await live.presence(({ under, subscribers }) => {
	if (subscribers === 1) syncNow(under[0])
})
await watch.stop()
```

```python
watch = await live.presence(lambda p: sync_now(p.under[0]) if p.subscribers == 1 else None)
```

```go
watch, err := live.Presence(ctx, func(ctx context.Context, p channels.Presence) error {
	if p.Subscribers == 1 {
		syncNow(p.Under[0])
	}
	return nil
})
```

```rust
let watch = live.presence(|p| if p.subscribers == 1 { sync_now(&p.under[0]) })?;
```

- A watcher of a channel, or of a branch with `under(…)`, hears every branch
  at or below it whose number of subscribers changed: `{ under, subscribers }`,
  the branch and its count now (own and recursive subscriptions *on that
  branch*; a recursive one is told at its own branch, not at every branch
  below it, which would be unbounded).
- It is state, not events. Its first batch is every branch below it with
  subscribers now. After that, a batch carries the latest count of each
  branch that changed since the last batch, coalesced, so a slow watcher is
  never told it missed anything and its memory is bounded by the number of
  branches, at most the store's 10,000 subscriptions (`limits.rs` 67). A page
  reloaded inside a batch may show no change at all. A watcher that
  reconnects starts again from a first batch.
- A watcher counts as a subscription against the store's bound but not in
  anyone's `subscribers`.
- Over the wire: `read 0x0a04 channels.presence(channels.Subscribe) ->
  download channels.Presences until Empty`, credit as a subscription's.
- Contract **CHAN-06**: a watcher's last batch MUST give each branch's
  number of subscribers as it was when that batch was taken.

Open: whether to debounce the 1 → 0 → 1 of a page reload (a `linger` on
`presence`). Recommended: no, the program decides. Cost: 3 days. Recommend
step 1 now, and step 2 when someone needs it at once.

## #88 Writing to an embedded store from the shell

**What is true today.** The command line writes through the server that
`<dir>/server/SERVE` names, or starts a sidecar (`tinystore serve --local`).
A sidecar cannot take the `LOCK` a program holds embedded, so it exits 3,
and the command says what the issue quotes (`crates/cli/src/reach.rs` 1–11,
`refusal` at 281). The command line's reads work beside it, as the issue
says. The pieces a local endpoint needs all exist, but in the command line:
`SERVE` and its HMAC proof, the `server/` directory of the user alone, the
socket path and the Windows pipe (`crates/cli/src/local.rs`: `server_dir` 71,
`socket_path` 147, `pipe_instance` 174), the DACL code (`owner_only.rs`, one
of the ten `unsafe` places, with windows-sys, which only the command line
links), and the async loop of a connection on tokio (`connection.rs`). The
library already has what serves one connection without a runtime:
`pipe::Pipe::connect(store, Connect)` with a blocking `recv`, and a
`Connect` without `stop` already refuses `server.stop`, "the program that
holds the store decides when its server stops" (`pipe.rs` 72).

### Design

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
let store = Store::open("./data", Options { cli: true, ..Options::default() })?;
```

```sh
# while the program runs
tinystore jobs ./data add teacher-reviews '{"teacher":4353}'
tinystore status ./data
● ./data  held by a program · pid 4242 · the command line may write · durability os
```

- With `cli`, the store listens on this machine for the user that runs it
  alone, where a sidecar would: `<dir>/server/tinystore.sock` on Unix (or
  the short path under `$XDG_RUNTIME_DIR` past `sun_path`'s bytes), the pipe
  `\\.\pipe\tinystore-<hash>` on Windows with `first_pipe_instance`, remote
  clients refused, and a DACL of the user's. It publishes `SERVE` as a
  server does, with `"embedded": true` and no `"sidecar"`, after it listens.
- The command line needs nothing new to find it: `served(dir)` reads
  `SERVE`, checks the proof and writes. `tinystore mcp --write` reaches it
  the same way.
- A connection is `Admin`, as a local endpoint's is, minus two calls:
  `server.stop` is refused (`tinystore stop ./data` says "a program holds
  ./data embedded; it stops when that program closes it"), and
  `server.clock` too.
- Close: the store stops taking connections, sends `GOAWAY` to each, lets
  calls under way finish for up to 2 s, removes `SERVE`, then goes on with
  its close and lets go of `LOCK` last. A command cut off hears what it
  hears today when a server goes: a write by an id goes again, one without
  is `outcome unknown` (DUR-05).
- At most 4 connections: an operator's, not a program's. The fifth is told
  `GOAWAY` `limit` (`Connect.turned_away` exists for this).
- An SDK in its default sidecar mode that finds `SERVE` with `"embedded"`
  does not attach to it: it says "a program holds ./data embedded" as it
  does today. Attaching would tie that program's life to the other one's:
  when the embedded program exits, the SDK starts a sidecar, which then
  keeps the embedded program from opening again.
- `held_by` (`store.rs` 946), which tells a second embedded open who holds
  the directory, reads `"embedded"` and names the program's pid.
- Off by default. `cli` is a feature switched on or off, so a boolean is
  right.
- Wire: `store.Options` gets `17 cli: bool`, which is how an embedded SDK
  passes it to the core through `Pipe::open`. `SERVE` gets `"embedded"`.
  The `wire-change` skill.
- Contracts: **CLI-05** changes: a command that writes MUST write through
  the server, a sidecar, or the endpoint of a program that opened its store
  with `cli`, and MUST refuse a directory a program holds embedded without
  it. **SEC-07**: a store opened with `cli` MUST admit no other local user
  (short of root or an administrator) to its `SERVE` or its endpoint, on
  Linux, macOS and Windows, as SEC-06 asks of a server. **STORE-12**: a store
  opened with `cli` MUST remove its `SERVE` before it lets go of its `LOCK`.

### How it fits "no async runtime, only the store starts threads"

It fits, and it changes AGENTS.md's Runtime list, which is a design change
for the owner to accept:

- **No runtime.** The endpoint uses blocking I/O on threads of its own: one
  that takes connections, and for each connection one that reads into
  `Pipe::push` and one that writes what `Pipe::recv` gives. Credit already
  bounds what a connection holds, and the pipe's writer room bounds the rest,
  so 4 connections hold a bounded memory. tokio stays in the command line
  alone.
- **Only the store starts threads.** The store starts them at `open` and
  stops them at `close`, like the locks' timer. The Runtime paragraph gains
  "the local endpoint's thread and two a connection, with `cli`".
- **The dependency.** On Windows a pipe with a DACL needs Win32 calls: std
  has no named pipes. So windows-sys reaches the library on Windows, behind
  the feature, and the `unsafe` of `owner_only.rs` moves from the command
  line into the library, where both use it. The count of `unsafe` places
  stays ten if the command line's tokio pipe takes its security attributes
  from the moved module, eleven if not. AGENTS.md's Dependency paragraph
  changes too.
- **A feature.** `local`, on in the FFI build and the command line, off for
  a Rust program that does not ask: it turns on `wire`. `just lint` builds it
  alone. `SERVE`, the socket's path, the pipe's name and the proof move from
  `crates/cli/src/local.rs` into it, so the server and an embedded store
  publish one format from one place.

### The risks

- **Stopping a blocked thread.** An `accept` and a named pipe's
  `ConnectNamedPipe` block; the close wakes each by connecting to its own
  endpoint once. A reader blocked in a read is woken by `shutdown` on Unix
  and `CancelIoEx` on Windows, which must be proven by a test on Windows CI.
  The platform traps already list a read on a pipe that a close ends "only
  sometimes".
- **A socket left by a process that died.** It is removed under the `LOCK`
  before listening, and a `SERVE` left behind before that, as the server does.
- **An operator's write running beside the program's.** Nothing new: every
  write already goes through the file's one writer.

### Smallest first step

Step 1 is the core endpoint on Linux, macOS and Windows; the `cli` option in
Rust and over `store.Options` in Bun and Node, Python and Go; `SERVE`'s
`"embedded"`; `stop`, `status` and `held_by` wording; the SDKs refusing an
embedded `SERVE`. Nothing in the command line's writing paths changes.
Splitting Windows out would leave the platform the issue came from without
it, so I would not split it. Later, if asked: SDKs attaching to it, a
connection bound in the options.

Open:

- The name. The issue's `cli: true` says who it is for and reads right to a
  newcomer. `serve: true` is taken: `store.Options.serve` (5) is where
  *other nodes* take files from this one, so it would be one word for two
  things. `local` says nothing about what it does. Recommended: `cli`.
- Whether any client but the command line may connect. Recommended: any
  local client of the same user may, as with a sidecar, but the SDKs do not
  look for it in this step.

Cost: 6–8 days, Windows the most of it.
