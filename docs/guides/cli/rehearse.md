# rehearse

`tinystore rehearse` runs a database's new migrations on a copy and tells you
what they would do. It answers three questions before a deploy: how long the
migrations block writes, which rows lose data, and whether the previous
version of your program can open the database afterwards.

```sh
tinystore rehearse backup.zip app ./migrations
tinystore rehearse ./data app ./migrations --max 5s --no-loss   # in CI: exits 1 when a rule is broken
```

```text
● app  95 MiB, 1 applied, 1 to apply

0002_drop.sql                            1.4 s
  alter table events drop column body    1.1 s  1000000 rows lose a value
  create index by_day on events (day)    310 ms  +14 MiB

holds the writer  1.5 s, and nothing else writes the database meanwhile
foreign keys      ok
the version before cannot open it after: 0002_drop.sql: it drops the column events.body
```

The first word is a backup's zip or a store's directory. A program can use the
store meanwhile: the command reads the database at one moment and doesn't
block its writes. It writes nothing to the store or to the backup, and it
removes its copy at the end (contract CLI-20).

## Read the report

| Line                      | What it tells you                                                                                         |
|---------------------------|-----------------------------------------------------------------------------------------------------------|
| a time                    | how long the statement ran on this machine, on a disk that may be faster than the server's                |
| `rows lose a value`       | rows whose value that is not null was deleted, overwritten or dropped with its column or table            |
| `+14 MiB`                 | how much the file grows                                                                                   |
| `the search index reads…` | the migration rebuilt the table, so its [index](../search/table-index.md) is built again at its next open |
| `holds the writer`        | how long all of them take together, with the commit: every other write waits that long                    |
| `the version before…`     | whether a rollback works, see [Go back after a deploy](../sql/migrations.md#go-back-after-a-deploy)       |

A table that a migration [rebuilds](../sql/migrations.md#rebuilding-a-table) is
compared row by row, by its primary key, with what it was. If the migration
copied everything, no row loses a value. A table without a primary key is
compared by its number of rows. Rows that a migration moves to a table with
another name count as lost, because the command can't know that they are the
same rows.

If a migration fails on the real data, the command says so in the same words
as an open would, and exits 1.

## Rules for CI

| Flag        | The command exits 1 when                         |
|-------------|--------------------------------------------------|
| `--max 5s`  | the migrations block writes for longer than that |
| `--no-loss` | a row loses a value that is not null             |
| neither     | a migration fails                                |

`--json` prints one JSON document with every number, for a script. A mistake in
the command line exits 2.

## Limits and defaults

The copy goes to the system's temporary folder. The command needs up to three
times the database's size there, and refuses to start with less. Set `TMPDIR`,
or `TEMP` on Windows, to use another folder. If you stop the command with
Ctrl-C, delete its folder `tinystore-rehearsal-…` yourself.

## See also

- [Migrations](../sql/migrations.md): how an open applies them.
- [types](types.md): checks your source's SQL against the migrations.
- [migrate](kv-sql-schema.md#migrate): applies them, and takes them back.
