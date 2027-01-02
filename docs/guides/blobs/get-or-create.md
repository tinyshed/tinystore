# Get or create

`getOrCreate` returns the file at a path, and on a miss it runs your
function, writes what it returns and returns that. If many requests miss the
same path at once, the function runs once and every request gets the same
file. It is part of the Blobs engine, and it works on any set of files: a
cache of converted pages, thumbnails, or a report that many readers ask for.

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

The answer is the same file that `get` returns, so ranges, ETags and serving
work as they do for any stored file.

## What `getOrCreate` does

| When `getOrCreate(path, fn)` is called | It                                                                        |
|----------------------------------------|---------------------------------------------------------------------------|
| a file is at the path                  | returns it, and runs nothing                                              |
| another call is running `fn`           | waits for it, in this process or through the server, and returns its file |
| the path is free                       | runs `fn`, writes what it returns, and returns that file                  |
| `fn` throws                            | throws, and every call that waited fails too; the next call runs `fn`     |

Ten requests that miss the same page in the same second start one
conversion. The other nine wait and then read the file it wrote (contract
BLOB-21).

## Make the file again when its input changes

Most files are built from something: a PDF from its source and a style, a
thumbnail from a picture. Pass what the file is made from as `input`, and a
call with another input makes the file again at the same path.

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

