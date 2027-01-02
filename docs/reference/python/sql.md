# SQL API for Python

Every public class, function and type of the SQL engine in `tinystore`, generated from its source. The [SQL guide](../../guides/sql/README.md) explains how to use them, and the [Bun and Node](../bun/sql.md), [Go](../go/sql.md) and [Rust](../rust/sql.md) pages list the same API.

## Sql

```python
@dataclass(frozen=True, slots=True)
class Sql:
    text: str
    values: tuple[SqlArg, ...] = ()
    bare: bool = False  # whether it stands beside others in an and or an or without parentheses: one column's comparison
    now: Unit | None = None  # the unit of the store's time that the first ? takes, before values: what a table's delete marks with
    history: Keeping | None = None  # what a write of a table's handle keeps of the rows it changes, on a handle with a history
```

A piece of SQL and the values of its ``?``s, which are always values and never SQL.

``sql`` makes one; a call, a batch and a table's query take it.

## Mark

```python
@dataclass(frozen=True, slots=True)
class Mark:
    column: str
    unit: Unit = 'ms'
```

A column that marks a row with when it was marked, by the store's clock, and the unit it keeps that time in.

``sql.Mark("deleted_at", unit="s")``: a column's name alone keeps milliseconds.

## History

```python
@dataclass(frozen=True, slots=True)
class History:
    table: str  # the table a migration made for them: every column of the table it is the history of, ``changed_at``, an integer, and the primary key of that table with its version column last
    keep: int | None = None  # the past versions kept of a row, the newest ones; every one unless said
    merge: Duration | None = None  # edits this soon after a row's newest past version add none of their own, so that a person who saves every few seconds leaves one version and not fifty: with ``by``, only while the same one edits
    by: str | None = None  # the table's column that names who made a version: an update and an upsert must set it, since one that forgot would pass for the one before
```

Where a table's handle keeps the past versions of its rows, and how many.

``sql.History("tasks_history", keep=50, merge="10m", by="updated_by")``.

## Condition

```python
Condition = Sql | Mapping[str, Any]
```

A condition: equal values by column, or a piece of SQL.

## sql

```python
sql = SqlMaker()
```

## Done

```python
@dataclass(frozen=True, slots=True)
class Done:
    changes: int
    last_insert_rowid: int
```

What a write changed: the rows, and SQLite's rowid of the row it inserted, 0 when none.

## Column

```python
@dataclass(frozen=True, slots=True)
class Column:
    name: str  # its name as the statement's rows name it
    type: str | None = None  # the type its table declares for it, as SQLite keeps it, ``INTEGER`` or ``varchar(80)``; None for an expression
    nullable: bool | None = None  # whether a row may hold None there: False where none can, True where the table's column takes it or the statement may make it, as a left join that finds no row does, and None where the statement does not tell
    table: str | None = None  # the table whose own column it is, through any view or subquery; None for an expression
    column: str | None = None  # the column of that table, whatever the statement calls it
```

A column a statement answers.

## Database

```python
class Database:
    name: str
```

An application's database: ``await store.database("app", migrations=...)``.

The verb says what comes back: all the rows, one or none, one value, or
what a write changed. A write with ``returning`` goes through a read's
verb and runs on the writer, its rows given once it is durable.

### Database.bucket

```python
@overload
def bucket[T](
    name: str,
    of: type[T],
    *,
    ttl: Duration | None = None,
    idle: Duration | None = None,
    encrypted: bool = False,
) -> Bucket[T]: ...
@overload
def bucket(
    name: str,
    of: None = None,
    *,
    ttl: Duration | None = None,
    idle: Duration | None = None,
    encrypted: bool = False,
) -> Bucket[Any]: ...
def bucket(
    name: str,
    of: Any = None,
    *,
    ttl: Duration | None = None,
    idle: Duration | None = None,
    encrypted: bool = False,
) -> Bucket[Any]: ...
```

A bucket of values of one type by key; without a type, any JSON value, or keys alone as a set:

    sessions = store.bucket("sessions", Session, idle="30d")
    codes = store.bucket("login-codes", int, ttl="15m")
    seen = store.bucket("stripe-events", ttl="7d")

A str, bytes, int, float or bool is kept as itself; a dataclass, a
TypedDict, a pydantic model or a list or dict of them as JSON.
``encrypted=True`` keeps every value sealed with the store's
encryption key. One of a database, ``db.bucket``, is kept in its file
beside its tables, and its writes commit with the rows in ``db.tx``,
through ``tx.with_(sessions)``.

### Database.once

```python
@overload
def once[T](
    name: str,
    of: type[T],
    *,
    keep: Duration | None = None,
    fresh: Duration | None = None,
    encrypted: bool = False,
) -> Once[T]: ...
@overload
def once(
    name: str,
    of: None = None,
    *,
    keep: Duration | None = None,
    fresh: Duration | None = None,
    encrypted: bool = False,
) -> Once[Any]: ...
def once(
    name: str,
    of: Any = None,
    *,
    keep: Duration | None = None,
    fresh: Duration | None = None,
    encrypted: bool = False,
) -> Once[Any]: ...
```

Functions run once a key, their JSON answers kept a day unless keep says.

``store.once("charges", Receipt)``; with fresh, shorter than keep, an
answer older than it is answered at once while one new one is made in
the background. With encrypted, every answer is sealed with the store's
encryption key, as an encrypted bucket's values are, and a name keeps
whether it is encrypted.

Those of a database, ``db.once``, are kept in its file: inside
``db.tx``, ``tx.with_(orders).run(…)`` keeps the answer in the commit of
the rows its function writes, or neither, so a request sent twice makes
one row whenever the process dies:

    orders = db.once("orders", Order, keep="1d")

### Database.queue

```python
@overload
def queue[T](
    name: str,
    of: type[T],
    *,
    attempts: int | None = None,
    backoff: Backoff | None = None,
    timeout: Duration | None = None,
    concurrency: int | Concurrency | None = None,
    rate: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    max_waiting: int | None = None,
    group_rate: str | None = None,
    quiet: Quiet | None = None,
    failed_to: Queue[Any] | None = None,
    keep_done: Duration | None = None,
    keep_runs: Duration | None = None,
) -> Queue[T]: ...
@overload
def queue(
    name: str,
    of: None = None,
    *,
    attempts: int | None = None,
    backoff: Backoff | None = None,
    timeout: Duration | None = None,
    concurrency: int | Concurrency | None = None,
    rate: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    max_waiting: int | None = None,
    group_rate: str | None = None,
    quiet: Quiet | None = None,
    failed_to: Queue[Any] | None = None,
    keep_done: Duration | None = None,
    keep_runs: Duration | None = None,
) -> Queue[Any]: ...
def queue(
    name: str,
    of: Any = None,
    *,
    attempts: int | None = None,
    backoff: Backoff | None = None,
    timeout: Duration | None = None,
    concurrency: int | Concurrency | None = None,
    rate: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    max_waiting: int | None = None,
    group_rate: str | None = None,
    quiet: Quiet | None = None,
    failed_to: Queue[Any] | None = None,
    keep_done: Duration | None = None,
    keep_runs: Duration | None = None,
) -> Queue[Any]: ...
```

A queue of jobs of one type, JSON, run in the order of their time:

    emails = store.queue("emails", Email, attempts=20, backoff=Backoff(initial="5s", max="30m"))
    refreshes = store.queue("refreshes", Refresh, concurrency=Concurrency(total=8, group=2))

``failed_to`` is another queue kept in the same file, of
``Failed[Email]``, which a job that failed for good is added to in the
commit that fails it. ``keep_done`` is how long a done job with an id is
kept to be read: without it or ``dedupe``, an hour for a job with a
result, and not at all for one without. ``keep_runs`` keeps each run,
for ``runs``.

One of a database, ``db.queue``, is kept in its file, and its jobs
commit with the rows in ``db.tx``, through ``tx.with_(queue)``. It
shares the database's writer, which is the point and its cost.

### Database.files

```python
def files(
    name: str,
    *,
    ttl: Duration | None = None,
    idle: Duration | None = None,
    max_file_size: Size | None = None,
    max_size: Size | None = None,
    when_full: WhenFull | None = None,
    max_folder_size: Size | None = None,
    builds: Builds | None = None,
    s3: S3 | None = None,
) -> Files: ...
```

A named set of files by path, written whole and replaced whole:

    avatars = store.files("avatars")
    reports = store.files("reports", ttl="24h", max_file_size="2GiB")

