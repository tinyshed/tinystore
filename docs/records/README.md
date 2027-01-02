# Records

Use Records to keep both diagnostic logs and important business events in `records.db`. Log calls never wait and may drop lines when busy, while `append` writes events to the file before returning. Both are kept for 14 days by default.

```ts
const log = store.logger('api', { redact: secrets })
const audit = store.events('audit', { keep: '365d' })

log.info('signed in', { userId: 42 })
await audit.append('role.changed', { userId: 42, role: 'admin' })
const page = await store.events().list({ since: '1h', minLevel: 'warn' })
```

```python
log = store.logger("api", redact=tinystore.secrets)
audit = store.events("audit", keep="365d")

log.info("signed in", user_id=42)
await audit.append("role.changed", {"user_id": 42, "role": "admin"})
page = await store.events().list(since="1h", min_level="warn")
```

```go
log := slog.New(records.NewHandler(store, "api", console.Redact(console.Secrets...)))
audit, err := records.OpenEvents(store, "audit", records.Keep(365*24*time.Hour))

log.Info("signed in", "userId", 42)
_, err = audit.Append(ctx, "role.changed", records.Fields{"userId": 42, "role": "admin"})
events, err := records.OpenAllEvents(store)
page, err := events.List(ctx, records.Query{Since: time.Hour, MinLevel: slog.LevelWarn})
```

```rust
let log = store.logger("api").layer()?;
tracing_subscriber::registry().with(log.clone()).init();
let audit = store.events("audit").keep(Duration::from_hours(365 * 24)).open()?;

tracing::info!(user_id = 42, "signed in");
audit.append("role.changed", &RoleChanged { user_id: 42, role: "admin".into() })?;
let page = store.all_events()?.list().since(Duration::from_hours(1)).min_level(Level::WARN).page()?;
```

A stream is a named list of logs or events, such as `api` or `audit`. Streams need no declaration and start with their first write. Events come back byte for byte as written.

## Log lines without blocking

A logger prints to stderr and buffers lines in memory so your request never waits on disk. It flushes to `records.db` every second, when the buffer is half full, on `flush()`, or at close.

```ts
const log = store.logger('api', { redact: secrets })

log.info('signed in', { user: 42 })
log.warn('slow request', { route: '/notes', ms: 1200 })
log.error('charge failed', { order: 7, error }) // an Error is kept as its stack

const request = log.with({ requestId }) // every line of `request` carries it
request.debug('cache miss', { key })
```

```python
log = store.logger("api", redact=tinystore.secrets)

log.info("signed in", user=42)
log.warning("slow request", route="/notes", ms=1200)
log.error("charge failed", order=7, error=error)  # an exception is kept as its traceback

request = log.bind(request_id=request_id)  # every line of `request` carries it
request.debug("cache miss", key=key)
```

```go
handler := records.NewHandler(store, "api", console.Redact(console.Secrets...))
log := slog.New(handler)

log.Info("signed in", "user", 42)
log.Warn("slow request", "route", "/notes", "ms", 1200)
log.Error("charge failed", "order", 7, "error", err)

request := log.With("request_id", requestID)
request.Debug("cache miss", "key", key)
```

```rust
let log = store.logger("api").redact(SECRETS).layer()?;
tracing_subscriber::registry().with(log.clone()).init(); // a clone is the same logger

tracing::info!(user = 42, "signed in");
tracing::warn!(route = "/notes", ms = 1200, "slow request");
let span = tracing::info_span!("request", request_id = %request_id).entered(); // its lines carry it
```

When the buffer fills up, new lines are dropped and counted in `dropped`. Call `flush()` before a short script exits so the last lines reach disk.

URL passwords in fields are always hidden unless you pass `keepUrlPasswords`. Other secrets are hidden only when you set `redact`. It hides the values of fields with the names you give, before printing or saving. Put secrets in fields, never inside message text. In Rust, `?` formats a value as one string, so log secret fields separately so `redact` matches their names.

Go uses `slog.Handler`, Python supports `store.log_handler` for `logging`, and Rust uses a `tracing` layer. Use `log.event` for analytics you can afford to lose under load.

```ts
await log.flush() // before a short program exits
log.dropped // lines lost since the logger opened
```

```python
await log.flush()
log.dropped
```

```go
handler.Flush()
handler.Dropped()
```

```rust
log.flush();
log.dropped();
```

## Format console output and env

Loggers print pretty text on a terminal and JSON elsewhere. Every language prints identical bytes for the same line.

```ts
const log = store.logger('api', { console: 'json', time: 'full', hideStream: true })
```

```python
log = store.logger("api", console="json", time="full", hide_stream=True)
```

```go
handler := records.NewHandler(store, "api", console.JSON, console.TimeFull, console.HideStream)
```

