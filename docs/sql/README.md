# SQL

Keep your app's tables in SQLite databases under `sql/<name>.db`. TinyStore runs and verifies your migrations on open. It also groups writes from many callers into one commit so they stay fast.

```ts
const db = await store.database('chat', { migrations: `${import.meta.dirname}/migrations` })
const messages = db.table<Message>('messages')

const sent = await db.exec`insert into messages (chat_id, role, text, created_at)
	values (${chatId}, 'user', ${text}, ${Date.now()})`
const page = await messages.where({ chat_id: chatId }).orderBy('id', 'desc').list({ limit: 50 })
```

```python
db = await store.database("chat", migrations=Path(__file__).parent / "migrations")
messages = db.table("messages", Message)

sent = await db.exec(
    "insert into messages (chat_id, role, text, created_at) values (?, 'user', ?, ?)",
    chat_id, text, time.time_ns() // 1_000_000,
)
page = await messages.where(chat_id=chat_id).order_by("id", "desc").list(limit=50)
```

```go
db, err := sqldb.Open(ctx, store, "chat", sqldb.Migrations(os.DirFS("migrations")))
messages := sqldb.OpenTable[Message](db, "messages")

sent, err := db.Exec(ctx, `insert into messages (chat_id, role, text, created_at) values (?, 'user', ?, ?)`,
	chatID, text, time.Now().UnixMilli())
page, err := messages.Where(sqldb.Eq{"chat_id": chatID}).OrderBy("id", sqldb.Desc).List(ctx, sqldb.Limit(50))
```

```rust
let db = store.database("chat").migrations("migrations").open()?;
let messages = db.table::<Message>("messages");

let sent = db.exec(sql!(
    "insert into messages (chat_id, role, text, created_at) values (?, 'user', ?, ?)",
    chat_id,
    text,
    unix_millis(SystemTime::now())
))?;
let page = messages.filter(sql::eq("chat_id", &chat_id)).order_by("id", Direction::Desc).list(50, None)?;
```

Always pass values as parameters so user input cannot inject SQL. If a write ends with `returning`, call it through `one`, `all`, or `scalar` so you receive the returned rows.

## Write with exec, batch, and tx

Pick the smallest write call that fits your work.

| Call    | Use it for                                | Commit                   | Fails                |
|---------|-------------------------------------------|--------------------------|----------------------|
| `exec`  | one statement                             | shared with other writes | alone                |
| `batch` | statements and jobs known before they run | shared, all or none      | all of them together |
| `tx`    | writes that depend on what reads found    | its own                  | all of them together |

```ts
await db.batch([
	sql`update accounts set balance = balance - ${amount} where id = ${from}`,
	sql`update accounts set balance = balance + ${amount} where id = ${to}`,
	sql`insert into transfers (from_id, to_id, amount) values (${from}, ${to}, ${amount})`,
])
```

```python
await db.batch([
    sql("update accounts set balance = balance - ? where id = ?", amount, from_id),
    sql("update accounts set balance = balance + ? where id = ?", amount, to_id),
    sql("insert into transfers (from_id, to_id, amount) values (?, ?, ?)", from_id, to_id, amount),
])
```

```go
err = db.Batch(ctx,
	sqldb.SQL(`update accounts set balance = balance - ? where id = ?`, amount, fromID),
	sqldb.SQL(`update accounts set balance = balance + ? where id = ?`, amount, toID),
	sqldb.SQL(`insert into transfers (from_id, to_id, amount) values (?, ?, ?)`, fromID, toID, amount),
)
```

```rust
db.batch([
    sql!("update accounts set balance = balance - ? where id = ?", amount, from),
    sql!("update accounts set balance = balance + ? where id = ?", amount, to),
    sql!("insert into transfers (from_id, to_id, amount) values (?, ?, ?)", from, to, amount),
])?;
```

A `batch` is one savepoint inside the next shared commit, so it costs about one write. Use `tx` when a write depends on what a read returns.

```ts
const booked = await db.tx(async tx => {
	const left = await tx.scalar<number>`select seats_left from flights where id = ${flightId}`
	if (left === 0) return false
	await tx.exec`update flights set seats_left = seats_left - 1 where id = ${flightId}`
	await tx.exec`insert into bookings (flight_id, user_id) values (${flightId}, ${userId})`
	return true
})
```

