# Outcomes and answers

Save a job's result, send permanent failures to another queue, and check uncertain runs before retrying. Use `waitFor` and `answer` to pause a job until a person or webhook replies.

```ts
const failed = store.queue<Failed<Import>>('imports-failed')
const imports = store.queue<Import>('imports', { attempts: 5, failedTo: failed, keepDone: '7d' })

imports.work(async (file, run) => run.done({ rows: await load(file) }))
failed.work(async ({ id, value, error }) => showFailed(id, value, error))

await imports.add({ path: 'rates.csv' }, { id: 'import-1' })
const job = await imports.get('import-1') // { state: 'done', result: { rows: 812 }, … } for a week
```

```python
failed = store.queue("imports-failed", tinystore.Failed[Import])
imports = store.queue("imports", Import, attempts=5, failed_to=failed, keep_done="7d")


async def load_file(file: Import, run: tinystore.Run) -> tinystore.Outcome:
    return run.done({"rows": await load(file)})


async def tell(job: tinystore.Failed[Import], run: tinystore.Run) -> None:
    await show_failed(job.id, job.value, job.error)


imports.work(load_file)
failed.work(tell)

await imports.add(Import(path="rates.csv"), id="import-1")
job = await imports.get("import-1")  # Job(state="done", result={"rows": 812}, …) for a week
```

```go
failed, err := jobs.OpenQueue[jobs.Failure[Import]](store, "imports-failed")
imports, err := jobs.OpenQueue[Import](store, "imports", jobs.Attempts(5), jobs.FailedTo(failed), jobs.KeepDone(7*24*time.Hour))

go imports.Work(ctx, func(ctx context.Context, file Import, run *jobs.Run) error {
	rows, err := load(ctx, file)
	if err != nil {
		return err
	}
	return run.Done(Loaded{Rows: rows})
})
go failed.Work(ctx, func(ctx context.Context, job jobs.Failure[Import], run *jobs.Run) error {
	return showFailed(ctx, job.ID, job.Value, job.Error)
})

_, err = imports.Add(ctx, Import{Path: "rates.csv"}, jobs.ID("import-1"))
job, found, err := imports.Get(ctx, "import-1") // job.Result is {"rows":812} for a week
```

```rust
let failed = store.queue::<Failed<Import>>("imports-failed").open()?;
let week = Duration::from_hours(24 * 7);
let imports = store.queue::<Import>("imports").attempts(5).failed_to(&failed).keep_done(week).open()?;

let loading = imports.work(|file: Import, run| -> Result<Outcome, AppError> {
    Ok(run.done_with(&Loaded { rows: load(&file)? })?)
})?;
let telling = failed.work(|job: Failed<Import>, _run| show_failed(&job))?;

imports.id("import-1").add(&Import { path: "rates.csv".into() })?;
let job = imports.get("import-1")?; // job.result is {"rows": 812} for a week
```

## Keep a job result

Return `run.done(result)` to save a JSON result with a done job. Jobs with an id and a result stay for one hour by default.

```ts
const sums = store.queue<number[]>('sums')
sums.work((numbers, run) => run.done(numbers.reduce((a, b) => a + b)))

await sums.add([20, 22], { id: 'sum-1' })
for await (const job of sums.watch('sum-1')) console.log(job.state) // ends when the job is done
const sum = (await sums.get('sum-1'))?.result // 42, for an hour
```

```python
sums = store.queue("sums", list[int])


async def add_up(numbers: list[int], run: tinystore.Run) -> tinystore.Outcome:
    return run.done(sum(numbers))


sums.work(add_up)

await sums.add([20, 22], id="sum-1")
async for job in sums.watch("sum-1"):  # ends when the job is done
    print(job.state)
job = await sums.get("sum-1")  # job.result is 42, for an hour
```

```go
sums, err := jobs.OpenQueue[[]int](store, "sums")
go sums.Work(ctx, func(ctx context.Context, numbers []int, run *jobs.Run) error {
	sum := 0
	for _, n := range numbers {
		sum += n
	}
	return run.Done(sum)
})

_, err = sums.Add(ctx, []int{20, 22}, jobs.ID("sum-1"))
for job, err := range sums.Watch(ctx, "sum-1") { // ends when the job is done
	fmt.Println(job.State, err)
}
job, found, err := sums.Get(ctx, "sum-1") // job.Result is 42, for an hour
```

```rust
let sums = store.queue::<Vec<i64>>("sums").open()?;
let worker = sums.work(|numbers: Vec<i64>, run| run.done_with(&numbers.iter().sum::<i64>()))?;

sums.id("sum-1").add(&vec![20, 22])?;
for job in sums.watch("sum-1") {
    println!("{:?}", job?.state); // ends when the job is done
}
let job = sums.get("sum-1")?; // job.result is 42, for an hour
```

