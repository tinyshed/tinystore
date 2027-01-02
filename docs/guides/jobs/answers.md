# Wait for a person

A job can stop in the middle and wait for an answer: a manager's approval, a
webhook from a payment provider, or a reply in a chat. `run.waitFor` ends the
run, and the job starts again when the answer comes. No worker and no thread
is held meanwhile, and the wait survives restarts.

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

## What happens while a job waits

1. The handler reaches `waitFor`, and there is no answer yet. The run ends.
   Its attempt isn't counted, and its [steps](steps.md) are kept.
2. The job's state is `blocked`, and its `waitsFor` is `approval`. It holds its
   id, but no place in its queue or its group.
3. `answer` comes, or the timeout passes. The job runs again **from the start
   of the handler**, and `waitFor` now returns.

Everything before the wait runs twice, so put it in steps.

The timeout counts from the first time the job reached this wait. A retry or a
restart doesn't extend it. Without a timeout, the job waits until an answer
comes.

## Answers

- **The first answer counts.** `answer` returns `true` if the job gets this
  one. It returns `false` if another answer came first, or if the wait was
  already over (contract JOB-33).
- An answer can come before the job reaches its wait. The store keeps it, and
  `waitFor` returns it at once. This is useful for a webhook that is faster
  than your handler.
- An answer to a job that is done, failed, cancelled or never existed fails
  with a not found error.
- The answer is any JSON up to 1 MiB. The name is 1 to 256 bytes. Number the
  names if a job waits more than once: `review:1`, `review:2`.
- If you change the job's value with `set`, `update` or `gather`, its answers
  are dropped with its steps. An approval of the old amount is not an approval
  of the new one.
- On a [copy](../../handbook/nodes/copies.md), `answer` goes to the node where
  the job lives.

Answer inside a transaction to save who approved together with the answer:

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

The queue must be opened from that database, as [Jobs in your
database](your-database.md) shows. In Bun, Python and Go, `store.tx` doesn't
take an `answer` or a `settle`, because it sends its writes only at its commit
and couldn't tell you which answer came first.

## Let the end of the run through

`waitFor` ends the run with an error that your handler must not catch:

| Language  | The run ends with                  | What to do                                   |
|-----------|------------------------------------|----------------------------------------------|
| Bun, Node | `WaitingError` is thrown           | in a `catch` for everything, throw it again  |
| Python    | `tinystore.WaitingError` is raised | nothing: `except Exception` doesn't catch it |
| Go        | an error that is `jobs.ErrWaiting` | return it, wrapped with `%w` or as it is     |
| Rust      | an `Err`                           | return it with `?`                           |

```ts
try {
	await pay(await run.waitFor<Decision>('approval'))
} catch (err) {
	if (err instanceof WaitingError) throw err
	await alertSomebody(err)
}
```

If a handler catches it and goes on, the attempt fails, and the job's error
says so. The store never marks such a job as done.

## Show what waits

```ts
const { items } = await refunds.list({ state: 'blocked' }) // each job's waitsFor says which answer
```

```python
page = await refunds.list(state="blocked")  # each job's waits_for says which answer
```

```go
page, err := refunds.List(ctx, jobs.Blocked) // each job's WaitsFor says which answer
```

```rust
let page = refunds.list(&Filter::default().state(State::Blocked))?; // each job's waits_for says which answer
```

## Limits and defaults

| What             | Limit or default  |
|------------------|-------------------|
| an answer        | 1 MiB of JSON     |
| an answer's name | 1 to 256 bytes    |
| a wait           | no end, `timeout` |

## See also

- [Steps](steps.md): what is kept between two runs of a job.
- [How a job ended](outcomes.md): results, failures, and runs that nobody
  knows the end of.
