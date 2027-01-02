# Live queries

A live query of the SQL engine tells you when its answer changes. You read the
rows once, and the query then reports which rows were added, changed and gone,
whichever statement, batch, job or process wrote them. Use it for every screen
that two people can look at, and to check that what you read a moment ago is
still true.

```ts
const tree = db.live<Page>`select id, title from pages where space = ${space} order by id`

const { rows, tag } = await tree.read()
send({ rows, tag })

for await (const change of tree.changes({ key: 'id', since: tag })) {
	send(change) // { added: Page[], changed: Page[], gone: [7], reset: false, tag: '9f2c…' }
}
```

```python
tree = db.live(Page, "select id, title from pages where space = ? order by id", space)

seen = await tree.read()
await send(seen.rows, seen.tag)

async for change in tree.changes(key="id", since=seen.tag):
    await send(change)  # change.added, change.changed, change.gone == [7], change.tag
```

```go
tree := sqldb.Live[Page](db, "select id, title from pages where space = ? order by id", space)

seen, err := tree.Read(ctx)
send(seen.Rows, seen.Tag)

for change, err := range tree.Changes(ctx, sqldb.Key("id"), sqldb.Since(seen.Tag)) {
	if err != nil {
		return err
	}
	send(change) // change.Added, change.Changed, change.Gone, change.Tag
}
```

```rust
let tree = db.live::<Page>(sql!("select id, title from pages where space = ? order by id", space));

let seen = tree.read()?;
send(&seen.rows, &seen.tag);

for change in tree.changes().key(["id"]).since(&seen.tag).open()? {
    send(change?); // added, changed, gone, reset, tag
}
```

You don't publish anything when you write. TinyStore knows which tables each
commit wrote, and runs the query again when one of them is a table that the
query reads.

## What a change contains

| Field     | What it contains                                                           |
|-----------|----------------------------------------------------------------------------|
| `added`   | the rows whose key was not in the answer before                            |
| `changed` | the rows that have the same key and other values, as they are now          |
| `gone`    | the keys of the rows that left the answer                                  |
| `reset`   | `true` when `added` is the whole answer, and you must forget what you held |
| `tag`     | the tag of the answer with this change in it                               |

The loop waits for the next change for as long as it takes. It ends when you
leave it or when the store closes. The first change is the whole answer with
`reset: true`. If you pass `since`, and it is the tag of the answer as it
stands, no first change comes, and the loop waits for the next one.

`reset` also comes later in two cases that keys cannot describe:

- Rows changed places and no row has other values. Select the column that you
  order by, and a row that moves is in `changed` instead.
- The answer has other columns, because a migration changed a table that
  `select *` reads.

## The key of a row

`key` names the column whose value identifies one row of the answer, or the
columns that do it together. The answer must contain them. A query that is
given no key fails with `invalid`, and so does an answer in which two rows
have the same key. The error names the key and the value.

A table's query already knows the primary key:

```ts
const pages = db.table<Page>('pages')
for await (const change of pages.where({ space }).live().changes()) send(change)
```

```python
pages = db.table("pages", Page)
async for change in pages.where(space=space).live().changes():
    await send(change)
```

```go
pages := sqldb.OpenTable[Page](db, "pages")
for change, err := range pages.Where(sqldb.Eq{"space": space}).Live().Changes(ctx) {
	send(change)
}
```

```rust
let pages = db.table::<Page>("pages");
for change in pages.filter(sql::eq("space", &space)).live()?.changes().open()? {
    send(change?);
}
```

With a key of several columns, each item of `gone` is a list of the values, in
the order of the key. In Rust, `gone[0].get::<(i64, i64)>()` reads it.

## Ask whether an answer still stands

The tag is a digest of the rows, their columns and their order. The same answer
has the same tag in every language, after a restart and in another process
(contract SQL-33). It is 32 characters of text, so it can go to a browser as an
`ETag`, or into a column beside a published copy:

```ts
if (await tree.isCurrent(request.headers.get('if-none-match') ?? '')) {
	return new Response(null, { status: 304 })
}
```

```python
if await tree.is_current(request.headers.get("if-none-match", "")):
    return Response(status_code=304)
```

```go
current, err := tree.IsCurrent(ctx, r.Header.Get("If-None-Match"))
if current {
	w.WriteHeader(http.StatusNotModified)
}
```

```rust
if tree.is_current(if_none_match)? {
    return Ok(not_modified());
}
```

