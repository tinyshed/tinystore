---
name: sdk
description: Use when building or changing a TinyStore SDK (sdk/js for Bun and Node, sdk/python, sdk/go) or any code that talks to the core as a client - the core in the program's own process through bun:ffi, the Node addon, PyO3 or the C library, a private child, the sidecar and its SERVE proof, a remote server, streams, credit, errors, values, reconnecting, and what a platform's package carries.
---

# Building a TinyStore SDK

An SDK is the protocol's client and nothing more: every call is a message the
core answers, so a behaviour is the core's, and an SDK only says it in its
language. Read [docs/wire.md](../../../docs/wire.md) and
[protocol/README.md](../../../protocol/README.md) first, and the engine's
guide in `docs/guides/` and its pages in `docs/reference/` for its call sites
in every language.

| SDK    | Where        | Its core in the process                                       |
|--------|--------------|---------------------------------------------------------------|
| Bun    | `sdk/js`     | bun:ffi over the C library (`src/runtime/pipe.ts`)            |
| Node   | `sdk/js`     | the napi-rs addon, `tinystore.node` (`src/runtime/addon.ts`)  |
| Python | `sdk/python` | PyO3's `tinystore._core`, the core built with `python`        |
| Go     | `sdk/go`     | the C library: cgo's dlopen on Unix, syscall's DLL on Windows |

The C library, the addon and Python's module are `crates/ffi` built three
ways, the same four calls: open, send, recv, close. One package a language;
Bun and Node share one, its runtime chosen as it loads (`typeof Bun`).

## Four ways to a store, one session

Every way carries the same frames to the same session, so a test runs through
all four (`test/ways.ts`, `tests/ways.py`, `internal/ways`):

1. **The core in the process** (`embedded`): the pipe. Bun's wake is a
   threadsafe `JSCallback`, Node's a threadsafe function that keeps the loop
   alive while the store is open, Python's a thread waiting in `recv` with the
   GIL let go, Go's a goroutine in `recv`. A directory another process holds
   is `in use`.
2. **A private child** (`private`): `tinystore serve --dir <dir> --stdio`,
   frames on stdin and stdout; read stderr to its end, since a pipe nobody
   drains stops the server once it fills; closing stdin is the shutdown, and
   `close` waits for the child's exit, since until then it holds the
   directory.
3. **The directory's sidecar** (the default): read `<dir>/server/SERVE`
   (`protocol`, `server`, `pid`, `instance`, `secret`, `endpoints`, and
   `sidecar`), open, read and close it at once; connect to `endpoints[0]`
   with a fresh 16-byte challenge in `HELLO`, and before any `REQUEST` check
   `WELCOME.proof`, the HMAC-SHA256 of the challenge keyed with the secret,
   in constant time. Any failure starts `tinystore serve --dir <dir> --local
   --log-file <dir>/server/serve.log`, detached, its stderr read until the
   start is over and let go after, so that the program can exit while the
   sidecar serves on; exit code 3 means another process holds the directory,
   so read `SERVE` again. Any other exit is `ClosedError` with the last five
   lines of stderr, read to its end first, or else the lines `serve.log`
   gained since that spawn, whose size is taken before it: the log keeps
   every run's. A sidecar of an older release is stopped and replaced; any
   other server of an older release is told of once. Never trust `pid`:
   `LOCK` is the truth.

   Before anything starts, `open` refuses a directory that is a file, or
   sits under one, `invalid` in the core's words, so that every way answers
   alike, and a binary that does not start is `cannot start the sidecar
   <path>: not found` (or `the private server`), the reason worded the same
   in every SDK.
4. **A remote server**: `tls://` checks the certificate before the token
   leaves in `HELLO`; `tcp://` sends it in the clear.

How a store opens, durability, the encryption key's file, a node, its own
metrics, is `store.Options` to the core in the process, and the same as
`serve`'s flags to a child or a sidecar this process starts; one found
running keeps its own.

## What an SDK finds

In this order: what the program gives, the variable, then this platform's
package, then, in a program `bun build --compile` or Node made one executable
of, the file beside it, then `PATH` for the executable alone:

| What           | Given     | Variable            | Packaged                                                          |
|----------------|-----------|---------------------|-------------------------------------------------------------------|
| the executable | `binary`  | `TINYSTORE_BIN`     | `@tinyshed/tinystore-<target>/bin/`, the wheel's `tinystore/bin/` |
| Bun's core     | `library` | `TINYSTORE_LIBRARY` | `@tinyshed/tinystore-<target>/lib/`                               |
| Node's core    | `library` | `TINYSTORE_ADDON`   | `@tinyshed/tinystore-<target>/lib/tinystore.node`                 |
| Python's core  |           |                     | `tinystore._core`, in the wheel                                   |
| Go's core      | `Library` | `TINYSTORE_LIBRARY` | none yet: the GitHub release's archive                            |

