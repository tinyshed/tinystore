# Jobs API for Bun and Node

Every public class, function and type of the Jobs engine in `@tinyshed/tinystore`, generated from its source. The [Jobs guide](../../guides/jobs/README.md) explains how to use them, and the [Python](../python/jobs.md), [Go](../go/jobs.md) and [Rust](../rust/jobs.md) pages list the same API.

## Concurrency

```ts
interface Concurrency {
    total?: number | undefined
    /** at most this many jobs of one group at once: one customer's backlog holds back no other */
    group?: number | undefined
}
```

How many jobs of a queue run at once: in all, across every worker of the store, and in each group.

## Backoff

```ts
interface Backoff {
    initial: Duration
    max: Duration
}
```

The wait before a retry: initial, doubling each time up to max, a tenth longer or shorter at random.

## QueueOptions

```ts
interface QueueOptions<T = unknown> {
    /** runs a job gets before it fails for good, the first counted: 10 */
    attempts?: number | undefined
    /** 1s doubling up to 1h */
    backoff?: Backoff | undefined
    /** how long one run may take before its signal aborts: a minute */
    timeout?: Duration | undefined
    /** jobs running at once across every worker of the store: 8, or { total: 8, group: 2 }; one a worker unless given */
    concurrency?: number | Concurrency | undefined
    /** jobs started in any span: '30/s' */
    rate?: Rate | undefined
    /** jobs of each group started in any span, beside rate: '2/s', each account's own limit; it lives in memory */
    groupRate?: Rate | undefined
    /** how long a done job's id stays taken, so that an add of it adds nothing: '10m', or { calendar: 'day', timeZone } */
    dedupe?: Dedupe | undefined
    /** how long a failed job stays, to be found and started again: a week; '0s' not at all */
    keep?: Duration | undefined
    /** jobs that may wait; an add past it is LimitError: ten million */
    maxWaiting?: number | undefined
    /** hours in which the queue's jobs do not run: a time inside them, a retry's or a repeat's too, becomes their end */
    quiet?: Quiet | undefined
    /**
     * the queue a job that failed for good is added to, in the commit that fails it and whichever way it
     * failed, a run whose process died too: another queue of the same store or database, `queue<Failed<Import>>(…)`
     */
    failedTo?: Queue<Failed<T>> | undefined
    /**
     * how long a done job with an id is kept to be read, with its result; it holds no id, as dedupe does.
     * Without either, an hour for a job with a result, and not at all for one without; '0s' keeps neither
     */
    keepDone?: Duration | undefined
    /** keeps each run of the queue's jobs this long, for `queue.runs`: `{ keep: '90d' }`; not at all unless given */
    runs?: KeepRuns | undefined
}
```

## KeepRuns

```ts
interface KeepRuns {
    keep: Duration
}
```

How long each run is kept, which `runs` then reads.

## Failed

```ts
interface Failed<T> {
    /** the job's id, null for one added without */
    id: string | null
    /** the queue it failed in: one queue may take the failures of many */
    queue: string
    value: T
    /** why its last run failed */
    error: string
    /** the attempts it had */
    attempts: number
}
```

What a `failedTo` queue's job says of the job that failed for good.

## Quiet

```ts
interface Quiet {
    from: string
    to: string
    timeZone: string
}
```

Hours in which a job does not run, two wall-clock times of a day in a time
zone: `{ from: '23:00', to: '07:00', timeZone: 'Europe/Moscow' }`. A from
after to wraps midnight; the same two, or a zone no one has, is InvalidError.

## Dedupe

```ts
type Dedupe = Duration | {
    calendar: Calendar
    timeZone: string
}
```

How long a done job holds its id: a span from when it was done, '10m', or
until the local day, week or month it was done in ends, in its zone:
`{ calendar: 'day', timeZone: 'Europe/Moscow' }`.

## JobOptions

