# Get or create

`getOrCreate` returns the file at a path in the Blobs engine. On a miss, it runs your function once, saves the result, and returns it. Concurrent misses wait for that single build.

```ts
const pages = store.files('pages')

const page = await pages.getOrCreate(`${hash}.pdf`, async () => ({ data: await convert(doc), contentType: 'application/pdf' }))
return new Response(page.stream(), { headers: { etag: page.etag } })
```

```python
from tinystore import Fill

pages = store.files("pages")

page = await pages.get_or_create(f"{hash}.pdf", lambda: Fill(convert(doc), content_type="application/pdf"))
```

```go
pages, err := blobs.OpenFiles(store, "pages")

page, err := pages.GetOrCreate(ctx, hash+".pdf", func(ctx context.Context) (blobs.Fill, error) {
	pdf, err := convert(ctx, doc)
	return blobs.Fill{Data: pdf, ContentType: "application/pdf"}, err
})
```

```rust
let pages = store.files("pages").open()?;

let page = pages.key(&format!("{hash}.pdf")).content_type("application/pdf").get_or_create(|| convert(&doc))?;
```

| State of the path            | What `getOrCreate` does                                  |
|------------------------------|----------------------------------------------------------|
| File exists                  | Returns it and runs nothing.                             |
| Another call is running `fn` | Waits (in process or over server) and returns that file. |
| Path is free                 | Runs `fn`, writes the file, and returns it.              |
| `fn` throws                  | Every waiter fails too. The next call runs `fn` again.   |

The returned file supports ranges, ETags, and streaming like `get`.

## Rebuild when input changes

