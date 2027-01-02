# Counters, rate limits, and quotas

The KV engine gives you three ways to count by key in `kv.db`. Pick the one that matches your durability and window rules.

| You want                                   | Use                       | On a crash            |
|--------------------------------------------|---------------------------|-----------------------|
| a durable total, or use inside `store.tx`  | counter (default)         | loses nothing         |
| a fast total in memory                     | counter with `flushEvery` | loses at most 1 span  |
| steady traffic with a burst, or `pause`    | rate limit                | loses at most 1 burst |
| plan limits that reset, `charge`, `refund` | quota                     | loses nothing         |
| at most N in any past window from now      | not supported             | —                     |

## Count totals with counters

Counters store numbers by key that only add up. Keep them durable by default, or add `flushEvery` to batch writes in memory.

```ts
const attempts = store.counters('login-attempts', { ttl: '15m' })
const views = store.counters('page-views', { flushEvery: '1s' })

const n = await attempts.add(clientIp, 1) // 1, 2, 3…
await attempts.get(clientIp) // the count, 0 when there is none
await views.add('/notes', 1)
```

```python
attempts = store.counters("login-attempts", ttl="15m")
views = store.counters("page-views", flush_every="1s")

n = await attempts.add(client_ip, 1)  # 1, 2, 3…
await attempts.get(client_ip)  # the count, 0 when there is none
await views.add("/notes", 1)
```

```go
attempts, err := kv.OpenCounters(store, "login-attempts", kv.TTL(15*time.Minute))
views, err := kv.OpenCounters(store, "page-views", kv.FlushEvery(time.Second))

n, err := attempts.Add(ctx, clientIP, 1) // 1, 2, 3…
count, err := attempts.Get(ctx, clientIP)
_, err = views.Add(ctx, "/notes", 1)
```

```rust
let attempts = store.counters("login-attempts").ttl(Duration::from_mins(15)).open()?;
let views = store.counters("page-views").flush_every(Duration::from_secs(1)).open()?;

let n: i64 = attempts.add(&client_ip, 1)?; // 1, 2, 3…
views.add("/notes", 1)?;
```

- A missing or expired counter returns `0`.
- A counter's `ttl` starts at its first `add` and does not slide. Use a rate limit for a lockout that does not reset on a clock edge.
- Going past the `int64` maximum fails with `limit` and changes nothing.
- Counters with `flushEvery` cannot join `store.tx`. Spell `flushEvery` as `flush_every` in Python and `kv.FlushEvery` in Go.
- On a copy node, a durable `add` is queued for the home. It answers at once with this node's count. `flushEvery` adds, `delete`, and `clear` wait for the home.

## Limit traffic with a rate limit

A rate limit lets requests through at a steady rate with a burst on top. It has no fixed window edge, and `allow` returns an answer instead of throwing.

```ts
const api = store.rateLimit('api', { rate: '100/s', burst: 20 })

const { ok, left, retryAt } = await api.allow(userId)
if (!ok) return new Response('slow down', { status: 429, headers: { 'retry-after': secondsUntil(retryAt!) } })
```

```python
api = store.rate_limit("api", rate="100/s", burst=20)

answer = await api.allow(user_id)  # Allowance(ok, left, retry_at, windows)
if not answer.ok:
    return Response("slow down", status_code=429, headers={"retry-after": seconds_until(answer.retry_at)})
```

```go
api, err := kv.OpenRateLimit(store, "api", kv.Rate(100, time.Second), kv.Burst(20))

answer, err := api.Allow(ctx, userID) // kv.Allowance{OK, Left, RetryAt}
if err == nil && !answer.OK {
	w.Header().Set("Retry-After", secondsUntil(answer.RetryAt))
	w.WriteHeader(http.StatusTooManyRequests)
}
```

```rust
let api = store.rate_limit("api").rate(100, Duration::from_secs(1)).burst(20).open()?;

let answer = api.allow(&user_id)?; // Allowance { ok, left, retry_at, .. }
if !answer.ok {
    return Ok(too_many_requests(answer.retry_at));
}
```

