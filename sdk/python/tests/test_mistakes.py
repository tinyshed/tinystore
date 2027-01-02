"""What an error says of a mistake a program's author can act on, and the mistakes that once passed in silence."""

from __future__ import annotations

import asyncio
import copy
import dataclasses
import inspect
import logging
import pickle
import time
import traceback
import typing
import warnings
from dataclasses import dataclass
from datetime import UTC, datetime
from typing import TYPE_CHECKING, Any, cast
from unittest import mock

import pytest

import tinystore
import tinystore.sync
from tinystore import bounds
from tinystore._gone import GoneNameError, answer_gone
from tinystore._wire.gone import Gone, gone
from tinystore._wire.reasons import reasons
from tinystore.errors import error_of, mistake
from tinystore.sync.testing import open_temp as open_plain
from tinystore.testing import open_temp
from ways import CORE, until

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Awaitable, Callable
    from pathlib import Path

    from ways import Way

NOTES = {"0001_notes.sql": "create table notes (id integer primary key, title text not null)"}
INSERT = "insert into notes (title) values (?)"

embedded = pytest.mark.skipif(not CORE, reason="the core is not built here")


@pytest.fixture
async def db(store: tinystore.Store) -> tinystore.Database:
    return await store.database("app", migrations=NOTES)


@pytest.fixture
async def alone() -> AsyncIterator[tinystore.Store]:
    """A store in this process, for what does not depend on how it is reached."""
    async with open_temp() as store:
        yield store


# contract: ERR-08
def test_an_error_says_its_reason_and_fix_and_its_text_stays_one_line() -> None:
    err = mistake("tx/bypassed", "sql app: a write: made around the transaction")
    assert isinstance(err, tinystore.InvalidError)
    assert (err.reason, err.fix) == ("tx/bypassed", reasons["tx/bypassed"].fix)
    assert str(err) == err.message == "sql app: a write: made around the transaction"
    assert repr(err) == "InvalidError('sql app: a write: made around the transaction', reason='tx/bypassed')"
    plain = tinystore.ConflictError("read again")
    assert (plain.reason, plain.fix, traceback.format_exception_only(plain)) == (
        None,
        None,
        ["tinystore.errors.ConflictError: read again\n"],
    )


# contract: ERR-08
def test_an_error_of_the_wire_says_the_reason_it_came_with() -> None:
    table = error_of("invalid", "no such table: orders", {"reason": "sql/missing-table"})
    assert (table.reason, table.fix) == ("sql/missing-table", reasons["sql/missing-table"].fix)
    # a server older than the reasons names the limit alone
    limit = error_of("limit", "too many", {"limit": "set_many documents", "wanted": "1001", "bound": "1000"})
    assert limit.reason == "limit/set-many-documents"
    assert limit.fix is not None and "SET_MANY_DOCUMENTS" in limit.fix
    assert error_of("limit", "too many", {"limit": "a bound of tomorrow"}).reason is None
    # and a newer one may say a reason this package has no fix for
    newer = error_of("invalid", "no", {"reason": "sql/of-tomorrow"})
    assert (newer.reason, newer.fix) == ("sql/of-tomorrow", None)
    assert traceback.format_exception_only(newer)[1:] == ["(reason sql/of-tomorrow)\n"]


# contract: ERR-08
async def test_what_the_store_refuses_comes_with_its_reason_whichever_way_it_is_reached(
    store: tinystore.Store, db: tinystore.Database
) -> None:
    async def expired(tx: tinystore.SqlTx) -> None:
        await tx.all("select titel from notes")

    calls: list[tuple[str, Callable[[], Awaitable[Any]]]] = [
        ("sql/missing-table", lambda: db.all("select * from orders")),
        ("sql/missing-column", lambda: db.tx(expired)),
        ("limit/value-bytes", lambda: store.bucket("pages", str).set("a", "x" * (2 << 20))),
    ]
    for reason, call in calls:
        with pytest.raises(tinystore.TinystoreError) as refused:
            await call()
        assert (refused.value.reason, refused.value.fix) == (reason, reasons[reason].fix)


