# kv: buckets, counters, limits, once and the store's transaction

Snapshot `98a3242f`. Every handle of kv has its `aio` twin of the same name,
opened the same way, with the same verbs; each call that reads, writes or
waits is awaited. Opening a handle stays a plain call, done once at start,
as the foundation says; `under`, `key` and the `KeyCall`'s options are plain
calls too, since they touch no file.

| A kv call                                                                | Runs                                                | Its future dropped                                  |
|--------------------------------------------------------------------------|-----------------------------------------------------|-----------------------------------------------------|
| a write of a key or a branch (`set`, `take`, `add`, `allow` of a quota…) | writer: queued, the future woken by its completion  | once polled, it commits; its answer is dropped      |
| a key's read (`get`, `entry`, `has`, a counter, a `peek`)                | inline, in the poll that starts it                  | nothing to stop: it answered in that poll           |
| what counts in memory (counters with `flush_every`, a rate limit)        | inline: a step in memory                            | nothing to stop                                     |
| a page (`list`, each page of `all`)                                      | pool                                                | the read stops and gives its reader back (STORE-09) |
| a `once` run waiting for the run under way                               | waiter in the engine's runs; no thread              | its waiter wakes nobody; nothing else changes       |
| `store.tx`                                                               | pool: its closure, blocking, holding kv.db's writer | runs to its end; its answer is dropped              |

A bucket opened from a database, `db.bucket(…)`, is the same `aio::Bucket`:
its writes queue at the database's writer through the same completions, since
a handle's file is the one it was opened in (`kv/scope.rs:147`).

## Bucket

Blocking, as `docs/guides/kv/README.md` shows it:

```rust
use std::time::Duration;
use tinystore::{Options, Store};

let store = Store::open("data", Options::default())?;
let sessions = store.bucket::<Session>("sessions").idle(Duration::from_hours(24 * 30)).open()?;
let codes = store.bucket::<i64>("sign-in-codes").ttl(Duration::from_mins(15)).open()?;

sessions.under(user_id).set(digest(&token), &session)?;
let session = sessions.under(user_id).get(digest(&token))?;
let user_id = codes.take(digest(&code))?; // read and delete in one write
sessions.under(user_id).clear()?; // signed out everywhere
```

`aio`:

```rust
use std::time::Duration;
use tinystore::Options;
use tinystore::aio::Store;

let store = Store::open("data", Options::default())?;
let sessions = store.bucket::<Session>("sessions").idle(Duration::from_hours(24 * 30)).open()?;
let codes = store.bucket::<i64>("sign-in-codes").ttl(Duration::from_mins(15)).open()?;

sessions.under(user_id).set(digest(&token), &session).await?;
let session = sessions.under(user_id).get(digest(&token)).await?;
let user_id = codes.take(digest(&code)).await?;
sessions.under(user_id).clear().await?;
```

A page and every key of a branch:

```rust
let page = targets.list(100, None)?;
let after = targets.list(100, page.next.as_deref())?;
for entry in sessions.under(user_id).all() {
    let entry = entry?;
    println!("{} until {:?}", entry.key, entry.expires_at);
}
```

```rust
use futures::StreamExt; // or tokio_stream::StreamExt: aio::All is a futures_core::Stream

let page = targets.list(100, None).await?;
let after = targets.list(100, page.next.as_deref()).await?;
let mut all = sessions.under(user_id).all();
while let Some(entry) = all.next().await {
    let entry = entry?;
    println!("{} until {:?}", entry.key, entry.expires_at);
}
```

`all` reads a page on the pool each time the one before is used up, and holds
no snapshot between pages (KV-13); dropping the stream stops the page under
way and reads no more.

An idle bucket's read can write: a key read in its last minute is renewed
before the read answers (KV-07, `kv/bucket.rs:703`). In `aio` that read runs
inline, queues the renewal at the writer, and answers once it commits; dropped
meanwhile, the renewal still commits. A renewal due later goes to the next
flush, as today.