`<target>` is `process.platform-process.arch`, and `-musl` after it on a
Linux whose loader is musl's (`platformPackage` in
`src/runtime/shared.ts`); the `release` skill has what each package holds.

## On the wire

- Every call is a stream of its own; answers come in any order. Frames asked
  for in one microtask or one loop turn leave in one write.
- Credit bounds what each side sends; a client past it loses the connection.
  A stream's answer in parts comes within the credit the client grants.
- After `GOAWAY` open no stream; a `REQUEST` that crossed it is answered
  `unavailable` unrun and may go again.
- A lost connection fails a write in flight `outcome_unknown`; a read goes
  again on the next connection, and every handle opens again with its first
  call there.
- A dial is the link's, never a caller's: one dial at a time, with a cancel
  of its own that only the link's close aborts, so that every caller waiting
  then fails `ClosedError` "the store is closed". A caller's signal, task
  cancel or context ends that caller's wait alone; `open` and `connect` then
  close the link, their cancel error naming what the dial waited for in
  every SDK (a call's names it in Bun and Node alone). Every wait in a dial
  honours its cancel, the start loop's sleep, a child's start, the socket's
  connect and the handshake; a probe of `SERVE` it cut short finds nothing,
  so the start loop checks the cancel before each start, and a connection
  the dial made after is closed. Bun and Node run the dial outside every
  caller's `withSignal` (`withoutSignal`), Python as a task of its own in a
  context of its own, Go under `context.WithoutCancel` and the link's own
  cancel. Python waits on the dial and the WELCOME with `asyncio.wait`, not
  `shield`: 3.14 logs the error of a shielded future whose waiter was
  cancelled.
- Errors are their kind's class and carry `what`, as the core named them.

## Values

- A bucket's values are the core's serde values, written the same in every
  language: `testdata/kv/values.json` holds what each type becomes, and
  every SDK reads and writes it.
- A 64-bit integer past 2^53 is a `bigint` in JavaScript; an event's time
  in nanoseconds always is.
- Text that is not UTF-8 travels as `bin`.

## Tests

- Every message of `testdata/wire/protocol.json` through each SDK's codec,
  every vector of `testdata/wire/vectors.json`, every line of
  `testdata/console/console.json` printed byte for byte, and
  `testdata/config/env.json` read as the core reads it.
- `just sdk` runs Bun's suites through all four ways; `just sdk-node` runs
  the same files under Node (`test/node/register.ts` answers `bun:test` with
  `node:test` and Jest's `expect`) and `test/under-node.ts`; `just
  sdk-python` and `just sdk-go` the others'. A test file of `sdk/js` writes
  only what both runtimes run: `node:timers/promises`' `setTimeout` for a
  sleep, `node:fs` for a file, `import.meta.dirname`, never the global `Bun`.
- Bun's `expect(p).rejects` does not run the loop's I/O, so a call the core
  answers never settles in it: take the error with `caught()`.

## What building them taught

- The JS SDK touches Bun or Node only in `src/runtime/`; `store.ts` picks one
  as it loads, and both load under Node, so `bun.ts` reads `Bun` only inside
  a call. Bun imports `src`; Node the `dist` that `bun run build` compiles,
  since Node strips no types in `node_modules`, and refuses what it would
  have to compile: parameter properties, enums, namespaces.
- `tsc` runs with `exactOptionalPropertyTypes`: an option a caller may pass
  as `undefined` is declared `after?: string | undefined`.
- A handle that streams, a config's watch or the instruments, is cancelled
  and its END waited for before the connection ends, or a private child or a
  sidecar waits ten seconds to drain it at close.
- What a store is asked is seen in one place, the session's watchers, which
  name a call from its bytes through `declared`, the table `just protocol`
  writes: `recordCalls`, `traceCalls` and `shuffleCalls` stand on it, and no
  engine's call says anything of itself. A method whose stream stays open, as
  a subscription's does, goes into `following` in `calls.ts`, `_calls.py` and
  `calls.go`; what the SDK asks for itself runs as own work.
- What a transaction takes of a handle is the handle's base, `TxQueue` of
  `Queue`, each call declared there once. What only the SDK calls is
  `@internal`, which `tsconfig.build.json` leaves out of the package's
  declarations, an interface's member it implements included, or the
  declarations do not check.
- Go runs with `GOWORK=off`: a local `go.work` names modules that are gone.
- Formatting is the tools': `bun run check:write` in `sdk/js`, `uv run ruff
  format` and `ruff check --fix` in `sdk/python`, `gofmt -w` in `sdk/go`.

Platform behaviour behind several of these is the `platform-traps` skill; a
protocol change is the `wire-change` skill; a name a program writes is the
`api-change` skill.
