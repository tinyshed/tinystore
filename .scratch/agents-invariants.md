## Runtime

Breaking one of these is a design change. [architecture.md][design-architecture]
has the reasons as they were designed; [plan/architecture.md](plan/architecture.md)
has them as Rust builds them.

**One directory, a file per engine, unless the application joins two.**
`kv.db`, `jobs.db`, `records.db`, `metrics.db`, `search.db`, `blobs/`, and `sql/<name>.db`
for databases the application names; a node keeps each file's log in `log/`. No engine waits on another's writer,
and no write is atomic across two files. A bucket or a queue opened from an
SQL database, `db.bucket(…)`, lives in that database's file and commits with
its rows, and a table's index, `db.search_index(…)`, with the rows it
follows: what shares a file shares its writer, by the application's choice
and never by default.

**Writes known before they run share a commit; a transaction does not.** A
grouped write is one savepoint of a commit built before it takes the writer,
so the program's code never runs while a group waits. A transaction holds the
writer alone and pays its own sync, for reads that decide what to write. A
call on a file from inside that file's own transaction, on the same thread,
would wait for itself or miss what the transaction wrote: it fails `Invalid`.

**Everything that waits has a form that takes a completion.** A commit, a
`once` run waiting for another, later a job to claim or a message to deliver:
the core answers each through a callback and blocks no thread of its own, and
the blocking Rust call is that form plus a wait. The pipe answers only through
completions, so a host's event loop never blocks.

**The store opens first, engines open against it.** An engine opens with its
first handle and closes with the store, the last opened first. A store closes
at `close`, or when its last handle is dropped; an engine holds the store
weakly, so that it never keeps it open, and a handle that outlives its store
is `Closed`.

**Only the store starts threads that outlive a call**: the scheduler's thread,
the pipe's workers, the locks' timer, the threads channels run handlers on,
and the threads a queue's `work` asks for, which its worker's `stop` and the
store's close stop. Engines register periodic work
with `Host::every`; `background: false` stops all of it, for tests, which run
each engine's maintenance themselves.

**Engine logs do not loop.** Engines log through `tracing` with the target
`tinystore`, a failure of background work once and its recovery once, never a
line a call.

**An error names what failed.** One `Error` with an `ErrorKind` that means the
same in every engine, on the wire and in every SDK, and the item it is about:
`kv bucket sessions: key "42/9f86d0…": conflict`. An engine wraps an inner
error with `within` rather than replacing it.

**A time is taken only inside its engine's window.** An engine that keeps an
observation by its time accepts `[now − its retention, now + skew]`, `now` read
once a call from the store's clock; outside it is `TooOld` or `TooNew` naming
the item.

**Records has one logical model for logs and events, and a record's order is
its event time.** A segment stores its records sorted by event time, equal
times in arrival order; a query merges segments by time, and a consumer
follows segments in publication order.

## SQLite

**SQLite is single-writer, and the code says so rather than the reviewer.** A
file has one write connection behind a mutex, so contention is a wait rather
than an intermittent `database is locked`, and its transactions begin
`immediate`, because a deferred one that upgrades on its first write gets a
busy that `busy_timeout` cannot wait out. Readers are `query_only`, so a read
path cannot write by mistake. Every pragma is set on every connection when it
opens, so a reader opened again is the same reader; one reader stays open, and
the others close after a minute unused, since a burst of reads otherwise keeps
their memory for good.

**A statement the store was given changes nothing of its connection.** The
writer is shared by every write of a commit and a reader by whoever reads
next, so SQLite's authorizer refuses a given statement that attaches a file,
begins or ends a transaction or sets a pragma, in a read, a write and a
migration, for every caller; and no connection attaches a file at all. The
authorizer sees a statement once, when it is compiled, and a compiled
statement is found again by its text: the adapter writes its own `commit`
with `own!`, and a given statement that starts as they do is refused.

