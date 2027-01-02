# Tables, multi-index search, and rebuilds

An index opened from a database follows a SQL table and updates in the same commit as each row. Use `store.search` to query up to 32 indexes at once. Reopen an index with new settings to rebuild without downtime.

```ts
interface Article {
	id: number
	slug: string
	title: string
	body: string
	author_id: number
	published: number
}

const db = await store.database('blog', { migrations: `${import.meta.dirname}/migrations` })
const articles = db.searchIndex<Article>('articles_search', {
	table: 'articles',
	key: 'slug',
	fields: { title: 2, body: 1 },
	filters: ['author_id', 'published'],
	vectors: { column: 'embedding', dimensions: 1024 },
})
await articles.ready() // the rows the table already holds, read once

const { hits } = await articles.search({ text: 'хлеба', where: { author_id: 7, published: true } })
hits[0] // { id: 'bread', value: { id: 1, slug: 'bread', title: 'Как испечь хлеб', … }, score: … }
```

```python
db = await store.database("blog", migrations=Path(__file__).parent / "migrations")
articles = db.search_index(
    "articles_search", Article,
    table="articles",
    key="slug",
    fields={"title": 2, "body": 1},
    filters=["author_id", "published"],
    vectors=tinystore.Vectors(column="embedding", dimensions=1024),
)
await articles.ready()  # the rows the table already holds, read once

result = await articles.search("хлеба", where={"author_id": 7, "published": True})
```

```go
db, err := sqldb.Open(ctx, store, "blog", sqldb.Migrations(os.DirFS("migrations")))
articles, err := search.OpenIndex[Article](db, "articles_search",
	search.Table("articles"),
	search.Key("slug"),
	search.Fields{"title": 2, "body": 1},
	search.Filters("author_id", "published"),
	search.Vectors{Column: "embedding", Dimensions: 1024})
err = articles.Ready(ctx) // the rows the table already holds, read once

result, err := articles.Search(ctx, "хлеба", search.Where{"author_id": 7, "published": true})
```

```rust
let db = store.database("blog").migrations("migrations").open()?;
let articles = db
    .search_index::<Article>("articles_search")
    .table("articles")
    .key("slug")
    .field("title", 2.0)
    .field("body", 1.0)
    .filters(["author_id", "published"])
    .vectors("embedding", 1024)
    .open()?;
articles.ready()?; // the rows the table already holds, read once

let found = articles.search("хлеба").filter(eq("author_id", &7)).filter(eq("published", &true)).run()?;
```

Call `status()` once at startup after migrations so invalid table or key names fail before the first user query.

## Follow a SQL table

Triggers record changed row keys inside SQLite, and the commit updates the index before returning.

- The index does not know a table's `visible` or `deleted` rules. Filter each search, as [Row visibility](../sql/visibility.md) shows.
- A rollback changes neither table nor index. Writes from another tool sync on the next write or within a second.
- Exception: `replace` on a unique column other than the key fires no delete trigger. The next search skips the stale row, and maintenance removes it.
- Composite keys are supported (`key: ['space', 'n']`). Hit `id` becomes a JSON array such as `'["NW",6]'`.
- Store vectors in a `blob` column as little-endian 32-bit floats, or `null` for text-only rows.
- Hit rows load together against store memory, like `db.all`. Keep large blobs in another table.
- In Rust, `tx.with(&index)` searches uncommitted writes inside `db.tx`. Other SDKs search outside transactions.

```ts
const bytes = new Uint8Array(new Float32Array(vector).buffer)
await db.exec`update articles set embedding = ${bytes} where slug = ${slug}`
```

```python
await db.exec("update articles set embedding = ? where slug = ?", struct.pack(f"<{len(vector)}f", *vector), slug)
```

```go
bytes := make([]byte, 4*len(vector))
for i, f := range vector {
	binary.LittleEndian.PutUint32(bytes[4*i:], math.Float32bits(f))
}
_, err = db.Exec(ctx, `update articles set embedding = ? where slug = ?`, bytes, slug)
```

```rust
let bytes: Vec<u8> = vector.iter().flat_map(|f| f.to_le_bytes()).collect();
db.exec(sql!("update articles set embedding = ? where slug = ?", bytes, slug))?;
```

Dropping a table auto-drops its index on the next index open or drop. Call `db.dropSearchIndex` outside `db.tx` (it fails with `invalid` inside a transaction). Renaming a table outside the store breaks writes to that table until you drop the index.

