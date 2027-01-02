# Testing

A test of a program that uses TinyStore opens a real store, not a mock. The
testing module gives each test a store of its own, tells you which calls a
piece of work made, and runs a test again and again with the answers in
another order, so that it finds the races that one order hides.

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

## A store for each test

`openTemp` (`open_temp` in Python and Rust, `tinystoretest.Open` in Go)
opens a store in a new, empty directory under the system's temporary one,
named `tinystore-` and a random part. Its close removes the directory
(contract STORE-12): `await using` in Bun and Node, `async with` in Python,
`t.Cleanup` in Go, the drop in Rust. `store.dir` (`store.dir()` in Rust)
gives the path for a test that looks at its files.

- It opens embedded, with no process and no socket, the fastest way.
  `{ private: true }` (`tinystore.Private()` in Go) tests a child instead.
  Every other option of `open` passes through. `clock` is the one that tests
  use most, and [Testing jobs](jobs/testing.md) shows it.
- A file still held a second after the close fails the close, `in use` in
  Bun, Node and Python, `io` in Rust, and the test in Go: the test leaked a
  handle. In Rust, a drop says nothing. Call `close()` for the error.
- Rust needs the crate's `testing` feature, in `[dev-dependencies]`.

## Count the calls of a request

A loop that reads one row at a time looks the same on the screen as one read.
`recordCalls` runs your code and returns every call the store received
meanwhile, in the order they were made.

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

| Field    | What it says                                                                                      |
|----------|---------------------------------------------------------------------------------------------------|
| `method` | the call, such as `kv.get` or `jobs.add`, and for SQL the kind of statement, such as `sql.all`    |
| `name`   | the bucket, the database or the queue                                                             |
| `text`   | the SQL statement with a `?` for each value, and never the values                                 |
| `inTx`   | whether a transaction made the call                                                               |
| `place`  | the line of your program that made the call, when the runtime knows it                            |
| `took`   | how long the answer took: milliseconds in TypeScript, a `timedelta` in Python, a `Duration` in Go |

- Every engine is counted, because a bucket read in a loop is the same
  mistake. `summed()` gives the lines of the summary as data.
- A transaction is one call, `sql.tx`, and each statement inside it is
  another with `inTx`. The time of `sql.tx` includes its statements.
- A subscription or a worker stays open, so its `took` ends at the first
  answer.
- The recording leaves out what the SDK does for itself: opening a handle, a
  logger's writes, a lock's renewals.
- It records the calls of the whole store until your code returns, also those
  of a worker that runs meanwhile.

`place` is missing where the runtime has lost the caller. Bun doesn't keep it
for a statement inside `db.tx` or for a loop over `db.each`. Python doesn't
have it for a call that a task makes by itself, as in
`asyncio.gather(bucket.get("a"))`, or for a call through `tinystore.sync`.

## Try other orders

Two requests that run at once have many possible orders, and a test sees one
of them. This function builds an answer once and keeps it. It looks right, and
its test passes every time:

```ts
function keeper(bucket: Bucket<string>, build: () => Promise<string>) {
	const running = new Map<string, Promise<string>>()
	return async (key: string) => {
		const kept = await bucket.get(key)
		if (kept !== undefined) return kept
		const other = running.get(key)
		if (other) return other
		const run = build().then(async value => {
			await bucket.set(key, value)
			running.delete(key)
			return value
		})
		running.set(key, run)
		return run
	}
}
```

`shuffleCalls` runs the test many times, each time on a new store that answers in
another order:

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

It stops at the first run that fails and throws your test's own error. The
message, or the error's note in Python, also has the seed and the calls in the
order they went:

```text
failed on run 1 of 200; the same order again: shuffleCalls({ seed: 1 }, …)
the calls in the order they went:
  2 kv.get kept k  asked
  1 kv.get kept k  asked
  2 kv.get kept k  answered, found: false
  4 kv.set kept k  asked
  4 kv.set kept k  answered, written: true
  1 kv.get kept k  answered, found: false
  5 kv.set kept k  asked
```

Each call has a number. Call 1 read the key before call 4 saved the answer,
but your program got that read's answer after it. By then the first build had
left `running`, so the function built again. To see the same order again while
you fix the code, give its seed:

```ts
await shuffleCalls({ seed: 1 }, async store => { … })
```

```python
await shuffle_calls(one_build, seed=1)
```

- `runs` is 100 unless you set it. The first run has the seed 1, and each run
  after it takes the next number, so every test run tries the same orders.
  Set another first `seed` to try others.
- Every option of `open` passes through to the store of each run. The runs
  don't wait for the disk, because `durability` is `'os'` unless you set it.
- `openTemp({ order: 7 })` (`open_temp(order=7)` in Python) opens one store
  with the order of a seed, for a loop of your own.

### What it orders

The testing module holds every request before it reaches the store and every
answer before it reaches your program. It lets one of them go at a time, and
the seed picks which. A job that a worker receives and a message that a
subscription receives wait for their turn too. A server may run and answer
calls in any order, so every order it tries can also happen in production. On
a Windows PC with Bun 1.5.0, 200 runs of the test above took 3.3 seconds,
and 62 of them found the second build.

- Only the calls of the store are ordered. A timer or a `fetch` comes when it
  comes, so a test that uses them may not repeat its order.
- A call may have to wait for another one, such as a lock that is held. The
  test doesn't stop there: other calls go first, and the waiting call gets its
  turn when it is answered. Such a test is slower, because the module has to
  wait a few milliseconds to see that the call waits.
- A lease that runs out isn't tried. Move the store's `clock` in the test for
  that.

### Lose an answer

When a connection breaks after a write, the program can't know whether the
write happened. It gets an `OutcomeUnknownError`, and few tests ever see one.
With `faults: true`, a write loses its answer now and then, about one in eight.
The write itself is done:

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

### In Go

Go has `RecordCalls` and no `shuffleCalls`. Bun, Node and Python run a program on
one event loop, so the module can see when the program has nothing left to do
and let the next answer go. Goroutines run in parallel, and nothing tells a
library that all of them are waiting, so a seed couldn't repeat an order. Use
the race detector, `go test -race`, and tests that run the same code from many
goroutines.

### In Rust

A Rust program calls the engines directly, with no protocol between them, so
there is no one place where its calls can be recorded or held. To see how many
commits and writes a piece of work made, open the store with `self_metrics`
and read [the store's own metrics](metrics/self-metrics.md). They don't count
reads. For orders, use a scheduler made for Rust, such as `loom` or `shuttle`.

## A test that starts your program

A program that you start as a child process opens its own store, so
`openTemp` can't remove it. Its sidecar stays for 30 seconds after the program
ends, and on Windows it holds the store's files. Stop the sidecar, then remove
the directory:

```sh
tinystore stop ./test-data && rm -r ./test-data
```

`stop` returns once the store is closed, so the directory can go at once
(contract CLI-03). Run it after every program that uses the directory has
ended, because a client that still works starts a new sidecar.

## See also

- [Testing jobs](jobs/testing.md): a clock that the test moves, and `runDue`.
- [Traces](records/traces.md#the-calls-of-a-request): the same summary for a
  request in production.
