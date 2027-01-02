# Ids and watching

Give a job an id to find it, change it, cancel it, or add it only once. Use `get`, `list`, `counts`, and `watch` to track jobs without a status table.

```ts
const later = store.queue<Draft>('later')

const added = await later.add(draft, { id: `chat:${chatId}:${draft.id}`, at: nineAm }) // false: a second tap on "send"
const edited = await later.update(`chat:${chatId}:${draft.id}`, draft, { at: tenAm }) // false: too late, it ran
const cancelled = await later.cancel(`chat:${chatId}:${draft.id}`) // false: there was none
const job = await later.get(`chat:${chatId}:${draft.id}`) // { id, value, state, at, attempt, … } | undefined
```

```python
later = store.queue("later", Draft)

added = await later.add(draft, id=f"chat:{chat_id}:{draft.id}", at=nine_am)  # False: a second tap on "send"
edited = await later.update(f"chat:{chat_id}:{draft.id}", draft, at=ten_am)  # False: too late, it ran
cancelled = await later.cancel(f"chat:{chat_id}:{draft.id}")  # False: there was none
job = await later.get(f"chat:{chat_id}:{draft.id}")  # Job(id, value, state, at, attempt, …) | None
```

```go
later, err := jobs.OpenQueue[Draft](store, "later")

id := fmt.Sprintf("chat:%d:%s", chatID, draft.ID)
added, err := later.Add(ctx, draft, jobs.ID(id), jobs.At(nineAM)) // false: a second tap on "send"
edited, err := later.Update(ctx, id, draft, jobs.At(tenAM))      // false: too late, it ran
cancelled, err := later.Cancel(ctx, id)                           // false: there was none
job, found, err := later.Get(ctx, id)
```

```rust
let later = store.queue::<Draft>("later").open()?;

let id = format!("chat:{chat_id}:{}", draft.id);
let added: bool = later.id(&id).at(nine_am).add(&draft)?; // false: a second tap on "send"
let edited: bool = later.id(&id).at(ten_am).update(&draft)?; // false: too late, it ran
let cancelled: bool = later.cancel(&id)?; // false: there was none
let job = later.get(&id)?;
```

## Add, set, update, and cancel

An id stays taken while the job is scheduled, waiting, running, blocked, unknown, or kept by `dedupe`. A failed job is kept for `keep`, but it does not hold its id.

| Current job state             | `add`            | `set`                              | `update`           | `cancel`                      |
|-------------------------------|------------------|------------------------------------|--------------------|-------------------------------|
| none                          | adds it: `true`  | adds it                            | nothing: `false`   | `false`                       |
| scheduled or waiting          | nothing: `false` | replaces value and time            | changes it: `true` | removes it: `true`            |
| running                       | nothing: `false` | queues one more run after this one | nothing: `false`   | tells handler to stop: `true` |
| failed, kept for `keep`       | adds it: `true`  | starts it again from attempt 1     | nothing: `false`   | removes it: `true`            |
| done, while `dedupe` keeps it | nothing: `false` | adds it again                      | nothing: `false`   | `false`                       |
| `blocked` or `unknown`        | nothing: `false` | replaces it as a new job           | changes it         | removes it                    |

- `add`, `update`, and `cancel` return booleans instead of throwing.
- An `add` over a failed job starts at attempt 1. It keeps the old `error` until the new run finishes.
- Calling `update` on a job waiting for retry drops its saved steps and keeps its attempt count.
- Calling `set` on a running job returns at once. The job starts a fresh run after the current one ends. On a repeating job without a time, `set` configures the next repeat instead.

Use `set` to debounce (delay until edits pause), and `add` to throttle (run once per window):

```ts
await indexing.set(`note:${id}`, { noteId: id }, { delay: '5s' }) // debounce: each edit moves it 5 s on
await reports.add({ team }, { id: `report:${team}`, delay: '1m' }) // throttle: the first call stands
```

```python
await indexing.set(f"note:{id}", Index(note_id=id), delay="5s")  # debounce: each edit moves it 5 s on
await reports.add(Report(team=team), id=f"report:{team}", delay="1m")  # throttle: the first call stands
```

