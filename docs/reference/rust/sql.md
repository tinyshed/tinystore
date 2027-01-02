# SQL API for Rust

Every public type, trait and function of the SQL engine in `tinystore::sql` and `tinystore::aio::sql`, generated from its source. The [SQL guide](../../guides/sql/README.md) explains how to use them, and the [Bun and Node](../bun/sql.md), [Python](../python/sql.md) and [Go](../go/sql.md) pages list the same API.

## Store

```rust
impl Store
```

### Store.database

```rust
pub fn database(&self, name: &str) -> DatabaseBuilder
```

The application's database `name`, `sql/<name>.db` in the store's
directory, or `local/<name>.db` when no backup takes it, made the
first time it opens:

```rust
let db = store.database("app").migrations("migrations").open()?;
```

### Store.reader

```rust
pub fn reader<'a>(&self, databases: impl IntoIterator<Item = &'a Database>) -> Result<Reader>
```

Reads several of the store's databases in one statement, each by its
name as SQL's schema, up to ten. It only reads: what writes goes
through a database of its own, and no transaction is over two.

```rust
let lms = store.database("lms").open()?;
let university = store.database("university").open()?;
let both = store.reader([&lms, &university])?;
let enrolled: Vec<Enrolled> = both.all(sql!(
    "select e.user_id, c.title from lms.enrolments e
     join university.courses c on c.id = e.course_id where e.user_id = ?",
    user_id
))?;
```

Each database is read in a snapshot of its own, begun as the statement
first reads it: a write to one that commits meanwhile may show where a
write to the other before it does not. A name SQL reads as something
else is quoted, `"my-app".notes`, and a table without its database's
name is the first database's that has one.

Its connections are its own, apart from each database's readers: open
it once, beside the databases.

## aio::Store

```rust
impl aio::Store
```

### aio::Store.database

```rust
pub fn database(&self, name: &str) -> DatabaseBuilder
```

The application's database `name`, `sql/<name>.db` in the store's
directory, as `crate::Store::database` opens it:

```rust
let db = store.database("app").migrations("migrations").open()?;
```

### aio::Store.reader

```rust
pub fn reader<'a>(&self, databases: impl IntoIterator<Item = &'a Database>) -> Result<Reader>
```

Reads several of the store's databases in one statement, each by its
name as SQL's schema, as `crate::Store::reader` does: a plain call,
made once beside the databases, whose reads are awaited.

```rust
let both = store.reader([&lms, &university])?;
let enrolled: i64 = both
    .scalar("select count(*) from lms.enrolments e join university.courses c on c.id = e.course_id")
    .await?;
```

## Write

```rust
pub struct Write(_)
```

A write of a batch: a statement, a job's add of a queue opened from the
database, `queue.adding(&job)`, or an event's append of a stream opened
from it, `audit.appending(name, &fields)`. A statement becomes one by
`into`:

```rust
let db = store.database("app").open()?;
let indexing = db.queue::<Index>("indexing").open()?;
db.batch([
    tinystore::sql!("update notes set body = ? where id = ?", body, note).into(),
    indexing.adding(&Index { note }), // committed with the row, or not at all
])?;
```

## Preview

```rust
pub struct Preview<T> {
    pub value: T,
    pub changes: Vec<RowChange>,
}
```

What a transaction answered, and every row it would have changed.

## RowChange

```rust
pub struct RowChange {
    pub table: String,
    pub key: RowKey,
    pub op: RowOp,
    pub before: Option<RowValues>,
    pub after: Option<RowValues>,
}
```

What a transaction would do to one row.

## RowOp

```rust
pub enum RowOp {
    Insert,
    Update,
    Delete,
}
```

Whether a row is added, changed or gone.

### RowOp.name

```rust
pub fn name(self) -> &'static str
```

`insert`, `update` or `delete`, as every language names it.

## RowValues

```rust
pub struct RowValues { /* private fields */ }
```

Some of a row's columns, by name.

### RowValues.columns

```rust
pub fn columns(&self) -> &[String]
```

### RowValues.get

```rust
pub fn get<T: DeserializeOwned>(&self, column: &str) -> Result<T>
```

A column's value as the program's type, an `Option` where it may be
null; `NotFound` for a column not among these.

## Skipped

```rust
pub struct Skipped {
    pub table: String,
    pub key: RowKey,
    pub columns: Vec<String>,
}
```

A row that an undo left, or left in part, as others made it since.

## Undone

```rust
pub struct Undone {
    pub undone: u64,
    pub skipped: Vec<Skipped>,
    pub redo: Option<String>,
}
```

What an undo took back.

## Database

```rust
pub struct Database { /* private fields */ }
```

An application's database: its reads, its writes, its transactions.
Clones share the database, which closes with its store.

### Database.bucket

```rust
pub fn bucket<V: Value>(&self, name: &str) -> BucketBuilder<V>
```

A bucket of values by key kept in this database's file, as
`Store::bucket` keeps one in kv.db: the same
handle with the same calls, whose writes commit with the rows in
`Database::tx` through `tx.with(&bucket)`.

### Database.once

```rust
pub fn once<V: Value>(&self, name: &str) -> OnceBuilder<V>
```

Functions run once a key, their answers kept in this database's file, as
`Store::once` keeps them in kv.db. Inside
`Database::tx`, `tx.with(&answers).run(…)` keeps the answer in the
commit of the rows its function writes, or neither: a request sent
twice makes one row, whenever the process dies.

```rust
use tinystore::sql;

let db = store.database("app").open()?;
let answers = db.once::<i64>("orders").open()?;
let id = db.tx(|tx| {
    tx.with(&answers).key(request).input(&order).run(|| {
        tx.scalar::<i64>(sql!("insert into orders (item) values (?) returning id", &order.item))
    })
})?;
```

### Database.queue

```rust
pub fn queue<V>(&self, name: &str) -> QueueBuilder<V>
where
    V: Serialize + DeserializeOwned + Send + 'static,
```

A queue of jobs kept in this database's file, as
`Store::queue` keeps one in jobs.db: the same
handle with the same calls and workers, whose jobs commit with the rows
in `Database::tx` through `tx.with(&queue)`. It shares the database's
writer, which is the point and its cost.

### Database.files

```rust
pub fn files(&self, name: &str) -> FilesBuilder<'static>
```

A set of files kept in this database's file, as
`Store::files` keeps one in blobs.db: the same
handle with the same calls, whose writes commit with the rows in
`Database::tx` through `tx.with(&files)`. The bytes too large to keep
inline lie in the folder beside the file, `sql/app.blobs/`.

```rust
let db = store.database("app").open()?;
let packages = db.files("packages").open()?;
db.tx(|tx| {
    tx.exec(tinystore::sql!("insert into plugins (file) values (?)", "stripe-1.0.0.js"))?;
    tx.with(&packages).put("stripe-1.0.0.js", b"export const charges = 1")?;
    Ok::<_, tinystore::Error>(())
})?;
```

### Database.search_index

```rust
pub fn search_index<T: DeserializeOwned + 'static>(&self, name: &str) -> TableIndexBuilder<T>
```

An index of a table of this database, kept in its file: the table's
rows found again by their words, their vectors or both, as
`Store::index` finds documents, each hit's value
its row as `Database::all` reads one. The table owns the rows and the
index follows them: every change of a row, by any statement, trigger
or migration, reaches the index in the commit that makes it or not at
all, and one by a process beside the store at the store's next write
or within a second.

```rust
let db = store.database("app").migrations("migrations").open()?;
let articles =
    db.search_index::<Article>("articles_search").table("articles").field("title", 2.0).field("body", 1.0).open()?;
let found = articles.search("новый заголовок").run()?;
```

### Database.drop_search_index

```rust
pub fn drop_search_index(&self, name: &str) -> Result<bool>
```

Drops the table's index `name` this database keeps: its triggers come
off the table in one commit and its rows go in the background; says
whether there was one. A handle of it is refused from then on.

### Database.events

```rust
pub fn events(&self, stream: &str) -> EventsBuilder<'static>
```

The store's stream of events `stream`, opened through this database:
the same handle as `Store::events` opens, with
the same calls and reads, the stream in records.db where every stream
lives. Its appends inside `Database::tx`, through `tx.with(&audit)`,
and in `Database::batch`, through
`appending`, are kept in this
database's file with the rows and written to the stream once they
commit, before the call returns: an event exists exactly when the
change it records does. An append outside them goes to the stream at
once, and no write is atomic across two files.

```rust
let db = store.database("app").open()?;
let audit = db.events("audit").open()?;
db.tx(|tx| {
    tx.exec(tinystore::sql!("update roles set role = ? where user_id = ?", "admin", 42))?;
    tx.with(&audit).append("role.changed", &RoleChanged { user_id: 42, role: "admin" })?;
    Ok::<_, tinystore::Error>(())
})?;
let page = audit.list().newest().limit(50).page()?; // the line is in the stream
```

### Database.preview

```rust
pub fn preview<T, E: From<Error>>(
    &self,
    work: impl FnOnce(&Tx<'_>) -> Result<T, E>,
) -> Result<Preview<T>, E>
```

Runs `work` as a transaction, says every row it changed, by whatever
statement, and rolls it back: what a large update or an import would
do, before anybody lets it. Messages, jobs and events of handles in it
never leave. What a virtual table keeps, and a change of the schema,
run and are not among the changes.

```rust
let preview = db.preview(|tx| tx.exec("update tasks set status = 'done' where list = 4"))?;
for change in &preview.changes {
    println!("{} {:?}: {:?} to {:?}", change.table, change.key, change.before, change.after);
}
```

It holds the writer as `Database::tx` does, five seconds at most,
and the changes it answers hold the store's memory while they are
made.

### Database.undo

```rust
pub fn undo(&self, undo: &str) -> Result<Undone>
```

Takes back what the transaction that gave `undo` changed, and only
that, in a transaction of its own: a column goes back if it still
holds what the transaction left there, a row it inserted goes if
nobody touched it, and one it deleted comes back. What others changed
since stays, and `Undone::skipped` says which.

A second undo of the same id changes nothing and has no `redo`. An id
whose time ran out is `NotFound`. A version column a handle counts by
goes up, as at any edit, and a table's history keeps the row as it
was before the undo.

### Database.undo_if_unchanged

```rust
pub fn undo_if_unchanged(&self, undo: &str) -> Result<Undone>
```

`Database::undo` of all of it or none: a `Conflict` that changes
nothing when anything was changed since.

### Database.name

```rust
pub fn name(&self) -> &str
```

### Database.all

```rust
pub fn all<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<Vec<T>>
```

The rows a statement gives, each read as a `T`: a struct by its
columns' names, a tuple by their order, a single value when a row has
one column. A write with `returning` runs on the writer and gives its
rows once its commit is durable.

### Database.one

```rust
pub fn one<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<Option<T>>
```

The one row a statement gives, or none; a statement that gives two is
`invalid`, and a write that gave them rolls back.

### Database.scalar

```rust
pub fn scalar<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<T>
```

The one value of the one row a statement gives, as `count(*)` does;
`Option` takes a `NULL`, as `max` over no rows gives.

### Database.each

```rust
pub fn each<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<Each<T>>
```

The rows a statement gives, one at a time, each read as `all` reads
it: read a part at a time from one snapshot, so that memory holds a
part and not the rows, however many there are. The snapshot lasts
five seconds at most: a walk that takes longer fails `limit`, and is
read a page at a time with a table's `list`, or ordered by its key
with a table's `each`, which reads on past it. A write with
`returning` gives its rows as `all` does.

```rust
for order in db.each::<Order>("select * from orders")? {
    let order = order?;
}
```

### Database.describe

```rust
pub fn describe(&self, statement: impl Into<Sql>) -> Result<Vec<Column>>
```

The columns a statement answers, in its order, each with the type its
table declares where it is a table's own column, whether or not the
statement would answer a row: it is compiled on a reader and nothing
runs. The values of its `?`s are not read, and may be left out. A
statement that writes, `returning` or not, is `invalid`, and one that
names what its file lacks fails as `all` fails it.

```rust
let columns = db.describe("select id, title, length(title) as size from notes where author_id = ?")?;
// id: Some("TEXT"), title: Some("TEXT"), size: None
```

### Database.statement

```rust
pub fn statement(&self, statement: impl Into<Sql>) -> BoundStatement
```

A statement bound to this database, for a stream's `where`, which
keeps a key to the values its one column gives: nothing runs until a
query reads it, once as the query starts, on a reader of this file.

```rust
let db = store.database("app").open()?;
let teachers = db.statement("select id from teachers");
let day = std::time::Duration::from_secs(24 * 60 * 60);
let used = store.events("activity").open()?.list().since(day).filter("userId", &teachers).count()?;
```

### Database.exec

```rust
pub fn exec(&self, statement: impl Into<Sql>) -> Result<Done>
```

Runs a write once it is durable. Writes from many callers share a
commit, each in a savepoint of it: one that fails rolls back alone.

### Database.batch

```rust
pub fn batch<I>(&self, writes: I) -> Result<Vec<Done>>
where
    I: IntoIterator,
    I::Item: Into<Write>,
```

Runs writes known before they run as one, all of them or none, in one
savepoint of the next shared commit: it costs what one write does, and
gives what each did, in their order. A write is a statement, a job's
add of a queue opened from the database, `queue.adding(&job)`, which
commits with the rows and changes one job, or none when its id was
taken, or an event's append of a stream opened from it,
`audit.appending(name, &fields)`, written to the stream before the
batch returns; see `Write`.

### Database.tx

```rust
pub fn tx<T, E: From<Error>>(&self, work: impl FnOnce(&Tx<'_>) -> Result<T, E>) -> Result<T, E>
```

Runs `work` in a transaction that holds the writer, for writes that
depend on what its reads found: `Ok` commits, an error or a panic rolls
back. It runs once. Past five seconds it rolls back and is `limit`.

A bucket or a queue opened from the database joins it through
`tx.with(&handle)`, so that its keys and jobs commit with the rows,
and so does a stream opened from it: its events are written to the
stream once the transaction commits, before this returns.

### Database.fork

```rust
pub fn fork(&self, name: &str) -> ForkBuilder
```

Copies this database whole, as it stands at one moment, and opens the
copy under `name`, a name the store does not hold yet: what is written
to either after that, the other does not see.

```rust
let db = store.database("app").migrations("migrations").open()?;
let trial = db.fork("app-trial").ttl(std::time::Duration::from_secs(2 * 60 * 60)).open()?;
trial.exec("delete from orders where paid = 0")?;
trial.drop()?;
```

