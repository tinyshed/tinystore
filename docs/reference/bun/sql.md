# SQL API for Bun and Node

Every public class, function and type of the SQL engine in `@tinyshed/tinystore`, generated from its source. The [SQL guide](../../guides/sql/README.md) explains how to use them, and the [Python](../python/sql.md), [Go](../go/sql.md) and [Rust](../rust/sql.md) pages list the same API.

## Columns

```ts
type Columns<T> = {
    [K in keyof T]: T[K][]
}
```

A row type's columns: an array of each of its fields.

## Row

```ts
type Row = Record<string, SqlValue>
```

A row as SQLite gave it, by its columns' names.

## Migrations

```ts
type Migrations = string | Record<`${number}_${string}`, string> | readonly {
    name: string
    sql: string
}[]
```

A database's migrations: a directory of .sql files, or the files themselves
by name, for a program bundled into one file. Each is named by its number
and what it does; one given in code may leave .sql out:

    { '0001_notes.sql': 'create table notes (…)', '0002_tags.sql': 'create table tags (…)' }

A relative directory is the working directory's.

## DatabaseOptions

```ts
interface DatabaseOptions {
    /**
     * Applied when the file has not, and checked at every open; without them
     * the file opens as it is. A directory, or each by its name, its number and
     * what it does: `{ '0001_notes.sql': 'create table notes (…)' }`
     */
    migrations?: Migrations
    /**
     * How far this database's commits go before they return, where the
     * store's own is not this file's: `'os'` for what may be lost to a power
     * loss, beside a store of what may not. Its buckets and queues commit
     * with it. A database open already keeps what it was opened with.
     */
    durability?: Durability
    /**
     * Whether backups take the database; `false` keeps its file and the
     * bytes of its files in `local/` rather than `sql/`, where no backup
     * looks, open or not, and no node copies it: each node that opens it
     * writes its own. A name lives in one folder: one whose file lies in the
     * other is InvalidError, naming both.
     */
    backup?: boolean
    /**
     * Keeps a copy of the database as it was before an open applies
     * migrations that shipped, and of those copies the newest so many:
     * `sql/<name>.before-0007`. `tinystore migrate <store> <database>
     * --take-back` takes the database back to the newest, and loses what was
     * written since. Each is a full copy, made while nothing else writes the
     * database; one the disk has no room for is LimitError, with nothing
     * applied.
     */
    migrationCopies?: number
}
```

## ForkOptions

```ts
interface ForkOptions {
    /**
     * How long the fork is kept: once it is over the store removes it within
     * a minute, in use or not. Without it the fork stays until `drop`.
     */
    ttl?: Duration
    /** whether backups take the fork; they do not unless `true` */
    backup?: boolean
    /**
     * Whether the fork's queues run their jobs. Unless `true` a worker on one
     * takes nothing: the jobs were copied, and run in the database they were
     * added to as well.
     */
    runJobs?: boolean
}
```

## Column

```ts
interface Column {
    /** its name as the statement's rows name it */
    name: string
    /** the type its table declares for it where it is a table's own column, as SQLite keeps it, `INTEGER` or `varchar(80)`; none for an expression */
    type?: string
    /**
     * whether a row may hold null there: `false` where none can, `true` where
     * the table's column takes it or the statement may make it, as a left
     * join that finds no row does, and absent where the statement does not
     * tell, as of a `?`
     */
    nullable?: boolean
    /** the table whose own column it is, through any view or subquery; none for an expression */
    table?: string
    /** the column of that table, whatever the statement calls it */
    column?: string
}
```

A column a statement answers.

## Done

```ts
interface Done {
    changes: number
    lastInsertRowid: number | bigint
}
```

What a write changed: the rows, and SQLite's rowid of the row it inserted, 0 when none.

## Statement

```ts
type Statement = [text: string | TemplateStringsArray | Sql, ...values: unknown[]]
```

A statement in any of the ways a call takes it: a template whose values are
its values, the text and the values of its ?s, the text and one object of
named values, or a piece of SQL from `sql`.

    db.all`select * from notes where id = ${id}`
    db.all('select * from notes where id = ?', id)
    db.all('select * from notes where id = :id', { id })

## Sql

```ts
class Sql {
    readonly text: string
    readonly values: readonly SqlArg[]
    readonly bare: boolean
    readonly now: Unit | undefined
    readonly history: Keeping | undefined
}
```

A piece of SQL and the values of its ?s, which are always values and never
SQL. `sql` makes one; a call, a batch and a table's query take it.

## BoundStatement

```ts
class BoundStatement {
    readonly text: string
    readonly values: readonly SqlArg[]
}
```

A statement bound to the database that runs it, from `db.statement`: what
a stream's `where` keeps a key to, as SQL's `in (select …)` does. A stream
lives in records.db and belongs to no database, so the statement says
whose it is. Nothing runs until a query reads it.

## SqlTag

```ts
interface SqlTag {
    (strings: TemplateStringsArray, ...values: unknown[]): Sql
    (text: string, ...values: unknown[]): Sql
    /** conditions joined with or, in parentheses; an empty or finds nothing */
    or(...conditions: Condition[]): Sql
    /** conditions joined with and, in parentheses; an empty and finds everything */
    and(...conditions: Condition[]): Sql
    /** a list for in (…), as one value SQLite reads with json_each: any length, the same statement */
    list(values: readonly unknown[]): Sql
    /** a value kept as its JSON */
    json(value: unknown): Sql
    /** a name, quoted, never SQL: a column a request chooses */
    ident(name: string): Sql
    /** a JSON list in column `name` holding `value` */
    has(name: string, value: unknown): Sql
}
```

A piece of SQL: `` sql`total >= ${min}` ``, or `sql('total >= ?', min)`.
Its helpers build the pieces a query's conditions are made of.

## sql

```ts
const sql: SqlTag
```

## Database

```ts
class Database<Tables = AnyTables> {
    readonly name: string
    readonly label: string
}
```

An application's database: `await store.database('app', { migrations })`.
The verb says what comes back: all the rows, one or none, one value, or
what a write changed. A write with `returning` goes through a read's verb
and runs on the writer, its rows given once it is durable.

### Database.all

```ts
all<T = Row>(...statement: Statement): Promise<T[]>
```

Every row a statement gives: `db.all<Note>\`select * from notes where author_id = ${id}\``

### Database.one

```ts
one<T = Row>(...statement: Statement): Promise<T | undefined>
```

The one row a statement gives, or undefined; two are InvalidError, and a write that gave them rolls back.

### Database.scalar

```ts
scalar<T = SqlValue>(...statement: Statement): Promise<T>
```

The one value of the one row a statement gives, as count(*) does; null as SQL answers it.

### Database.describe

```ts
describe(...statement: Statement): Promise<Column[]>
```

The columns a statement answers, in its order, whether or not it
answers a row: the server compiles it and runs nothing. Values of its
?s are not read and may be left out; a statement that writes is
InvalidError.

    const columns = await db.describe`select title, max(at) as last from notes group by title`
    // [{ name: 'title', type: 'TEXT', nullable: false, table: 'notes', column: 'title' }, { name: 'last', nullable: true }]

### Database.columns

```ts
columns<T = Row>(...statement: Statement): Promise<Columns<T>>
```

What `all` gives, by its columns: an array a column where `all` gives
an object a row, for rows by the thousand, a chart's points. It comes
faster, and a chart takes it as it is.

    const { ts, cpu } = await db.columns<Sample>`select ts, cpu from samples where host = ${host} order by ts`

### Database.each

```ts
each<T = Row>(...statement: Statement): AsyncGenerator<T>
```

The rows a statement gives, one at a time as their parts arrive: an
export that holds a part, not every row, however many there are. The
server reads them a part at a time from one snapshot, which lasts five
seconds at most: a walk that takes longer fails `limit`, and is read a
page at a time with a table's `list`, or ordered by its key with a
table's `each`, which reads on past it.

