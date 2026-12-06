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

const page = await pages.fill(`${hash}.pdf`, async () => ({ data: await convert(doc), contentType: 'application/pdf' }))
return new Response(page.stream(), { headers: { etag: page.etag } })
```

```python
cache = await store.database("cache", backup=False)
pages = cache.files("pages", idle="30d", max_size="512MiB")

page = await pages.fill(f"{hash}.pdf", lambda: Fill(convert(doc), content_type="application/pdf"))
```

```go
cache, err := sqldb.Open(ctx, store, "cache", sqldb.Backup(false))
pages, err := blobs.OpenFiles(cache, "pages", blobs.Idle(30*24*time.Hour), blobs.MaxSize(512<<20))

page, err := pages.Fill(ctx, hash+".pdf", func(ctx context.Context) (blobs.Fill, error) {
	pdf, err := convert(ctx, doc)
	return blobs.Fill{Data: pdf, ContentType: "application/pdf"}, err
})
```

```rust
let cache = store.database("cache").backup(false).open()?;
let pages = cache.files("pages").idle(Duration::from_hours(24 * 30)).max_size(512 << 20).open()?;

let page = pages.key(&format!("{hash}.pdf")).content_type("application/pdf").fill(|| convert(&doc))?;
```

Three new words on the builder (`idle`, `maxSize`, `evict`) and one new
call (`fill`). Everything a program already does with a set of files, `get`,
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
- One write evicts at most 1000 files. If that does not bring the set under
  `max(maxSize, its size before the write)`, the write fails `limit`, naming
  the ceiling, and rolls back with its evictions: nothing is lost to a write
  that did not land. So a write never fails because the set is full of large
  files; it can fail only when the set holds a great many small ones over a
  ceiling, after the ceiling was lowered, and then the minute's maintenance
  trims the set a batch at a time until it fits.
- An upload counts at its commit, not while its parts arrive.
### Which files go first

Plain LRU has one hole that hits this cache exactly: a crawler, an indexer or
a backup script that reads every lecture once makes every file look recent,
and the pages read every day go before the ones read once. So the order is
LRU in two queues, as 2Q and SIEVE do it, at LRU's cost:

1. files read once since they were written go first, oldest use first;
2. then files read again, oldest use first.

A file read again moves to the second queue. It is one flag, `again`, set by
the same coarse write that records a use, so it costs no write of its own. A
pass that reads everything once leaves every file in the first queue, and the
files people come back to stay.

The order is approximate: a use is written at most once an hour, or once a
thirtieth of `idle`, so two files used within that window may go in either
order. The guide says "files read once go first, then the files used least
recently, to within an hour", never "the least recently read file".

There is no choice of policy. Nobody knows which to pick, every one would
need its own tests, and this one is right for a cache of derived files.

### A quota that refuses: `evict: false`

```ts
const uploads = db.files('uploads', { maxSize: '500MiB', evict: false })

