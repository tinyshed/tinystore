# Jobs API for Rust

Every public type, trait and function of the Jobs engine in `tinystore::jobs` and `tinystore::aio::jobs`, generated from its source. The [Jobs guide](../../jobs/README.md) explains how to use them, and the [Bun and Node](../bun/jobs.md), [Python](../python/jobs.md) and [Go](../go/jobs.md) pages list the same API.

## Store

```rust
impl Store
```

### Store.alert

```rust
pub fn alert(&self, name: &str) -> AlertBuilder
```

An alert: a condition of the program's own, checked on a repeat. Once
it has held for as long as the alert asks, one `Notice` goes to the
queue, and one more once it no longer holds.

```rust
let notices = store.queue::<Notice>("notices").open()?;
store
    .alert("queue-long")
    .every(Duration::from_secs(60))
    .held_for(Duration::from_secs(5 * 60))
    .notify(&notices)
    .work(|_run| Ok::<_, tinystore::Error>(waiting()? > 1000))?;
notices.work(|notice: Notice, _run| {
    tell(&format!("{} {}", notice.alert, if notice.firing { "fires" } else { "cleared" }))
})?;
```

### Store.queue

```rust
pub fn queue<V>(&self, name: &str) -> QueueBuilder<V>
where
    V: Serialize + DeserializeOwned + Send + 'static,
```

A queue of jobs whose values are `V`, as JSON, in the store's jobs.db;
the engine opens with the first queue.

### Store.schedule

```rust
pub fn schedule(&self, name: &str) -> ScheduleBuilder
```

A schedule: one repeating job under `name`, the code's own. Each time
the program opens it, the code's repeat replaces the one kept.

## aio::Store

```rust
impl aio::Store
```

### aio::Store.queue

```rust
pub fn queue<V>(&self, name: &str) -> QueueBuilder<V>
where
    V: Serialize + DeserializeOwned + Send + 'static,
```

A queue of jobs whose values are `V`, as JSON, in the store's jobs.db,
as the blocking `Store::queue` opens one: the
same builder, its calls awaited.

### aio::Store.schedule

```rust
pub fn schedule(&self, name: &str) -> ScheduleBuilder
```

A schedule: one repeating job under `name`, the code's own, as
the blocking `Store::schedule` opens one.

### aio::Store.alert

```rust
pub fn alert(&self, name: &str) -> AlertBuilder
```

An alert: a condition checked on a repeat, and a notice once it has
held long enough and once it no longer does, as the blocking
`Store::alert` opens one.

## When

```rust
pub enum When {
    After(Duration),
    At(SystemTime),
}
```

A moment a call names, a job's next run or a pause's end: a span from now,
or a time.

## Alert

```rust
pub struct Alert { /* private fields */ }
```

A condition the program checks, and the worker checking it when it was
opened with one.

### Alert.get

```rust
pub fn get(&self) -> Result<Option<AlertStatus>>
```

Where the alert stands; none once a cancel took it.

### Alert.run_due

```rust
pub fn run_due<F, E>(&self, check: F) -> Result<usize>
where
    F: Fn(&Run) -> Result<bool, E> + Sync,
    E: Display,
```

Checks the condition if a check is due, as `Queue::run_due` runs what
is due.

### Alert.run_now

```rust
pub fn run_now(&self) -> Result<()>
```

Checks once as soon as a worker is free, its later times as they were,
as `Schedule::run_now` does.

### Alert.stop

```rust
pub fn stop(&self)
```

Stops the alert's worker, as `Worker::stop` does; where the alert
stands is kept.

### Alert.cancel

```rust
pub fn cancel(&self) -> Result<bool>
```

Forgets the alert and where it stood, until the program opens it
again: one that fires says nothing more.

## AlertBuilder

```rust
pub struct AlertBuilder { /* private fields */ }
```

An alert being opened: its name, when it is checked, how long its
condition holds before it fires and the queue it tells.

### AlertBuilder.every

```rust
pub fn every(self, span: Duration) -> Self
```

Checks every `span`, as `ScheduleBuilder::every` runs.

### AlertBuilder.cron

```rust
pub fn cron(self, expr: &str, zone: &str) -> Self
```

Checks by a five-field cron expression on the wall clock of `zone`, as
`ScheduleBuilder::cron` runs.

### AlertBuilder.held_for

```rust
pub fn held_for(self, lasting: Duration) -> Self
```

How long the condition holds, each check of it finding it so, before
the alert fires: the first check that finds it fires without one. Time
the program was down counts, when the check after it finds the
condition still.

### AlertBuilder.notify

```rust
pub fn notify(self, queue: &Queue<Notice>) -> Self
```

The queue its jobs go to, `store.queue::<Notice>(…)`: one queue may
take the notices of many alerts. A queue kept in a database is
`invalid`, since its jobs commit in another file than the alert.

### AlertBuilder.attempts

```rust
pub fn attempts(self, attempts: u32) -> Self
```

Tries a check gets before it is left for the next, the first counted:
10. A check that fails says nothing of the condition, and the alert
stays as it was.

### AlertBuilder.backoff

```rust
pub fn backoff(self, initial: Duration, max: Duration) -> Self
```

### AlertBuilder.timeout

```rust
pub fn timeout(self, timeout: Duration) -> Self
```

### AlertBuilder.work

```rust
pub fn work<F, E>(self, check: F) -> Result<Alert>
where
    F: Fn(&Run) -> Result<bool, E> + Send + Sync + 'static,
    E: Display,
```

Opens the alert and runs `check` at each of its times on a worker of
the store's: whether the condition holds now.

### AlertBuilder.open

```rust
pub fn open(self) -> Result<Alert>
```

Opens the alert without checking it: for a program that reads where it
is, or a test that checks it with `run_due`. Its repeat, its
`held_for` and its queue replace the ones kept, and what its checks
found stays: one that fires goes on firing, and says so to nobody
again.

## AlertState

```rust
pub enum AlertState {
    Clear,
    Pending,
    Firing,
}
```

Where an alert stands.

### AlertState.as_str

```rust
pub fn as_str(self) -> &'static str
```

Its word in every language: `clear`, `pending` or `firing`.

## AlertStatus

```rust
pub struct AlertStatus {
    pub state: AlertState,
    pub since: Option<SystemTime>,
    pub checked_at: Option<SystemTime>,
    pub next: SystemTime,
    pub error: Option<String>,
}
```

An alert as its last check left it.

## Notice

```rust
pub struct Notice {
    pub alert: String,
    pub firing: bool,
    pub since: SystemTime,
    pub at: SystemTime,
}
```

What an alert's job says, in every language the same JSON:

```json
{"alert":"lms-slow","firing":true,"since":"2026-12-22T14:05:00.012Z","at":"2026-12-22T14:10:00.009Z"}
```

## JobCall

```rust
pub struct JobCall<'a, V> { /* private fields */ }
```

A call on one job with what it asks beside its value, run by its last
step: `later.id(&key).at(nine_am).add(&draft)`.

### JobCall.adding

```rust
pub fn adding(self, value: &V) -> Write
```

The job's add for a batch of the database the queue was opened from,
with what the call asks beside its value; see
`Queue::adding`.

### JobCall.id

```rust
pub fn id(self, id: impl AsRef<str>) -> Self
```

The job's id, 1 to 1024 bytes of text: what finds it again, and what
adds it once however many times its caller asks.

### JobCall.at

```rust
pub fn at(self, time: SystemTime) -> Self
```

Runs the job at `time`; a time in the past runs it now.

### JobCall.delay

```rust
pub fn delay(self, span: Duration) -> Self
```

Runs the job `span` from now.

### JobCall.group

```rust
pub fn group(self, group: impl AsRef<str>) -> Self
```

The group whose running jobs the queue's concurrency bounds.

### JobCall.every

```rust
pub fn every(self, span: Duration) -> Self
```

Repeats the job every `span`, each id at a phase of its own within it,
the same across restarts; its first run within the next interval unless
`at` or `delay` says. A repeat needs an id, which alone stops it.

### JobCall.cron

```rust
pub fn cron(self, expr: &str, zone: &str) -> Self
```

Repeats the job by a five-field cron expression on the wall clock of
`zone`, an IANA name, `"UTC"` among them.

### JobCall.dedupe

```rust
pub fn dedupe(self, dedupe: impl Into<Dedupe>) -> Self
```

How long this job holds its id once done, in the place of its queue's:
a span from when it was done, or `Dedupe::calendar(Calendar::Day,
"Europe/Moscow")`, until the local day it was done in ends.

### JobCall.keep

```rust
pub fn keep(self, span: Duration) -> Self
```

How long this job is kept once it failed for good, in the place of its
queue's; `Duration::ZERO` keeps it not at all, its watchers still told
it failed and why.

### JobCall.ttl

```rust
pub fn ttl(self, span: Duration) -> Self
```

The job leaves its queue `span` after its last write unless written
again: an `upsert`, a `set` or an `update` that names it renews it,
as a key's `ttl` does. A job does not start at or after its term; a
run under way finishes, and a repeat ends there.

### JobCall.quiet

```rust
pub fn quiet(self, quiet: Quiet) -> Self
```

The hours in which this job does not run, in the place of its queue's,
for its first run and every later one; `Quiet::none()` holds it by
none. A time it is given inside them, `at` among them, becomes their
end: the hours are a promise to the person, not a hint.

### JobCall.expires_at

```rust
pub fn expires_at(self, time: SystemTime) -> Self
```

The job leaves its queue at `time`, as `ttl` says; one already past
is gone at once.

### JobCall.add

