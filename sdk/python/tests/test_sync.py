"""tinystore.sync, called from threads that run no event loop: the core in this process, and a sidecar or a child.

Each engine's rules are tested through the async handles, which these stand
for; here is the way over the bridge and back, and what a fork, an interrupt
and the end of the process do.
"""

from __future__ import annotations

import asyncio
import logging
import os
import subprocess
import sys
import tempfile
import textwrap
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from typing import TYPE_CHECKING, Any

import pytest

import tinystore.sync as tinystore
from tinystore import search
from tinystore.sync.testing import open_temp
from ways import CORE, SERVED

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator

WAYS: dict[str, tuple[bool, dict[str, Any]]] = {
    "the core in this process": (CORE, {"embedded": True}),
    "a private child": (SERVED, {"embedded": False, "private": True}),
}


@pytest.fixture(params=WAYS)
def store(request: pytest.FixtureRequest) -> Iterator[tinystore.Store]:
    ready, options = WAYS[request.param]
    if not ready:
        pytest.skip(f"{request.param}: not built here")
    with open_temp(**options) as opened:
        yield opened


@dataclass
class Note:
    id: int
    title: str


def _until(done: Callable[[], bool], within: float = 10) -> None:
    deadline = time.monotonic() + within
    while not done():
        assert time.monotonic() < deadline, "not done in time"
        time.sleep(0.005)


def test_one_store_is_called_from_any_thread(store: tinystore.Store) -> None:
    visits = store.counters("visits")
    settings = store.bucket("settings", str)
    settings.set("theme", "dark")
    with ThreadPoolExecutor(8) as threads:
        counts = list(threads.map(visits.add, ["home"] * 200))
        assert set(threads.map(settings.get, ["theme"] * 50)) == {"dark"}
    assert sorted(counts) == list(range(1, 201))
    assert settings.under("ann").get("theme") is None


def test_a_walk_is_a_plain_iterator(store: tinystore.Store) -> None:
    numbers = store.bucket("numbers", int)
    for each in range(30):
        numbers.set(f"{each:02}", each)
    assert [entry.value for entry in numbers.all(limit=7)] == list(range(30))
    for entry in numbers.all(limit=7):
        if entry.value == 3:
            break
    walk = numbers.all()
    assert next(walk).key == "00"
    walk.close()  # type: ignore[attr-defined]  # pyright: ignore[reportAttributeAccessIssue, reportUnknownMemberType]
    assert list(walk) == []


def test_a_functions_thread_is_the_callers(store: tinystore.Store) -> None:
    here = threading.get_ident()
    ran: list[int] = []

    def made() -> int:
        ran.append(threading.get_ident())
        # a call inside the function goes over as any other
        return store.counters("builds").add("report")

    answers = store.once("reports", int)
    assert [answers.run("june", made), answers.run("june", made)] == [1, 1]
    pages = store.files("pages")
    page = pages.get_or_create("a.txt", lambda: ran.append(threading.get_ident()) or tinystore.Fill("made"))
    assert page.text() == "made"
    assert b"".join(page) == b"made" and page.slice(1, 3).read() == b"ad"
    store.bucket("counts", int).update("a", lambda n: ran.append(threading.get_ident()) or (n or 0) + 1)
    assert ran == [here, here, here]
    with pytest.raises(ValueError, match="no"):
        answers.run("july", lambda: int("no"))
    with pytest.raises(tinystore.InvalidError, match=r"Once\.run: its fn is an async function"):
        answers.run("july", asyncio.sleep)  # pyright: ignore[reportArgumentType]


def test_a_stale_answer_comes_at_once_and_its_build_runs_in_a_thread(store: tinystore.Store) -> None:
    books = store.once("books", str, fresh="1ms", keep="1h")
    books.run("42", lambda: "first")
    time.sleep(0.02)
    built = threading.Event()
    threads: list[int] = []

    def build() -> str:
        threads.append(threading.get_ident())
        built.wait(10)
        return "second"

    assert books.fetch("42", build).value == "first"
    _until(lambda: bool(threads))
    assert threads != [threading.get_ident()]
    built.set()
    _until(lambda: books.get("42") == "second")


