"""sql as docs/guides/sql/README.md has it, through each way a store is reached.

Migrations checked at every open, the verbs that say what comes back, writes,
batches and transactions, tables and their queries, and the values between
Python and SQLite.
"""

from __future__ import annotations

import asyncio
from dataclasses import dataclass, field
from datetime import UTC, datetime, timedelta
from typing import TYPE_CHECKING, Any, TypedDict, cast

import pytest

import tinystore
from tinystore import sql
from tinystore.testing import open_temp
from ways import CORE, SERVED, until

if TYPE_CHECKING:
    from collections.abc import Awaitable, Callable
    from pathlib import Path

NOTES = """create table notes (
    id         text primary key,
    author_id  integer not null,
    title      text not null,
    done       integer not null default 0 check (done in (0, 1)),
    tags       text not null default '[]' check (json_valid(tags)),
    created_at integer not null default 0,
    raw        blob
) strict"""


@dataclass
class Note:
    id: str
    author_id: int
    title: str
    done: bool = False
    tags: list[str] = field(default_factory=list[str])
    created_at: datetime = datetime(1970, 1, 1, tzinfo=UTC)
    raw: bytes | None = None


class Title(TypedDict):
    title: str


@pytest.fixture
async def app(store: tinystore.Store, directory: Path) -> tinystore.Database:
    migrations = directory / "migrations"
    migrations.mkdir()
    (migrations / "0001_notes.sql").write_text(NOTES)
    return await store.database("app", migrations=migrations)


async def test_a_write_returns_once_it_is_durable_and_the_verbs_say_what_comes_back(app: tinystore.Database) -> None:
    written = await app.exec("insert into notes (id, author_id, title) values (?, ?, ?)", "n1", 42, "Buy milk")
    assert written.changes == 1
    await app.exec("insert into notes (id, author_id, title) values (?, ?, ?)", "n2", 42, "Call mom")
    mine = await app.all(Note, "select * from notes where author_id = ? order by id", 42)
    assert [note.title for note in mine] == ["Buy milk", "Call mom"]
    assert await app.one("select * from notes where id = ?", "none") is None
    assert await app.scalar(int, "select count(*) from notes") == 2
    named = await app.one("select * from notes where id = :id and author_id = :author", {"id": "n2", "author": 42})
    assert named is not None and named["title"] == "Call mom"
    done = await app.one(Note, "update notes set done = 1 where id = ? returning *", "n1")
    assert done is not None and done.done is True
    with pytest.raises(tinystore.InvalidError):
        await app.one("update notes set done = 1 returning id")
    assert await app.scalar("select count(*) from notes where done = 1") == 1


async def test_a_key_already_held_is_a_conflict_naming_the_database_and_the_constraint(
    app: tinystore.Database,
) -> None:
    await app.exec("insert into notes (id, author_id, title) values ('k1', 1, 'a')")
    with pytest.raises(tinystore.ConflictError, match="sql app") as taken:
        await app.exec("insert into notes (id, author_id, title) values ('k1', 1, 'b')")
    assert taken.value.constraint == tinystore.Constraint("primaryKey", "notes", ["id"], None)

    async def bad(tx: tinystore.SqlTx) -> None:
        await tx.exec("insert into notes (id, author_id, title, done) values ('k2', 1, 'b', 7)")

    with pytest.raises(tinystore.InvalidError) as checked:
        await app.tx(bad)
    assert checked.value.constraint == tinystore.Constraint("check", None, [], "done in (0, 1)")
    with pytest.raises(tinystore.TinystoreError, match="no_such_table") as missing:
        await app.all("select * from no_such_table")
    assert missing.value.constraint is None


async def test_a_batch_writes_all_of_its_statements_or_none(app: tinystore.Database) -> None:
    done = await app.batch(
        [
            sql("insert into notes (id, author_id, title) values (?, 7, 'a')", "b1"),
            sql("insert into notes (id, author_id, title) values (?, ?, ?)", "b2", 7, "b"),
        ]
    )
    assert [each.changes for each in done] == [1, 1]
    with pytest.raises(tinystore.ConflictError):
        await app.batch(
            [
                sql("insert into notes (id, author_id, title) values ('b3', 7, 'c')"),
                sql("insert into notes (id, author_id, title) values ('b1', 7, 'taken')"),
            ]
        )
    assert await app.scalar(int, "select count(*) from notes where author_id = 7") == 2


async def test_a_statement_changes_nothing_of_the_connection_it_runs_on(app: tinystore.Database) -> None:
    before = await app.scalar(int, "select count(*) from notes")
    for text in ("attach database 'other.db' as other", "commit", "pragma query_only = off"):
        with pytest.raises(tinystore.InvalidError):
            await app.all(sql(text))
        with pytest.raises(tinystore.InvalidError):
            await app.exec(sql(text))
    kept = sql("insert into notes (id, author_id, title) values ('g1', 11, 'before the commit')")
    with pytest.raises(tinystore.InvalidError):
        await app.batch([kept, sql("commit")])
    assert await app.scalar(int, "select count(*) from notes") == before
    assert len(await app.all("pragma table_info(notes)")) > 0


async def test_a_transaction_sees_its_own_writes_commits_what_it_returns_and_rolls_back_an_exception(
    app: tinystore.Database,
) -> None:
    async def write(tx: tinystore.SqlTx) -> list[Title]:
        await tx.exec("insert into notes (id, author_id, title) values ('t1', 9, 'a')")
        with pytest.raises(tinystore.ConflictError):
            await tx.exec("insert into notes (id, author_id, title) values ('t1', 9, 'b')")
        return await tx.all(Title, "select title from notes where author_id = 9")

    assert await app.tx(write) == [{"title": "a"}]
    assert await app.scalar(int, "select count(*) from notes where author_id = 9") == 1

    async def sold_out(tx: tinystore.SqlTx) -> None:
        await tx.exec("delete from notes where author_id = 9")
        raise RuntimeError("sold out")

    with pytest.raises(RuntimeError, match="sold out"):
        await app.tx(sold_out)
    assert await app.scalar(int, "select count(*) from notes where author_id = 9") == 1


# contract: SQL-14
async def test_a_read_in_a_transaction_carries_the_rows_it_carries_outside_one_past_one_answer(
    app: tinystore.Database,
) -> None:
    await app.exec(
        "with recursive n(i) as (select 1 union all select i + 1 from n where i < 20000) "
        "insert into notes (id, author_id, title) select printf('tx%05d', i), 14, printf('%0200d', i) from n"
    )
    read = "select id, title from notes where author_id = 14 order by id"
    outside = await app.all(read)

    async def read_and_delete(tx: tinystore.SqlTx) -> list[dict[str, Any]]:
        inside = await tx.all(read)
        await tx.exec("delete from notes where author_id = 14")
        return inside

    inside = await app.tx(read_and_delete)
    assert len(inside) == 20000
    assert inside == outside
    assert await app.scalar(int, "select count(*) from notes where author_id = 14") == 0


async def test_a_value_goes_as_sqlite_keeps_it_and_one_it_would_change_is_refused(app: tinystore.Database) -> None:
    raw = bytes([0, 255, 7])
    at = datetime(2026, 10, 10, 12, 0, 0, 123000, tzinfo=UTC)
    await app.exec(
        "insert into notes (id, author_id, title, done, tags, created_at, raw) values (?, ?, ?, ?, ?, ?, ?)",
        "v1",
        2**60,
        "x",
        True,
        sql.json(["home"]),
        at,
        raw,
    )
    kept = await app.one("select * from notes where id = ?", "v1")
    assert kept is not None
    assert (kept["author_id"], kept["done"], kept["tags"], kept["raw"]) == (2**60, 1, '["home"]', raw)
    assert kept["created_at"] == 1791633600123
    typed = await app.one(Note, "select * from notes where id = ?", "v1")
    assert typed is not None and (typed.done, typed.tags, typed.created_at) == (True, ["home"], at)
    for refused in (["a"], {"a": 1}, 2**64, float("nan"), datetime(2026, 1, 1)):
        with pytest.raises(tinystore.InvalidError):
            await app.all("select ?", refused)
    with pytest.raises(tinystore.InvalidError):
        await app.all("select ?, ?", 1)


async def test_a_database_opens_without_migrations_and_refuses_a_migration_changed_after_it_was_applied(
    store: tinystore.Store, app: tinystore.Database
) -> None:
    scratch = await store.database("scratch")
    assert await scratch.scalar("select 1") == 1
    with pytest.raises(tinystore.InvalidError, match=r"0001_notes\.sql changed after it was applied"):
        await store.database("app", migrations={"0001_notes.sql": f"{NOTES};"})


async def test_each_reads_a_query_past_one_message_a_part_at_a_time(app: tinystore.Database) -> None:
    for batch in range(3):
        await app.batch(
            [
                sql("insert into notes (id, author_id, title) values (?, 3, ?)", f"e{batch}-{n}", "x" * 1000)
                for n in range(1000)
            ]
        )
    count = 0
    async for note in app.each(Note, "select * from notes where author_id = 3 order by id"):
        assert len(note.title) == 1000
        count += 1
    assert count == 3000


