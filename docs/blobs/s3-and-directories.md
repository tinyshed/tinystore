# S3 and directories

The Blobs engine can store file bytes in an S3-compatible bucket or read an existing local folder without copying it. Metadata, listings, and change feeds stay in the store.

```ts
const files = db.files('spaces', {
  maxFolderSize: '5GiB',
  s3: {
    endpoint: 'https://storage.yandexcloud.net',
    region: 'ru-central1',
    bucket: 'app',
    prefix: 'prod/',
    accessKey: process.env.S3_ACCESS_KEY!,
    secretKey: process.env.S3_SECRET_KEY!,
  },
})

await files.put('42/report.pdf', pdf, { contentType: 'application/pdf' })
const url = await files.link('42/report.pdf', { ttl: '5m' }) // the browser reads it from the bucket
```

```python
files = db.files(
    "spaces",
    max_folder_size="5GiB",
    s3=tinystore.S3(
        endpoint="https://storage.yandexcloud.net",
        region="ru-central1",
        bucket="app",
        prefix="prod/",
        access_key=os.environ["S3_ACCESS_KEY"],
        secret_key=os.environ["S3_SECRET_KEY"],
    ),
)

await files.put("42/report.pdf", pdf, content_type="application/pdf")
url = await files.link("42/report.pdf", ttl="5m")  # the browser reads it from the bucket
```

```go
files, err := blobs.OpenFiles(db, "spaces", blobs.MaxFolderSize(5<<30), blobs.S3(blobs.Bucket{
	Endpoint:  "https://storage.yandexcloud.net",
	Region:    "ru-central1",
	Name:      "app",
	Prefix:    "prod/",
	AccessKey: os.Getenv("S3_ACCESS_KEY"),
	SecretKey: os.Getenv("S3_SECRET_KEY"),
}))

_, err = files.Put(ctx, "42/report.pdf", bytes.NewReader(pdf), blobs.ContentType("application/pdf"))
url, found, err := files.Link(ctx, "42/report.pdf", 5*time.Minute) // the browser reads it from the bucket
```

```rust
use tinystore::blobs::S3;

let bucket = S3::new("https://storage.yandexcloud.net", "app").region("ru-central1").prefix("prod/");
let files = db.files("spaces").max_folder_size(5 << 30).s3(bucket.keys(access_key, secret_key)).open()?;

files.key("42/report.pdf").content_type("application/pdf").put(&pdf)?;
let url = files.link("42/report.pdf", Duration::from_mins(5))?; // the browser reads it from the bucket
```

Works with AWS S3, Cloudflare R2, Yandex Object Storage, and MinIO. In Rust, enable the `s3` Cargo feature.

## Keep files in S3

Paths, sizes, types, and expiry stay in SQLite. Calls like `list`, `head`, `usage`, `copy`, `rename`, `delete`, `clear`, and quotas never call S3.

