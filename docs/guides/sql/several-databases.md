# One read over several databases

Each database is a file of its own, with its own writer, so a statement of
`db` sees the tables of `db` alone. `store.reader` reads several databases in
one statement: a join of one application's enrolments with another's courses,
written in SQL rather than in a loop.

```ts
const lms = await store.database('lms', { migrations: lmsMigrations })
const university = await store.database('university')
const both = store.reader([lms, university])

const enrolled = await both.all<{ title: string; since: number }>`
	select c.title, e.created_at as since
	from lms.enrolments e
	join university.courses c on c.id = e.course_id
	where e.user_id = ${userId}
	order by since desc`
```

```python
lms = await store.database("lms", migrations=lms_migrations)
university = await store.database("university")
both = store.reader([lms, university])

enrolled = await both.all(
    Enrolled,
    """
    select c.title, e.created_at as since
    from lms.enrolments e
    join university.courses c on c.id = e.course_id
    where e.user_id = ?
    order by since desc
    """,
    user_id,
)
```

```go
lms, err := sqldb.Open(ctx, store, "lms", sqldb.Migrations(lmsMigrations))
university, err := sqldb.Open(ctx, store, "university")
both, err := sqldb.OpenReader(ctx, store, lms, university)

enrolled, err := sqldb.All[Enrolled](ctx, both, `
	select c.title, e.created_at as since
	from lms.enrolments e
	join university.courses c on c.id = e.course_id
	where e.user_id = ?
	order by since desc`, userID)
```

```rust
let lms = store.database("lms").migrations(lms_migrations).open()?;
let university = store.database("university").open()?;
let both = store.reader([&lms, &university])?;

let enrolled: Vec<Enrolled> = both.all(sql!(
    "select c.title, e.created_at as since
     from lms.enrolments e
     join university.courses c on c.id = e.course_id
     where e.user_id = ?
     order by since desc",
    user_id
))?;
```

Open the reader once, beside the databases. It takes up to ten, and its
`all`, `one`, `scalar`, `each`, `columns` and `describe` are the ones a
database has. Rust has no `columns`, as a database there has none.

## How a statement names a table

A table is named by its database and its own name, `lms.enrolments`. A
database's name that SQL would read as something else is quoted:
`"my-app".notes`, `"2024".orders`. A table named without a database is the
first database's that has one, in the order the reader was given them.

A database named `temp` can't be read beside others, because that is SQLite's
name for a connection's temporary tables.

## What it doesn't do

| It doesn't                  | Instead                                                                                               |
|-----------------------------|-------------------------------------------------------------------------------------------------------|
| write, `returning` or not   | write each database through its own handle; a write through the reader is `invalid`                   |
| join a transaction          | read each database through its own `tx`; the reader is `invalid` inside a transaction of one of them  |
| give one moment of them all | keep rows that must agree in one database                                                             |
| read `kv.db` or `jobs.db`   | keep a bucket or a queue [in the database](buckets-and-queues.md) and read its rows through its calls |

Each database is read as it stood when the statement first read it, and two
databases have no commit in common. A program that writes an order in one and
then its payment in the other may have a reader see the payment without the
order. A list on a page doesn't mind. A sum that must balance does.

A statement of the reader sees everything that each database committed before
it began, a migration among it (contract SQL-28).

## What it costs

The reader has connections of its own, one per processor core, but at least 4
and at most 16. They don't take a turn from the databases' readers and never
hold up a writer. One stays open, and the others close after a minute unused.