| Option     | Keeps the done job              | Holds its id               |
|------------|---------------------------------|----------------------------|
| neither    | 1 hour, if it has a result      | no                         |
| `keepDone` | for the span, `'0s'` keeps none | no                         |
| `dedupe`   | for the span                    | yes: `add` returns `false` |
| both       | for the longer span             | for `dedupe`'s span        |

Done jobs without an id are never kept. In Rust, call `run.done_with(&result)?`.

## Route failures with `failedTo`

The store adds a failed job to `failedTo` in the same commit that fails it. A crash cannot lose or duplicate that entry.

| Field      | Value                                      |
|------------|--------------------------------------------|
| `id`       | failed job's id, or nothing if it had none |
| `queue`    | source queue name                          |
| `value`    | failed job's value                         |
| `error`    | why the last run failed                    |
| `attempts` | number of attempts made                    |

- This covers last-attempt errors, `run.fail`, process crashes, and `not-done` checks.
- Both queues must be in the same file, either `jobs.db` or one SQL database.
- `maxWaiting` on the failure queue never blocks a failure.
- Repeating jobs move to their next time and are never sent to `failedTo`.

## Check or settle uncertain runs

When a run ends without an answer, a `check` function asks the remote system before retrying.

```ts
courses.work(async course => void (await remote.create(course.name)), {
	check: async course => {
		const found = await remote.find(course.name)
		return found ? { done: found.id } : 'not-done'
	},
})
```

```python
async def create(course: Course, run: tinystore.Run) -> None:
    await remote.create(course.name)


async def check(course: Course, run: tinystore.Run) -> tinystore.Found:
    found = await remote.find(course.name)
    return {"done": found.id} if found else "not-done"


courses.work(create, check=check)
```

```go
err = courses.Work(ctx, create, jobs.Check(func(ctx context.Context, c Course, run *jobs.Run) (jobs.Found, error) {
	id, found, err := remote.Find(ctx, c.Name)
	if err != nil || !found {
		return jobs.FoundNotDone, err
	}
	return jobs.FoundDone(id), nil
}))
```

```rust
let worker = courses
    .check(|course: Course, _run: &Run| -> Result<Found, AppError> {
        match remote.find(&course.name)? {
            Some(id) => Ok(Found::done(id)?),
            None => Ok(Found::NotDone),
        }
    })
    .work(|course: Course, _run| remote.create(&course.name))?;
```

| Check answer              | What happens                                             |
|---------------------------|----------------------------------------------------------|
| `done`, with a result     | marks the job `done` and saves the result                |
| `not-done`                | runs the job now, or fails it if no attempts remain      |
| `unknown`, or check fails | sets the job to `unknown` and checks again after backoff |

- The worker runs `check` only after an error, panic, timeout, or lost worker. It never runs after `run.fail`, `run.retry`, or `run.snooze`.
- Checks do not count as attempts.
- Give every worker on the queue the same `check`. A worker without one retries the job directly.

If a system cannot be checked, pass `'unknown'` so a person can inspect and call `settle`:

```ts
messages.work(send, { check: 'unknown' })

const { items } = await messages.list({ state: 'unknown' }) // for a page that a person reads
await messages.settle('daily:42', { done: 'seen in the chat' }) // or 'not-done'
```

```python
messages.work(send, check="unknown")

page = await messages.list(state="unknown")  # for a page that a person reads
await messages.settle("daily:42", {"done": "seen in the chat"})  # or "not-done"
```

```go
go messages.Work(ctx, send, jobs.CheckUnknown())

page, err := messages.List(ctx, jobs.Unknown) // for a page that a person reads
settled, err := messages.Settle(ctx, "daily:42", jobs.FoundDone("seen in the chat")) // or jobs.FoundNotDone
```

```rust
let worker = messages.check_unknown().work(send)?;

let page = messages.list(&Filter::default().state(State::Unknown))?; // for a page that a person reads
messages.settle("daily:42", Found::done("seen in the chat")?)?; // or Found::NotDone
```

- An `unknown` job holds its id and counts toward `maxWaiting`, but does not block its group.
- A repeating job pauses until it is settled.
- `settle` returns `true` if the job was unknown, or `false` if it was not.

## Wait for a person or webhook

`run.waitFor` ends the run without holding a worker. The job restarts from the top when `answer` arrives or the timeout passes.

```ts
refunds.work(async (refund, run) => {
	const quote = await run.step('quote', () => provider.quote(refund))
	const decision = await run.waitFor<Decision>('approval', { timeout: '7d' })
	if (!decision?.approved) return run.done('refused') // undefined: nobody answered in a week
	return run.done(await provider.pay(quote))
})

await refunds.answer('refund:41', 'approval', { approved: true }) // from the page where a manager clicks
```