| Call                | Does                                                 |
|---------------------|------------------------------------------------------|
| `allow(key)`        | counts one request and says if it passes             |
| `allow(key, n)`     | counts `n` requests at once, all or none             |
| `allow` with `wait` | waits for its turn, up to that long                  |
| `peek(key)`         | checks if one request would pass, counting nothing   |
| `pause(key, until)` | blocks the key until that time                       |
| `reset(key)`        | clears the key and its pause, restoring a full burst |

`allow` returns `ok`, `left`, and `retryAt`. In Python and Rust it is `retry_at`. In Go it is `RetryAt`. Asking for more than `burst` at once fails with `invalid`.

Rate limits run in memory and flush to `kv.db` every second. A crash can allow at most one extra burst. On a copy node, `allow`, `pause`, and `reset` wait for the home node. `peek` reads the local copy.

## Wait for your turn

When your code would sleep until `retryAt` and try again, pass `wait` instead. The store keeps a line for each key, so the first to come is the first to pass.

```ts
const turn = await api.allow('account-1', { wait: '10s' })
if (!turn.ok) return run.snooze(turn.retryAt!) // its turn is more than 10 seconds away
```

```python
turn = await api.allow("account-1", wait="10s")
if not turn.ok:
    return run.snooze(turn.retry_at)  # its turn is more than 10 seconds away
```

```go
turn, err := api.Allow(ctx, "account-1", kv.Wait(10*time.Second))
if err == nil && !turn.OK {
	return run.SnoozeUntil(turn.RetryAt) // its turn is more than 10 seconds away
}
```

```rust
let turn = api.key("account-1").wait(Duration::from_secs(10)).allow()?;
if let Some(retry_at) = turn.retry_at {
    return Ok(run.snooze(retry_at)); // its turn is more than 10 seconds away
}
```

- If the turn cannot come in time, the call answers at once and does not wait for nothing.
- While others wait, an `allow` without `wait` is refused, and its `retryAt` is behind them.
- A `pause` holds everyone in line. Those who cannot wait that long are answered right away.
- If you cancel the call, its turn goes to the next caller.
- A wait inside `store.tx` fails with `invalid`, because it would block every other write. Go does not check this.
- One connection can have 512 waiting calls. One more is answered at once, as without `wait`.
- On a copy node, callers ask the home node again when their turn comes, in no fixed order.

## Pause a key after a 429

When another service returns `429` with `retry-after`, call `pause` to stop every caller sharing that key.

```ts
const api = store.rateLimit('remote', { rate: '20/s', burst: 20 })

const turn = await api.allow('account-1')
if (!turn.ok) return run.snooze(turn.retryAt!) // paused or over the rate: the job comes back then
const res = await fetch(url)
if (res.status === 429) {
	const retryAt = new Date(Date.now() + Number(res.headers.get('retry-after')) * 1000)
	await api.pause('account-1', { until: retryAt })
	return run.snooze(retryAt)
}
```

```python
api = store.rate_limit("remote", rate="20/s", burst=20)

turn = await api.allow("account-1")
if not turn.ok:
    return run.snooze(turn.retry_at)  # paused or over the rate: the job comes back then
res = await client.get(url)
if res.status_code == 429:
    retry_at = datetime.now(UTC) + timedelta(seconds=int(res.headers["retry-after"]))
    await api.pause("account-1", until=retry_at)
    return run.snooze(retry_at)
```

```go
api, err := kv.OpenRateLimit(store, "remote", kv.Rate(20, time.Second), kv.Burst(20))

turn, err := api.Allow(ctx, "account-1")
if err == nil && !turn.OK {
	return run.SnoozeUntil(turn.RetryAt) // paused or over the rate: the job comes back then
}
res, err := http.Get(url)
if err == nil && res.StatusCode == http.StatusTooManyRequests {
	seconds, _ := strconv.Atoi(res.Header.Get("Retry-After"))
	retryAt := time.Now().Add(time.Duration(seconds) * time.Second)
	err = api.Pause(ctx, "account-1", retryAt)
	return run.SnoozeUntil(retryAt)
}
```