``idle`` counts a file's term from its last get or head; ``max_size``
is the ceiling of the set's files together, kept in the set, past
which a write evicts the files used least recently, or with
``when_full="refuse"`` fails LimitError. ``max_folder_size`` is the
most each folder directly in the set may hold, its files and its
slots together, for writes through this handle: a write past it fails
LimitError and removes nothing. ``builds`` bounds how many of its
get_or_creates run at once. ``s3`` keeps the files' bytes in a bucket,
their rows in the store as ever.

Those of a database, ``db.files``, are kept in its file, a file's bytes
past 16 KiB in the folder beside it, and their writes commit with the
rows in ``db.tx``, through ``tx.with_(files)``.

### Database.all

```python
@overload
async def all[T](of: type[T], statement: Statement, /, *values: Any) -> list[T]: ...
@overload
async def all(statement: Statement, /, *values: Any) -> list[dict[str, Any]]: ...
async def all(first: Any, /, *rest: Any) -> list[Any]: ...
```

Every row a statement gives: ``await db.all(Note, "select * from notes where author_id = ?", user_id)``.

### Database.one

```python
@overload
async def one[T](of: type[T], statement: Statement, /, *values: Any) -> T | None: ...
@overload
async def one(statement: Statement, /, *values: Any) -> dict[str, Any] | None: ...
async def one(first: Any, /, *rest: Any) -> Any: ...
```

The one row a statement gives, or None; two are InvalidError, and a write that gave them rolls back.

### Database.scalar

```python
@overload
async def scalar[T](of: type[T], statement: Statement, /, *values: Any) -> T: ...
@overload
async def scalar(statement: Statement, /, *values: Any) -> Any: ...
async def scalar(first: Any, /, *rest: Any) -> Any: ...
```

The one value of the one row a statement gives, as count(*) does; None as SQL answers it.

### Database.table

```python
@overload
def table[T](
    name: str,
    of: type[T],
    *,
    deleted: str | Mark | None = None,
    version: str | None = None,
    history: History | None = None,
) -> Table[T]: ...
@overload
def table[T, W](
    name: str,
    of: type[T],
    *,
    deleted: str | Mark | None = None,
    version: str | None = None,
    history: History | None = None,
    visible: Callable[[W], Condition],
) -> VisibleTable[T, W]: ...
@overload
def table(
    name: str,
    of: None = None,
    *,
    deleted: str | Mark | None = None,
    version: str | None = None,
    history: History | None = None,
) -> Table[dict[str, Any]]: ...
@overload
def table[W](
    name: str,
    of: None = None,
    *,
    deleted: str | Mark | None = None,
    version: str | None = None,
    history: History | None = None,
    visible: Callable[[W], Condition],
) -> VisibleTable[dict[str, Any], W]: ...
def table(
    name: str,
    of: Any = None,
    *,
    deleted: str | Mark | None = None,
    version: str | None = None,
    history: History | None = None,
    visible: Callable[[Any], Condition] | None = None,
) -> Table[Any] | VisibleTable[Any, Any]: ...
```

A table of the database, typed where it opens: its rows' inserts and upserts, and queries.

It costs nothing until its first call; open each once, in the module
that owns it: ``notes = db.table("notes", Note)``. ``deleted`` and
``version`` name the columns that mark a deleted row and count a row's
versions: ``db.table("tasks", Task, deleted="deleted_at", version="version")``.
A delete marks with the store's clock, in milliseconds, or seconds
with ``deleted=sql.Mark("deleted_at", unit="s")``. ``history`` keeps
each row as it was before an edit of the handle changed it, in a table
beside this one: ``history=sql.History("tasks_history", keep=50)``.

``visible`` is a rule of who sees which rows, a condition written for
who asks. The table then reads and writes nothing until it is told who
does, ``pages.for_(viewer)``, or that nobody in particular does,
``pages.unscoped()``: see ``VisibleTable``.

### Database.exec

```python
async def exec(statement: Statement, /, *values: Any) -> Done: ...
```

Runs a write once it is durable; writes from many callers share a commit, each failing alone.

### Database.describe

```python
async def describe(statement: Statement, /, *values: Any) -> list[Column]: ...
```

The columns a statement answers, in its order, whether or not it answers a row.

The server compiles it and runs nothing: the values of its ``?``s are
not read and may be left out. A statement that writes is InvalidError.

    columns = await db.describe("select id, title from notes where author_id = ?")
    # [Column(name='id', type='TEXT', nullable=False, table='notes', column='id'), …]

### Database.columns

```python
async def columns(statement: Statement, /, *values: Any) -> dict[str, list[Any]]: ...
```

What ``all`` gives, by its columns: a list a column, by the column's name.

For rows by the thousand, a chart's points: they come faster, and
nobody turns rows into columns after.

### Database.each

```python
@overload
def each[T](of: type[T], statement: Statement, /, *values: Any) -> AsyncIterator[T]: ...
@overload
def each(statement: Statement, /, *values: Any) -> AsyncIterator[dict[str, Any]]: ...
def each(first: Any, /, *rest: Any) -> AsyncIterator[Any]: ...
```

The rows a statement gives, one at a time as their parts arrive.

An export holds a part, not every row, however many there are. The
server reads them a part at a time from one snapshot, which lasts five
seconds at most: a walk that takes longer fails ``limit``, and is read
a page at a time with a table's ``list``, or ordered by its key with a
table's ``each``, which reads on past it.

### Database.statement

```python
def statement(statement: Statement, /, *values: Any) -> BoundStatement: ...
```

A statement bound to this database, for a stream's where: it keeps a key to its one column's values.

Nothing runs until a query reads it, once as the query starts, on a reader of this file.

    teachers = db.statement("select id from teachers")
    await events.count(since="1d", where={"userId": teachers})

### Database.events

```python
def events(stream: str, *, keep: Duration | None = None) -> Events: ...
```

The store's stream of events, opened through this database.

The same calls and reads as ``store.events(stream)`` gives, the stream
in records.db where every stream lives. Its appends inside ``db.tx``,
through ``tx.with_(audit)``, and in ``db.batch``, through
``audit.appending``, are kept in this database's file with the rows
and reach the stream once they commit, before the call returns: an
event exists exactly when the change it records does:

    audit = db.events("audit")

### Database.search_index

```python
@overload
def search_index[T](
    name: str,
    of: type[T],
    *,
    table: str,
    key: str | Sequence[str] | None = None,
    fields: Fields,
    filters: Sequence[str] = (),
    typo_tolerance: bool | None = None,
    layouts: Sequence[KeyboardLayout] = (),
    synonyms: Mapping[str, str] | None = None,
    vectors: Vectors | None = None,
    hybrid: Hybrid | None = None,
    rebuild: Literal['automatic', 'manual'] | None = None,
) -> TableIndex[T]: ...
@overload
def search_index(
    name: str,
    of: None = None,
    *,
    table: str,
    key: str | Sequence[str] | None = None,
    fields: Fields,
    filters: Sequence[str] = (),
    typo_tolerance: bool | None = None,
    layouts: Sequence[KeyboardLayout] = (),
    synonyms: Mapping[str, str] | None = None,
    vectors: Vectors | None = None,
    hybrid: Hybrid | None = None,
    rebuild: Literal['automatic', 'manual'] | None = None,
) -> TableIndex[dict[str, Any]]: ...
def search_index(
    name: str,
    of: Any = None,
    *,
    table: str,
    key: str | Sequence[str] | None = None,
    fields: Fields,
    filters: Sequence[str] = (),
    typo_tolerance: bool | None = None,
    layouts: Sequence[KeyboardLayout] = (),
    synonyms: Mapping[str, str] | None = None,
    vectors: Vectors | None = None,
    hybrid: Hybrid | None = None,
    rebuild: Literal['automatic', 'manual'] | None = None,
) -> TableIndex[Any]: ...
```

An index of a table of this database, kept in its file: its rows found again by their words or vectors.

Each hit's value is its row as ``all`` reads it. The table owns the
rows and the index follows them: every change of a row, by any
statement, trigger or migration, reaches it in the commit that makes
it, and one by a process beside the store within a second:

    articles = db.search_index("articles_search", Article, table="articles", fields={"title": 2, "body": 1})

### Database.drop_search_index

```python
async def drop_search_index(name: str) -> bool: ...
```

Drops a table's index this database keeps, its triggers off the table; says whether there was one.

### Database.live

```python
@overload
def live[T](of: type[T], statement: Statement, /, *values: Any) -> Live[T]: ...
@overload
def live(statement: Statement, /, *values: Any) -> Live[dict[str, Any]]: ...
def live(first: Any, /, *rest: Any) -> Live[Any]: ...
```

