# Live queries, logs, and table changes

The SQL engine offers three ways to follow changes. Use `live` to watch a query, `log` for numbered steps per key, and `changes` for every table write.

## Watch a query with live

`db.live` reads a query once, then streams `added`, `changed`, and `gone` whenever any commit writes a table it reads.

```ts
const tree = db.live<Page>`select id, title from pages where space = ${space} order by id`

const { rows, tag } = await tree.read()
send({ rows, tag })

for await (const change of tree.changes({ key: 'id', since: tag })) {
	send(change) // { added: Page[], changed: Page[], gone: [7], reset: false, tag: '9f2c…' }
}
```

```python
tree = db.live(Page, "select id, title from pages where space = ? order by id", space)

seen = await tree.read()
await send(seen.rows, seen.tag)

async for change in tree.changes(key="id", since=seen.tag):
    await send(change)  # change.added, change.changed, change.gone == [7], change.tag
```

```go
tree := sqldb.Live[Page](db, "select id, title from pages where space = ? order by id", space)

seen, err := tree.Read(ctx)
send(seen.Rows, seen.Tag)

for change, err := range tree.Changes(ctx, sqldb.Key("id"), sqldb.Since(seen.Tag)) {
	if err != nil {
		return err
	}
	send(change) // change.Added, change.Changed, change.Gone, change.Tag
}
```

```rust
let tree = db.live::<Page>(sql!("select id, title from pages where space = ? order by id", space));

let seen = tree.read()?;
send(&seen.rows, &seen.tag);

for change in tree.changes().key(["id"]).since(&seen.tag).open()? {
    send(change?); // added, changed, gone, reset, tag
}
```

- Pass `key` to identify rows (table queries know their primary key automatically). Duplicate or missing keys fail with `invalid`.
- The first event is the whole answer with `reset: true`, unless `since` matches the current `tag`.
- `reset: true` also arrives if rows reordered without value changes or columns changed.
- After a commit, TinyStore waits 10 ms to group bursts. A slow reader never builds a queue because the next diff runs only when requested.
- Time passing and writes to other databases do not wake a live query. On a copy node, a commit arriving from the home wakes it. Another process writing the file directly wakes it within 1 second.

## Check tags with isCurrent and expectSame

A `tag` is a 32-character digest of the rows, columns, and order. Use `isCurrent` for `ETag` checks, and `expectSame` inside `db.tx` to abort if the query answer changed.

```ts
const access = db.live`select role from members where page = ${page} and user = ${user}`
const { rows, tag } = await access.read()
check(rows)

await db.tx(async tx => {
	await tx.expectSame(access, tag) // ConflictError if the role is another by now
	await tx.exec`update pages set title = ${title} where id = ${page}`
})
```

```python
access = db.live("select role from members where page = ? and user = ?", page, user)
seen = await access.read()
check(seen.rows)

async def rename(tx: tinystore.SqlTx) -> None:
    await tx.expect_same(access, seen.tag)  # ConflictError if the role is another by now
    await tx.exec("update pages set title = ? where id = ?", title, page)


await db.tx(rename)
```

```go
access := sqldb.Live[Member](db, "select role from members where page = ? and user = ?", page, user)
seen, err := access.Read(ctx)
check(seen.Rows)

err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	if err := tx.ExpectSame(ctx, access, seen.Tag); err != nil { // tinystore.ErrConflict if the role is another by now
		return err
	}
	_, err := tx.Exec(ctx, "update pages set title = ? where id = ?", title, page)
	return err
})
```

```rust
let access = db.live::<Member>(sql!("select role from members where page = ? and user = ?", page, user));
let seen = access.read()?;
check(&seen.rows);

db.tx(|tx| -> tinystore::Result<()> {
    tx.expect_same(&access, &seen.tag)?; // a conflict if the role is another by now
    tx.exec(sql!("update pages set title = ? where id = ?", title, page))?;
    Ok(())
})?;
```

Because `tx` holds the writer, no write can land between the check and the commit. `isCurrent` re-runs the query and saves sending rows, not query work.

## Append and tail a log per key

`db.log` keeps values numbered `1, 2, 3…` per key inside `sql/<name>.db`. Use it for AI reply steps, chats, or document edits.