### Database.statement

```ts
statement(...given: Statement): BoundStatement
```

A statement bound to this database, for a stream's `where`, which keeps
a key to the values its one column gives: nothing runs until a query
reads it, once as the query starts, on a reader of this file.

    const teachers = db.statement`select id from teachers`
    await events.count({ since: '1d', where: { userId: teachers } })

### Database.bucket

```ts
bucket<T = unknown>(name: string, options?: BucketOptions): Bucket<T>
```

A bucket of values by key kept in this database's file, beside its
tables, as `store.bucket` keeps one in kv.db: the same calls, and its
writes commit with the rows in `db.tx`, through `tx.with(bucket)`.

    const sessions = db.bucket<Session>('sessions', { idle: '30d' })

### Database.once

```ts
once<T = unknown>(name: string, options?: OnceOptions): Once<T>
```

Functions run once a key, their answers kept in this database's file, as
`store.once` keeps them in kv.db: inside `db.tx` an answer commits with
the rows its function writes, or neither does, so that a request sent
twice makes one row whenever the process dies.

    const orders = db.once<Order>('orders', { keep: '1d' })
    const order = await db.tx(tx => tx.with(orders).run(key, { input: body }, () => insert(tx, body)))

### Database.log

```ts
log<T = unknown>(name: string, options?: LogOptions): Log<T>
```

A log of values by key kept in this database's file: entries are
appended and never changed, each key numbers its own 1, 2, 3 … with no
hole, and a reader follows one from any number on. Inside `db.tx` an
append commits with the rows, through `tx.with(edits)`. A value is kept
as JSON, and a Uint8Array as its bytes.

    const edits = db.log<Edit>('edits', { keep: '30d' })
    const { seq } = await edits.append(pageId, edit)
    for await (const e of edits.tail(pageId, { after: seq })) show(e)

### Database.dropLog

```ts
dropLog(name: string): Promise<boolean>
```

Drops the log `name` with every entry of it; says whether there was one.

### Database.changes

```ts
changes(table: string, options?: LogOptions): TableChanges
```

Every row written of a table from the first read of this on, kept:
what happened to it and its primary key, in the order of the commits, by
any statement, batch, trigger, cascade or process. It puts three
triggers on the table, which stay until `dropChanges`.

    const orders = db.changes('orders', { keep: '7d' })
    for await (const c of orders.tail({ after: cursor })) … // { seq, op, key }

### Database.dropChanges

```ts
dropChanges(table: string): Promise<boolean>
```

Takes the triggers of `changes` off a table and forgets its changes; says whether there were any.

### Database.queue

```ts
queue<S extends StandardSchemaV1>(name: string, options: QueueOptions<StandardSchemaV1.InferOutput<S>> & {
        schema: S
    }): Queue<StandardSchemaV1.InferOutput<S>>
queue<T = unknown>(name: string, options?: QueueOptions<T>): Queue<T>
```

A queue of jobs kept in this database's file, as `store.queue` keeps one
in jobs.db: the same calls and workers, and its jobs commit with the
rows in `db.tx`, through `tx.with(queue)`. It shares the database's
writer, which is the point and its cost.

    const emails = db.queue<Email>('emails', { attempts: 5 })

### Database.files

```ts
files(name: string, options?: FilesOptions): Files
```

A set of files kept in this database's file, as `store.files` keeps one
in blobs.db: the same calls, and its writes commit with the rows in
`db.tx`, through `tx.with(files)`. A file's bytes past 16 KiB lie in the
folder beside the database's file.

    const packages = db.files('packages', { maxFileSize: '10MiB' })

### Database.events

```ts
events(stream: string, options?: EventsOptions): Events
```

The store's stream of events `stream`, opened through this database:
the same calls and reads as `store.events(stream)` gives, the stream in
records.db where every stream lives. Its appends inside `db.tx`,
through `tx.with(audit)`, and in `db.batch`, through `audit.appending`,
are kept in this database's file with the rows and reach the stream
once they commit, before the call returns: an event exists exactly when
the change it records does.

    const audit = db.events('audit')

### Database.searchIndex

```ts
searchIndex<T = Row>(name: string, options: TableIndexOptions): TableIndex<T>
```

An index of a table of this database, kept in its file: its rows found
again by their words, vectors or both, each hit's value its row as
`all` reads it. The table owns the rows and the index follows them:
every change of a row, by any statement, trigger or migration, reaches
it in the commit that makes it, and one by a process beside the store
within a second. Change it by opening it with other options under the
same name, and never version its name.

    const articles = db.searchIndex<Article>('articles_search', { table: 'articles', fields: { title: 2, body: 1 } })

### Database.mirror

```ts
mirror<T = Row>(table: string, options: MirrorOptions): Mirror<T>
```

A table that mirrors another system: its `replace` takes the source's
list of a scope and its `upsert` a change of some rows, and each answers
what was added, changed and gone, writing only the difference.

    const works = db.mirror<Work>('works', { key: ['course_id', 'id'], gone: 'gone_at', changeOn: ['grade'] })

### Database.dropSearchIndex

```ts
dropSearchIndex(name: string): Promise<boolean>
```

Drops a table's index this database keeps, its triggers off the table; says whether there was one.

### Database.live

```ts
live<T = Row>(...statement: Statement): Live<T>
```

A query whose answer can be asked about later: its `read` gives the rows
with a tag, `isCurrent` says whether a tag's answer stands, and
`changes` waits for what changes of it, whoever wrote.

    const tree = db.live<Page>`select id, title from pages where space = ${space} order by id`
    const { rows, tag } = await tree.read()

### Database.table

```ts
table<S extends StandardSchemaV1>(name: string extends keyof Tables ? string : NameOf<Tables>, options: TableOptions & {
        schema: S
    }): Table<StandardSchemaV1.InferOutput<S>>
table<S extends StandardSchemaV1, W = Anyone>(name: string extends keyof Tables ? string : NameOf<Tables>, options: VisibleOptions<W> & {
        schema: S
    }): VisibleTable<StandardSchemaV1.InferOutput<S>, W>
table<T = RowUnlessSaid<Tables>, W = Anyone>(name: NameFor<Tables, T>, options: VisibleOptions<W>): VisibleTable<T, W>
table<Name extends keyof Tables & string, W = Anyone>(name: Aliased<Name>, options: VisibleOptions<W> & TypesFor<Tables[Name]>): VisibleTable<RowIn<Tables[Name]>, W>
table<T = RowUnlessSaid<Tables>>(name: NameFor<Tables, T>, options?: TableOptions): Table<T>
table<Name extends keyof Tables & string>(name: Aliased<Name>, ...options: OptionsFor<Tables[Name]>): Table<RowIn<Tables[Name]>>
```

A table of the database, typed where it opens: its rows' inserts and
upserts, and queries built without SQL text. It costs nothing until its
first call; open each once, in the module that owns it.

    const notes = db.table<Note>('notes', { types: { done: 'bool', created_at: 'time' } })

On a database opened as `store.database<App>`, with the types that
`tinystore types` writes from its migrations, a table has its row's type
by its name, and a name no migration makes does not compile.

    const files = db.table('files')

### Database.batch

```ts
batch(writes: readonly (Sql | Adding | Appending)[]): Promise<Done[]>
```

Writes known before they run, written as one: all of them or none, in a
shared commit, and what each did, in their order. A write is a statement,
a job's add of a queue opened from the database, `queue.adding`, which
commits with the rows and changed 1 job, or 0 when its id was taken, or
an event's append of a stream opened from it, `audit.appending`, which
reaches the stream before the batch returns.

    await db.batch([sql`update notes set body = ${body} where id = ${id}`, indexing.adding({ noteId: id })])

### Database.tx

```ts
tx<T>(fn: (tx: SqlTx<Tables>) => T | Promise<T>): Promise<T>
```

