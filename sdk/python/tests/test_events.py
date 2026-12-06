"""Streams of events as docs/guides/records/README.md has them, through each way a store is reached.

Appends written whole, reads by time and by what events hold a page at a
time, counts, what a store holds, a poll's cursor, a tail, another program's
lines, and a store's logger keeping its lines.
"""

from __future__ import annotations

import asyncio
import io
import json
import logging
import tempfile
from datetime import UTC, date, datetime, timedelta
from pathlib import Path
from typing import TYPE_CHECKING, Any

import pytest

import tinystore
from tinystore import Event
from ways import removed

if TYPE_CHECKING:
    from collections.abc import Callable

    from ways import Way

TRACE_ID = "4bf92f3577b34da6a3ce929d0e0e4736"
SPAN_ID = "00f067aa0ba902b7"


async def test_an_appended_event_comes_back_whole(store: tinystore.Store) -> None:
    audit = store.events("audit")
    changed_at = (datetime.now(UTC) - timedelta(minutes=1)).replace(microsecond=123000)
    await audit.append(
        "role.changed",
        {"user": 42, "id": 9007199254740993, "tags": ["a", "b"]},
        at=changed_at,
        context={"actor": 7},
        level="warn",
        message="role changed",
    )
    with tinystore.trace(trace_id=TRACE_ID, span_id=SPAN_ID):
        await audit.append("signed.in", {"user": 42})
    page = await audit.list()
    assert page.next is None
    assert [event.name for event in page.events] == ["role.changed", "signed.in"]
    changed, signed = page.events
    assert changed.at == changed_at
    assert changed.stream == "audit"
    assert changed.fields == {"user": 42, "id": 9007199254740993, "tags": ["a", "b"]}
    assert changed.context == {"actor": 7}
    assert (changed.level, changed.message) == ("warn", "role changed")
    assert (signed.trace_id, signed.span_id) == (TRACE_ID, SPAN_ID)


async def test_an_event_whose_id_its_stream_holds_is_written_as_nothing_and_its_id_read_back(
    store: tinystore.Store,
) -> None:
    deploys = store.events("deploys")
    delivery = "72d3162e-cc78-11e3-81ab-4c9367dc0958"
    assert await deploys.append("push", {"sha": "26a0865"}, id=delivery) is True
    assert await deploys.append("push", {"sha": "f00ba47"}, id=delivery) is False
    assert await deploys.append("tick") is True
    events = [Event("push", id=delivery), Event("tag", id="v0.2.0"), Event("tag", id="v0.2.0"), Event("tick")]
    assert await deploys.append(events) == 2
    page = await deploys.list()
    assert [(event.name, event.id) for event in page.events] == [
        ("push", delivery),
        ("tick", None),
        ("tag", "v0.2.0"),
        ("tick", None),
    ]
    assert page.events[0].fields == {"sha": "26a0865"}
    with pytest.raises(tinystore.InvalidError, match="an id"):
        await deploys.append("push", id="")


async def test_a_list_is_appended_whole_or_not_at_all_and_a_refused_event_names_its_place(
    store: tinystore.Store,
) -> None:
    clicks = store.events("clicks")
    with pytest.raises(tinystore.InvalidError, match="event 1"):
        await clicks.append([Event("view", {"page": 1}), Event("")])
    with pytest.raises(tinystore.TinystoreError):
        await clicks.append([Event("view", {"page": 1}), Event("view", at=datetime.now(UTC) + timedelta(hours=1))])
    assert await clicks.count() == 0