## Query several indexes at once

`store.search` searches 1 to 32 indexes with one text and one round trip over the wire.

```ts
const courses = store.index<Course>('courses', { fields: { title: 2, summary: 1 } })
const pages = store.index<Page>('pages', { fields: { title: 2, plain: 1 }, filters: ['space_id'] })
const people = store.index<Person>('people', { fields: { name: 1 } })

const found = await store.search({
	text: 'algebra',
	in: [
		{ index: courses, boost: 2, limit: 5 },
		{ index: pages, where: { space_id: 7 }, limit: 5, snippet: { field: 'plain', around: 60 } },
		{ index: people, limit: 5 },
	],
})
found.groups // [{ index: 'courses', hits, more: true }, { index: 'pages', hits, more: false }, …]
found.merged // [{ index: 'courses', group: 0, hit }, { index: 'pages', group: 1, hit }, …]
```

```python
courses = store.index("courses", Course, fields={"title": 2, "summary": 1})
pages = store.index("pages", Page, fields={"title": 2, "plain": 1}, filters=["space_id"])
people = store.index("people", Person, fields={"name": 1})

found = await store.search(
    "algebra",
    among=[
        search.Among(courses, boost=2, limit=5),
        search.Among(pages, where={"space_id": 7}, limit=5, snippet={"field": "plain", "around": 60}),
        search.Among(people, limit=5),
    ],
)
found.groups  # [ManyGroup(index='courses', hits=[…], more=True, …), …]
found.merged  # [Merged(index='courses', group=0, hit=Hit(…)), …]
```

```go
courses, err := search.OpenIndex[Course](store, "courses", search.Fields{"title": 2, "summary": 1})
pages, err := search.OpenIndex[Page](store, "pages", search.Fields{"title": 2, "plain": 1}, search.Filters("space_id"))
people, err := search.OpenIndex[Person](store, "people", search.Fields{"name": 1})

found, err := search.Many(ctx, store, "algebra",
	search.Among(courses, search.Boost(2), search.Limit(5)),
	search.Among(pages, search.Where{"space_id": 7}, search.Limit(5), search.Snippet("plain", 60)),
	search.Among(people, search.Limit(5)))
found.Groups // [{Index: "courses", Hits: […], More: true}, …]
found.Merged // [{Index: "courses", Group: 0, Hit: &found.Groups[0].Hits[0]}, …]
```

```rust
use tinystore::search::eq;

let courses = store.index::<Course>("courses").field("title", 2.0).field("summary", 1.0).open()?;
let pages = store.index::<Page>("pages").field("title", 2.0).field("plain", 1.0).filters(["space_id"]).open()?;
let people = store.index::<Person>("people").field("name", 1.0).open()?;

let found = store
    .search("algebra")
    .among(&courses, |a| a.boost(2.0).limit(5))
    .among(&pages, |a| a.filter(eq("space_id", &7)).limit(5).snippet("plain", 60))
    .among(&people, |a| a.limit(5))
    .run()?;
found.groups[0].more // true: courses has more than five
found.merged[0].hit.id // the best of all three, by rank
```

- `groups` keeps your order, with exact `more` and per-index `corrected`. Hits are typed in Python and Go, and JSON in TypeScript and Rust.
- `merged` blends results by rank position (`boost / (60 + r)`), because raw scores cannot compare across indexes. `r` starts at 1 and includes `offset`.
- Each group allows `offset + limit` up to 1,000. You can include the same index twice with different filters.
- If one index fails, its group holds the error and the rest still return hits. The whole call fails only if every group fails or cancels.
- All `search.db` indexes read one shared snapshot. Table indexes read their own database's snapshot.

## Rebuild without downtime

Open an existing index with new settings under the same name. Opening and searching never wait. The index answers and takes writes while rebuilding, then switches in one commit.

```ts
// yesterday: { fields: { title: 2, body: 1 }, filters: ['brand'] }
const products = store.index<Product>('products', {
	fields: { title: 3, body: 1, brand: 1 },
	filters: ['brand', 'price'],
})
await products.status() // { state: 'rebuilding', done: 0.42 }
await products.ready() // once it serves brand's words and the price filter
```

```python
products = store.index("products", Product, fields={"title": 3, "body": 1, "brand": 1}, filters=["brand", "price"])
await products.status()  # IndexStatus(state='rebuilding', done=0.42)
await products.ready()
```

