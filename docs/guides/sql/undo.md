# Undo and preview

The SQL engine can take back what one transaction changed, and only that. You
mark a transaction as undoable, and it gives you an id. Later, `undo` puts back
each column that nobody has changed since. What other people did in the
meantime stays, and the result says which rows those are. Use it for an
"undo" button on a change of several rows. `preview` runs a transaction and
tells you every row it would change, and then rolls it back.

```ts
const db = await store.database('app', { migrations: './migrations' })

const undo = await db.tx(async tx => {
	const undo = await tx.undoable('1h')
	await tx.exec`update tasks set status = 'done' where list = ${4}`
	return undo
})

const back = await db.undo(undo)
// { undone: 11, skipped: [{ table: 'tasks', key: 3, columns: ['status'] }], redo: '9f86d081…' }
```

```python
db = await store.database("app", migrations="./migrations")


async def finish(tx: tinystore.SqlTx) -> str:
    undo = await tx.undoable("1h")
    await tx.exec("update tasks set status = 'done' where list = ?", 4)
    return undo


undo = await db.tx(finish)

back = await db.undo(undo)
# Undone(undone=11, skipped=[Skipped("tasks", 3, ["status"])], redo="9f86d081…")
```

```go
db, err := sqldb.Open(ctx, store, "app", sqldb.Migrations(migrations))

var undo string
err = db.Tx(ctx, func(tx *sqldb.Tx) (err error) {
	if undo, err = tx.Undoable(ctx, time.Hour); err != nil {
		return err
	}
	_, err = tx.Exec(ctx, "update tasks set status = 'done' where list = ?", 4)
	return err
})

back, err := db.Undo(ctx, undo)
// back.Undone == 11, back.Skipped[0] == {Table: "tasks", Key: [3], Columns: ["status"]}, back.Redo
```

```rust
let db = store.database("app").migrations("migrations").open()?;

let undo = db.tx(|tx| -> tinystore::Result<String> {
    let undo = tx.undoable(Duration::from_hours(1))?;
    tx.exec(sql!("update tasks set status = 'done' where list = ?", 4))?;
    Ok(undo)
})?;

let back = db.undo(&undo)?;
// back.undone == 11, back.skipped[0].columns == ["status"], back.redo
```

`undoable` covers everything that the transaction changes after the call. The
argument says how long the undo stays possible. The id is text, so you can
send it to a browser. Check that the person who sends it back may use it, as
you do for any id.

## What goes back

Ann finishes eleven tasks of a list by mistake. Before she presses "undo", Ben
renames one of them and gives another one a different status:

| What the transaction did | What `undo` does                                                              |
|--------------------------|-------------------------------------------------------------------------------|
| changed a column         | puts the old value back if the column still has the value the transaction set |
| inserted a row           | deletes the row if nobody changed it since                                    |
| deleted a row            | inserts the row again, with every column as it was                            |

So Ben's new name stays and the status of that task goes back. The task whose
status Ben changed keeps Ben's status, and it is in `skipped` (contract
SQL-60). You can tell Ann "10 tasks are open again, and 1 was changed after
you".

It doesn't matter how the transaction made the change. SQL that you write by
hand, a table's `update`, a [mirror](mirror.md), a trigger, `replace into` and
a foreign key's `on delete cascade` all go back (contract SQL-64). Values come
back exactly as SQLite had them: an integer doesn't become a real, and a blob
doesn't become text.

An entry of `skipped` has three fields:

| Field     | What it contains                                                                                        |
|-----------|---------------------------------------------------------------------------------------------------------|
| `table`   | the table's name                                                                                        |
| `key`     | the row's primary key, several values for a key of several columns, or the rowid of a table without one |
| `columns` | the columns that somebody changed since, or no columns when the row as a whole cannot go back           |

A row cannot go back as a whole in these cases:

- Another row has its primary key or one of its unique values now.
- The row it refers to with a foreign key is gone.
- The transaction inserted it, and rows that others added since refer to it.
  `undo` never deletes another person's rows through a cascade.

## All of it or nothing

For a transfer of money, half an undo is worse than none:

```ts
await db.undo(undo, { ifUnchanged: true }) // ConflictError: 1 row was changed since, tasks 3 (status) the first of them
```

```python
await db.undo(undo, if_unchanged=True)  # ConflictError: 1 row was changed since, tasks 3 (status) the first of them
```

```go
_, err = db.Undo(ctx, undo, sqldb.IfUnchanged())
if errors.Is(err, tinystore.ErrConflict) {
	// 1 row was changed since, tasks 3 (status) the first of them
}
```

```rust
let refused = db.undo_if_unchanged(&undo);
// Conflict: 1 row was changed since, tasks 3 (status) the first of them
```

If anything was changed since, the call fails with a conflict error and
changes nothing (contract SQL-63). The id still works, so you can then ask for
the plain `undo`.

## Redo, and a second click

An undo is a transaction too, and `redo` is the id that takes it back:

```ts
const back = await db.undo(undo)
if (back.redo) await db.undo(back.redo) // the tasks are done again

await db.undo(undo) // { undone: 0, skipped: [] }: this id was used already
```

```python
back = await db.undo(undo)
if back.redo:
    await db.undo(back.redo)  # the tasks are done again

await db.undo(undo)  # Undone(undone=0, skipped=[], redo=None): this id was used already
```

