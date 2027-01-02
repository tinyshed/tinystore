"""once given an input, and once of a database, as docs/guides/kv/once.md has them, through each way a store is reached.

Another request under a kept key is refused, and an answer commits with the
rows its function wrote.
"""

from __future__ import annotations

import asyncio
from typing import Any

import pytest

import tinystore

MIGRATIONS = {"0001_orders.sql": "create table orders (id integer primary key, item text not null)"}


# contract: KV-30
async def test_the_same_request_gets_the_kept_answer_and_another_under_its_key_is_refused(
    store: tinystore.Store,
) -> None:
    charges = store.once("charges", dict[str, int])
    runs = 0

    def charge() -> dict[str, int]:
        nonlocal runs
        runs += 1
        return {"id": runs}

    assert await charges.run("key-1", charge, input={"item": "lamp", "count": 2}) == {"id": 1}
    assert await charges.run("key-1", charge, input={"count": 2.0, "item": "lamp"}) == {"id": 1}
    assert (await charges.fetch("key-1", charge, input={"item": "lamp", "count": 2})).value == {"id": 1}
    assert await charges.run("key-1", charge) == {"id": 1}
    with pytest.raises(tinystore.ConflictError, match="key-1"):
        await charges.run("key-1", charge, input={"item": "chair"})
    assert runs == 1

    await charges.run("key-2", charge, input=b"\x01\x02")
    assert await charges.run("key-2", charge, input=[1, 2]) == {"id": 2}
    await charges.run("key-3", charge, input=None)
    with pytest.raises(tinystore.ConflictError):
        await charges.run("key-3", charge, input=0)
    with pytest.raises(tinystore.InvalidError):
        await charges.run("key-4", charge, input=object())


# contract: KV-32
async def test_an_answer_of_a_database_commits_with_its_rows_or_not_at_all(store: tinystore.Store) -> None:
    db = await store.database("app", migrations=MIGRATIONS)
    answers = db.once("orders", dict[str, int], keep="1d")

    async def place(key: str, item: str, dies: bool = False) -> dict[str, int]:
        async def within(tx: tinystore.SqlTx) -> dict[str, int]:
            async def insert() -> dict[str, Any]:
                row = await tx.one("insert into orders (item) values (?) returning id", item)
                assert row is not None
                return row

            made = await tx.with_(answers).run(key, insert, input={"item": item})
            if dies:
                raise RuntimeError("the process died here")
            return made

        return await db.tx(within)

    with pytest.raises(RuntimeError):
        await place("key-1", "lamp", dies=True)
    assert await answers.get("key-1") is None
    first = await place("key-1", "lamp")
    assert await place("key-1", "lamp") == first
    with pytest.raises(tinystore.ConflictError):
        await place("key-1", "chair")
    both = await asyncio.gather(place("key-2", "desk"), place("key-2", "desk"))
    assert both[0] == both[1]
    assert await db.scalar("select count(*) from orders") == 2

    assert await answers.run("key-3", lambda: {"id": 9}) == {"id": 9}, "outside, as the store's own"

    async def around(tx: tinystore.SqlTx) -> None:
        await answers.run("key-4", lambda: {"id": 1})

    with pytest.raises(tinystore.InvalidError):
        await db.tx(around)


# contract: KV-32
async def test_a_function_that_raised_inside_lets_the_transaction_run_the_key_again(store: tinystore.Store) -> None:
    db = await store.database("app", migrations=MIGRATIONS)
    answers = db.once("retried", int)

    def fails() -> int:
        raise RuntimeError("no stock")

    async def within(tx: tinystore.SqlTx) -> int | None:
        with pytest.raises(RuntimeError):
            await tx.with_(answers).run("k", fails)
        await tx.with_(answers).run("k", lambda: 7)
        return await tx.with_(answers).get("k")

    assert await db.tx(within) == 7
    assert await answers.get("k") == 7