def test_a_lock_is_held_for_a_with_block(store: tinystore.Store) -> None:
    syncs = store.lock("syncs")
    with syncs.hold("account:1") as lease:
        assert lease.fence > 0
        with ThreadPoolExecutor(1) as other, pytest.raises(tinystore.InUseError):
            other.submit(lambda: syncs.hold("account:1", wait="10ms").__enter__()).result()
        with syncs.try_hold("account:2") as free:
            assert free is not None
        with pytest.raises(tinystore.InvalidError, match="inside its own hold"), syncs.hold("account:1"):
            pass
    with pytest.raises(KeyError), syncs.hold("account:1"):
        raise KeyError("the block's own error is what its caller gets")
    with syncs.try_hold("account:1") as again:
        assert again is not None


def test_a_lease_lost_ends_its_block_lost(store: tinystore.Store) -> None:
    syncs = store.lock("syncs", max_hold="50ms")
    with pytest.raises(tinystore.LostError) as lost, syncs.hold("a"):
        time.sleep(0.3)
        raise KeyError("the block's")
    assert isinstance(lost.value.__cause__, KeyError)
    with store.lock("syncs", max_hold="50ms").try_hold("a") as free:
        assert free is not None


def test_a_transaction_is_a_with_block_or_a_function(store: tinystore.Store) -> None:
    db = store.database("app")
    db.exec("create table notes (id integer primary key, title text not null)")
    emails = db.queue("emails", int)
    notes = db.table("notes", Note)
    with db.tx() as tx:
        tx.exec("insert into notes values (1, 'one')")
        assert tx.with_(emails).add(1, id="1")
        assert tx.table("notes", Note).where(id=1).one() == Note(1, "one")
        with pytest.raises(tinystore.InvalidError, match="made around the database's transaction"):
            db.exec("delete from notes")
        with (
            pytest.raises(tinystore.InvalidError, match="a hold inside a transaction would keep its writer"),
            store.lock("l").hold("k"),
        ):
            pass
    db.exec("update notes set title = 'two'")  # the block over, the database takes writes again
    with pytest.raises(KeyError), db.tx() as tx:
        tx.exec("delete from notes")
        raise KeyError("rolled back")
    assert db.tx(lambda tx: tx.scalar(int, "select count(*) from notes")) == 1
    first = db.table("notes").select("min(id)")
    assert notes.where(tinystore.sql("id in ?", first)).all() == [Note(1, "two")]
    assert [note.title for note in notes.order_by("id").each()] == ["two"]
    assert emails.counts().waiting == 1

    stock = store.bucket("stock", int)
    stock.set("sku", 2)

    def sell(tx: tinystore.Tx) -> int:
        left = (tx.with_(stock).get("sku") or 0) - 1
        tx.with_(stock).set("sku", left)
        return left

    assert store.tx(sell) == 1 and stock.get("sku") == 1


def test_a_function_that_gives_back_a_coroutine_is_refused_by_its_name(store: tinystore.Store) -> None:
    db = store.database("app")
    db.exec("create table notes (id integer)")

    async def add(tx: Any) -> None:
        tx.exec("insert into notes values (1)")

    with pytest.raises(tinystore.InvalidError, match=r"Database\.tx: its function gave back an awaitable"):
        _ = db.tx(lambda tx: add(tx))
    assert db.scalar(int, "select count(*) from notes") == 0
    syncs = store.queue("syncs", int, attempts=1)
    syncs.add(1, id="1")

    def stepping(_: int, run: Any) -> Any:
        return _stepping(run)

    syncs.run_due(stepping)
    job = syncs.get("1")
    assert job is not None and "running event loop" in (job.error or "")


async def _stepping(run: Any) -> None:
    await run.step("a", lambda: 1)


