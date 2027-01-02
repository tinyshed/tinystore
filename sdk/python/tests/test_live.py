"""Live queries as docs/sql/live-and-logs.md has them, through each way a store is reached."""

from __future__ import annotations

import asyncio
import contextlib
import json
from dataclasses import dataclass
from typing import TYPE_CHECKING

import pytest

import tinystore
import tinystore.sync
from tinystore import sql
from tinystore.sync.testing import open_temp
from ways import CORE, TOKEN, WAYS

if TYPE_CHECKING:
    from collections.abc import AsyncIterator
    from pathlib import Path

PAGES = """create table pages (
    id    integer primary key,
    space integer not null,
    title text not null,
    open  integer not null default 0
)"""


@dataclass
class Page:
    id: int
    title: str
    open: bool = False


@pytest.fixture
async def app(store: tinystore.Store) -> tinystore.Database:
    return await store.database("app", migrations={"0001_pages.sql": PAGES})


async def _next[T](changes: AsyncIterator[tinystore.LiveChange[T]]) -> tinystore.LiveChange[T]:
    return await asyncio.wait_for(anext(changes), 20)


def _tree(app: tinystore.Database) -> tinystore.Live[Page]:
    return app.live(Page, "select id, title from pages where space = ? order by id", 1)


async def _add(app: tinystore.Database, id: int, title: str) -> None:
    await app.exec("insert into pages (id, space, title) values (?, 1, ?)", id, title)


# contract: SQL-33
async def test_a_read_gives_its_rows_with_a_tag_that_says_later_whether_they_stand(app: tinystore.Database) -> None:
    await _add(app, 1, "Intro")
    tree = _tree(app)
    seen = await tree.read()
    assert seen.rows == [Page(1, "Intro")]
    assert await tree.is_current(seen.tag)
    await _add(app, 2, "Limits")
    assert not await tree.is_current(seen.tag)


# contract: SQL-34
async def test_changes_give_the_whole_answer_then_what_moved_then_go_on_from_a_tag(app: tinystore.Database) -> None:
    await _add(app, 1, "Intro")
    changes = _tree(app).changes(key="id")
    first = await _next(changes)
    assert first.reset and first.added == [Page(1, "Intro")]

    # while the program holds the first, what commits is one change
    await _add(app, 2, "New")
    await app.batch([sql("update pages set title = 'Start' where id = 1"), sql("delete from pages where id = 3")])
    await _add(app, 3, "Third")
    moved = await _next(changes)
    assert not moved.reset
    assert (moved.added, moved.changed, moved.gone) == ([Page(2, "New"), Page(3, "Third")], [Page(1, "Start")], [])

    on = _tree(app).changes(key=["id"], since=moved.tag)
    waiting = asyncio.ensure_future(_next(on))
    # the answer it holds stands, and nothing comes: long enough for the query to have run once
    done, _ = await asyncio.wait([waiting], timeout=0.3)
    assert not done
    await app.exec("delete from pages where id = 2")
    change = await waiting
    assert (change.reset, change.added, change.changed, change.gone) == (False, [], [], [2])


async def test_an_answer_and_a_change_past_one_message_come_whole(app: tinystore.Database) -> None:
    tree = _tree(app)
    changes = tree.changes(key="id")
    assert (await _next(changes)).added == []
    await app.exec(
        "with recursive n(i) as (select 1000 union all select i + 1 from n where i < 3999) "
        "insert into pages (id, space, title) select i, 1, hex(zeroblob(1000)) from n"
    )
    grown = await _next(changes)
    assert len(grown.added) == 3000 and grown.added[-1].id == 3999
    assert len((await tree.read()).rows) == 3000


# contract: SQL-35
async def test_a_tables_query_knows_its_key_and_a_statements_changes_are_refused_without_one(
    app: tinystore.Database,
) -> None:
    await _add(app, 1, "Intro")
    pages = app.table("pages", Page).where(space=1)
    changes = pages.select(Page, "id, title, open").live().changes()
    assert (await _next(changes)).added == [Page(1, "Intro")]
    await pages.update(open=True)
    assert (await _next(changes)).changed == [Page(1, "Intro", True)]

    with pytest.raises(tinystore.InvalidError, match="key"):
        await _next(_tree(app).changes())
    await _add(app, 2, "New")
    with pytest.raises(tinystore.InvalidError, match="key space"):
        await _next(app.live("select id, space from pages").changes(key="space"))