```rust
let api = store.rate_limit("remote").rate(20, Duration::from_secs(1)).burst(20).open()?;

let turn = api.allow("account-1")?;
if let Some(retry_at) = turn.retry_at {
    return Ok(run.snooze(retry_at)); // paused or over the rate: the job comes back then
}
if let Err(TooManyRequests { retry_after }) = call_the_service() {
    api.pause("account-1", retry_after)?; // a Duration from now, or a SystemTime
    return Ok(run.snooze(retry_after));
}
```

- `pause` writes to `kv.db` right away, so restarts keep it. `reset` on a paused key also saves right away.
- A pause only grows. A shorter pause does nothing.
- When the pause ends, one request passes first. The rest follow at the normal rate, not as a burst.
- A pause past the year 2262 fails with `invalid`.
- `until` takes a time or a span like `'60s'`. In Go, pass a `time.Time`.

## Enforce plan limits with quotas

A quota counts uses against named windows for a plan. `allow` counts a use in every window or in none.

```ts
const messages = store.quota('messages', { session: '100/5h', weekly: '300/7d' })

const used = await messages.allow(userId)
if (!used.ok) return { status: 429, retryAt: used.retryAt, weekly: used.windows.weekly }
await messages.refund(userId) // the model failed: give the use back
```

```python
messages = store.quota("messages", session="100/5h", weekly="300/7d")

used = await messages.allow(user_id)
if not used.ok:
    return Response(429, retry_at=used.retry_at, weekly=used.windows["weekly"])
await messages.refund(user_id)  # the model failed: give the use back
```

```go
messages, err := kv.OpenQuota(store, "messages",
	kv.Window("session", 100, 5*time.Hour), kv.Window("weekly", 300, 7*24*time.Hour))

used, err := messages.Allow(ctx, strconv.FormatInt(userID, 10))
if err == nil && !used.OK {
	return tooMany(used.RetryAt, used.Windows["weekly"])
}
err = messages.Refund(ctx, strconv.FormatInt(userID, 10)) // the model failed: give the use back
```

```rust
let messages = store
    .quota("messages")
    .window("session", 100, Duration::from_hours(5))
    .window("weekly", 300, Duration::from_hours(24 * 7))
    .open()?;

let used = messages.allow(user_id)?;
if !used.ok {
    return Ok(too_many(used.retry_at, used.window("weekly")));
}
messages.refund(user_id)?; // the model failed: give the use back
```

Every `allow` and `charge` writes to `kv.db` right away, so a crash never gives out free uses. A refused window leaves the other windows untouched.

Each window gives `used`, `limit`, `left`, and `resetsAt`. In Python and Rust it is `resets_at`. In Go it is `ResetsAt`.

- `allow(key, n)` fails with `invalid` if `n` exceeds a window's limit.
- `refund(key, n)` lowers every current window, never below zero. Pass it the answer of `allow` or `charge`, and a window that reset since then stays as it is.
- A span window like `'100/5h'` starts at each key's first use. Its last uses and the next window's first uses can arrive close together.
- `peek` reads without counting, and `reset` forgets the key.

## Reset quotas on a calendar

Use a calendar window when every key should reset at the same local day, week, or month boundary.

```ts
const tokens = store.quota('tokens', {
	daily: { limit: 1000, calendar: 'day', timeZone: 'Europe/Moscow' },
	monthly: { limit: 20_000, calendar: 'month', timeZone: 'Europe/Moscow' },
})
```

```python
tokens = store.quota(
    "tokens",
    daily=tinystore.CalendarWindow(1000, calendar="day", time_zone="Europe/Moscow"),
    monthly=tinystore.CalendarWindow(20_000, calendar="month", time_zone="Europe/Moscow"),
)
```

```go
tokens, err := kv.OpenQuota(store, "tokens",
	kv.WindowCalendar("daily", 1000, tinystore.Day, "Europe/Moscow"),
	kv.WindowCalendar("monthly", 20_000, tinystore.Month, "Europe/Moscow"))
```

```rust
let tokens = store
    .quota("tokens")
    .calendar("daily", 1000, Calendar::Day, "Europe/Moscow")
    .calendar("monthly", 20_000, Calendar::Month, "Europe/Moscow")
    .open()?;
```

Weeks start on Monday. Days are 23 or 25 hours long when daylight saving time shifts. You can mix span and calendar windows in one quota. An unknown time zone fails with `invalid`.

