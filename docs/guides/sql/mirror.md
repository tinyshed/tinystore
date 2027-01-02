# Mirrors

A mirror keeps a table of the SQL engine as a copy of another system's rows,
for example a course's works or a shop's orders, and tells you what changed.
You give it the list that the source returned. The mirror compares the list
with the table's rows by the source's key, writes only the difference in one
commit, and returns what was added, changed and gone.

```ts
const works = db.mirror<Work>('works', { key: ['course_id', 'id'], gone: 'gone_at', changeOn: ['grade'] })

const diff = await works.replace({ course_id: 1 }, fetched)
for (const { before, after } of diff.changed) notify(after, before.grade, after.grade)
// diff: { added: { before?, after }[], changed: { before, after }[], gone: Work[], same: 41, suspect: false, tag: '9c1e…' }
```

```python
works = db.mirror("works", Work, key=["course_id", "id"], gone="gone_at", change_on=["grade"])

diff = await works.replace({"course_id": 1}, fetched)
for changed in diff.changed:
    notify(changed.after, changed.before.grade, changed.after.grade)
```

```go
works := sqldb.OpenMirror[Work](db, "works", sqldb.MirrorOptions{
	Key: []string{"course_id", "id"}, Gone: "gone_at", ChangeOn: []string{"grade"},
})

diff, err := works.Replace(ctx, map[string]any{"course_id": 1}, fetched)
for _, changed := range diff.Changed {
	notify(changed.After, changed.Before.Grade, changed.After.Grade)
}
```

```rust
let works = db.mirror::<Work>("works").key(["course_id", "id"]).gone("gone_at").change_on(["grade"]).open()?;

let diff = works.replace(&[("course_id", 1)], &fetched)?;
for changed in &diff.changed {
    notify(&changed.after, changed.before.grade, changed.after.grade);
}
```

You create the table with a migration. `key` lists the columns that identify
a row at the source. A unique index or the primary key must cover them,
otherwise the mirror fails with `invalid`. Rows use your program's type, the
same type that the table's inserts accept.

## What replace answers

`replace(scope, rows)` makes the scope match the list. The scope is the set
of rows whose columns have the scope's values, and `{}` is the whole table.
Every given row must contain the scope's columns with the same values. For
example, a row of another course in course 1's list is `invalid`, and the
error names its key. A key that appears twice in the list is `invalid` too.

| The row's key     | In the table                  | What is written                               | Reported in            |
|-------------------|-------------------------------|-----------------------------------------------|------------------------|
| only in the list  |                               | an insert                                     | `added`                |
| in both           | its `changeOn` columns differ | the given columns that differ                 | `changed`              |
| in both           | the same                      | nothing                                       | `same`                 |
| in both           | marked gone                   | the columns that differ, and the mark cleared | `added`, with `before` |
| only in the table | live                          | the mark set to now, or a delete              | `gone`                 |
| only in the table | marked gone                   | nothing                                       |                        |

