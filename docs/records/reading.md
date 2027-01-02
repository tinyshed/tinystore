# Reading records

Use this page to search logs, count errors, inspect latency percentiles, group user sessions, or copy events elsewhere. `store.events()` reads across all streams, and `store.events('name')` reads one.

```ts
const page = await store.events().list({ since: '1h', minLevel: 'warn' }) // { items, next }
const more = await store.events().list({ since: '1h', minLevel: 'warn', after: page.next })

for await (const event of store.events().all({ since: '24h', search: 'connection reset' })) show(event)
const mine = await audit.list({ where: { user: 42 }, newest: true, limit: 50 })
```

```python
page = await store.events().list(since="1h", min_level="warn")  # Page(items, next)
more = await store.events().list(since="1h", min_level="warn", after=page.next)

async for event in store.events().all(since="24h", search="connection reset"):
    show(event)
mine = await audit.list(where={"user": 42}, newest=True, limit=50)
```

```go
events, err := records.OpenAllEvents(store)
page, err := events.List(ctx, records.Query{Since: time.Hour, MinLevel: slog.LevelWarn})
more, err := events.List(ctx, records.Query{Since: time.Hour, MinLevel: slog.LevelWarn, After: page.Next})

for event, err := range events.All(ctx, records.Query{Since: 24 * time.Hour, Search: "connection reset"}) {
	show(event, err)
}
mine, err := audit.List(ctx, records.Query{Where: records.Where{"user": 42}, Newest: true, Limit: 50})
```

```rust
let page = store.all_events()?.list().since(Duration::from_hours(1)).min_level(Level::WARN).page()?;
for event in store.all_events()?.list().since(Duration::from_hours(24)).search("connection reset").all() {
    show(event?);
}
let mine = audit.list().filter("user", &42).newest().limit(50).page()?;
```

## Filter queries and where clauses

A query combines `since` (or `from` and `to`), `streams`, `names`, `minLevel`, `traceId`, `where`, `search`, `newest`, `limit`, and `after`. `where` checks top-level keys in both `fields` and `context` by exact JSON value.

```ts
await api.aggregate({ names: ['call'], since: '1d', by: ['op'], where: { op: ['grading.works', 'drafts.get'] } })
await api.list({ since: '1d', where: { userId: [7, 12, 31], route: { prefix: '/admin' }, env: { not: 'test' } } })
await api.list({ since: '1d', where: { tags: [['a', 'b']] } }) // the list ['a', 'b'] itself
```

```python
await api.aggregate(names=["call"], since="1d", by=["op"], where={"op": ["grading.works", "drafts.get"]})
await api.list(since="1d", where={"userId": [7, 12, 31], "route": {"prefix": "/admin"}, "env": {"not": "test"}})
await api.list(since="1d", where={"tags": [["a", "b"]]})  # the list ["a", "b"] itself
```

```go
api.Aggregate(ctx, records.Query{Names: []string{"call"}, Since: 24 * time.Hour, By: []string{"op"},
	Where: records.Where{"op": records.OneOf("grading.works", "drafts.get")}})
api.List(ctx, records.Query{Since: 24 * time.Hour,
	Where: records.Where{"userId": []int{7, 12, 31}, "route": records.Prefix("/admin"), "env": records.Not("test")}})
api.List(ctx, records.Query{Since: 24 * time.Hour, Where: records.Where{"tags": [][]string{{"a", "b"}}}})
```

```rust
use tinystore::{Not, Prefix};
let day = Duration::from_hours(24);
api.list().since(day).filter("op", &["grading.works", "drafts.get"]).aggregate(&Aggregate::new().by(["op"]))?;
api.list().since(day).filter("userId", &[7, 12, 31]).filter("route", Prefix("/admin")).filter("env", Not("test")).page()?;
api.list().since(day).filter("tags", &[["a", "b"]]).page()?; // the list ["a", "b"] itself
```