A query whose answer can be asked about later: its ``read`` gives the rows with a tag.

``is_current`` says whether a tag's answer stands, and ``changes``
waits for what changes of it, whoever wrote.

    tree = db.live(Page, "select id, title from pages where space = ? order by id", space)
    seen = await tree.read()

### Database.log

```python
@overload
def log[T](name: str, of: type[T], *, keep: Duration | None = None) -> Log[T]: ...
@overload
def log(name: str, of: None = None, *, keep: Duration | None = None) -> Log[Any]: ...
def log(name: str, of: Any = None, *, keep: Duration | None = None) -> Log[Any]: ...
```

A log of values by key kept in this database's file.

Entries are appended and never changed, each key numbers its own 1, 2,
3 … with no hole, and a reader follows one from any number on. Inside
``db.tx`` an append commits with the rows, through
``tx.with_(edits)``. A value is kept as JSON, and bytes as they are.
``keep`` is how long the log keeps an entry, for ever until an open
says:

    edits = db.log("edits", Edit, keep="30d")
    seq = await edits.append(page_id, edit)
    async for e in edits.tail(page_id, after=seq):
        show(e)

### Database.drop_log

```python
async def drop_log(name: str) -> bool: ...
```

Drops the log ``name`` with every entry of it; says whether there was one.

### Database.changes

```python
def changes(table: str, *, keep: Duration | None = None) -> TableChanges: ...
```

Every row written of a table from the first read of this on, kept.

What happened to it and its primary key, in the order of the commits,
by any statement, batch, trigger, cascade or process. It puts three
triggers on the table, which stay until ``drop_changes``:

    orders = db.changes("orders", keep="7d")
    async for change in orders.tail(after=cursor):
        ...  # change.seq, change.op, change.key

### Database.drop_changes

```python
async def drop_changes(table: str) -> bool: ...
```

Takes the triggers of ``changes`` off a table and forgets its changes; says whether there were any.

### Database.mirror

```python
@overload
def mirror[T](
    table: str,
    of: type[T],
    *,
    key: Sequence[str],
    gone: str | Mark | None = None,
    change_on: Sequence[str] | None = None,
) -> Mirror[T]: ...
@overload
def mirror(
    table: str,
    of: None = None,
    *,
    key: Sequence[str],
    gone: str | Mark | None = None,
    change_on: Sequence[str] | None = None,
) -> Mirror[dict[str, Any]]: ...
def mirror(
    table: str,
    of: Any = None,
    *,
    key: Sequence[str],
    gone: str | Mark | None = None,
    change_on: Sequence[str] | None = None,
) -> Mirror[Any]: ...
```

A table that mirrors another system: its ``replace`` and ``upsert`` answer what was added, changed and gone.

``key`` names a row at the source, and a unique index or the table's
primary key covers it; ``gone`` marks what the source dropped with the
store's clock instead of deleting it, in unix milliseconds or seconds
with ``sql.Mark("gone_at", unit="s")``; ``change_on`` names the columns
whose change makes a row changed, every column the rows carry but the
key's when not given.

    works = db.mirror("works", Work, key=["course_id", "id"], gone=sql.Mark("gone_at", unit="s"))

### Database.batch

```python
async def batch(writes: Sequence[Sql | Adding | Appending]) -> list[Done]: ...
```

Writes known before they run, written as one: all of them or none, in a shared commit.

A write is a statement, a job's add of a queue opened from the
database, ``queue.adding``, which commits with the rows and changed 1
job, or 0 when its id was taken, or an event's append of a stream
opened from it, ``audit.appending``, which reaches the stream before
the batch returns. The answer says what each did, in their order.

    await db.batch([sql("update notes set body = ? where id = ?", body, id), indexing.adding(Index(id))])

### Database.tx

```python
@overload
async def tx[R](fn: Callable[[SqlTx], Awaitable[R]]) -> R: ...
@overload
async def tx[R](fn: Callable[[SyncSqlTx], R]) -> R: ...
async def tx(fn: Callable[[Any], Any]) -> Any: ...
```

Runs fn in a transaction that holds the writer, for writes that depend on what its reads found.

Returning commits, an exception rolls back. It runs once, five seconds
at most, past which the store rolls it back; inside it, call nothing
that waits on the world. A plain function runs in a thread, its tx
that of ``tinystore.sync``, whose calls it makes without await.

### Database.preview

```python
@overload
async def preview[R](fn: Callable[[SqlTx], Awaitable[R]]) -> Preview[R]: ...
@overload
async def preview[R](fn: Callable[[SyncSqlTx], R]) -> Preview[R]: ...
async def preview(fn: Callable[[Any], Any]) -> Preview[Any]: ...
```

Runs fn as a transaction, says every row it changed, by whatever statement, and rolls it back.

What a large update or an import would do, before anybody lets it.
Messages, jobs and events of handles in it never leave. What a virtual
table keeps, and a change of the schema, run and are not among the
changes:

    preview = await db.preview(lambda tx: tx.exec("update tasks set status = 'done' where list = ?", 4))
    # preview.changes[0]: RowChange("tasks", 3, "update", {"status": "open"}, {"status": "done"})

### Database.undo

```python
async def undo(undo: str, *, if_unchanged: bool = False) -> Undone: ...
```

Takes back what the transaction that gave ``undo`` changed, and only that, in a transaction of its own.

A column goes back if it still holds what the transaction left there, a
row it inserted goes if nobody touched it, and one it deleted comes
back. What others changed since stays, and ``skipped`` says which:

    back = await db.undo(undo)
    # Undone(undone=11, skipped=[Skipped("tasks", 3, ["status"])], redo="9f86…")

``if_unchanged`` takes back all of it or none: ConflictError, and
nothing changed, when anything was changed since. A second undo of one
id changes nothing and has no ``redo``; an id whose time ran out is
NotFoundError.

### Database.fork

```python
async def fork(
    name: str,
    *,
    ttl: Duration | None = None,
    backup: bool = False,
    run_jobs: bool = False,
) -> Database: ...
```

Copies this database whole, as it stands at one moment, and opens the copy under ``name``.

A name the store holds is ConflictError. It is for trying something on
real data and throwing it away: what is written to either after that,
the other does not see:

    trial = await db.fork("app-trial", ttl="2h")
    await trial.exec("delete from orders where paid = 0")
    await trial.drop()

It is a full copy, made while the database is read and written as
before: at once on a disk that shares blocks between files, and else
as long as writing the database once takes. All that lives in the file comes along, its buckets, answers
of ``once``, files, logs and tables' indexes. There is no merge: to
keep what was tried, run the same statements on the database.

``ttl`` is how long the fork is kept: once it is over the store
removes it within a minute, in use or not; without it the fork stays
until ``drop``. Backups take it only with ``backup=True``. Its queues'
workers take no job unless ``run_jobs=True``: the jobs were copied,
and run in the database they were added to as well. After a restart
it is ``store.database(name, backup=False)``.

### Database.drop

```python
async def drop() -> None: ...
```

Removes this fork at once, its files with it.

Every handle of it is ClosedError from then on, and the database it
was made of is as it was. A database that is no fork is InvalidError,
and stays.

## SqlTx

```python
@noted
class SqlTx:
    ...
```

A database's transaction, from ``db.tx``.

Its reads see its writes, and a call that fails leaves it as it was
before the call. Its calls go one at a time, in order.

### SqlTx.all

```python
@overload
async def all[T](of: type[T], statement: Statement, /, *values: Any) -> list[T]: ...
@overload
async def all(statement: Statement, /, *values: Any) -> list[dict[str, Any]]: ...
async def all(first: Any, /, *rest: Any) -> list[Any]: ...
```

Every row a statement gives: ``await db.all(Note, "select * from notes where author_id = ?", user_id)``.

### SqlTx.one

```python
@overload
async def one[T](of: type[T], statement: Statement, /, *values: Any) -> T | None: ...
@overload
async def one(statement: Statement, /, *values: Any) -> dict[str, Any] | None: ...
async def one(first: Any, /, *rest: Any) -> Any: ...
```

The one row a statement gives, or None; two are InvalidError, and a write that gave them rolls back.

### SqlTx.scalar

```python
@overload
async def scalar[T](of: type[T], statement: Statement, /, *values: Any) -> T: ...
@overload
async def scalar(statement: Statement, /, *values: Any) -> Any: ...
async def scalar(first: Any, /, *rest: Any) -> Any: ...
```

The one value of the one row a statement gives, as count(*) does; None as SQL answers it.

### SqlTx.table

