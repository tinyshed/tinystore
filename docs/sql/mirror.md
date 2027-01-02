# Mirrors

A mirror keeps a SQL table in sync with another system, like a school API. You pass the source list, and TinyStore writes only the difference in one commit and returns `added`, `changed`, and `gone`.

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

Create the table in a migration with a primary key or unique index covering `key`.

## Replace a scope from a list

`replace(scope, rows)` matches the rows inside `scope` (for example, one course) to your list. Use `{}` for the whole table. Duplicate keys, null key values, or rows outside the scope fail with `invalid`.

| Key location  | Table state | Action                 | Reported in            |
|---------------|-------------|------------------------|------------------------|
| only in list  | —           | insert                 | `added`                |
| in both       | differs     | update changed columns | `changed`              |
| in both       | same        | nothing written        | `same`                 |
| in both       | marked gone | update and clear mark  | `added`, with `before` |
| only in table | live        | mark gone or delete    | `gone`                 |
| only in table | marked gone | nothing written        | —                      |

Unchanged rows are never written. Values compare after SQLite type affinity, which matches `1` with `1.0`. Text keys use the index collation, such as `nocase`. On a copy node, `replace`, `upsert`, and runs fail with `unavailable`. Run them on the home node. `diff` only reads, so it works on a copy.

## Mark rows gone and pick changeOn columns

Without `gone`, `replace` deletes missing rows. With `gone`, it sets that column to Unix milliseconds from the store clock. Returning rows report their old row in `before`.

Pass `{ column: 'gone_at', unit: 's' }` for seconds.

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

`changeOn` limits which columns trigger `changed`. If those match, the row stays `same` even when other columns like `fetched_at` differ. When a row does change, every differing column in the input is written.

## Sync deltas with upsert

Use `upsert` when a source sends only changed rows. Pass `gone` keys to mark or delete removed rows in the same write.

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

A key appearing in both `changed` and `gone` fails with `invalid`. Unknown or already-marked keys are ignored.

## Preview with diff and guard with minKept

Call `diff` to inspect changes without writing. Then pass its `tag` as `ifSame` to `replace` so it fails with `conflict` if the diff changed meanwhile.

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

Pass `minKept` in `(0, 1]` to protect against empty or truncated source responses. If fewer than that fraction of live rows would remain, `replace` writes nothing and returns `suspect: true`.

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

## Send large lists in parts or inside a transaction

Use `begin`, `add`, and `commit` when a source pages results. Missing rows are marked gone only at `commit`. Parts sit in a temporary table on the writer, not in app memory.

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

A run cannot join `db.tx`. Over the wire, a dropped connection cancels the run.

To commit a sync cursor or job with the rows, pass the mirror into `db.tx` with `tx.with`. Fetch remote pages before opening `db.tx` because transactions time out after 5 seconds.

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

Calling the outer mirror inside `db.tx` fails with `invalid` in TypeScript, Python, and Rust. In Go, it waits for the writer until the 5-second rollback.

## Limits and defaults

| What                          | Limit or default                             |
|-------------------------------|----------------------------------------------|
| Rows in a list, run, or scope | 100,000 max (including `upsert` `gone` keys) |
| `diff` list over the wire     | 64 MiB max                                   |
| Wire message limit            | 64 MiB (2 MiB on server 0.13 or older)       |
| Run idle timeout              | 5 minutes                                    |
| Open runs per connection      | 64 max                                       |

`upsert` has no run: over the wire, an answer over one message fails with `limit` before writing.

## See also

- [Tables and queries](tables.md): inserts, upserts, and conditions.
- [SQL](README.md): `db.tx` rules and error kinds.
- [History, undo, and forks](history-and-undo.md): `deleted` units and `preview`.
- [Live queries and logs](live-and-logs.md): watch changes after syncs.