```ts
interface JobOptions {
    /** runs at this time, one past now; not beside delay */
    at?: Time | undefined
    /** runs this long from now */
    delay?: Duration | undefined
    /** the group whose running jobs the queue's concurrency.group bounds */
    group?: string | undefined
    /** repeats every span, each id at a phase of its own within it; needs an id */
    every?: Duration | undefined
    /** repeats by five cron fields, or @daily and its kind, on timeZone's wall clock; needs an id */
    cron?: string | undefined
    /** an IANA name, 'UTC' among them, which a cron needs: one given as undefined is InvalidError, never UTC */
    timeZone?: string | undefined
    /** how long this job holds its id once done, in the place of its queue's dedupe */
    dedupe?: Dedupe | undefined
    /** how long this job is kept once it failed for good, in the place of its queue's: '0s' not at all */
    keep?: Duration | undefined
    /** it leaves its queue this long after its last write unless written again: an upsert, a set or an update renews it */
    ttl?: Duration | undefined
    /** it leaves its queue at this time; not beside ttl */
    expiresAt?: Time | undefined
    /** this job's own hours in which it does not run, in the place of its queue's; false: no hours hold it */
    quiet?: Quiet | false | undefined
}
```

A job's time, group, repeat and options of its own, as an add, a set and an update take them.

## AddOptions

```ts
interface AddOptions extends JobOptions {
    /** the job's id, 1 to 1024 bytes: what finds it again, and adds it once */
    id?: string | undefined
}
```

## GatherOptions

```ts
interface GatherOptions {
    /** the job runs this long after the last gather under its id */
    settle: Duration
    /** and never later than this long after the gather that started its list */
    max?: Duration | undefined
    /** the group whose running jobs the queue's concurrency.group bounds */
    group?: string | undefined
    /** how long this job holds its id once done, in the place of its queue's dedupe */
    dedupe?: Dedupe | undefined
    /** how long this job is kept once it failed for good, in the place of its queue's: '0s' not at all */
    keep?: Duration | undefined
    /** it leaves its queue this long after its last write unless written again */
    ttl?: Duration | undefined
    /** it leaves its queue at this time; not beside ttl */
    expiresAt?: Time | undefined
    /** this job's own hours in which it does not run, in the place of its queue's; false: no hours hold it */
    quiet?: Quiet | false | undefined
}
```

How a gather waits, and the options of its own a job it adds or changes takes.

## Gathered

```ts
interface Gathered {
    added: boolean
    /** 0 when a done job its dedupe holds keeps the id, and nothing was gathered */
    count: number
    at: Date
}
```

What a gather did: whether it started the job, the items it holds now, and when it is due.

## JobState

```ts
type JobState = 'scheduled' | 'waiting' | 'running' | 'blocked' | 'unknown' | 'done' | 'failed' | 'cancelled'
```

blocked: its run ended to wait for an answer, which `waitsFor` names;
unknown: its last run ended without an answer, and nobody could say yet
whether its work was done; done: while dedupe or keepDone keeps
it, or for an hour with a result;
cancelled only a watcher sees.

## Job

```ts
interface Job<T> {
    id: string | undefined
    value: T
    state: JobState
    /**
     * when it runs next; for one done or failed, when its last run was for; for one blocked, when its
     * wait is over, the end of 9999 without a timeout; for one unknown, when its check is asked again
     */
    at: Date
    /** its attempts, a running one included */
    attempt: number
    /** the jobs that run before a waiting one, exactly up to 10,000 */
    ahead: number
    /** counting `ahead` stopped at 10,000, more being there: past it `ahead` is 10,000, never an estimate */
    aheadAtLeast?: boolean
    /** what its handler last reported of a running job */
    progress: unknown
    /** why its last run failed */
    error: string | undefined
    group: string | undefined
    /** a repeating job's repeat as it keeps it: '@every 30s +6178ms', '10 3 * * * Europe/Berlin' */
    repeat: string | undefined
    /** when the last run a handler finished started and ended */
    lastRun: {
        startedAt: Date
        endedAt: Date
    } | undefined
    /** the last run of a schedule, or of a job that repeats, that went well, however many failed since */
    lastSuccess: {
        startedAt: Date
        endedAt: Date
    } | undefined
    /** what a done job answered with `run.done(result)`, or its check or `settle` said; kept an hour unless the queue says */
    result: unknown
    /** the name of the answer a blocked job waits for */
    waitsFor: string | undefined
    /** when it leaves its queue unless written again: its ttl's end, or its expiresAt */
    expiresAt: Date | undefined
}
```