```go
products, err := search.OpenIndex[Product](store, "products",
	search.Fields{"title": 3, "body": 1, "brand": 1}, search.Filters("brand", "price"))
status, err := products.Status(ctx) // search.Status{State: search.Rebuilding, Done: 0.42}
err = products.Ready(ctx)
```

```rust
let products = store
    .index::<Product>("products")
    .field("title", 3.0)
    .field("body", 1.0)
    .field("brand", 1.0)
    .filters(["brand", "price"])
    .open()?;
products.status()?; // Status::Rebuilding { done: 0.42, error: None }
products.ready()?;
```

| Change                                        | What happens                                                 |
|-----------------------------------------------|--------------------------------------------------------------|
| Weight, `typoTolerance`, `hybrid`, `layouts`  | Instant, no rebuild.                                         |
| Remove field or filter                        | Instant from searches, old keys drop in background.          |
| Add field, filter, or `synonyms`              | Rebuilds in background (256 docs per commit), then switches. |
| Change table or key, or new Unicode version   | Rebuilds in background, then switches.                       |
| Add or remove `recall`                        | Builds or drops clusters in background, searches stay exact. |
| Add `vectors`                                 | Instant, existing docs have none until set again.            |
| Change vector dimensions, or remove `vectors` | Fails with `invalid`. Use a new index name for a new model.  |

Rebuilds resume after a restart. A bad document stops the rebuild (`status()` shows `failed` and `ready()` throws), leaving old settings active. Background maintenance errors (such as a full disk) appear in `status().error` in the owning process until a pass succeeds.

## Rebuild manually, list, and drop

Open with `rebuild: 'manual'` to reject rebuilding changes with `invalid` until you call `store.reindex` during off-hours:

```ts
const products = store.index<Product>('products', { fields, filters, rebuild: 'manual' })
// at night, from a job:
const rebuilt = await store.reindex<Product>('products', { fields: { title: 3, body: 1, brand: 1 }, filters })
await rebuilt.ready()
```

```python
products = store.index("products", Product, fields=fields, filters=filters, rebuild="manual")
# at night, from a job:
rebuilt = await store.reindex("products", Product, fields={"title": 3, "body": 1, "brand": 1}, filters=filters)
await rebuilt.ready()
```

```go
products, err := search.OpenIndex[Product](store, "products", fields, filters, search.Rebuild(search.Manual))
// at night, from a job: returns once the new settings serve
err = search.Reindex(ctx, store, "products", search.Fields{"title": 3, "body": 1, "brand": 1}, filters)
```

```rust
let products = store.index::<Product>("products").fields(["title", "body"]).rebuild(Rebuild::Manual).open()?;
// at night, from a job:
let rebuilt = store
    .index::<Product>("products")
    .field("title", 3.0)
    .field("body", 1.0)
    .field("brand", 1.0)
    .rebuild(Rebuild::Manual)
    .reindex()?;
rebuilt.ready()?;
```

List and drop unused indexes with `indexes` and `dropIndex`. Dropped rows clear in the background.

```ts
await store.indexes() // [{ name: 'products', documents: 3000, vectors: 0, opened: Date, status: { state: 'ready' } }]
await store.dropIndex('products') // true: dropped, its rows removed in the background
```

```python
await store.indexes()
await store.drop_index("products")
```

```go
indexes, err := search.List(ctx, store)
dropped, err := search.Drop(ctx, store, "products")
```

```rust
let indexes = tinystore::search::list(&store)?;
store.drop_index("products")?;
```

## Limits and defaults

| What                   | Limit or default                           |
|------------------------|--------------------------------------------|
| `store.search` count   | 1 to 32 indexes per call                   |
| Group `limit`+`offset` | 1,000 (`limit` default 10)                 |
| `boost`                | positive number (default 1)                |
| Rebuild batch size     | 256 documents per commit                   |
| Auto-renumber trigger  | IDs > 2× live docs and 4,096 (manual: 2³¹) |

## See also

- [Search](README.md): indexing, BM25, typos, prefixes, synonyms, and snippets.
- [Filters and vectors](filters-and-vectors.md): `where`, embeddings, and hybrid ranking.
- [SQL](../sql/README.md): databases, tables, and migrations.
- [API reference](../reference/api.md): every Search call in each language.
