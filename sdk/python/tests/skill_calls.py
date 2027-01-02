"""Each call the package's skill for AI agents names outside its program, so that pyright holds it to the types.

``test_skill.py`` fails on one that is not written here. Nothing runs this file.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import TYPE_CHECKING

import tinystore
from tinystore import ConflictError, Fill, InvalidError, LimitError, NotFoundError, sql
from tinystore.testing import open_temp, record_calls

if TYPE_CHECKING:
    from collections.abc import Sequence
    from datetime import datetime


@dataclass
class T:
    id: int
    title: str


@dataclass
class Viewer:
    editor: bool


value = 1
name = "some"
key = "a"


async def statements(db: tinystore.Database, queue: tinystore.Queue[T], job: T, ids: list[int]) -> None:
    values = [value]
    await db.all(T, "…", *values)
    await db.one(T, "…", *values)
    await db.scalar(int, "…")
    await db.exec("…", *values)
    await db.exec("…")
    await db.batch([sql("…", value), queue.adding(job)])
    await db.all(T, "select * from some where id in ?", sql.list(ids))


async def transactions(
    store: tinystore.Store, db: tinystore.Database, handle: tinystore.Queue[T], job: T
) -> tinystore.LiveChange[T] | None:
    live = db.live(T, "…")
    tag = (await live.read()).tag

    async def change_all(tx: tinystore.SqlTx) -> str:
        undo = await tx.undoable("1h")
        await tx.expect_same(live, tag)
        await tx.exec("…")
        await tx.one("…")
        await tx.table(name, T).count()
        await tx.with_(handle).add(job)
        return undo

    undo = await db.tx(change_all)
    await db.undo(undo)
    await store.tx(lambda tx: tx.with_(store.bucket(name, int)).set(key, value))
    async for change in db.live(T, "…").changes(key="id"):
        return change
    return None


async def handles(
    store: tinystore.Store, db: tinystore.Database, rows: Sequence[T], viewer: Viewer, user_id: int
) -> tuple[object, ...]:
    v = rows[0]
    log = db.log("edits", T)
    seq = await log.append(key, v)
    await log.append(key, v, if_seq=seq)
    await log.list(key)
    log.tail(key)

    table = name
    scope = {"space": 1}
    mirror = db.mirror(table, T, key="id", gone="gone_at")
    await mirror.diff(scope, rows)
    await mirror.replace(scope, rows)

    def visible(who: Viewer) -> tinystore.Condition:
        return sql("1") if who.editor else sql("0")

    await db.table(name, T, visible=visible).for_(viewer).all()

    store.bucket("drafts").under(user_id)
    return db.queue(name), db.bucket(name), db.files(name), db.once(name)


async def keys(store: tinystore.Store, files: tinystore.Files, given: T, after: str) -> bool:
    async def fn() -> T:
        return given

    await store.once(name, T).run(key, fn, input=given)
    path = "a.pdf"
    data = b"text"
    await files.get_or_create(path, lambda: Fill(data), input=given)
    bucket = store.bucket(name, int, ttl="1m")
    await bucket.create(key, value)
    x = bucket
    page = await x.list(limit=50, after=after)

    def change(held: int | None) -> int:
        return (held or 0) + 1

    await bucket.update(key, change)
    entry = await bucket.entry(key)
    if entry is not None:
        await bucket.set(key, value, if_version=entry.version)

    store.counters(name)
    store.rate_limit(name, rate="10/m", burst=5)
    store.quota(name, daily="100/1d")
    return bool(page.items and page.next)


async def jobs(store: tinystore.Store, queue: tinystore.Queue[T], added: T, id: str, result: T) -> object:
    other_queue = store.queue("some-failed", tinystore.Failed[T])
    store.queue(name, T, attempts=5, failed_to=other_queue)
    store.queue(name, T, keep_done="7d")

    async def work(_: T, run: tinystore.Run) -> tinystore.Outcome:
        await run.wait_for("approval", T, timeout="7d")
        return run.done(result)

    queue.work(work)
    await queue.answer(id, "approval", value)
    job = added
    await queue.add(job, delay="10m")

    async def fn(_: tinystore.Run) -> None: ...

    store.schedule(name, fn, cron="0 3 * * *", time_zone="UTC")
    job = await queue.get(id)
    return job and job.result


async def search(store: tinystore.Store, id: str, doc: T) -> object:
    index = store.index(name, T, fields={"title": 2, "body": 1})
    await index.set(id, doc)
    return await index.search("red pears")


async def tests(start: datetime) -> None:
    async with open_temp(clock=start) as store, record_calls(store) as calls:
        assert not calls


def told(error: tinystore.TinystoreError) -> tuple[str | None, ...]:
    assert isinstance(error, (ConflictError, LimitError, NotFoundError, InvalidError))
    return error.message, error.reason, error.fix
