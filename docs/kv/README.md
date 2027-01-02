# KV

The KV engine stores your app's current state by key in `kv.db`. Use buckets for typed values, such as sessions, codes, and settings.

```ts
const sessions = store.bucket<Session>('sessions', { idle: '30d' })
const codes = store.bucket<number>('sign-in-codes', { ttl: '15m' })
const messages = store.quota('messages', { session: '100/5h', weekly: '300/7d' })

await sessions.under(userId).set(digest(token), { userId, device: 'web' })
const userId = await codes.take(digest(code)) // read and delete in one write
const used = await messages.allow(userId) // { ok, left, retryAt, windows }
```

```python
sessions = store.bucket("sessions", Session, idle="30d")
codes = store.bucket("sign-in-codes", int, ttl="15m")
messages = store.quota("messages", session="100/5h", weekly="300/7d")

await sessions.under(user_id).set(digest(token), Session(user_id=user_id, device="web"))
user_id = await codes.take(digest(code))  # read and delete in one write
used = await messages.allow(user_id)  # Allowance(ok, left, retry_at, windows)
```

```go
sessions, err := kv.OpenBucket[Session](store, "sessions", kv.Idle(30*24*time.Hour))
codes, err := kv.OpenBucket[int64](store, "sign-in-codes", kv.TTL(15*time.Minute))
messages, err := kv.OpenQuota(store, "messages",
	kv.Window("session", 100, 5*time.Hour), kv.Window("weekly", 300, 7*24*time.Hour))

err = sessions.Under(userID).Set(ctx, digest(token), Session{UserID: userID, Device: "web"})
userID, found, err := codes.Take(ctx, digest(code)) // read and delete in one write
used, err := messages.Allow(ctx, strconv.FormatInt(userID, 10))
```

```rust
let sessions = store.bucket::<Session>("sessions").idle(Duration::from_hours(24 * 30)).open()?;
let codes = store.bucket::<i64>("sign-in-codes").ttl(Duration::from_mins(15)).open()?;
let messages = store
    .quota("messages")
    .window("session", 100, Duration::from_hours(5))
    .window("weekly", 300, Duration::from_hours(24 * 7))
    .open()?;

sessions.under(user_id).set(digest(&token), &Session { user_id, device: "web".into() })?;
let user_id = codes.take(digest(&code))?; // read and delete in one write
let used = messages.allow(user_id)?;
```

A value comes back bit for bit in any language. `take` reads and deletes a key in one write, so two callers cannot both claim a code. `create` writes only when the key is missing.

## Set key expiry

Keys can expire after a fixed span, at a set time, or after being idle. You do not need a cleanup job.

```ts
const codes = store.bucket<number>('sign-in-codes', { ttl: '15m' })
const sessions = store.bucket<Session>('sessions', { idle: '30d' })

await codes.set(digest(code), userId) // expires 15 minutes from now
await codes.set(digest(code), userId, { ttl: '1h' }) // this key's own term
await codes.set(digest(code), userId, { expiresAt: endOfDay }) // at a time
await codes.expire(digest(code), '5m') // a new term for a key that exists
```

```python
codes = store.bucket("sign-in-codes", int, ttl="15m")
sessions = store.bucket("sessions", Session, idle="30d")

await codes.set(digest(code), user_id)  # expires 15 minutes from now
await codes.set(digest(code), user_id, ttl="1h")  # this key's own term
await codes.set(digest(code), user_id, expires_at=end_of_day)  # at a time
await codes.expire(digest(code), "5m")  # a new term for a key that exists
```

```go
codes, err := kv.OpenBucket[int64](store, "sign-in-codes", kv.TTL(15*time.Minute))
sessions, err := kv.OpenBucket[Session](store, "sessions", kv.Idle(30*24*time.Hour))

err = codes.Set(ctx, digest(code), userID)                   // expires 15 minutes from now
err = codes.Set(ctx, digest(code), userID, kv.TTL(time.Hour)) // this key's own term
err = codes.Expire(ctx, digest(code), 5*time.Minute)          // a new term for a key that exists
```

```rust
let codes = store.bucket::<i64>("sign-in-codes").ttl(Duration::from_mins(15)).open()?;
let sessions = store.bucket::<Session>("sessions").idle(Duration::from_hours(24 * 30)).open()?;

codes.set(digest(&code), &user_id)?; // expires 15 minutes from now
codes.key(digest(&code)).ttl(Duration::from_hours(1)).set(&user_id)?; // this key's own term
codes.expire(digest(&code), Duration::from_mins(5))?; // a new term for a key that exists
```

| Option            | The key expires                                         | For                              |
|-------------------|---------------------------------------------------------|----------------------------------|
| `ttl: '15m'`      | 15 minutes after it was written                         | codes, caches, links that expire |
| `expiresAt: date` | at that time                                            | a trial that ends on a date      |
| `idle: '30d'`     | 30 days after it was last read or written               | sessions of active users         |
| none              | never, unless the bucket's default or the call sets one |                                  |