# contract: SQL-13
async def test_each_reads_rows_a_part_at_a_time_as_the_server_reads_them(app: tinystore.Database) -> None:
    await app.exec("create table big (id integer primary key, data blob not null)")
    await app.exec(
        "with recursive n(i) as (select 1 union all select i + 1 from n where i < 280) "
        "insert into big (id, data) select i, zeroblob(262144) from n"
    )
    # all reads them whole too: the store's memory alone bounds a call's rows
    assert len(await app.all("select id, data from big")) == 280

    rows, size = 0, 0
    async for row in app.table("big").order_by("id").each():
        rows += 1
        assert row["id"] == rows
        size += len(row["data"])
    assert (rows, size) == (280, 280 * 262144)
    raw = 0
    async for row in app.each("select data from big"):
        raw += len(row["data"])
    assert raw == 280 * 262144


async def test_a_statement_gives_by_its_columns_what_it_gives_by_its_rows(app: tinystore.Database) -> None:
    await app.exec("create table samples (ts integer not null, cpu real, hits integer, host text, raw blob) strict")
    await app.batch(
        [
            sql("insert into samples values (?, ?, ?, ?, ?)", 1000, 0.5, 7, "a", b"\x01"),
            sql("insert into samples values (?, ?, ?, ?, ?)", 2000, None, None, None, None),
            sql("insert into samples values (?, ?, ?, ?, ?)", 3000, 2.5, 9, "c", None),
        ]
    )
    read = sql("select ts, cpu, hits, host, raw, coalesce(cpu, 0) as either from samples order by ts")
    columns = await app.columns(read)
    assert columns == {
        "ts": [1000, 2000, 3000],
        "cpu": [0.5, None, 2.5],
        "hits": [7, None, 9],
        "host": ["a", None, "c"],
        "raw": [b"\x01", None, None],
        "either": [0.5, 0, 2.5],
    }
    rows = await app.all(read)
    for name, column in columns.items():
        assert column == [row[name] for row in rows]
    assert await app.columns("insert into samples (ts, cpu) values (4000, 4.5) returning ts, cpu") == {
        "ts": [4000],
        "cpu": [4.5],
    }
    with pytest.raises(tinystore.InvalidError, match="two columns named ts"):
        await app.columns("select ts, ts from samples")
    assert await app.columns("select ts, cpu from samples where 0") == {"ts": [], "cpu": []}
    for integer in (0, 127, -33, 65_536, 2**53, -(2**63), 2**63 - 1):
        assert await app.scalar("select ?", integer) == integer


# contract: SQL-28
async def test_a_reader_joins_two_databases_by_their_names_and_neither_writes_nor_reads_inside_a_transaction_of_one(
    store: tinystore.Store,
) -> None:
    lms = await store.database("lms")
    university = await store.database("university")
    await lms.exec("create table enrolments (user_id integer, course_id integer) strict")
    await university.exec("create table courses (id integer primary key, title text) strict")
    await university.exec("insert into courses values (1, 'Algebra'), (2, 'Physics')")
    await lms.exec("insert into enrolments values (7, 2), (7, 1), (8, 1)")
    both = store.reader([lms, university])
    statement = (
        "select c.title from lms.enrolments e join university.courses c on c.id = e.course_id "
        "where e.user_id = ? order by c.title"
    )
    assert await both.all(statement, 7) == [{"title": "Algebra"}, {"title": "Physics"}]
    assert await both.one(statement, 8) == {"title": "Algebra"}
    assert await both.scalar("select count(*) from university.courses") == 2
    assert await both.columns(statement, 7) == {"title": ["Algebra", "Physics"]}
    assert await both.describe(statement) == [tinystore.Column("title", "TEXT", True, "university.courses", "title")]
    assert [row["title"] async for row in both.each(statement, 7)] == ["Algebra", "Physics"]

    with pytest.raises(tinystore.InvalidError, match="only reads"):
        await both.all("delete from lms.enrolments returning user_id")

    async def inside(_tx: tinystore.SqlTx) -> None:
        with pytest.raises(tinystore.InvalidError):
            await both.all(statement, 7)

    await university.tx(inside)
    assert await lms.scalar("select count(*) from enrolments") == 3


# contract: SQL-16
async def test_describe_names_the_columns_of_a_statement_that_answers_no_row_in_its_order(
    app: tinystore.Database,
) -> None:
    await app.exec("create table readings (ts integer not null, host text, cpu real) strict")
    statement = "select host, ts, cpu * 2 as twice from readings where ts = ?"
    assert await app.describe(statement) == [
        tinystore.Column("host", "TEXT", nullable=True, table="readings", column="host"),
        tinystore.Column("ts", "INTEGER", nullable=False, table="readings", column="ts"),
        tinystore.Column("twice", nullable=True),
    ]
    # contract: SQL-38
    assert await app.describe("select max(ts) as last, count(*) as rows, ? as given from readings") == [
        tinystore.Column("last", nullable=True),
        tinystore.Column("rows", nullable=False),
        tinystore.Column("given"),
    ]
    assert await app.all(statement, -1) == []
    assert [column.name for column in await app.describe(statement, -1)] == ["host", "ts", "twice"]
    with pytest.raises(tinystore.InvalidError):
        await app.describe("delete from readings returning ts")
    with pytest.raises(tinystore.InvalidError, match="no such column: tss"):
        await app.describe("select tss from readings")


@dataclass
class Work:
    course_id: int
    id: str
    title: str
    grade: float | None


# contract: SQL-17, SQL-20
async def test_a_mirror_answers_what_was_added_changed_and_gone_and_its_guard_writes_nothing(
    app: tinystore.Database,
) -> None:
    await app.exec(
        "create table works (course_id integer, id text, title text, grade real, gone_at integer,"
        " primary key (course_id, id))"
    )
    works = app.mirror("works", Work, key=["course_id", "id"], gone="gone_at", change_on=["grade"])

    def work(id: str, grade: float | None, title: str = "Essay") -> Work:
        return Work(1, id, title, grade)

    first = await works.replace({"course_id": 1}, [work("a", 4.0), work("b", None), work("c", 3.0)])
    new = [tinystore.Added(work("a", 4.0)), tinystore.Added(work("b", None)), tinystore.Added(work("c", 3.0))]
    assert (first.added, first.same, first.suspect) == (new, 0, False)
    diff = await works.replace({"course_id": 1}, [work("a", 4.0, "Essay (v2)"), work("b", 5.0), work("d", None)])
    assert diff.added == [tinystore.Added(work("d", None))]
    assert diff.changed == [tinystore.Changed(work("b", None), work("b", 5.0))]
    assert (diff.gone, diff.same) == ([work("c", 3.0)], 1)
    assert isinstance(await app.scalar("select gone_at from works where id = 'c'"), int)
    held = await works.replace({"course_id": 1}, [], min_kept=0.5)
    assert (len(held.gone), held.suspect) == (3, True)
    assert await app.scalar("select count(*) from works where gone_at is null") == 3
    upserted = await works.upsert([work("e", 1.0)])
    assert (upserted.added, upserted.gone) == ([tinystore.Added(work("e", 1.0))], [])
    with pytest.raises(tinystore.InvalidError, match='row \\(course_id 1, id "a"\\)'):
        await works.replace({"course_id": 2}, [work("a", 4.0)])


@dataclass
class MarkedWork:
    course_id: int
    id: str
    title: str
    gone_at: int | None = None


async def test_a_dataclass_that_carries_the_gone_column_is_mirrored_while_it_is_none(
    app: tinystore.Database,
) -> None:
    await app.exec(
        "create table marked (course_id integer, id text, title text, gone_at integer, primary key (course_id, id))"
    )
    works = app.mirror("marked", MarkedWork, key=["course_id", "id"], gone="gone_at")
    first = await works.replace({"course_id": 1}, [MarkedWork(1, "a", "Essay"), MarkedWork(1, "b", "Quiz")])
    assert [row.after for row in first.added] == [MarkedWork(1, "a", "Essay"), MarkedWork(1, "b", "Quiz")]
    dropped = await works.replace({"course_id": 1}, [MarkedWork(1, "a", "Essay")])
    assert (dropped.same, dropped.gone) == (1, [MarkedWork(1, "b", "Quiz")])
    assert isinstance(await app.scalar("select gone_at from marked where id = 'b'"), int)
    with pytest.raises(tinystore.InvalidError, match='row 1: it marks "gone_at"'):
        await works.replace({"course_id": 1}, [MarkedWork(1, "a", "Essay", 5)])


@dataclass
class Price:
    shop: int
    sku: str
    price: int = 10


async def prices_of(app: tinystore.Database) -> tinystore.Mirror[Price]:
    await app.exec(
        "create table prices (shop integer, sku text, price integer, gone_at integer, primary key (shop, sku))"
    )
    prices = app.mirror("prices", Price, key=["shop", "sku"], gone="gone_at")
    await prices.replace({"shop": 1}, [Price(1, "a"), Price(1, "b"), Price(1, "c")])
    return prices


# contract: SQL-51
async def test_a_diff_writes_nothing_and_if_same_writes_the_difference_it_showed_or_none(
    app: tinystore.Database,
) -> None:
    prices = await prices_of(app)
    await prices.replace({"shop": 1}, [Price(1, "a"), Price(1, "b")])  # c is marked gone
    listed = [Price(1, "a", 11), Price(1, "c", 12), Price(1, "d")]
    plan = await prices.diff({"shop": 1}, listed)
    assert plan.added == [tinystore.Added(Price(1, "d")), tinystore.Added(Price(1, "c", 12), before=Price(1, "c"))]
    assert plan.changed == [tinystore.Changed(Price(1, "a"), Price(1, "a", 11))]
    assert plan.gone == [Price(1, "b")]
    assert await app.scalar(int, "select max(price) from prices") == 10
    assert (await prices.diff({"shop": 1}, [], min_kept=0.5)).suspect

    await app.exec("update prices set price = 9 where sku = 'b'")
    with pytest.raises(tinystore.ConflictError, match="its difference is another now"):
        await prices.replace({"shop": 1}, listed, if_same=plan)
    assert await app.scalar(int, "select max(price) from prices") == 10
    tag = (await prices.diff({"shop": 1}, listed)).tag
    assert (await prices.replace({"shop": 1}, listed, if_same=tag)).tag == tag
    await app.exec("drop table prices")


