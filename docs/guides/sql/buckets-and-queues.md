# Buckets and queues in a database

A bucket or a queue opened from an application's database lives in that
database's file, beside its tables, and commits with its rows. An order and
the cart it empties, a note and the job that indexes it: both written, or
neither.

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

## What joins a transaction

| Handle                   | Inside `tx.with(…)`                                                             | Outside, as usual      |
|--------------------------|---------------------------------------------------------------------------------|------------------------|
| a bucket of the database | `get`, `set`, `delete` and the rest of a bucket's calls                         | every call             |
| once of the database     | `run`, `get`, `delete`                                                          | every call             |
| a queue of the database  | `add`, `set`, `update`, `cancel`, `get`                                         | `work`, `watch`, pages |
| a channel                | `publish`, handed over at the commit                                            | subscriptions          |
| files of the database    | `put`, `create`, `delete`, `copy`, `rename`, `head`, `list`, `clear`, `reserve` | reads, uploads         |
| a slot of its files      | `commit`, `cancel`                                                              | `put`, `upload`        |
| events of the database   | `append`, written to the stream at the commit                                   | every call             |
| a [mirror](mirror.md)    | `replace`, `upsert`, `diff`                                                     | every call, and runs   |

What the transaction writes through them commits with the rows, or not at
all, and what it reads sees what the transaction wrote. A worker never sees a
job before its commit (contract JOB-02), and a subscriber never receives a
message of a transaction that rolled back.

