## jobs

What a program awaits on its queues, schedules, workers and runs. Everything
follows the foundation; what is the jobs engine's own:

- **The handles** are `aio::Queue<V>`, `aio::Schedule`, their builders
  `aio::QueueBuilder<V>`, `aio::ScheduleBuilder` and `aio::Workers<'_, V>`,
  and what they hand out: `aio::JobCall<'_, V>`, `aio::Worker`, `aio::Run`,
  `aio::Claimed<V>`, `aio::Watch<V>` and `aio::All<V>`. The answers stay the
  blocking module's plain data: `jobs::Job<V>`, `Page<V>`, `Filter`, `State`,
  `LastRun`, `Outcome`, `When`, `Concurrency`, `Maintenance`, `PAGE_JOBS`.
  The names are written `aio::X` as the foundation writes them; question 1
  asks where they live, since `All` and `Page` are four engines' each.
- **Opening stays a plain call**: `store.queue::<V>(name)…open()?`,
  `db.queue::<V>(name)…open()?` and `store.schedule(name)…open()?`. A first
  open migrates jobs.db, gives back the leases a dead process held and
  registers the queue; a schedule's open writes its repeat.
- **A handler is async and runs inside the worker's future**, on the
  program's executor, as many at once as the worker's concurrency. It takes
  its `Run` by value (question 4). The claim loop, which leases due jobs and
  settles finished ones in one grouped write, stays on a thread of the
  store's, as a client's worker over the wire has it today
  (`start_remote`, work.rs:720): a hundred jobs still commit once.
- **A worker starts at its first poll** and is a future the program spawns:
  `tokio::spawn(queue.work(handler))`. It needs no runtime of its own.
- **Decoding stays strict.** A job whose value no longer reads as `V` is
  failed for good with that error by a worker or a claim, as today
  (work.rs:495, queue.rs:380), and a read of it fails `Corrupt`; no job is
  skipped silently. Its error is to name the job's id: `get` and `watch` do,
  a page of `list` or `all` does not name it yet (read.rs:350, queue.rs:293).
  The async reads say what the blocking core says.

### Queue: writes and reads

Blocking, as `docs/guides/jobs/ids.md` and `watching.md` show it today:

```rust
use std::time::Duration;
use tinystore::jobs::Filter;

let later = store.queue::<Draft>("later").open()?;

later.delay(Duration::from_secs(5)).add(&draft)?;
let added: bool = later.id(&id).at(nine_am).add(&draft)?;
later.set(&id, &draft)?;
let edited: bool = later.id(&id).at(ten_am).update(&draft)?;
let job = later.get(&id)?;
let page = later.list(&Filter::prefix("chat:42:"))?;
for job in later.all(Filter::prefix("chat:42:")) {
    show(job?);
}
for job in later.watch(&id) {
    send(job?.state);
}
let cancelled: bool = later.cancel(&id)?;
```

Async:

```rust
use std::time::Duration;
use tinystore::jobs::Filter;
use tokio_stream::StreamExt; // or futures::StreamExt: next() on any Stream

let later = store.queue::<Draft>("later").open()?; // a plain call, as today

later.delay(Duration::from_secs(5)).add(&draft).await?;
let added: bool = later.id(&id).at(nine_am).add(&draft).await?;
later.set(&id, &draft).await?;
let edited: bool = later.id(&id).at(ten_am).update(&draft).await?;
let job = later.get(&id).await?;
let page = later.list(&Filter::prefix("chat:42:")).await?;
let mut jobs = later.all(Filter::prefix("chat:42:"));
while let Some(job) = jobs.next().await {
    show(job?);
}
let mut watch = later.watch(&id);
while let Some(job) = watch.next().await {
    send(job?.state);
}
let cancelled: bool = later.cancel(&id).await?;
```

- The writes queue at jobs.db's writer through the completion forms the
  wire already uses, `Queue::write_then` (queue.rs:456) and
  `Queue::cancel_then` (queue.rs:249); the future wakes when the commit is
  durable, and the queue's workers and watchers are woken on the committing
  thread, as now.