# contract: SQL-52
async def test_an_upsert_marks_the_keys_it_is_given_gone_in_the_same_write(app: tinystore.Database) -> None:
    prices = await prices_of(app)
    diff = await prices.upsert([Price(1, "a", 11)], gone=[{"shop": 1, "sku": "b"}, (1, "c"), (1, "never")])
    assert (len(diff.changed), diff.gone) == (1, [Price(1, "b"), Price(1, "c")])
    with pytest.raises(tinystore.InvalidError, match="given among the rows, and among the gone"):
        await prices.upsert([Price(1, "a")], gone=[Price(1, "a")])
    with pytest.raises(tinystore.InvalidError, match='gone key 1: it carries no column "sku" of the key'):
        await prices.upsert([], gone=[{"shop": 1}])
    await app.exec("drop table prices")


# contract: SQL-50
async def test_a_mirror_in_a_transaction_commits_with_its_rows_whatever_its_list_weighs(
    app: tinystore.Database,
) -> None:
    prices = await prices_of(app)
    await app.exec("create table syncs (shop integer primary key, cursor text)")

    async def stopped(tx: tinystore.SqlTx) -> None:
        await tx.with_(prices).replace({"shop": 1}, [])
        raise RuntimeError("stop")

    with pytest.raises(RuntimeError, match="stop"):
        await app.tx(stopped)
    assert await app.scalar(int, "select count(*) from prices where gone_at is null") == 3
    many = [Price(1, f"{n}:{'x' * 160}") for n in range(20_000)]  # ~4 MB, past one DATA

    async def sync(tx: tinystore.SqlTx) -> tuple[tinystore.Diff[Price], int]:
        inside = tx.with_(prices)
        plan = await inside.diff({"shop": 1}, many)
        # two at once: neither takes the other's parts
        other = [Price(2, price.sku) for price in many]
        diff, upserted = await asyncio.gather(inside.replace({"shop": 1}, many, if_same=plan.tag), inside.upsert(other))
        await tx.exec("insert into syncs values (1, 'page-2')")
        return diff, len(upserted.added)

    diff, upserted = await app.tx(sync)
    assert (len(diff.added), len(diff.gone), upserted) == (20_000, 3, 20_000)
    assert await app.scalar(str, "select cursor from syncs") == "page-2"
    await app.exec("drop table prices")
    await app.exec("drop table syncs")


class Item(TypedDict):
    id: str
    course_id: int
    name: str


# contract: SQL-26
async def test_a_replace_past_one_message_goes_in_parts_and_a_run_writes_only_at_its_commit(
    app: tinystore.Database,
) -> None:
    await app.exec("create table items (id text primary key, course_id integer not null, name text not null)")
    items = app.mirror("items", Item, key=["id"])

    def item(n: int, name: str | None = None) -> Item:
        return Item(id=f"a:{n}", course_id=1, name=f"Lecture {n}: {'x' * 160}" if name is None else name)

    rows = [item(n) for n in range(20_000)]
    first = await items.replace({"course_id": 1}, rows)  # ~4 MB, past one 2 MiB message
    assert (len(first.added), len(first.gone)) == (20_000, 0)
    assert first.added[19_999] == tinystore.Added(item(19_999))
    again = await items.replace({"course_id": 1}, rows[1:])
    assert (again.same, again.gone) == (19_999, [item(0)])

    run = items.begin({"course_id": 1})
    await run.add(rows[:2])
    await run.add([item(2, "renamed")])
    assert await app.scalar(int, "select count(*) from items") == 19_999  # no part writes the table
    diff = await run.commit()
    assert diff.added == [tinystore.Added(item(0))]
    assert diff.changed == [tinystore.Changed(item(2), item(2, "renamed"))]
    assert (diff.same, len(diff.gone)) == (1, 19_997)
    with pytest.raises(tinystore.InvalidError, match="the run is committed or closed"):
        await run.add([item(3)])

    async with items.begin({"course_id": 1}) as closed:
        await closed.add([item(9)])
    assert await app.scalar(int, "select count(*) from items") == 3  # a run closed wrote nothing
    await app.exec("drop table items")


async def test_columns_past_one_message_come_in_parts_and_are_whole(app: tinystore.Database) -> None:
    rows = 150_000
    columns = await app.columns(
        """with recursive n(i) as (select 1 union all select i + 1 from n where i < ?)
        select i, i / 2.0 as half, iif(i % 2, null, i) as even, 'r' || i as name from n""",
        rows,
    )
    assert [len(column) for column in columns.values()] == [rows] * 4
    for row in (0, 1, 77, 65_535, 65_536, 149_998, 149_999):
        assert columns["i"][row] == row + 1
        assert columns["half"][row] == (row + 1) / 2
        assert columns["even"][row] == (None if row % 2 == 0 else row + 1)
        assert columns["name"][row] == f"r{row + 1}"


ROWS_OF_70_MIB = """with recursive n(i) as (select 1 union all select i + 1 from n where i < 280)
    select i, zeroblob(262144) as data from n"""
"""70 MiB of rows, 256 KiB each."""


async def test_a_query_reads_rows_past_64_mib_whole_and_one_row_past_a_message_is_a_limit(
    app: tinystore.Database,
) -> None:
    # The store's memory alone bounds a call's rows, 256 MiB here, 1 GiB a
    # server on the network holds: 64 MiB were once the most a call read.
    assert len(await app.all(ROWS_OF_70_MIB)) == 280
    assert len((await app.columns(ROWS_OF_70_MIB))["data"]) == 280
    # a row is sent in one part of a message, whatever the store's memory holds
    with pytest.raises(tinystore.LimitError) as error:
        await app.all("select zeroblob(70 * 1024 * 1024)")
    assert error.value.limit == "row bytes"
    assert error.value.wanted is not None and error.value.wanted > 70 * 1024 * 1024


# contract: ERR-05
@pytest.mark.parametrize(
    ("name", "ready", "how"),
    [
        ("the core in this process", CORE, {"embedded": True}),
        ("a private child", SERVED, {"private": True}),
        ("a sidecar", SERVED, {"idle": "1ms"}),
    ],
)
async def test_rows_past_the_stores_memory_are_a_limit_that_names_it(
    name: str, ready: bool, how: dict[str, Any], directory: Path
) -> None:
    # The store's memory alone bounds a call's rows: all, columns and a
    # transaction's reads hold them of it as they are read, and 70 MiB of rows
    # pass a store of 16 MiB, though no bound of their own. A remote server
    # keeps the memory it was started with.
    if not ready:
        pytest.skip(f"{name}: not built here")
    store = await tinystore.open(directory, memory="16MiB", **how)
    app = await store.database("app")

    async def in_a_transaction(tx: tinystore.SqlTx) -> list[dict[str, Any]]:
        return await tx.all(ROWS_OF_70_MIB)

    reads: list[Callable[[], Awaitable[object]]] = [
        lambda: app.all(ROWS_OF_70_MIB),
        lambda: app.columns(ROWS_OF_70_MIB),
        lambda: app.tx(in_a_transaction),
    ]
    for read in reads:
        with pytest.raises(tinystore.LimitError) as error:
            await read()
        assert (error.value.limit, error.value.bound) == ("store memory", 16 << 20)
        assert error.value.wanted is not None and error.value.wanted > 16 << 20
    ids = "with recursive n(i) as (select 1 union all select i + 1 from n where i < 280) select i from n"
    assert len(await app.all(ids)) == 280
    await store.close()
    if "idle" in how:
        await until(lambda: not (directory / "server" / "SERVE").exists())


async def test_a_table_inserts_rows_and_gives_them_back_in_their_types(app: tinystore.Database) -> None:
    notes = app.table("notes", Note)
    at = datetime.fromtimestamp(1_791_547_200.123, tz=UTC)
    note = await notes.insert(Note("tb1", 5, "Buy milk", tags=["home"], created_at=at))
    assert note == Note("tb1", 5, "Buy milk", False, ["home"], at, None)
    two = await notes.insert([Note("tb2", 5, "Call mom", True, [], at), Note("tb3", 5, "Read", False, ["books"], at)])
    assert [row.done for row in two] == [True, False]
    assert await notes.where(author_id=5, done=False).count() == 2
    titles = await notes.where(author_id=5).order_by("id", "desc").select(Title, "title").all()
    assert titles == [{"title": "Read"}, {"title": "Call mom"}, {"title": "Buy milk"}]
    with pytest.raises(tinystore.ConflictError):
        await notes.insert(Note("tb1", 5, "again", created_at=at))
    seen = [row async for row in notes.where(author_id=5).where(sql.has("tags", "home")).each()]
    assert [row.tags for row in seen] == [["home"]]


async def test_an_update_or_a_delete_changes_what_its_condition_says_and_refuses_every_row(
    app: tinystore.Database,
) -> None:
    notes = app.table("notes", Note)
    await notes.insert(Note("ud1", 6, "a"))
    await notes.insert(Note("ud2", 6, "b"))
    updated = await notes.where(id="ud1").update(done=True, title=sql("title || '!'"))
    assert updated.changes == 1
    changed = await notes.where(id="ud1").one()
    assert changed is not None and (changed.done, changed.title) == (True, "a!")
    with pytest.raises(tinystore.InvalidError):
        await notes.delete()
    with pytest.raises(tinystore.InvalidError):
        await notes.where({}).delete()
    with pytest.raises(tinystore.InvalidError):
        await notes.where(sql.and_()).update(title="x")
    assert (await notes.where(author_id=6, done=True).delete()).changes == 1
    assert await notes.where(author_id=6).count() == 1


