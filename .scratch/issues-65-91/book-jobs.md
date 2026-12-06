# Jobs, #71–#76: the API book

Draft, 19 November 2026, before the code and before the owner read it. Six
issues from polylms, each with its call sites first, in TypeScript, Python, Go
and Rust, as the `api-change` skill asks. The facts under each were read from
`main` at 42ae041d. No code was run; every "today" below is read from the source
and the guides.

| #   | Change                                                        | Engines | Wire | Cost, not measured | Bug or feature                             |
|-----|---------------------------------------------------------------|---------|------|--------------------|--------------------------------------------|
| #71 | `upsert`: add a job, or bring the one there to the call       | jobs    | yes  | 3–4 days           | feature                                    |
| #72 | a failed job no longer holds its id against `add` (`!`)       | jobs    | no   | 1 day              | feature: documented, and a trap            |
| #73 | `dedupe` per add, and a calendar form of it                   | jobs    | yes  | 2–3 days           | feature                                    |
| #74 | a job's `ttl` and `expiresAt`: a repeat that ends             | jobs    | yes  | 3 days             | feature                                    |
| #75 | `keep` per add, zero among them                               | jobs    | yes  | 1–2 days           | feature                                    |
| #76 | `schedule.trigger()`, and a missed run a changed repeat drops | jobs    | yes  | 1–2 days           | feature, plus a small bug found on the way |

All of it is about 11–15 days. #73, #74 and #75 share one migration, `0002`,
counted once under #73.

## One set of options for a job's write

Four of the six issues ask what happens when an id is taken, and which of a
queue's options a single job may set for itself. They get one answer, not four
patches:

- **An id is taken by a job that is still to run or running, and by a done job
  while its `dedupe` lasts.** A failed job is kept so that it can be looked at,
  and it no longer takes its id (#72).
- **The queue's `dedupe` and `keep` are defaults, and a write can give a job
  its own.** This works the way a bucket's `ttl` is the default for every key
  written without its own (#73, #75).
- **A job can have a term**: `ttl` counts from its last write, and `expiresAt`
  is a fixed time. These are the words and meanings a KV key uses (#74).
- **`upsert` is the write that keeps a job alive.** It adds the job when it is
  missing, brings the job that is there to the call's value and repeat, and
  renews its `ttl` (#71).

Every write that takes a job's options (`add`, `upsert`, `set`, `update`)
takes the same ones:

| Option             | What it says                                             | New |
|--------------------|----------------------------------------------------------|-----|
| `id`               | `add`'s only; the others take it as their first argument |     |
| `at`, `delay`      | when it runs                                             |     |
| `group`            | the group whose concurrency bounds it                    |     |
| `every`, `cron`    | its repeat                                               |     |
| `ttl`, `expiresAt` | when it leaves the queue unless written again            | yes |
| `dedupe`           | how long it holds its id once done: a span or a calendar | yes |
| `keep`             | how long it is kept once it failed for good              | yes |

## #71 `upsert`: add a job, or bring the one there to the call

**What is true today.** The repro is right. `add` of a taken id writes nothing
(`jobs/write.rs:53`), so a changed `every` never reaches a job that is already
there. Part of the issue's claim about `set` is wrong, though:

- `set` does **not** move a job's phase. An interval's phase comes from the
  id's hash modulo the interval (`repeat.rs:151`), not from when the job was
  set. A `set` with no time takes the repeat's next time after now
  (`call.rs:232`). For a scheduled job with the same `every`, that is the time
  it already had.
- What `set` does do is make the job new (`rows.rs:75`, `RENEW_JOB`). Its
  attempts start again from one, its error and steps are dropped, and a retry
  it was waiting for is lost.
- A job that is due but not yet claimed is moved to its next interval. On a
  busy queue, a `set` on every request can therefore keep pushing the same job
  past the slot where it was due. That is the real "pushes it forever", and the
  issue is right to avoid it.
- `update` has the same skip, and it adds nothing when the job is missing.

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

What `upsert` does, by the state of the id's job:

| The id's job is               | `upsert`                                                                      |
|-------------------------------|-------------------------------------------------------------------------------|
| none, or failed (#72)         | adds it, as `add` does: `true`                                                |
| scheduled, or waiting         | gives it the call's value, group and repeat where they differ; its time stays |
| running                       | its run goes on; its next run takes what differs                              |
| done, while `dedupe` keeps it | nothing: `false`, as `add`                                                    |

- Its time, attempts and steps stay as they are. `at` and `delay` count only
  when it adds the job.
- A changed repeat moves the job to the new repeat's next time. A job that is
  due now stays due: it runs now, and after that by the new repeat.
- A changed value drops the steps kept for the old one, as `update` does
  (JOB-04).
- It answers `true` when it added the job or changed something, and `false`
  when the job already was what the call says. A job that already was so is
  not written, apart from a `ttl` it renews (#74). That makes it cheap enough
  to call on every request.
- It needs an id: one without is `invalid`. It works in a transaction and in a
  database's batch, as `add` does. On a copy, it is passed home like the other
  writes: call 7 in `forward.rs`.
- Wire: yes. A new method `jobs.upsert(jobs.Call) -> jobs.Changed`, `0x020f`,
  which is also a method a `jobs.Op` of a transaction may name.
- No migration: it writes the columns there are.
- Contract **JOB-17**: an `upsert` MUST leave a job's time, attempts and steps
  as they were when the call's value and repeat are the job's, and MUST NOT
  add a job whose id a done job holds.

**Open.**

- The verb. The issue offers `ensure`, or `add` with `update: true`. A flag
  that changes what `add` does breaks the rules. `ensure` is not a word
  queue users know. `upsert` is the word BullMQ uses for exactly this
  (`upsertJobScheduler`: create, or update without resetting), and the sql
  engine already speaks it. I recommend `upsert`.
- Whether `set` should take this behaviour for repeating jobs instead. No:
  `set` promises "whatever it was", and a program that uses it to restart a
  failing repeat relies on that.

## #72 A failed job no longer holds its id against `add`

**What is true today.** The repro is right, and so is the guide
(`docs/guides/jobs/ids.md`, the table): a failed job takes its id for the
queue's `keep`, a week by default (`policy.rs:62`). `add` checks this through
`rows::failed_key` (`write.rs:53`, `rows.rs:60`). That is the documented
design, not a bug. But it is a trap: "add once" quietly turns into "never
again this week" after one failure.

The call that already does what polylms wants is `set`. It restarts a failed
job, moves a waiting one to now, and asks one more run of a running one. The
last point suits "look now": a request made during a run gets a run that sees
it. polylms can drop its 15-second window today:

```ts
await works.set(`now:${course}`, { course }) // many in a row: one job; one during a run: one run more after it
```

```python
await works.set(f"now:{course}", Work(course=course))
```

```go
err = works.Set(ctx, fmt.Sprint("now:", course), Work{Course: course})
```

```rust
works.set(format!("now:{course}"), &Work { course })?;
```

The change: **`keep` is for looking, not for holding.** An `add` of an id
whose job failed for good starts a new job. It takes the failed record's place,
as a `set` of it does (`write.rs:75`, `rows::drop_failed`).

```ts
await works.add({ course: 1 }, { id: 'now:1' }) // true after a failure; false while one waits, runs, or is done within dedupe
```

- The new job's `error` starts as the failed one's, until its first run ends.
  A `get` therefore still says why the last one failed. The rest of the failed
  record goes.
- `dedupe` holds a done job's id, never a failed one's. A crawl that failed
  for good can be added again the same day (#73).
- `upsert` behaves as `add` does here (#71), and `set` is unchanged.
- The guide's table changes in one row: failed, `add`, adds it: `true`.
- Wire: no new field. A client gets whatever its server does, so an older
  server keeps the older answer.
- No migration.
- This is a `!` change: what a program's `add` returns changes. JOB-03 is
  reworded to "`add` MUST add only to a free id, one held by no job to run, no
  job running and no job done within its `dedupe`". It takes no new id.

**Open.**

- `!` or an option. The issue offers `replace: 'failed'`. That is a knob of
  states at every call site, and nobody wants the week-long hold as a feature.
- BullMQ holds a failed job's id too, so a BullMQ user may expect the old
  behaviour. The release notes say it under Changed names.
- I recommend the `!` change, with the guide showing `set` for "look now".

## #73 `dedupe` per add, and a calendar form of it

**What is true today.** `dedupe` is a queue option only (`queue.rs`,
`QueueBuilder::dedupe`; `QueueOpen` field 7). When a job is done, its id is
held until `done time + dedupe` (`claim.rs:679`, `KEEP_DONE`). The repro's
second `false` is not dedupe at all: the first job is still waiting, and any
held id answers `false`. The day-in-the-id workaround works. A queue of its own
with a calendar `dedupe` would also do, and a queue already is that cheap, but
the calendar form does not exist yet.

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

- **A span** holds the id from when the job was done, as today. **A calendar**
  holds it until the local day, week or month in which the job was done ends,
  in its zone. A day is 23 or 25 hours long when the clock moves. This is
  the same `Calendar` and the same IANA zone that the metrics and records
  aggregates take (`crates/tinystore/src/calendar.rs`, a root module, so no
  engine imports another).
- A job done at 23:59 Moscow time holds its id for a minute. "Once a day"
  means once in each local day, not once every 24 hours.
- A job's own `dedupe` wins over the queue's. Without either, a done job holds
  nothing, as today.
- A zone that does not exist, a calendar without a zone, and a span of zero
  are all `invalid`. In TypeScript, the calendar form is an object because a
  cron's `timeZone` sits beside it in the same options.
- A failed job holds no id (#72), and a repeating job is never done, so
  `dedupe` does nothing to a repeat.
- In Rust, `.dedupe(impl Into<Dedupe>)` takes a `Duration` as it does today,
  so existing code still compiles. This mirrors `concurrency(impl
  Into<Concurrency>)`.
- Wire: yes. A message `jobs.Calendar { calendar, timeZone }`; `QueueOpen` 12
  `dedupeCalendar` (not beside 7); `jobs.Call` 10 `dedupe`, 11
  `dedupeCalendar`. An older server refuses the new fields as
  `unimplemented` rather than ignoring them.
- Migration **0002**, shared with #74 and #75. `_tinystore_jobs` gains
  `dedupe text`, `keep integer` and `expires integer`, and
  `_tinystore_jobs_failed` gains `until integer`. The columns are nullable: a
  row the release before wrote reads with nulls, which means the queue's own
  policy. No legacy module is needed. A release before refuses a file at 0002
  when it opens it, `db.queue`'s tables in a database's file among them. The
  `format-change` skill applies.
- Contract **JOB-18**: a done job's id MUST stay taken until its `dedupe`
  ends, a span from when it was done or the end of the local calendar unit it
  was done in, across daylight saving.

**Open.** Whether to count a calendar from the time the job was done (my
pick, consistent with today's span) or from the time it was added. For a
nightly crawl both give the same day.

## #74 A job's `ttl` and `expiresAt`: a repeat that ends

**What is true today.** Confirmed: a repeat ends only with a `cancel`
(`call.rs`, `every`: "a repeat needs an id, which alone stops it"). Nothing in
a job's row is a term (`migrations/0001_schema.sql`). The code in the issue is
how it is done today.

The issue proposes `until` and `idle`. The store already has these concepts
under other names:

- A KV key's `ttl` counts from its last write, and `expiresAt` is a fixed time
  (`docs/guides/kv/expiry.md`).
- `idle` counts from the last read *or* write. Nothing that reads a job should
  keep it alive, so what polylms describes ("unless the job is touched, added
  or set again") is exactly `ttl`.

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

- **A job does not start at or after its term.** A run under way when the term
  comes finishes. Its settlement then ends the job rather than moving it to its
  next time. A retry past the term does not run.
- A job that reaches its term leaves the queue as a cancelled one does. Its id
  is free, `dedupe` or not, and a watcher's last state is `cancelled`.
- `ttl` is renewed by every write that names it: `upsert`, `set` and
  `update`. An `add` of a held id writes nothing and renews nothing, as a KV
  `add` does. This is why the call to make on every sighting is `upsert`, not
  `add`. A renewal is written at most once per thirtieth of the `ttl`, as an
  idle key's is, so a hot path does not write each time.
- A term works on a job that does not repeat too: a push not sent within the
  hour is dropped. Neither option needs an id, except that a repeat always
  needs one.
- A `ttl` of zero is `invalid`, as it is for KV. An `expiresAt` that is
  already past is written, and the job is gone at once (as KV-03). Giving both
  `ttl` and `expiresAt` is `invalid`.
- `get` and a page show the term: `Job.expiresAt` in TypeScript,
  `expires_at` in Python and Rust, `ExpiresAt` in Go. This is `jobs.Job`
  field 16.
- How it is enforced: a claim drops a due job that is past its term instead
  of running it, and a settlement compares the next time with the term. The
  minute's maintenance removes scheduled jobs past their term through a
  partial index on `expires`. Nothing scans every job.
- Wire: yes. `jobs.Call` 12 `ttl`, 13 `expiresAt`. Migration: 0002 (#73).
- Contract **JOB-19**: a job MUST NOT start at or after its term, and a
  repeat MUST end at it.

**The "also": a different interval by night.** I recommend no new API. Two
ids, each with a cron, both upserted with the same `ttl`:

```ts
await polls.upsert(`group:${g}:day`, { group: g }, { cron: '*/3 7-21 * * *', timeZone: 'Europe/Moscow', ttl: '14d' })
await polls.upsert(`group:${g}:night`, { group: g }, { cron: '*/30 22-23,0-6 * * *', timeZone: 'Europe/Moscow', ttl: '14d' })
```

The proposed `every: { day, night, from, to }` is a third shape of repeat that
serves one case. If more cases come, a later step could let `cron` take a list
of expressions, the next time being the earliest of them.

**Open.**

- `ttl` and `expiresAt` over the issue's `idle` and `until`: one concept, one
  word, and KV's words. The newcomer check should confirm that `every: '3m',
  ttl: '14d'` reads as "stops after 14 days unless written again".
- Whether an end needs a state of its own (`expired`) rather than
  `cancelled`. I recommend no: one more state across the wire and four SDKs,
  for a watcher alone.

## #75 `keep` per add, zero among them

**What is true today.** Confirmed: a job that fails for good is copied into
`_tinystore_jobs_failed` with its value and any spilled value
(`claim.rs:72`, `FAIL_JOB`). It is kept for the queue's `keep`, a week, and
`get` and pages show it. A done job that `dedupe` holds keeps its value too
(`KEEP_DONE`).

The queue's `keep` already covers most of the ask, because pushes are a queue
of their own: `store.queue('pushes', { keep: '1m', attempts: 3 })` drops a
failed push within a minute or two of maintenance. The repro itself opens
`pushes` with `keep: '7d'`.

```ts
await pushes.add({ to, text }, { keep: '0s' }) // fails for good: gone at once; its watcher sees failed and the error
await reports.add(report, { id: `report:${id}`, keep: '30d' }) // this job's own term, beside the queue's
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

- A job's own `keep` wins over the queue's. When it fails for good, the
  failed row's `until` is the time it failed plus that `keep`. Maintenance
  removes failed rows by `until` where there is one, and by the queue's `keep`
  for rows the release before wrote.
- `keep` of zero is not kept at all. A job that fails for good leaves as a
  done one does, its watcher sees `failed` with the error last, and `get`
  finds nothing. Today a queue's `keep` of zero is accepted and leaves the row
  until the next pass, up to a minute (`maintain.rs`). It becomes "at once"
  for the queue too.
- In Go, `jobs.Keep` and `jobs.Dedupe` become add and set options as well as
  queue options, since one Go type can implement both. This is how
  `jobs.Every` is already a job's and a schedule's.
- **What "gone" means.** A deleted row is unreadable through the store, but
  jobs.db does not run `secure_delete` (nothing in `crates/tinystore/src`
  sets it), so its bytes stay in the file's free pages and the WAL until
  SQLite reuses them. The guide says so plainly. For text that must never rest
  on disk, put a reference in the value, the message's id, and read the text
  in the handler from where it already lives, or from an encrypted bucket.
- Wire: yes. `jobs.Call` 14 `keep`. Migration: 0002 (#73).
- Contract **JOB-20**: a job that failed for good MUST be gone once its own
  `keep`, or its queue's, has passed, and at once for a `keep` of zero.

**Open: `keepValue: false`.** I recommend not building it in this round.
Keeping a failed job's id, state and error without its value means `Job.value`
can be absent: `value: T | undefined` in TypeScript, `Option<V>` in Rust, and
the same in Python and Go. That is a `!` change to the type every program
reads, for one case that a reference in the value covers today. If the owner
wants it, it is a second step of about 3 days, and the name needs the
newcomer check, since a boolean that removes data reads ambiguously.

## #76 `schedule.trigger()`

**What is true today.**

- Confirmed: a schedule has `get`, `runDue`, `stop` and `cancel`
  (`schedule.rs`). The wire refuses every call on a schedule's handle
  (`wire/jobs.rs:330`, "a schedule's one job is its repeat, which no call
  adds, sets or updates"), so no client can move its run.
- Half of the issue's `catchUp: 'once'` already exists. A schedule that
  missed its time while the program was down runs once when the program comes
  back: `register` leaves a job with the same repeat alone (`schedule.rs:209`),
  so its overdue time is due at once. The guide says so
  (`schedules.md:69`).
- **A small bug found on the way:** when the code's repeat changed in the same
  deploy, `register` gives the job the new repeat's next time (`rows::renew`
  with `repeat.next(now)`), and the missed run is lost. The fix is that an
  overdue job stays due now and then follows its new repeat. It goes into the
  same slice.
- A new schedule's first run is at its first time, never at once.

```ts
const night = store.schedule('night', { cron: '30 3 * * *', timeZone: 'Europe/Moscow' }, crawl)
await night.trigger() // one run as soon as a worker is free; 03:30 stays its time
if (!(await night.get())?.lastRun) await night.trigger() // the first deploy: run once if it never ran
```

```python
night = store.schedule("night", crawl, cron="30 3 * * *", time_zone="Europe/Moscow")
await night.trigger()
if not (job := await night.get()) or job.last_run is None:
    await night.trigger()
```

```go
night, err := jobs.OpenSchedule(store, "night", jobs.Cron("30 3 * * *", "Europe/Moscow"))
err = night.Trigger(ctx)
```

```rust
let night = store.schedule("night").cron("30 3 * * *", "Europe/Moscow").work(crawl)?;
night.trigger()?;
```

- `trigger` moves the schedule's next run to now and changes nothing else.
  `run.at` is now. After that run, its times continue as before. A trigger at
  03:29 therefore runs again at 03:30, which the guide says.
- A schedule that is due, or waiting for a retry, runs that run now, its
  attempts going on. A running one runs once more right after the run under
  way, as a `set` of a running job does. It never overlaps itself (JOB-08).
- It answers nothing and needs no worker in the same process: the job is due,
  and whichever worker runs the schedule picks it up. On a copy it is passed
  home: call 8 in `forward.rs`.
- Wire: yes. A new method `jobs.trigger(Handle) -> Empty`, `0x0210`, on a
  schedule's handle only. A queue's handle is `invalid`: a queue's job runs now
  with `update(id, value, { delay: '0s' })`.
- From the command line, if #88 lands (that is #88's design, not this book's):
  `tinystore jobs ./data trigger night`, which writes through the running
  program as #88's other writes do. Its worker then runs it.
- No migration.
- Contract **JOB-21**: `trigger` MUST run its schedule once as soon as a
  worker is free, never beside a run under way, and MUST leave its later
  times as they were.

**Open.**

- `catchUp: 'once'`. I recommend not adding it. Missed runs already run once,
  so a `catchUp` option would read as if they did not without it. The only
  new case, "never ran", is the two lines above with `lastRun` and `trigger`.
  If the owner wants an option, BullMQ's word is `immediately: true`. But in
  BullMQ that runs at every upsert, and here it would run only until the first
  run, which a newcomer may misread.
- `trigger` against BullMQ's `promote` (run a delayed job now). `trigger` is
  what Airflow, Jenkins and CI systems call a run on demand, and the issue's
  own word. I recommend `trigger`.

## Cost and order

| Step | What                                                 | Days, not measured |
|------|------------------------------------------------------|--------------------|
| 1    | #72's `!` and `set` in the guide for "look now"      | 1                  |
| 2    | #76's `trigger` and the lost missed run              | 1–2                |
| 3    | migration 0002, then #73's `dedupe` and #75's `keep` | 3–4                |
| 4    | #71's `upsert`                                       | 3–4                |
| 5    | #74's `ttl` and `expiresAt`, which `upsert` renews   | 3                  |

Steps 1 and 2 touch no format, and either can go first. Step 3 adds the
columns that steps 4 and 5 use. Each step is its own commit, with its guide
and its contract in all four languages.