```python
async def book(tx: tinystore.SqlTx) -> bool:
    left = await tx.scalar(int, "select seats_left from flights where id = ?", flight_id)
    if left == 0:
        return False
    await tx.exec("update flights set seats_left = seats_left - 1 where id = ?", flight_id)
    await tx.exec("insert into bookings (flight_id, user_id) values (?, ?)", flight_id, user_id)
    return True


booked = await db.tx(book)
```

```go
var booked bool
err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	left, err := sqldb.Scalar[int64](ctx, tx, `select seats_left from flights where id = ?`, flightID)
	if err != nil || left == 0 {
		return err
	}
	if _, err := tx.Exec(ctx, `update flights set seats_left = seats_left - 1 where id = ?`, flightID); err != nil {
		return err
	}
	_, err = tx.Exec(ctx, `insert into bookings (flight_id, user_id) values (?, ?)`, flightID, userID)
	booked = err == nil
	return err
})
```

```rust
let booked = db.tx(|tx| -> tinystore::Result<bool> {
    let left: i64 = tx.scalar(sql!("select seats_left from flights where id = ?", flight_id))?;
    if left == 0 {
        return Ok(false);
    }
    tx.exec(sql!("update flights set seats_left = seats_left - 1 where id = ?", flight_id))?;
    tx.exec(sql!("insert into bookings (flight_id, user_id) values (?, ?)", flight_id, user_id))?;
    Ok(true)
})?;
```

When your function returns without an error, the transaction commits. Throwing or returning an error rolls everything back. If you catch an error from one call inside `tx`, earlier writes stay intact unless a `rollback` conflict clause fired.

`tx` runs once, never retries, and holds the writer alone for at most 5 seconds. Past 5 seconds, it rolls back and fails with `limit`. Never make HTTP calls inside `tx`.

Always use `tx` handles inside `tx`, never `db`. Using `db` fails with `invalid` in TypeScript, Python, and Rust. In Go, a `db` write waits until the 5-second rollback. A `db` read misses uncommitted rows.

- In TypeScript and Python, await every call inside `tx` before returning, or the transaction fails with `invalid`.
- In Rust, writing another file inside `tx` fails with `unavailable` if its transaction waits for this database.

A connection drop before the commit leaves rolls the transaction back and fails with `closed`. After the commit leaves, or if a cancel hits while waiting for the commit answer, it fails with `outcome unknown`. Read the rows before running the write again.

## Commit rows with buckets, queues, and files

Suppose an order row and a receipt job must both exist or neither. Open your bucket, queue, `once`, or files from `db`. They live in `sql/<name>.db`, so writes through `tx.with` commit or roll back with your rows.

```ts
const db = await store.database('shop', { migrations: `${import.meta.dirname}/migrations` })
const carts = db.bucket<string[]>('carts', { idle: '7d' })
const receipts = db.queue<{ orderId: number }>('receipts')

await db.tx(async tx => {
	const order = await tx.one<{ id: number }>`insert into orders (user_id, total, status, created_at)
		values (${userId}, ${total}, 'paid', ${Date.now()}) returning id`
	await tx.with(carts).delete(String(userId)) // the cart is emptied with the order, or not at all
	await tx.with(receipts).add({ orderId: order!.id }) // the receipt is sent only for an order that exists
})
```

```python
db = await store.database("shop", migrations=Path(__file__).parent / "migrations")
carts = db.bucket("carts", list[str], idle="7d")
receipts = db.queue("receipts", Receipt)


async def checkout(tx: tinystore.SqlTx) -> None:
    order = await tx.one(
        "insert into orders (user_id, total, status, created_at) values (?, ?, 'paid', ?) returning id",
        user_id, total, time.time_ns() // 1_000_000,
    )
    await tx.with_(carts).delete(str(user_id))
    await tx.with_(receipts).add(Receipt(order_id=order["id"]))


await db.tx(checkout)
```

