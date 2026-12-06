## sql

The application's own databases under `tinystore::aio`. The handles are new
types with the blocking names, `aio::sql::Database`, `aio::sql::DatabaseBuilder`,
`aio::sql::Table<T>` and `aio::sql::Query<T>` (the module path is question 1);
everything else is `tinystore::sql`'s, used as it is: `Sql` and `sql!`, `Done`,
`Page<T>`, `Write`, `Upsert`, `Direction`, `Migrations`, the pieces
(`sql::eq`, `sql::or`, `sql::value`…) and the transaction's `sql::Tx`.

What holds for every call below:

- A call converts its arguments and clones its handle when it is made, so
  its future borrows nothing and is `Send + 'static`: `tokio::spawn(db.exec(q))`
  works, and so does a `join_all` of reads. Nothing runs before the first poll.
- A row type is `DeserializeOwned + Send + 'static`: a read's rows are decoded
  on the pool thread that read them, not on the executor (question 2).
- Every read of sql is a statement, so none is a point read: each runs on the
  store's read pool. A statement that turns out to write, one with
  `returning`, goes on from there to the writer's completion and frees the
  pool thread, as `rows_then` does for the wire today.
- A read dropped stops (STORE-09); a write polled commits; a transaction
  polled runs to its end or its five seconds (SQL-07).

### Database

Reads and writes, blocking:

```rust
use tinystore::{Store, sql};

let store = Store::open("data", Default::default())?;
let db = store.database("app").migrations("migrations").open()?;
let mine: Vec<Note> = db.all(sql!("select id, title, done from notes where author_id = ?", user_id))?;
let left: i64 = db.scalar(sql!("select count(*) from notes where author_id = ? and not done", user_id))?;
let done = db.exec(sql!("insert into notes (id, author_id, title) values (?, ?, ?)", id, user_id, "Buy milk"))?;
```

The same, aio:

```rust
use tinystore::aio::Store;
use tinystore::sql;

let store = Store::open("data", Default::default())?;
let db = store.database("app").migrations("migrations").open()?; // plain: a first open may migrate
let mine: Vec<Note> = db.all(sql!("select id, title, done from notes where author_id = ?", user_id)).await?;
let left: i64 = db.scalar(sql!("select count(*) from notes where author_id = ? and not done", user_id)).await?;
let done = db.exec(sql!("insert into notes (id, author_id, title) values (?, ?, ?)", id, user_id, "Buy milk")).await?;
```

A row and its job in one batch, blocking:

```rust
let indexing = db.queue::<Index>("indexing").open()?;
db.batch([
    sql!("update notes set body = ? where id = ?", body, note).into(),
    indexing.adding(&Index { note }), // written with the row, or not at all
])?;
```

aio:

```rust
let indexing = db.queue::<Index>("indexing").open()?; // an aio::jobs::Queue<Index>
db.batch([
    sql!("update notes set body = ? where id = ?", body, note).into(),
    indexing.adding(&Index { note }), // plain: it builds the write, the batch runs it
])
.await?;
```

A transaction, blocking:

```rust
let booked = db.tx(|tx| -> tinystore::Result<bool> {
    let left: i64 = tx.scalar(sql!("select seats_left from flights where id = ?", flight_id))?;
    if left == 0 {
        return Ok(false);
    }
    tx.exec(sql!("update flights set seats_left = seats_left - 1 where id = ?", flight_id))?;
    tx.with(&receipts).add(&Receipt { flight_id, user_id })?;
    Ok(true)
})?;
```

aio: the closure is the blocking one, word for word, made `move`:

```rust
let receipts = receipts.clone(); // an aio::jobs::Queue<Receipt>, moved into the closure
let booked = db
    .tx(move |tx| -> tinystore::Result<bool> {
        let left: i64 = tx.scalar(sql!("select seats_left from flights where id = ?", flight_id))?;
        if left == 0 {
            return Ok(false);
        }
        tx.exec(sql!("update flights set seats_left = seats_left - 1 where id = ?", flight_id))?;
        tx.with(&receipts).add(&Receipt { flight_id, user_id })?;
        Ok(true)
    })
    .await?;
```

- The closure gets the same `sql::Tx`, and calls on it are not awaited: it
  holds the file's writer, and an `.await` inside would hold it across the
  program's own waits. The handbook's rule stands: nothing that waits on the
  world inside a transaction.
