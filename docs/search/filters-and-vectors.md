# Filters and vectors

Search filters documents with `where` before ranking, so other documents never crowd out matching hits. You can also search by embedding vectors with cosine similarity, or combine words and vectors in one query.

```ts
const products = store.index<Product>('products', {
	fields: { title: 3, body: 1 },
	filters: ['brand', 'price', 'tags', 'inStock'],
})

const { hits } = await products.search({
	text: 'running shoes',
	where: { brand: ['north', 'swift'], price: { gte: 50, lt: 150 }, inStock: true },
})
```

```python
products = store.index("products", Product, fields={"title": 3, "body": 1}, filters=["brand", "price", "tags", "in_stock"])

result = await products.search(
    "running shoes",
    where={"brand": ["north", "swift"], "price": {"gte": 50, "lt": 150}, "in_stock": True},
)
```

```go
products, err := search.OpenIndex[Product](store, "products",
	search.Fields{"title": 3, "body": 1}, search.Filters("brand", "price", "tags", "in_stock"))

result, err := products.Search(ctx, "running shoes", search.Where{
	"brand":    []string{"north", "swift"},
	"price":    search.Range{Gte: 50, Lt: 150},
	"in_stock": true,
})
```

```rust
let products = store
    .index::<Product>("products")
    .field("title", 3.0)
    .field("body", 1.0)
    .filters(["brand", "price", "tags", "in_stock"])
    .open()?;

let found = products
    .search("running shoes")
    .filter(is_in("brand", &["north", "swift"]))
    .filter(range("price", 50..150))
    .filter(eq("in_stock", &true))
    .run()?;
```

Declare filter fields when opening the index. Querying an undeclared field fails with `invalid`.

## Filter results before ranking

| Condition     | TypeScript and Python             | Go                                        | Rust                      |
|---------------|-----------------------------------|-------------------------------------------|---------------------------|
| Equal         | `{ brand: 'north' }`              | `Where{"brand": "north"}`                 | `eq("brand", "north")`    |
| One of a list | `{ brand: ['north', 'swift'] }`   | `Where{"brand": []string{…}}`             | `is_in("brand", &[…])`    |
| Range         | `{ price: { gte: 50, lt: 150 } }` | `Where{"price": Range{Gte: 50, Lt: 150}}` | `range("price", 50..150)` |
| Missing       | `{ deletedAt: null }`             | `Where{"deleted_at": nil}`                | `missing("deleted_at")`   |
| Any of        | `search.or({…}, {…})`             | `search.Or(Where{…}, Where{…})`           | `or([…])`                 |
| All of        | `search.and({…}, {…})`            | `search.And(…)`                           | `and([…])`                |

- Strings match exactly, including case. `"50"` does not match `50`.
- A list field passes if any element matches. An empty filter list `[]` matches nothing.
- `null` matches missing fields, `null`, and empty lists. In Rust, `eq(field, &None)` fails with `invalid`. Use `missing(field)` instead.
- Ranges apply only to numbers (`gt`, `gte`, `lt`, `lte`). A filter alone without text or a vector returns nothing.

