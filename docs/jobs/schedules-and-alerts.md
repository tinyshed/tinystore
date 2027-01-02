# Schedules and alerts

Repeat jobs with `every` or `cron`, and run code-owned schedules with `store.schedule`. Use `gather` to batch bursts, quiet hours to hold night runs, and `store.alert` to watch conditions.

```ts
await probes.set(`probe:${site.id}`, { url: site.url }, { every: '30s' })
await digests.set(`user:${user.id}`, { userId: user.id }, { cron: '0 20 * * *', timeZone: user.timeZone })
await digests.cancel(`user:${user.id}`) // the repeat ends

store.schedule('cleanup', { cron: '10 3 * * *', timeZone: 'Europe/Berlin' }, async run => {
	await purgeDeletedBefore(daysBefore(run.at, 30))
})
```

```python
await probes.set(f"probe:{site.id}", Probe(url=site.url), every="30s")
await digests.set(f"user:{user.id}", Digest(user_id=user.id), cron="0 20 * * *", time_zone=user.time_zone)
await digests.cancel(f"user:{user.id}")  # the repeat ends


async def cleanup(run: tinystore.Run) -> None:
    await purge_deleted_before(run.at - timedelta(days=30))


store.schedule("cleanup", cleanup, cron="10 3 * * *", time_zone="Europe/Berlin")
```

```go
err = probes.Set(ctx, "probe:"+site.ID, Probe{URL: site.URL}, jobs.Every(30*time.Second))
err = digests.Set(ctx, fmt.Sprintf("user:%d", user.ID), Digest{UserID: user.ID}, jobs.Cron("0 20 * * *", user.TimeZone))
_, err = digests.Cancel(ctx, fmt.Sprintf("user:%d", user.ID)) // the repeat ends

cleanup, err := jobs.OpenSchedule(store, "cleanup", jobs.Cron("10 3 * * *", "Europe/Berlin"))
err = cleanup.Work(ctx, func(ctx context.Context, run *jobs.Run) error {
	return purgeDeletedBefore(ctx, run.At.AddDate(0, 0, -30))
})
```

```rust
probes.id(&format!("probe:{}", site.id)).every(Duration::from_secs(30)).set(&probe)?;
digests.id(&format!("user:{}", user.id)).cron("0 20 * * *", &user.time_zone).set(&digest)?;
digests.cancel(&format!("user:{}", user.id))?; // the repeat ends

let cleanup = store.schedule("cleanup").cron("10 3 * * *", "Europe/Berlin").work(|run| purge(run.at()))?;
```

## Repeat jobs and run schedules

| Option              | Runs at                                 | Use for                         |
|---------------------|-----------------------------------------|---------------------------------|
| `every: '30s'`      | every 30 seconds, spread by id phase    | intervals without a fixed clock |
| `cron` + `timeZone` | wall-clock times in that IANA time zone | daily or weekly user times      |

- `cron` takes 5 fields or `@hourly`, `@daily`, `@weekly`, and `@monthly`. It requires an IANA time zone.
- Skipped daylight saving times run at the next valid minute. Repeated times run once.
- A repeat never overlaps itself. After downtime, missed runs execute once instead of catching up.
- Opening a schedule replaces its saved definition. Inside a schedule handler, `run.at` is the due time.
- A failed repeat retries with backoff up to the next due time, then moves on.

Give a job an end time with `ttl` or `expiresAt`:

```ts
await polls.upsert(`group:${g}`, { group: g }, { every: '3m', ttl: '14d' }) // each sighting renews the 14 days
await reports.add({ term }, { id: `report:${term}`, every: '1d', expiresAt: endOfTerm })
```

```python
await polls.upsert(f"group:{g}", Poll(group=g), every="3m", ttl="14d")
await reports.add(Report(term=term), id=f"report:{term}", every="1d", expires_at=end_of_term)
```

```go
_, err = polls.Upsert(ctx, "group:"+g, Poll{Group: g}, jobs.Every(3*time.Minute), jobs.TTL(14*24*time.Hour))
_, err = reports.Add(ctx, Report{Term: term}, jobs.ID("report:"+term), jobs.Every(24*time.Hour), jobs.ExpiresAt(endOfTerm))
```

```rust
polls.id(&format!("group:{g}")).every(Duration::from_mins(3)).ttl(Duration::from_hours(24 * 14)).upsert(&poll)?;
reports.id(&format!("report:{term}")).every(Duration::from_hours(24)).expires_at(end_of_term).add(&report)?;
```

- A job does not start at or after its term. A running job finishes, then stops and frees its id.
- `upsert`, `set`, and `update` renew the `ttl` you pass. An `upsert` saves the renewal at most once per 1/30 of `ttl`. `add` on a taken id does not renew.
- A `ttl` of zero, or setting both `ttl` and `expiresAt`, fails with an invalid error.

