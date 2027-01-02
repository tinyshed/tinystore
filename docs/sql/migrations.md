# Migrations

A database's schema is a folder of numbered `.sql` files. On open, TinyStore applies new files and checks applied ones so code matches the disk schema.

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

Files start at `0001` with no gaps, such as `0001_users.sql` and `0002_orders.sql`. Names without a description, like `0001.sql`, are refused.

## Add and check migration files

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

TinyStore saves each applied name and text in `_tinystore_migrations`. Line endings (`\r\n` vs `\n`) do not count as edits.

| Database state                          | Result on open                                 |
|-----------------------------------------|------------------------------------------------|
| no migrations applied                   | applies all files in one transaction           |
| missing newer files                     | applies the new files in one transaction       |
| applied file edited, renamed, or gone   | fails and names the file                       |
| database has more files than the folder | fails, unless each extra file is `-- additive` |
| draft edited after running              | fails and prints the `--redo-drafts` command   |

There are no down migrations. To change a schema, add the next file. Never edit a file that already ran. If a migration runs longer than 5 seconds, TinyStore logs progress every 5 seconds.

## Rebuild a table and avoid disallowed SQL

SQLite's `alter table` adds, renames, and drops columns. For a new `check`, type, or key, rebuild the table.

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

Foreign keys link a child row to a parent row. They turn off during migrations so `drop table` does not cascade. TinyStore checks foreign keys at the end and rolls everything back if any row has no parent. Outside migrations, foreign keys stay on.

| Refused in migrations           | Why                                          |
|---------------------------------|----------------------------------------------|
| `pragma` that changes a setting | it would stay set on the shared writer       |
| `begin`, `commit`, `savepoint`  | migrations already run in one transaction    |
| `attach database`               | use `store.reader` to join databases         |
| `create temp` objects           | they stay on the writer and never reach disk |

Read-only pragmas like `pragma table_info(orders)` are allowed.

## Edit drafts while building

Add `.draft` before `.sql` while you are still writing a migration, such as `0003_orders_note.draft.sql`. Before the first draft runs, TinyStore copies the database to `sql/<name>.before-drafts` so you can redo it later.

If you edit a draft after it ran, open fails instead of overwriting data. Stop your app and run:

```sh
tinystore migrate ./data shop ./migrations --redo-drafts
```

> [!WARNING]
> **`--redo-drafts` removes data written after the drafts**
> It restores `before-drafts` and reapplies the drafts. Rows, buckets, queues, and indexes written since are gone. `db.files` bytes stay.

- Drafts must come after every shipped migration.
- To ship a draft, remove `.draft` without changing the text. The next open records the new name and deletes the copy.
- Replicated databases refuse drafts because copies cannot roll back.

## Deploy with additive migrations or rollback copies

Mark safe migrations with `-- additive` on the first line. Older app versions can then keep opening the file during a rolling deploy.

```sql title="migrations/0005_week.sql"
-- additive
alter table orders add column week integer;
```

TinyStore checks what the migration actually did and refuses invalid marks.

| Allowed with `-- additive`                                   | Refused with `-- additive`                           |
|--------------------------------------------------------------|------------------------------------------------------|
| new table, view, or index                                    | dropping, renaming, or altering existing objects     |
| nullable column or column with a default                     | `not null` column without a default                  |
| updating the new column                                      | updating an old column or deleting old rows          |
| new table with `on delete cascade` or `set null` foreign key | new foreign key that blocks deletes in an old table  |
|                                                              | new unique index on an old table, or raising trigger |

- Name columns in old `insert` statements. `insert into orders values (…)` fails after a column is added.
- If a table keeps history, add the column to both tables in the same migration.
- Never add `-- additive` to a migration that already ran. It is part of the file text.

When a migration is not additive, keep rollback copies before applying new migrations.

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

Open saves `sql/shop.before-0005` before migrating and keeps the newest copies. To roll back, stop the app and run `tinystore migrate ./data shop --take-back`. It removes the new migrations and every write made since the copy. `db.files` bytes come back with the rows. Replicated databases refuse `migrationCopies`.

Run `tinystore rehearse` before deploying to test new migrations on a copy. Run `tinystore migrate <dir> <db> <migrations>` to apply migrations while no program holds the directory.

## Bundle migrations in your binary

Ship migrations inside a single executable by passing a map of names to SQL text.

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

Names passed in code may omit `.sql`.

## Limits and defaults

| What                   | Limit or default                                         |
|------------------------|----------------------------------------------------------|
| Database name          | `[a-z0-9][a-z0-9_-]{0,63}`                               |
| Reserved Windows names | `con`, `prn`, `aux`, `nul`, `com0`–`com9`, `lpt0`–`lpt9` |
| `migrationCopies`      | 0 (none kept)                                            |
| Internal tables        | prefixed with `_tinystore_`                              |
| Slow migration log     | every 5 seconds after the first 5 seconds                |

## See also

- [SQL](README.md): opening databases, writes, and errors.
- [History, undo, and forks](history-and-undo.md): copy costs for rollback copies.
- [CLI](../operate/cli.md): `tinystore migrate`, `rehearse`, and `types`.
- [Nodes](../operate/nodes.md): why replicated databases disallow drafts and rollback copies.
