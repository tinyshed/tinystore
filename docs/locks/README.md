# Locks

Two workers that charge one invoice, or summarize one chat, should not run at the same time. The Locks engine gives one holder of a key at a time across every process on one store.

```ts
const summaries = store.lock('summaries', { ttl: '30s' })

await summaries.hold(chatId, async lease => {
	await writeSummary(chatId, lease.fence)
})
const tried = await summaries.tryHold(chatId, lease => writeSummary(chatId, lease.fence))
if (!tried.acquired) return // somebody holds it
```

```python
summaries = store.lock("summaries", ttl="30s")

async with summaries.hold(chat_id) as lease:
    await write_summary(chat_id, lease.fence)
async with summaries.try_hold(chat_id) as lease:
    if lease is None:
        return  # somebody holds it
    await write_summary(chat_id, lease.fence)
```

```go
summaries, err := locks.OpenLock(store, "summaries", locks.TTL(30*time.Second))

err = summaries.Hold(ctx, chatID, func(ctx context.Context, lease *locks.Lease) error {
	return writeSummary(ctx, chatID, lease.Fence)
})
acquired, err := summaries.TryHold(ctx, chatID, func(ctx context.Context, lease *locks.Lease) error {
	return writeSummary(ctx, chatID, lease.Fence)
})
```

```rust
let summaries = store.lock("summaries").open()?;

summaries.hold(chat_id, |lease| write_summary(chat_id, lease.fence()))?;
let tried = summaries.try_hold(chat_id, |lease| write_summary(chat_id, lease.fence()))?; // None if held
```

A hold gives your function a lease, which is a timed right to keep the key. When your function returns, panics, cancels, or the store closes, the lock is released right away.

Locks live only in memory, so restarting the store clears them and they cannot coordinate two separate stores. Use a [SQL transaction](../sql/README.md) when you only touch one database, or a [job queue](../jobs/README.md) when work must survive a restart.

## Hold a lock and wait

`hold` waits in first-come order up to `wait`, then fails with `in use`. `tryHold` never waits, so use it when you want to skip work that is already running.

```ts
const invoices = store.lock('invoices', { ttl: '10s' })

await invoices.hold(invoice.id, async lease => {
	await charge(invoice, { fence: lease.fence, signal: lease.signal })
})
await invoices.hold(invoice.id, work, { wait: '30s' }) // stand in line up to 30 seconds

const tried = await invoices.tryHold(invoice.id, work)
if (tried.acquired) use(tried.value)
else say('someone is charging it already')
```

```python
invoices = store.lock("invoices", ttl="10s")

async with invoices.hold(invoice.id) as lease:
    await charge(invoice, fence=lease.fence)
async with invoices.hold(invoice.id, wait="30s") as lease:
    await work(lease)

async with invoices.try_hold(invoice.id) as lease:
    if lease is None:
        say("someone is charging it already")
    else:
        use(await work(lease))
```

```go
invoices, err := locks.OpenLock(store, "invoices", locks.TTL(10*time.Second))

err = invoices.Hold(ctx, invoice.ID, func(ctx context.Context, lease *locks.Lease) error {
	return charge(ctx, invoice, lease.Fence) // ctx ends when the lease is lost
})
err = invoices.Hold(ctx, invoice.ID, work, locks.Wait(30*time.Second))

acquired, err := invoices.TryHold(ctx, invoice.ID, work)
if err == nil && !acquired {
	say("someone is charging it already")
}
```

```rust
let invoices = store.lock("invoices").open()?;

invoices.hold(&invoice.id, |lease| charge(&invoice, lease.fence()))?;
invoices.key(&invoice.id).wait(Duration::from_secs(30)).hold(|lease| work(lease))?;
let tried: Option<Receipt> = invoices.try_hold(&invoice.id, |lease| work(lease))?; // None when held
```

Avoid holding a lock inside a transaction or nesting a lock inside itself. Calling `hold` inside `store.tx`, `db.tx`, or a hold of the same key fails with `invalid`. In Go, the SDK cannot detect a transaction, so calling `Hold` inside `Tx` waits while holding the database writer.

When you need two keys at once, always lock them in the same sorted order so two callers cannot deadlock. Read `lease.waited` to see how long a hold waited. Over a connection, that time includes the round trip.

Set `maxHold` to cap how long a lease can live, even while it keeps renewing. After `maxHold`, the store passes the key to the next waiter and fails your hold with `lost`.

```ts
const invoices = store.lock('invoices', { ttl: '10s', maxHold: '2m' })
```