| Condition              | Matches                                                 |
|------------------------|---------------------------------------------------------|
| `'drafts.get'`         | exact JSON value (`42` does not match `'42'` or `42.0`) |
| `[7, 12, 31]`          | any item in the list, 1 to 1,000 items                  |
| `{ not: 'test' }`      | none of those values, or events missing the key         |
| `{ prefix: '/admin' }` | text starting with the prefix                           |
| `[['a', 'b']]`         | the literal list `['a', 'b']` itself                    |

Pass a bound SQL statement to filter against rows in a database. The store runs it when the query starts, and again for each page you ask for with `after`.

```ts
const teachers = db.statement`select id from teachers` // bound to its database; nothing runs yet
await events.count({ since: '1d', where: { userId: teachers } })
await events.aggregate({ since: '7d', by: ['name'], distinct: ['userId'], where: { userId: teachers } })
await events.list({ since: '1d', where: { userId: { not: teachers } } })
```

```python
teachers = db.statement("select id from teachers")  # bound to its database; nothing runs yet
await events.count(since="1d", where={"userId": teachers})
await events.aggregate(since="7d", by=["name"], distinct=["userId"], where={"userId": teachers})
await events.list(since="1d", where={"userId": {"not": teachers}})
```

```go
teachers := db.Statement("select id from teachers") // bound to its database; nothing runs yet
events.Count(ctx, records.Query{Since: 24 * time.Hour, Where: records.Where{"userId": teachers}})
events.Aggregate(ctx, records.Query{Since: 7 * 24 * time.Hour, By: []string{"name"}, Distinct: []string{"userId"},
	Where: records.Where{"userId": teachers}})
events.List(ctx, records.Query{Since: 24 * time.Hour, Where: records.Where{"userId": records.Not(teachers)}})
```

```rust
let (teachers, day) = (db.statement("select id from teachers"), Duration::from_hours(24)); // nothing runs yet
events.list().since(day).filter("userId", &teachers).count()?;
events.list().since(day * 7).filter("userId", &teachers).aggregate(&Aggregate::new().by(["name"]).distinct(["userId"]))?;
events.list().since(day).filter("userId", Not(&teachers)).page()?;
```

The statement must be read-only and return one column. `tail` refuses a SQL statement with `invalid`. `search` reads every event left by other filters, so always give a time range.

## Page and keep same-time order

`list` returns a page and a `next` cursor, which is a bookmark for fetching the following page. It never splits events that share a nanosecond timestamp. If more events share one timestamp than `limit`, the page fails with `limit`.

Events in one `append` without `at` get timestamps 100 nanoseconds apart. They stay in order, and pages can split between them.

Events sharing a timestamp keep arrival order, and `newest` reverses that order. Older events packed by TinyStore `0.1.0` keep their original packed order instead. Events more than ten seconds behind the clock and behind the stream's newest waiting event pack separately as late events.

## Count, top, aggregate, and largest

Use the same query filters without `newest`, `limit`, or `after` to summarize events.

```ts
const errors = await store.events().count({ since: '1h', minLevel: 'error' }) // 42

const routes = await store.events().top('route', { since: '1h', minLevel: 'error' })
// [{ value: '/notes', count: 12 }, { value: '/login', count: 7 }, …]

const hourly = await store.events().aggregate({ since: '24h', every: '1h', by: ['level'] })
// [{ at, count: 3, by: { level: 'error' } }, { at, count: 41, by: { level: 'warn' } }, …]

const latency = await api.aggregate({ since: '24h', names: ['request'], every: '5m', stats: ['duration'] })
// [{ at, count: 310, stats: { duration: { samples: 287, sum: 12772, min: 3, max: 1200, avg: 44.5 } } }, …]

const tail = await api.aggregate({ since: '24h', by: ['route'], percentiles: { duration: [50, 95, 99] } })
// [{ at, count: 310, by: { route: '/notes' }, percentiles: { duration: [{ percent: 50, value: 21 }, …] } }, …]
```

```python
errors = await store.events().count(since="1h", min_level="error")
routes = await store.events().top("route", since="1h", min_level="error")  # [Top(value, count), …]
hourly = await store.events().aggregate(since="24h", every="1h", by=["level"])
latency = await api.aggregate(since="24h", names=["request"], every="5m", stats=["duration"])
tail = await api.aggregate(since="24h", by=["route"], percentiles={"duration": [50, 95, 99]})
```