def test_logging_a_reader_and_a_mirror_over_the_bridge(store: tinystore.Store) -> None:
    worker = logging.getLogger("tinystore-sync-test")
    worker.propagate = False
    handler = store.log_handler("worker", console="off")
    worker.addHandler(handler)
    worker.warning("slow")
    handler.logger.flush()
    worker.removeHandler(handler)
    assert [event.message for event in store.events("worker").all(since="1h")] == ["slow"]

    lms, staff = store.database("lms"), store.database("staff")
    lms.exec("create table works (id integer primary key, title text not null)")
    staff.exec("create table people (id integer)")
    mirror = lms.mirror("works", Note, key=["id"])
    assert mirror.replace({}, [Note(1, "one")]).added == [tinystore.Added(Note(1, "one"))]
    with mirror.begin({}) as run:
        run.add([Note(2, "two")])
        assert run.commit().gone == [Note(1, "one")]
    both = store.reader([lms, staff])
    assert both.scalar(int, "select (select count(*) from lms.works) + (select count(*) from staff.people)") == 1


def test_a_worker_runs_plain_handlers_and_the_close_waits_for_them(store: tinystore.Store) -> None:
    syncs = store.queue("syncs", int)
    done = store.bucket("done", int)
    together = threading.Barrier(3, timeout=10)

    def refresh(account: int, run: tinystore.Run) -> None:
        together.wait()
        done.set(str(account), run.step("twice", lambda: account * 2))

    worker = syncs.work(refresh, concurrency=3)
    for account in range(3):
        syncs.add(account)
    _until(lambda: done.count() == 3)
    worker.stop()
    assert [done.get(str(account)) for account in range(3)] == [0, 2, 4]

    async def handler(account: int, run: Any) -> None: ...

    with pytest.raises(tinystore.InvalidError, match=r"Queue\.work: its handler is an async function"):
        syncs.work(handler)  # pyright: ignore[reportCallIssue, reportArgumentType]


def test_handlers_and_checks_leave_their_run_out(store: tinystore.Store) -> None:
    syncs = store.queue("syncs", int, backoff=tinystore.Backoff("1ms", "1ms"), keep_done="1h")
    called: list[int] = []

    def refresh(account: int) -> None:
        called.append(account)
        raise ConnectionError("no answer")

    def check(account: int) -> tinystore.Found:
        return {"done": account * 2}

    def done() -> bool:
        syncs.run_due(refresh, check=check)
        asked = syncs.get("asked")
        return asked is not None and (asked.state, asked.result) == ("done", 42)

    syncs.add(21, id="asked")
    _until(done)
    assert called == [21]
    syncs.add(1, id="untold")
    syncs.run_due(refresh, check="unknown")
    untold = syncs.get("untold")
    assert untold is not None and untold.state == "unknown"
    ran = threading.Event()
    store.schedule("cleanup", lambda: ran.set(), every="1h").run_now()
    assert ran.wait(10)


def test_a_subscription_calls_a_plain_handler_in_order_and_may_stop_itself(store: tinystore.Store) -> None:
    chat = store.channel("chat", int)
    heard: list[int] = []
    subs: list[tinystore.Subscription] = []

    def hear(message: tinystore.Message[int]) -> None:
        heard.append(message.value)
        if message.value == 2:
            subs[0].stop()

    subs.append(chat.subscribe(hear))
    for each in range(4):
        chat.publish(each)
    _until(lambda: chat.subscribers() == 0)
    assert heard == [0, 1, 2]


def test_a_loop_over_what_comes_ends_with_the_store() -> None:
    if not CORE:
        pytest.skip("the core in this process: not built here")
    ended: list[BaseException | None] = []
    with open_temp() as store:
        chat = store.channel("chat", str)
        first = threading.Event()

        def listen() -> None:
            try:
                for _ in chat.each():
                    first.set()
            except tinystore.ClosedError as err:
                ended.append(err)

        listening = threading.Thread(target=listen, daemon=True)
        listening.start()
        while not first.is_set():
            chat.publish("hi")
            time.sleep(0.01)
    listening.join(10)
    assert len(ended) == 1