It is a full copy, made while the database is written and read as
before: at once on a disk that shares blocks between files, XFS, btrfs
or a Dev Drive, and else as long as writing the database once takes.
One that would leave the disk less free than the store keeps, were
every block its own, is a `Limit` before a byte is written. All that lives in the file
comes along, its migrations, buckets, answers of `once`, files, logs
and tables' indexes; the bytes of its files are linked where the disk
can. A stream opened from a fork is the store's own.

A fork is thrown away, never merged back: to keep what was tried, run
the same statements on the database. Its queues' workers take no job,
see `ForkBuilder::run_jobs`. Opened again after a restart, it is
`store.database(name).backup(false)`.

### Database.drop

```rust
pub fn drop(&self) -> Result<()>
```

Removes this fork at once, its files with it: every handle of it fails
`Closed` from then on, and the database it was made of is as it was. A
database that is no fork is `Invalid`, and stays.

### Database.live

```rust
pub fn live<T>(&self, statement: impl Into<Sql>) -> Live<T>
```

A query whose answer can be asked about later: its `read` gives the
rows with a tag, `is_current` says whether a tag's answer stands, and
`changes` waits for what changes of it, whichever statement, job or
process wrote.

```rust
let tree = db.live::<Page>(sql!("select id, title from pages where space = ? order by id", space));
let seen = tree.read()?; // its rows, and its tag
for change in tree.changes().key(["id"]).since(&seen.tag).open()? {
    let change = change?; // added, changed, gone
}
db.tx(|tx| -> tinystore::Result<()> {
    tx.expect_same(&tree, &seen.tag)?; // a conflict when the answer is another by now
    tx.exec(sql!("delete from pages where id = ?", page))?;
    Ok(())
})?;
```

### Database.changes

```rust
pub fn changes(&self, table: &str) -> TableChangesBuilder
```

What is written of `table`'s rows, kept: each row inserted, updated
or deleted, in the order of the commits, by any statement, batch,
trigger, cascade or process, from the first time this opens on.

```rust
let orders = db.changes("orders").keep(Duration::from_secs(7 * 86400)).open()?;
for change in orders.tail(cursor)? {
    match change? {
        TableTailed::Change(change) => println!("{} {:?}", change.op.name(), change.key.get::<i64>()?),
        TableTailed::Reset { seq } => println!("read the whole table, then go on after {seq}"),
    }
}
```

### Database.drop_changes

```rust
pub fn drop_changes(&self, table: &str) -> Result<bool>
```

Takes the triggers of `Database::changes` off `table` and forgets
its changes; says whether there were any.

### Database.log

```rust
pub fn log<V>(&self, name: &str) -> LogBuilder<V>
```

A log of values by key, kept in this database's file: entries are
appended and never changed, each key numbers its own from 1, and a
reader follows one from any number on. The steps of an answer, a chat,
an order's history, a document's edits.

```rust
let edits = db.log::<Edit>("edits").open()?;
let seq = edits.append(page, &Edit { by: 42 })?; // 1, 2, 3 … of this page
for each in edits.tail(page, seq)? {
    match each? {
        Tailed::Entry(edit) => println!("{} by {}", edit.seq, edit.value.by),
        Tailed::Reset(reset) => println!("begin again after {}", reset.seq),
    }
}
```

A value is kept as JSON, and one that is bytes to serde as it is.

### Database.drop_log

```rust
pub fn drop_log(&self, name: &str) -> Result<bool>
```

Drops the log `name` with every entry of it, whose rows upkeep takes
out; says whether there was one.

### Database.mirror

```rust
pub fn mirror<T>(&self, table: &str) -> MirrorBuilder<T>
```

A table that mirrors another system, `T` its rows: its `replace`
takes the source's list of a scope and its `upsert` a change of some
rows, and each answers what was added, changed and gone. The key,
what names a row at the source, is given before it opens.

### Database.table

```rust
pub fn table<T>(&self, name: &str) -> Table<'static, T>
```

A table of the database, typed where it opens: its rows' inserts and
upserts, and queries built without SQL text. It costs nothing until
its first call.

## DatabaseBuilder

```rust
pub struct DatabaseBuilder { /* private fields */ }
```

How a database opens; `Store::database` makes one.

### DatabaseBuilder.migrations

```rust
pub fn migrations(self, migrations: impl Into<Migrations>) -> Self
```

The migrations the file must have applied: opening applies those it
has not, all in one transaction, and refuses a file that applied an
edited, renamed or missing one, or more than the program has. Without
them the file opens as it is.

Each is named by its number and what it does, a file of a directory or
a pair given in code; `"0001"` alone is `Invalid`:

```rust
let notes = [("0001_notes.sql", "create table notes (id text primary key) strict")];
let db = store.database("app").migrations(notes).open()?;
```

The newest may be drafts, named `0007_messages.draft.sql`: they apply
in a transaction of their own once the file is copied to
`sql/<name>.before-drafts`, and one edited since it was applied
refuses the file, naming `tinystore migrate --redo-drafts`, which
takes it back to the copy and applies them again. A draft renamed
without `.draft`, its text the same, has shipped, and the copy goes.

One whose first lines are comments, one of them `-- additive`, says
that a program without it may go on: such a program opens the file
with a warning, as long as every one it lacks says so. The mark is
checked on what the migration does, and is `Invalid` on one that
drops, renames or changes what was there, or asks a value of every
insert.

### DatabaseBuilder.migration_copies

```rust
pub fn migration_copies(self, copies: u32) -> Self
```

Keeps a copy of the database as it was before an open applies
migrations that shipped, and of those copies the newest `copies`:
`sql/<name>.before-0007`, what a deploy that has to be rolled back
goes back to. `tinystore migrate <store> <database> --take-back`
takes the database back to the newest, and loses what was written
since. Each is a full copy, made before the first of the migrations
runs and while nothing else writes the database; one that would leave
the disk less free than the store keeps fails the open, a `Limit`,
with nothing applied. In a file a node keeps it is `Invalid`.

```rust
let db = store.database("app").migrations("migrations").migration_copies(2).open()?;
```

### DatabaseBuilder.durability

```rust
pub fn durability(self, durability: Durability) -> Self
```

How far this database's commits go before they return, where the
store's own setting is not this file's: what may be lost to a power
loss beside what may not. Its buckets and queues commit with it. A
database open already keeps the durability it was opened with, and
asking for another is `Invalid`.

### DatabaseBuilder.backup

```rust
pub fn backup(self, backup: bool) -> Self
```

Whether backups take the database. `false` keeps its file and the
bytes of its files in `local/<name>.db` and `local/<name>.blobs/`
rather than `sql/`, where no backup looks, this release's or an older
one's, open or not, and no node copies it: each node that opens it
writes its own, and what a backup leaves out nothing else keeps. A
name lives in one folder: one whose file lies in the other is
`Invalid`, naming both.

```rust
let uploads = store.database("uploads").backup(false).open()?;
let pending = uploads.files("pending").ttl(std::time::Duration::from_secs(15 * 60)).open()?;
```

### DatabaseBuilder.open

```rust
pub fn open(self) -> Result<Database>
```

## Done

```rust
pub struct Done {
    pub changes: u64,
    pub last_insert_rowid: i64,
}
```

What a write changed: the rows, and SQLite's rowid of the row it inserted,
`0` when it inserted none. The rowid is a table's key only for an `integer
primary key`.

## Column

```rust
pub struct Column {
    pub name: String,
    pub declared: Option<String>,
    pub nullable: Option<bool>,
    pub table: Option<String>,
    pub column: Option<String>,
}
```

A column a statement answers.

## Each

```rust
pub struct Each<T> { /* private fields */ }
```

The rows of a statement, each as a `T`, as `Database::each` and
`Query::each` give them. Dropped, it stops its read
and gives its reader back.

## ForkBuilder

```rust
pub struct ForkBuilder { /* private fields */ }
```

A fork about to be made, from `Database::fork`.

### ForkBuilder.ttl

```rust
pub fn ttl(self, ttl: Duration) -> Self
```

How long the fork is kept: once it is over, the store removes it
within a minute, in use or not, and one closed meanwhile as its first
database opens again. Without it the fork stays until it is dropped.

### ForkBuilder.backup

```rust
pub fn backup(self, backup: bool) -> Self
```

Whether backups take the fork. They do not unless asked; on a node,
whose copies a fork is not for, asking is `Invalid`.

### ForkBuilder.run_jobs

```rust
pub fn run_jobs(self, run_jobs: bool) -> Self
```

Whether the fork's queues run their jobs. Unless asked, a worker on
one takes nothing: the jobs were copied, and run in the database they
were added to as well.

### ForkBuilder.open

```rust
pub fn open(self) -> Result<Database>
```

Makes the fork and opens it. A name the store holds is a `Conflict`.

## History

```rust
pub struct History { /* private fields */ }
```

Where a table's handle keeps the past versions of its rows, and how many:
`History::table("tasks_history").keep(50)`, for
`Table::keep_history`.

### History.table

```rust
pub fn table(name: impl Into<String>) -> History
```

The table the program's migration made for them: every column of the
table it is the history of, `changed_at`, an integer, and the primary
key of that table with its version column last.

### History.keep

```rust
pub fn keep(self, versions: u64) -> History
```

The past versions kept of a row, the newest ones; every one unless said.

### History.merge

```rust
pub fn merge(self, span: Duration) -> History
```

Edits this close to a row's newest past version add none of their own,
so that a person who saves every few seconds leaves one version and
not fifty: with `History::by`, only while the same one edits.

### History.by

```rust
pub fn by(self, column: impl Into<String>) -> History
```

The table's column that names who made a version. An update and an
upsert must set it: one that forgot would pass for the one before.

## Past

```rust
pub struct Past<T> {
    pub row: T,
    pub at: SystemTime,
}
```

A past version of a row: the row as it was, its version with it, and when
an edit replaced it.

## Change

```rust
pub struct Change<T> {
    pub added: Vec<T>,
    pub changed: Vec<T>,
    pub gone: Vec<RowKey>,
    pub reset: bool,
    pub tag: String,
}
```

What changed of a live query's answer since the change before it, each
row found by its key. `tag` is the answer's with this change in it: give
it as `since` to go on from here.

## Changes

```rust
pub struct Changes<T> { /* private fields */ }
```

The changes of a live query's answer as commits make them. Walked as an
iterator, each step waits for the next change, as long as it takes, and
the walk ends when the store closes.

### Changes.next_within

```rust
pub fn next_within(&mut self, wait: Duration) -> Result<Option<Change<T>>>
```

The next change, waiting up to `wait` for it: none when the answer
did not change in that time, and `Closed` once the store has closed.

## ChangesBuilder

```rust
pub struct ChangesBuilder<T> { /* private fields */ }
```

How a live query's changes open; `Live::changes`
makes one.

### ChangesBuilder.key

```rust
pub fn key<I: IntoIterator<Item = S>, S: Into<String>>(self, columns: I) -> Self
```

The column whose value names one row of the answer, or the columns
that do together, `["space", "n"]`: a table's live query knows its
primary key.

### ChangesBuilder.since

```rust
pub fn since(self, tag: &str) -> Self
```

The tag of the answer you hold already, from a read or the last
change: nothing comes first while that is the answer still, and the
whole of it with `reset` when it is not.

### ChangesBuilder.open

```rust
pub fn open(self) -> Result<Changes<T>>
```

Opens the changes; the first run of the query follows once the first
is asked for.

## Live

```rust
pub struct Live<T> { /* private fields */ }
```

A query whose answer can be asked about later, from
`Database::live` or a table's query: clones are the same query.

### Live.is_current

```rust
pub fn is_current(&self, tag: &str) -> Result<bool>
```

Whether the query's answer is still the one `tag` is of: it is run
again, and holds a row at a time.

### Live.changes

```rust
pub fn changes(&self) -> ChangesBuilder<T>
```

The changes of the answer from now on, or since a tag: first the
whole answer, unless it is the tag's still, then a change for each
commit that moved it, those of a burst as one. The next is computed
only once the last was taken, so a slow reader gets fewer and larger
ones, and never a queue of old ones.

### Live.read

```rust
pub fn read(&self) -> Result<Seen<T>>
```

The answer as it stands, its rows and its tag.

## RowKey

```rust
pub struct RowKey(_)
```

The key of a row that is gone: the value of its column, or the values of
its columns in the order the key names them.

### RowKey.get

```rust
pub fn get<K: DeserializeOwned>(&self) -> Result<K>
```

The key as the program's type: a value for a key of one column, a
tuple for a key of several.

## Seen

```rust
pub struct Seen<T> {
    pub rows: Vec<T>,
    pub tag: String,
}
```

An answer of a live query: its rows, and the tag that says later whether
this is the answer still.

## Entry

```rust
pub struct Entry<V> {
    pub seq: u64,
    pub value: V,
    pub at: SystemTime,
}
```

An entry of a log.

## Log

```rust
pub struct Log<V> { /* private fields */ }
```

An append-only log of values by key, from `Database::log`: clones are
the same log.

### Log.name

```rust
pub fn name(&self) -> &str
```

### Log.delete

```rust
pub fn delete(&self, key: impl Key) -> Result<bool>
```

Deletes every entry of `key` and its state in one commit, and says
whether it had any: for a page that is deleted, or a person who asks.
A reader of the key, one that holds its newest entry too, is given a
`Tailed::Reset` without a state, whose number the delete took, and
what is appended after it goes on from there. The key's name and that
number stay, so that no number is given twice.

### Log.append

```rust
pub fn append(&self, key: impl Key, value: &V) -> Result<u64>
```

Appends `value` under `key` and gives its number, the next after the
key's newest. Appends from many callers share a commit.

### Log.append_if_seq

```rust
pub fn append_if_seq(&self, key: impl Key, value: &V, seq: u64) -> Result<u64>
```

Appends only while the key's newest entry is the one numbered `seq`, 0
for none yet: a `Conflict` when somebody was first.

### Log.list

```rust
pub fn list(&self, key: impl Key, limit: usize, after: u64) -> Result<LogPage<V>>
```

A page of the entries after the number `after`, 0 for the first,
`limit` at most and never more than 1000 or, past the first, a
megabyte. It does not wait for more: the last entry's number is where
`tail` goes on.

### Log.tail

```rust
pub fn tail(&self, key: impl Key, after: u64) -> Result<Tail<V>>
```

The entries after the number `after`, 0 for the first, and then each
as its commit makes it, without end: no gap between the two, and none
twice. The loop waits for the next until the store closes. A
`Tailed::Reset` comes first where the entries after `after` were
compacted or dropped. A reader slower than the writers holds its place
and reads on from it, a page at a time.

### Log.compact

```rust
pub fn compact<E: From<Error>>(
    &self,
    key: impl Key,
    work: impl FnMut(Option<V>, Vec<Entry<V>>) -> Result<V, E>,
) -> Result<Reset<V>, E>
where
    V: Serialize,
