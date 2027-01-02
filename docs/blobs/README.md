# Blobs

Store user uploads, avatars, PDFs, or reports by path under `blobs/` in the store directory. Writes are atomic, whole reads check SHA-256, and every file carries an ETag fingerprint.

```ts
const avatars = store.files('avatars', { maxFileSize: '5MiB' })

await avatars.folder('users', 42).put('avatar.png', request.body!, { contentType: 'image/png' })
const file = await avatars.folder('users', 42).get('avatar.png') // StoredFile | undefined
await avatars.folder('users', 42).clear() // every file of user 42
```

```python
avatars = store.files("avatars", max_file_size="5MiB")

await avatars.folder("users", 42).put("avatar.png", request.stream(), content_type="image/png")
file = await avatars.folder("users", 42).get("avatar.png")  # StoredFile | None
await avatars.folder("users", 42).clear()  # every file of user 42
```

```go
avatars, err := blobs.OpenFiles(store, "avatars", blobs.MaxFileSize(5<<20))

_, err = avatars.Folder("users", 42).Put(ctx, "avatar.png", r.Body, blobs.ContentType("image/png"))
file, found, err := avatars.Folder("users", 42).Get(ctx, "avatar.png") // io.ReadSeekCloser
err = avatars.Folder("users", 42).Clear(ctx)                          // every file of user 42
```

```rust
let avatars = store.files("avatars").max_file_size(5 << 20).open()?;

avatars.folder("users").folder(42).key("avatar.png").content_type("image/png").put(&png)?;
let file = avatars.folder("users").folder(42).get("avatar.png")?; // Option<StoredFile>
avatars.folder("users").folder(42).clear()?; // every file of user 42
```

Files up to 16 KiB live as rows in `blobs/blobs.db`. Larger files live under `blobs/objects/`. Use `db.files` instead when a file must commit with SQL rows.

## Upload files safely

Use `put` for bytes, text, or a stream. Use `upload` when bytes arrive over time and should appear only at `commit`.

```ts
await using upload = await reports.upload('2026-10/report.csv', { contentType: 'text/csv' })
for await (const chunk of rows) await upload.write(chunk)
await upload.commit() // the file appears now; leaving the block without commit aborts
```

```python
async with reports.upload("2026-10/report.csv", content_type="text/csv") as upload:
    async for chunk in rows:
        await upload.write(chunk)
    await upload.commit()  # leaving the block without it aborts
```

```go
upload, err := reports.Upload(ctx, "2026-10/report.csv", blobs.ContentType("text/csv"))
defer upload.Abort() // does nothing after Commit
_, err = io.Copy(upload, rows)
info, err := upload.Commit(ctx)
```

```rust
let mut upload = reports.key("2026-10/report.csv").content_type("text/csv").upload()?;
std::io::copy(&mut rows, &mut upload)?;
let info = upload.commit()?; // dropped without it, the upload aborts
```

- Readers never see half a file, even after a crash. `commit` checks the size, syncs the bytes, and publishes the file in one commit.
- Aborted or crashed uploads leave nothing. The next open removes stray bytes. On Windows, locked files clear in the background once released.
- Uploads use bounded buffers of 64 KiB to 1 MiB. Memory does not grow with file size.
- Pass `size` (such as `Content-Length`) to reject a shorter or longer body with `invalid`. Pass `maxFileSize` to reject files over a bound with `limit`.
- Sizes use `KiB`, `MiB`, `GiB`, or `TiB`. `'2GB'` fails with `invalid`.
- The store keeps 1 GiB of disk free by default (`keep_free`). A write that leaves less fails with `limit`.

Put the user's original file name in `meta`, never in the path.

```ts
await reports.put('invoice.pdf', pdf, { contentType: 'application/pdf', meta: { name: 'Счёт №42.pdf' } })
```

```python
await reports.put("invoice.pdf", pdf, content_type="application/pdf", meta={"name": "Счёт №42.pdf"})
```

```go
_, err = reports.Put(ctx, "invoice.pdf", bytes.NewReader(pdf), blobs.ContentType("application/pdf"),
	blobs.Meta(map[string]string{"name": "Счёт №42.pdf"}))
```

```rust
reports.key("invoice.pdf").content_type("application/pdf").meta("name", "Счёт №42.pdf").put(&pdf)?;
```

Folders group files by owner. `folder('users', 42)` never matches `users/420`. An empty segment fails with `invalid`, so a missing id cannot clear every user's folder.

Paths are separated by `/`. Empty segments, `.`, and `..` fail with `invalid`. Paths are case-sensitive on every OS, so `Photo.jpg` and `photo.jpg` are two files. `CON` is a valid path too.

`list` returns up to 1,000 files in byte order. `prefix` matches plain text, so `'photos/1'` matches `'photos/10.jpg'`. `clear` removes a folder at once.

## Serve files and ranges

