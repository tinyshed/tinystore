## Blobs

`tinystore::aio::blobs` mirrors `tinystore::blobs`: the same `Files`,
`FilesBuilder`, `FileCall`, `List`, `All`, `StoredFile` and `Upload`, the same
verbs, and the same answers, `FileInfo`, `Page`, `Usage` and `Maintenance`,
which are plain data and are not written twice. Opening a set stays a plain
call; every call that reads, writes or waits is awaited.

A blobs write is more than its commit:

| Step                              | Blocking today                                                   | aio                                           |
|-----------------------------------|------------------------------------------------------------------|-----------------------------------------------|
| take 16 KiB of `Options::memory`  | waits up to 10 s on a condvar                                    | a waiter, woken when memory comes back        |
| a new content id, 1 write in 1000 | a commit of its own, the caller waits                            | the writer's completion                       |
| the bytes past 16 KiB             | written to `uploads/`, synced and renamed on the caller's thread | the pool: file I/O never runs on the executor |
| the commit that names them        | `File::write`, the caller waits                                  | the writer's completion, `File::submit`       |
| removing the bytes it freed       | unlinked on the caller's thread after the commit                 | the pool, after the completion                |

A file of 16 KiB or less is kept inline in `blobs.db`, so its put is the
budget and the commit: no thread is taken, and without a memory budget
nothing waits but the commit. A larger one is the pool's until its bytes are
durable, then the writer's.

The ETag does not change: it is the quoted SHA-256 of the bytes, and
`if_match` compares bytes, not writes. A path written A, then B, then A
again matches the first A's ETag. A guard against that is a revision or a
generation of its own, decided apart from this book; the row already keeps
one, `files.revision`, which every write of it takes.

### Files: put, create, head, delete

```rust
// blocking
let avatars = store.files("avatars").max_file_size(5 << 20).open()?;
let info = avatars.key("42.png").content_type("image/png").put(&png)?;
let created = avatars.create("43.png", &png)?; // false: a file was there
let head = avatars.head("42.png")?; // Option<FileInfo>
avatars.key("42.png").if_match(&info.etag).delete()?;
```

```rust
// aio
use tinystore::aio::Store;

let store = Store::open("data", Options::default())?;
let avatars = store.files("avatars").max_file_size(5 << 20).open()?; // opening stays a plain call
let info = avatars.key("42.png").content_type("image/png").put(png).await?; // png: Vec<u8>, moved in
let created = avatars.create("43.png", other).await?;
let head = avatars.head("42.png").await?;
avatars.key("42.png").if_match(&info.etag).delete().await?;
```

The bytes are owned, `impl AsRef<[u8]> + Send + 'static` (a `Vec<u8>`, a
`Bytes`, a `String`): past 16 KiB a pool thread writes them while the future
may be dropped, so it cannot borrow them, and the future is `'static`, for
`tokio::spawn`.

### StoredFile: get, read_all, read_at, the bytes as a stream

```rust
// blocking
let Some(mut file) = avatars.get("42.png")? else { return Ok(not_found()) };
let info = file.info().clone();
let body = file.read_all()?; // checked against its SHA-256
let read = file.read_at(&mut chunk, start)?; // a range: not checked
std::io::copy(&mut file, &mut response)?; // Read: the whole file, checked
```

```rust
// aio
let Some(mut file) = avatars.get("42.png").await? else { return Ok(not_found()) };
let info = file.info().clone();
let body = file.read_all().await?;
let read = file.read_at(&mut chunk, start).await?;
let body = axum::body::Body::from_stream(file); // Stream: 256 KiB a piece, the last `corrupt` if a byte changed
```

`StoredFile` is a `Stream<Item = Result<Vec<u8>>>` where the blocking one is
`Read`, read from where `seek` put it: from the first byte it is checked and
its last piece is held back until the hash matches (BLOB-02), from anywhere
else it is a range. `seek` stays plain, since it only moves where the next
read begins. The file stays the version `get` opened through a replace or a
delete (BLOB-03), as it does now.

`read_at` reads into the pool's own buffer and copies into the caller's when
it is done, so that a future dropped mid-read never leaves a pool thread
writing into memory the program has taken back: one copy of the range.

### Upload: upload, write, commit

```rust
// blocking
let mut upload = reports.key("2026-10/report.csv").content_type("text/csv").upload()?;
std::io::copy(&mut rows, &mut upload)?;
let info = upload.commit()?; // dropped without it, the upload aborts
```