```python
@overload
def table[T](
    name: str,
    of: type[T],
    *,
    deleted: str | Mark | None = None,
    version: str | None = None,
    history: History | None = None,
) -> Table[T]: ...
@overload
def table[T, W](
    name: str,
    of: type[T],
    *,
    deleted: str | Mark | None = None,
    version: str | None = None,
    history: History | None = None,
    visible: Callable[[W], Condition],
) -> VisibleTable[T, W]: ...
@overload
def table(
    name: str,
    of: None = None,
    *,
    deleted: str | Mark | None = None,
    version: str | None = None,
    history: History | None = None,
) -> Table[dict[str, Any]]: ...
@overload
def table[W](
    name: str,
    of: None = None,
    *,
    deleted: str | Mark | None = None,
    version: str | None = None,
    history: History | None = None,
    visible: Callable[[W], Condition],
) -> VisibleTable[dict[str, Any], W]: ...
def table(
    name: str,
    of: Any = None,
    *,
    deleted: str | Mark | None = None,
    version: str | None = None,
    history: History | None = None,
    visible: Callable[[Any], Condition] | None = None,
) -> Table[Any] | VisibleTable[Any, Any]: ...
```

A table of the database, typed where it opens: its rows' inserts and upserts, and queries.

It costs nothing until its first call; open each once, in the module
that owns it: ``notes = db.table("notes", Note)``. ``deleted`` and
``version`` name the columns that mark a deleted row and count a row's
versions: ``db.table("tasks", Task, deleted="deleted_at", version="version")``.
A delete marks with the store's clock, in milliseconds, or seconds
with ``deleted=sql.Mark("deleted_at", unit="s")``. ``history`` keeps
each row as it was before an edit of the handle changed it, in a table
beside this one: ``history=sql.History("tasks_history", keep=50)``.

``visible`` is a rule of who sees which rows, a condition written for
who asks. The table then reads and writes nothing until it is told who
does, ``pages.for_(viewer)``, or that nobody in particular does,
``pages.unscoped()``: see ``VisibleTable``.

### SqlTx.exec

```python
async def exec(statement: Statement, /, *values: Any) -> Done: ...
```

Runs a write once it is durable; writes from many callers share a commit, each failing alone.

### SqlTx.with_

```python
@overload
def with_[T](handle: Bucket[T]) -> Bucket[T]: ...
@overload
def with_[T](handle: Once[T]) -> TxOnce[T]: ...
@overload
def with_[T](handle: Queue[T]) -> TxQueue[T]: ...
@overload
def with_[T](handle: Channel[T]) -> TxChannel[T]: ...
@overload
def with_(handle: Files) -> Files: ...
@overload
def with_(handle: Slot) -> TxSlot: ...
@overload
def with_(handle: Events) -> TxEvents: ...
@overload
def with_[T](handle: Log[T]) -> TxLog[T]: ...
@overload
def with_[T](handle: Mirror[T]) -> TxMirror[T]: ...
@overload
def with_[T](handle: Table[T]) -> Table[T]: ...
@overload
def with_[T, W](handle: VisibleTable[T, W]) -> VisibleTable[T, W]: ...
def with_(
    handle: Bucket[Any] | Once[Any] | Queue[Any] | Channel[Any] | Files | Slot | Events | Log[Any] | Mirror[Any] | Table[Any] | VisibleTable[Any, Any],
) -> Bucket[Any] | TxOnce[Any] | TxQueue[Any] | TxChannel[Any] | Files | TxSlot | TxEvents | TxLog[Any] | TxMirror[Any] | Table[Any] | VisibleTable[Any, Any]: ...
```

A handle opened from this database, or a channel, inside the transaction.

It takes a bucket, once's answers, a queue, files, a slot, events, a
log, a mirror or a table. A table comes with all it was opened with, its
deleted column and its rule among them, which ``tx.table`` would have
to be told again.

What it writes commits with the rows or not at all, and what it reads
sees what the transaction wrote; a message is handed over at the
commit, and an event reaches its stream then.

### SqlTx.undoable

```python
async def undoable(keep: Duration) -> str: ...
```

Has everything the transaction changes from here on be taken back for as long as ``keep`` says.

The id it gives is what ``db.undo`` takes. Every statement is seen, a
batch's, a trigger's and a cascade's among them, in every table of
rows. Asked twice in a transaction, it gives the same id, kept for the
longer of the two:

    async def finish(tx: tinystore.SqlTx) -> str:
        undo = await tx.undoable("1h")
        await tx.exec("update tasks set status = 'done' where list = ?", 4)
        return undo

### SqlTx.expect_same

```python
async def expect_same(tree: Live[Any], tag: str) -> None: ...
```

Fails ConflictError when a live query's answer is another now than the one ``tag`` is of.

The tag is one a read or a change of it gave, or one a browser sent
back. The query runs again here, where nothing can change it before
the commit, and sees what the transaction wrote so far. Raised out of
the function, it rolls the transaction back:

    async def remove(tx: tinystore.SqlTx) -> None:
        await tx.expect_same(tree, tag)
        await tx.exec("delete from pages where id = ?", id)

## DatabaseReader

```python
class DatabaseReader:
    ...
```

Several databases read by one statement, from ``store.reader``: each by its name as SQL's schema.

It only reads: a write goes through a database of its own.

### DatabaseReader.all

```python
@overload
async def all[T](of: type[T], statement: Statement, /, *values: Any) -> list[T]: ...
@overload
async def all(statement: Statement, /, *values: Any) -> list[dict[str, Any]]: ...
async def all(first: Any, /, *rest: Any) -> list[Any]: ...
```

Every row a statement gives: ``await db.all(Note, "select * from notes where author_id = ?", user_id)``.

### DatabaseReader.one

```python
@overload
async def one[T](of: type[T], statement: Statement, /, *values: Any) -> T | None: ...
@overload
async def one(statement: Statement, /, *values: Any) -> dict[str, Any] | None: ...
async def one(first: Any, /, *rest: Any) -> Any: ...
```

The one row a statement gives, or None; two are InvalidError, and a write that gave them rolls back.

### DatabaseReader.scalar

```python
@overload
async def scalar[T](of: type[T], statement: Statement, /, *values: Any) -> T: ...
@overload
async def scalar(statement: Statement, /, *values: Any) -> Any: ...
async def scalar(first: Any, /, *rest: Any) -> Any: ...
```

The one value of the one row a statement gives, as count(*) does; None as SQL answers it.

### DatabaseReader.describe

```python
async def describe(statement: Statement, /, *values: Any) -> list[Column]: ...
```

The columns a statement answers, in its order, whether or not it answers a row.

The server compiles it and runs nothing: the values of its ``?``s are
not read and may be left out. A statement that writes is InvalidError.

    columns = await db.describe("select id, title from notes where author_id = ?")
    # [Column(name='id', type='TEXT', nullable=False, table='notes', column='id'), …]

### DatabaseReader.columns

```python
async def columns(statement: Statement, /, *values: Any) -> dict[str, list[Any]]: ...
```

What ``all`` gives, by its columns: a list a column, by the column's name.

For rows by the thousand, a chart's points: they come faster, and
nobody turns rows into columns after.

### DatabaseReader.each

```python
@overload
def each[T](of: type[T], statement: Statement, /, *values: Any) -> AsyncIterator[T]: ...
@overload
def each(statement: Statement, /, *values: Any) -> AsyncIterator[dict[str, Any]]: ...
def each(first: Any, /, *rest: Any) -> AsyncIterator[Any]: ...
```

The rows a statement gives, one at a time as their parts arrive.

An export holds a part, not every row, however many there are. The
server reads them a part at a time from one snapshot, which lasts five
seconds at most: a walk that takes longer fails ``limit``, and is read
a page at a time with a table's ``list``, or ordered by its key with a
table's ``each``, which reads on past it.

## BoundStatement

```python
@dataclass(frozen=True, slots=True)
class BoundStatement:
    database: Home
    text: str
    values: tuple[Any, ...] = ()
```

A statement bound to the database that runs it, from ``db.statement``.

What a stream's where keeps a key to, as SQL's ``in (select …)`` does. A stream lives in records.db and belongs to
no database, so the statement says whose it is. Nothing runs until a query reads it.

## Past

```python
@dataclass(frozen=True, slots=True)
class Past[T]:
    row: T
    at: datetime
```

A past version of a row: the row as it was, its version with it, and when an edit replaced it.

## Query

```python
@noted
class Query[T]:
    ...
```

A query on a table: a value, each call returning a new one, so that the first stays as it was.