```rust
pub fn add(self, value: &V) -> Result<bool>
```

Adds the job unless its id is taken: by a job scheduled, waiting or
running, or done while the queue's dedupe keeps it. A job failed for
good holds no id, and the new job takes its place. Says whether it
added one; a job without an id is always added.

### JobCall.set

```rust
pub fn set(self, value: &V) -> Result<()>
```

Makes the id's job this value at this time, whatever it was: a job
waiting is made new, a failed one starts again, and a running one runs
once more after this run, with this value.

### JobCall.upsert

```rust
pub fn upsert(self, value: &V) -> Result<bool>
```

Adds the job when its id is free, as `add` does, or brings the one
there to this call: its value, group, repeat and options of its own
where they differ, its time, attempts and steps as they were. A
changed value drops the steps kept for the old one; a changed repeat
moves a job not yet due to the repeat's next time. Says whether it
added or changed anything: a job that already was so is not written,
so it is cheap to call on every request. A done job its dedupe holds
is left alone, `false`, as `add` leaves it.

### JobCall.gather

```rust
pub fn gather(self, items: &V, gather: Gather) -> Result<Gathered>
```

Gathers `items`, a JSON list, into the id's job: a job scheduled or
waiting takes them after its own, in the order they came, and is due
`settle` after this gather, never later than `max` after the gather
that started it. With no job there, it adds one of these items; a
running one runs on with what it read, and the items gathered
meanwhile are its next run's alone once it ends well, at their settle
time, follow its own in its retry, and are a job of their own under
the id once it fails for good. `count` is what the next run takes. A done job
its dedupe holds keeps the id, and the gather adds nothing, `count` 0,
as `add` would; a failed one gives the id up, as to `add`. A job that
repeats, or a value that is not a list there or here, is `invalid`; a
list past a job's bound a `limit`. A gather needs an id, and its time
is its settle's: `at`, `delay` and a repeat are refused beside it.

### JobCall.update

```rust
pub fn update(self, value: &V) -> Result<bool>
```

Changes the id's job when it is not running: its value, the steps kept
for the old one dropped with it, and its time, group or repeat when the
call names them. Says whether it did: a job that runs, is done or failed,
or never was answers `false`.

## Dedupe

```rust
pub struct Dedupe(_)
```

How long a done job keeps its id taken, so that an add of it adds
nothing: a `Duration` from when it was done, or
`Dedupe::calendar(Calendar::Day, "Europe/Moscow")`, until the local day it
was done in ends. A day is 23 or 25 hours on the days the clock moves.

### Dedupe.calendar

```rust
pub fn calendar(unit: Calendar, zone: &str) -> Dedupe
```

Until the end of the local `unit` the job was done in, in `zone`, an
IANA name, `"UTC"` among them.

## Found

```rust
pub enum Found {
    Done(Value),
    NotDone,
    Unknown,
}
```

What a check found of the run that ended without an answer, or what a
person says of a job in the state unknown, to `Queue::settle`.

`Queue::settle`: super::Queue::settle

### Found.done

```rust
pub fn done(result: impl Serialize) -> Result<Found>
```

The work was done, and `result` is the job's, as `run.done_with` keeps
one; a result JSON cannot write is `invalid`.

## Failed

```rust
pub struct Failed<V> {
    pub id: Option<String>,
    pub queue: String,
    pub value: V,
    pub error: String,
    pub attempts: u32,
}
```

What a `failed_to` queue's job says of the job that failed for good, in
every language the same JSON:

```json
{"id":"import-1","queue":"imports","value":{"id":1},"error":"no such file","attempts":5}
```

## Gather

```rust
pub struct Gather { /* private fields */ }
```

How a gather waits: `settle` after the last item, and never past `max`
after the first; `Gather::settle(5 * MINUTE).max(HOUR)`.

### Gather.settle

```rust
pub fn settle(span: Duration) -> Gather
```

The job runs `span` after the last gather under its id.

### Gather.max

```rust
pub fn max(self, span: Duration) -> Gather
```

The job runs at the latest `span` after the gather that started it,
however many follow.

## Gathered

```rust
pub struct Gathered {
    pub added: bool,
    pub count: u64,
    pub at: SystemTime,
}
```

What a gather did: whether it started the job, how many items the job
holds now, and when it is due.

## Maintenance

```rust
pub struct Maintenance {
    pub failed: usize,
    pub done: usize,
    pub runs: usize,
    pub ids: usize,
    pub expired: usize,
}
```

What one maintenance pass removed.

## maintain

```rust
pub fn maintain(store: &Store) -> Result<Maintenance>
```

Removes what the queues this process opened keep no longer, 10,000 rows a
transaction. The store runs it every minute; a store opened without
background work leaves it to the caller.

## Concurrency

```rust
pub struct Concurrency { /* private fields */ }
```

How many jobs run at once: in all, across every worker of the store, and
in each group. `Concurrency::total(8).group(2)` bounds both;
`Concurrency::default().group(2)` each group alone.

### Concurrency.total

```rust
pub fn total(jobs: u32) -> Concurrency
```

### Concurrency.group

```rust
pub fn group(self, jobs: u32) -> Concurrency
```

At most `jobs` of each group run at once, a group being what an add
named; one customer's backlog cannot hold back the others.

## All

```rust
pub struct All<V> { /* private fields */ }
```

Every job a filter names, a page at a time; a job whose value no longer
reads is its error, and the walk goes on past it.

## Claimed

```rust
pub struct Claimed<V> {
    pub value: V,
}
```

A job a program claimed for a loop of its own: its value, its run, and the
lease it settles.

### Claimed.run

```rust
pub fn run(&self) -> &Run
```

### Claimed.settle

```rust
pub fn settle(self, outcome: impl Into<Outcome>) -> Result<()>
```

Settles the job by `outcome`, as a handler's answer does: `()` for done,
or one of the run's answers. A job whose lease ended and that another
claim, a set or an update took since, or that a cancel took, is a
`conflict`, and the settlement changes nothing.

## Queue

```rust
pub struct Queue<V> { /* private fields */ }
```

Jobs of one type in the order of their time. A handle is cheap to clone
and to keep.

### Queue.adding

```rust
pub fn adding(&self, value: &V) -> Write
```

A job's add for a batch of the database the queue was opened from:
in `Database::batch` it commits with the batch's rows or not at
all, and shares the commit with every other write of the file, where
`Database::tx` holds the writer and pays a sync of its own. It adds
as `add` does, unless its id is taken; a
queue kept in another file fails the batch, `Invalid`.

```rust
let db = store.database("app").open()?;
let indexing = db.queue::<Index>("indexing").open()?;
db.batch([
    tinystore::sql!("update notes set version = version + 1 where id = ?", note).into(),
    indexing.adding(&Index { note }),
])?;
```

### Queue.add

```rust
pub fn add(&self, value: &V) -> Result<bool>
```

Adds a job that runs as soon as a worker is free, and returns once it
is on disk. Adds from many callers share a commit.

### Queue.set

```rust
pub fn set(&self, id: impl AsRef<str>, value: &V) -> Result<()>
```

Makes the job under `id` this value, due now, whatever it was; see
`JobCall::set`.

### Queue.update

```rust
pub fn update(&self, id: impl AsRef<str>, value: &V) -> Result<bool>
```

Gives the job under `id` this value when it is not running, the steps
kept for the old one dropped with it, and says whether it did; see
`JobCall::update`.

### Queue.upsert

```rust
pub fn upsert(&self, id: impl AsRef<str>, value: &V) -> Result<bool>
```

Adds the job under `id` with this value, or brings the one there to
it, its time, attempts and steps as they were, and says whether it
added or changed anything; see `JobCall::upsert`.

### Queue.gather

```rust
pub fn gather(&self, id: impl AsRef<str>, items: &V, gather: Gather) -> Result<Gathered>
```

Gathers `items`, a list, into the job under `id`, which runs `settle`
after the last gather and never later than `max` after the first; see
`JobCall::gather`.

### Queue.cancel

```rust
pub fn cancel(&self, job: impl JobRef) -> Result<bool>
```

Takes a job, whatever its state, and says whether it was there: the
job under an id, `"welcome-42"`, or a job a page gave, `&job`, by its
id or, for one without, by the row it was listed from. A job retried,
run again for its repeat or cancelled since it was listed is in no
row, and a cancel of it takes nothing, never another job.
A running one's handler is told to stop: `run.stopped()` turns true,
and what it returns settles nothing. A repeating job stops.

### Queue.counts

```rust
pub fn counts(&self) -> Result<Counts>
```

How many jobs the queue holds in each state, from one snapshot; it
reads no value.

### Queue.get

```rust
pub fn get(&self, id: impl AsRef<str>) -> Result<Option<Job<V>>>
```

Where the job under `id` is: scheduled, waiting and how many jobs are
ahead of it, running and its progress, failed and why, or done while it
is kept; none for an id with no job.

### Queue.list

```rust
pub fn list(&self, filter: &Filter) -> Result<Page<Job<V>>>
```

A page of the queue's jobs, from one snapshot; see `Filter`. A page
of one state may read several, one for each window of rows it reads
past the other states'.

### Queue.all

```rust
pub fn all(&self, filter: Filter) -> All<V>
```

Every job `filter` names, a page at a time, holding nothing between
pages; a job written during the walk may or may not be met.

### Queue.id

```rust
pub fn id(&self, id: impl AsRef<str>) -> JobCall<'_, V>
```

A call on the job with this id; see `JobCall`.

### Queue.at

```rust
pub fn at(&self, time: SystemTime) -> JobCall<'_, V>
```

