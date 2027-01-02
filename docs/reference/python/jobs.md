# Jobs API for Python

Every public class, function and type of the Jobs engine in `tinystore`, generated from its source. The [Jobs guide](../../guides/jobs/README.md) explains how to use them, and the [Bun and Node](../bun/jobs.md), [Go](../go/jobs.md) and [Rust](../rust/jobs.md) pages list the same API.

## FoundDone

```python
class FoundDone(TypedDict):
    done: Any
```

The work was done, with the job's result.

## Found

```python
Found = FoundDone | Literal['not-done', 'unknown']
```

What a check found of a run that ended without an answer: ``{"done": 42}``, done with this result;
"not-done", after which the job runs, or fails with no attempt left; or "unknown", which leaves it so

## Concurrency

```python
@dataclass(frozen=True, slots=True)
class Concurrency:
    total: int | None = None
    group: int | None = None  # at most this many jobs of one group at once: one customer's backlog holds back no other
```

How many jobs of a queue run at once: in all, across every worker of the store, and in each group.

## Backoff

```python
@dataclass(frozen=True, slots=True)
class Backoff:
    initial: Duration
    max: Duration
```

The wait before a retry: initial, doubling each time up to max, a tenth longer or shorter at random.

## LastRun

```python
@dataclass(frozen=True, slots=True)
class LastRun:
    started_at: datetime
    ended_at: datetime
```

When the last run a handler finished started and ended.

## Job

```python
@dataclass(frozen=True, slots=True)
class Job[T]:
    id: str | None
    value: T
    state: JobState
    at: datetime  # when it runs next; for one done or failed, when its last run was for; for one blocked, when its wait is over, the end of 9999 without a timeout; for one unknown, when its check is asked again
    attempt: int  # its attempts, a running one included
    ahead: int  # the jobs that run before a waiting one, exactly up to 10,000
    progress: Any  # what its handler last reported of a running job
    error: str | None  # why its last run failed
    group: str | None
    repeat: str | None  # a repeating job's repeat as it keeps it: '@every 30s +6178ms', '10 3 * * * Europe/Berlin'
    last_run: LastRun | None
    last_success: LastRun | None = None  # the last run of a schedule, or of a job that repeats, that went well, however many failed since
    result: Any = None  # what a done job answered with ``run.done(result)``, or its check or ``settle`` said; kept an hour unless the queue says
    waits_for: str | None = None  # the name of the answer a blocked job waits for
    expires_at: datetime | None = None  # when it leaves its queue unless written again: its ttl's end, or its expires_at
    ahead_at_least: bool = False  # counting ``ahead`` stopped at 10,000, more being there: past it ``ahead`` is 10,000, never an estimate
```

A job as its queue holds it.

## JobCounts

```python
@dataclass(frozen=True, slots=True)
class JobCounts:
    scheduled: int  # due later
    waiting: int  # due, and no handler runs it yet
    running: int
    failed: int  # kept for the queue's keep
    blocked: int = 0  # waiting for an answer
    unknown: int = 0  # ended without an answer, and not settled yet
```

How many jobs a queue holds in each state, from one snapshot; a done job has left it.

## PastRun

```python
@dataclass(frozen=True, slots=True)
class PastRun:
    id: str | None  # the job's id; a schedule's is its name
    at: datetime  # when it was due
    attempt: int  # its number among its job's attempts, the first being 1
    started_at: datetime
    ended_at: datetime | None  # None while it runs; for one whose process died, up to half a minute after
    outcome: RunOutcome
    error: str | None
    result: Any  # what ``run.done(result)`` answered
```

One run of a job, as its queue or its schedule keeps it.

## Failed

```python
@dataclass(frozen=True, slots=True)
class Failed[T]:
    id: str | None  # the job's id, None for one added without
    queue: str  # the queue it failed in: one queue may take the failures of many
    value: T
    error: str  # why its last run failed
    attempts: int  # the attempts it had
```

What a ``failed_to`` queue's job says of the job that failed for good.