```go
errors, err := events.Count(ctx, records.Query{Since: time.Hour, MinLevel: slog.LevelError})
routes, err := events.Top(ctx, "route", records.Query{Since: time.Hour, MinLevel: slog.LevelError})
hourly, err := events.Aggregate(ctx, records.Query{Since: 24 * time.Hour, Every: time.Hour, By: []string{"level"}})
tail, err := api.Aggregate(ctx, records.Query{
	Since: 24 * time.Hour, By: []string{"route"}, Percentiles: map[string][]float64{"duration": {50, 95, 99}},
})
```

```rust
let errors = store.all_events()?.list().since(Duration::from_hours(1)).min_level(Level::ERROR).count()?;
let routes = store.all_events()?.list().since(Duration::from_hours(1)).top("route")?;
let hourly = store
    .all_events()?
    .list()
    .since(Duration::from_hours(24))
    .aggregate(&Aggregate::new().every(Duration::from_hours(1)).by(["level"]))?;
let tail = api
    .list()
    .since(Duration::from_hours(24))
    .aggregate(&Aggregate::new().by(["route"]).percentiles(["duration"], [50.0, 95.0, 99.0]))?;
```

- `stats` computes `samples`, `sum`, `min`, `max`, and `avg`. `distinct` counts unique values.
- `percentiles` are exact nearest-rank values. If rows exceed store memory, the call fails with `limit`.
- Use `calendar` with `timeZone` and `fill: true` to include empty local days, weeks, or months with `date`.
- `largest(key)` returns the events with the highest numeric values for `key`.
- `streams()`, `fieldNames()`, and `fields(name)` inspect what streams and keys exist.

## Group events into sessions

`sessions` groups each key's events into visits separated by a pause longer than `gap`, or capped at `max`. For example, group a user's clicks into visits split by 30 minutes of silence.

```ts
const visits = await events.sessions({
	since: '30d', by: 'userId', gap: '30m', max: '4h', firstSessions: 1, maxEvents: 50,
	where: { userId: db.statement`select id from students where first_seen_at > ${from}` },
}) // Session[]: [{ by: { userId: 1 }, from, to, count: 2, events: [{ at, name, fields… }, …], partial }]
```

```python
visits = await events.sessions(
    since="30d", by="userId", gap="30m", max="4h", first_sessions=1, max_events=50,
    where={"userId": db.statement("select id from students where first_seen_at > ?", start)},
)  # list[Session]: Session(by={"userId": 1}, from_=…, to=…, count=2, events=[Event(…), …], partial=False)
```

```go
newcomers := db.Statement("select id from students where first_seen_at > ?", from)
visits, err := events.Sessions(ctx, records.Query{Since: 30 * 24 * time.Hour, By: []string{"userId"},
	Gap: 30 * time.Minute, Max: 4 * time.Hour, FirstSessions: 1, MaxEvents: 50, Where: records.Where{"userId": newcomers}})
```

```rust
use tinystore::records::Sessions;
let newcomers = db.statement(tinystore::sql!("select id from students where first_seen_at > ?", from));
let visit = Sessions::by(["userId"]).gap(minute * 30).max(minute * 240).first_sessions(1).max_events(50);
let visits = events.list().since(day * 30).filter("userId", &newcomers).sessions(&visit)?; // Vec<Session>
```

Each session returns `by`, `from`, `to`, `count`, up to `maxEvents` events, and `partial` if the range cut it. `maxEvents` can be up to 1,000. Use `firstSessions` to stop after the first runs per key. Sessions stay in store memory and fail with `limit` if too large.

## Trace one request across streams

Wrap a request in a trace context so every log line and event inside shares one 32-hex-digit `traceId`. You can then read the whole request across every stream in order.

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

Query all streams with `traceId` to see the request in order. To pass a trace into a job, store `traceId` in the job payload and start a trace in the worker.

Open a store with `traceCalls` to record call summaries in the `tinystore_calls` stream (kept 7 days). Read them with `store.calls({ traceId })`. In Rust, use your `tracing` subscriber instead.

## Stream live with tail or copy with poll