# contract: SQL-36
async def test_a_transaction_that_expects_an_answer_is_a_conflict_once_it_is_another(app: tinystore.Database) -> None:
    await _add(app, 1, "Intro")
    tree = _tree(app)
    seen = await tree.read()

    async def clear(tx: tinystore.SqlTx) -> None:
        await tx.expect_same(tree, seen.tag)
        await tx.exec("delete from pages where id > 100")

    await app.tx(clear)
    await _add(app, 101, "New")
    with pytest.raises(tinystore.ConflictError):
        await app.tx(clear)
    assert await app.scalar(int, "select count(*) from pages") == 2


async def test_a_transaction_expects_no_answer_of_another_database(
    app: tinystore.Database, store: tinystore.Store
) -> None:
    other = (await store.database("other", migrations={"0001_pages.sql": PAGES})).live("select id from pages")
    tag = (await other.read()).tag
    with pytest.raises(tinystore.InvalidError, match="an answer of sql other, expected in another database"):
        await app.tx(lambda tx: tx.expect_same(other, tag))


async def test_the_changes_end_with_the_store(app: tinystore.Database, store: tinystore.Store) -> None:
    changes = _tree(app).changes(key="id")
    await _next(changes)

    async def walk() -> None:
        with contextlib.suppress(tinystore.ClosedError):
            async for _ in changes:
                pass

    waiting = asyncio.ensure_future(walk())
    await asyncio.sleep(0.05)
    await store.close()
    await asyncio.wait_for(waiting, 20)


class _Proxy:
    """A TCP proxy before a server, whose cut ends every connection through it as a network does."""

    def __init__(self, port: int) -> None:
        self._port = port
        self._writers: set[asyncio.StreamWriter] = set()

    async def start(self) -> int:
        self._server = await asyncio.start_server(self._through, "127.0.0.1", 0)
        return int(self._server.sockets[0].getsockname()[1])

    async def _through(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        far_reader, far_writer = await asyncio.open_connection("127.0.0.1", self._port)
        await asyncio.gather(self._pass(reader, far_writer), self._pass(far_reader, writer))

    async def _pass(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        self._writers.add(writer)
        with contextlib.suppress(OSError):
            while piece := await reader.read(65536):
                writer.write(piece)
                await writer.drain()
        self._writers.discard(writer)
        writer.close()

    def cut(self) -> None:
        for writer in list(self._writers):
            writer.transport.abort()

    def close(self) -> None:
        self._server.close()


_REMOTE = next(way for way in WAYS if way.token)


# contract: SQL-34
@pytest.mark.skipif(not _REMOTE.ready, reason="tinystore is not built here")
async def test_changes_go_on_over_a_lost_connection_from_the_last_tag(directory: Path) -> None:
    keeper = await _REMOTE.open(directory)
    db = await keeper.database("app", migrations={"0001_pages.sql": PAGES})
    endpoints = json.loads((_REMOTE.home(directory) / "server" / "SERVE").read_text())["endpoints"]
    proxy = _Proxy(int(endpoints[1].rsplit(":", 1)[1]))
    store = await tinystore.connect(f"tcp://127.0.0.1:{await proxy.start()}", token=TOKEN)
    changes = _tree(await store.database("app")).changes(key="id")
    assert (await _next(changes)).reset

    waiting = asyncio.ensure_future(_next(changes))
    await asyncio.sleep(0.3)
    proxy.cut()
    done, _ = await asyncio.wait([waiting], timeout=0.3)
    assert not done, "the answer it holds stands, and nothing comes"
    await _add(db, 1, "Intro")
    added = await waiting
    assert (added.reset, added.added) == (False, [Page(1, "Intro")])

    # written while the program holds the change, and its connection is gone
    proxy.cut()
    await _add(db, 2, "Limits")
    whole = await _next(changes)
    assert whole.reset and len(whole.added) == 2

    await store.close()
    proxy.close()
    await keeper.close()
    await _REMOTE.leave(directory)


def test_a_configs_live_is_still_the_packages_own() -> None:
    assert tinystore.live is tinystore.config.live
    assert tinystore.sync.live is tinystore.live


@pytest.mark.skipif(not CORE, reason="the core in this process: not built here")
def test_the_sync_module_follows_a_live_query_from_a_plain_loop() -> None:
    with open_temp(embedded=True) as store:
        db = store.database("app", migrations={"0001_pages.sql": PAGES})
        tree = db.live(Page, "select id, title from pages order by id")
        changes = tree.changes(key="id")
        assert next(changes).reset
        db.exec("insert into pages (id, space, title) values (1, 1, 'Intro')")
        assert next(changes).added == [Page(1, "Intro")]
        seen = tree.read()
        with db.tx() as tx:
            tx.expect_same(tree, seen.tag)