# contract: ERR-08
def test_a_traceback_shows_the_fix_and_the_reason_wherever_it_is_printed(caplog: pytest.LogCaptureFixture) -> None:
    err = mistake("store/closed", "the store is closed")
    said = f"ClosedError: the store is closed\n{err.fix}\n(reason store/closed)"
    with pytest.raises(tinystore.ClosedError) as raised:
        raise err
    assert said in "".join(traceback.format_exception(raised.value))
    assert said in raised.exconly()
    assert str(err.fix) in str(raised.getrepr()) and "(reason store/closed)" in str(raised.getrepr())
    try:
        raise err
    except tinystore.ClosedError:
        logging.getLogger("program").exception("the work failed")
    assert said in caplog.text


def _pickled(err: Any) -> Any:
    return pickle.loads(pickle.dumps(err))


@pytest.mark.parametrize("again", [copy.copy, copy.deepcopy, _pickled])
def test_an_error_copied_or_pickled_says_its_way_on_once(again: Callable[[Any], Any]) -> None:
    limit = error_of("limit", "too many", {"limit": "value bytes", "wanted": "3", "bound": "2"})
    limit.add_note("as the import ran")
    left = GoneNameError("gone", fix="Read it.")
    errors: list[tinystore.TinystoreError] = [limit, mistake("tx/ended", "over"), left]
    for err in errors:
        made = again(err)
        assert type(made) is type(err)
        assert (made.reason, made.fix, made.__notes__) == (err.reason, err.fix, err.__notes__)
        assert traceback.format_exception_only(made) == traceback.format_exception_only(err)


async def _nothing_written(db: tinystore.Database) -> bool:
    return await db.scalar(int, "select count(*) from notes") == 0


# contract: ERR-10
async def test_a_call_of_a_transaction_never_awaited_is_named_and_nothing_commits(db: tinystore.Database) -> None:
    async def forgets(tx: tinystore.SqlTx) -> None:
        await tx.exec(INSERT, "first")
        tx.exec(INSERT, "a secret")  # pyright: ignore[reportUnusedCoroutine]

    with warnings.catch_warnings():
        # Python's own warning, far from the transaction, is not said beside the error
        warnings.simplefilter("error")
        with pytest.raises(tinystore.InvalidError) as refused:
            await db.tx(forgets)
    assert refused.value.reason == "tx/unawaited"
    assert f'tx.exec("{INSERT}")' in refused.value.message and "secret" not in refused.value.message
    assert await _nothing_written(db)


# contract: ERR-10
async def test_a_task_of_a_transaction_left_alone_is_named_and_nothing_commits(db: tinystore.Database) -> None:
    sends = db.queue("sends", int)
    left: list[asyncio.Task[Any]] = []

    async def begun(tx: tinystore.SqlTx) -> None:
        left.append(asyncio.create_task(tx.with_(sends).add(1)))
        left.append(asyncio.create_task(tx.table("notes").insert({"title": "a secret"})))
        await asyncio.sleep(0)

    async def unbegun(tx: tinystore.SqlTx) -> None:
        left.append(asyncio.create_task(tx.exec(INSERT, "a secret")))

    for fn, named in ((begun, ("jobs queue sends: add", "table notes: insert")), (unbegun, ("tx.exec",))):
        with pytest.raises(tinystore.InvalidError) as refused:
            await db.tx(fn)
        assert refused.value.reason == "tx/unawaited"
        for name in named:
            assert name in refused.value.message
        assert "secret" not in refused.value.message
    await asyncio.gather(*left, return_exceptions=True)
    assert await _nothing_written(db)
    assert (await sends.counts()).waiting == 0