For a [table index](tables-many-and-rebuilds.md#follow-a-sql-table), you can pass a read-only single-column SQL query where a list goes:

```ts
const mine = sql`select user_id from course_members where course_id = ${courseId}`
const found = await users.search({ text: 'ива', prefix: true, where: { id: mine }, limit: 20 })
```

```python
mine = sql("select user_id from course_members where course_id = ?", course_id)
found = await users.search("ива", prefix=True, where={"id": mine}, limit=20)
```

```go
mine := sqldb.SQL("select user_id from course_members where course_id = ?", courseID)
found, err := users.Search(ctx, "ива", search.Prefix(), search.Where{"id": mine}, search.Limit(20))
```

```rust
let mine = sql!("select user_id from course_members where course_id = ?", course_id);
let found = users.search("ива").prefix().filter(is_in("id", mine)).limit(20).run()?;
```

The query runs in the same snapshot as the search. Its rows use store memory instead of the list-value limit. On the table's key column, no filter declaration is needed.

## Search by vectors

TinyStore stores embedding vectors (lists of numbers representing text meaning) and ranks them by cosine similarity from −1 to 1.

```ts
const docs = store.index<Doc>('docs', { fields: ['title', 'text'], vectors: { dimensions: 1024 } })

await docs.set('d-1', { title: 'Bread at home', text: '…' }, { vector: await embed('Bread at home …') })
const { hits } = await docs.search({ vector: await embed('sourdough') })
```

```python
docs = store.index("docs", Doc, fields=["title", "text"], vectors=tinystore.Vectors(dimensions=1024))

await docs.set("d-1", Doc(title="Bread at home", text="…"), vector=await embed("Bread at home …"))
result = await docs.search(vector=await embed("sourdough"))
```

```go
docs, err := search.OpenIndex[Doc](store, "docs", search.FieldNames("title", "text"), search.Vectors{Dimensions: 1024})

err = docs.Set(ctx, "d-1", Doc{Title: "Bread at home", Text: "…"}, search.Vector(embed("Bread at home …")))
result, err := docs.SearchVector(ctx, embed("sourdough"))
```

```rust
let docs = store.index::<Doc>("docs").fields(["title", "text"]).vectors(1024).open()?;

docs.id("d-1").vector(&embed("Bread at home …")).set(&bread)?;
let found = docs.search_vector(&embed("sourdough")).run()?;
```

Every `set` on a vector index must pass a vector or explicitly pass no vector (`invalid` if omitted):

```ts
await docs.set('d-2', draft, { vector: null }) // embedded later, by a job
await docs.setMany([
	{ id: 'd-3', value: a, vector: va },
	{ id: 'd-4', value: b, vector: vb },
])
```

```python
await docs.set("d-2", draft, vector=None)  # embedded later, by a job
await docs.set_many([("d-3", a, va), ("d-4", b, vb)])
```

```go
err = docs.Set(ctx, "d-2", draft, search.NoVector()) // embedded later, by a job
err = docs.SetMany(ctx, []search.Doc[Doc]{{ID: "d-3", Value: a, Vector: va}, {ID: "d-4", Value: b, Vector: vb}})
```

```rust
docs.id("d-2").without_vector().set(&draft)?; // embedded later, by a job
docs.set_many([("d-3", &a, &va[..]), ("d-4", &b, &vb[..])])?;
```

Vectors must be finite, non-zero, and match `dimensions`. For a new model, open a new index name, backfill it, and switch. Do this even when the dimensions are the same. Then call `dropIndex` on the old one.

## Trade exactness for speed with `recall`

By default, vector search is exact: it scans compact one-byte codes to rule out candidates, then scores surviving vectors on full floats.

When exact scanning gets too slow, set `recall` to group vectors into clusters and search only the nearest ones:

```ts
const docs = store.index<Doc>('docs', { fields: ['title', 'text'], vectors: { dimensions: 1024, recall: 0.95 } })
```

```python
docs = store.index("docs", Doc, fields=["title", "text"], vectors=tinystore.Vectors(dimensions=1024, recall=0.95))
```

```go
docs, err := search.OpenIndex[Doc](store, "docs", search.FieldNames("title", "text"),
	search.Vectors{Dimensions: 1024, Recall: 0.95})
```

```rust
let docs = store.index::<Doc>("docs").fields(["title", "text"]).vectors(1024).recall(0.95).open()?;
```

- `recall: 0.95` targets about 95% of the exact top hits. Returned scores remain exact cosines.
- Clusters build in the background once the index holds 2,048 vectors. Until they are ready (or cannot meet `recall`), searches stay exact.
- Clusters use far less memory than graph indexes such as HNSW.

## Combine words and vectors

Pass both `text` and `vector` to match exact terms and meaning together.

```ts
const question = 'how do I keep a starter alive'
const { hits } = await docs.search({ text: question, vector: await embed(question) })
```

```python
question = "how do I keep a starter alive"
result = await docs.search(question, vector=await embed(question))
```

```go
question := "how do I keep a starter alive"
result, err := docs.Search(ctx, question, search.Vector(embed(question)))
```

```rust
let question = "how do I keep a starter alive";
let found = docs.search(question).vector(&embed(question)).run()?;
```

Each half returns its top 100 hits (or `offset + limit`, if larger), scaled from 0 to 1. The combined score is `(1 - w) * words + w * vectors`, where `w` is `vectorWeight` (0.5 by default).

```ts
await docs.search({ text: question, vector: q, hybrid: { vectorWeight: 0.8 } }) // lean on meaning
```

```python
await docs.search(question, vector=q, hybrid=tinystore.Hybrid(vector_weight=0.8))  # lean on meaning
```

```go
result, err = docs.Search(ctx, question, search.Vector(q), search.Hybrid{VectorWeight: 0.8}) // lean on meaning
```

```rust
let found = docs.search(question).vector(&q).vector_weight(0.8).run()?; // lean on meaning
```

Each hit includes `textScore` and `similarity` alongside `score`.

Use `minSimilarity` to ignore weak vector matches below a cosine floor (or drop them in vector-only search):

```ts
await docs.search({ text: question, vector: q, minSimilarity: 0.58 })
```

```python
await docs.search(question, vector=q, min_similarity=0.58)
```

```go
result, err = docs.Search(ctx, question, search.Vector(q), search.MinSimilarity(0.58))
```

```rust
let found = docs.search(question).vector(&q).min_similarity(0.58).run()?;
```

## Rerank word hits by vector

Set `rerank: true` to take the top 100 word hits and order them by cosine similarity alone. Documents without a vector rank last with score `-1`.

```ts
await docs.search({ text: 'jaguar', vector: await embed('jaguar the car'), hybrid: { rerank: true } })
```

```python
await docs.search("jaguar", vector=await embed("jaguar the car"), hybrid=tinystore.Hybrid(rerank=True))
```

```go
result, err = docs.Search(ctx, "jaguar", search.Vector(embed("jaguar the car")), search.Hybrid{Rerank: true})
```

```rust
let found = docs.search("jaguar").vector(&embed("jaguar the car")).rerank().run()?;
```

`rerank` requires both `text` and `vector`. It fails with `invalid` if combined with `vectorWeight` or `minSimilarity`.

| Goal                                    | Option                |
|-----------------------------------------|-----------------------|
| Balance exact terms and meaning         | Both, default (`0.5`) |
| Favor exact codes or names              | Lower `vectorWeight`  |
| Favor questions in natural language     | Higher `vectorWeight` |
| Require a word match, sorted by meaning | `rerank: true`        |

## Limits and defaults

| What                | Limit or default                     |
|---------------------|--------------------------------------|
| Filter conditions   | 8 per `where`                        |
| Filter list values  | 1,000 per `where`                    |
| Filter string value | 256 bytes                            |
| Vector dimensions   | 4,096 max (fixed when created)       |
| `recall`            | between 0 and 1 (exact by default)   |
| `vectorWeight`      | 0.5 default (0 = words, 1 = vectors) |

## See also

- [Search](README.md): indexing, BM25, typos, prefixes, synonyms, and snippets.
- [Tables, multi-index search, and rebuilds](tables-many-and-rebuilds.md): SQL table indexes and `store.search`.
- [Row visibility](../sql/visibility.md): restrict search hits with a viewer's SQL query.
- [API reference](../reference/api.md): every Search call in each language.