## Keep run history and run now

Open a schedule or queue with `runs` to record every claimed run, including crashed ones marked `died`.

```ts
const sync = store.schedule('sync', { every: '1h' }, async run => run.done({ rows: await syncAll() }), { runs: { keep: '90d' } })

const last = (await sync.get())?.lastSuccess // { startedAt, endedAt } | undefined
const { items, next } = await sync.runs({ limit: 20 }) // the last started first
for (const run of items) show(run.startedAt, run.endedAt, run.outcome, run.error, run.result)
```

```python
async def sync_all(run: tinystore.Run) -> tinystore.Outcome:
    return run.done({"rows": await sync_accounts()})


sync = store.schedule("sync", sync_all, every="1h", keep_runs="90d")

job = await sync.get()  # job.last_success: when it last went well
page = await sync.runs(limit=20)  # Page(items, next), the last started first
for run in page.items:
    show(run.started_at, run.ended_at, run.outcome, run.error, run.result)
```

```go
sync, err := jobs.OpenSchedule(store, "sync", jobs.Every(time.Hour), jobs.KeepRuns(90*24*time.Hour))

job, err := sync.Get(ctx)                     // job.LastSuccess: when it last went well
page, err := sync.Runs(ctx, jobs.Limit(20)) // tinystore.Page[jobs.PastRun], the last started first
for _, run := range page.Items {
	show(run.StartedAt, run.EndedAt, run.Outcome, run.Error, run.Result)
}
```

```rust
let days = Duration::from_hours(24 * 90);
let sync = store.schedule("sync").every(Duration::from_hours(1)).keep_runs(days).work(sync_all)?;

let last = sync.get()?.and_then(|job| job.last_success); // when it last went well
let page = sync.runs(&RunFilter::default().limit(20))?; // Page<PastRun> { items, next }, the last started first
for run in &page.items {
    show(run.started_at, run.ended_at, run.outcome, &run.error, &run.result);
}
```

- `lastSuccess` keeps the last good run even after later failures.
- Run outcomes are `running`, `done`, `failed`, `retried`, `snoozed`, `blocked`, `unknown`, `died`, and `cancelled`.
- On a queue, each job writes an extra row, so turn `runs` on only when needed.

Call `runNow` to trigger a schedule right away without changing its future times:

```ts
const night = store.schedule('night', { cron: '30 3 * * *', timeZone: 'Europe/Moscow' }, crawl)
await night.runNow() // one run as soon as a worker is free; 03:30 stays its time
if (!(await night.get())?.lastRun) await night.runNow() // the first deploy: run once if it never ran
```

```python
night = store.schedule("night", crawl, cron="30 3 * * *", time_zone="Europe/Moscow")
await night.run_now()
if not (job := await night.get()) or job.last_run is None:
    await night.run_now()
```

```go
night, err := jobs.OpenSchedule(store, "night", jobs.Cron("30 3 * * *", "Europe/Moscow"))
err = night.RunNow(ctx)
```

```rust
let night = store.schedule("night").cron("30 3 * * *", "Europe/Moscow").work(crawl)?;
night.run_now()?;
```

If the schedule is already running, it runs once more right after that run finishes. On a queue, use `update(id, value, { delay: '0s' })` instead.

## Gather bursts into one job

`gather` collects list items under one id. The job runs `settle` after the last gather, and no later than `max` after the first one.

```ts
interface Notice { course: number; grade: string }
const batch = store.queue<Notice[]>('notify-batch')

await batch.gather('grades:7', [{ course: 1, grade: 'A' }], { settle: '5m', max: '1h' }) // { added: true, count: 1, at }
await batch.gather('grades:7', [{ course: 2, grade: 'B' }], { settle: '5m', max: '1h' }) // { added: false, count: 2, at }

batch.work(async notices => push(7, `${notices.length} new grades`)) // one push with both
```

```python
batch = store.queue("notify-batch", list[Notice])

await batch.gather("grades:7", [Notice(course=1, grade="A")], settle="5m", max="1h")  # Gathered(added=True, count=1, at=…)
await batch.gather("grades:7", [Notice(course=2, grade="B")], settle="5m", max="1h")  # Gathered(added=False, count=2, at=…)


async def notify(notices: list[Notice], run: tinystore.Run) -> None:
    await push(7, f"{len(notices)} new grades")  # one push with both


worker = batch.work(notify)
```