### Queue.delay

```rust
pub fn delay(&self, span: Duration) -> JobCall<'_, V>
```

### Queue.group

```rust
pub fn group(&self, group: impl AsRef<str>) -> JobCall<'_, V>
```

### Queue.keep

```rust
pub fn keep(&self, span: Duration) -> JobCall<'_, V>
```

### Queue.work

```rust
pub fn work<F, R, E>(&self, handler: F) -> Result<Worker>
where
    F: Fn(V, &Run) -> Result<R, E> + Send + Sync + 'static,
    R: Into<Outcome>,
    E: Display,
```

Runs `handler` on each job as it falls due, on threads the store starts
for it, as many at once as the queue's concurrency lets, one when it
sets none. It returns at once; see `Worker`.

The handler gets the job's value and its run. `Ok(())` is done; an
answer of the run's says otherwise; an error retries the job after its
backoff, its text kept as the job's error, and so does a panic.

### Queue.check

```rust
pub fn check<C, E>(&self, check: C) -> Workers<'_, V>
where
    C: Fn(V, &Run) -> Result<Found, E> + Send + Sync + 'static,
    E: Display,
```

A worker that asks `check` before it runs a job whose last run ended
without an answer, by an error, a panic or a process that died: whether
its work was done all the same. `store.queue…check(find).work(create)`.

```rust
courses
    .check(|name: String, _run: &Run| -> tinystore::Result<Found> {
        match find(&name)? {
            Some(id) => Found::done(id), // done: the job's result is the id
            None => Ok(Found::NotDone),  // the handler runs
        }
    })
    .work(|name: String, _run| create(&name))?;
```

`Found::Unknown`, or an error, leaves the job in the state unknown: it
runs no more, holds its id, and is asked about again after a backoff
that grows up to the queue's most, until the check knows or
`settle` says. An answer the handler returned,
`run.fail`, `run.retry` and `run.snooze`, is a clear no and asks
nothing. A job past its last attempt is asked about too, and fails only
when the check finds it not done. Give every worker of the queue the
same check: one without runs the job again.

### Queue.check_unknown

```rust
pub fn check_unknown(&self) -> Workers<'_, V>
```

A worker that leaves a job whose last run ended without an answer in
the state unknown, and never runs it a second time: for a remote that
cannot be asked, a messenger. `settle` ends it.

### Queue.settle

```rust
pub fn settle(&self, id: impl AsRef<str>, found: Found) -> Result<bool>
```

Settles the job under `id` whose state is unknown, as a person who
looked says: `Found::done(42)?`, done with this result, or
`Found::NotDone`, after which it runs again, or fails for good when no
attempt is left. Says whether it did: false for a job that is not
unknown, one settled or asked about meanwhile among them.

### Queue.answer

```rust
pub fn answer(&self, id: impl AsRef<str>, name: &str, answer: &impl Serialize) -> Result<bool>
```

Gives the job under `id` the answer `name`, JSON, which its run waits
for with `Run::wait_for`: a job that waits for it runs at once, and
one that has not come to its wait yet finds it there. The first answer
counts: says whether this one did, and not one before it or the end of
the wait. A job that is gone, done or failed, is `not_found`.

### Queue.run_due

```rust
pub fn run_due<F, R, E>(&self, handler: F) -> Result<usize>
where
    F: Fn(V, &Run) -> Result<R, E> + Sync,
    R: Into<Outcome>,
    E: Display,
```

Runs what is due when it starts and what falls due meanwhile, then
returns how many jobs ran; it never waits for a later job. Tests,
scripts and commands use it.

### Queue.concurrency

```rust
pub fn concurrency(&self, handlers: u32) -> Workers<'_, V>
```

A worker that runs at most `handlers` at once, under the queue's
concurrency.

### Queue.claim

```rust
pub fn claim(&self) -> Result<Option<Claimed<V>>>
```

Takes the next due job for a loop of the program's own, which settles
it with `Claimed::settle`; none when nothing is due. A job not settled
within the queue's timeout goes back to the queue.

### Queue.runs

```rust
pub fn runs(&self, filter: &RunFilter) -> Result<Page<PastRun>>
```

The runs the queue's jobs made, the last started first, a page at a
time: when each started and ended, how, and why it failed, one whose
process died among them. A queue opened without
`keep_runs` keeps none.

### Queue.watch

```rust
pub fn watch(&self, id: impl AsRef<str>) -> Watch<V>
```

The job under `id` as it is, then again each time its state, place,
attempt, time, progress or error changes; it ends with the job: done,
failed or cancelled, the last it yields. An id with no job yields
nothing.

## QueueBuilder

```rust
pub struct QueueBuilder<V> { /* private fields */ }
```

A queue being opened: its name, its type, and how it treats its jobs.

### QueueBuilder.attempts

```rust
pub fn attempts(self, attempts: u32) -> Self
```

Runs a job gets before it fails for good, the first counted: 10.

### QueueBuilder.backoff

```rust
pub fn backoff(self, initial: Duration, max: Duration) -> Self
```

The wait before a retry: `initial`, doubling each time up to `max`, a
tenth longer or shorter by the job: 1 s to 1 h.

### QueueBuilder.timeout

```rust
pub fn timeout(self, timeout: Duration) -> Self
```

How long one run may take before it is told to stop: a minute.

### QueueBuilder.concurrency

```rust
pub fn concurrency(self, concurrency: impl Into<Concurrency>) -> Self
```

Jobs running at once across every worker of the store, `8`, or in all
and in each group, `Concurrency::total(8).group(2)`. Without it each
worker runs one at a time.

### QueueBuilder.rate

```rust
pub fn rate(self, count: u32, per: Duration) -> Self
```

Jobs started in any span of `per`: 30 a second, as an API's limit asks.
It counts starts, retries among them, and lives in memory.

### QueueBuilder.group_rate

```rust
pub fn group_rate(self, count: u32, per: Duration) -> Self
```

Jobs of each group started in any span of `per`, beside the queue's
`rate`: each account's own limit at a provider, 2 a second a bot. A
job of a group past it waits for its group's turn, and the other
groups' jobs start meanwhile. It lives in memory, as `rate` does.

### QueueBuilder.dedupe

```rust
pub fn dedupe(self, dedupe: impl Into<Dedupe>) -> Self
```

How long a done job keeps its id taken, so that adding it again adds
nothing: a span from when it was done, or `Dedupe::calendar(Calendar::Day,
"Europe/Moscow")`, until the local day it was done in ends. A job's own
wins over it.

### QueueBuilder.keep

```rust
pub fn keep(self, span: Duration) -> Self
```

How long a failed job stays, with its error, to be found and started
again: a week; `Duration::ZERO` keeps it not at all. A job's own wins
over it.

### QueueBuilder.failed_to

```rust
pub fn failed_to(self, queue: &Queue<Failed<V>>) -> Self
```

The queue a job that failed for good is added to, in the very commit
that fails it and whichever way it failed: an error past its attempts,
`run.fail`, a run whose process died, a check that found it not done.
Its jobs are `Failed`: the id, the queue, the value, the error and
the attempts.

```rust
let failed = store.queue::<Failed<Import>>("imports-failed").open()?;
let imports = store.queue::<Import>("imports").attempts(5).failed_to(&failed).open()?;
failed.work(|job: Failed<Import>, _run| tell(&job.value.file, &job.error))?;
```

The queue lies in the same file, the store's or the database's, and is
not this one: another is `invalid`. Its `max_waiting` refuses no
failure. A repeating job whose run failed goes on, and is not added.

### QueueBuilder.keep_done

```rust
pub fn keep_done(self, span: Duration) -> Self
```

How long a done job with an id is kept to be read, with its result: by
`get`, and by a list of the done ones. It holds no id, as `dedupe`
does: adding the id again adds a job in its place. Without either a
done job with a result is kept for an hour, and one without is gone at
once. `Duration::ZERO` keeps neither.

### QueueBuilder.keep_runs

```rust
pub fn keep_runs(self, span: Duration) -> Self
```

Keeps each run of the queue's jobs for `span`, which `Queue::runs`
reads: when it started and ended, and how, one whose process died too.

### QueueBuilder.quiet

```rust
pub fn quiet(self, quiet: Quiet) -> Self
```

The hours in which the queue's jobs do not run: a time the store gives
a job inside them, its first or a retry's, a repeat's or a gather's,
becomes their end. A job's own, given to its call, wins over it.

### QueueBuilder.max_waiting

```rust
pub fn max_waiting(self, jobs: u64) -> Self
```

Jobs that may wait; an add past it is a `limit`: ten million.

### QueueBuilder.open

```rust
pub fn open(self) -> Result<Queue<V>>
```

## Workers

```rust
pub struct Workers<'a, V> { /* private fields */ }
```

A worker being started: how many handlers it runs at once.

### Workers.check

```rust
pub fn check<C, E>(self, check: C) -> Self
where
    C: Fn(V, &Run) -> Result<Found, E> + Send + Sync + 'static,
    E: Display,
```

Asks `check` before a job whose last run ended without an answer runs
again; see `Queue::check`.

### Workers.check_unknown

```rust
pub fn check_unknown(self) -> Self
```

Leaves such a job unknown, and never runs it again by itself; see
`Queue::check_unknown`.

### Workers.work

```rust
pub fn work<F, R, E>(self, handler: F) -> Result<Worker>
where
    F: Fn(V, &Run) -> Result<R, E> + Send + Sync + 'static,
    R: Into<Outcome>,
    E: Display,
```

Starts the worker; see `Queue::work`.

### Workers.run_due

