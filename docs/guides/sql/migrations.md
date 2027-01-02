# Migrations

A database's schema is a folder of `.sql` files, one change each. Opening the
database applies the ones its file has not applied yet and checks the ones it
has, so a program that starts has the schema its code expects, or it does not
start.

```text
migrations/
  0001_users.sql
  0002_orders.sql
  0003_orders_by_user.sql
```

```ts
const db = await store.database('shop', { migrations: `${import.meta.dirname}/migrations` })
```

```python
db = await store.database("shop", migrations=Path(__file__).parent / "migrations")
```

```go
db, err := sqldb.Open(ctx, store, "shop", sqldb.Migrations(os.DirFS("migrations")))
```

```rust
let db = store.database("shop").migrations("migrations").open()?;
```

## A migration file

```sql title="migrations/0002_orders.sql"
create table orders (
    id         integer primary key,
    user_id    integer not null references users (id),
    total      integer not null,
    status     text not null check (status in ('pending', 'paid', 'refunded')),
    created_at integer not null
) strict;

create index orders_by_user on orders (user_id, id);
```

A file is plain SQLite: any number of statements, run in order. The name
starts with its number, and the number decides the order: `0002_orders.sql`
runs after `0001_users.sql`, whatever the rest of the name says. The numbers
count from `0001` without a gap, and a name without one, `0001.sql`, is
refused.

## What opening does

