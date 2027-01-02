# Python without asyncio

Django, Flask, Celery tasks, cron jobs and scripts are plain Python: no event
loop runs in them. `tinystore.sync` gives them every engine of TinyStore with
calls that block, so that you write `settings.get("theme")` without `await`.

This page is about Python only. In Go and blocking Rust every call blocks
already, and a Bun or Node program always has its event loop. The examples on
this page show only Python for that reason.

```python
import tinystore.sync as tinystore

store = tinystore.open("data")  # one for the process, called from any thread

settings = store.bucket("settings", str)
settings.set("theme", "dark")
settings.get("theme")  # 'dark'

with store.lock("syncs").hold(f"account:{account}"):
    refresh(account)

db = store.database("app", migrations="migrations")
with db.tx() as tx:  # commits at the block's end, and an exception rolls back
    tx.exec("insert into orders (item) values (?)", item)

for order in db.each(Order, "select * from orders"):
    print(order)

store.close()
```

The module has the names, the options and the errors of `tinystore`, so every
guide and the [Python reference](../../reference/python/store.md) apply to
it. Leave out the `await`, and write `with` for `async with` and `for` for
`async for`. An error class is the same class in both modules. A test opens a
store of its own with `tinystore.sync.testing.open_temp()`.

## Who owns the store

Open the store once in each process and keep it in a module, because `open`
costs more than a call. Any thread may use it and every handle opened from
it. All stores of a process share one event loop on one background thread,
which starts with the first call and ends with the process. TinyStore renews
a held lock on that thread too, while your block runs.

If the program ends without `store.close()`, TinyStore closes the store for
it, so that the last log lines and counts are kept. It waits five seconds at
most. A job whose handler still runs then runs again later. Ctrl-C ends any
call that waits.

An async program needs one rule as well: a store belongs to the event loop
that it was opened in. Open it once inside `asyncio.run(main())`, and never
call `asyncio.run` for each call.

## Jobs run in threads

```python
def refresh(account: int, run: tinystore.Run) -> None:
    profile = run.step("fetch", lambda: requests.get(url_of(account), timeout=10).json())
    Account.objects.filter(id=account).update(profile=profile)


syncs = store.queue("syncs", int)
worker = syncs.work(refresh, concurrency=4)  # returns at once
syncs.add(42)
```

Each run of a handler takes a thread, as many at once as the queue and the
worker allow. The handler ends its run by what it returns or raises, as an
async one does: an exception retries the job, and `return run.snooze("1h")`
runs it again later. Handlers of schedules, alerts and channels run in
threads too.

Leave `run` out when the handler does not use it: `def refresh(account: int)`
works, and so does a schedule's handler or an alert's check with no parameter.

Python cannot stop a thread. When a run passes its timeout, or a cancel takes
its job, two things happen: `run.stopped` becomes `True`, and the next call
of the store that the handler makes raises `CallCancelledError`. Check
`run.stopped` in a long loop, and give network calls a timeout of their own. A
worker waits ten seconds more for a handler that it told to stop. After that
it retries the job, although the old thread may still run.

A function that you give to a call runs in the thread that makes the call:
`once.run`, `get_or_create`, `run.step`, `bucket.update`, `db.tx(fn)` and
`store.tx(fn)`. An ORM therefore finds the connection that it keeps for that
thread. The one exception is the build that `once.fetch` starts for a stale
answer, which runs in the background in a thread of its own.

## Processes that fork

Celery's default pool and `gunicorn --preload` load your code and then fork.
A fork copies neither the background thread nor the connection, so a store
opened before the fork fails in the child with `ClosedError`, which says so.
Open the store in each child instead:

```python
from celery.signals import worker_process_init

store: tinystore.Store


@worker_process_init.connect
def open_store(**_: object) -> None:
    global store
    store = tinystore.open("data")
```

With gunicorn, open it in the `post_fork` hook. Leave out `embedded=True`
when several processes share the directory: each of them then reaches the same
[sidecar](directory.md). A logger or a metrics counter made from the parent's store keeps
nothing in the child, so make those after the fork too.

## Inside async code

Inside a running event loop every call of `tinystore.sync` raises
`InvalidError`, because it would block the loop. Use `tinystore` and `await`
there. A notebook runs its cells inside a loop, so use `tinystore` with
`await` in a notebook as well.

The async module takes plain functions for work that blocks. A plain `def`
given to `work`, `run_due`, `schedule`, `alert`, `db.tx` or `store.tx` runs in
a thread, and its `run` or `tx` is the one of `tinystore.sync`:

<!-- a fence of its own: the handler is plain, the program around it async -->

```python
import tinystore
import tinystore.sync


def refresh(account: int, run: tinystore.sync.Run) -> None:
    profile = run.step("fetch", lambda: requests.get(url_of(account), timeout=10).json())


worker = syncs.work(refresh, concurrency=4)  # four at once, and the loop goes on
```

An `async def` handler that calls something that blocks holds the loop, and
every other handler with it. Pass the blocking call to a thread there:

```python
async def refresh(account: int, run: tinystore.Run) -> None:
    await asyncio.to_thread(sync_account, account)
```

## See also

- [One directory, many engines](directory.md): the ways to reach a store
- [Jobs](../../guides/jobs/README.md): retries, steps, schedules and limits
- [Transactions](../../guides/sql/README.md): databases, `db.tx` and batches