# contract: ERR-10
async def test_a_preview_and_the_stores_own_transaction_name_what_was_not_awaited(
    store: tinystore.Store, db: tinystore.Database
) -> None:
    settings = store.bucket("settings", str)

    async def sets(tx: tinystore.Tx) -> None:
        tx.with_(settings).under("42").set("theme", "a secret")  # pyright: ignore[reportUnusedCoroutine]

    with pytest.raises(tinystore.InvalidError, match="kv bucket settings: set") as refused:
        await store.tx(sets)
    assert refused.value.reason == "tx/unawaited" and "secret" not in refused.value.message
    assert await settings.under("42").get("theme") is None

    async def previews(tx: tinystore.SqlTx) -> None:
        tx.exec("delete from notes")  # pyright: ignore[reportUnusedCoroutine]

    with pytest.raises(tinystore.InvalidError, match="delete from notes"):
        await db.preview(previews)


async def test_calls_awaited_together_in_a_lambda_or_given_up_commit_as_ever(db: tinystore.Database) -> None:
    async def together(tx: tinystore.SqlTx) -> None:
        await asyncio.gather(*(tx.exec(INSERT, str(n)) for n in range(200)))
        given_up = asyncio.create_task(tx.scalar("select 1"))
        given_up.cancel()
        await asyncio.gather(given_up, return_exceptions=True)

    await db.tx(together)
    await db.tx(lambda tx: tx.exec(INSERT, "one more"))
    assert await db.scalar(int, "select count(*) from notes") == 201


async def test_an_exception_of_the_function_is_the_one_raised(db: tinystore.Database) -> None:
    async def fails(tx: tinystore.SqlTx) -> None:
        task = asyncio.create_task(tx.exec(INSERT, "a"))
        await asyncio.sleep(0)
        task.cancel()
        raise KeyError("its own")

    with pytest.raises(KeyError, match="its own"):
        await db.tx(fails)
    assert await _nothing_written(db)


async def test_a_transaction_used_after_its_end_says_so(store: tinystore.Store, db: tinystore.Database) -> None:
    settings = store.bucket("settings", str)
    kept: list[Any] = []

    async def keeps(tx: Any) -> None:
        kept.append(tx)

    await db.tx(keeps)
    await store.tx(keeps)
    late: list[Callable[[], Awaitable[Any]]] = [
        lambda: kept[0].exec(INSERT, "late"),
        lambda: kept[0].with_(db.bucket("drafts", int)).get("k"),
        lambda: kept[1].with_(settings).set("k", "late"),
    ]
    for call, reason in zip(late, ("tx/ended", "tx/new-handle", "tx/ended"), strict=True):
        with pytest.raises(tinystore.InvalidError) as refused:
            await call()
        assert refused.value.reason == reason


def test_every_class_a_transaction_gives_notes_its_calls() -> None:
    given = {"SqlTx", "Table"}
    for with_ in (tinystore.SqlTx.with_, tinystore.Tx.with_):
        for overload in typing.get_overloads(with_):
            given.add(overload.__annotations__["return"].split("[")[0])
    assert {"Bucket", "TxQueue", "StoreTxQueue", "TxMirror"} <= given
    unnoted = [
        f"{name}.{call}"
        for name in given - {"VisibleTable"}
        for call, fn in inspect.getmembers(getattr(tinystore, name), inspect.iscoroutinefunction)
        if call[0] != "_" and not hasattr(fn, "__wrapped__")
    ]
    assert unnoted == [], "mark its class with @noted"


@embedded
def test_without_asyncio_a_call_another_thread_still_makes_is_named() -> None:
    from concurrent.futures import ThreadPoolExecutor

    with open_temp_sync() as store, ThreadPoolExecutor() as pool:
        db = store.database("app", migrations=NOTES)
        left: list[Any] = []

        def begins(tx: tinystore.sync.SqlTx) -> None:
            left.extend(pool.submit(tx.exec, INSERT, "a secret") for _ in range(8))
            left[0].result()

        refusals: list[tinystore.InvalidError] = []
        try:
            db.tx(begins)
        except tinystore.InvalidError as err:
            refusals.append(err)
        for err in refusals:
            # the threads may all have been done in time, and then nothing is amiss
            assert err.reason == "tx/unawaited" and "secret" not in err.message
            assert db.scalar("select count(*) from notes") == 0
        # one that comes after the commit is refused where it was made
        refused = [each.exception() for each in left]
        assert all(each is None or each.reason == "tx/ended" for each in refused)


