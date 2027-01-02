"""How a job ended: its result, the queue its failure goes to, a check, a person's answer, the runs kept."""

from __future__ import annotations

import asyncio
import time
from dataclasses import dataclass
from typing import TYPE_CHECKING, Any

import pytest

import tinystore
import tinystore.sync

if TYPE_CHECKING:
    from collections.abc import Awaitable, Callable


@dataclass
class Import:
    file: str


@dataclass
class Decision:
    approved: bool


QUICKLY = tinystore.Backoff(initial="1ms", max="1ms")


async def until(done: Callable[[], Awaitable[bool]]) -> None:
    deadline = time.monotonic() + 10
    while not await done():
        assert time.monotonic() < deadline, "not within ten seconds"
        await asyncio.sleep(0.02)


async def got(queue: tinystore.Queue[Any], job_id: str) -> tinystore.Job[Any]:
    job = await queue.get(job_id)
    assert job is not None
    return job


# contract: JOB-29
async def test_a_done_jobs_result_is_kept_while_keep_done_keeps_it(store: tinystore.Store) -> None:
    syncs = store.queue("syncs", int, keep_done="1h")
    await syncs.add(1, id="account-1")

    async def sync(_: int, run: tinystore.Run) -> tinystore.Outcome:
        with pytest.raises(tinystore.LimitError):
            run.done("x" * (1 << 20))
        return run.done({"rows": 812})

    await syncs.run_due(sync)
    job = await got(syncs, "account-1")
    assert (job.state, job.result) == ("done", {"rows": 812})
    assert [job.id for job in (await syncs.list(state="done")).items] == ["account-1"]
    assert (await syncs.list()).items == []
    assert await syncs.add(1, id="account-1")  # it holds no id


# contract: JOB-29
async def test_a_result_is_kept_where_the_queue_says_nothing(store: tinystore.Store) -> None:
    async def add_up(n: int, run: tinystore.Run) -> tinystore.Outcome | None:
        return run.done(42) if n == 1 else None

    db = await store.database("sums")
    homes: list[tinystore.Store | tinystore.Database] = [store, db]
    for home in homes:
        sums = home.queue("sums", int)
        await sums.add(1, id="sum-1")
        await sums.add(2, id="no-result")
        await sums.run_due(add_up)
        assert (await got(sums, "sum-1")).result == 42
        assert await sums.get("no-result") is None
        assert await sums.add(1, id="sum-1")  # it holds no id
    unkept = store.queue("unkept", int, keep_done="0s")
    await unkept.add(1, id="sum-1")
    await unkept.run_due(add_up)
    assert await unkept.get("sum-1") is None


# contract: JOB-30
async def test_a_job_that_failed_for_good_goes_to_the_queue_for_it(store: tinystore.Store) -> None:
    db = await store.database("imports")
    homes: list[tinystore.Store | tinystore.Database] = [store, db]
    for home in homes:
        failed = home.queue("imports-failed", tinystore.Failed[Import])
        imports = home.queue("imports", Import, attempts=1, failed_to=failed)
        await imports.add(Import("rates.csv"), id="import-1")
        lasts: list[bool] = []

        async def fail(_: Import, run: tinystore.Run, lasts: list[bool] = lasts) -> None:
            lasts.append(run.last_attempt)
            raise FileNotFoundError("no such file")

        await imports.run_due(fail)
        assert lasts == [True]
        told = [job.value for job in (await failed.list()).items]
        assert told == [tinystore.Failed("import-1", "imports", Import("rates.csv"), "no such file", 1)]
        with pytest.raises(tinystore.InvalidError, match="not to itself"):
            home.queue("imports-failed", failed_to=failed)
    with pytest.raises(tinystore.InvalidError, match="a queue of its own file"):
        store.queue("others", failed_to=db.queue("imports-failed"))


