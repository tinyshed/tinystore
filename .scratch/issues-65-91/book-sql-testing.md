# #69, #70, #89: sql and testing, the API book

Draft, 19 November 2026, before the code and before the owner read it. The
facts under each change were read from `main` at 42ae041d; nothing here was
run, so a claim about what a call prints is read from its code, not seen.

| #   | Change                                                    | Engines                  | Wire | Cost, not measured | Bug or feature |
|-----|-----------------------------------------------------------|--------------------------|------|--------------------|----------------|
| 69  | a read in a transaction carries what it carries outside   | sql, wire, every SDK     | yes  | 2 days             | bug            |
| 70a | `upsert` of a list of rows, one statement                 | sql, every SDK           | no   | 1–1.5 days         | feature        |
| 70b | `update` left out: every column the row names but the key | sql, every SDK           | no   | in 70a             | feature        |
| 70c | an upsert without `update`: InvalidError, not TypeError   | Bun SDK                  | no   | in 70a             | bug            |
| 89a | a store in a temporary directory, removed when it closes  | store, every SDK         | no   | 2 days             | feature        |
| 89b | a test clock for an embedded store                        | store, pipe, every SDK   | yes  | 1 day              | feature        |
| 89c | `private` and `embedded` together dropped the clock (Bun) | Bun SDK                  | no   | in 89b             | bug            |
| 89d | one `ingest` takes what one Prometheus text takes         | metrics, wire, every SDK | yes  | 2 days             | feature        |

## 69. A read in a transaction carries what it carries outside

### What is true today

- The Rust core has no such bound. `Tx::all` reads through `run::write`
  (`crates/tinystore/src/sql/tx.rs:66`) with the same 64 MiB of a call's rows
  (`limits::ROWS_BYTES`) that `Database::all` has. A Rust program reads
  7,000 submissions inside `db.tx` without trouble.
- The bound is the wire's. `answer` in `crates/tinystore/src/wire/sql.rs:947`
  cuts the rows into parts of half a message (`row_parts(rows, max_body / 2)`)
  and refuses when there are two or more, since `sql.TxAnswer` is one DATA a
  call (`protocol/sql.wire`, `sql.tx` is `exchange sql.TxAnswer for
  sql.TxCall`). The agreed max body is the smallest of the server's 4 MiB,
  the client's and its 2 MiB stream credit
  (`wire/session/intake.rs:120`), so the bound is **1 MiB** of rows in a
  transaction, against 64 MiB outside one. The embedded store speaks the same
  session through the pipe, so `embedded: true` meets it too. The issue's
  repro (20,000 rows of 200 bytes, 4 MB) is past it; it is right.
- It is a bug, three ways. The docs promise 64 MiB for `all` and say nothing
  of 1 MiB in a transaction (`docs/handbook/production/limits.md`, SQL
  table; `docs/guides/sql/writes.md:279`). The error names `answer bytes`
  with a bound of 1,048,576, while the limits table says `ANSWER_BYTES` is
  2 MiB. And its advice, "read them outside the transaction", is the advice
  that loses a write: the issue's `course-works.ts` took it.
- Why the bound exists: an answer in a transaction must fit the client's
  credit, and the exchange has room for one answer a call. Nothing in the
  invariants needs it. The transaction holds the writer for five seconds at
  most (`sql/tx.rs:14`), and that bound stays.

### The call sites

Nothing changes in what a program writes; `all` inside a transaction reads
what it reads outside:

```ts
await db.tx(async tx => {
	const stored = await tx.all<Work>`select * from works where course = ${course}` // 7,000 rows
	const changed = diff(stored, fromMoodle)
	await tx.table<Work>('works').upsert(changed, { conflict: 'id' })
})
```

```python
async def sync(tx: tinystore.SqlTx) -> None:
    stored = await tx.all(Work, "select * from works where course = ?", course)
    await tx.table("works", Work).upsert(diff(stored, from_moodle), conflict="id")

await db.tx(sync)
```

```go
err := db.Tx(ctx, func(tx *sqldb.Tx) error {
	stored, err := sqldb.All[Work](ctx, tx, `select * from works where course = ?`, course)
	if err != nil {
		return err
	}
	_, err = sqldb.OpenTable[Work](tx, "works").UpsertMany(ctx, diff(stored, fromMoodle), sqldb.Conflict("id"))
	return err
})
```

```rust
db.tx(|tx| {
    let stored: Vec<Work> = tx.all(sql!("select * from works where course = ?", course))?;
    tx.table::<Work>("works").upsert_all(&diff(&stored, &from_moodle), Upsert::on(["id"]))?;
    Ok(())
})?;
```

### The semantics