```

Puts what `work` makes of a key's entries in their place: it is given
the state made the last time, if there is one, and the entries after
it, and gives the state with them in it. A long log comes in several
runs of `work`, each given the state the one before made.

The state is written and the entries let go in one commit, or neither.
`work` holds nothing up: what is appended while it runs stays, and when
somebody else compacted the key meanwhile this fails `Conflict` and
writes nothing. Gives the state as it stands; a key without entries
runs nothing.

## LogBuilder

```rust
pub struct LogBuilder<V> { /* private fields */ }
```

How a log opens; `Database::log` makes one.

### LogBuilder.keep

```rust
pub fn keep(self, keep: Duration) -> Self
```

How long an entry is kept after it was appended, for the log itself
and every program that opens it: for ever until an open says, and one
that says none changes nothing. A log that drops its entries by their
age compacts none.

### LogBuilder.open

```rust
pub fn open(self) -> Result<Log<V>>
```

Opens the log, made the first time.

## LogPage

```rust
pub struct LogPage<V> {
    pub items: Vec<Entry<V>>,
    pub next: Option<u64>,
    pub newest: u64,
    pub reset: Option<Reset<V>>,
}
```

A page of a key's entries, in their order.

## Reset

```rust
pub struct Reset<V> {
    pub seq: u64,
    pub state: Option<V>,
}
```

What stands for entries a log has no more, up to `seq`.

## TableChange

```rust
pub struct TableChange {
    pub seq: u64,
    pub op: RowOp,
    pub key: RowKey,
}
```

A change of one row: what happened to it, and its primary key.

## TableChangePage

```rust
pub struct TableChangePage {
    pub items: Vec<TableChange>,
    pub next: Option<u64>,
    pub newest: u64,
    pub reset: Option<u64>,
}
```

A page of a table's changes, in their order.

## TableChanges

```rust
pub struct TableChanges { /* private fields */ }
```

What was written of a table's rows since a number, kept from the day it
was first opened: `Database::changes` opens it.
Clones read the same log.

### TableChanges.table

```rust
pub fn table(&self) -> &str
```

### TableChanges.list

```rust
pub fn list(&self, limit: usize, after: u64) -> Result<TableChangePage>
```

A page of the changes after the number `after`, 0 for the first kept,
`limit` at most and never more than 1000. It does not wait: the
newest page's last number is where `tail` goes on.

### TableChanges.tail

```rust
pub fn tail(&self, after: u64) -> Result<TableTail>
```

The changes after the number `after`, 0 for the first kept, and then
each as its commit makes it, without end: the loop waits for the next
until the store closes. A `TableTailed::Reset` comes first where the
changes after `after` are not all there any more.

## TableChangesBuilder

```rust
pub struct TableChangesBuilder { /* private fields */ }
```

How a table's changes open; `Database::changes` makes
one.

### TableChangesBuilder.keep

```rust
pub fn keep(self, keep: Duration) -> Self
```

How long a change is kept, for the log itself and every program that
opens it: for ever until an open says, and one that says none changes
nothing.

### TableChangesBuilder.open

```rust
pub fn open(self) -> Result<TableChanges>
```

Follows the table: the first time it puts three triggers on it, which
stay there until `Database::drop_changes`.

## TableTail

```rust
pub struct TableTail { /* private fields */ }
```

A table's changes as commits make them, from
`TableChanges::tail`. Walked as an iterator, each step waits for the
next change, as long as it takes, and the walk ends when the store closes.

### TableTail.next_within

```rust
pub fn next_within(&mut self, wait: Duration) -> Result<Option<TableTailed>>
```

The next change, waiting up to `wait` for it: none when none came in
that time, and `Closed` once the store has closed.

## TableTailed

```rust
pub enum TableTailed {
    Change(TableChange),
    Reset { seq: u64 },
}
```

What `TableChanges::tail` gives.

## Tail

```rust
pub struct Tail<V> { /* private fields */ }
```

A key's entries as commits append them, from `Log::tail`. Walked as an
iterator, each step waits for the next entry, as long as it takes, and the
walk ends when the store closes.

### Tail.next_within

```rust
pub fn next_within(&mut self, wait: Duration) -> Result<Option<Tailed<V>>>
```

The next entry, waiting up to `wait` for it: none when none came in
that time, and `Closed` once the store has closed.

## Tailed

```rust
pub enum Tailed<V> {
    Entry(Entry<V>),
    Reset(Reset<V>),
}
```

What `Log::tail` gives.

## TxLog

```rust
pub struct TxLog<'a, V> { /* private fields */ }
```

A log's appends and deletes inside a transaction of its database, from
`tx.with(&edits)`: they commit with the rows or not at all.

### TxLog.append

```rust
pub fn append(&self, key: impl Key, value: &V) -> Result<u64>
```

Appends `value` under `key` and gives its number, as `Log::append`
does, in the transaction's commit: a number a rollback gives back is
the next append's.

### TxLog.append_if_seq

```rust
pub fn append_if_seq(&self, key: impl Key, value: &V, seq: u64) -> Result<u64>
```

Appends only while the key's newest entry is the one numbered `seq`:
a `Conflict` when somebody was first.

### TxLog.delete

```rust
pub fn delete(&self, key: impl Key) -> Result<bool>
```

Deletes every entry of `key` and its state, as `Log::delete` does, in
the transaction's commit: beside the row they belong to.

## Mark

```rust
pub struct Mark { /* private fields */ }
```

A column that marks a row with when it was marked, and the unit it keeps
that time in: `Mark::seconds("deleted_at")`. A column's name alone is a
mark in milliseconds, `"deleted_at".into()`.

### Mark.millis

```rust
pub fn millis(column: impl Into<String>) -> Mark
```

A column that keeps the time in unix milliseconds.

### Mark.seconds

```rust
pub fn seconds(column: impl Into<String>) -> Mark
```

A column that keeps the time in unix seconds, as `unixepoch()` does.

### Mark.column

```rust
pub fn column(&self) -> &str
```

## Migrations

```rust
pub enum Migrations {
    Dir(PathBuf),
    Files(Vec<(String, String)>),
}
```

A database's migrations: a directory of `.sql` files named
`0001_notes.sql`, `0002_tags.sql`, applied in the order of their numbers,
or the files themselves by name, for a program that carries them in its
binary:

```rust
let db = store.database("app").migrations("migrations").open()?;
let db = store
    .database("app")
    .migrations([("0001_notes.sql", "create table notes (id text primary key, title text not null) strict")])
    .open()?;
```

## Added

```rust
pub struct Added<T> {
    pub before: Option<T>,
    pub after: T,
}
```

A row that was added: as the source gave it, and, when it came back after
it was marked gone, as the table held it. A new row has no `before`.

## Changed

```rust
pub struct Changed<T> {
    pub before: T,
    pub after: T,
}
```

A row that changed: as the table held it, and as the source gave it.

## Delta

```rust
pub struct Delta<'m, T> { /* private fields */ }
```

A delta of a source's that names what it dropped too; `Mirror::gone`
makes one.

### Delta.upsert

```rust
pub fn upsert(self, rows: &[T]) -> Result<Diff<T>>
```

Writes what `rows` adds and changes and marks the delta's keys gone,
in one write, as `Mirror::gone` says.

## Diff

```rust
pub struct Diff<T> {
    pub added: Vec<Added<T>>,
    pub changed: Vec<Changed<T>>,
    pub gone: Vec<T>,
    pub same: u64,
    pub suspect: bool,
    pub tag: String,
}
```

What a mirror's call changed, or would change, each row a `T`: the rows
added, the rows changed as they were and as they are, the rows the source
dropped, and how many it named as they were held. A suspect answer wrote
nothing, and neither did `Mirror::diff`.

A row answers by the columns the list's rows carry: an `after` as the
list gave it, a `before` and a gone row as the table held them.

## Guarded

```rust
pub struct Guarded<'m, T> { /* private fields */ }
```

A mirror's `replace` that may write nothing: when too few rows would stay
live, from `Mirror::min_kept`, or when its difference is not the one
expected, from `Mirror::if_same`; one may have both.

### Guarded.min_kept

```rust
pub fn min_kept(self, fraction: f64) -> Self
```

As `Mirror::min_kept` guards it.

### Guarded.if_same

```rust
pub fn if_same(self, plan: impl AsRef<str>) -> Self
```

As `Mirror::if_same` guards it.

### Guarded.replace

```rust
pub fn replace<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)], rows: &[T]) -> Result<Diff<T>>
```

`Mirror::replace`, which writes nothing when a guard holds it back.

### Guarded.diff

```rust
pub fn diff<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)], rows: &[T]) -> Result<Diff<T>>
```

`Mirror::diff`, `suspect` when the guard would hold its replace back.

### Guarded.begin

```rust
pub fn begin<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)]) -> Result<Run<T>>
```

`Mirror::begin`, whose commit writes nothing when a guard holds it
back. A run commits on its own, so inside a transaction it is
`Invalid`: a `replace` there takes the whole list.

## Mirror

```rust
pub struct Mirror<T> { /* private fields */ }
```

A table that mirrors another system; `Database::mirror` opens one.
Clones share it.

### Mirror.replace

```rust
pub fn replace<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)], rows: &[T]) -> Result<Diff<T>>
```

Makes the scope, the rows whose columns hold the scope's values, `&[]`
for the whole table, what `rows` lists, in one write, all of it or
none: adds what the table lacks, writes the compared columns' changes,
and deletes, or marks gone, what the list leaves out. A row the list
names outside the scope is `Invalid`, and so is one whose key holds a
null. Values compare as the table keeps them: a column converts what
it is given as SQLite stores it, `4` given to a text column is `"4"`,
an integer and a real compare by their numbers, and a key's text by
the collation of the index that makes it unique. On a copy of a node
it is `Unavailable`: run it at the file's home.

A scope of mixed types takes `serde_json::Value`s, `json!(1)` beside
`json!("fall")`.

### Mirror.diff

```rust
pub fn diff<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)], rows: &[T]) -> Result<Diff<T>>
```

What `Mirror::replace` would change by now, and nothing is written:
the same answer, its `tag` among it. It reads what the scope holds in
one snapshot and compares after it, so it holds up no writer, and it
runs on a copy of a node too. To write what was shown and nothing
else, give it to `Mirror::if_same`.

```rust
let plan = prices.diff(&[("shop", 1)], &list)?; // shown to a person, who says yes
prices.if_same(&plan).replace(&[("shop", 1)], &list)?; // a conflict if the difference is another by now
```

### Mirror.upsert

```rust
pub fn upsert(&self, rows: &[T]) -> Result<Diff<T>>
```

Writes what `rows` adds and changes, a delta of the source's, and
marks nothing gone: its `gone` is empty. A delta that names what the
source deleted too goes through `Mirror::gone`.

### Mirror.gone

```rust
pub fn gone<K: Serialize>(&self, keys: &[K]) -> Delta<'_, T>
```

An upsert that marks the rows of `keys` gone in the same write, or
deletes them in a mirror without a mark: a page of a source's feed of
changes whole. A key is a value for a key of one column, a tuple in
the key's order, or a struct or a map that carries the key's columns,
a row among them. One the table does not hold live is left out of
the answer, and one `rows` gives too is `Invalid`.

```rust
let diff = prices.gone(&[(1, "c"), (1, "d")]).upsert(&rows)?;
```

### Mirror.min_kept

```rust
pub fn min_kept(&self, fraction: f64) -> Guarded<'_, T>
```

The mirror's `replace` guarded against an answer that cannot be
right: when the scope holds live rows and the list would leave fewer
than `fraction` of them live, an empty list among them, it writes
nothing and answers what it would have done, `suspect`. A fraction
outside `(0, 1]` is `Invalid`.

```rust
let diff = works.min_kept(0.5).replace(&[("course_id", 1)], &[])?;
assert!(diff.suspect); // a course that held works: nothing was deleted
```

### Mirror.if_same

```rust
pub fn if_same(&self, plan: impl AsRef<str>) -> Guarded<'_, T>
```

The mirror's `replace` of one difference alone: when what it would
change by now is another than `plan`, it fails `Conflict` and writes
nothing. `plan` is what `Mirror::diff` answered, or its `tag` as a
browser sent it back.

### Mirror.begin

```rust
pub fn begin<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)]) -> Result<Run<T>>
```

Begins a `replace` of the scope whose list comes in parts: each
`Run::add` gives a part, and `Run::commit` makes the scope what
every part listed, in one write, so that only what no part named is
gone. A run dropped before its commit writes nothing. For a list too
large for one call, or one read a page at a time from its source.

```rust
let run = works.begin(&[("course_id", 1)])?;
for page in &pages {
    run.add(page)?;
}
let diff = run.commit()?; // gone: what no page named
```

## MirrorBuilder

```rust
pub struct MirrorBuilder<T> { /* private fields */ }
```

How a mirror opens; `Database::mirror` makes one.

### MirrorBuilder.key

```rust
pub fn key<I: IntoIterator<Item = S>, S: Into<String>>(self, columns: I) -> Self
```

The columns that name a row at the source, `["course_id", "id"]`: a
unique index or the table's primary key must cover them.

### MirrorBuilder.gone

```rust
pub fn gone(self, mark: impl Into<Mark>) -> Self
```

A column that marks what the source dropped with the store's time
instead of deleting the row, an integer of unix milliseconds or, with
`Mark::seconds("gone_at")`, seconds. A row marked is neither marked
nor answered again, and one the source names once more loses its mark
and is added again.

### MirrorBuilder.change_on

```rust
pub fn change_on<I: IntoIterator<Item = S>, S: Into<String>>(self, columns: I) -> Self
```

The columns whose change makes a row changed; every column the rows
carry but the key's when not given. A row whose compared columns are
the same is not written at all, even where its other columns differ:
a `fetched_at` the source writes at every read changes nothing.

### MirrorBuilder.open

```rust
pub fn open(self) -> Result<Mirror<T>>
```

Opens the mirror once its table has every column it names and its
key names one row; `Invalid` otherwise.

## Run

```rust
pub struct Run<T> { /* private fields */ }
```

A mirror's `replace` whose list comes in parts; `Mirror::begin` makes
one. Its parts wait outside memory until the commit; a run dropped
before it, or that no call reached for five minutes, writes nothing.

### Run.add

```rust
pub fn add(&self, rows: &[T]) -> Result<()>
```

Gives a part of the list, checked as a `replace`'s list is: rows of
the first part's shape, inside the scope, each key once in the whole
run. A part that fails ends the run.

### Run.commit

```rust
pub fn commit(self) -> Result<Diff<T>>
```

Makes the scope what every part listed, as `Mirror::replace` makes
it of one list, and answers what changed.

## TxMirror

```rust
pub struct TxMirror<'t, T> { /* private fields */ }
```

A mirror's calls inside a transaction of its database, `tx.with(&works)`:
what they write commits with the transaction or not at all, and they see
what it wrote.

### TxMirror.min_kept

```rust
pub fn min_kept(&self, fraction: f64) -> Guarded<'t, T>
```

`Mirror::min_kept`, inside the transaction.

### TxMirror.if_same

```rust
pub fn if_same(&self, plan: impl AsRef<str>) -> Guarded<'t, T>
```

`Mirror::if_same`, inside the transaction.

### TxMirror.gone

```rust
pub fn gone<K: Serialize>(&self, keys: &[K]) -> Delta<'t, T>
```

`Mirror::gone`, inside the transaction.

### TxMirror.replace

```rust
pub fn replace<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)], rows: &[T]) -> Result<Diff<T>>
```

`Mirror::replace`, inside the transaction.

### TxMirror.diff

```rust
pub fn diff<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)], rows: &[T]) -> Result<Diff<T>>
```

`Mirror::diff`, inside the transaction: against what it wrote so far.

### TxMirror.upsert

```rust
pub fn upsert(&self, rows: &[T]) -> Result<Diff<T>>
```

`Mirror::upsert`, inside the transaction.

## and

```rust
pub fn and<I>(conditions: I) -> Sql
where
    I: IntoIterator,
    I::Item: Into<Sql>,