```rust
// aio
let mut upload = reports.key("2026-10/report.csv").content_type("text/csv").upload().await?;
while let Some(chunk) = rows.next().await {
    upload.write(&chunk?).await?;
}
let info = upload.commit().await?; // dropped without it, the upload aborts
```

`write` takes the whole piece, as Bun's and Python's `upload.write(chunk)`
do: in memory while the file may stay inline, then on the pool into its file
of `uploads/`. A `write` dropped after it was polled still writes its piece,
and the next call waits for it, so the upload's bytes are always the ones the
program gave in their order. `commit` syncs and renames on the pool, then
commits at the writer. `abort` and dropping stay plain: they remove one file
of `uploads/`.

### Folders: list, all, usage, clear

```rust
// blocking
let user = media.folder("users").folder(42);
let page = user.list().prefix("photos/").page()?;
let usage = user.usage()?;
for file in media.all() {
    println!("{}", file?.path);
}
user.clear()?;
```

```rust
// aio
let user = media.folder("users").folder(42);
let page = user.list().prefix("photos/").page().await?;
let usage = user.usage().await?;
let mut files = media.all(); // a Stream, a page read at a time
while let Some(file) = files.next().await {
    println!("{}", file?.path);
}
user.clear().await?;
```

### Copies and expiry

```rust
// blocking
docs.copy("notes.md", "notes (copy).md")?;
docs.key("final.md").if_match(&final_.etag).rename_from("draft.md")?;
reports.expire("report.csv", Duration::from_hours(1))?;
```

```rust
// aio
docs.copy("notes.md", "notes (copy).md").await?;
docs.key("final.md").if_match(&final_.etag).rename_from("draft.md").await?;
reports.expire("report.csv", Duration::from_hours(1)).await?;
```

### Maintenance

```rust
// blocking: a store opened with background: false
let done = tinystore::blobs::maintain(&store)?;
```

```rust
// aio
let done = tinystore::aio::blobs::maintain(&store).await?;
```

### Every call

Runs: plain, no I/O; inline, on the polling thread; pool, the store's read
pool; writer, the file's writer through its completion; waiter, a waker in a
queue and no thread. 25 calls are awaited; the rest are builders, options
and the open. On a node whose blobs.db is a copy, a write passes to its home
in a blocking round trip, so there every write runs on the pool.