```rust
pub fn run_due<F, R, E>(self, handler: F) -> Result<usize>
where
    F: Fn(V, &Run) -> Result<R, E> + Sync,
    R: Into<Outcome>,
    E: Display,
```

Runs what is due; see `Queue::run_due`.

## Quiet

```rust
pub struct Quiet { /* private fields */ }
```

Hours in which a queue's jobs, or one job, do not run: `Quiet::hours("23:00",
"07:00", "Europe/Moscow")`, from 23:00 to 07:00 on Moscow's clock; a `from`
after `to` wraps midnight. `Quiet::none()` on a call holds its job by no
quiet hours, its queue's neither. The times and the zone are checked where
the queue opens or the call is made: a time not `HH:MM`, the two the same,
or a zone no one has is `invalid`.

### Quiet.hours

```rust
pub fn hours(from: &str, to: &str, zone: &str) -> Quiet
```

### Quiet.none

```rust
pub fn none() -> Quiet
```

## Counts

```rust
pub struct Counts {
    pub scheduled: u64,
    pub waiting: u64,
    pub running: u64,
    pub failed: u64,
    pub blocked: u64,
    pub unknown: u64,
}
```

How many jobs a queue holds in each state, from one snapshot. A job done
is not counted: it left the queue, kept to be read or not.

## Filter

```rust
pub struct Filter { /* private fields */ }
```

Which jobs a page lists. With a prefix, those whose ids start with it, in
the byte order of their ids; a prefix is text: `chat:4` meets chat 42 too,
so end it with a separator. With none, every job the queue holds: those
with ids in that order, then those without in the order they run, then
those without that failed, the last failed first. With no prefix and
`Failed`, the failed jobs alone, the last failed first. Done jobs the queue
keeps are listed by `Done` alone, by their ids.

### Filter.prefix

```rust
pub fn prefix(prefix: impl Into<String>) -> Filter
```

### Filter.state

```rust
pub fn state(self, state: State) -> Filter
```

The jobs in `state` alone: any but cancelled.

### Filter.limit

```rust
pub fn limit(self, jobs: usize) -> Filter
```

Jobs a page holds at most: 100 unless said, 1000 at most.

### Filter.after

```rust
pub fn after(self, next: impl Into<String>) -> Filter
```

Where the page before ended: its `next`.

## Job

```rust
pub struct Job<V> {
    pub id: Option<String>,
    pub value: V,
    pub state: State,
    pub at: SystemTime,
    pub attempt: u32,
    pub ahead: u32,
    pub ahead_at_least: bool,
    pub progress: Option<Value>,
    pub error: Option<String>,
    pub group: Option<String>,
    pub repeat: Option<String>,
    pub last_run: Option<LastRun>,
    pub last_success: Option<LastRun>,
    pub result: Option<Value>,
    pub waits_for: Option<String>,
    pub expires_at: Option<SystemTime>,
}
```

A job as its queue holds it.

## JobRef

```rust
pub trait JobRef
```

The job a cancel takes: its id, `"welcome-42"`, or a job a page gave,
`&job`, taken by its id, or by the row it was listed from when it has none.

## LastRun

```rust
pub struct LastRun {
    pub started_at: SystemTime,
    pub ended_at: SystemTime,
}
```

When the last run a handler finished began and ended.

## PAGE_JOBS

```rust
pub const PAGE_JOBS: usize
```

The most jobs a page holds.

## State

```rust
pub enum State {
    Scheduled,
    Waiting,
    Running,
    Blocked,
    Unknown,
    Done,
    Failed,
    Cancelled,
}
```

Where a job is in its life.

### State.as_str

```rust
pub fn as_str(self) -> &'static str
```

Its word in every language: `scheduled`, `waiting`, `running`,
`blocked`, `unknown`, `done`, `failed` or `cancelled`.

## Outcome

```rust
pub struct Outcome(_)
```

What a handler answers about its job. `Ok(())` is done; the run's
`done_with`, `retry`, `snooze` and `fail` make the others.

## Run

```rust
pub struct Run { /* private fields */ }
```

This call on a job: when it was due, which attempt it is, whether it was
told to stop, and the answers a handler returns to say what happens next.

### Run.id

```rust
pub fn id(&self) -> Option<&str>
```

The id the job was added under; none for a job added without one.

### Run.at

```rust
pub fn at(&self) -> SystemTime
```

When the run was due, which is earlier than now when it started late: a
handler that reads "the last day" counts it from here.

### Run.attempt

```rust
pub fn attempt(&self) -> u32
```

This run's number among the job's attempts, the first being 1.

### Run.last_attempt

```rust
pub fn last_attempt(&self) -> bool
```

Whether this is the job's last attempt: a run that fails now fails its
job for good.

### Run.group

```rust
pub fn group(&self) -> Option<&str>
```

### Run.stopped

```rust
pub fn stopped(&self) -> bool
```

Whether the run was told to stop: a cancel took its job, or it ran past
its queue's timeout. A handler that checks it between pieces of work
stops in time; what it did before stays done.

### Run.set_progress

```rust
pub fn set_progress(&self, progress: &impl Serialize) -> Result<()>
```

Shows how far the run got to `get` and `watch`: any JSON up to 4 KiB, a
fraction or a count as the application likes. It lives in memory, and a
run a restart ends starts again from nothing.

### Run.step

```rust
pub fn step<T, E>(&self, name: &str, work: impl FnOnce() -> Result<T, E>) -> Result<T, E>
where
    T: Serialize + DeserializeOwned,
    E: From<Error>,
```

Runs `work` once for the job under `name` and keeps what it answered:
the attempt after a retry, a lost worker or a restart gets the kept
answer back without running `work` again. A step whose attempt ends
before its answer is kept runs again, so what `work` does outside the
store should bear doing twice.

### Run.wait_for

```rust
pub fn wait_for<T: DeserializeOwned>(
    &self,
    name: &str,
    timeout: impl Into<Option<Duration>>,
) -> Result<Option<T>>
```

The answer given to the job under `name` by `Queue::answer`, or
`None` once `timeout` passed without one. While there is neither, it
ends the run with an error the handler returns with `?`: no thread is
held, the steps stay, no attempt is counted, and the job runs from its
start again when the answer comes or the wait is over. So what comes
before a wait runs twice unless it is a `step`.

```rust
refunds.work(|cents: i64, run: &Run| match run.wait_for("approval", Duration::from_hours(24 * 7))? {
    Some(true) => pay(cents),
    Some(false) | None => Ok(()), // refused, or nobody answered in a week
})?;
refunds.answer("refund:41", "approval", &true)?;
```

The timeout counts from the first time the job came to this wait, and
`None` is no timeout. An answer that came before the wait is given at
once. A handler that catches the error and returns something else has
failed its attempt, and the job's error says so.

`Queue::answer`: super::Queue::answer

### Run.waiting

```rust
pub fn waiting(&self) -> Option<Outcome>
```

The answer that ends the run to wait, once `wait_for`
said the run ends: what a loop of the program's own settles a job it
claimed with. A handler returns the error instead.

### Run.done

```rust
pub fn done(&self) -> Outcome
```

The answer that says the job is done, for a handler whose other
branches answer `retry` or `fail`; a handler that answers nothing else
returns `Ok(())` instead.

### Run.done_with

```rust
pub fn done_with(&self, result: &impl Serialize) -> Result<Outcome>
```

The answer that says the job is done, and what came of it: a result,
JSON up to 1 MiB, which `get`, a watch and a list of done jobs show as
the job's `result`. A job with an id is kept with it for an hour, or as
long as the queue's `keep_done` or `dedupe` says. One without an id is
gone at once.

### Run.retry

```rust
pub fn retry(&self, when: impl Into<When>) -> Outcome
```

Runs the job again at `when`, the run counted as an attempt; past the
queue's attempts it fails for good.

### Run.snooze

```rust
pub fn snooze(&self, when: impl Into<When>) -> Outcome
```

Runs the job again at `when`, the run not counted: a provider that asks
for a minute, a row that says later.

### Run.fail

```rust
pub fn fail(&self, reason: impl Display) -> Outcome
```

Fails the job for good now, `reason` kept as its error.

## PastRun

```rust
pub struct PastRun {
    pub id: Option<String>,
    pub at: SystemTime,
    pub attempt: u32,
    pub started_at: SystemTime,
    pub ended_at: Option<SystemTime>,
    pub outcome: RunOutcome,
    pub error: Option<String>,
    pub result: Option<Value>,
}
```

One run of a job, as its queue or its schedule keeps it.

## RunFilter

```rust
pub struct RunFilter { /* private fields */ }
```

Which runs a page lists, the last started first.

### RunFilter.id

```rust
pub fn id(id: impl Into<String>) -> RunFilter
```

The runs of the job under `id` alone.

### RunFilter.limit

```rust
pub fn limit(self, runs: usize) -> RunFilter
```

Runs a page holds at most: 100 unless said, 1000 at most.

### RunFilter.after

```rust
pub fn after(self, next: impl Into<String>) -> RunFilter
```

Where the page before ended: its `next`.

## RunOutcome

```rust
pub enum RunOutcome {
    Running,
    Done,
    Failed,
    Retried,
    Snoozed,
    Blocked,
    Unknown,
    Died,
    Cancelled,
}
```

How a run ended.

### RunOutcome.as_str

```rust
pub fn as_str(self) -> &'static str
```

Its word in every language.

## Schedule

```rust
pub struct Schedule { /* private fields */ }
```

A repeat the code owns, and the worker running it when it was opened with
one.

### Schedule.get

```rust
pub fn get(&self) -> Result<Option<Job<()>>>
```

When it runs next, how its last run went, and in `last_success` when
one last went well: what a page of cron jobs shows.

### Schedule.runs

```rust
pub fn runs(&self, filter: &RunFilter) -> Result<Page<PastRun>>
```

The schedule's runs, the last started first, a page at a time; see
`Queue::runs`. One opened without `keep_runs` keeps none.

### Schedule.run_due

```rust
pub fn run_due<F, R, E>(&self, handler: F) -> Result<usize>
where
    F: Fn(&Run) -> Result<R, E> + Sync,
    R: Into<Outcome>,
    E: Display,