The store keeps a digest of the input beside the file, never the input. The
digest is the one [`once` takes](../kv/once.md#refuse-a-different-request-under-the-same-key):
the order of a map's keys doesn't matter, and every language gives the same
one.

| The file at the path                  | A call with `input`               | A call without it |
|---------------------------------------|-----------------------------------|-------------------|
| made from the same input              | returns it                        | returns it        |
| made from another input               | makes it again, over the old file | returns it        |
| put by hand, or made without an input | makes it again, over the old file | returns it        |
| kept by a release before inputs       | makes it again, over the old file | returns it        |

With `input`, you only get a file the store knows was made from that input
(contract BLOB-40). So don't `put` a file by hand at a path you call with an
`input`: the next call replaces it. A `copy` or a `rename` keeps what the
file was made from.

While one call builds, a call with another input waits for it, and then
builds its own.

## Serve the old file while the new one is made

With `serveStale`, a caller never waits for a rebuild. It gets the old file at
once, marked `stale`, and one call's function makes the new file in the
background (contract BLOB-41).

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

- When no file is at the path, there is nothing old to serve, so the call
  waits for the build like any other.
- If the background build fails, the old file stays and no caller sees the
  error. The next call starts another build, unless `backoff` holds it off.
- The build runs in your program, next to the caller. In Rust it runs on
  threads the store keeps, at most four at once. In `aio`, `serve_stale`
  takes a function that spawns it: `serve_stale(|build| drop(tokio::spawn(build)))`.
- Read the old file when you get it. Through a server, a file over about a
  megabyte is read after the answer, and a read that begins once the new file
  landed is a conflict.
- Without `input` the store can't tell an old file, so `serveStale` alone is
  `invalid`.

## Don't build a broken source again and again

`backoff` is how long the store waits after a failed build before it builds
the same input again, as a queue's `backoff` does for a failed job, but always
the same time. Until then every call with that input fails at once with the
kept error and runs nothing (contract BLOB-42). Without it, a source that can't
be built is built again by everyone who asks. It doesn't say how long a file
that was made stays: that is the set's `ttl`.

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

The kept error is a conflict with the original message, or the store's own
error when the function failed with one. Its facts carry `retryAt`, the time
in unix milliseconds when the next build may run. The store keeps it in its
file, so it holds in every process and after a restart. Another input builds
at once. A `put` or a `delete` of the path forgets the error, so delete the
path to try again sooner. With `serveStale`, callers get the old file
meanwhile.

## Give a file out without keeping it

Return `cache: false` with a file, and every call that waited for this run
gets that same file, while nothing is written: an older file at the path stays
as it is (contract BLOB-43). The next call runs its function again. Use it for
a stand-in while the real builder is down, which everyone would otherwise get
from then on.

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

- With `serveStale`, callers have the old file already, so nobody gets the
  stand-in, and a later call starts another build.
- A stand-in isn't a failure, so `backoff` doesn't hold off the next build.
- The bytes stay in the store's memory until the last of those calls is done
  with them, so keep a stand-in small. Through a server it must fit in one
  message, 64 MiB.

## Bound the builds

Forty different files asked for at once start forty builds. Open the set with
`builds`: `concurrency` is how many builds run at once, and `maxWaiting` is how
many more builds wait for their turn. Both count builds, not callers: a hundred
calls that wait for one file are one build.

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

Here two builds run and twenty wait. A call that needs one more build fails
with a limit error at once, so you can answer "busy, try later" (contract
BLOB-44). A call for a file that is already being built, or waits for its
turn, joins that build and never fails this way.

- The store counts the builds of every process and every handle of the set.
  The numbers belong to the handle, so a program opened with other numbers
  follows its own.
- Without `maxWaiting`, any number may wait.
- A stale file starts its background build only when a build can run at once.
  Otherwise the caller gets the old file and a later call starts the build.
- A build past its `timeout` gives up its place, even if its function is still
  running.

## What the function returns

The function returns what `put` takes: bytes, a stream, or the path of a file
on the store's machine. A stream or a file is written a piece at a time, so a
500 MiB conversion never sits in memory whole.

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

The content type and the meta of the call apply unless the function's result
gives its own. A result that the set cannot store, such as one past
`maxFileSize`, fails with a limit error for the caller and for every call that
waited, and nothing is written.

## When something else writes the path

While the function runs, the call holds the path. The file lands only if the
run still holds the path when it is written (contract BLOB-22). So the file
at the path is always the result of the run that held it.

| What happens while `fn` runs                    | Result                                                                    |
|-------------------------------------------------|---------------------------------------------------------------------------|
| a `put` of the path                             | the `put` wins, and every waiting call gets the `put`'s file              |
| a `put` of the path, and the calls gave `input` | the run's result is dropped, and one of the calls runs `fn` again         |
| a `delete` of the path                          | the run's result is dropped, and one of the waiting calls runs `fn` again |
| `fn` throws                                     | every waiting call fails with that error                                  |
| a waiting call times out or is cancelled        | it stops waiting, and the run goes on                                     |
| the run passed its `timeout`                    | its result is dropped, and its callers wait for the next run              |

A delete means that what was being made is stale, so `getOrCreate` does not
promise that `fn` runs exactly once. It promises that `fn` runs once while
the run holds the path, and that the file at the path comes from that run.

When `fn` throws, the caller gets its own error. A call that waited gets the
store's error as it is when `fn` threw one, and otherwise a conflict
(`ConflictError` in Bun and Python, `ErrConflict` in Go,
`ErrorKind::Conflict` in Rust) whose message contains the original one.
The next call runs `fn` again, so one bad document costs one conversion and
not one per waiting request.

## How long a run may take

A run holds its path for up to 10 minutes. Pass `timeout` for a function that
takes longer.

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

After `timeout`, the next call runs its own function. The first function goes
on, because the store cannot stop your code, but its result is dropped. A
function that runs forever therefore never holds its path for good.

The store that has the directory open knows who runs what, and writes none of
it down:

- If the process that holds the directory dies, the next open starts with no
  runs.
- Through a server, a run belongs to its connection. If the connection
  closes, the path is free at once and the next call runs the function. The
  SDK asks again on its next connection, so your function may run again.

## Where it runs

- Inside a database's transaction, `getOrCreate` fails with an invalid error,
  because the function would hold the transaction's writer.
- On a node that copies `blobs.db` from its home, it fails with an invalid
  error. Call it on the home.
- A call of the same path inside its own function fails with an invalid
  error, because it would wait for itself.

With the `async` feature, `aio`'s `get_or_create` takes an async function and
waits on no thread. If you drop its future while it waits, it stops waiting.
If you drop it while the function runs, the path is free again and nothing is
written. See [Rust with async](../../handbook/start/rust-async.md).

## Seeing it work

The store's own metrics count every call in
`tinystore_files_get_or_create_total{set, outcome}`, where `outcome` is
`hit` (the file was there), `stale` (an old file was served), `run` (the
function ran), `wait` (it waited for another call's run) or `failed`. `hit` plus `wait`, divided by
`run`, is what the cache saves. See
[the store's own metrics](../metrics/self-metrics.md).

## Limits and defaults

| What                 | Value                                      |
|----------------------|--------------------------------------------|
| `timeout`            | 10 minutes unless given                    |
| `input`              | none unless given; only its digest is kept |
| `serveStale`         | off unless set, and needs `input`          |
| `backoff`            | a failure isn't kept unless given          |
| `builds.concurrency` | no bound unless set, 1 at least            |
| `builds.maxWaiting`  | no bound unless set                        |
| a file not kept      | in memory; 64 MiB through a server         |

## See also

- [Blobs](README.md): the engine's overview.
- [Once](../kv/once.md): a function run once per key whose answer is a value,
  not a file.
- [Serving files](serving.md): ranges, ETags and conditional requests.