| Call                       | Behavior with S3                                                                             |
|----------------------------|----------------------------------------------------------------------------------------------|
| `put`, `upload`            | Buffers on disk, uploads to S3, then commits the row.                                        |
| `get` and ranges           | Streams from S3, and whole reads check SHA-256.                                              |
| `put` inside a transaction | Fails with `invalid`. Upload into a [slot](caching.md#reserve-space-before-uploading) first. |
| `slot.commit` in a tx      | Writes rows only, with no network call.                                                      |

- Uploads over 64 MiB use multipart requests. Each request is tried three times, then the call fails with `unavailable`.
- The set saves endpoint, bucket, and prefix, never keys. Opening with a different bucket fails with `conflict`. So does adding S3 to a set that already holds files on disk.
- Pass buckets to `tinystore serve` with `--s3 spaces=s3.toml`. A token client cannot pick its own S3 bucket.

```sh
tinystore serve ./data --listen 0.0.0.0:7443 --tokens tokens.txt --s3 spaces=s3.toml
```

```toml
endpoint = "https://storage.yandexcloud.net"
region = "ru-central1"
bucket = "app"
prefix = "prod/"
access_key = "YCAJE..."
secret_key = "YCMB..."
```

### Put the bucket in the host

Requests go to `https://host/bucket/key` by default. Set `addressing` to `virtual` to use `https://bucket.host/key`. Selectel needs this: it has no CORS for the first form, so browsers cannot use your links there.

```ts
const files = db.files('spaces', {
  s3: { endpoint: 'https://s3.ru-1.storage.selcloud.ru', bucket: 'app', addressing: 'virtual', region: 'ru-1', accessKey, secretKey },
})
```

```python
files = db.files(
    "spaces",
    s3=tinystore.S3(
        endpoint="https://s3.ru-1.storage.selcloud.ru",
        bucket="app",
        addressing="virtual",
        region="ru-1",
        access_key=access_key,
        secret_key=secret_key,
    ),
)
```

```go
files, err := blobs.OpenFiles(db, "spaces", blobs.S3(blobs.Bucket{
	Endpoint:   "https://s3.ru-1.storage.selcloud.ru",
	Name:       "app",
	Addressing: blobs.VirtualAddressing,
	Region:     "ru-1",
	AccessKey:  accessKey,
	SecretKey:  secretKey,
}))
```

```rust
use tinystore::blobs::{Addressing, S3};

let bucket = S3::new("https://s3.ru-1.storage.selcloud.ru", "app").addressing(Addressing::Virtual).region("ru-1");
let files = db.files("spaces").s3(bucket.keys(access_key, secret_key)).open()?;
```

Give the `endpoint` without the bucket in it. You can change `addressing` later, because the files stay in the same bucket. Over HTTPS the bucket name can have only lower-case letters, digits, and dashes.

## Upload and read with signed links

Reserve a slot and hand the browser a signed `PUT` URL so large uploads skip your server. A signed URL is a temporary link into S3:

```ts
const slot = await files.folder(spaceId).reserve('film.mp4', { size, hold: '1h', contentType: 'video/mp4' })
const url = await slot.link() // in the browser: await fetch(url, { method: 'PUT', body: file })

// when the browser says it is done
if (await slot.check()) {
  await db.tx(async (tx) => {
    await tx.with(slot).commit()
    await tx.table('uploads').insert({ space: spaceId, path: 'film.mp4' })
  })
}
```

```python
slot = await files.folder(space_id).reserve("film.mp4", size=size, hold="1h", content_type="video/mp4")
url = await slot.link()  # in the browser: await fetch(url, { method: 'PUT', body: file })

# when the browser says it is done
if await slot.check():
    async with db.tx() as tx:
        await tx.with_(slot).commit()
        await tx.table("uploads").insert({"space": space_id, "path": "film.mp4"})
```

```go
slot, err := files.Folder(spaceID).Reserve(ctx, "film.mp4", size, time.Hour, blobs.ContentType("video/mp4"))
url, err := slot.Link(ctx) // in the browser: await fetch(url, { method: 'PUT', body: file })

// when the browser says it is done
if there, err := slot.Check(ctx); err == nil && there {
	err = db.Tx(ctx, func(tx *sqldb.Tx) error {
		_, err := slot.In(tx).Commit(ctx)
		return err
	})
}
```

```rust
let slot = files.folder(space_id).key("film.mp4").content_type("video/mp4").reserve(size, Duration::from_hours(1))?;
let url = slot.link()?; // in the browser: await fetch(url, { method: 'PUT', body: file })

// when the browser says it is done
if slot.check()? {
    db.tx(|tx| tx.with(&slot).commit())?;
}
```

- Upload links accept only the exact reserved size, up to 5 GiB, until `hold` expires.
- Call `slot.check` before the transaction because it calls S3. Committing outside a transaction checks automatically.
- The link still works after commit, but writes nothing to the committed file.
- The store never reads those bytes, so the file's `etag` is not a SHA-256. Reads of that file are not checked either.
- Configure CORS on the bucket: allow your site's origin, the methods `PUT` and `GET`, and the header `content-type`.

Create a signed download link with `link` (up to 7 days). Anyone who has the link can read the file until it ends:

```ts
await files.link('42/report.pdf', { ttl: '5m', download: 'Report.pdf' })
```

```python
await files.link("42/report.pdf", ttl="5m", download="Report.pdf")
```

```go
url, found, err := files.Link(ctx, "42/report.pdf", 5*time.Minute, blobs.Download("Report.pdf"))
```

```rust
files.key("42/report.pdf").download("Report.pdf").link(Duration::from_mins(5))?;
```

## Protect deleted S3 objects for backups

Deleted files disappear from the store right away. Their S3 objects stay for `keep` (7 days by default), then delete in the background with retries until S3 answers.

> [!WARNING]
> **Keep deleted objects longer than your backups**
> Backups store rows, not S3 objects. A backup restored after `keep` expires will point to deleted objects.

A store deletes objects only under a prefix it wrote to first. So a restored backup opened elsewhere never deletes production files. A plain copy of the store's directory can delete them, because it counts as the same store. When a restored store permanently replaces the old one, open the set once with `adopt: true`.

## Scan a local directory

A directory indexes an existing folder on the store's machine without copying bytes or modifying anything under it.

```ts
const movies = store.directory('movies', { path: 'D:/Movies' })

const scan = await movies.scan() // { added: 3, changed: 1, removed: 0, skipped: 0, count: 1842, size: 2104332118016 }
const page = await movies.changes({ after: cursor }) // { items, next }
const file = await movies.get('Dune (2021)/Dune.mkv') // StoredFile | undefined
```

```python
movies = store.directory("movies", path="D:/Movies")

scan = await movies.scan()  # Scan(added=3, changed=1, removed=0, skipped=0, count=1842, size=2104332118016)
page = await movies.changes(after=cursor)  # Changes(items, next)
file = await movies.get("Dune (2021)/Dune.mkv")  # StoredFile | None
```

```go
movies, err := blobs.OpenDirectory(store, "movies", "D:/Movies")

scan, err := movies.Scan(ctx)                           // blobs.Scan{Added, Changed, Removed, Skipped, Count, Size}
page, err := movies.Changes(ctx, blobs.After(cursor))   // blobs.Changes{Items, Next}
file, found, err := movies.Get(ctx, "Dune (2021)/Dune.mkv") // *blobs.StoredFile
```

```rust
let movies = store.directory("movies").path("D:/Movies").open()?;

let scan = movies.scan()?; // Scan { added, changed, removed, skipped, count, size }
let page = movies.changes().after(&cursor).page()?; // Changes { items, next }
let file = movies.get("Dune (2021)/Dune.mkv")?; // Option<StoredFile>
```

Directory names share the namespace with file sets. The folder path is not stored, so you can reopen a moved folder at its new path. Opening does not scan. Use `every` to scan in the background:

```ts
const photos = store.directory('photos', { path: '/mnt/photos', every: '15m', ignore: ['*.part', '.*'] })
```

```python
photos = store.directory("photos", path="/mnt/photos", every="15m", ignore=["*.part", ".*"])
```

```go
photos, err := blobs.OpenDirectory(store, "photos", "/mnt/photos", blobs.Every(15*time.Minute), blobs.Ignore("*.part", ".*"))
```

```rust
let photos = store.directory("photos").path("/mnt/photos").every(Duration::from_secs(15 * 60)).ignore(["*.part", ".*"]).open()?;
```

Scans compare file size and modification time, and skip symlinks and other file systems. If a folder is missing or suddenly empty, the scan fails with `unavailable` and keeps the list. Call `forget()` to clear a truly emptied folder.

## Follow changes and read directory files

Read changes from a saved cursor to keep your database in sync:

```ts
let cursor = await state.get('movies.cursor') // yours, in kv or your database
for (;;) {
	const page = await movies.changes({ after: cursor })
	for (const { path, change, info } of page.items) await catalog.apply(path, change, info)
	if (page.items.length === 0) break
	cursor = page.next
	await state.set('movies.cursor', cursor)
}
```

```python
cursor = await state.get("movies.cursor")  # yours, in kv or your database
while True:
    page = await movies.changes(after=cursor)
    for item in page.items:
        await catalog.apply(item.path, item.change, item.info)
    if not page.items:
        break
    cursor = page.next
    await state.set("movies.cursor", cursor)
```

```go
for {
	page, err := movies.Changes(ctx, blobs.After(cursor))
	if err != nil {
		return err
	}
	for _, item := range page.Items {
		catalog.Apply(ctx, item.Path, item.Change, item.Info) // blobs.Added, blobs.Changed, blobs.Removed
	}
	if len(page.Items) == 0 {
		break
	}
	cursor = page.Next
}
```

```rust
loop {
    let page = movies.changes().after(&cursor).page()?;
    for item in &page.items {
        catalog.apply(&item.path, item.change, item.info.as_ref())?; // Change::Added, Changed, Removed
    }
    if page.items.is_empty() {
        break;
    }
    cursor = page.next;
}
```

Removed entries stay for 30 days. A cursor older than that fails with `too old`. Read again without `after`, and drop every path you kept that was not listed. Renames appear as `removed` then `added`.

Reads match file sets: `get` opens segment by segment without following symlinks and gives ETag `"d-<size>-<time>"`. If a file changes during a read, it fails with `conflict` unless `growing: true` is set. `list`, `head`, and `usage` read the stored list without touching disk.

Over a server, configure `--directory movies=/mnt/media`. Token clients open by name alone and cannot supply paths. A `read` token lists, reads, and follows changes, and cannot scan:

```ts
const movies = store.directory('movies') // over a token: the server's own folder
```

```python
movies = store.directory("movies")  # over a token: the server's own folder
```

```go
movies, err := blobs.OpenDirectory(store, "movies", "") // over a token: the server's own folder
```

```rust
// Rust opens the store in its own process, which always names its path.
```

On a copy node, a file that differs from the home's list fails with `unavailable`. So does every file of a `growing` directory. Read them on the home node.

## Limits and defaults

| What                 | Limit or default                      |
|----------------------|---------------------------------------|
| S3 multipart cutoff  | 64 MiB (3 tries per request)          |
| S3 upload link size  | 5 GiB max                             |
| S3 download link TTL | 7 days max                            |
| S3 deleted `keep`    | 7 days                                |
| Directory changes    | 1,000 items per page, 30 days removed |
| Directory `ignore`   | 64 patterns of 256 bytes              |
| Directory path       | 1 KiB, 16 segments                    |

## See also

- [Blobs](README.md): uploads, serving, ETags, and SHA-256 checks.
- [Caching](caching.md): `reserve`, slots, and `maxFolderSize`.
- [Backup and encryption keys](../operate/backup-and-keys.md): backing up rows and restoring stores.
- [API reference](../reference/api.md): every Blobs call in each language.
