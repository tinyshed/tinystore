# Jobs

Send emails, call slow APIs, or run tasks outside a request with the Jobs engine. Each queue saves jobs in `jobs.db` or your SQL database, retries failed runs, and keeps finished steps.

```ts
const emails = store.queue<Email>('emails', { attempts: 5, concurrency: 4 })

await emails.add({ to: 'ada@example.com', subject: 'Welcome' }, { delay: '1m' })
emails.work(async (email, run) => {
	const body = await run.step('render', () => render(email))
	await smtp.send(email.to, body)
})
```

```python
emails = store.queue("emails", Email, attempts=5, concurrency=4)

await emails.add(Email(to="ada@example.com", subject="Welcome"), delay="1m")


async def send(email: Email, run: tinystore.Run) -> None:
    body = await run.step("render", lambda: render(email))
    await smtp.send(email.to, body)


emails.work(send)
```

```go
emails, err := jobs.OpenQueue[Email](store, "emails", jobs.Attempts(5), jobs.Concurrency{Total: 4})

_, err = emails.Add(ctx, Email{To: "ada@example.com", Subject: "Welcome"}, jobs.Delay(time.Minute))
err = emails.Work(ctx, func(ctx context.Context, email Email, run *jobs.Run) error {
	body, err := jobs.Step(ctx, run, "render", func(ctx context.Context) (string, error) { return render(email) })
	if err != nil {
		return err
	}
	return smtp.Send(ctx, email.To, body)
})
```

```rust
let emails = store.queue::<Email>("emails").attempts(5).concurrency(Concurrency::total(4)).open()?;

emails.delay(Duration::from_mins(1)).add(&Email { to: "ada@example.com".into(), subject: "Welcome".into() })?;
let worker = emails.work(|email: Email, run| -> Result<(), AppError> {
    let body: String = run.step("render", || render(&email))?;
    smtp.send(&email.to, &body)
})?;
```

In Python, a plain `def` handler runs in a thread and calls `run.step` without `await`. See [Python without asyncio](../start/python-sync.md).

## How a job runs and recovers

A job is saved to disk before `add` returns. Due jobs start in the order of their time.

```mermaid
flowchart TB
  add([add]) -->|delay or at| scheduled(scheduled)
  add -->|now| waiting(waiting)
  scheduled -->|due| waiting
  waiting -->|a worker claims it| running(running)
  running -->|"retry, snooze, lease ended"| scheduled
  running -->|returns| done(done)
  running -->|"throws past its attempts<br>or fail()"| failed(failed)
  running -->|"waitFor()"| blocked(blocked)
  blocked -->|"answer or timeout"| waiting
  running -->|"no answer"| unknown(unknown)
  unknown -->|"settled as done"| done
  unknown -->|"settled as not done"| waiting
```

When a worker claims a job, it takes a 30-second lease (a timed claim on that job). It renews the lease every 15 seconds. The attempt counts when claimed, before your handler runs. If the lease expires and another worker takes the job, the old worker's settlement changes nothing.

| When the crash happens                | What happens next                                           |
|---------------------------------------|-------------------------------------------------------------|
| before `add` returned                 | the job may or may not exist, and `get` tells you           |
| after `add`, before any worker        | the job waits on disk and runs when a worker starts         |
| while the handler runs, before a step | the lease expires, and the job retries from the top         |
| after a step was saved                | the next attempt reuses the saved step answer               |
| after the handler, before settling    | the job runs again                                          |
| the whole store process dies          | the next open ends every lease that process held right away |

If a handler crashes the process every time, it still hits `attempts` and fails for good. A repeating job moves to its next run instead, and keeps the error.

> [!WARNING]
> **Jobs run at least once**
> A crash after your work finishes but before the job settles runs the job again. Make external writes safe to repeat, or add a `check` from [Outcomes and answers](outcomes-and-answers.md).

## Save steps across retries

Use `run.step` to save a piece of work as JSON across attempts.

```ts
agents.work(async (question, run) => {
	const found = await run.step('search', () => search(question.text))
	const answer = await run.step('answer', () => model.answer(question.text, found))
	await reply(question.chat, answer)
})
```

```python
async def answer(question: Question, run: tinystore.Run) -> None:
    found = await run.step("search", lambda: search(question.text))
    reply_text = await run.step("answer", lambda: model.answer(question.text, found))
    await reply(question.chat, reply_text)


agents.work(answer)
```

