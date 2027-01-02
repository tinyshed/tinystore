# History, undo, and forks

Mistakes happen in production databases, so TinyStore gives you four ways to recover. Hide deleted rows, keep old row versions, undo a transaction, or fork a database copy.

## Soft-delete rows and check versions

Add a nullable integer `deleted_at` column and an integer `version` column defaulting to `0`. `deleted` and `version` are handle features: raw SQL sees every row.

```sql
-- 0001_tasks.sql
create table tasks (
    id         integer primary key,
    title      text not null,
    deleted_at integer,
    version    integer not null default 0
) strict;
```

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

- `purge` requires `deletedOnly()` or `withDeleted()`. On `withDeleted()` it also deletes live rows that match. On a plain handle it fails with `invalid`.
- Marked rows keep their unique keys. Use a partial index (`where deleted_at is null`) to reuse keys, or upsert to restore a row.
- Deleted marks use Unix milliseconds from the store clock by default. Pass `{ column: 'deleted_at', unit: 's' }` for seconds.
- `insert` starts version at `0`. Every `update`, `delete`, `restore`, and upsert of an existing row raises it by `1`. An update that sets the version fails with `invalid`.
- With `ifVersion`, wrong versions fail with `conflict` and write nothing. Zero matching rows returns `0`, not `conflict`. On a Rust copy node, the write goes home. The conflict check runs on the copy after that commit arrives.
- TinyStore never purges old marked rows automatically. Run a schedule from [Schedules and alerts](../jobs/schedules-and-alerts.md) to purge them.

## Keep a row history

Create a history table with every column of the main table, `changed_at`, and `primary key (id, version)`. Open the table with `history` to save each row as it was before every change.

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

| Option  | Does                                                                |
|---------|---------------------------------------------------------------------|
| `table` | names the history table                                             |
| `keep`  | keeps this many newest past versions per row (all if omitted)       |
| `merge` | skips adding a version if the last entry is newer than this span    |
| `by`    | author column: merges only when unchanged, required on handle edits |

Once the table is opened with `history`, raw SQL, batches, mirrors, and triggers record history too. This lasts until the store closes. Another program that writes the file leaves no history. If they skip raising `version`, TinyStore raises it. Hard deletes (`purge` or SQL `delete`) remove the row's history. When a migration adds a column, add it to the history table in the same migration.

## Undo a transaction or preview changes

Mark a transaction with `undoable` to get a one-time undo id. Calling `undo` restores each column nobody changed since and reports conflicts in `skipped`.

```ts
const db = await store.database('app', { migrations: './migrations' })

const undo = await db.tx(async tx => {
	const undo = await tx.undoable('1h')
	await tx.exec`update tasks set status = 'done' where list = ${4}`
	return undo
})

const back = await db.undo(undo)
// { undone: 11, skipped: [{ table: 'tasks', key: 3, columns: ['status'] }], redo: '9f86d081…' }
```

```python
db = await store.database("app", migrations="./migrations")


async def finish(tx: tinystore.SqlTx) -> str:
    undo = await tx.undoable("1h")
    await tx.exec("update tasks set status = 'done' where list = ?", 4)
    return undo


undo = await db.tx(finish)

back = await db.undo(undo)
# Undone(undone=11, skipped=[Skipped("tasks", 3, ["status"])], redo="9f86d081…")
```

```go
db, err := sqldb.Open(ctx, store, "app", sqldb.Migrations(migrations))

var undo string
err = db.Tx(ctx, func(tx *sqldb.Tx) (err error) {
	if undo, err = tx.Undoable(ctx, time.Hour); err != nil {
		return err
	}
	_, err = tx.Exec(ctx, "update tasks set status = 'done' where list = ?", 4)
	return err
})

back, err := db.Undo(ctx, undo)
// back.Undone == 11, back.Skipped[0] == {Table: "tasks", Key: [3], Columns: ["status"]}, back.Redo
```

```rust
let db = store.database("app").migrations("migrations").open()?;

let undo = db.tx(|tx| -> tinystore::Result<String> {
    let undo = tx.undoable(Duration::from_hours(1))?;
    tx.exec(sql!("update tasks set status = 'done' where list = ?", 4))?;
    Ok(undo)
})?;

let back = db.undo(&undo)?;
// back.undone == 11, back.skipped[0].columns == ["status"], back.redo
```