Runs fn in a transaction that holds the writer, for writes that depend on
what its reads found: returning commits, a throw rolls back. It runs
once, five seconds at most, past which the server rolls it back; inside
it, call nothing that waits on the world.

    await db.tx(async tx => {
      const left = await tx.scalar<number>`select stock from items where sku = ${sku}`
      if (left < 1) throw new SoldOut()
      await tx.exec`update items set stock = stock - 1 where sku = ${sku}`
    })

### Database.preview

```ts
preview<T>(fn: (tx: SqlTx<Tables>) => T | Promise<T>): Promise<Preview<T>>
```

Runs fn as a transaction, says every row it changed, by whatever
statement, and rolls it back: what a large update or an import would do,
before anybody lets it. Messages, jobs and events of handles in it never
leave. What a virtual table keeps, and a change of the schema, run and
are not among the changes.

    const { changes } = await db.preview(tx => tx.exec`update tasks set status = 'done' where list = ${4}`)
    // [{ table: 'tasks', key: 3, op: 'update', before: { status: 'open' }, after: { status: 'done' } }]

### Database.undo

```ts
undo(undo: string, options?: UndoOptions): Promise<Undone>
```

Takes back what the transaction that gave `undo` changed, and only that,
in a transaction of its own: a column goes back if it still holds what
the transaction left there, a row it inserted goes if nobody touched it,
and one it deleted comes back. What others changed since stays, and
`skipped` says which.

    const back = await db.undo(undo)
    // { undone: 11, skipped: [{ table: 'tasks', key: 3, columns: ['status'] }], redo: '9f86…' }

A second undo of one id changes nothing and has no `redo`; an id whose
time ran out is NotFoundError.

### Database.fork

```ts
fork(name: string, options?: ForkOptions): Promise<Database<Tables>>
```

Copies this database whole, as it stands at one moment, and opens the
copy under `name`, one the store does not hold yet, ConflictError
otherwise: to try something on real data and throw it away. What is
written to either after that, the other does not see.

    const trial = await db.fork('app-trial', { ttl: '2h' })
    await trial.exec`delete from orders where paid = 0`
    await trial.drop()

It is a full copy, made while the database is read and written as
before: at once on a disk that shares blocks between files, and else as
long as writing the database once takes.
All that lives in the file comes along, its buckets, answers of `once`,
files, logs and tables' indexes. There is no merge: to keep what was
tried, run the same statements on the database. After a restart it is
`store.database(name, { backup: false })`.

### Database.drop

```ts
drop(): Promise<void>
```

Removes this fork at once, its files with it: every handle of it is
ClosedError from then on, and the database it was made of is as it was.
A database that is no fork is InvalidError, and stays.

### Database.exec

```ts
exec(...statement: Statement): Promise<Done>
```

Runs a write once it is durable; writes from many callers share a commit, each failing alone.

## DatabaseReader

```ts
class DatabaseReader {}
```

Several databases read by one statement, from `store.reader`: each by its
name as SQL's schema. It only reads: a write goes through a database of
its own.

### DatabaseReader.all

```ts
all<T = Row>(...statement: Statement): Promise<T[]>
```

Every row a statement gives: `db.all<Note>\`select * from notes where author_id = ${id}\``

### DatabaseReader.one

```ts
one<T = Row>(...statement: Statement): Promise<T | undefined>
```

The one row a statement gives, or undefined; two are InvalidError, and a write that gave them rolls back.

### DatabaseReader.scalar

```ts
scalar<T = SqlValue>(...statement: Statement): Promise<T>
```

The one value of the one row a statement gives, as count(*) does; null as SQL answers it.

### DatabaseReader.describe

```ts
describe(...statement: Statement): Promise<Column[]>
```

The columns a statement answers, in its order, whether or not it
answers a row: the server compiles it and runs nothing. Values of its
?s are not read and may be left out; a statement that writes is
InvalidError.

    const columns = await db.describe`select title, max(at) as last from notes group by title`
    // [{ name: 'title', type: 'TEXT', nullable: false, table: 'notes', column: 'title' }, { name: 'last', nullable: true }]

### DatabaseReader.columns

```ts
columns<T = Row>(...statement: Statement): Promise<Columns<T>>
```

What `all` gives, by its columns: an array a column where `all` gives
an object a row, for rows by the thousand, a chart's points. It comes
faster, and a chart takes it as it is.

    const { ts, cpu } = await db.columns<Sample>`select ts, cpu from samples where host = ${host} order by ts`

### DatabaseReader.each

```ts
each<T = Row>(...statement: Statement): AsyncGenerator<T>
```

The rows a statement gives, one at a time as their parts arrive: an
export that holds a part, not every row, however many there are. The
server reads them a part at a time from one snapshot, which lasts five
seconds at most: a walk that takes longer fails `limit`, and is read a
page at a time with a table's `list`, or ordered by its key with a
table's `each`, which reads on past it.

## SqlTx

```ts
class SqlTx<Tables = AnyTables> {
    readonly label: string
}
```

A database's transaction, from `db.tx`: its reads see its writes, and a
call that fails leaves it as it was before the call. Its calls go one at a
time, in order.

### SqlTx.all

```ts
all<T = Row>(...statement: Statement): Promise<T[]>
```

Every row a statement gives: `db.all<Note>\`select * from notes where author_id = ${id}\``

### SqlTx.one

```ts
one<T = Row>(...statement: Statement): Promise<T | undefined>
```

The one row a statement gives, or undefined; two are InvalidError, and a write that gave them rolls back.

### SqlTx.scalar

```ts
scalar<T = SqlValue>(...statement: Statement): Promise<T>
```

The one value of the one row a statement gives, as count(*) does; null as SQL answers it.

### SqlTx.with

```ts
with<T>(bucket: Bucket<T>): Bucket<T>
with<T>(answers: Once<T>): TxOnce<T>
with<T>(queue: Queue<T>): TxQueue<T>
with<T>(channel: Channel<T>): TxChannel<T>
with(files: Files): Files
with(slot: Slot): TxSlot
with(events: Events): TxEvents
with<T>(log: Log<T>): TxLog<T>
with<T>(mirror: Mirror<T>): TxMirror<T>
with<T>(table: Table<T>): Table<T>
with<T, W>(table: VisibleTable<T, W>): VisibleTable<T, W>
```

A bucket, a queue or a table opened from this database, inside the
transaction: what it writes commits with the rows or not at all, and
what it reads sees what the transaction wrote. A table comes with all it
was opened with, its deleted column and its rule among them, which
`tx.table` would have to be told again.

    await db.tx(async tx => {
      const order = await tx.table<Order>('orders').insert({ user_id, total })
      await tx.with(emails).add({ order: order.id, to })
    })

### SqlTx.exec

```ts
exec(...statement: Statement): Promise<Done>
```

### SqlTx.expectSame

```ts
expectSame(query: Live<unknown>, tag: string): Promise<void>
```

Fails ConflictError when a live query's answer is another now than the
one `tag` is of, its own read's or one a browser sent back: the query
runs again here, where nothing can change it before the commit, and sees
what the transaction wrote so far. Thrown out of the function, it rolls
the transaction back.

    const { rows, tag } = await tree.read()
    await db.tx(async tx => {
      await tx.expectSame(tree, tag)
      await tx.exec`delete from pages where id = ${id}`
    })

### SqlTx.undoable

```ts
undoable(keep: Duration): Promise<string>
```

Has everything the transaction changes from here on be taken back for as
long as `keep` says, by `db.undo` with the id this gives: by any
statement, a batch, a trigger or a cascade, in every table of rows.
Asked twice in a transaction, it gives the same id, kept for the longer.

    const undo = await db.tx(async tx => {
      const undo = await tx.undoable('1h')
      await tx.table<Task>('tasks').where({ list: 4 }).update({ status: 'done' })
      return undo
    })

### SqlTx.table