| Need                                      | Call   | Order                      | Losses                                            |
|-------------------------------------------|--------|----------------------------|---------------------------------------------------|
| Watch events live as they are written     | `tail` | as written                 | slow readers skip older ones, counted in `missed` |
| Copy every event once from a saved cursor | `poll` | one stream batch at a time | only expired events, counted in `expired`         |

```ts
for await (const { events, missed } of store.events().tail({ streams: ['api'], minLevel: 'warn' })) {
	if (missed > 0) socket.send(JSON.stringify({ skipped: missed }))
	for (const event of events) socket.send(JSON.stringify(event))
}
```

```python
async for batch in store.events().tail(streams=["api"], min_level="warn"):
    if batch.missed > 0:
        await socket.send_json({"skipped": batch.missed})
    for event in batch.events:
        await socket.send_json(event)
```

```go
for batch, err := range events.Tail(ctx, records.Query{Streams: []string{"api"}, MinLevel: slog.LevelWarn}) {
	if err != nil {
		return err
	}
	if batch.Missed > 0 {
		send(map[string]int{"skipped": batch.Missed})
	}
	for _, event := range batch.Events {
		send(event)
	}
}
```

```rust
let mut tail = store.all_events()?.list().streams(["api"]).min_level(Level::WARN).tail()?;
while let Some(batch) = tail.next_within(Duration::from_secs(30))? {
    if batch.missed > 0 {
        send_skipped(batch.missed);
    }
    batch.events.iter().for_each(send);
}
```

`tail` buffers the store's last 1 MiB of events. `poll` reads packed segments, which are compressed blocks of older events, within an hour of writing or half of `keep`. Save the returned `cursor` only after your destination commit succeeds. After a crash the same batch can come again, so make the insert safe to repeat.

```ts
let cursor = await shipping.get('cursor')
for (;;) {
	const batch = await store.events().poll(cursor) // { events, cursor, expired }
	if (batch.events.length === 0) break
	if (batch.expired > 0) log.warn('events expired before their copy', { count: batch.expired })
	await warehouse.insert(batch.events)
	cursor = batch.cursor
	await shipping.set('cursor', cursor) // after the copy is safe
}
```

```python
cursor = await shipping.get("cursor")
while True:
    batch = await store.events().poll(cursor)  # PollBatch(events, cursor, expired)
    if not batch.events:
        break
    if batch.expired > 0:
        log.warning("events expired before their copy", count=batch.expired)
    await warehouse.insert(batch.events)
    cursor = batch.cursor
    await shipping.set("cursor", cursor)
```

```go
cursor, _, err := shipping.Get(ctx, "cursor")
for {
	batch, err := events.Poll(ctx, cursor) // records.Batch{Events, Cursor, Expired}
	if err != nil || len(batch.Events) == 0 {
		return err
	}
	if err := warehouse.Insert(ctx, batch.Events); err != nil {
		return err
	}
	cursor = batch.Cursor
	if err := shipping.Set(ctx, "cursor", cursor); err != nil {
		return err
	}
}
```

```rust
let mut cursor: Option<String> = shipping.get("cursor")?;
loop {
    let batch = store.all_events()?.poll(cursor.as_deref())?;
    if batch.events.is_empty() {
        break;
    }
    warehouse.insert(&batch.events)?;
    cursor = Some(batch.cursor.clone());
    shipping.set("cursor", &batch.cursor)?;
}
```

## Limits and defaults

| What                      | Limit or default              |
|---------------------------|-------------------------------|
| `list` page `limit`       | 1,000 default, 10,000 max     |
| `where` list items        | 1 to 1,000 values, 4 KiB each |
| `top` / `largest` `limit` | 10 default, 1,000 max         |
| `sessions` `maxEvents`    | 1,000 per session             |
| `tail` memory buffer      | 1 MiB                         |
| `poll` batch size         | 1,000 default                 |

## See also

- [Records](README.md): logging, appending events, and `db.events`.
- [Deleting and repair](deleting-and-repair.md): erase events and drop bad segments.
- [Testing](../start/testing.md): count calls with `recordCalls`.
- [API reference](../reference/api.md): every Records call in each language.