```rust
let log = store.logger("api").console(Format::Json).time(Time::Full).hide_stream().layer()?;
```

| Variable            | Values                                    | Overrides                     |
|---------------------|-------------------------------------------|-------------------------------|
| `LOG_LEVEL`         | `trace`, `debug`, `info`, `warn`, `error` | `level` or its `store` part   |
| `LOG_CONSOLE_LEVEL` | `trace`, `debug`, `info`, `warn`, `error` | the `console` part of `level` |
| `LOG_FORMAT`        | `pretty`, `json`, `off`                   | `console`                     |
| `LOG_TIME`          | `clock`, `full`, `off`                    | `time`                        |

- Pretty output escapes terminal control characters and indents extra lines four spaces.
- Set `level` with separate `store` and `console` values to keep more than you print.
- Set `console: 'off'` if your framework already prints to stderr.
- Colours follow `NO_COLOR`, `TERM=dumb`, and `FORCE_COLOR`.
- Import the standalone logger when you want the same console output without opening a store.

```ts
import { logger, secrets } from '@tinyshed/tinystore'

const log = logger('app', { redact: secrets })
```

```python
from tinystore import logger, secrets

log = logger("app", redact=secrets)
```

```go
log := slog.New(console.NewHandler("app", console.Redact(console.Secrets...)))
```

```rust
let log = tinystore::console::logger("app").redact(SECRETS).layer();
tracing_subscriber::registry().with(log).init();
```

## Append durable events

Use `append` for facts that must not be dropped, such as audit records or billing events. `append` waits until saved, and reads see it right away. A crash of the program loses none. A power loss can take the last ones, because `records.db` skips the disk sync by default. Open the store with `durability: 'full'` to sync each append.

```ts
const audit = store.events('audit', { keep: '365d' })

await audit.append('role.changed', { user: 42, role: 'admin' })
await audit.append('role.changed', { user: 42, role: 'admin' }, { at: changedAt, context: { actor: admin.id } })
await clicks.append(batch.map(click => ({ name: click.type, fields: click.props, at: click.time }))) // all or none
```

```python
audit = store.events("audit", keep="365d")

await audit.append("role.changed", {"user": 42, "role": "admin"})
await audit.append("role.changed", {"user": 42, "role": "admin"}, at=changed_at, context={"actor": admin.id})
await clicks.append([Event(name=click.type, fields=click.props, at=click.time) for click in batch])
```

```go
audit, err := records.OpenEvents(store, "audit", records.Keep(365*24*time.Hour))

_, err = audit.Append(ctx, "role.changed", records.Fields{"user": 42, "role": "admin"})
_, err = audit.Append(ctx, "role.changed", change, records.At(changedAt), records.Context(records.Fields{"actor": admin.ID}))
_, err = clicks.AppendMany(ctx, events) // []records.Event{{Name, Fields, At}}, all or none
```

```rust
let audit = store.events("audit").keep(Duration::from_hours(365 * 24)).open()?;

audit.append("role.changed", &RoleChanged { user: 42, role: "admin" })?;
audit.event("role.changed").at(changed_at).context(&Actor { actor: admin.id }).append(&change)?;
clicks.append_all(batch)?; // NewEvent::new(name).fields(&props).at(time), all or none
```

Pass a caller-chosen `id` so retries write an event only once:

```ts
const deploys = store.events('deploys')
await deploys.append('push', { sha }, { id: delivery }) // true
await deploys.append('push', { sha }, { id: delivery }) // false: the stream holds this id
await deploys.append([{ name: 'push', id: delivery, fields: { sha } }]) // 0 written
```

```python
deploys = store.events("deploys")
await deploys.append("push", {"sha": sha}, id=delivery)  # True
await deploys.append("push", {"sha": sha}, id=delivery)  # False: the stream holds this id
await deploys.append([Event("push", {"sha": sha}, id=delivery)])  # 0 written
```

```go
deploys, err := records.OpenEvents(store, "deploys")
added, err := deploys.Append(ctx, "push", records.Fields{"sha": sha}, records.ID(delivery)) // true
added, err = deploys.Append(ctx, "push", records.Fields{"sha": sha}, records.ID(delivery))  // false: the stream holds this id
written, err := deploys.AppendMany(ctx, []records.Event{{Name: "push", ID: delivery, Fields: records.Fields{"sha": sha}}}) // 0
```

```rust
let deploys = store.events("deploys").open()?;
let added: bool = deploys.event("push").id(&delivery).append(&push)?; // true
let added: bool = deploys.event("push").id(&delivery).append(&push)?; // false: the stream holds this id
let written: usize = deploys.append_all([NewEvent::new("push").id(&delivery).fields(&push)])?; // 0
```