async def test_an_upsert_sets_only_what_it_names_on_the_row_its_owner_holds(app: tinystore.Database) -> None:
    notes = app.table("notes", Note)
    made = await notes.upsert(Note("up1", 1, "mine"), conflict="id", update=["title"], where={"author_id": 1})
    assert made is not None and made.title == "mine"
    changed = await notes.upsert(
        Note("up1", 1, "still mine", done=True), conflict="id", update=["title"], where={"author_id": 1}
    )
    assert changed is not None and (changed.title, changed.done) == ("still mine", False)
    stolen = await notes.upsert(Note("up1", 2, "stolen"), conflict="id", update=["title"], where={"author_id": 2})
    assert stolen is None
    kept = await notes.where(id="up1").one()
    assert kept is not None and kept.title == "still mine"


# contract: SQL-15
async def test_an_upsert_of_rows_writes_every_row_or_none_in_one_statement(app: tinystore.Database) -> None:
    notes = app.table("notes", Note)
    mine: dict[str, Any] = {"conflict": "id", "update": ["title"], "where": {"author_id": 1}}
    await notes.insert([Note("ul1", 1, "mine"), Note("ul2", 2, "theirs")])
    written = await notes.upsert(
        [Note("ul1", 1, "still mine"), Note("ul2", 1, "stolen"), Note("ul3", 1, "new")], **mine
    )
    assert [row.title for row in written] == ["still mine", "new"]
    kept = await notes.where(id="ul2").one()
    assert kept is not None and kept.title == "theirs"
    with pytest.raises(tinystore.InvalidError):
        await notes.upsert(
            [{"id": "ul4", "author_id": 1, "title": "a"}, {"id": "ul5", "author_id": 1, "title": None}], **mine
        )
    assert await notes.where(id="ul4").one() is None
    assert await notes.upsert([], **mine) == []
    with pytest.raises(tinystore.InvalidError, match="the columns its update sets"):
        await notes.upsert([Note("ul6", 1, "a")], conflict="id", update=[])


