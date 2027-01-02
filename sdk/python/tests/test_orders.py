"""A check run in many orders: the seed picks which call the store answers next."""

from __future__ import annotations

import asyncio
import re
from typing import TYPE_CHECKING

import pytest

import tinystore
from tinystore.testing import TempStore, open_temp, shuffle_calls
from ways import CORE

if TYPE_CHECKING:
    from collections.abc import Awaitable, Callable

pytestmark = pytest.mark.skipif(not CORE, reason="the core is not built here")


def keeper(bucket: tinystore.Bucket[str], build: Callable[[], Awaitable[str]]) -> Callable[[str], Awaitable[str]]:
    """One build at a time, and its answer kept: it looks right, and a late answer to the first read builds again."""
    running: dict[str, asyncio.Task[str]] = {}

    async def run(key: str) -> str:
        value = await build()
        await bucket.set(key, value)
        del running[key]
        return value

    async def get(key: str) -> str:
        kept = await bucket.get(key)
        if kept is not None:
            return kept
        if key not in running:
            running[key] = asyncio.create_task(run(key))
        return await running[key]

    return get


async def kept_once(store: TempStore) -> None:
    builds = 0

    async def build() -> str:
        nonlocal builds
        builds += 1
        return "answer"

    get = keeper(store.bucket("kept", str), build)
    await asyncio.gather(get("k"), get("k"), get("k"))
    assert builds == 1


async def note_of(*, runs: int | None = None, seed: int | None = None) -> str:
    with pytest.raises(AssertionError) as failed:
        await shuffle_calls(kept_once, runs=runs, seed=seed)
    return failed.value.__notes__[-1]


# contract: WIRE-18
async def test_a_keeper_that_builds_twice_is_found_and_its_seed_finds_it_again() -> None:
    note = await note_of(runs=50)
    again = re.match(r"failed on run (\d+) of 50; the same order again: shuffle_calls\(…, seed=(\d+)\)\n", note)
    assert again is not None, note
    assert int(again[1]) < 20
    assert re.search(r"\n  \d kv\.get kept k  answered, found: false\n", note), note
    assert "kv.set kept k  asked" in note
    for _ in range(5):
        assert (await note_of(seed=int(again[2]))).splitlines()[1:] == note.splitlines()[1:]


async def test_a_right_one_passes_them_all() -> None:
    async def check(store: TempStore) -> None:
        builds = 0
        once = store.once("kept", str)

        async def build() -> str:
            nonlocal builds
            builds += 1
            return "answer"

        await asyncio.gather(*(once.run("k", build) for _ in range(3)))
        assert builds == 1

    await shuffle_calls(check, runs=20)


async def test_calls_that_wait_for_others_are_not_waited_for() -> None:
    async def check(store: TempStore) -> None:
        db = await store.database("app")
        await db.exec("create table stock (left integer)")
        await db.exec("insert into stock values (2)")
        lock = store.lock("till")
        sold: list[int] = []

        async def sell(tx: tinystore.SqlTx) -> None:
            left = await tx.scalar("select left from stock")
            await tx.exec("update stock set left = ?", left - 1)
            sold.append(left)

        async def buy() -> None:
            async with lock.hold("1"):
                await db.tx(sell)

        await asyncio.gather(buy(), buy(), db.exec("create index by_left on stock (left)"))
        assert sold == [2, 1]

    await shuffle_calls(check, runs=10)


async def test_a_worker_goes_on_beside_other_calls() -> None:
    async def check(store: TempStore) -> None:
        jobs = store.queue("jobs", str)
        ran: asyncio.Future[str] = asyncio.get_running_loop().create_future()

        async def handler(value: str, _: tinystore.Run) -> None:
            ran.set_result(value)

        jobs.work(handler)
        await jobs.add("one")
        assert await asyncio.wait_for(ran, 20) == "one"

    await shuffle_calls(check, runs=5)


async def test_faults_lose_a_write_that_was_made_now_and_then() -> None:
    lost = 0

    async def check(store: TempStore) -> None:
        nonlocal lost
        kept = store.bucket("kept", int)
        try:
            await kept.set("k", 1)
        except tinystore.OutcomeUnknownError:
            lost += 1
        assert await kept.get("k") == 1

    await shuffle_calls(check, runs=40, faults=True)
    assert 0 < lost < 20


async def test_open_temp_takes_an_order_by_itself_and_refuses_what_is_none() -> None:
    async with open_temp(order=7) as store:
        kept = store.bucket("kept", int)
        await asyncio.gather(kept.set("a", 1), kept.set("a", 2), kept.get("a"))
        assert await kept.get("a") in (1, 2)
    with pytest.raises(tinystore.InvalidError):
        await open_temp(order=-1)
    with pytest.raises(tinystore.InvalidError):
        await open_temp(faults=True)
    with pytest.raises(tinystore.InvalidError):
        await shuffle_calls(kept_once, runs=0)