```go
err = agents.Work(ctx, func(ctx context.Context, q Question, run *jobs.Run) error {
	found, err := jobs.Step(ctx, run, "search", func(ctx context.Context) ([]Doc, error) { return search(ctx, q.Text) })
	if err != nil {
		return err
	}
	answer, err := jobs.Step(ctx, run, "answer", func(ctx context.Context) (string, error) { return model.Answer(ctx, q.Text, found) })
	if err != nil {
		return err
	}
	return reply(ctx, q.Chat, answer)
})
```

```rust
let worker = agents.work(|question: Question, run| -> Result<(), AppError> {
    let found: Vec<Doc> = run.step("search", || search(&question.text))?;
    let answer: String = run.step("answer", || model.answer(&question.text, &found))?;
    reply(&question.chat, &answer)
})?;
```

- Each step runs once per job across retries and restarts.
- If a run dies before saving a step answer, that step runs again.
- Name steps uniquely inside one job. In a loop, use names like `tool:1` and `tool:2`.
- Waiting for an answer keeps saved steps.
- Ending a job, repeating it, changing its value, or growing a gathered list drops saved steps.

In Go, call `jobs.Step(ctx, run, name, fn)` as a package function.

## Retry, snooze, and fail

A handler's return value controls what happens to the job next.

```ts
pushes.work(async (push, run) => {
	const answer = await provider.send(push)
	if (answer.unknownToken) return run.fail('the provider no longer knows this token')
	if (answer.retryAt) return run.snooze(answer.retryAt)
})
```

```python
async def send(push: Push, run: tinystore.Run) -> tinystore.Outcome | None:
    answer = await provider.send(push)
    if answer.unknown_token:
        return run.fail("the provider no longer knows this token")
    if answer.retry_at:
        return run.snooze(answer.retry_at)
    return None
```

```go
err = pushes.Work(ctx, func(ctx context.Context, p Push, run *jobs.Run) error {
	answer, err := provider.Send(ctx, p)
	switch {
	case err != nil:
		return err
	case answer.UnknownToken:
		return run.Fail("the provider no longer knows this token")
	case !answer.RetryAt.IsZero():
		return run.SnoozeUntil(answer.RetryAt)
	}
	return nil
})
```

```rust
let worker = pushes.work(|push: Push, run| -> Result<Outcome, AppError> {
    let answer = provider.send(&push)?;
    if answer.unknown_token {
        return Ok(run.fail("the provider no longer knows this token"));
    }
    if let Some(retry_at) = answer.retry_at {
        return Ok(run.snooze(retry_at)); // a SystemTime, or a Duration from now
    }
    Ok(run.done())
})?;
```

| Handler result              | What happens                                                |
|-----------------------------|-------------------------------------------------------------|
| returns                     | job finishes as `done`                                      |
| returns `run.done(result)`  | job finishes as `done` with a saved result                  |
| throws or returns an error  | retries after backoff, then fails for good after `attempts` |
| returns `run.retry('10m')`  | retries in 10 minutes and counts an attempt                 |
| returns `run.snooze('10m')` | retries in 10 minutes and does not count an attempt         |
| returns `run.fail(reason)`  | fails for good now with that error                          |
| calls `run.waitFor(name)`   | waits for an answer and does not count an attempt           |

`run.retry`, `run.snooze`, and `run.fail` tell the store your work did not finish. An error does not, so it leaves an unknown mark for a worker's `check`.

## Commit a job with SQL rows

Open a queue from your database with `db.queue` to commit rows and jobs in one atomic write. No outbox table is needed.

```ts
const db = await store.database('app', { migrations: `${import.meta.dirname}/migrations` })
const indexing = db.queue<{ noteId: number }>('indexing')

await db.tx(async tx => {
	const note = await tx.exec`insert into notes (body) values (${body})`
	await tx.with(indexing).add({ noteId: note.lastInsertRowid }) // commits with the row, or not at all
})
indexing.work(async ({ noteId }) => index(noteId))
```

```python
db = await store.database("app", migrations=Path(__file__).parent / "migrations")
indexing = db.queue("indexing", Index)


async def save(tx: tinystore.SqlTx) -> None:
    note = await tx.exec("insert into notes (body) values (?)", body)
    await tx.with_(indexing).add(Index(note_id=note.last_insert_rowid))


await db.tx(save)
```