async def test_a_page_reads_after_the_last_row_of_the_one_before_and_only_its_own_query(
    app: tinystore.Database,
) -> None:
    notes = app.table("notes", Note)
    for n in range(5):
        await notes.insert(Note(f"pg{n}", 8, str(n), created_at=datetime.fromtimestamp(1 + n // 2, tz=UTC)))
    newest = notes.where(author_id=8).order_by("created_at", "desc").order_by("id", "desc")
    first = await newest.list(limit=2)
    second = await newest.list(limit=2, after=first.next)
    third = await newest.list(limit=2, after=second.next)
    assert [row.id for page in (first, second, third) for row in page.items] == ["pg4", "pg3", "pg2", "pg1", "pg0"]
    assert third.next is None
    other = notes.where(author_id=9).order_by("created_at", "desc").order_by("id", "desc")
    with pytest.raises(tinystore.InvalidError):
        await other.list(limit=2, after=first.next)


# contract: SQL-27
async def test_pages_by_an_order_rows_share_give_every_row_once_and_a_unique_order_skips_none_past_a_row_gone(
    store: tinystore.Store,
) -> None:
    shop = await store.database(
        "shop",
        migrations={"0001_orders.sql": "create table orders (id integer primary key, shipped_at integer, weight)"},
    )
    # shipped_at: two nulls, five of 10, one of 20, three of 30; weight: an integer and the real that equals it
    await shop.exec(
        "insert into orders values (1, null, 1), (2, null, 1.0), (3, 10, 1), (4, 10, 1.0), (5, 10, 2),"
        " (6, 10, 2.0), (7, 10, 2), (8, 20, 3), (9, 30, 3.0), (10, 30, 4), (11, 30, 4.5)"
    )
    orders = shop.table("orders")

    async def paged(query: Any, limit: int) -> tuple[list[int], int]:
        ids: list[int] = []
        pages = 0
        after = None
        while True:
            page = await query.list(limit=limit, after=after)
            ids.extend(row["id"] for row in page.items)
            pages += 1
            if page.next is None:
                return ids, pages
            after = page.next

    for column in ("shipped_at", "weight"):
        for direction in ("asc", "desc"):
            query = orders.order_by(column, direction)
            whole = [row["id"] for row in await query.all()]
            for limit in range(1, 13):
                ids, pages = await paged(query, limit)
                assert ids == whole, f"{column} {direction}, pages of {limit}"
                assert pages == -(-11 // limit), "a page has a next only when a row follows it"
    # by a unique column a page starts past its cursor's row, though that row is gone
    by_id = orders.order_by("id", "asc")
    first = await by_id.list(limit=2)
    await shop.exec("delete from orders where id = 2")
    second = await by_id.list(limit=2, after=first.next)
    assert [row["id"] for row in second.items] == [3, 4]


async def test_pages_read_on_past_a_null_and_an_infinity_in_their_order(store: tinystore.Store) -> None:
    shop = await store.database(
        "shop",
        migrations={"0001_orders.sql": "create table orders (id integer primary key, shipped_at integer, total real)"},
    )
    await shop.exec(
        "insert into orders values (1, null, 1.0), (2, null, 9e999), (3, null, -9e999), (4, 10, 2.0), (5, 20, 9e999)"
    )
    orders = shop.table("orders")

    async def paged(query: Any) -> list[int]:
        ids: list[int] = []
        after = None
        while True:
            page = await query.list(limit=2, after=after)
            ids.extend(row["id"] for row in page.items)
            if page.next is None:
                return ids
            after = page.next

    assert await paged(orders.order_by("shipped_at", "asc").order_by("id", "asc")) == [1, 2, 3, 4, 5]
    assert await paged(orders.order_by("shipped_at", "desc").order_by("id", "desc")) == [5, 4, 3, 2, 1]
    assert await paged(orders.order_by("total", "asc").order_by("id", "asc")) == [3, 1, 4, 2, 5]


async def test_a_join_reads_its_first_table_a_query_in_a_piece_is_a_subquery_and_a_plan_explains_it(
    store: tinystore.Store,
) -> None:
    library = await store.database(
        "library",
        migrations={
            "0001_books.sql": """create table authors (id integer primary key, name text not null,
                active integer not null) strict;
            create table books (id integer primary key, author_id integer not null, title text not null) strict;"""
        },
    )
    await library.batch(
        [
            sql("insert into authors (id, name, active) values (1, 'Le Guin', 1), (2, 'Lem', 0)"),
            sql("insert into books (id, author_id, title) values (1, 1, 'The Dispossessed'), (2, 2, 'Solaris')"),
        ]
    )
    books = await library.table("books as b").join("authors as a", "a.id = b.author_id").where({"a.active": 1}).all()
    assert books == [{"id": 1, "author_id": 1, "title": "The Dispossessed"}]
    written = library.table("books as b").select("1").where("b.author_id = a.id")
    writers = await library.table("authors as a").where(sql("exists ?", written)).order_by("name").all()
    assert [writer["name"] for writer in writers] == ["Le Guin", "Lem"]
    assert len(await library.table("books").where(author_id=1).explain()) > 0


async def test_a_table_inside_a_transaction_writes_with_it_and_rolls_back_with_it(app: tinystore.Database) -> None:
    async def change_my_mind(tx: tinystore.SqlTx) -> None:
        await tx.table("notes", Note).insert(Note("tx1", 4, "a"))
        assert await tx.table("notes").where(id="tx1").count() == 1
        raise RuntimeError("changed my mind")

    with pytest.raises(RuntimeError, match="changed my mind"):
        await app.tx(change_my_mind)
    assert await app.table("notes").where(id="tx1").count() == 0


@dataclass
class Post:
    id: int
    title: str
    score: float | None
    big: int | None
    raw: bytes | None
    done: bool


@dataclass
class Author:
    id: int
    name: str
    posts: list[Post]


async def test_an_included_query_gives_each_row_its_rows_every_value_as_it_is_kept(store: tinystore.Store) -> None:
    db = await store.database(
        "included",
        migrations={
            "0001_included.sql": """create table authors (id integer primary key, name text not null) strict;
            create table posts (id integer primary key, author_id integer not null, title text not null,
                score real, big integer, raw blob, done integer not null default 0) strict;"""
        },
    )
    odd = 'it\'s, (odd)\0 "text"'
    await db.exec("insert into authors (id, name) values (1, 'ann'), (2, 'bob'), (3, 'eve')")
    await db.exec(
        """insert into posts (id, author_id, title, score, big, raw, done) values
        (1, 1, 'first', ?, ?, ?, 1), (2, 1, ?, 1e308, null, null, 0), (3, 1, 'third', null, -5, x'', 0),
        (4, 2, 'only', 2.5, 7, null, 1)""",
        0.1 + 0.2,
        2**60 + 1,
        bytes([0, 255, 39]),
        odd,
    )
    latest = (
        db.table("posts as p")
        .select(Post, "p.id, p.title, p.score, p.big, p.raw, p.done")
        .where("p.author_id = a.id")
        .order_by("p.id", "desc")
        .limit(2)
    )
    authors = await db.table("authors as a", Author).include("posts", latest).order_by("a.id").all()
    assert [(author.name, [post.id for post in author.posts]) for author in authors] == [
        ("ann", [3, 2]),
        ("bob", [4]),
        ("eve", []),
    ]
    third, second = authors[0].posts
    assert second == Post(2, odd, 1e308, None, None, False)
    assert third == Post(3, "third", None, -5, b"", False)
    ann = await db.table("authors as a").select("a.name").include("posts", latest.limit(3)).where({"a.id": 1}).one()
    assert ann is not None and ann["posts"][2] == Post(1, "first", 0.1 + 0.2, 2**60 + 1, bytes([0, 255, 39]), True)
    posts = db.table("posts as p")
    authors_table = db.table("authors as a")
    for wrong in (posts.limit(1), posts.select("p.id"), posts.select("count(*)").limit(1)):
        with pytest.raises(tinystore.InvalidError):
            authors_table.include("posts", wrong)


async def test_a_transaction_takes_every_call_of_a_queue_that_can_commit_with_it(app: tinystore.Database) -> None:
    polls = app.queue("polls", dict[str, int])
    await polls.add({"group": 1}, id="group:1")

    async def change(tx: tinystore.SqlTx) -> None:
        inside = tx.with_(polls)
        assert not await inside.upsert("group:1", {"group": 1})
        assert await inside.upsert("group:2", {"group": 2}, every="1h")
        assert await inside.answer("group:1", "approval", True)
        assert not await inside.settle("group:1", "not-done")
        # what works outside is not there to be called by mistake
        assert not any(hasattr(inside, each) for each in ("work", "run_due", "watch", "list", "all", "counts"))

    await app.tx(change)
    found = await polls.get("group:2")
    assert found is not None and found.repeat is not None
    assert not await polls.answer("group:1", "approval", False)


async def test_a_bucket_and_a_queue_opened_from_the_database_commit_with_its_rows(
    store: tinystore.Store, app: tinystore.Database
) -> None:
    sessions = app.bucket("sessions", dict[str, str])
    emails = app.queue("emails", dict[str, str])
    await sessions.set("t-0", {"user": "ann"})
    assert await sessions.get("t-0") == {"user": "ann"}

    async def declined(tx: tinystore.SqlTx) -> None:
        await tx.exec("insert into notes (id, author_id, title) values ('q1', 5, 'a')")
        await tx.with_(sessions).set("t-1", {"user": "bob"})
        assert await tx.with_(emails).add({"note": "q1"}, id="q1")
        assert await tx.with_(sessions).get("t-1") == {"user": "bob"}
        job = await tx.with_(emails).get("q1")
        assert job is not None and job.state == "waiting"
        raise RuntimeError("declined")

    with pytest.raises(RuntimeError, match="declined"):
        await app.tx(declined)
    assert not await sessions.has("t-1")
    assert await emails.get("q1") is None
    assert await app.scalar(int, "select count(*) from notes where id = 'q1'") == 0

    async def placed(tx: tinystore.SqlTx) -> None:
        await tx.exec("insert into notes (id, author_id, title) values ('q1', 5, 'a')")
        await tx.with_(sessions).set("t-1", {"user": "bob"})
        await tx.with_(emails).add({"note": "q1"}, id="q1")

    await app.tx(placed)
    assert await sessions.get("t-1") == {"user": "bob"}
    job = await emails.get("q1")
    assert job is not None and job.value == {"note": "q1"}
    assert not await store.bucket("sessions").has("t-1")


# contract: JOB-22
async def test_a_gather_into_the_databases_queue_commits_with_its_rows(app: tinystore.Database) -> None:
    batch = app.queue("notify-batch", list[int])

    async def declined(tx: tinystore.SqlTx) -> None:
        gathered = await tx.with_(batch).gather("grades:7", [1], settle="5m")
        assert gathered.added and gathered.count == 1
        raise RuntimeError("declined")

    with pytest.raises(RuntimeError, match="declined"):
        await app.tx(declined)
    assert await batch.get("grades:7") is None

    async def placed(tx: tinystore.SqlTx) -> None:
        await tx.with_(batch).gather("grades:7", [2], settle="5m")
        assert (await tx.with_(batch).gather("grades:7", [3], settle="5m")).count == 2

    await app.tx(placed)
    job = await batch.get("grades:7")
    assert job is not None and job.value == [2, 3]


# contract: KV-14
async def test_an_update_of_a_bucket_the_database_keeps_keeps_both_changes_and_runs_inside_its_transaction(
    app: tinystore.Database,
) -> None:
    carts = app.bucket("carts", list[str])

    def add(item: str) -> Callable[[list[str] | None], list[str]]:
        return lambda cart: [*(cart or []), item]

    await asyncio.gather(carts.update("ann", add("tea")), carts.update("ann", add("milk")))
    assert sorted(await carts.get("ann") or []) == ["milk", "tea"]

    async def bread(tx: tinystore.SqlTx) -> None:
        assert len(await tx.with_(carts).update("ann", add("bread")) or []) == 3

    await app.tx(bread)
    assert len(await carts.get("ann") or []) == 3


# contract: DUR-06
async def test_files_opened_from_the_database_commit_with_its_rows(app: tinystore.Database) -> None:
    packages = app.files("packages")
    package = bytes([7]) * (40 << 10)

    async def declined(tx: tinystore.SqlTx) -> None:
        await tx.exec("insert into notes (id, author_id, title) values ('p1', 5, 'stripe')")
        written = await tx.with_(packages).put("stripe.js", package)
        assert written.size == len(package)
        assert await tx.with_(packages).head("stripe.js") is not None
        raise RuntimeError("declined")

    with pytest.raises(RuntimeError, match="declined"):
        await app.tx(declined)
    assert await packages.head("stripe.js") is None

    async def placed(tx: tinystore.SqlTx) -> None:
        await tx.exec("insert into notes (id, author_id, title) values ('p1', 5, 'stripe')")
        await tx.with_(packages).put("stripe.js", package)

    await app.tx(placed)
    stripe = await packages.get("stripe.js")
    assert stripe is not None and stripe.size == len(package)
    assert await app.scalar(int, "select count(*) from notes where id = 'p1'") == 1


# contract: BLOB-30
async def test_a_slots_commit_and_a_reserve_inside_a_transaction_commit_with_its_rows_or_roll_back(
    store: tinystore.Store, app: tinystore.Database
) -> None:
    spaces = app.files("spaces")
    pdf = bytes([7]) * (40 << 10)
    slot = await spaces.folder(42).reserve("report.pdf", size=len(pdf), hold="15m")
    await slot.put(pdf)

    async def publish(tx: tinystore.SqlTx) -> None:
        assert (await tx.with_(slot).commit()).size == len(pdf)
        await tx.exec("insert into notes (id, author_id, title) values ('r1', 5, 'report.pdf')")

    async def declined(tx: tinystore.SqlTx) -> None:
        await publish(tx)
        await tx.with_(spaces).reserve("next.pdf", size=len(pdf), hold="15m")
        raise RuntimeError("declined")

    with pytest.raises(RuntimeError, match="declined"):
        await app.tx(declined)
    assert await spaces.head("42/report.pdf") is None
    assert await spaces.folder(42).slot("report.pdf") is not None
    assert await spaces.slot("next.pdf") is None
    assert await app.scalar(int, "select count(*) from notes where id = 'r1'") == 0

    await app.tx(publish)
    published = await spaces.head("42/report.pdf")
    assert published is not None and published.size == len(pdf)
    assert await spaces.folder(42).slot("report.pdf") is None
    assert await app.scalar(int, "select count(*) from notes where id = 'r1'") == 1

    async def reserved(tx: tinystore.SqlTx) -> tinystore.Slot:
        return await tx.with_(spaces).reserve("next.pdf", size=len(pdf), hold="15m")

    # reserved inside a transaction, a slot takes its bytes after it
    after = await app.tx(reserved)
    await after.put(pdf)

    async def given_back(tx: tinystore.SqlTx) -> None:
        await tx.with_(after).cancel()

    await app.tx(given_back)
    assert await spaces.slot("next.pdf") is None

    elsewhere = await store.files("spaces").reserve("a.pdf", size=1, hold="15m")

    async def refused(tx: tinystore.SqlTx) -> None:
        await tx.with_(elsewhere).commit()

    with pytest.raises(tinystore.InvalidError, match="kept in the store"):
        await app.tx(refused)


# contract: BLOB-25
async def test_a_folder_is_listed_and_cleared_inside_a_transaction_as_the_transaction_left_it(
    app: tinystore.Database,
) -> None:
    packs = app.files("packs")

    def paths(page: tinystore.Page[tinystore.FileInfo]) -> list[str]:
        return [file.path for file in page.items]

    async def first(tx: tinystore.SqlTx) -> None:
        brands = tx.with_(packs.folder("brands"))
        await brands.put("icons/youtube.svg", b"<svg/>")
        await brands.put("icons/vimeo.svg", b"<svg/>")
        assert paths(await brands.list()) == ["icons/vimeo.svg", "icons/youtube.svg"]

    await app.tx(first)

    async def second(tx: tinystore.SqlTx) -> None:
        brands = tx.with_(packs.folder("brands"))
        await brands.clear()
        assert paths(await brands.list()) == []
        await brands.put("icons/youtube.svg", b"<svg/>")

    await app.tx(second)
    assert paths(await packs.list()) == ["brands/icons/youtube.svg"]

    async def declined(tx: tinystore.SqlTx) -> None:
        await tx.with_(packs).clear()
        raise RuntimeError("declined")

    with pytest.raises(RuntimeError, match="declined"):
        await app.tx(declined)
    assert paths(await packs.list()) == ["brands/icons/youtube.svg"]


async def test_a_transaction_refuses_a_handle_kept_elsewhere_or_one_made_after_it_began(
    store: tinystore.Store, app: tinystore.Database
) -> None:
    async def elsewhere(tx: tinystore.SqlTx) -> None:
        await tx.with_(store.bucket("sessions", int)).set("k", 1)

    with pytest.raises(tinystore.InvalidError, match="kept in the store, outside this transaction of sql app"):
        await app.tx(elsewhere)

    async def late(tx: tinystore.SqlTx) -> None:
        await tx.with_(app.bucket("late", int)).set("k", 1)

    with pytest.raises(tinystore.InvalidError, match="made after the transaction began") as refused:
        await app.tx(late)
    assert refused.value.reason == "tx/new-handle"
    in_database = app.bucket("sessions", int)

    async def in_store(tx: tinystore.Tx) -> None:
        await tx.with_(in_database).set("k", 1)

    with pytest.raises(tinystore.InvalidError, match="outside this transaction of the store") as refused:
        await store.tx(in_store)
    assert refused.value.reason == "tx/other-file"


async def test_a_file_streamed_inside_a_transaction_says_to_put_it_whole(app: tinystore.Database) -> None:
    packs = app.files("packs")

    async def streamed(tx: tinystore.SqlTx) -> None:
        async with tx.with_(packs).upload("a.zip"):
            pass

    async def made(tx: tinystore.SqlTx) -> None:
        await tx.with_(packs).get_or_create("a.zip", lambda: tinystore.Fill(b"zip"))

    for call in (streamed, made):
        with pytest.raises(tinystore.InvalidError, match="inside a transaction") as refused:
            await app.tx(call)
        assert refused.value.reason == "tx/streams-inside"


async def test_a_call_around_a_transaction_from_inside_it_is_refused_and_one_beside_it_waits_its_turn(
    app: tinystore.Database,
) -> None:
    emails = app.queue("around", dict[str, str])
    sessions = app.bucket("around", dict[str, str])
    notes = app.table("notes")
    around: list[Any] = [
        lambda: app.exec("delete from notes where id = 'none'"),
        lambda: app.all("select 1"),
        lambda: app.batch([sql("delete from notes where id = 'none'")]),
        lambda: app.tx(nothing),
        lambda: notes.count(),
        lambda: emails.add({"note": "around"}),
        lambda: sessions.get("k"),
    ]
    gate = asyncio.Event()

    async def held(tx: tinystore.SqlTx) -> None:
        for call in around:
            with pytest.raises(tinystore.InvalidError, match="made around the database's transaction") as refused:
                await call()
            assert refused.value.reason == "tx/bypassed"
        await tx.with_(emails).add({"note": "inside"}, id="inside")
        await gate.wait()

    holding = asyncio.ensure_future(app.tx(held))
    await asyncio.sleep(0.05)
    # a call of another task is no call from inside: it waits for the writer, and is made
    beside = asyncio.ensure_future(emails.add({"note": "beside"}, id="beside"))
    gate.set()
    await holding
    assert await beside
    inside = await emails.get("inside")
    assert inside is not None and inside.state == "waiting"
    for call in around:
        await call()


async def nothing(tx: tinystore.SqlTx) -> None:
    return None


async def test_transactions_past_the_threads_of_the_store_wait_their_turn_and_the_one_holding_the_writer_goes_on(
    store: tinystore.Store, app: tinystore.Database
) -> None:
    other = await store.database("other")
    gate = asyncio.Event()

    async def held(tx: tinystore.SqlTx) -> None:
        await tx.exec("insert into notes (id, author_id, title) values ('turn-0', 1, 'held')")
        await gate.wait()
        # another database's query runs on one of the store's threads, while the others wait for the writer
        assert await other.scalar(int, "select 1") == 1

    def waited(n: int) -> Callable[[tinystore.SqlTx], Awaitable[None]]:
        async def insert(tx: tinystore.SqlTx) -> None:
            await tx.exec("insert into notes (id, author_id, title) values (?, 1, 'waited')", f"turn-{n}")

        return insert

    holding = asyncio.ensure_future(app.tx(held))
    waiting = [asyncio.ensure_future(app.tx(waited(n))) for n in range(1, 41)]
    # time for every transaction to reach the store before the one holding the writer goes on
    await asyncio.sleep(0.1)
    gate.set()
    await holding
    await asyncio.gather(*waiting)
    assert await app.scalar(int, "select count(*) from notes where id like 'turn-%'") == 41


async def test_a_worker_runs_a_job_its_transaction_added_once_the_transaction_commits(
    app: tinystore.Database,
) -> None:
    sent = app.queue("sent", dict[str, str])
    seen: list[str] = []

    async def send(email: dict[str, str], run: tinystore.Run) -> None:
        seen.append(email["note"])

    worker = sent.work(send)

    async def add(tx: tinystore.SqlTx) -> None:
        await tx.with_(sent).add({"note": "w1"})

    await app.tx(add)
    await until(lambda: len(seen) == 1)
    await worker.stop()
    assert seen == ["w1"]


# contract: WIRE-10
async def test_queries_whose_tasks_are_cancelled_stop_on_the_server(app: tinystore.Database) -> None:
    # more queries of minutes than the server has threads and the file readers
    slow = "with recursive c(x) as (select 1 union all select x + 1 from c where x < 1000000000) select count(*) from c"
    panels = [asyncio.create_task(app.scalar(int, slow)) for _ in range(20)]
    await asyncio.sleep(0.1)
    for panel in panels:
        panel.cancel()
    for panel in panels:
        with pytest.raises(asyncio.CancelledError):
            await panel
    with pytest.raises(TimeoutError):
        async with asyncio.timeout(0.1):
            await app.scalar(int, slow)
    loop = asyncio.get_running_loop()
    started = loop.time()
    assert await app.scalar(int, "select 1") == 1
    assert loop.time() - started < 2


# contract: JOB-02
async def test_a_batch_writes_its_statements_and_a_queues_adds_together_or_none_of_them(
    store: tinystore.Store, app: tinystore.Database
) -> None:
    indexing = app.queue("indexing", dict[str, str])

    def insert(note_id: str) -> tinystore.Sql:
        return sql("insert into notes (id, author_id, title) values (?, 13, 'a')", note_id)

    done = await app.batch(
        [insert("j1"), indexing.adding({"note": "j1"}, id="j1"), indexing.adding({"note": "again"}, id="j1")]
    )
    assert [each.changes for each in done] == [1, 1, 0]
    job = await indexing.get("j1")
    assert job is not None and job.value == {"note": "j1"}

    with pytest.raises(tinystore.ConflictError):
        await app.batch([indexing.adding({"note": "j2"}, id="j2"), insert("j1")])
    assert await indexing.get("j2") is None

    in_jobs = store.queue("indexing", dict[str, str])
    with pytest.raises(tinystore.InvalidError, match=r"kept in jobs\.db, outside this batch of sql app"):
        await app.batch([insert("j3"), in_jobs.adding({"note": "j3"})])
    assert await app.scalar(int, "select count(*) from notes where author_id = 13") == 1


# contract: REC-13
async def test_a_stream_opened_from_the_database_appends_with_its_transaction_and_its_batch_or_never(
    store: tinystore.Store, app: tinystore.Database
) -> None:
    audit = app.events("notes-audit")

    async def streamed() -> list[str | None]:
        return [each.id for each in (await store.events("notes-audit").list()).items]

    async def insert(tx: tinystore.SqlTx, note_id: str) -> None:
        await tx.exec("insert into notes (id, author_id, title) values (?, 21, 'a')", note_id)

    async def rolled_back(tx: tinystore.SqlTx) -> None:
        await insert(tx, "e1")
        assert await tx.with_(audit).append("note.added", {"note": "e1"}, id="e0")
        await insert(tx, "e1")

    with pytest.raises(tinystore.ConflictError):
        await app.tx(rolled_back)
    assert await streamed() == []

    async def committed(tx: tinystore.SqlTx) -> None:
        await insert(tx, "e1")
        assert await tx.with_(audit).append("note.added", {"note": "e1"}, id="e1")
        assert not await tx.with_(audit).append("note.added", {"note": "e1"}, id="e1")

    await app.tx(committed)
    assert await streamed() == ["e1"]

    done = await app.batch(
        [
            sql("insert into notes (id, author_id, title) values ('e2', 21, 'b')"),
            audit.appending("note.added", {"note": "e2"}, id="e2"),
            audit.appending("note.added", {"note": "e1"}, id="e1"),
        ]
    )
    assert [each.changes for each in done] == [1, 1, 0]
    assert await streamed() == ["e1", "e2"]

    with pytest.raises(tinystore.InvalidError, match=r"kept in records\.db, outside this batch of sql app"):
        await app.batch([store.events("notes-audit").appending("never")])

    async def around(tx: tinystore.SqlTx) -> None:
        await audit.append("around")

    with pytest.raises(tinystore.InvalidError):
        await app.tx(around)
    assert await audit.count() == 2


# contract: JOB-02
async def test_a_worker_runs_a_job_its_batch_added_once_the_batch_commits(app: tinystore.Database) -> None:
    sent = app.queue("batched", dict[str, str])
    seen: list[str] = []

    async def send(email: dict[str, str], run: tinystore.Run) -> None:
        seen.append(email["note"])

    worker = sent.work(send)
    await app.batch(
        [sql("insert into notes (id, author_id, title) values ('w2', 14, 'a')"), sent.adding({"note": "w2"})]
    )
    await until(lambda: len(seen) == 1)
    await worker.stop()
    assert seen == ["w2"]


TASKS = """create table tasks (
    id         integer primary key,
    title      text not null,
    deleted_at integer,
    version    integer not null default 0
) strict"""


@dataclass
class Task:
    id: int
    title: str
    deleted_at: int | None = None
    version: int = 0


async def sp_of(store: tinystore.Store) -> tinystore.Database:
    return await store.database("sp", migrations={"0001_tasks.sql": TASKS})


# contract: SQL-21, SQL-23, SQL-24
async def test_a_second_writer_from_the_old_version_is_refused_and_a_deleted_row_is_gone_from_the_handle(
    store: tinystore.Store,
) -> None:
    sp = await sp_of(store)
    tasks = sp.table("tasks", Task, deleted="deleted_at", version="version")
    await tasks.insert({"id": 1, "title": "first"})
    one = tasks.where(id=1)
    seen = await one.one()
    assert seen is not None
    assert (await one.update({"title": "from a"}, if_version=seen.version)).changes == 1
    with pytest.raises(tinystore.ConflictError) as b:
        await one.update({"title": "from b"}, if_version=seen.version)
    assert str(b.value) == "sql sp: table tasks: the row is at version 1, not 0"
    assert (await one.one()) == Task(1, "from a", None, 1)

    assert (await one.delete()).changes == 1
    assert await tasks.count() == 0
    assert await one.one() is None
    marked = await tasks.with_deleted().where(id=1).one()
    assert marked is not None and marked.version == 2 and isinstance(marked.deleted_at, int)
    assert (await one.restore()).changes == 1
    restored = await one.one()
    assert restored is not None and restored.version == 3
    assert await sp.scalar(int, "select count(*) from tasks") == 1


# contract: SQL-21, SQL-22
async def test_every_call_of_a_handle_with_a_deleted_column_passes_the_marked_rows_by_unless_asked(
    store: tinystore.Store,
) -> None:
    sp = await sp_of(store)
    tasks = sp.table("tasks", Task, deleted="deleted_at")
    await tasks.insert([Task(1, "a"), Task(2, "b"), Task(3, "c")])
    assert (await tasks.where(id=2).delete()).changes == 1
    assert (await tasks.where(id=2).delete()).changes == 0
    by_id = tasks.order_by("id")
    assert [row.title for row in await by_id.all()] == ["a", "c"]
    assert [row.title for row in (await by_id.list(limit=10)).items] == ["a", "c"]
    assert [row.title async for row in by_id.each()] == ["a", "c"]
    assert (await tasks.where("id > ?", 0).update(title="x")).changes == 2
    assert (await tasks.where(id=2).update(title="x")).changes == 0
    assert [row.title for row in await tasks.deleted_only().all()] == ["b"]
    assert await tasks.with_deleted().count() == 3

    with pytest.raises(tinystore.InvalidError, match="sql sp: table tasks: a purge deletes for good"):
        await tasks.where("id > ?", 0).purge()
    assert (await tasks.deleted_only().where("id > ?", 0).purge()).changes == 1
    await tasks.where(id=3).delete()
    assert (await tasks.with_deleted().where("id > ?", 0).purge()).changes == 2
    with pytest.raises(tinystore.InvalidError):
        sp.table("tasks", Task).with_deleted()


# contract: SQL-21, SQL-24
async def test_an_insert_starts_a_row_at_version_0_and_a_marked_row_keeps_its_key_from_an_insert(
    store: tinystore.Store,
) -> None:
    sp = await sp_of(store)
    tasks = sp.table("tasks", Task, deleted="deleted_at", version="version")
    assert (await tasks.insert(Task(1, "a", None, 7))).version == 0
    upserted = await tasks.upsert(Task(2, "b", None, 5), conflict="id", update=["title"])
    assert upserted == Task(2, "b", None, 0)
    await tasks.where(id=1).delete()
    with pytest.raises(tinystore.ConflictError):
        await tasks.insert(Task(1, "again"))
    back = await tasks.upsert(Task(1, "again"), conflict="id", update=["title"])
    assert back is not None and back.title == "again" and back.deleted_at is None


# contract: SQL-23, SQL-24
async def test_an_upsert_onto_a_marked_row_brings_it_back_and_an_if_version_writes_every_row_or_none(
    store: tinystore.Store,
) -> None:
    sp = await sp_of(store)
    tasks = sp.table("tasks", Task, deleted="deleted_at", version="version")
    await tasks.insert([Task(1, "a"), Task(2, "b")])
    await tasks.where(id=1).delete()
    back = await tasks.upsert({"id": 1, "title": "back"}, conflict="id", update=["title"])
    assert back == Task(1, "back", None, 2)
    with pytest.raises(tinystore.InvalidError):
        await tasks.upsert({"id": 1, "version": 5}, conflict="id", update=["version"])
    with pytest.raises(tinystore.InvalidError):
        await tasks.where(id=1).update(version=9)

    both = tasks.where(id=[1, 2])
    with pytest.raises(tinystore.ConflictError, match="the row is at version 2, not 0"):
        await both.update(title="z", if_version=0)
    assert (await tasks.where(id=2).one()) == Task(2, "b", None, 0)
    await tasks.where(id=2).update(title="b2")
    await tasks.where(id=2).update(title="b3")
    assert (await both.update(title="z", if_version=2)).changes == 2
    assert (await tasks.where(id=9).update(title="z", if_version=0)).changes == 0
    with pytest.raises(tinystore.InvalidError):
        await sp.table("tasks", Task).where(id=1).update(title="z", if_version=3)

    async def inside(tx: tinystore.SqlTx) -> None:
        one = tx.table("tasks", Task, deleted="deleted_at", version="version").where(id=1)
        assert (await one.update(title="in tx", if_version=3)).changes == 1
        with pytest.raises(tinystore.ConflictError):
            await one.delete(if_version=3)
        assert (await one.delete(if_version=4)).changes == 1

    await sp.tx(inside)
    marked = await tasks.deleted_only().where(id=1).one()
    assert marked is not None and marked.title == "in tx"


# contract: SQL-25
@pytest.mark.skipif(not SERVED, reason="tinystore is not built here")
async def test_a_tables_delete_and_a_mirrors_gone_mark_with_the_stores_clock_in_the_unit_their_column_names() -> None:
    at = datetime(2026, 11, 27, 9, 0, 0, 750_000, tzinfo=UTC)
    seconds = int(at.timestamp())
    millis = seconds * 1000 + 750
    day = 86_400
    async with open_temp(private=True, clock=at) as store:
        db = await store.database(
            "uni",
            migrations={
                "0001_works.sql": "create table works (id text primary key, grade text, gone_at integer);"
                "create table tasks (id integer primary key, title text, deleted_at integer)"
            },
        )
        works = db.mirror("works", key=["id"], gone=sql.Mark("gone_at", unit="s"))
        await works.replace({}, [{"id": "a", "grade": "4"}, {"id": "b", "grade": "5"}])
        await works.replace({}, [{"id": "a", "grade": "4"}])
        assert await db.scalar(int, "select gone_at from works where id = 'b'") == seconds

        tasks = db.table("tasks", deleted=sql.Mark("deleted_at", unit="s"))
        await tasks.insert([{"id": 1, "title": "draft"}, {"id": 2, "title": "plan"}, {"id": 3, "title": "notes"}])
        await store.clock.advance("1d")
        await tasks.where(id=1).delete()
        assert await db.scalar(int, "select deleted_at from tasks where id = 1") == seconds + day
        await db.table("tasks", deleted="deleted_at").where(id=2).delete()
        assert await db.scalar(int, "select deleted_at from tasks where id = 2") == millis + day * 1000

        async def inside(tx: tinystore.SqlTx) -> None:
            await tx.table("tasks", deleted=sql.Mark("deleted_at", unit="s")).where(id=3).delete()

        await db.tx(inside)
        assert await db.scalar(int, "select deleted_at from tasks where id = 3") == seconds + day
        # a purge asked in seconds finds the marks kept in seconds, and not the one in milliseconds
        purged = await tasks.deleted_only().where("deleted_at <= ?", seconds + day).purge()
        assert purged.changes == 2
        assert await db.scalar(int, "select count(*) from tasks") == 1

        minutes = cast("Any", "min")
        with pytest.raises(tinystore.InvalidError, match="a table's deleted option: a unit 'min'"):
            db.table("tasks", deleted=sql.Mark("deleted_at", unit=minutes))
        with pytest.raises(tinystore.InvalidError, match="a mirror's gone option: a unit 'min'"):
            db.mirror("works", key=["id"], gone=sql.Mark("gone_at", unit=minutes))


PAST = """create table tasks (
    id         integer primary key,
    title      text not null,
    done       integer not null default 0,
    updated_by text,
    deleted_at integer,
    version    integer not null default 0
) strict;
create table tasks_history (
    id         integer not null,
    title      text not null,
    done       integer not null,
    updated_by text,
    deleted_at integer,
    version    integer not null,
    changed_at integer not null,
    primary key (id, version)
) strict;
create table grades (
    student text not null,
    course  integer not null,
    mark    integer not null,
    version integer not null default 0,
    primary key (course, student)
) strict;
create table grades_history (
    student    text not null,
    course     integer not null,
    mark       integer not null,
    version    integer not null,
    changed_at integer not null,
    primary key (course, student, version)
) strict"""


@dataclass
class Versioned:
    id: int
    title: str
    done: bool = False
    updated_by: str | None = None
    deleted_at: datetime | None = None
    version: int = 0


async def past_of(store: tinystore.Store) -> tinystore.Database:
    return await store.database("past", migrations={"0001_past.sql": PAST})


def versions(past: list[tinystore.Past[Versioned]]) -> list[tuple[int, str]]:
    """The versions a history gave, the newest first: each its number and its title."""
    return [(each.row.version, each.row.title) for each in past]


# contract: SQL-29
async def test_every_edit_of_a_handle_keeps_the_row_as_it_was_as_the_table_reads_one_and_when(
    store: tinystore.Store,
) -> None:
    db = await past_of(store)
    history = sql.History("tasks_history")
    tasks = db.table("tasks", Versioned, deleted="deleted_at", version="version", history=history)
    await tasks.insert(Versioned(1, "v0"))
    assert await tasks.history(1) == []
    one = tasks.where(id=1)
    started = datetime.now(UTC)
    await one.update(title="v1", done=True)
    await one.update(title="v2", if_version=1)
    await one.delete()
    await one.restore()
    back = await tasks.upsert({"id": 1, "title": "v5"}, conflict="id", update=["title"])
    assert back is not None and back.version == 5

    past = await tasks.history(1)
    assert versions(past) == [(4, "v2"), (3, "v2"), (2, "v2"), (1, "v1"), (0, "v0")]
    assert past[4].row == Versioned(1, "v0")
    assert [each.row.done for each in past] == [True, True, True, True, False]
    assert isinstance(past[1].row.deleted_at, datetime) and past[2].row.deleted_at is None
    assert all(abs(each.at - started) < timedelta(minutes=1) for each in past)
    untyped = await db.table("tasks", version="version", history=history).history(1)
    assert "changed_at" not in untyped[0].row and untyped[0].row["done"] == 1

    await db.exec("update tasks set title = 'by hand' where id = 1")
    await db.batch([sql("update tasks set title = 'in a batch' where id = 1")])
    await one.update(title="v8")
    assert versions(await tasks.history(1))[:2] == [(7, "in a batch"), (6, "by hand")]


# contract: SQL-29
async def test_an_edit_that_conflicts_meets_no_row_or_rolls_back_keeps_nothing(store: tinystore.Store) -> None:
    db = await past_of(store)
    history = sql.History("tasks_history")
    tasks = db.table("tasks", Versioned, deleted="deleted_at", version="version", history=history)
    await tasks.insert(Versioned(1, "v0"))
    with pytest.raises(tinystore.ConflictError):
        await tasks.where(id=1).update(title="late", if_version=7)
    assert (await tasks.where(id=2).update(title="no one")).changes == 0

    async def undone(tx: tinystore.SqlTx) -> None:
        inside = tx.table("tasks", Versioned, version="version", history=history)
        await inside.where(id=1).update(title="undone", if_version=0)
        await inside.upsert({"id": 1, "title": "too"}, conflict="id", update=["title"])
        assert versions(await inside.history(1)) == [(1, "undone"), (0, "v0")]
        raise RuntimeError("changed my mind")

    with pytest.raises(RuntimeError, match="changed my mind"):
        await db.tx(undone)
    assert await tasks.history(1) == []

    async def marked(tx: tinystore.SqlTx) -> None:
        inside = tx.table("tasks", Versioned, deleted="deleted_at", version="version", history=history)
        await inside.where(id=1).delete()

    await db.tx(marked)
    assert versions(await tasks.history(1)) == [(0, "v0")]


# contract: SQL-30
async def test_a_history_holds_the_newest_versions_of_each_row_and_a_row_deleted_for_good_takes_its_own(
    store: tinystore.Store,
) -> None:
    db = await past_of(store)
    history = sql.History("tasks_history", keep=3)
    tasks = db.table("tasks", Versioned, deleted="deleted_at", version="version", history=history)
    await tasks.insert([Versioned(1, "v0"), Versioned(2, "v0")])
    for edit in range(1, 6):
        assert (await tasks.where(id=[1, 2]).update(title=f"v{edit}")).changes == 2
    newest = [(4, "v4"), (3, "v3"), (2, "v2")]
    assert versions(await tasks.history(1)) == newest
    assert versions(await tasks.history(2)) == newest

    await tasks.where(id=1).delete()
    assert len(await tasks.history(1)) == 3
    assert (await tasks.deleted_only().where(id=1).purge()).changes == 1
    assert await tasks.history(1) == []
    assert len(await tasks.history(2)) == 3
    unmarked = db.table("tasks", Versioned, version="version", history=history)
    assert (await unmarked.where(id=2).delete()).changes == 1
    assert await tasks.history(2) == []


async def test_the_history_of_a_key_of_several_columns_takes_their_values_in_its_order(
    store: tinystore.Store,
) -> None:
    db = await past_of(store)
    grades = db.table("grades", version="version", history=sql.History("grades_history"))
    await grades.insert({"student": "ada", "course": 7, "mark": 3})
    await grades.where(student="ada").update(mark=5)
    assert [each.row["mark"] for each in await grades.history(7, "ada")] == [3]
    assert await grades.history(8, "ada") == []
    with pytest.raises(tinystore.InvalidError) as short:
        await grades.history(7)
    why = "its key is (course, student), and history was given 1 values"
    assert str(short.value) == f"sql past: table grades: {why}"


# contract: SQL-31
async def test_a_history_that_cannot_hold_its_table_and_an_edit_whose_author_is_unsaid_are_refused(
    store: tinystore.Store,
) -> None:
    db = await past_of(store)
    tasks = db.table("tasks", Versioned, version="version", history=sql.History("tasks_history", by="updated_by"))
    await tasks.insert(Versioned(1, "v0", updated_by="ann"))
    one = tasks.where(id=1)
    tells = "sets updated_by, who makes it: the history tells versions by it"
    with pytest.raises(tinystore.InvalidError) as update:
        await one.update(title="whose?")
    assert str(update.value) == f"sql past: table tasks: an update {tells}"
    with pytest.raises(tinystore.InvalidError) as upsert:
        await tasks.upsert(Versioned(1, "whose?", updated_by="ben"), conflict="id", update=["title"])
    assert str(upsert.value) == f"sql past: table tasks: an upsert {tells}"

    await db.exec("alter table tasks add column priority integer")
    lacks = "table tasks: its history tasks_history has no column priority: add it in a migration"
    with pytest.raises(tinystore.InvalidError, match=lacks):
        await one.update(title="v1", updated_by="ben")
    assert await db.scalar(str, "select title from tasks") == "v0"
    assert await db.scalar(int, "select count(*) from tasks_history") == 0

    with pytest.raises(tinystore.InvalidError, match="open the table with a version column"):
        db.table("tasks", history=sql.History("tasks_history"))
    for keep in (0, -1):
        with pytest.raises(tinystore.InvalidError, match="a history keeps 1 version at least"):
            db.table("tasks", version="version", history=sql.History("tasks_history", keep=keep))
    with pytest.raises(tinystore.InvalidError, match="which names its table"):
        db.table("tasks", version="version", history=cast("Any", "tasks_history"))
    with pytest.raises(tinystore.InvalidError, match="open the table with the history option"):
        await db.table("tasks", version="version").history(1)


# contract: SQL-30, SQL-31
@pytest.mark.parametrize(
    ("ready", "options"),
    [(CORE, {"embedded": True}), (SERVED, {"private": True})],
    ids=["the core in this process", "a private child"],
)
async def test_a_history_merges_one_authors_edits_within_its_span_on_the_stores_clock(
    ready: bool, options: dict[str, Any]
) -> None:
    if not ready:
        pytest.skip("not built here")
    start = datetime(2026, 12, 1, 9, 0, 0, 750_000, tzinfo=UTC)
    async with open_temp(**options, clock=start) as store:
        db = await past_of(store)
        by_author = sql.History("tasks_history", merge="10m", by="updated_by")
        tasks = db.table("tasks", Versioned, deleted="deleted_at", version="version", history=by_author)
        await tasks.insert(Versioned(1, "v0", updated_by="ann"))
        one = tasks.where(id=1)

        async def edit(by: str, title: str) -> None:
            await one.update(title=title, updated_by=by)
            await store.clock.advance("1m")

        async def kept() -> list[tuple[int, str, timedelta]]:
            return [(each.row.version, each.row.title, each.at - start) for each in await tasks.history(1)]

        def after(minutes: int) -> timedelta:
            return timedelta(minutes=minutes)

        for title in ("ann 1", "ann 2", "ann 3"):
            await edit("ann", title)
        assert await kept() == [(0, "v0", after(0))]
        await edit("ben", "ben 1")
        await edit("ben", "ben 2")
        assert await kept() == [(3, "ann 3", after(3)), (0, "v0", after(0))]
        await store.clock.advance("10m")
        await edit("ben", "ben 3")
        assert (await kept())[0] == (5, "ben 2", after(15))
        # a delete names no one, and merges with nothing
        await one.delete()
        assert (await kept())[0] == (6, "ben 3", after(16))

        mark = sql.Mark("deleted_at", unit="s")
        in_seconds = db.table("tasks", version="version", deleted=mark, history=sql.History("tasks_history"))
        await in_seconds.insert({"id": 2, "title": "v0"})
        await in_seconds.where(id=2).update(title="v1")
        second = (start + after(16)).replace(microsecond=0)
        assert await db.scalar(int, "select changed_at from tasks_history where id = 2") == int(second.timestamp())
        assert (await in_seconds.history(2))[0].at == second
