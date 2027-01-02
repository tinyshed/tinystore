# Changes of a table

The SQL engine can keep a list of every row that was written in a table: what
happened to the row, and its primary key. A consumer reads the list from the
number where it stopped, even after a restart. Use it to update a cache, an
external search index or another system, whichever part of your program wrote
the row.

```ts
const orders = db.changes('orders', { keep: '7d' })

for await (const change of orders.tail({ after: await cursor() })) {
	if (change.reset) await copyAllOrders()
	else await copyOrder(change.op, change.key) // 'insert', 'update' or 'delete', and the id
	await saveCursor(change.seq)
}
```

```python
orders = db.changes("orders", keep="7d")

async for change in orders.tail(after=await cursor()):
    if isinstance(change, tinystore.TableReset):
        await copy_all_orders()
    else:
        await copy_order(change.op, change.key)  # "insert", "update" or "delete", and the id
    await save_cursor(change.seq)
```

```go
orders := sqldb.OpenChanges(db, "orders", sqldb.LogOptions{Keep: 7 * 24 * time.Hour})

for change, err := range orders.Tail(ctx, cursor()) {
	if err != nil {
		return err
	}
	if change.Reset {
		copyAllOrders()
	} else {
		copyOrder(change.Op, change.Key) // "insert", "update" or "delete", and the id
	}
	saveCursor(change.Seq)
}
```

```rust
let orders = db.changes("orders").keep(Duration::from_secs(7 * 86_400)).open()?;

for change in orders.tail(cursor()?)? {
    match change? {
        TableTailed::Reset { seq } => {
            copy_all_orders()?;
            save_cursor(seq)?;
        }
        TableTailed::Change(change) => {
            copy_order(change.op, change.key.get::<i64>()?)?; // and the row's id
            save_cursor(change.seq)?;
        }
    }
}
```

The list is a [log](logs.md) with one sequence of numbers for the whole table.
The loop waits for the next change until you leave it or the store closes.

## What is recorded

Three triggers on the table record each change in the same commit as the row.
They see every statement, batch, mirror, cascade and trigger, and writes by
another process, such as `tinystore sql --write`. A transaction that rolls back
leaves nothing.

| Write                            | Recorded as                                               |
|----------------------------------|-----------------------------------------------------------|
| `insert`, `update`, `delete`     | one change per row                                        |
| `insert … on conflict do update` | an `update` when the row existed                          |
| an `update` of the primary key   | a `delete` of the old key, and an `insert` of the new one |
| `replace into`                   | an `insert`, see below                                    |

A change contains the key and not the row. Read the row by its key to get its
current values. If a row changed three times, you get three changes, and the
row that you read the first time already contains all of them. The key of a
table with several primary key columns is a list of their values.

The table needs a primary key. Recording starts when you first read the
changes, or at `open` in Rust. Rows that were already there are not in the
list.

## Start with a full copy

To copy a table and then follow it, take the newest number first, and read the
table after it:

```ts
const { newest } = await orders.list({ limit: 1 })
await copyAllOrders()
for await (const change of orders.tail({ after: newest })) …
```

```python
newest = (await orders.list(limit=1)).newest
await copy_all_orders()
async for change in orders.tail(after=newest):
    ...
```

```go
page, err := orders.List(ctx, sqldb.PageAfter{Limit: 1})
copyAllOrders()
for change, err := range orders.Tail(ctx, page.Newest) { … }
```

```rust
let newest = orders.list(1, 0)?.newest;
copy_all_orders()?;
for change in orders.tail(newest)? { … }
```

A row that is written during the copy is in the copy and also in the changes.
Copying it twice does no harm.

## When changes are gone

You get a reset first when the changes that you ask for are no longer all
there. Read the whole table again, and continue with the changes after its
number. It happens in these cases:

- `keep` dropped them, because the consumer was away for too long.
- A migration rebuilt the table. SQLite removes a table's triggers together
  with the old table, so changes could be missing. TinyStore puts the triggers
  back the next time that you open or read the changes, and resets every
  reader.
- You restored a backup that is older than the consumer's number.

## What replace into records

`replace into` and `insert or replace` delete a row and insert another one.
SQLite doesn't tell triggers about the deleted row. This has two results:

- When the new row has the same key, you get one `insert` for a row that you
  already know. Treat an `insert` as "write this row", not as "this key is
  new".
- When the new row removes a row that has **another** key, because both have
  the same value in a unique column, the deletion is not recorded.

Use `insert … on conflict do update` instead. It records an `update`, and it
also keeps the columns that you don't set.

## Stop recording

The triggers stay on the table until you remove them, even if your program no
longer reads the changes:

```ts
await db.dropChanges('orders') // true, or false if nothing was recorded
```

```python
await db.drop_changes("orders")  # True, or False if nothing was recorded
```

```go
dropped, err := db.DropChanges(ctx, "orders")
```

```rust
db.drop_changes("orders")?;
```

`tinystore schema ./data app` lists the logs of a database and the tables whose
changes it records.

## Limits and defaults

| What                 | Limit or default                                                       |
|----------------------|------------------------------------------------------------------------|
| `keep`               | forever, and a change is removed within a hundredth of `keep` after it |
| a page of `list`     | 100 changes, 1,000 at most                                             |
| a write's extra cost | one small row per changed row, in the same commit                      |

## See also

- [Logs](logs.md), for a list that your program appends to.
- [Live queries](live.md), for the changes of one query's answer, with its
  rows.
- [A table's index](../search/table-index.md), which follows a table in the
  same way.
- [Migrations](migrations.md).
