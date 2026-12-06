# Config, locks and channels

These three keep their state in the store's memory: a config's value, a
key's line of holders, a branch's log of messages. Only a config's change and
the first opening of the locks write kv.db. So their async calls are mostly
waits, a lock's line, a watch, a channel's loop, and none of them needs a
thread: each engine already answers through a callback. The writes are a
config's four.

What stays a plain call here, as the foundation says of instruments: a read
of memory (`config.get()`, `explain`, a lease's `fence`), a builder, `open`,
and a publish, which never waits (question 2).

## Config

Blocking:

```rust
let config = store.config("chat", Settings::default()).file(File::optional("chat.toml")).open()?;

let rps = *config.get().limits.rps;
config.update(|s| *s.limits.rps = 200)?;
let shown = config.get().version();
config.if_version(shown).update(|s| *s.limits.rps = 300)?;
config.reset("limits.rps")?;

let watching = config.watch(move |next, _previous| limiter.set_rate(*next.limits.rps)); // stops when dropped
```

aio:

```rust
use futures::StreamExt; // next() on a Stream
use tinystore::aio::Store;

let config = store.config("chat", Settings::default()).file(File::optional("chat.toml")).open()?;

let rps = *config.get().limits.rps; // memory: not awaited
config.update(|s| *s.limits.rps = 200).await?; // kept in kv.db, seen by every handle
let shown = config.get().version();
config.if_version(shown).update(|s| *s.limits.rps = 300).await?; // conflict once changed since
config.reset("limits.rps").await?;

let mut watching = config.watch(); // the settings now, then after each change
while let Some(settings) = watching.next().await {
    limiter.set_rate(*settings.limits.rps);
}
```

- `update`'s closure and the config's `validate` run on the polling thread,
  before the write is queued, so no program code runs on kv.db's writer. The
  write is one of kv.db's grouped commits, answered by its completion.
- The change reaches every handle of the config before the future answers,
  as the blocking call promises. The handing over runs when the future is
  polled after its commit, not in the commit's completion: it runs each
  handle's `validate` and the blocking watchers, and the commits behind a
  completion wait for it.
- A conflict, another change first, runs the closure again on the settings
  it made, eight tries at most, as today; each try is a commit awaited.
- Whose thread leads kv.db's commit when none runs is question 9.
- `watch()` starts the watch when called, not when first polled, and its
  first item is the settings then. One that falls behind gets the newest,
  never every version between. It is Python's `async for settings in
  config.watch()` and Go's `range config.Watch(ctx)`. Its item is the
  settings alone (question 10); what it does at the store's close is
  question 8.

| Call                                | Blocking                                                                                                    | aio                                                                        | Runs                                                                                                                            | A drop                                                                                                             |
|-------------------------------------|-------------------------------------------------------------------------------------------------------------|----------------------------------------------------------------------------|---------------------------------------------------------------------------------------------------------------------------------|--------------------------------------------------------------------------------------------------------------------|
| `store.config`                      | `fn config<T>(&self, name: &str, declaration: T) -> ConfigBuilder<T>`                                       | `fn config<T>(&self, name: &str, declaration: T) -> aio::ConfigBuilder<T>` | plain call                                                                                                                      | —                                                                                                                  |
| `file`, `env`, `validate`, `strict` | `fn file(self, file: impl Into<File>) -> Self`, and so on                                                   | the same                                                                   | plain call                                                                                                                      | —                                                                                                                  |
| `open`                              | `fn open(self) -> Result<Config<T>>`                                                                        | `fn open(self) -> Result<aio::Config<T>>`                                  | plain call, once at start: reads the layers and kv.db's kept changes, may keep the declaration                                  | —                                                                                                                  |
| `get`                               | `fn get(&self) -> Snapshot<T>`                                                                              | `fn get(&self) -> Snapshot<T>`                                             | memory, plain call (question 1)                                                                                                 | —                                                                                                                  |
| `update`                            | `fn update(&self, change: impl FnMut(&mut T)) -> Result<()>`                                                | `async fn update(&self, change: impl FnMut(&mut T) + Send) -> Result<()>`  | `change` and `validate` inline; the commit at kv.db's writer, answered by its completion; a conflict tries again, eight at most | the try submitted commits and reaches every handle; a try after a conflict is made only while the future is polled |
| `if_version`                        | `fn if_version(&self, version: i64) -> IfVersion<'_, T>`                                                    | `fn if_version(&self, version: i64) -> aio::IfVersion<'_, T>`              | plain call                                                                                                                      | —                                                                                                                  |
| `IfVersion::update`                 | `fn update(self, change: impl FnMut(&mut T)) -> Result<()>`                                                 | `async fn update(self, change: impl FnMut(&mut T) + Send) -> Result<()>`   | as `update`, one try: `conflict` once the config moved                                                                          | once polled, it commits or finds the conflict                                                                      |
| `reset`                             | `fn reset(&self, path: &str) -> Result<()>`                                                                 | `async fn reset(&self, path: &str) -> Result<()>`                          | the path checked inline; the commit at the writer                                                                               | once polled, it commits                                                                                            |
| `reset_all`                         | `fn reset_all(&self) -> Result<()>`                                                                         | `async fn reset_all(&self) -> Result<()>`                                  | the commit at the writer                                                                                                        | once polled, it commits                                                                                            |
| `watch`                             | `fn watch(&self, watcher: impl Fn(&Snapshot<T>, Option<&Snapshot<T>>) + Send + Sync + 'static) -> Watching` | `fn watch(&self) -> aio::Watching<T>`, a `Stream<Item = Snapshot<T>>`      | a waiter: the config's delivery keeps the newest snapshot and wakes the stream; no thread                                       | the watch stops                                                                                                    |
| `explain`, `name`                   | `fn explain(&self) -> Explained`, `fn name(&self) -> &str`                                                  | the same                                                                   | memory, plain call                                                                                                              | —                                                                                                                  |
| `Snapshot::version`, `Deref`        | `fn version(&self) -> i64`                                                                                  | the same type                                                              | memory                                                                                                                          | —                                                                                                                  |

## Locks and semaphores

Blocking:

```rust
let invoices = store.lock("invoices").max_hold(Duration::from_secs(120)).open()?;

let receipt = invoices.hold(&invoice.id, |lease| charge(&invoice, lease.fence()))?;
let tried = invoices.try_hold(&invoice.id, |lease| charge(&invoice, lease.fence()))?; // None when held
invoices
    .key(&invoice.id)
    .wait(Duration::from_secs(30))
    .hold(|lease| charge(&invoice, lease.fence()))?;

let uploads = store.semaphore("uploads").limit(3).open()?;
uploads.hold(&user.id, |_permit| upload(&file))?;
```

aio:

```rust
let invoices = store.lock("invoices").max_hold(Duration::from_secs(120)).open()?;

let receipt = invoices.hold(&invoice.id, async |lease| charge(&invoice, lease.fence()).await).await?;
let tried = invoices.try_hold(&invoice.id, async |lease| charge(&invoice, lease.fence()).await).await?;
invoices
    .key(&invoice.id)
    .wait(Duration::from_secs(30))
    .hold(async |lease| charge(&invoice, lease.fence()).await)
    .await?;

let uploads = store.semaphore("uploads").limit(3).open()?;
uploads.hold(&user.id, async |_permit| upload(&file).await).await?;
```

- The ask is made at the first poll, inline, by the call the blocking `hold`
  makes. A free key is granted there and then; a held one puts a waiter in
  the key's line, and the future sleeps until a release gives it the key,
  the locks' timer ends its `wait` (`in use`), or the store closes
  (`closed`). The answer's callback only stores the answer and wakes the
  future: no thread waits, the locks' timer included.
- `work` runs inside the hold's future, on whatever thread polls it. The key
  goes to the next in line when `work`'s future ends, fails or is dropped;
  the hold answers `lost` when the lease ended meanwhile, as today
  (question 6).
- A hold inside a transaction's closure is `invalid`, as today: the closure
  runs on the pool and holds the writer. A hold of a key inside its own hold
  is question 7.
- Waiting is the engine's own line, first come first served; a dropped
  future leaves it, so a timeout of the runtime's,
  `tokio::time::timeout(d, invoices.hold(…))`, works beside `wait`.

| Call                                           | Blocking                                                                                                                  | aio                                                                                                                                       | Runs                                                                                                                       | A drop                                                                                                                                 |
|------------------------------------------------|---------------------------------------------------------------------------------------------------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------------------------------------------------------|
| `store.lock`, `max_hold`                       | `fn lock(&self, name: &str) -> LockBuilder`, `fn max_hold(self, bound: Duration) -> Self`                                 | `fn lock(&self, name: &str) -> aio::LockBuilder`, the same `max_hold`                                                                     | plain call                                                                                                                 | —                                                                                                                                      |
| `LockBuilder::open`                            | `fn open(self) -> Result<Lock>`                                                                                           | `fn open(self) -> Result<aio::Lock>`                                                                                                      | plain call; the first in a store writes the locks' epoch to kv.db and starts their timer                                   | —                                                                                                                                      |
| `store.semaphore`, `limit`, `max_hold`, `open` | `fn semaphore(&self, name: &str) -> SemaphoreBuilder`, `fn open(self) -> Result<Semaphore>`                               | `-> aio::SemaphoreBuilder`, `fn open(self) -> Result<aio::Semaphore>`                                                                     | plain call                                                                                                                 | —                                                                                                                                      |
| `Lock::hold`                                   | `fn hold<T, E: From<Error>>(&self, key: impl Key, work: impl FnOnce(&Lease) -> Result<T, E>) -> Result<T, E>`             | `async fn hold<T, E: From<Error>, F: Future<Output = Result<T, E>>>(&self, key: impl Key, work: impl FnOnce(Lease) -> F) -> Result<T, E>` | the ask inline; a waiter in the key's line, no thread, its `wait` ended by the locks' timer; `work` polled inside the hold | waiting: it leaves the line, and a grant that raced the drop is let go at once; holding: `work` stops at its await and the key goes on |
| `Lock::try_hold`                               | `fn try_hold<T, E: From<Error>>(&self, key: impl Key, work: impl FnOnce(&Lease) -> Result<T, E>) -> Result<Option<T>, E>` | `async fn try_hold<…>(&self, key: impl Key, work: impl FnOnce(Lease) -> F) -> Result<Option<T>, E>`                                       | the ask inline, never waits; then `work`                                                                                   | holding: as `hold`                                                                                                                     |
| `Lock::key`                                    | `fn key(&self, key: impl Key) -> LockKey<'_>`                                                                             | `fn key(&self, key: impl Key) -> aio::LockKey<'_>`                                                                                        | plain call                                                                                                                 | —                                                                                                                                      |
| `LockKey::wait`                                | `fn wait(self, wait: Duration) -> Self`                                                                                   | the same                                                                                                                                  | plain call                                                                                                                 | —                                                                                                                                      |
| `LockKey::hold`, `LockKey::try_hold`           | `fn hold<T, E: From<Error>>(self, work: impl FnOnce(&Lease) -> Result<T, E>) -> Result<T, E>`                             | `async fn hold<…>(self, work: impl FnOnce(Lease) -> F) -> Result<T, E>`, `try_hold` beside it                                             | as `Lock::hold`, `Lock::try_hold`                                                                                          | as `Lock::hold`                                                                                                                        |
| `Semaphore::hold`, `try_hold`, `key`           | as the lock's, `work` given `&Permit`                                                                                     | as the lock's, `work` given `Permit`                                                                                                      | as the lock's                                                                                                              | as the lock's                                                                                                                          |
| `SemaphoreKey::wait`, `hold`, `try_hold`       | as `LockKey`'s, with `&Permit`                                                                                            | as `aio::LockKey`'s, with `Permit`                                                                                                        | as the lock's                                                                                                              | as the lock's                                                                                                                          |
| `Lease::fence`, `Lease::lost`, `Permit::lost`  | `fn fence(&self) -> Fence`, `fn lost(&self) -> bool`                                                                      | the same, on `aio::Lease` and `aio::Permit`                                                                                               | memory                                                                                                                     | —                                                                                                                                      |
| `Fence::get`                                   | `fn get(self) -> u128`                                                                                                    | the same type                                                                                                                             | memory                                                                                                                     | —                                                                                                                                      |

## Channels

Blocking:

```rust
let events = store.channel::<ChatEvent>("chat-events").open()?;

for m in events.under(chat_id).each()? {
    save(&m?.value)?;
}
let sub = events.under(chat_id).on_missed(|_| reload()).subscribe(|m| send(m.value))?;
events.under(chat_id).publish(&event)?;
store.tx(|tx| -> tinystore::Result<()> {
    tx.with(&orders).set(&id, &order)?;
    tx.with(&events).under(&id).publish(&created)?;
    Ok(())
})?;
```

aio:

```rust
let events = store.channel::<ChatEvent>("chat-events").open()?;

let mut each = events.under(chat_id).on_missed(|_| reload()).each()?; // listens from here
while let Some(m) = each.next().await {
    save(&m?.value).await?;
}
events.under(chat_id).publish(&event)?; // memory: never waits
store
    .tx(|tx| -> tinystore::Result<()> {
        // the closure on the read pool, blocking, as today
        tx.with(&orders).set(&id, &order)?;
        tx.with(&events).under(&id).publish(&created)?; // handed over after the commit
        Ok(())
    })
    .await?;
```

- `each()` joins the branch's log when called, so a message published after
  it returns reaches the stream, polled yet or not: a program that publishes
  and must hear its own message makes the stream first, as today.
- A publish wakes the stream through the log's wake; a poll takes up to 64
  messages and decodes them on the polling thread. The log keeps what the
  stream has not read, 1,024 messages or 4 MiB, and a stream that falls
  behind is told through `on_missed` before its next message.
- The stream ends, `None`, once its stopper stops it or the store closes. A
  message that does not read as the channel's type is an `Err` item, and the
  next follows.
- A transaction's messages are the transaction's: its closure runs blocking
  on the pool, `tx.with(&events)` takes an `aio::Channel` as it takes a
  blocking one, and its messages go out after the commit.

| Call                                               | Blocking                                                                                        | aio                                                                                          | Runs                                                                                                         | A drop                                       |
|----------------------------------------------------|-------------------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------------|--------------------------------------------------------------------------------------------------------------|----------------------------------------------|
| `store.channel`, `open`                            | `fn channel<T>(&self, name: &str) -> ChannelBuilder<T>`, `fn open(self) -> Result<Channel<T>>`  | `-> aio::ChannelBuilder<T>`, `fn open(self) -> Result<aio::Channel<T>>`                      | plain call, memory                                                                                           | —                                            |
| `under`                                            | `fn under(&self, owner: impl Key) -> Channel<T>`                                                | `fn under(&self, owner: impl Key) -> aio::Channel<T>`                                        | plain call                                                                                                   | —                                            |
| `publish`                                          | `fn publish(&self, value: &T) -> Result<()>`                                                    | `fn publish(&self, value: &T) -> Result<()>` (question 2)                                    | inline: encoded, put in the logs of whoever listens, their streams woken; never waits                        | —                                            |
| `recursive`, `on_missed`, `on_error`               | `fn recursive(&self) -> Subscribing<T>`, and on `Subscribing` `-> Self`                         | `-> aio::Subscribing<T>`, the same on it                                                     | plain call                                                                                                   | —                                            |
| `each`, `Subscribing::each`                        | `fn each(&self) -> Result<Each<T>>`, an `Iterator<Item = Result<Message<T>>>`                   | `fn each(&self) -> Result<aio::Each<T>>`, a `Stream<Item = Result<Message<T>>>` (question 3) | joins the log at the call; a waiter, woken by a publish; up to 64 messages a poll, decoded inline; no thread | it leaves the log; what it had not read goes |
| `Each::stopper`, `Stopper::stop`                   | `fn stopper(&self) -> Stopper`, `fn stop(&self)`                                                | the same                                                                                     | plain call; `stop` wakes the stream, which ends                                                              | —                                            |
| `subscribe`, `Subscribing::subscribe`              | `fn subscribe(&self, handler: impl FnMut(Message<T>) + Send + 'static) -> Result<Subscription>` | none, or the same plain call (question 4)                                                    | the handler on the store's delivery threads                                                                  | a `Subscription` dropped goes on listening   |
| `Subscription::stop`                               | `fn stop(&self)`, waits for the handler's running call                                          | none, or the same (question 4)                                                               | a wait on a condition variable, on the caller's thread                                                       | —                                            |
| `tx.with(&channel)`, `TxChannel::under`, `publish` | `fn publish(&self, value: &T) -> Result<()>`                                                    | the same, inside an awaited transaction's closure                                            | the closure on the read pool, blocking; handed over after the commit                                         | as the transaction's: once polled, it ends   |
| `Message`, `Missed`                                | values: `value`, `branch`; `count`                                                              | the same types                                                                               | —                                                                                                            | —                                            |

## The types

| Blocking                                                       | aio                                                                                |
|----------------------------------------------------------------|------------------------------------------------------------------------------------|
| `ConfigBuilder<T>`, `Config<T>`, `IfVersion`                   | `aio::ConfigBuilder<T>`, `aio::Config<T>`, `aio::IfVersion`                        |
| `Watching`, a guard                                            | `aio::Watching<T>`, a `Stream` that stops when dropped                             |
| `LockBuilder`, `Lock`, `LockKey`                               | `aio::LockBuilder`, `aio::Lock`, `aio::LockKey`                                    |
| `SemaphoreBuilder`, `Semaphore`, `SemaphoreKey`                | `aio::SemaphoreBuilder`, `aio::Semaphore`, `aio::SemaphoreKey`                     |
| `Lease<'a>`, `Permit<'a>`, borrowed                            | `aio::Lease`, `aio::Permit`, owned (question 5)                                    |
| `ChannelBuilder<T>`, `Channel<T>`, `Subscribing<T>`, `Each<T>` | `aio::ChannelBuilder<T>`, `aio::Channel<T>`, `aio::Subscribing<T>`, `aio::Each<T>` |

The values are the blocking modules' own, not copied: `Snapshot`,
`Explained`, `Line`, `File`, `Env`, `Live`, `Secret`, `Required`, `Fence`,
`Message`, `Missed`, `Stopper` and `TxChannel`. A config's callback watch,
and a channel's handler if question 4 keeps it out, are the blocking
handle's, opened from `store.blocking()`.