Each file carries `size`, `etag` (a content fingerprint for caching), `contentType`, `lastModified`, `expires`, and `meta`. Your handler checks permissions and sends the bytes.

```ts
Bun.serve({
	async fetch(request) {
		const user = await signedIn(request) // yours
		const file = await avatars.get(`${user.id}.png`)
		if (!file) return new Response('not found', { status: 404 })
		if (request.headers.get('if-none-match') === file.etag) return new Response(null, { status: 304 })
		return new Response(file.stream(), {
			headers: { 'content-type': file.contentType, etag: file.etag, 'content-length': String(file.size) },
		})
	},
})
```

```python
@app.get("/avatar")
async def avatar(request: Request) -> Response:
    user = await signed_in(request)  # yours
    file = await avatars.get(f"{user.id}.png")
    if file is None:
        return Response("not found", status_code=404)
    if request.headers.get("if-none-match") == file.etag:
        return Response(status_code=304)
    headers = {"etag": file.etag, "content-length": str(file.size)}
    return StreamingResponse(file, media_type=file.content_type, headers=headers)  # Starlette's
```

```go
file, found, err := avatars.Get(ctx, fmt.Sprintf("%d.png", user.ID))
if err != nil || !found {
	http.NotFound(w, r)
	return
}
defer file.Close()
w.Header().Set("Content-Type", file.ContentType)
w.Header().Set("ETag", file.ETag)
http.ServeContent(w, r, "", file.LastModified, file) // Range, If-None-Match and If-Modified-Since
```

```rust
let Some(mut file) = avatars.get(&format!("{}.png", user.id))? else {
    return Ok(not_found());
};
let info = file.info().clone();
let body = file.read_all()?; // checked against its SHA-256
Ok(response(200, &info.content_type, &info.etag, body))
```

In the store's own process, `get` keeps the opened version alive through replace, delete, or expiry. This holds on Windows too.

Over a server connection, `get` sends the bytes right away if they fit in about 1 MiB. Larger files read on demand using the ETag from `get`. If the file changed or went away first, the read fails with `conflict`.

For video seeking or resumed downloads, read a range:

```ts
const range = parseRange(request.headers.get('range'), file.size) // yours: { start, end }
return new Response(file.slice(range.start, range.end).stream(), {
	status: 206,
	headers: { 'content-range': `bytes ${range.start}-${range.end - 1}/${file.size}`, etag: file.etag },
})
```

```python
start, end = parse_range(request.headers["range"], file.size)  # yours
return StreamingResponse(file.slice(start, end), status_code=206, media_type=file.content_type,
                         headers={"content-range": f"bytes {start}-{end - 1}/{file.size}", "etag": file.etag})
```

```go
http.ServeContent(w, r, "", file.LastModified, file) // reads the Range header itself
```

```rust
let mut chunk = vec![0; (end - start) as usize];
let read = file.read_at(&mut chunk, start)?;
```

> [!WARNING]
> **Serve user uploads safely**
> Serving an uploaded `text/html` or `image/svg+xml` file inline from your origin runs its scripts with your users' cookies. Send `content-disposition: attachment; filename="…"`, serve from a separate origin, or detect and set a safe type yourself.

Use `head` to read metadata without touching file bytes.

## Copy, rename, and expire files

`copy` creates a new name that shares the same bytes. `rename` copies and deletes in one write.

```ts
await docs.copy('notes.md', 'notes (copy).md') // FileInfo; no bytes are copied
await docs.rename('draft.md', 'final.md') // ConflictError if final.md is there
```

```python
await docs.copy("notes.md", "notes (copy).md")
await docs.rename("draft.md", "final.md")
```

```go
_, err = docs.Copy(ctx, "notes.md", "notes (copy).md")
_, err = docs.Rename(ctx, "draft.md", "final.md")
```

```rust
docs.copy("notes.md", "notes (copy).md")?;
docs.rename("draft.md", "final.md")?;
```

A copy outlives its source. Both paths must stay in the same set. Unlike `put` and `upload`, `copy` and `rename` fail with `conflict` when the target exists unless you pass `ifMatch`.

Set a default `ttl` on the set, or override it per file:

```ts
const reports = store.files('reports', { ttl: '24h' })

await reports.put('report.csv', csv) // expires 24 hours from now
await reports.put('report.csv', csv, { ttl: '7d' }) // its own term
await reports.expire('report.csv', '1h') // from now; a Date for a time
```

```python
reports = store.files("reports", ttl="24h")

await reports.put("report.csv", csv)
await reports.put("report.csv", csv, ttl="7d")
await reports.expire("report.csv", "1h")  # a datetime for a time
```

```go
reports, err := blobs.OpenFiles(store, "reports", blobs.TTL(24*time.Hour))

_, err = reports.Put(ctx, "report.csv", csv)
_, err = reports.Put(ctx, "report.csv", csv, blobs.TTL(7*24*time.Hour))
err = reports.Expire(ctx, "report.csv", time.Hour) // ExpireAt for a time
```