**SQLite runs on the core's mutexes, a page cache a connection.** Both are
the process's and set before SQLite starts. Its own mutexes park a thread the
moment it finds one held, and every read takes its file's twice: two readers
read less than one. The bundled build's shared cache puts every connection's
pages behind one mutex. A program that started SQLite before the store opened
keeps the mutexes it started with.

**A read transaction covers fetching the bytes, not the query.** What one
snapshot hands back stays consistent after it ends, so decoding, merging and
building the answer happen outside it; otherwise a heavy query is itself a
long reader, and the write-ahead log's size is the age of the oldest reader.

**An engine kept in a file settles before its commits.** Every transaction
of a file runs, before it commits, what an engine kept in it asked for: a
table's index reads the rows whose keys its triggers left. It settles first
what a process beside the store left, then each write's own inside that
write's savepoint, so that a write the index cannot take fails alone. A
settle runs on the writer, and waits for nothing that may wait for it.

**A statement's columns are named after its first step**: one kept by its
text and compiled before a migration changed its table is compiled again
there, and its columns before it are the old ones.

**SQL is a named constant beside its function, prepared once a connection.** A
prepared program is not a cached result: each read still starts a new
snapshot. A bound limit is `LIMIT CAST(? AS INTEGER)`, because a bare `LIMIT ?`
lets SQLite expire the program on rebinding and compile it again at `step`.
A table's index writes its statements from the table's names, kept by their
text.

## The metrics engine's invariants

Built in phase 3; they hold as the Go engine kept them, and breaking one is a
design change.

**TinyStore knows samples, series, labels and time, and nothing of whoever
stores them.** No frame, no dashboard, no HTTP, no product vocabulary — and no
import of a caller, in the code or in the tests.

**A sample is kept bit for bit.** `-0`, NaN payloads and infinities are values
and not edge cases to normalise away. Every transform proves the original bits
come back, one value at a time, or the block goes to another representation.
Whoever draws the chart can round, and nobody can unround.

**The caller is told what it was given.** No silent downsampling, no range
snapped to a coarser grid, no approximate answer dressed as an exact one.

**A query is bounded before it starts, and the bound is not the answer's size.**
Decoded samples, payload bytes, blocks and series are separate budgets, and
exceeding one is a resource error rather than a quietly smaller answer.

**A sealed frontier is kept, and the compactor seals a prefix rather than a
selection.** `sealed_before` is stored per series and only sealing moves it,
inside the transaction that wrote the block. What is packed is what is strictly
before the watermark, not what a `limit` returned. Ingest never moves
`sealed_before`: it refuses what is behind it, keeps the rest, and moves
`max_seen_ts` once at the end of a batch.

**What may be sealed trails the series; silence need not seal anything.** A
counter's increase cannot be added across two blocks overlapping in time, so
lateness is bounded by a watermark that follows the newest sample that series
has shown, and a sample behind it is refused, counted and visible, rather than
reopening a block. There is no forced closure on a wall clock.

**Retention clips the read before a summary is chosen.** A query captures one
`now`, each series its cutoff at it, and reads `[max(from, cutoff), to)`. A
whole-block summary is used only when all its samples belong to that range and
one requested bucket; otherwise raw is filtered first.

**Raw lives as long as its block in the first version**, and a whole block may
be answered from its columns while a block cut by a range is decoded.

**A counter's increase is computed while the raw samples still exist**, on the
samples sorted by time: on `100 → 110 → 5 → 20` the increase is 30, and 30
needs the value it reset from.

**What a query sees is blocks and the head from one snapshot**, since the
compactor writes a block and removes what it packed in one transaction.

**Nothing scans every series.** Postings are in the first version, and finding
due work is an index over one value per series rather than one per sample.

**The format carries its own version, and a released one never moves.**
Codec bodies, group directories and schema histories have their own versions
and golden readers.

**Merging directories must not relocate payloads**: a directory keeps explicit
payload ids, and values and summaries are neither decoded nor recomputed.

