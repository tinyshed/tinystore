# A set of files as a cache (#64)

Status: draft, for the newcomer check. Answers
[#64](https://github.com/tinyshed/tinystore/issues/64).

## The problem

After #63 a cache of derived files lives in `files()` of a database opened
with `backup: false`. It still is not a cache:

- a file's term counts from its write, and a read does not renew it: a page
  read every day is thrown away and converted again 30 days after its first
  write, while a page nobody reads sits there for the full term;
- a set has no total size, only `maxFileSize` for one file, so on a small
  disk shared with other services nothing stops it from growing;
- two requests that miss the same key at once both convert it.

The issue's authors wrote their own table with `used_at` and an eviction
loop. Doing that once, in the engine, is the job of this book.

## Call site first

```ts
const cache = await store.database('cache', { backup: false })
const pages = cache.files('pages', { idle: '30d', maxSize: '512MiB' })

const page = await pages.getOrCreate(`${hash}.pdf`, async () => ({ data: await convert(doc), contentType: 'application/pdf' }))
return new Response(page.stream(), { headers: { etag: page.etag } })
```

```python
cache = await store.database("cache", backup=False)
pages = cache.files("pages", idle="30d", max_size="512MiB")

page = await pages.get_or_create(f"{hash}.pdf", lambda: Fill(convert(doc), content_type="application/pdf"))
```

```go
cache, err := sqldb.Open(ctx, store, "cache", sqldb.Backup(false))
pages, err := blobs.OpenFiles(cache, "pages", blobs.Idle(30*24*time.Hour), blobs.MaxSize(512<<20))

page, err := pages.GetOrCreate(ctx, hash+".pdf", func(ctx context.Context) (blobs.Fill, error) {
	pdf, err := convert(ctx, doc)
	return blobs.Fill{Data: pdf, ContentType: "application/pdf"}, err
})
```

```rust
let cache = store.database("cache").backup(false).open()?;
let pages = cache.files("pages").idle(Duration::from_hours(24 * 30)).max_size(512 << 20).open()?;

let page = pages.key(&format!("{hash}.pdf")).content_type("application/pdf").get_or_create(|| convert(&doc))?;
```

Three new words on the builder (`idle`, `maxSize`, `whenFull`) and one
new call (`getOrCreate`). Everything a program already does with a set of files, `get`,
ranges, ETags, `ServeContent`, works unchanged.

## 1. `idle`: a term from the last use

```ts
const pages = cache.files('pages', { idle: '30d' })
```

The word and the rule are kv's (`docs/guides/kv/expiry.md`), so a program
learns them once:

- `get` and `head` of a file renew its term. `head` counts because a
  conditional request answered `304` is a use. `list`, `usage` and the scrub
  renew nothing, so a page that lists the cache does not keep it alive.
- A renewal is written once a thirtieth of the term has passed since the last
  one, about once a day for 30 days, grouped with other writes. A read that
  finds less than a minute left renews before it answers.
- `ttl` and `idle` exclude each other on one set; a write's own `ttl` gives
  that file a fixed term, as in kv.
- A `read` token cannot open a set with `idle`: that open fails `permission`,
  as kv's does. A read on a node's copy sends its renewal home.

No new column for this: the renewal moves `expires`, and the expiry index and
the minute's maintenance work as they do now.

## 2. `maxSize`: a ceiling that evicts

```ts
const pages = cache.files('pages', { maxSize: '512MiB' })
```

- A write that takes the set past `maxSize` removes the files used least
  recently, in its own savepoint, until the set fits. A write never fails
  because the set is full.
- A file larger than `maxSize` cannot fit: its write fails `limit`, naming the
  ceiling. `maxFileSize` stays for a lower bound of one file.
- "Used" is the last write or renewal. On a set without `idle` a use is
  written at most once an hour, so a hot file read a thousand times an hour is
  one write; on a set with `idle` the renewal is the use.
- The size counted is `usage().size`, the sum of the files' sizes. A copy
  shares its bytes with its source and still counts twice: the ceiling is a
  bound on what the set lists, which the program can check against `usage()`,
  not a guess at the disk. Removing one copy frees nothing on disk until the
  other goes too; the book says so in the guide.
- One write evicts at most 10,000 files, enough for a 50 MiB write into a
  set of 5 KiB thumbnails. If that does not bring the set under
  `max(maxSize, its size before the write)`, the write fails `limit`, naming
  the ceiling, and rolls back with its evictions: nothing is lost to a write
  that did not land. So a write never fails because the set is full of large
  files; it can fail only when the set holds a great many small ones over a
  ceiling, after the ceiling was lowered, and then the minute's maintenance
  trims the set in as many batches as it takes, each its own commit, until
  it fits.
- An upload counts at its commit, not while its parts arrive.
### Which files go first

Plain LRU has one hole that hits this cache exactly: a crawler, an indexer or
a backup script that reads every lecture once makes every file look recent,
and the pages read every day go before the ones read once. So the order is
LRU with a head start for files people come back to, at LRU's cost. It is
a heuristic of this engine's, in the spirit of 2Q but not 2Q:

- each file keeps a rank, the time of its last use;
- a file used again after its first use ranks a day later than its last
  use;
- eviction removes the lowest rank first.

A pass that reads everything once leaves the cold files ranked at that pass,
and the files people come back to a day ahead of it, so they stay. The head
start is a day and not "forever": a file read twice a year ago goes before a
file read once this morning, so the protected files age out, which a plain
"read again goes last" order never does.

The rank is one column, `rank`, written by the same coarse write that records
a use, so it costs no write of its own. What it does not cover: a crawler that
passes twice gives every file it read twice the head start; a cache that
expects one sees it in `evictions`.

The order is approximate: a use is written at most once an hour, or once a
thirtieth of `idle`, so two files used within that window may go in either
order. The guide says "files read once go first, then the files used least
recently, to within an hour", never "the least recently read file".

Before it ships it is measured against plain LRU on the same traces, in a
research round: a Zipf mix of reads, the same with a crawler's pass through
every file, and a working set that shifts. If the day's head start does not
beat LRU's hit rate on the crawler trace and match it on the others, the
engine ships plain LRU with the same column.

There is no choice of policy. Nobody knows which to pick, every one would
need its own tests, and this one is right for a cache of derived files.

### A quota that refuses: `whenFull: 'refuse'`

```ts
const uploads = db.files('uploads', { maxSize: '500MiB', whenFull: 'refuse' })

await uploads.put(path, data) // past 500 MiB: limit, and nothing is removed
```

```python
uploads = db.files("uploads", max_size="500MiB", when_full="refuse")
```

```go
uploads, err := blobs.OpenFiles(db, "uploads", blobs.MaxSize(500<<20), blobs.WhenFull(blobs.Refuse))
```

```rust
let uploads = db.files("uploads").max_size(500 << 20).when_full(WhenFull::Refuse).open()?;
```

The same ceiling for files that must not go, a user's uploads: a write that
would take the set past `maxSize` fails `limit`, naming the ceiling and the
set's size, and removes nothing. A replace counts the difference, so writing
a file smaller than the one it replaces always lands; a copy counts its size;
a transaction's writes count each in its own savepoint. Expiry and deletes
free room as usual. A ceiling lowered below the set's size refuses what grows
the set and allows what shrinks it.

`whenFull` is `'evict'` by default and is stored with the ceiling and follows the same rule: the opener
writes it. A set of a user's files and a cache never share a set, so a set is
one or the other.

### The ceiling is the set's, not the opener's

`maxSize` is kept in `_tinystore_blobs_sets`. Otherwise one program with
512 MiB and another with none share a set that has no bound at all, and
`status --names` has no ceiling to print once every handle is closed.

- The first open with `maxSize` writes it, and that is the set's ceiling for
  every handle, in this process and in every other, from that commit on.
- An open without `maxSize` takes the stored one and evicts by it too.
- An open with the stored value writes nothing. An open with another value
  fails `conflict`, naming both: opening a handle never changes the policy of
  data already stored. Otherwise a rolling deploy, the old servers at 512 MiB
  and the new at 1 GiB, would move the ceiling with every open, and each move
  down would evict files for nothing.
- A ceiling changes by one call, which checks what it replaces:

```ts
await pages.setMaxSize('1GiB', { ifCurrent: '512MiB' }) // or { whenFull: 'refuse' } beside it
```

```python
await pages.set_max_size("1GiB", if_current="512MiB")
```

```go
err := pages.SetMaxSize(ctx, 1<<30, blobs.IfCurrent(512<<20))
```

```rust
pages.set_max_size(1 << 30).if_current(512 << 20).apply()?;
```

  A ceiling that is already the one asked for is a success that writes
  nothing, so every instance of a deploy may call it; another ceiling than
  `ifCurrent` fails `conflict`, so two deploys never silently undo each other.
  `'none'` removes it. A lower ceiling evicts at once, in batches, as a lowered
  one does. `tinystore files set-max-size` does the same from the command
  line.
- A deploy that raises the ceiling opens the set without `maxSize` and calls
  `setMaxSize` once at its start; the guide shows it.
- A `read` token writes no policy: its `setMaxSize`, and a first open that
  would write a ceiling, fail `permission`. Its reads record no use and
  renew nothing, as kv's do, so a dashboard reading the cache does not move
  its order.

| What                  | Where it lives           | Default                    |
|-----------------------|--------------------------|----------------------------|
| `ttl`, `idle`         | the handle that opens it | none: files never expire   |
| `maxFileSize`         | the handle that opens it | none                       |
| `maxSize`, `whenFull` | the set, in its file     | none; `'evict'` once given |

`ttl` and `idle` stay the opener's, as in kv: they set a term at a write or a
renewal, and a file keeps the term it was given. A ceiling is a bound on the
whole set, so it must hold whoever writes.

This was first "the opener writes it". The owner chose the conflict and an
explicit change, 2026-11-17: an open that can lower a ceiling is an open that
can evict, and a log line explains the loss without preventing it.

### What it costs in the file

- `_tinystore_blobs_files` gains `used integer` and `rank integer` (both
  null: `modified`), and an index `(set_id, coalesce(rank, modified))` that
  eviction walks from its start.
- `_tinystore_blobs_sets` gains `count`, `size`, `max_size` and `when_full`. `count` and
  `size` are kept by triggers on `files`, so that a write knows the total
  without a scan and every path that adds or removes a row (put, copy, rename,
  replace, clear, expiry, a transaction, a rollback) keeps it without code of
  its own. Tests cover each of those paths, and `tinystore verify` compares
  the counters with a `group by` and reports a difference.
- A migration, `0004` in blobs.db and `0002` in a database's files, adds them
  and fills the totals with one `group by`. A release before this one refuses
  the file at its open (the `format-change` skill), so no older writer goes
  past a ceiling it cannot read.

## 3. `getOrCreate`: compute a miss once

```ts
const page = await pages.getOrCreate(key, async () => ({ data: await convert(doc), contentType: 'application/pdf' }))
```

`getOrCreate` returns the file at the key. On a miss it runs the function, writes
what it returned and returns that; every other `getOrCreate` of that key meanwhile,
in this process or through the server, waits and gets the same file instead
of running its own. It works on any set, with or without `idle` and
`maxSize`: a report generated once for many readers is the same call.

### The claim

A miss takes a claim, a row `_tinystore_blobs_filling (set_id, path, owner,
until)` in the set's file, so it holds across processes and over the wire
without kv. The claim has a lease of 30 seconds, and the store renews it every
10 seconds while the function runs: in this process from the store's timer,
over the wire from the server for as long as the call is pending on a live
connection. A conversion that takes ten minutes keeps its claim; only a dead
process or a dropped connection loses it.

### The fence

The result lands only if, at its commit, the claim still names this run and
the path is still empty: one statement checks the claim's `owner` and creates
the file. A run that lost its claim writes nothing, even onto an empty path,
so a stale run never wins over the run that holds the key now. For a function
that is not deterministic, the file at the key is always the work of the
claim that held it at the commit.

| Case                                           | What happens                                                                                                                                    |
|------------------------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------------|
| A's lease ends while A still runs; B claims    | A's result is dropped, whether B finished or not; A's callers wait for B's                                                                      |
| a `put` of the key while a run goes            | the `put` wins and ends the claim; the run's callers get the `put`'s file                                                                       |
| a `delete` of the key while a run goes         | the delete ends the claim; the run's result is dropped and its callers run again, one of them, since a delete says what was being made is stale |
| expiry or eviction of the key while a run goes | there is no file yet, so nothing changes                                                                                                        |
| the function fails                             | its caller and every waiter then get that error; the next call runs it                                                                          |
| a waiter's own timeout or cancel               | it stops waiting; the run it waited on goes on                                                                                                  |
| the process dies mid-run                       | its lease ends within 30 s and the next caller runs it                                                                                          |

So the promise is not "the function runs exactly once": after a lost lease a
second run is possible. The promise is that while claims hold, it runs once,
and that the file at the key is the result of the run that held the key.

### What the function gives and how long it may run

- The function returns what `put` takes: bytes, a stream, or a file's path,
  with `contentType` and `meta`. A conversion of 500 MiB streams to disk and
  never sits in memory whole.
- A claim is renewed for 10 minutes at most, `timeout` to give another. A
  function still running then loses its claim, and the next caller may run
  its own; only the run holding the claim lands, by the fence. Nothing cancels the
  function: the store cannot stop a program's code.
- A function's failure is the answer of every caller waiting on that run, so
  one bad document is one conversion, not one per waiter in turn. The next
  `getOrCreate` after it runs again.
- A result that cannot be stored, past `maxFileSize` or a refusing ceiling,
  fails `limit` for every waiter, and the bytes are dropped.
- Over the wire the claim is the connection's, as a lock's lease is: a closed
  connection drops it at once, and a silent one by the wire's own bound.

A key names what made the file: `${hash}.v2.pdf` after a new converter, or
the cache serves the old pages until their term ends. The guide says so.

### Built second

`getOrCreate` is a feature of its own, with its own tests of concurrency: two
processes, a run longer than the lease, a server restarted mid-fill, a client
dropped mid-fill. It lands as a second slice after `idle` and `maxSize`, and
may wait for the next release if those tests are not done.

## 4. Seeing it work

- `usage()` gains `maxSize` and `evictions`, the files the ceiling removed since
  the store opened: `{ count, size, maxSize, evictions }`. Zero `evictions` with a
  full set says the ceiling is right; a fast-growing one says it is low.
- The store's own metrics gain `tinystore_files_evicted_total{set}` and
  `tinystore_files_bytes{set}`, so a dashboard plots the cache without a
  program reading `usage()`.
- `tinystore status --names` prints a set's files, size and ceiling:
  `pages  12 418 files  498 MiB / 512 MiB`.
- `getOrCreate` counts what it saved, in the second slice:
  `tinystore_files_get_or_create_total{set, outcome}`, where `outcome` is
  `hit` (the file was there), `run` (this call ran the function), `wait` (it
  joined a run another call held, the conversions saved) and `failed`. One
  series a set and outcome, so `hit + wait` over `run` is the cache's worth.
- The command line and the MCP tools never renew a file nor record a use: a
  look at the cache from outside does not change what it keeps.

## 5. `trim`: free room now

```ts
const { evictions, freed } = await pages.trim({ to: '300MiB' }) // { evictions: 184, freed: 220_000_000 }
```

```python
trimmed = await pages.trim(to="300MiB")  # Trim(evictions=184, freed=220000000)
```

```go
trimmed, err := pages.Trim(ctx, 300<<20) // blobs.Trim{Evictions, Freed}
```

```rust
let trimmed = pages.trim(300 << 20)?; // Trim { evictions, freed }
```

Removes files in the eviction's order until the set's size is at most `to`,
and leaves the ceiling where it was: a program about to need room, or an
operator who wants it back, frees it once without changing the policy. It
runs in batches of 10,000, each its own commit, so a trim of a million files
never holds the writer long; `freed` is the files' listed sizes, as `usage`
counts them. A set without a ceiling trims too, by the same order.

On a set whose ceiling refuses, `whenFull: 'refuse'`, `trim` fails
`invalid`: those files are a user's, and nothing removes them by rank. A
`read` token's `trim` fails `permission`. `tinystore files trim pages
--to 300MiB` is the same call.


## Not in this book

- `peek(path)`, a `head` that renews nothing: what observes a cache from
  outside, the command line, MCP and a `read` token, already renews nothing,
  and a program checks a file without keeping it alive through `list` of its
  folder. A second verb for one path waits for a case those do not cover.
- Stale-while-revalidate, `getOrCreate(key, fn, { staleFor: '1h' })`: a
  stale file answered at once while a new one is made. It needs rules for the
  refresh in the background, its failures and the swap; a later book.

- `store.files(name, { backup: false })` without a database: the folder is
  the whole rule of #63, and blobs.db is in every backup. A program writes the
  one extra line.
- A choice of eviction policy (LFU, FIFO, by size, ARC): one good order, read
  once first, then least recently used.
- A ceiling over the whole store: a store holds files that must not go beside
  caches, so it would either delete a user's upload for a thumbnail or refuse
  the upload because the thumbnails are full. A ceiling shared by several
  kinds of cache is one set with a folder each, `pages/` and `thumbs/`.
- A pinned file that never evicts: a file that must stay belongs in a set
  without a ceiling.
- `keepFree`, "keep 5 GiB free on the disk": a policy of a disk shared with
  other processes, with races of its own, not a bound of one set. Later.
- Bounding the bytes on disk instead of the listed size: it would need the
  shared contents counted once per set, a cost on every copy.

## Contracts

| Id      | What it promises                                                                                              |
|---------|---------------------------------------------------------------------------------------------------------------|
| BLOB-17 | an idle file lives its term from its last `get` or `head`, and `list` renews nothing                          |
| BLOB-18 | a write past `maxSize` removes the lowest rank first: the last use, a day later for a file used again         |
| BLOB-19 | a write commits only leaving the set at most `max(maxSize, its size before)`, or is `limit`                   |
| BLOB-20 | `maxSize` is the set's, kept in its file; an open with another fails `conflict`; only `setMaxSize` changes it |
| BLOB-21 | concurrent `getOrCreate`s of one key run the function once while its claim holds                              |
| BLOB-22 | a `getOrCreate`'s result lands only while its claim holds the key, and only on an empty path                  |
| BLOB-23 | with `whenFull: 'refuse'`, a write past `maxSize` fails `limit` and removes nothing                           |
| BLOB-24 | `trim` leaves the set at most `to` in the eviction's order, never on a refusing set                           |

## Newcomer round, 2026-11-17

Three Haiku agents with no context: bare call sites, a blind choice of names,
and a free review probing the hard cases.

| Found                                                        | Change                                                                    |
|--------------------------------------------------------------|---------------------------------------------------------------------------|
| `fill` read as "write"; both name checks hesitated           | `getOrCreate`, Python `get_or_create`, Go `GetOrCreate`                   |
| `evict: false` read as "no limit, let it grow"               | `whenFull: 'refuse'`, default `'evict'`; Go `blobs.WhenFull(...)`         |
| `evicted` read as a yes or no                                | `evictions`                                                               |
| 2Q never ages: a file read twice a year ago outranks today's | a rank: the last use, a day later for a file used again                   |
| a read token could write a ceiling                           | its open with another policy fails `permission`; its reads record nothing |
| an open writes the ceiling on every request                  | it writes only a value that differs                                       |
| 1000 evictions fail a 10 MiB write into a set of 5 KiB files | 10,000; maintenance trims in as many batches as it takes                  |
| a bad document converts once per waiter in turn              | a failure answers every waiter of that run                                |
| a hung function holds its key for good                       | a claim renews for 10 minutes, `timeout` for another                      |
| a 500 MiB result in memory                                   | the function returns what `put` takes, a stream among them                |
| which options are stored and which are the opener's          | a table of both, with defaults                                            |

Already true of the engine, so no change: a write's evictions remove bytes
only after its commit, since a content's file goes once no row names it; a
read holds its file open, and a removal leaves it reading on.

Kept, against the review: the ceiling counts listed sizes, not unique bytes
on disk (copies count twice, an upload counts at its commit); `keepFree`
waits; `head` and a `304` renew an idle file and count as a use.

## Decided

1. `head` renews an idle file: a `304` is a use.
2. `keepFree` waits for a later book.
3. The call is `getOrCreate` (was `fill`; both newcomers hesitated on it).
4. `maxSize` is stored in the set; an open with another value fails `conflict`; `setMaxSize(size, { ifCurrent })` changes it (owner, 2026-11-17).
5. A write that cannot fit within 10,000 evictions fails `limit` and rolls back.
6. `getOrCreate` is the second slice.
7. Eviction ranks by last use, a file used again a day ahead: no choice of policy.
8. `whenFull: 'refuse'` makes the ceiling a quota that refuses (was `evict: false`, read as "no limit").
9. No ceiling over the whole store.
10. A `getOrCreate` lands only while its claim names it; a `delete` ends the claim and its callers run again.
11. The rank is measured against plain LRU before it ships.
12. `trim({ to })` frees room now by the eviction's order; refused on a refusing set.
13. `getOrCreate` counts hit, run, wait and failed in the store's metrics.
14. No `peek`; stale-while-revalidate waits for a later book.