| Call        | Blocking                                                               | aio                                                                          | Runs                                            | Built from                                                                            | A drop                                     |
|-------------|------------------------------------------------------------------------|------------------------------------------------------------------------------|-------------------------------------------------|---------------------------------------------------------------------------------------|--------------------------------------------|
| `bucket`    | `fn bucket<V: Value>(&self, name: &str) -> BucketBuilder<V>`           | the same on `aio::Store`, giving `aio::BucketBuilder<V>`                     | plain                                           | `kv/bucket.rs:63`                                                                     | -                                          |
| `ttl`       | `fn ttl(self, ttl: Duration) -> Self`                                  | the same                                                                     | plain                                           | `kv/bucket.rs:89`                                                                     | -                                          |
| `idle`      | `fn idle(self, idle: Duration) -> Self`                                | the same                                                                     | plain                                           | `kv/bucket.rs:95`                                                                     | -                                          |
| `encrypted` | `fn encrypted(self) -> Self`                                           | the same                                                                     | plain                                           | `kv/bucket.rs:114`                                                                    | -                                          |
| `open`      | `fn open(self) -> Result<Bucket<V>>`                                   | `fn open(self) -> Result<aio::Bucket<V>>`, not awaited                       | blocking, once at start                         | `kv/bucket.rs:119`                                                                    | -                                          |
| `under`     | `fn under(&self, owner: impl Key) -> Bucket<V>`                        | `fn under(&self, owner: impl Key) -> aio::Bucket<V>`                         | plain                                           | `kv/bucket.rs:367`                                                                    | -                                          |
| `key`       | `fn key(&self, key: impl Key) -> KeyCall<'_, V>`                       | `fn key(&self, key: impl Key) -> aio::KeyCall<'_, V>`                        | plain                                           | `kv/bucket.rs:261`                                                                    | -                                          |
| `set`       | `fn set(&self, key: impl Key, value: &V) -> Result<()>`                | `async fn set(&self, key: impl Key, value: &V) -> Result<()>`                | writer                                          | `put_raw_then`, `kv/bucket.rs:445`; the value encoded at the call, `kv/bucket.rs:321` | commits; answer dropped                    |
| `create`    | `fn create(&self, key: impl Key, value: &V) -> Result<bool>`           | `async fn create(&self, key: impl Key, value: &V) -> Result<bool>`           | writer                                          | `put_raw_then` with `Put::OnlyNew`, its `Stamp::written`                              | commits; answer dropped                    |
| `add`       | `fn add(&self, key: impl Key) -> Result<bool>`, `Bucket<()>`           | `async fn add(&self, key: impl Key) -> Result<bool>`                         | writer                                          | as `create`, `kv/bucket.rs:741`                                                       | commits; answer dropped                    |
| `get`       | `fn get(&self, key: impl Key) -> Result<Option<V>>`                    | `async fn get(&self, key: impl Key) -> Result<Option<V>>`                    | inline; writer for a renewal in its last minute | `read_cell`, `kv/bucket.rs:620`; the renewal blocks today, `kv/bucket.rs:711`         | nothing to stop; a renewal queued commits  |
| `entry`     | `fn entry(&self, key: impl Key) -> Result<Option<Entry<V>>>`           | `async fn entry(&self, key: impl Key) -> Result<Option<Entry<V>>>`           | as `get`                                        | `kv/bucket.rs:270`                                                                    | as `get`                                   |
| `has`       | `fn has(&self, key: impl Key) -> Result<bool>`                         | `async fn has(&self, key: impl Key) -> Result<bool>`                         | as `get`; inline alone outside an idle bucket   | `kv/bucket.rs:371`                                                                    | as `get`                                   |
| `take`      | `fn take(&self, key: impl Key) -> Result<Option<V>>`                   | `async fn take(&self, key: impl Key) -> Result<Option<V>>`                   | writer                                          | missing: `take_work`, `kv/bucket.rs:327`, through `Scope::submit`, `kv/scope.rs:160`  | commits, the key gone; the value dropped   |
| `delete`    | `fn delete(&self, key: impl Key) -> Result<bool>`                      | `async fn delete(&self, key: impl Key) -> Result<bool>`                      | writer                                          | `remove_then`, `kv/bucket.rs:526`                                                     | commits; answer dropped                    |
| `expire`    | `fn expire(&self, key: impl Key, ttl: Duration) -> Result<bool>`       | `async fn expire(&self, key: impl Key, ttl: Duration) -> Result<bool>`       | writer                                          | `expire_then`, `kv/bucket.rs:541`                                                     | commits; answer dropped                    |
| `clear`     | `fn clear(&self) -> Result<()>`                                        | `async fn clear(&self) -> Result<()>`                                        | writer                                          | `clear_then`, `kv/bucket.rs:416`                                                      | commits                                    |
| `list`      | `fn list(&self, limit: usize, after: Option<&str>) -> Result<Page<V>>` | `async fn list(&self, limit: usize, after: Option<&str>) -> Result<Page<V>>` | pool                                            | `Bucket::list`, `kv/bucket.rs:293`, inside `CancellationToken::run` on a pool thread  | the read stops, its reader back            |
| `all`       | `fn all(&self) -> All<V>`, an `Iterator`                               | `fn all(&self) -> aio::All<V>`, a `Stream<Item = Result<Entry<V>>>`          | pool, a page at a time                          | `list` a page, as `All::next` does, `kv/bucket.rs:919`                                | the page under way stops; no more are read |

