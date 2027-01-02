# SQL

The SQL engine gives the application SQLite databases of its own, one file
each in `sql/` of the store's directory, or in `local/` for one no backup
takes. Migrations are applied and checked
every time a database opens, writes from many callers share a commit, and a
query builder writes the SQL a person would for the queries that depend on a
request.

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

## What it guarantees

- A database opens with every migration applied, or does not open: an
  applied migration that was edited, renamed or deleted names itself
  (contract SQL-03).
- A write returns after it is on the disk, and writes from many callers share
  one commit, each failing alone (contract DUR-03).
- A transaction commits all its writes or none, runs once and holds the
  writer at most five seconds (contract SQL-07).
- A broken constraint names itself: a unique key is `conflict`, anything else
  `invalid` (contract SQL-08).
- A statement may not attach a file, begin a transaction, set a pragma or
  make a temporary object: a table, view, trigger or index (contract SQL-02).
- A query you cancel, or whose timeout passes, stops and gives its connection
  back, except a query inside a transaction (contract STORE-09). See [What
  stops and what does not](cancel.md#what-stops-and-what-does-not).

## A database no backup takes

`backup: false` keeps a database's file, and the bytes of its files, in
`local/` instead of `sql/`, where no backup looks and no node copies from:
for files that live minutes, as an upload waiting to be confirmed.

```ts
const uploads = await store.database('uploads', { backup: false })
```

```python
uploads = await store.database("uploads", backup=False)
```

```go
uploads, err := sqldb.Open(ctx, store, "uploads", sqldb.Backup(false))
```

```rust
let uploads = store.database("uploads").backup(false).open()?;
```

A name lives in one folder. Opening `uploads` without `backup: false` where
`local/uploads.db` is, or with it where `sql/uploads.db` is, fails `invalid`
naming both files; nothing moves a database between them. On a network of
nodes it is each node's own: what one node writes there, no other node
has. [A database left out of
backups](../backup/README.md#a-database-left-out-of-backups) says what a
backup does with it.

## What a statement answers

`describe` returns the columns of a statement's result, in the statement's
order, without running it. Use it in a console, a dashboard or an export that
shows a statement someone else wrote, and must show the column names even
when no row comes back.

```ts
const columns = await db.describe`select id, title, length(title) as size from notes where author_id = ${userId}`
// [{ name: 'id', type: 'TEXT', nullable: false, table: 'notes', column: 'id' },
//  { name: 'title', type: 'TEXT', nullable: false, table: 'notes', column: 'title' },
//  { name: 'size', nullable: false }]
```

```python
columns = await db.describe("select id, title, length(title) as size from notes where author_id = ?", user_id)
# [Column(name='id', type='TEXT', nullable=False, table='notes', column='id'),
#  Column(name='title', type='TEXT', nullable=False, table='notes', column='title'),
#  Column(name='size', type=None, nullable=False, table=None, column=None)]
```

```go
columns, err := sqldb.Describe(ctx, db, `select id, title, length(title) as size from notes where author_id = ?`, userID)
// columns[0]: Name "id", Type "TEXT", *Nullable false, Table "notes", Column "id"
// columns[2]: Name "size", *Nullable false
```

```rust
let columns = db.describe(sql!("select id, title, length(title) as size from notes where author_id = ?", user_id))?;
// columns[0]: name "id", declared Some("TEXT"), nullable Some(false), table Some("notes"), column Some("id")
// columns[2]: name "size", declared None, nullable Some(false), table None, column None
```

A column that comes straight from a table has the type that its table
declares, as SQLite stores it. The types that a strict table accepts, such as
`INTEGER` or `TEXT`, are always in capitals, in any table and however the
table wrote them. Any other type is returned as the table wrote it, for
example `varchar(80)`. An expression has no type.

`nullable` says whether a row can hold null in that column. It is `false` only
when no row can. It is `true` when the table's column has no `not null`, or
when the statement can make a null: a left join that finds no row, `max` over
no rows, a subquery that finds nothing, or a `case` without an `else`. It is
missing (`None` in Python and Rust, `nil` in Go) when the statement doesn't
tell, for example for a `?` (contract SQL-38). `table` and `column` name the
table's own column that the value comes from, through views, subqueries and
aliases. A statement of [several databases](several-databases.md) names the
table with its database, `lms.works`.

`describe` compiles the statement on a reader and runs no part of it, so it
doesn't read the values of the `?`s. You can describe the text alone,
without values. A statement that writes, with or without `returning`, is
`invalid`. A statement that names a column its table doesn't have fails the
same way `all` fails (contract SQL-16).

In TypeScript and Python, a row read as an object keeps the order of its
columns. The exception is a JavaScript object, which puts a column named like
an integer, such as `"2"`, before the others. A Go map keeps no order. When
the order matters, read it from `describe`.

## Row types from your migrations

The migrations already describe your rows, so you don't have to write the row
types a second time. `tinystore types` prints them, and `--check` compiles the
SQL in your source against the migrations:

```sh
tinystore types ./migrations/app --out src/db/app.gen.ts
tinystore types ./migrations/app --check src   # in CI
```

[types](../cli/types.md) shows the printed types in each language, the
comments that mark a column as a boolean, a time or JSON, and what the check
finds.

## In these guides

| Page                                                      | Covers                                                  |
|-----------------------------------------------------------|---------------------------------------------------------|
| [Migrations](migrations.md)                               | files, their order, checks, going back after a deploy   |
| [Writes and transactions](writes.md)                      | `exec`, `batch`, `tx`, errors and `outcome unknown`     |
| [Stopping a slow query](cancel.md)                        | a cancel or a timeout that stops a query                |
| [Tables and queries](tables.md)                           | the builder: conditions, joins, pages, updates, deletes |
| [Deleted rows and versions](deleted-and-versions.md)      | deleted marks, restore, purge, edits from old versions  |
| [Rows that somebody may see](visible.md)                  | a rule of who sees which rows, in every query and write |
| [Rows that include rows](include.md)                      | `include`: each row with the rows of a query            |
| [One read over several databases](several-databases.md)   | `store.reader`: a join of two databases by their names  |
| [Live queries](live.md)                                   | what changed in an answer, and whether it still stands  |
| [Logs](logs.md)                                           | entries numbered within a key, read from any number on  |
| [Changes of a table](changes.md)                          | every row written in a table, kept for a consumer       |
| [Undo and preview](undo.md)                               | one change taken back, or seen before it runs           |
| [Forks](fork.md)                                          | a full copy to try something on and throw away          |
| [Mirrors](mirror.md)                                      | a copy of another system's rows, and what changed       |
| [Buckets and queues in a database](buckets-and-queues.md) | keys, jobs, files and events that commit with rows      |
| [FTS5 and R*Tree](fts5.md)                                | SQLite's own full-text and spatial indexes              |

New to SQL in TinyStore? [Messages](../../handbook/chat/messages.md) in the
Handbook builds a chat's tables, writes and pages step by step.

## Async Rust

Rust only: with the `async` feature, `tinystore::aio` opens the same
database, and you await each call that reads or writes: each has the name,
arguments and answer of its blocking twin. [Rust with
async](../../handbook/start/rust-async.md) explains where each call runs and
what a dropped future does.

```rust
use tinystore::aio::Store;
use tinystore::sql::{self, Direction};

let store = Store::open("data", Default::default())?;
let db = store.database("chat").migrations("migrations").open()?; // opening is still a plain call
let messages = db.table::<Message>("messages");

let sent = db
    .exec(sql!("insert into messages (chat_id, role, text) values (?, 'user', ?)", chat_id, text))
    .await?;
let page = messages.filter(sql::eq("chat_id", &chat_id)).order_by("id", Direction::Desc).list(50, None).await?;
```

`sql!`, `sql::eq`, `Done`, `Page` and the rest come from `tinystore::sql`,
as in blocking Rust:

| Blocking                                      | Async                                                |
|-----------------------------------------------|------------------------------------------------------|
| `db.all(q)?`, `db.one(q)?`, `db.scalar(q)?`   | `db.all(q).await?`, and the same for the others      |
| `db.describe(q)?`                             | `db.describe(q).await?`                              |
| a query's `all`, `count`, `list` and the rest | `query.list(50, None).await?`                        |
| `db.each(q)?`, `query.each()?`, iterators     | `Stream`s, each item `rows.next().await`             |
| `db.exec(q)?`, `db.batch(writes)?`            | `db.exec(q).await?`, `db.batch(writes).await?`       |
| `table.insert(&row)?`, `query.delete()?`      | `table.insert(&row).await?`, `query.delete().await?` |
| `db.tx(...)?`                                 | `db.tx(move ...).await?`                             |
| `live.read()?`, `live.changes().open()?`      | `live.read().await?`, and a `Stream` of changes      |
| `log.append(key, &v)?`, `log.tail(key, 0)?`   | `log.append(key, &v).await?`, and a `Stream`         |

A statement that writes, such as an `insert … returning id` that you run
with `db.all`, goes on to the writer once TinyStore finds that it writes.
From then on it commits like `exec`, even if you drop the future (contract
DUR-11). To stop a slow query, drop its future, for example with
`tokio::time::timeout`, or make it inside `token.run(...)`: see [What
dropping a future does](../../handbook/start/rust-async.md#what-dropping-a-future-does).

### Transactions

```rust
let moved = db
    .tx(move |tx| -> tinystore::Result<u64> {
        let done = tx.exec(sql!("update messages set chat_id = ? where chat_id = ?", to_chat, from_chat))?;
        tx.exec(sql!("delete from chats where id = ?", from_chat))?;
        Ok(done.changes)
    })
    .await?;
```

The closure is the blocking one, made `move`, and its calls have no
`.await`, as [Transactions](../../handbook/start/rust-async.md#transactions)
in Rust with async explains. The transactions of one database run one at a
time, in the order you first await them, and they wait for their turn
without holding a thread. The five-second bound counts from the first poll,
so the time a transaction waits for its turn counts too (contract SQL-07).

### A bucket, a queue or an index in the database

```rust
let sessions = db.bucket::<Session>("sessions").open()?;
let indexing = db.queue::<Index>("indexing").open()?;

let (joining, leaving) = (sessions.clone(), token.clone()); // the closure owns what it uses
db.tx(move |tx| -> tinystore::Result<()> {
    tx.exec(sql!("update users set name = ? where id = ?", name, user_id))?;
    tx.with(&joining).delete(&leaving)?; // blocking, as every call in a transaction
    Ok(())
})
.await?;
let bumped = sql!("update notes set version = version + 1 where id = ?", note);
db.batch([bumped.into(), indexing.adding(&Index { note })]).await?; // one commit
let session = sessions.get(&token).await?; // outside a transaction, awaited
```

A bucket, a queue or a table's search index of the async database lives in
the database's file, so a bucket or a queue joins `db.tx` through
`tx.with(&handle)` and `db.batch` through `queue.adding(&job)`, and commits
with the rows or not at all (contract DUR-06). A stream opened from it,
`db.events("audit")`, joins them the same way, through `tx.with(&audit)` and
`audit.appending(name, &fields)`, and its events reach the stream once the
rows commit (contract REC-13). To drop a table's search index, await
`db.drop_search_index(name)`. The drop waits for its turn with the
database's transactions, and once polled it runs to its end.

`Database::from(db)` and `db.blocking()` cross between the two APIs, and
give the same database, never a second one.

## Reference

[Bun and Node](../../reference/bun/sql.md) ·
[Python](../../reference/python/sql.md) ·
[Go](../../reference/go/sql.md) ·
[Rust](../../reference/rust/sql.md)
