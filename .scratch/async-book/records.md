## Records

Records' handles under `tinystore::aio::records` keep the blocking names:
`Events`, `EventCall`, `AllEvents`, `List`, `All`, `Tail` and `Lines`. Its
values stay the blocking module's, re-exported unchanged: `Event`,
`NewEvent`, `Page`, `Aggregate`, `Row`, `Top`, `Stats`, `Number`,
`StreamInfo`, `PollBatch`, `TailBatch`, `Damage`, `Part`, `Level`,
`TraceId`, `SpanId`, `Fields`, `Maintenance`, `PAGE_EVENTS`.

What changes:

- An append is awaited and waits for its file's commit, as it does today.
- Every read goes to the store's read pool. Records has no point read: a
  page, a count, a poll, `streams` and `damaged` each read rows and decode
  blocks.
- `all` and `tail` are `Stream`s.
- Opening a stream, the logger, and `Lines::write` stay plain calls.

Each `async fn` below returns a future that is `Send + 'static`: when the
call is made it clones its handle and serializes its fields, and it reads or
writes nothing until it is first polled (see questions).

### Events

```rust
// blocking
use tinystore::Store;

let store = Store::open("data", Default::default())?;
let audit = store.events("audit").keep(Duration::from_hours(365 * 24)).open()?;
audit.append("role.changed", &RoleChanged { user: 42, role: "admin" })?;
audit.event("role.changed").at(changed_at).context(&actor).append(&change)?;
clicks.append_all(batch)?; // all or none
```

```rust
// aio
use tinystore::aio::Store;

let store = Store::open("data", Default::default())?;
let audit = store.events("audit").keep(Duration::from_hours(365 * 24)).open()?;
audit.append("role.changed", &RoleChanged { user: 42, role: "admin" }).await?;
audit.event("role.changed").at(changed_at).context(&actor).append(&change).await?;
clicks.append_all(batch).await?;
```

| Blocking                                                                              | aio                                                                                    | Runs                                                              | Dropped                                                          |
|---------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------|-------------------------------------------------------------------|------------------------------------------------------------------|
| `Store::events(&self, stream: &str) -> EventsBuilder<'_>`                             | `aio::Store::events(&self, stream: &str) -> EventsBuilder<'_>`                         | plain call                                                        | nothing to drop                                                  |
| `EventsBuilder::keep(self, keep: Duration) -> Self`                                   | the same                                                                               | plain call                                                        | nothing to drop                                                  |
| `EventsBuilder::open(self) -> Result<Events>`                                         | `EventsBuilder::open(self) -> Result<Events>`, stays plain                             | inline, blocking: may migrate records.db and write a stream's row | nothing to drop                                                  |
| `Events::append(&self, name: &str, fields: &impl Serialize) -> Result<()>`            | `async fn append(&self, name: &str, fields: &impl Serialize) -> Result<()>`            | checked and encoded inline, then the writer's completion          | unpolled: nothing; polled: the event commits, its answer is lost |
| `Events::event(&self, name: &str) -> EventCall<'_>`                                   | the same, `aio::records::EventCall<'_>`                                                | plain call                                                        | nothing to drop                                                  |
| `EventCall::at`, `level`, `message`, `context`, `trace`                               | the same                                                                               | plain call                                                        | nothing to drop                                                  |
| `EventCall::append(self, fields: &impl Serialize) -> Result<()>`                      | `async fn append(self, fields: &impl Serialize) -> Result<()>`                         | as `Events::append`                                               | as `Events::append`                                              |
| `Events::append_all(&self, events: impl IntoIterator<Item = NewEvent>) -> Result<()>` | `async fn append_all(&self, events: impl IntoIterator<Item = NewEvent>) -> Result<()>` | as `Events::append`: one commit, all or none                      | polled: all of them commit or none, its answer is lost           |
| `Events::list(&self) -> List`                                                         | `fn list(&self) -> aio::records::List`                                                 | plain call                                                        | nothing to drop                                                  |
| `Events::lines(&self) -> Result<Lines>`                                               | `fn lines(&self) -> Result<aio::records::Lines>`                                       | plain call: opens a buffer                                        | see Lines                                                        |

