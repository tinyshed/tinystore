"""Writers of one key at the same moment, which the guides tell a program to make with update and store.tx."""

from __future__ import annotations

import asyncio
from dataclasses import dataclass

import pytest

import tinystore
from tinystore import _race, live


def one_more(count: int | None) -> int:
    return (count or 0) + 1


# contract: KV-14
async def test_two_hundred_updates_all_count_and_one_whose_change_raises_stops_no_other(
    store: tinystore.Store,
) -> None:
    sold = store.bucket("sold", int)

    def broken(_: int | None) -> int:
        raise RuntimeError("a change of its own")

    updates = [sold.update("pen", broken), *(sold.update("pen", one_more) for _ in range(200))]
    first, *others = await asyncio.gather(*updates, return_exceptions=True)
    assert isinstance(first, RuntimeError)
    assert [other for other in others if isinstance(other, BaseException)] == []
    assert await sold.get("pen") == 200


# contract: KV-14
async def test_an_update_inside_anothers_change_of_the_same_key_waits_for_no_turn(store: tinystore.Store) -> None:
    sold = store.bucket("nested", int)
    runs = 0

    async def change(count: int | None) -> int:
        nonlocal runs
        runs += 1
        if runs == 1:
            assert await sold.update("pen", one_more) == 1
        return one_more(count)

    assert await sold.update("pen", change) == 2
    assert runs == 2


# contract: KV-14
async def test_a_cancel_ends_an_update_that_other_writes_keep_coming_before(store: tinystore.Store) -> None:
    visits = store.bucket("visits", int)

    async def raced(count: int | None) -> int:
        await visits.set("ann", -1)
        return one_more(count)

    with pytest.raises(TimeoutError):
        async with asyncio.timeout(0.5):
            await visits.update("ann", raced)


# contract: KV-33
async def test_fifty_transactions_that_read_and_write_one_key_all_commit(store: tinystore.Store) -> None:
    stock = store.bucket("stock", int)

    async def sell(tx: tinystore.Tx) -> None:
        count = await tx.with_(stock).get("pen") or 0
        await tx.with_(stock).set("pen", count + 1)

    await asyncio.gather(*(store.tx(sell) for _ in range(50)))
    assert await stock.get("pen") == 50


# contract: KV-33
async def test_a_transaction_a_key_it_read_changes_under_each_time_gives_up_with_a_conflict_error(
    store: tinystore.Store, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(_race, "PATIENCE", 0)
    stock = store.bucket("changing", int)
    runs = 0

    async def sell(tx: tinystore.Tx) -> None:
        nonlocal runs
        runs += 1
        count = await tx.with_(stock).get("pen") or 0
        await stock.set("pen", runs)
        await tx.with_(stock).set("pen", count - 1)

    gave_up = "^store.tx: other writes came first each time it was tried, for 30 seconds: "
    with pytest.raises(tinystore.ConflictError, match=gave_up) as raced:
        await store.tx(sell)
    assert raced.value.what["check"] == "0"
    assert runs == 8
    assert await stock.get("pen") == 8


@dataclass
class Raced:
    rps: int = live(1)


# contract: CFG-18
async def test_fifty_changes_of_one_config_all_go_through(store: tinystore.Store) -> None:
    config = await store.config("raced", [Raced])
    before = config.version
    await asyncio.gather(*(config.update({"rps": n + 2}) for n in range(50)))
    assert config.version >= before + 50