``all``, ``one``, ``scalar``, ``count``, ``each`` and ``list`` read;
``update`` and ``delete`` write.

### Query.where

```python
def where(
    condition: Condition | str | None = None,
    /,
    *values: Any,
    **equal: Any,
) -> Query[T]: ...
```

Adds a condition with and.

Equal values, as keywords or a dict, None as is null and a list as in
(...); a piece of SQL from ``sql``; or text and the values of its ``?``s.

### Query.select

```python
@overload
def select[R](of: type[R], columns: str | Sql, /) -> Query[R]: ...
@overload
def select(columns: str | Sql, /) -> Query[dict[str, Any]]: ...
def select(first: Any, /, *rest: Any) -> Query[Any]: ...
```

The columns a row holds, as SQL text, and the type of the row they make.

### Query.include

```python
def include(name: str, query: Query[Any]) -> Query[T]: ...
```

Gives each row the rows of another query as a list under name, from the same statement.

The query names the row it belongs to in its where, by this table's
alias, names its columns with select, and has a limit, which counts
for each row. Every value comes back as it is kept.

### Query.join

```python
def join(table: str | Query[Any], on: str | Sql) -> Query[T]: ...
```

Joins a table on a condition as SQL text or a piece of SQL.

By its name, "users as u", it reads every row of it; by its handle,
``pages.for_(viewer)``, the rows the handle shows. A table with a rule
of who sees its rows is joined by its handle, and InvalidError by its
name.

### Query.left_join

```python
def left_join(table: str | Query[Any], on: str | Sql) -> Query[T]: ...
```

Joins a table whose columns may be None where no row of it meets the condition.

### Query.group_by

```python
def group_by(*columns: str) -> Query[T]: ...
```

Groups the rows by columns, quoted as names.

### Query.having

```python
def having(condition: Condition | str, /, *values: Any) -> Query[T]: ...
```

A condition on the groups, as where takes one.

### Query.order_by

```python
def order_by(column: str | Sql, direction: Direction = 'asc') -> Query[T]: ...
```

Orders the rows by a column, quoted as a name, or by a piece of SQL: order_by(sql("lower(title)")).

### Query.limit

```python
def limit(rows: int) -> Query[T]: ...
```

### Query.offset

```python
def offset(rows: int) -> Query[T]: ...
```

### Query.to_sql

```python
def to_sql() -> tuple[str, list[SqlArg]]: ...
```

The text and the values the query sends, to read or to log.

### Query.all

```python
async def all() -> list[T]: ...
```

### Query.one

```python
async def one() -> T | None: ...
```

### Query.scalar

```python
async def scalar(of: Any = None) -> Any: ...
```

### Query.live

```python
def live() -> Live[T]: ...
```

The query as one whose answer can be asked about later, as ``db.live`` makes one.

Its ``changes`` tell its rows apart by the table's primary key, which
the select names:

    async for change in pages.where(space=space).live().changes():
        await send(change)

### Query.count

```python
async def count() -> int: ...
```

Every row the conditions match, without the order and the limit.

### Query.each

```python
async def each() -> AsyncIterator[T]: ...
```

The rows one at a time, as their parts arrive: for more than fits in memory.

The server reads them from one snapshot of five seconds at most.
Ordered by columns by their names, a unique one last, as ``list`` is,
it reads on past that after the last row it sent, and any other walk
fails ``limit`` there. Inside a transaction it reads the rows ``all``
does.

### Query.list

```python
async def list(*, limit: int = 100, after: str | None = None) -> Page[T]: ...
```

A page after the last row of the one before, by the query's order.

An order that ends in a unique column, ``created_at`` then ``id``,
never repeats or hides a row whatever is written between two pages; an
order whose last column rows share still gives every row once, as long
as none of those rows is written between the pages. next reads the
next page, and only of this query; it is None when no row follows.

### Query.explain

```python
async def explain() -> list[str]: ...
```

SQLite's plan for the query, a line a step.

### Query.update

```python
async def update(
    values: Mapping[str, Any] | None = None,
    /,
    *,
    if_version: int | None = None,
    **columns: Any,
) -> Done: ...
```

Sets columns of the rows the conditions match, and says how many changed.

A versioned table's version goes up by one. With ``if_version``, the update
writes every row only if each is at that version, and otherwise
nothing, raising ConflictError: ``await one.update({"title": t}, if_version=seen.version)``.

### Query.delete

```python
async def delete(*, if_version: int | None = None) -> Done: ...
```

Deletes the rows the conditions match, and says how many it deleted.

On a table with a deleted column it marks the live ones instead, with
the store's time in the mark's unit, and raises a versioned table's
version; ``if_version`` is update's.

### Query.with_deleted

```python
def with_deleted() -> Query[T]: ...
```

The query of every row, those the deleted column marks among them.

### Query.deleted_only

```python
def deleted_only() -> Query[T]: ...
```

The query of the rows the deleted column marks, and of no other.

### Query.restore

```python
async def restore() -> Done: ...
```

Clears the mark of the marked rows the conditions match, whichever rows the handle shows.

It says how many came back; a versioned table's version goes up by one.

### Query.purge

```python
async def purge() -> Done: ...
```

Deletes for good the rows the conditions match of those the handle shows.

Those are the marked ones of ``deleted_only()``, or every one of
``with_deleted()``. A handle that shows the live rows alone refuses it,
so that nothing live is purged by a handle that forgot to ask.

## Table

```python
@noted
class Table[T](Query[T]):
    ...
```

A table: its queries, and its rows' inserts and upserts.

``notes = db.table("notes", Note)``, a dataclass, a TypedDict or a
pydantic model, whose fields are the table's columns.

``deleted`` names a nullable integer column that marks a row deleted with
the store's time, in unix milliseconds or, with ``sql.Mark("deleted_at",
unit="s")``, seconds: every query and write of the handle passes the
marked rows by, unless ``with_deleted()`` or ``deleted_only()`` asks for
them, and ``delete`` marks rather than deletes. ``version`` names an
integer column, not null, default 0, that every update of the handle
raises by one, and that ``if_version`` checks. ``history``, a
``sql.History``, names a table beside this one that keeps each row as it
was before an edit of the handle changed it, which ``history()`` reads: an
update, a delete that marks, a restore and an upsert's update keep the
rows they change in the same write, both or neither, and a row deleted for
good takes its history with it. It needs ``version``. Once the table is
opened so, SQL by hand, a batch, a mirror and a trigger of this store keep
the rows they change too: a write that leaves the version as it was has it
raised, and one that does not set ``by`` leaves it None where it may be.

### Table.where

```python
def where(
    condition: Condition | str | None = None,
    /,
    *values: Any,
    **equal: Any,
) -> Query[T]: ...
```

Adds a condition with and.

Equal values, as keywords or a dict, None as is null and a list as in
(...); a piece of SQL from ``sql``; or text and the values of its ``?``s.

### Table.select

```python
@overload
def select[R](of: type[R], columns: str | Sql, /) -> Query[R]: ...
@overload
def select(columns: str | Sql, /) -> Query[dict[str, Any]]: ...
def select(first: Any, /, *rest: Any) -> Query[Any]: ...
```

The columns a row holds, as SQL text, and the type of the row they make.

### Table.include

```python
def include(name: str, query: Query[Any]) -> Query[T]: ...
```

Gives each row the rows of another query as a list under name, from the same statement.

The query names the row it belongs to in its where, by this table's
alias, names its columns with select, and has a limit, which counts
for each row. Every value comes back as it is kept.

### Table.join

```python
def join(table: str | Query[Any], on: str | Sql) -> Query[T]: ...
```

Joins a table on a condition as SQL text or a piece of SQL.

By its name, "users as u", it reads every row of it; by its handle,
``pages.for_(viewer)``, the rows the handle shows. A table with a rule
of who sees its rows is joined by its handle, and InvalidError by its
name.

### Table.left_join

```python
def left_join(table: str | Query[Any], on: str | Sql) -> Query[T]: ...
```

Joins a table whose columns may be None where no row of it meets the condition.

### Table.group_by

```python
def group_by(*columns: str) -> Query[T]: ...
```

Groups the rows by columns, quoted as names.

### Table.having

```python
def having(condition: Condition | str, /, *values: Any) -> Query[T]: ...
```

A condition on the groups, as where takes one.

### Table.order_by

```python
def order_by(column: str | Sql, direction: Direction = 'asc') -> Query[T]: ...
```

Orders the rows by a column, quoted as a name, or by a piece of SQL: order_by(sql("lower(title)")).

### Table.limit

```python
def limit(rows: int) -> Query[T]: ...
```

