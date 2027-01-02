# Rate limits

A rate limit lets a key through at a steady rate, with a burst on top: 100
requests a second per user, 5 sign-in guesses a minute per IP. There is no
window edge that lets twice the rate through, and `allow` answers instead of
throwing, with the time the next request may try again.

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

## The calls

| Call                | Does                                                                             |
|---------------------|----------------------------------------------------------------------------------|
| `allow(key)`        | counts one request and says whether it passes                                    |
| `allow(key, n)`     | counts `n` at once, all of them or none                                          |
| `peek(key)`         | the answer one request would get, counting nothing                               |
| `pause(key, until)` | lets nothing through [until a time](#pause-a-key-when-a-service-answers-429)     |
| `reset(key)`        | forgets the key and ends its pause, so its next request starts with a full burst |

`allow` returns `ok`, how many more would pass now as `left`, and when a
refused request may try again as `retryAt / retry_at / RetryAt / retry_at`.

## Pause a key when a service answers 429

When you call someone else's API, the service decides when you may come back.
It answers `429` with a `retry-after`, and only the caller that got the answer
knows. `pause` tells everyone who shares the key:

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

- Until the pause ends, `allow` and `peek` answer `ok: false` in every process
  and on every node, and `retryAt` is the end of the pause (contract KV-22).
- When it ends, one request passes, and the next ones follow at the rate. The
  service does not get a full burst at once.
- A pause only grows. A late answer with a shorter time changes nothing, and
  `reset` ends the pause.
- `pause` returns after the pause is saved to disk, so a restart does not
  forget it. The `reset` of a paused key is saved the same way.
- `until` is a time or a span from now, such as `'60s'`. In Go it is a
  `time.Time`.
- `retryAt` can be later than the end of the pause in two cases: when the
  key's own rate lets nothing through that early, and when you have since
  opened the limit with a burst that refills in less time. It is never earlier.
- A pause past the year 2262 is `invalid`.

## How it behaves

- `rate` is the steady rate, as `'100/s'`, `'5/m'` or `'1000/h'`; `burst` is
  how many may pass at once.
- More requests at once than the burst never pass, and are `invalid`.
- The limit's times live in memory and reach `kv.db` every second. A crash
  can let at most one burst more through, which is the trade for a check that
  costs no disk write. A pause is the exception, and is written at once.
- On a node that copies `kv.db`, `allow`, `pause` and `reset` ask the file's
  home and wait for its answer. `peek` reads the node's copy.

## Rate limit or quota

| You want                                     | Use                                        |
|----------------------------------------------|--------------------------------------------|
| traffic smoothed: 100 a second, 20 at once   | a rate limit, `rate: '100/s'`, `burst: 20` |
| a count a plan sells: 100 messages in 5 h    | a quota, `session: '100/5h'`               |
| a budget per day, in your users' time zone   | a quota with a window of a calendar        |
| to wait as long as a service asks            | a rate limit's `pause`                     |
| at most 5 in any 60 s, counted back from now | neither: no sliding window is built        |

- A rate limit has no window: a key earns back one use every `1/rate`, up to
  `burst`.
- A quota's window starts at a key's first use and resets a span later, or
  follows [a calendar](quotas.md#reset-at-midnight-in-a-time-zone). It is
  written on every `allow`, so a crash hands out no use.
- A quota of `'5/1m'` is the nearest to "5 a minute": 5 pass in each window,
  but a window's last uses and the next one's first pass within seconds. One
  use at 0 s, four at 58 s and five at 61 s all pass: nine in three seconds.

## Async Rust

With the `async` feature, `aio`'s rate limits decide the same way, and you
await each call. See [Rust with async](../../handbook/start/rust-async.md).

```rust
use std::time::Duration;
use tinystore::Options;
use tinystore::aio::Store;

let store = Store::open("data", Options::default())?;
let api = store.rate_limit("api").rate(100, Duration::from_secs(1)).burst(20).open()?;

let answer = api.allow(&user_id).await?; // decided in memory, in its first poll
if !answer.ok {
    return Ok(too_many_requests(answer.retry_at));
}
```

A rate limit keeps its times in memory, so `allow`, `allow_n`, `peek` and
`reset` answer in their future's first poll. When memory does not hold a key
yet, the call reads it from `kv.db` first, on the store's threads if the read
would wait. Once its future was polled, an `allow` or a `reset` takes effect
even if you drop the future (contract DUR-11). `pause`, and the `reset` of a
paused key, commit on the store's threads before they answer.

## See also

- [KV](README.md): the engine's overview.
- [Quotas](quotas.md): uses per plan, in windows that reset.
- [Sign in with a code](../../handbook/chat/sessions-and-limits.md#sign-in-with-a-code):
  a rate limit on guesses.