A job as its queue holds it.

## ListOptions

```ts
interface ListOptions {
    /** ids that start with it, in their byte order: end it with a separator, 'chat:4:' */
    prefix?: string | undefined
    /** the jobs in this state alone; 'failed' with no prefix lists the last failed first; done ones are listed by it alone */
    state?: Exclude<JobState, 'cancelled'> | undefined
    /** where the page before ended: its next */
    after?: string | undefined
    /** jobs a page holds at most: 100, 1000 at most */
    limit?: number | undefined
}
```

## JobCounts

```ts
interface JobCounts {
    /** due later */
    scheduled: number
    /** due, and no handler runs it yet */
    waiting: number
    running: number
    /** kept for the queue's keep */
    failed: number
    /** waiting for an answer */
    blocked: number
    /** ended without an answer, and not settled yet */
    unknown: number
}
```

How many jobs a queue holds in each state, from one snapshot; a done job has left it.

## RunOutcome

```ts
type RunOutcome = 'running' | 'done' | 'failed' | 'retried' | 'snoozed' | 'blocked' | 'unknown' | 'died' | 'cancelled'
```

How a run ended; died: its process did, or its worker vanished.

## PastRun

```ts
interface PastRun {
    /** the job's id; a schedule's is its name */
    id: string | undefined
    /** when it was due */
    at: Date
    /** its number among its job's attempts, the first being 1 */
    attempt: number
    startedAt: Date
    /** undefined while it runs; for one whose process died, up to half a minute after */
    endedAt: Date | undefined
    outcome: RunOutcome
    error: string | undefined
    /** what `run.done(result)` answered */
    result: unknown
}
```

One run of a job, as its queue or its schedule keeps it.

## RunsOptions

```ts
interface RunsOptions {
    /** runs a page holds at most: 100, 1000 at most */
    limit?: number | undefined
    /** where the page before ended: its next */
    after?: string | undefined
}
```

## WorkOptions

```ts
interface WorkOptions<T = unknown> {
    /** the handlers this worker runs at once, under the queue's bound: its total, or one */
    concurrency?: number | undefined
    /**
     * Asked before a job whose last run ended without an answer runs again, a throw, a lost worker or a
     * process that died: whether its work was done all the same. 'unknown' in its place, for a remote
     * that cannot be asked, leaves such a job unknown until `settle`. Give every worker of the queue the same.
     */
    check?: Check<T> | 'unknown' | undefined
}
```

## Found

```ts
type Found = {
    done: unknown
} | 'not-done' | 'unknown'
```

What a check found of the run that ended without an answer, or a person
says to `settle`: done, with the job's result; not done, after which it
runs, or fails with no attempt left; or unknown, which leaves it so.

## Check

```ts
type Check<T> = (value: T, run: Run) => Found | Promise<Found>
```

Says whether a job's last run did its work; one that throws could not say, as 'unknown'.

## Handler

```ts
type Handler<T> = (value: T, run: Run) => unknown
```

What runs a job: it gets the job's value and its run. Returning ends the
job done, throwing runs it again after its backoff, and returning what
run.done, run.retry, run.snooze or run.fail made ends it so.

## ScheduleWhen

```ts
type ScheduleWhen = {
    every: Duration
} | {
    cron: string
    timeZone: string
}
```

When a schedule runs: every span, or by a cron on a time zone's wall clock.

## ScheduleOptions

```ts
interface ScheduleOptions {
    /** runs a time gets before it fails, the first counted: 10; the schedule goes on */
    attempts?: number | undefined
    backoff?: Backoff | undefined
    /** how long one run may take before its signal aborts: a minute */
    timeout?: Duration | undefined
    /** keeps each run this long, for `schedule.runs`: `{ keep: '90d' }`; not at all unless given */
    runs?: KeepRuns | undefined
}
```

## AlertOptions

```ts
type AlertOptions = ScheduleWhen & Omit<ScheduleOptions, 'runs'> & {
    /** how long every check finds the condition before the alert fires: the first that finds it fires without one */
    for?: Duration | undefined
    /** the queue its notices go to, `store.queue<Notice>(…)`, which may take many alerts'; one kept in a database is refused */
    notify: Queue<Notice>
    /** whether the condition holds now: one that throws, or answers no boolean, runs again and leaves the alert as it was */
    check: (run: Run) => boolean | Promise<boolean>
}
```