`db.once` keeps a request's answer in the commit of the rows it made, so that
a request sent twice makes one row. See [Commit the answer with your
rows](../kv/once.md#commit-the-answer-with-your-rows).

A job that does not depend on a read can go in a batch instead, with the
queue's `adding`. A batch shares its commit with other writes, and a
transaction does not. See [A row and its job in one
batch](writes.md#a-row-and-its-job-in-one-batch).

A bucket, a queue or a set of files of the store, `store.bucket(…)`, lives
in `kv.db`, `jobs.db` or `blobs/blobs.db`, another file with another writer,
so it cannot join a database's transaction. Open it from the database
instead.

## The same handle, another file

Outside a transaction, a database's bucket and queue are the handles of the
[KV](../kv/README.md) and [Jobs](../jobs/README.md) guides, with the same
calls: expiry, versions, workers, retries. What differs is where they live:

- their tables sit in `sql/<name>.db` under names that start with
  `_tinystore_`, and their schema is the engine's, kept apart from your
  migrations;
- they share the database's writer: a busy queue's claims wait behind the
  application's writes, and the other way round, which is the point and its
  cost;
- a backup, a copy on another node and a restore carry them with the rows.

## Files in a database

A set of files can live in the database too, so that a file and the row that
names it commit together. A plugin's package and its row in `plugins`, an
avatar and its user's row: both written, or neither.

```ts
const packages = db.files('packages')

await db.tx(async tx => {
	await tx.exec`insert into plugins (file) values (${'stripe-1.0.0.js'})`
	await tx.with(packages).put('stripe-1.0.0.js', pkg) // committed with the row, or not at all
})
const file = await packages.get('stripe-1.0.0.js')
```

```python
packages = db.files("packages")


async def install(tx: tinystore.SqlTx) -> None:
    await tx.exec("insert into plugins (file) values (?)", "stripe-1.0.0.js")
    await tx.with_(packages).put("stripe-1.0.0.js", package)  # committed with the row, or not at all


await db.tx(install)
file = await packages.get("stripe-1.0.0.js")
```

```go
packages, err := blobs.OpenFiles(db, "packages")

err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	if _, err := tx.Exec(ctx, "insert into plugins (file) values (?)", "stripe-1.0.0.js"); err != nil {
		return err
	}
	_, err := packages.In(tx).Put(ctx, "stripe-1.0.0.js", bytes.NewReader(pkg)) // committed with the row, or not at all
	return err
})
file, found, err := packages.Get(ctx, "stripe-1.0.0.js")
```

```rust
let db = store.database("app").migrations("migrations").open()?;
let packages = db.files("packages").open()?;

db.tx(|tx| -> tinystore::Result<()> {
    tx.exec(sql!("insert into plugins (file) values (?)", "stripe-1.0.0.js"))?;
    tx.with(&packages).put("stripe-1.0.0.js", &package)?; // committed with the row, or not at all
    Ok(())
})?;
let mut file = packages.get("stripe-1.0.0.js")?.expect("committed with its row");
```

- The files' rows sit in `sql/<name>.db` under names that start with
  `_tinystore_blobs_`. Bytes past 16 KiB lie in the folder beside the file,
  `sql/<name>.blobs/`.
- Inside the transaction, `put` writes the bytes to disk before the row that
  names them. If the transaction rolls back, the bytes are removed at once.
  If the process dies before the commit, the bytes stay unnamed, and the next
  open removes them. A row never names bytes that are not there.
- Inside a transaction, `put`, `create`, `delete`, `copy`, `rename` and
  `clear` join it, and `head` and `list` see what it wrote. An upload streams
  outside a transaction only: inside one, pass the bytes to `put`, which
  sends them whole. Read a file's bytes after the commit.
- Outside a transaction, the files have every call of [Blobs](../blobs/README.md),
  and they share the database's writer.
- A backup copies the files' bytes with the rows that name them.
- A node can't keep a database's files yet: `db.files` fails with an
  `invalid` error on a store that is a node.

### Replace a folder whole

A new version of a pack may hold fewer files than the old one. Clear the
pack's folder and write its files in the transaction that updates its row:
readers see the old version until the commit, and then only the new one
(contract BLOB-25).

```ts
await db.tx(async tx => {
	const brands = tx.with(packs.folder('brands'))
	await brands.clear() // every file the old version left
	await brands.put('icons/youtube.svg', svg)
	await tx.exec`update packs set version = 2 where name = 'brands'`
})
```

```python
async def replace(tx: tinystore.SqlTx) -> None:
    brands = tx.with_(packs.folder("brands"))
    await brands.clear()  # every file the old version left
    await brands.put("icons/youtube.svg", svg)
    await tx.exec("update packs set version = 2 where name = 'brands'")


await db.tx(replace)
```

```go
err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	brands := packs.Folder("brands").In(tx)
	if err := brands.Clear(ctx); err != nil { // every file the old version left
		return err
	}
	if _, err := brands.Put(ctx, "icons/youtube.svg", bytes.NewReader(svg)); err != nil {
		return err
	}
	_, err := tx.Exec(ctx, "update packs set version = 2 where name = 'brands'")
	return err
})
```

```rust
db.tx(|tx| -> tinystore::Result<()> {
    let brands = packs.folder("brands");
    let brands = tx.with(&brands);
    brands.clear()?; // every file the old version left
    brands.put("icons/youtube.svg", &svg)?;
    tx.exec(sql!("update packs set version = 2 where name = 'brands'"))?;
    Ok(())
})?;
```

- `clear` removes the files the folder held and those the transaction wrote
  there before it. What the transaction writes after it stays.
- `list` inside the transaction pages the folder as the transaction left it,
  with `prefix`, `after` and `limit` as outside one.

## A table's index

A search index can live in the database too, following a table: every change
of a row reaches it in the same commit. See [A table's
index](../search/table-index.md).

## Events

A stream of events opened from the database, `db.events('audit')`, stays in
`records.db`, and its appends in a transaction or a batch of the database
reach it when the rows commit. See [An audit that commits with the
change](../records/audit.md).

## Why not two files

Every engine has a file of its own so that no engine waits on another's
writer. The price is that no write is atomic across two files: saving an
order in `shop.db` and then adding a job to `jobs.db` leaves a moment when a
crash keeps one without the other. The usual cure is an outbox table and a
process that copies its rows into the queue. Opening the queue from the
database removes the moment instead, by the application's choice and never by
default. A stream of events opened from the database is that outbox, run by
the store: its events wait in the database's file until the store writes
them to the stream.

## See also

- [SQL](README.md): the engine's overview.
- [Jobs in your database](../jobs/your-database.md): the same from the
  queue's side.
- [Two engines in one file](../../handbook/start/directory.md#two-engines-in-one-file)
  in the Handbook.