- It is `FnOnce(&sql::Tx<'_>) -> Result<T, E> + Send + 'static`, with `T` and
  `E` `Send + 'static`: it runs on a store thread after `tx` returned, so it
  owns what it uses. A borrowing closure would be unsound once its future is
  forgotten (question 4).
- It runs on the database's line of the store's pool, `sql <name>`, the line
  the wire's transactions take already (wire/sql.rs:564): one transaction of a
  database at a time, in the order they were polled, across aio callers and
  wire clients. A hundred waiting hold one thread, not a hundred, which is
  what wire/workers.rs:89-95 says went wrong when each waited on its own
  thread for the writer's mutex.
- Its five seconds count from its first poll, the wait in the line included,
  as the blocking call's count from the call, the wait for the writer
  included.
- A bucket, a queue, a channel or a table's index joins as it does in a
  blocking transaction, `tx.with(&receipts)` with an aio handle (question 6).

A slow query whose caller left, blocking:

```rust
let token = CancellationToken::timeout(Duration::from_secs(2));
let totals: Vec<Total> = token.run(|| db.all("select user_id, sum(total) from orders group by user_id"))?;

let token = CancellationToken::new();
for query in queries {
    let (db, token) = (db.clone(), token.clone());
    tokio::task::spawn_blocking(move || token.run(|| db.all::<serde_json::Value>(query)));
}
token.cancel(); // every query still running stops with ErrorKind::Cancelled
```

aio: dropping the future is the cancel.

```rust
let totals = db.all::<Total>("select user_id, sum(total) from orders group by user_id");
let totals = tokio::time::timeout(Duration::from_secs(2), totals).await;
// Err(Elapsed): the future was dropped, its statement interrupted, its reader given back

let reads = queries.iter().map(|query| db.all::<serde_json::Value>(query.as_str()));
let panels = futures::future::join_all(reads).await;
// the handler dropped when its client leaves drops every panel's read, and each stops
```

| Blocking                                                                  | aio                                                                                                 | Runs                                                                      | A dropped future                                                                            |
|---------------------------------------------------------------------------|-----------------------------------------------------------------------------------------------------|---------------------------------------------------------------------------|---------------------------------------------------------------------------------------------|
| `Store::database(&self, name: &str) -> DatabaseBuilder`                   | `aio::Store::database(&self, name: &str) -> aio::sql::DatabaseBuilder`                              | plain                                                                     |                                                                                             |
| `DatabaseBuilder::migrations(self, impl Into<Migrations>) -> Self`        | the same                                                                                            | plain                                                                     |                                                                                             |
| `DatabaseBuilder::durability(self, Durability) -> Self`                   | the same                                                                                            | plain                                                                     |                                                                                             |
| `DatabaseBuilder::open(self) -> Result<Database>`                         | `open(self) -> Result<aio::sql::Database>`                                                          | stays blocking: a first open applies and checks the migrations            |                                                                                             |
| `Database::name(&self) -> &str`                                           | the same                                                                                            | plain                                                                     |                                                                                             |
| `all<T>(&self, statement: impl Into<Sql>) -> Result<Vec<T>>`              | `async fn all<T>(&self, statement: impl Into<Sql>) -> Result<Vec<T>>`                               | pool; a statement that writes goes on to the writer's completion          | a read stops: statement interrupted, reader back; one that writes commits, its rows dropped |
| `one<T>(&self, statement: impl Into<Sql>) -> Result<Option<T>>`           | `async fn one<T>(&self, statement: impl Into<Sql>) -> Result<Option<T>>`                            | as `all`                                                                  | as `all`                                                                                    |
| `scalar<T>(&self, statement: impl Into<Sql>) -> Result<T>`                | `async fn scalar<T>(&self, statement: impl Into<Sql>) -> Result<T>`                                 | as `all`                                                                  | as `all`                                                                                    |
| `exec(&self, statement: impl Into<Sql>) -> Result<Done>`                  | `async fn exec(&self, statement: impl Into<Sql>) -> Result<Done>`                                   | writer's completion                                                       | polled: commits, its `Done` dropped; unpolled: nothing                                      |
| `batch<I>(&self, writes: I) -> Result<Vec<Done>>`                         | `async fn batch<I>(&self, writes: I) -> Result<Vec<Done>>`                                          | writer's completion                                                       | polled: all of it commits or none, its `Done`s dropped                                      |
| `tx<T, E>(&self, work: impl FnOnce(&Tx) -> Result<T, E>) -> Result<T, E>` | `async fn tx<T, E>(&self, work: impl FnOnce(&Tx) -> Result<T, E> + Send + 'static) -> Result<T, E>` | pool, on the database's line                                              | polled: runs to its end or its bound, commits or rolls back, its value dropped              |
| `table<T>(&self, name: &str) -> Table<'static, T>`                        | `table<T>(&self, name: &str) -> aio::sql::Table<T>`                                                 | plain: costs nothing until its first call                                 |                                                                                             |
| `bucket<V>(&self, name: &str) -> kv::BucketBuilder<V>`                    | `bucket<V>(&self, name: &str) -> aio::kv::BucketBuilder<V>`                                         | plain; its `open` stays blocking, its calls are kv's section              |                                                                                             |
| `queue<V>(&self, name: &str) -> jobs::QueueBuilder<V>`                    | `queue<V>(&self, name: &str) -> aio::jobs::QueueBuilder<V>`                                         | plain; its `open` stays blocking, its calls are jobs' section             |                                                                                             |
| `search_index<T>(&self, name: &str) -> search::TableIndexBuilder<T>`      | `search_index<T>(&self, name: &str) -> aio::search::TableIndexBuilder<T>`                           | plain; its `open` stays blocking, its calls are search's section          |                                                                                             |
| `drop_search_index(&self, name: &str) -> Result<bool>`                    | `async fn drop_search_index(&self, name: &str) -> Result<bool>`                                     | pool, on the database's line: it is a transaction                         | polled: the triggers come off in one commit or not at all, the answer dropped               |
| `Queue::adding(&self, value: &V) -> Write`                                | `aio::jobs::Queue::adding(&self, value: &V) -> Write`                                               | plain: checks the call and encodes the value; the batch runs it           |                                                                                             |
| `JobCall::adding(self, value: &V) -> Write`                               | the aio job call's `adding(self, value: &V) -> Write`                                               | plain                                                                     |                                                                                             |
| none                                                                      | `From<sql::Database> for aio::sql::Database`, `blocking(&self) -> &sql::Database`                   | plain: one `Arc` either way, as `aio::Store::from` and `store.blocking()` |                                                                                             |