```

Conditions joined with `and`, in parentheses, for a group inside an `or`;
an empty `and` finds everything.

## eq

```rust
pub fn eq<T: Serialize + ?Sized>(column: &str, value: &T) -> Sql
```

A column equal to a value, its name quoted; `None` is `is null`.

## has

```rust
pub fn has<T: Serialize + ?Sized>(column: &str, value: &T) -> Sql
```

A JSON list in `column` holding `value`.

## ident

```rust
pub fn ident(name: &str) -> Sql
```

A name, quoted, never SQL: a column a request chooses.

## is_in

```rust
pub fn is_in<T: Serialize>(column: &str, values: &[T]) -> Sql
```

A column holding one of `values`: `in (…)`, written as one value SQLite
reads with `json_each`, so a list of any length is the same statement and
an empty one finds nothing.

## json

```rust
pub fn json<T: Serialize + ?Sized>(value: &T) -> Sql
```

A value kept as its JSON.

## list

```rust
pub fn list<T: Serialize>(values: &[T]) -> Sql
```

A list for `in (…)`, as one JSON value SQLite reads with `json_each`.

## or

```rust
pub fn or<I>(conditions: I) -> Sql
where
    I: IntoIterator,
    I::Item: Into<Sql>,
```

Conditions joined with `or`, in parentheses; an empty `or` finds nothing.

## value

```rust
pub fn value<T: Serialize + ?Sized>(value: &T) -> Sql
```

A value as a piece of SQL, for a column an update sets.

## AtVersion

```rust
pub struct AtVersion<'r, T> { /* private fields */ }
```

The edits of a query made from a version a program saw, from
`Query::if_version`: `tasks.filter(sql::eq("id", &1)).if_version(3).update(…)`.

### AtVersion.update

```rust
pub fn update<I, S>(&self, sets: I) -> Result<Done>
where
    I: IntoIterator<Item = (S, Sql)>,
    S: AsRef<str>,
```

`Query::update` of the rows at the version, all of them or none.

### AtVersion.delete

```rust
pub fn delete(&self) -> Result<Done>
```

`Query::delete` of the rows at the version, all of them or none: a
mark, on a table with a deleted column, which a delete for good is not.

## Direction

```rust
pub enum Direction {
    Asc,
    Desc,
}
```

The way an order goes.

## Query

```rust
pub struct Query<'r, T> { /* private fields */ }
```

A query on a table: a value, each call returning a new one, so that the
first stays as it was. `all`, `one`, `scalar`, `count` and `list` read;
`update` and `delete` write.

```rust
let urgent: Vec<Order> = db
    .table::<Order>("orders")
    .filter(sql::eq("status", "pending"))
    .filter(sql::or([tinystore::sql!("amount >= ?", 1000), sql::eq("priority", "high")]))
    .order_by("created_at", Direction::Desc)
    .limit(50)
    .all()?;
