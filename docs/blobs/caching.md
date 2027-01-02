# Caching

The Blobs engine bounds a set of files with `idle` expiry and `maxSize`. It also reserves space before bytes arrive. Use `backup: false` on a database for files your app can rebuild.

```ts
const cache = await store.database('cache', { backup: false })
const pages = cache.files('pages', { idle: '30d', maxSize: '512MiB' })

await pages.put(`${hash}.pdf`, pdf, { contentType: 'application/pdf' })
const page = await pages.get(`${hash}.pdf`) // renews its 30 days and moves it up the order
```

```python
cache = await store.database("cache", backup=False)
pages = cache.files("pages", idle="30d", max_size="512MiB")

await pages.put(f"{hash}.pdf", pdf, content_type="application/pdf")
page = await pages.get(f"{hash}.pdf")  # renews its 30 days and moves it up the order
```

```go
cache, err := sqldb.Open(ctx, store, "cache", sqldb.Backup(false))
pages, err := blobs.OpenFiles(cache, "pages", blobs.Idle(30*24*time.Hour), blobs.MaxSize(512<<20))

_, err = pages.Put(ctx, hash+".pdf", bytes.NewReader(pdf), blobs.ContentType("application/pdf"))
page, found, err := pages.Get(ctx, hash+".pdf") // renews its 30 days and moves it up the order
```

```rust
let cache = store.database("cache").backup(false).open()?;
let pages = cache.files("pages").idle(Duration::from_hours(24 * 30)).max_size(512 << 20).open()?;

pages.key(&format!("{hash}.pdf")).content_type("application/pdf").put(&pdf)?;
let page = pages.get(&format!("{hash}.pdf"))?; // renews its 30 days and moves it up the order
```

Include a version in the key when your generator changes, such as `${hash}.v2.pdf`.

## Expire idle files

`idle` counts a file's lifetime from its last read or write.

- `get` and `head` renew the term. `list`, `usage`, and the scrub do not.
- Renewals write once a thirtieth of `idle` has passed, or before answering if under one minute remains.
- `ttl` and `idle` cannot both be set on one set. A file's own `ttl` overrides the set's `idle`.
- A `read` token cannot open an `idle` set because renewal writes. That open fails with `permission`.

## Evict or refuse past `maxSize`

By default, a write past `maxSize` removes the least recently used files in the same commit.

```ts
const thumbs = store.files('thumbs', { maxSize: '1GiB' })

await thumbs.put(`${id}.webp`, webp) // may remove the thumbnails used least recently
```

```python
thumbs = store.files("thumbs", max_size="1GiB")

await thumbs.put(f"{id}.webp", webp)  # may remove the thumbnails used least recently
```

```go
thumbs, err := blobs.OpenFiles(store, "thumbs", blobs.MaxSize(1<<30))

_, err = thumbs.Put(ctx, id+".webp", bytes.NewReader(webp)) // may remove the thumbnails used least recently
```

```rust
let thumbs = store.files("thumbs").max_size(1 << 30).open()?;

thumbs.put(&format!("{id}.webp"), &webp)?; // may remove the thumbnails used least recently
```

Files written and never read go first. Read files get a one-day head start over unread ones, then evict oldest read first.

- A single file larger than `maxSize` fails with `limit`.
- Listed sizes count, so a copy counts twice. Deleting one copy frees no disk until the other goes.
- One write evicts at most 10,000 files. If that is not enough room, the write fails with `limit` and removes nothing. Background work finishes removing files after a lowered ceiling.
- Reads update usage time at most once per hour, or once per thirtieth of `idle`. Reads via `read` tokens, the CLI, or MCP do not update usage.
- Uploads count at `commit`, not while streaming.

Use `whenFull: 'refuse'` to keep files and fail writes instead:

```ts
const uploads = db.files('uploads', { maxSize: '500MiB', whenFull: 'refuse' })

await uploads.put(path, data) // past 500 MiB: LimitError, and nothing is removed
```

```python
uploads = db.files("uploads", max_size="500MiB", when_full="refuse")

await uploads.put(path, data)  # past 500 MiB: LimitError, and nothing is removed
```

```go
uploads, err := blobs.OpenFiles(db, "uploads", blobs.MaxSize(500<<20), blobs.WhenFull(blobs.Refuse))

_, err = uploads.Put(ctx, path, r.Body) // past 500 MiB: tinystore.ErrLimit, and nothing is removed
```

```rust
let uploads = db.files("uploads").max_size(500 << 20).when_full(WhenFull::Refuse).open()?;

uploads.put(&path, &data)?; // past 500 MiB: ErrorKind::Limit, and nothing is removed
```