```ts
interface Step {
	kind: 'text' | 'tool'
	text: string
}

const steps = db.log<Step>('steps', { keep: '30d' })

const { seq } = await steps.append(answerId, { kind: 'text', text: 'Looking at the plan' }) // 1

for await (const step of steps.tail(answerId, { after: 0 })) {
	if (!step.reset) send(step.seq, step.value) // entry 1, then each new one
}
```

```python
@dataclass
class Step:
    kind: str
    text: str


steps = db.log("steps", Step, keep="30d")

seq = await steps.append(answer_id, Step("text", "Looking at the plan"))  # 1

async for step in steps.tail(answer_id, after=0):
    if isinstance(step, tinystore.LogEntry):
        await send(step.seq, step.value)  # entry 1, then each new one
```

```go
type Step struct {
	Kind string `json:"kind"`
	Text string `json:"text"`
}

steps := sqldb.OpenLog[Step](db, "steps", sqldb.LogOptions{Keep: 30 * 24 * time.Hour})

seq, err := steps.Append(ctx, answerID, Step{"text", "Looking at the plan"}) // 1

for step, err := range steps.Tail(ctx, answerID, 0) {
	if err != nil {
		return err
	}
	if step.Reset == nil {
		send(step.Seq, step.Value) // entry 1, then each new one
	}
}
```

```rust
let steps = db.log::<Step>("steps").keep(Duration::from_secs(30 * 86_400)).open()?;

let seq = steps.append(answer_id, &Step { kind: "text".into(), text: "Looking at the plan".into() })?; // 1

for step in steps.tail(answer_id, 0)? {
    if let Tailed::Entry(step) = step? {
        send(step.seq, &step.value); // entry 1, then each new one
    }
}
```

- `tail` resumes from any `seq` without gaps or duplicates. `list` reads a page without waiting.
- Join `db.tx` with `tx.with(log).append(...)` so entries commit with your rows.
- Pass `ifSeq` (`AppendIfSeq` in Go, `append_if_seq` in Rust) to fail with `conflict` if another entry arrived first. Use `0` for an empty key.

## Compact or delete a log

Use `compact` to fold old entries into one summary state and free space. A log with `keep` cannot be compacted.

```ts
await edits.compact(pageId, (state, entries) => merge(state, entries))
```

```python
await edits.compact(page_id, lambda state, entries: merge(state, entries))
```

```go
_, err := edits.Compact(ctx, pageID, func(state *Edit, entries []sqldb.LogEntry[Edit]) (Edit, error) {
	return merge(state, entries)
})
```

```rust
edits.compact(page_id, |state, entries| merge(state, entries))?;
```

`delete` removes a key's entries and sends every reader a reset. The key name and last `seq` remain so numbers never repeat. Use an ID instead of an email as the key.

> [!WARNING]
> **Deleted log bytes remain on free pages**
> SQLite marks deleted space free instead of zeroing it. Old bytes stay in the database file until overwritten, and remain inside earlier backups.

## Follow every write of a table

`db.changes` uses triggers to record `insert`, `update`, and `delete` with the row's primary key in one table-wide log. It needs a primary key and skips rows written before recording began.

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

To start with a full copy, read `newest` from `list(limit: 1)`, copy the table, then `tail` after `newest`. Consumers get a `reset` if `keep` drops entries, a migration rebuilds the table, or an older backup is restored.

Use `insert … on conflict do update` instead of `replace into`. SQLite triggers miss rows deleted by `replace into` on a non-key unique column.

Call `db.dropChanges('orders')` to stop recording and remove the triggers.

## Limits and defaults

| What                    | Limit or default                                |
|-------------------------|-------------------------------------------------|
| Live query debounce     | 10 ms (200 ms query runs at most every 400 ms)  |
| Live query memory       | row key + 16 bytes each, in store memory budget |
| Log entry size          | 1 MiB max                                       |
| Log `keep` default      | forever (pruned within ~1 min for logs)         |
| `list` / `compact` page | 100 default, 1,000 max (1 MiB past first entry) |

## See also

- [Channels](../channels/README.md): ephemeral in-memory messages not kept in tables.
- [Tables and queries](tables.md): the query builder and `db.live` from table queries.
- [Mirrors](mirror.md): diff and sync an external list into a table.
- [Migrations](migrations.md): rebuilding tables and how it resets `db.changes`.