## WaitingError

```python
class WaitingError(BaseException):
    answer: str  # the name of the answer the job waits for
```

Ends the run that waits for an answer, ``run.wait_for``'s: the job starts again once the answer comes.

It is no Exception, so that a handler's ``except Exception`` lets it
through, as it does a task's cancel. A bare ``except:`` must raise it again:
a run that catches it and goes on has failed its attempt.

## Outcome

```python
class Outcome:
    ...
```

How a run ends, made by run.done, run.retry, run.snooze or run.fail: its handler returns it.

## Run

```python
class Run:
    ...
```

This call on a job: what it is, its steps and progress, and the answers its handler returns.

A cancel that takes the job while it runs cancels its handler's task; so
does its timeout, after which ``stopped`` is True.

### Run.stopped

```python
@property
def stopped() -> bool: ...
```

Whether the run passed its timeout or a cancel took its job: the handler should stop too.

### Run.step

```python
async def step[R](name: str, fn: Callable[[], Awaitable[R] | R]) -> R: ...
```

Runs fn once in the job's run and keeps its answer, as JSON, across the job's attempts.

The attempt after a retry, a lost worker or a restart gets the answer
back without running fn again. A step whose attempt ends before its
answer is kept runs again, so what fn does outside the store should
bear doing twice. A name is the step's within its job, numbered in a
loop: "model:1", "tool:1".

### Run.set_progress

```python
def set_progress(progress: Any) -> None: ...
```

Shows how far the job got, any JSON within 4 KiB: the latest goes, ten a second at most.

### Run.wait_for

```python
@overload
async def wait_for[R](
    name: str,
    of: type[R],
    *,
    timeout: Duration | None = None,
) -> R | None: ...
@overload
async def wait_for(
    name: str,
    of: None = None,
    *,
    timeout: Duration | None = None,
) -> Any: ...
async def wait_for(
    name: str,
    of: Any = None,
    *,
    timeout: Duration | None = None,
) -> Any: ...
```

The answer ``queue.answer`` gave the job under name, or None once timeout passed without one.

While there is neither, the run ends here with a WaitingError, which
``except Exception`` lets through: nothing is held and no attempt
counted, and the job starts again from its beginning when the answer
comes or the wait is over, its steps kept. So what comes before the
wait runs twice unless it is a step:

    decision = await run.wait_for("approval", Decision, timeout="7d")
    if decision is None or not decision.approved:
        return  # refused, or nobody answered in a week

The timeout counts from the first time the job came to this wait;
without one it waits for as long as it takes. An answer that came
before the wait is given at once.

### Run.done

```python
def done(result: Any = None) -> Outcome: ...
```

Ends the job done with what came of it, JSON within 1 MiB: return it.

``get``, a watch and a list of done jobs show it as the job's
``result``. A job with an id is kept with its result for an hour, or as
long as the queue's keep_done or dedupe says. One without an id is gone
at once.

### Run.retry

```python
def retry(when: Duration | datetime | None = None) -> Outcome: ...
```

Runs the job again after its backoff, or at the time given, the run counted as an attempt: return it.

### Run.snooze

```python
def snooze(when: Duration | datetime) -> Outcome: ...
```

Runs the job again at the time given, the run not counted: return it.

### Run.fail

```python
def fail(reason: str | BaseException) -> Outcome: ...
```

Fails the job for good now, its reason kept as its error: return it.

## Quiet

```python
@dataclass(frozen=True, slots=True)
class Quiet:
    from_: str
    to: str
    time_zone: str
```

Hours in which a job does not run: two wall-clock times of a day in a time zone.

``tinystore.Quiet(from_="23:00", to="07:00", time_zone="Europe/Moscow")``; a
``from_`` after ``to`` wraps midnight. A time the store gives a job inside
them, a retry's or a repeat's too, becomes their end. The same two, or a zone
no one has, is InvalidError.

## Gathered

```python
@dataclass(frozen=True, slots=True)
class Gathered:
    added: bool
    count: int
    at: datetime
```

