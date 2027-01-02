# Python without asyncio

Use `tinystore.sync` in Django, Flask, Celery tasks, cron jobs, and scripts that have no event loop. It gives you every engine with blocking calls. This page is for Python only.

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

All names, options, and error classes match `tinystore`. Drop `await`, and use `with` and `for` instead of `async with` and `async for`. For tests, use `tinystore.sync.testing.open_temp()`.

## Share one store per process

Open the store once per process and keep it in a module. Any thread can use it and its handles. All stores in a process share one background event loop thread that also renews locks.

If a script exits without calling `store.close()`, TinyStore closes the store and waits up to five seconds. Running job handlers then retry later. Ctrl-C stops waiting calls.

In async code, open `tinystore` once inside `asyncio.run(main())`. Do not call `asyncio.run` per request.

## Run jobs in threads

```python
def refresh(account: int, run: tinystore.Run) -> None:
    profile = run.step("fetch", lambda: requests.get(url_of(account), timeout=10).json())
    Account.objects.filter(id=account).update(profile=profile)


syncs = store.queue("syncs", int)
worker = syncs.work(refresh, concurrency=4)  # returns at once
syncs.add(42)
```

Each handler run takes one thread. Schedules, alerts, and channel handlers run in threads too. You can omit `run` when your handler does not need it.

Python cannot kill a thread. When a run times out or is cancelled, `run.stopped` becomes `True`, and the next store call raises `CallCancelledError`. Check `run.stopped` in long loops and put timeouts on network calls. The worker waits ten seconds before retrying the job, even if the old thread is still running.

Callbacks like `once.run`, `get_or_create`, `run.step`, `bucket.update`, `db.tx`, and `store.tx` run in the calling thread. Only background `once.fetch` rebuilds run in their own thread.

## Open after fork

Celery's default pool and `gunicorn --preload` fork after loading your code. Forks do not copy the background thread or connection, so a pre-fork store fails with `ClosedError` in the child. Open the store in each child instead.

```python
from celery.signals import worker_process_init

store: tinystore.Store


@worker_process_init.connect
def open_store(**_: object) -> None:
    global store
    store = tinystore.open("data")
```

In gunicorn, use the `post_fork` hook. Leave out `embedded=True` when multiple children share one directory so they all join one sidecar. Create loggers and metric counters after fork too.

## Mix with async code

Calling `tinystore.sync` inside a running event loop or notebook raises `InvalidError`. Use `tinystore` with `await` there.

In an async app, pass a plain `def` function for blocking work. It works with `work`, `run_due`, `schedule`, `alert`, `db.tx`, and `store.tx`. The function runs in a thread with a `tinystore.sync` handle:

```python
import tinystore
import tinystore.sync


def refresh(account: int, run: tinystore.sync.Run) -> None:
    profile = run.step("fetch", lambda: requests.get(url_of(account), timeout=10).json())


worker = syncs.work(refresh, concurrency=4)  # four at once, and the loop goes on
```

In an `async def` handler, wrap blocking calls with `asyncio.to_thread` so they do not block the loop:

```python
async def refresh(account: int, run: tinystore.Run) -> None:
    await asyncio.to_thread(sync_account, account)
```

## Limits and defaults

| Setting                       | Value |
|-------------------------------|-------|
| Close wait on process exit    | 5 s   |
| Wait after `run.stopped`      | 10 s  |
| Background event loop threads | 1     |

## See also

- [Connect](connect.md): sidecar, private, embedded, and remote modes.
- [Jobs](../jobs/README.md): retries, steps, schedules, and limits.
- [SQL](../sql/README.md): databases, `db.tx`, and batches.
- [Python API reference](../reference/python/store.md): every call by engine.