`Entry`, `Page` and `Version` are the same types in both: answers, not
handles.

## A call with its options: `KeyCall`

```rust
loop {
    let entry = settings.entry("home")?.expect("home");
    let next = Settings { theme: "dark".into(), ..entry.value };
    match settings.key("home").if_version(entry.version).set(&next) {
        Err(err) if err.kind() == ErrorKind::Conflict => continue, // someone else wrote: read again
        other => break other?,
    }
}
codes.key(digest(&code)).ttl(Duration::from_hours(1)).set(&user_id)?;
```

```rust
loop {
    let entry = settings.entry("home").await?.expect("home");
    let next = Settings { theme: "dark".into(), ..entry.value };
    match settings.key("home").if_version(entry.version).set(&next).await {
        Err(err) if err.kind() == ErrorKind::Conflict => continue,
        other => break other?,
    }
}
codes.key(digest(&code)).ttl(Duration::from_hours(1)).set(&user_id).await?;
```

The options stay plain; only the last step is awaited. A ttl or a time on a
`take` or a `delete` is `Invalid` before anything is queued, as today
(`kv/key_call.rs:107`).

| Call         | Blocking                                        | aio                                                | Runs   | Built from                                                        | A drop                  |
|--------------|-------------------------------------------------|----------------------------------------------------|--------|-------------------------------------------------------------------|-------------------------|
| `ttl`        | `fn ttl(self, ttl: Duration) -> Self`           | the same                                           | plain  | `kv/key_call.rs:27`                                               | -                       |
| `expires_at` | `fn expires_at(self, time: SystemTime) -> Self` | the same                                           | plain  | `kv/key_call.rs:33`                                               | -                       |
| `if_version` | `fn if_version(self, version: Version) -> Self` | the same                                           | plain  | `kv/key_call.rs:40`                                               | -                       |
| `set`        | `fn set(self, value: &V) -> Result<()>`         | `async fn set(self, value: &V) -> Result<()>`      | writer | `put_raw_then` with the call's `WriteOptions`, `kv/bucket.rs:445` | commits; answer dropped |
| `create`     | `fn create(self, value: &V) -> Result<bool>`    | `async fn create(self, value: &V) -> Result<bool>` | writer | `put_raw_then`, `Put::OnlyNew`                                    | commits; answer dropped |
| `take`       | `fn take(self) -> Result<Option<V>>`            | `async fn take(self) -> Result<Option<V>>`         | writer | missing: the typed `take_then` of `Bucket::take`, with options    | commits, the key gone   |
| `delete`     | `fn delete(self) -> Result<bool>`               | `async fn delete(self) -> Result<bool>`            | writer | `remove_then`, `kv/bucket.rs:526`                                 | commits; answer dropped |
| `expire`     | `fn expire(self) -> Result<bool>`               | `async fn expire(self) -> Result<bool>`            | writer | `expire_then`, `kv/bucket.rs:541`                                 | commits; answer dropped |

## Counters

```rust
let attempts = store.counters("login-attempts").ttl(Duration::from_mins(15)).open()?;
let views = store.counters("page-views").flush_every(Duration::from_secs(1)).open()?;

let n: i64 = attempts.add(&client_ip, 1)?; // 1, 2, 3…
views.add("/notes", 1)?;
```

