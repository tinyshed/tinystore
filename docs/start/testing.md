# Testing

Test your app with a real store, not a mock. The testing module creates temporary directories, moves time, counts calls, and shuffles call order.

```ts
import { openTemp, recordCalls, shuffleCalls } from '@tinyshed/tinystore/testing'

await using store = await openTemp()
const calls = await recordCalls(store, () => app.request('/documents'))
expect(calls.length, calls.summary()).toBeLessThan(10)
```

```python
from tinystore.testing import open_temp, record_calls, shuffle_calls

async with open_temp() as store:
    async with record_calls(store) as calls:
        await client.get("/documents")
    assert len(calls) < 10, calls.summary()
```

```go
store := tinystoretest.Open(t)
calls, err := tinystoretest.RecordCalls(store, func() error { return get(app, "/documents") })
if len(calls) >= 10 {
	t.Fatal(calls.Summary())
}
```

```rust
let store = tinystore::testing::open_temp(Options { background: false, ..Options::default() })?;
// the calls are recorded and ordered in the SDKs alone: see "In Rust" below
```

## Open a store per test

`openTemp` (`open_temp` in Python and Rust, `tinystoretest.Open` in Go) opens an embedded store in a fresh temporary directory. Closing the store removes the directory.

- Use `store.dir` (`store.dir()` in Rust) to inspect files.
- Pass `{ private: true }` (`tinystore.Private()` in Go) to test a child process instead.
- If a file stays open one second after close, close fails with `in use`. Rust fails with `io`, and dropping ignores it. Go fails the test.
- In Rust, enable the `testing` feature in `[dev-dependencies]`.

## Move time with a test clock

Do not sleep in tests. Open a temporary store with `clock` and call `advance` to move expiry, jobs, schedules, and quotas together.

```ts
import { openTemp } from '@tinyshed/tinystore/testing'

await using store = await openTemp({ clock: new Date('2026-10-09T09:00:00Z') })
const reminders = store.queue<Reminder>('reminders')

await reminders.add({ userId: 42, text: 'Call mom' }, { delay: '1h' })
await reminders.runDue(remind) // 0: nothing is due yet
await store.clock.advance('1h')
await reminders.runDue(remind) // 1: it ran
```

```python
from tinystore.testing import open_temp

async with open_temp(clock=datetime(2026, 10, 9, 9, tzinfo=UTC)) as store:
    reminders = store.queue("reminders", Reminder)

    await reminders.add(Reminder(user_id=42, text="Call mom"), delay="1h")
    await reminders.run_due(remind)  # 0: nothing is due yet
    await store.clock.advance("1h")
    await reminders.run_due(remind)  # 1: it ran
```

```go
store := tinystoretest.Open(t, tinystore.Clock(time.Date(2026, 10, 9, 9, 0, 0, 0, time.UTC)))
reminders, err := jobs.OpenQueue[Reminder](store, "reminders")

_, err = reminders.Add(ctx, Reminder{UserID: 42, Text: "Call mom"}, jobs.Delay(time.Hour))
err = reminders.RunDue(ctx, remind) // nothing is due yet
err = store.Clock().Advance(ctx, time.Hour)
err = reminders.RunDue(ctx, remind) // it ran
```

```rust
let clock = Arc::new(TestClock::new(start));
let store = tinystore::testing::open_temp(Options { clock: Some(clock.clone()), background: false, ..Options::default() })?;
let reminders = store.queue::<Reminder>("reminders").open()?;

reminders.delay(Duration::from_hours(1)).add(&reminder)?;
reminders.run_due(remind)?; // 0: nothing is due yet
clock.advance(Duration::from_hours(1));
reminders.run_due(remind)?; // 1: it ran
```

- `runDue` runs jobs that are due now and stops. It never waits for future jobs.
- The test clock never moves backwards.
- A store with `clock` must be `private` or `embedded`, never a shared sidecar.
- In Rust, set `background: false` and run maintenance calls yourself.

## Count calls in a request

`recordCalls` logs every store call made during a block of code, including worker calls. It helps you spot N+1 loops, such as reading one row at a time.

```ts
const calls = await recordCalls(store, async () => {
	const all = await db.all<Page>`select id from pages`
	for (const { id } of all) await db.one`select title from pages where id = ${id}`
})
calls[0] // { method: 'sql.all', name: 'app', text: 'select id from pages', inTx: false, place: 'src/pages.ts:14', took: 0.9 }
console.log(calls.summary())
```