The bucket's `ttl` or `idle` sets the default for keys written without their own. A bucket uses `ttl` or `idle`, never both. Spell `expiresAt` as `expires_at` in Python and `kv.ExpiresAt` in Go.

An expired key disappears right away for every call. `get` returns nothing, `create` can write it again, and `ifVersion` fails with `conflict`. TinyStore deletes the row later in the background.

- A `ttl` of zero fails with `invalid` and writes nothing.
- A past `expiresAt` writes the key, and it is gone right away.
- `expire` with zero or a past time removes the key now.
- `get`, `entry`, and `has` renew an idle key once a thirtieth of its span has passed. `list`, `all`, and `count` do not renew it.
- A `read` token cannot open an `idle` bucket because renewal writes. That open fails with `permission`.
- On a copy node, idle renewals go to the home node.

## Use branches to list, count, and clear

A branch holds the keys of one owner, such as one user's sessions. Use `under` to open a branch.

```ts
const sessions = store.bucket<Session>('sessions', { idle: '30d' })

await sessions.under(userId).set(digest(token), { userId, device: 'web' })
const page = await sessions.under(userId).list({ limit: 100 }) // { items, next }
for await (const { key, value } of sessions.under(userId).all()) show(key, value)
await sessions.under(userId).clear() // signed out everywhere
```

```python
sessions = store.bucket("sessions", Session, idle="30d")

await sessions.under(user_id).set(digest(token), Session(user_id=user_id, device="web"))
page = await sessions.under(user_id).list(limit=100)  # Page(items, next)
async for entry in sessions.under(user_id).all():
    show(entry.key, entry.value)
await sessions.under(user_id).clear()  # signed out everywhere
```

```go
sessions, err := kv.OpenBucket[Session](store, "sessions", kv.Idle(30*24*time.Hour))

err = sessions.Under(userID).Set(ctx, digest(token), Session{UserID: userID, Device: "web"})
page, err := sessions.Under(userID).List(ctx, kv.Limit(100)) // tinystore.Page[kv.Entry[Session]]{Items, Next}
for entry, err := range sessions.Under(userID).All(ctx) {
	if err != nil {
		return err
	}
	show(entry.Key, entry.Value)
}
err = sessions.Under(userID).Clear(ctx) // signed out everywhere
```

```rust
let sessions = store.bucket::<Session>("sessions").idle(Duration::from_hours(24 * 30)).open()?;

sessions.under(user_id).set(digest(&token), &session)?;
sessions.under(user_id).clear()?; // signed out everywhere
```

Owners stay separate from keys and from each other. `under('a').under('b')` is never `under('a/b')`. You do not need to create or delete an empty branch.

`clear` deletes a branch and every branch under it in one commit. On the bucket itself, `clear` empties the whole bucket.

`list` returns one page in byte order, so `"10"` comes before `"9"`. Each page holds at most 1,000 keys and 4 MiB of values. Pass `next` as `after` until a page has no `next`. A full page may have a `next` even when no keys follow. `all` walks every page for you.

`count` returns the number of live keys in the branch, not in child branches. It skips expired and cleared keys. It reads the branch in chunks, so a write during `count` may or may not be included. You cannot call `count` inside a transaction.

## Check versions or retry with update

Every write of a value gives its key a new version. Read the version with `entry`, then write with `ifVersion` to stop lost overwrites.

```ts
const settings = store.bucket<Settings>('settings')

const entry = await settings.entry('home') // { key, value, version, expiresAt } | undefined
await settings.set('home', next, { ifVersion: entry!.version }) // ConflictError if it changed
```

```python
settings = store.bucket("settings", Settings)

entry = await settings.entry("home")  # Entry(key, value, version, expires_at) | None
await settings.set("home", next, if_version=entry.version)  # ConflictError if it changed
```

```go
settings, err := kv.OpenBucket[Settings](store, "settings")

entry, found, err := settings.Entry(ctx, "home") // kv.Entry[Settings]{Key, Value, Version, ExpiresAt}
err = settings.Set(ctx, "home", next, kv.IfVersion(entry.Version)) // tinystore.ErrConflict if it changed
```

```rust
let settings = store.bucket::<Settings>("settings").open()?;

let entry = settings.entry("home")?; // Option<Entry { key, value, version, expires_at }>
settings.key("home").if_version(entry.unwrap().version).set(&next)?; // a Conflict error if it changed
```

A version never repeats across deletes, expiry, or restarts. Only compare versions for equality. `ifVersion` works on `set`, `take`, `delete`, and `expire`. If the key changed, expired, or was deleted, the call fails with `conflict`.

For a read-modify-write on one key, use `update`. It reads the key, calls your function, and writes with the version it read. If another write came first, `update` retries automatically.

```ts
// defaults: the settings a new key starts from
const next = await settings.update('home', current => ({ ...(current ?? defaults), theme: 'dark' }))
```

```python
# defaults: the settings a new key starts from
next = await settings.update("home", lambda current: replace(current or defaults, theme="dark"))
```