```go
batch, err := jobs.OpenQueue[[]Notice](store, "notify-batch")

every := jobs.Settle(5 * time.Minute).Max(time.Hour)
gathered, err := batch.Gather(ctx, "grades:7", []Notice{{Course: 1, Grade: "A"}}, every) // {Added: true, Count: 1, At: …}
gathered, err = batch.Gather(ctx, "grades:7", []Notice{{Course: 2, Grade: "B"}}, every)  // {Added: false, Count: 2, At: …}

err = batch.Work(ctx, func(ctx context.Context, notices []Notice, run *jobs.Run) error {
	return push(ctx, 7, fmt.Sprintf("%d new grades", len(notices))) // one push with both
})
```

```rust
use tinystore::jobs::Gather;

let batch = store.queue::<Vec<Notice>>("notify-batch").open()?;
let every = Gather::settle(Duration::from_mins(5)).max(Duration::from_hours(1));
let gathered = batch.gather("grades:7", &vec![Notice { course: 1, grade: "A".into() }], every)?; // added, count 1
let gathered = batch.gather("grades:7", &vec![Notice { course: 2, grade: "B".into() }], every)?; // count 2

let worker = batch.work(|notices: Vec<Notice>, _run| push(7, &format!("{} new grades", notices.len())))?;
```

Items keep their arrival order and exact JSON text. If new items arrive while the job runs:

| When the run ends | Items kept in the next job                     | Next due time                             |
|-------------------|------------------------------------------------|-------------------------------------------|
| succeeds          | only the newly gathered items                  | at their settle time                      |
| fails and retries | the run's items, then the newly gathered items | the later of retry backoff or settle time |
| fails for good    | only the newly gathered items                  | at their settle time                      |

- If the list grew during a failing run, the retry drops saved steps. It reruns them on the whole list.
- `gather` fails if the value is not a list, exceeds 1 MiB, or targets a repeating job.
- While `dedupe` keeps a done job's id, `gather` adds nothing and returns `count: 0`.
- `gather` works inside a database transaction, except in Go. Copy nodes refuse `gather`, so call it at the home node.

## Hold jobs during quiet hours

Quiet hours move any job due inside the window to the window's end time, in its IANA time zone.

```ts
const night = { from: '23:00', to: '07:00', timeZone: 'Europe/Moscow' }
const pushes = store.queue<Notice[]>('notify-push', { quiet: night })

await pushes.gather('grades:7', [{ course: 1, grade: 'A' }], { settle: '5m' }) // at 23:58: { at: 07:00 the next morning }
await pushes.add([{ course: 0, grade: 'exam moved' }], { quiet: false }) // this job is not held
```

```python
night = tinystore.Quiet(from_="23:00", to="07:00", time_zone="Europe/Moscow")
pushes = store.queue("notify-push", list[Notice], quiet=night)

await pushes.gather("grades:7", [Notice(course=1, grade="A")], settle="5m")  # at 23:58: at 07:00 the next morning
await pushes.add([Notice(course=0, grade="exam moved")], quiet=False)  # this job is not held
```

```go
night := jobs.Quiet("23:00", "07:00", "Europe/Moscow")
pushes, err := jobs.OpenQueue[[]Notice](store, "notify-push", night)

gathered, err := pushes.Gather(ctx, "grades:7", []Notice{{Course: 1, Grade: "A"}}, jobs.Settle(5*time.Minute)) // at 23:58: At 07:00
added, err := pushes.Add(ctx, []Notice{{Course: 0, Grade: "exam moved"}}, jobs.NoQuiet()) // this job is not held
```

```rust
use tinystore::jobs::{Gather, Quiet};

let night = Quiet::hours("23:00", "07:00", "Europe/Moscow");
let pushes = store.queue::<Vec<Notice>>("notify-push").quiet(night).open()?;

let gathered = pushes.gather("grades:7", &vec![Notice { course: 1, grade: "A".into() }], Gather::settle(Duration::from_mins(5)))?;
let added = pushes.id("exam:3").quiet(Quiet::none()).add(&vec![Notice { course: 0, grade: "exam moved".into() }])?;
```

- Quiet hours move `add`, `set`, `update`, `upsert`, `gather`, retries, snoozes, repeats, and late claims.
- They override a gather's `max` time.
- A per-job `quiet` saves to the job row and applies in every process.
- Queue-level quiet hours apply only in the process that opened the queue with them. Set them on the home node too, or set them per job.

## Watch conditions with alerts

`store.alert` runs a check repeatedly. It sends a notice when the condition holds for `for`, and another when it clears.

```ts
import type { Notice } from '@tinyshed/tinystore'

const emails = store.queue<Email>('emails')
const notices = store.queue<Notice>('notices')

const long = store.alert('queue-long', {
	every: '1m',
	for: '5m',
	notify: notices,
	check: async () => (await emails.counts()).waiting > 1000,
})

notices.work(async notice => {
	await chat.send(`${notice.alert} ${notice.firing ? 'fires' : 'cleared'}, since ${notice.since}`)
})
```