# contract: JOB-31, JOB-32
async def test_a_check_is_asked_before_a_job_runs_again_and_a_person_settles_the_rest(store: tinystore.Store) -> None:
    courses = store.queue("courses", str, backoff=QUICKLY, keep_done="1h")
    remote: list[str] = []

    async def create(name: str, run: tinystore.Run) -> None:
        remote.append(name)
        raise ConnectionError("socket closed")

    def check(name: str, run: tinystore.sync.Run) -> tinystore.Found:
        return {"done": remote.index(name)} if name in remote else "not-done"

    await courses.add("physics", id="physics")

    async def done() -> bool:
        await courses.run_due(create, check=check)
        return (await got(courses, "physics")).state == "done"

    await until(done)
    assert (remote, (await got(courses, "physics")).result) == (["physics"], 0)

    await courses.add("a message", id="sent?")
    await courses.run_due(create, check="unknown")
    assert (await got(courses, "sent?")).state == "unknown"
    assert not await courses.add("a message", id="sent?")
    assert (await courses.counts()).unknown == 1
    assert await courses.settle("sent?", {"done": 42})
    assert not await courses.settle("sent?", "not-done")
    assert ((await got(courses, "sent?")).result, remote) == (42, ["physics", "a message"])


# contract: JOB-33
@pytest.mark.parametrize("plain", [False, True])
async def test_a_run_that_waits_ends_and_its_job_starts_again_with_the_answer(
    store: tinystore.Store, plain: bool
) -> None:
    refunds = store.queue(f"refunds-{plain}".lower(), int, keep_done="1h")
    await refunds.add(100, id="refund:41")
    quoted: list[int] = []
    caught: list[Exception] = []

    async def refund(cents: int, run: tinystore.Run) -> tinystore.Outcome | None:
        await run.step("quote", lambda: quoted.append(cents))
        try:
            decision = await run.wait_for("approval", Decision, timeout="7d")
        except Exception as err:
            caught.append(err)
            return None
        return run.done(decision and decision.approved)

    def refund_plain(cents: int, run: tinystore.sync.Run) -> tinystore.Outcome | None:
        run.step("quote", lambda: quoted.append(cents))
        try:
            decision = run.wait_for("approval", Decision, timeout="7d")
        except Exception as err:
            caught.append(err)
            return None
        return run.done(decision and decision.approved)

    handler: Any = refund_plain if plain else refund
    await refunds.run_due(handler)
    blocked = await got(refunds, "refund:41")
    assert (blocked.state, blocked.waits_for, blocked.attempt) == ("blocked", "approval", 0)
    assert await refunds.answer("refund:41", "approval", Decision(approved=True))
    assert not await refunds.answer("refund:41", "approval", Decision(approved=False))
    await refunds.run_due(handler)
    job = await got(refunds, "refund:41")
    assert (job.state, job.result, quoted, caught) == ("done", True, [100], [])
    with pytest.raises(tinystore.NotFoundError):
        await refunds.answer("refund:41", "approval", True)


# contract: JOB-33
async def test_a_wait_that_is_over_gives_none_and_one_swallowed_fails_its_attempt(store: tinystore.Store) -> None:
    waits = store.queue("waits", str, attempts=1, keep_done="1h")
    for how in ("over", "swallowed"):
        await waits.add(how, id=how)
    given: list[Any] = []

    async def wait(how: str, run: tinystore.Run) -> None:
        if how == "over":
            given.append(await run.wait_for("approval", timeout="1ms"))
            return
        try:
            await run.wait_for("approval")
        except BaseException:
            return

    async def over() -> bool:
        await waits.run_due(wait)
        return bool(given)

    await until(over)
    assert given == [None]
    swallowed = await got(waits, "swallowed")
    assert swallowed.state == "failed"
    assert "let a WaitingError through" in (swallowed.error or "")


# contract: JOB-34
async def test_a_schedule_keeps_its_runs_and_says_when_one_last_went_well(store: tinystore.Store) -> None:
    fails = False

    async def sync(run: tinystore.Run) -> tinystore.Outcome:
        if fails:
            raise ConnectionError("the remote is down")
        return run.done({"rows": 812})

    schedule = store.schedule("sync-runs", sync, every="1h", attempts=1, keep_runs="90d")

    async def status() -> tinystore.Job[None]:
        job = await schedule.get()
        assert job is not None
        return job

    async def went_well() -> bool:
        return (await status()).last_success is not None

    async def failed() -> bool:
        return (await status()).error is not None

    await schedule.run_now()
    await until(went_well)
    fails = True
    await schedule.run_now()
    await until(failed)
    page = await schedule.runs(limit=1)
    assert [(run.outcome, run.error) for run in page.items] == [("failed", "the remote is down")]
    rest = (await schedule.runs(after=page.next)).items
    assert [(run.id, run.outcome, run.result) for run in rest] == [("sync-runs", "done", {"rows": 812})]
    last = (await status()).last_success
    assert last is not None and last.started_at == rest[0].started_at
    await schedule.stop()