async def test_a_query_finds_by_what_events_hold_a_page_at_a_time(store: tinystore.Store) -> None:
    api = store.events("api")
    # a millisecond apart: a page never splits a time
    base = datetime.now(UTC) - timedelta(minutes=1)
    await api.append(
        [
            Event(
                "request",
                {"route": "/login" if n % 3 == 0 else "/notes", "ms": n},
                at=base + timedelta(milliseconds=n),
                level="error" if n % 10 == 0 else "info",
            )
            for n in range(30)
        ]
    )
    assert len((await api.list(where={"route": "/login"})).events) == 10
    assert [event.fields["ms"] for event in (await api.list(min_level="error")).events] == [0, 10, 20]
    assert [e.fields["ms"] for e in (await api.list(search="LOGIN", newest=True, limit=2)).events] == [27, 24]
    first = await api.list(limit=12)
    assert len(first.events) == 12 and first.next is not None
    assert [event.fields["ms"] async for event in api.all(limit=7)] == list(range(30))
    assert len((await store.events().list(streams=["api"], names=["request"])).events) == 30


# contract: REC-18
async def test_a_where_list_is_one_of_not_finds_an_absent_key_and_prefix_a_text(store: tinystore.Store) -> None:
    calls = store.events("calls")
    await calls.append(
        [
            Event("call", {"userId": 1, "op": "review.list"}),
            Event("call", {"userId": 2, "op": "drafts.get"}),
            Event("call", {"userId": 3, "op": "courses.list", "env": "test"}),
            Event("call", {"userId": 4, "tags": ["a", "b"]}),
        ]
    )

    async def users(**where: object) -> list[object]:
        return [event.fields["userId"] for event in (await calls.list(where=where)).events]

    assert await users(op=["review.list", "drafts.get"]) == [1, 2]
    assert await users(userId=(1, 3, 99)) == [1, 3]
    assert await users(env={"not": "test"}) == [1, 2, 4]
    assert await users(op={"not": ["review.list", "drafts.get"]}) == [3, 4]
    assert await users(op={"prefix": "courses."}) == [3]
    assert await users(tags=[["a", "b"]]) == [4]
    assert len(await calls.aggregate(by=["op"], where={"op": ["review.list", "drafts.get"]})) == 2
    wrong: list[dict[str, object]] = [{"op": []}, {"op": {"a": 1}}, {"op": {"prefix": ""}}]
    for where in wrong:
        with pytest.raises(tinystore.InvalidError):
            await calls.count(where=where)


# contract: REC-23
async def test_sessions_cut_a_read_by_a_pause_two_visits_ninety_minutes_apart_are_two(store: tinystore.Store) -> None:
    visits = store.events("visits")
    start = datetime.now(UTC) - timedelta(hours=4)

    def at(minutes: int) -> datetime:
        return start + timedelta(minutes=minutes)

    await visits.append(
        [
            Event("open", {"userId": 1}, at=at(0)),
            Event("click", {"userId": 1}, at=at(10)),
            Event("open", {"userId": 2}, at=at(5)),
            Event("open", {"userId": 1}, at=at(100)),
        ]
    )
    sessions = await visits.sessions(since="5h", by="userId", gap="30m", max_events=1)
    assert [(each.by["userId"], each.count, len(each.events)) for each in sessions] == [(1, 2, 1), (2, 1, 1), (1, 1, 1)]
    assert (sessions[0].from_, sessions[0].to, sessions[0].partial) == (at(0), at(10), False)
    first = await visits.sessions(since="5h", by=["userId"], gap="30m", first_sessions=1)
    assert [(each.by["userId"], each.events) for each in first] == [(1, []), (2, [])]
    with pytest.raises(tinystore.InvalidError):
        await visits.sessions(by="userId", gap="30m", max_events=1001)


# contract: REC-22
async def test_a_where_keeps_to_the_values_a_databases_statement_gives(store: tinystore.Store) -> None:
    db = await store.database(
        "school", migrations={"0001_teachers.sql": "create table teachers (id integer primary key)"}
    )
    await db.exec("insert into teachers (id) values (2)")
    used = store.events("used")
    await used.append([Event("open", {"userId": 1}), Event("open", {"userId": 2})])
    teachers = db.statement("select id from teachers")
    assert await used.count(since="1d", where={"userId": teachers}) == 1
    assert await used.count(where={"userId": {"not": teachers}}) == 1
    rows = await used.aggregate(by=["name"], distinct=["userId"], where={"userId": teachers})
    assert [(row.count, row.distinct["userId"]) for row in rows] == [(1, 1)]
    above = db.statement("select id from teachers where id > ?", 0)
    assert [event.fields["userId"] for event in (await used.list(where={"userId": above})).events] == [2]
    assert await store.events().count(streams=["used"], where={"userId": teachers}) == 1
    with pytest.raises(tinystore.InvalidError, match=r"db\.statement"):
        await used.count(where={"userId": tinystore.sql("select id from teachers")})
    with pytest.raises(tinystore.InvalidError):
        await used.count(where={"userId": db.statement("select x'07'")})


