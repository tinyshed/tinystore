"""The functions a program hands the async SDK: a plain one runs in a thread, or is refused by its name before it ran.

What blocks in a handler holds up neither the loop nor another handler, and
a handler ends its run as an async one does: by its return, an exception, an
answer of its run, a cancel or its timeout.
"""

from __future__ import annotations

import asyncio
import functools
import threading
import time
from typing import TYPE_CHECKING, Any

import pytest

import tinystore
import tinystore.sync
from tinystore.testing import open_temp
from ways import CORE, until

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Callable, Iterator
    from datetime import datetime

pytestmark = pytest.mark.skipif(not CORE, reason="the core in this process: not built here")


@pytest.fixture
async def disk() -> AsyncIterator[tinystore.Store]:
    async with open_temp() as opened:
        yield opened


async def _until_gone(queue: tinystore.Queue[Any], job_id: str) -> None:
    async with asyncio.timeout(10):
        while await queue.get(job_id) is not None:
            await asyncio.sleep(0.01)


async def test_a_plain_handler_settles_its_job_and_the_store_closes(store: tinystore.Store) -> None:
    syncs = store.queue("syncs", int)
    ran: list[tuple[int, int]] = []

    def refresh(account: int, run: tinystore.sync.Run) -> None:
        ran.append((account, run.attempt))

    syncs.work(refresh)
    await syncs.add(1, id="account-1")
    await _until_gone(syncs, "account-1")
    assert ran == [(1, 1)]
    await asyncio.wait_for(store.close(), 5)


async def test_plain_handlers_run_at_once_up_to_the_concurrency_and_hold_up_no_loop(disk: tinystore.Store) -> None:
    syncs = disk.queue("syncs", int)
    together = threading.Barrier(4, timeout=10)

    def refresh(_: int, run: tinystore.sync.Run) -> None:
        together.wait()

    for account in range(4):
        await syncs.add(account)
    # four that wait for one another end only when the four run at once
    assert await syncs.run_due(refresh, concurrency=4) == 4


async def test_a_plain_handler_ends_its_run_by_what_it_returns_and_raises(disk: tinystore.Store) -> None:
    syncs = disk.queue("syncs", str, attempts=3)

    def handler(how: str, run: tinystore.sync.Run) -> tinystore.Outcome | None:
        run.set_progress({"at": how})
        if how == "raise":
            raise ValueError("the api said no")
        if how == "exit":
            raise SystemExit(3)
        if how == "snooze":
            return run.snooze("1h")
        return run.fail("no such account") if how == "fail" else None

    for how in ("done", "raise", "exit", "snooze", "fail"):
        await syncs.add(how, id=how)
    await syncs.run_due(handler, concurrency=2)
    assert await syncs.get("done") is None
    raised, left, snoozed, failed = [await syncs.get(how) for how in ("raise", "exit", "snooze", "fail")]
    assert raised is not None and raised.error == "the api said no" and raised.attempt == 1
    assert left is not None and "SystemExit" in (left.error or "")
    assert snoozed is not None and (snoozed.state, snoozed.attempt) == ("scheduled", 0)
    assert failed is not None and (failed.state, failed.error) == ("failed", "no such account")


async def test_a_step_of_a_plain_handler_runs_once_across_its_attempts(disk: tinystore.Store) -> None:
    syncs = disk.queue("syncs", int, backoff=tinystore.Backoff("1ms", "1ms"))
    fetched: list[str] = []
    seen: list[str] = []

    def fetch() -> str:
        fetched.append(threading.current_thread().name)
        return "profile"

    def refresh(_: int, run: tinystore.sync.Run) -> None:
        seen.append(run.step("fetch", fetch))
        if run.attempt == 1:
            raise ConnectionError("once")

    worker = syncs.work(refresh)
    await syncs.add(1, id="1")
    await _until_gone(syncs, "1")
    await worker.stop()
    assert len(fetched) == 1 and seen == ["profile", "profile"]


async def test_a_cancel_and_a_timeout_stop_a_plain_handler_at_its_next_call(disk: tinystore.Store) -> None:
    slow = disk.queue("slow", str, timeout="200ms", attempts=1)
    seen = disk.bucket("seen", str)
    ended: list[str] = []
    started = threading.Event()

    def handler(how: str, run: tinystore.sync.Run) -> None:
        started.set()
        while not run.stopped:
            time.sleep(0.005)
        try:
            run.step("late", lambda: "never")
        except tinystore.CallCancelledError:
            ended.append(how)
            raise

    worker = slow.work(handler)
    await slow.add("timeout", id="timeout")
    async with asyncio.timeout(10):
        while (job := await slow.get("timeout")) is None or job.state != "failed":
            await asyncio.sleep(0.01)
    assert "timeout" in (job.error or "")
    started.clear()
    patient = disk.queue("patient", str)
    other = patient.work(handler)
    await patient.add("cancel", id="cancel")
    await until(started.is_set)
    assert await patient.cancel("cancel")
    await until(lambda: ended == ["timeout", "cancel"])
    assert ended == ["timeout", "cancel"]
    assert await patient.get("cancel") is None
    await worker.stop()
    await other.stop()
    assert await seen.get("x") is None