```ts
table<S extends StandardSchemaV1, W = Anyone>(name: string extends keyof Tables ? string : NameOf<Tables>, options: VisibleOptions<W> & {
        schema: S
    }): VisibleTable<StandardSchemaV1.InferOutput<S>, W>
table<T = RowUnlessSaid<Tables>, W = Anyone>(name: NameFor<Tables, T>, options: VisibleOptions<W>): VisibleTable<T, W>
table<Name extends keyof Tables & string, W = Anyone>(name: Aliased<Name>, options: VisibleOptions<W> & TypesFor<Tables[Name]>): VisibleTable<RowIn<Tables[Name]>, W>
table<T = RowUnlessSaid<Tables>>(name: NameFor<Tables, T>, options?: TableOptions): Table<T>
table<Name extends keyof Tables & string>(name: Aliased<Name>, ...options: OptionsFor<Tables[Name]>): Table<RowIn<Tables[Name]>>
```

A table inside the transaction: its calls are the transaction's.

## ColumnType

```ts
type ColumnType = 'bool' | 'time' | 'json' | 'bigint'
```

How a column SQLite keeps otherwise reads in JavaScript.

## Mark

```ts
interface Mark {
    column: string
    unit?: Unit | undefined
}
```

A column that marks a row with when it was marked, by the store's clock,
and the unit it keeps that time in: `{ column: 'deleted_at', unit: 's' }`.
A column's name alone, or no unit, keeps milliseconds.

## History

```ts
interface History {
    /**
     * the table a migration made for them: every column of the table it is
     * the history of, `changed_at`, an integer, and the primary key of that
     * table with its version column last
     */
    table: string
    /** the past versions kept of a row, the newest ones; every one when left out */
    keep?: number | undefined
    /**
     * edits this soon after a row's newest past version add none of their
     * own, so that a person who saves every few seconds leaves one version and
     * not fifty: with `by`, only while the same one edits
     */
    merge?: Duration | undefined
    /**
     * the table's column that names who made a version: an update and an
     * upsert must set it, since one that forgot would pass for the one before
     */
    by?: string | undefined
}
```

Where a table's handle keeps the past versions of its rows, and how many:
`{ table: 'tasks_history', keep: 50, merge: '10m', by: 'updated_by' }`.

## Past

```ts
interface Past<T> {
    row: T
    at: Date
}
```

A past version of a row: the row as it was, its version with it, and when an edit replaced it.

## TableOptions

```ts
interface TableOptions {
    /** the columns SQLite keeps as 0 or 1, unix milliseconds, JSON text or an integer past 2^53 */
    types?: Record<string, ColumnType>
    /** a Standard Schema, zod's or valibot's, that checks each row read */
    schema?: StandardSchemaV1
    /**
     * a nullable integer column that marks a row deleted with the store's
     * time, in unix milliseconds or, with `{ column, unit: 's' }`, seconds:
     * every query and write of the handle passes the marked rows by, unless
     * `withDeleted` or `deletedOnly` asks for them, and `delete` marks rather
     * than deletes
     */
    deleted?: string | Mark
    /**
     * an integer column, not null, default 0, that every update of the handle
     * raises by one; an update or a delete with `ifVersion` writes only rows at
     * the version it names
     */
    version?: string
    /**
     * a table beside this one that keeps each row as it was before an edit
     * of the handle changed it, which `history` reads: an update, a delete
     * that marks, a restore and an upsert's update keep the rows they change
     * in the same write, both or neither, and a row deleted for good takes
     * its history with it. It needs `version`. Once the table is opened so,
     * SQL by hand, a batch, a mirror and a trigger of this store keep the rows
     * they change too: a write that leaves the version as it was has it
     * raised, and one that does not set `by` leaves it null where it may be
     */
    history?: History
    /** a rule of who sees the table's rows makes it a `VisibleTable`: see `VisibleOptions` */
    visible?: undefined
}
```

## VisibleOptions

```ts
interface VisibleOptions<W> extends Omit<TableOptions, 'visible'> {
    /**
     * the rule of who sees which rows, a condition written for who asks: a
     * piece of SQL, or equal values. Every query and write of `for(viewer)`
     * keeps to it, and so does a join, an include and the history of that
     * handle. It names the table's columns plainly, or by the table's own name,
     * `pages.book`, where a subquery of its own needs it. One that gives
     * nothing is InvalidError, and never every row: a rule that shows every
     * row is `` sql`1` ``. SQL by hand is not rewritten
     */
    visible: (who: W) => Condition
}
```

How a table opens some of whose rows only some may see.

## VisibleTable

```ts
interface VisibleTable<T, W> {
    readonly name: string
    /**
     * The table as `who` sees it. A row they may not see is not there: no
     * query finds or counts it, and an update, a delete, a restore, a purge
     * and an upsert's update leave it as it is. An insert is not asked about:
     * it changes no row that is there, and gives back the row it wrote, one
     * `who` may not see among them. The rule is asked here, once, a time in it
     * too: make a handle for each request.
     */
    for(who: W): Table<T>
    /** The table with every row, whoever may see it: a job's, an export's, an administrator's. */
    unscoped(): Table<T>
}
```

A table some of whose rows only some may see, from `db.table` with the
`visible` option. It reads and writes nothing until it is told who asks:
its queries are `for(viewer)`'s, or `unscoped()`'s.

    const pages = db.table<Page, Viewer>('pages', {
      deleted: 'deleted_at',
      visible: who => (who.editor ? sql`1` : sql`opens_at is null or opens_at <= ${Date.now()}`),
    })
    await pages.for(viewer).where({ book }).all()

## UpsertOptions

```ts
interface UpsertOptions<T> {
    /** the columns whose value, taken, makes the insert an update: the key */
    conflict: string | readonly string[]
    /** the columns the update sets from the row; none other changes */
    update: readonly (keyof T & string)[]
    /** the condition the row that holds the key must meet, its owner's, or it stays as it is */
    where?: Condition | undefined
}
```

What an upsert does when the row's key is taken.

## Query

```ts
class Query<T = Row> {}
```

A query on a table: a value, each call returning a new one, so that the
first stays as it was. `all`, `one`, `scalar`, `count`, `each` and `list`
read; `update` and `delete` write.

    const urgent = await orders
      .where({ status: 'pending', deleted: false })
      .where(sql.or(sql`amount >= ${1000}`, { priority: 'high' }))
      .orderBy('created_at', 'desc')
      .limit(50)
      .all()

### Query.where

```ts
where(condition: Condition | string, ...values: unknown[]): Query<T>
```

Adds a condition with and: equal values, `null` as is null and a list
as in (…); a piece of SQL from `sql`; or text and the values of its ?s.
`undefined` is InvalidError, never a filter left out.

### Query.select

```ts
select<R = Row>(columns: string | Sql): Query<R>
```

The columns a row holds, as SQL text, and the shape of the row they make.

### Query.include

```ts
include<N extends string, C>(name: N, query: Query<C>): Query<T & Record<N, C[]>>
```

Gives each row the rows of another query as a list under `name`, from
the same statement: the query names the row it belongs to in its
`where`, by this table's alias, names its columns with `select`, and has
a `limit`, which counts for each row. Every value comes back as it is
kept, bytes and integers past 2^53 among them.

    const latest = db.table<Post>('posts as p').select<{ id: string; title: string }>('p.id, p.title')
      .where('p.author_id = u.id').orderBy('p.id', 'desc').limit(3)
    const authors = await db.table<User>('users as u').include('posts', latest).all()

### Query.join

```ts
join<C>(table: string | Query<C>, on: string | Sql): Query<T>
```

Joins a table on a condition as SQL text or a piece of SQL: by its name,
`'users as u'`, which reads every row of it, or by its handle,
`pages.for(viewer)`, which reads the rows the handle shows. A table with
a rule of who sees its rows is joined by its handle, and InvalidError
by its name.