```go
// defaults: the settings a new key starts from
next, _, err := settings.Update(ctx, "home", func(current Settings, found bool) (Settings, bool) {
	if !found {
		current = defaults
	}
	current.Theme = "dark"
	return current, true
})
```

```rust
let next = settings.update("home", |current| {
    Some(Settings { theme: "dark".into(), ..current.unwrap_or_default() })
})?;
```

Return nothing to skip the write. In TypeScript and Python, returning the exact same object also skips the write. An existing key keeps its expiry. A new key gets the bucket's default expiry.

> [!WARNING]
> **Your `update` function can run more than once**
> Build the new value only from the value passed in. Send emails or call other services after `update` returns.

`update` retries for 30 seconds, and at least 8 times. If another write beats every try, it fails with `conflict` and writes nothing. If you only add numbers, use [counters](limits.md).

`update` does not work inside `store.tx`. Use `get` and `set` there instead. In Rust, `update` is also absent inside `db.tx`.

## Run a transaction across keys

Use `store.tx` when reads decide what you write across one or more keys. Every write commits together, or rolls back if your function throws, returns an error, or panics.

```ts
const stock = store.bucket<number>('stock')
const orders = store.bucket<Order>('orders')

const placed = await store.tx(async tx => {
	const left = (await tx.with(stock).get(sku)) ?? 0
	if (left < 1) return false
	await tx.with(stock).set(sku, left - 1)
	await tx.with(orders).set(orderId, order)
	return true
})
```

```python
stock = store.bucket("stock", int)
orders = store.bucket("orders", Order)


async def sell(tx) -> bool:
    left = await tx.with_(stock).get(sku) or 0
    if left < 1:
        return False
    await tx.with_(stock).set(sku, left - 1)
    await tx.with_(orders).set(order_id, order)
    return True


placed = await store.tx(sell)
```

```go
stock, err := kv.OpenBucket[int64](store, "stock")
orders, err := kv.OpenBucket[Order](store, "orders")

err = store.Tx(ctx, func(tx *tinystore.Tx) error {
	left, _, err := stock.In(tx).Get(ctx, sku)
	if err != nil {
		return err
	}
	if left < 1 {
		return ErrSoldOut // rolls back
	}
	if err := stock.In(tx).Set(ctx, sku, left-1); err != nil {
		return err
	}
	return orders.In(tx).Set(ctx, orderID, order)
})
```

```rust
let stock = store.bucket::<i64>("stock").open()?;
let orders = store.bucket::<Order>("orders").open()?;

let placed = store.tx(|tx| -> Result<bool, ShopError> {
    let left = tx.with(&stock).get(&sku)?.unwrap_or(0);
    if left < 1 {
        return Ok(false);
    }
    tx.with(&stock).set(&sku, &(left - 1))?;
    tx.with(&orders).set(&order_id, &order)?;
    Ok(true)
})?;
```

- Pass each handle through `tx.with`. Use `with_` in Python and `In(tx)` in Go. Calling the outer handle inside fails with `invalid`. Go does not refuse it: that call is not part of the transaction.
- `store.tx` only covers `kv.db`. To commit keys with SQL rows or jobs, open `db.bucket` and `db.queue` and use `db.tx`.
- Over the pipe or network, `store.tx` retries when a key it read changed. Keep your function free of outside side effects.
- Retries run for 30 seconds, and at least 8 times, then fail with `conflict`.
- In Rust, `store.tx` holds `kv.db`'s writer. A write to a SQL database inside it fails with `unavailable` if that database waits for `kv.db`.

> [!WARNING]
> **Large `take` calls in a transaction**
> A transaction returns all `take` values in one response, up to 64 MiB. If it exceeds that limit, the commit has already happened and the call fails with `outcome unknown`. Take large values one at a time outside the transaction.

## Keep keys safe and typed

Never store raw passwords, session tokens, or sign-in codes as keys. Store their SHA-256 digest instead. Keys are never encrypted, even in encrypted buckets, so backups, logs, and errors can show them.

To encrypt values with the store key, see [Backup and encryption keys](../operate/backup-and-keys.md).

In Rust, `Some(())` and `Some(None)` fail with `invalid` because `None` and `()` store as no value.

## Limits and defaults

| What                             | Limit or default                              |
|----------------------------------|-----------------------------------------------|
| Key size, including owners       | 1 KiB                                         |
| Value size                       | 1 MiB                                         |
| `list` page size                 | 1,000 keys and 4 MiB of values                |
| Default expiry                   | none                                          |
| Idle key renewal                 | once a thirtieth of its span has passed       |
| `update` and `store.tx` retries  | 30 seconds, and at least 8 times              |
| `take` values in one transaction | 64 MiB (2 MiB from a server of 0.13 or older) |

## See also

- [Counters, rate limits, and quotas](limits.md): totals, traffic smoothing, and plan limits.
- [Once](once.md): run work once per key and keep the answer.
- [Backup and encryption keys](../operate/backup-and-keys.md): encrypt values and rotate keys.
- [API reference](../reference/api.md): every KV call in each language.
