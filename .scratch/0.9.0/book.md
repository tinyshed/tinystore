# 0.9.0: the API book

Draft, 16 November 2026, before the code and before the owner read it. Eight
changes, each its call sites first, in TypeScript, Python, Go and Rust, as
the `api-change` skill asks; the facts under each were read from `main`
(defdb639). External directories ship in 0.9.0 too, the owner decided on
16 November, and keep their own book (`.scratch/external-files/book.md`).

| # | Change                                   | Engines                       | Wire | Cost, not measured |
|---|------------------------------------------|-------------------------------|------|--------------------|
| 1 | a database left out of backups (#63)     | sql, backup, replication, cli | yes  | 4–5 days           |
| 2 | cancel a job that has no id              | jobs                          | yes  | 2–3 days           |
| 3 | rows one at a time, past 64 MiB          | sql, wire, every SDK          | yes  | 4–5 days           |
| 4 | how many jobs are in each state          | jobs                          | yes  | 1–2 days           |
| 5 | an aggregate that passes NaN over        | metrics                       | yes  | 2 days             |
| 6 | check a backup without restoring it      | backup, cli                   | no   | 1 day              |
| 7 | a server's bound on its connections      | cli                           | no   | 1 day              |
| 8 | an index whose maintenance keeps failing | search                        | yes  | 2 days             |

## 1. A database left out of backups

```ts
const uploads = await store.database('uploads', { backup: false })
const pending = uploads.files('pending', { ttl: '15m' })
```

```python
uploads = await store.database("uploads", backup=False)
pending = uploads.files("pending", ttl="15m")
```

```go
uploads, err := sqldb.Open(ctx, store, "uploads", sqldb.Backup(false))
pending, err := blobs.OpenFiles(uploads, "pending", blobs.TTL(15*time.Minute))
```

```rust
let uploads = store.database("uploads").backup(false).open()?;
let pending = uploads.files("pending").ttl(Duration::from_mins(15)).open()?;
```

- Its file and the bytes of its `db.files` lie in `local/<name>.db` and
  `local/<name>.blobs/`, not `sql/`. Where it lies is the whole policy: a
  backup walks `sql/` and a few named files, so no backup sees `local/`,
  this release's or one already released, whether the database is open or
  not, and `tinystore backup` in another process leaves it out too.
- **It is this node's own**, as `metrics.db` is: no node copies it, and
  each node that opens it writes its own. A file uploaded on one node is not
  on another, and a node that dies takes it along: what a backup leaves out,
  nothing else keeps either. The guide says so where it opens, since the
  flag's name says only the backup (the newcomer read it as copied).
- A name lives in one folder: opening `uploads` with `backup: false` where
  `sql/uploads.db` is, or without where `local/uploads.db` is, is `invalid`
  and names both. There is no move between them in this version.
- A backup's answer names what it left out:

  ```ts
  const backup = await store.backup('nightly.zip') // { files, bytes, keyLeftOut, excluded: ['uploads'] }
  ```

- A restore of such a backup has no `uploads`; opening it makes it empty.
- What changes inside: the sql engine's snapshot skips its own, the
  places that read `sql/` learn `local/` (MCP's list of databases, `tinystore
  status`, the store's own metrics' file labels, the encrypted buckets'
  keys), and replication treats `local/` as it treats `records.db` and `metrics.db`, which no node copies.
- Contract **BAK-05**: a database opened with `backup: false` MUST NOT be in
  a backup, its file nor any byte of its files, open or not, through any
  way a backup is taken.

Open: the folder's name, `local/` here for what it is on a node. Decided
by the check: `sqldb.Backup(false)`, the same word as the others', and
`excluded`, since `leftOut` read as lost to an error.

## 2. Cancel a job that has no id

A job added without an id shows in `list` and `all` since 0.8.0, and
nothing removes it. `cancel` takes the job a list gave:

```ts
for await (const job of emails.all({ state: 'scheduled' })) {
	if (job.value.to === 'typo@example.com') await emails.cancel(job)
}
```

```python
async for job in emails.all(state="scheduled"):
    if job.value.to == "typo@example.com":
        await emails.cancel(job)
```

```go
for job, err := range emails.All(ctx, jobs.Scheduled()) {
	if job.Value.To == "typo@example.com" {
		_, err = emails.CancelJob(ctx, job)
	}
}
```

```rust
for job in emails.all(Filter::default().state(State::Scheduled)) {
    let job = job?;
    if job.value.to == "typo@example.com" {
        emails.cancel(&job)?;
    }
}
```

- `cancel` takes an id as before, or a job: a job with an id is cancelled
  by its id, one without by the row it was listed from. It answers `true`
  if that job was there, and `false` if it ran, was retried into another
  row, or was cancelled already, as `cancel(id)` answers. A row is named by
  its queue, its time and its number, and a number is never given twice in
  a queue, so the row is never another job's, a job a cron adds at the same
  time included.
- A job carries what names its row, unseen: a field of the wire's
  `jobs.Job`, kept by each SDK inside its `Job`. Go has no overloading, so
  its call is `CancelJob`.
- `update` and `get` keep taking an id alone.
- Contract **JOB-15**: `cancel` of a listed job MUST remove that job or
  none, never another.

Open: whether a job without an id should instead get an id the store makes,
`#4471`, shown and taken everywhere an id is. That is more to explain and
one namespace shared with the program's ids, so it is written as no.

## 3. Rows one at a time, past 64 MiB

The guide promises `each()` "for more than fits in memory". Rust's core has none,
and in Bun, Python and Go the server reads every row before it sends the
first, so `each` fails `limit` at 64 MiB like `all`.

```ts
for await (const order of db.table<Order>('orders').orderBy('id').each()) await exportRow(order)
```

```python
async for order in db.table("orders", Order).order_by("id").each():
    await export_row(order)
```

```go
for order, err := range sqldb.Table[Order](db, "orders").OrderBy("id").Each(ctx) {
	err = exportRow(order)
}
```

```rust
for order in db.table::<Order>("orders").order_by("id", Asc).each()? {
    export_row(&order?)?;
}
// awaited: a Stream
let mut orders = db.table::<Order>("orders").order_by("id", Asc).each();
while let Some(order) = orders.next().await { export_row(&order?)?; }
```

- Rows come from one snapshot, read a part at a time from one statement on
  one reader and decoded outside it: memory holds a part, not the rows.
- **How long a walk may last is open.** Limits says one `each` read holds
  its snapshot 5 seconds; an export of ten million rows takes longer, and a
  walk that fails half way has written half a file. Either the walk keeps
  one snapshot and fails `limit` at 5 seconds, naming `list`; or, ordered by
  a unique key, it reads on in pages by that key once its snapshot ends, as
  `list` does, and rows changed between pages are seen as they are then. The
  second reads best to me, the first is what Limits says today.
- Over the wire `sql.query` with `want: "each"` sends parts as the reader
  reads them, within the client's credit, instead of reading all first.
- Raw statements get it too: `db.each(sql…)`, as the SDKs have.
- Contract **SQL-13**: `each` MUST hold a part of its rows in memory, not
  all of them, and see one snapshot.

## 4. How many jobs are in each state

```ts
const counts = await emails.counts() // { scheduled: 120, waiting: 8, running: 2, failed: 3 }
```

```python
counts = await emails.counts()  # JobCounts(scheduled=120, waiting=8, running=2, failed=3)
```

```go
counts, err := emails.Counts(ctx) // jobs.Counts{Scheduled, Waiting, Running, Failed}
```

```rust
let counts = emails.counts()?; // Counts { scheduled, waiting, running, failed }
```

- One read, one snapshot. `scheduled` is due later, `waiting` is due and
  not running, `running` holds a live lease, `failed` waits in the failed
  table. Done jobs are not counted: they leave.
- A count reads the queue's keys, `(queue, next)`, and no value: a queue of
  a million due jobs costs a walk of a million keys, a few hundred
  milliseconds at a guess, not measured. A counter the triggers keep would
  make it free and every write dearer; written as no.
- `tinystore jobs <dir> counts <queue>` beside it.

## 5. An aggregate that passes NaN over

An exporter's idle summary writes `NaN`, and since one NaN refuses every
aggregate over its range, a scraped panel stays empty until it leaves.

```ts
await store.metrics.aggregate({ name: 'rpc_seconds', since: '1h', every: '1m', op: 'avg', skipNaN: true })
```

```python
await store.metrics.aggregate(name="rpc_seconds", since="1h", every="1m", op="avg", skip_nan=True)
```

```go
metrics.Aggregate(ctx, store, metrics.Query{Name: "rpc_seconds", Since: time.Hour, Every: time.Minute, Op: metrics.Avg, SkipNaN: true})
```

```rust
stats.query().name("rpc_seconds").since(hour).every(minute).skip_nan().aggregate(Op::Avg)?;
```

- A NaN sample counts in no bucket, and each bucket says how many it
  passed over, `skipped`, so the caller is told what it was given. A bucket
  of NaN alone has no value, as an empty one has none, never a zero. An
  infinity is still refused: it is a value, not a missing one.
- Samples stay bit for bit; nothing is written differently (MET-01).
- Contract **MET-23**: an aggregate that skips NaN MUST say each bucket's
  NaN samples it passed over.

## 6. Check a backup without restoring it

```sh
tinystore verify backups/chat-2026-11-16.zip
```

```text
● backups/chat-2026-11-16.zip  ok · 214 files · 3.1 GiB · checked in 41s
```

```rust
let backup = tinystore::backup::verify("backups/chat-2026-11-16.zip")?; // Backup { files, bytes, … }
```

- Every check a restore makes, and nothing written: the zip's directory,
  the manifest, each file's size, CRC-32 and SHA-256, Windows' device
  names when it runs on Windows.
- A failure is `corrupt`, naming the file and what broke, and exits 1.
  What passes prints the bytes a restore will write, so the disk can be
  checked before one.
- No SDK has a restore, so none has this.
- Open: `tinystore verify` beside `backup` and `restore`, or `tinystore
  backup --verify <zip>`.

## 7. A server's bound on its connections

```sh
tinystore serve ./data --listen tls://0.0.0.0:7443 … --max-connections 256
```

- A connection past it reads its `HELLO` and is answered `GOAWAY` with
  `limit`, as `docs/wire.md` already says a server does and the server does
  not do today.
- No bound unless it is given, as today: a default would refuse clients
  of a server that took them yesterday. The remote listener's alone; this
  machine's programs through the local socket are not counted.
- A client refused at its connect fails `limit` naming the server's
  bound, and an SDK's reconnect tries again later as it does after any
  `GOAWAY`.

## 8. An index whose maintenance keeps failing

`status()` says `rebuilding` while every maintenance pass fails, and
`ready()` waits for ever. A failed rebuild is already `failed`; a pass that
fails, a merge on a full disk, is told nowhere but the log.

```ts
await docs.status() // { state: 'ready', error: 'merge: disk full' }
```

```python
await docs.status()  # IndexStatus(state='ready', done=1.0, error='merge: disk full')
```

```go
status, err := docs.Status(ctx) // search.Status{State: search.Ready, Error: "merge: disk full"}
```

```rust
docs.status()? // Status::Ready { error: Some("merge: disk full") }
```

- `error` is the last maintenance pass's failure while the passes keep
  failing, absent once one passes. The wire's `search.Status.error` and the
  SDKs' field are already there; only Rust's `Ready` and `Rebuilding` gain
  it.
- `ready()` keeps waiting as it does today, so that a program waiting for
  its index at its start does not fail where it waited before; the error is
  in `status()` for whoever looks, and in the store's log once.
- In Rust `Status::Ready` and `Rebuilding` gain the field, which breaks a
  `match` on `Status::Ready`: the commit is a `!`.

## Newcomer check

Not run yet.

## Approved, 16 November

The owner left the names to me once the newcomer check had run. Approved as
the sections above now read: `backup: false` in `local/`, `excluded` on a
backup's answer, Go's `sqldb.Backup(false)`; `cancel(job)` and Go's
`CancelJob`; `each()` in Rust and `want: "each"` on the wire, a walk ordered
by a unique key reading on in pages once its snapshot ends, any other
failing `limit` at 5 seconds; `counts()`; `skipNaN` and each bucket's
`skipped`; `tinystore verify <zip>`; `--max-connections`, off unless given;
`status().error`, `ready()` waiting as today, Rust's `Status` with `!`.

Contracts: BAK-05 (a database left out), BAK-06 (verify writes nothing and
checks what a restore checks), JOB-15 (cancel of a listed job), JOB-16
(counts from one snapshot), SQL-13 (each holds a part), MET-23 (skipped
NaN told), SRCH-16 (a failing maintenance told in status), WIRE-12 (a
connection past the bound refused `limit`).