What a gather did: whether it started the job, the items it holds now, and when it is due.

``count`` is 0 when a done job its dedupe holds keeps the id, and nothing was gathered.

## Dedupe

```python
@dataclass(frozen=True, slots=True)
class Dedupe:
    calendar: Calendar
    time_zone: str
```

Holds a done job's id until the local day, week or month it was done in ends, in its zone.

``dedupe=tinystore.Dedupe(calendar="day", time_zone="Europe/Moscow")``; a
span, ``dedupe="10m"``, holds it that long from when it was done instead.

## TxQueue

```python
@noted
class TxQueue[T]:
    name: str
```

A queue's calls that a transaction of its database takes too, from ``tx.with_(queue)``.

There a job it adds is there only if the transaction commits, and the
queue's workers find it once it has, and ``get`` sees what the transaction
wrote. A worker, a watch and a page work outside.

### TxQueue.add

```python
async def add(
    value: T,
    *,
    id: str | None = None,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> bool: ...
```

Adds a job unless its id is taken, and says whether it added one.

An id is taken by a job scheduled, waiting or running, or done while
the queue's dedupe keeps it; a job failed for good holds no id, and the
new job takes its place. It returns once the job is on disk; a job
without an id is always added.

### TxQueue.set

```python
async def set(
    id: str,
    value: T,
    *,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> None: ...
```

Makes the id's job this value at this time, whatever it was.

One waiting is made new, a failed one starts again, and a running one
runs once more after this run, with this value.

### TxQueue.update

```python
async def update(
    id: str,
    value: T,
    *,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> bool: ...
```

Changes the id's job when it is not running, its old value's steps dropped, and says whether it did.

### TxQueue.upsert

```python
async def upsert(
    id: str,
    value: T,
    *,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> bool: ...
```

Adds the job under id when it is free, or brings the one there to this call.

Its value, group, repeat and options of its own are written where they
differ, its time, attempts and steps kept. A changed value drops the
steps kept for the old one; a changed repeat moves a job not yet due to
the repeat's next time. It says whether it added or changed anything:
a job that already was so is not written, so it is cheap to call on
every request. ``at`` and ``delay`` count only when it adds.

    changed = await polls.upsert(f"group:{g}", Poll(group=g), every="3m")

### TxQueue.gather

```python
async def gather(
    id: str,
    items: T,
    *,
    settle: Duration,
    max: Duration | None = None,
    group: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> Gathered: ...
```

Gathers items, a list, into the job under id, which runs settle after the last gather.

A job scheduled or waiting takes them after its own, in the order they
came, and is due settle after this gather, never later than max after
the gather that started it. With no job there it adds one of these
items; a running one runs on with what it read, and its next run takes
only what is gathered meanwhile, at its settle time, once it ends well; a
retry takes both, and a failure for good leaves the gathered ones a job of
their own. A done job its dedupe holds keeps the id, count 0; a failed one
gives it up, as to
add. A value that is no list, there or here, or a job that repeats, is
InvalidError:

    batch = store.queue("notify-batch", list[Notice])
    gathered = await batch.gather("grades:7", [Notice(course=1)], settle="5m", max="1h")

### TxQueue.cancel

```python
async def cancel(id: Job[T] | str) -> bool: ...
```

Takes a job, whatever its state, and says whether it was there.

It takes the job under an id, or a job a list gave: by its id, or for
one without, by the row it was listed from. A job retried, run again
for its repeat or cancelled since is in no row, and its cancel takes
nothing, never another job. A running one's handler task is cancelled,
and what it returns then settles nothing; a repeating one stops:

    async for job in emails.all(state="scheduled"):
        if job.value.to == bounced:
            await emails.cancel(job)

### TxQueue.answer

```python
async def answer(id: str, name: str, answer: Any) -> bool: ...
```

Gives the job under id the answer name, any JSON, which its run waits for with ``run.wait_for``.

