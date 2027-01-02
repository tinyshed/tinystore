"""What a store was asked: a test's recording, through every way a store is reached, and the calls kept of a trace."""

from __future__ import annotations

import asyncio
import json
import logging
import re
from datetime import timedelta
from typing import TYPE_CHECKING

import pytest

import tinystore
from tinystore import sql, trace
from tinystore._trace_calls import share_of
from tinystore.sync.testing import open_temp as sync_open_temp
from tinystore.sync.testing import record_calls as sync_record_calls
from tinystore.testing import open_temp, record_calls
from ways import CORE

if TYPE_CHECKING:
    from pathlib import Path

PAGES = {"0001_pages.sql": "create table pages (id integer primary key, space integer, title text)"}
TRACE = "a1" * 16
MS = timedelta(milliseconds=1)

embedded = pytest.mark.skipif(not CORE, reason="the core is not built here")


async def test_a_read_in_a_loop_shows_as_one_line_of_fifty(store: tinystore.Store) -> None:
    db = await store.database("app", migrations=PAGES)
    await db.batch([sql("insert into pages values (?, 1, ?)", i, f"page {i}") for i in range(50)])
    async with record_calls(store) as calls:
        for row in await db.all("select id from pages"):
            await db.one("select title\n  from pages where id = ?", row["id"])
    assert len(calls) == 51, calls.summary()
    first = calls[0]
    assert (first.method, first.name, first.text, first.in_tx) == ("sql.all", "app", "select id from pages", False)
    assert first.place is not None and re.search(r"test_calls\.py:\d+$", first.place)
    assert all(call.took is not None and call.took > timedelta() for call in calls)
    assert re.match(
        r"51 calls\n  ×50 sql\.one app select title from pages where id = \?  \(.* ms, .*test_calls\.py:\d+\)\n"
        r"   ×1 sql\.all",
        calls.summary(),
    ), calls.summary()


async def test_every_engine_is_named_by_its_handle_and_a_transaction_by_its_statements(store: tinystore.Store) -> None:
    db = await store.database("app", migrations=PAGES)
    sessions = store.bucket("sessions", int)
    await sessions.set("before", 1)

    async def add(tx: tinystore.Tx) -> None:
        held = await tx.with_(sessions).get("a") or 0
        await tx.with_(sessions).set("a", held + 1)

    async def move(tx: tinystore.SqlTx) -> None:
        await tx.scalar("select count(*) from pages")
        await tx.exec("update pages set space = ? where id = ?", 2, 3)

    async with record_calls(store) as calls:
        await sessions.get("before")
        await store.queue("emails", int).add(1)
        await store.channel("chat").publish("hi")
        await store.events("audit").append("opened")
        await db.tx(move)
        await store.tx(add)
    assert [(call.method, call.name, call.in_tx) for call in calls] == [
        ("kv.get", "sessions", False),
        ("jobs.add", "emails", False),
        ("channels.publish", "chat", False),
        ("records.append", "audit", False),
        ("sql.tx", "app", False),
        ("sql.scalar", "app", True),
        ("sql.exec", "app", True),
        ("kv.get", "sessions", True),
        ("kv.tx", "sessions", False),
    ]


@embedded
async def test_a_recording_leaves_out_what_the_sdk_does_for_itself_and_ends_with_its_block() -> None:
    async with open_temp() as store:
        log = store.logger("api", console="off")
        kept = store.bucket("kept")
        async with record_calls(store) as calls:
            log.info("a line")
            await log.flush()
            await asyncio.gather(kept.get("a"))
        await kept.get("b")
        assert [(call.method, call.place) for call in calls] == [("kv.get", None)]


@embedded
def test_a_recording_without_asyncio() -> None:
    with sync_open_temp() as store:
        kept = store.bucket("kept")
        with sync_record_calls(store) as calls:
            kept.get("a")
            kept.get("b")
        kept.get("c")
        assert calls.summary().startswith("2 calls\n  ×2 kv.get kept  ("), calls.summary()


# contract: WIRE-17
@embedded
async def test_the_calls_of_a_trace_are_summed_with_no_value_in_them() -> None:
    async with open_temp(trace_calls=True) as store:
        db = await store.database("app", migrations=PAGES)
        with trace(trace_id=TRACE, span_id="c3" * 8):
            for i in range(20):
                await db.exec("insert into pages values (?, 1, ?)", i, "a secret")
            await db.tx(lambda tx: tx.all("select id from pages"))
        await db.all("select 1")
        seen = await store.calls(trace_id=TRACE)
        assert seen.count == 22
        most = seen.calls[0]
        assert (most.method, most.name, most.count) == ("sql.exec", "app", 20)
        assert most.text == "insert into pages values (?, 1, ?)"
        assert [call.method for call in seen.calls if call.in_tx] == ["sql.all"]
        assert re.match(r"22 calls, .* ms\n  ×20 sql\.exec app insert", seen.summary())
        (kept,) = (await store.events().list(trace_id=TRACE)).items
        assert (kept.stream, kept.name, kept.span_id) == ("tinystore_calls", "calls", "c3" * 8)
        assert "secret" not in json.dumps(dict(kept.fields))


@embedded
async def test_a_slow_trace_is_kept_and_not_a_quick_one_or_a_call_outside() -> None:
    async with open_temp(trace_calls={"slower_than": "40ms"}) as store:
        kept = store.bucket("kept")
        await kept.get("a")
        with trace(trace_id=TRACE):
            await kept.get("a")
        slow = "b2" * 16
        with trace(trace_id=slow):
            await kept.get("a")
            await asyncio.sleep(0.08)
            await kept.get("a")
        assert (await store.calls(trace_id=TRACE)).count == 0
        seen = await store.calls(trace_id=slow)
        assert seen.count == 2
        assert seen.took >= 75 * MS


@embedded
async def test_a_trace_is_written_once_it_is_quiet_and_by_the_close(directory: Path) -> None:
    async with await tinystore.open(directory, embedded=True, trace_calls=True) as store:
        kept = store.bucket("kept")
        with trace(trace_id=TRACE):
            await kept.get("a")
        await asyncio.sleep(1.7)
        assert await store.events("tinystore_calls").count() == 1
        with trace(trace_id=TRACE):
            await kept.get("a")
    async with await tinystore.open(directory, embedded=True) as again:
        assert (await again.calls(trace_id=TRACE)).count == 2


def test_a_share_of_traces_is_the_same_in_every_sdk() -> None:
    kept = sum(share_of(f"{i:032x}") < 0.1 for i in range(20_000))
    assert 1_600 < kept < 2_400
    assert f"{share_of(TRACE):.6f}" == "0.863974"


@embedded
async def test_an_open_that_would_keep_no_trace_is_refused() -> None:
    for options in ({}, {"sample": 2}, {"slower_than": "soon"}):
        with pytest.raises(tinystore.InvalidError):
            await open_temp(trace_calls=options)
    logging.getLogger().debug("no store is left open")