A replace counts only the size difference, so a smaller file always fits.

## Change ceilings and trim space

The set saves `maxSize` and `whenFull` in its file. The first open with `maxSize` writes it. If the set already holds more, that open removes files at once, unless `whenFull` is `'refuse'`. Later opens without it use the saved value. Opening with a different value fails with `conflict`.

Change the ceiling explicitly with `setMaxSize`:

```ts
await pages.setMaxSize('1GiB', { ifCurrent: '512MiB' }) // 'none' removes it
```

```python
await pages.set_max_size("1GiB", if_current="512MiB")  # "none" removes it
```

```go
err = pages.SetMaxSize(ctx, 1<<30, blobs.IfCurrent(512<<20)) // blobs.NoMaxSize removes it
```

```rust
pages.set_max_size(1 << 30).if_current(512 << 20).apply()?; // remove_max_size() removes it
```

Setting the value that is already saved succeeds without writing. A mismatch against `ifCurrent` fails with `conflict`. Lowering the ceiling starts evicting files right away unless `whenFull` is `'refuse'`. A `read` token cannot change ceilings (`permission`).

Use `trim` to free room immediately without changing the ceiling:

```ts
const { evictions, freed } = await pages.trim({ to: '300MiB' }) // { evictions: 184, freed: 220_000_000 }
```

```python
trimmed = await pages.trim(to="300MiB")  # Trim(evictions=184, freed=220000000)
```

```go
trimmed, err := pages.Trim(ctx, 300<<20) // blobs.Trim{Evictions, Freed}
```

```rust
let trimmed = pages.trim(300 << 20)?; // Trim { evictions, freed }
```

`trim` runs in commits of 10,000 files each. Calling `trim` on a refusing set fails with `invalid`. Check live size and process evictions with `usage`:

```ts
const usage = await pages.usage() // { count: 12418, size: 522_000_000, maxSize: 536_870_912, evictions: 37 }
```

```python
usage = await pages.usage()  # Usage(count=12418, size=522000000, max_size=536870912, evictions=37)
```

```go
usage, err := pages.Usage(ctx) // blobs.Usage{Count: 12418, Size: 522000000, MaxSize: 536870912, Evictions: 37}
```

```rust
let usage = pages.usage()?; // Usage { count: 12418, size: 522000000, max_size: Some(536870912), evictions: 37 }
```

## Reserve space before uploading

Use `reserve` to hold space toward `maxSize` and `maxFolderSize` before bytes arrive. It also lets you commit files with SQL rows.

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

`slot.put` accepts only the exact reserved size. Any other length fails with `invalid` and leaves the slot intact. `slot.commit` publishes the file and never fails for room. `store.files` supports reservations outside transactions too.

- Each path holds one slot at a time. A second `reserve` fails with `conflict`.
- `slot.cancel` frees the space. `clear` on the folder cancels its slots too.
- `ttl` passed to `reserve` starts counting at `commit`.
- A slot never gets evicted to make room for another write.
- Once `hold` expires, the space is freed and `put` or `commit` fails with `lost`.

Slots and landed bytes survive restarts. In-flight bytes lost in a crash are removed on open, so call `slot` and upload again:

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

## Cap each folder

`maxFolderSize` limits each folder directly inside a set. Writes that push a folder past the limit fail with `limit` and remove nothing.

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

Files, slots, and subfolders count together. Root-level files belong to no folder. Unlike `maxSize`, `maxFolderSize` belongs to the handle, so different plans can open the same set with different limits. A handle opened without it checks nothing. A write that shrinks a folder still succeeds over a lowered limit.

## Limits and defaults

| What                           | Value                                    |
|--------------------------------|------------------------------------------|
| Files evicted per write        | 10,000 max                               |
| Files removed per `trim` batch | 10,000 (each batch its own commit)       |
| Usage timestamp update         | at most once per hour, or 1/30 of `idle` |
| Idle renewal before read       | when under 1 minute remains              |
| Read-file eviction head start  | 1 day ahead of unread files              |
| `maxSize`, `whenFull`          | none, `'evict'` once a ceiling is set    |
| `maxFolderSize`                | none (handle-level)                      |

## See also

- [Blobs](README.md): uploads, serving, expiry, and SHA-256 checks.
- [Get or create](get-or-create.md): build missing files once on a cache miss.
- [S3 and directories](s3-and-directories.md): browser uploads into reserved S3 slots.
- [API reference](../reference/api.md): every Blobs call in each language.