```python
invoices = store.lock("invoices", ttl="10s", max_hold="2m")
```

```go
invoices, err := locks.OpenLock(store, "invoices", locks.TTL(10*time.Second), locks.MaxHold(2*time.Minute))
```

```rust
let invoices = store.lock("invoices").max_hold(Duration::from_secs(120)).open()?;
```

`maxHold` is off by default.

## Renew leases over a connection

When your program connects over a pipe or the network, a crashed client cannot release its lock. To prevent stuck keys, a lease lasts `ttl` from its last renewal. The SDK renews it automatically every third of `ttl` while your function runs.

```ts
const summaries = store.lock('summaries', { ttl: '30s' })

await summaries.hold(chatId, async lease => {
	const text = await model.summarize(messages, { signal: lease.signal }) // aborted if the lease is lost
	await saveSummary(chatId, text, lease.fence)
})
```

```python
summaries = store.lock("summaries", ttl="30s")

async with summaries.hold(chat_id) as lease:  # a lost lease cancels the block at its next await
    text = await model.summarize(messages)
    await save_summary(chat_id, text, lease.fence)
```

```go
summaries, err := locks.OpenLock(store, "summaries", locks.TTL(30*time.Second))

err = summaries.Hold(ctx, chatID, func(ctx context.Context, lease *locks.Lease) error {
	text, err := model.Summarize(ctx, messages) // ctx ends when the lease is lost
	if err != nil {
		return err
	}
	return saveSummary(ctx, chatID, text, lease.Fence)
})
```

```rust
let summaries = store.lock("summaries").open()?;

summaries.hold(chat_id, |lease| {
    let text = model.summarize(&messages)?;
    if lease.lost() {
        return Err(Error::new(ErrorKind::Lost, "the summary was late")); // revoked at maxHold
    }
    save_summary(chat_id, &text, lease.fence())
})?;
```

Your code gives up before the store does. Its deadline is the last renewal time plus `ttl`, minus a margin. If a lease expires, it is never renewed. A retry gets a new lease with a larger fence. If a connection drops briefly, the SDK renews the lease by its id after reconnecting.

When a lease is lost, `lease.signal` aborts in TypeScript and `ctx` ends in Go. Python cancels the block at its next await, and `lease.lost()` returns true in Rust. Even if your function finishes later, `hold` still fails with `lost`. A read token cannot hold a lock and fails with `permission`.

## Reject late writes with fences

A lock makes two holders rare. Still, a paused worker can wake up and save an old result. Every lease carries a fence, which is a 128-bit number larger than every earlier lease's. Save the largest fence per key so your database refuses any write from an older holder.

```scene
code ts
  await summaries.hold(chatId, async lease => save(chatId, text, lease.fence))
end
actor a     "Worker A"  at 10,25 icon=cpu
actor b     "Worker B"  at 10,75 icon=cpu
actor lock  "Lock"      at 50,50 icon=lock
actor db    "chat.db"   at 90,50 icon=database
link a lock
link b lock
link a db
link b db
set db "fence 0"

step "Worker A holds the chat's key with fence 7, then pauses: a long garbage collection." line=1
  send lock -> a "fence 7"
  set a "paused"

step "A's lease runs out. Worker B holds the key with fence 8 and saves its summary." line=1
  send lock -> b "fence 8"
  send b -> db "save, fence 8" color=ok
  set db "fence 8"

step "A wakes and saves too. The database keeps the largest fence, 8, so it refuses A's write." line=1
  send a -> db "save, fence 7"
  strike a "paused"
  send db -> a "refused: 7 < 8" color=bad
```

SQLite integers cannot hold 128 bits. Store the fence as 40 zero-padded digits so text order matches numeric order.

```sql title="migrations/0004_summaries.sql"
alter table chats add column summary text;
alter table chats add column summary_fence text not null default '';
```

```ts
await summaries.hold(chatId, async lease => {
	const summary = await model.summarize(await history(chatId))
	const fence = lease.fence.toString().padStart(40, '0')
	const done = await db.exec`update chats set summary = ${summary}, summary_fence = ${fence}
		where id = ${chatId} and summary_fence < ${fence}`
	if (done.changes === 0) return // a later holder already wrote
})
```

```python
async with summaries.hold(chat_id) as lease:
    summary = await model.summarize(await history(chat_id))
    fence = f"{lease.fence:040d}"
    await db.exec(
        "update chats set summary = ?, summary_fence = ? where id = ? and summary_fence < ?",
        summary, fence, chat_id, fence,
    )
```