### Query.leftJoin

```ts
leftJoin<C>(table: string | Query<C>, on: string | Sql): Query<T>
```

Joins a table whose columns may be null where no row of it meets the condition.

### Query.groupBy

```ts
groupBy(...columns: string[]): Query<T>
```

Groups the rows by columns, quoted as names.

### Query.having

```ts
having(condition: Condition | string, ...values: unknown[]): Query<T>
```

A condition on the groups, as `where` takes one.

### Query.orderBy

```ts
orderBy(column: string | Sql, direction?: Direction): Query<T>
```

Orders the rows by a column, quoted as a name, so that a sort a request
chooses cannot be SQL, or by a piece of SQL: `` orderBy(sql`lower(title)`) ``.

### Query.limit

```ts
limit(rows: number): Query<T>
```

### Query.offset

```ts
offset(rows: number): Query<T>
```

### Query.toSQL

```ts
toSQL(): {
        text: string
        values: SqlArg[]
    }
```

The text and the values the query sends, to read or to log.

### Query.all

```ts
all(): Promise<T[]>
```

### Query.one

```ts
one(): Promise<T | undefined>
```

### Query.scalar

```ts
scalar<V = SqlValue>(): Promise<V>
```

### Query.live

```ts
live(): Live<T>
```

The query as one whose answer can be asked about later, as `db.live`
makes one: its rows read as this query's, and its `changes` tell them
apart by the table's primary key, which the select names.

    for await (const change of pages.where({ space }).live().changes()) send(change)

### Query.count

```ts
count(): Promise<number>
```

Every row the conditions match, without the order and the limit.

### Query.each

```ts
each(): AsyncGenerator<T>
```

The rows one at a time, as their parts arrive: for more than fits in
memory. The server reads them from one snapshot of five seconds at
most; ordered by columns by their names, a unique one last, as `list`
is, it reads on past that after the last row it sent, and any other
walk fails `limit` there. Inside a transaction it reads the rows `all`
does.

### Query.list

```ts
list(options?: {
        limit?: number | undefined
        after?: string | undefined
    }): Promise<Page<T>>
```

A page after the last row of the one before, by the query's order. An
order that ends in a unique column, `created_at` then `id`, never repeats
or hides a row whatever is written between two pages; an order whose
last column rows share still gives every row once, as long as none of
those rows is written between the pages. `next` reads the next page, and
only of this query; it is absent when no row follows the page.

    const first = await orders.orderBy('created_at', 'desc').orderBy('id', 'desc').list({ limit: 50 })
    const second = await orders.orderBy('created_at', 'desc').orderBy('id', 'desc').list({ limit: 50, after: first.next })

### Query.explain

```ts
explain(): Promise<string[]>
```

SQLite's plan for the query, a line a step.

### Query.update

```ts
update(values: {
        [K in keyof T]?: T[K] | Sql
    } & Record<string, unknown>, options?: EditOptions): Promise<Done>
```

Sets columns of the rows the conditions match, and says how many
changed. A versioned table's version goes up by one; with `ifVersion`, the
update writes every row only if each is at that version, and otherwise
nothing, failing ConflictError.

    await tasks.where({ id: 1 }).update({ title: 'from b' }, { ifVersion: seen.version })

### Query.delete

```ts
delete(options?: EditOptions): Promise<Done>
```

Deletes the rows the conditions match, and says how many it deleted. On
a table with a deleted column it marks the live ones instead, with the
store's time in the mark's unit, and raises a versioned table's
version; `ifVersion` is update's.

### Query.withDeleted

```ts
withDeleted(): Query<T>
```

The query of every row, those the deleted column marks among them.

### Query.deletedOnly

```ts
deletedOnly(): Query<T>
```

The query of the rows the deleted column marks, and of no other.

### Query.restore

```ts
restore(): Promise<Done>
```

Clears the mark of the marked rows the conditions match, whichever rows
the handle shows, and says how many came back; a versioned table's
version goes up by one.

### Query.purge

```ts
purge(): Promise<Done>
```

Deletes for good the rows the conditions match of those the handle
shows: the marked ones of `deletedOnly()`, or every one of
`withDeleted()`. A handle that shows the live rows alone refuses it, so
that nothing live is purged by a handle that forgot to ask.

    await tasks.deletedOnly().where`deleted_at < ${monthAgo}`.purge()

## Table

```ts
class Table<T = Row> extends Query<T> {
    readonly name: string
}
```

A table: its queries, and its rows' inserts and upserts.

    const notes = db.table<Note>('notes', { types: { done: 'bool', tags: 'json', created_at: 'time' } })
    const note = await notes.insert({ id: uuidv7(), author_id: userId, title: 'Buy milk', done: false, tags: [], created_at: new Date() })

### Table.where

```ts
where(condition: Condition | string, ...values: unknown[]): Query<T>
```

Adds a condition with and: equal values, `null` as is null and a list
as in (…); a piece of SQL from `sql`; or text and the values of its ?s.
`undefined` is InvalidError, never a filter left out.

### Table.select

```ts
select<R = Row>(columns: string | Sql): Query<R>
```

The columns a row holds, as SQL text, and the shape of the row they make.

### Table.include

```ts
include<N extends string, C>(name: N, query: Query<C>): Query<T & Record<N, C[]>>
```

Gives each row the rows of another query as a list under `name`, from
the same statement: the query names the row it belongs to in its
`where`, by this table's alias, names its columns with `select`, and has
a `limit`, which counts for each row. Every value comes back as it is
kept, bytes and integers past 2^53 among them.

    const latest = db.table<Post>('posts as p').select<{ id: string; title: string }>('p.id, p.title')
      .where('p.author_id = u.id').orderBy('p.id', 'desc').limit(3)
    const authors = await db.table<User>('users as u').include('posts', latest).all()

### Table.join

```ts
join<C>(table: string | Query<C>, on: string | Sql): Query<T>
```

Joins a table on a condition as SQL text or a piece of SQL: by its name,
`'users as u'`, which reads every row of it, or by its handle,
`pages.for(viewer)`, which reads the rows the handle shows. A table with
a rule of who sees its rows is joined by its handle, and InvalidError
by its name.

### Table.leftJoin

```ts
leftJoin<C>(table: string | Query<C>, on: string | Sql): Query<T>
```

Joins a table whose columns may be null where no row of it meets the condition.

### Table.groupBy

```ts
groupBy(...columns: string[]): Query<T>
```

Groups the rows by columns, quoted as names.

### Table.having

```ts
having(condition: Condition | string, ...values: unknown[]): Query<T>
```

A condition on the groups, as `where` takes one.

### Table.orderBy

```ts
orderBy(column: string | Sql, direction?: Direction): Query<T>
```

Orders the rows by a column, quoted as a name, so that a sort a request
chooses cannot be SQL, or by a piece of SQL: `` orderBy(sql`lower(title)`) ``.

### Table.limit

```ts
limit(rows: number): Query<T>
```

### Table.offset

```ts
offset(rows: number): Query<T>
```

### Table.toSQL

```ts
toSQL(): {
        text: string
        values: SqlArg[]
    }
```

The text and the values the query sends, to read or to log.

### Table.all

```ts
all(): Promise<T[]>
```

### Table.one

```ts
one(): Promise<T | undefined>
```

### Table.scalar

```ts
scalar<V = SqlValue>(): Promise<V>
```

### Table.live

```ts
live(): Live<T>
```

The query as one whose answer can be asked about later, as `db.live`
makes one: its rows read as this query's, and its `changes` tell them
apart by the table's primary key, which the select names.

    for await (const change of pages.where({ space }).live().changes()) send(change)

### Table.count

```ts
count(): Promise<number>
```

Every row the conditions match, without the order and the limit.

### Table.each

```ts
each(): AsyncGenerator<T>
```