```rust
let reports = store.files("reports").ttl(Duration::from_hours(24)).open()?;

reports.put("report.csv", &csv)?;
reports.key("report.csv").ttl(Duration::from_hours(24 * 7)).put(&csv)?;
reports.expire("report.csv", Duration::from_hours(1))?;
```

An expired file disappears right away for `get` and `head`. Background work deletes unreferenced bytes within a minute. Deleting a missing path is not an error. Bytes remain while any copy or open reader still holds them.

## Check hashes and prevent overwrites

A whole read from byte zero hashes every byte and holds back the final bytes until the SHA-256 matches.

```ts
const file = await docs.get('contract.pdf')
try {
	const bytes = await file!.bytes() // hashed as it is read
} catch (err) {
	if (err instanceof CorruptError) return restoreFromBackup('contract.pdf')
	throw err
}
```

```python
file = await docs.get("contract.pdf")
try:
    data = await file.read()  # hashed as it is read
except tinystore.CorruptError:
    return await restore_from_backup("contract.pdf")
```

```go
file, found, err := docs.Get(ctx, "contract.pdf")
defer file.Close()
data, err := io.ReadAll(file) // hashed as it is read
var e *tinystore.Error
if errors.As(err, &e) && e.Kind == tinystore.Corrupt {
	return restoreFromBackup("contract.pdf")
}
```

```rust
let mut file = docs.get("contract.pdf")?.expect("contract.pdf");
match file.read_all() {
    Err(err) if err.kind() == ErrorKind::Corrupt => restore_from_backup("contract.pdf"),
    other => other.map(|_| ()),
}?;
```

If a byte changed on disk, the read fails with `corrupt` before finishing. Streaming clients see a cut download instead of a whole damaged file. Ranges, `slice`, and seeks are not checked.

A background scrub reads every file on the store's disk once in 30 days. It logs damage once, with the paths that share those bytes. Files in S3 are not scrubbed. Files locked briefly by another program (like a Windows virus scanner) are skipped. The next pass checks them.

Pass `ifMatch` to avoid overwriting someone else's edit:

```ts
const doc = await docs.head('notes.md')
await docs.put('notes.md', edited, { ifMatch: doc!.etag }) // ConflictError if someone saved first
```

```python
doc = await docs.head("notes.md")
await docs.put("notes.md", edited, if_match=doc.etag)
```

```go
doc, found, err := docs.Head(ctx, "notes.md")
_, err = docs.Put(ctx, "notes.md", strings.NewReader(edited), blobs.IfMatch(doc.ETag))
```

```rust
let doc = docs.head("notes.md")?.expect("notes.md");
docs.key("notes.md").if_match(&doc.etag).put(&edited)?;
```

ETags depend on the bytes alone. Writing back the exact same bytes leaves the ETag unchanged. Use `create` when a file should be written only if no file exists at that path:

```ts
const created = await docs.create('invoices/2026-0042.pdf', pdf) // false when a file was there
```

```python
created = await docs.create("invoices/2026-0042.pdf", pdf)
```

```go
created, err := docs.Create(ctx, "invoices/2026-0042.pdf", bytes.NewReader(pdf))
```

```rust
let created = docs.create("invoices/2026-0042.pdf", &pdf)?;
```

## Errors

| Error             | When                                                                      | What to do                       |
|-------------------|---------------------------------------------------------------------------|----------------------------------|
| `invalid`         | bad name, path, folder, or size, or wrong body length                     | fix the call                     |
| `not found`       | `copy` or `rename` from a missing path                                    | check the path                   |
| `conflict`        | bad `ifMatch`, target exists, or file changed after `get` over connection | read again and decide            |
| `limit`           | past `maxFileSize`, or disk falls below `keep_free`                       | write less or free disk space    |
| `corrupt`         | whole read fails SHA-256 check                                            | restore from backup              |
| `outcome unknown` | commit failed after the write ran                                         | call `head` before writing again |

## Limits and defaults

| What                  | Limit or default                                  |
|-----------------------|---------------------------------------------------|
| Path length, segments | 1 KiB, 16 segments                                |
| `contentType`         | 256 bytes (`application/octet-stream` by default) |
| `meta`                | 2 KiB total                                       |
| `list` page           | 1,000 files                                       |
| Inline row threshold  | up to 16 KiB in `blobs.db`, larger in `objects/`  |
| Free disk kept        | 1 GiB (`keep_free`)                               |
| Background scrub      | every file on disk once in 30 days                |

## See also

- [Caching and reservations](caching.md): `idle`, `maxSize`, `whenFull`, `reserve`, and `maxFolderSize`.
- [Get or create](get-or-create.md): build missing files once across concurrent callers.
- [S3 and directories](s3-and-directories.md): object storage and local disk folders.
- [API reference](../reference/api.md): every Blobs call in each language.
