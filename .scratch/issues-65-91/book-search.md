# Search, issues #65–#68: the API book

Draft, 19 November 2026, before the code and before the owner read it. Read
from `main` 42ae041d. Each change shows its call sites first, in TypeScript,
Python, Go and Rust. The facts under each were read from the code, and the
file and line are named.

| # | Change                                                   | Engines     | Wire | Cost, not measured        | Bug or feature                              |
|---|----------------------------------------------------------|-------------|------|---------------------------|---------------------------------------------|
| 1 | a `where` whose values are a statement's rows (#65)      | search, sql | yes  | 1 day, then 3–4 days      | feature; the error's wording is a small bug |
| 2 | a search's `total`, counted exactly up to 10,000 (#66)   | search      | yes  | 2–3 days                  | feature                                     |
| 3 | a table index keyed by several columns (#67)             | search      | yes  | 3–4 days                  | feature; the error's wording is a small bug |
| 4 | one name across changes: what exists, and two gaps (#68) | search      | no   | ½ day docs, then 3–4 days | mostly exists already; two features         |

Contracts taken, in order: SRCH-17 to SRCH-21.

## 1. A `where` whose values are a statement's rows (#65)

### What is true today

- The bound is real: `FILTER_VALUES` is 100 and `FILTER_CONDITIONS` is 8
  (`crates/tinystore/src/limits.rs:137,140`). A filter over them fails
  `limit` in `filter::asked` (`search/filter.rs:207-223`).
- The message is `a filter of 1 conditions and 101 values, past 8 and 100`
  (`filter.rs:211-214`). It names both bounds whichever one broke, so the
  reader cannot tell which. That is a small bug.
- The bounds are listed in `docs/handbook/production/limits.md:85,227`. The
  doc of `Where` and the filters guide don't mention them.
- What one value costs. For each value, `Reader::holding` (`filter.rs:429-441`)
  makes one point read of the key, then `docs_of` reads the index's list of
  segments again and one piece in each segment (`filter.rs:462-475`). It then
  joins the result into the running list with `union`, which copies the
  whole running list every time. With n values that is about n² copies. So
  raising the bound to 10,000 without changing this code costs about
  50 million copies and 10,000 × (2 + segments) statements in one search.
  That is a guess, not measured, but it is the wrong shape either way.
- A table index lives in the database's own file (`search/table_index.rs:1-3`),
  and its search reads one snapshot of that file. So a statement over the
  app's tables can run in the same read as the search and see the same
  moment. The app's own two-step version (read the ids, then pass them in)
  cannot promise that.
- For a table index, a row's key maps to its document through
  `_tinystore_search_docs_by_id`, a unique index on `(index_id, id)`
  (`migrations/0001_schema.sql:120`). So a `where` on the key column could
  skip the filter's postings altogether.

### The call sites

```ts
const mine = sql`select user_id from course_members where course_id in ${sql.list(courseIds)}`
const found = await users.search({ text: 'ива', prefix: true, where: { id: mine }, limit: 20 })
```

```python
mine = sql("select user_id from course_members where course_id in ?", sql.list(course_ids))
found = await users.search("ива", prefix=True, where={"id": mine}, limit=20)
```

```go
mine := sqldb.SQL("select user_id from course_members where course_id in ?", sqldb.List(courseIDs))
found, err := users.Search(ctx, "ива", search.Prefix(), search.Where{"id": mine}, search.Limit(20))
```

```rust
let mine = sql!("select user_id from course_members where course_id in ?", list(&course_ids));
let found = users.search("ива").prefix().filter(search::is_in("id", mine)).limit(20).run()?;
```

`found` is the same `Found` as before. The statement takes the place of a
list wherever a list goes, as SQL's `in (select …)` does.

### Semantics

- **Only for a table index.** On an index of documents it is `invalid`
  ("a where by a statement is a table index's: an index of documents has no
  tables"). search.db holds no tables of the app's.
- The statement gives one column. More columns, or a statement that writes,
  is `invalid`. It runs as a read of the database runs: `query_only`, under
  the authorizer that refuses attach, pragma and transactions
  (AGENTS.md, SQLite). Its rows are read in the search's snapshot. Inside
  `tx.with(&index)` it runs on the transaction's writer and sees the
  transaction's writes.
- **On the key column**, its values become documents through
  `_tinystore_search_docs_by_id` in one statement, using
  `json_each` as `sql::is_in` already does (`sql/pieces.rs:45-65`). The key
  does not have to be declared in `filters`.
- **On a filter column**, its values become the filter's terms as a list's
  values do (`filter.rs:283`). A real number goes through `term` like any
  other value.
- Its rows count against a bound of their own, `FILTER_ROWS`, 100,000 at a
  guess, and against the store's memory. Past either it is `limit`, never a
  shorter set. They don't count against `FILTER_VALUES`.
- Empty rows pass nothing, as an empty list does. A `null` row passes
  nothing; `missing` stays the way to ask for no value.
- Over the wire: `search.Query` gets `13 statements: [sql.Statement]`, and
  the where's JSON writes `{"in": [path, {"statement": 0}]}`. A JSON value
  cannot carry a blob or a bigint parameter, so the parameters travel as
  `sql.Statement`'s do. An older server refuses `{"statement": …}` as a
  malformed condition, which is the right failure.
- No change to a file: nothing new is stored. No migration.
- Contract **SRCH-17**: a table index's search kept to a statement's rows
  MUST answer what the same search with those rows' values as a list
  answers, read in the snapshot the search reads.

### The small step first

1. **Now, 1 day:** the message names the bound that broke, `a filter of 101
   values, past 100`, or `of 9 conditions, past 8`. `Where`'s doc in every
   SDK and the filters guide name both bounds. `holding` gathers every
   value's documents, then sorts and dedups once, so the cost grows with n
   and not n². Then measure 1,000 values over 140k documents.
2. **Then, 3–4 days:** the statement, as above.

### Open

- Raising `FILTER_VALUES` to 10,000 is the other fix the issue offers. With
  step 1's fix it is cheaper, but it still ships 10,000 ids over the wire on
  every keystroke of a search box, and it still has a ceiling. The statement
  has no such ceiling and reads the same moment as the index. My pick is the
  statement, and raising the list bound to 1,000 only if step 1's
  measurement says it is cheap.
- Rust name: `is_in` takes a slice today. Taking a statement needs a small
  trait implemented for slices, arrays, `Vec` and `Sql`, so that `&[..]`
  still works without help. The alternative is a second function,
  `search::is_in_rows`. One concept, one word, so I pick the trait.
- Go: `search.Where` is `map[string]any`, so a `sqldb.Piece` value is enough,
  with no new type.

Cost, not measured: step 1 is 1 day. Step 2 is 3–4 days: core, wire, the
SDKs' `Where` types, the guide and the tests.

## 2. A search's `total`, counted exactly up to 10,000 (#66)

### What is true today

- `Found` is `{ hits, corrected }` (`search/index.rs:524-528`; the Bun SDK's
  `search.ts:154-157`). No count, no `more`.
- `offset + limit` past 1000 is `limit` (`index.rs:683-687`, `SEARCH_HITS`).
  The issue's repro is right.
- Why a count is not free. A search finds its best hits with block-max
  MaxScore (`search/execute.rs:1-21`). It never opens a block whose bound
  cannot beat the worst of the best so far, and that skipping is where its
  speed comes from. An exact count has to visit every document of every
  list the search reads. That means every form of each word, its
  corrections, its swapped layout, and up to 64 words for each prefix in
  each field (`read.rs:64-72`). It then removes the gone documents and
  keeps those the filter passes. A key's `documents` column is no shortcut:
  it does not count segments that are not folded yet (`read.rs:46-55`).
- So counting costs about one decode of every posting of the words, plus
  reading their blocks from SQLite. For one rare name over 140k accounts
  that is small. For a common word over a million documents it is about
  8,000 blocks read and decoded. My guess is tens of milliseconds on top of
  a search that takes 3 ms at p50 today (memory: search segments). Not
  measured.

### The call sites

```ts
const found = await people.search({ text: 'иванов', where: { role: 'teacher' }, limit: 20, total: true })
found.total // { count: 340, exact: true }; { count: 10000, exact: false } past 10,000
```

```python
found = await people.search("иванов", where={"role": "teacher"}, limit=20, total=True)
found.total  # Total(count=340, exact=True)
```

```go
found, err := people.Search(ctx, "иванов", search.Where{"role": "teacher"}, search.Limit(20), search.Total())
found.Total // *search.Total{Count: 340, Exact: true}; nil without search.Total()
```

```rust
let found = people.search("иванов").filter(eq("role", &"teacher")).limit(20).total().run()?;
found.total // Some(Total { count: 340, exact: true })
```

You ask for it, as you ask for `matches`, because it costs. Without it,
`total` is absent and the search costs what it costs today.

### Semantics

- `count` is the number of documents the search finds: those holding a key
  its words read, as it read them (corrected and swapped included), that
  pass its `where` and are not gone. It is counted in the search's snapshot.
  It does not depend on `offset` or `limit`. So past the 1000th hit a search
  still answers how many there are, though it still cannot page there.
- **Exact up to 10,000, then a lower bound.** The count walks windows in
  document order and stops at 10,000. It then answers `count: 10000,
  exact: false`, which means "at least 10,000". That is a fact, not a
  guess, so the caller is told what it was given. **An estimate** (scaling
  up from a sample, or summing each key's count) **is not honest under that
  invariant.** It is a number that looks exact and isn't, and two words
  that share documents are counted twice. I write that one as no.
- With `total`, `more` is `offset + hits.length < total.count` whenever
  `exact`, and always `true` when not.
- A search with a vector and `total` is `invalid` for now. Every document
  with a vector is "found" by one, and a hybrid's hits are each half's best
  hundred, which is no set to count.
- A table index: a row that `insert or replace` removed without a trigger
  stays counted until a search meets it (SRCH-07's case). The page leaves
  it out, the count does not. The guide says so. It is rare, and it fixes
  itself at the next maintenance.
- A search with no words and only a `where` counts what the filter passes.
- Over the wire: `search.Query` gets `14 total: bool`, and `search.Found`
  gets `3 total: search.Total?` as `{ count: uint, exact: bool }`. An older
  server ignores the ask and answers no `total`. Each SDK then answers
  `total` as absent, which is true.
- Rust: `Found` gets `pub total: Option<Total>`. Adding a public field breaks
  anyone who builds a `Found` by hand, so `Found` becomes
  `#[non_exhaustive]` in the same commit, and the commit is marked `!`.
- No change to a file.
- Contract **SRCH-18**: a search with `total` MUST answer the exact number
  of documents it finds, under its `where` and in its snapshot, when that
  number is 10,000 or less, and otherwise 10,000 with `exact` false. It
  MUST never answer an estimate.

### Open

- The cap, 10,000. Lucene stops at 1,000 by default, with the same
  "at least" meaning. 10,000 covers "students 340" and "Ивановых 2,700", and
  bounds the worst search. Measure it before settling.
- The name `exact: false` reads as "about" to a newcomer. `atLeast: true`
  says what it means. The issue asked for `exact`. Leave the choice to the
  newcomer check.
- A `more: boolean` on every `Found`, for free: rank one hit past
  `offset + limit`. It answers polylms's "is there a next page" without
  `total` and without the extra row. It is cheap, but it is a second field
  for nearly the same question, so I write it as not now.

Cost, not measured: 2–3 days, half of it the count's walk and its tests
against counting every document.

## 3. A table index keyed by several columns (#67)

### What is true today

- `resolve` refuses a table with no one-column primary key unless `key`
  names a column of unique values (`search/table_index.rs:99-131`). The
  repro and the message are right.
- **In Rust the check already runs at declaration**: `TableIndexBuilder::open`
  calls `resolve` (`table_index.rs:265-275`). In every SDK a handle opens at
  its first call, by design. Bun's `db.searchIndex` returns at once and
  keeps its open (`sdk/js/src/sql.ts:797-808, 915-920`). Go says so in
  `OpenIndex`'s doc (`sdk/go/search/search.go:151-153`). Python's
  `search_index` is not even async. So in Bun the `await` in the issue's
  repro does nothing, and the first search is the first place the error can
  arrive.
- One column runs all the way through: the triggers write `new.{key}` into
  `_tinystore_search_pending` (`search/table.rs:62-78`), a filling step walks
  `where {key} > ?1 order by {key}` (`table.rs:358-371`), a document's id is
  the key as text (`table.rs:374-382`), and the settings keep
  `"key": "<column>"` (`settings.rs:66-81`).
- The message says `key(…)`, Rust's call. A Bun reader writes `key: 'col'`,
  a Python one `key="col"`, a Go one `search.Key("col")`. The core's message
  is shared by every language, so it should name no syntax. Small bug.

### The call sites

```ts
const tasks = db.searchIndex<Task>('tasks_search', { table: 'tasks', key: ['space_id', 'n'], fields: { title: 1 } })
const found = await tasks.search({ text: 'экран' }) // hits[0].id === '[1,1]', hits[0].value.space_id === 1
```

```python
tasks = db.search_index("tasks_search", Task, table="tasks", key=("space_id", "n"), fields={"title": 1})
```

```go
tasks, err := search.OpenIndex[Task](db, "tasks_search", search.Table("tasks"), search.Key("space_id", "n"), search.Fields{"title": 1})
```

```rust
let tasks = db.search_index::<Task>("tasks_search").table("tasks").key(["space_id", "n"]).field("title", 1.0).open()?;
```

A table whose primary key has several columns needs no `key` at all: the
primary key is the default, as it is for one column today.

### Semantics

- A key is one column or several. One column keeps today's ids, triggers and
  settings byte for byte, so nothing changes for an index already built.
- Several columns must be unique together: the primary key, or a unique
  index of exactly those columns that is not partial (`UNIQUE_BY`,
  generalised). Each value is an integer or text, as a one-column key's is.
- A hit's `id` is the key's values as a JSON array, `[1,1]` or `["NW",6]`.
  That is text in every SDK, it can be read back, and two different keys
  never give the same id. The row, in `value`, carries every column, as it
  does today.
- The triggers write `json_array(new.space_id, new.n)` as the pending key,
  and the update trigger fires when any key column changes. A row is read by
  `(space_id, n) = (?1, ?2)`, and filling walks `(space_id, n) > (?1, ?2)
  order by space_id, n`, which SQLite answers from the primary key's index.
- To filter by `space_id`, list it in `filters` as any column.
- **The check at start-up.** The SDKs stay lazy, as every handle is. The
  guide's table-index page says to call `await index.status()` once at
  start-up, so the open runs and its error shows there. `status` does not
  wait for the first read, which `ready()` would on a large table. A test
  that opens the index after the migrations catches the mistake before it
  ships.
- **The message**, with no syntax in it: `table tasks has no primary key:
  give the index a key, a column or columns of unique values`. For a key
  that is not unique: `columns space_id, n of table tasks are no key: their
  values are not unique together, by a primary key or a unique index`.
- **The file.** A settings row with `"key": [..]` is a new way inside one.
  An older release reads `key` with `as_str()` (`settings.rs:78`) and would
  call the index `corrupt`. So search's migrations get `0003`, empty, as
  the `format-change` skill asks, and an older release refuses the file at
  open rather than call it damage. That holds for search.db and for every
  database file a table index lives in.
- Over the wire: `search.Open` gets `16 keys: [str]` for a key of several
  columns, beside `13 key`. An older server ignores it and answers today's
  "no primary key" error.
- Changing an index's key is refused today (`settings.rs:377-394`). See 4
  for doing it beside.
- Contract **SRCH-19**: a table index keyed by several columns MUST hold
  each row once, by its key's values together, and follow every change of
  it as an index keyed by one column does.

### Open

- An id as a JSON array or as joined text (`1/1`). Joined text needs an
  escape for a text key that holds the separator. JSON needs none, and every
  SDK can parse it. I pick JSON.
- The SQLite rowid as a hidden key is the cheaper idea. I write it as no:
  `VACUUM` may renumber the rowids of a table without an `integer primary
  key`, and the index would then point at the wrong rows.
- Rust's `key` takes `&str` today. Taking a list too needs a small trait for
  `&str`, arrays and slices, as in 1. Go's `Key(column string, more
  ...string)` stays source-compatible.

Cost, not measured: 3–4 days, with the triggers, the fill, the migration,
the wire, four SDKs and the guide.

## 4. One name across changes: what exists, and two gaps (#68)

### What is true today

**Most of what the issue asks for exists, and has since the search engine
shipped.** An index keeps its whole settings, not only a fingerprint of
them (`settings.rs:519-589`). Opening it again under the same name with
other settings compares them and changes it (`settings.rs:300-362`;
`IndexBuilder::open`'s doc, `index.rs:146-156`; the guide's
`docs/guides/search/rebuilds.md`):

| What changed in polylms's four shapes | What happens today, same name                                                    |
|---------------------------------------|----------------------------------------------------------------------------------|
| a weight, `layouts`, `typoTolerance`  | at once, nothing written again                                                   |
| a field or a filter added             | read again beside the index, which answers as before, then switched in (SRCH-06) |
| a field or a filter removed           | at once from searches, keys dropped in the background                            |
| a table index's vectors' column       | read again from the column                                                       |

So `catalog-v4` and `dropOutdated` were not needed for fields, weights or
layouts. The guide says it on the rebuilds page. The engine's overview and
each SDK's `index` doc don't, and that is the gap polylms fell into.

What is refused, and so does need a new name:

- **another table or key for a table index**: `the index follows table X
  by k, not …: drop it to make one that does` (`settings.rs:377-394`).
- **other vector dimensions, or none, for an index of documents**: the
  store cannot make the app's vectors.
- **another database**: a table index lives in its database's file, so
  "the same index in another file" is a new index. That is the courses'
  `_v2` case, and it stays so.

A fingerprint is therefore not the design to add: the store already keeps
more than a fingerprint, and knows which change needs what. What the app
changes in its own documents (a name now written with the patronymic) the
store cannot see in any options. Re-setting them is the app's sync, and the
app keeps its own version for that.

### The call sites

Nothing new to write. The same open, the same name, other options:

```ts
const tasks = db.searchIndex<Task>('tasks_search', { table: 'tasks_v2', key: ['space_id', 'n'], fields: { title: 2, body: 1 } })
await tasks.status() // { state: 'rebuilding', done: 0.3 }: the old table's rows answer until then
```

```python
tasks = db.search_index("tasks_search", Task, table="tasks_v2", key=("space_id", "n"), fields={"title": 2, "body": 1})
```

```go
tasks, err := search.OpenIndex[Task](db, "tasks_search", search.Table("tasks_v2"), search.Key("space_id", "n"), search.Fields{"title": 2, "body": 1})
```

```rust
let tasks = db.search_index::<Task>("tasks_search").table("tasks_v2").key(["space_id", "n"]).field("title", 2.0).field("body", 1.0).open()?;
```

### Semantics

- **Docs, first, ½ day.** The search overview, the table-index page and
  each SDK's `index`/`searchIndex` doc say in one line: "change an index by
  opening it with other options under the same name; never version its
  name". The issue's repro becomes the guide's example of what not to do.
- **A table index's table or key changed: read beside, then switched in.**
  Instead of the refusal, the change asks a rebuild (`Rebuild::needs`). The
  rows beside follow the new table with triggers of their own, named by the
  rows' id rather than the index's name, so that two sets of triggers on
  one table do not collide. The serving rows keep their triggers until the
  switch, and the switch's commit takes them off. The old table answers
  until then, as SRCH-06 says. `rebuild: 'manual'` waits for `reindex`, as
  it does for a field. A table that does not exist is still `invalid` at
  open.
- **A table dropped by a migration drops its index.** Today its name and
  rows linger, its triggers gone with the table. When a database opens and
  its migrations have run, each table index of that file whose table is
  gone is dropped in the same open and said once in the log: `index
  tasks_search dropped: migration 0007 dropped table tasks`. A migration
  that rebuilds a table by SQLite's twelve steps (create, copy, drop,
  rename) leaves the table there, so its index is read again whole, as
  today (`table-index.md`, "a migration that rebuilds the table"). Nothing
  is lost: a table index holds only what its table does.
- **An index of documents with other vector dimensions stays refused.** The
  issue's `rebuild: true` that empties the index breaks "the old shape keeps
  answering". A rebuild beside that the app fills and then switches by hand
  is a new API (a handle on the rows beside, and a `switch()`), and I write
  it as not now. The error says what to do: `vectors of 768 dimensions where
  the index holds 1024: the store cannot make your model's vectors; open
  another name, fill it, and drop this one`.
- Wire: no. The open already carries table and key. No change to a file:
  the rows beside are settings and rows the engine already writes during a
  rebuild.
- Contract **SRCH-20**: opening a table index with another table or key
  MUST read the new table beside it while the old rows answer and take
  writes, and switch in only once read, as SRCH-06 holds a rebuild to.
- Contract **SRCH-21**: a table index whose table a migration dropped MUST
  be dropped at that database's open, its rows and its name, and a table
  rebuilt by a migration MUST keep its index, read again.

### Open

- Dropping on the migration's open versus marking the index `failed` and
  leaving the drop to the app. An index nobody can open again (its table is
  gone) is only dead weight, so I pick the drop. A later migration that
  makes the table again then gets a new index at the next open.
- Whether a table index whose database moved could follow it. It can't:
  another file is another index. The docs say so beside the rest.

Cost, not measured: ½ day of docs. 3 days for a table or key changed
beside, the triggers being the risk. 1 day for the dropped table.