def open_temp_sync() -> Any:
    from tinystore.sync.testing import open_temp

    return open_temp()


@dataclass
class Shoe:
    name: str
    price: int


# contract: ERR-09
async def test_an_option_a_call_does_not_know_is_refused_with_the_nearest_and_changes_nothing(
    alone: tinystore.Store,
) -> None:
    settings = alone.bucket("settings", str)
    await settings.set("theme", "dark")
    seen = await settings.entry("theme")
    assert seen is not None
    shoes = alone.index("shoes", Shoe, fields=["name"], filters=["price"])
    samples = alone.metrics
    jobs = alone.queue("jobs", int)
    calls: list[tuple[str, str | None, Callable[[], Awaitable[Any]]]] = [
        ("if_versoin", "if_version", lambda: cast("Any", settings).delete("theme", if_versoin=b"other")),
        ("ttll", "ttl", lambda: cast("Any", settings).set("theme", "light", ttll="1s")),
        ("arround", "around", lambda: shoes.search("red", snippet={"field": "name", "arround": 3})),
        ("gtt", "gt", lambda: shoes.search("red", where={"price": {"gtt": 3}})),
        ("prefixx", "prefix", lambda: samples.latest(name="hits", where={"path": {"prefixx": "/a"}})),
        ("prefixx", "prefix", lambda: alone.events("audit").list(where={"path": {"prefixx": "/a"}})),
        ("nam", "name", lambda: cast("Any", samples).latest(nam="hits")),
        ("result", None, lambda: jobs.settle("1", cast("Any", {"done": 1, "result": 2}))),
        ("sampel", "sample", lambda: open_temp(trace_calls={"sampel": 1}).__aenter__()),
        ("systm", "system", lambda: open_temp(self_metrics={"systm": False}).__aenter__()),
    ]
    for wrong, near, call in calls:
        with pytest.raises(tinystore.InvalidError) as refused:
            await call()
        assert refused.value.reason == "option/unknown", wrong
        assert f"`{wrong}`" in refused.value.message
        assert near is None or f"did you mean `{near}`?" in refused.value.message
    with pytest.raises(tinystore.InvalidError, match="a dict as the value itself goes in a list"):
        await alone.events("audit").list(where={"path": {"street": "Main"}})
    with pytest.raises(tinystore.InvalidError, match="no option `consle`; did you mean `console`"):
        alone.logger("worker", level=cast("Any", {"consle": "info"}))
    with pytest.raises(TypeError, match="tll"):
        cast("Any", alone).bucket("sessions", tll="30d")
    assert await settings.get("theme") == "dark"


@pytest.mark.parametrize("call", ["file", "each", "upload"])
async def test_an_answer_read_by_half_holds_neither_the_close_nor_its_server(
    way: Way, directory: Path, call: str
) -> None:
    store = await way.open(directory)
    try:
        held = await _held(store, call)
        began = time.monotonic()
    finally:
        await store.close()
    assert time.monotonic() - began < 5, "a private child drained it for ten seconds"
    with pytest.raises(tinystore.ClosedError) as ended:
        while True:
            await held()
    assert ended.value.reason == "store/closed"
    await way.leave(directory)


