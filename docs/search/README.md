# Search

The Search engine finds documents in `search.db` by words in any language, typos, keyboard layouts, prefixes, synonyms, or vectors. Word and vector searches are exact by default, and an index never lists its documents.

```ts
const articles = store.index<Article>('articles', { fields: { title: 2, body: 1 }, filters: ['authorId'] })

await articles.set('a-17', { title: 'Как испечь хлеб', body: '…', authorId: 42 })
const { hits, corrected } = await articles.search({ text: 'хлеба', where: { authorId: 42 } })
```

```python
articles = store.index("articles", Article, fields={"title": 2, "body": 1}, filters=["author_id"])

await articles.set("a-17", Article(title="Как испечь хлеб", body="…", author_id=42))
result = await articles.search(text="хлеба", where={"author_id": 42})
```

```go
articles, err := search.OpenIndex[Article](store, "articles",
	search.Fields{"title": 2, "body": 1}, search.Filters("author_id"))

err = articles.Set(ctx, "a-17", Article{Title: "Как испечь хлеб", Body: "…", AuthorID: 42})
result, err := articles.Search(ctx, "хлеба", search.Where{"author_id": 42})
```

```rust
let articles = store.index::<Article>("articles").field("title", 2.0).field("body", 1.0).filters(["author_id"]).open()?;

articles.set("a-17", &Article { title: "Как испечь хлеб".into(), body: "…".into(), author_id: 42 })?;
let result = articles.search("хлеба").filter(eq("author_id", &42)).run()?;
```