```go
err = indexing.Set(ctx, fmt.Sprint("note:", id), Index{NoteID: id}, jobs.Delay(5*time.Second))           // debounce
_, err = reports.Add(ctx, Report{Team: team}, jobs.ID("report:"+team), jobs.Delay(time.Minute)) // throttle
```

```rust
indexing.id(&format!("note:{id}")).delay(Duration::from_secs(5)).set(&Index { note_id: id })?; // debounce
reports.id(&format!("report:{team}")).delay(Duration::from_mins(1)).add(&Report { team })?; // throttle
```

## Upsert changing jobs

`upsert` adds a job if its id is free. If the job exists, `upsert` changes only the fields that differ.

```ts
const polls = store.queue<{ group: string }>('polls')
const changed = await polls.upsert(`group:${g}`, { group: g }, { every: '3m' }) // true: added or changed; false: it already was so
```

```python
polls = store.queue("polls", Poll)
changed = await polls.upsert(f"group:{g}", Poll(group=g), every="3m")  # True: added or changed
```

```go
polls, err := jobs.OpenQueue[Poll](store, "polls")
changed, err := polls.Upsert(ctx, "group:"+g, Poll{Group: g}, jobs.Every(3*time.Minute))
```

```rust
let polls = store.queue::<Poll>("polls").open()?;
let changed: bool = polls.id(&format!("group:{g}")).every(Duration::from_mins(3)).upsert(&Poll { group: g })?;
```

| Current job state             | `upsert`                                           |
|-------------------------------|----------------------------------------------------|
| none or failed                | adds it and returns `true`                         |
| scheduled or waiting          | updates value, group, and repeat where they differ |
| running                       | lets this run finish and changes the next run      |
| done, while `dedupe` keeps it | does nothing and returns `false`                   |

- Time, attempts, and steps stay as they are. `at` and `delay` apply only when adding the job.
- Changing a repeat moves the job to the new next time. A job that is already due stays due.
- Changing the value drops saved steps.
- When nothing differs, `upsert` returns `false` and writes nothing.

## Dedupe and keep failed jobs

`dedupe` holds a job's id after it finishes. Use a duration or a calendar window in a time zone. A job's own `dedupe` overrides the queue's.

```ts
const crawl = store.queue<{ group: string }>('schedule-fetch', { dedupe: { calendar: 'day', timeZone: 'Europe/Moscow' } })
await crawl.add({ group: g }, { id: `crawl:${g}` }) // false until Moscow's midnight after it was done
await crawl.add({ group: g }, { id: `now:${g}`, dedupe: '10m' }) // this job's own
```

```python
crawl = store.queue("schedule-fetch", Crawl, dedupe=tinystore.Dedupe(calendar="day", time_zone="Europe/Moscow"))
await crawl.add(Crawl(group=g), id=f"crawl:{g}")
await crawl.add(Crawl(group=g), id=f"now:{g}", dedupe="10m")
```

```go
crawl, err := jobs.OpenQueue[Crawl](store, "schedule-fetch", jobs.DedupeCalendar(tinystore.Day, "Europe/Moscow"))
_, err = crawl.Add(ctx, Crawl{Group: g}, jobs.ID("crawl:"+g))
_, err = crawl.Add(ctx, Crawl{Group: g}, jobs.ID("now:"+g), jobs.Dedupe(10*time.Minute))
```

```rust
let day = Dedupe::calendar(Calendar::Day, "Europe/Moscow");
let crawl = store.queue::<Crawl>("schedule-fetch").dedupe(day).open()?;
crawl.id(&format!("crawl:{g}")).add(&Crawl { group: g })?;
crawl.id(&format!("now:{g}")).dedupe(Duration::from_mins(10)).add(&Crawl { group: g })?;
```

- Calendar dedupe starts when the job finishes. It ends at the close of that local day, week, or month.
- `dedupe` does nothing for failed jobs or repeating jobs.
- An unknown time zone, or a job's `dedupe` of zero, fails with an invalid error.