# contract: REC-22
async def test_a_statement_of_another_stores_database_is_refused_and_one_around_the_streams_transaction(
    way: Way, store: tinystore.Store
) -> None:
    migrations = {"0001_teachers.sql": "create table teachers (id integer primary key)"}
    elsewhere = Path(tempfile.mkdtemp(prefix="tinystore-py-other-"))
    other = await way.open(elsewhere)
    try:
        theirs = await other.database("school", migrations=migrations)
        their_teachers = theirs.statement("select id from teachers")
        for reads in (store.events("used"), store.events()):
            with pytest.raises(tinystore.InvalidError, match="a statement of another store's database"):
                await reads.count(where={"userId": their_teachers})
    finally:
        await other.close()
        await way.leave(elsewhere)
        await removed(elsewhere)
    db = await store.database("school", migrations=migrations)
    audit = db.events("audit")
    teachers = db.statement("select id from teachers")
    assert await audit.count(where={"userId": teachers}) == 0

    async def around(_tx: tinystore.SqlTx) -> int:
        return await audit.count(where={"userId": teachers})

    with pytest.raises(tinystore.InvalidError, match="made around the database's transaction"):
        await db.tx(around)


# contract: REC-19
async def test_largest_gives_the_events_of_a_keys_largest_numbers_and_top_reads_the_message(
    store: tinystore.Store,
) -> None:
    pages = store.events("pages")
    for ms in (120, 9000, 300):
        await pages.append("page-open", {"ms": ms, "path": f"/p{ms}"})
    slowest = await pages.largest("ms", names=["page-open"], since="1h", limit=2)
    assert [event.fields["path"] for event in slowest] == ["/p9000", "/p300"]
    with pytest.raises(tinystore.InvalidError):
        await pages.largest("ms", limit=1001)
    errors = store.events("client-errors")
    await errors.append("error", message="TypeError: x")
    await errors.append("error", message="TypeError: x")
    await errors.append("error", {"message": "copied"})
    assert await errors.top("message") == [tinystore.Top("TypeError: x", 2), tinystore.Top("copied", 1)]


# contract: REC-20
async def test_delete_takes_a_persons_events_out_of_every_stream_named_once_and_takes_a_where(
    store: tinystore.Store,
) -> None:
    activity, errors = store.events("activity"), store.events("client-errors-of-users")
    for user_id in (97516, 97517, 97516):
        await activity.append("click", {"userId": user_id})
        await errors.append("error", context={"userId": user_id})
    streams = ["activity", "client-errors-of-users"]
    assert await store.events().delete(streams=streams, where={"userId": 97516}) == 4
    assert await store.events().delete(streams=streams, where={"userId": 97516}) == 0
    later = datetime.now(UTC) + timedelta(minutes=1)
    assert await activity.delete(where={"userId": [97516, 97517]}, to=later) == 1
    assert await errors.count() == 1
    refused: list[dict[str, Any]] = [{}, {"where": {}}, {"where": {"userId": 1}, "search": "x"}]
    for query in refused:
        with pytest.raises(tinystore.InvalidError):
            await activity.delete(**query)