```rust
let attempts = store.counters("login-attempts").ttl(Duration::from_mins(15)).open()?;
let views = store.counters("page-views").flush_every(Duration::from_secs(1)).open()?;

let n: i64 = attempts.add(&client_ip, 1).await?; // a durable write, shared with others
views.add("/notes", 1).await?; // a number in memory: answered in its first poll
```

What the builder chose decides where a call runs, never the call: counters
written each add go to the writer, counters kept in memory answer inline.

| Call          | Blocking                                              | aio                                                         | Runs                              | Built from                                                                                                                       | A drop                  |
|---------------|-------------------------------------------------------|-------------------------------------------------------------|-----------------------------------|----------------------------------------------------------------------------------------------------------------------------------|-------------------------|
| `counters`    | `fn counters(&self, name: &str) -> CountersBuilder`   | the same on `aio::Store`, giving `aio::CountersBuilder`     | plain                             | `kv/counters.rs:34`                                                                                                              | -                       |
| `ttl`         | `fn ttl(self, ttl: Duration) -> Self`                 | the same                                                    | plain                             | `kv/counters.rs:42`                                                                                                              | -                       |
| `flush_every` | `fn flush_every(self, span: Duration) -> Self`        | the same                                                    | plain                             | `kv/counters.rs:50`                                                                                                              | -                       |
| `open`        | `fn open(self) -> Result<Counters>`                   | `fn open(self) -> Result<aio::Counters>`, not awaited       | blocking, once at start           | `kv/counters.rs:55`                                                                                                              | -                       |
| `under`       | `fn under(&self, owner: impl Key) -> Counters`        | `fn under(&self, owner: impl Key) -> aio::Counters`         | plain                             | `kv/counters.rs:91`                                                                                                              | -                       |
| `add`         | `fn add(&self, key: impl Key, n: i64) -> Result<i64>` | `async fn add(&self, key: impl Key, n: i64) -> Result<i64>` | writer; inline with `flush_every` | `add_then`, `kv/counters.rs:124`                                                                                                 | commits; answer dropped |
| `get`         | `fn get(&self, key: impl Key) -> Result<i64>`         | `async fn get(&self, key: impl Key) -> Result<i64>`         | inline                            | `kv/counters.rs:141`                                                                                                             | nothing to stop         |
| `delete`      | `fn delete(&self, key: impl Key) -> Result<bool>`     | `async fn delete(&self, key: impl Key) -> Result<bool>`     | writer; inline with `flush_every` | `delete_then`, `kv/counters.rs:133`                                                                                              | commits; answer dropped |
| `clear`       | `fn clear(&self) -> Result<()>`                       | `async fn clear(&self) -> Result<()>`                       | writer; pool with `flush_every`   | missing: a `clear_then`, `kv/counters.rs:174`; in memory the clear holds the memory's lock across its commit, `kv/buffer.rs:161` | commits                 |

## Rate limits

```rust
let api = store.rate_limit("api").rate(100, Duration::from_secs(1)).burst(20).open()?;

let answer = api.allow(&user_id)?; // Allowance { ok, left, retry_at, .. }
if !answer.ok {
    return Ok(too_many_requests(answer.retry_at));
}
```

```rust
let api = store.rate_limit("api").rate(100, Duration::from_secs(1)).burst(20).open()?;

let answer = api.allow(&user_id).await?; // decided in memory, in its first poll
if !answer.ok {
    return Ok(too_many_requests(answer.retry_at));
}
```

A rate limit's times live in memory and reach kv.db every second, so every
call is a step in memory, answered inline. It is awaited all the same: a key
memory does not hold yet is read from the file first, and a node that copies
kv.db asks the file's home.

