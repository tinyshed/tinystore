"""Undo and preview as docs/sql/history-and-undo.md has them, through each way a store is reached."""

from __future__ import annotations

from dataclasses import dataclass

import pytest

import tinystore
from tinystore import ConflictError, InvalidError, NotFoundError, Skipped, sql
from tinystore.sync.testing import open_temp
from ways import CORE

TASKS = """create table tasks (
    id      integer primary key,
    list    integer not null,
    title   text not null,
    status  text not null default 'open',
    version integer not null default 0
);
create table tasks_past (
    id integer, list integer, title text, status text, version integer, changed_at integer,
    primary key (id, version)
);
insert into tasks (id, list, title) values (1, 4, 'Read'), (2, 4, 'Write'), (3, 5, 'Rest')"""


@dataclass
class Task:
    id: int
    list: int
    title: str
    status: str = "open"
    version: int = 0


@pytest.fixture
async def app(store: tinystore.Store) -> tinystore.Database:
    return await store.database("app", migrations={"0001_tasks.sql": TASKS})


async def _done(app: tinystore.Database) -> str:
    async def finish(tx: tinystore.SqlTx) -> str:
        undo = await tx.undoable("1h")
        await tx.table("tasks", Task, version="version").where(list=4).update({"status": "done"})
        return undo

    return await app.tx(finish)


# contract: SQL-60, SQL-62, SQL-65
async def test_an_undo_takes_back_one_transaction_and_leaves_what_others_did_since(app: tinystore.Database) -> None:
    undo = await _done(app)
    await app.table("tasks", Task, version="version").where(id=1).update({"title": "Read on"})
    await app.exec("update tasks set status = 'late' where id = 2")
    back = await app.undo(undo)
    assert back.undone == 1
    assert back.skipped == [Skipped("tasks", 2, ["status"])]
    assert await app.one(Task, "select * from tasks where id = 1") == Task(1, 4, "Read on", "open", 3)
    assert await app.undo(undo) == tinystore.Undone(0)
    assert back.redo is not None
    assert (await app.undo(back.redo)).undone == 1
    assert await app.scalar(str, "select status from tasks where id = 1") == "done"


# contract: SQL-63
async def test_if_unchanged_takes_back_all_of_it_or_none(app: tinystore.Database) -> None:
    undo = await _done(app)
    await app.exec("update tasks set status = 'late' where id = 2")
    with pytest.raises(ConflictError, match="1 row was changed since"):
        await app.undo(undo, if_unchanged=True)
    assert await app.scalar(str, "select status from tasks where id = 1") == "done"
    with pytest.raises(NotFoundError):
        await app.undo("never")
    with pytest.raises(InvalidError):
        await app.tx(lambda tx: tx.undoable("0s"))


# contract: SQL-66
async def test_a_preview_says_every_row_and_keeps_none(app: tinystore.Database) -> None:
    async def change(tx: tinystore.SqlTx) -> str:
        await tx.exec("update tasks set status = 'done' where id = 1")
        await tx.exec("delete from tasks where id = 3")
        return "seen"

    preview = await app.preview(change)
    assert preview.value == "seen"
    rest = {"id": 3, "list": 5, "title": "Rest", "status": "open", "version": 0}
    assert preview.changes == [
        tinystore.RowChange("tasks", 1, "update", {"status": "open"}, {"status": "done"}),
        tinystore.RowChange("tasks", 3, "delete", rest, None),
    ]
    assert await app.scalar(int, "select count(*) from tasks where status = 'open'") == 3


# contract: SQL-29
async def test_sql_by_hand_keeps_the_history_a_handle_declared(app: tinystore.Database) -> None:
    tasks = app.table("tasks", Task, version="version", history=sql.History("tasks_past"))
    await app.exec("update tasks set title = 'by hand' where id = 1")
    assert [(past.row.version, past.row.title) for past in await tasks.history(1)] == [(0, "Read")]


@pytest.mark.skipif(not CORE, reason="the core is not built")
def test_the_sync_calls_undo_and_preview() -> None:
    with open_temp() as store:
        app = store.database("app", migrations={"0001_tasks.sql": TASKS})
        with app.tx() as tx:
            undo = tx.undoable("1h")
            tx.exec("delete from tasks where list = 4")
        assert app.undo(undo).undone == 2
        preview = app.preview(lambda tx: tx.exec("delete from tasks"))
        assert (preview.value.changes, len(preview.changes)) == (3, 3)
        assert app.scalar(int, "select count(*) from tasks") == 3