- `get` and `list` run on the store's read pool: `get` counts the jobs ahead
  of a waiting one, up to 10,000 rows (read.rs:375), which is why the wire
  already sends `jobs.get` to a session worker rather than inline
  (wire/jobs.rs:64). Question 5.
- `all` and `watch` are streams, both `Unpin`, so `next()` needs no pin. `all`
  reads a page on the pool when the last one is used up, holding nothing
  between pages, as its iterator does. `watch` registers with the queue's
  watchers (`Subscription`, watch.rs:73), whose callback wakes the stream;
  each wake reads the job again on the pool, one read at a time, and a change
  heard meanwhile reads once more, as the wire's watch does
  (wire/jobs.rs:1009). It yields the job, each change, and ends with the
  job's end. Question 8 has the one difference.

### Workers and their handlers

Blocking:

```rust
fn send(email: Email, run: &Run) -> Result<(), AppError> {
    let body: String = run.step("render", || render(&email))?;
    smtp().send(&email.to, &body)
}

let worker = emails.work(send)?;            // handlers on threads the store starts
let four = emails.concurrency(4).work(send)?;
let ran: usize = emails.run_due(send)?;     // tests and scripts
worker.stop();                              // waits for the handlers under way
```

Async:

```rust
async fn send(email: Email, run: Run) -> Result<(), AppError> {
    let body: String = run.step("render", || render(&email)).await?;
    smtp().send(&email.to, &body).await
}

let worker = tokio::spawn(emails.work(send).until(tokio::signal::ctrl_c()));
let four = tokio::spawn(emails.concurrency(4).work(send));
let ran: usize = emails.run_due(send).await?;
worker.await??; // ctrl-c: no job more, the handlers under way finished and settled
four.abort();   // dropped: what it held goes back, what ran is retried
```

- `work` returns an `aio::Worker` at once, a `Future<Output = Result<()>>`
  that does nothing until polled. Its first poll starts the claim loop with a
  hand of the worker's own (the `Hand` trait, work.rs:113): the loop reads
  each claimed job's value on its own thread, as the wire's does
  (wire/jobs.rs:683), and hands it over; the worker begins the job
  (`Lease::begin`), polls its handler beside the others, and answers the loop
  (`Answers`, work.rs:661) with how the handler's result settles it: `Ok` is
  done, the run's `retry`, `snooze` and `fail` say otherwise, an error or a
  panic retries after the backoff, its text kept as the job's error.
- The handler is `Fn(V, Run) -> Fut`, with
  `Fut: Future<Output = Result<R, E>>`, `R: Into<Outcome>` and `E: Display`:
  the blocking one with an async answer. The worker is `Send` when the
  handler and its futures are.
- **Stopping one worker**: `until(signal)` takes any future; when it is ready
  the worker takes no job more, waits for the handlers under way, each within
  the queue's timeout and a grace, and returns once the loop wrote what they
  answered. Question 2 has the other shapes.
- **Dropping a worker** is the abort: the jobs handed and not started go back
  uncounted, and the jobs whose handler's future was dropped mid-run are
  retried after their backoff, the attempt counted, as a client's worker that
  ends with jobs in hand (wire/jobs.rs:536). Drop waits for nothing; the loop
  writes it and ends on its thread.
- **The store's close** stops every worker, as it does now; the worker's
  future then returns `Ok(())`.
- `run_due` is the same worker with the loop ending once nothing is due and
  nothing is held, `RemoteWork::until_idle` (work.rs:709); its answer is how
  many jobs ran.
- A cancel of a running job marks its lease (claim.rs:140): `run.stopped()`
  turns true and what the handler returns settles nothing, as now, and the
  lease's hook (`Lease::when_cancelled`, claim.rs:152) wakes the worker.
  Question 3 asks whether the worker should drop that handler's future.

### A run's steps

`aio::Run` has the blocking run's calls, every one plain, memory only, except
`step`, whose work is async:

```rust
// blocking
let found: Vec<Doc> = run.step("search", || search(&question.text))?;
// async
let found: Vec<Doc> = run.step("search", || search(&question.text)).await?;
```

- The kept answer is a point read by the job and the step's name
  (steps.rs:53), inline; a kept one comes back without running the work.
- The work's future runs inside the handler's. Its answer is kept at the
  writer, while the attempt's lease holds the job, and a lease another claim
  took is `Conflict`, as now; the keep lacks a completion form today
  (steps.rs:69).
- Dropped before the work answers, nothing is kept and the step runs again
  in the next attempt; dropped once the keep was queued, the keep commits.

### A loop of the program's own: claim and settle

Blocking:

```rust
while let Some(claimed) = imports.claim()? {
    let outcome = match import(&claimed.value) {
        Ok(()) => claimed.run().done(),
        Err(error) => claimed.run().fail(error),
    };
    claimed.settle(outcome)?;
}
```

Async:

```rust
while let Some(claimed) = imports.claim().await? {
    let outcome = match import(&claimed.value).await {
        Ok(()) => claimed.run().done(),
        Err(error) => claimed.run().fail(error),
    };
    claimed.settle(outcome).await?;
}
```

- `claim` never waits for a job, as today: `None` when nothing is due. Its
  lease is a write at the writer; a spilled value is read after the commit,
  inline, never inside the completion, whose thread leads the next commit.
  A value that no longer reads fails its job and the claim takes the next, as
  queue.rs:380 does now.
- `settle` is a write; the memory it changes after the commit (the lease let
  go, the watchers and the alarm woken) changes in the completion, so that a
  dropped future still releases the job.

### Schedules

Blocking, as `docs/guides/jobs/schedules.md` shows it:

```rust
let cleanup = store.schedule("cleanup").cron("10 3 * * *", "Europe/Berlin").work(|run| purge(run.at()))?;
let next = cleanup.get()?; // when it runs next, how the last run went
cleanup.stop();
cleanup.cancel()?; // until the program opens it again
```

Async:

```rust
let cleanup = store.schedule("cleanup").cron("10 3 * * *", "Europe/Berlin").open()?; // writes its repeat
let worker = tokio::spawn(cleanup.work(|run| purge(run.at())).until(tokio::signal::ctrl_c()));
let next = cleanup.get().await?;
cleanup.cancel().await?;

// or, for a program that never reads it, the builder's shortcut:
let worker = store.schedule("cleanup").cron("10 3 * * *", "Europe/Berlin").work(|run| purge(run.at()))?;
tokio::spawn(worker);
```

- A schedule's handler is `Fn(Run) -> Fut`. Its worker is a queue's worker
  of `()`, so it starts, stops and drops as one.
- `aio::Schedule` has no `stop`: it holds no worker, the program does.
  Question 7.

### In a database's transaction and batch

Blocking, as `docs/guides/jobs/your-database.md` shows it:

```rust
db.tx(|tx| -> tinystore::Result<()> {
    let note = tx.exec(sql!("insert into notes (body) values (?)", body))?;
    tx.with(&indexing).add(&Index { note_id: note.last_insert_rowid })?;
    Ok(())
})?;
db.batch([sql!("update notes set body = ? where id = ?", body, note_id).into(), indexing.adding(&Index { note_id })])?;
```

Async:

```rust
let queue = indexing.clone(); // the closure runs on the pool's thread: it owns what it takes
db.tx(move |tx| -> tinystore::Result<()> {
    let note = tx.exec(sql!("insert into notes (body) values (?)", body))?;
    tx.with(&queue).add(&Index { note_id: note.last_insert_rowid })?; // jobs::TxQueue, blocking, as today
    Ok(())
})
.await?;
db.batch([sql!("update notes set body = ? where id = ?", body, note_id).into(), indexing.adding(&Index { note_id })])
    .await?;
```

- Inside a transaction's closure every queue call is the blocking
  `jobs::TxQueue`'s, since the closure holds the writer on a pool thread and
  must not wait on the program's `.await`: `tx.with(&queue)` takes an
  `aio::Queue` and gives that `TxQueue`.
