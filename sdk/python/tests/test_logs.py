"""Logs and a table's changes as docs/guides/sql/logs.md and changes.md have them, through each way to a store."""

from __future__ import annotations

import asyncio
from dataclasses import dataclass
from typing import TYPE_CHECKING, Any

import pytest

import tinystore
from tinystore.sync.testing import open_temp
from ways import CORE

if TYPE_CHECKING:
    from collections.abc import AsyncIterator

ORDERS = """create table orders (id integer primary key, item text not null);
create table seats (flight integer, seat text, primary key (flight, seat))"""


@dataclass
class Edit:
    by: int


@pytest.fixture
async def app(store: tinystore.Store) -> tinystore.Database:
    return await store.database("app", migrations={"0001_orders.sql": ORDERS})


async def _next[T](loop: AsyncIterator[T]) -> T:
    return await asyncio.wait_for(anext(loop), 20)


def _sum(state: Edit | None, entries: list[tinystore.LogEntry[Edit]]) -> Edit:
    return Edit((state.by if state else 0) + sum(each.value.by for each in entries))


# contract: SQL-70
# contract: SQL-71
async def test_each_key_numbers_its_own_in_a_transaction_too_and_if_seq_conflicts(app: tinystore.Database) -> None:
    edits = app.log("edits", Edit, keep="30d")
    assert await edits.append(7, Edit(1)) == 1
    assert await edits.append("other", Edit(1)) == 1

    async def add(tx: tinystore.SqlTx) -> int:
        await tx.exec("insert into orders (item) values ('lamp')")
        return await tx.with_(edits).append(7, Edit(2), if_seq=1)

    assert await app.tx(add) == 2
    with pytest.raises(tinystore.ConflictError):
        await edits.append(7, Edit(3), if_seq=1)
    assert sorted(await asyncio.gather(*(edits.append(8, Edit(1)) for _ in range(50)))) == list(range(1, 51))

    page = await edits.list(7, limit=1)
    assert ([each.seq for each in page.items], page.next, page.newest, page.reset) == ([1], 1, 2, None)
    rest = await edits.list(7, after=page.next)
    assert ([each.value for each in rest.items], rest.next) == ([Edit(2)], None)
    with pytest.raises(tinystore.InvalidError):
        await edits.list(7, after=-1)


# contract: SQL-72
async def test_a_tail_gives_the_rows_then_each_commit_with_no_gap_and_nothing_twice(app: tinystore.Database) -> None:
    edits = app.log("edits", Edit)
    for by in (1, 2, 3):
        await edits.append(7, Edit(by))
    tail = edits.tail(7, after=1)
    assert [(await _next(tail)).seq, (await _next(tail)).seq] == [2, 3]
    waiting = asyncio.ensure_future(_next(tail))
    await edits.append(8, Edit(9))
    await app.tx(lambda tx: tx.with_(edits).append(7, Edit(4)))
    entry = await waiting
    assert isinstance(entry, tinystore.LogEntry)
    assert (entry.seq, entry.value) == (4, Edit(4))
    writing = asyncio.gather(*(edits.append(7, Edit(by)) for by in range(100)))
    assert [(await _next(tail)).seq for _ in range(100)] == list(range(5, 105))
    await writing


# contract: SQL-73
async def test_a_compaction_becomes_the_state_a_reader_behind_begins_with(app: tinystore.Database) -> None:
    edits = app.log("edits", Edit)
    for by in (1, 2, 3):
        await edits.append(7, Edit(by))

    async def work(state: Edit | None, entries: list[tinystore.LogEntry[Edit]]) -> Edit:
        await edits.append(7, Edit(100))
        return _sum(state, entries)

    assert await edits.compact(7, work) == tinystore.LogReset(3, Edit(6))
    tail = edits.tail(7, after=2)
    first = await _next(tail)
    assert isinstance(first, tinystore.LogReset) and (first.seq, first.state) == (3, Edit(6))
    assert (await _next(tail)).seq == 4

    async def beaten(state: Edit | None, entries: list[tinystore.LogEntry[Edit]]) -> Edit:
        await edits.compact(7, _sum)
        return _sum(state, entries)

    with pytest.raises(tinystore.ConflictError):
        await edits.compact(7, beaten)


# contract: SQL-79
async def test_a_deleted_key_resets_a_tail_that_had_it_all_and_goes_with_its_row(app: tinystore.Database) -> None:
    edits = app.log("edits", Edit)
    await edits.append(7, Edit(1))
    tail = edits.tail(7)
    assert (await _next(tail)).seq == 1
    waiting = asyncio.ensure_future(_next(tail))

    async def remove(tx: tinystore.SqlTx) -> bool:
        await tx.exec("delete from orders where id = 7")
        return await tx.with_(edits).delete(7)

    assert await app.tx(remove)
    assert await waiting == tinystore.LogReset(2)
    assert not await edits.delete(7)
    assert await edits.append(7, Edit(2)) == 3
    assert (await _next(tail)).seq == 3
    assert await edits.delete(7)
    assert (await edits.list(7, after=1)).reset == tinystore.LogReset(4)


async def test_bytes_stay_bytes_and_a_state_past_one_message_comes_whole(app: tinystore.Database) -> None:
    updates = app.log("bytes", bytes)
    await updates.append(1, b"\x00\xff")
    assert (await updates.list(1)).items[0].value == b"\x00\xff"
    large = bytes(range(256)) * 12_000
    await updates.compact(1, lambda _state, _entries: large)
    first = await _next(updates.tail(1))
    assert isinstance(first, tinystore.LogReset) and first.state == large
    assert await app.drop_log("bytes")
    assert not await app.drop_log("bytes")


# contract: SQL-76
async def test_a_tables_changes_name_every_row_written(app: tinystore.Database) -> None:
    orders = app.changes("orders", keep="7d")
    assert (await orders.list()).items == []
    tail = orders.tail()
    waiting = asyncio.ensure_future(_next(tail))
    await app.exec("insert into orders (id, item) values (70, 'desk')")
    assert await waiting == tinystore.TableChange(1, "insert", 70)
    await app.exec("delete from orders where id = 70")
    assert await _next(tail) == tinystore.TableChange(2, "delete", 70)
    seats = app.changes("seats")
    await seats.list()
    await app.exec("insert into seats values (7, 'A1')")
    assert (await seats.list()).items == [tinystore.TableChange(1, "insert", (7, "A1"))]
    assert await app.drop_changes("seats")


@pytest.mark.skipif(not CORE, reason="the core is not built here")
def test_the_sync_module_follows_a_log_from_a_plain_loop() -> None:
    with open_temp() as store:
        db = store.database("app", migrations={"0001_orders.sql": ORDERS})
        edits = db.log("edits", Edit)
        assert [edits.append(7, Edit(by)) for by in (1, 2)] == [1, 2]
        seen: list[Any] = []
        for each in edits.tail(7):
            seen.append(each.seq)
            if len(seen) == 2:
                break
        assert seen == [1, 2]
        assert edits.compact(7, _sum).state == Edit(3)
        db.tx(lambda tx: tx.with_(edits).append(7, Edit(5)))
        assert edits.list(7).newest == 3
        assert db.tx(lambda tx: tx.with_(edits).delete(7))
        assert not edits.delete(7)
