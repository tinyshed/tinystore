# Traces

One request touches many places: the HTTP handler logs to `api`, a job it
adds logs to `worker`, an audit event goes to `audit`. A trace ties them
together: every line logged and event appended inside a traced call carries
its trace id, and one query reads them all back, in order, across every
stream.

```ts
const traceId = request.headers.get('traceparent')?.split('-')[1] ?? randomTraceId()

await withTrace({ traceId, spanId }, async () => {
	log.info('checkout started', { cart: cart.id }) // carries traceId, after any await too
	await audit.append('order.created', { order: order.id })
})
```

```python
with tinystore.trace(trace_id=trace_id, span_id=span_id):
    log.info("checkout started", cart=cart.id)  # carries trace_id, after any await too
    await audit.append("order.created", {"order": order.id})
```

```go
ctx = records.WithTrace(ctx, traceID, spanID)
log.InfoContext(ctx, "checkout started", "cart", cart.ID) // the context carries it
_, err = audit.Append(ctx, "order.created", records.Fields{"order": order.ID})
```

```rust
let _request = tracing::info_span!("request", trace_id = %trace_id, span_id = %span_id).entered();
tracing::info!(cart = cart.id, "checkout started"); // the span's trace
```

| Language   | The trace travels in                                  |
|------------|-------------------------------------------------------|
| TypeScript | `withTrace`, through every `await` inside it          |
| Python     | a `contextvars` variable, `with tinystore.trace(…)`   |
| Go         | the `context.Context`: use `log.InfoContext(ctx, …)`  |
| Rust       | a `tracing` span with `trace_id` and `span_id` fields |

The ids are a `traceparent` header's: 32 hex digits for the trace, 16 for the
span. An id that is not hex of that length is no trace, as W3C's
`traceparent` ignores it. An event given its own ids keeps them.

## Reading one request

```ts
const steps = await store.events().list({ since: '24h', traceId })
for (const e of steps.items) console.log(e.at, e.stream, e.name, e.message ?? '', e.fields)
```

```python
steps = await store.events().list(since="24h", trace_id=trace_id)
for e in steps.items:
    print(e.at, e.stream, e.name, e.message or "", e.fields)
```

```go
steps, err := events.List(ctx, records.Query{Since: 24 * time.Hour, TraceID: traceID})
```

```rust
let steps = store.all_events()?.list().since(Duration::from_hours(24)).trace_id(trace).page()?;
```

```text
16:42:24.094  api     log            checkout started  { cart: 7 }
16:42:24.101  audit   order.created                    { order: 41 }
16:42:25.310  worker  log            receipt sent      { order: 41 }
```

One request out of millions is cheap to find, because the store opens only
the blocks that may hold its trace, as [Reading only what can
match](../../handbook/inside/how-logs-and-metrics-pack.md#reading-only-what-can-match)
explains.

## The calls of a request

A request that reads one row at a time logs the same lines as a request that
reads once. Open the store with `traceCalls`, and it also keeps the calls that
your program makes inside a trace:

```ts
const store = await open('./data', { traceCalls: { sample: 0.01, slowerThan: '200ms' } })

const seen = await store.calls({ traceId })
console.log(seen.summary())
```

```python
store = await tinystore.open("./data", trace_calls={"sample": 0.01, "slower_than": "200ms"})

seen = await store.calls(trace_id=trace_id)
print(seen.summary())
```

```go
store, err := tinystore.Open(ctx, "./data",
	tinystore.TraceCalls(tinystore.Sample(0.01), tinystore.SlowerThan(200*time.Millisecond)))

seen, err := store.Calls(ctx, traceID)
fmt.Println(seen.Summary())
```

```rust
// Rust has no traceCalls: a span around the work is timed by your tracing subscriber
```

```text
51 calls, 14 ms
  ×50 sql.one app select title from pages where id = ?  (9 ms)
   ×1 sql.all app select id from pages  (1 ms)
```

- `sample` keeps a share of the traces, here one in a hundred. The trace's id
  picks them, so every process keeps the same ones.
- `slowerThan` keeps a trace that took longer, from its first call to its last
  answer. A trace that either option takes is kept.
- `traceCalls: true` (`TraceCalls()` in Go) keeps every trace, for
  development.
- Without `traceCalls`, nothing is kept, and a call costs the same as before.

`seen.count` is the number of calls, and `seen.calls` has the lines of the
summary as data. A trace that wasn't kept has a count of 0. The calls are
summed by method, name and statement. They contain the text of a statement
with a `?` for each value, and never a value or a key.

They are events of the stream `tinystore_calls`, which keeps them for 7 days,
so another process and the command line can read them too:

```sh
tinystore events ./data list tinystore_calls --since 1h
```

A trace has no end that the store could see. Its calls are written once it has
made none for a second, or after 10 seconds when it goes on. `store.calls`
writes what this process still holds of the trace before it reads, and the
store's close writes the rest. A crash loses what wasn't written yet.

The time of a call includes its wait for the writer or a reader. The summary
doesn't show how much of it was waiting. Rust programs call the engines
directly, so this is a feature of the SDKs. To count the calls in a test, use
[`recordCalls`](../testing.md#count-the-calls-of-a-request).

## Across processes

A job carries the trace into the worker that runs it if the program puts it
in the job and opens a trace around the work:

```ts
await emails.add({ order: order.id, traceId })
emails.work(async ({ traceId, order }) => withTrace({ traceId }, () => sendReceipt(order)))
```

```python
await emails.add(Email(order=order.id, trace_id=trace_id))


async def send(job):
    with tinystore.trace(trace_id=job.value.trace_id):
        await send_receipt(job.value.order)
```

```go
_, err = emails.Add(ctx, Email{Order: order.ID, TraceID: traceID})
// in the worker:
ctx = records.WithTrace(ctx, job.Value.TraceID, "")
```

```rust
emails.add(&Email { order: order.id, trace_id: trace_id.to_string() })?;
// in the worker:
let _span = tracing::info_span!("job", trace_id = %job.value.trace_id).entered();
```

The worker's lines then read back with the request's. A span id may be left
out.

## See also

- [Records](README.md): the engine's overview.
- [Reading](reading.md): every condition of a query.
- [Testing](../testing.md): the same summary in a test.
