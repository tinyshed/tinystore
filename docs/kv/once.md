# Once

`once` runs a function once per key in the KV engine and keeps its answer. A retry with the same key gets that answer instead of running your work again.

```ts
const charges = store.once<Receipt>('charges', { keep: '1d' })

const receipt = await charges.run(request.headers.get('idempotency-key')!, () =>
	stripe.charge(order, { idempotencyKey: order.id }),
)
```

```python
charges = store.once("charges", Receipt, keep="1d")

receipt = await charges.run(request.headers["idempotency-key"], lambda: stripe.charge(order, idempotency_key=order.id))
```

```go
charges, err := kv.OpenOnce[Receipt](store, "charges", kv.Keep(24*time.Hour))

receipt, err := charges.Run(ctx, r.Header.Get("Idempotency-Key"), func(ctx context.Context) (Receipt, error) {
	return stripe.Charge(ctx, order, order.ID)
})
```

```rust
let charges = store.once::<Receipt>("charges").keep(Duration::from_hours(24)).open()?;

let receipt = charges.run(&idempotency_key, || stripe.charge(&order, &order.id))?;
```

If a retry arrives while the first call is still running, the second caller waits for the same answer. After `keep` ends, the same key runs your function again.

```scene
code ts
  const sent = await sends.run(request.headers['idempotency-key'], async () => {
    const { lastInsertRowid } = await db.exec`insert into messages …`
    return { id: Number(lastInsertRowid) }
  })
end
actor phone "Phone"     at 8,50  icon=smartphone
actor one   "Request 1" at 38,22 icon=server
actor two   "Request 2" at 38,80 icon=server
actor kv    "kv.db"     at 66,50 icon=database
actor db    "chat.db"   at 92,22 icon=database
link phone one
link phone two
link one kv
link two kv
link one db
set db "messages: 40"

step "The phone sends a message with the key k7q2. The answer is lost on the way back." line=1
  send phone -> one "POST k7q2"
  send one -> kv "run k7q2"
  set kv "k7q2: running"

step "The phone retries with the same key while Request 1 is still saving. Request 2 finds k7q2 running and waits for it." line=1
  send phone -> two "POST k7q2"
  send two -> kv "run k7q2"
  say two "waiting…"

step "Request 1 inserts the message once, and once keeps its answer under the key for a day." line=2-3
  send one -> db "insert"
  set db "messages: 41"
  send one -> kv "keep id 41"
  set kv "k7q2: id 41"

step "Request 2 gets the same answer. The phone sees message 41, and the chat saved it once." line=1
  send kv -> two "id 41" color=ok
  send two -> phone "200 id 41" color=ok
```

## Handle retries and crashes

| Key state      | What `run` does                               |
|----------------|-----------------------------------------------|
| Saved answer   | Returns it and skips your function.           |
| Running now    | Waits in any process and returns that answer. |
| Free           | Runs your function, saves and returns it.     |
| Function fails | Saves nothing. Next call runs again.          |
| Answer > 1 MiB | Returns it to waiters and saves nothing.      |

Calling `run` on the same key inside its own function fails with `invalid`. Unknown options fail when you open the handle.

> [!WARNING]
> **A crash can run the work twice**
> If the process dies after your function finishes and before the answer saves, the next call runs again. Pass the same key to payment providers, or use `db.once` for SQL writes. Return a declined card as an answer instead of throwing.

With a short `keep`, `once` also works as a shared memo. Waiters block until the run ends.

## Reject a different request on the same key

A client bug can reuse an old key for a new request. Pass `input` to reject a mismatch with `conflict`.

```ts
const receipt = await charges.run(key, { input: order }, () => stripe.charge(order))
// the same key with another order: ConflictError, naming the key
```

```python
receipt = await charges.run(key, lambda: stripe.charge(order), input=order)
# the same key with another order: ConflictError, naming the key
```