A job that waits for it starts again at once, and one that has not come
to its wait yet finds it there. The first answer counts: it says
whether this one did, and not one before it or the end of the wait. A
job that is gone, done or failed, is NotFoundError:

    await refunds.answer("refund:41", "approval", Decision(approved=True))

### TxQueue.settle

```python
async def settle(id: str, found: FoundDone | Literal['not-done']) -> bool: ...
```

Settles the job under id whose state is unknown, as somebody who looked says, and says whether it did.

``{"done": 42}`` is done with this result; "not-done" runs the job
again, or fails it for good with no attempt left. It is False for a job
that is not unknown, one settled meanwhile among them.

### TxQueue.get

```python
async def get(id: str) -> Job[T] | None: ...
```

Where the job under id is; None for an id with no job.

## Queue

```python
class Queue[T](TxQueue[T]):
    ...
```

A queue of jobs of one type, run in the order of their time: open it with ``store.queue(name, type)``.

### Queue.add

```python
async def add(
    value: T,
    *,
    id: str | None = None,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> bool: ...
```

Adds a job unless its id is taken, and says whether it added one.

An id is taken by a job scheduled, waiting or running, or done while
the queue's dedupe keeps it; a job failed for good holds no id, and the
new job takes its place. It returns once the job is on disk; a job
without an id is always added.

### Queue.set

```python
async def set(
    id: str,
    value: T,
    *,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> None: ...
```

Makes the id's job this value at this time, whatever it was.

One waiting is made new, a failed one starts again, and a running one
runs once more after this run, with this value.

### Queue.update

```python
async def update(
    id: str,
    value: T,
    *,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> bool: ...
```

Changes the id's job when it is not running, its old value's steps dropped, and says whether it did.

### Queue.upsert

```python
async def upsert(
    id: str,
    value: T,
    *,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> bool: ...
```

Adds the job under id when it is free, or brings the one there to this call.

Its value, group, repeat and options of its own are written where they
differ, its time, attempts and steps kept. A changed value drops the
steps kept for the old one; a changed repeat moves a job not yet due to
the repeat's next time. It says whether it added or changed anything:
a job that already was so is not written, so it is cheap to call on
every request. ``at`` and ``delay`` count only when it adds.

    changed = await polls.upsert(f"group:{g}", Poll(group=g), every="3m")

### Queue.gather

```python
async def gather(
    id: str,
    items: T,
    *,
    settle: Duration,
    max: Duration | None = None,
    group: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> Gathered: ...
```

Gathers items, a list, into the job under id, which runs settle after the last gather.

A job scheduled or waiting takes them after its own, in the order they
came, and is due settle after this gather, never later than max after
the gather that started it. With no job there it adds one of these
items; a running one runs on with what it read, and its next run takes
only what is gathered meanwhile, at its settle time, once it ends well; a
retry takes both, and a failure for good leaves the gathered ones a job of
their own. A done job its dedupe holds keeps the id, count 0; a failed one
gives it up, as to
add. A value that is no list, there or here, or a job that repeats, is
InvalidError:

    batch = store.queue("notify-batch", list[Notice])
    gathered = await batch.gather("grades:7", [Notice(course=1)], settle="5m", max="1h")

### Queue.cancel

```python
async def cancel(id: Job[T] | str) -> bool: ...
```

Takes a job, whatever its state, and says whether it was there.

It takes the job under an id, or a job a list gave: by its id, or for
one without, by the row it was listed from. A job retried, run again
for its repeat or cancelled since is in no row, and its cancel takes
nothing, never another job. A running one's handler task is cancelled,
and what it returns then settles nothing; a repeating one stops:

    async for job in emails.all(state="scheduled"):
        if job.value.to == bounced:
            await emails.cancel(job)

### Queue.answer

```python
async def answer(id: str, name: str, answer: Any) -> bool: ...
```

Gives the job under id the answer name, any JSON, which its run waits for with ``run.wait_for``.