| Call         | Blocking                                                        | aio                                                                   | Runs                    | Built from                             | A drop          |
|--------------|-----------------------------------------------------------------|-----------------------------------------------------------------------|-------------------------|----------------------------------------|-----------------|
| `rate_limit` | `fn rate_limit(&self, name: &str) -> RateLimitBuilder`          | the same on `aio::Store`, giving `aio::RateLimitBuilder`              | plain                   | `kv/rate_limit.rs:27`                  | -               |
| `rate`       | `fn rate(self, count: u64, per: Duration) -> Self`              | the same                                                              | plain                   | `kv/rate_limit.rs:34`                  | -               |
| `burst`      | `fn burst(self, burst: u64) -> Self`                            | the same                                                              | plain                   | `kv/rate_limit.rs:41`                  | -               |
| `open`       | `fn open(self) -> Result<RateLimit>`                            | `fn open(self) -> Result<aio::RateLimit>`, not awaited                | blocking, once at start | `kv/rate_limit.rs:46`                  | -               |
| `under`      | `fn under(&self, owner: impl Key) -> RateLimit`                 | `fn under(&self, owner: impl Key) -> aio::RateLimit`                  | plain                   | `kv/rate_limit.rs:81`                  | -               |
| `allow`      | `fn allow(&self, key: impl Key) -> Result<Allowance>`           | `async fn allow(&self, key: impl Key) -> Result<Allowance>`           | inline                  | `Buffer::step`, `kv/buffer.rs:94`      | nothing to stop |
| `allow_n`    | `fn allow_n(&self, key: impl Key, n: u64) -> Result<Allowance>` | `async fn allow_n(&self, key: impl Key, n: u64) -> Result<Allowance>` | inline                  | `kv/rate_limit.rs:92`                  | nothing to stop |
| `peek`       | `fn peek(&self, key: impl Key) -> Result<Allowance>`            | `async fn peek(&self, key: impl Key) -> Result<Allowance>`            | inline                  | `Buffer::get`, `kv/rate_limit.rs:121`  | nothing to stop |
| `reset`      | `fn reset(&self, key: impl Key) -> Result<()>`                  | `async fn reset(&self, key: impl Key) -> Result<()>`                  | inline                  | `Buffer::step`, `kv/rate_limit.rs:131` | nothing to stop |

## Quotas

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

```rust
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

| Call       | Blocking                                                          | aio                                                                   | Runs                    | Built from                         | A drop                  |
|------------|-------------------------------------------------------------------|-----------------------------------------------------------------------|-------------------------|------------------------------------|-------------------------|
| `quota`    | `fn quota(&self, name: &str) -> QuotaBuilder`                     | the same on `aio::Store`, giving `aio::QuotaBuilder`                  | plain                   | `kv/quota.rs:36`                   | -                       |
| `window`   | `fn window(self, name: &str, limit: u64, span: Duration) -> Self` | the same                                                              | plain                   | `kv/quota.rs:45`                   | -                       |
| `open`     | `fn open(self) -> Result<Quota>`                                  | `fn open(self) -> Result<aio::Quota>`, not awaited                    | blocking, once at start | `kv/quota.rs:50`                   | -                       |
| `under`    | `fn under(&self, owner: impl Key) -> Quota`                       | `fn under(&self, owner: impl Key) -> aio::Quota`                      | plain                   | `kv/quota.rs:94`                   | -                       |
| `allow`    | `fn allow(&self, key: impl Key) -> Result<Allowance>`             | `async fn allow(&self, key: impl Key) -> Result<Allowance>`           | writer                  | `allow_n_then`, `kv/quota.rs:117`  | commits; answer dropped |
| `allow_n`  | `fn allow_n(&self, key: impl Key, n: u64) -> Result<Allowance>`   | `async fn allow_n(&self, key: impl Key, n: u64) -> Result<Allowance>` | writer                  | `allow_n_then`, `kv/quota.rs:117`  | commits; answer dropped |
| `peek`     | `fn peek(&self, key: impl Key) -> Result<Allowance>`              | `async fn peek(&self, key: impl Key) -> Result<Allowance>`            | inline                  | `kv/quota.rs:149`                  | nothing to stop         |
| `refund`   | `fn refund(&self, key: impl Key) -> Result<()>`                   | `async fn refund(&self, key: impl Key) -> Result<()>`                 | writer                  | `refund_n_then`, `kv/quota.rs:173` | commits                 |
| `refund_n` | `fn refund_n(&self, key: impl Key, n: u64) -> Result<()>`         | `async fn refund_n(&self, key: impl Key, n: u64) -> Result<()>`       | writer                  | `refund_n_then`, `kv/quota.rs:173` | commits                 |
| `reset`    | `fn reset(&self, key: impl Key) -> Result<()>`                    | `async fn reset(&self, key: impl Key) -> Result<()>`                  | writer                  | `reset_then`, `kv/quota.rs:212`    | commits                 |

`Allowance` and `Window` are the same types in both; `Allowance::window` is a
plain call on an answer.

## Once

```rust
let charges = store.once::<Receipt>("charges").keep(Duration::from_hours(24)).open()?;