An append is checked, cut into rows and compressed on the polling thread,
as it is on the caller's thread today, at most 4 MiB an append. It is then
queued at records.db's writer. What follows the commit runs in the
completion, on the thread that commits: the events go to the tails open, the
stream's newest time moves on (what tells the next event whether it is
late), and the memory the append held is given back. So an append whose
future was dropped after its first poll still reaches every tail.

### List

```rust
// blocking
let page = store.all_events()?.list().since(Duration::from_hours(1)).min_level(Level::WARN).page()?;
for event in store.all_events()?.list().since(Duration::from_hours(24)).search("connection reset").all() {
    show(event?);
}
let errors = api.list().since(Duration::from_hours(1)).min_level(Level::ERROR).count()?;
let routes = api.list().since(Duration::from_hours(1)).top("route")?;
let hourly = api.list().since(DAY).aggregate(&Aggregate::new().every(Duration::from_hours(1)).by(["level"]))?;
let keys = api.list().since(Duration::from_hours(1)).field_names()?;
```

```rust
// aio
use futures::StreamExt; // or tokio_stream::StreamExt: `next` on a Stream

let page = store.all_events()?.list().since(Duration::from_hours(1)).min_level(Level::WARN).page().await?;
let mut found = store.all_events()?.list().since(Duration::from_hours(24)).search("connection reset").all();
while let Some(event) = found.next().await {
    show(event?);
}
let errors = api.list().since(Duration::from_hours(1)).min_level(Level::ERROR).count().await?;
let routes = api.list().since(Duration::from_hours(1)).top("route").await?;
let hourly = api.list().since(DAY).aggregate(&Aggregate::new().every(Duration::from_hours(1)).by(["level"])).await?;
let keys = api.list().since(Duration::from_hours(1)).field_names().await?;

// a request whose client left stops its count: the timeout drops the future
let errors = tokio::time::timeout(Duration::from_secs(2), api.list().since(DAY).count()).await;
```

| Blocking                                                               | aio                                                                       | Runs                                             | Dropped                                                    |
|------------------------------------------------------------------------|---------------------------------------------------------------------------|--------------------------------------------------|------------------------------------------------------------|
| every condition, `since` to `after`                                    | the same, on `aio::records::List`                                         | plain call                                       | nothing to drop                                            |
| `List::page(&self) -> Result<Page>`                                    | `async fn page(&self) -> Result<Page>`                                    | pool                                             | the read stops: its statement interrupted, its reader back |
| `List::all(self) -> All`, an `Iterator<Item = Result<Event>>`          | `fn all(self) -> aio::records::All`, a `Stream<Item = Result<Event>>`     | pool: one job a page's worth, one job at a time  | the job under way stops, as a dropped page                 |
| `List::count(&self) -> Result<u64>`                                    | `async fn count(&self) -> Result<u64>`                                    | pool: the walk of every page on one pool thread  | the walk stops at its next read (see core: reading ahead)  |
| `List::top(&self, key: &str) -> Result<Vec<Top>>`                      | `async fn top(&self, key: &str) -> Result<Vec<Top>>`                      | pool, as `count`                                 | as `count`                                                 |
| `List::aggregate(&self, aggregate: &Aggregate) -> Result<Vec<Row>>`    | `async fn aggregate(&self, aggregate: &Aggregate) -> Result<Vec<Row>>`    | pool, as `count`                                 | as `count`                                                 |
| `List::field_names(&self) -> Result<Vec<String>>`                      | `async fn field_names(&self) -> Result<Vec<String>>`                      | pool                                             | the read stops                                             |
| `List::field_names_prefix(&self, prefix: &str) -> Result<Vec<String>>` | `async fn field_names_prefix(&self, prefix: &str) -> Result<Vec<String>>` | pool                                             | the read stops                                             |
| `List::tail(&self) -> Result<Tail>`                                    | `fn tail(&self) -> Result<aio::records::Tail>`                            | plain call: checks the query, registers the tail | see Tail                                                   |

`count`, `top` and `aggregate` walk every page of their read, as they do
today, on one pool thread; while pages come back with few events they read
several at once on threads of their own (`ahead.rs`), as the blocking calls
do. `all` takes one page's worth when its consumer has used the last one,
never sooner, as the iterator does.

### Tail

```rust
// blocking
let mut tail = store.all_events()?.list().streams(["api"]).min_level(Level::WARN).tail()?;
while let Some(batch) = tail.next_within(Duration::from_secs(30))? {
    if batch.missed > 0 {
        send_skipped(batch.missed);
    }
    batch.events.iter().for_each(send);
}
```