```

### Query.filter

```rust
pub fn filter(&self, condition: impl Into<Sql>) -> Self
```

Adds a condition with `and`: a piece from `sql!`, `sql::eq`, `sql::or`
and the rest. `filter`, since `where` is Rust's own word.

### Query.select

```rust
pub fn select<S>(&self, columns: impl Into<Sql>) -> Query<'r, S>
```

The columns a row holds, as SQL text, and the shape of the row they make.

### Query.include

```rust
pub fn include<C>(&self, name: &str, query: &Query<'_, C>) -> Self
```

Gives each row the rows of another query as a list under `name`, a
field of the row's type, from the same statement: the query names the
row it belongs to in its `filter`, by this table's alias, names its
columns with `select`, and has a `limit`, which counts for each row.
Every value comes back as it is kept.

```rust
let latest = db
    .table::<Post>("posts as p")
    .select::<Post>("p.id, p.title")
    .filter("p.author_id = u.id")
    .order_by("p.id", Direction::Desc)
    .limit(3);
let authors: Vec<Author> = db.table::<Author>("users as u").include("posts", &latest).all()?;
```

### Query.join

```rust
pub fn join(&self, table: impl Into<Joined>, on: impl Into<Sql>) -> Self
```

Joins a table on a condition: by its name, `"users as u"`, which reads
every row of it, or by its handle, `&pages.for_viewer(&viewer)`, which
reads the rows the handle shows. A table with a rule of who sees its
rows is joined by its handle, and `Invalid` by its name.

### Query.left_join

```rust
pub fn left_join(&self, table: impl Into<Joined>, on: impl Into<Sql>) -> Self
```

Joins a table whose columns may be null where no row of it meets the condition.

### Query.group_by

```rust
pub fn group_by<I: IntoIterator<Item = S>, S: AsRef<str>>(&self, columns: I) -> Self
```

Groups the rows by columns, quoted as names.

### Query.having

```rust
pub fn having(&self, condition: impl Into<Sql>) -> Self
```

A condition on the groups, as `filter` takes one.

### Query.order_by

```rust
pub fn order_by(&self, column: &str, direction: Direction) -> Self
```

Orders the rows by a column, quoted as a name, so that a sort a
request chooses cannot be SQL.

### Query.order_by_sql

```rust
pub fn order_by_sql(&self, piece: impl Into<Sql>, direction: Direction) -> Self
```

Orders the rows by a piece of SQL: `sql!("lower(title)")`.

### Query.limit

```rust
pub fn limit(&self, rows: u64) -> Self
```

### Query.offset

```rust
pub fn offset(&self, rows: u64) -> Self
```

### Query.to_sql

```rust
pub fn to_sql(&self) -> Result<Sql>
```

The text and the values the query sends, to read or to log.

### Query.count

```rust
pub fn count(&self) -> Result<u64>
```

How many rows the conditions match, or how many groups with
`group_by`, without the order and the limit.

### Query.explain

```rust
pub fn explain(&self) -> Result<Vec<String>>
```

SQLite's plan for the query, a line a step.

### Query.update

```rust
pub fn update<I, S>(&self, sets: I) -> Result<Done>
where
    I: IntoIterator<Item = (S, Sql)>,
    S: AsRef<str>,
```

Sets columns of the rows the conditions match, each a value from
`sql::value` or a piece of SQL, and says how many changed. A versioned
table's version goes up by one.

### Query.delete

```rust
pub fn delete(&self) -> Result<Done>
```

Deletes the rows the conditions match, and says how many it deleted.
On a table with a deleted column it marks the live ones instead, with
the store's clock, and raises a versioned table's version.

### Query.with_deleted

```rust
pub fn with_deleted(&self) -> Self
```

The query of every row, those the deleted column marks among them.

### Query.deleted_only

```rust
pub fn deleted_only(&self) -> Self
```

The query of the rows the deleted column marks, and of no other.

### Query.restore

```rust
pub fn restore(&self) -> Result<Done>
```

Clears the mark of the marked rows the conditions match, whichever
rows the handle shows, and says how many came back; a versioned
table's version goes up by one.

### Query.purge

```rust
pub fn purge(&self) -> Result<Done>
```

Deletes for good the rows the conditions match of those the handle
shows: the marked ones of `Query::deleted_only`, or every one of
`Query::with_deleted`. A handle that shows the live rows alone
refuses it, `Invalid`, so that nothing live is purged by a handle
that forgot to ask.

### Query.if_version

```rust
pub fn if_version(&self, version: i64) -> AtVersion<'r, T>
```

The edits of a versioned table made from `version`: they write only
when every row the conditions match is at it, all of those rows, and
otherwise nothing, failing `Conflict` with the version a row is at.
No row at all is no conflict: the edit changes none.

### Query.live

```rust
pub fn live(&self) -> Result<Live<T>>
```

The query as one whose answer can be asked about later: its `read`
gives the rows with a tag, and its `changes` tell the rows apart by
the table's primary key, which its select names. One of a transaction
is `invalid`: what it would watch ends with it.

```rust
let tree = db.table::<Page>("pages").filter(sql::eq("space", &1)).live()?;
for change in tree.changes().open()? {
    let change = change?; // the whole answer first, then what changed of it
}
```

### Query.all

```rust
pub fn all(&self) -> Result<Vec<T>>
```

### Query.one

```rust
pub fn one(&self) -> Result<Option<T>>
```

### Query.scalar

```rust
pub fn scalar<V: DeserializeOwned>(&self) -> Result<V>
```

### Query.each

```rust
pub fn each(&self) -> Result<Each<T>>
```

The rows one at a time, read a part at a time from one snapshot, so
that memory holds a part and not the rows: for more than fits in
memory. A snapshot lasts five seconds at most. Ordered by columns by
their names, a unique one last, as `list` is, the walk reads on past
that in a snapshot of its own, after the last row it gave, which sees
the rows as they are then; any other walk fails `limit` there. Inside
a transaction it gives the rows `all` reads.

```rust
for order in db.table::<Order>("orders").order_by("id", Direction::Asc).each()? {
    let order = order?;
}
```

### Query.list

```rust
pub fn list(&self, limit: u64, after: Option<&str>) -> Result<Page<T>>
```

A page after the last row of the one before, by the query's order;
`next` reads the next page, and only of this query, and is none when
no row follows the page. By an order that ends in a unique column,
`created_at` then `id`, no row is read twice or skipped whatever is
written between two pages; by one whose last column rows share, every
row still comes once while none of those rows is written between them.

## Table

```rust
pub struct Table<'r, T> { /* private fields */ }

impl Deref<Target = Query<'r, T>>
```

A table: its queries, and its rows' inserts and upserts. `Deref`s to the
query of all its rows.

A table may keep two columns of its rows for the program: `deleted`, which
marks a row deleted rather than deleting it, so that every query and write
of the handle passes it by, and `version`, which every update raises, so
that an edit made from an old version is refused rather than written over
another's. A statement written by hand is not rewritten: they are the
handle's.

```rust
let tasks = db.table::<Task>("tasks").deleted(sql::Mark::seconds("deleted_at")).version("version");
let edit = tasks.filter(sql::eq("id", &1)).if_version(0).update([("title", sql::value("from b"))]);
if edit.as_ref().is_err_and(|error| error.kind() == ErrorKind::Conflict) {
    // sql app: table tasks: the row is at version 1, not 0
}
tasks.filter(sql::eq("id", &1)).delete()?; // marks deleted_at; no query of tasks finds it
tasks.deleted_only().filter(sql::eq("id", &1)).restore()?;
```

### Table.filter

```rust
pub fn filter(&self, condition: impl Into<Sql>) -> Self
```

Adds a condition with `and`: a piece from `sql!`, `sql::eq`, `sql::or`
and the rest. `filter`, since `where` is Rust's own word.

### Table.select

```rust
pub fn select<S>(&self, columns: impl Into<Sql>) -> Query<'r, S>
```

The columns a row holds, as SQL text, and the shape of the row they make.

### Table.include

```rust
pub fn include<C>(&self, name: &str, query: &Query<'_, C>) -> Self
```

Gives each row the rows of another query as a list under `name`, a
field of the row's type, from the same statement: the query names the
row it belongs to in its `filter`, by this table's alias, names its
columns with `select`, and has a `limit`, which counts for each row.
Every value comes back as it is kept.

```rust
let latest = db
    .table::<Post>("posts as p")
    .select::<Post>("p.id, p.title")
    .filter("p.author_id = u.id")
    .order_by("p.id", Direction::Desc)
    .limit(3);
let authors: Vec<Author> = db.table::<Author>("users as u").include("posts", &latest).all()?;
```

### Table.join

```rust
pub fn join(&self, table: impl Into<Joined>, on: impl Into<Sql>) -> Self
```

Joins a table on a condition: by its name, `"users as u"`, which reads
every row of it, or by its handle, `&pages.for_viewer(&viewer)`, which
reads the rows the handle shows. A table with a rule of who sees its
rows is joined by its handle, and `Invalid` by its name.

### Table.left_join

```rust
pub fn left_join(&self, table: impl Into<Joined>, on: impl Into<Sql>) -> Self
```

Joins a table whose columns may be null where no row of it meets the condition.

### Table.group_by

```rust
pub fn group_by<I: IntoIterator<Item = S>, S: AsRef<str>>(&self, columns: I) -> Self
```

Groups the rows by columns, quoted as names.

### Table.having

```rust
pub fn having(&self, condition: impl Into<Sql>) -> Self
```

A condition on the groups, as `filter` takes one.

### Table.order_by

```rust
pub fn order_by(&self, column: &str, direction: Direction) -> Self
```

Orders the rows by a column, quoted as a name, so that a sort a
request chooses cannot be SQL.

### Table.order_by_sql

```rust
pub fn order_by_sql(&self, piece: impl Into<Sql>, direction: Direction) -> Self
```

Orders the rows by a piece of SQL: `sql!("lower(title)")`.

### Table.limit

```rust
pub fn limit(&self, rows: u64) -> Self
```

### Table.offset

```rust
pub fn offset(&self, rows: u64) -> Self
```

### Table.to_sql

```rust
pub fn to_sql(&self) -> Result<Sql>
```

The text and the values the query sends, to read or to log.

### Table.count

```rust
pub fn count(&self) -> Result<u64>
```

How many rows the conditions match, or how many groups with
`group_by`, without the order and the limit.

### Table.explain

```rust
pub fn explain(&self) -> Result<Vec<String>>
```

SQLite's plan for the query, a line a step.

### Table.update

```rust
pub fn update<I, S>(&self, sets: I) -> Result<Done>
where
    I: IntoIterator<Item = (S, Sql)>,
    S: AsRef<str>,
```

Sets columns of the rows the conditions match, each a value from
`sql::value` or a piece of SQL, and says how many changed. A versioned
table's version goes up by one.

### Table.delete

```rust
pub fn delete(&self) -> Result<Done>
```

Deletes the rows the conditions match, and says how many it deleted.
On a table with a deleted column it marks the live ones instead, with
the store's clock, and raises a versioned table's version.

### Table.with_deleted

```rust
pub fn with_deleted(&self) -> Self
```

The query of every row, those the deleted column marks among them.

### Table.deleted_only

```rust
pub fn deleted_only(&self) -> Self
```

The query of the rows the deleted column marks, and of no other.

### Table.restore

```rust
pub fn restore(&self) -> Result<Done>
```

Clears the mark of the marked rows the conditions match, whichever
rows the handle shows, and says how many came back; a versioned
table's version goes up by one.

### Table.purge

```rust
pub fn purge(&self) -> Result<Done>
```

Deletes for good the rows the conditions match of those the handle
shows: the marked ones of `Query::deleted_only`, or every one of
`Query::with_deleted`. A handle that shows the live rows alone
refuses it, `Invalid`, so that nothing live is purged by a handle
that forgot to ask.

### Table.if_version

```rust
pub fn if_version(&self, version: i64) -> AtVersion<'r, T>
```

The edits of a versioned table made from `version`: they write only
when every row the conditions match is at it, all of those rows, and
otherwise nothing, failing `Conflict` with the version a row is at.
No row at all is no conflict: the edit changes none.

### Table.live

```rust
pub fn live(&self) -> Result<Live<T>>
```

The query as one whose answer can be asked about later: its `read`
gives the rows with a tag, and its `changes` tell the rows apart by
the table's primary key, which its select names. One of a transaction
is `invalid`: what it would watch ends with it.

```rust
let tree = db.table::<Page>("pages").filter(sql::eq("space", &1)).live()?;
for change in tree.changes().open()? {
    let change = change?; // the whole answer first, then what changed of it
}
```

### Table.all

```rust
pub fn all(&self) -> Result<Vec<T>>
```

### Table.one

```rust
pub fn one(&self) -> Result<Option<T>>
```

### Table.scalar

```rust
pub fn scalar<V: DeserializeOwned>(&self) -> Result<V>
```

### Table.each

```rust
pub fn each(&self) -> Result<Each<T>>
```

The rows one at a time, read a part at a time from one snapshot, so
that memory holds a part and not the rows: for more than fits in
memory. A snapshot lasts five seconds at most. Ordered by columns by
their names, a unique one last, as `list` is, the walk reads on past
that in a snapshot of its own, after the last row it gave, which sees
the rows as they are then; any other walk fails `limit` there. Inside
a transaction it gives the rows `all` reads.

```rust
for order in db.table::<Order>("orders").order_by("id", Direction::Asc).each()? {
    let order = order?;
}
```

### Table.list

```rust
pub fn list(&self, limit: u64, after: Option<&str>) -> Result<Page<T>>
```

A page after the last row of the one before, by the query's order;
`next` reads the next page, and only of this query, and is none when
no row follows the page. By an order that ends in a unique column,
`created_at` then `id`, no row is read twice or skipped whatever is
written between two pages; by one whose last column rows share, every
row still comes once while none of those rows is written between them.

### Table.name

```rust
pub fn name(&self) -> &str
```

### Table.deleted

```rust
pub fn deleted(self, mark: impl Into<Mark>) -> Self
```

Marks a row deleted rather than deleting it: the mark's column, a
nullable integer, holds when, by the store's clock, in unix
milliseconds or, with `Mark::seconds("deleted_at")`, seconds. Every
query and write of the handle passes the marked rows by, unless
`Query::with_deleted` or `Query::deleted_only` asks for them;
`delete` marks, `Query::restore` clears the mark, and
`Query::purge` deletes for good. A marked row is still in the file
and holds its key, so an insert of that key fails `Conflict`; an
upsert whose key a marked row holds updates that row and clears its
mark: the row came back.

### Table.version

```rust
pub fn version(self, column: &str) -> Self
```

Counts a row's versions in `column`, an integer, not null, default 0:
every update, delete, restore and upsert of the handle raises it by
one, and an edit after `Query::if_version` writes only rows at the
version it names. The handle sets the column itself: an update or an
upsert's update that names it is `Invalid`, and an insert starts a row
at version 0 whatever the row gives for it.

### Table.keep_history

```rust
pub fn keep_history(self, history: History) -> Self
```

Keeps each row of a versioned table as it was before an edit of the
handle changed it, in a table of the program's own:

```rust
let history = History::table("tasks_history").keep(50).merge(Duration::from_secs(600)).by("updated_by");
let tasks = db.table::<Task>("tasks").version("version").keep_history(history);
for past in tasks.history(&1)? {
    println!("{:?}: {}", past.at, past.row.title); // the newest first
}
```

An update, a delete that marks, a restore and an upsert's update each
keep the rows they change, in the same write: both or neither. A row
deleted for good takes its history with it.

From the handle on, every other write of this process keeps them too,
until the store closes: a statement written by hand, a batch, a mirror
and a trigger. One that leaves the version as it was has it raised, and
one that does not say who made it, on a history told by authors, leaves
the row with none, where the column may be null.

The history's table has every column of the table, `changed_at`, an
integer in the unit the deleted column marks in, milliseconds without
one, and the primary key of the table with the version column last;
an edit is `Invalid`, naming what lacks, until it has.

### Table.insert

```rust
pub fn insert(&self, row: &T) -> Result<T>
```

Inserts a row, every field it has, and gives it back as the file keeps
it: the defaults and the generated columns the database filled. On a
versioned table the row starts at version 0, whatever it gives for
the column, since the version is the handle's to count.

### Table.insert_all

```rust
pub fn insert_all(&self, rows: &[T]) -> Result<Vec<T>>
```

Inserts rows of one shape as one write, all of them or none.

### Table.upsert

```rust
pub fn upsert(&self, row: &T, upsert: Upsert) -> Result<Option<T>>
```

Inserts a row, or, when its key is taken, sets the columns `update`
names on the row that holds it, if that row meets the upsert's
condition; `None` when the condition kept it. On a table with a
deleted column the update clears a mark, and on a versioned one it
raises the version.

### Table.upsert_all

```rust
pub fn upsert_all(&self, rows: &[T], upsert: Upsert) -> Result<Vec<T>>
```

Upserts rows of one shape as one statement, all of them or none, each
as `Table::upsert` does one. It gives back the rows it wrote as the
file keeps them, without a row whose key is held by a row the
condition kept; SQLite refuses a list that holds one key twice.

### Table.history

```rust
pub fn history<K: Serialize + ?Sized>(&self, key: &K) -> Result<Vec<Past<T>>>
```

The past versions of the row under `key`, the newest first, from the
table `Table::keep_history` names: each the row as it was and when an
edit replaced it. The key is the primary key's value, `&1`, or a tuple
in its order, `&(7, "a")`. The row as it is now is not among them, nor
need it be there: a marked row's history reads on.

### Table.visible

```rust
pub fn visible<W, S>(self, rule: impl Fn(&W) -> S + Send + Sync + 'static) -> VisibleTable<'r, T, W>
where
    W: ?Sized,
    S: Into<Sql>,
```

Says which rows somebody may see: a condition on the table's rows,
written for who asks. Every query and write of the handle that
`VisibleTable::for_viewer` gives keeps to it, and so does a join or
an include of that handle. SQL written by hand is not rewritten.

```rust
struct Viewer {
    editor: bool,
}

let pages = db.table::<Page>("pages").deleted("deleted_at").visible(|who: &Viewer| match who.editor {
    true => "1", // every row
    false => "opens_at is null or opens_at <= unixepoch()",
});
let viewer = Viewer { editor: false };
pages.for_viewer(&viewer).filter(sql::eq("book", &1)).all()?;
pages.unscoped().count()?; // a job's, said out loud
```

It comes last, after `Table::deleted` and the rest, since without a
viewer the table has no calls. The rule names the table's columns
plainly, or by the table's own name, `pages.book`, where a subquery of
its own needs it. One that gives no SQL is `Invalid` at every call,
and never every row: a rule that shows every row says `1`.

## Upsert

```rust
pub struct Upsert { /* private fields */ }
```

What an upsert does when the row's key is taken:
`Upsert::on("id").update(["title"]).only_if(sql::eq("author_id", &user_id))`.

### Upsert.on

```rust
pub fn on<I: IntoIterator<Item = S>, S: Into<String>>(conflict: I) -> Upsert
```

The columns whose value, taken, makes the insert an update: the key.

### Upsert.update

```rust
pub fn update<I: IntoIterator<Item = S>, S: Into<String>>(self, columns: I) -> Upsert
```

The columns the update sets from the row; none other changes.

### Upsert.only_if

```rust
pub fn only_if(self, condition: impl Into<Sql>) -> Upsert
```

The condition the row that holds the key must meet, its owner's, or
it stays as it is.

## Reader

```rust
pub struct Reader { /* private fields */ }
```

Several databases read by one statement, from `Store::reader`. Clones
share its connections, which close with the store.

### Reader.all

```rust
pub fn all<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<Vec<T>>
```

The rows a statement gives, as `Database::all` reads them.

### Reader.one

```rust
pub fn one<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<Option<T>>
```

The one row a statement gives, or none, as `Database::one` reads it.

### Reader.scalar

```rust
pub fn scalar<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<T>
```

The one value of the one row a statement gives, as
`Database::scalar` reads it.

### Reader.each

```rust
pub fn each<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<Each<T>>
```

The rows a statement gives, one at a time, as `Database::each`
walks them: five seconds at most.

### Reader.describe

```rust
pub fn describe(&self, statement: impl Into<Sql>) -> Result<Vec<Column>>
```

The columns a statement answers, as `Database::describe` says them.

## BoundStatement

```rust
pub struct BoundStatement { /* private fields */ }
```

A statement bound to the database that runs it, made by
`Database::statement`: what a stream's
`where` keeps a key to, as SQL's `in (select …)` does. A stream lives in
records.db and belongs to no database, so the statement says whose it is.
Nothing runs until a query reads it.

## Sql

```rust
pub struct Sql { /* private fields */ }
```

A statement's text and the values of its `?`s, which are always values and
never SQL, so a value cannot inject any. `sql!` makes one:

```rust
let title: Option<String> = db.one(tinystore::sql!("select title from notes where id = ?", id))?;
```

Text alone is a statement without values: `db.scalar("select count(*) from notes")`.

### Sql.new

```rust
pub fn new(text: impl Into<String>) -> Sql
```

### Sql.bind

```rust
pub fn bind<T: Serialize + ?Sized>(self, value: &T) -> Sql
```

The value of the next `?`. A value SQLite would change, a NaN or an
integer past `i64`, makes the statement `invalid` when it runs.

### Sql.text

```rust
pub fn text(&self) -> &str
```

## Tx

```rust
pub struct Tx<'t> { /* private fields */ }
```

A database's transaction, from `Database::tx`: its
reads see its writes, and a call that fails leaves it as it was before the
call.

### Tx.undoable

```rust
pub fn undoable(&self, keep: Duration) -> Result<String>
```

Has everything the transaction changes from here on be taken back for
as long as `keep` says, by `Database::undo` with the id this gives:

```rust
let undo = db.tx(|tx| -> tinystore::Result<String> {
    let undo = tx.undoable(Duration::from_secs(3600))?;
    tx.exec("update tasks set status = 'done' where list = 4")?;
    Ok(undo)
})?;
let back = db.undo(&undo)?; // back.undone rows, and back.skipped, which others changed since
```

Every statement is seen, those of batches, triggers and foreign keys'
cascades among them, in every table of rows; a change of the schema
and what a virtual table keeps are not. Asked twice in a transaction,
it gives the same id, kept for the longer of the two.

### Tx.expect_same

```rust
pub fn expect_same<T>(&self, query: &impl AsRef<Live<T>>, tag: &str) -> Result<()>
```

Fails `Conflict` when a live query's answer is another now than the
one `tag` is of, its own read's or one a browser sent back, which the
transaction then rolls back for: the query runs again here, where
nothing can change it before the commit, and it sees what the
transaction wrote so far.

### Tx.table

```rust
pub fn table<T>(&self, name: &str) -> Table<'t, T>
```

A table inside the transaction: its calls are the transaction's.

### Tx.all

```rust
pub fn all<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<Vec<T>>
```

The rows a statement gives, each read as a `T`: a struct by its
columns' names, a tuple by their order, a single value when a row has
one column. A write with `returning` runs on the writer and gives its
rows once its commit is durable.

### Tx.one

```rust
pub fn one<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<Option<T>>
```

The one row a statement gives, or none; a statement that gives two is
`invalid`, and a write that gave them rolls back.

### Tx.scalar

```rust
pub fn scalar<T: DeserializeOwned>(&self, statement: impl Into<Sql>) -> Result<T>
```

The one value of the one row a statement gives, as `count(*)` does;
`Option` takes a `NULL`, as `max` over no rows gives.

### Tx.exec

```rust
pub fn exec(&self, statement: impl Into<Sql>) -> Result<Done>
```

### Tx.with

```rust
pub fn with<'h, H: TxHandle>(&self, handle: &'h H) -> H::InTx
```

The calls of a bucket, a queue or a table opened from this database,
inside the transaction: what they write commits with the rows or not at
all. A table comes with all it was opened with, its deleted column and
its rule among them, which `Tx::table` would have to be told again.

```rust
let db = store.database("app").open()?;
let emails = db.queue::<Email>("emails").open()?;
db.tx(|tx| -> tinystore::Result<()> {
    let order: i64 = tx.scalar(tinystore::sql!("insert into orders (total) values (?) returning id", 70))?;
    tx.with(&emails).add(&Email { order })?; // sent only if the order is there
    Ok(())
})?;
```

## Joined

```rust
pub struct Joined { /* private fields */ }
```

What a query joins: a table by its name, `"users as u"`, or a table's
handle, `&pages.for_viewer(&viewer)`, whose join reads the rows the handle
shows and no other.

## VisibleTable

```rust
pub struct VisibleTable<'r, T, W: ?Sized> { /* private fields */ }
```

A table some of whose rows only some may see, from `Table::visible`. It
has no calls of its own: `VisibleTable::for_viewer` gives the table as
somebody sees it, and `VisibleTable::unscoped` every row, so a query that
forgot to say who asks does not compile.

### VisibleTable.name

```rust
pub fn name(&self) -> &str
```

### VisibleTable.for_viewer

```rust
pub fn for_viewer(&self, who: &W) -> Table<'r, T>
```

The table as `who` sees it. A row they may not see is not there: no
query finds or counts it, and an update, a delete, a restore, a purge
and an upsert's update leave it as it is. An insert is not asked about:
it changes no row that is there, and gives back the row it wrote, one
`who` may not see among them.

The rule is asked here, once: a handle kept for later keeps its answer,
a time in it too, so make one for each request.

### VisibleTable.unscoped

```rust
pub fn unscoped(&self) -> Table<'r, T>
```

The table with every row, whoever may see it: a job's, an export's, an
administrator's.

## aio::sql::Each

```rust
pub struct Each<T> { /* private fields */ }
```

The rows of a statement, each as a `T`, as
`Database::each` and
`Query::each` give them: a `Stream` that begins its
walk at its first poll. Dropped, it stops its read at the next row and
gives its reader back. A failure is its last item.

## aio::sql::DatabaseBuilder

```rust
pub struct DatabaseBuilder { /* private fields */ }
```

How a database opens; `Store::database` makes
one, with the blocking builder's options.

### aio::sql::DatabaseBuilder.migrations

```rust
pub fn migrations(self, migrations: impl Into<Migrations>) -> Self
```

The migrations the file must have applied, as
`sql::DatabaseBuilder::migrations` takes them.

### aio::sql::DatabaseBuilder.durability

```rust
pub fn durability(self, durability: Durability) -> Self
```

How far its commits go before they return, as
`sql::DatabaseBuilder::durability` says.

### aio::sql::DatabaseBuilder.backup

```rust
pub fn backup(self, backup: bool) -> Self
```

Whether backups take the database, as
`sql::DatabaseBuilder::backup` says: a fork opens again with `false`.

### aio::sql::DatabaseBuilder.migration_copies

```rust
pub fn migration_copies(self, copies: u32) -> Self
```

Keeps a copy of the database from before each migration an open
applies, the newest so many, as
`sql::DatabaseBuilder::migration_copies` does.

### aio::sql::DatabaseBuilder.open

```rust
pub fn open(self) -> Result<Database>
```

Opens the database as `sql::DatabaseBuilder::open` does: a plain
call, made once at start, since a first open applies and checks the
migrations.

## aio::sql::Reader

```rust
pub struct Reader { /* private fields */ }
```

Several databases read by one statement, its calls awaited, from
`Store::reader`. Clones share its connections.

### aio::sql::Reader.all

```rust
pub fn all<T>(
    &self,
    statement: impl Into<Sql>,
) -> impl Future<Output = Result<Vec<T>>> + Send + 'static
where
    T: DeserializeOwned + Send + 'static,
```

The rows a statement gives, as `Database::all` reads them.

### aio::sql::Reader.one

```rust
pub fn one<T>(
    &self,
    statement: impl Into<Sql>,
) -> impl Future<Output = Result<Option<T>>> + Send + 'static
where
    T: DeserializeOwned + Send + 'static,
```

The one row a statement gives, or none, as `Database::one` reads it.

### aio::sql::Reader.scalar

```rust
pub fn scalar<T>(
    &self,
    statement: impl Into<Sql>,
) -> impl Future<Output = Result<T>> + Send + 'static
where
    T: DeserializeOwned + Send + 'static,
```

The one value of the one row a statement gives, as
`Database::scalar` reads it.

### aio::sql::Reader.each

```rust
pub fn each<T>(&self, statement: impl Into<Sql>) -> Each<T>
where
    T: DeserializeOwned + Send + 'static,
```

The rows a statement gives, one at a time, as `Database::each`
walks them.

### aio::sql::Reader.describe

```rust
pub fn describe(
    &self,
    statement: impl Into<Sql>,
) -> impl Future<Output = Result<Vec<Column>>> + Send + 'static
```

The columns a statement answers, as `Database::describe` says them.

## aio::sql::Database

```rust
pub struct Database { /* private fields */ }
```

An application's database whose calls are awaited: the same file,
writer and readers as `sql::Database`, and the same database when one
is made from the other. Clones share it, and it closes with its store.

### aio::sql::Database.fork

```rust
pub fn fork(&self, name: &str) -> ForkBuilder
```

Copies this database whole, as it stands at one moment, and opens the
copy under `name`, as `sql::Database::fork` does.

```rust
let trial = db.fork("app-trial").ttl(std::time::Duration::from_secs(2 * 60 * 60)).open().await?;
trial.exec("delete from orders where paid = 0").await?;
trial.drop().await?;
```

### aio::sql::Database.drop

```rust
pub fn drop(&self) -> impl Future<Output = Result<()>> + Send + 'static + use<>
```

Removes this fork at once, its files with it, as
`sql::Database::drop` does. Once polled it runs to its end.

### aio::sql::Database.live

```rust
pub fn live<T>(&self, statement: impl Into<Sql>) -> Live<T>
```

A query whose answer can be asked about later, as
`sql::Database::live` makes one: its calls awaited, and its changes
a stream.

```rust
let tree = db.live::<Page>(sql!("select id, title from pages where space = ? order by id", space));
let seen = tree.read().await?;
let mut changes = tree.changes().key(["id"]).since(&seen.tag).open()?;
while let Some(change) = changes.next().await {
    let change = change?; // added, changed, gone
}
```

### aio::sql::Database.log

```rust
pub fn log<V>(&self, name: &str) -> LogBuilder<V>
```

A log of values by key, as `sql::Database::log` opens one: its calls
awaited, and its tail a stream.

```rust
let edits = db.log::<Edit>("edits").open()?;
let seq = edits.append(page, &Edit { by: 42 }).await?;
let mut tail = edits.tail(page, seq)?;
while let Some(each) = tail.next().await {
    let each = each?; // an entry, or a reset
}
```

### aio::sql::Database.drop_log

```rust
pub fn drop_log(&self, name: &str) -> impl Future<Output = Result<bool>> + Send + 'static + use<>
```

Drops the log `name`, as `sql::Database::drop_log` does.

### aio::sql::Database.changes

```rust
pub fn changes(&self, table: &str) -> TableChangesBuilder
```

What is written of `table`'s rows, kept, as
`sql::Database::changes` opens it: its calls awaited, and its tail a
stream.

### aio::sql::Database.drop_changes

```rust
pub fn drop_changes(
    &self,
    table: &str,
) -> impl Future<Output = Result<bool>> + Send + 'static + use<>
```

Takes the triggers of `Database::changes` off `table`, as
`sql::Database::drop_changes` does.

### aio::sql::Database.mirror

```rust
pub fn mirror<T>(&self, table: &str) -> MirrorBuilder<T>
```

A table that mirrors another system, as `sql::Database::mirror`
opens one: its `replace` and `upsert` awaited.

### aio::sql::Database.name

```rust
pub fn name(&self) -> &str
```

### aio::sql::Database.blocking

```rust
pub fn blocking(&self) -> &Database
```

The same database, for its blocking calls.

### aio::sql::Database.statement

```rust
pub fn statement(&self, statement: impl Into<Sql>) -> BoundStatement
```

A statement bound to this database, for a stream's `where`, as
`sql::Database::statement` binds one: nothing runs until a query
reads it, as it starts on the store's pool.

### aio::sql::Database.all

```rust
pub fn all<T>(
    &self,
    statement: impl Into<Sql>,
) -> impl Future<Output = Result<Vec<T>>> + Send + 'static
where
    T: DeserializeOwned + Send + 'static,
```

The rows a statement gives, each read as a `T`, as
`sql::Database::all` reads them. A statement that writes, as one
with `returning` does, is queued at the writer by the read that finds
it writes, and from then on it commits whether or not its future is
still awaited.

### aio::sql::Database.one

```rust
pub fn one<T>(
    &self,
    statement: impl Into<Sql>,
) -> impl Future<Output = Result<Option<T>>> + Send + 'static
where
    T: DeserializeOwned + Send + 'static,
```

The one row a statement gives, or none, as `sql::Database::one`
reads it; it runs as `Database::all` does.

### aio::sql::Database.scalar

```rust
pub fn scalar<T>(
    &self,
    statement: impl Into<Sql>,
) -> impl Future<Output = Result<T>> + Send + 'static
where
    T: DeserializeOwned + Send + 'static,
```

The one value of the one row a statement gives, as
`sql::Database::scalar` reads it; it runs as `Database::all` does.

### aio::sql::Database.describe

```rust
pub fn describe(
    &self,
    statement: impl Into<Sql>,
) -> impl Future<Output = Result<Vec<Column>>> + Send + 'static
```

The columns a statement answers, in its order, with the types their
tables declare, as `sql::Database::describe` says them: compiled on
a reader on the store's pool, and nothing of it run.

### aio::sql::Database.each

```rust
pub fn each<T>(&self, statement: impl Into<Sql>) -> Each<T>
where
    T: DeserializeOwned + Send + 'static,
```

The rows a statement gives, one at a time, as `sql::Database::each`
walks them: a `Stream` whose parts are read on the store's pool from
one snapshot, each row decoded as it is polled, so that memory holds
a part and not the rows. Its walk begins at its first poll; past five
seconds of one snapshot it fails `limit`.

### aio::sql::Database.exec

```rust
pub fn exec(&self, statement: impl Into<Sql>) -> impl Future<Output = Result<Done>> + Send + 'static
```

Runs a write once it is durable, sharing a commit with the writes of
other callers, as `sql::Database::exec` does. On a copy it is passed
to the home from a thread of its own, which waits for the home's
answer.

### aio::sql::Database.batch

```rust
pub fn batch<I>(&self, writes: I) -> impl Future<Output = Result<Vec<Done>>> + Send + 'static
where
    I: IntoIterator,
    I::Item: Into<Write>,
```

Runs writes known before they run as one, all of them or none, as
`sql::Database::batch` does: statements, and jobs' adds of queues
opened from the database, `queue.adding(&job)`.

### aio::sql::Database.tx

```rust
pub fn tx<T, E, F>(&self, work: F) -> impl Future<Output = Result<T, E>> + Send + 'static
where
    F: FnOnce(&Tx<'_>) -> Result<T, E> + Send + 'static,
    T: Send + 'static,
    E: From<Error> + Send + 'static,
```

Runs `work` in a transaction that holds the writer, as
`sql::Database::tx` does, on a thread of the store's pool: `work` is
blocking, so it must not wait for the program's awaits, and it runs on
no executor's thread. Inside, a bucket or a queue opened from the
database joins it through `tx.with(&handle)`.

The database's transactions wait in one line, one at a time in the
order they were polled, whether awaited or asked for over the wire;
those waiting hold no thread. Its five seconds count from its first
poll, its wait in the line among them. A panic in `work` rolls the
transaction back and is resumed at the `.await`.

```rust
let booked = db
    .tx(move |tx| -> tinystore::Result<bool> {
        let left: i64 = tx.scalar(sql!("select seats_left from flights where id = ?", flight_id))?;
        if left == 0 {
            return Ok(false); // sold out: nothing is written
        }
        tx.exec(sql!("update flights set seats_left = seats_left - 1 where id = ?", flight_id))?;
        Ok(true)
    })
    .await?;
```

### aio::sql::Database.preview

```rust
pub fn preview<T, E, F>(
    &self,
    work: F,
) -> impl Future<Output = Result<Preview<T>, E>> + Send + 'static
where
    F: FnOnce(&Tx<'_>) -> Result<T, E> + Send + 'static,
    T: Send + 'static,
    E: From<Error> + Send + 'static,
```

Runs `work` as a transaction, says every row it changed and rolls it
back, as `sql::Database::preview` does: on the store's pool and in
the line `Database::tx` waits in.

```rust
let preview = db.preview(|tx| tx.exec("update tasks set status = 'done' where list = 4")).await?;
println!("{} rows would change", preview.changes.len());
```

### aio::sql::Database.undo

```rust
pub fn undo(&self, undo: &str) -> impl Future<Output = Result<Undone>> + Send + 'static + use<>
```

Takes back what the transaction that gave `undo` changed, as
`sql::Database::undo` does, in the line `Database::tx` waits in;
once polled it runs to its end.

```rust
let back = db.undo(&undo).await?;
println!("{} rows went back, {} were changed since", back.undone, back.skipped.len());
```

### aio::sql::Database.undo_if_unchanged

```rust
pub fn undo_if_unchanged(
    &self,
    undo: &str,
) -> impl Future<Output = Result<Undone>> + Send + 'static + use<>
```

`Database::undo` of all of it or none, as
`sql::Database::undo_if_unchanged` does.

### aio::sql::Database.table

```rust
pub fn table<T>(&self, name: &str) -> Table<T>
```

A table of the database, typed where it opens, as
`sql::Database::table` gives one: its inserts and upserts, and its
queries, each awaited. It costs nothing until its first call.

### aio::sql::Database.bucket

```rust
pub fn bucket<V: Value>(&self, name: &str) -> BucketBuilder<V>
```

A bucket kept in this database's file, as `Database::bucket` opens
one, its calls awaited: its writes commit with the rows in
`tx` through `tx.with(&bucket)`.

### aio::sql::Database.once

```rust
pub fn once<V: Value>(&self, name: &str) -> OnceBuilder<V>
```

Functions run once a key, their answers kept in this database's file,
as `Database::once` keeps them, the functions here async. Inside
`tx` `tx.with(&answers).run(…)` takes
a function that does not await, as the transaction's own does not.

### aio::sql::Database.events

```rust
pub fn events(&self, stream: &str) -> EventsBuilder<'_>
```

The store's stream `stream` opened through this database, as
`Database::events` opens it, its calls awaited: its appends commit
with the rows in `tx` through
`tx.with(&audit)`, and in `batch`
through `appending`.

### aio::sql::Database.files

```rust
pub fn files(&self, name: &str) -> FilesBuilder<'_>
```

A set of files kept in this database's file, as `Database::files`
opens one, its calls awaited: its writes commit with the rows in
`tx` through `tx.with(&files)`.

### aio::sql::Database.queue

```rust
pub fn queue<V>(&self, name: &str) -> QueueBuilder<V>
where
    V: Serialize + DeserializeOwned + Send + 'static,
```

A queue kept in this database's file, as `Database::queue` opens
one, its calls awaited: its jobs commit with the rows in
`tx` through `tx.with(&queue)`, and
in `batch` through
`adding`.

### aio::sql::Database.search_index

```rust
pub fn search_index<T: DeserializeOwned + Send + 'static>(&self, name: &str) -> TableIndexBuilder<T>
```

An index of a table of this database, as `Database::search_index`
opens one, its calls awaited. Its rows change with the table's, in
their commit; a search inside `tx`
goes through `tx.with(&index)` and sees what the transaction wrote.

### aio::sql::Database.drop_search_index

```rust
pub fn drop_search_index(&self, name: &str) -> impl Future<Output = Result<bool>> + Send + 'static
```

Drops the table's index `name` this database keeps, as
`Database::drop_search_index` does. It runs in one transaction, so
it waits in the database's line with its transactions, on no thread,
and once polled it runs to its end: the triggers come off the table
in one commit or not at all, whether or not its future is still awaited.

## aio::sql::Query

```rust
pub struct Query<T> { /* private fields */ }
```

A query on a table whose calls are awaited, built as
`sql::Query` is: each step returns a new query, so that the first
stays as it was. `all`, `one`, `scalar`, `count`, `explain` and `list`
read on the store's pool; `update` and `delete` write.

```rust
let urgent: Vec<Order> = db
    .table::<Order>("orders")
    .filter(sql::eq("status", "pending"))
    .order_by("created_at", Direction::Desc)
    .limit(50)
    .all()
    .await?;
```

### aio::sql::Query.live

```rust
pub fn live(&self) -> Result<Live<T>>
```

The query as one whose answer can be asked about later, as
`sql::Query::live` makes it: a plain call, which runs nothing.

### aio::sql::Query.filter

```rust
pub fn filter(&self, condition: impl Into<Sql>) -> Self
```

Adds a condition with `and`, as `sql::Query::filter` does.

### aio::sql::Query.select

```rust
pub fn select<S>(&self, columns: impl Into<Sql>) -> Query<S>
```

The columns a row holds, as SQL text, and the shape of the row they
make, as `sql::Query::select` says.

### aio::sql::Query.include

```rust
pub fn include<C>(&self, name: &str, query: &Query<C>) -> Self
```

Gives each row the rows of another query as a list under `name`, as
`sql::Query::include` does, in the same statement.

### aio::sql::Query.join

```rust
pub fn join(&self, table: impl Into<Joined>, on: impl Into<Sql>) -> Self
```

Joins a table, by its name or by its handle, on a condition, as
`sql::Query::join` does.

### aio::sql::Query.left_join

```rust
pub fn left_join(&self, table: impl Into<Joined>, on: impl Into<Sql>) -> Self
```

Joins a table whose columns may be null where no row of it meets the condition.

### aio::sql::Query.group_by

```rust
pub fn group_by<I: IntoIterator<Item = S>, S: AsRef<str>>(&self, columns: I) -> Self
```

Groups the rows by columns, quoted as names.

### aio::sql::Query.having

```rust
pub fn having(&self, condition: impl Into<Sql>) -> Self
```

A condition on the groups, as `filter` takes one.

### aio::sql::Query.order_by

```rust
pub fn order_by(&self, column: &str, direction: Direction) -> Self
```

Orders the rows by a column, quoted as a name.

### aio::sql::Query.order_by_sql

```rust
pub fn order_by_sql(&self, piece: impl Into<Sql>, direction: Direction) -> Self
```

Orders the rows by a piece of SQL: `sql!("lower(title)")`.

### aio::sql::Query.limit

```rust
pub fn limit(&self, rows: u64) -> Self
```

### aio::sql::Query.offset

```rust
pub fn offset(&self, rows: u64) -> Self
```

### aio::sql::Query.to_sql

```rust
pub fn to_sql(&self) -> Result<Sql>
```

The text and the values the query sends, to read or to log.

### aio::sql::Query.count

```rust
pub fn count(&self) -> impl Future<Output = Result<u64>> + Send + 'static
```

How many rows the conditions match, or how many groups, as
`sql::Query::count` counts them.

### aio::sql::Query.explain

```rust
pub fn explain(&self) -> impl Future<Output = Result<Vec<String>>> + Send + 'static
```

SQLite's plan for the query, a line a step.

### aio::sql::Query.update

```rust
pub fn update<I, S>(&self, sets: I) -> impl Future<Output = Result<Done>> + Send + 'static
where
    I: IntoIterator<Item = (S, Sql)>,
    S: AsRef<str>,
```

Sets columns of the rows the conditions match, as
`sql::Query::update` does, and says how many changed.

### aio::sql::Query.delete

```rust
pub fn delete(&self) -> impl Future<Output = Result<Done>> + Send + 'static
```

Deletes the rows the conditions match, or marks them on a table with
a deleted column, as `sql::Query::delete` does, and says how many.

### aio::sql::Query.with_deleted

```rust
pub fn with_deleted(&self) -> Self
```

The query of every row, as `sql::Query::with_deleted` reads them.

### aio::sql::Query.deleted_only

```rust
pub fn deleted_only(&self) -> Self
```

The query of the marked rows alone, as `sql::Query::deleted_only` reads them.

### aio::sql::Query.restore

```rust
pub fn restore(&self) -> impl Future<Output = Result<Done>> + Send + 'static
```

Clears the mark of the marked rows the conditions match, as
`sql::Query::restore` does.

### aio::sql::Query.purge

```rust
pub fn purge(&self) -> impl Future<Output = Result<Done>> + Send + 'static
```

Deletes for good what the handle shows of the rows the conditions
match, as `sql::Query::purge` does; refused on the live rows alone.

### aio::sql::Query.if_version

```rust
pub fn if_version(&self, version: i64) -> AtVersion<T>
```

The edits made from `version`, as `sql::Query::if_version` gives them.

### aio::sql::Query.all

```rust
pub fn all(&self) -> impl Future<Output = Result<Vec<T>>> + Send + 'static
```

### aio::sql::Query.one

```rust
pub fn one(&self) -> impl Future<Output = Result<Option<T>>> + Send + 'static
```

### aio::sql::Query.scalar

```rust
pub fn scalar<V: DeserializeOwned + Send + 'static>(
    &self,
) -> impl Future<Output = Result<V>> + Send + 'static
```

### aio::sql::Query.list

```rust
pub fn list(
    &self,
    limit: u64,
    after: Option<&str>,
) -> impl Future<Output = Result<Page<T>>> + Send + 'static
```

A page after the last row of the one before, by the query's order, as
`sql::Query::list` reads one; its `next` reads the next page, and
only of this query.

### aio::sql::Query.each

```rust
pub fn each(&self) -> Each<T>
```

The rows one at a time, as `sql::Query::each` walks them: a `Stream`
whose parts are read on the store's pool, each row decoded as it is
polled. Ordered by columns by their names, a unique one last, it reads
on past one snapshot's five seconds.

```rust
let mut orders = db.table::<Order>("orders").order_by("id", Direction::Asc).each();
while let Some(order) = orders.next().await {
    let order = order?;
}
```

## aio::sql::Table

```rust
pub struct Table<T> { /* private fields */ }

impl Deref<Target = Query<T>>
```

A table whose calls are awaited: its queries, and its rows' inserts and
upserts, as `sql::Table` has them. `Deref`s to the query of all its
rows.

### aio::sql::Table.live

```rust
pub fn live(&self) -> Result<Live<T>>
```

The query as one whose answer can be asked about later, as
`sql::Query::live` makes it: a plain call, which runs nothing.

### aio::sql::Table.filter

```rust
pub fn filter(&self, condition: impl Into<Sql>) -> Self
```

Adds a condition with `and`, as `sql::Query::filter` does.

### aio::sql::Table.select

```rust
pub fn select<S>(&self, columns: impl Into<Sql>) -> Query<S>
```

The columns a row holds, as SQL text, and the shape of the row they
make, as `sql::Query::select` says.

### aio::sql::Table.include

```rust
pub fn include<C>(&self, name: &str, query: &Query<C>) -> Self
```

Gives each row the rows of another query as a list under `name`, as
`sql::Query::include` does, in the same statement.

### aio::sql::Table.join

```rust
pub fn join(&self, table: impl Into<Joined>, on: impl Into<Sql>) -> Self
```

Joins a table, by its name or by its handle, on a condition, as
`sql::Query::join` does.

### aio::sql::Table.left_join

```rust
pub fn left_join(&self, table: impl Into<Joined>, on: impl Into<Sql>) -> Self
```

Joins a table whose columns may be null where no row of it meets the condition.

### aio::sql::Table.group_by

```rust
pub fn group_by<I: IntoIterator<Item = S>, S: AsRef<str>>(&self, columns: I) -> Self
```

Groups the rows by columns, quoted as names.

### aio::sql::Table.having

```rust
pub fn having(&self, condition: impl Into<Sql>) -> Self
```

A condition on the groups, as `filter` takes one.

### aio::sql::Table.order_by

```rust
pub fn order_by(&self, column: &str, direction: Direction) -> Self
```

Orders the rows by a column, quoted as a name.

### aio::sql::Table.order_by_sql

```rust
pub fn order_by_sql(&self, piece: impl Into<Sql>, direction: Direction) -> Self
```

Orders the rows by a piece of SQL: `sql!("lower(title)")`.

### aio::sql::Table.limit

```rust
pub fn limit(&self, rows: u64) -> Self
```

### aio::sql::Table.offset

```rust
pub fn offset(&self, rows: u64) -> Self
```

### aio::sql::Table.to_sql

```rust
pub fn to_sql(&self) -> Result<Sql>
```

The text and the values the query sends, to read or to log.

### aio::sql::Table.count

```rust
pub fn count(&self) -> impl Future<Output = Result<u64>> + Send + 'static
```

How many rows the conditions match, or how many groups, as
`sql::Query::count` counts them.

### aio::sql::Table.explain

```rust
pub fn explain(&self) -> impl Future<Output = Result<Vec<String>>> + Send + 'static
```

SQLite's plan for the query, a line a step.

### aio::sql::Table.update

```rust
pub fn update<I, S>(&self, sets: I) -> impl Future<Output = Result<Done>> + Send + 'static
where
    I: IntoIterator<Item = (S, Sql)>,
    S: AsRef<str>,
```

Sets columns of the rows the conditions match, as
`sql::Query::update` does, and says how many changed.

### aio::sql::Table.delete

```rust
pub fn delete(&self) -> impl Future<Output = Result<Done>> + Send + 'static
```

Deletes the rows the conditions match, or marks them on a table with
a deleted column, as `sql::Query::delete` does, and says how many.

### aio::sql::Table.with_deleted

```rust
pub fn with_deleted(&self) -> Self
```

The query of every row, as `sql::Query::with_deleted` reads them.

### aio::sql::Table.deleted_only

```rust
pub fn deleted_only(&self) -> Self
```

The query of the marked rows alone, as `sql::Query::deleted_only` reads them.

### aio::sql::Table.restore

```rust
pub fn restore(&self) -> impl Future<Output = Result<Done>> + Send + 'static
```

Clears the mark of the marked rows the conditions match, as
`sql::Query::restore` does.

### aio::sql::Table.purge

```rust
pub fn purge(&self) -> impl Future<Output = Result<Done>> + Send + 'static
```

Deletes for good what the handle shows of the rows the conditions
match, as `sql::Query::purge` does; refused on the live rows alone.

### aio::sql::Table.if_version

```rust
pub fn if_version(&self, version: i64) -> AtVersion<T>
```

The edits made from `version`, as `sql::Query::if_version` gives them.

### aio::sql::Table.all

```rust
pub fn all(&self) -> impl Future<Output = Result<Vec<T>>> + Send + 'static
```

### aio::sql::Table.one

```rust
pub fn one(&self) -> impl Future<Output = Result<Option<T>>> + Send + 'static
```

### aio::sql::Table.scalar

```rust
pub fn scalar<V: DeserializeOwned + Send + 'static>(
    &self,
) -> impl Future<Output = Result<V>> + Send + 'static
```

### aio::sql::Table.list

```rust
pub fn list(
    &self,
    limit: u64,
    after: Option<&str>,
) -> impl Future<Output = Result<Page<T>>> + Send + 'static
```

A page after the last row of the one before, by the query's order, as
`sql::Query::list` reads one; its `next` reads the next page, and
only of this query.

### aio::sql::Table.each

```rust
pub fn each(&self) -> Each<T>
```

The rows one at a time, as `sql::Query::each` walks them: a `Stream`
whose parts are read on the store's pool, each row decoded as it is
polled. Ordered by columns by their names, a unique one last, it reads
on past one snapshot's five seconds.

```rust
let mut orders = db.table::<Order>("orders").order_by("id", Direction::Asc).each();
while let Some(order) = orders.next().await {
    let order = order?;
}
```

### aio::sql::Table.visible

```rust
pub fn visible<W, S>(self, rule: impl Fn(&W) -> S + Send + Sync + 'static) -> VisibleTable<T, W>
where
    W: ?Sized,
    S: Into<Sql>,
```

Says which rows somebody may see, as `sql::Table::visible` does; it
comes last, after `Table::deleted` and the rest.

### aio::sql::Table.name

```rust
pub fn name(&self) -> &str
```

### aio::sql::Table.deleted

```rust
pub fn deleted(self, mark: impl Into<Mark>) -> Self
```

Marks a row deleted rather than deleting it, as `sql::Table::deleted` does.

### aio::sql::Table.version

```rust
pub fn version(self, column: &str) -> Self
```

Counts a row's versions, as `sql::Table::version` does.

### aio::sql::Table.keep_history

```rust
pub fn keep_history(self, history: History) -> Self
```

Keeps each row as it was before an edit changed it, as
`sql::Table::keep_history` does.

### aio::sql::Table.history

```rust
pub fn history<K: Serialize + ?Sized>(
    &self,
    key: &K,
) -> impl Future<Output = Result<Vec<Past<T>>>> + Send + 'static
```

The past versions of the row under `key`, the newest first, as
`sql::Table::history` reads them, on the store's pool.

### aio::sql::Table.insert

```rust
pub fn insert(&self, row: &T) -> impl Future<Output = Result<T>> + Send + 'static
```

Inserts a row and gives it back as the file keeps it, as
`sql::Table::insert` does. The row is encoded when the call is made.

### aio::sql::Table.insert_all

```rust
pub fn insert_all(&self, rows: &[T]) -> impl Future<Output = Result<Vec<T>>> + Send + 'static
```

Inserts rows of one shape as one write, all of them or none, as
`sql::Table::insert_all` does.

### aio::sql::Table.upsert

```rust
pub fn upsert(
    &self,
    row: &T,
    upsert: Upsert,
) -> impl Future<Output = Result<Option<T>>> + Send + 'static
```

Inserts a row, or updates the row that holds its key, as
`sql::Table::upsert` does; `None` when the upsert's condition kept
that row.

### aio::sql::Table.upsert_all

```rust
pub fn upsert_all(
    &self,
    rows: &[T],
    upsert: Upsert,
) -> impl Future<Output = Result<Vec<T>>> + Send + 'static
```

Upserts rows of one shape as one statement, all of them or none, as
`sql::Table::upsert_all` does. The rows are encoded when the call is
made.

## aio::sql::AtVersion

```rust
pub struct AtVersion<T> { /* private fields */ }
```

The awaited edits made from a version a program saw, as
`sql::AtVersion` has them.

### aio::sql::AtVersion.update

```rust
pub fn update<I, S>(&self, sets: I) -> impl Future<Output = Result<Done>> + Send + 'static
where
    I: IntoIterator<Item = (S, Sql)>,
    S: AsRef<str>,
```

An update of the rows at the version, all of them or none.

### aio::sql::AtVersion.delete

```rust
pub fn delete(&self) -> impl Future<Output = Result<Done>> + Send + 'static
```

A delete, a mark on a table with a deleted column, of the rows at the
version, all of them or none.

## aio::sql::ForkBuilder

```rust
pub struct ForkBuilder { /* private fields */ }
```

A fork about to be made, from `Database::fork`, with the blocking
builder's options.

### aio::sql::ForkBuilder.ttl

```rust
pub fn ttl(self, ttl: Duration) -> Self
```

How long the fork is kept, as `sql::ForkBuilder::ttl` says.

### aio::sql::ForkBuilder.backup

```rust
pub fn backup(self, backup: bool) -> Self
```

Whether backups take the fork, as `sql::ForkBuilder::backup` says.

### aio::sql::ForkBuilder.run_jobs

```rust
pub fn run_jobs(self, run_jobs: bool) -> Self
```

Whether the fork's queues run their jobs, as
`sql::ForkBuilder::run_jobs` says.

### aio::sql::ForkBuilder.open

```rust
pub fn open(self) -> impl Future<Output = Result<Database>> + Send + 'static
```

Makes the fork and opens it, on the store's pool. Once polled it runs
to its end, and a fork nobody awaits any more stays until its `ttl`.

## aio::sql::Changes

```rust
pub struct Changes<T>(_)
```

The changes of a live query's answer as commits make them, a `Stream`
that waits on no thread: each is compared and decoded on the store's
pool, once the one before it was taken. It ends when the store closes.

## aio::sql::ChangesBuilder

```rust
pub struct ChangesBuilder<T> { /* private fields */ }
```

How awaited changes open, with the blocking builder's options.

### aio::sql::ChangesBuilder.key

```rust
pub fn key<I: IntoIterator<Item = S>, S: Into<String>>(self, columns: I) -> Self
```

The columns that name one row, as `sql::ChangesBuilder::key` takes them.

### aio::sql::ChangesBuilder.since

```rust
pub fn since(self, tag: &str) -> Self
```

The tag of the answer you hold already, as `sql::ChangesBuilder::since` takes it.

### aio::sql::ChangesBuilder.open

```rust
pub fn open(self) -> Result<Changes<T>>
```

Opens the changes: a plain call, which runs nothing.

## aio::sql::Live

```rust
pub struct Live<T> { /* private fields */ }
```

A query whose answer can be asked about later, the same one as
`sql::Live`, its calls awaited.

### aio::sql::Live.is_current

```rust
pub fn is_current(&self, tag: &str) -> impl Future<Output = Result<bool>> + Send + 'static + use<T>
where
    T: 'static,
```

Whether the answer is still the one `tag` is of, as
`sql::Live::is_current` says.

### aio::sql::Live.changes

```rust
pub fn changes(&self) -> ChangesBuilder<T>
```

The changes of the answer, as `sql::Live::changes` gives them.

### aio::sql::Live.read

```rust
pub fn read(&self) -> impl Future<Output = Result<Seen<T>>> + Send + 'static + use<T>
```

The answer as it stands, its rows and its tag.

## aio::sql::Log

```rust
pub struct Log<V> { /* private fields */ }
```

A log whose calls are awaited, the same one as `sql::Log`.

### aio::sql::Log.name

```rust
pub fn name(&self) -> &str
```

### aio::sql::Log.blocking

```rust
pub fn blocking(&self) -> &Log<V>
```

The same log for blocking code.

### aio::sql::Log.append

```rust
pub fn append<K: Key>(
    &self,
    key: K,
    value: &V,
) -> impl Future<Output = Result<u64>> + Send + 'static + use<V, K>
```

Appends `value` under `key` and gives its number, as
`sql::Log::append` does.

### aio::sql::Log.append_if_seq

```rust
pub fn append_if_seq<K: Key>(
    &self,
    key: K,
    value: &V,
    seq: u64,
) -> impl Future<Output = Result<u64>> + Send + 'static + use<V, K>
```

Appends only while the key's newest entry is the one numbered `seq`,
as `sql::Log::append_if_seq` does.

### aio::sql::Log.delete

```rust
pub fn delete<K: Key>(
    &self,
    key: K,
) -> impl Future<Output = Result<bool>> + Send + 'static + use<V, K>
```

Deletes every entry of `key` and its state, as `sql::Log::delete`
does.

### aio::sql::Log.list

```rust
pub fn list<K: Key>(
    &self,
    key: K,
    limit: usize,
    after: u64,
) -> impl Future<Output = Result<LogPage<V>>> + Send + 'static + use<V, K>
```

A page of the entries after the number `after`, as
`sql::Log::list` reads one.

### aio::sql::Log.tail

```rust
pub fn tail(&self, key: impl Key, after: u64) -> Result<Tail<V>>
```

The entries after the number `after` and then each as its commit makes
it, as `sql::Log::tail` gives them: a plain call, which reads
nothing until the stream is polled.

### aio::sql::Log.compact

```rust
pub async fn compact<F, E>(
    &self,
    key: impl Key,
    work: impl FnMut(Option<V>, Vec<Entry<V>>) -> F,
) -> Result<Reset<V>, E>
where
    V: Serialize,
    F: Future<Output = Result<V, E>>,
    E: From<Error>,
```

Puts what `work` makes of a key's entries in their place, as
`sql::Log::compact` does, `work` awaited and no thread held while it
runs. Its future dropped before the last write leaves the log as it
was.

## aio::sql::LogBuilder

```rust
pub struct LogBuilder<V> { /* private fields */ }
```

How an awaited log opens, with the blocking builder's options.

### aio::sql::LogBuilder.keep

```rust
pub fn keep(self, keep: Duration) -> Self
```

How long an entry is kept, as `sql::LogBuilder::keep` takes it.

### aio::sql::LogBuilder.open

```rust
pub fn open(self) -> Result<Log<V>>
```

Opens the log, a plain call, which writes only the first time.

## aio::sql::TableChanges

```rust
pub struct TableChanges { /* private fields */ }
```

A table's changes whose calls are awaited, the same as
`sql::TableChanges`.

### aio::sql::TableChanges.table

```rust
pub fn table(&self) -> &str
```

### aio::sql::TableChanges.list

```rust
pub fn list(
    &self,
    limit: usize,
    after: u64,
) -> impl Future<Output = Result<TableChangePage>> + Send + 'static + use<>
```

A page of the changes after the number `after`, as
`sql::TableChanges::list` reads one.

### aio::sql::TableChanges.tail

```rust
pub fn tail(&self, after: u64) -> Result<TableTail>
```

The changes after the number `after` and then each as its commit makes
it, as `sql::TableChanges::tail` gives them.

## aio::sql::TableChangesBuilder

```rust
pub struct TableChangesBuilder { /* private fields */ }
```

How a table's awaited changes open.

### aio::sql::TableChangesBuilder.keep

```rust
pub fn keep(self, keep: Duration) -> Self
```

How long a change is kept, as `sql::TableChangesBuilder::keep`
takes it.

### aio::sql::TableChangesBuilder.open

```rust
pub fn open(self) -> Result<TableChanges>
```

Follows the table, a plain call, which writes only the first time.

## aio::sql::TableTail

```rust
pub struct TableTail(_)
```

A table's changes as commits make them, a `Stream` that waits on no
thread and ends when the store closes.

## aio::sql::Tail

```rust
pub struct Tail<V>(_)
```

A key's entries as commits append them, a `Stream` that waits on no
thread and ends when the store closes.

## aio::sql::Delta

```rust
pub struct Delta<'m, T> { /* private fields */ }
```

An awaited delta that names what the source dropped too, as
`sql::Delta`; `Mirror::gone` makes one.

### aio::sql::Delta.upsert

```rust
pub fn upsert(self, rows: &[T]) -> impl Future<Output = Result<Diff<T>>> + Send + 'static
```

Writes what `rows` adds and changes and marks the delta's keys gone,
in one write.

## aio::sql::Guarded

```rust
pub struct Guarded<'m, T> { /* private fields */ }
```

An awaited mirror's `replace` with its guards, as `sql::Guarded`;
`Mirror::min_kept` and `Mirror::if_same` make one.

### aio::sql::Guarded.min_kept

```rust
pub fn min_kept(self, fraction: f64) -> Self
```

As `sql::Mirror::min_kept` guards it.

### aio::sql::Guarded.if_same

```rust
pub fn if_same(self, plan: impl AsRef<str>) -> Self
```

As `sql::Mirror::if_same` guards it.

### aio::sql::Guarded.replace

```rust
pub fn replace<S: AsRef<str>, V: Serialize>(
    &self,
    scope: &[(S, V)],
    rows: &[T],
) -> impl Future<Output = Result<Diff<T>>> + Send + 'static
```

`Mirror::replace`, which writes nothing when a guard holds it back.

### aio::sql::Guarded.diff

```rust
pub fn diff<S: AsRef<str>, V: Serialize>(
    &self,
    scope: &[(S, V)],
    rows: &[T],
) -> impl Future<Output = Result<Diff<T>>> + Send + 'static
```

`Mirror::diff`, `suspect` when the guard would hold its replace back.

### aio::sql::Guarded.begin

```rust
pub fn begin<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)]) -> Result<Run<T>>
```

`Mirror::begin`, whose commit writes nothing when a guard holds it back.

## aio::sql::Mirror

```rust
pub struct Mirror<T> { /* private fields */ }
```

A table that mirrors another system whose calls are awaited, the same
mirror as `sql::Mirror`. Each call checks and converts its rows when it
is made, so that its future borrows nothing, and writes in its first poll.

### aio::sql::Mirror.replace

```rust
pub fn replace<S: AsRef<str>, V: Serialize>(
    &self,
    scope: &[(S, V)],
    rows: &[T],
) -> impl Future<Output = Result<Diff<T>>> + Send + 'static
```

The scope made what `rows` lists, as `sql::Mirror::replace` makes it.

### aio::sql::Mirror.diff

```rust
pub fn diff<S: AsRef<str>, V: Serialize>(
    &self,
    scope: &[(S, V)],
    rows: &[T],
) -> impl Future<Output = Result<Diff<T>>> + Send + 'static
```

What `replace` would change by now, nothing written, as
`sql::Mirror::diff` answers it.

### aio::sql::Mirror.min_kept

```rust
pub fn min_kept(&self, fraction: f64) -> Guarded<'_, T>
```

`replace` with its min_kept guard, as `sql::Mirror::min_kept` guards it.

### aio::sql::Mirror.if_same

```rust
pub fn if_same(&self, plan: impl AsRef<str>) -> Guarded<'_, T>
```

`replace` of one difference alone, as `sql::Mirror::if_same` guards it.

### aio::sql::Mirror.begin

```rust
pub fn begin<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)]) -> Result<Run<T>>
```

A `replace` whose list comes in parts, as `sql::Mirror::begin`
begins one: its table checked now, its parts and commit awaited.

### aio::sql::Mirror.upsert

```rust
pub fn upsert(&self, rows: &[T]) -> impl Future<Output = Result<Diff<T>>> + Send + 'static
```

What `rows` adds and changes, as `sql::Mirror::upsert` writes it.

### aio::sql::Mirror.gone

```rust
pub fn gone<K: Serialize>(&self, keys: &[K]) -> Delta<'_, T>
```

An upsert that marks the rows of `keys` gone in the same write, as
`sql::Mirror::gone` says.

## aio::sql::MirrorBuilder

```rust
pub struct MirrorBuilder<T> { /* private fields */ }
```

How an awaited mirror opens, with the blocking builder's options.

### aio::sql::MirrorBuilder.key

```rust
pub fn key<I: IntoIterator<Item = S>, S: Into<String>>(self, columns: I) -> Self
```

The columns that name a row at the source, as `sql::MirrorBuilder::key` takes them.

### aio::sql::MirrorBuilder.gone

```rust
pub fn gone(self, mark: impl Into<Mark>) -> Self
```

The column that marks what the source dropped, as `sql::MirrorBuilder::gone` says.

### aio::sql::MirrorBuilder.change_on

```rust
pub fn change_on<I: IntoIterator<Item = S>, S: Into<String>>(self, columns: I) -> Self
```

The columns whose change makes a row changed, as `sql::MirrorBuilder::change_on` says.

### aio::sql::MirrorBuilder.open

```rust
pub fn open(self) -> Result<Mirror<T>>
```

Opens the mirror as `sql::MirrorBuilder::open` does: a plain call,
which reads the table's columns and indexes.

## aio::sql::Run

```rust
pub struct Run<T> { /* private fields */ }
```

An awaited mirror's `replace` in parts, the same run as `sql::Run`.

### aio::sql::Run.add

```rust
pub fn add(&self, rows: &[T]) -> impl Future<Output = Result<()>> + Send + 'static
```

Gives a part of the list, as `sql::Run::add` does, checked when
the call is made.

### aio::sql::Run.commit

```rust
pub fn commit(self) -> impl Future<Output = Result<Diff<T>>> + Send + 'static
```

Makes the scope what every part listed, as `sql::Run::commit`
does, its answer decoded on the store's pool.

## aio::sql::VisibleTable

```rust
pub struct VisibleTable<T, W: ?Sized> { /* private fields */ }
```

A table some of whose rows only some may see, as `sql::VisibleTable` is
one: it has no calls until it is told who asks.

### aio::sql::VisibleTable.name

```rust
pub fn name(&self) -> &str
```

### aio::sql::VisibleTable.for_viewer

```rust
pub fn for_viewer(&self, who: &W) -> Table<T>
```

The table as `who` sees it, as `sql::VisibleTable::for_viewer` gives
it: the rule is asked here, once.

### aio::sql::VisibleTable.unscoped

```rust
pub fn unscoped(&self) -> Table<T>
```

The table with every row, whoever may see it.

<!-- Generated by `bun run reference` in web/ from crates/tinystore through rustdoc. Edit the doc comments there, not this file. -->
