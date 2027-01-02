# How a job ended

A handler can answer with a result, and the store keeps it with the done
job. A job that fails for good can go to a second queue, which tells your
program about it. If a run ends and nobody knows whether its work was done,
the worker can ask a `check` before it runs the job again. Use these for
imports with a status page, payments, messages, and every call to a system
that you don't own.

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

## Keep a result

A job with an id and a result is kept for an hour after it is done, so that
your program can read the result:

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

- Return `run.done(result)` to end the job with a result, any JSON up to
  1 MiB. In Rust the call is `run.done_with(&result)?`. What a handler
  returns in any other way is ignored.
- `get`, `watch` and a list of done jobs show it as `result`, for as long as
  the done job is kept (contract JOB-29).
- **The hour is the default.** To keep a result for another time, set
  `keepDone` or `dedupe`. The same is true for a result that a
  [check](#ask-before-doing-it-twice) or `settle` gives.
- A job that ends without a result is gone at once, unless `keepDone` or
  `dedupe` keeps it.
- A job without an id is never kept, because nothing could ask for it.

| Option     | Keeps the done job              | Holds its id                       |
|------------|---------------------------------|------------------------------------|
| neither    | for an hour, if it has a result | no: an `add` of the id adds a job  |
| `keepDone` | for the span, `'0s'` not at all | no: an `add` of the id adds a job  |
| `dedupe`   | for the span                    | yes: an `add` of the id is `false` |
| both       | for the longer one              | for `dedupe`'s                     |

`list({ state: 'done' })` lists the done jobs that are kept. A list without a
state leaves them out, as it always did.

## Tell somebody that a job failed for good

`failedTo` names a second queue. The store adds a job to it in the same
commit that fails the first one, so a crash can't lose it and can't send it
twice (contract JOB-30). It works for every way to fail: an error on the last
attempt, `run.fail`, a run whose process died, and a check that says the work
was not done. A `catch` in your handler never sees the third one.

| Field      | Contains                                                  |
|------------|-----------------------------------------------------------|
| `id`       | the failed job's id, or nothing if it had none            |
| `queue`    | the queue it failed in, so that many queues can share one |
| `value`    | the failed job's value                                    |
| `error`    | why its last run failed                                   |
| `attempts` | how many attempts it had                                  |

- The type is `Failed<T>` in TypeScript, `tinystore.Failed[T]` in Python,
  `jobs.Failure[T]` in Go and `jobs::Failed<T>` in Rust.
- Both queues must be in the same file, the store's `jobs.db` or one
  database's. A queue from another file, or the queue itself, is `invalid`.
- The second queue's `maxWaiting` never refuses a failure.
- A repeating job whose run failed goes on with its next time, so it is not
  added.
- `run.lastAttempt` tells a handler whether this is the last attempt. Use it
  for a last try in another way, and use `failedTo` to record the failure.

## Ask before doing it twice

A queue runs each job at least once. If a handler throws after it called a
payment provider, the store can't know whether the payment went through. Give
the worker a `check`, and it asks before the next run.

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

The worker asks the check only if the last run ended without an answer
(contract JOB-31):

| The last run                                     | Is the check asked? |
|--------------------------------------------------|---------------------|
| threw, panicked, or passed its timeout           | yes                 |
| lost its process, or its worker lost the store   | yes                 |
| returned `run.fail`, `run.retry` or `run.snooze` | no                  |
| there was none                                   | no                  |

So return an answer when you know that nothing happened. For a 403, return
`run.fail`. For a 429, return `run.snooze`.

| The check answers           | The job                                               |
|-----------------------------|-------------------------------------------------------|
| done, with a result         | is done, and keeps the result                         |
| not done                    | runs now, or fails for good if it has no attempt left |
| unknown, or the check fails | becomes `unknown`, and the check is asked again later |

- A job past its last attempt is checked too. It fails only if the check says
  that the work was not done.
- The wait between two checks grows up to the queue's `backoff.max`. A check
  doesn't count as an attempt.
- Give every worker of the queue the same check. A worker without one runs
  the job again.

## Settle a job that is unknown

Some systems can't be asked. Pass `'unknown'` instead of a function, and a job
whose run ended without an answer is never run a second time by itself. A
person looks, and your program calls `settle`.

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

- `settle` returns `true` if the job was unknown, and `false` if it wasn't,
  for example because somebody else settled it first.
- After "not done", the job runs again. If it has no attempt left, it fails
  for good, and goes to `failedTo`.
- **An unknown job holds its id.** An `add` of the same id returns `false`,
  because a second job could do the work twice (contract JOB-32).
- **It doesn't hold its group's place.** Other jobs of the same customer run
  on. A person may need days, and one lost answer must not stop the rest.
- It counts towards `maxWaiting`. A `ttl` or `expiresAt` ends it like any
  other job. `set` and `cancel` work on it too.
- A repeating job that is unknown doesn't repeat until it is settled.

## Limits and defaults

| What                  | Limit or default                             |
|-----------------------|----------------------------------------------|
| a result              | 1 MiB of JSON                                |
| `keepDone`            | 1 hour with a result, not kept without one   |
| the next check        | after the queue's `backoff`, up to its `max` |
| a check's own timeout | the queue's `timeout`                        |

## See also

- [Wait for a person](answers.md): a run that ends until an answer comes.
- [Steps](steps.md#retry-snooze-and-fail): what each answer of a handler does.
- [Schedules](schedules.md#the-runs-of-a-schedule): the history of each run.
- [How a job lives](../../handbook/inside/how-a-job-lives.md): the states, and
  what a crash does.