A job that waits for it starts again at once, and one that has not come
to its wait yet finds it there. The first answer counts: it says
whether this one did, and not one before it or the end of the wait. A
job that is gone, done or failed, is NotFoundError:

    await refunds.answer("refund:41", "approval", Decision(approved=True))

### Queue.settle

```python
async def settle(id: str, found: FoundDone | Literal['not-done']) -> bool: ...
```

Settles the job under id whose state is unknown, as somebody who looked says, and says whether it did.

``{"done": 42}`` is done with this result; "not-done" runs the job
again, or fails it for good with no attempt left. It is False for a job
that is not unknown, one settled meanwhile among them.

### Queue.get

```python
async def get(id: str) -> Job[T] | None: ...
```

Where the job under id is; None for an id with no job.

### Queue.adding

```python
def adding(
    value: T,
    *,
    id: str | None = None,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> Adding: ...
```

A job's add for a batch of the database the queue was opened from.

``db.batch`` writes it with the batch's statements, so the job commits
with the rows or not at all, and shares the commit with every other
write of the file, where ``db.tx`` holds the writer and pays a sync of
its own. It adds as ``add`` does, unless its id is taken: its ``Done``
in the batch's answer changed 1 job, or 0.

    await db.batch([sql("update notes set body = ? where id = ?", body, id), indexing.adding(Index(id))])

### Queue.runs

```python
async def runs(
    *,
    id: str | None = None,
    limit: int | None = None,
    after: str | None = None,
) -> Page[PastRun]: ...
```

The runs the queue's jobs made, or those of the job under id alone, the last started first.

When each started and ended, how, and why it failed, one whose process
died among them. A queue opened without ``keep_runs`` keeps none.

### Queue.counts

```python
async def counts() -> JobCounts: ...
```

How many jobs the queue holds in each state, from one snapshot; it reads no value.

### Queue.watch

```python
async def watch(id: str) -> AsyncIterator[Job[T]]: ...
```

The job under id as it is, then again each time it changes; it ends with the job.

Done, failed, or cancelled, a state only a watcher sees, end it. An id
with no job yields nothing. A watch whose connection is lost watches
again on the next; a job that ended meanwhile ends it without its last
state.

### Queue.list

```python
async def list(
    *,
    prefix: str | None = None,
    state: ListedState | None = None,
    after: str | None = None,
    limit: int | None = None,
) -> Page[Job[T]]: ...
```

A page of the queue's jobs: with no prefix every job, those with ids by id,
then those without as they run, then those without that failed.

### Queue.all

```python
def all(
    *,
    prefix: str | None = None,
    state: ListedState | None = None,
    limit: int | None = None,
) -> AsyncIterator[Job[T]]: ...
```

Every job the options name, a page at a time, holding nothing between pages.

A job whose value no longer reads is a CorruptError in its place,
naming it, and iterating the same walk again goes on past it.

### Queue.work

```python
@overload
def work(
    handler: Callable[[T, Run], Awaitable[Outcome | None]] | Callable[[T, SyncRun], Outcome | None],
    *,
    concurrency: int | None = None,
    check: Callable[[T, Run], Awaitable[Found]] | Callable[[T, SyncRun], Found] | Callable[[T], Awaitable[Found]] | Callable[[T], Found] | Literal['unknown'] | None = None,
) -> Worker: ...
@overload
def work(
    handler: Callable[[T], Awaitable[Outcome | None]] | Callable[[T], Outcome | None],
    *,
    concurrency: int | None = None,
    check: Callable[[T, Run], Awaitable[Found]] | Callable[[T, SyncRun], Found] | Callable[[T], Awaitable[Found]] | Callable[[T], Found] | Literal['unknown'] | None = None,
) -> Worker: ...
def work(
    handler: Callable[..., Any],
    *,
    concurrency: int | None = None,
    check: Callable[..., Any] | Literal['unknown'] | None = None,
) -> Worker: ...
```

Runs handler on each job as it falls due, and returns the running worker at once.