- Only changes made after the `undoable` call can be undone, so call it first.
- Before you call `undo`, check that the person who sent the id may use it.
- Pass `ifUnchanged: true` (`undo_if_unchanged` in Rust) to undo everything or nothing. If any part cannot go back, it fails with `conflict`. The id stays usable.
- Each id works once. `undo` returns a `redo` id valid for the same duration. An expired id fails with `not found`.
- Your triggers run on undo, and version columns rise as on any edit.
- Schema changes and virtual tables are not tracked. `replace into` with a unique expression index fails in an undoable transaction.
- On a copy node, `undo` goes to the file's home. `undoable` and `preview` are transactions, so run them on the home node.

Use `preview` to run a transaction, inspect every row it would change (`op`, `before`, `after`), and roll everything back.

```ts
const { value, changes } = await db.preview(async tx => {
	await tx.exec`update tasks set status = 'done' where list = ${4}`
	return 'finished list 4'
})
// changes: [{ table: 'tasks', key: 3, op: 'update', before: { status: 'open' }, after: { status: 'done' } }, …]
```

```python
preview = await db.preview(lambda tx: tx.exec("update tasks set status = 'done' where list = ?", 4))
# preview.changes[0] == RowChange("tasks", 3, "update", {"status": "open"}, {"status": "done"})
```

```go
changes, err := db.Preview(ctx, func(tx *sqldb.Tx) error {
	_, err := tx.Exec(ctx, "update tasks set status = 'done' where list = ?", 4)
	return err
})
// changes[0]: {Table: "tasks", Key: [3], Op: "update", Before: {"status": "open"}, After: {"status": "done"}}
```

```rust
let preview = db.preview(|tx| tx.exec(sql!("update tasks set status = 'done' where list = ?", 4)))?;
for change in &preview.changes {
    println!("{} {}: {:?}", change.op.name(), change.table, change.after);
}
```

`tx.with` writes roll back too. External side effects like emails still run. From the CLI, pass `--preview` to `tinystore sql`.

## Copy a database with fork

A fork is a separate copy in `local/`. Use it to test risky deletes, imports, or indexes without touching live data.

```ts
const db = await store.database('app', { migrations: './migrations' })

const trial = await db.fork('app-trial', { ttl: '2h' })
await trial.exec`delete from orders where paid = 0`
const left = await trial.scalar<number>`select count(*) from orders` // the fork's rows
await trial.drop()
```

```python
db = await store.database("app", migrations="./migrations")

trial = await db.fork("app-trial", ttl="2h")
await trial.exec("delete from orders where paid = 0")
left = await trial.scalar(int, "select count(*) from orders")  # the fork's rows
await trial.drop()
```

```go
db, err := sqldb.Open(ctx, store, "app", sqldb.Migrations(migrations))

trial, err := db.Fork(ctx, "app-trial", sqldb.ForkOptions{TTL: 2 * time.Hour})
_, err = trial.Exec(ctx, "delete from orders where paid = 0")
left, err := sqldb.Scalar[int64](ctx, trial, "select count(*) from orders") // the fork's rows
err = trial.Drop(ctx)
```

```rust
let db = store.database("app").migrations("migrations").open()?;

let trial = db.fork("app-trial").ttl(Duration::from_hours(2)).open()?;
trial.exec("delete from orders where paid = 0")?;
let left: i64 = trial.scalar("select count(*) from orders")?; // the fork's rows
trial.drop()?;
```

| File system                                  | Copy cost                                 |
|----------------------------------------------|-------------------------------------------|
| XFS, btrfs (Linux), Dev Drive ReFS (Windows) | instant copy, shares blocks until changed |
| NTFS, ext4, APFS                             | full write of the database size           |

- `fork` requires as much free disk as the database size on every file system.
- Tables, buckets, `once`, logs, and search indexes copy. `db.files` hard-link where supported. `db.events` are not copied: events you append through a fork reach the live stream.
- Workers on a fork's queue run no jobs, copied or new, unless you pass `runJobs: true`.
- `drop` removes a fork immediately, and fails with `invalid` on a non-fork database. A fork with `ttl` drops within a minute after expiry.
- To reopen a fork after restart, pass `backup: false`. There is no merge back into the source database.

## Limits and defaults

| What                  | Limit or default                                       |
|-----------------------|--------------------------------------------------------|
| `deleted` unit        | Unix milliseconds (`'ms'`), or `'s'`                   |
| `undoable` retention  | required, greater than zero, no default                |
| Undo and preview hold | store memory budget (fails `limit` past it)            |
| Fork inside `tx`      | refused                                                |
| Fork on a node        | stays on the node that made it, `backup: true` refused |

## See also

- [Tables and queries](tables.md): the query builder and conditions.
- [Migrations](migrations.md): `tinystore rehearse` and rollback copies.
- [CLI](../operate/cli.md): `tinystore sql --preview`.
- [Schedules and alerts](../jobs/schedules-and-alerts.md): purge soft-deleted rows on a timer.