How an alert opens: when it is checked, as a schedule runs, by `every` or
by `cron` with its `timeZone`, for how long its condition holds before it
fires, the queue it tells and the check.

## Notice

```ts
interface Notice {
    /** the alert's name */
    alert: string
    /** true when it fires, false when it cleared */
    firing: boolean
    /** when a check first found the condition, '2026-12-22T14:05:00.012Z': the notice that it cleared repeats it, which pairs the two */
    since: string
    /** when the check that decided it began */
    at: string
}
```

What an alert's job says: that its condition has held long enough, or that it no longer holds.

## AlertState

```ts
type AlertState = 'clear' | 'pending' | 'firing'
```

clear when the last check found nothing; pending while the condition has not held for long enough

## AlertStatus

```ts
interface AlertStatus {
    state: AlertState
    /** when a check first found the condition that holds now */
    since?: Date | undefined
    /** when the last check began, one that failed among them */
    checkedAt?: Date | undefined
    /** when the next check is due */
    next: Date
    /** why the last check failed, when it did: the state is of the check before it */
    error?: string | undefined
}
```

Where an alert stands, as its last check left it.

## WaitingError

```ts
class WaitingError extends Error {
    readonly fix: string
    readonly reason: string
    readonly answer: string
}
```

Ends the run that waits for an answer, `run.waitFor`'s: the job starts again
once the answer comes. A catch-all in a handler must let it through, and a
run that catches it and goes on has failed its attempt:

    catch (err) {
      if (err instanceof WaitingError) throw err
      …
    }

## Answer

```ts
class Answer {}
```

How a run ends, made by run.done, run.retry, run.snooze or run.fail: its handler returns it.

### Answer.toString

```ts
toString(): string
```

## Run

```ts
class Run {
    readonly id: string | undefined
    readonly at: Date
    readonly attempt: number
    readonly lastAttempt: boolean
    readonly group: string | undefined
    readonly signal: AbortSignal
}
```

This call on a job: what it is, its signal, its steps and progress, and the answers its handler returns.

### Run.step

```ts
step<R>(name: string, fn: () => R | Promise<R>): Promise<R>
```

Runs fn once in the job's run and keeps its answer, as JSON, across the
job's attempts: the attempt after a retry, a lost worker or a restart
gets the answer back without running fn again. A step whose attempt
ends before its answer is kept runs again, so what fn does outside the
store should bear doing twice. A name is the step's within its job,
numbered in a loop: 'model:1', 'tool:1'.

    const found = await run.step('search', () => search(question.text))

### Run.setProgress

```ts
setProgress(progress: unknown): void
```

Shows how far the job got, any JSON within 4 KiB, to get: the latest
goes, ten a second at most, and nothing waits for the server.

### Run.waitFor

```ts
waitFor<R>(name: string, options?: {
        timeout?: Duration | undefined
    }): Promise<R | undefined>
```

The answer `queue.answer` gave the job under `name`, or undefined once
`timeout` passed without one. While there is neither, the run ends here
with a WaitingError, which a catch-all must let through: nothing is held
and no attempt counted, and the job starts again from its beginning when
the answer comes or the wait is over, its steps kept. So what comes
before the wait runs twice unless it is a step.

    const ok = await run.waitFor<Decision>('approval', { timeout: '7d' })
    if (!ok?.approved) return // refused, or nobody answered in a week

The timeout counts from the first time the job came to this wait; without
one it waits for as long as it takes. An answer that came before the
wait is given at once.

### Run.done

```ts
done(result?: unknown): Answer
```

Ends the job done with what came of it, JSON within 1 MiB, which `get`,
a watch and a list of done jobs show as its `result`: return it. A job
with an id is kept with its result for an hour, or as long as the
queue's `keepDone` or `dedupe` says. One without an id is gone at once.

    return run.done({ rows: 812 })

### Run.retry

```ts
retry(when?: Duration | Date): Answer
```