`at` must be between `keep` ago and ten minutes ahead of the store clock. For client clocks that may drift, omit `at` and save the client time in a field.

`append` does not redact secrets, so strip them before calling it. A batch of events commits all or none. While the store is open, a second `keep` for the same stream fails with `invalid`.

## Commit audit events with SQL

Open a stream with `db.events` to save events in the same transaction or batch as SQL rows.

```ts
const db = await store.database('app')
const audit = db.events('audit', { keep: '365d' })

await db.tx(async tx => {
	await tx.exec`update roles set role = ${'admin'} where user_id = ${42}`
	await tx.with(audit).append('role.changed', { userId: 42, role: 'admin' }) // kept with the update
})
const page = await audit.list({ newest: true, limit: 50 }) // the line is there once db.tx returns
```

```python
db = await store.database("app")
audit = db.events("audit", keep="365d")


async def promote(tx: tinystore.SqlTx) -> None:
    await tx.exec("update roles set role = ? where user_id = ?", "admin", 42)
    await tx.with_(audit).append("role.changed", {"user_id": 42, "role": "admin"})  # kept with the update


await db.tx(promote)
page = await audit.list(newest=True, limit=50)  # the line is there once db.tx returns
```

```go
db, err := sqldb.Open(ctx, store, "app")
audit, err := records.OpenEvents(db, "audit", records.Keep(365*24*time.Hour))

err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	if _, err := tx.Exec(ctx, "update roles set role = ? where user_id = ?", "admin", 42); err != nil {
		return err
	}
	_, err := audit.In(tx).Append(ctx, "role.changed", records.Fields{"userId": 42, "role": "admin"}) // kept with the update
	return err
})
page, err := audit.List(ctx, records.Query{Newest: true, Limit: 50}) // the line is there once db.Tx returns
```

```rust
let db = store.database("app").open()?;
let audit = db.events("audit").keep(Duration::from_hours(365 * 24)).open()?;

db.tx(|tx| -> tinystore::Result<()> {
    tx.exec(sql!("update roles set role = ? where user_id = ?", "admin", 42))?;
    tx.with(&audit).append("role.changed", &RoleChanged { user_id: 42, role: "admin" })?; // kept with the update
    Ok(())
})?;
let page = audit.list().newest().limit(50).page()?; // the line is there once db.tx returns
```

Events wait in an outbox table (`_tinystore_records_outbox`) inside the database until commit, then move into `records.db`. A rolled-back transaction writes nothing. Use `appending` inside `db.batch`. In Go, always append through `In(tx)`. Go cannot refuse a plain append inside the transaction, and a rollback does not remove it.

> [!WARNING]
> **When the move to `records.db` fails**
> If the stream refuses the events after commit, for example on a full disk, the transaction still succeeds. Events stay in `_tinystore_records_outbox` and retry on reopen or within a minute.

`db.events` is not supported on a node store and fails with `invalid`.

## Capture another program's output

Use `lines()` to turn a child process's stdout or stderr into events without blocking the parent.

```ts
const out = store.events('worker').lines()
child.stdout.on('data', chunk => out.write(chunk))
child.on('close', () => out.end()) // hands over what it holds
```

```python
async with store.events("worker").lines() as out:  # leaving the block hands over what it holds
    async for chunk in child.stdout:
        await out.write(chunk)
```

```go
worker, err := records.OpenEvents(store, "worker")
out, err := worker.Lines(ctx) // an io.WriteCloser
cmd.Stdout = out
err = cmd.Run()
err = out.Close() // hands over what it holds
```

```rust
let mut out = store.events("worker").open()?.lines()?;
std::io::copy(child.stdout.as_mut().unwrap(), &mut out)?; // dropped, it hands over what it holds
```

Plain lines become `log` events, stack traces join into one event, and JSON or logfmt lines parse into fields. Lines past 256 KiB or a full buffer are dropped and counted in `out.dropped`.

## Limits and defaults

| What               | Limit or default               |
|--------------------|--------------------------------|
| Stream name        | `[a-z0-9][a-z0-9_-]{0,63}`     |
| Default `keep`     | 14 days                        |
| Logger buffer      | 1,024 lines, flushed every 1 s |
| Event size         | 256 KiB, 128 keys total        |
| Event `id`         | 1 to 128 bytes                 |
| One `append` batch | 4 MiB                          |
| Event `at` window  | `keep` ago to 10 minutes ahead |

## See also

- [Reading records](reading.md): filter, count, aggregate, sessions, traces, tail, and poll.
- [Deleting and repair](deleting-and-repair.md): erase personal data and drop bad segments.
- [API reference](../reference/api.md): every Records call in each language.