```go
db, err := sqldb.Open(ctx, store, "shop", sqldb.Migrations(os.DirFS("migrations")))
carts, err := kv.OpenBucket[[]string](db, "carts", kv.Idle(7*24*time.Hour))
receipts, err := jobs.OpenQueue[Receipt](db, "receipts")

err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	orderID, err := sqldb.Scalar[int64](ctx, tx, `insert into orders (user_id, total, status, created_at)
		values (?, ?, 'paid', ?) returning id`, userID, total, time.Now().UnixMilli())
	if err != nil {
		return err
	}
	if _, err := carts.In(tx).Delete(ctx, strconv.FormatInt(userID, 10)); err != nil {
		return err
	}
	_, err = receipts.In(tx).Add(ctx, Receipt{OrderID: orderID})
	return err
})
```

```rust
let db = store.database("shop").migrations("migrations").open()?;
let carts = db.bucket::<Vec<String>>("carts").idle(Duration::from_hours(24 * 7)).open()?;
let receipts = db.queue::<Receipt>("receipts").open()?;

db.tx(|tx| -> tinystore::Result<()> {
    let order_id: i64 = tx.scalar(sql!(
        "insert into orders (user_id, total, status, created_at) values (?, ?, 'paid', ?) returning id",
        user_id,
        total,
        unix_millis(SystemTime::now())
    ))?;
    tx.with(&carts).delete(&user_id.to_string())?;
    tx.with(&receipts).add(&Receipt { order_id })?;
    Ok(())
})?;
```

If a job does not depend on a read, put `queue.adding(job)` in `db.batch`. It shares the commit with other writes and avoids holding the writer.

```ts
const indexing = db.queue<{ noteId: number }>('indexing')

await db.batch([
	sql`update notes set body = ${body} where id = ${noteId}`,
	indexing.adding({ noteId }), // written with the row, or not at all
])
```

```python
indexing = db.queue("indexing", Index)

await db.batch([
    sql("update notes set body = ? where id = ?", body, note_id),
    indexing.adding(Index(note_id=note_id)),  # written with the row, or not at all
])
```

```go
indexing, err := jobs.OpenQueue[Index](db, "indexing")

err = db.Batch(ctx,
	sqldb.SQL(`update notes set body = ? where id = ?`, body, noteID),
	indexing.Adding(Index{NoteID: noteID}), // written with the row, or not at all
)
```

```rust
let indexing = db.queue::<Index>("indexing").open()?;

db.batch([
    sql!("update notes set body = ? where id = ?", body, note_id).into(),
    indexing.adding(&Index { note_id }), // written with the row, or not at all
])?;
```

| Handle      | Inside `tx.with`                                                                | Notes                                                   |
|-------------|---------------------------------------------------------------------------------|---------------------------------------------------------|
| `db.bucket` | all bucket calls                                                                | shares the database writer                              |
| `db.once`   | `run`, `get`, `delete`                                                          | commits the answer with rows                            |
| `db.queue`  | `add`, `set`, `update`, `cancel`, `get`                                         | workers see the job only after commit                   |
| `db.files`  | `put`, `create`, `delete`, `copy`, `rename`, `clear`, `head`, `list`, `reserve` | bytes > 16 KiB sit in `sql/<name>.blobs/`, no nodes yet |
| `db.events` | `append`                                                                        | stays in `records.db`, forwarded after commit           |
| `channel`   | `publish`                                                                       | delivered only after commit                             |

Store-level handles (`store.bucket`, `store.queue`) live in separate files and cannot join `db.tx` or `db.batch`. A `db.files` folder can also be cleared and rewritten inside one `db.tx`.

## Handle write errors and values

| Error             | When                                              | Do                                       |
|-------------------|---------------------------------------------------|------------------------------------------|
| `conflict`        | a unique or primary key is taken                  | inspect `constraint` or read the row     |
| `invalid`         | foreign key, `check`, `not null`, bad type or SQL | fix the value or statement               |
| `limit`           | `tx` over 5 seconds, or `all` over memory         | do less, or read with `each` or `list`   |
| `unavailable`     | another write rolled back the shared commit       | run the write again                      |
| `outcome unknown` | sync failed or connection lost after commit left  | read what you wrote before writing again |

```ts
try {
	await users.insert({ email })
} catch (err) {
	if (err instanceof ConflictError && err.constraint?.columns.includes('email')) return taken()
	throw err
}
```

```python
try:
    await users.insert({"email": email})
except tinystore.ConflictError as err:
    if err.constraint and "email" in err.constraint.columns:
        return taken()
    raise
```

