# Forks

A fork is a full copy of a database under another name in the same store. You
use it to try something on real data, such as a large delete, a new index or
an import, and then you throw it away. Forks are part of the SQL engine.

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

The fork contains the database as it was at one moment. What you write to the
fork after that doesn't reach the database, and what the database gets doesn't
reach the fork (contract SQL-90).

## What a fork costs

A fork is a full copy. How long it takes depends on the disk, because some
file systems can let two files share the same blocks:

| File system                                    | `fork`                                                                  |
|------------------------------------------------|-------------------------------------------------------------------------|
| XFS and btrfs on Linux                         | at once, and the copy takes almost no disk until you change it          |
| a Dev Drive (ReFS) on Windows 11 24H2 or newer | the same, because Windows shares the blocks when it copies a file there |
| NTFS, ext4, and APFS on a Mac                  | one full write of the database's size                                   |

The database stays open for reads and writes during the copy. Only the moment
at which the copy begins holds other writes back.

`fork` needs as much free disk as the database takes, on every file system. If
that would leave less free disk than the store keeps, it fails with a limit
error before it writes anything. Shared blocks don't change this rule: each
page that you change later, in the fork or in the database, needs a block of
its own, so the two can need the full size in the end.

| What the database has                               | In the fork                                                        |
|-----------------------------------------------------|--------------------------------------------------------------------|
| tables, indexes and applied migrations              | copied                                                             |
| buckets, answers of `once`, logs and search indexes | copied, because they are in the same file                          |
| files, from `db.files`                              | linked where the disk supports hard links, so their bytes are free |
| files in [S3](../blobs/s3.md)                       | the fork reads the same objects, and it never deletes one          |
| jobs, from `db.queue`                               | copied, but no worker runs them, see below                         |
| events, from `db.events`                            | not copied: a stream belongs to the store, also through a fork     |

## Jobs in a fork

The jobs that were waiting in the database are now in the fork too. If both ran
them, a customer would get two emails. So a worker on a fork's queue takes no
job, and the log says so (contract SQL-92). When you want to test the workers
themselves, ask for it:

```ts
const trial = await db.fork('app-trial', { ttl: '2h', runJobs: true })
```

```python
trial = await db.fork("app-trial", ttl="2h", run_jobs=True)
```

```go
trial, err := db.Fork(ctx, "app-trial", sqldb.ForkOptions{TTL: 2 * time.Hour, RunJobs: true})
```

```rust
let trial = db.fork("app-trial").ttl(Duration::from_hours(2)).run_jobs(true).open()?;
```

## When a fork goes away

- `drop` removes the fork and its files at once. Every handle of it then fails
  with a closed error. `drop` on a database that isn't a fork fails with an
  invalid error and changes nothing (contract SQL-91).
- With `ttl`, the store removes the fork within a minute after that time, even
  if a program still uses it. If the store was closed at that time, the fork
  goes when a program next opens a database.
- Without `ttl`, the fork stays until you drop it.

After a restart, open the fork by its name. It is in `local/`, where no backup
looks, so say `backup: false`:

```ts
const trial = await store.database('app-trial', { backup: false })
```

```python
trial = await store.database("app-trial", backup=False)
```

```go
trial, err := sqldb.Open(ctx, store, "app-trial", sqldb.Backup(false))
```

```rust
let trial = store.database("app-trial").backup(false).open()?;
```

If the fork is gone by then, this call makes a new, empty database under that
name, as it does for any name.

## Keep what you tried

There is no merge. The database has moved on since the copy, and only you know
which of the two should win. Use one of these instead:

- Run the same statements on the database, in [a transaction](writes.md).
- Copy the rows you want with [a reader of both
  databases](several-databases.md), and write them with a batch.
- To see what one statement would change, you don't need a fork: use
  [`preview`](undo.md).
- To try new migrations, use [`tinystore rehearse`](../cli/rehearse.md), which
  also measures them.

## Limits and defaults

| What                                    | Limit                                                                |
|-----------------------------------------|----------------------------------------------------------------------|
| a fork's name                           | as a database's, and not in use: another is a conflict error         |
| backups                                 | none contains a fork, unless you fork with `backup: true`            |
| [nodes](../../handbook/nodes/copies.md) | a fork stays on the node that made it, and `backup: true` is refused |
| inside a transaction                    | refused, because the fork would wait for the transaction             |

## See also

- [Migrations](migrations.md#go-back-after-a-deploy): copies that an open
  keeps before it migrates.
- [Undo and preview](undo.md): one change taken back, without a copy.
- [Backup](../backup/README.md): a copy to keep.