```go
receipt, err := charges.Run(ctx, key, func(ctx context.Context) (Receipt, error) {
	return stripe.Charge(ctx, order)
}, kv.Input(order))
// the same key with another order: tinystore.ErrConflict, naming the key
```

```rust
let receipt = charges.key(&key).input(&order).run(|| stripe.charge(&order))?;
// the same key with another order: ErrorKind::Conflict, naming the key
```

- TinyStore saves a digest of `input`, never `input` itself.
- A mismatch fails right away while the key is saved or running.
- Two inputs match when their JSON matches, in any language. Map key order does not matter, and `1` matches `1.0`.
- A call without `input` accepts any saved answer. An answer saved without `input` also matches any `input`.
- In TypeScript, `input: undefined` fails with `invalid`.

## Commit the answer with your rows

`store.once` writes to `kv.db`. If your work writes to SQL, a crash between the two files can insert rows twice. Use `db.once` inside `db.tx` instead.

```ts
const orders = db.once<Order>('orders', { keep: '1d' })

const order = await db.tx(tx =>
	tx.with(orders).run(key, { input: body }, async () => {
		const made = await tx.one<Order>`insert into orders (item) values (${body.item}) returning id, item`
		return made!
	}),
)
```

```python
orders = db.once("orders", Order, keep="1d")


async def place(tx: tinystore.SqlTx) -> Order:
    insert = "insert into orders (item) values (?) returning id, item"
    return await tx.with_(orders).run(key, lambda: tx.one(Order, insert, body.item), input=body)


order = await db.tx(place)
```

```go
orders, err := kv.OpenOnce[int64](db, "orders", kv.Keep(24*time.Hour))

var id int64
err = db.Tx(ctx, func(tx *sqldb.Tx) (err error) {
	id, err = orders.In(tx).Run(ctx, key, func(ctx context.Context) (int64, error) {
		return sqldb.Scalar[int64](ctx, tx, "insert into orders (item) values (?) returning id", body.Item)
	}, kv.Input(body))
	return err
})
```

```rust
let orders = db.once::<i64>("orders").keep(Duration::from_hours(24)).open()?;

let id = db.tx(|tx| {
    tx.with(&orders).key(&key).input(&body).run(|| {
        tx.scalar::<i64>(sql!("insert into orders (item) values (?) returning id", &body.item))
    })
})?;
```

Your function must write through `tx`. After the commit, both the rows and the answer exist, or neither does.

| Event                      | Result                                              |
|----------------------------|-----------------------------------------------------|
| Process dies before commit | Nothing saves. The next call runs again.            |
| Two transactions, same key | The second waits and returns the first answer.      |
| Outside call meets tx      | It waits for commit and returns the answer.         |
| Tx meets outside run       | The transaction fails with `conflict`.              |
| Function fails             | Nothing saves. Tx rolls back unless caught.         |
| Answer > 1 MiB             | Run fails so rows cannot commit without the answer. |

Outside `db.tx`, `db.once` works like `store.once` in that database file. Inside `db.tx`, a `fresh` handle returns stale answers without rebuilding.

## Serve an old answer while rebuilding

Set `fresh` shorter than `keep` to return an old answer right away while one background build refreshes it.

```ts
const books = store.once<GradeBook>('cabinet-books', { fresh: '10m', keep: '12h' })

const { value, age, stale } = await books.fetch(String(userId), () => cabinet.book(userId))
const book = await books.run(String(userId), () => cabinet.book(userId)) // the value alone
await books.under(courseId).clear() // a branch and every branch under it, in one commit
```

```python
books = store.once("cabinet-books", GradeBook, fresh="10m", keep="12h")

answer = await books.fetch(str(user_id), lambda: cabinet.book(user_id))  # answer.value, .age, .stale
book = await books.run(str(user_id), lambda: cabinet.book(user_id))
await books.under(course_id).clear()
```