A plain function runs in a thread, so that one that blocks holds up
neither the loop nor another handler. Its ``run`` is that of
``tinystore.sync``: ``run.step(...)`` without await. Nothing stops a
thread, so a long one looks at ``run.stopped``: past its timeout, or
once a cancel took its job, the next call of the store it makes is
CallCancelledError, and ten seconds later the worker waits for it no
more:

    def refresh(account: int, run: tinystore.sync.Run) -> None:
        profile = run.step("fetch", lambda: requests.get(url_of(account)).json())
        Account.objects.filter(id=account).update(profile=profile)

    syncs.work(refresh, concurrency=4)

A handler that has no use for its run leaves the parameter out, and so
may a check: ``def refresh(account: int) -> None``. A second parameter
with a default, as in ``lambda account, url=url: ...``, keeps its
default, unless its name is ``run``.

As many run at once as the queue's concurrency lets, one when it sets
none, or concurrency under it. Stop it at shutdown, as store.close()
does. A worker whose connection is lost reaches the store again, the
jobs it held running again as a dead worker's would.

For work a second call would do twice, a payment or a message, give it
a ``check``, which gets what the handler gets: it is asked before a job
whose last run ended without an answer, by an error or a process that
died, runs again, and past its last attempt too. "unknown" in its
place, for a remote that cannot be asked, leaves such a job unknown
until ``settle``. Give every worker of the queue the same:

    async def check(course: Course, run: tinystore.Run) -> tinystore.Found:
        found = await remote.find(course.name)
        return {"done": found.id} if found else "not-done"

    courses.work(create, check=check)

### Queue.run_due

```python
@overload
async def run_due(
    handler: Callable[[T, Run], Awaitable[Outcome | None]] | Callable[[T, SyncRun], Outcome | None],
    *,
    concurrency: int | None = None,
    check: Callable[[T, Run], Awaitable[Found]] | Callable[[T, SyncRun], Found] | Callable[[T], Awaitable[Found]] | Callable[[T], Found] | Literal['unknown'] | None = None,
) -> int: ...
@overload
async def run_due(
    handler: Callable[[T], Awaitable[Outcome | None]] | Callable[[T], Outcome | None],
    *,
    concurrency: int | None = None,
    check: Callable[[T, Run], Awaitable[Found]] | Callable[[T, SyncRun], Found] | Callable[[T], Awaitable[Found]] | Callable[[T], Found] | Literal['unknown'] | None = None,
) -> int: ...
async def run_due(
    handler: Callable[..., Any],
    *,
    concurrency: int | None = None,
    check: Callable[..., Any] | Literal['unknown'] | None = None,
) -> int: ...
```

Runs what is due when it starts and what falls due meanwhile, then says how many jobs ran.

It never waits for a later job. Tests, scripts and commands use it. A
plain handler runs in a thread, as one of ``work`` does.

## Adding

```python
@dataclass(frozen=True, slots=True)
class Adding:
    queue: str  # the queue's name
    source: Source[Any] = field(repr=False)
    call: dict[str, Any] = field(repr=False)  # the add's call but its handle
```

A job's add that a database's batch carries, from ``queue.adding``: it commits with the batch's statements.

## StoreTxQueue

```python
@noted
class StoreTxQueue[T]:
    ...
```

A queue's writes inside the store's transaction, from ``tx.with_(queue)`` in ``store.tx``.

Each is kept for the commit, which makes them all or none, so what one
did is known once the transaction has committed.

### StoreTxQueue.add

```python
async def add(
    value: T,
    *,
    id: str | None = None,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> None: ...
```

Adds a job unless its id is taken, with the commit.

### StoreTxQueue.set

```python
async def set(
    id: str,
    value: T,
    *,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> None: ...
```

Makes the id's job this value at this time, whatever it was, with the commit.

### StoreTxQueue.update

```python
async def update(
    id: str,
    value: T,
    *,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> None: ...
```

Changes the id's job when it is not running, its old value's steps dropped, with the commit.

### StoreTxQueue.upsert

