---
name: tinystore
description: Use when writing, changing or fixing code that imports tinystore in Python (the package tinyshed-tinystore) - SQL databases, key-value, jobs, files, search, logs and metrics in one directory, with or without asyncio - or when a TinyStore error or a slow or lost write needs an explanation. Says which call does what, and the mistakes to avoid.
---

# TinyStore in Python

One directory holds everything a program keeps. The API changes between minor
releases until `1.0`, so trust the installed package over memory: every call
with its docstring is in the package's `.py` files, an engine a file
(`sql.py`, `jobs.py`, `kv.py`, `blobs.py`), in the directory that
`python -c "import tinystore; print(tinystore.__path__[0])"` prints.

## A whole program

```python
import asyncio
from dataclasses import dataclass

import tinystore


@dataclass
class Order:
    id: int
    item: str


@dataclass
class Email:
    order: int


MIGRATIONS = {"0001_orders.sql": "create table orders (id integer primary key, item text not null)"}


async def main() -> None:
    # once a process; several processes may open one directory
    async with await tinystore.open("data") as store:
        db = await store.database("app", migrations=MIGRATIONS)
        emails = db.queue("emails", Email)  # from db, so that it commits with db's rows

        async def place(tx: tinystore.SqlTx) -> None:
            order = await tx.one(Order, "insert into orders (item) values (?) returning *", "book")
            assert order is not None
            await tx.with_(emails).add(Email(order=order.id))  # both are saved, or neither

        await db.tx(place)

        async def send(email: Email, run: tinystore.Run) -> None:
            order = await db.one(Order, "select * from orders where id = ?", email.order)
            print("sent", order and order.item)

        await emails.run_due(send)  # a script or a test: runs what is due, then goes on
        # a server: worker = emails.work(send), and await worker.stop() at its end


asyncio.run(main())
```

**Without asyncio**, in Django, Flask, Celery or a script, write
`import tinystore.sync as tinystore`: the same calls without `await`, from any
thread, and `with db.tx() as tx:` for a transaction. Never call it from a
running event loop.

## Three rules

1. **Inside `db.tx`, every call goes through `tx`, and every call is
   awaited**: `tx.exec`, `tx.one`, `tx.table(name, T)`, and `tx.with_(handle)`
   for a bucket, a queue, files or a log. Nothing slow belongs there: fetch
   first, then open the transaction.
2. **What must commit together is opened from the same place.** `db.queue`,
   `db.bucket`, `db.files` and `db.once` live in the database's file and join
   `db.tx`. Those of `store` have files of their own and join `store.tx`.
3. **Open handles once**, where the program starts, and share them. Names are
   fixed words; what varies, such as a user's id, is a key or a branch:
   `store.bucket("drafts").under(user_id)`.

## Which call

`T` is a dataclass, a pydantic model or a plain type such as `int`; without
one, a row is a `dict`.

| To                                               | Write                                                                                                                                                                                                     |
|--------------------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| read rows, one row, one value                    | `db.all(T, "…", *values)`, `db.one(T, "…", *values)`, `db.scalar(int, "…")`                                                                                                                               |
| write, or several writes in one commit           | `db.exec("…", *values)`, `db.batch([sql("…", value), queue.adding(job)])`                                                                                                                                 |
| a page of any list                               | `page = await x.list(limit=50, after=after)`, then `page.items` and `page.next`                                                                                                                           |
| follow a query's answer                          | `db.live(T, "…").changes(key="id")`, an `async for` that waits for the next change                                                                                                                        |
| write only if what was read still holds          | `await tx.expect_same(live, tag)`, the tag from `await live.read()`                                                                                                                                       |
| take an action back later                        | `undo = await tx.undoable("1h")` first in the transaction, then `db.undo(undo)`                                                                                                                           |
| an append-only list a key, numbered              | `log = db.log("edits", T)`: `log.append(key, v, if_seq=seq)`, `log.list(key)`, `log.tail(key)`                                                                                                            |
| a copy of another system's list                  | `mirror = db.mirror(table, T, key="id", gone="gone_at")`: `mirror.diff(scope, rows)`, `mirror.replace(scope, rows)`                                                                                       |
| rows that only some may see                      | `db.table(name, T, visible=visible)`, then `.for_(viewer)`                                                                                                                                                |
| do a thing once for a key                        | `store.once(name, T).run(key, fn, input=given)`; another input is a `ConflictError`                                                                                                                       |
| make a file once, and again when its source does | `files.get_or_create(path, lambda: Fill(data), input=given)`, `Fill` from `tinystore`                                                                                                                     |
| claim a key that must be first                   | `await bucket.create(key, value)`, false when it is taken                                                                                                                                                 |
| count, limit, spend a budget                     | `store.counters(name)`, `store.rate_limit(name, rate="10/m", burst=5)`, `store.quota(name, daily="100/1d")`                                                                                               |
| a job's answer                                   | `return run.done(result)`, then `job = await queue.get(id)` and `job.result`, kept `keep_done`, an hour by default                                                                                        |
| hear of a job that failed for good               | `store.queue(name, T, attempts=5, failed_to=other_queue)`                                                                                                                                                 |
| wait for a person's answer inside a job          | `await run.wait_for("approval", T, timeout="7d")`, answered by `queue.answer(id, "approval", value)`                                                                                                      |
| find by words, or by a vector                    | `store.index(name, T, fields={"title": 2, "body": 1})`, `await index.set(id, doc)`, `index.search("red pears")`; a word found nowhere as written is read in its other English forms: `pear` finds `pears` |
| a test's store, with a clock that moves          | `open_temp(clock=start)` and `record_calls(store)` from `tinystore.testing`, each an `async with`                                                                                                         |

## Mistakes

| Wrong                                          | Right                                                                                               |
|------------------------------------------------|-----------------------------------------------------------------------------------------------------|
| editing a migration that ran                   | the next one, `"0002_what_it_does.sql"`; an applied one is never edited                             |
| `db.exec("…")` inside `db.tx`                  | `tx.exec("…")`                                                                                      |
| `tx.exec("…")` without `await`                 | `await` it; the transaction refuses to commit otherwise                                             |
| reading, then `bucket.set`                     | `bucket.update(key, change)`, or `set` with `if_version=`                                           |
| counting or sending inside `update`'s function | it runs again when another write came first: compute and return there, act on what `update` answers |
| `asyncio.sleep` or cron for later work         | `queue.add(job, delay="10m")`, `store.schedule(name, fn, cron="0 3 * * *", time_zone="UTC")`        |
| a loop of `await bucket.set`, 10,000 keys      | the loop inside `store.tx`, one commit                                                              |
| `ttl=60`                                       | `ttl="1m"` or a `timedelta`; a `datetime` with its zone is a moment                                 |
| a value in an f-string of SQL                  | `?` and the value after the text; `sql.list(ids)` for `in ?`                                        |

`sql` is `from tinystore import sql`.

## When it fails

Every error has a class (`ConflictError`, `LimitError`, `NotFoundError`,
`InvalidError`), a `message` that names what failed, and for a mistake in the
code a `reason` and a `fix`. Do what `fix` says; do not catch the error and go
on. A `ConflictError` means that somebody was first: read again and decide
again. Turn off neither durability nor a table's `visible` rule to make an
error go away.

To see what a store holds: `tinystore status ./data`, and `tinystore sql
./data app "select …"`; the package installs the command.

The guides, for what this page leaves out: <https://tinyshed.org/tinystore/docs>.
What each release renamed: <https://tinyshed.org/tinystore/docs/releases>.