async def test_a_plain_handler_that_never_returns_is_let_go_of(
    disk: tinystore.Store, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr("tinystore.jobs._GRACE", 0.2)
    stuck = disk.queue("stuck", int, timeout="100ms", attempts=1)
    forever = threading.Event()

    def handler(_: int, run: tinystore.sync.Run) -> None:
        forever.wait()

    worker = stuck.work(handler)
    await stuck.add(1, id="1")
    await until(lambda: False, within=0.05)
    await asyncio.wait_for(worker.stop(), 5)
    job = await stuck.get("1")
    assert job is not None and job.state == "failed"
    forever.set()


async def test_a_plain_handler_runs_in_the_trace_its_worker_began_in(disk: tinystore.Store) -> None:
    syncs = disk.queue("syncs", int)
    audit = disk.events("audit")
    trace = "4bf92f3577b34da6a3ce929d0e0e4736"

    def handler(_: int, run: tinystore.sync.Run) -> None:
        asyncio.run_coroutine_threadsafe(audit.append("synced"), loop).result(10)

    loop = asyncio.get_running_loop()
    await syncs.add(1)
    with tinystore.trace(trace_id=trace):
        await syncs.run_due(handler)
    page = await audit.list(since="1h")
    assert [event.name for event in page.items] == ["synced"]


async def test_a_lambda_around_an_async_handler_is_awaited_on_the_loop(disk: tinystore.Store) -> None:
    syncs = disk.queue("syncs", int)
    loops: list[asyncio.AbstractEventLoop] = []

    async def refresh(account: int, run: Any) -> None:
        loops.append(asyncio.get_running_loop())
        assert await run.step("twice", lambda: account * 2) == account * 2

    await syncs.add(21)
    await syncs.run_due(lambda account, run: refresh(account, run))
    assert loops == [asyncio.get_running_loop()]


async def test_handlers_leave_their_run_out(disk: tinystore.Store) -> None:
    syncs = disk.queue("syncs", int)
    ran: list[Any] = []

    def plain(account: int) -> None:
        ran.append(("plain", account))

    async def awaited(account: int) -> None:
        ran.append(("awaited", account))

    class Kept:
        def method(self, account: int) -> None:
            ran.append(("method", account))

        async def __call__(self, account: int) -> None:
            ran.append(("called", account))

    def forced(account: int, force: bool) -> None:
        ran.append(("partial", account, force))

    def wrapped(handler: Any) -> Any:
        @functools.wraps(handler)
        def wrapper(*args: Any, **named: Any) -> Any:
            return handler(*args, **named)

        return wrapper

    for handler in (plain, awaited, Kept().method, Kept(), functools.partial(forced, force=True), wrapped(plain)):
        await syncs.add(1)
        assert await syncs.run_due(handler) == 1
    for name in ("a", "b"):
        await syncs.add(2)
        await syncs.run_due(lambda account, name=name: ran.append((name, account)))
    alike = [("plain", 1), ("awaited", 1), ("method", 1), ("called", 1), ("partial", 1, True), ("plain", 1)]
    assert ran == [*alike, ("a", 2), ("b", 2)]


async def test_handlers_that_take_their_run_get_it(disk: tinystore.Store) -> None:
    syncs = disk.queue("syncs", int)
    attempts: list[int] = []

    def optional(_: int, run: tinystore.sync.Run | None = None) -> None:
        attempts.append(run.attempt if run else 0)

    async def anything(*given: Any) -> None:
        attempts.append(given[1].attempt)

    def injected(handler: Any) -> Any:
        @functools.wraps(handler)
        def wrapper(account: int, run: tinystore.sync.Run) -> None:
            handler(account, run, "db")

        return wrapper

    def with_db(_: int, run: tinystore.sync.Run, db: str) -> None:
        attempts.append(run.attempt)

    for handler in (optional, anything, injected(with_db)):
        await syncs.add(1)
        await syncs.run_due(handler)
    assert attempts == [1, 1, 1]


async def test_schedules_alerts_and_checks_leave_their_run_out(disk: tinystore.Store) -> None:
    ran: list[str] = []
    notices = disk.queue("notices", tinystore.Notice)

    async def cleanup() -> None:
        ran.append("awaited")

    def holds() -> bool:
        ran.append("alert")
        return False

    await disk.schedule("awaited", cleanup, every="1h").run_now()
    await disk.schedule("plain", lambda: ran.append("plain"), every="1h").run_now()
    await disk.alert("holds", holds, every="1h", notify=notices).run_now()
    await until(lambda: {"awaited", "plain", "alert"} <= set(ran))
    courses = disk.queue("courses", str, backoff=tinystore.Backoff("1ms", "1ms"), keep_done="1h")

    async def create(course: str) -> None:
        raise ConnectionError(course)

    async def check(course: str) -> tinystore.Found:
        return {"done": course.upper()}

    await courses.add("algebra", id="algebra")
    async with asyncio.timeout(10):
        while (job := await courses.get("algebra")) is None or job.state != "done":
            await courses.run_due(create, check=check)
            await asyncio.sleep(0.01)
    assert job.result == "ALGEBRA"


async def test_schedules_and_alerts_take_plain_functions(disk: tinystore.Store) -> None:
    ran: list[datetime] = []
    notices = disk.queue("notices", tinystore.Notice)
    schedule = disk.schedule("cleanup", lambda run: ran.append(run.at), every="1h")
    alert = disk.alert("always", lambda run: run.attempt > 0, every="1h", notify=notices)
    await schedule.run_now()
    await alert.run_now()
    await until(lambda: bool(ran))
    async with asyncio.timeout(10):
        while (await alert.get()) is None or (await notices.counts()).waiting == 0:
            await asyncio.sleep(0.01)
    status = await alert.get()
    assert ran and status is not None and status.state == "firing"


async def test_a_transaction_takes_a_plain_function(disk: tinystore.Store) -> None:
    db = await disk.database("app")
    await db.exec("create table stock (sku text primary key, count integer)")
    await db.exec("insert into stock values ('a', 2)")
    loads = disk.bucket("loads", int)

    def sell(tx: tinystore.sync.SqlTx) -> int:
        left = tx.scalar(int, "select count from stock where sku = 'a'") - 1
        tx.exec("update stock set count = ?", left)
        return left

    def load(tx: tinystore.sync.Tx) -> int:
        count = (tx.with_(loads).get("web-1") or 0) + 1
        tx.with_(loads).set("web-1", count)
        return count

    def fails(tx: tinystore.sync.SqlTx) -> None:
        tx.exec("update stock set count = 0")
        raise KeyError("sku")

    assert await db.tx(sell) == 1
    with pytest.raises(KeyError):
        await db.tx(fails)
    assert await db.scalar(int, "select count from stock") == 1
    assert await disk.tx(load) == 1
    assert await loads.get("web-1") == 1

    async def moved(tx: Any) -> int:
        return await tx.scalar("select count from stock")

    assert await db.tx(lambda tx: moved(tx)) == 1


async def test_functions_that_would_be_dropped_are_refused_before_they_run(disk: tinystore.Store) -> None:
    ran: list[int] = []

    def yields(*_: Any) -> Iterator[None]:
        ran.append(1)
        yield

    async def yields_async(*_: Any) -> AsyncIterator[None]:
        ran.append(1)
        yield

    async def handler(*_: Any) -> None:
        ran.append(1)

    db = await disk.database("app")
    emails = disk.queue("emails", int)
    given: Any
    for given in (yields, yields_async, handler(1, 2), None, "handler"):
        with pytest.raises(tinystore.InvalidError, match="jobs queue emails: a handler"):
            emails.work(given)
        with pytest.raises(tinystore.InvalidError, match="jobs queue emails: a handler"):
            await emails.run_due(given)
        with pytest.raises(tinystore.InvalidError, match="jobs schedule s: a handler"):
            disk.schedule("s", given, every="1h")
        with pytest.raises(tinystore.InvalidError, match=r"sql app: a transaction's function"):
            await db.tx(given)
        with pytest.raises(tinystore.InvalidError, match=r"store\.tx: a transaction's function"):
            await disk.tx(given)
        with pytest.raises(tinystore.InvalidError, match="channel c: a handler"):
            await disk.channel("c").subscribe(given)
    with pytest.raises(tinystore.InvalidError, match="async function"):
        disk.logger("api", replace=handler)
    assert ran == []


async def test_an_update_takes_an_async_change(disk: tinystore.Store) -> None:
    counts = disk.bucket("counts", int)

    async def more(count: int | None) -> int:
        await asyncio.sleep(0)
        return (count or 0) + 1

    assert await counts.update("a", more) == 1
    assert await counts.update("a", lambda count: (count or 0) + 1) == 2


async def test_instruments_count_every_call_of_every_thread(disk: tinystore.Store) -> None:
    signups = disk.metrics.counter("signups")

    def count() -> None:
        for _ in range(5000):
            signups.inc()

    await asyncio.gather(*(asyncio.to_thread(count) for _ in range(4)))
    await disk.metrics.flush()
    assert [point.value for point in await disk.metrics.latest(name="signups", since="1h")] == [20000.0]


async def test_a_file_takes_a_plain_iterator_of_bytes(disk: tinystore.Store) -> None:
    files = disk.files("files")
    made: Callable[[], Iterator[bytes]] = lambda: (bytes([each]) * 700_000 for each in range(5))  # noqa: E731
    info = await files.put("chunks", made())
    assert info.size == 3_500_000
    with pytest.raises(tinystore.InvalidError, match="a file's body of int"):
        await files.put("number", 7)  # pyright: ignore[reportArgumentType]