```go
_, err = users.Insert(ctx, User{Email: email})
var e *tinystore.Error
if errors.As(err, &e) && e.Kind == tinystore.Conflict && e.Constraint != nil && slices.Contains(e.Constraint.Columns, "email") {
	return taken()
}
```

```rust
match users.insert(&User { email, ..Default::default() }) {
    Err(err) if err.constraint().is_some_and(|c| c.columns.iter().any(|c| c == "email")) => return Ok(taken()),
    other => other?,
};
```

`constraint` gives `kind` (`unique`, `primaryKey`, `foreignKey`, `check`, or `notNull`), `table`, `columns`, or a check's `name`.

Whole numbers store as `integer`, and fractions as `real` with `NaN` refused. Booleans store as `1` or `0`, text as `text`, and bytes as `blob`. Objects and lists are refused unless wrapped in `sql.json(…)`. Missing `?` values are refused.

For safety with the shared writer, statements cannot attach files, start transactions, change pragmas, or create temporary objects.

## Stop a slow query

Cancel a read when a client disconnects or a timeout expires. TinyStore stops the SQLite statement and frees its reader connection.

```ts
import { withSignal } from '@tinyshed/tinystore'

// Bun.serve: request.signal aborts when the client goes away
const signal = AbortSignal.any([request.signal, AbortSignal.timeout(2000)])
const totals = await withSignal(signal, () =>
	db.all`select user_id, sum(total) from orders group by user_id`,
)
```

```python
# a web framework cancels the handler's task when the client goes away
async with asyncio.timeout(2):
    totals = await db.all("select user_id, sum(total) from orders group by user_id")
```

```go
// net/http cancels r.Context() when the client goes away
ctx, cancel := context.WithTimeout(r.Context(), 2*time.Second)
defer cancel()
totals, err := sqldb.All[Total](ctx, db, `select user_id, sum(total) from orders group by user_id`)
```

```rust
use tinystore::CancellationToken;

let token = CancellationToken::timeout(Duration::from_secs(2));
let totals: Vec<Total> = token.run(|| db.all("select user_id, sum(total) from orders group by user_id"))?;
```

| Language  | Cancel                   | Timeout                    |
|-----------|--------------------------|----------------------------|
| Bun, Node | `CancelledError`         | `CancelledError`           |
| Python    | `asyncio.CancelledError` | `TimeoutError`             |
| Go        | `context.Canceled`       | `context.DeadlineExceeded` |
| Rust      | `ErrorKind::Cancelled`   | `ErrorKind::Cancelled`     |

> [!WARNING]
> **A cancelled write may still commit**
> In Bun, Node, Python, and Go, cancelling returns right away, but a write already sent runs to its end on the store. Read what it wrote before retrying.

Queries inside a transaction also run to their end, stopped only by the 5-second transaction limit. Cancelling works on `open` and `connect` too.

## Skip backups, inspect columns, and relax durability

Pass `backup: false` to keep temporary data in `local/` instead of `sql/`. Backups and nodes skip it. A database name stays in one folder, so opening it the other way fails with `invalid`.

Pass `durability: 'os'` for cache databases you can rebuild. Writes skip syncing to disk and commit faster.

Use `db.describe` to read a query's result columns (`name`, `type`, `nullable`, `table`, `column`) without running it. Writes, including `returning`, fail with `invalid`. Run `tinystore types ./migrations/app --out src/db/app.gen.ts` to generate row types, and use `--check` in CI. It finds missing columns, nulls your types refuse, and an object or a number over a plain text column. Write `-- json` beside a column that holds JSON.

## Limits and defaults

| What                     | Limit or default                                       |
|--------------------------|--------------------------------------------------------|
| Database file            | `sql/<name>.db` (`local/<name>.db` if `backup: false`) |
| Transaction duration     | 5 seconds max                                          |
| Inlined `db.files`       | up to 16 KiB (larger in `sql/<name>.blobs/`)           |
| `returning` rows in `tx` | streamed in ~1 MiB parts over wire                     |
| Shared commit rollback   | other earlier writes fail `unavailable`, retry them    |

## See also

- [Migrations](migrations.md): schema files, drafts, `--additive`, and rollbacks.
- [Tables and queries](tables.md): the query builder, paging, `each`, and `include`.
- [Backup and encryption keys](../operate/backup-and-keys.md): what backups include and skip.
- [Rust with async](../start/rust-async.md): awaited SQL calls and drop rules.