```go
err = summaries.Hold(ctx, chatID, func(ctx context.Context, lease *locks.Lease) error {
	summary, err := model.Summarize(ctx, history(ctx, chatID))
	if err != nil {
		return err
	}
	fence := fmt.Sprintf("%040s", lease.Fence)
	_, err = db.Exec(ctx, `update chats set summary = ?, summary_fence = ? where id = ? and summary_fence < ?`,
		summary, fence, chatID, fence)
	return err
})
```

```rust
summaries.hold(chat_id, |lease| -> Result<(), AppError> {
    let summary = model.summarize(&history(chat_id)?)?;
    let fence = format!("{:040}", lease.fence().get());
    db.exec(sql!(
        "update chats set summary = ?, summary_fence = ? where id = ? and summary_fence < ?",
        summary,
        &fence,
        chat_id,
        &fence
    ))?;
    Ok(())
})?;
```

A fence combines an epoch in its high 64 bits with a lease count in its low 64 bits. On each open, the store writes a new epoch to `kv.db`. It picks the current time or the last epoch plus one, whichever is larger. That is why fences keep growing across restarts.

After restoring a backup, fences can go back if the machine clock lags behind epochs issued since the backup. Outside the store, a payment provider ignores fences, so pass it an idempotency key to prevent double charges.

## Limit concurrent holders with semaphores

A semaphore works like a lock, but lets up to `limit` holders work on a key at once. For example, allow three uploads per user. It has no fences because several holders are valid at the same time.

```ts
const uploads = store.semaphore('uploads', { limit: 3, ttl: '30s' })

await uploads.hold(user.id, () => upload(file)) // the fourth upload of a user waits for a place
const tried = await uploads.tryHold(user.id, () => upload(file))
if (!tried.acquired) return tooMany()
```

```python
uploads = store.semaphore("uploads", limit=3, ttl="30s")

async with uploads.hold(user.id):
    await upload(file)
async with uploads.try_hold(user.id) as permit:
    if permit is None:
        return too_many()
    await upload(file)
```

```go
uploads, err := locks.OpenSemaphore(store, "uploads", locks.Limit(3), locks.TTL(30*time.Second))

err = uploads.Hold(ctx, user.ID, func(ctx context.Context, _ *locks.Lease) error {
	return upload(ctx, file)
})
acquired, err := uploads.TryHold(ctx, user.ID, func(ctx context.Context, _ *locks.Lease) error {
	return upload(ctx, file)
})
```

```rust
let uploads = store.semaphore("uploads").limit(3).open()?;

uploads.hold(&user.id, |_| upload(&file))?;
let tried = uploads.try_hold(&user.id, |_| upload(&file))?; // None when three hold it
```

Mark background work so it cannot fill every slot while users wait.

```ts
const cabinet = store.semaphore('cabinet', { limit: 8, background: 4 })

await cabinet.hold('requests', permit => syncGrades(permit.signal), {
	priority: 'background',
	wait: '60s',
	timeout: '15s',
})
await cabinet.hold('requests', permit => fetchProfile(user.id, permit.signal)) // urgent: passes the background line
```

```python
cabinet = store.semaphore("cabinet", limit=8, background=4)

async with cabinet.hold("requests", priority="background", wait="60s", timeout="15s"):
    await sync_grades()
async with cabinet.hold("requests"):  # urgent: passes the background line
    await fetch_profile(user.id)
```

```go
cabinet, err := locks.OpenSemaphore(store, "cabinet", locks.Limit(8), locks.Background(4))

err = cabinet.Hold(ctx, "requests", syncGrades,
	locks.InBackground(), locks.Wait(time.Minute), locks.Timeout(15*time.Second))
err = cabinet.Hold(ctx, "requests", fetchProfile) // urgent: passes the background line
```

```rust
let cabinet = store.semaphore("cabinet").limit(8).background(4).open()?;

cabinet
    .key("requests")
    .background()
    .wait(Duration::from_secs(60))
    .timeout(Duration::from_secs(15))
    .hold(|_| sync_grades())?;
cabinet.hold("requests", |_| fetch_profile(&user.id))?; // urgent: passes the background line
```

- Urgent holds go before waiting background holds. Background holds never block urgent ones from a free slot.
- `background` caps how many slots background holds can use. A background hold can wait until `wait` expires while urgent work keeps arriving.
- `timeout` starts after the hold gets a slot, not when it enters the line. Past it, the hold fails with `lost`, as with `maxHold`.