### Table.offset

```python
def offset(rows: int) -> Query[T]: ...
```

### Table.to_sql

```python
def to_sql() -> tuple[str, list[SqlArg]]: ...
```

The text and the values the query sends, to read or to log.

### Table.all

```python
async def all() -> list[T]: ...
```

### Table.one

```python
async def one() -> T | None: ...
```

### Table.scalar

```python
async def scalar(of: Any = None) -> Any: ...
```

### Table.live

```python
def live() -> Live[T]: ...
```

The query as one whose answer can be asked about later, as ``db.live`` makes one.

Its ``changes`` tell its rows apart by the table's primary key, which
the select names:

    async for change in pages.where(space=space).live().changes():
        await send(change)

### Table.count

```python
async def count() -> int: ...
```

Every row the conditions match, without the order and the limit.

### Table.each

```python
async def each() -> AsyncIterator[T]: ...
```

The rows one at a time, as their parts arrive: for more than fits in memory.

The server reads them from one snapshot of five seconds at most.
Ordered by columns by their names, a unique one last, as ``list`` is,
it reads on past that after the last row it sent, and any other walk
fails ``limit`` there. Inside a transaction it reads the rows ``all``
does.

### Table.list

```python
async def list(*, limit: int = 100, after: str | None = None) -> Page[T]: ...
```

A page after the last row of the one before, by the query's order.

An order that ends in a unique column, ``created_at`` then ``id``,
never repeats or hides a row whatever is written between two pages; an
order whose last column rows share still gives every row once, as long
as none of those rows is written between the pages. next reads the
next page, and only of this query; it is None when no row follows.

### Table.explain

```python
async def explain() -> list[str]: ...
```

SQLite's plan for the query, a line a step.

### Table.update

```python
async def update(
    values: Mapping[str, Any] | None = None,
    /,
    *,
    if_version: int | None = None,
    **columns: Any,
) -> Done: ...
```

Sets columns of the rows the conditions match, and says how many changed.

A versioned table's version goes up by one. With ``if_version``, the update
writes every row only if each is at that version, and otherwise
nothing, raising ConflictError: ``await one.update({"title": t}, if_version=seen.version)``.

### Table.delete

```python
async def delete(*, if_version: int | None = None) -> Done: ...
```

Deletes the rows the conditions match, and says how many it deleted.

On a table with a deleted column it marks the live ones instead, with
the store's time in the mark's unit, and raises a versioned table's
version; ``if_version`` is update's.

### Table.with_deleted

```python
def with_deleted() -> Query[T]: ...
```

The query of every row, those the deleted column marks among them.

### Table.deleted_only

```python
def deleted_only() -> Query[T]: ...
```

The query of the rows the deleted column marks, and of no other.

### Table.restore

```python
async def restore() -> Done: ...
```

Clears the mark of the marked rows the conditions match, whichever rows the handle shows.

It says how many came back; a versioned table's version goes up by one.

### Table.purge

```python
async def purge() -> Done: ...
```

Deletes for good the rows the conditions match of those the handle shows.

Those are the marked ones of ``deleted_only()``, or every one of
``with_deleted()``. A handle that shows the live rows alone refuses it,
so that nothing live is purged by a handle that forgot to ask.

### Table.insert

```python
@overload
async def insert(row: T | Mapping[str, Any], /) -> T: ...
@overload
async def insert(rows: Sequence[T | Mapping[str, Any]], /) -> list[T]: ...
async def insert(given: Any, /) -> Any: ...
```

Inserts a row and gives it back as the file keeps it; a list of rows is one write, all or none.

On a versioned table the row starts at version 0, whatever it gives for the column.

### Table.upsert

```python
@overload
async def upsert(
    row: T | Mapping[str, Any],
    /,
    *,
    conflict: str | Sequence[str],
    update: Sequence[str],
    where: Condition | None = None,
) -> T | None: ...
@overload
async def upsert(
    rows: Sequence[T | Mapping[str, Any]],
    /,
    *,
    conflict: str | Sequence[str],
    update: Sequence[str],
    where: Condition | None = None,
) -> list[T]: ...
async def upsert(
    given: Any,
    /,
    *,
    conflict: str | Sequence[str],
    update: Sequence[str],
    where: Condition | None = None,
) -> Any: ...
```

Inserts a row, or, when its key is taken, sets the columns update names on the row that holds it.

It does so when that row meets where, and gives back the row as the
file keeps it, or None when where kept it. A list of rows is one
statement, all of them or none, and gives back the rows it wrote,
without those whose key where kept. On a table with a deleted column
the update clears a row's mark, since the row came back, and on a
versioned one it raises the version.

### Table.history

```python
async def history(*key: Any) -> list[Past[T]]: ...
```

The past versions of the row under key, the newest first, from the table the history option names.

Each is the row as it was, as ``all`` reads one, and when an edit
replaced it. The key is the primary key's value, or the values of a
key of several columns in its order, ``history(7, "a")``. The row as it
is now is not among them, nor need it be there: a marked row's history
reads on.

## VisibleTable

```python
class VisibleTable[T, W]:
    ...
```

A table some of whose rows only some may see, from ``db.table`` with ``visible``.

It reads and writes nothing until it is told who asks: its queries are
``for_(viewer)``'s, or ``unscoped()``'s:

    def open_to(who: Viewer) -> tinystore.Condition:
        return sql("1") if who.editor else sql("opens_at is null or opens_at <= ?", now())


    pages = db.table("pages", Page, deleted="deleted_at", visible=open_to)
    await pages.for_(viewer).where(book=book).all()

The rule is a condition written for who asks, a piece of SQL or equal
values. Every query and write of ``for_(viewer)`` keeps to it, and so does
a join, an include and the history of that handle. It names the table's
columns plainly, or by the table's own name, ``pages.book``, where a
subquery of its own needs it. One that gives nothing is InvalidError, and
never every row: a rule that shows every row is ``sql("1")``. SQL by hand
is not rewritten.

### VisibleTable.for_

```python
def for_(who: W) -> Table[T]: ...
```

The table as who sees it.

A row they may not see is not there: no query finds or counts it, and
an update, a delete, a restore, a purge and an upsert's update leave it
as it is. An insert is not asked about: it changes no row that is
there, and gives back the row it wrote, one who may not see among them.
The rule is asked here, once, a time in it too: make a handle for each
request.

### VisibleTable.unscoped

```python
def unscoped() -> Table[T]: ...
```

The table with every row, whoever may see it: a job's, an export's, an administrator's.

## LiveChange

```python
@dataclass(frozen=True, slots=True)
class LiveChange[T]:
    added: list[T]  # the rows whose keys the answer did not have; every row after a reset
    changed: list[T]  # the rows of the same key that are not as they were, each as it is now
    gone: list[Any]  # the keys of the rows the answer no longer has: a value each, or a tuple for a key of several columns
    reset: bool  # forget what you held, ``added`` is the whole answer: the first change, unless ``since`` is the answer's tag still, and one that keys cannot tell, rows that only changed places or other columns
    tag: str  # the answer's tag with this change in it: give it as ``since`` to go on from here
```

What changed of a live query's answer since the change before it.

## Seen

```python
@dataclass(frozen=True, slots=True)
class Seen[T]:
    rows: list[T]
    tag: str  # a digest of the answer's rows, columns and order, as text: the same for the same answer everywhere
```

An answer of a live query: its rows, and the tag that says later whether this is the answer still.

## Live

```python
class Live[T]:
    ...
```

A query whose answer can be asked about later, from ``db.live`` or a table's query.

tree = db.live(Page, "select id, title from pages where space = ? order by id", space)
seen = await tree.read()
async for change in tree.changes(key="id", since=seen.tag):
    await send(change)

### Live.read

```python
async def read() -> Seen[T]: ...
```

The answer as it stands: its rows, and the tag that says later whether it is the answer still.

### Live.is_current

```python
async def is_current(tag: str) -> bool: ...
```

Whether the answer is still the one ``tag`` is of: the query runs again, and sends no row.

### Live.changes

```python
async def changes(
    *,
    key: str | Sequence[str] | None = None,
    since: str | None = None,
) -> AsyncIterator[LiveChange[T]]: ...
```

What changes of the answer, whichever statement, batch, job or process wrote.

First comes the whole answer with ``reset``, unless ``since`` is its
tag, then a change for each commit that moved it, those of a burst as
one. The next is computed only once its turn of the loop comes, so a
slow reader gets fewer and larger ones. The loop waits for as long as
it takes, goes on over a lost connection from the last tag, and ends
when it is left or the store closes. A server that cannot be reached
again ends it with ClosedError: call it once more with the last tag.
``key`` names the column, or the
columns, whose values name one row; a table's query knows its primary
key:

    async for change in tree.changes(key="id", since=tag):
        await send(change)