```rust
// aio
let mut tail = store.all_events()?.list().streams(["api"]).min_level(Level::WARN).tail()?;
while let Ok(Some(batch)) = tokio::time::timeout(Duration::from_secs(30), tail.next()).await {
    let batch = batch?;
    if batch.missed > 0 {
        socket.send(skipped(batch.missed)).await?;
    }
    for event in &batch.events {
        socket.send(json(event)).await?;
    }
}
```

| Blocking                                                                    | aio                                                        | Runs                     | Dropped                            |
|-----------------------------------------------------------------------------|------------------------------------------------------------|--------------------------|------------------------------------|
| `Tail`, an `Iterator<Item = Result<TailBatch>>`                             | `aio::records::Tail`, a `Stream<Item = Result<TailBatch>>` | waiter; the batch inline | the tail closes and its waker goes |
| `Tail::next_within(&mut self, wait: Duration) -> Result<Option<TailBatch>>` | none: `timeout(wait, tail.next())`                         | as above                 | the wait ends; the tail stays open |

Both end when the store closes. A tail waits on no thread: each append
that brings events wakes it, from the thread that committed them, and the
batch is taken from the store's hold under its lock, memory only, at most
the last megabyte of events, each matched against the tail's conditions.
The pipe takes the same batch with `next_within(Duration::ZERO)` on its
workers; taking it inline here is a question below.

### AllEvents

```rust
// blocking
let events = store.all_events()?;
let streams = events.streams()?;
let mut cursor: Option<String> = shipping.get("cursor")?;
loop {
    let batch = events.poll(cursor.as_deref())?;
    if batch.events.is_empty() {
        break;
    }
    warehouse.insert(&batch.events)?;
    shipping.set("cursor", &batch.cursor)?;
    cursor = Some(batch.cursor);
}
for damage in events.damaged()? {
    events.drop(&damage)?;
}
```

```rust
// aio
let events = store.all_events()?;
let streams = events.streams().await?;
let mut cursor: Option<String> = shipping.get("cursor").await?;
loop {
    let batch = events.poll(cursor.as_deref()).await?;
    if batch.events.is_empty() {
        break;
    }
    warehouse.insert(&batch.events).await?;
    shipping.set("cursor", &batch.cursor).await?;
    cursor = Some(batch.cursor);
}
for damage in events.damaged().await? {
    events.drop(&damage).await?;
}
```

| Blocking                                                                                | aio                                                                                   | Runs                                                                            | Dropped                                                  |
|-----------------------------------------------------------------------------------------|---------------------------------------------------------------------------------------|---------------------------------------------------------------------------------|----------------------------------------------------------|
| `Store::all_events(&self) -> Result<AllEvents>`                                         | `aio::Store::all_events(&self) -> Result<aio::records::AllEvents>`, stays plain       | inline, blocking: the first opens and may migrate records.db                    | nothing to drop                                          |
| `AllEvents::list(&self) -> List`                                                        | `fn list(&self) -> aio::records::List`                                                | plain call                                                                      | nothing to drop                                          |
| `AllEvents::streams(&self) -> Result<Vec<StreamInfo>>`                                  | `async fn streams(&self) -> Result<Vec<StreamInfo>>`                                  | pool: a read a stream                                                           | the read under way stops                                 |
| `AllEvents::poll(&self, cursor: Option<&str>) -> Result<PollBatch>`                     | `async fn poll(&self, cursor: Option<&str>) -> Result<PollBatch>`                     | pool                                                                            | the read stops; the cursor the program kept is unchanged |
| `AllEvents::poll_limit(&self, cursor: Option<&str>, limit: usize) -> Result<PollBatch>` | `async fn poll_limit(&self, cursor: Option<&str>, limit: usize) -> Result<PollBatch>` | pool                                                                            | as `poll`                                                |
| `AllEvents::damaged(&self) -> Result<Vec<Damage>>`                                      | `async fn damaged(&self) -> Result<Vec<Damage>>`                                      | pool                                                                            | the read stops                                           |
| `AllEvents::drop(&self, damage: &Damage) -> Result<()>`                                 | `async fn drop(&self, damage: &Damage) -> Result<()>`                                 | pool: under maintenance's lock it reads the part again, then writes its removal | polled: runs to its end, as a write; its answer is lost  |