```go
back, err := db.Undo(ctx, undo)
if back.Redo != "" {
	_, err = db.Undo(ctx, back.Redo) // the tasks are done again
}
again, err := db.Undo(ctx, undo) // again.Undone == 0: this id was used already
```

```rust
let back = db.undo(&undo)?;
if let Some(redo) = &back.redo {
    db.undo(redo)?; // the tasks are done again
}
db.undo(&undo)?; // undone: 0, redo: None: this id was used already
```

Each id works once. If a person clicks "undo" twice, the second click changes
nothing (contract SQL-62). `redo` stays possible for as long as the undo was,
counted from the moment of the undo. An undo that changed nothing has no
`redo`. An id whose time ran out fails with a not found error, and TinyStore
deletes what it kept for it within a minute.

## Versions and history

A [version column](deleted-and-versions.md) goes up when a row goes back, as it
does at every edit. So an edit that somebody started before the undo still
fails with a conflict (contract SQL-65). If the table has a
[history](deleted-and-versions.md#keep-a-history-of-every-version), the row as
it was before the undo becomes one of its versions. A row that comes back
after a delete has its history again.

TinyStore knows a version column from your table handles: open the table with
its `version` option once, anywhere in the program.

## Triggers of your own

Your triggers run when rows go back. A count that a trigger keeps ends right,
even if other people added rows since. A table that the
[FTS5 recipe](fts5.md) fills follows by itself. At the end, each column has
the value from before the transaction, whatever a trigger wrote on the way. A
row that a trigger adds during the undo stays, for example an entry of an
audit log.

## See what a change would do

`preview` runs the function as a transaction, lists every row that it changed,
and rolls everything back (contract SQL-66):

```ts
const { value, changes } = await db.preview(async tx => {
	await tx.exec`update tasks set status = 'done' where list = ${4}`
	return 'finished list 4'
})
// changes: [{ table: 'tasks', key: 3, op: 'update', before: { status: 'open' }, after: { status: 'done' } }, …]
```

```python
preview = await db.preview(lambda tx: tx.exec("update tasks set status = 'done' where list = ?", 4))
# preview.changes[0] == RowChange("tasks", 3, "update", {"status": "open"}, {"status": "done"})
```

```go
changes, err := db.Preview(ctx, func(tx *sqldb.Tx) error {
	_, err := tx.Exec(ctx, "update tasks set status = 'done' where list = ?", 4)
	return err
})
// changes[0]: {Table: "tasks", Key: [3], Op: "update", Before: {"status": "open"}, After: {"status": "done"}}
```

```rust
let preview = db.preview(|tx| tx.exec(sql!("update tasks set status = 'done' where list = ?", 4)))?;
for change in &preview.changes {
    println!("{} {}: {:?}", change.op.name(), change.table, change.after);
}
```

`op` is `insert`, `update` or `delete`. For an update, `before` and `after`
contain only the columns that change. For an insert there is no `before`, and
for a delete there is no `after`. The rows are in the order in which the
transaction first touched them. A row that ends as it began is not in the list.

Jobs, messages and events that the function adds through `tx.with` are rolled
back with the rows, so nobody receives them. Everything else that your function
does is real. An email that it sends is sent.

The command line and the [MCP server](../cli/mcp.md) show the same list for one
statement:

```sh
tinystore sql ./data app "update tasks set status = 'done' where list = 4" --preview
# update tasks 3: status open → done
# update tasks 7: status open → done
# 2 rows would change, and nothing was written
```

## What it costs

A transaction that doesn't call `undoable` pays nothing for this page. One that
does copies each row that it changes, and writes the changed columns into the
database's file, so that the undo still works after a restart. An undo and a
preview hold the database's writer while they run.

TinyStore keeps the old and the new value of each changed column until the
time runs out. Choose a short time for a transaction that rewrites large
columns.

## Limits and defaults

| What                                                  | How it behaves                                                                                                                                       |
|-------------------------------------------------------|------------------------------------------------------------------------------------------------------------------------------------------------------|
| How long an undo is kept                              | what `undoable` is given, more than zero; no default                                                                                                 |
| A second `undoable` in one transaction                | gives the same id, kept for the longer of the two times                                                                                              |
| Changes of the schema                                 | not taken back, and not in a preview's list; a table or column that is gone is skipped                                                               |
| FTS5, R*Tree and other virtual tables                 | not seen, except through your own triggers                                                                                                           |
| `replace into` with a unique index on an expression   | fails with an invalid error in an undoable transaction: delete the row and insert the new one                                                        |
| Memory                                                | an undo and a preview hold the rows in [the store's memory](../../handbook/production/limits.md) while they run, and fail with a limit error past it |
| On a [copy of a node](../../handbook/nodes/copies.md) | `undo` goes to the file's home; `undoable` and `preview` are transactions, which run at the home                                                     |
| A server before 0.16                                  | doesn't know these calls, and refuses them as unimplemented                                                                                          |

## See also

- [Writes and transactions](writes.md): what a transaction promises.
- [Deleted rows and versions](deleted-and-versions.md): one row put back whole,
  from its history.
- [Mirrors](mirror.md): what a `replace` would change, from `diff`.