## LogEntry

```python
@dataclass(frozen=True, slots=True)
class LogEntry[T]:
    seq: int  # its number among the entries of its key: 1, 2, 3 …, with never a hole
    value: T
    at: datetime  # when it was appended, by the store's clock
    reset: Literal[False] = field(default=False, init=False, repr=False)
```

An entry of a log.

## LogReset

```python
@dataclass(frozen=True, slots=True)
class LogReset[T]:
    seq: int  # the entries after this number follow
    state: T | None = None  # what ``compact`` made of the entries up to ``seq``; None where ``keep`` dropped or ``delete`` deleted them
    reset: Literal[True] = field(default=True, init=False, repr=False)
```

Forget what you held of the key: this stands for its entries up to ``seq``, which are not all there any more.

## LogPage

```python
@dataclass(frozen=True, slots=True)
class LogPage[T]:
    items: list[LogEntry[T]]
    next: int | None  # the next page's ``after``; None once this holds the newest entry
    newest: int  # the number of the key's newest entry as the page was read; 0 before the first
    reset: LogReset[T] | None  # what stands for the entries asked about that are not there any more
```

A page of a key's entries, in their order.

## TableChange

```python
@dataclass(frozen=True, slots=True)
class TableChange:
    seq: int  # its number: 1, 2, 3 … of this table, in the order of the commits
    op: Literal['insert', 'update', 'delete']
    key: Any  # the row's primary key: a value, or a tuple of them for a key of several columns
    reset: Literal[False] = field(default=False, init=False, repr=False)
```

A change of one row of a table.

## TableReset

```python
@dataclass(frozen=True, slots=True)
class TableReset:
    seq: int
    reset: Literal[True] = field(default=True, init=False, repr=False)
```

The changes asked about are not all there any more: read the table again, and go on with those after ``seq``.

## TableChangePage

```python
@dataclass(frozen=True, slots=True)
class TableChangePage:
    items: list[TableChange]
    next: int | None  # the next page's ``after``; None once this holds the newest change
    newest: int  # the number of the newest change as the page was read
    reset: TableReset | None
```

A page of a table's changes, in their order.

## TxLog

```python
@noted
class TxLog[T]:
    ...
```

A log's calls that a transaction of its database takes too, from ``tx.with_(edits)``.

### TxLog.append

```python
async def append(key: Key, value: T, *, if_seq: int | None = None) -> int: ...
```

Appends value under key and gives its number, the next after the key's newest.

Appends made at once share a commit, and one inside a transaction goes
in the transaction's: a number a rollback gives back is the next
append's. With ``if_seq`` it appends only while that is the newest
entry's number, 0 for none yet, and is ConflictError when somebody was
first.

### TxLog.delete

```python
async def delete(key: Key) -> bool: ...
```

Deletes every entry of a key and its state in one commit, and says whether it had any.

For a page that is deleted, or a person who asks. A reader of the key,
one that holds its newest entry too, is given a LogReset with no
state. The delete takes that number, and what is appended next goes on
after it. The key's name and that number stay, so that no number is
given twice:

    async def remove(tx):
        await tx.exec("delete from pages where id = ?", page_id)
        await tx.with_(edits).delete(page_id)

    await db.tx(remove)

## Log

```python
class Log[T](TxLog[T]):
    name: str
```

An append-only log of values by key, from ``db.log``.

An entry is never changed; each key numbers its own from 1, and a reader
follows one from any number on:

    edits = db.log("edits", Edit)
    seq = await edits.append(page_id, edit)
    async for e in edits.tail(page_id, after=seq):
        show(e)

### Log.append

```python
async def append(key: Key, value: T, *, if_seq: int | None = None) -> int: ...
```

Appends value under key and gives its number, the next after the key's newest.

Appends made at once share a commit, and one inside a transaction goes
in the transaction's: a number a rollback gives back is the next
append's. With ``if_seq`` it appends only while that is the newest
entry's number, 0 for none yet, and is ConflictError when somebody was
first.

### Log.delete

```python
async def delete(key: Key) -> bool: ...
```

Deletes every entry of a key and its state in one commit, and says whether it had any.

For a page that is deleted, or a person who asks. A reader of the key,
one that holds its newest entry too, is given a LogReset with no
state. The delete takes that number, and what is appended next goes on
after it. The key's name and that number stay, so that no number is
given twice:

    async def remove(tx):
        await tx.exec("delete from pages where id = ?", page_id)
        await tx.with_(edits).delete(page_id)

    await db.tx(remove)

### Log.list

```python
async def list(
    key: Key,
    *,
    after: int | None = None,
    limit: int = 100,
) -> LogPage[T]: ...
```

A page of a key's entries after a number, without waiting for more.

Go on with ``after=page.next``, and with ``tail`` from the last
entry's ``seq``. A page with a ``reset`` begins with what stands for
the entries that are not there any more. Never more than 1000 entries
or, past the first, a megabyte.

### Log.tail

```python
async def tail(
    key: Key,
    *,
    after: int | None = None,
) -> AsyncIterator[LogEntry[T] | LogReset[T]]: ...
```

A key's entries after a number, and then each as its commit makes it: no gap between the two, none twice.

The loop never ends by itself: it waits for the next entry until it is
left or the store closes. First comes a LogReset where the entries
after ``after`` were compacted or dropped. A reader slower than the
writers holds its place, not the entries, and a lost connection goes
on from that place; a server that cannot be reached again ends the
loop with ClosedError:

    async for e in edits.tail(page_id, after=last_event_id):
        if isinstance(e, tinystore.LogReset):
            begin(e.state)
        else:
            show(e.value)

### Log.compact

```python
async def compact(
    key: Key,
    work: Callable[[T | None, list[LogEntry[T]]], Awaitable[T] | T],
) -> LogReset[T]: ...
```

Puts what work makes of a key's entries in their place.

``work`` is given the state it made the last time, None at first, and
the entries after it, and returns the state with them in it; a long
log comes in several runs, each given the state the one before made:

    await edits.compact(page_id, lambda state, entries: merge(state, entries))

The state is written and the entries let go in one commit, or neither.
What is appended while ``work`` runs stays, and ConflictError says
that somebody else compacted the key meanwhile and nothing was
written. It gives the state as it stands; a key without entries runs
nothing.

## TableChanges

```python
class TableChanges:
    table: str
```

Every row of a table written since its changes were first read, from ``db.changes``.

What happened to it and its key, by any statement, trigger or process:

    orders = db.changes("orders", keep="7d")
    async for change in orders.tail(after=cursor):
        if isinstance(change, tinystore.TableReset):
            await read_all()
        else:
            await index(change.op, change.key)

### TableChanges.list

```python
async def list(*, after: int | None = None, limit: int = 100) -> TableChangePage: ...
```

A page of the changes after a number, without waiting for more: go on with ``after=page.next``.

### TableChanges.tail

```python
async def tail(
    *,
    after: int | None = None,
) -> AsyncIterator[TableChange | TableReset]: ...
```

The changes after a number, and then each as its commit makes it.

The loop never ends by itself: it waits for the next until it is left
or the store closes. First comes a TableReset where the changes after
``after`` are not all there any more: read the table again.

## Skipped

```python
@dataclass(frozen=True, slots=True)
class Skipped:
    table: str
    key: Any  # its primary key's value, a tuple for a key of several columns, or its rowid in a table without one
    columns: list[str]  # the columns somebody changed since; none when the row as a whole cannot go back: another holds its key or a unique value of it, other rows refer to it, or the row it refers to is gone
```

A row that an undo left, or left in part, as others made it since.

## Undone

```python
@dataclass(frozen=True, slots=True)
class Undone:
    undone: int  # the rows that went back, in whole or in some of their columns
    skipped: list[Skipped] = field(default_factory=list[Skipped])  # what stayed, since somebody changed it after the transaction did
    redo: str | None = None  # takes this undo back in its turn, given to ``db.undo``; None when it changed nothing, as the second undo of one id does
```

What an undo took back.

## RowChange

```python
@dataclass(frozen=True, slots=True)
class RowChange:
    table: str
    key: Any  # its primary key's value, a tuple for a key of several columns, or its rowid in a table without one
    op: Literal['insert', 'update', 'delete']
    before: Mapping[str, SqlValue] | None  # the columns an update changes as they are, or the whole row a delete takes; None for an insert
    after: Mapping[str, SqlValue] | None  # the same columns as they would be, or the whole row an insert adds; None for a delete
```

