# Rows that somebody may see

A table of the SQL engine can have a rule that says which rows somebody may
see. You write the rule once, where the table opens. After that the table
reads nothing until you say who asks, so the query that forgets fails instead
of showing a closed page to everybody.

SQL that you write by hand is not rewritten. `db.all('select …')` runs exactly
as you wrote it and sees every row, and so does a batch, a
[mirror](mirror.md) and a live query of your own SQL. The rule belongs to the
table's handle and is not stored in the file, so `tinystore sql`, `tinystore
schema` and the MCP tools don't know it either.

In this example a page can be closed until a date, and editors see every page:

```ts
interface Viewer {
	editor: boolean
}

const pages = db.table<Page, Viewer>('pages', {
	deleted: 'deleted_at',
	visible: who => (who.editor ? sql`1` : sql`opens_at is null or opens_at <= ${Date.now()}`),
})

await pages.for(viewer).where({ book }).all() // what this viewer may see
await pages.unscoped().where({ book }).all() // every row: a job, an export
await pages.where({ book }).all() // does not compile, and is InvalidError in JavaScript
```

```python
@dataclass
class Viewer:
    editor: bool


def open_to(who: Viewer) -> tinystore.Condition:
    if who.editor:
        return sql("1")
    return sql("opens_at is null or opens_at <= ?", time.time_ns() // 1_000_000)


pages = db.table("pages", Page, deleted="deleted_at", visible=open_to)

await pages.for_(viewer).where(book=book).all()  # what this viewer may see
await pages.unscoped().where(book=book).all()  # every row: a job, an export
await pages.where(book=book).all()  # InvalidError: table pages: it is read for somebody, and nobody was named
```

```go
type Viewer struct{ Editor bool }

pages := sqldb.Visible(sqldb.OpenTable[Page](db, "pages", sqldb.Deleted("deleted_at")),
	func(who Viewer) sqldb.Condition {
		if who.Editor {
			return sqldb.SQL("1")
		}
		return sqldb.SQL("opens_at is null or opens_at <= ?", time.Now().UnixMilli())
	})

seen, err := pages.For(viewer).Where(sqldb.Eq{"book": book}).All(ctx) // what this viewer may see
all, err := pages.Unscoped().Where(sqldb.Eq{"book": book}).All(ctx)   // every row: a job, an export
// pages.Where(…) does not compile
```

```rust
struct Viewer {
    editor: bool,
}

let pages = db.table::<Page>("pages").deleted("deleted_at").visible(|who: &Viewer| match who.editor {
    true => sql!("1"),
    false => sql!("opens_at is null or opens_at <= ?", unix_millis(SystemTime::now())),
});

pages.for_viewer(&viewer).filter(sql::eq("book", &book)).all()?; // what this viewer may see
pages.unscoped().filter(sql::eq("book", &book)).all()?; // every row: a job, an export
// pages.filter(…) does not compile
```

Open the table with its rule in one place, and import that handle everywhere
else. A second handle that you open without the rule doesn't have it.

## Write the rule

The rule is a function. It gets whatever you pass as the viewer, and returns a
condition on the table's rows:

- A piece of SQL, or equal values, such as `{ shop: who.shop }`. In Rust, use
  `sql::eq`.
- `1` shows every row. You always say it. A rule that returns nothing, an empty
  object or an empty text fails with an invalid error, and never means
  "everything" (contract SQL-80).
- An `or` inside the rule can't make a query wider, because the rule always
  goes into the statement in parentheses of its own.
- Name the columns plainly: `opens_at`. In a subquery, name a column of the
  table by the table's own name, even if the handle has an alias:

```ts
visible: (who: Viewer) =>
	sql`exists (select 1 from members where members.book = pages.book and members.user = ${who.id})`
```

The rule runs once, when you call `for`. A handle that you keep for an hour
keeps the time of an hour ago, so call `for` in each request. It costs no query.

| What you write        | Bun and Node        | Python                   | Go                     | Rust                          |
|-----------------------|---------------------|--------------------------|------------------------|-------------------------------|
| the rule              | `visible: who => …` | `visible=rule`           | `sqldb.Visible(table)` | `.visible(rule)`, always last |
| for a viewer          | `pages.for(viewer)` | `pages.for_(viewer)`     | `pages.For(viewer)`    | `pages.for_viewer(&viewer)`   |
| every row             | `pages.unscoped()`  | `pages.unscoped()`       | `pages.Unscoped()`     | `pages.unscoped()`            |
| a call without either | does not compile    | `InvalidError` at a call | does not compile       | does not compile              |

## What the rule reaches

Every statement that the handle writes contains the rule (contract SQL-81):

- `all`, `one`, `scalar`, `count`, `list`, `each`, `explain`, and the sums and
  groups that you select.
- A [live query](live.md), `pages.for(viewer).where({ book }).live()`. A row
  that opens because time passes does not wake it, since nothing was written.
- An [include](include.md) of `pages.for(viewer)` in another table's query.
- A query inside your own SQL: `` sql`… where page in ${pages.for(viewer).select('id')}` ``.

A join takes the handle in place of the name:

```ts
await notes.join(pages.for(viewer), 'pages.id = notes.page').all()
await notes.join('pages', 'pages.id = notes.page').all() // InvalidError
```

```python
await notes.join(pages.for_(viewer), "pages.id = notes.page").all()
await notes.join("pages", "pages.id = notes.page").all()  # InvalidError
```

```go
rows, err := notes.Join(pages.For(viewer), "pages.id = notes.page").All(ctx)
rows, err = notes.Join("pages", "pages.id = notes.page").All(ctx) // tinystore.ErrInvalid
```

```rust
notes.join(&pages.for_viewer(&viewer), "pages.id = notes.page").all()?;
notes.join("pages", "pages.id = notes.page").all()?; // invalid
```

- A left join gives empty columns for a page that the viewer may not see, as
  for a page that doesn't exist.
- The join by name is refused from the moment your program opens the table with
  its rule. A name alone would read every row.
- For an alias, open the table as `'pages as p'`, with the same rule.
- The handle joins as a whole table. Put conditions on it into the query that
  joins it.
- A table with `deleted` and no rule joins the same way. By its handle the join
  skips deleted rows, and by its name it reads them too.

## What a viewer's writes change

A row that the viewer may not see is not there for their writes (contract
SQL-82):

| Write                                  | On a row that the viewer may not see                    |
|----------------------------------------|---------------------------------------------------------|
| `update`, `delete`, `restore`, `purge` | leaves it as it is, and counts 0 changes                |
| the same with `ifVersion`              | 0 changes, and no conflict: it is as if there is no row |
| `upsert` whose key that row holds      | leaves it, as when the upsert's own condition keeps it  |
| `insert` whose key that row holds      | fails with a conflict, because the key is taken         |

The rule is asked about the row as it was before the write, and not about what
the write makes of it. So a viewer can insert a row that they will not see
afterwards, such as an answer that only the teacher reads. The insert gives the
row back once, and the next query doesn't find it. In the same way, an update
can move a row out of its writer's sight. If a viewer must not write such rows,
check the values before the write.

A conflict on a taken key tells the viewer that a row with this key exists. Use
keys that say nothing, such as UUIDs, where that matters.

## Past versions

`pages.for(viewer).history(id)` reads the [past
versions](deleted-and-versions.md#keep-a-history-of-every-version) of a row
that the viewer may see now, and leaves out each version that they could not
have seen as it was (contract SQL-83). A page that opened today doesn't show
what its closed draft said. The rule of another person's page doesn't matter
here: each version is asked with its own values.

## Search

A [table's index](../search/table-index.md) doesn't know the rule. A search of
it finds every row, so give each search the viewer's query as a filter on the
key:

```ts
const found = await pagesSearch.search({ text, where: { id: pages.for(viewer).select('id') } })
```

```python
found = await pages_search.search(text, where={"id": pages.for_(viewer).select("id")})
```

```go
found, err := pagesSearch.Search(ctx, text, search.Where{"id": sqldb.Select[sqldb.Row](pages.For(viewer), "id")})
```

```rust
let found = pages_search.search(text).filter(is_in("id", &pages.for_viewer(&viewer).select::<i64>("id"))).run()?;
```

The query runs in the search's own snapshot. Its ids are held in the store's
memory while the search runs, so add the conditions you have, such as the book.

## Inside a transaction

Take the handle in, and it keeps its rule, its deleted column and its version.
`tx.table('pages')` opens a new handle, which has none of them:

```ts
await db.tx(async tx => {
	await tx.with(pages).for(viewer).where({ id }).update({ title })
})
```

```python
async def rename(tx: tinystore.SqlTx) -> None:
    await tx.with_(pages).for_(viewer).where(id=id).update(title=title)


await db.tx(rename)
```

```go
err := db.Tx(ctx, func(tx *sqldb.Tx) error {
	_, err := pages.In(tx).For(viewer).Where(sqldb.Eq{"id": id}).Update(ctx, sqldb.Set{"title": title})
	return err
})
```

```rust
db.tx(|tx| tx.with(&pages).for_viewer(&viewer).filter(sql::eq("id", &id)).update([("title", sql::value(title))]))?;
```

## A key for a cache

A PDF or a page of HTML that you build for one person must not be served to
another person who sees less. Put the tag of what this viewer sees into the
cache's key. It is the same text while the answer is the same, and another one
when a row appears, changes or goes:

```ts
const { rows, tag } = await pages.for(viewer).where({ book }).orderBy('id').live().read()
const pdf = await pdfs.getOrCreate(`book/${book}.pdf`, () => build(rows), { input: { tag } })
```

```python
seen = await pages.for_(viewer).where(book=book).order_by("id").live().read()
key = f"book/{book}/{seen.tag}"
```

```go
seen, err := pages.For(viewer).Where(sqldb.Eq{"book": book}).OrderBy("id", sqldb.Asc).Live().Read(ctx)
key := fmt.Sprintf("book/%d/%s", book, seen.Tag)
```

```rust
let seen = pages.for_viewer(&viewer).filter(sql::eq("book", &book)).order_by("id", Direction::Asc).live()?.read()?;
let key = format!("book/{book}/{}", seen.tag);
```

Two viewers who see the same rows get the same tag, so they share one PDF. If
the table has a [version column](deleted-and-versions.md), select `'id,
version'` for the key, and the rows' texts stay in the file. Order the query,
because the order of the rows is part of the tag.

## Why this design?

**Why a call without a viewer fails.** A default of "everything" is the leak
that the rule is there to prevent. A default of "nothing" hides the mistake in
an empty list. An error names the table and both ways to go on.

**Why the rule isn't in the file.** SQLite has no users, and the one who asks is
known only to your program. So another program that opens the same file reads
every row. This is a guard against forgetting, not against someone who has the
file.

## See also

- [Tables and queries](tables.md): the conditions and the joins of a query.
- [Deleted rows and versions](deleted-and-versions.md): the other columns that
  a handle manages.
- [Live queries](live.md): what a tag is, and how long it stands.
- [Files built on the first request](../blobs/get-or-create.md): `getOrCreate`,
  and the input that makes it build again.