| The file has                                          | Opening                                                                                 |
|-------------------------------------------------------|-----------------------------------------------------------------------------------------|
| no migrations applied                                 | applies them all                                                                        |
| `0001` and `0002`, the folder has `0001`–`0003`       | applies `0003`                                                                          |
| every one applied, unchanged                          | checks them and opens                                                                   |
| `0001` applied, the file since edited                 | fails: `0001_users.sql changed after it was applied`                                    |
| an applied one renamed, deleted or put before another | fails, naming it                                                                        |
| more migrations than the folder                       | fails, unless each of them is [additive](#a-migration-the-version-before-can-live-with) |
| a draft applied, the file since edited                | fails, naming the command that applies it again                                         |
| a draft applied, renamed without `.draft`             | records the new name and removes the copy                                               |

The file keeps the name and the text of each migration it applied, in
`_tinystore_migrations`, and each open compares them with the folder's. Line
endings do not count as an edit. A folder checked out on Windows with
`\r\n` at the end of each line, for example by Git's `core.autocrlf`, opens a
file whose migrations were applied from the same files with `\n`.

The migrations that run at one open run in one transaction: the file has the
old schema or the whole new one, never half (contract SQL-03). Drafts, below,
run in a second one once the database is copied. A statement
that fails names its file and stops the open:

```text
sql shop: …/sql/shop.db: migrations: 0004_refunds.sql: its statements: invalid: no such table: refund
```

## Change a schema

Add the next file. Never edit one that has run:

```sql title="migrations/0003_orders_note.sql"
alter table orders add column note text;
```

There are no "down" migrations. To undo a change, write the next migration
that undoes it, or [go back to a copy](#go-back-after-a-deploy). During development, before anything is deployed, deleting
the database's file and starting again is the fastest undo, or write the
migration as a draft.

## A migration still being written

A migration you are still writing is a draft: add `.draft` to its name.

```sql title="migrations/0003_orders_note.draft.sql"
alter table orders add column note text;
```

A draft applies like any other migration, with two differences. Before the
first draft applies, the store copies the database to
`sql/<name>.before-drafts`. And if a draft changes after it ran, the open
fails and names the command that applies it again:

```text
sql shop: …/sql/shop.db: migrations: the draft 0003_orders_note.draft.sql changed after it was applied: `tinystore migrate ./data shop ./migrations --redo-drafts` takes the database back to its copy from before its drafts and applies them again, losing what was written since
```

Stop the program and run it:

```sh
tinystore migrate ./data shop ./migrations --redo-drafts
```

```text
● shop  took back 0003_orders_note.draft.sql, applied 0003_orders_note.draft.sql
```

The database is back to what it held before its first draft, with every
draft applied again as it reads now. Rows written after the drafts are
gone, and so is anything else the database's file holds, such as a bucket,
a queue or an index opened from it. The bytes of its files, `db.files`, stay
as they are. A program that gives its migrations as files rather than a
folder sees `<migrations>` in the command: give the folder they come from.

To ship a draft, drop `.draft` from its name and leave its text as it is.
The next open records the new name and removes the copy, and from then on
the migration is checked like any other:

```text
● shop  shipped 0003_orders_note.sql
```

- Drafts come after every migration that shipped: `0004_refunds.sql` after
  `0003_orders_note.draft.sql` is refused, since taking the draft back would
  take it back too.
- The store never takes a draft back on its own: an edited draft only stops
  the open (contract SQL-12). A draft that reaches production by mistake
  costs a refused open, never the data written since.
- A database that a node keeps for [replication](../../handbook/nodes/copies.md)
  takes no draft, since its copies could not follow it back.

## Rebuilding a table

SQLite's `alter table` adds, renames and drops columns. Anything else, a new
`check`, another type or another key, is a new table, copied:

```sql title="migrations/0004_orders_currency.sql"
create table orders_new (
    id         integer primary key,
    user_id    integer not null references users (id),
    total      integer not null,
    currency   text not null default 'EUR',
    status     text not null check (status in ('pending', 'paid', 'refunded')),
    created_at integer not null
) strict;

insert into orders_new (id, user_id, total, status, created_at)
    select id, user_id, total, status, created_at from orders;
drop table orders;
alter table orders_new rename to orders;
create index orders_by_user on orders (user_id, id);
```

Foreign keys are off while migrations run, so that dropping `orders` does not
cascade into the rows that point at it. They are checked once the migrations
end: a migration that leaves a row without its parent is refused, and
nothing it did is kept (contract SQL-04). Outside migrations, foreign keys are
always on.

## What a migration may not do

A migration runs on the database's one writer, so it may not change that
connection for everyone after it (contract SQL-02):

| Refused                                 | Why                                                                                |
|-----------------------------------------|------------------------------------------------------------------------------------|
| `pragma foreign_keys = on`, any setting | it would stay set on the writer every write shares                                 |
| `begin`, `commit`, `savepoint`          | the migrations already run in one transaction                                      |
| `attach database`                       | a database is one file; [a reader](several-databases.md) joins several             |
| `create temp table`, a temporary object | it would stay on the writer, and later writes to its name would never reach a file |

A pragma that only reads, `pragma table_info(orders)`, is allowed.

## Migrations in the binary

A program shipped as one file carries its migrations inside it:

```ts
import users from './migrations/0001_users.sql' with { type: 'text' }
import orders from './migrations/0002_orders.sql' with { type: 'text' }

const db = await store.database('shop', {
	migrations: { '0001_users.sql': users, '0002_orders.sql': orders },
})
```

```python
from importlib.resources import files

folder = files("shop") / "migrations"
db = await store.database("shop", migrations={f.name: f.read_text() for f in folder.iterdir() if f.name.endswith(".sql")})
```

```go
//go:embed migrations/*.sql
var migrations embed.FS

dir, err := fs.Sub(migrations, "migrations")
db, err := sqldb.Open(ctx, store, "shop", sqldb.Migrations(dir))
```

```rust
let db = store
    .database("shop")
    .migrations([
        ("0001_users.sql", include_str!("../migrations/0001_users.sql")),
        ("0002_orders.sql", include_str!("../migrations/0002_orders.sql")),
    ])
    .open()?;
```

A name given in code may leave `.sql` out: `0001_users` is the same migration
as the file `0001_users.sql`.

## Several programs, one database

Every program that opens a database passes its migrations, and each open
checks them, so two versions of a program cannot disagree about a schema in
silence. During a rolling deploy:

- The new version opens first, applies `0005`, and works.
- An old version that opens the file later fails at start: the file has a
  migration it does not know. Stop the old versions before the new one
  starts, or make `0005` an
  [additive migration](#a-migration-the-version-before-can-live-with).

`tinystore migrate <dir> <db> <migrations>` applies a folder from a deploy,
before the program starts: no program may hold the directory meanwhile. See
[migrate](../cli/kv-sql-schema.md#migrate).

## A migration the version before can live with

Some changes don't disturb a program that doesn't know them, such as a new
table or a new column that may be null. Say so in the file's first lines:

```sql title="migrations/0005_week.sql"
-- additive
alter table orders add column week integer;
```

A program that has only `0001` to `0004` now opens the file, with one warning
in the log. This works as long as every migration that it lacks is marked
(contract SQL-96). So a rolling deploy can overlap, and a rollback starts.

You can't mark a migration by mistake. When the migration runs, the store
checks what it did, and refuses the mark if the program before would notice
(contract SQL-95):

| The mark stands on                                                   | The mark is refused on                                                |
|----------------------------------------------------------------------|-----------------------------------------------------------------------|
| a new table, view or index                                           | anything dropped, renamed or changed                                  |
| a new column that may be null, or that has a default                 | a new column that is `not null` without a default                     |
| an `update` of the new column                                        | an `update` of an old column, or a `delete` of old rows               |
| a new table with a foreign key and `on delete cascade` or `set null` | a new table whose foreign key would block a `delete` in an old table  |
|                                                                      | a new unique index on an old table, or a trigger that raises an error |

```text
sql shop: …/sql/shop.db: migrations: 0005_week.sql: invalid: marked `-- additive`, and a program without it could not go on: it drops the column orders.note
Take the line `-- additive` off the migration, and deploy the program with it, so that no older one opens the database after.
(reason sql/not-additive)
```

- The old program still runs its own SQL. An `insert into orders values (…)`
  without column names fails once the table has one more column, so name the
  columns.
- If a table keeps [a history](deleted-and-versions.md), add the new column to
  the table and to its history in the same migration.
- The mark counts from the release that added it. An older TinyStore ignores
  it and refuses the file, and a migration that an older TinyStore applied is
  never treated as additive.
- The mark is part of the file's text. Don't add it to a migration that
  already ran.

## Go back after a deploy

When a migration isn't additive, the previous version of your program can't
open the database any more. To be able to go back, let the open keep a copy of
the database from before it migrates:

```ts
const db = await store.database('shop', { migrations: './migrations', migrationCopies: 2 })
```

```python
db = await store.database("shop", migrations="./migrations", migration_copies=2)
```

```go
db, err := sqldb.Open(ctx, store, "shop", sqldb.Migrations(migrations), sqldb.MigrationCopies(2))
```

```rust
let db = store.database("shop").migrations("migrations").migration_copies(2).open()?;
```

Before an open applies new migrations, it copies the database to
`sql/shop.before-0005`, and it keeps the newest two copies. To go back, stop
the program and run:

```sh
tinystore migrate ./data shop --take-back
```

The command first tells you what you lose: the migrations, and everything that
was written since the copy. Then it asks. Files from `db.files` come back with
the rows (contract SQL-94).

- Each copy is a full copy, and nothing else can write the database while it is
  made. [What a fork costs](fork.md#what-a-fork-costs) says on which disks that
  is immediate. If the disk has too little room, the open fails and applies
  nothing.
- A new database has nothing to copy, and an open without new migrations makes
  no copy.
- A database that a node keeps for
  [replication](../../handbook/nodes/copies.md) takes no `migrationCopies`,
  because its copies on other nodes can't follow it back.
- [`tinystore rehearse`](../cli/rehearse.md) tells you before the deploy
  whether you will need the copy.

## A migration that takes long

An open waits until the migrations have run, and so does everything that
waits for your program. When one runs longer than five seconds, the log says so
every five seconds, so that you can tell it from a program that hangs:

```text
sql shop: applying 0006_backfill.sql, 15 s so far: nothing else writes the database meanwhile
```

## Limits and defaults

| What                           | Limit                                                                                          |
|--------------------------------|------------------------------------------------------------------------------------------------|
| a database's name              | `[a-z0-9][a-z0-9_-]{0,63}`, its file `sql/<name>.db`                                           |
| copies from before a migration | none, unless `migrationCopies` says how many                                                   |
| a new database's name          | none Windows reads as a device: `con`, `prn`, `aux`, `nul`, `com0` to `com9`, `lpt0` to `lpt9` |
| the engine's own tables        | names that start with `_tinystore_`, beside yours                                              |

## See also

- [SQL](README.md): the engine's overview.
- [Writes and transactions](writes.md): what runs against the schema.
- [rehearse](../cli/rehearse.md): what new migrations would do to your data.
- [types](../cli/types.md): row types printed from these files, and your SQL
  checked against them.
- [Messages](../../handbook/chat/messages.md#the-schema) in the Handbook
  writes a chat's schema.
