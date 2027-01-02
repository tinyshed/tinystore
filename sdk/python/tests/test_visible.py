"""Rows that somebody may see: one rule, where the table opens, which every call of the table keeps to."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any, cast

import pytest

import tinystore
import tinystore.sync
from tinystore import sql
from tinystore.sync.testing import open_temp
from ways import SERVED

PAGES = """create table pages (
    id integer primary key, book integer not null, title text not null,
    closed integer not null default 0, deleted_at integer, version integer not null default 0
);
create table pages_history (
    id integer, book integer, title text, closed integer, deleted_at integer, version integer,
    changed_at integer not null, primary key (id, version)
);
create table notes (id integer primary key, page integer not null)"""


@dataclass
class Page:
    id: int
    title: str
    closed: int = 0
    book: int = 1
    deleted_at: int | None = None
    version: int = 0


@dataclass
class Viewer:
    editor: bool


READER, EDITOR = Viewer(False), Viewer(True)


def rule(who: Viewer) -> tinystore.Condition:
    """Its own or must widen nothing beside it."""
    return sql("1") if who.editor else sql("closed = ? or closed = ?", 0, -1)


def opened(db: tinystore.Database) -> tinystore.VisibleTable[Page, Viewer]:
    history = sql.History("pages_history")
    return db.table("pages", Page, deleted="deleted_at", version="version", history=history, visible=rule)


@pytest.fixture
async def db(store: tinystore.Store) -> tinystore.Database:
    made = await store.database("app", migrations={"0001_pages.sql": PAGES})
    await opened(made).unscoped().insert([Page(1, "Limits"), Page(2, "Series"), Page(3, "Answers", closed=1)])
    return made


def ids(rows: list[Page]) -> list[int]:
    return [row.id for row in rows]


# contract: SQL-80
async def test_a_table_with_a_rule_is_asked_nothing_without_a_viewer(db: tinystore.Database) -> None:
    pages = cast("tinystore.Table[Page]", opened(db))
    notes = db.table("notes")
    refused: list[Any] = [
        lambda: pages.where(book=1),
        lambda: pages.all(),
        lambda: pages.count(),
        lambda: pages.history(1),
        lambda: pages.insert(Page(9, "x")),
        lambda: pages.upsert(Page(1, "x"), conflict="id", update=["title"]),
        lambda: pages.with_deleted(),
        lambda: notes.join(pages, "1"),
        lambda: notes.include("pages", pages),
    ]
    for call in refused:
        with pytest.raises(tinystore.InvalidError, match="it is read for somebody"):
            call()
    with pytest.raises(AttributeError):
        _ = cast("Any", pages).nothing_of_a_table
    assert await opened(db).unscoped().count() == 3


# contract: SQL-80
async def test_a_rule_that_gives_nothing_is_refused_and_never_every_row(db: tinystore.Database) -> None:
    def table(given: Any) -> tinystore.VisibleTable[dict[str, Any], Viewer]:
        def nothing(_: Viewer) -> tinystore.Condition:
            return given

        return db.table("pages", visible=nothing)

    nothings: list[Any] = [None, {}, [], "", "closed = 0", sql(""), sql(" ")]
    for given in nothings:
        with pytest.raises(tinystore.InvalidError, match="it gave no SQL"):
            table(given).for_(READER)
    with pytest.raises(tinystore.InvalidError):
        db.table("pages", visible=cast("Any", "closed"))


# contract: SQL-81
async def test_every_read_for_a_viewer_finds_what_the_rule_shows(db: tinystore.Database) -> None:
    pages = opened(db)
    mine = pages.for_(READER)
    wide = mine.where("book = 1 or 1").order_by("id")
    assert ids(await wide.all()) == [1, 2]
    assert await mine.where(id=3).one() is None
    assert await mine.count() == 2
    assert await mine.select("sum(id)").scalar(int) == 3
    assert [row.id async for row in wide.each()] == [1, 2]
    assert ids((await wide.live().read()).rows) == [1, 2]
    assert await pages.for_(EDITOR).count() == 3
    assert await db.scalar(int, "select count(*) from pages") == 3


# contract: SQL-82
async def test_a_write_for_a_viewer_leaves_a_row_they_may_not_see(db: tinystore.Database) -> None:
    pages = opened(db)
    mine = pages.for_(READER)
    every = pages.unscoped().with_deleted().where(id=3)
    before = await every.one()
    hidden = mine.where(id=3)
    assert (await hidden.update(title="x")).changes == 0
    assert (await hidden.update({"title": "x"}, if_version=9)).changes == 0
    assert (await hidden.delete(if_version=0)).changes == 0
    assert (await hidden.with_deleted().purge()).changes == 0
    assert await mine.upsert(Page(3, "x"), conflict="id", update=["title"]) is None
    assert await every.one() == before
    await pages.unscoped().where(id=3).delete()
    assert (await hidden.restore()).changes == 0
    with pytest.raises(tinystore.ConflictError):
        await mine.where(id=1).update({"title": "x"}, if_version=9)
    handed_in = await mine.insert(Page(4, "For the teacher", closed=1))
    assert handed_in.id == 4
    assert ids(await mine.order_by("id").all()) == [1, 2]


# contract: SQL-81
async def test_a_join_and_a_search_keep_to_the_rule(db: tinystore.Database) -> None:
    pages = opened(db)
    await db.exec("insert into notes (id, page) values (1, 1), (3, 3)")
    notes = db.table("notes").select("notes.id, pages.title").order_by("notes.id")
    on = "pages.id = notes.page"
    assert await notes.join(pages.for_(READER), on).all() == [{"id": 1, "title": "Limits"}]
    left = await notes.left_join(pages.for_(READER), on).all()
    assert left == [{"id": 1, "title": "Limits"}, {"id": 3, "title": None}]
    for name in ("pages", "Pages as p", "main.pages"):
        with pytest.raises(tinystore.InvalidError, match="by its name"):
            notes.join(name, "1")
    with pytest.raises(tinystore.InvalidError, match="say them in the query"):
        notes.join(pages.unscoped().where(id=1), on)

    index = db.search_index("pages_search", Page, table="pages", fields={"title": 1})
    await index.ready()
    assert len((await index.search("answers")).hits) == 1
    for who, hits in ((READER, 0), (EDITOR, 1)):
        found = await index.search("answers", where={"id": pages.for_(who).select("id")})
        assert len(found.hits) == hits


# contract: SQL-83
async def test_a_history_shows_the_versions_a_viewer_might_have_seen(db: tinystore.Database) -> None:
    pages = opened(db)
    every = pages.unscoped()
    await every.where(id=3).update(title="Open", closed=0)
    await every.where(id=3).update(title="Better")
    await every.where(id=1).update(closed=1)
    assert [past.row.title for past in await every.history(3)] == ["Open", "Answers"]
    assert [past.row.title for past in await pages.for_(READER).history(3)] == ["Open"]
    assert await pages.for_(READER).history(1) == []


# contract: SQL-84
async def test_a_cursor_and_a_transaction_keep_the_rule(db: tinystore.Database) -> None:
    times = iter(range(1, 9))

    def opening(_: Viewer) -> tinystore.Condition:
        return sql("closed <= ?", next(times))

    timed = db.table("pages", Page, visible=opening)
    first = await timed.for_(READER).order_by("id").list(limit=2)
    second = await timed.for_(READER).order_by("id").list(limit=2, after=first.next)
    assert (ids(first.items), ids(second.items)) == ([1, 2], [3])

    pages = opened(db)

    async def inside(tx: tinystore.SqlTx) -> None:
        mine = tx.with_(pages).for_(READER)
        await mine.insert(Page(4, "Inside"))
        assert await mine.count() == 3
        assert (await mine.where(id=3).delete()).changes == 0
        assert (await tx.with_(pages.for_(READER)).where(id=1).delete()).changes == 1
        with pytest.raises(tinystore.InvalidError, match="by its name"):
            tx.table("notes").join("pages", "1")

    await db.tx(inside)
    assert await pages.unscoped().with_deleted().count() == 4


# contract: SQL-80, SQL-81
def test_the_table_without_asyncio_keeps_the_rule() -> None:
    with open_temp(private=SERVED) as store:
        db = store.database("app", migrations={"0001_pages.sql": PAGES})
        pages = db.table("pages", Page, deleted="deleted_at", visible=rule)
        pages.unscoped().insert([Page(1, "Limits"), Page(3, "Answers", closed=1)])
        assert ids(pages.for_(READER).all()) == [1]
        db.exec("insert into notes (id, page) values (1, 1), (3, 3)")
        assert db.table("notes").join(pages.for_(READER), "pages.id = notes.page").count() == 1
        with pytest.raises(tinystore.InvalidError, match="it is read for somebody"):
            cast("Any", pages).where(id=1)

        def inside(tx: tinystore.sync.SqlTx) -> int:
            return tx.with_(pages).for_(READER).count()

        assert db.tx(inside) == 1
        index = db.search_index("pages_search", Page, table="pages", fields={"title": 1})
        index.ready()
        assert index.search("answers", where={"id": pages.for_(READER).select("id")}).hits == []