- `adding` checks the call and encodes its value, without I/O, so it stays
  plain; the batch is sql's and awaited there.

### Maintenance

```rust
let removed = tinystore::jobs::maintain(&store)?;              // blocking
let removed = tinystore::aio::jobs::maintain(&store).await?;   // async: the whole pass on the pool
```

A store opened with `background: false` leaves maintenance to the program,
a test mostly; the pass is batches of deletes, 10,000 rows a commit, and runs
to its end once polled. Question 9 asks whether it needs an async form.

### Every call

In the drop column, "commits" means that a polled future's write commits and
its answer is dropped; a future never polled does nothing.

| Blocking                                                   | Async                                                               | Runs                                                                               | A drop                                                  |
|------------------------------------------------------------|---------------------------------------------------------------------|------------------------------------------------------------------------------------|---------------------------------------------------------|
| `store.queue::<V>(name)`, `db.queue::<V>(name)`            | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `QueueBuilder` options: attempts … max_waiting             | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `QueueBuilder::open() -> Result<Queue<V>>`                 | the same, blocking (the foundation)                                 | the caller's thread: a first open migrates and registers                           | -                                                       |
| `queue.add(&V) -> Result<bool>`                            | `async fn add(&self, &V) -> Result<bool>`                           | writer, `write_then`, queue.rs:456                                                 | commits                                                 |
| `queue.set(id, &V) -> Result<()>`                          | `async fn set(&self, id, &V) -> Result<()>`                         | writer, `write_then`                                                               | commits                                                 |
| `queue.update(id, &V) -> Result<bool>`                     | `async fn update(&self, id, &V) -> Result<bool>`                    | writer, `write_then`                                                               | commits                                                 |
| `queue.cancel(id) -> Result<bool>`                         | `async fn cancel(&self, id) -> Result<bool>`                        | writer, `cancel_then`, queue.rs:249                                                | commits; a running handler is told to stop              |
| `queue.get(id) -> Result<Option<Job<V>>>`                  | `async fn get(&self, id) -> Result<Option<Job<V>>>`                 | pool (question 5)                                                                  | the read stops, its reader back                         |
| `queue.list(&Filter) -> Result<Page<V>>`                   | `async fn list(&self, &Filter) -> Result<Page<V>>`                  | pool                                                                               | the read stops                                          |
| `queue.all(Filter) -> All<V>`, an `Iterator`               | `fn all(&self, Filter) -> aio::All<V>`, a `Stream`                  | pool, a page when the last is used up                                              | stops; a page under way stops                           |
| `queue.watch(id) -> Watch<V>`, an `Iterator`               | `fn watch(&self, id) -> aio::Watch<V>`, a `Stream`                  | waiter: the queue's watchers, watch.rs:73; each read on the pool                   | stops watching; a read under way stops                  |
| `queue.work(F) -> Result<Worker>`                          | `fn work(&self, F) -> aio::Worker`, a `Future<Output = Result<()>>` | the claim loop on a store thread, work.rs:720; handlers inside the future          | no job more; held go back, in hand retried, counted     |
| `queue.run_due(F) -> Result<usize>`                        | `async fn run_due(&self, F) -> Result<usize>`                       | as `work`, until nothing is due, work.rs:709                                       | as a worker's                                           |
| `queue.claim() -> Result<Option<Claimed<V>>>`              | `async fn claim(&self) -> Result<Option<aio::Claimed<V>>>`          | writer, lacking a completion form, queue.rs:368; a spilled value inline            | commits; the job back when its lease ends (question 6)  |
| `queue.concurrency(n) -> Workers<'_, V>`                   | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `queue.id`, `at`, `delay`, `group` -> `JobCall<'_, V>`     | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `queue.adding(&V) -> sql::Write`                           | the same, plain                                                     | checks and encodes                                                                 | -                                                       |
| `workers.work(F) -> Result<Worker>`                        | `fn work(self, F) -> aio::Worker`                                   | as `queue.work`                                                                    | as a worker's                                           |
| `workers.run_due(F) -> Result<usize>`                      | `async fn run_due(self, F) -> Result<usize>`                        | as `queue.run_due`                                                                 | as a worker's                                           |
| `call.id`, `at`, `delay`, `group`, `every`, `cron`         | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `call.add(&V) -> Result<bool>`                             | `async fn add(self, &V) -> Result<bool>`                            | writer, `JobCall::write_then`, call.rs:121                                         | commits                                                 |
| `call.set(&V) -> Result<()>`                               | `async fn set(self, &V) -> Result<()>`                              | writer, `JobCall::write_then`                                                      | commits                                                 |
| `call.update(&V) -> Result<bool>`                          | `async fn update(self, &V) -> Result<bool>`                         | writer, `JobCall::write_then`                                                      | commits                                                 |
| `call.adding(&V) -> sql::Write`                            | the same, plain                                                     | checks and encodes                                                                 | -                                                       |
| `worker.stop()`                                            | `fn until(self, signal: impl Future) -> aio::Worker` (question 2)   | waiter: the signal, then the loop's `Ended`, work.rs:717                           | -                                                       |
| `run.step(name, FnOnce() -> Result<T, E>) -> Result<T, E>` | `async fn step(&self, name, FnOnce() -> Fut) -> Result<T, E>`       | kept read inline, steps.rs:53; the keep at the writer, lacking a form, steps.rs:69 | before the answer nothing kept; after, the keep commits |
| `run.id`, `at`, `attempt`, `group`, `stopped`              | the same, plain                                                     | memory                                                                             | -                                                       |
| `run.set_progress(&impl Serialize) -> Result<()>`          | the same, plain                                                     | memory; watchers' callbacks return at once                                         | -                                                       |
| `run.done`, `retry`, `snooze`, `fail` -> `Outcome`         | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `claimed.value`, `claimed.run() -> &Run`                   | the same, `&aio::Run`                                               | no I/O                                                                             | -                                                       |
| `claimed.settle(impl Into<Outcome>) -> Result<()>`         | `async fn settle(self, impl Into<Outcome>) -> Result<()>`           | writer, lacking a completion form, queue.rs:649                                    | commits; the job let go in memory                       |
| `store.schedule(name)`, `every`, `cron`, `attempts` …      | the same, plain                                                     | no I/O                                                                             | -                                                       |
| `ScheduleBuilder::open() -> Result<Schedule>`              | the same, blocking (the foundation)                                 | the caller's thread: writes its repeat, schedule.rs:171                            | -                                                       |
| `ScheduleBuilder::work(F) -> Result<Schedule>`             | `fn work(self, F) -> Result<aio::Worker>` (question 7)              | opens, blocking; then as `queue.work`                                              | as a worker's                                           |
| -                                                          | `schedule.work(F) -> aio::Worker` (question 7)                      | as `queue.work`                                                                    | as a worker's                                           |
| `schedule.get() -> Result<Option<Job<()>>>`                | `async fn get(&self) -> Result<Option<Job<()>>>`                    | pool                                                                               | the read stops                                          |
| `schedule.run_due(F) -> Result<usize>`                     | `async fn run_due(&self, F) -> Result<usize>`                       | as `queue.run_due`                                                                 | as a worker's                                           |
| `schedule.cancel() -> Result<bool>`                        | `async fn cancel(&self) -> Result<bool>`                            | writer, `cancel_then`                                                              | commits                                                 |
| `schedule.stop()`                                          | none: the worker stops by `until` or a drop                         | -                                                                                  | -                                                       |
| `tx.with(&queue)`: add, set, update, cancel, get, id …     | the same blocking `jobs::TxQueue` calls, inside the closure         | pool: the transaction's closure                                                    | the transaction runs to its end                         |
| `jobs::maintain(&Store) -> Result<Maintenance>`            | `async fn maintain(&aio::Store) -> Result<Maintenance>`             | pool, the whole pass                                                               | runs to its end                                         |