- Wire: `sql.TxCall` takes `7 parts: bool`, "the client reads rows in several
  answers"; `sql.TxAnswer` takes `5 more: bool`, "rows of the same call follow
  in the next answer". With `parts`, the server sends each part of
  `row_parts` as its own `TxAnswer`, `more` set on all but the last, each
  within the client's credit (`send` already waits for it, up to the
  transaction's deadline). The client joins them into one answer.
- A client that does not send `parts`, any SDK of 0.10.0 or before, gets
  today's refusal, its words changed: "rows past what one answer of this
  client carries, 1 MiB: a client of 0.11 reads them whole". Never "read them
  outside the transaction".
- A new SDK sends `parts` with `want: all` only, and not to a server older
  than its release, which every SDK already tells from `WELCOME`'s version
  (`olderRelease` in `sdk/js/src/connection.ts`, `older_release` in Python):
  an older server would refuse the unknown field as `unimplemented`.
- `one` and `scalar` are one row and need no parts; a row past one message
  is `limit` `row bytes`, as it is outside a transaction.
- The bound is `ROWS_BYTES`, 64 MiB, as outside, and the memory budget
  holds it on the server as it already does. Sending 64 MiB over a slow
  remote link may take longer than five seconds: that is the transaction's
  `limit`, `transaction millis`, which is honest.
- A sidecar, a private child and a remote server behave as the embedded
  store, since all four are the same session.
- No migration: no file changes.
- Contract **SQL-14**: a read inside a transaction MUST carry the rows the
  same read carries outside it, through every way a store is reached.

### Open

- `each` on a transaction, as the issue offers: no. A transaction holds the
  writer, so a walk inside it makes every other writer of the file wait for
  as long as it walks, and `each` exists to walk past memory and time, which
  five seconds do not allow. `all` up to 64 MiB answers the issue. The Bun
  doc comment "a transaction has none" stays, with the reason.
- A bound by rows in `limits`, as the issue asks: no. The bound is bytes,
  `ROWS_BYTES` is already in every SDK's `limits`, and a row count would
  say nothing about a row of 17 columns. With 1 MiB gone there is no second
  number for a repository to check.

Cost: 2 days, not measured: two fields, the server's loop, three clients,
a test through each way a store is reached, docs.

## 70. `upsert` of a list of rows

### What is true today