Failed jobs stay for the queue's `keep`, which defaults to 7 days. Set `keep: '0s'` to drop a failed job right away, or set a longer span per job:

```ts
await pushes.add({ to, text }, { keep: '0s' }) // fails for good: gone at once; its watcher sees failed and the error
await reports.add(report, { id: `report:${id}`, keep: '30d' }) // this job's own, beside the queue's
```

```python
await pushes.add(Push(to=to, text=text), keep="0s")
await reports.add(report, id=f"report:{id}", keep="30d")
```

```go
_, err = pushes.Add(ctx, Push{To: to, Text: text}, jobs.Keep(0))
_, err = reports.Add(ctx, report, jobs.ID("report:"+id), jobs.Keep(30*24*time.Hour))
```

```rust
pushes.keep(Duration::ZERO).add(&Push { to, text })?;
reports.id(&format!("report:{id}")).keep(Duration::from_hours(24 * 30)).add(&report)?;
```

> [!WARNING]
> **Deleted job rows stay on disk until reused**
> `jobs.db` does not overwrite deleted rows. Their bytes stay in free SQLite pages until SQLite reuses them. Put a record id in the job value instead of sensitive text.

## List, count, and cancel without an id

List jobs by prefix or state. End a prefix with a separator so `chat:4` does not match `chat:42`.

```ts
const page = await later.list({ prefix: `chat:${chatId}:`, limit: 100 }) // { items, next }
const failed = await emails.list({ state: 'failed' }) // the latest failures first
```

```python
page = await later.list(prefix=f"chat:{chat_id}:", limit=100)  # Page(jobs, next)
failed = await emails.list(state="failed")
```

```go
page, err := later.List(ctx, jobs.Prefix(fmt.Sprintf("chat:%d:", chatID)), jobs.Limit(100)) // tinystore.Page[jobs.Job[Draft]]{Items, Next}
failed, err := emails.List(ctx, jobs.Failed)
```

```rust
let page = later.list(&Filter::prefix(format!("chat:{chat_id}:")).limit(100))?; // page.items, page.next
let failed = emails.list(&Filter::default().state(State::Failed))?; // the latest failures first
```

- Done jobs appear only when you pass `state: 'done'`.
- If a job value cannot decode, `get` and `list` fail with a corrupt error. Use `all` to yield that error and keep reading.

Read all state counts from one snapshot without decoding job values:

```ts
const counts = await emails.counts() // { scheduled: 120, waiting: 8, running: 2, failed: 3, blocked: 0, unknown: 1 }
```

```python
counts = await emails.counts()  # JobCounts(scheduled=120, waiting=8, running=2, failed=3, blocked=0, unknown=1)
```

```go
counts, err := emails.Counts(ctx) // jobs.Counts{Scheduled: 120, Waiting: 8, Running: 2, Failed: 3, Blocked: 0, Unknown: 1}
```

```rust
let counts = emails.counts()?; // Counts { scheduled: 120, waiting: 8, running: 2, failed: 3, blocked: 0, unknown: 1 }
```

To cancel a job without an id, pass the job object from `list` or `all` to `cancel`:

```ts
for await (const job of emails.all({ state: 'scheduled' })) {
	if (job.value.to === 'typo@example.com') await emails.cancel(job)
}
```

```python
async for job in emails.all(state="scheduled"):
    if job.value.to == "typo@example.com":
        await emails.cancel(job)
```

```go
for job, err := range emails.All(ctx, jobs.Scheduled) {
	if err == nil && job.Value.To == "typo@example.com" {
		_, err = emails.CancelJob(ctx, job)
	}
}
```

```rust
for job in emails.all(Filter::default().state(State::Scheduled)) {
    let job = job?;
    if job.value.to == "typo@example.com" {
        emails.cancel(&job)?;
    }
}
```

This cancels only that listed run. If it already ran or retried, `cancel` returns `false`. In Go, call `CancelJob`. In TypeScript, do not copy the job with `{ ...job }` before cancelling.

## Watch a job and report progress

Use `get` for one snapshot, `watch` for live changes, and `run.setProgress` to send progress updates.