def test_files_records_search_metrics_and_settings_over_the_bridge(store: tinystore.Store) -> None:
    files = store.files("files")
    with files.upload("big.bin") as upload:
        upload.write(b"x" * 10)
        assert upload.commit().size == 10
    assert files.put("chunks", (bytes([each]) for each in range(3))).size == 3
    assert [info.path for info in files.all()] == ["big.bin", "chunks"]

    audit = store.events("audit")
    with tinystore.trace(trace_id="4bf92f3577b34da6a3ce929d0e0e4736"):
        audit.append("role.changed", {"user": 42})
    with audit.lines() as out:
        out.write("a line\n")
    assert [event.message for event in audit.all(since="1h")] == [None, "a line"]
    later = threading.Timer(0.2, audit.append, ("role.removed",))
    later.start()
    for batch in audit.tail():
        assert [event.name for event in batch.events] == ["role.removed"]
        break

    articles = store.index("articles", Note, fields=["title"])
    articles.set("1", Note(1, "how to bake bread"))
    found = store.search("bread", among=[tinystore.Among(articles, limit=3)])
    assert [hit.id for hit in found.groups[0].hits] == ["1"]
    assert search.or_ is not None

    signups = store.metrics.counter("signups")
    signups.inc()
    store.metrics.gauge_func("queue", lambda: store.queue("syncs").counts().waiting)
    store.metrics.flush()
    assert [point.value for point in store.metrics.latest(name="signups", since="1h")] == [1.0]
    assert [series.name for series in store.metrics.read(name="queue", since="1h")] == ["queue"]


@dataclass
class Settings:
    theme: str = tinystore.live("dark")


def test_settings_are_followed_by_a_plain_function(store: tinystore.Store) -> None:
    config = store.config("app", [Settings])
    seen: list[tuple[str, str | None]] = []
    config.on_change(lambda value: seen.append((value.theme, store.bucket("names", str).get(value.theme))))
    assert seen == [("dark", None)]
    config.update({"theme": "light"})
    _until(lambda: len(seen) == 2)
    assert config.value.theme == "light" and seen[1] == ("light", None)


def test_a_logger_says_where_its_caller_is_and_keeps_its_lines(store: tinystore.Store) -> None:
    log = store.logger("api", console="off", source=True).bind(component="http")
    log.info("signed in", user=42)
    log.flush()
    (line,) = store.events("api").list(since="1h").items
    assert line.message == "signed in" and "test_sync.py" in str(line.fields)


async def test_inside_a_running_loop_every_call_names_the_async_module() -> None:
    with pytest.raises(tinystore.InvalidError, match="inside a running event loop") as refused:
        tinystore.open("data")
    assert refused.value.reason == "sync/inside-loop"
    assert refused.value.fix is not None and "`import tinystore` and await" in refused.value.fix


def test_a_call_after_the_close_is_closed() -> None:
    if not CORE:
        pytest.skip("the core in this process: not built here")
    store = open_temp()
    settings = store.bucket("settings", str)
    store.close()
    with pytest.raises(tinystore.ClosedError):
        settings.get("theme")


def _run(program: str, *, within: float = 30) -> subprocess.CompletedProcess[str]:
    """Runs a program of its own, which the end of its process is the test of."""
    with tempfile.TemporaryDirectory(prefix="tinystore-py-", ignore_cleanup_errors=True) as directory:
        return subprocess.run(
            [sys.executable, "-X", "utf8", "-c", textwrap.dedent(program), directory],
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=within,
            check=False,
        )