```python
emails = store.queue("emails", Email)
notices = store.queue("notices", tinystore.Notice)


async def too_long(run: tinystore.Run) -> bool:
    return (await emails.counts()).waiting > 1000


long = store.alert("queue-long", too_long, every="1m", for_="5m", notify=notices)


async def tell(notice: tinystore.Notice, run: tinystore.Run) -> None:
    await chat.send(f"{notice.alert} {'fires' if notice.firing else 'cleared'}, since {notice.since}")


notices.work(tell)
```

```go
emails, err := jobs.OpenQueue[Email](store, "emails")
notices, err := jobs.OpenQueue[jobs.Notice](store, "notices")

long, err := jobs.OpenAlert(store, "queue-long", jobs.Every(time.Minute), jobs.For(5*time.Minute), jobs.Notify(notices))
go long.Work(ctx, func(ctx context.Context, run *jobs.Run) (bool, error) {
	counts, err := emails.Counts(ctx)
	return counts.Waiting > 1000, err
})

err = notices.Work(ctx, func(ctx context.Context, notice jobs.Notice, run *jobs.Run) error {
	if notice.Firing {
		return chat.Send(ctx, fmt.Sprintf("%s fires, since %s", notice.Alert, notice.Since))
	}
	return chat.Send(ctx, fmt.Sprintf("%s cleared, since %s", notice.Alert, notice.Since))
})
```

```rust
use tinystore::jobs::Notice;

let emails = store.queue::<Email>("emails").open()?;
let notices = store.queue::<Notice>("notices").open()?;

let long = store
    .alert("queue-long")
    .every(Duration::from_mins(1))
    .held_for(Duration::from_mins(5))
    .notify(&notices)
    .work(move |_run| -> tinystore::Result<bool> { Ok(emails.counts()?.waiting > 1000) })?;

let telling = notices.work(|notice: Notice, _run| {
    chat.send(&format!("{} {}", notice.alert, if notice.firing { "fires" } else { "cleared" }))
})?;
```

| State     | What it means                                |
|-----------|----------------------------------------------|
| `clear`   | the last check returned `false`              |
| `pending` | checks return `true`, but not yet for `for`  |
| `firing`  | condition held for `for` and has not cleared |

Each notice contains `alert`, `firing`, `since`, and `at`. The clear notice repeats the firing notice's `since`, so `alert` and `since` identify the pair.

- State and notices commit together, so a restart never loses a notice or adds it twice. Its handler can still run twice, like any job.
- If the `notify` queue hits `maxWaiting`, the check fails and retries later without losing state.
- Call `get` or run `tinystore alerts ./data` to check state and the last check error.

> [!WARNING]
> **Do not return `false` when a check fails**
> If a check throws an error, the alert keeps its state and records the error. Returning `false` clears a firing alert by mistake.

Delete an alert from the store by opening it once more and calling `cancel`:

```ts
const old = store.alert('old-rule', { every: '1d', notify: notices, check: () => false })
await old.cancel() // true: the alert and its state are gone
await old.stop()
```

```python
async def never(run: tinystore.Run) -> bool:
    return False


old = store.alert("old-rule", never, every="1d", notify=notices)
await old.cancel()  # True: the alert and its state are gone
await old.stop()
```

```go
old, err := jobs.OpenAlert(store, "old-rule", jobs.Every(24*time.Hour), jobs.Notify(notices))
_, err = old.Cancel(ctx) // true: the alert and its state are gone
```

```rust
let old = store.alert("old-rule").every(Duration::from_hours(24)).notify(&notices).open()?;
old.cancel()?; // true: the alert and its state are gone
```

In Bun, Node, and Python, opening an alert starts checks right away. A missed check can run before `cancel` and send a clear notice.

## Limits and defaults

| Setting            | Default or limit                                           |
|--------------------|------------------------------------------------------------|
| `runs` page size   | 100 default, max 1,000                                     |
| Gather list value  | 1 MiB of JSON                                              |
| Alert hold time    | none: fires on the first `true` check                      |
| Alert check limits | 10 attempts, 1 s to 1 h backoff, 1 minute timeout          |
| Alert `notify`     | store queue only, not a database queue                     |
| Alert name         | `[a-z0-9][a-z0-9_-]{0,63}`, unique across queues/schedules |

## See also

- [Jobs](README.md): queues, workers, retries, steps, and SQL transactions.
- [Ids and watching](ids-and-watching.md): ids, `upsert`, `dedupe`, and `watch`.
- [Testing](../start/testing.md): `runDue` and a test clock.
- [CLI](../operate/cli.md): inspect queues, schedules, and alerts from a terminal.