Runs the job again after its backoff, or at the time given, the run counted as an attempt: return it.

### Run.snooze

```ts
snooze(when: Duration | Date): Answer
```

Runs the job again at the time given, the run not counted: return it.

### Run.fail

```ts
fail(reason: string | Error): Answer
```

Fails the job for good now, its reason kept as its error: return it.

## TxQueue

```ts
class TxQueue<T> {
    readonly name: string
}
```

The calls of a queue that a database's transaction takes in, from
`tx.with(queue)`: a job it adds is there only if the transaction commits,
and the queue's workers find it once it has. A `Queue` has them too; its
worker, its watch and its pages work outside a transaction.

### TxQueue.add

```ts
add(value: T, options?: AddOptions): Promise<boolean>
```

Adds a job unless its id is taken: by a job scheduled, waiting or
running, or done while the queue's dedupe keeps it. A job failed for
good holds no id: the new job takes its place. It returns once the job
is on disk, and says whether it added one; a job without an id is
always added.

    await reminders.add({ userId: 42, text: 'Call mom' }, { delay: '1h' })

### TxQueue.set

```ts
set(id: string, value: T, options?: JobOptions): Promise<void>
```

Makes the id's job this value at this time, whatever it was: one waiting
is made new, a failed one starts again, and a running one runs once more
after this run, with this value.

    await checks.set(`check:${check.id}`, check, { delay: '25h' })

### TxQueue.update

```ts
update(id: string, value: T, options?: JobOptions): Promise<boolean>
```

Changes the id's job when it is not running: its value, the steps kept
for the old one dropped with it, and its time, group or repeat when the
options give them. It says whether it did: a job that runs, is done or
failed, or never was answers false.

### TxQueue.upsert

```ts
upsert(id: string, value: T, options?: JobOptions): Promise<boolean>
```

Adds the job under `id` when it is free, as `add` does, or brings the
one there to this call: its value, group, repeat and options of its own
where they differ, its time, attempts and steps as they were. A changed
value drops the steps kept for the old one; a changed repeat moves a job
not yet due to the repeat's next time. It says whether it added or
changed anything: a job that already was so is not written, so it is
cheap to call on every request. `at` and `delay` count only when it adds.

    const changed = await polls.upsert(`group:${g}`, { group: g }, { every: '3m' })

### TxQueue.gather

```ts
gather<I>(this: TxQueue<I[]>, id: string, items: I[], options: GatherOptions): Promise<Gathered>
```

Gathers items into the job under id, whose value is a list: a job
scheduled or waiting takes them after its own, in the order they came,
and is due settle after this gather, never later than max after the
gather that started it. With no job there it adds one of these items;
a running one runs on with what it read, and its next run takes only
what is gathered meanwhile, at its settle time, once it ends well; a
retry takes both, and a failure for good leaves the gathered ones a job
of their own. A done job its dedupe holds keeps the id, count 0; a
failed one gives it up, as to add. A
value that is no list, there or here, or a job that repeats, is
InvalidError. It compiles only for a queue whose value is a list.

    const batch = store.queue<Notice[]>('notify-batch')
    const { added, count, at } = await batch.gather('grades:7', [{ course: 1 }], { settle: '5m', max: '1h' })

### TxQueue.cancel

```ts
cancel(job: Job<T> | string): Promise<boolean>
```

Takes a job, whatever its state, and says whether it was there: the job
under an id, or a job a list gave, by its id or, for one without, by the
row it was listed from. A job retried, run again for its repeat or
cancelled since is in no row, and its cancel takes nothing, never another
job. A running one's handler sees its signal abort, and what it returns
then settles nothing; a repeating one stops.

    for await (const job of emails.all({ state: 'scheduled' })) if (job.value.to === bounced) await emails.cancel(job)

### TxQueue.answer

```ts
answer(id: string, name: string, answer: unknown): Promise<boolean>
```

Gives the job under id the answer `name`, any JSON, which its run waits
for with `run.waitFor`: a job that waits for it starts again at once, and
one that has not come to its wait yet finds it there. The first answer
counts: it says whether this one did, and not one before it or the end
of the wait. A job that is gone, done or failed, is NotFoundError.

    await refunds.answer('refund:41', 'approval', { approved: true })