`poll` stays a call that returns at once with an empty batch when nothing
past the cursor is packed, as in every SDK; a `Stream` that waits for the
next packing is a question below.

### Lines

```rust
// blocking
let mut out = store.events("worker").open()?.lines()?;
std::io::copy(child.stdout.as_mut().unwrap(), &mut out)?; // dropped, it hands over what it holds
```

```rust
// aio, with tokio's child process
use tokio::io::AsyncReadExt;

let mut out = store.events("worker").open()?.lines()?;
let mut stdout = child.stdout.take().unwrap();
let mut piece = vec![0; 64 << 10];
loop {
    let read = stdout.read(&mut piece).await?;
    if read == 0 {
        break;
    }
    out.write(&piece[..read])?; // never waits
}
out.flush().await?; // the lines ended so far are written
```

| Blocking                                                                    | aio                                               | Runs                                                | Dropped                             |
|-----------------------------------------------------------------------------|---------------------------------------------------|-----------------------------------------------------|-------------------------------------|
| `<Lines as io::Write>::write(&mut self, bytes: &[u8]) -> io::Result<usize>` | `fn write(&mut self, bytes: &[u8]) -> Result<()>` | plain call: into the buffer, never waits            | nothing to drop                     |
| `<Lines as io::Write>::flush(&mut self) -> io::Result<()>`                  | `async fn flush(&mut self) -> Result<()>`         | pool: writes what the buffer holds and waits for it | polled: runs to its end, as a write |
| `Lines::dropped(&self) -> u64`                                              | the same                                          | plain call                                          | nothing to drop                     |
| `Drop for Lines`: hands over what it holds, a last line too                 | the same                                          | plain: the store's flush writes it within a second  | the lines are kept, as today        |

`aio::records::Lines` does not implement `std::io::Write`: its `flush`
would block the executor's thread. Whether it implements an async writer's
trait is a question below.

### The logger and maintenance

```rust
// blocking and aio alike: a line goes to a buffer and is never awaited
tracing_subscriber::registry().with(store.logger("api").layer()?).init();
tracing::info!(user = 42, "signed in");
```

```rust
// a store opened without background work, in a test
tinystore::records::maintain(&store)?;              // blocking
tinystore::aio::records::maintain(&store).await?;   // aio
```

| Blocking                                                                  | aio                                                                          | Runs                                    | Dropped                             |
|---------------------------------------------------------------------------|------------------------------------------------------------------------------|-----------------------------------------|-------------------------------------|
| `Store::logger(&self, stream: &str) -> LoggerBuilder<'_>` and its options | `aio::Store::logger`, the same `LoggerBuilder`                               | plain call                              | nothing to drop                     |
| `LoggerBuilder::layer(self) -> Result<Layer>`                             | the same `Layer`                                                             | inline, blocking: opens the stream      | nothing to drop                     |
| `Layer::flush(&self)`                                                     | the same, blocking                                                           | the caller's thread, at a program's end | not a future                        |
| `records::maintain(store: &Store) -> Result<Maintenance>`                 | `async fn aio::records::maintain(store: &aio::Store) -> Result<Maintenance>` | pool                                    | polled: runs to its end, as a write |

### How the core answers each

| Call                                                                             | The completion it has                                          | What is missing                                                                                  |
|----------------------------------------------------------------------------------|----------------------------------------------------------------|--------------------------------------------------------------------------------------------------|
| `append`, `event().append`, `append_all`                                         | `File::submit` (sqlite/file.rs:200)                            | records' own `append_then`: `write_checked` (records/events.rs:222) waits in `File::write` (237) |
| an append under a memory budget                                                  | none                                                           | `Memory::reserve` (memory.rs:74) parks the thread on a condvar for up to ten seconds             |
| `page`, `field_names`, `poll`, `streams`, `damaged`, `drop`, `flush`, `maintain` | the blocking call, run under a `CancellationToken` on the pool | the store's read pool, which only the wire has today (wire/workers.rs:26)                        |
| `count`, `top`, `aggregate`, `all` past their first page                         | the same                                                       | the threads that read ahead do not carry the caller's token (records/ahead.rs:143)               |
| `tail`                                                                           | the hold's wakers (records/tail.rs:46, 80-83)                  | `Tail::wake_with` exists only with the `wire` feature (records/tail.rs:140)                      |
