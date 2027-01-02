# Quotas

A quota counts uses against a plan, in named windows that reset on their
own: 100 messages per 5 hours and 300 per week, or 1,000 tokens per day in
your time zone. `allow` counts a use in every window or in none and answers
when each window resets. `charge` counts a cost that you learn after the work,
and `refund` gives a use back when the work failed.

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

## Reset at midnight in a time zone

A window such as `'1000/1d'` starts at each key's first use, so every key has
its own midnight. Give the window a calendar, and it resets for every key when
the local day, week or month ends:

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

- A day is 23 or 25 hours long on the days the clock moves, and a week starts
  on Monday (contract KV-23).
- A quota can mix windows of both kinds.
- `resetsAt` is known before the key's first use. For a window of a span it is
  empty until then.
- If you change a window from a span to a calendar under the same name, a key
  can start from zero once. An old use that would reset after the new window
  ends is forgotten.
- A zone that doesn't exist is `invalid`.

## Count a cost you learn afterwards: charge

You don't know what a call to a model costs until it has answered. Check that
something is left, make the call, and charge what it came to:

```ts
if (!(await tokens.peek('team-1')).ok) return tooMany()
const answer = await model.reply(messages) // 250 tokens, and only 100 were left
const standing = await tokens.charge('team-1', answer.tokens) // counted all the same
standing.ok // false: the next allow is refused until the window resets
```

```python
if not (await tokens.peek("team-1")).ok:
    return too_many()
answer = await model.reply(messages)  # 250 tokens, and only 100 were left
standing = await tokens.charge("team-1", answer.tokens)  # counted all the same
standing.ok  # False: the next allow is refused until the window resets
```

```go
before, err := tokens.Peek(ctx, "team-1")
if err == nil && !before.OK {
	return tooMany(before.RetryAt)
}
answer, err := model.Reply(ctx, messages)                       // 250 tokens, and only 100 were left
standing, err := tokens.Charge(ctx, "team-1", answer.Tokens) // counted all the same
// standing.OK is false: the next Allow is refused until the window resets
```

```rust
if !tokens.peek("team-1")?.ok {
    return Ok(too_many());
}
let answer = model.reply(&messages)?; // 250 tokens, and only 100 were left
let standing = tokens.charge("team-1", answer.tokens)?; // counted all the same
assert!(!standing.ok); // the next allow is refused until the window resets
```

- `charge` counts in every window, past the limit too, and accepts more than a
  whole window's limit at once (contract KV-24).
- It answers how the key stands after it: `ok` says whether one more use would
  pass. `used` can then be larger than `limit`, and `left` is 0.
- A charge of 0 counts nothing.
- `peek` holds nothing back. If ten calls check at the same moment, all ten
  pass, and the key can go over its limit by what they cost together.

## What an answer holds

```text
{ ok: false, left: 0, retryAt: 2026-10-20T09:20:00Z,
  windows: { session: { used: 100, limit: 100, left: 0, resetsAt: … },
             weekly:  { used: 212, limit: 300, left: 88, resetsAt: … } } }
```

Each window's `used`, `limit`, `left` and
`resetsAt / resets_at / ResetsAt / resets_at` let a page say "88 messages left this week, resets on Monday".

## How it behaves

- A window of a span starts at the key's first use and resets on its own, a
  span later. A window of a calendar is the local day, week or month.
- `allow` counts in every window, or in none: a use refused because the
  weekly window is full does not use up the 5-hour window.
- `allow(key, n)` counts `n` uses at once; more than a window's limit at once
  never passes and is `invalid`. Use [`charge`](#count-a-cost-you-learn-afterwards-charge)
  for a cost that was already spent.
- `refund(key, n)` takes `n` uses off every window as it is now, and never
  goes below zero. It doesn't know which use it gives back. If a use was
  counted before a window reset and you refund it afterwards, the refund lowers
  the count of the new window.
- `peek(key)` gives the answer without counting; `reset(key)` forgets the key.
- A quota is written on every `allow` and `charge`, unlike a rate limit: a plan's limit is
  a promise to a customer, and a crash must not hand out free uses.

| What              | Limit                                                              |
|-------------------|--------------------------------------------------------------------|
| windows per quota | one to eight                                                       |
| a window's rate   | as `'100/5h'`, `'300/7d'`, or a limit per local day, week or month |
| uses of a charge  | none: past every limit                                             |

## Async Rust

With the `async` feature, `aio`'s quotas count the same way, and you await
each call. See [Rust with async](../../handbook/start/rust-async.md).

```rust
use std::time::Duration;
use tinystore::Options;
use tinystore::aio::Store;

let store = Store::open("data", Options::default())?;
let messages = store
    .quota("messages")
    .window("session", 100, Duration::from_hours(5))
    .window("weekly", 300, Duration::from_hours(24 * 7))
    .open()?;

let used = messages.allow(user_id).await?; // one durable write, in every window or none
if !used.ok {
    return Ok(too_many(used.retry_at, used.window("weekly")));
}
messages.refund(user_id).await?;
```

`allow`, `allow_n`, `charge`, `refund`, `refund_n` and `reset` are writes, and
`peek` is a point read.

## See also

- [KV](README.md): the engine's overview.
- [Rate limits](rate-limits.md): smoothing traffic instead of counting a plan,
  and [which to choose](rate-limits.md#rate-limit-or-quota).
- [Limits per plan](../../handbook/chat/sessions-and-limits.md#limits-per-plan)
  in the Handbook.