### TxQueue.settle

```ts
settle(id: string, found: Exclude<Found, 'unknown'>): Promise<boolean>
```

Settles the job under id whose state is unknown, as somebody who looked
says: `{ done: 42 }`, done with this result, or 'not-done', after which it
runs again, or fails for good with no attempt left. It says whether it
did: false for a job that is not unknown, one settled meanwhile among them.

### TxQueue.get

```ts
get(id: string): Promise<Job<T> | undefined>
```

Where the job under id is: scheduled, waiting and how many jobs are
ahead of it, running and its progress, failed and why, or done while
it is kept; undefined for an id with no job.

## Queue

```ts
class Queue<T> extends TxQueue<T> {}
```

A queue of jobs of one type, run in the order of their time: open it with `store.queue(name)`.

### Queue.add

```ts
add(value: T, options?: AddOptions): Promise<boolean>
```

Adds a job unless its id is taken: by a job scheduled, waiting or
running, or done while the queue's dedupe keeps it. A job failed for
good holds no id: the new job takes its place. It returns once the job
is on disk, and says whether it added one; a job without an id is
always added.

    await reminders.add({ userId: 42, text: 'Call mom' }, { delay: '1h' })

### Queue.set

```ts
set(id: string, value: T, options?: JobOptions): Promise<void>
```

Makes the id's job this value at this time, whatever it was: one waiting
is made new, a failed one starts again, and a running one runs once more
after this run, with this value.

    await checks.set(`check:${check.id}`, check, { delay: '25h' })

### Queue.update

```ts
update(id: string, value: T, options?: JobOptions): Promise<boolean>
```

Changes the id's job when it is not running: its value, the steps kept
for the old one dropped with it, and its time, group or repeat when the
options give them. It says whether it did: a job that runs, is done or
failed, or never was answers false.

### Queue.upsert

```ts
upsert(id: string, value: T, options?: JobOptions): Promise<boolean>
```

Adds the job under `id` when it is free, as `add` does, or brings the
one there to this call: its value, group, repeat and options of its own
where they differ, its time, attempts and steps as they were. A changed
value drops the steps kept for the old one; a changed repeat moves a job
not yet due to the repeat's next time. It says whether it added or
changed anything: a job that already was so is not written, so it is
cheap to call on every request. `at` and `delay` count only when it adds.

    const changed = await polls.upsert(`group:${g}`, { group: g }, { every: '3m' })

### Queue.gather

```ts
gather<I>(this: TxQueue<I[]>, id: string, items: I[], options: GatherOptions): Promise<Gathered>
```

Gathers items into the job under id, whose value is a list: a job
scheduled or waiting takes them after its own, in the order they came,
and is due settle after this gather, never later than max after the
gather that started it. With no job there it adds one of these items;
a running one runs on with what it read, and its next run takes only
what is gathered meanwhile, at its settle time, once it ends well; a
retry takes both, and a failure for good leaves the gathered ones a job
of their own. A done job its dedupe holds keeps the id, count 0; a
failed one gives it up, as to add. A
value that is no list, there or here, or a job that repeats, is
InvalidError. It compiles only for a queue whose value is a list.

    const batch = store.queue<Notice[]>('notify-batch')
    const { added, count, at } = await batch.gather('grades:7', [{ course: 1 }], { settle: '5m', max: '1h' })

### Queue.cancel

```ts
cancel(job: Job<T> | string): Promise<boolean>
```

Takes a job, whatever its state, and says whether it was there: the job
under an id, or a job a list gave, by its id or, for one without, by the
row it was listed from. A job retried, run again for its repeat or
cancelled since is in no row, and its cancel takes nothing, never another
job. A running one's handler sees its signal abort, and what it returns
then settles nothing; a repeating one stops.

    for await (const job of emails.all({ state: 'scheduled' })) if (job.value.to === bounced) await emails.cancel(job)

### Queue.answer

```ts
answer(id: string, name: string, answer: unknown): Promise<boolean>
```

Gives the job under id the answer `name`, any JSON, which its run waits
for with `run.waitFor`: a job that waits for it starts again at once, and
one that has not come to its wait yet finds it there. The first answer
counts: it says whether this one did, and not one before it or the end
of the wait. A job that is gone, done or failed, is NotFoundError.

    await refunds.answer('refund:41', 'approval', { approved: true })