```ts
const job = await videos.get(id) // { id, value, state, at, attempt, ahead, progress, error, … } | undefined

for await (const job of videos.watch(id)) {
	send({ state: job.state, ahead: job.ahead, progress: job.progress }) // waiting, 3 ahead … running, 0.4 … done
}

videos.work(async (video, run) => {
	await transcode(video, done => run.setProgress(done)) // shown to get and watch
})
```

```python
job = await videos.get(id)  # Job(id, value, state, at, attempt, ahead, progress, …) | None

async for job in videos.watch(id):
    send(job.state, job.ahead, job.progress)


async def convert(video: Video, run: tinystore.Run) -> None:
    await transcode(video, run.set_progress)


videos.work(convert)
```

```go
job, found, err := videos.Get(ctx, id)

for job, err := range videos.Watch(ctx, id) {
	if err != nil {
		return err
	}
	send(job.State, job.Ahead, job.Progress)
}

err = videos.Work(ctx, func(ctx context.Context, v Video, run *jobs.Run) error {
	return transcode(ctx, v, func(done float64) { run.SetProgress(done) })
})
```

```rust
let job = videos.get(&id)?;

for job in videos.watch(&id) {
    let job = job?;
    send(job.state, job.ahead, job.progress);
}
```

| Field                     | What it shows                                                                |
|---------------------------|------------------------------------------------------------------------------|
| `state`                   | `scheduled`, `waiting`, `running`, `blocked`, `unknown`, `done`, or `failed` |
| `at`                      | when the job runs next                                                       |
| `ahead` / `aheadAtLeast`  | waiting jobs ahead, exact to 10,000, then `aheadAtLeast` is `true`           |
| `attempt`                 | this run's number, starting at 1                                             |
| `progress`                | JSON set by `setProgress`, up to 4 KiB                                       |
| `error`                   | why the last run failed                                                      |
| `lastRun` / `lastSuccess` | start and end times of the last run and last good run                        |
| `result` / `waitsFor`     | saved result or the answer name a blocked job waits for                      |

- `watch` yields the current job, each change, and ends on `done`, `failed`, or `cancelled`.
- `blocked` and `unknown` do not end a watch.
- Progress lives in memory and resets on a restart. SDK workers send it at most 10 times per second, while Rust writes at once.
- When `aheadAtLeast` is true, show "10,000+", not "10,000".

To read a done job with `get` after it finishes, set `keepDone`:

```ts
const reminders = store.queue<Reminder>('reminders', { keepDone: '7d' })

const job = await reminders.get(id) // { state: 'done', lastRun: { startedAt, endedAt }, … } for a week
const shown = job?.state ?? 'gone' // no job: never added, cancelled, or done more than a week ago
```

```python
reminders = store.queue("reminders", Reminder, keep_done="7d")

job = await reminders.get(id)  # Job(state="done", last_run=…) for a week
shown = job.state if job else "gone"
```

```go
reminders, err := jobs.OpenQueue[Reminder](store, "reminders", jobs.KeepDone(7*24*time.Hour))

job, found, err := reminders.Get(ctx, id) // job.State is jobs.StateDone for a week
```

```rust
let reminders = store.queue::<Reminder>("reminders").keep_done(Duration::from_hours(7 * 24)).open()?;

let job = reminders.get(&id)?; // Some(job) with job.state == State::Done for a week
```

## Limits and defaults

| Setting           | Default or limit                              |
|-------------------|-----------------------------------------------|
| Job id            | 1 to 1,024 bytes                              |
| Page size         | 100 default, max 1,000 jobs or 4 MiB          |
| `ahead` count     | exact up to 10,000, then `aheadAtLeast: true` |
| `progress`        | up to 4 KiB of JSON                           |
| Failed job `keep` | 7 days default, `'0s'` deletes at once        |
| `keepDone`        | none without a result, 1 hour with a result   |

## See also

- [Jobs](README.md): queues, workers, retries, steps, and SQL transactions.
- [Outcomes and answers](outcomes-and-answers.md): keep results, route failures, and wait for replies.
- [Schedules and alerts](schedules-and-alerts.md): repeating jobs, `gather`, and quiet hours.