```python
async def refund(refund: Refund, run: tinystore.Run) -> tinystore.Outcome:
    quote = await run.step("quote", lambda: provider.quote(refund))
    decision = await run.wait_for("approval", Decision, timeout="7d")
    if decision is None or not decision.approved:  # None: nobody answered in a week
        return run.done("refused")
    return run.done(await provider.pay(quote))


refunds.work(refund)

await refunds.answer("refund:41", "approval", Decision(approved=True))  # from the page where a manager clicks
```

```go
go refunds.Work(ctx, func(ctx context.Context, refund Refund, run *jobs.Run) error {
	quote, err := jobs.Step(ctx, run, "quote", func(ctx context.Context) (Quote, error) { return provider.Quote(ctx, refund) })
	if err != nil {
		return err
	}
	decision, ok, err := jobs.WaitFor[Decision](ctx, run, "approval", jobs.Timeout(7*24*time.Hour))
	if err != nil {
		return err // the run ends here while there is no answer
	}
	if !ok || !decision.Approved { // !ok: nobody answered in a week
		return run.Done("refused")
	}
	return provider.Pay(ctx, quote)
})

first, err := refunds.Answer(ctx, "refund:41", "approval", Decision{Approved: true}) // from the page where a manager clicks
```

```rust
let worker = refunds.work(|refund: Refund, run| -> Result<Outcome, AppError> {
    let quote: Quote = run.step("quote", || provider.quote(&refund))?;
    let decision: Option<Decision> = run.wait_for("approval", Duration::from_hours(24 * 7))?; // the run ends here
    match decision {
        Some(Decision { approved: true }) => Ok(run.done_with(&provider.pay(&quote)?)?),
        _ => Ok(run.done_with(&"refused")?), // None: nobody answered in a week
    }
})?;

refunds.answer("refund:41", "approval", &Decision { approved: true })?; // from the page where a manager clicks
```

- Waiting does not count an attempt and keeps saved steps. Put work before `waitFor` inside steps.
- The job moves to `blocked`, holds its id, and frees its queue and group slots.
- The first answer wins and returns `true`. An answer can arrive before `waitFor` is called.
- Calling `set`, `update`, or `gather` drops saved answers with saved steps.
- Calling `answer` on a finished or missing job fails with a not-found error.

To commit an answer with database rows, open the queue from that database:

```ts
await db.tx(async tx => {
	await tx.exec`insert into approvals (refund, manager) values (${id}, ${manager})`
	await tx.with(refunds).answer(`refund:${id}`, 'approval', { approved: true })
})
```

```python
async def approve(tx: tinystore.SqlTx) -> None:
    await tx.exec("insert into approvals (refund, manager) values (?, ?)", id, manager)
    await tx.with_(refunds).answer(f"refund:{id}", "approval", Decision(approved=True))


await db.tx(approve)
```

```go
err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	if _, err := tx.Exec(ctx, `insert into approvals (refund, manager) values (?, ?)`, id, manager); err != nil {
		return err
	}
	_, err := refunds.In(tx).Answer(ctx, "refund:"+id, "approval", Decision{Approved: true})
	return err
})
```

```rust
db.tx(|tx| -> tinystore::Result<()> {
    tx.exec(sql!("insert into approvals (refund, manager) values (?, ?)", id, manager))?;
    tx.with(&refunds).answer(format!("refund:{id}"), "approval", &Decision { approved: true })?;
    Ok(())
})?;
```

> [!WARNING]
> **Do not catch the waiting signal**
> If your handler catches the error from `waitFor`, the attempt fails instead of waiting.

| Language  | Signal from `waitFor` | What to do                           |
|-----------|-----------------------|--------------------------------------|
| Bun, Node | `WaitingError`        | rethrow it in a catch-all block      |
| Python    | `WaitingError`        | nothing, `except Exception` skips it |
| Go        | `jobs.ErrWaiting`     | return it, bare or wrapped with `%w` |
| Rust      | `Err`                 | return it with `?`                   |

## Limits and defaults

| Setting         | Default or limit                       |
|-----------------|----------------------------------------|
| Result size     | 1 MiB of JSON                          |
| `keepDone`      | 1 hour with a result, none without one |
| Next check wait | queue `backoff`, up to its `max`       |
| Check timeout   | queue `timeout`                        |
| Answer size     | 1 MiB of JSON                          |
| Answer name     | 1 to 256 bytes                         |
| Wait timeout    | none by default                        |

## See also

- [Jobs](README.md): queues, workers, steps, and SQL transactions.
- [Ids and watching](ids-and-watching.md): ids, `keepDone`, `dedupe`, and `watch`.
- [Schedules and alerts](schedules-and-alerts.md): repeating jobs and run history.