await uploads.put(path, data) // past 500 MiB: limit, and nothing is removed
```

```python
uploads = db.files("uploads", max_size="500MiB", evict=False)
```

```go
uploads, err := blobs.OpenFiles(db, "uploads", blobs.MaxSize(500<<20), blobs.NoEvict())
```

```rust
let uploads = db.files("uploads").max_size(500 << 20).evict(false).open()?;
```

The same ceiling for files that must not go, a user's uploads: a write that
would take the set past `maxSize` fails `limit`, naming the ceiling and the
set's size, and removes nothing. A replace counts the difference, so writing
a file smaller than the one it replaces always lands; a copy counts its size;
a transaction's writes count each in its own savepoint. Expiry and deletes
free room as usual. A ceiling lowered below the set's size refuses what grows
the set and allows what shrinks it.

`evict` is stored with the ceiling and follows the same rule: the opener
writes it. A set of a user's files and a cache never share a set, so a set is
one or the other.

### The ceiling is the set's, not the opener's

`maxSize` is kept in `_tinystore_blobs_sets`. Otherwise one program with
512 MiB and another with none share a set that has no bound at all, and
`status --names` has no ceiling to print once every handle is closed.

- An open with `maxSize` writes it, and that is the set's ceiling for every
  handle, in this process and in every other, from that commit on.
- An open without `maxSize` takes the stored one and evicts by it too.
- An open with a different `maxSize` changes it, and the store logs the
  change once: a program that redeploys with a new ceiling needs no other
  step. Two programs that keep giving different values move it back and forth;
  the log line is how one finds out.
- `maxSize: 'none'` (Go `blobs.NoMaxSize()`, Rust `.no_max_size()`) removes
  it.

GPT proposed failing `invalid` on a different value. I chose "the opener
writes it": changing a ceiling is a deploy, and a refusal would make every
deploy that raises the limit a two-step dance with an operation of its own.

### What it costs in the file

- `_tinystore_blobs_files` gains `used integer` (null: `modified`) and
  `again integer not null default 0`, and an index `(set_id, again,
  coalesce(used, modified))` that eviction walks from its start.
- `_tinystore_blobs_sets` gains `count`, `size`, `max_size` and `evict`. `count` and
  `size` are kept by triggers on `files`, so that a write knows the total
  without a scan and every path that adds or removes a row (put, copy, rename,
  replace, clear, expiry, a transaction, a rollback) keeps it without code of
  its own. Tests cover each of those paths, and `tinystore verify` compares
  the counters with a `group by` and reports a difference.
- A migration, `0004` in blobs.db and `0002` in a database's files, adds them
  and fills the totals with one `group by`. A release before this one refuses
  the file at its open (the `format-change` skill), so no older writer goes
  past a ceiling it cannot read.

## 3. `fill`: compute a miss once

```ts
const page = await pages.fill(key, async () => ({ data: await convert(doc), contentType: 'application/pdf' }))
```

`fill` returns the file at the key. On a miss it runs the function, writes
what it returned and returns that; every other `fill` of that key meanwhile,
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

The function's result is written as a create: it lands only if the path is
still empty at that commit. That one rule is the fence, and it covers each
race without a generation number:

| Case                                                       | What happens                                                            |
|------------------------------------------------------------|-------------------------------------------------------------------------|
| A's lease ends while A still runs; B claims, fills, writes | A's create finds B's file: A drops its bytes and returns B's file       |
| a `put` of the key while a `fill` runs                     | the `put` wins; the `fill`'s create finds it and returns it             |
| a `delete`, `expire` or eviction of the key during a fill  | nothing is there at the commit, so the `fill` writes                    |
| the function fails                                         | its caller gets the error; one waiter takes the claim and runs it again |
| a waiter's own timeout or cancel                           | it stops waiting; the run it waited on goes on                          |
| the process dies mid-fill                                  | its lease ends within 30 s and the next caller fills                    |

So the promise is not "the function runs exactly once": after a lost lease a
second run is possible. The promise is that while claims hold, it runs once,
and that whatever runs, the file at the key is one whole result, never a
stale run's bytes over a newer one.

### Built second

`fill` is a feature of its own, with its own tests of concurrency: two
processes, a run longer than the lease, a server restarted mid-fill, a client
dropped mid-fill. It lands as a second slice after `idle` and `maxSize`, and
may wait for the next release if those tests are not done.

## 4. Seeing it work

- `usage()` gains `maxSize` and `evicted`, the files the ceiling removed since
  the store opened: `{ count, size, maxSize, evicted }`. Zero `evicted` with a
  full set says the ceiling is right; a fast-growing one says it is low.
- The store's own metrics gain `tinystore_files_evicted_total{set}` and
  `tinystore_files_bytes{set}`, so a dashboard plots the cache without a
  program reading `usage()`.
- `tinystore status --names` prints a set's files, size and ceiling:
  `pages  12 418 files  498 MiB / 512 MiB`.

## Not in this book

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

| Id      | What it promises                                                                                           |
|---------|------------------------------------------------------------------------------------------------------------|
| BLOB-17 | an idle file lives its term from its last `get` or `head`, and `list` renews nothing                       |
| BLOB-18 | a write past `maxSize` removes files read once before files read again, each the least recently used first |
| BLOB-19 | a write commits only leaving the set at most `max(maxSize, its size before)`, or is `limit`                |
| BLOB-20 | `maxSize` is the set's, kept in its file, for every handle and process                                     |
| BLOB-21 | concurrent `fill`s of one key run the function once while its claim holds                                  |
| BLOB-22 | a `fill`'s result lands only on an empty path, so no stale run overwrites a newer file                     |
| BLOB-23 | with `evict: false`, a write past `maxSize` fails `limit` and removes nothing                              |

## Decided

1. `head` renews an idle file: a `304` is a use.
2. `keepFree` waits for a later book.
3. The call is `fill`.
4. `maxSize` is stored in the set; the opener writes it.
5. A write that cannot fit within 1000 evictions fails `limit` and rolls back.
6. `fill` is the second slice.
7. Eviction takes files read once first: no choice of policy.
8. `evict: false` makes the ceiling a quota that refuses.
9. No ceiling over the whole store.