```

Runs what is due, as `Queue::run_due` does.

### Schedule.stop

```rust
pub fn stop(&self)
```

Stops the schedule's worker, as `Worker::stop` does.

### Schedule.cancel

```rust
pub fn cancel(&self) -> Result<bool>
```

Removes the schedule's job, until the program opens it again.

### Schedule.run_now

```rust
pub fn run_now(&self) -> Result<()>
```

Runs the schedule once as soon as a worker is free, under its own
rules, and leaves its later times as they were: run at 03:29, a
schedule of 03:30 runs again at 03:30. A run under way is followed by
one more right after it, never beside it; a run waiting for a retry
runs now, its attempts going on. A schedule whose job a cancel took is
`not_found` until the program opens it again.

## ScheduleBuilder

```rust
pub struct ScheduleBuilder { /* private fields */ }
```

A schedule being opened: its name and its repeat.

### ScheduleBuilder.every

```rust
pub fn every(self, span: Duration) -> Self
```

Runs every `span`, at the schedule's own phase within it.

### ScheduleBuilder.cron

```rust
pub fn cron(self, expr: &str, zone: &str) -> Self
```

Runs by a five-field cron expression on the wall clock of `zone`, an
IANA name, `"UTC"` among them.

### ScheduleBuilder.attempts

```rust
pub fn attempts(self, attempts: u32) -> Self
```

Runs a run gets before it fails, the first counted: 10. A failed run
retries, never past the next time, and the schedule goes on.

### ScheduleBuilder.backoff

```rust
pub fn backoff(self, initial: Duration, max: Duration) -> Self
```

### ScheduleBuilder.timeout

```rust
pub fn timeout(self, timeout: Duration) -> Self
```

### ScheduleBuilder.keep_runs

```rust
pub fn keep_runs(self, span: Duration) -> Self
```

Keeps each run of the schedule for `span`, which `Schedule::runs`
reads: when it started and ended, and how, one whose process died too.

### ScheduleBuilder.work

```rust
pub fn work<F, R, E>(self, handler: F) -> Result<Schedule>
where
    F: Fn(&Run) -> Result<R, E> + Send + Sync + 'static,
    R: Into<Outcome>,
    E: Display,
```

Opens the schedule and runs `handler` at each time on a worker of the
store's, as `Queue::work` does; the handler gets the run alone.

### ScheduleBuilder.open

```rust
pub fn open(self) -> Result<Schedule>
```

Opens the schedule without running it: for a program that reads where
it is, or a test that runs it with `run_due`.

## TxQueue

```rust
pub struct TxQueue<'a, V> { /* private fields */ }
```

A queue's calls inside a transaction, `tx.with(&queue)`: its writes and
its reads of one job. A worker, a watch and a page read outside it.

### TxQueue.add

```rust
pub fn add(&self, value: &V) -> Result<bool>
```

Adds a job, as `Queue::add` does, once the transaction commits.

### TxQueue.set

```rust
pub fn set(&self, id: impl AsRef<str>, value: &V) -> Result<()>
```

### TxQueue.update

```rust
pub fn update(&self, id: impl AsRef<str>, value: &V) -> Result<bool>
```

### TxQueue.upsert

```rust
pub fn upsert(&self, id: impl AsRef<str>, value: &V) -> Result<bool>
```

### TxQueue.gather

```rust
pub fn gather(&self, id: impl AsRef<str>, items: &V, gather: Gather) -> Result<Gathered>
```

Gathers items into the job under `id`, as `Queue::gather` does, once
the transaction commits.

### TxQueue.cancel

```rust
pub fn cancel(&self, job: impl JobRef) -> Result<bool>
```

Takes the job under an id, or a job a page gave, as `Queue::cancel`
does; a running job's handler is told to stop once the transaction
commits.

### TxQueue.answer

```rust
pub fn answer(&self, id: impl AsRef<str>, name: &str, answer: &impl Serialize) -> Result<bool>
```

Gives the job under `id` the answer `name`, as `Queue::answer` does,
with the transaction: the row that says who approved, and the answer
the job waits for, commit together.

### TxQueue.settle

```rust
pub fn settle(&self, id: impl AsRef<str>, found: Found) -> Result<bool>
```

Settles the unknown job under `id`, as `Queue::settle` does, with the
transaction.

### TxQueue.get

```rust
pub fn get(&self, id: impl AsRef<str>) -> Result<Option<Job<V>>>
```

The job under `id` as the transaction sees it, its own writes among it.

### TxQueue.id

```rust
pub fn id(&self, id: impl AsRef<str>) -> JobCall<'a, V>
```

### TxQueue.at

```rust
pub fn at(&self, time: SystemTime) -> JobCall<'a, V>
```

### TxQueue.delay

```rust
pub fn delay(&self, span: Duration) -> JobCall<'a, V>
```

### TxQueue.group

```rust
pub fn group(&self, group: impl AsRef<str>) -> JobCall<'a, V>
```

### TxQueue.keep

```rust
pub fn keep(&self, span: Duration) -> JobCall<'a, V>
```

## Watch

```rust
pub struct Watch<V> { /* private fields */ }
```

A job watched from Rust: the job as it is, then again each time it
changes, until it ends; each `next` waits on the calling thread. Dropped,
it stops watching.

## Worker

```rust
pub struct Worker { /* private fields */ }
```

A worker running a queue's handlers on threads the store started for it.
Dropped, it keeps running until the store closes; `stop` stops it.

### Worker.stop

```rust
pub fn stop(&self)
```

Takes no job more and waits for the handlers under way, each bounded by
its queue's timeout; the store's close stops every worker so. Called
from one of its own handlers, it returns at once, and the worker ends
once its handlers have returned and their answers are written.

## aio::jobs::Alert

```rust
pub struct Alert { /* private fields */ }
```

A condition the program checks, as `jobs::Alert`. It holds no worker:
the program spawns the one `Alert::work` gives.

### aio::jobs::Alert.blocking

```rust
pub fn blocking(&self) -> &Alert
```

The same alert, for its blocking calls.

### aio::jobs::Alert.get

```rust
pub fn get(&self) -> impl Future<Output = Result<Option<AlertStatus>>> + Send + 'static
```

Where the alert stands, read on the store's pool; none once a cancel
took it.

### aio::jobs::Alert.work

```rust
pub fn work<F, W, E>(&self, check: F) -> Worker
where
    F: Fn(Run) -> W + Send + Sync + 'static,
    W: Future<Output = Result<bool, E>> + Send + 'static,
    E: Display + 'static,
```

The worker that runs `check` at each time, whether the condition holds
now: it starts at its first poll, as a schedule's does.

### aio::jobs::Alert.run_due

```rust
pub fn run_due<F, W, E>(&self, check: F) -> impl Future<Output = Result<usize>> + Send + 'static
where
    F: Fn(Run) -> W + Send + Sync + 'static,
    W: Future<Output = Result<bool, E>> + Send + 'static,
    E: Display + 'static,
```

Checks the condition if a check is due, as `Queue::run_due` runs
what is due.

### aio::jobs::Alert.run_now

```rust
pub fn run_now(&self) -> impl Future<Output = Result<()>> + Send + 'static
```

Checks once as soon as a worker is free, its later times as they were.

### aio::jobs::Alert.cancel

```rust
pub fn cancel(&self) -> impl Future<Output = Result<bool>> + Send + 'static
```

Forgets the alert and where it stood, until the program opens it again.

## aio::jobs::AlertBuilder

```rust
pub struct AlertBuilder { /* private fields */ }
```

An alert being opened, as `jobs::AlertBuilder`: its name, when it is
checked, how long its condition holds before it fires and the queue it
tells.

### aio::jobs::AlertBuilder.every

```rust
pub fn every(self, span: Duration) -> Self
```

Checks every `span`.

### aio::jobs::AlertBuilder.cron

```rust
pub fn cron(self, expr: &str, zone: &str) -> Self
```

Checks by a five-field cron expression on the wall clock of `zone`.

### aio::jobs::AlertBuilder.held_for

```rust
pub fn held_for(self, lasting: Duration) -> Self
```

How long the condition holds before the alert fires, as
`jobs::AlertBuilder::held_for` says.

### aio::jobs::AlertBuilder.notify

```rust
pub fn notify(self, queue: &Queue<Notice>) -> Self
```

The queue its notices go to, as `jobs::AlertBuilder::notify` says.

### aio::jobs::AlertBuilder.attempts

```rust
pub fn attempts(self, attempts: u32) -> Self
```

Tries a check gets before it is left for the next, the first counted: 10.

### aio::jobs::AlertBuilder.backoff

```rust
pub fn backoff(self, initial: Duration, max: Duration) -> Self
```

### aio::jobs::AlertBuilder.timeout

```rust
pub fn timeout(self, timeout: Duration) -> Self
```

### aio::jobs::AlertBuilder.open

```rust
pub fn open(self) -> Result<Alert>
```

Opens the alert without checking it, a plain call made once at start,
as `jobs::AlertBuilder::open`.

### aio::jobs::AlertBuilder.work

```rust
pub fn work<F, W, E>(self, check: F) -> Result<Worker>
where
    F: Fn(Run) -> W + Send + Sync + 'static,
    W: Future<Output = Result<bool, E>> + Send + 'static,
    E: Display + 'static,