```python
async with record_calls(store) as calls:
    for row in await db.all("select id from pages"):
        await db.one("select title from pages where id = ?", row["id"])
calls[0]  # Call(method='sql.all', name='app', text='select id from pages', in_tx=False, place='src/pages.py:14', ...)
print(calls.summary())
```

```go
calls, err := tinystoretest.RecordCalls(store, func() error {
	ids, err := sqldb.All[int](ctx, db, "select id from pages")
	for _, id := range ids {
		_, err = sqldb.Scalar[string](ctx, db, "select title from pages where id = ?", id)
	}
	return err
})
fmt.Println(calls.Summary())
```

```text
51 calls
  ×50 sql.one app select title from pages where id = ?  (9 ms, src/pages.ts:15)
   ×1 sql.all app select id from pages  (0.9 ms, src/pages.ts:14)
```

Each call records `method`, `name`, `text` with `?` placeholders (never values), `inTx`, `place`, and `took`. It skips internal calls like opening handles, logger writes, and lock renewals.

`place` is missing inside `db.tx` or `db.each` in Bun, and inside `asyncio.gather` or `tinystore.sync` in Python. In Rust, use `self_metrics` instead of `recordCalls`. It counts commits and writes, but not reads.

## Shuffle call order and lose answers

`shuffleCalls` runs your test many times with different request and answer orders to catch races. It exists in TypeScript and Python only. Go goroutines and Rust direct calls have no single event loop to pause.

```ts
test('one build at a time', () =>
	shuffleCalls({ runs: 200 }, async store => {
		let builds = 0
		const get = keeper(store.bucket<string>('kept'), async () => `built ${++builds}`)
		await Promise.all([get('k'), get('k'), get('k')])
		expect(builds).toBe(1)
	}))
```

```python
async def one_build(store: TempStore) -> None:
    builds = 0

    async def build() -> str:
        nonlocal builds
        builds += 1
        return f"built {builds}"

    get = keeper(store.bucket("kept", str), build)
    await asyncio.gather(get("k"), get("k"), get("k"))
    assert builds == 1


async def test_one_build_at_a_time() -> None:
    await shuffle_calls(one_build, runs=200)
```

When a run fails, it prints the seed and the call order. Pass `seed` to replay that exact order. Only store calls are ordered, so a timer or a `fetch` can still change it.

```ts
await shuffleCalls({ seed: 1 }, async store => { … })
```

```python
await shuffle_calls(one_build, seed=1)
```

- `runs` defaults to 100, and `durability` defaults to `'os'` for speed.
- Add `faults: true` to drop about one in eight write answers while keeping the write on disk. This tests how your code handles `OutcomeUnknownError`, when a write may already be saved.

```ts
await shuffleCalls({ runs: 200, faults: true }, async store => {
	const orders = store.bucket<Order>('orders')
	await placeOrder(orders, order) // must handle OutcomeUnknownError
	expect(await orders.get(order.id)).toEqual(order)
})
```

```python
async def placed(store: TempStore) -> None:
    orders = store.bucket("orders", Order)
    await place_order(orders, order)  # must handle OutcomeUnknownError
    assert await orders.get(order.id) == order


await shuffle_calls(placed, runs=200, faults=True)
```

In Go, use `go test -race` and concurrent goroutines. In Rust, use `self_metrics` for write counts and `loom` or `shuttle` for scheduling.

A test may start your program as a child process with its own sidecar. After that program has ended, stop the sidecar before you delete the directory:

```sh
tinystore stop ./test-data && rm -r ./test-data
```

## Limits and defaults

| Setting                     | Value                      |
|-----------------------------|----------------------------|
| `openTemp` mode             | `embedded`                 |
| Close wait for held files   | 1 s                        |
| `shuffleCalls` default runs | 100                        |
| `shuffleCalls` durability   | `os`                       |
| `faults: true` drop rate    | about 1 in 8 write answers |

## See also

- [Jobs](../jobs/README.md): retries, steps, schedules, and workers.
- [Connect](connect.md): `private`, `embedded`, and sidecar modes.
- [Records](../records/reading.md): request call summaries in production.
- [Metrics](../metrics/prometheus-and-self-metrics.md): `self_metrics` in Rust.
