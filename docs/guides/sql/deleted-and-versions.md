# Deleted rows and versions

A table handle in the SQL engine can manage two columns for you. With
`deleted`, a delete marks the row instead of removing it, and every query and
write of the handle skips marked rows. With `version`, every update raises the
row's version, and an edit made from an old version fails with a conflict
instead of silently replacing someone else's work. Both are features of the
handle. A statement that you write by hand, such as `db.all('select …')`,
runs exactly as you wrote it and sees every row.

The table needs the two columns. `deleted_at` is a nullable integer that
stores the time of the delete, in Unix milliseconds unless you ask for
[seconds](#seconds-or-milliseconds). `version` is an integer that starts at
0:

```sql
-- 0001_tasks.sql
create table tasks (
    id         integer primary key,
    title      text not null,
    deleted_at integer,
    version    integer not null default 0
) strict;
```

Two people open the same task. Ann saves first. Ben saves from the version he
saw, and his save fails, so Ann's title stays:

```ts
interface Task {
	id: number
	title: string
	deleted_at: number | null
	version: number
}

const tasks = db.table<Task>('tasks', { deleted: 'deleted_at', version: 'version' })

const seen = await tasks.where({ id: 1 }).one() // { id: 1, title: 'Draft', deleted_at: null, version: 0 }
await tasks.where({ id: 1 }).update({ title: 'from Ann' }, { ifVersion: seen!.version }) // version 1
await tasks.where({ id: 1 }).update({ title: 'from Ben' }, { ifVersion: seen!.version })
// ConflictError: sql app: table tasks: the row is at version 1, not 0

await tasks.where({ id: 1 }).delete() // sets deleted_at, and the row stays in the file
await tasks.count() // 0
```

```python
@dataclass
class Task:
    id: int
    title: str
    deleted_at: int | None = None
    version: int = 0


tasks = db.table("tasks", Task, deleted="deleted_at", version="version")

seen = await tasks.where(id=1).one()  # Task(id=1, title='Draft', deleted_at=None, version=0)
await tasks.where(id=1).update({"title": "from Ann"}, if_version=seen.version)  # version 1
await tasks.where(id=1).update({"title": "from Ben"}, if_version=seen.version)
# tinystore.ConflictError: sql app: table tasks: the row is at version 1, not 0

await tasks.where(id=1).delete()  # sets deleted_at, and the row stays in the file
await tasks.count()  # 0
```

```go
type Task struct {
	ID        int64
	Title     string
	DeletedAt *int64
	Version   int64
}

tasks := sqldb.OpenTable[Task](db, "tasks", sqldb.Deleted("deleted_at"), sqldb.Version("version"))

seen, _, err := tasks.Where(sqldb.Eq{"id": 1}).One(ctx) // {ID:1 Title:Draft DeletedAt:<nil> Version:0}
_, err = tasks.Where(sqldb.Eq{"id": 1}).Update(ctx, sqldb.Set{"title": "from Ann"}, sqldb.IfVersion(seen.Version))
_, err = tasks.Where(sqldb.Eq{"id": 1}).Update(ctx, sqldb.Set{"title": "from Ben"}, sqldb.IfVersion(seen.Version))
if errors.Is(err, tinystore.ErrConflict) {
	// sql app: table tasks: the row is at version 1, not 0
}

_, err = tasks.Where(sqldb.Eq{"id": 1}).Delete(ctx) // sets deleted_at, and the row stays in the file
live, err := tasks.Count(ctx)                       // 0
```

```rust
#[derive(Serialize, Deserialize)]
struct Task {
    id: i64,
    title: String,
    deleted_at: Option<i64>,
    version: i64,
}

let tasks = db.table::<Task>("tasks").deleted("deleted_at").version("version");

let seen = tasks.filter(sql::eq("id", &1)).one()?.unwrap(); // Task { id: 1, title: "Draft", deleted_at: None, version: 0 }
tasks.filter(sql::eq("id", &1)).if_version(seen.version).update([("title", sql::value("from Ann"))])?; // version 1
let ben = tasks.filter(sql::eq("id", &1)).if_version(seen.version).update([("title", sql::value("from Ben"))]);
if ben.is_err_and(|error| error.kind() == ErrorKind::Conflict) {
    // sql app: table tasks: the row is at version 1, not 0: conflict
}

tasks.filter(sql::eq("id", &1)).delete()?; // sets deleted_at, and the row stays in the file
tasks.count()?; // 0
```

The options are `deleted` and `version` in every language:
`deleted / deleted / sqldb.Deleted / .deleted()` and
`version / version / sqldb.Version / .version()`. A table without these
options runs exactly the same statements as before.

## Delete, restore and purge

`delete` sets the deleted column to the current time. After that, every call
of the handle skips the row: `where`, `all`, `one`, `count`, `list`, `each`,
`explain` and `update`. Two other handles show the marked rows:

```ts
await tasks.withDeleted().where({ id: 1 }).one() // the row, marked or not
await tasks.deletedOnly().all() // only the marked rows
await tasks.where({ id: 1 }).restore() // clears deleted_at: the row is back
await tasks.deletedOnly().where('deleted_at < ?', monthAgo).purge() // deletes for good
```

```python
await tasks.with_deleted().where(id=1).one()  # the row, marked or not
await tasks.deleted_only().all()  # only the marked rows
await tasks.where(id=1).restore()  # clears deleted_at: the row is back
await tasks.deleted_only().where("deleted_at < ?", month_ago).purge()  # deletes for good
```

```go
row, found, err := tasks.WithDeleted().Where(sqldb.Eq{"id": 1}).One(ctx) // the row, marked or not
marked, err := tasks.DeletedOnly().All(ctx)                              // only the marked rows
_, err = tasks.Where(sqldb.Eq{"id": 1}).Restore(ctx)                     // clears deleted_at: the row is back
_, err = tasks.DeletedOnly().Where(sqldb.SQL("deleted_at < ?", monthAgo)).Purge(ctx) // deletes for good
```

```rust
tasks.with_deleted().filter(sql::eq("id", &1)).one()?; // the row, marked or not
tasks.deleted_only().all()?; // only the marked rows
tasks.filter(sql::eq("id", &1)).restore()?; // clears deleted_at: the row is back
tasks.deleted_only().filter(sql!("deleted_at < ?", month_ago)).purge()?; // deletes for good
```

- `restore` clears the mark on the marked rows that match the conditions,
  whichever handle you call it on.
- `purge` deletes rows from the file. On `deletedOnly()` it deletes the
  marked rows that match. On `withDeleted()` it deletes every row that
  matches, marked or not. On the plain handle it fails with an invalid error,
  so a purge that forgot `deletedOnly()` never removes live rows
  (contract SQL-22).
- `delete`, `restore` and `purge` need a condition, like `update` does.
- `insert` writes the deleted column as the row gives it.
- A join by the table's name reads marked rows too. Join the handle, and it
  skips them: `notes.join(tasks, 'tasks.id = notes.task')`.
- A marked row is still in the file and still uses its key, so an `insert`
  with the same key fails with a conflict error. An upsert whose key belongs
  to a marked row updates that row and clears its mark, so the task is back.
  To bring back a row by its key, upsert it.
- The time of the mark comes from the store's clock, in every language. A
  store opened on a test clock marks rows with the time the test set.

A handle with a deleted column never shows, counts or changes a marked row
unless you ask with `withDeleted()` or `deletedOnly()` (contract SQL-21).

## Seconds or milliseconds

The mark is in Unix milliseconds by default. If your schema keeps its times
in seconds, as SQLite's `unixepoch()` does, give the column with its unit:

```ts
const tasks = db.table<Task>('tasks', { deleted: { column: 'deleted_at', unit: 's' } })
```

```python
tasks = db.table("tasks", Task, deleted=sql.Mark("deleted_at", unit="s"))
```

```go
tasks := sqldb.OpenTable[Task](db, "tasks", sqldb.Deleted("deleted_at", sqldb.Seconds))
```

```rust
let tasks = db.table::<Task>("tasks").deleted(sql::Mark::seconds("deleted_at"));
```

The unit is `'s'` or `'ms'`. A column name alone, as in the examples above,
means milliseconds, so existing code keeps working. A mark in seconds is the
whole second the store's clock is in, the same number `unixepoch()` gives
(contract SQL-25). `restore` clears the mark whatever its unit. A condition
you write yourself compares plain numbers, so write it in the column's unit:
a purge of marks older than a day subtracts 86,400 from a time in seconds.

The unit is an option of the handle. It is not stored in the file, so every
handle on the table should name the same unit.

## Edits made from an old version

With a version column, every `update`, `delete`, `restore` and upsert
through the handle adds one to the row's version (contract SQL-24). You never
set the version yourself. An update or an upsert that sets the version column
fails with an invalid error. An `insert`, or the insert part of an upsert,
starts the row at version 0, whatever value the row gives for the column. So
your row type can include the version field to read it back.

`ifVersion` makes an update or a delete depend on the version you read:

- If every row that matches is at that version, the edit writes all of them.
- If any row that matches is at another version, the edit writes nothing and
  fails with a conflict error (`ConflictError` in Bun and Python,
  `tinystore.ErrConflict` in Go, `ErrorKind::Conflict` in Rust). The message
  says the version the row is at.
- If no row matches, the edit changes nothing and returns 0 rows changed. It
  is not a conflict.

The version check and the write are one statement, so an edit of several
rows writes all of them or none (contract SQL-23). When the edit changes
nothing, a second read finds out why, in the same transaction as the
statement. A handle from a transaction, `tx.table`, runs both in that
transaction. `ifVersion` on a table without a version column fails with an
invalid error. So does `ifVersion` on a delete when the table has no deleted
column.

A versioned edit still costs one statement. The second read runs only when
the edit changed no row. Outside a transaction, an edit with `ifVersion` runs
in its own transaction, which holds the writer for that moment. A copy of a
node in Rust has no writer, so it passes the statement on to the file's home,
like any other write. The read that tells a conflict apart from a missing row
then runs on the copy, once the copy has the home's commit.

## Clean up deleted rows on a schedule

The store does not purge old marked rows by itself, because it cannot know
your table's options while your program is not running. A schedule from the
[jobs engine](../jobs/schedules.md) does it in three lines:

```ts
store.schedule('purge-tasks', { cron: '10 3 * * *', timeZone: 'UTC' }, async run => {
	const monthAgo = run.at.getTime() - 30 * 24 * 60 * 60 * 1000
	await tasks.deletedOnly().where('deleted_at < ?', monthAgo).purge()
})
```

```python
async def purge_tasks(run: tinystore.Run) -> None:
    month_ago = int((run.at - timedelta(days=30)).timestamp() * 1000)
    await tasks.deleted_only().where("deleted_at < ?", month_ago).purge()


store.schedule("purge-tasks", purge_tasks, cron="10 3 * * *", time_zone="UTC")
```

```go
purging, err := jobs.OpenSchedule(store, "purge-tasks", jobs.Cron("10 3 * * *", "UTC"))
err = purging.Work(ctx, func(ctx context.Context, run *jobs.Run) error {
	monthAgo := run.At.AddDate(0, 0, -30).UnixMilli()
	_, err := tasks.DeletedOnly().Where(sqldb.SQL("deleted_at < ?", monthAgo)).Purge(ctx)
	return err
})
```

```rust
let app = db.clone();
let purging = store.schedule("purge-tasks").cron("10 3 * * *", "UTC").work(move |run| {
    let month_ago = run.at() - Duration::from_hours(30 * 24);
    let millis = month_ago.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
    let tasks = app.table::<Task>("tasks").deleted("deleted_at");
    tasks.deleted_only().filter(sql!("deleted_at < ?", millis)).purge().map(drop)
})?;
```

## Unique keys and deleted rows

A unique index ignores the mark. If `slug` is unique, a marked task still
uses its slug, and a new task with the same slug fails. Make the index
partial, so that it covers live rows only:

```sql
create unique index tasks_slug on tasks (slug) where deleted_at is null;
```

Then a restore can fail with a conflict if a live row took the slug in the
meantime.

## Keep a history of every version

A handle with a `version` can also keep each row as it was before an edit
changed it, in a second table. Use it for a task's or a page's past versions:
who changed what, and what it said before. A migration makes the table, with
every column of the first one, a `changed_at`, and the version as the last
column of its primary key:

```sql
-- 0002_tasks_history.sql
alter table tasks add column updated_by text;

create table tasks_history (
    id         integer not null,
    title      text not null,
    deleted_at integer,
    version    integer not null,
    updated_by text,
    changed_at integer not null,
    primary key (id, version)
) strict;
```

```ts
const tasks = db.table<Task>('tasks', {
	deleted: 'deleted_at',
	version: 'version',
	history: { table: 'tasks_history', keep: 50, merge: '10m', by: 'updated_by' },
})
await tasks.where({ id: 1 }).update({ title: 'Ship on Friday', updated_by: 'ann' })

const past = await tasks.history(1) // the newest first
// [{ row: { id: 1, title: 'Ship it', version: 0, … }, at: 2026-10-09T12:00:00.000Z }]
```

```python
tasks = db.table(
    "tasks",
    Task,
    deleted="deleted_at",
    version="version",
    history=sql.History("tasks_history", keep=50, merge="10m", by="updated_by"),
)
await tasks.where(id=1).update(title="Ship on Friday", updated_by="ann")

past = await tasks.history(1)  # the newest first
# [Past(row=Task(id=1, title='Ship it', version=0, …), at=datetime(2026, 10, 9, 12, 0, tzinfo=UTC))]
```

```go
tasks := sqldb.OpenTable[Task](db, "tasks", sqldb.Deleted("deleted_at"), sqldb.Version("version"),
	sqldb.History{Table: "tasks_history", Keep: 50, Merge: 10 * time.Minute, By: "updated_by"})
_, err := tasks.Where(sqldb.Eq{"id": 1}).Update(ctx, sqldb.Set{"title": "Ship on Friday", "updated_by": "ann"})

past, err := tasks.History(ctx, 1) // the newest first
// past[0].Row.Title == "Ship it", past[0].At
```

```rust
let tasks = db.table::<Task>("tasks").deleted("deleted_at").version("version").keep_history(
    History::table("tasks_history").keep(50).merge(Duration::from_mins(10)).by("updated_by"),
);
let edit = [("title", sql::value("Ship on Friday")), ("updated_by", sql::value("ann"))];
tasks.filter(sql::eq("id", &1)).update(edit)?;

let past = tasks.history(&1)?; // the newest first
// past[0].row.title == "Ship it", past[0].at
```

`history` takes the row's primary key, or the values of a key of several
columns in the key's order: `history(7, 'a')`, `history(7, "a")`,
`History(ctx, 7, "a")` or `history(&(7, "a"))`. Each entry is a whole old
row, its version among its columns, and `at`, when an edit replaced it by the
store's clock. The row as it is now is not in the list.

| Option  | Does                                                                                                                                          |
|---------|-----------------------------------------------------------------------------------------------------------------------------------------------|
| `table` | names the history's table                                                                                                                     |
| `keep`  | keeps this many past versions of a row, the newest; all of them when left out                                                                 |
| `merge` | an edit this soon after the row's newest entry adds none, so a person who saves every few seconds leaves one                                  |
| `by`    | names the column that says who made a version: edits merge only while it stays the same, and an update or an upsert that doesn't set it fails |

What each write keeps, in the same commit as the write itself (contract
SQL-29):

| Write                                                         | Its history                    |
|---------------------------------------------------------------|--------------------------------|
| an update, a delete that marks, a restore, an upsert's update | each row it changes, as it was |
| an insert, or a row that an upsert's condition left alone     | nothing                        |
| a delete for good: `purge`, or SQL's `delete`                 | goes with the row              |
| SQL by hand, a batch, a [mirror](mirror.md), a trigger        | each row it changes, as it was |

The last two rows of the table hold from the moment your program opens the
table with its `history` option until the store closes. They are about writes
of the same store: a program that writes the file beside it leaves no history.
Two things differ for a write that is not the handle's own:

- If it doesn't raise the version, TinyStore raises it, because each entry
  needs a version of its own. An edit with `ifVersion` therefore notices SQL
  by hand too.
- If it doesn't set the `by` column, nobody knows who made the change.
  TinyStore sets `by` to null, and the edit never merges into another one.
  If `by` is declared `not null`, it keeps the author from before.

Before 0.16, SQL by hand, a batch and a mirror left no history.

To take a row back to an old version, update it with that version's fields.
That is an edit like any other, so it adds an entry of its own. To take back
one change of several rows and keep what others did since, use
[undo](undo.md).

When a migration adds a column to `tasks`, add it to `tasks_history` in the
same migration. Until then every edit of the handle fails `invalid` and names
the missing column, so that no version is kept without it (contract SQL-31).

If you followed the recipe with a trigger that this page had before 0.15,
drop the trigger in a migration, and add to the history's table the columns
it lacks, `deleted_at` among them. The entries you have stay.

An edit with a history costs more than one without: SQLite copies each row it
changes, and the store reads both tables' columns before it writes.

## See also

- [Tables and queries](tables.md): the builder, its conditions, updates and
  deletes.
- [Migrations](migrations.md): where the table, the index and the trigger are
  declared.
- [Schedules and cron](../jobs/schedules.md): the schedule that purges.