Opening the same semaphore name in one program with a different `limit`, `background`, or `breaker` fails with `invalid`. Two programs can use different limits, and no error says so.

| You want                                         | Use                                    |
|--------------------------------------------------|----------------------------------------|
| at most N running at once, in memory             | a semaphore                            |
| at most N starting per second or minute          | a [rate limit](../kv/limits.md)        |
| at most N queue jobs running, surviving restarts | [queue concurrency](../jobs/README.md) |
| uses counted against a plan, with refunds        | a [quota](../kv/limits.md)             |

## Pause calls with a breaker

A circuit breaker stops calling a failing service for a pause so requests fail fast instead of piling up. Locks do not have breakers, so use a semaphore with `limit: 1` instead.

```ts
const cabinet = store.semaphore('cabinet', {
	limit: 8,
	background: 4,
	breaker: { failures: 2, pause: '30s' }, // two failed holds in a row: nobody is let in for 30 s
})

try {
	return await cabinet.hold('requests', permit => fetchGrades(user.id, permit.signal), { timeout: '15s' })
} catch (err) {
	if (err instanceof UnavailableError) return showCached(user.id) // the cabinet is down
	throw err
}
```

```python
cabinet = store.semaphore("cabinet", limit=8, background=4, breaker=Breaker(failures=2, pause="30s"))

try:
    async with cabinet.hold("requests", timeout="15s"):
        return await fetch_grades(user.id)
except UnavailableError:
    return show_cached(user.id)  # the cabinet is down
```

```go
cabinet, err := locks.OpenSemaphore(store, "cabinet",
	locks.Limit(8), locks.Background(4), locks.Breaker(2, 30*time.Second))

err = cabinet.Hold(ctx, "requests", fetchGrades, locks.Timeout(15*time.Second))
if errors.Is(err, tinystore.ErrUnavailable) {
	return showCached(user.ID) // the cabinet is down
}
```

```rust
let cabinet = store.semaphore("cabinet").limit(8).background(4).breaker(2, Duration::from_secs(30)).open()?;

match cabinet.key("requests").timeout(Duration::from_secs(15)).hold(|_| fetch_grades(&user.id)) {
    Err(error) if error.kind() == ErrorKind::Unavailable => show_cached(&user.id), // the cabinet is down
    fetched => fetched,
}
```

After `failures` failed holds in a row, every hold for that key fails with `unavailable` for `pause`. When the pause ends, one hold tries again. A success resets the count, and another failure starts a new pause.

If a response is your error and not the service's, such as a 404, call `permit.healthy()`. That keeps the hold from counting as a failure.

```ts
await cabinet.hold('requests', async permit => {
	const response = await fetch(url, { signal: permit.signal })
	if (response.status === 404) {
		permit.healthy() // the cabinet answered: it is up
		throw new NotFound(user.id)
	}
	return response.json()
})
```

```python
async with cabinet.hold("requests") as permit:
    response = await client.get(url)
    if response.status_code == 404:
        permit.healthy()  # the cabinet answered: it is up
        raise NotFound(user.id)
```

```go
err = cabinet.Hold(ctx, "requests", func(ctx context.Context, permit *locks.Lease) error {
	response, err := get(ctx, url)
	if err == nil && response.StatusCode == http.StatusNotFound {
		permit.Healthy() // the cabinet answered: it is up
		return errNotFound
	}
	return err
})
```

```rust
cabinet.hold("requests", |permit| {
    let response = get(&url)?;
    if response.status() == 404 {
        permit.healthy(); // the cabinet answered: it is up
        return Err(not_found(&user.id));
    }
    Ok(response)
})?;
```

A dropped connection or dropped async future does not count as a failure. Call `state(key)` to read `up`, `downSince`, `lastFailure`, `failures`, `waiting`, and `holding`. A breaker lives in memory only and resets on restart.

## Limits and defaults

| What                    | Value                          |
|-------------------------|--------------------------------|
| `wait` default          | 10 seconds                     |
| `ttl` over a connection | 10 seconds default, 1 s to 1 h |
| Lease renewal           | every third of `ttl`           |
| `maxHold` default       | off                            |
| Semaphore `limit`       | 1 to 1,000                     |
| Waiters per key         | 10,000                         |

## See also

- [Counters, rate limits, and quotas](../kv/limits.md): rate limits and plan quotas.
- [Jobs](../jobs/README.md): durable queues and concurrency limits.
- [Rust with async](../start/rust-async.md): awaited holds and dropped futures.
- [API reference](../reference/api.md): every Locks call in each language.