### Queue.settle

```ts
settle(id: string, found: Exclude<Found, 'unknown'>): Promise<boolean>
```

Settles the job under id whose state is unknown, as somebody who looked
says: `{ done: 42 }`, done with this result, or 'not-done', after which it
runs again, or fails for good with no attempt left. It says whether it
did: false for a job that is not unknown, one settled meanwhile among them.

### Queue.get

```ts
get(id: string): Promise<Job<T> | undefined>
```

Where the job under id is: scheduled, waiting and how many jobs are
ahead of it, running and its progress, failed and why, or done while
it is kept; undefined for an id with no job.

### Queue.adding

```ts
adding(value: T, options?: AddOptions): Adding
```

A job's add for a batch of the database the queue was opened from:
`db.batch` writes it with the batch's statements, so the job commits
with the rows or not at all, and shares the commit with every other
write of the file, where `db.tx` holds the writer and pays a sync of
its own. It adds as `add` does, unless its id is taken: its `Done` in
the batch's answer changed 1 job, or 0.

    await db.batch([sql`update notes set body = ${body} where id = ${id}`, indexing.adding({ noteId: id })])

### Queue.runs

```ts
runs(options?: RunsOptions & {
        id?: string | undefined
    }): Promise<Page<PastRun>>
```

The runs the queue's jobs made, or those of the job under id alone, the
last started first: when each started and ended, how, and why it failed,
one whose process died among them. A queue opened without `runs` keeps none.

### Queue.counts

```ts
counts(): Promise<JobCounts>
```

How many jobs the queue holds in each state, from one snapshot; it reads no value.

### Queue.watch

```ts
watch(id: string): AsyncGenerator<Job<T>>
```

The job under id as it is, then again each time its state, place,
attempt, time, progress or error changes; it ends with the job: done,
failed, or cancelled, a state only a watcher sees. An id with no job
yields nothing. A watch whose connection is lost watches again on the
next; a job that ended meanwhile ends it without its last state.

    for await (const job of videos.watch(id)) send(job.state, job.ahead, job.progress)

### Queue.list

```ts
list(options?: ListOptions): Promise<Page<Job<T>>>
```

A page of the queue's jobs: with no prefix every job, those with ids by id,
then those without as they run, then those without that failed.

### Queue.all

```ts
all(options?: Omit<ListOptions, 'after'>): AsyncGenerator<Job<T>>
```

Every job the options name, a page at a time, holding nothing between
pages. A job whose value no longer reads is a CorruptError in its place,
naming it, and iterating the same walk again goes on past it.

### Queue.work

```ts
work(handler: Handler<T>, options?: WorkOptions<T>): Worker
```

Runs handler on each job as it falls due, as many at once as the
queue's concurrency lets, one when it sets none, and returns the running
worker at once: stop it at shutdown, as store.close() does. A worker
whose connection is lost reaches the store again, the jobs it held
running again as a dead worker's would.

    const worker = reminders.work(async ({ userId, text }) => push(userId, text))

For work a second call would do twice, a payment or a message, give it a
`check`: it is asked before a job whose last run ended without an answer
runs again, past its last attempt too.

    courses.work(create, { check: async job => {
      const found = await remote.find(job.name)
      return found ? { done: found.id } : 'not-done'
    } })

### Queue.runDue

```ts
runDue(handler: Handler<T>, options?: WorkOptions<T>): Promise<number>
```

Runs what is due when it starts and what falls due meanwhile, then says
how many jobs ran; it never waits for a later job. Tests, scripts and
commands use it.

## Adding

```ts
class Adding {}
```

A job's add that a database's batch carries, from `queue.adding`: it commits with the batch's statements, or not at all.

## StoreTxQueue

```ts
class StoreTxQueue<T> {
    readonly name: string
}
```

A queue's writes inside the store's transaction, from `tx.with(queue)` in
`store.tx`: each is kept for the commit, which makes them all or none, so
what one did is known once the transaction has committed.

    await store.tx(async tx => {
      for (const member of members) await tx.with(pushes).add({ member, message }, { id: `${message}:${member}` })
    })