# contract: REC-16, REC-17
async def test_fill_gives_a_row_for_every_span_and_a_calendars_rows_their_local_date(store: tinystore.Store) -> None:
    repro = store.events("repro")
    await repro.append("call", {"op": "a"})
    hours = await repro.aggregate(names=["call"], since="6h", every="1h", fill=True)
    assert len(hours) >= 6
    assert sum(row.count for row in hours) == 1
    assert all(row.date is None for row in hours)
    days = await repro.aggregate(since="3d", calendar="day", time_zone="Europe/Moscow", fill=True)
    assert len(days) >= 3
    assert all(isinstance(row.date, date) for row in days)
    with pytest.raises(tinystore.InvalidError):
        await repro.aggregate(every="1h", fill=True)


# contract: REC-15
async def test_a_field_no_query_has_is_invalid_named_never_dropped(store: tinystore.Store) -> None:
    api = store.events("api")
    with pytest.raises(tinystore.InvalidError, match=r"records query: no field `name`; did you mean `names`\?"):
        await api.count(name="request")  # type: ignore[call-arg]
    with pytest.raises(tinystore.InvalidError, match="did you mean `streams`"):
        await store.events().list(stream="api")  # type: ignore[call-arg]
    with pytest.raises(tinystore.InvalidError, match="no field `op`"):
        await api.aggregate(op="increase")  # type: ignore[call-arg]


async def test_a_condition_given_as_none_is_invalid_never_a_condition_left_out(store: tinystore.Store) -> None:
    api = store.events("api")
    with pytest.raises(tinystore.InvalidError):
        await api.list(trace_id=None)  # type: ignore[arg-type]
    with pytest.raises(tinystore.InvalidError):
        await api.count(where={"user": None})


async def test_counts_a_keys_top_values_and_rows_of_a_span_with_their_stats(store: tinystore.Store) -> None:
    checkout = store.events("checkout")
    await checkout.append(
        [Event("paid", {"method": "card" if ms < 25 else "cash", "ms": ms}) for ms in (10, 20, 30, 40)]
    )
    assert await checkout.count(names=["paid"]) == 4
    assert await checkout.top("method") == [tinystore.Top("card", 2), tinystore.Top("cash", 2)]
    rows = await checkout.aggregate(by=["method"], stats=["ms"], distinct=["ms"])
    assert [(row.by, row.count, row.stats["ms"], row.distinct) for row in rows] == [
        ({"method": "card"}, 2, tinystore.Stats(2, 30, 10, 20, 15.0), {"ms": 2}),
        ({"method": "cash"}, 2, tinystore.Stats(2, 70, 30, 40, 35.0), {"ms": 2}),
    ]


async def test_a_rows_percentiles_are_its_own_numbers_at_their_nearest_rank(store: tinystore.Store) -> None:
    checkout = store.events("checkout")
    await checkout.append([Event("paid", {"ms": 20}) for _ in range(99)] + [Event("paid", {"ms": 4000})])
    [row] = await checkout.aggregate(percentiles={"ms": [50, 95, 99, 100], "missing": [50]})
    percentile = tinystore.Percentile
    assert row.percentiles == {
        "ms": [percentile(50, 20), percentile(95, 20), percentile(99, 20), percentile(100, 4000)]
    }
    assert isinstance(row.percentiles["ms"][0].value, int)
    with pytest.raises(tinystore.InvalidError):
        await checkout.aggregate(percentiles={"ms": [0]})


async def test_a_store_says_its_streams_what_each_keeps_and_the_keys_events_hold(store: tinystore.Store) -> None:
    kept = store.events("kept", keep="30d")
    await kept.append("signup", {"plan": "pro", "user": 1})
    found = [info for info in await store.events().streams() if info.name == "kept"]
    assert len(found) == 1 and found[0].keep == "30d"
    assert found[0].retained_from <= found[0].newest
    assert await kept.field_names(prefix="p") == ["plan"]