```

Opens the alert and gives the worker that runs `check` at each of its
times, which the program spawns, as `Alert::work`'s.

## aio::jobs::All

```rust
pub struct All<V> { /* private fields */ }
```

Every job a filter names, a page at a time: a `Stream` whose next page
is read on the store's pool once the last one is used up. Dropped, it
stops, and so does a page under way. A job whose value no longer reads is
its error, and the walk goes on past it.

## aio::jobs::Claimed

```rust
pub struct Claimed<V> {
    pub value: V,
}
```

A job a program claimed for a loop of its own: its value, its run, and
the lease it settles.

### aio::jobs::Claimed.run

```rust
pub fn run(&self) -> &Run
```

### aio::jobs::Claimed.settle

```rust
pub fn settle(
    self,
    outcome: impl Into<Outcome>,
) -> impl Future<Output = Result<()>> + Send + 'static
```

Settles the job by `outcome`, as a handler's answer does: `()` for done,
or one of the run's answers. Its write is queued at jobs.db's writer at
the first poll, and the job is let go as it commits, whether or not the
future is still awaited. A job whose lease ended and that another
claim, a change or a cancel took since is a `conflict`.

## aio::jobs::JobCall

```rust
pub struct JobCall<'a, V> { /* private fields */ }
```

A call on one job with what it asks beside its value, run by its last
step, as `jobs::JobCall`: `later.id(&key).at(nine_am).add(&draft).await`.

### aio::jobs::JobCall.id

```rust
pub fn id(self, id: impl AsRef<str>) -> Self
```

The job's id, 1 to 1024 bytes of text: what finds it again, and what
adds it once however many times its caller asks.

### aio::jobs::JobCall.at

```rust
pub fn at(self, time: SystemTime) -> Self
```

Runs the job at `time`; a time in the past runs it now.

### aio::jobs::JobCall.delay

```rust
pub fn delay(self, span: Duration) -> Self
```

Runs the job `span` from now.

### aio::jobs::JobCall.group

```rust
pub fn group(self, group: impl AsRef<str>) -> Self
```

The group whose running jobs the queue's concurrency bounds.

### aio::jobs::JobCall.dedupe

```rust
pub fn dedupe(self, dedupe: impl Into<Dedupe>) -> Self
```

How long this job holds its id once done; see `jobs::JobCall::dedupe`.

### aio::jobs::JobCall.keep

```rust
pub fn keep(self, span: Duration) -> Self
```

How long this job is kept once it failed for good; see `jobs::JobCall::keep`.

### aio::jobs::JobCall.ttl

```rust
pub fn ttl(self, span: Duration) -> Self
```

The job leaves its queue `span` after its last write unless written
again; see `jobs::JobCall::ttl`.

### aio::jobs::JobCall.quiet

```rust
pub fn quiet(self, quiet: Quiet) -> Self
```

The hours in which this job does not run, in the place of its queue's;
see `jobs::JobCall::quiet`.

### aio::jobs::JobCall.expires_at

```rust
pub fn expires_at(self, time: SystemTime) -> Self
```

The job leaves its queue at `time`; see `jobs::JobCall::expires_at`.

### aio::jobs::JobCall.every

```rust
pub fn every(self, span: Duration) -> Self
```

Repeats the job every `span`; see `jobs::JobCall::every`.

### aio::jobs::JobCall.cron

```rust
pub fn cron(self, expr: &str, zone: &str) -> Self
```

Repeats the job by a five-field cron expression on the wall clock of
`zone`, an IANA name, `"UTC"` among them.

### aio::jobs::JobCall.add

```rust
pub fn add(self, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static
```

Adds the job unless its id is taken, and says whether it added one;
see `jobs::JobCall::add`. The call is checked and its value encoded
now, and its write queued at the first poll: polled once, it commits
whether or not it is still awaited.

### aio::jobs::JobCall.set

```rust
pub fn set(self, value: &V) -> impl Future<Output = Result<()>> + Send + 'static
```

Makes the id's job this value at this time, whatever it was; see
`jobs::JobCall::set`.

### aio::jobs::JobCall.update

```rust
pub fn update(self, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static
```

Changes the id's job when it is not running, the steps kept for the old
value dropped with it, and says whether it did; see
`jobs::JobCall::update`.

### aio::jobs::JobCall.upsert

```rust
pub fn upsert(self, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static
```

Adds the job when its id is free, or brings the one there to this
call, and says whether it added or changed anything; see
`jobs::JobCall::upsert`.

### aio::jobs::JobCall.gather

```rust
pub fn gather(
    self,
    items: &V,
    gather: Gather,
) -> impl Future<Output = Result<Gathered>> + Send + 'static
```

Gathers `items` into the id's job, and says what it did; see
`jobs::JobCall::gather`. Checked now, queued at the first poll.

### aio::jobs::JobCall.adding

```rust
pub fn adding(self, value: &V) -> Write
```

The job's add for a batch of the database the queue was opened from,
with what the call asks beside its value; see
`Queue::adding`.

## aio::jobs::Queue

```rust
pub struct Queue<V> { /* private fields */ }
```

Jobs of one type in the order of their time, as `jobs::Queue`, its
calls that wait awaited. A handle is cheap to clone and to keep.

### aio::jobs::Queue.blocking

```rust
pub fn blocking(&self) -> &Queue<V>
```

The same queue, for its blocking calls.

### aio::jobs::Queue.add

```rust
pub fn add(&self, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static
```

Adds a job that runs as soon as a worker is free, and answers once it
is on disk; adds from many callers share a commit. Its write is queued
at jobs.db's writer at the first poll, so a future polled once commits
whether or not it is still awaited.

### aio::jobs::Queue.set

```rust
pub fn set(
    &self,
    id: impl AsRef<str>,
    value: &V,
) -> impl Future<Output = Result<()>> + Send + 'static
```

Makes the job under `id` this value, due now, whatever it was; see
`JobCall::set`.

### aio::jobs::Queue.update

```rust
pub fn update(
    &self,
    id: impl AsRef<str>,
    value: &V,
) -> impl Future<Output = Result<bool>> + Send + 'static
```

Gives the job under `id` this value when it is not running, the steps
kept for the old one dropped with it, and says whether it did; see
`JobCall::update`.

### aio::jobs::Queue.upsert

```rust
pub fn upsert(
    &self,
    id: impl AsRef<str>,
    value: &V,
) -> impl Future<Output = Result<bool>> + Send + 'static
```

Adds the job under `id`, or brings the one there to this value, its
time, attempts and steps as they were; see `JobCall::upsert`.

### aio::jobs::Queue.gather

```rust
pub fn gather(
    &self,
    id: impl AsRef<str>,
    items: &V,
    gather: Gather,
) -> impl Future<Output = Result<Gathered>> + Send + 'static
```

Gathers `items`, a list, into the job under `id`, which runs `settle`
after the last gather and never later than `max` after the first; see
`jobs::JobCall::gather`.

### aio::jobs::Queue.cancel

```rust
pub fn cancel(&self, job: impl JobRef) -> impl Future<Output = Result<bool>> + Send + 'static
```

Takes a job, whatever its state, and says whether it was there: the
job under an id, or a job a page gave, as `jobs::Queue::cancel`
does. A running one's handler is told to stop: `run.stopped()` turns
true, and what it returns settles nothing. A repeating job stops.

### aio::jobs::Queue.answer

```rust
pub fn answer(
    &self,
    id: impl AsRef<str>,
    name: &str,
    answer: &impl Serialize,
) -> impl Future<Output = Result<bool>> + Send + 'static
```

Gives the job under `id` the answer `name`, which its run waits for with
`Run::wait_for`, and answers whether it is the one the job gets: the
first counts. A job that is gone is `not_found`; see
`jobs::Queue::answer`.

### aio::jobs::Queue.settle

```rust
pub fn settle(
    &self,
    id: impl AsRef<str>,
    found: Found,
) -> impl Future<Output = Result<bool>> + Send + 'static
```

Settles the job under `id` whose state is unknown, as done or as not
done, and answers whether it was unknown; see `jobs::Queue::settle`.

### aio::jobs::Queue.runs

```rust
pub fn runs(
    &self,
    filter: &RunFilter,
) -> impl Future<Output = Result<Page<PastRun>>> + Send + 'static
```

The runs the queue's jobs made, the last started first, a page read on
the store's pool; see `jobs::Queue::runs`.

### aio::jobs::Queue.counts

```rust
pub fn counts(&self) -> impl Future<Output = Result<Counts>> + Send + 'static
```

How many jobs the queue holds in each state, from one snapshot, read on
the store's pool; see `jobs::Queue::counts`.

### aio::jobs::Queue.get

```rust
pub fn get(
    &self,
    id: impl AsRef<str>,
) -> impl Future<Output = Result<Option<Job<V>>>> + Send + 'static
```

Where the job under `id` is, as `jobs::Queue::get` says; none for an
id with no job. It reads on the store's pool, since it counts up to
10,000 jobs ahead of a waiting one.

### aio::jobs::Queue.list

```rust
pub fn list(&self, filter: &Filter) -> impl Future<Output = Result<Page<Job<V>>>> + Send + 'static
```

A page of the queue's jobs, read on the store's pool; see `Filter`.

### aio::jobs::Queue.all

```rust
pub fn all(&self, filter: Filter) -> All<V>
```

Every job `filter` names, a page at a time, each page read on the
store's pool once the one before is used up and nothing held between
pages; a job written during the walk may or may not be met.

### aio::jobs::Queue.id

```rust
pub fn id(&self, id: impl AsRef<str>) -> JobCall<'_, V>
```

A call on the job with this id; see `JobCall`.

### aio::jobs::Queue.at

```rust
pub fn at(&self, time: SystemTime) -> JobCall<'_, V>
```

### aio::jobs::Queue.delay

```rust
pub fn delay(&self, span: Duration) -> JobCall<'_, V>
```

### aio::jobs::Queue.group

```rust
pub fn group(&self, group: impl AsRef<str>) -> JobCall<'_, V>
```

### aio::jobs::Queue.keep

```rust
pub fn keep(&self, span: Duration) -> JobCall<'_, V>
```

### aio::jobs::Queue.claim

```rust
pub fn claim(&self) -> impl Future<Output = Result<Option<Claimed<V>>>> + Send + 'static
```

Takes the next due job for a loop of the program's own, which settles
it with `Claimed::settle`; none when nothing is due, never waiting
for a job. Its lease is a write at jobs.db's writer, and a value kept
in a row of its own is read after the commit, in the poll when a
reader is idle. Dropped once its write was queued and before it
answered, it gives the job back as a stopping worker does, due at once
and its attempt not counted.

### aio::jobs::Queue.watch

```rust
pub fn watch(&self, id: impl AsRef<str>) -> Watch<V>
```

The job under `id` as it is, then again each time its state, place,
attempt, time, progress or error changes, as a `Stream`; it ends
with the job: done, failed or cancelled, the last it yields. An id
with no job yields nothing.

Each commit of the queue wakes the watch, which reads its job again on
the store's pool, one read at a time, and once more after a read when
a change came meanwhile. Unlike the blocking watch it does not look
again every minute: a job whose time comes is seen when a worker takes
it. Dropped, it stops watching, and a read under way stops.

### aio::jobs::Queue.work

```rust
pub fn work<F, W, R, E>(&self, handler: F) -> Worker
where
    F: Fn(V, Run) -> W + Send + Sync + 'static,
    W: Future<Output = Result<R, E>> + Send + 'static,
    R: Into<Outcome> + 'static,
    E: Display + 'static,
```

A worker that runs `handler` on each job as it falls due, as many at
once as the queue's concurrency lets, one when it sets none: a future
the program spawns, which starts nothing before its first poll and
runs until `Worker::until`'s signal, its drop or the store's close;
the page of `tinystore::aio::jobs` says what each does.

The handler gets the job's value and its run by value. `Ok(())` is
done; an answer of the run's says otherwise; an error retries the job
after its backoff, its text kept as the job's error, and so does a
panic.

### aio::jobs::Queue.run_due

```rust
pub fn run_due<F, W, R, E>(
    &self,
    handler: F,
) -> impl Future<Output = Result<usize>> + Send + 'static
where
    F: Fn(V, Run) -> W + Send + Sync + 'static,
    W: Future<Output = Result<R, E>> + Send + 'static,
    R: Into<Outcome> + 'static,
    E: Display + 'static,
```

Runs what is due when its future is first polled and what falls due
meanwhile, then answers how many jobs ran; it never waits for a later
job. Tests, scripts and commands use it. Its future is a worker's, and
dropped it stops as a worker's drop does.

### aio::jobs::Queue.concurrency

```rust
pub fn concurrency(&self, handlers: u32) -> Workers<'_, V>
```

A worker that runs at most `handlers` at once, under the queue's
concurrency.

### aio::jobs::Queue.check

```rust
pub fn check<C, W, E>(&self, check: C) -> Workers<'_, V>
where
    C: Fn(V, Run) -> W + Send + Sync + 'static,
    W: Future<Output = Result<Found, E>> + Send + 'static,
    E: Display + 'static,
```

A worker that asks `check` before it runs a job whose last run ended
without an answer, whether its work was done all the same; see
`jobs::Queue::check`: `queue.check(find).work(create)`.

### aio::jobs::Queue.check_unknown

```rust
pub fn check_unknown(&self) -> Workers<'_, V>
```

A worker that leaves a job whose last run ended without an answer in
the state unknown; see `jobs::Queue::check_unknown`.

### aio::jobs::Queue.adding

```rust
pub fn adding(&self, value: &V) -> Write
```

A job's add for a batch of the database the queue was opened from, as
`Queue::adding` makes one: it checks the
call and encodes its value, with no I/O, and the batch is awaited.

## aio::jobs::QueueBuilder

```rust
pub struct QueueBuilder<V> { /* private fields */ }
```

A queue being opened, as `jobs::QueueBuilder`: its name, its type, and
how it treats its jobs.

### aio::jobs::QueueBuilder.attempts

```rust
pub fn attempts(self, attempts: u32) -> Self
```

Runs a job gets before it fails for good, the first counted: 10.

### aio::jobs::QueueBuilder.backoff

```rust
pub fn backoff(self, initial: Duration, max: Duration) -> Self
```

The wait before a retry: `initial`, doubling each time up to `max`, a
tenth longer or shorter by the job: 1 s to 1 h.

### aio::jobs::QueueBuilder.timeout

```rust
pub fn timeout(self, timeout: Duration) -> Self
```

How long one run may take before it is told to stop: a minute.

### aio::jobs::QueueBuilder.concurrency

```rust
pub fn concurrency(self, concurrency: impl Into<Concurrency>) -> Self
```

Jobs running at once across every worker of the store, `8`, or in all
and in each group, `Concurrency::total(8).group(2)`. Without it each
worker runs one at a time.

### aio::jobs::QueueBuilder.rate

```rust
pub fn rate(self, count: u32, per: Duration) -> Self
```

Jobs started in any span of `per`: 30 a second, as an API's limit asks.
It counts starts, retries among them, and lives in memory.

### aio::jobs::QueueBuilder.group_rate

```rust
pub fn group_rate(self, count: u32, per: Duration) -> Self
```

Jobs of each group started in any span of `per`, beside the queue's
`rate`: each account's own limit at a provider; see
`jobs::QueueBuilder::group_rate`.

### aio::jobs::QueueBuilder.dedupe

```rust
pub fn dedupe(self, dedupe: impl Into<Dedupe>) -> Self
```

How long a done job keeps its id taken, so that adding it again adds
nothing: a span, or a local calendar's day, week or month; see
`jobs::QueueBuilder::dedupe`.

### aio::jobs::QueueBuilder.keep

```rust
pub fn keep(self, span: Duration) -> Self
```

How long a failed job stays, with its error, to be found and started
again: a week; `Duration::ZERO` keeps it not at all.

### aio::jobs::QueueBuilder.failed_to

```rust
pub fn failed_to(self, queue: &Queue<Failed<V>>) -> Self
```

The queue a job that failed for good is added to, in the commit that
fails it; see `jobs::QueueBuilder::failed_to`.

### aio::jobs::QueueBuilder.keep_done

```rust
pub fn keep_done(self, span: Duration) -> Self
```

How long a done job with an id is kept to be read, with its result: an
hour for one with a result, unless this or `dedupe` says; see
`jobs::QueueBuilder::keep_done`.

### aio::jobs::QueueBuilder.keep_runs

```rust
pub fn keep_runs(self, span: Duration) -> Self
```

Keeps each run of the queue's jobs for `span`, which `Queue::runs`
reads; see `jobs::QueueBuilder::keep_runs`.

### aio::jobs::QueueBuilder.quiet

```rust
pub fn quiet(self, quiet: Quiet) -> Self
```

The hours in which the queue's jobs do not run; see `jobs::QueueBuilder::quiet`.

### aio::jobs::QueueBuilder.max_waiting

```rust
pub fn max_waiting(self, jobs: u64) -> Self
```

Jobs that may wait; an add past it is a `limit`: ten million.

### aio::jobs::QueueBuilder.open

```rust
pub fn open(self) -> Result<Queue<V>>
```

Opens the queue, a plain call made once at start: the first open of
the engine migrates jobs.db and gives back what a dead process held.

## aio::jobs::Run

```rust
pub struct Run { /* private fields */ }
```

This call on a job, as `jobs::Run`: when it was due, which attempt it
is, whether it was told to stop, and the answers a handler returns. A
handler takes it by value, so that its future may move to another thread.

### aio::jobs::Run.id

```rust
pub fn id(&self) -> Option<&str>
```

The id the job was added under; none for a job added without one.

### aio::jobs::Run.at

```rust
pub fn at(&self) -> SystemTime
```

When the run was due, which is earlier than now when it started late.

### aio::jobs::Run.attempt

```rust
pub fn attempt(&self) -> u32
```

This run's number among the job's attempts, the first being 1.

### aio::jobs::Run.last_attempt

```rust
pub fn last_attempt(&self) -> bool
```

Whether this is the job's last attempt: a run that fails now fails its
job for good.

### aio::jobs::Run.group

```rust
pub fn group(&self) -> Option<&str>
```

### aio::jobs::Run.stopped

```rust
pub fn stopped(&self) -> bool
```

Whether the run was told to stop: a cancel took its job, or it ran past
its queue's timeout. A handler that checks it between pieces of work
stops in time; what it did before stays done.

### aio::jobs::Run.set_progress

```rust
pub fn set_progress(&self, progress: &impl Serialize) -> Result<()>
```

Shows how far the run got to `get` and `watch`: any JSON up to 4 KiB. It
lives in memory, so it is a plain call.

### aio::jobs::Run.step

```rust
pub async fn step<T, E, F, W>(&self, name: &str, work: F) -> Result<T, E>
where
    T: Serialize + DeserializeOwned,
    E: From<Error>,
    F: FnOnce() -> W,
    W: Future<Output = Result<T, E>>,
```

Runs `work` once for the job under `name` and keeps what it answered,
as `jobs::Run::step` does: the attempt after a retry, a lost worker
or a restart gets the kept answer back without running `work` again.

The kept answer is read in the first poll when one of jobs.db's
readers is idle, else on the store's pool, and `work`'s future runs
inside this one. Dropped before `work` answers, nothing is kept and the
step runs again in the next attempt; dropped once its answer's keep was
queued at the writer, the keep commits.

### aio::jobs::Run.wait_for

```rust
pub async fn wait_for<T>(
    &self,
    name: &str,
    timeout: impl Into<Option<Duration>> + Send,
) -> Result<Option<T>>
where
    T: DeserializeOwned,
```

The answer given to the job under `name`, or `None` once `timeout`
passed without one, as `jobs::Run::wait_for` says. While there is
neither, it ends the run with an error the handler returns with `?`:
the job runs from its start again, its steps kept, when the answer
comes or the wait is over. Read as a step's kept answer is.

### aio::jobs::Run.waiting

```rust
pub fn waiting(&self) -> Option<Outcome>
```

The answer that ends the run to wait, once `wait_for`
said the run ends, for a loop of the program's own that settles what it
claims.

### aio::jobs::Run.done

```rust
pub fn done(&self) -> Outcome
```

The answer that says the job is done, for a handler whose other
branches answer `retry` or `fail`.

### aio::jobs::Run.done_with

```rust
pub fn done_with(&self, result: &impl Serialize) -> Result<Outcome>
```

The answer that says the job is done, and what came of it: its
`result`, kept with a job that has an id for an hour, or as long as the
queue says; see `jobs::Run::done_with`.

### aio::jobs::Run.retry

```rust
pub fn retry(&self, when: impl Into<When>) -> Outcome
```

Runs the job again at `when`, the run counted as an attempt; past the
queue's attempts it fails for good.

### aio::jobs::Run.snooze

```rust
pub fn snooze(&self, when: impl Into<When>) -> Outcome
```

Runs the job again at `when`, the run not counted.

### aio::jobs::Run.fail

```rust
pub fn fail(&self, reason: impl Display) -> Outcome
```

Fails the job for good now, `reason` kept as its error.

## aio::jobs::Schedule

```rust
pub struct Schedule { /* private fields */ }
```

A repeat the code owns, as `jobs::Schedule`: one repeating job under the
schedule's name. It holds no worker: the program spawns the one
`Schedule::work` gives, which stops by `Worker::until` or a drop.

### aio::jobs::Schedule.blocking

```rust
pub fn blocking(&self) -> &Schedule
```

The same schedule, for its blocking calls.

### aio::jobs::Schedule.get

```rust
pub fn get(&self) -> impl Future<Output = Result<Option<Job<()>>>> + Send + 'static
```

When it runs next and how its last run went, read on the store's pool.

### aio::jobs::Schedule.runs

```rust
pub fn runs(
    &self,
    filter: &RunFilter,
) -> impl Future<Output = Result<Page<PastRun>>> + Send + 'static
```

The schedule's runs, the last started first, read on the store's pool;
see `jobs::Queue::runs`.

### aio::jobs::Schedule.work

```rust
pub fn work<F, W, R, E>(&self, handler: F) -> Worker
where
    F: Fn(Run) -> W + Send + Sync + 'static,
    W: Future<Output = Result<R, E>> + Send + 'static,
    R: Into<Outcome> + 'static,
    E: Display + 'static,
```

The worker that runs `handler` at each time, as a queue's worker does
and gets the run alone: it starts at its first poll. On a copy of
jobs.db it ends there with `unavailable`, since the home's workers run
the schedule.

### aio::jobs::Schedule.run_due

```rust
pub fn run_due<F, W, R, E>(
    &self,
    handler: F,
) -> impl Future<Output = Result<usize>> + Send + 'static
where
    F: Fn(Run) -> W + Send + Sync + 'static,
    W: Future<Output = Result<R, E>> + Send + 'static,
    R: Into<Outcome> + 'static,
    E: Display + 'static,
```

Runs what is due, as `Queue::run_due` does, and answers how many runs
ran.

### aio::jobs::Schedule.cancel

```rust
pub fn cancel(&self) -> impl Future<Output = Result<bool>> + Send + 'static
```

Removes the schedule's job, until the program opens it again; a write
queued at jobs.db's writer at the first poll.

### aio::jobs::Schedule.run_now

```rust
pub fn run_now(&self) -> impl Future<Output = Result<()>> + Send + 'static
```

Runs the schedule once as soon as a worker is free, its later times as
they were, as `jobs::Schedule::run_now` does; a write queued at
jobs.db's writer at the first poll.

## aio::jobs::ScheduleBuilder

```rust
pub struct ScheduleBuilder { /* private fields */ }
```

A schedule being opened, as `jobs::ScheduleBuilder`: its name and its
repeat.

### aio::jobs::ScheduleBuilder.every

```rust
pub fn every(self, span: Duration) -> Self
```

Runs every `span`, at the schedule's own phase within it.

### aio::jobs::ScheduleBuilder.cron

```rust
pub fn cron(self, expr: &str, zone: &str) -> Self
```

Runs by a five-field cron expression on the wall clock of `zone`, an
IANA name, `"UTC"` among them.

### aio::jobs::ScheduleBuilder.attempts

```rust
pub fn attempts(self, attempts: u32) -> Self
```

Runs a run gets before it fails, the first counted: 10. A failed run
retries, never past the next time, and the schedule goes on.

### aio::jobs::ScheduleBuilder.backoff

```rust
pub fn backoff(self, initial: Duration, max: Duration) -> Self
```

### aio::jobs::ScheduleBuilder.timeout

```rust
pub fn timeout(self, timeout: Duration) -> Self
```

### aio::jobs::ScheduleBuilder.keep_runs

```rust
pub fn keep_runs(self, span: Duration) -> Self
```

Keeps each run of the schedule for `span`, which `Schedule::runs`
reads; see `jobs::ScheduleBuilder::keep_runs`.

### aio::jobs::ScheduleBuilder.open

```rust
pub fn open(self) -> Result<Schedule>
```

Opens the schedule without running it, a plain call made once at
start: it writes the code's repeat, as `jobs::ScheduleBuilder::open`.

### aio::jobs::ScheduleBuilder.work

```rust
pub fn work<F, W, R, E>(self, handler: F) -> Result<Worker>
where
    F: Fn(Run) -> W + Send + Sync + 'static,
    W: Future<Output = Result<R, E>> + Send + 'static,
    R: Into<Outcome> + 'static,
    E: Display + 'static,
```

Opens the schedule and gives the worker that runs `handler` at each
time, for a program that never reads the schedule: the program spawns
it, as `Schedule::work`'s. A copy of jobs.db runs no schedule.

## aio::jobs::Watch

```rust
pub struct Watch<V> { /* private fields */ }
```

A job watched: a `Stream` of the job as it is, then again each time it
changes, until it ends.

## aio::jobs::Worker

```rust
pub struct Worker { /* private fields */ }
```

A queue's worker: a future that runs its handlers, `Ok(())` once it
stopped. It starts at its first poll; spawn it on the program's runtime.

### aio::jobs::Worker.until

```rust
pub fn until(self, signal: impl Future + Send + 'static) -> Worker
```

Stops the worker gracefully once `signal` is ready, as
`tokio::signal::ctrl_c()` is on a ctrl-c: it takes no job more, gives
back uncounted the jobs it claimed and had not begun, waits for the
handlers under way, each within the queue's timeout and a grace, and
returns once their answers are written. Given several, the first that
is ready stops it.

## aio::jobs::Workers

```rust
pub struct Workers<'a, V> { /* private fields */ }
```

A worker being made: how many handlers it runs at once.

### aio::jobs::Workers.check

```rust
pub fn check<C, W, E>(self, check: C) -> Self
where
    C: Fn(V, Run) -> W + Send + Sync + 'static,
    W: Future<Output = Result<Found, E>> + Send + 'static,
    E: Display + 'static,
```

Asks `check` before a job whose last run ended without an answer runs
again; see `Queue::check`.

### aio::jobs::Workers.check_unknown

```rust
pub fn check_unknown(self) -> Self
```

Leaves such a job unknown, and never runs it again by itself; see
`Queue::check_unknown`.

### aio::jobs::Workers.work

```rust
pub fn work<F, W, R, E>(self, handler: F) -> Worker
where
    F: Fn(V, Run) -> W + Send + Sync + 'static,
    W: Future<Output = Result<R, E>> + Send + 'static,
    R: Into<Outcome> + 'static,
    E: Display + 'static,
```

The worker; see `Queue::work`.

### aio::jobs::Workers.run_due

```rust
pub fn run_due<F, W, R, E>(self, handler: F) -> impl Future<Output = Result<usize>> + Send + 'static
where
    F: Fn(V, Run) -> W + Send + Sync + 'static,
    W: Future<Output = Result<R, E>> + Send + 'static,
    R: Into<Outcome> + 'static,
    E: Display + 'static,
```

Runs what is due; see `Queue::run_due`.

<!-- Generated by `bun run reference` in web/ from crates/tinystore through rustdoc. Edit the doc comments there, not this file. -->