let receipt = charges.run(&idempotency_key, || stripe.charge(&order, &order.id))?;
```

```rust
let charges = store.once::<Receipt>("charges").keep(Duration::from_hours(24)).open()?;

// stripe.charge is an async fn here: the closure gives its future, and run awaits it
let receipt = charges.run(&idempotency_key, || stripe.charge(&order, &order.id)).await?;
```

`run` is the one kv call that runs the program's own code, so its future is
built from four parts, each where the foundation puts it:

| Step                                         | Runs                                                       | Built from                                                               |
|----------------------------------------------|------------------------------------------------------------|--------------------------------------------------------------------------|
| read the kept answer                         | inline                                                     | `read_cell`, as `hand` reads it, `kv/once.rs:83`                         |
| claim the key, or wait for the run under way | waiter: a callback in the engine's runs wakes the task     | `Runs::claim_or_wait`, `kv/once.rs:286`, through `hand`, `kv/once.rs:82` |
| the program's function                       | the program's own future, polled inside `run`'s            | -                                                                        |
| keep its answer, then let the key go         | writer; the key let go in the completion, after the commit | missing: `Handed::keep` waits for `put_raw`, `kv/once.rs:113`            |

A waiter woken with no answer reads again, as `Claim::Ended` does today
(`kv/once.rs:169`); one woken with the answer its run could not keep returns
it (KV-11, an answer over 1 MiB).

Dropping a run's future:

- before it claimed the key, or while it waits: nothing is claimed; a waiter
  left behind is called when that run ends and wakes nobody;
- while the program's function runs: the key is let go and nothing is kept,
  so the next caller runs, as KV-11 says of an abandoned run;
- once the function answered: the keep was queued, so it commits and the key
  is let go after it, and the callers that waited read the kept answer.

A run of a key inside its own run is `Invalid` today because the run records
its thread (`kv/once.rs:229`). A task has no thread of its own, and the wire's
claim records none (`kv/once.rs:87`), so in `aio` that refusal needs the check
the questions and core describe; without it such a run waits for itself.

| Call     | Blocking                                                                                            | aio                                                                                                                              | Runs                                         | Built from                                                                       | A drop                  |
|----------|-----------------------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------------------------------------------------|----------------------------------------------|----------------------------------------------------------------------------------|-------------------------|
| `once`   | `fn once<V: Value>(&self, name: &str) -> OnceBuilder<V>`                                            | the same on `aio::Store`, giving `aio::OnceBuilder<V>`                                                                           | plain                                        | `kv/once.rs:33`                                                                  | -                       |
| `keep`   | `fn keep(self, keep: Duration) -> Self`                                                             | the same                                                                                                                         | plain                                        | `kv/once.rs:41`                                                                  | -                       |
| `open`   | `fn open(self) -> Result<Once<V>>`                                                                  | `fn open(self) -> Result<aio::Once<V>>`, not awaited                                                                             | blocking, once at start                      | `kv/once.rs:46`                                                                  | -                       |
| `under`  | `fn under(&self, owner: impl Key) -> Once<V>`                                                       | `fn under(&self, owner: impl Key) -> aio::Once<V>`                                                                               | plain                                        | `kv/once.rs:144`                                                                 | -                       |
| `run`    | `fn run<E: From<Error>>(&self, key: impl Key, work: impl FnOnce() -> Result<V, E>) -> Result<V, E>` | `async fn run<E: From<Error>, F: Future<Output = Result<V, E>>>(&self, key: impl Key, work: impl FnOnce() -> F) -> Result<V, E>` | inline, waiter, the program's future, writer | the table above                                                                  | as the list above says  |
| `get`    | `fn get(&self, key: impl Key) -> Result<Option<V>>`                                                 | `async fn get(&self, key: impl Key) -> Result<Option<V>>`                                                                        | inline                                       | `Bucket::get`, `kv/once.rs:211`; a ttl bucket, never renewed                     | nothing to stop         |
| `delete` | `fn delete(&self, key: impl Key) -> Result<bool>`                                                   | `async fn delete(&self, key: impl Key) -> Result<bool>`                                                                          | writer                                       | `remove_then`, `kv/bucket.rs:526`, as the wire's `forget` does, `wire/kv.rs:342` | commits; answer dropped |

## Writes together

Rust has no kv batch to call: separate writes already share commits. In
`aio` that holds within one task too, since a write queues at its first poll
and does not hold the task while it waits:

```rust
// blocking: one commit each unless other threads write meanwhile
sessions.set(digest(&token), &session)?;
let first = seen.add(event_id)?;
```

```rust
// aio: both are queued before either waits, so they may share one commit
let ((), first) = tokio::try_join!(sessions.set(digest(&token), &session), seen.add(event_id))?;
```

They share a commit, not an outcome: each write is its own savepoint and
fails alone. Writes that must commit together, or that a read decides, are a
transaction.

The wire's checked batch, `kv::Batch` (`kv/batch.rs`, crate-private, behind
`wire`), is what the SDKs' `store.tx` commits through. It is not a Rust call
today; it would become one only if the owner picks the SDKs' transaction for
`aio` (see the questions).

## The store's transaction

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

```rust
let stock = store.bucket::<i64>("stock").open()?;
let orders = store.bucket::<Order>("orders").open()?;