```python
async def upsert(
    id: str,
    value: T,
    *,
    at: datetime | None = None,
    delay: Duration | None = None,
    group: str | None = None,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    quiet: Quiet | Literal[False] | None = None,
) -> None: ...
```

Adds the job under id, or brings the one there to this call, its time kept, with the commit.

### StoreTxQueue.cancel

```python
async def cancel(id: Job[T] | str) -> None: ...
```

Takes the job under id, or a job a list gave, whatever its state, with the commit.

## Schedule

```python
class Schedule:
    name: str
```

A repeat the code owns: one repeating job under its name, and the worker that runs it.

### Schedule.run_due

```python
async def run_due() -> int: ...
```

Runs the job when it is due, as a queue's run_due does; an alert's job is its check.

### Schedule.run_now

```python
async def run_now() -> None: ...
```

Runs the job once as soon as a worker is free, its later times as they were.

Run at 03:29, a schedule of 03:30 runs again at 03:30. A run under way
is followed by one more right after it, never beside it. One whose job
a cancel took is ``NotFoundError`` until the program opens it again.

### Schedule.stop

```python
async def stop() -> None: ...
```

Stops the worker, as a worker's stop does; where an alert stands is kept.

### Schedule.cancel

```python
async def cancel() -> bool: ...
```

Removes the job until the program opens it again, and says whether it was there.

An alert forgets where it stood, and one that fires says nothing more.

### Schedule.get

```python
async def get() -> Job[None] | None: ...
```

When it runs next, how its last run went, and in last_success when one last went well.

### Schedule.runs

```python
async def runs(
    *,
    limit: int | None = None,
    after: str | None = None,
) -> Page[PastRun]: ...
```

The schedule's runs, the last started first, one whose process died among them.

A schedule opened without ``keep_runs`` keeps none.

## Notice

```python
@dataclass(frozen=True, slots=True)
class Notice:
    alert: str  # the alert's name
    firing: bool  # True when it fires, False when it cleared
    since: datetime  # when a check first found the condition: the notice that it cleared repeats it, which pairs the two
    at: datetime  # when the check that decided it began
```

What an alert's job says: that its condition has held long enough, or that it no longer holds.

## AlertStatus

```python
@dataclass(frozen=True, slots=True)
class AlertStatus:
    state: AlertState
    since: datetime | None  # when a check first found the condition that holds now
    checked_at: datetime | None  # when the last check began, one that failed among them
    next: datetime  # when the next check is due
    error: str | None  # why the last check failed, when it did: the state is of the check before it
```

Where an alert stands, as its last check left it.

## Alert

```python
class Alert:
    name: str
```

A condition the program checks on a repeat, and the worker that checks it.

### Alert.run_due

```python
async def run_due() -> int: ...
```

Runs the job when it is due, as a queue's run_due does; an alert's job is its check.

### Alert.run_now

```python
async def run_now() -> None: ...
```

Runs the job once as soon as a worker is free, its later times as they were.

Run at 03:29, a schedule of 03:30 runs again at 03:30. A run under way
is followed by one more right after it, never beside it. One whose job
a cancel took is ``NotFoundError`` until the program opens it again.

### Alert.stop

```python
async def stop() -> None: ...
```

Stops the worker, as a worker's stop does; where an alert stands is kept.

### Alert.cancel

```python
async def cancel() -> bool: ...
```

Removes the job until the program opens it again, and says whether it was there.

An alert forgets where it stood, and one that fires says nothing more.

### Alert.get

```python
async def get() -> AlertStatus | None: ...
```

Where the alert stands; None once a cancel took it.

## Worker

```python
class Worker:
    ...
```

A worker running a queue's handlers here while the store's loop claims their jobs.

### Worker.stop

```python
async def stop() -> None: ...
```

Takes no job more and waits for the handlers under way, each bounded by its timeout.

The store gives back the jobs it held for them, and ends the worker
once their answers are written.

<!-- Generated by `bun run reference` in web/ from sdk/python/src/tinystore/jobs.py. Edit the doc comments there, not this file. -->