`isCurrent` runs the query again and compares the tags. It saves the transfer
of the rows, not the query.

## Write only if nothing changed

You checked the rights, or showed a form, and then you write. `expectSame` takes
the live query and the tag of the answer that you saw. It runs the query again
inside the transaction. If the answer is another one, it fails with a conflict
error, and the transaction rolls back:

```ts
const access = db.live`select role from members where page = ${page} and user = ${user}`
const { rows, tag } = await access.read()
check(rows)

await db.tx(async tx => {
	await tx.expectSame(access, tag) // ConflictError if the role is another by now
	await tx.exec`update pages set title = ${title} where id = ${page}`
})
```

```python
access = db.live("select role from members where page = ? and user = ?", page, user)
seen = await access.read()
check(seen.rows)

async def rename(tx: tinystore.SqlTx) -> None:
    await tx.expect_same(access, seen.tag)  # ConflictError if the role is another by now
    await tx.exec("update pages set title = ? where id = ?", title, page)


await db.tx(rename)
```

```go
access := sqldb.Live[Member](db, "select role from members where page = ? and user = ?", page, user)
seen, err := access.Read(ctx)
check(seen.Rows)

err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	if err := tx.ExpectSame(ctx, access, seen.Tag); err != nil { // tinystore.ErrConflict if the role is another by now
		return err
	}
	_, err := tx.Exec(ctx, "update pages set title = ? where id = ?", title, page)
	return err
})
```

```rust
let access = db.live::<Member>(sql!("select role from members where page = ? and user = ?", page, user));
let seen = access.read()?;
check(&seen.rows);

db.tx(|tx| -> tinystore::Result<()> {
    tx.expect_same(&access, &seen.tag)?; // a conflict if the role is another by now
    tx.exec(sql!("update pages set title = ? where id = ?", title, page))?;
    Ok(())
})?;
```

Nobody else can write between the check and the commit, because the transaction
holds the writer (contract SQL-36). The tag is all that `expectSame` needs of
the answer, so a browser can keep the tag and send it back with the form. A live
query of another database fails with `invalid`.

## A reader slower than the writers

The next change is computed only after you took the last one. So a browser on a
slow network gets fewer and larger changes, and never a queue of old ones. The
query doesn't run while nobody waits for it.

- Commits that come close together become one change. After a commit, TinyStore
  waits 10 milliseconds before it runs the query.
- All subscriptions with the same statement and the same values share one run.
- A query that takes 200 milliseconds runs at most every 400 milliseconds.

If the connection to the store is lost, the loop connects again and continues
from the last tag. You get a `reset` only if the answer changed in the
meantime. If the server cannot be reached at all, the loop fails with a closed
error. Start it again later with the last tag as `since`.

## What wakes a live query

Every commit that wrote a table that the query reads wakes it (contract
SQL-32):

- any statement, including `returning`, an upsert and `replace into`
- a batch, a transaction, a table's calls and a mirror
- a trigger, and the cascade of a foreign key
- a migration, and any other change of the schema
- on a node's copy, a commit that arrives from its home

A commit of another process that writes the file directly, such as the
`sqlite3` shell, wakes it within one second.

Waking is by table, so a write to another space of the same table runs the
query again. The answer is the same then, and you get no change.

Two things don't wake a live query:

- **Time.** With `where expires_at > unixepoch()`, a row expires without a
  commit, so no change comes until somebody writes.
- **Writes to another database.** A live query reads one database, and a reader
  of several databases has none.

A query on an FTS5 table, or on another virtual table, runs again after every
commit of the database, because SQLite does not say which tables it reads.

## Limits and defaults

| What                                         | Value                                                     |
|----------------------------------------------|-----------------------------------------------------------|
| the wait for more commits after the first    | 10 milliseconds                                           |
| how late a commit of another process is seen | 1 second                                                  |
| what a subscription keeps                    | each row's key and 16 bytes, in the store's memory budget |
| the size of an answer and of a change        | the store's memory budget, and one message for each row   |

A subscription that the memory budget has no room for fails with `limit`
(contract SQL-37). Nothing of a live query is written to the disk.

## See also

- [Live updates](../../handbook/chat/live-updates.md): the chat shows a reply
  on every device with a live query.
- [Channels](../channels/README.md): messages that no table stores, such as
  "typing".
- [Writes and transactions](writes.md): what a transaction holds, and its five
  seconds.
- [Mirrors](mirror.md): what changed between a source's list and a table.
