# kv, sql and schema

These commands look inside a store's data while its program runs: `kv` reads
a bucket, `sql` runs a query on a database, `schema` shows a database's
tables, and `search` lists the store's indexes. They read as
[every read](README.md#how-it-behaves) of the command line does, and write
only when told: `kv set`, `kv delete`, `sql --write` and `search drop`.
`migrate` applies a database's migrations from a shell.

## kv

```sh
tinystore kv ./data list sessions        # a bucket's keys and values
tinystore kv ./data list sessions 42     # one branch's
tinystore kv ./data get sessions 42      # one value
tinystore kv ./data get sessions 42 --json
tinystore kv ./data list drafts --database app   # a bucket kept in sql/app.db
```

```text
42  {"user":42}
```

```text
{"expires":1795021159722,"key":"42","value":{"user":42}}
```

`--json` gives each value with its key and expiry. An encrypted bucket's
values are read with the key the directory holds. A bucket the program opened
from a database, `db.bucket("drafts")`, lives in that database's file, and
`--database` names it, for `kv set` and `kv delete` too. A value written to an
encrypted bucket is written encrypted.

### Write a key

```sh
tinystore kv ./data set flags beta on --ttl 1h
tinystore kv ./data set counts hits 42 --as int
echo '{"theme": "dark"}' | tinystore kv ./data set settings 42 - --as json
tinystore kv ./data delete sessions 42
```

```text
set beta in bucket flags, expiring in 1h
deleted 42 from bucket sessions
```

- A value is text unless `--as int` or `--as json` says otherwise. Nothing is
  guessed from how it looks, so `02134` stays text.
- `-` reads the value from stdin, without the line end `echo` adds. Use it for
  JSON in Windows PowerShell 5.1, which drops the quotes inside an argument.
- `--ttl 1h` expires the key an hour from now.
- An encrypted bucket is written encrypted.
- A set or a delete sent twice leaves the same as once.

They write through a server, as [every write](README.md#who-writes) of the
command line does.

## sql

```sh
tinystore sql ./data shop "select id, email, plan from users"
tinystore sql ./data shop "select count(*) as n from users" --json
tinystore sql ./data shop "delete from users where id = 7" --preview
tinystore sql ./data shop "delete from users where id = 7" --write
```

```text
id  email            plan
1   ada@example.com  team
2   bob@example.com  pro
3   eve@example.com  free
```

- Without `--write`, a statement runs on a read-only connection: a write is
  refused, so a typo cannot change data.
- If a query returns no rows, it prints the header with the columns in the
  statement's order, and `no rows` under it. `--json` prints one line per
  row, so it prints nothing.
- `--write` lets it write. When no program holds the directory, it opens the
  store itself. When `tinystore serve` or an SDK's sidecar holds it, the
  statement goes through that server, once, since a statement sent again may
  write twice; there, a statement that gives rows back, a read or a
  `returning`, is refused. A program that opened the store `embedded` keeps
  its writer to itself: stop it, or write from it.
- `--preview` runs the statement, prints every row that it would change, and
  writes nothing, as [`db.preview`](../sql/undo.md#see-what-a-change-would-do)
  does. It runs where `--write` would, and a cascade's or a trigger's rows are
  in the list too.
- `--json` gives one document, the rows by their columns' names.

## schema

```sh
tinystore schema ./data          # the store's databases
tinystore schema ./data shop     # a database's tables, columns, indexes and logs
```

```text
CREATE TABLE users (id integer primary key, email text not null unique, plan text not null default 'free') strict;

CREATE TABLE orders (id integer primary key, user_id integer not null references users (id), total integer not null, …) strict;

CREATE INDEX orders_by_user on orders (user_id, id);

-- log activity, kept 30d

-- changes of orders, kept 7d
```

A [log](../sql/logs.md) and the [changes of a table](../sql/changes.md) are
comments, so the output stays valid SQL. With `--json` they have the types
`log` and `changes`.

## migrate

```sh
tinystore migrate ./data shop ./migrations
```

It applies the migrations the database has not applied, in one transaction,
and checks the applied ones as opening the database from a program does: see
[Migrations](../sql/migrations.md). No program may hold the directory
meanwhile, so run it in a deploy before the program starts.

```text
● shop  applied 0003_orders_note.sql, 0004_refunds.sql
  0003_orders_note.sql  2 ms
  0004_refunds.sql      1.4 s
```

`--json` prints the same as one JSON document. To know these times before the
deploy, run [rehearse](rehearse.md).

### Take it back

`--copies 2` keeps a copy of the database from before the migrations, as
[`migrationCopies`](../sql/migrations.md#go-back-after-a-deploy) does in a
program. `--take-back` takes the database back to the newest copy:

```sh
tinystore migrate ./data shop --take-back
```

```text
● shop  to go back to its copy of 2 Jan 10:14:03, 3h ago
  undone  0004_refunds.sql
  lost    everything written in it since
  orders  1204 rows now, 1180 rows then
take it back? [y/N]
```

It asks only in a terminal. A script adds `--yes`, and without it nothing
changes (contract CLI-19).

### Redo drafts

A draft, a migration named `….draft.sql`, applies in a transaction of its
own once the database is copied. When a draft changed after it ran,
`--redo-drafts` takes the database back to that copy, losing what was written
since, and applies the drafts again:

```sh
tinystore migrate ./data shop ./migrations --redo-drafts
```

```text
● shop  took back 0003_orders_note.draft.sql, applied 0003_orders_note.draft.sql
```

Never put `--redo-drafts` in a deploy: it is for a database you write in
development, as [A migration still being written](../sql/migrations.md#a-migration-still-being-written)
says.

## search

```sh
tinystore search list ./data
tinystore search drop ./data posts
```

```text
● ./data  1 index
  products  3 documents · never opened
```

`list` reads beside the program or server that holds the directory. `drop`
needs a directory that no program or server holds, as `migrate` does. While
one holds it, drop the index through it with `dropIndex`. An index no program
opens any more is kept until it is dropped, as
[Listing and dropping](../search/rebuilds.md#listing-and-dropping) explains.

`opened` is the last time a program opened the index. An index that the store
[rebuilt](../search/rebuilds.md) under the same name keeps that time, so the
open that started the rebuild still shows after it.

After an upgrade, the program applies search.db's new migrations when it first
opens an index. Until then, `list` from the new release fails and names the
step the file lacks:

```text
tinystore search: /srv/app/data/search.db: search: 0004_synonyms.sql is not applied yet: the program that holds the store applies it when it opens search, unless that program runs an older release: unavailable
```

Run `list` again once the program has opened an index. If the program still
runs the older release, use the command line of that release.

## See also

- [The command line](README.md).
- [AI agents](mcp.md): the same reads for an agent.