| Blocking                                                      | aio                                                                         | Runs                                 | Dropped                                                  |
|---------------------------------------------------------------|-----------------------------------------------------------------------------|--------------------------------------|----------------------------------------------------------|
| `Store::files(name) -> FilesBuilder`                          | `aio::Store::files(name) -> FilesBuilder`                                   | plain                                | -                                                        |
| `FilesBuilder::ttl(Duration) -> Self`                         | the same                                                                    | plain                                | -                                                        |
| `FilesBuilder::max_file_size(u64) -> Self`                    | the same                                                                    | plain                                | -                                                        |
| `FilesBuilder::open() -> Result<Files>`                       | `open() -> Result<Files>`, not awaited                                      | blocking, at start                   | -                                                        |
| `Files::folder(impl Key) -> Files`                            | the same                                                                    | plain                                | -                                                        |
| `Files::key(&str) -> FileCall`                                | the same                                                                    | plain                                | -                                                        |
| `Files::put(path, impl AsRef<[u8]>) -> Result<FileInfo>`      | `async fn put(path, impl AsRef<[u8]> + Send + 'static) -> Result<FileInfo>` | waiter, pool past 16 KiB, writer     | polled, it commits; its answer is lost                   |
| `Files::create(path, impl AsRef<[u8]>) -> Result<bool>`       | `async fn create(path, impl AsRef<[u8]> + Send + 'static) -> Result<bool>`  | waiter, pool past 16 KiB, writer     | polled, it commits                                       |
| `Files::upload(path) -> Result<Upload>`                       | `async fn upload(path) -> Result<Upload>`                                   | waiter                               | leaves the queue, holds nothing                          |
| `Files::get(path) -> Result<Option<StoredFile>>`              | `async fn get(path) -> Result<Option<StoredFile>>`                          | inline, the pool to open a file      | stops; a file it opened is closed                        |
| `Files::head(path) -> Result<Option<FileInfo>>`               | `async fn head(path) -> Result<Option<FileInfo>>`                           | inline                               | answered in its first poll                               |
| `Files::delete(path) -> Result<()>`                           | `async fn delete(path) -> Result<()>`                                       | writer                               | polled, it commits                                       |
| `Files::copy(from, to) -> Result<FileInfo>`                   | `async fn copy(from, to) -> Result<FileInfo>`                               | writer                               | polled, it commits                                       |
| `Files::rename(from, to) -> Result<FileInfo>`                 | `async fn rename(from, to) -> Result<FileInfo>`                             | writer                               | polled, it commits                                       |
| `Files::expire(path, Duration) -> Result<bool>`               | `async fn expire(path, Duration) -> Result<bool>`                           | writer                               | polled, it commits                                       |
| `Files::list() -> List`                                       | the same                                                                    | plain                                | -                                                        |
| `Files::all() -> All`, an `Iterator`                          | `all() -> All`, a `Stream`                                                  | plain                                | -                                                        |
| `Files::usage() -> Result<Usage>`                             | `async fn usage() -> Result<Usage>`                                         | pool                                 | stops, its reader back (STORE-09)                        |
| `Files::clear() -> Result<()>`                                | `async fn clear() -> Result<()>`                                            | writer                               | polled, it commits                                       |
| `FileCall::content_type`, `meta`, `ttl`, `if_match`, `size`   | the same                                                                    | plain                                | -                                                        |
| `FileCall::put(impl AsRef<[u8]>) -> Result<FileInfo>`         | `async fn put(impl AsRef<[u8]> + Send + 'static) -> Result<FileInfo>`       | waiter, pool past 16 KiB, writer     | polled, it commits                                       |
| `FileCall::create(impl AsRef<[u8]>) -> Result<bool>`          | `async fn create(impl AsRef<[u8]> + Send + 'static) -> Result<bool>`        | waiter, pool past 16 KiB, writer     | polled, it commits                                       |
| `FileCall::upload() -> Result<Upload>`                        | `async fn upload() -> Result<Upload>`                                       | waiter                               | leaves the queue, holds nothing                          |
| `FileCall::delete() -> Result<()>`                            | `async fn delete() -> Result<()>`                                           | writer                               | polled, it commits                                       |
| `FileCall::copy_from(from) -> Result<FileInfo>`               | `async fn copy_from(from) -> Result<FileInfo>`                              | writer                               | polled, it commits                                       |
| `FileCall::rename_from(from) -> Result<FileInfo>`             | `async fn rename_from(from) -> Result<FileInfo>`                            | writer                               | polled, it commits                                       |
| `List::prefix`, `after`, `limit`                              | the same                                                                    | plain                                | -                                                        |
| `List::page() -> Result<Page>`                                | `async fn page() -> Result<Page>`                                           | pool                                 | stops, its reader back                                   |
| `All::next() -> Option<Result<FileInfo>>`                     | `Stream::poll_next`, the same item                                          | pool, a page at a time               | the page under way stops                                 |
| `StoredFile::info() -> &FileInfo`                             | the same                                                                    | plain                                | -                                                        |
| `StoredFile::read_all() -> Result<Vec<u8>>`                   | `async fn read_all() -> Result<Vec<u8>>`                                    | inline for an inline body, else pool | stops between pieces of 256 KiB                          |
| `StoredFile::read_at(&mut [u8], offset) -> io::Result<usize>` | `async fn read_at(&mut [u8], offset) -> io::Result<usize>`                  | inline for an inline body, else pool | its one read ends, its bytes dropped                     |
| `Read::read` on `StoredFile`                                  | `Stream<Item = Result<Vec<u8>>>` on `StoredFile`                            | inline for an inline body, else pool | the piece under way ends, the file closes                |
| `Seek::seek` on `StoredFile`                                  | `seek(SeekFrom) -> io::Result<u64>`                                         | plain                                | -                                                        |
| `Write::write` on `Upload`                                    | `async fn write(&[u8]) -> Result<()>`                                       | inline to 16 KiB, then pool          | polled, its piece is written; the next call waits for it |
| `Upload::commit() -> Result<FileInfo>`                        | `async fn commit() -> Result<FileInfo>`                                     | pool past 16 KiB, then writer        | polled, it commits; unpolled, the upload aborts          |
| `Upload::abort()`, and dropping it                            | the same, not awaited                                                       | plain: one file removed              | -                                                        |
| `blobs::maintain(&Store) -> Result<Maintenance>`              | `aio::blobs::maintain(&Store) -> Result<Maintenance>`, awaited              | pool                                 | polled, it runs to its end                               |

### Across the four

The SDKs do not change. Over the pipe every blobs call already runs on a
worker (`wire/blobs.rs:26`), a read and an upload as streams; aio is what a
Rust program gets in place of those workers, and its `upload.write(chunk)`
and the file as a stream are the words Bun and Python already use.