What a transaction would do to one row.

## Preview

```python
@dataclass(frozen=True, slots=True)
class Preview[R]:
    value: R
    changes: list[RowChange]  # one a row, in the order the transaction first touched each
```

What a transaction returned, and every row it would have changed.

## Changed

```python
@dataclass(frozen=True, slots=True)
class Changed[T]:
    before: T
    after: T
```

A row that changed: as the table held it, and as the source gave it.

## Added

```python
@dataclass(frozen=True, slots=True)
class Added[T]:
    after: T
    before: T | None = None  # None for a new row
```

A row that was added: as the source gave it, and as it was before when it came back after it was marked gone.

## Diff

```python
@dataclass(frozen=True, slots=True)
class Diff[T]:
    added: list[Added[T]]
    changed: list[Changed[T]]
    gone: list[T]
    same: int
    suspect: bool
    tag: str  # a digest of what was added, changed and gone, as text, for ``if_same``
```

What a mirror's call changed, or what ``diff`` says it would; a suspect answer wrote nothing.

## TxMirror

```python
@noted
class TxMirror[T]:
    ...
```

A mirror's calls that a transaction of its database takes too, from ``tx.with_(mirror)``.

There what they write commits with the transaction or not at all, and they
see what it wrote.

### TxMirror.replace

```python
async def replace(
    scope: Mapping[str, Any],
    rows: Sequence[T | Mapping[str, Any]],
    *,
    min_kept: float | None = None,
    if_same: Diff[Any] | str | None = None,
) -> Diff[T]: ...
```

Makes the scope, the rows whose columns hold its values, what ``rows`` lists.

``{}`` is the whole table. It adds what the table lacks, writes what
changed, and deletes, or marks gone, what the list leaves out; a row
outside the scope is InvalidError. With ``min_kept``, a list that would
leave fewer than that fraction of the scope's live rows live writes
nothing and answers ``suspect``. With ``if_same``, what ``diff``
answered or its ``tag``, it writes that difference and no other:
ConflictError, and nothing written, when it is another by now. Values
compare as the table keeps them: ``4`` given to a text column is
``"4"``, and a key's text compares by its unique index's collation; a
key holding None is InvalidError. A list, or an answer, past one
message goes in the parts of a run, as ``begin`` makes one, and writes
in one commit all the same. Inside a transaction a list of any size is
one call, within the transaction's five seconds.

### TxMirror.diff

```python
async def diff(
    scope: Mapping[str, Any],
    rows: Sequence[T | Mapping[str, Any]],
    *,
    min_kept: float | None = None,
) -> Diff[T]: ...
```

What ``replace`` would change by now, and nothing is written: the same answer, its ``tag`` among it.

Show it to a person, and give it, or its tag, back to ``replace`` as
``if_same``. The list is one message of 64 MiB at most: past it,
LimitError, ask about a narrower scope.

    plan = await prices.diff({"shop": 1}, listed)
    await prices.replace({"shop": 1}, listed, if_same=plan)  # ConflictError if it is another by now

### TxMirror.upsert

```python
async def upsert(
    rows: Sequence[T | Mapping[str, Any]],
    *,
    gone: Sequence[Any] | None = None,
) -> Diff[T]: ...
```

Writes what ``rows`` adds and changes, a delta of the source's, and marks gone the keys ``gone`` names.

All of it is one write, and no other row is marked gone. A key is a
mapping or a row that carries the key's columns, a tuple in the key's
order, or the value of a key of one column. One the table does not
hold live is ignored, and one among ``rows`` is InvalidError.

    await prices.upsert(page.changed, gone=[{"shop": 1, "sku": "c"}])

## Mirror

```python
class Mirror[T](TxMirror[T]):
    table: str
```

A table that mirrors another system, from ``db.mirror``.

Its ``replace`` takes the source's list of a scope, its ``upsert`` a change
of some rows, and each answers what was added, changed and gone. A row the
list gives as it is held is not written at all. ``tx.with_(mirror)`` has
the same calls inside a transaction of its database.

    works = db.mirror("works", Work, key=["course_id", "id"], gone=sql.Mark("gone_at", unit="s"))
    diff = await works.replace({"course_id": 1}, fetched)

### Mirror.replace

```python
async def replace(
    scope: Mapping[str, Any],
    rows: Sequence[T | Mapping[str, Any]],
    *,
    min_kept: float | None = None,
    if_same: Diff[Any] | str | None = None,
) -> Diff[T]: ...
```

Makes the scope, the rows whose columns hold its values, what ``rows`` lists.

``{}`` is the whole table. It adds what the table lacks, writes what
changed, and deletes, or marks gone, what the list leaves out; a row
outside the scope is InvalidError. With ``min_kept``, a list that would
leave fewer than that fraction of the scope's live rows live writes
nothing and answers ``suspect``. With ``if_same``, what ``diff``
answered or its ``tag``, it writes that difference and no other:
ConflictError, and nothing written, when it is another by now. Values
compare as the table keeps them: ``4`` given to a text column is
``"4"``, and a key's text compares by its unique index's collation; a
key holding None is InvalidError. A list, or an answer, past one
message goes in the parts of a run, as ``begin`` makes one, and writes
in one commit all the same. Inside a transaction a list of any size is
one call, within the transaction's five seconds.

### Mirror.diff

```python
async def diff(
    scope: Mapping[str, Any],
    rows: Sequence[T | Mapping[str, Any]],
    *,
    min_kept: float | None = None,
) -> Diff[T]: ...
```

What ``replace`` would change by now, and nothing is written: the same answer, its ``tag`` among it.

Show it to a person, and give it, or its tag, back to ``replace`` as
``if_same``. The list is one message of 64 MiB at most: past it,
LimitError, ask about a narrower scope.

    plan = await prices.diff({"shop": 1}, listed)
    await prices.replace({"shop": 1}, listed, if_same=plan)  # ConflictError if it is another by now

### Mirror.upsert

```python
async def upsert(
    rows: Sequence[T | Mapping[str, Any]],
    *,
    gone: Sequence[Any] | None = None,
) -> Diff[T]: ...
```

Writes what ``rows`` adds and changes, a delta of the source's, and marks gone the keys ``gone`` names.

All of it is one write, and no other row is marked gone. A key is a
mapping or a row that carries the key's columns, a tuple in the key's
order, or the value of a key of one column. One the table does not
hold live is ignored, and one among ``rows`` is InvalidError.

    await prices.upsert(page.changed, gone=[{"shop": 1, "sku": "c"}])

### Mirror.begin

```python
def begin(
    scope: Mapping[str, Any],
    *,
    min_kept: float | None = None,
    if_same: Diff[Any] | str | None = None,
) -> MirrorRun[T]: ...
```

Begins a ``replace`` of the scope whose list comes in parts.

Each ``add`` gives a part, and ``commit`` makes the scope what every
part listed, in one write, so that only what no part named is gone. A
run never committed writes nothing: closed, dropped, idle for five
minutes, its connection lost or the store closed. Nothing is sent
until the first ``add`` or ``commit``.

    async with works.begin({"course_id": 1}) as run:
        async for page in pages: await run.add(page)
        diff = await run.commit()

## MirrorRun

```python
class MirrorRun[T]:
    ...
```

A mirror's ``replace`` whose list comes in parts, from ``mirror.begin``.

Its parts wait on the server, outside the table, until ``commit``; one
never committed writes nothing, and ``close``, or the end of an ``async
with``, lets go of it at once. Every call of a run goes on the connection
it began on, since the server keeps the parts there.

### MirrorRun.add

```python
async def add(rows: Sequence[T | Mapping[str, Any]]) -> None: ...
```

Gives a part of the list: rows of the first part's shape, inside the scope, each key once in the whole run.

A part past one message goes as several. A part that fails ends the run.

### MirrorRun.commit

```python
async def commit() -> Diff[T]: ...
```

Makes the scope what every part listed, in one write, and answers what changed.

### MirrorRun.close

```python
async def close() -> None: ...
```

Lets go of a run not committed, which writes nothing; nothing after a commit, or before a begin.

<!-- Generated by `bun run reference` in web/ from sdk/python/src/tinystore/sql.py, sdk/python/src/tinystore/_handles.py, sdk/python/src/tinystore/query.py, sdk/python/src/tinystore/_live.py, sdk/python/src/tinystore/logs.py, sdk/python/src/tinystore/undo.py, sdk/python/src/tinystore/mirror.py. Edit the doc comments there, not this file. -->