A search with no text and no vector returns nothing. To list and sort documents, keep them in a SQL table and attach a [table index](tables-many-and-rebuilds.md#follow-a-sql-table).

Change index options under the same name, never by versioning the name. Only a new vector model needs a new index name, even when its dimensions are the same.

## Index and read documents

Use `set` to replace a document, or `setMany` to commit up to 1,000 documents all or none.

```ts
await products.setMany([
	{ id: 'p-2', value: winterBoots },
	{ id: 'p-3', value: roadShoes },
])
await products.get('p-2') // the boots, as they were set
await products.delete('p-2') // true
```

```python
await products.set_many([("p-2", winter_boots), ("p-3", road_shoes)])
await products.get("p-2")  # the boots, as they were set
await products.delete("p-2")  # True
```

```go
err = products.SetMany(ctx, []search.Doc[Product]{{ID: "p-2", Value: winterBoots}, {ID: "p-3", Value: roadShoes}})
boots, found, err := products.Get(ctx, "p-2")
deleted, err := products.Delete(ctx, "p-2")
```

```rust
products.set_many([("p-2", &winter_boots), ("p-3", &road_shoes)])?;
let boots = products.get("p-2")?;
let deleted = products.delete("p-2")?;
```

Field paths support nesting (`author.name`) and string arrays. Numbers, booleans, and objects in text fields fail with `invalid`.

The next search finds every write immediately, and deleted documents never return. Ranking uses exact BM25 word-relevance scoring. Compare scores only within a single search.

Text needs no language setting:

| Step                    | What it does                                                           |
|-------------------------|------------------------------------------------------------------------|
| Normalise               | NFKC, lowercase, strip Latin accents, `ё` as `е`, full-width as narrow |
| Tokenise                | Unicode word rules for every script                                    |
| Cyrillic                | Index exact word and Russian stem (`хлеба` finds `хлеб`)               |
| English                 | Check exact word first, then other forms only if exact finds nothing   |
| Chinese, Japanese, Thai | Overlapping character pairs, no dictionary needed                      |

Ask for `total` to count matching documents across all pages (exact up to 10,000):

```ts
const teachers = await people.search({ text: 'иванов', where: { role: 'teacher' }, limit: 20, total: true })
teachers.total // { count: 340, atLeast: false }
```

```python
teachers = await people.search("иванов", where={"role": "teacher"}, limit=20, total=True)
teachers.total  # Total(count=340, at_least=False)
```

```go
teachers, err := people.Search(ctx, "иванов", search.Where{"role": "teacher"}, search.Limit(20), search.Total())
teachers.Total // &search.Counted{Count: 340, AtLeast: false}; nil without search.Total()
```

```rust
let teachers = people.search("иванов").filter(eq("role", "teacher")).limit(20).total().run()?;
teachers.total // Some(Total { count: 340, at_least: false })
```

`total` reads every document list for each matching word, so it costs more than a normal search. It fails with `invalid` on vector searches. `limit + offset` stops at 1,000.

## Fix typos

Words that match nothing are corrected to the nearest word in the same script. `corrected` returns what Search actually queried.

```ts
const { hits, corrected } = await products.search({ text: 'runing shoos' })
corrected // 'running shoes'
```

```python
result = await products.search("runing shoos")
result.corrected  # 'running shoes'
```

```go
result, err := products.Search(ctx, "runing shoos")
result.Corrected // "running shoes"
```

```rust
let found = products.search("runing shoos").run()?;
found.corrected // Some("running shoes")
```

| Word length       | Edits allowed (add, drop, change, or swap) |
|-------------------|--------------------------------------------|
| Up to 4 letters   | None (`cat` never becomes `car`)           |
| 5 to 8 letters    | 1 edit                                     |
| 9 letters or more | 2 edits                                    |

Exact matches and English word forms are never rewritten. A new word is searchable right away, and joins the typo and English-form dictionary within a minute.

For SKUs or codes, disable typos (and English word forms):

```ts
const parts = store.index<Part>('parts', { fields: ['sku', 'name'], typoTolerance: false })
```

```python
parts = store.index("parts", Part, fields=["sku", "name"], typo_tolerance=False)
```

```go
parts, err := search.OpenIndex[Part](store, "parts", search.FieldNames("sku", "name"), search.TypoTolerance(false))
```

```rust
let parts = store.index::<Part>("parts").fields(["sku", "name"]).typo_tolerance(false).open()?;
```

## Match as you type

Set `prefix: true` to match the last word while the user types it. A trailing space, punctuation, or a single letter stays a whole word.

```ts
const courses = store.index<{ name: string }>('courses', { fields: { name: 1 } })
await courses.setMany([
	{ id: 1, value: { name: 'Cryptographic methods of information security' } },
	{ id: 2, value: { name: 'Cryptanalysis' } },
	{ id: 3, value: { name: 'Cryptography' } },
	{ id: 4, value: { name: 'Foundations of cryptography' } },
])
const { hits } = await courses.search({ text: 'crypt', prefix: true })
hits.map(hit => hit.id) // ['2', '3', '4', '1']
```

```python
courses = store.index("courses", Course, fields={"name": 1})
await courses.set_many([("1", Course("Cryptographic methods of information security")), ("2", Course("Cryptanalysis"))])
result = await courses.search("crypt", prefix=True)
```

```go
courses, err := search.OpenIndex[Course](store, "courses", search.Fields{"name": 1})
result, err := courses.Search(ctx, "crypt", search.Prefix())
```

```rust
let courses = store.index::<Course>("courses").field("name", 1.0).open()?;
let found = courses.search("crypt").prefix().run()?;
```

Prefix matches weigh half their field weight and read up to the 64 most common matching words per field. If the last word begins no known word, typo correction runs on it as a whole word.

Use `prefix: 'every'` to match every word as a prefix (up to the first 8 words of 2+ letters):

```ts
await courses.setMany([
	{ id: 5, value: { name: 'Линейная алгебра' } },
	{ id: 6, value: { name: 'Алгоритмизация и программирование' } },
	{ id: 7, value: { name: 'Проектирование технологических линий' } },
])
const { hits } = await courses.search({ text: 'лин алг', prefix: 'every' })
hits.map(hit => hit.id) // ['5', '7', '6']
```

```python
await courses.set_many([
    ("5", Course("Линейная алгебра")),
    ("6", Course("Алгоритмизация и программирование")),
    ("7", Course("Проектирование технологических линий")),
])
result = await courses.search("лин алг", prefix="every")
```

```go
err = courses.SetMany(ctx, []search.Doc[Course]{
	{ID: "5", Value: Course{"Линейная алгебра"}},
	{ID: "6", Value: Course{"Алгоритмизация и программирование"}},
	{ID: "7", Value: Course{"Проектирование технологических линий"}},
})
result, err := courses.Search(ctx, "лин алг", search.PrefixEvery())
```

```rust
let found = courses.search("лин алг").prefix_every().run()?;
```

Documents matching every word rank ahead of partial matches.

## Handle keyboard layouts

Set `layouts: ['ru', 'en']` to catch words typed with the wrong keyboard layout (`rhbgnj` for `крипто`). Only `ru` (ЙЦУКЕН) and `en` (QWERTY) are supported.

```ts
const courses = store.index<{ name: string }>('courses', { fields: { name: 1 }, layouts: ['ru', 'en'] })
await courses.setMany([
	{ id: 1, value: { name: 'Криптографические методы защиты информации' } },
	{ id: 2, value: { name: 'Python для анализа данных' } },
	{ id: 3, value: { name: 'Линейная алгебра' } },
])
const { hits, corrected } = await courses.search({ text: 'rhbgnj', prefix: true })
hits.map(hit => hit.id) // ['1']
corrected // 'крипто'
```

```python
courses = store.index("courses", Course, fields={"name": 1}, layouts=["ru", "en"])
await courses.set_many([
    ("1", Course("Криптографические методы защиты информации")),
    ("2", Course("Python для анализа данных")),
    ("3", Course("Линейная алгебра")),
])
result = await courses.search("rhbgnj", prefix=True)
result.corrected  # 'крипто'
```

```go
courses, err := search.OpenIndex[Course](store, "courses", search.Fields{"name": 1}, search.Layouts("ru", "en"))
result, err := courses.Search(ctx, "rhbgnj", search.Prefix())
result.Corrected // "крипто"
```

```rust
let courses = store.index::<Course>("courses").field("name", 1.0).layouts(["ru", "en"]).open()?;
let found = courses.search("rhbgnj").prefix().run()?;
found.corrected // Some("крипто")
```

Words that match as typed are never switched. A layout reading is kept only when every word in that piece finds a match. Layouts run before typos and still work when `typoTolerance` is off.

## Add synonyms and aliases

Use `synonyms` for abbreviations that apply across the whole index, matched in both directions:

```ts
const catalog = store.index<{ name: string }>('catalog', {
	fields: { name: 4 },
	synonyms: { кмзи: 'криптографические методы защиты информации', ml: 'machine learning' },
})
await catalog.set('c-1', { name: 'Криптографические методы защиты информации' })
await catalog.set('c-2', { name: 'Экзамен по КМЗИ' })
const { hits } = await catalog.search('кмзи') // c-1 by its phrase, c-2 by the word itself
```

```python
catalog = store.index(
    "catalog",
    Course,
    fields={"name": 4},
    synonyms={"кмзи": "криптографические методы защиты информации", "ml": "machine learning"},
)
await catalog.set("c-1", Course("Криптографические методы защиты информации"))
await catalog.set("c-2", Course("Экзамен по КМЗИ"))
result = await catalog.search("кмзи")  # c-1 by its phrase, c-2 by the word itself
```

```go
catalog, err := search.OpenIndex[Course](store, "catalog", search.Fields{"name": 4},
	search.Synonyms{"кмзи": "криптографические методы защиты информации", "ml": "machine learning"})
err = catalog.Set(ctx, "c-1", Course{Name: "Криптографические методы защиты информации"})
err = catalog.Set(ctx, "c-2", Course{Name: "Экзамен по КМЗИ"})
result, err := catalog.Search(ctx, "кмзи") // c-1 by its phrase, c-2 by the word itself
```

```rust
let catalog = store
    .index::<Course>("catalog")
    .field("name", 4.0)
    .synonyms([("кмзи", "криптографические методы защиты информации"), ("ml", "machine learning")])
    .open()?;
catalog.set("c-1", &Course { name: "Криптографические методы защиты информации".into() })?;
catalog.set("c-2", &Course { name: "Экзамен по КМЗИ".into() })?;
let found = catalog.search("кмзи").run()?; // c-1 by its phrase, c-2 by the word itself
```

Both `synonyms` and `aliases` apply at write time, so searches pay no extra cost and field lengths stay unchanged. Changing `synonyms` rebuilds the index in the background.

Use `aliases` for codes that belong to one document. Setting a document replaces its aliases with no rebuild. A `set` without `aliases` removes them:

```ts
await catalog.set('c-1', { name: 'Криптографические методы защиты информации' }, { aliases: { кмзи: 'name' } })
await catalog.setMany([
	{ id: 'c-7', value: { name: 'Теория принятия решений' }, aliases: { тп: 'name' } },
	{ id: 'c-8', value: { name: 'Технологии программирования' }, aliases: { тп: 'name' } },
])
const { hits } = await catalog.search({ text: 'тп', matches: true }) // c-7 and c-8, each name marked whole
```

```python
from tinystore.search import Doc

await catalog.set("c-1", Course("Криптографические методы защиты информации"), aliases={"кмзи": "name"})
await catalog.set_many([
    Doc("c-7", Course("Теория принятия решений"), aliases={"тп": "name"}),
    Doc("c-8", Course("Технологии программирования"), aliases={"тп": "name"}),
])
result = await catalog.search("тп", matches=True)  # c-7 and c-8, each name marked whole
```

```go
err = catalog.Set(ctx, "c-1", Course{Name: "Криптографические методы защиты информации"},
	search.Aliases{"кмзи": "name"})
err = catalog.SetMany(ctx, []search.Doc[Course]{
	{ID: "c-7", Value: Course{Name: "Теория принятия решений"}, Aliases: search.Aliases{"тп": "name"}},
	{ID: "c-8", Value: Course{Name: "Технологии программирования"}, Aliases: search.Aliases{"тп": "name"}},
})
result, err := catalog.Search(ctx, "тп", search.Matches()) // c-7 and c-8, each name marked whole
```

```rust
use tinystore::search::Doc;

let kmzi = Course { name: "Криптографические методы защиты информации".into() };
catalog.id("c-1").aliases([("кмзи", "name")]).set(&kmzi)?;
let (decisions, programming) =
    (Course { name: "Теория принятия решений".into() }, Course { name: "Технологии программирования".into() });
catalog.set_many([
    Doc::new("c-7", &decisions).aliases([("тп", "name")]),
    Doc::new("c-8", &programming).aliases([("тп", "name")]),
])?;
let found = catalog.search("тп").matches().run()?; // c-7 and c-8, each name marked whole
```

Phrase words in `synonyms` must appear in order and next to each other. English words in a document's phrase must match exactly.

## Show matches and snippets

Ask for `matches` to highlight where words matched. Ask for `snippet` to cut a window around the first match in a field.

```ts
const found = await pages.search({ text: 'algebra', snippet: { field: 'plain', around: 60 } })
found.hits[0].snippet // { text: '…Then linear algebra took three weeks of…', marks: [{ start: 13, end: 20 }] }
```

```python
result = await pages.search("algebra", snippet={"field": "plain", "around": 60})
result.hits[0].snippet  # Snippet(text='…Then linear algebra took three weeks of…', marks=[Mark(start=13, end=20)])
```

```go
result, err := pages.Search(ctx, "algebra", search.Snippet("plain", 60))
result.Hits[0].Snippet // &{Text: "…Then linear algebra took three weeks of…", Marks: [{Start: 15, End: 22}]}
```

```rust
let found = pages.search("algebra").snippet("plain", 60).run()?;
let snippet = found.hits[0].snippet.as_ref().unwrap();
&snippet.text[snippet.marks[0].clone()] // "algebra"
```

Offsets count in each language's own string unit:

| Language     | `start` and `end` count |
|--------------|-------------------------|
| Bun and Node | UTF-16 code units       |
| Python       | code points             |
| Go and Rust  | UTF-8 bytes             |

- Search does not escape the text, so your users' HTML comes back as it is. Escape each piece after slicing, because escaping changes offsets.
- `matches` and `snippet` are independent. Ask for both if you need both.
- Overlapping ranges merge into one. Prefix matches highlight only the typed prefix.
- Vector-only searches mark nothing. Filters mark nothing.

## Limits and defaults

| What                   | Limit or default                   |
|------------------------|------------------------------------|
| Document size          | 1 MiB                              |
| `setMany`              | 1,000 documents, 16 MiB of JSON    |
| Search text            | 1 KiB, first 32 words              |
| Field weight           | above 0, up to 1,000               |
| `limit` + `offset`     | 1,000 (`limit` default 10)         |
| `total`                | exact up to 10,000                 |
| `synonyms` / `aliases` | 1,000 per index / 64 per document  |
| `snippet` `around`     | 1 to 1,000 characters (default 80) |

## See also

- [Filters and vectors](filters-and-vectors.md): narrow results with `where`, embeddings, and hybrid ranking.
- [Tables, multi-index search, and rebuilds](tables-many-and-rebuilds.md): SQL table indexes, `store.search`, and zero-downtime changes.
- [Limits and promises](../operate/limits-and-promises.md): every bound in TinyStore.
- [API reference](../reference/api.md): every Search call in each language.