How each is built:

- `all`, `one`, `scalar`: a pool job runs `Database::rows_then`
  (sql/database.rs:247) under the future's token: its read branch reads on
  that thread (:254-261), its write branch hands the statement to
  `File::submit` (:263-266) and the pool thread is free. The future's drop
  cancels the token, which interrupts the reader (sqlite/readers.rs:341-346).
- `exec`, `batch`: `Database::exec_then` (sql/database.rs:214) and
  `batch_then` (:227), which queue the write through `File::submit`
  (sqlite/file.rs:200) and answer on the committing thread. Both lead the
  commit on the caller's thread when nobody leads (sqlite/group.rs:165),
  which an aio write must not do: see core.
- `tx`: `Database::tx` (sql/database.rs:190) as it is, run as a job of the
  database's line (wire/workers.rs:97); its value, error or panic go back to
  the future.
- `drop_search_index`: inside.rs:116, which takes the index's change lock and
  runs `File::transaction` (search/rebuild.rs:380-392): a line job, as `tx`.

### Table and Query

Blocking:

```rust
let orders = db.table::<Order>("orders");
let open = orders
    .filter(sql::eq("user_id", &user_id))
    .filter(sql::is_in("status", &["pending", "paid"]))
    .order_by("id", Direction::Desc)
    .limit(20)
    .all()?;
let newest = orders.filter(sql::eq("user_id", &user_id)).order_by("id", Direction::Desc);
let page = newest.list(50, None)?;
let order = orders.insert(&Order { id: 0, user_id, total, status: "pending".into(), created_at })?;
orders.filter(sql::eq("id", &order.id)).update([("status", sql::value("paid"))])?;
```

aio: the builder is the same and plain; the call that ends it is awaited.

```rust
let orders = db.table::<Order>("orders"); // an aio::sql::Table<Order>
let open = orders
    .filter(sql::eq("user_id", &user_id))
    .filter(sql::is_in("status", &["pending", "paid"]))
    .order_by("id", Direction::Desc)
    .limit(20)
    .all()
    .await?;
let newest = orders.filter(sql::eq("user_id", &user_id)).order_by("id", Direction::Desc);
let page = newest.list(50, None).await?;
let order = orders.insert(&Order { id: 0, user_id, total, status: "pending".into(), created_at }).await?;
orders.filter(sql::eq("id", &order.id)).update([("status", sql::value("paid"))]).await?;
```

Rows that include rows read the same way: `include` takes an
`&aio::sql::Query<C>`, and `.all().await` runs the one statement.