- Every language's `insert` takes a list as one statement, all or none:
  `Table.insert(rows[])` in Bun (`sdk/js/src/query.ts:472`), `insert(list)` in
  Python (`query.py:368`), `InsertMany` in Go (`sqldb/query.go:1196`) and
  `insert_all` in Rust (`sql/query.rs:238`). `upsert` takes one row in all
  four, and `update` is required: an empty one is `invalid` ("an upsert names
  the columns its update sets").
- The issue's `TypeError` is not about the list. Its repro passes
  `{ conflict: ['id'] }` without `update` (cast `as never`), and
  `options.update.length` is read before anything checks it
  (`query.ts:508`). That is a bug of its own: a JavaScript caller without
  types gets a `TypeError` where every other SDK gives `invalid`. With
  `update` given, the list fails further on: the array is read as one row
  whose columns are `0` and `1`, which SQLite refuses as `invalid`.
- Go and Rust cannot pass a list to `upsert`: their types refuse it.
- What the issue writes by hand, `on conflict (…) do update set a = excluded.a, …`,
  is exactly what `upsert` writes (`upsert_sql`, `query.rs:737`), one
  column at a time from `update`.

### The call sites

```ts
await works.upsert(rows, { conflict: 'id' }) // every column the rows name but id
await works.upsert(rows, { conflict: ['course', 'user'], update: ['grade', 'status'] })
const saved = await notes.upsert([a, b], { conflict: 'id', where: { author_id: userId } }) // Note[]
```

```python
await works.upsert(rows, conflict="id")
await works.upsert(rows, conflict=["course", "user"], update=["grade", "status"])
saved = await notes.upsert([a, b], conflict="id", where={"author_id": user_id})  # list[Note]
```

```go
_, err := works.UpsertMany(ctx, rows, sqldb.Conflict("id"))
_, err = works.UpsertMany(ctx, rows, sqldb.Conflict("course", "user"), sqldb.Update("grade", "status"))
```

```rust
works.upsert_all(&rows, Upsert::on(["id"]))?;
works.upsert_all(&rows, Upsert::on(["course", "user"]).update(["grade", "status"]))?;
```

Each list form is named as its language's `insert` list form is: an
overload in Bun and Python, `UpsertMany` in Go, `upsert_all` in Rust.

### The semantics

- One statement, `insert … values (…), (…) on conflict (…) do update set …
  [where …] returning *`, so one write, all rows or none, as `insert`'s list.
- It returns the rows it wrote, as the file keeps them, in the order given;
  a row whose key was taken by a row `where` kept is not among them, so the
  list may be shorter than the one given. Go returns `Result` with
  `Changes`, as its `Upsert` does today. An empty list writes nothing and
  returns an empty list.
- `update` left out, in one row's form too, sets every column the row names
  but the `conflict` ones: a column added to the table and to the row is
  updated without a second list. In Bun and Python that is the keys the row
  holds; in Go and Rust every field the struct writes (`omitempty`,
  `skip_serializing_if` leave one out), as `insert` reads it. A row that
  names only its key does nothing on a conflict (`do nothing`), and is not
  among the rows returned.
- `update: []` stays `invalid`: an empty list is not a way to say "do
  nothing".
- Rows of one shape, as `insert` asks; another shape is `invalid` naming the
  row.
- Two rows of one list with the same key: SQLite refuses the statement ("ON
  CONFLICT DO UPDATE command cannot affect row a second time"); it is
  `invalid`, and the message says the list holds one key twice.
- SQLite's 32,766 values of one statement bound the list: 17 columns take
  1,927 rows. Past it the statement is refused, as `insert`'s list is today.
  The guide says so beside both.
- Bun: `upsert` without `update` no longer reads `options.update`; a missing
  `conflict` is `InvalidError`, not `TypeError`.
- Crosses the wire: no. The SDKs write the statement; it runs as `all`.
- No migration.
- Contract **SQL-15**: an upsert of a list MUST write every row or none, in
  one statement, and an upsert without `update` MUST set every column its
  row names but the key and no other.

### Open

- `update: 'all'`, the issue's spelling: no. A field that is a list or a
  word is two types in one, and Go and Rust would need a third spelling.
  Leaving it out says the same and matches what Rails' `upsert_all` and
  knex's `merge()` do.
- `keep: ['login']`, "keep the stored value when the new one is empty":
  not now, and not under that word. `keep` already means how long a thing is
  kept (a queue's `keep`, a stream's, `ingestPrometheus`'s), and "empty"
  joins two things the store does not join, `NULL` and `''`, which is the
  application's rule. The general form is a column set by a piece of SQL,
  as Drizzle's `set` is:

  ```ts
  await students.upsert(rows, { conflict: 'id', set: { login: sql`coalesce(nullif(excluded.login, ''), login)` } })
  ```

  It covers `coalesce`, `case`, counters and `max` alike, with no new
  vocabulary but SQLite's own `excluded`. I recommend shipping the list and
  the default `update` first, and `set` in a later minor if polylms still
  writes the clause by hand; half a day more if wanted now.

Cost: 1–1.5 days, not measured: Rust and three SDKs, the builder tests that
SQL-10 compares across SDKs, docs.

## 89. A store for a test

### What is true today

- Bun `open` takes `clock: Time`, only with `private: true`
  (`sdk/js/src/store.ts:584`); Python and Go the same (`store.py:772`,
  `store.go:150`). The clock runs in the private child (`tinystore serve
  --stdio --clock`), and `store.clock` moves it with `server.clock`.
- An embedded store has no clock: `Pipe::open` gives its session
  `Connect::default()`, whose `clock` is none (`crates/tinystore/src/pipe.rs:120`),
  and `store.Options` on the wire has no field for one
  (`protocol/connection.wire:32`). polylms opens embedded, so it cannot use
  the clock without a process per test.
- Bun has a silent no-op: `{ private: true, embedded: true, clock }` passes
  the check, and the embedded branch wins, so the clock is dropped and
  `store.clock` refuses every call. Python and Go refuse "private or
  embedded, not both".
- Rust takes `Options { clock: Some(Arc<TestClock>) }` and a directory of the
  test's own (`tempfile` in its tests); there is no helper.
- `ingest` takes 10,000 samples and 4 MiB (`limits::INGEST_SAMPLES`,
  `INGEST_BYTES`), and MET-03 says one ingest is applied whole. The Bun doc
  says "every one or none". `ingestPrometheus` already takes 100,000 samples
  and 32 MiB in one write (`ONE_TEXT`, `metrics/ingest.rs:51`), sent as an
  upload when it passes a request (`metrics.uploadPrometheus`).
- None of this is a bug except the Bun clock; the rest is a feature.

### The call sites

```ts
import { openTemp } from '@tinyshed/tinystore/testing'

test('a reminder runs an hour later', async () => {
	await using store = await openTemp({ clock: new Date('2026-11-19T09:00:00Z') })
	// ... the test ...
	await store.clock.advance('1h')
})
```

```python
from tinystore.testing import open_temp

async def test_reminder() -> None:
    async with open_temp(clock=datetime(2026, 11, 19, 9, tzinfo=UTC)) as store:
        ...
        await store.clock.advance("1h")
```

```go
func TestReminder(t *testing.T) {
	store := tinystoretest.Open(t, tinystore.Clock(time.Date(2026, 11, 19, 9, 0, 0, 0, time.UTC)))
	// ...
	err := store.Clock().Advance(ctx, time.Hour)
}
```

```rust
let clock = Arc::new(TestClock::new(start));
let store = tinystore::testing::open_temp(Options { clock: Some(clock.clone()), ..Options::default() })?;
clock.advance(Duration::from_hours(1));
store.clock_moved();
```

What each returns: Bun and Python a `Store` whose close also removes its
directory; Go a `*tinystore.Store` that `t.Cleanup` closes and `t.TempDir`
removes, failing the test with `t.Fatal` if it does not open; Rust a
`TempStore` that derefs to `Store` and closes and removes on drop, with
`close(self) -> Result<()>` for a test that wants the error.

### The semantics

- The directory is new and empty, under the system's temporary directory,
  named `tinystore-` and a random part. `store.dir` (Bun, Python) and
  `TempStore::dir()` give its path, for a test that looks at files.
- It opens embedded: no process and no socket, the fastest way and what
  polylms uses. Every option of `open` passes through, so `{ private: true }`
  tests the child instead.
- Close removes the directory once the store has closed. On Windows a file
  may stay held for a moment: the removal tries again for up to a second,
  then fails loudly, as Go's `t.TempDir` does, since a file still open after
  close is a handle the test leaked.
- `clock` takes a time, one type, as `open`'s does; the issue's `clock: true`
  is `clock: new Date()`.
- **89b, the embedded clock.** `store.Options` takes `17 clock: time?`, the
  test clock's start. The pipe makes a `TestClock`, opens the store on it
  and gives every pipe of that store the clock, so `server.clock` answers
  over the embedded connection as over a private child's. A store this
  process already holds, opened again with a clock or without one, is
  `invalid`, as a different durability is. A shared sidecar still refuses a
  clock. Bun then allows `embedded` with `clock` and refuses `private` with
  `embedded`, as Python and Go do (89c).
- Rust: under a new feature `testing`, off by default, with no new
  dependency: the directory's name comes from the process id, a counter and
  the time. Rust's clock stays as today, the test's own `Arc<TestClock>`;
  `clock_moved` wakes what sleeps until a time.
- **89d, a large ingest.** The issue asks `ingest` to split a big batch
  itself. It should not: several writes behind one call turn "every one or
  none" (MET-03) into "some, then an error", and only past 10,000 samples.
  Instead one `ingest` takes what one Prometheus text takes, 100,000 samples
  and 32 MiB, in one write: `INGEST_SAMPLES` and `INGEST_BYTES` take
  `TEXT_SAMPLES`' and `TEXT_BYTES`' bounds, and an SDK sends an ingest past
  one request as an upload, `metrics.upload`, as `ingestPrometheus` does.
  Past 100,000 it is `limit` naming the bound, and the caller splits, which
  MET-16 makes safe to retry. 23 hours of one sample a second is 82,800: one
  call.
- `replace` keeps its own 10,000, since it decodes and cuts the blocks it
  reaches; it gets a `Bound` of its own rather than sharing `ONE_INGEST`.
- Crosses the wire: 89a no; 89b yes, a field of `store.Options`; 89d yes, a
  method.
- No migration.
- Contracts **STORE-12**: a store opened with `openTemp` MUST live in a
  directory of its own that its close removes. **MET-24**: an ingest of up
  to 100,000 samples and 32 MiB MUST be one write, applied whole, through
  every way a store is reached.

### Open

- The name. `openTemp` / `open_temp` / `tinystoretest.Open` / 
  `testing::open_temp`: "temp" is the word Node's `mkdtemp`, Python's
  `tempfile` and Go's `TempDir` use, and Go's package follows `httptest`.
  The issue's `open.temp` is a property on a function, which no other call
  of the store is; a `testing` entry keeps it out of a program's bundle.
- A removal that fails: fail loudly (recommended: it finds the kind of leak our
  own Rust tests have, a handle that outlives close and keeps a file open) or warn on stderr. Failing
  inside `await using` wraps the test's own error in a `SuppressedError`,
  which Bun prints both of.
- 89d is larger than the rest of #89 and is a metrics change; the smallest
  step that answers the issue is 89a and 89b, with 89d after.

Cost: 89a 2 days, 89b 1 day, 89d 2 days, not measured.