// the closure runs on the store's pool, so it owns what it uses
let (stock, orders) = (stock.clone(), orders.clone());
let placed = store
    .tx(move |tx| -> Result<bool, ShopError> {
        let left = tx.with(&stock).get(&sku)?.unwrap_or(0); // no .await inside: the writer is held
        if left < 1 {
            return Ok(false);
        }
        tx.with(&stock).set(&sku, &(left - 1))?;
        tx.with(&orders).set(&order_id, &order)?;
        Ok(true)
    })
    .await?;
```

Inside, the calls are the blocking ones of `TxBucket` and `TxCounters`
(`kv/tx.rs:74`, `kv/tx.rs:146`): `tx.with(&stock)` takes an `aio::Bucket` as
it takes a `Bucket`, and gives the same `TxBucket`. The pool's thread is
marked inside the transaction as the blocking caller's is
(`transaction.rs:140`), so an `aio` call made around it from the closure, a
`block_on` there, is still `Invalid`, provided it reads that mark on the
calling thread before it hands anything to another (see core). Counters kept
in memory join no transaction, as today.

| Call   | Blocking                                                                                      | aio                                                                                                                                                   | Runs                        | Built from                                                 | A drop                          |
|--------|-----------------------------------------------------------------------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------------------|-----------------------------|------------------------------------------------------------|---------------------------------|
| `tx`   | `fn tx<T, E: From<Error>>(&self, work: impl FnOnce(&Tx<'_>) -> Result<T, E>) -> Result<T, E>` | `async fn tx<T: Send + 'static, E: From<Error> + Send + 'static>(&self, work: impl FnOnce(&Tx<'_>) -> Result<T, E> + Send + 'static) -> Result<T, E>` | pool: the closure, blocking | `Store::tx`, `transaction.rs:57`, run as a job of the pool | runs to its end; answer dropped |
| `with` | `fn with<'h, H: TxHandle>(&'h self, handle: &'h H) -> H::InTx<'h>`                            | the same, and `aio::Bucket` and `aio::Counters` are `TxHandle`s                                                                                       | inside the closure          | `TxHandle`, `transaction.rs:366`, sealed                   | -                               |

## A node that copies kv.db

On a copy, every write of kv passes to the file's home over a link, and the
core does that through a blocking `replication::pass_on`
(`replication/forward.rs:68`). Until that has a completion, `aio` runs a
copy's writes on the pool, and so a rate limit's and a once's calls there:
the program sees the same calls, each a pool job instead of a completion.