```rust
let latest = db
    .table::<Order>("orders as o")
    .select::<OrderLine>("o.id, o.total")
    .filter("o.user_id = u.id")
    .order_by("o.id", Direction::Desc)
    .limit(3);
let customers = db.table::<Customer>("users as u").include("orders", &latest).all().await?;
```

| Blocking                                                                 | aio                                                                        | Runs                                                | A dropped future                               |
|--------------------------------------------------------------------------|----------------------------------------------------------------------------|-----------------------------------------------------|------------------------------------------------|
| `Table::name(&self) -> &str`                                             | the same                                                                   | plain                                               |                                                |
| `Table::insert(&self, row: &T) -> Result<T>`                             | `async fn insert(&self, row: &T) -> Result<T>`                             | writer's completion; the row is encoded at the call | polled: commits, the row it gives back dropped |
| `Table::insert_all(&self, rows: &[T]) -> Result<Vec<T>>`                 | `async fn insert_all(&self, rows: &[T]) -> Result<Vec<T>>`                 | writer's completion                                 | polled: all of them commit or none             |
| `Table::upsert(&self, row: &T, upsert: Upsert) -> Result<Option<T>>`     | `async fn upsert(&self, row: &T, upsert: Upsert) -> Result<Option<T>>`     | writer's completion                                 | polled: commits                                |
| `Query`'s steps, `filter` to `offset`, each `(&self, …) -> Query`        | the same, each giving an `aio::sql::Query`                                 | plain: each builds the next query                   |                                                |
| `Query::to_sql(&self) -> Result<Sql>`                                    | the same                                                                   | plain                                               |                                                |
| `Query::all(&self) -> Result<Vec<T>>`                                    | `async fn all(&self) -> Result<Vec<T>>`                                    | pool                                                | stops: statement interrupted, reader back      |
| `Query::one(&self) -> Result<Option<T>>`                                 | `async fn one(&self) -> Result<Option<T>>`                                 | pool                                                | stops                                          |
| `Query::scalar<V>(&self) -> Result<V>`                                   | `async fn scalar<V>(&self) -> Result<V>`                                   | pool                                                | stops                                          |
| `Query::count(&self) -> Result<u64>`                                     | `async fn count(&self) -> Result<u64>`                                     | pool                                                | stops                                          |
| `Query::explain(&self) -> Result<Vec<String>>`                           | `async fn explain(&self) -> Result<Vec<String>>`                           | pool                                                | stops                                          |
| `Query::list(&self, limit: u64, after: Option<&str>) -> Result<Page<T>>` | `async fn list(&self, limit: u64, after: Option<&str>) -> Result<Page<T>>` | pool                                                | stops; no cursor was given out                 |
| `Query::update<I, S>(&self, sets: I) -> Result<Done>`                    | `async fn update<I, S>(&self, sets: I) -> Result<Done>`                    | writer's completion                                 | polled: commits                                |
| `Query::delete(&self) -> Result<Done>`                                   | `async fn delete(&self) -> Result<Done>`                                   | writer's completion                                 | polled: commits                                |

The steps are `filter`, `select`, `include`, `join`, `left_join`, `group_by`,
`having`, `order_by`, `order_by_sql`, `limit` and `offset`, and `select::<S>`
changes the row type, as in the blocking builder.

How each is built:

- The builder's steps clone `Parts` (sql/query.rs:130) as they do today; only
  the runner differs, an `aio::sql::Database` where the blocking query holds
  a `Runner` (:23).
- A read renders its statement on the calling thread (`render`, :631; a
  count's, :404-417; a page's keyset, :546-560), runs it as a pool job,
  and finishes there: decoding with the nesting (:524), or a page's cursor
  from its last row (:561-566). The blocking calls do the three in one
  function today; see core.
- A write renders its statement at the call (`insert_of`, :759; the upsert's
  text, :259-282; an update's, :431-453) and sends it to the writer: `exec_then`
  for `update` and `delete`, the write branch of `rows_then` for the inserts
  and the upsert, whose `returning *` gives the rows back. A builder's write
  is known to write, so it skips the reader's probe (sql/database.rs:254).

### The transaction's own calls

Inside the closure of `aio::sql::Database::tx` everything is the blocking
`sql::Tx`, unchanged: `tx.all`, `tx.one`, `tx.scalar`, `tx.exec`,
`tx.table(…)` and its queries, `tx.with(&handle)`. They run on the line's
thread, which holds the writer; none is awaited.