```go
books, err := kv.OpenOnce[GradeBook](store, "cabinet-books", kv.Fresh(10*time.Minute), kv.Keep(12*time.Hour))

answer, err := books.Fetch(ctx, strconv.Itoa(userID), func(ctx context.Context) (GradeBook, error) { return cabinet.Book(ctx, userID) })
// answer.Value, answer.Age, answer.Stale
err = books.Under(courseID).Clear(ctx)
```

```rust
let books = store.once::<GradeBook>("cabinet-books").fresh(Duration::from_mins(10)).keep(Duration::from_hours(12)).open()?;

let cabinet = cabinet.clone(); // the build may outlive the call, so it owns what it uses
let answer = books.fetch(user_id, move || cabinet.book(user_id))?; // answer.value, answer.age, answer.stale
books.under(course_id).clear()?;
```

| Answer age                 | Caller receives            | Background build     |
|----------------------------|----------------------------|----------------------|
| Younger than `fresh`       | Saved answer               | None                 |
| Between `fresh` and `keep` | Old answer (`stale: true`) | One build runs       |
| Older than `keep` or none  | New answer                 | One build. All wait. |

- One build runs per key across clients, or per node on a copy.
- A failed build keeps the old answer and pauses retries in memory. The pause is 1/10 of `fresh`, from 1 s to 1 min.
- `age` comes from the expiry time, so changing `keep` shifts `age`.
- `clear` removes a branch and its child branches. A build running for a cleared, deleted, or expired key saves nothing.
- In Rust, `.fresh()` opens a `Fresh` handle with at most four background builds. In async Rust, pass `.spawn(...)` or opening fails with `invalid`.
- In TypeScript, Python, and Go, builds run in your process and stop on close or disconnect.

## Encrypt saved answers

Open `once` with `encrypted` to seal saved answers with the store key.

```ts
const books = store.once<GradeBook>('grade-books', { fresh: '10m', keep: '1h', encrypted: true })

const book = await books.run(String(userId), () => cabinet.book(userId))
const moved = await books.reseal() // after a key rotation: answers sealed again with the new key
```

```python
books = store.once("grade-books", GradeBook, fresh="10m", keep="1h", encrypted=True)

book = await books.run(str(user_id), lambda: cabinet.book(user_id))
moved = await books.reseal()
```

```go
books, err := kv.OpenOnce[GradeBook](store, "grade-books", kv.Encrypted(), kv.Fresh(10*time.Minute), kv.Keep(time.Hour))

book, err := books.Run(ctx, strconv.Itoa(userID), func(ctx context.Context) (GradeBook, error) { return cabinet.Book(ctx, userID) })
moved, err := books.Reseal(ctx)
```

```rust
let books = store.once::<GradeBook>("grade-books").encrypted().fresh(Duration::from_mins(10)).keep(Duration::from_hours(1)).open()?;

let book = books.run(user_id, move || cabinet.book(user_id))?;
let moved = books.reseal()?;
```

Keys are not encrypted, so keep secrets in the answer. A name remembers if it is encrypted, and opening it the other way fails with `invalid`. Read-only connections cannot open an encrypted `once`. After a key rotation, call `reseal`. On a copy node, both nodes need the same key.

## Limits and defaults

| Setting             | Value                             |
|---------------------|-----------------------------------|
| `keep`              | 1 day                             |
| `fresh`             | none, must be shorter than `keep` |
| `encrypted`         | off                               |
| Pause after failure | 1/10 of `fresh`, 1 s to 1 min     |
| Saved answer        | 1 MiB max, `input` not counted    |
| `input`             | none, only its digest is saved    |

## See also

- [KV](README.md): buckets, expiry, branches, and transactions.
- [Backup and encryption keys](../operate/backup-and-keys.md): key storage and rotation.
- [Rust with async](../start/rust-async.md): `spawn` and dropped futures.
- [API reference](../reference/api.md): every KV call in each language.