# contract: REC-14
async def test_a_stream_says_which_names_and_fields_its_events_carry(store: tinystore.Store) -> None:
    orders = store.events("orders")
    for order_id in range(100):
        order = {"order_id": order_id, "amount": 12.5, "currency": "EUR", "paid": order_id % 3 != 0}
        await orders.append("order.paid", order)
    await orders.append("order.refunded", {"order_id": 3, "note": None}, context={"actor": 7})
    field = tinystore.FieldInfo
    assert await store.events().fields("orders") == tinystore.StreamFields(
        [tinystore.NameCount("order.paid", 100), tinystore.NameCount("order.refunded", 1)],
        [
            field("amount", ["float"], 100),
            field("currency", ["text"], 100),
            field("note", ["null"], 1),
            field("order_id", ["integer"], 101),
            field("paid", ["bool"], 100),
        ],
        [field("actor", ["integer"], 1)],
    )
    assert await store.events().fields("nothing") == tinystore.StreamFields([], [], [])
    with pytest.raises(tinystore.InvalidError):
        await store.events().fields("Not A Name")


async def test_a_poll_gives_a_cursor_and_nothing_not_packed_yet(store: tinystore.Store) -> None:
    batch = await store.events().poll()
    assert batch.events == []
    assert batch.cursor != ""
    with pytest.raises(tinystore.InvalidError):
        await store.events().poll(batch.cursor, limit=0)


async def test_a_tail_gives_the_events_written_after_it_a_batch_as_they_come(store: tinystore.Store) -> None:
    live = store.events("live")
    tail = live.tail(names=["tick"])
    first = asyncio.ensure_future(anext(tail))

    async def tick() -> None:
        n = 0
        while True:
            await live.append("tick", {"n": n})
            n += 1
            await asyncio.sleep(0.02)

    ticking = asyncio.ensure_future(tick())
    try:
        batch = await asyncio.wait_for(first, 10)
        assert batch.missed == 0
        assert ("live", "tick") in [(event.stream, event.name) for event in batch.events]
    finally:
        ticking.cancel()
        await tail.aclose()


async def test_another_programs_output_becomes_events_however_it_was_cut(store: tinystore.Store) -> None:
    async with store.events("child").lines() as out:
        await out.write('level=warn msg="slow request" ms=12')
        await out.write(b'00\n{"level":30,"msg":"ok"}\nthe last line')
    assert out.dropped == 0
    events = (await store.events("child").list()).events
    assert [(event.name, event.level) for event in events] == [("logfmt", "warn"), ("json", "info"), ("log", None)]
    assert events[2].message == "the last line"
    with pytest.raises(tinystore.ClosedError):
        await out.write("late\n")


async def test_nothing_damaged_is_listed_and_what_still_reads_is_never_dropped(store: tinystore.Store) -> None:
    await store.events("audit").append("signed.in", {"user": 42})
    every = store.events()
    assert await every.damaged() == []
    now = datetime.now(UTC)
    with pytest.raises(tinystore.InvalidError):
        await every.drop(tinystore.Damage("head row", 1, "audit", now, now, ""))


async def test_a_stores_logger_never_waits_a_full_buffer_drops_and_counts(store: tinystore.Store) -> None:
    log = store.logger("busy", console="off", buffer=2)
    for n in range(6):
        log.info("a line", n=n)
    assert log.dropped > 0
    await log.flush()
    kept = len((await store.events("busy").list()).events)
    assert kept + log.dropped == 6


async def test_a_stores_logger_keeps_a_buffer_of_more_text_than_one_request_holds(store: tinystore.Store) -> None:
    log = store.logger("stacks", console="off", buffer=64)
    stack = "x" * (100 * 1024)
    for _ in range(24):
        log.error("failed", stack=stack)
    await log.flush()
    assert (await store.events("stacks").count(since="1h"), log.dropped) == (24, 0)


async def test_a_stores_logger_keeps_its_lines_their_fields_and_the_context_of_bind(store: tinystore.Store) -> None:
    log = store.logger("worker", console="off")
    log.info("started", port=3000)
    log.bind(job=7).warning("slow", ms=1200)
    log.event("signup", plan="pro")
    await log.flush()
    events = (await store.events("worker").list()).events
    assert [(event.name, event.level, event.message) for event in events] == [
        ("log", "info", "started"),
        ("log", "warn", "slow"),
        ("signup", None, None),
    ]
    assert (events[1].fields, events[1].context) == ({"ms": 1200}, {"job": 7})
    assert log.dropped == 0