@pytest.mark.skipif(not CORE, reason="the core in this process: not built here")
def test_a_program_that_leaves_its_store_open_ends_and_keeps_what_it_logged() -> None:
    ended = _run("""
        import sys, threading
        import tinystore.sync as tinystore

        store = tinystore.open(sys.argv[1], embedded=True)
        store.queue("stuck").work(lambda value, run: threading.Event().wait())
        store.logger("api", console="off").info("the last line")
        store.metrics.counter("runs").inc()
        import atexit
        store.queue("never").get("x")
        print("end")
    """)
    assert (ended.returncode, ended.stdout.strip(), ended.stderr) == (0, "end", "")
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        first = f"""
            import sys
            import tinystore.sync as tinystore
            store = tinystore.open({directory!r}, embedded=True)
            store.logger("api", console="off").info("the last line")
            store.metrics.counter("runs").inc()
        """
        assert _run(first).returncode == 0
        with tinystore.open(directory, embedded=True) as store:
            assert [event.message for event in store.events("api").list(since="1h").items] == ["the last line"]
            assert [point.value for point in store.metrics.latest(name="runs", since="1h")] == [1.0]


@pytest.mark.skipif(not CORE, reason="the core in this process: not built here")
def test_a_program_whose_handler_never_returns_ends() -> None:
    started = time.monotonic()
    ended = _run("""
        import sys, threading
        import tinystore.sync as tinystore

        store = tinystore.open(sys.argv[1], embedded=True)
        running = threading.Event()
        stuck = store.queue("stuck", int)
        stuck.work(lambda value, run: running.set() or threading.Event().wait())
        stuck.add(1)
        assert running.wait(10)
        print("end")
    """)
    assert (ended.returncode, ended.stdout.strip()) == (0, "end"), ended.stderr
    assert time.monotonic() - started < 20


@pytest.mark.skipif(not CORE, reason="the core in this process: not built here")
def test_an_interrupt_ends_a_wait_and_leaves_the_store_working() -> None:
    ended = _run("""
        import _thread, os, signal, sys, threading, time
        import tinystore.sync as tinystore

        def ctrl_c() -> None:
            # a signal wakes a wait on Unix, and Windows has none to send a process alone
            if sys.platform == "win32":
                _thread.interrupt_main()
            else:
                os.kill(os.getpid(), signal.SIGINT)

        store = tinystore.open(sys.argv[1], embedded=True)
        chat = store.channel("chat", str)
        threading.Timer(0.5, ctrl_c).start()
        started = time.monotonic()
        try:
            for _ in chat.each():
                pass
        except KeyboardInterrupt:
            print("interrupted", time.monotonic() - started < 5)
        locks = store.lock("l")
        threading.Timer(0.5, ctrl_c).start()
        try:
            with locks.hold("k"):
                while True:
                    time.sleep(0.01)
        except KeyboardInterrupt:
            with locks.try_hold("k") as free:
                print("let go", free is not None)
        store.close()
    """)
    assert (ended.returncode, ended.stdout.splitlines()) == (0, ["interrupted True", "let go True"]), ended.stderr


@pytest.mark.skipif(not CORE or not hasattr(os, "fork"), reason="no fork here, or no core in this process")
def test_a_forks_child_refuses_the_parents_store_and_opens_its_own() -> None:
    ended = _run("""
        import os, sys, tempfile
        import tinystore.sync as tinystore

        store = tinystore.open(sys.argv[1], embedded=True)
        settings = store.bucket("settings", str)
        settings.set("theme", "dark")
        child = os.fork()
        if child == 0:
            try:
                settings.get("theme")
            except tinystore.ClosedError as err:
                print("forked from it" in str(err), flush=True)
            with tempfile.TemporaryDirectory() as own, tinystore.open(own, embedded=True) as mine:
                mine.bucket("settings", str).set("theme", "light")
                print(mine.bucket("settings", str).get("theme"), flush=True)
            sys.exit(0)
        _, status = os.waitpid(child, 0)
        print(status, settings.get("theme"))
        store.close()
    """)
    assert (ended.returncode, ended.stdout.split()) == (0, ["True", "light", "0", "dark"]), ended.stderr