async def _held(store: tinystore.Store, call: str) -> Callable[[], Awaitable[Any]]:
    """An answer larger than what comes ahead of its reader, begun and kept."""
    films = store.files("films")
    if call == "upload":
        upload = films.upload("b.bin")
        await upload.__aenter__()
        await upload.write(b"x" * (3 << 20))
        return lambda: upload.write(b"x" * (2 << 20))
    if call == "file":
        await films.put("a.bin", b"x" * (16 << 20))
        found = await films.get("a.bin")
        assert found is not None
        chunks = aiter(found)
        await anext(chunks)
        return lambda: anext(chunks)
    db = await store.database("rows")
    await db.exec("create table n (id integer primary key, t text)")
    numbers = "with recursive c (x) as (select 1 union all select x + 1 from c where x < 100000)"
    await db.exec(f"insert into n (t) {numbers} select hex(randomblob(40)) from c")
    rows = aiter(db.each("select * from n"))
    await anext(rows)
    return lambda: anext(rows)


@embedded
async def test_a_call_that_waits_because_kept_answers_hold_every_stream_is_told_of_once(
    alone: tinystore.Store, monkeypatch: pytest.MonkeyPatch
) -> None:
    said: list[tuple[str, dict[str, Any]]] = []
    monkeypatch.setattr("tinystore._session.LONG_WAIT", 0.05)

    def says(_: str, message: str, fields: dict[str, Any]) -> None:
        said.append((message, fields))

    monkeypatch.setattr("tinystore._session.say_own", says)
    films = alone.files("films")
    await films.put("a.bin", b"x" * (4 << 20))
    found = await films.get("a.bin")
    assert found is not None
    held = [aiter(found) for _ in range(1024)]
    await asyncio.gather(*(anext(each) for each in held))
    waiting = [asyncio.ensure_future(films.head("a.bin")) for _ in range(2)]
    await until(lambda: bool(said))
    for each in held:
        await cast("Any", each).aclose()
    assert all(each is not None for each in await asyncio.gather(*waiting))
    ((message, fields),) = said
    assert "every stream of the connection is in use" in message
    assert fields == {"streams": 1024, "in_use": "blobs.read ×1024"}


def test_a_name_that_is_gone_says_what_to_write_and_breaks_nothing_that_asks() -> None:
    module = cast("Any", bounds)
    with pytest.raises(AttributeError) as refused:
        _ = module.QUERY_SERIES
    err = refused.value
    assert isinstance(err, tinystore.InvalidError)
    assert (str(err), err.reason) == ("bounds.QUERY_SERIES is gone since 0.14.0", "name/gone")
    assert err.fix is not None and err.fix.startswith("Take the cut out")
    assert err.fix in refused.exconly()
    assert not hasattr(module, "QUERY_SERIES")
    assert getattr(module, "QUERY_SERIES", 1) == 1
    with pytest.raises(AttributeError, match=r"module 'tinystore\.bounds' has no attribute 'NEVER'") as never:
        _ = module.NEVER
    assert not isinstance(never.value, tinystore.InvalidError)
    assert "QUERY_SERIES" not in dict(inspect.getmembers(module))
    assert not hasattr(mock.create_autospec(module), "QUERY_SERIES")


@dataclass(frozen=True, slots=True)
class _Page:
    items: list[int]