```go
db, err := sqldb.Open(ctx, store, "app", sqldb.Migrations(os.DirFS("migrations")))
indexing, err := jobs.OpenQueue[Index](db, "indexing")

err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	note, err := tx.Exec(ctx, `insert into notes (body) values (?)`, body)
	if err != nil {
		return err
	}
	_, err = indexing.In(tx).Add(ctx, Index{NoteID: note.LastInsertRowid})
	return err
})
```

```rust
let db = store.database("app").migrations("migrations").open()?;
let indexing = db.queue::<Index>("indexing").open()?;

db.tx(|tx| -> tinystore::Result<()> {
    let note = tx.exec(sql!("insert into notes (body) values (?)", body))?;
    tx.with(&indexing).add(&Index { note_id: note.last_insert_rowid })?;
    Ok(())
})?;
```

A worker never sees the job before the transaction commits. These jobs share the database's writer. If you use `failedTo`, open that queue from the same database.

When a job does not depend on a read, use `adding` inside `db.batch`. See [SQL](../sql/README.md).

## Limit concurrency and rate

Limit how many jobs run at once, or how many start each second, across the whole queue or per group.

```ts
const refreshes = store.queue<Refresh>('refreshes', { concurrency: { total: 8, group: 2 } })
const telegram = store.queue<Message>('telegram', { rate: '30/s', groupRate: '1/s' })

await refreshes.add({ dataset: 3 }, { group: 'db:42' }) // at most 2 of db:42 at once
```

```python
refreshes = store.queue("refreshes", Refresh, concurrency=tinystore.Concurrency(total=8, group=2))
telegram = store.queue("telegram", Message, rate="30/s", group_rate="1/s")

await refreshes.add(Refresh(dataset=3), group="db:42")  # at most 2 of db:42 at once
```

```go
refreshes, err := jobs.OpenQueue[Refresh](store, "refreshes", jobs.Concurrency{Total: 8, Group: 2})
telegram, err := jobs.OpenQueue[Message](store, "telegram", jobs.Rate(30, time.Second), jobs.GroupRate(1, time.Second))

_, err = refreshes.Add(ctx, Refresh{Dataset: 3}, jobs.Group("db:42")) // at most 2 of db:42 at once
```

```rust
let refreshes = store.queue::<Refresh>("refreshes").concurrency(Concurrency::total(8).group(2)).open()?;
let telegram = store.queue::<Message>("telegram").rate(30, Duration::from_secs(1)).group_rate(1, Duration::from_secs(1)).open()?;

refreshes.group("db:42").add(&Refresh { dataset: 3 })?; // at most 2 of db:42 at once
```

| Option                                | Limit                                                    |
|---------------------------------------|----------------------------------------------------------|
| `concurrency: 8`                      | 8 jobs running at once across all workers                |
| `concurrency: { total: 8, group: 2 }` | 8 in total and 2 per group                               |
| `group: 1`                            | one job per group at a time, in order                    |
| `rate: '30/s'`                        | 30 job starts per second, including retries              |
| `groupRate: '1/s'`                    | 1 job start per second per group                         |
| worker `concurrency`                  | max jobs this worker runs at once, under the queue limit |

- Without `concurrency`, a worker runs one job at a time.
- A claim counts live leases across every process in one transaction, so two processes never exceed `concurrency`.
- Groups stop one large customer backlog from blocking everyone else.
- `rate` and `groupRate` count per process in memory. Two processes can start up to twice the rate, and restarts clear the count.

## Limits and defaults

| Setting         | Default or limit                           |
|-----------------|--------------------------------------------|
| `attempts`      | 10                                         |
| `backoff`       | 1 s, doubling up to 1 h, plus or minus 10% |
| `timeout`       | 1 minute per run                           |
| Lease           | 30 s, renewed every 15 s                   |
| Step answer     | 1 MiB of JSON                              |
| Failed job keep | 7 days                                     |

## See also

- [Ids and watching](ids-and-watching.md): deduplicate, upsert, cancel, list, and watch jobs.
- [Outcomes and answers](outcomes-and-answers.md): keep results, route failures, check unknown runs, and wait for replies.
- [Schedules and alerts](schedules-and-alerts.md): cron schedules, `gather`, quiet hours, and alerts.
- [Rust with async](../start/rust-async.md): `aio` workers, `until`, and dropped futures.
