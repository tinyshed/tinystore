# Row visibility

When each user may see only some rows, repeating the same `where` clause in every query is easy to forget. Attach `visible` to a table handle instead, so reads and writes refuse until you call `for` or `unscoped`.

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

> [!WARNING]
> **Raw SQL, CLI, and MCP bypass this rule**
> `visible` lives on the handle, not in the database file. `db.all`, batches, mirrors, `tinystore sql`, and MCP tools see every row. Open the table with its rule in one module and share that handle.

## Write the rule

- Return a SQL condition or equality map. Return `1` to allow every row.
- Returning nothing, an empty object, or empty text fails with `invalid`. It never means "all rows".
- `or` inside the rule cannot widen a query because TinyStore wraps the rule in parentheses.
- Call `for` once per request. A saved handle keeps the time from when `for` ran.
- In subqueries, qualify the outer column with the table's real name even if the handle uses an alias.

## Read and join through the handle

The rule applies to `all`, `one`, `scalar`, `count`, `list`, `each`, `explain`, live queries, and `include`. It also applies to a scoped query that you put inside your own SQL. A live query does not wake when time passes without a write.

Pass the scoped handle to `join`. Joining by table name fails with `invalid` once the table is opened with `visible`.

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

## Handle writes, history, and search

| Write                                  | On a row the viewer cannot see           |
|----------------------------------------|------------------------------------------|
| `update`, `delete`, `restore`, `purge` | leaves it unchanged, returns `0` changes |
| Same with `ifVersion`                  | returns `0` changes, no `conflict`       |
| `upsert` on that key                   | leaves it unchanged                      |
| `insert` on that key                   | fails with `conflict`                    |

The rule checks the row before the write, not after it. A viewer can insert or update a row out of their own sight. A `conflict` on `insert` reveals that the key exists, so use unguessable keys like UUIDs when that matters.

`pages.for(viewer).history(id)` reads a row the viewer may see now. It skips any past version the viewer could not have seen as it was. A table search index does not know the rule, so filter searches by the scoped key query.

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

## Keep the rule in transactions and caches

Pass the handle into `db.tx` with `tx.with`. Calling `tx.table('pages')` opens a fresh handle with no rule, no `deleted`, and no `version`.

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

Include a live query `tag` in cache keys so one viewer never receives another viewer's cached page or PDF. Do not use `serveStale` with such a `getOrCreate`: it can return another viewer's file.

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

## Limits and defaults

| Language  | Attach rule            | Scoped call            | Unscoped call missing    |
|-----------|------------------------|------------------------|--------------------------|
| Bun, Node | `visible: who => …`    | `pages.for(viewer)`    | compile / `InvalidError` |
| Python    | `visible=rule`         | `pages.for_(viewer)`   | `InvalidError` at call   |
| Go        | `sqldb.Visible(table)` | `pages.For(viewer)`    | does not compile         |
| Rust      | `.visible(rule)` last  | `pages.for_viewer(&v)` | does not compile         |

## See also

- [Tables and queries](tables.md): conditions, joins, and builder calls.
- [History, undo, and forks](history-and-undo.md): `deleted`, `version`, and `history`.
- [Live queries and logs](live-and-logs.md): how live query tags work.
- [Table indexes and rebuilds](../search/tables-many-and-rebuilds.md): filtering search indexes.