### StoreTxQueue.add

```ts
add(value: T, options?: AddOptions): Promise<void>
```

Adds a job unless its id is taken, with the commit.

### StoreTxQueue.set

```ts
set(id: string, value: T, options?: JobOptions): Promise<void>
```

Makes the id's job this value at this time, whatever it was, with the commit.

### StoreTxQueue.update

```ts
update(id: string, value: T, options?: JobOptions): Promise<void>
```

Changes the id's job when it is not running, its old value's steps dropped, with the commit.

### StoreTxQueue.upsert

```ts
upsert(id: string, value: T, options?: JobOptions): Promise<void>
```

Adds the job under id, or brings the one there to this call, its time kept, with the commit.

### StoreTxQueue.cancel

```ts
cancel(job: Job<T> | string): Promise<void>
```

Takes the job under id, or a job a list gave, whatever its state, with the commit.

## Schedule

```ts
class Schedule {
    readonly name: string
}
```

A repeat the code owns: one repeating job under its name, and the worker that runs it.

### Schedule.runDue

```ts
runDue(): Promise<number>
```

Runs it when it is due, as a queue's runDue runs what is due, and says how many ran.

### Schedule.runNow

```ts
runNow(): Promise<void>
```

Runs it once as soon as a worker is free, under its own rules, and
leaves its later times as they were: run at 03:29, a schedule of 03:30
runs again at 03:30. A run under way is followed by one more right after
it, never beside it. One that a cancel took is `NotFoundError` until the
program opens it again.

    if (!(await night.get())?.lastRun) await night.runNow() // the first deploy: run once if it never ran

### Schedule.stop

```ts
stop(): Promise<void>
```

Stops its worker, as a worker's stop does; what the store keeps of it stays.

### Schedule.cancel

```ts
cancel(): Promise<boolean>
```

Removes it until the program opens it again: a schedule's job, or an
alert and where it stood, which says nothing more though it fires.

### Schedule.get

```ts
get(): Promise<Job<null> | undefined>
```

When it runs next, how its last run went, and in lastSuccess when one last went well: what a page of cron jobs shows.

### Schedule.runs

```ts
runs(options?: RunsOptions): Promise<Page<PastRun>>
```

The schedule's runs, the last started first, one whose process died among
them: `const { items, next } = await sync.runs({ limit: 20 })`. A schedule
opened without `runs` keeps none.

## Alert

```ts
class Alert {
    readonly name: string
}
```

A condition the program checks on a repeat, and the worker that checks it.

### Alert.runDue

```ts
runDue(): Promise<number>
```

Runs it when it is due, as a queue's runDue runs what is due, and says how many ran.

### Alert.runNow

```ts
runNow(): Promise<void>
```

Runs it once as soon as a worker is free, under its own rules, and
leaves its later times as they were: run at 03:29, a schedule of 03:30
runs again at 03:30. A run under way is followed by one more right after
it, never beside it. One that a cancel took is `NotFoundError` until the
program opens it again.

    if (!(await night.get())?.lastRun) await night.runNow() // the first deploy: run once if it never ran

### Alert.stop

```ts
stop(): Promise<void>
```

Stops its worker, as a worker's stop does; what the store keeps of it stays.

### Alert.cancel

```ts
cancel(): Promise<boolean>
```

Removes it until the program opens it again: a schedule's job, or an
alert and where it stood, which says nothing more though it fires.

### Alert.get

```ts
get(): Promise<AlertStatus | undefined>
```

Where the alert stands; undefined once a cancel took it.

## Worker

```ts
class Worker implements AsyncDisposable {}
```

A worker running a queue's handlers here while the server's loop claims their jobs.

### Worker.stop

```ts
stop(): Promise<void>
```

Takes no job more and waits for the handlers under way, each bounded by
its timeout: the server gives back the jobs it held for them, and ends
the worker once their answers are written.

### Worker.[Symbol.asyncDispose]

```ts
[Symbol.asyncDispose](): Promise<void>
```

<!-- Generated by `bun run reference` in web/ from sdk/js/src/jobs.ts. Edit the doc comments there, not this file. -->