Pass `input` to rebuild a file at the same path whenever its source changes. Only the digest of `input` is saved, using the same JSON rules as [`once`](../kv/once.md#reject-a-different-request-on-the-same-key).

```ts
const input = { pages, style, version: 30 } // raise version when the code that builds changes
const pdf = await pdfs.getOrCreate('book/42.pdf', async () => ({ data: await latex(pages, style) }), { input })
```

```python
made_from = {"pages": pages, "style": style, "version": 30}  # raise version when the code that builds changes
pdf = await pdfs.get_or_create("book/42.pdf", lambda: Fill(latex(pages, style)), input=made_from)
```

```go
input := map[string]any{"pages": pages, "style": style, "version": 30} // raise version when the code that builds changes
pdf, err := pdfs.GetOrCreate(ctx, "book/42.pdf", build, blobs.Input(input))
```

```rust
let input = (&pages, &style, 30); // raise the version when the code that builds changes
let pdf = pdfs.key("book/42.pdf").input(&input).get_or_create(|| latex(&pages, &style))?;
```

A call with `input` rebuilds any file made from a different input or written without one. Do not `put` files by hand at a path managed with `input`. A `copy` or `rename` keeps the input digest.

While one build runs, a call with a different `input` waits for that build to finish, then runs its own.

To see why a file was built again, read the store's log at debug level. It says if the input changed, the file was gone, or it had no input.

## Serve stale files while rebuilding

Set `serveStale` with `input` to return the old file right away while one background build refreshes it.

```ts
const pdf = await pdfs.getOrCreate('book/42.pdf', build, { input, serveStale: true })
if (pdf.stale) console.log('the last version, while the new one is made')
```

```python
pdf = await pdfs.get_or_create("book/42.pdf", build, input=made_from, serve_stale=True)
if pdf.stale:
    print("the last version, while the new one is made")
```

```go
pdf, err := pdfs.GetOrCreate(ctx, "book/42.pdf", build, blobs.Input(input), blobs.ServeStale())
if pdf.Stale {
	log.Print("the last version, while the new one is made")
}
```

```rust
// the build may outlive the call, so its function owns what it uses
let pdf = pdfs.key("book/42.pdf").input(&input).serve_stale().get_or_create(move || latex(&pages, &style))?;
if pdf.stale() {
    println!("the last version, while the new one is made");
}
```

- When no file exists yet, the call waits for the first build.
- If the background build fails, the old file stays and no caller sees the error.
- Over a server connection, files larger than about 1 MiB are read after the response. If the new file lands first, that read fails with `conflict`.
- `serveStale` without `input` fails with `invalid`.
- In Rust, background builds run on up to four store threads. In async Rust, pass a spawner: `serve_stale(|build| drop(tokio::spawn(build)))`.

## Back off failures or skip caching

Pass `backoff` with `input` to pause retries after a failed build for a fixed span.

```ts
await pdfs.getOrCreate('book/42.pdf', build, { input, backoff: '10m' })
```

```python
await pdfs.get_or_create("book/42.pdf", build, input=made_from, backoff="10m")
```

```go
_, err = pdfs.GetOrCreate(ctx, "book/42.pdf", build, blobs.Input(input), blobs.Backoff(10*time.Minute))
```

```rust
pdfs.key("book/42.pdf").input(&input).backoff(Duration::from_mins(10)).get_or_create(|| latex(&pages, &style))?;
```

Until `retryAt`, calls with that same input fail right away with the kept error (a `conflict` error for non-store errors). The kept error lives in the store file across processes and restarts. Calling with another input runs right away. `put` or `delete` on the path clears the kept error. With `serveStale`, callers get the old file meanwhile.

To return a temporary stand-in without overwriting or saving it, return `cache: false` (`NoCache: true` in Go):

```ts
const build = async () => {
	const pdf = await latex(pages, style).catch(() => undefined)
	return pdf ? { data: pdf } : { data: await plainText(pages), cache: false }
}
```

```python
async def build() -> Fill:
    try:
        return Fill(await latex(pages, style))
    except BuilderDown:
        return Fill(plain_text(pages), cache=False)
```

```go
build := func(ctx context.Context) (blobs.Fill, error) {
	pdf, err := latex(ctx, pages, style)
	if err != nil {
		return blobs.Fill{Data: plainText(pages), NoCache: true}, nil
	}
	return blobs.Fill{Data: pdf}, nil
}
```

```rust
let build = || Ok::<_, tinystore::Error>(match latex(&pages, &style) {
    Ok(pdf) => Fill::bytes(pdf),
    Err(_) => Fill::bytes(plain_text(&pages)).cache(false),
});
```

Waiters get the same stand-in bytes from memory. With `serveStale`, callers already received the old file, so the stand-in is dropped. A stand-in is not a failure and does not trigger `backoff`. Over a server, stand-ins must fit in 64 MiB.

## Limit concurrent builds

Open the set with `builds` to cap how many builds run and wait at once. Both limits count builds, not callers waiting on the same path.

```ts
const pdfs = store.files('pdfs', { builds: { concurrency: 2, maxWaiting: 20 } })
```

```python
pdfs = store.files("pdfs", builds=tinystore.Builds(concurrency=2, max_waiting=20))
```

```go
pdfs, err := blobs.OpenFiles(store, "pdfs", blobs.Concurrency(2), blobs.MaxWaiting(20))
```

```rust
use tinystore::blobs::Builds;

let pdfs = store.files("pdfs").builds(Builds { concurrency: 2, max_waiting: Some(20) }).open()?;
```

A call that needs a build past `maxWaiting` fails right away with `limit`. A call joining an existing build never fails this way. Counts are shared across processes, while the limit values belong to each handle. A stale file starts a background build only if a slot is free right now.

## Stream large builds and handle races

Return a stream or a local file path to avoid holding large builds in memory:

```ts
await pages.getOrCreate(`${hash}.pdf`, async () => ({ path: await renderToFile(doc) }), { contentType: 'application/pdf' })
```

```python
await pages.get_or_create(f"{hash}.pdf", lambda: Fill(path=render_to_file(doc)), content_type="application/pdf")
```

```go
_, err = pages.GetOrCreate(ctx, hash+".pdf", func(ctx context.Context) (blobs.Fill, error) {
	file, err := renderToFile(ctx, doc)
	return blobs.Fill{Path: file}, err
}, blobs.ContentType("application/pdf"))
```

```rust
use tinystore::blobs::Fill;

pages.key(&format!("{hash}.pdf")).content_type("application/pdf").get_or_create(|| Ok::<_, tinystore::Error>(Fill::file(render_to_file(&doc)?)))?;
```

A run holds the path for 10 minutes by default. Pass `timeout` for slower builds:

```ts
await pages.getOrCreate(`${id}.mp4`, () => transcode(id), { timeout: '30m' })
```

```python
await pages.get_or_create(f"{id}.mp4", lambda: transcode(id), timeout="30m")
```

```go
_, err = pages.GetOrCreate(ctx, id+".mp4", transcode, blobs.Timeout(30*time.Minute))
```

```rust
pages.key(&format!("{id}.mp4")).timeout(Duration::from_secs(30 * 60)).get_or_create(|| transcode(&id))?;
```

Your function is told to stop when its `timeout` passes, when the store closes, or when its caller gives up:

```ts
await pages.getOrCreate(`${id}.mp4`, ({ signal }) => transcode(id, { signal }), { timeout: '30m' })
```

```python
async def build() -> Fill:
    return Fill(await transcode(id))  # cancelled here, as any task is


await pages.get_or_create(f"{id}.mp4", build, timeout="30m")
```

```go
_, err = pages.GetOrCreate(ctx, id+".mp4", func(ctx context.Context) (blobs.Fill, error) {
	return transcode(ctx, id) // this ctx ends
}, blobs.Timeout(30*time.Minute))
```

```rust
pages.key(&format!("{id}.mp4")).timeout(Duration::from_secs(30 * 60)).get_or_create(|| {
    let stop = CancellationToken::current();
    transcode(&id, || stop.is_cancelled())
})?;
```

A background build has no caller, so only the first two stop it. A plain Python function cannot be stopped and runs to its end. In async Rust, the future is dropped.

| Event while `fn` runs        | Result                                                                |
|------------------------------|-----------------------------------------------------------------------|
| `put`, calls gave no `input` | `put` wins, and waiters receive its file.                             |
| `put`, calls gave `input`    | Build result is dropped. One waiter runs `fn` again.                  |
| `delete`                     | Build result is dropped. One waiter runs `fn` again.                  |
| Waiter times out or cancels  | That waiter leaves. The build keeps running.                          |
| Build passes `timeout`       | It is told to stop and its slot frees. Callers wait for the next run. |
| Server connection drops      | Path frees at once. The SDK may retry on reconnect.                   |

Run state stays in memory only. A crash clears all active runs on the next open.

> [!WARNING]
> **Where `getOrCreate` fails with `invalid`**
> It fails inside a database transaction, on a copy node, or when calling the same path inside its own build function.

## Limits and defaults

| What                 | Value                               |
|----------------------|-------------------------------------|
| `timeout`            | 10 minutes                          |
| `input`              | none (only its digest is stored)    |
| `serveStale`         | off (requires `input`)              |
| `backoff`            | none (failures are not kept)        |
| `builds.concurrency` | unlimited (at least 1 when set)     |
| `builds.maxWaiting`  | unlimited                           |
| `cache: false` file  | in memory, 64 MiB max over a server |

## See also

- [Blobs](README.md): uploads, serving, expiry, and SHA-256 checks.
- [Once](../kv/once.md): run a function once per key for KV values.
- [Caching](caching.md): `idle`, `maxSize`, and `trim`.
- [Rust with async](../start/rust-async.md): `spawn` and dropped futures.