def test_a_class_that_lost_a_name_answers_for_it_and_copies_as_ever(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setitem(gone, "_Page", {"entries": Gone("0.16.0", "Read `items`.")})
    answer_gone({"_Page": _Page})
    page = _Page([1, 2])
    with pytest.raises(tinystore.InvalidError, match=r"_Page\.entries is gone since 0\.16\.0") as refused:
        _ = cast("Any", page).entries
    assert refused.value.fix == "Read `items`."
    with pytest.raises(AttributeError, match="'_Page' object has no attribute 'other'"):
        _ = cast("Any", page).other
    assert getattr(page, "entries", None) is None
    assert copy.copy(page) == copy.deepcopy(page) == pickle.loads(pickle.dumps(page)) == page
    assert "entries" not in dict(inspect.getmembers(page))
    assert not hasattr(mock.Mock(spec=page), "entries")


def test_a_name_that_is_gone_says_so_to_who_asks_its_module() -> None:
    with pytest.raises(AttributeError, match=r"bounds\.QUERY_SERIES is gone since 0\.14\.0") as bound:
        _ = cast("Any", tinystore.bounds).QUERY_SERIES
    assert isinstance(bound.value, tinystore.InvalidError)
    for package in (tinystore, tinystore.sync):
        with pytest.raises(GoneNameError, match=r"tinystore\.FilePage is gone since 0\.16\.0") as page:
            _ = cast("Any", package).FilePage
        assert page.value.fix is not None and "tinystore.Page[tinystore.FileInfo]" in page.value.fix
        assert not hasattr(package, "FilePage")
    # Python's own words at an import, and never a crash
    with pytest.raises(ImportError, match="cannot import name 'FilePage'"):
        exec("from tinystore import FilePage")


async def _pages(store: tinystore.Store) -> list[tuple[Any, str]]:
    """A page of each engine, and the field it had."""
    db = await store.database("app", migrations=NOTES)
    await store.metrics.ingest(tinystore.Series("cpu", "gauge", {"host": "web-1"}, [(datetime.now(UTC), 1.0)]))
    metrics = store.metrics
    return [
        (await store.bucket("pages", str).list(), "entries"),
        (await store.files("pages").list(), "files"),
        (await store.queue("pages").list(), "jobs"),
        (await store.events("pages").list(since="1h"), "events"),
        (await db.table("notes").order_by("id").list(), "rows"),
        (await metrics.names(), "names"),
        (await metrics.label_names("cpu"), "labels"),
        (await metrics.label_values("cpu", "host"), "values"),
        (await metrics.read(name="cpu", since="1h"), "series"),
        (await metrics.aggregate(name="cpu", since="1h", op="avg"), "groups"),
        (await metrics.compare_groups("cpu", op="avg", window="1h", against="3h"), "groups"),
    ]


async def test_a_page_answers_for_the_field_its_own_engine_had_and_for_no_other(alone: tinystore.Store) -> None:
    pages = await _pages(alone)
    had = {field for _, field in pages}
    for page, field in pages:
        assert isinstance(page.items, list)
        with pytest.raises(tinystore.InvalidError, match=rf"Page\.{field} is gone since 0\.16\.0") as refused:
            getattr(page, field)
        assert (refused.value.reason, refused.value.fix) == ("name/gone", "Read `page.items`.")
        for other in had - {field}:
            with pytest.raises(AttributeError, match=f"object has no attribute '{other}'") as never:
                getattr(page, other)
            assert not isinstance(never.value, tinystore.InvalidError)


async def test_one_page_type_serves_every_engine_and_is_a_plain_value(alone: tinystore.Store) -> None:
    pages = alone.files("pages")
    await pages.put("a.txt", b"a")
    page = await pages.list()
    assert type(page) is tinystore.Page is tinystore.sync.Page
    assert page == tinystore.Page(page.items, None) == copy.copy(page) == pickle.loads(pickle.dumps(page))
    assert repr(page) == f"Page(items={page.items!r}, next=None)"
    assert dataclasses.asdict(tinystore.Page([1], "1")) == {"items": [1], "next": "1"}
    # one a program made was of no engine
    with pytest.raises(AttributeError, match="'Page' object has no attribute 'files'"):
        _ = cast("Any", tinystore.Page([1], None)).files


@embedded
def test_a_page_of_the_plain_module_answers_for_its_old_field() -> None:
    with open_plain() as store:
        pages: list[tuple[Any, str]] = [
            (store.metrics.read(name="cpu", since="1h"), "series"),
            (store.bucket("pages", str).list(), "entries"),
        ]
    for page, field in pages:
        assert page.items == []
        with pytest.raises(tinystore.InvalidError, match=rf"Page\.{field} is gone since 0\.16\.0"):
            getattr(page, field)