The rows one at a time, as their parts arrive: for more than fits in
memory. The server reads them from one snapshot of five seconds at
most; ordered by columns by their names, a unique one last, as `list`
is, it reads on past that after the last row it sent, and any other
walk fails `limit` there. Inside a transaction it reads the rows `all`
does.

### Table.list

```ts
list(options?: {
        limit?: number | undefined
        after?: string | undefined
    }): Promise<Page<T>>
```

A page after the last row of the one before, by the query's order. An
order that ends in a unique column, `created_at` then `id`, never repeats
or hides a row whatever is written between two pages; an order whose
last column rows share still gives every row once, as long as none of
those rows is written between the pages. `next` reads the next page, and
only of this query; it is absent when no row follows the page.

    const first = await orders.orderBy('created_at', 'desc').orderBy('id', 'desc').list({ limit: 50 })
    const second = await orders.orderBy('created_at', 'desc').orderBy('id', 'desc').list({ limit: 50, after: first.next })

### Table.explain

```ts
explain(): Promise<string[]>
```

SQLite's plan for the query, a line a step.

### Table.update

```ts
update(values: {
        [K in keyof T]?: T[K] | Sql
    } & Record<string, unknown>, options?: EditOptions): Promise<Done>
```

Sets columns of the rows the conditions match, and says how many
changed. A versioned table's version goes up by one; with `ifVersion`, the
update writes every row only if each is at that version, and otherwise
nothing, failing ConflictError.

    await tasks.where({ id: 1 }).update({ title: 'from b' }, { ifVersion: seen.version })

### Table.delete

```ts
delete(options?: EditOptions): Promise<Done>
```

Deletes the rows the conditions match, and says how many it deleted. On
a table with a deleted column it marks the live ones instead, with the
store's time in the mark's unit, and raises a versioned table's
version; `ifVersion` is update's.

### Table.withDeleted

```ts
withDeleted(): Query<T>
```

The query of every row, those the deleted column marks among them.

### Table.deletedOnly

```ts
deletedOnly(): Query<T>
```

The query of the rows the deleted column marks, and of no other.

### Table.restore

```ts
restore(): Promise<Done>
```

Clears the mark of the marked rows the conditions match, whichever rows
the handle shows, and says how many came back; a versioned table's
version goes up by one.

### Table.purge

```ts
purge(): Promise<Done>
```

Deletes for good the rows the conditions match of those the handle
shows: the marked ones of `deletedOnly()`, or every one of
`withDeleted()`. A handle that shows the live rows alone refuses it, so
that nothing live is purged by a handle that forgot to ask.

    await tasks.deletedOnly().where`deleted_at < ${monthAgo}`.purge()

### Table.insert

```ts
insert(row: Partial<T>): Promise<T>
insert(rows: readonly Partial<T>[]): Promise<T[]>
```

Inserts a row and gives it back as the file keeps it; a list of rows is
one write, all of them or none. On a versioned table the row starts at
version 0, whatever it gives for the column.

### Table.upsert

```ts
upsert(row: Partial<T>, options: UpsertOptions<T>): Promise<T | undefined>
upsert(rows: readonly Partial<T>[], options: UpsertOptions<T>): Promise<T[]>
```

Inserts a row, or, when its key is taken, sets the columns `update`
names on the row that holds it, if that row meets `where`. It gives
back the row as the file keeps it, or undefined when `where` kept it.
A list of rows is one statement, all of them or none, and gives back
the rows it wrote, without those whose key `where` kept. On a table
with a deleted column the update clears a row's mark, since the row
came back, and on a versioned one it raises the version.

### Table.history

```ts
history(...key: SqlArg[]): Promise<Past<T>[]>
```

The past versions of the row under `key`, the newest first, from the
table the `history` option names: each the row as it was, as `all`
reads one, and when an edit replaced it. The key is the primary key's
value, or the values of a key of several columns in its order,
`history(7, 'a')`. The row as it is now is not among them, nor need it
be there: a marked row's history reads on.

    for (const { row, at } of await tasks.history(1)) console.log(at, row.title)

## Change

```ts
interface Change<T> {
    /** the rows whose keys the answer did not have; every row after a reset */
    added: T[]
    /** the rows of the same key that are not as they were, each as it is now */
    changed: T[]
    /** the keys of the rows the answer no longer has: a value each, or a list of them for a key of several columns */
    gone: unknown[]
    /**
     * Forget what you held: `added` is the whole answer. So comes the first
     * change, unless `since` is the answer's tag still, and one that keys
     * cannot tell: rows that only changed places, or other columns.
     */
    reset: boolean
    /** the answer's tag with this change in it: give it as `since` to go on from here */
    tag: string
}
```

What changed of a live query's answer since the change before it.

## ChangesOptions

```ts
interface ChangesOptions {
    /** the column whose value names one row of the answer, or the columns that do together; a table's query knows its primary key */
    key?: string | readonly string[]
    /** the tag of the answer you hold already, from a read or the last change: nothing comes first while that is the answer still */
    since?: string | undefined
}
```

## Live

```ts
class Live<T> {}
```

A query whose answer can be asked about later, from `db.live` or a
table's query.

    const tree = db.live<Page>`select id, title from pages where space = ${space} order by id`
    const { rows, tag } = await tree.read()
    for await (const change of tree.changes({ key: 'id', since: tag })) send(change)

### Live.read

```ts
read(): Promise<{
        rows: T[]
        tag: string
    }>
```

The answer as it stands: its rows, and the tag that says later whether it
is the answer still. The tag is text, a digest of the rows, the columns
and the order, and the same for the same answer everywhere.

### Live.isCurrent

```ts
isCurrent(tag: string): Promise<boolean>
```

Whether the answer is still the one `tag` is of: the query runs again, and sends no row.

### Live.changes

```ts
changes(options?: ChangesOptions): AsyncGenerator<Change<T>>
```

What changes of the answer, whichever statement, batch, job or process
wrote: first the whole answer with `reset`, unless `since` is its tag,
then a change for each commit that moved it, those of a burst as one.
The next is computed only once its turn of the loop comes, so a slow
reader gets fewer and larger ones. The loop waits for as long as it
takes, goes on over a lost connection from the last tag, and ends when
it is left or the store closes. A server that cannot be reached again
ends it with ClosedError: call it once more with the last tag.

    for await (const change of tree.changes({ key: 'id', since: tag })) send(change)

## LogEntry

```ts
interface LogEntry<T> {
    /** its number among the entries of its key: 1, 2, 3 …, with never a hole */
    seq: number
    value: T
    /** when it was appended, by the store's clock */
    at: Date
    reset?: undefined
}
```

An entry of a log.

## LogReset

```ts
interface LogReset<T> {
    reset: true
    /** the entries after this number follow */
    seq: number
    /** what `compact` made of the entries up to `seq`; undefined where `keep` dropped them or `delete` deleted them */
    state?: T
}
```

Forget what you held of the key: the entries after the number asked about
are not all there any more, and this stands for those up to `seq`.

## LogPage

```ts
interface LogPage<T> extends Page<LogEntry<T>, number> {
    /** the number of the key's newest entry as the page was read; 0 before the first */
    newest: number
    /** what stands for the entries asked about that are not there any more */
    reset?: LogReset<T>
}
```

A page of a key's entries, in their order.

## LogOptions

```ts
interface LogOptions {
    /** how long the log keeps an entry: its own, kept in the file; for ever until an open says */
    keep?: Duration
}
```

## AppendIf

```ts
interface AppendIf {
    /** appends only while the key's newest entry has this number, 0 for none yet: ConflictError when somebody was first */
    ifSeq?: number | undefined
}
```

## AfterOptions

```ts
interface AfterOptions {
    /** the number of the last entry you hold, as `seq` gave it; from the first kept when left out */
    after?: number | undefined
}
```

## LogPageOptions

```ts
interface LogPageOptions extends AfterOptions {
    /** the entries at most: 100 when left out, and never more than 1000 or, past the first, a megabyte */
    limit?: number
}
```