## Charge a cost after the work

When you only learn the cost after a call finishes, check with `peek`, run the call, then call `charge`.

```ts
if (!(await tokens.peek('team-1')).ok) return tooMany()
const reply = await model.reply(messages) // 250 tokens, and only 100 were left
const standing = await tokens.charge('team-1', reply.tokens) // counted all the same
standing.ok // false: the next allow is refused until the window resets
```

```python
if not (await tokens.peek("team-1")).ok:
    return too_many()
reply = await model.reply(messages)  # 250 tokens, and only 100 were left
standing = await tokens.charge("team-1", reply.tokens)  # counted all the same
standing.ok  # False: the next allow is refused until the window resets
```

```go
before, err := tokens.Peek(ctx, "team-1")
if err == nil && !before.OK {
	return tooMany(before.RetryAt)
}
reply, err := model.Reply(ctx, messages)                       // 250 tokens, and only 100 were left
standing, err := tokens.Charge(ctx, "team-1", reply.Tokens) // counted all the same
// standing.OK is false: the next Allow is refused until the window resets
```

```rust
if !tokens.peek("team-1")?.ok {
    return Ok(too_many());
}
let reply = model.reply(&messages)?; // 250 tokens, and only 100 were left
let standing = tokens.charge("team-1", reply.tokens)?; // counted all the same
assert!(!standing.ok); // the next allow is refused until the window resets
```

`charge` counts in every window even past the limit. After it goes over, `ok` is `false`, `used` is above `limit`, and `left` is `0`. A charge of `0` counts nothing.

## Count an estimate before the work

Many calls at once can all pass `peek` and push the key over its limit. To stop that, count the most a call may cost first. Then correct it when you know the real cost.

```ts
const held = await tokens.allow('team-1', 400) // the most this call may cost
if (!held.ok) return tooMany(held.retryAt)
const { used } = await model.reply(messages)
if (used < 400) await tokens.refund('team-1', 400 - used, { of: held })
else await tokens.charge('team-1', used - 400)
```

```python
held = await tokens.allow("team-1", 400)  # the most this call may cost
if not held.ok:
    return too_many(held.retry_at)
used = (await model.reply(messages)).tokens
if used < 400:
    await tokens.refund("team-1", 400 - used, of=held)
else:
    await tokens.charge("team-1", used - 400)
```

```go
held, err := tokens.Allow(ctx, "team-1", kv.Uses(400)) // the most this call may cost
if err == nil && !held.OK {
	return tooMany(held.RetryAt)
}
reply, err := model.Reply(ctx, messages)
if reply.Tokens < 400 {
	err = tokens.Refund(ctx, "team-1", kv.Uses(400-reply.Tokens), kv.Of(held))
} else {
	_, err = tokens.Charge(ctx, "team-1", reply.Tokens-400)
}
```

```rust
let held = tokens.allow_n("team-1", 400)?; // the most this call may cost
if !held.ok {
    return Ok(too_many(held.retry_at));
}
let used = model.reply(&messages)?.tokens;
if used < 400 {
    tokens.refund_n("team-1", 400 - used, &held)?;
} else {
    tokens.charge("team-1", used - 400)?;
}
```

`of` names the answer you correct. If the day ended during the work, the new day keeps its own count. TinyStore does not remember refunds, so correct each answer only once.

If the work fails, refund the whole estimate. If your program crashes before that, the estimate stays counted until its windows reset. The key can lose some uses this way, but it never gets extra ones.

## Limits and defaults

| What                    | Limit or default          |
|-------------------------|---------------------------|
| Windows per quota       | 1 to 8                    |
| `charge` amount         | no limit                  |
| Calls that wait at once | 512 per connection        |
| Rate limit `pause` end  | by the year 2262          |
| Keys in memory per name | 100,000, more flush early |
| Counter value           | `int64`                   |

## See also

- [KV](README.md): buckets, expiry, branches, and transactions.
- [Metrics](../metrics/README.md): counters you chart over time.
- [Limits and promises](../operate/limits-and-promises.md): every bound in TinyStore.
- [API reference](../reference/api.md): every KV call in each language.
