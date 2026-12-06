# Search

`tinystore::aio::search` mirrors `tinystore::search`: the same handles,
builders and answers by name, each call that reads, writes or waits awaited.
A set and a delete are writes, queued at the writer of `search.db` and answered
by its commit; a search, a status and a list read on the store's read pool;
`get` is a point read, answered on the polling thread; `ready` is a waiter.
Opening an index stays a plain call, as opening every handle does, and a
search inside a transaction stays blocking, inside the transaction's closure.

The answers are the same types, not copies: `Found`, `Hit`, `Status`,
`Listed`, `Maintenance`, `Rebuild`, `Condition` and the filters `eq`,
`is_in`, `range`, `missing`, `or` and `and` are re-exported from
`tinystore::search`, so a program moves to async by adding `aio::` to its
imports.

## An index of documents

Blocking:

```rust
use tinystore::search::{self, eq};

let articles = store.index::<Article>("articles").field("title", 2.0).field("body", 1.0).filters(["author_id"]).open()?;

articles.set("a-17", &bread)?;
articles.set_many([("a-18", &rye), ("a-19", &spelt)])?;
let found = articles.search("хлеба").filter(eq("author_id", &42)).run()?;
let one: Option<Article> = articles.get("a-17")?;
let gone: bool = articles.delete("a-17")?;
articles.ready()?;
```

aio:

```rust
use tinystore::aio::search::{self, eq};

let articles = store.index::<Article>("articles").field("title", 2.0).field("body", 1.0).filters(["author_id"]).open()?;

articles.set("a-17", &bread).await?;
articles.set_many([("a-18", &rye), ("a-19", &spelt)]).await?;
let found = articles.search("хлеба").filter(eq("author_id", &42)).run().await?;
let one: Option<Article> = articles.get("a-17").await?;
let gone: bool = articles.delete("a-17").await?;
articles.ready().await?;
```

A document with its vector, and a search by a vector or by both, the same way:

```rust
let docs = store.index::<Doc>("docs").fields(["title", "text"]).vectors(1024).open()?;

docs.id("d-1").vector(&embed("Bread at home …")).set(&bread)?;                // blocking
let found = docs.search(question).vector(&embed(question)).run()?;

docs.id("d-1").vector(&embed("Bread at home …")).set(&bread).await?;          // aio
let found = docs.search(question).vector(&embed(question)).run().await?;
```

A search an HTTP handler awaits stops when its client goes away or its time
runs out, its reader back at once:

```rust
let found = tokio::time::timeout(Duration::from_secs(2), articles.search(&text).run()).await;
```

- A set, a `set_many` or a delete that was polled commits, whether or not
  anyone still waits; its answer is dropped. Its JSON and its words are made
  at its first poll, and the next search sees it once the future is ready.
- A search that is dropped stops: its token is cancelled, its statement
  interrupted, and its reader goes back. Its text, its limit and offset, its
  filters and its vector's numbers are checked at the first poll, so a
  search refused for them never reaches the pool.
- `ready` waits for a rebuild without a thread: dropping it stops the wait,
  never the rebuild, which goes on in the background. On a store opened
  without background work, `ready` runs the maintenance itself, as today, on
  the pool's thread, and a pass it began runs to its end.

## A table's index

Blocking:

```rust
let db = store.database("blog").migrations("migrations").open()?;
let articles = db.search_index::<Article>("articles_search").table("articles").key("slug").field("title", 2.0).field("body", 1.0).open()?;
articles.ready()?;

let found = articles.search("хлеба").run()?;
let seen = db.tx(|tx| -> tinystore::Result<usize> {
    tx.exec(sql!("update articles set title = ? where slug = ?", "Хлеб без дрожжей", "bread"))?;
    Ok(tx.with(&articles).search("дрожжей").run()?.hits.len()) // 1: the transaction's own write
})?;
db.drop_search_index("articles_search")?;
```

aio:

```rust
let db = store.database("blog").migrations("migrations").open()?;
let articles = db.search_index::<Article>("articles_search").table("articles").key("slug").field("title", 2.0).field("body", 1.0).open()?;
articles.ready().await?;

let found = articles.search("хлеба").run().await?;
let seen = db.tx({
    let articles = articles.clone();
    move |tx| -> tinystore::Result<usize> {
        tx.exec(sql!("update articles set title = ? where slug = ?", "Хлеб без дрожжей", "bread"))?;
        Ok(tx.with(&articles).search("дрожжей").run()?.hits.len()) // blocking, as every call in a transaction
    }
}).await?;
db.drop_search_index("articles_search").await?;
```

- A table's index has no set or delete: its rows are the table's, written by
  the database's own calls, and the index changes in their commit.
- A hit's row is read in the snapshot its search read, on the pool's thread,
  as today.