## TableChange

```ts
interface TableChange {
    /** its number: 1, 2, 3 … of this table, in the order of the commits */
    seq: number
    op: 'insert' | 'update' | 'delete'
    /** the row's primary key: a value, or a list of them for a key of several columns */
    key: SqlValue | SqlValue[]
    reset?: undefined
}
```

A change of one row of a table.

## TableReset

```ts
interface TableReset {
    reset: true
    seq: number
}
```

The changes asked about are not all there any more: read the table again, and go on with those after `seq`.

## TableChangePage

```ts
interface TableChangePage extends Page<TableChange, number> {
    /** the number of the newest change as the page was read */
    newest: number
    reset?: TableReset
}
```

A page of a table's changes, in their order.

## TxLog

```ts
class TxLog<T> {}
```

The calls of a log that a transaction of its database takes in, from
`tx.with(edits)`, which commit with its rows. A `Log` has them too.

### TxLog.append

```ts
append(key: Key, value: T, options?: AppendIf): Promise<{
        seq: number
    }>
```

Appends `value` under `key` and gives its number, the next after the
key's newest. Appends made at once share a commit; one in a transaction
is in its commit, and a number a rollback gives back is the next
append's. With `ifSeq` it appends only while that is the newest entry's
number.

### TxLog.delete

```ts
delete(key: Key): Promise<boolean>
```

Deletes every entry of a key and its state in one commit, and says
whether it had any: for a page that is deleted, or a person who asks. A
reader of the key, one that holds its newest entry too, is given
`{ reset: true, seq }` with no state. The delete takes that number, and
what is appended next goes on after it. The key's name and that number
stay, so that no number is given twice.

    await db.tx(async tx => {
      await tx.exec`delete from pages where id = ${pageId}`
      await tx.with(edits).delete(pageId)
    })

## Log

```ts
class Log<T> extends TxLog<T> {
    readonly name: string
}
```

An append-only log of values by key, from `db.log`. An entry is never
changed; each key numbers its own from 1, and a reader follows one from any
number on.

    const edits = db.log<Edit>('edits')
    const { seq } = await edits.append(pageId, edit)
    for await (const e of edits.tail(pageId, { after: seq })) show(e)

### Log.append

```ts
append(key: Key, value: T, options?: AppendIf): Promise<{
        seq: number
    }>
```

Appends `value` under `key` and gives its number, the next after the
key's newest. Appends made at once share a commit; one in a transaction
is in its commit, and a number a rollback gives back is the next
append's. With `ifSeq` it appends only while that is the newest entry's
number.

### Log.delete

```ts
delete(key: Key): Promise<boolean>
```

Deletes every entry of a key and its state in one commit, and says
whether it had any: for a page that is deleted, or a person who asks. A
reader of the key, one that holds its newest entry too, is given
`{ reset: true, seq }` with no state. The delete takes that number, and
what is appended next goes on after it. The key's name and that number
stay, so that no number is given twice.

    await db.tx(async tx => {
      await tx.exec`delete from pages where id = ${pageId}`
      await tx.with(edits).delete(pageId)
    })

### Log.list

```ts
list(key: Key, options?: LogPageOptions): Promise<LogPage<T>>
```

A page of a key's entries after a number, without waiting for more: go
on with `after: page.next`, and with `tail` from the last entry's `seq`.
A page that says `reset` begins with what stands for the entries that
are not there any more.

### Log.tail

```ts
tail(key: Key, options?: AfterOptions): AsyncGenerator<LogEntry<T> | LogReset<T>>
```

A key's entries after a number, and then each as its commit makes it:
no gap between the two, and none twice. The loop never ends by itself:
it waits for the next entry until it is left or the store closes. First
comes `{ reset: true, seq, state }` where the entries after `after` were
compacted or dropped. A reader slower than the writers holds its place,
not the entries, and a lost connection goes on from that place; a server
that cannot be reached again ends the loop with ClosedError.

    for await (const e of edits.tail(pageId, { after: lastEventId })) {
      if (e.reset) begin(e.state)
      else show(e.value)
    }

### Log.compact

```ts
compact(key: Key, work: (state: T | undefined, entries: LogEntry<T>[]) => T | Promise<T>): Promise<{
        seq: number
        state?: T
    }>
```

Puts what `work` makes of a key's entries in their place. `work` is
given the state it made the last time, undefined at first, and the
entries after it, and returns the state with them in it; a long log
comes in several runs, each given the state the one before made.

    await edits.compact(pageId, (state, entries) => merge(state, entries))

The state is written and the entries let go in one commit, or neither.
What is appended while `work` runs stays, and ConflictError says that
somebody else compacted the key meanwhile and nothing was written. It
gives the state as it stands; a key without entries runs nothing.

## TableChanges

```ts
class TableChanges {
    readonly table: string
}
```

Every row of a table written since its changes were first read, by any
statement, trigger or process, from `db.changes`: what happened to it, and its key.

    const orders = db.changes('orders', { keep: '7d' })
    for await (const c of orders.tail({ after: cursor })) {
      if (c.reset) await readAll()
      else await index(c.op, c.key)
    }

### TableChanges.list

```ts
list(options?: LogPageOptions): Promise<TableChangePage>
```

A page of the changes after a number, without waiting for more: go on with `after: page.next`.

### TableChanges.tail

```ts
tail(options?: AfterOptions): AsyncGenerator<TableChange | TableReset>
```

The changes after a number, and then each as its commit makes it. The
loop never ends by itself: it waits for the next until it is left or the
store closes. First comes `{ reset: true, seq }` where the changes after
`after` are not all there any more: read the table again.

## RowKey

```ts
type RowKey = SqlValue | SqlValue[]
```

A row's key: the value of its column, a list of them for a key of several, or its rowid in a table without one.

## Skipped

```ts
interface Skipped {
    table: string
    key: RowKey
    /**
     * the columns somebody changed since; none when the row as a whole cannot
     * go back: another holds its key or a unique value of it, other rows
     * refer to it, or the row it refers to is gone
     */
    columns: string[]
}
```

A row that an undo left, or left in part, as others made it since.

## Undone

```ts
interface Undone {
    /** the rows that went back, in whole or in some of their columns */
    undone: number
    /** what stayed, since somebody changed it after the transaction did */
    skipped: Skipped[]
    /** takes this undo back in its turn, given to `db.undo`; none when it changed nothing, as the second undo of one id does */
    redo?: string
}
```

What an undo took back.

## UndoOptions

```ts
interface UndoOptions {
    /** takes back all of it or none: ConflictError, and nothing changed, when anything was changed since */
    ifUnchanged?: boolean
}
```

## RowChange

```ts
interface RowChange {
    table: string
    key: RowKey
    op: 'insert' | 'update' | 'delete'
    /** the columns an update changes as they are, or the whole row a delete takes; none of an insert */
    before?: Record<string, SqlValue>
    /** the same columns as they would be, or the whole row an insert adds; none of a delete */
    after?: Record<string, SqlValue>
}
```

What a transaction would do to one row.

## Preview

```ts
interface Preview<T> {
    value: T
    /** one a row, in the order the transaction first touched each */
    changes: RowChange[]
}
```

What a transaction answered, and every row it would have changed.

## MirrorOptions

```ts
interface MirrorOptions {
    /** the columns that name a row at the source: a unique index or the table's primary key covers them */
    key: string | readonly string[]
    /** a column that marks what the source dropped with the store's time instead of deleting it: unix milliseconds, or seconds with `{ column, unit: 's' }` */
    gone?: string | Mark | undefined
    /** the columns whose change makes a row changed: every column the rows carry but the key's when absent */
    changeOn?: readonly string[] | undefined
    /** the columns SQLite keeps as 0 or 1, unix milliseconds, JSON text or an integer past 2^53, as a table's */
    types?: Record<string, ColumnType> | undefined
}
```