Rows in the answer contain only the columns that the list's rows contain.
Each item of `added` and `changed` has the row as the list gave it in
`after`. A changed row's `before` and the `gone` rows are as the table had
them. An added row has a `before` only if it came back after it was marked
gone. `tag` is a short text that identifies this difference, as
[Show the difference first](#show-the-difference-first) explains. In TypeScript,
a mirror accepts `types` like `db.table` does,
`{ types: { done: 'bool', due: 'time', tags: 'json' } }`, and writes and
reads those columns the way a table's handle does. Python and Go read them by
the row's type. The whole call is one write. If any row fails, for example on
a constraint or a trigger, nothing is written (contracts SQL-17, SQL-18).

If the list gives a row exactly as the table has it, the mirror doesn't write
the row at all, so none of its pages change (contract SQL-19). This is the
advantage over deleting every row and inserting the list, or over upserting
the list. On 5,000 rows where 1% changed, `replace` wrote 50 rows in 9.2 ms.
A delete plus an `insert_all` wrote 5,000 rows in 15.0 ms, and an
`upsert_all` in five chunks wrote 5,000 rows in 17.6 ms. These are the
medians of nine passes on a 4 vCPU Linux container (`cargo test --release -p
tinystore --lib --features async,testing mirror_against_the_loops --
--ignored --nocapture`, in `crates/tinystore/src/sql/mirror/mirror_tests.rs`).

Values are compared as the table stores them. A column converts a given value
by its declared type, the same way SQLite does when it stores a value. For
example, `4` given to a `text` column becomes `'4'`, and `'12'` given to an
`integer` column becomes `12`, so neither is reported as changed on every
call. An integer and a real compare by their numbers, so `4` and `4.0` are
equal. Text and blobs compare by their bytes. The exception is a key's text,
which compares by the collation of the index that makes the key unique. For
example, with `email text primary key collate nocase`, `'Ann@example.org'`
and `'ann@example.org'` are the same row, and a list that contains both is
`invalid`.

A given row whose key contains a null is `invalid`. A unique index allows any
number of rows with a null in their key, so such a key can't identify one
row.

A mirror writes through its database's writer, and a copy of a node has no
writer. So on a copy, `replace`, `upsert` and a run fail with `unavailable`, even
though `exec` and `batch` pass their statements on to the file's home. Run
the mirror on the home node. `diff` only reads, so it works on a copy too.

## Marking instead of deleting

Without `gone`, the mirror deletes a row that the list leaves out. With
`gone`, the row stays, and the mirror sets the column to the store's time in
Unix milliseconds. The mirror doesn't mark a marked row again or report it
again. If the source lists the row again, the mirror clears its mark and
reports it in `added`. Its `before` is the row as it was when it was marked,
so your program can tell a row that came back from a new one:

```ts
for (const { before, after } of diff.added) {
	before === undefined ? announce(after) : announceReturn(before, after)
}
```

```python
for added in diff.added:
    announce(added.after) if added.before is None else announce_return(added.before, added.after)
```

```go
for _, added := range diff.Added {
	if added.Before == nil {
		announce(added.After)
	} else {
		announceReturn(*added.Before, added.After)
	}
}
```

```rust
for added in &diff.added {
    match &added.before {
        None => announce(&added.after),
        Some(before) => announce_return(before, &added.after),
    }
}
```

If your schema keeps times in seconds, give the column with its unit, as a
table's [deleted column](deleted-and-versions.md#seconds-or-milliseconds)
takes it:

```ts
const works = db.mirror<Work>('works', { key: ['course_id', 'id'], gone: { column: 'gone_at', unit: 's' } })
```

```python
works = db.mirror("works", Work, key=["course_id", "id"], gone=sql.Mark("gone_at", unit="s"))
```

```go
works := sqldb.OpenMirror[Work](db, "works", sqldb.MirrorOptions{
	Key: []string{"course_id", "id"}, Gone: "gone_at", GoneUnit: sqldb.Seconds,
})
```

```rust
let works = db.mirror::<Work>("works").key(["course_id", "id"]).gone(sql::Mark::seconds("gone_at")).open()?;
```

The time comes from the store's clock, so a store on a test clock marks rows
with the time the test set (contract SQL-25).

The column belongs to the mirror. Your row type may include it to read the
mark back, for example a `gone_at` field in a dataclass or a struct. The
mirror ignores the field while it is null, and a given row that sets it is
`invalid`. Rows in the answer don't include the column, so the field is null
there.

## What makes a row changed

`changeOn` lists the columns whose change makes a row `changed`. Without it,
every column that the rows contain counts, except the key's columns. If a
row's `changeOn` columns match the table, the row is `same` and is not
written, even if its other columns differ. For example, a `fetched_at` column
that the source rewrites on every read changes nothing. When a row is
changed, the mirror writes every given column that differs, whether
`changeOn` lists it or not.

## A delta

`upsert(rows)` accepts the rows that changed at the source instead of the
whole list. It writes what the rows add and change, and marks no other row
gone.

```ts
const diff = await works.upsert(changedSinceYesterday)
```

```python
diff = await works.upsert(changed_since_yesterday)
```

```go
diff, err := works.Upsert(ctx, changedSinceYesterday)
```

```rust
let diff = works.upsert(&changed_since_yesterday)?;
```

Some sources also say what was deleted. Give those keys as `gone`, and the
mirror marks them in the same write, or deletes them if it has no `gone`
column (contract SQL-52):

```ts
const diff = await works.upsert(page.changed, { gone: [{ course_id: 1, id: 'a7' }] })
```

```python
diff = await works.upsert(page.changed, gone=[{"course_id": 1, "id": "a7"}])
```

```go
diff, err := works.Upsert(ctx, page.Changed, sqldb.Gone([]map[string]any{{"course_id": 1, "id": "a7"}}))
```

```rust
let diff = works.gone(&[(1, "a7")]).upsert(&page.changed)?;
```

- A key is an object, a struct or a map with the key's columns. A whole row
  works too, because its other columns are ignored. You can also give the
  values in the key's order: an array in TypeScript, a tuple in Python and
  Rust, a `[]any` in Go. If the key is one column, give its value.
- The answer's `gone` contains only the rows that this call marked. A key
  that the table doesn't have, or that is already marked, is ignored.
- A key that is also among the rows is `invalid`, and nothing is written.

## Show the difference first

A person uploads a file, you show what it would change, and they confirm.
`diff` answers what `replace` would change and writes nothing. Then `ifSame`
makes `replace` write exactly the difference that the person saw:

```ts
const plan = await works.diff({ course_id: 1 }, uploaded) // the same answer as replace, nothing written
// show plan.added, plan.changed and plan.gone, and keep plan.tag with the form

await works.replace({ course_id: 1 }, uploaded, { ifSame: tag }) // ConflictError if the difference is another by now
```

```python
plan = await works.diff({"course_id": 1}, uploaded)  # the same answer as replace, nothing written
# show plan.added, plan.changed and plan.gone, and keep plan.tag with the form

await works.replace({"course_id": 1}, uploaded, if_same=tag)  # ConflictError if the difference is another by now
```

```go
plan, err := works.Diff(ctx, scope, uploaded) // the same answer as Replace, nothing written
// show plan.Added, plan.Changed and plan.Gone, and keep plan.Tag with the form

_, err = works.Replace(ctx, scope, uploaded, sqldb.IfSame(tag)) // ErrConflict if the difference is another by now
```

```rust
let plan = works.diff(&[("course_id", 1)], &uploaded)?; // the same answer as replace, nothing written
// show plan.added, plan.changed and plan.gone, and keep plan.tag with the form

works.if_same(&tag).replace(&[("course_id", 1)], &uploaded)?; // Conflict if the difference is another by now
```

- `tag` is text, so a browser can keep it and send it back. In TypeScript,
  Python and Rust, `ifSame` also accepts the plan itself.
- The tag depends only on the rows that are added, changed and gone, with
  their `before`. It is the same in every language, and the order of the list
  doesn't matter. A row that is the same on both sides can appear or
  disappear without changing it (contract SQL-51).
- If the difference changed, `replace` fails with a conflict and writes
  nothing. Call `diff` again and show the new plan.
- `diff` reads the scope in one snapshot and compares after it, so other
  writes don't wait for it. It accepts `minKept` too, and then says
  `suspect`.
- The list for `diff` must fit one message of 64 MiB. A longer one fails with
  `limit`, and then you ask about a narrower scope.

## A list in parts

`replace` must see the whole scope to know what is gone, so two calls with
half the list each would mark the first half gone. A run gives the list in
parts and decides what is gone only at the end. Use it when the source
answers a page at a time, or when the list is very large:

```ts
const run = works.begin({ course_id: 1 })
for await (const page of pages) await run.add(page)
const diff = await run.commit() // gone: what no page named
```

```python
async with works.begin({"course_id": 1}) as run:
    async for page in pages:
        await run.add(page)
    diff = await run.commit()  # gone: what no page named
```

```go
run := works.Begin(map[string]any{"course_id": 1})
defer run.Close(ctx)
for _, page := range pages {
	err = run.Add(ctx, page)
}
diff, err := run.Commit(ctx) // gone: what no page named
```

```rust
let run = works.begin(&[("course_id", 1)])?;
for page in &pages {
    run.add(page)?;
}
let diff = run.commit()?; // gone: what no page named
```

- `add` checks each part like a `replace` checks its list: the rows have the
  first part's columns, sit inside the scope, and their keys are not null.
  A key given twice across parts fails at `commit`. A part that fails ends
  the run.
- Nothing reaches the table before `commit`. The parts wait on the store's
  side, in a temporary table of the database's writer, not in the program's
  memory and not in the database file. `commit` compares every part with the
  table and writes the difference in one commit, exactly as one `replace`
  of all the rows would (contract SQL-26). `minKept` works the same:
  `works.begin(scope, { minKept: 0.5 })`.
- A run that is never committed writes nothing and leaves nothing behind:
  closed with `close` (or `await using` in TypeScript, `async with` in
  Python, `defer run.Close(ctx)` in Go, dropped in Rust), left idle for five
  minutes, its connection lost, or its store closed. After `commit`, the run
  is over.
- Over the wire, a run belongs to the connection it began on. If that
  connection drops, the run's next call fails, and you start again.
- A run commits on its own, never inside a transaction. There, `replace`
  accepts a list of any size.

You rarely need a run just for size. A list and its answer travel as one
message of up to 64 MiB, so a scope of 20,000 rows is one call in every SDK.
A plain `replace` whose list or answer is still too large sends the same list
as a run by itself. Against a server of 0.13 or older, which takes one
message of 2 MiB, that run is what carries a large list.

## A list that cannot be right

If a source returns an empty page during an outage, `replace` would mark the
whole course gone. `minKept` guards against this. If the scope has live rows
and the list would leave fewer than that fraction of them live, `replace`
writes nothing. An empty list is one such case. The answer is then the diff
that `replace` would have written, with `suspect: true` (contract SQL-20). A
fraction outside (0, 1] is `invalid`.

```ts
const diff = await works.replace({ course_id: 1 }, fetched, { minKept: 0.5 })
```

```python
diff = await works.replace({"course_id": 1}, fetched, min_kept=0.5)
```

```go
diff, err := works.Replace(ctx, map[string]any{"course_id": 1}, fetched, sqldb.MinKept(0.5))
```

```rust
let diff = works.min_kept(0.5).replace(&[("course_id", 1)], &fetched)?;
```

Your program decides what a suspect answer means. For example, to accept a
shorter list once the source keeps returning it, count the suspect answers
with kv's counters. On the third one, send the list again without the guard:

```ts
const doubts = store.counters('mirror-doubts', { ttl: '1d' })
let diff = await works.replace({ course_id: 1 }, fetched, { minKept: 0.5 })
if (diff.suspect && (await doubts.add('works/1')) >= 3) {
	diff = await works.replace({ course_id: 1 }, fetched)
}
if (!diff.suspect) await doubts.delete('works/1')
```

## In a transaction

A list often belongs with something else: the cursor for the source's next
page, the time of the sync, or a job that tells people. Take the mirror into
the transaction, and all of it commits together or not at all (contract
SQL-50):

```ts
await db.tx(async tx => {
	await tx.with(works).upsert(page.changed, { gone: page.deleted })
	await tx.exec`update syncs set cursor = ${page.next} where course_id = 1`
})
```

```python
async def sync(tx: tinystore.SqlTx) -> None:
    await tx.with_(works).upsert(page.changed, gone=page.deleted)
    await tx.exec("update syncs set cursor = ? where course_id = 1", page.next)

await db.tx(sync)
```

```go
err := db.Tx(ctx, func(tx *sqldb.Tx) error {
	if _, err := works.In(tx).Upsert(ctx, page.Changed, sqldb.Gone(page.Deleted)); err != nil {
		return err
	}
	_, err := tx.Exec(ctx, `update syncs set cursor = ? where course_id = 1`, page.Next)
	return err
})
```

```rust
db.tx(|tx| -> tinystore::Result<()> {
    tx.with(&works).gone(&page.deleted).upsert(&page.changed)?;
    tx.exec(sql!("update syncs set cursor = ? where course_id = 1", &page.next))?;
    Ok(())
})?;
```

Fetch the page before the transaction begins, because a transaction holds the
database's writer and ends after five seconds. `replace`, `upsert` and `diff`
work there with the same options, and they see what the transaction wrote. A
call that fails leaves the transaction as it was before the call. A list
that is larger than one message goes in parts by itself.

A call on the mirror itself, `works.replace(…)` instead of
`tx.with(works).replace(…)`, is not part of the transaction. In TypeScript,
Python and Rust it fails with `invalid`. In Go it waits for the writer that
the transaction holds, until the transaction passes its five seconds.

## Limits and defaults

| What                                | Bound                                                                                             |
|-------------------------------------|---------------------------------------------------------------------------------------------------|
| rows in one list, or in one run     | 100,000 (`mirror rows`), with an upsert's `gone` keys; past it fails with `limit`                 |
| a list for `diff`, over the wire    | one message of 64 MiB; its answer can be larger                                                   |
| a call inside a transaction         | the transaction's five seconds; one row must fit one part, about 1 MiB                            |
| rows in a scope                     | 100,000 (`mirror rows`)                                                                           |
| the rows a scope reads into memory  | within the store's memory                                                                         |
| a list and its answer over the wire | one message of 64 MiB each, 2 MiB to a server of 0.13 or older; `replace` goes as a run past that |
| a part of a run                     | one message; an SDK splits a larger one by itself                                                 |
| a run's wait for its next call      | five minutes, then it ends (`mirror run idle millis`)                                             |
| runs open on one connection         | 64 (`mirror runs`)                                                                                |

`upsert` has no run. Over the wire, if its answer doesn't fit in one
message, it fails with `limit` before anything is written.

## What is not built

These are not built yet:

- A saved sync state per scope, such as a cursor that the next call resumes
  from. Keep it in a table of your own and write it
  [in the same transaction](#in-a-transaction).
- A `diff` of a list in parts.
- A hash column that would compare a row by one value.
- Publishing the diff to a channel, or appending it to a stream, in the same
  commit.

## See also

- [Tables and queries](tables.md): inserts and upserts of rows the program
  writes itself.
- [Writes and transactions](writes.md): `db.tx`, and what a write that fails
  leaves.