- `tx.with(&articles)` takes the async handle and gives the blocking
  `TxTableIndex`, whose `run` steps the transaction's writer on the
  transaction's own thread. Whether the closure is `'static`, as here, is the
  sql section's call.

## The store's calls

Blocking:

```rust
let indexes = tinystore::search::list(&store)?;
store.drop_index("products")?;
let done = tinystore::search::maintain(&store)?;
```

aio:

```rust
let indexes = tinystore::aio::search::list(&store).await?;
store.drop_index("products").await?;
let done = tinystore::aio::search::maintain(&store).await?;
```

- A drop of an index is a transaction that waits for the sets in flight, on
  the pool's thread; once polled it runs to its end, and the index's rows go
  in the background as today.
- `maintain` is the store's maintenance run now, for a store opened without
  background work: a commit a step, on the pool's thread, to its end.

## Every call

Where a call runs: **none**, a builder that reads and writes nothing; **plain**,
a blocking call kept blocking; **inline**, on the polling thread; **pool**, on
the store's read pool; **writer**, queued at the file's writer and answered by
its commit; **waiter**, a waker kept in the engine; **tx**, inside a
transaction's closure on its thread.

| Blocking                                                                                                                                    | aio                                                                                  | Runs   | A drop                                                   |
|---------------------------------------------------------------------------------------------------------------------------------------------|--------------------------------------------------------------------------------------|--------|----------------------------------------------------------|
| `Store::index::<T>(&self, name) -> IndexBuilder<'_, T>`                                                                                     | `aio::Store::index::<T>(&self, name) -> aio::search::IndexBuilder<'_, T>`            | none   | —                                                        |
| `IndexBuilder::{field, fields, filters, typo_tolerance, vectors, recall, vector_weight, rerank, rebuild}(self, …) -> Self`                  | the same                                                                             | none   | —                                                        |
| `IndexBuilder::open(self) -> Result<Index<T>>`                                                                                              | `open(self) -> Result<aio::search::Index<T>>`                                        | plain  | —                                                        |
| `IndexBuilder::reindex(self) -> Result<Index<T>>`                                                                                           | `reindex(self) -> Result<aio::search::Index<T>>`                                     | plain  | —                                                        |
| `Index::name(&self) -> &str`                                                                                                                | the same                                                                             | none   | —                                                        |
| `Index::get(&self, id: impl Key) -> Result<Option<T>>`                                                                                      | `async fn get(&self, id: impl Key) -> Result<Option<T>>`                             | inline | answered at its first poll: nothing to stop              |
| `Index::set(&self, id: impl Key, value: &T) -> Result<()>`                                                                                  | `async fn set(&self, id: impl Key, value: &T) -> Result<()>`                         | writer | polled, it commits; its answer is dropped                |
| `Index::id(&self, id: impl Key) -> DocumentCall<'_, T>`                                                                                     | `id(&self, id: impl Key) -> aio::search::DocumentCall<'_, T>`                        | none   | —                                                        |
| `DocumentCall::vector(self, &[f32]) -> Self`, `without_vector(self) -> Self`                                                                | the same                                                                             | none   | —                                                        |
| `DocumentCall::set(self, value: &T) -> Result<()>`                                                                                          | `async fn set(self, value: &T) -> Result<()>`                                        | writer | polled, it commits; its answer is dropped                |
| `Index::set_many(&self, impl IntoIterator<Item = impl Document<'v, T>>) -> Result<()>`                                                      | `async fn set_many(&self, …) -> Result<()>`                                          | writer | polled, all of it commits or none; its answer is dropped |
| `Index::delete(&self, id: impl Key) -> Result<bool>`                                                                                        | `async fn delete(&self, id: impl Key) -> Result<bool>`                               | writer | polled, it commits; its answer is dropped                |
| `Index::search(&self, text: &str) -> SearchCall<'_, T>`                                                                                     | `search(&self, text: &str) -> aio::search::SearchCall<'_, T>`                        | none   | —                                                        |
| `Index::search_vector(&self, &[f32]) -> SearchCall<'_, T>`                                                                                  | `search_vector(&self, &[f32]) -> aio::search::SearchCall<'_, T>`                     | none   | —                                                        |
| `SearchCall::{vector, vector_weight, rerank, filter, limit, offset}(self, …) -> Self`                                                       | the same                                                                             | none   | —                                                        |
| `SearchCall::run(self) -> Result<Found<T>>`                                                                                                 | `async fn run(self) -> Result<Found<T>>`                                             | pool   | stops: its statement interrupted, its reader back        |
| `Index::status(&self) -> Result<Status>`                                                                                                    | `async fn status(&self) -> Result<Status>`                                           | pool   | stops                                                    |
| `Index::ready(&self) -> Result<()>`                                                                                                         | `async fn ready(&self) -> Result<()>`                                                | waiter | stops the wait; the rebuild goes on                      |
| `Store::drop_index(&self, name) -> Result<bool>`                                                                                            | `async fn drop_index(&self, name) -> Result<bool>`                                   | pool   | polled, it runs to its end                               |
| `search::list(&Store) -> Result<Vec<Listed>>`                                                                                               | `aio::search::list(&aio::Store) -> Result<Vec<Listed>>`, async                       | pool   | stops                                                    |
| `search::maintain(&Store) -> Result<Maintenance>`                                                                                           | `aio::search::maintain(&aio::Store) -> Result<Maintenance>`, async                   | pool   | polled, it runs to its end                               |
| `Database::search_index::<T>(&self, name) -> TableIndexBuilder<T>`                                                                          | `aio::Database::search_index::<T>(&self, name) -> aio::search::TableIndexBuilder<T>` | none   | —                                                        |
| `TableIndexBuilder::{table, key, field, fields, filters, typo_tolerance, vectors, recall, vector_weight, rerank, rebuild}(self, …) -> Self` | the same                                                                             | none   | —                                                        |
| `TableIndexBuilder::open(self) -> Result<TableIndex<T>>`                                                                                    | `open(self) -> Result<aio::search::TableIndex<T>>`                                   | plain  | —                                                        |
| `TableIndexBuilder::reindex(self) -> Result<TableIndex<T>>`                                                                                 | `reindex(self) -> Result<aio::search::TableIndex<T>>`                                | plain  | —                                                        |
| `TableIndex::name(&self) -> &str`                                                                                                           | the same                                                                             | none   | —                                                        |
| `TableIndex::search(&self, &str)`, `search_vector(&self, &[f32]) -> SearchCall<'_, T>`                                                      | the same, `aio::search::SearchCall<'_, T>`, whose `run` is async                     | pool   | stops                                                    |
| `TableIndex::status(&self) -> Result<Status>`                                                                                               | `async fn status(&self) -> Result<Status>`                                           | pool   | stops                                                    |
| `TableIndex::ready(&self) -> Result<()>`                                                                                                    | `async fn ready(&self) -> Result<()>`                                                | waiter | stops the wait; the table's rows are read on             |
| `Tx::with(&TableIndex<T>) -> TxTableIndex<'_, T>`                                                                                           | `Tx::with(&aio::search::TableIndex<T>) -> TxTableIndex<'_, T>`                       | tx     | as its transaction                                       |
| `TxTableIndex::search(&self, &str)`, `search_vector(&self, &[f32]) -> SearchCall<'a, T>`, then `run`                                        | the same, blocking                                                                   | tx     | as its transaction                                       |
| `Database::drop_search_index(&self, name) -> Result<bool>`                                                                                  | `async fn drop_search_index(&self, name) -> Result<bool>`                            | pool   | polled, it runs to its end                               |
| `search::{eq, is_in, range, missing, or, and}`                                                                                              | the same functions, re-exported                                                      | none   | —                                                        |

## How each is built

| Call                                   | From what the core has                                                                                                                               | What it lacks                                                                                                                                       |
|----------------------------------------|------------------------------------------------------------------------------------------------------------------------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------------------------|
| `set`, `set_many`, `DocumentCall::set` | `File::submit` (`sqlite/file.rs:200`), which kv's `put_raw_then` (`kv/bucket.rs:445`) and sql's `exec_then` (`sql/database.rs:214`) already stand on | `Search::set` (`search/engine.rs:340`) calls `File::write`, holding the index's rows still across the commit                                        |
| `delete`                               | `File::submit`                                                                                                                                       | `Search::delete` (`search/engine.rs:360`) calls `File::write` under the same hold                                                                   |
| a write on a copy                      | `replication::pass_on` (`replication/forward.rs:68`)                                                                                                 | it waits for the home's answer; kv's `pass_on_then` (`kv/bucket.rs:880`) and sql's `exec_then` (`sql/database.rs:216`) spawn a thread a call for it |
| `get`                                  | `Search::get` (`search/engine.rs:376`), one point read                                                                                               | nothing                                                                                                                                             |
| `run` of an index of documents         | `Search::search` (`search/engine.rs:386`) under a `CancellationToken` on the pool's thread                                                           | the read pool; a check of the token between blocks (`search/read.rs:498`)                                                                           |
| `run` of a table's index               | `Search::search_then` (`search/engine.rs:392`), rows read in the snapshot (`search/table_index.rs:348`)                                              | the read pool; a row made a `T` on the pool's thread needs `T: Send`                                                                                |
| `status`                               | `Search::status` (`search/rebuild.rs:350`)                                                                                                           | the read pool                                                                                                                                       |
| `ready`                                | `OpenIndex::settle` (`search/open.rs:159`), called at a switch, a failure, a drop and a first read                                                   | a waker list: `ready` (`search/rebuild.rs:364`) polls a `Condvar` every 100 ms (`search/open.rs:165`)                                               |
| `ready` on a copy                      | nothing settles it: maintenance skips a copy (`search/engine.rs:164`), and only today's 100 ms poll reads its status again                           | a wake when the copy applies pages of the index's file, or a look on the store's timer                                                              |
| `drop_index`, `drop_search_index`      | `Search::drop_index` (`search/rebuild.rs:380`), a transaction                                                                                        | the read pool                                                                                                                                       |
| `list`, `maintain`                     | `Search::list` (`search/rebuild.rs:426`), `search::maintain` (`search/mod.rs:116`)                                                                   | the read pool                                                                                                                                       |
| `tx.with(&index)`                      | `TxHandle for TableIndex` (`search/table_index.rs:300`)                                                                                              | the same impl for `aio::search::TableIndex`, through the sealed trait (`transaction.rs:366`)                                                        |