How a mirror opens: what names a row at the source, what marks it gone, and what makes it changed.

## DiffOptions

```ts
interface DiffOptions {
    /** says `suspect` when fewer than this fraction of the scope's live rows would stay live */
    minKept?: number | undefined
}
```

How a difference is asked about: what its replace would be guarded by.

## ReplaceOptions

```ts
interface ReplaceOptions {
    /** writes nothing, and answers `suspect`, when fewer than this fraction of the scope's live rows would stay live */
    minKept?: number | undefined
    /** writes this difference and no other: what `diff` answered, or its `tag`; ConflictError, and nothing written, when it is another by now */
    ifSame?: Diff<unknown> | string | undefined
}
```

What holds a replace back from writing.

## DeltaOptions

```ts
interface DeltaOptions<T> {
    /** the keys of rows to mark gone in the same write: one the table does not hold live is ignored, and one among the rows is InvalidError */
    gone?: readonly MirrorKey<T>[] | undefined
}
```

What an upsert writes besides its rows.

## MirrorKey

```ts
type MirrorKey<T> = Partial<T> | readonly (string | number | bigint)[] | string | number | bigint
```

A row's key: an object that carries the key's columns, a row among them,
their values in the key's order, or, for a key of one column, its value.

## Diff

```ts
interface Diff<T> {
    /** `before` is a row that came back after it was marked gone, as it was; a new row has none */
    added: {
        before?: T
        after: T
    }[]
    changed: {
        before: T
        after: T
    }[]
    gone: T[]
    same: number
    suspect: boolean
    /** a digest of what was added, changed and gone, as text, for `ifSame` */
    tag: string
}
```

What a mirror's call changed, or what `diff` says it would. A suspect answer wrote nothing.

## TxMirror

```ts
class TxMirror<T = Record<string, SqlValue>> {}
```

The calls of a mirror that a transaction of its database takes in, from
`tx.with(mirror)`: what they write commits with the transaction or not at
all, and they see what it wrote. A `Mirror` has them too.

### TxMirror.replace

```ts
replace(scope: Record<string, unknown>, rows: readonly Partial<T>[], options?: ReplaceOptions): Promise<Diff<T>>
```

Makes the scope, the rows whose columns hold its values, `{}` for the
whole table, what `rows` lists: adds what the table lacks, writes what
changed, and deletes, or marks gone, what the list leaves out. A row
outside the scope is InvalidError, and so is one whose key holds a null.
Values compare as the table keeps them: `4` given to a text column is
`'4'`, and a key's text compares by its unique index's collation. A
list, or an answer, past one message goes in the parts of a run, as
`begin` makes one, and writes in one commit all the same. Inside a
transaction a list of any size is one call, within its five seconds.

With `ifSame`, it writes the difference `diff` showed and no other.

### TxMirror.diff

```ts
diff(scope: Record<string, unknown>, rows: readonly Partial<T>[], options?: DiffOptions): Promise<Diff<T>>
```

What `replace` would change by now, and nothing is written: the same
answer, its `tag` among it. Show it to a person, and give it, or its
tag, back to `replace` as `ifSame`. The list is one message of 64 MiB at
most: past it, LimitError, ask about a narrower scope. Inside a
transaction it compares with what that wrote so far.

    const plan = await prices.diff({ shop: 1 }, list)
    await prices.replace({ shop: 1 }, list, { ifSame: plan }) // ConflictError if it is another by now

### TxMirror.upsert

```ts
upsert(rows: readonly Partial<T>[], options?: DeltaOptions<T>): Promise<Diff<T>>
```

Writes what `rows` adds and changes, a delta of the source's, and marks
gone the keys `gone` names and no other row, all in one write.

    await prices.upsert(page.changed, { gone: page.deleted }) // deleted: [{ shop: 1, sku: 'c' }]

## Mirror

```ts
class Mirror<T = Record<string, SqlValue>> extends TxMirror<T> {
    readonly table: string
}
```

A table that mirrors another system, from `db.mirror`: its `replace` takes
the source's list of a scope, its `upsert` a change of some rows, and each
answers what was added, changed and gone. A row the list gives as it is
held is not written at all.

    const works = db.mirror<Work>('works', { key: ['course_id', 'id'], gone: { column: 'gone_at', unit: 's' } })
    const diff = await works.replace({ course_id: 1 }, fetched)

### Mirror.replace

```ts
replace(scope: Record<string, unknown>, rows: readonly Partial<T>[], options?: ReplaceOptions): Promise<Diff<T>>
```

Makes the scope, the rows whose columns hold its values, `{}` for the
whole table, what `rows` lists: adds what the table lacks, writes what
changed, and deletes, or marks gone, what the list leaves out. A row
outside the scope is InvalidError, and so is one whose key holds a null.
Values compare as the table keeps them: `4` given to a text column is
`'4'`, and a key's text compares by its unique index's collation. A
list, or an answer, past one message goes in the parts of a run, as
`begin` makes one, and writes in one commit all the same. Inside a
transaction a list of any size is one call, within its five seconds.

With `ifSame`, it writes the difference `diff` showed and no other.

### Mirror.diff

```ts
diff(scope: Record<string, unknown>, rows: readonly Partial<T>[], options?: DiffOptions): Promise<Diff<T>>
```

What `replace` would change by now, and nothing is written: the same
answer, its `tag` among it. Show it to a person, and give it, or its
tag, back to `replace` as `ifSame`. The list is one message of 64 MiB at
most: past it, LimitError, ask about a narrower scope. Inside a
transaction it compares with what that wrote so far.

    const plan = await prices.diff({ shop: 1 }, list)
    await prices.replace({ shop: 1 }, list, { ifSame: plan }) // ConflictError if it is another by now

### Mirror.upsert

```ts
upsert(rows: readonly Partial<T>[], options?: DeltaOptions<T>): Promise<Diff<T>>
```

Writes what `rows` adds and changes, a delta of the source's, and marks
gone the keys `gone` names and no other row, all in one write.

    await prices.upsert(page.changed, { gone: page.deleted }) // deleted: [{ shop: 1, sku: 'c' }]

### Mirror.begin

```ts
begin(scope: Record<string, unknown>, options?: ReplaceOptions): MirrorRun<T>
```

Begins a `replace` of the scope whose list comes in parts: each `add`
gives a part, and `commit` makes the scope what every part listed, in
one write, so that only what no part named is gone. A run never
committed writes nothing: closed, dropped, idle for five minutes, its
connection lost or the store closed.

    await using run = works.begin({ course_id: 1 })
    for await (const page of pages) await run.add(page)
    const diff = await run.commit()

## MirrorRun

```ts
class MirrorRun<T = Record<string, SqlValue>> implements AsyncDisposable {}
```

A mirror's `replace` whose list comes in parts, from `mirror.begin`. Its
parts wait on the server, outside the table, until `commit`; one never
committed writes nothing, and `close` lets go of it at once.

### MirrorRun.add

```ts
add(rows: readonly Partial<T>[]): Promise<void>
```

Gives a part of the list: rows of the first part's shape, inside the
scope, each key once in the whole run. A part past one message goes as
several. A part that fails ends the run.

### MirrorRun.commit

```ts
commit(): Promise<Diff<T>>
```

Makes the scope what every part listed, in one write, and answers what changed.

### MirrorRun.close

```ts
close(): Promise<void>
```

Lets go of a run not committed, which writes nothing; nothing after a commit.

### MirrorRun.[Symbol.asyncDispose]

```ts
[Symbol.asyncDispose](): Promise<void>
```

<!-- Generated by `bun run reference` in web/ from sdk/js/src/sql.ts, sdk/js/src/query.ts, sdk/js/src/live.ts, sdk/js/src/log.ts, sdk/js/src/undo.ts, sdk/js/src/mirror.ts. Edit the doc comments there, not this file. -->
