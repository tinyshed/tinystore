# Reservations

`reserve` holds a place for a file before a byte of it arrives. Use it when
an upload must fit a quota, when a file must appear together with rows of
your database, or when the bytes come later from somewhere else. The size
counts at once, the bytes land in the place held, and `commit` makes them the
file.

```ts
const files = db.files('spaces', { maxFolderSize: '5GiB' })

const slot = await files.folder(spaceId).reserve('report.pdf', { size, hold: '15m', contentType: 'application/pdf' })
await slot.put(request.body!) // no reader sees it yet
await db.tx(async (tx) => {
  await tx.with(slot).commit() // the file and the row appear together
  await tx.table('uploads').insert({ space: spaceId, path: 'report.pdf' })
})
```

```python
files = db.files("spaces", max_folder_size="5GiB")

slot = await files.folder(space_id).reserve("report.pdf", size=size, hold="15m", content_type="application/pdf")
await slot.put(request.stream())  # no reader sees it yet
async with db.tx() as tx:
    await tx.with_(slot).commit()  # the file and the row appear together
    await tx.table("uploads").insert({"space": space_id, "path": "report.pdf"})
```

```go
files, err := blobs.OpenFiles(db, "spaces", blobs.MaxFolderSize(5<<30))

slot, err := files.Folder(spaceID).Reserve(ctx, "report.pdf", size, 15*time.Minute, blobs.ContentType("application/pdf"))
_, err = slot.Put(ctx, r.Body) // no reader sees it yet
err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	if _, err := slot.In(tx).Commit(ctx); err != nil { // the file and the row appear together
		return err
	}
	_, err := tx.Exec(ctx, "insert into uploads (space, path) values (?, ?)", spaceID, "report.pdf")
	return err
})
```

```rust
let files = db.files("spaces").max_folder_size(5 << 30).open()?;

let call = files.folder(space_id).key("report.pdf").content_type("application/pdf");
let slot = call.reserve(size, Duration::from_mins(15))?;
slot.put(&body)?; // no reader sees it yet
db.tx(|tx| -> Result<()> {
    tx.with(&slot).commit()?; // the file and the row appear together
    tx.exec(sql!("insert into uploads (space, path) values (?, ?)", space_id, "report.pdf"))?;
    Ok(())
})?;
```

The transaction writes rows alone, however large the file is, so it never
waits for a body while it holds the database's writer. Files opened from the
store, `store.files`, take reservations too; their `commit` is a call of its
own, outside a transaction.

## What a slot does

| Call               | Does                                                                            |
|--------------------|---------------------------------------------------------------------------------|
| `put(body)`        | lands the bytes; a second one replaces the first                                |
| `upload()`         | lands them a piece at a time, at the upload's own `commit`                      |
| `commit()`         | makes them the file and gives back what the file carries                        |
| `cancel()`         | gives the place back; a slot that ended already is not an error                 |
| `files.slot(path)` | finds the slot of a path again, after a restart too; nothing when there is none |

- The body is exactly the size reserved: one longer or shorter is `invalid`,
  and the slot stays as it was.
- `commit` replaces what the path holds, as `put` does. It never fails for
  room, since its place was held from the start. Without bytes it is
  `invalid` and the slot stays.
- `contentType`, `meta` and `ttl` belong to the file and are given to
  `reserve`; `ttl` counts from the commit.
- A path holds one slot at a time, and a second `reserve` is a `conflict`.
  A `put` or a `delete` of the path meanwhile goes its own way. A `clear` of
  the folder ends its slots.

## When the hold runs out

`hold` says how long the place is kept. Once it is over, the place is free
for the next write that needs it, the bytes go, and the slot's `put` and
`commit` fail with `lost`. Choose a hold a little longer than the slowest
upload you accept, and reserve again after a `lost`.

A crash changes nothing: a slot and the bytes landed in it are kept until
they are committed, cancelled or run out. Bytes still on their way when the
process died are removed at the next open, so put them again:

```ts
const slot = await files.folder(spaceId).slot('report.pdf')
if (slot) await slot.put(body) // then commit, as above
```

```python
slot = await files.folder(space_id).slot("report.pdf")
if slot:
    await slot.put(body)  # then commit, as above
```

```go
slot, found, err := files.Folder(spaceID).Slot(ctx, "report.pdf")
if found {
	_, err = slot.Put(ctx, body) // then commit, as above
}
```

```rust
if let Some(slot) = files.folder(space_id).slot("report.pdf")? {
    slot.put(&body)?; // then commit, as above
}
```

## A quota for each folder

`maxFolderSize` bounds each folder directly in the set: with it, the set
above gives every space 5 GiB. A write that would take a folder past it fails
`limit`, naming `folder bytes`, and nothing is removed.

```ts
const free = store.files('spaces', { maxFolderSize: '1GiB' })
const paid = store.files('spaces', { maxFolderSize: '50GiB' })
const files = space.paid ? paid : free
const { size, reserved } = await files.folder(space.id).usage()
```

```python
free = store.files("spaces", max_folder_size="1GiB")
paid = store.files("spaces", max_folder_size="50GiB")
files = paid if space.paid else free
usage = await files.folder(space.id).usage()  # usage.size, usage.reserved
```

```go
free, err := blobs.OpenFiles(store, "spaces", blobs.MaxFolderSize(1<<30))
paid, err := blobs.OpenFiles(store, "spaces", blobs.MaxFolderSize(50<<30))
usage, err := paid.Folder(space.ID).Usage(ctx) // usage.Size, usage.Reserved
```

```rust
let free = store.files("spaces").max_folder_size(1 << 30).open()?;
let paid = store.files("spaces").max_folder_size(50 << 30).open()?;
let usage = paid.folder(space.id).usage()?; // usage.size, usage.reserved
```

- Files and slots count together, sub-folders included: `42/2026/a.pdf`
  counts toward `42`. A file outside every folder counts toward none.
- The bound belongs to the handle that writes, as `maxFileSize` does, so two
  plans are two handles on one set. A handle opened without it checks
  nothing.
- A write that makes no folder larger goes through even past the bound, so a
  user over a lowered quota can still delete and shrink files.
- An expired file counts until the store's maintenance removes it, within a
  minute.

`maxSize` bounds the whole set the same way, and slots count toward it too
([Caching](caching.md)). A set that evicts removes files to make room for a
slot, and never removes a slot.

## See also

- [Files in S3](s3.md): a browser that sends the bytes to the bucket itself.
- [Uploads](uploads.md): writing a file in one call, or a piece at a time.
- [Caching](caching.md): a ceiling of the whole set.
- [Buckets, queues and files in a database](../sql/buckets-and-queues.md):
  what commits together.