# contract: LOG-10
async def test_a_key_a_nested_bind_gives_again_is_kept_and_found_by_its_new_value_alone(store: tinystore.Store) -> None:
    log = store.logger("access", console="off")
    log.bind(component="http", user=7).bind(component="access").info("request completed")
    await log.flush()
    access = store.events("access")
    assert [event.context for event in (await access.list()).events] == [{"component": "access", "user": 7}]
    found = [len((await access.list(where={"component": c})).events) for c in ("access", "http")]
    assert found == [1, 0]


async def test_a_handler_gives_logging_the_stores_logger(store: tinystore.Store) -> None:
    worker = logging.getLogger("tinystore-test-worker")
    worker.propagate = False
    worker.setLevel(logging.DEBUG)
    handler = store.log_handler("jobs", console="off")
    worker.addHandler(handler)
    try:
        worker.info("job done", extra={"job": 7})
        try:
            raise ValueError("card declined")
        except ValueError:
            worker.exception("charge failed")
    finally:
        worker.removeHandler(handler)
    await handler.logger.flush()
    events = (await store.events("jobs").list()).events
    assert [(event.level, event.message) for event in events] == [("info", "job done"), ("error", "charge failed")]
    assert events[0].fields == {"job": 7}
    assert events[0].context == {"logger": "tinystore-test-worker"}
    assert "card declined" in events[1].fields["error"]


def _messages(out: io.StringIO) -> list[str]:
    """The messages a JSON console printed, an event's name in place of one."""
    return [(line.get("msg") or line["event"]) for line in map(json.loads, out.getvalue().splitlines())]


# contract: LOG-08
async def test_a_stores_logger_with_a_console_part_prints_less_than_it_keeps(store: tinystore.Store) -> None:
    out = io.StringIO()
    levels: tinystore.Levels = {"store": "info", "console": "warning"}
    log = store.logger("quiet", level=levels, console="json", to=out, env=False)
    log.debug("cache miss")
    log.info("signed in")
    log.warning("slow request")
    log.event("signup", plan="pro")
    await log.flush()
    events = (await store.events("quiet").list()).events
    assert _messages(out) == ["slow request", "signup"]
    assert [event.message or event.name for event in events] == ["signed in", "slow request", "signup"]


def _logged_through(handler: logging.Handler, log: Callable[[logging.Logger], None]) -> None:
    """Logs through a logging logger of every level that hands its records to handler alone."""
    worker = logging.getLogger("tinystore-test-handled")
    worker.propagate = False
    worker.setLevel(logging.DEBUG)
    worker.addHandler(handler)
    try:
        log(worker)
    finally:
        worker.removeHandler(handler)


def _three_levels(worker: logging.Logger) -> None:
    worker.debug("cache miss")
    worker.info("signed in")
    worker.warning("slow request")


# contract: LOG-08
async def test_a_handler_takes_the_stores_loggers_level_in_two_parts(store: tinystore.Store) -> None:
    out = io.StringIO()
    levels: tinystore.Levels = {"store": "info", "console": "warning"}
    handler = store.log_handler("handled", level=levels, console="json", to=out, env=False)
    _logged_through(handler, _three_levels)
    await handler.logger.flush()
    events = (await store.events("handled").list()).events
    assert _messages(out) == ["slow request"]
    assert [event.message for event in events] == ["signed in", "slow request"]


# contract: LOG-07
async def test_a_handler_follows_log_level_as_the_stores_logger_does(
    store: tinystore.Store, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("LOG_LEVEL", "warning")
    handler = store.log_handler("leveled", console="off")
    _logged_through(handler, _three_levels)
    await handler.logger.flush()
    events = (await store.events("leveled").list()).events
    assert [event.message for event in events] == ["slow request"]
