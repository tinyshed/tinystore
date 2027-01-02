"""Every query of testdata/sql/queries.json, built with this SDK's builder from its steps.

The text, the values and what a write keeps in a history, which every SDK's
builder must send alike. A runner that records what it is given stands for a database.
"""

from __future__ import annotations

import json
import math
import re
from pathlib import Path
from typing import TYPE_CHECKING, Any, cast

import pytest

import tinystore
from tinystore import Sql, sql
from tinystore.query import Query, Table, VisibleTable, literal_rows, names_of
from tinystore.sql import Answered, Done

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Awaitable, Callable

    from tinystore.sql import Runner

VECTORS: list[dict[str, Any]] = json.loads(
    (Path(__file__).parents[3] / "testdata" / "sql" / "queries.json").read_text(encoding="utf-8")
)["queries"]


class Recorder:
    """A runner that keeps the last statement it was given and answers nothing."""

    label = "sql vectors"
    asked = None

    def __init__(self) -> None:
        self.last: Sql | None = None

    async def rows(self, statement: Sql, want: str) -> Answered:
        self.last = statement
        return Answered([], [])

    async def exec_piece(self, statement: Sql) -> Done:
        self.last = statement
        return Done(0, 0)

    def each_piece(self, statement: Sql, order: Any = None) -> AsyncIterator[dict[str, Any]] | None:
        return None

    def track(self, table: str, version: str, history: Any) -> None:
        """The vectors are of the statements alone."""

    def ruled(self) -> set[str]:
        return set()

    async def in_tx[R](self, fn: Callable[[Runner], Awaitable[R]]) -> R:
        return await fn(self)

    def live_link(self) -> None:
        return None


def condition_of(given: dict[str, Any]) -> Any:
    if "equal" in given:
        return given["equal"]
    if "sql" in given:
        text, *values = given["sql"]
        return sql(text, *values)
    if "or" in given:
        return sql.or_(*(condition_of(each) for each in given["or"]))
    if "and" in given:
        return sql.and_(*(condition_of(each) for each in given["and"]))
    if "has" in given:
        name, value = given["has"]
        return sql.has(name, value)
    raise AssertionError(f"no condition {given}")


def applied(query: Query[Any], step: dict[str, Any]) -> Query[Any]:
    ((verb, argument),) = step.items()
    match verb:
        case "where":
            return query.where(condition_of(argument))
        case "having":
            return query.having(condition_of(argument))
        case "select":
            return query.select(argument)
        case "join" | "leftJoin":
            table, on = argument
            joined = query.join if verb == "join" else query.left_join
            other = table if isinstance(table, str) else opened(Recorder(), table)
            return joined(other, on if isinstance(on, str) else condition_of(on))
        case "groupBy":
            return query.group_by(*argument)
        case "orderBy":
            column, direction = argument
            return query.order_by(column if isinstance(column, str) else condition_of(column), direction)
        case "withDeleted":
            return query.with_deleted()
        case "deletedOnly":
            return query.deleted_only()
        case "limit":
            return query.limit(argument)
        case "offset":
            return query.offset(argument)
        case "include":
            name, included = argument
            inner: Query[Any] = opened(Recorder(), included)
            for each in included["steps"]:
                inner = applied(inner, each)
            return query.include(name, inner)
        case _:
            raise AssertionError(f"no step {verb}")


def kept(value: Any) -> Any:
    """A value as SQLite keeps it, which is what the vectors say."""
    return int(value) if isinstance(value, bool) else value


def written(pairs: list[list[Any]]) -> dict[str, Any]:
    def made(value: Any) -> Any:
        if isinstance(value, dict) and "sql" in value:
            return condition_of(cast("dict[str, Any]", value))
        return cast("Any", value)

    return {name: made(value) for name, value in pairs}


def upserting(options: dict[str, Any]) -> dict[str, Any]:
    """An upsert's keywords as a vector's options give them: an absent update names none."""
    where = options.get("where")
    return {
        "conflict": options["conflict"],
        "update": options.get("update", []),
        "where": None if where is None else condition_of(where),
    }


def opening(options: dict[str, Any]) -> dict[str, Any]:
    """A table's keywords as a vector's options give them."""
    opened = dict(options)
    if isinstance(opened.get("deleted"), dict):
        opened["deleted"] = sql.Mark(**opened["deleted"])
    if "history" in opened:
        given = dict(opened["history"])
        opened["history"] = sql.History(given.pop("table"), **given)
    return opened


def opened(recorder: Recorder, given: dict[str, Any]) -> Table[Any]:
    """A table as a vector opens it: its rule as it reads for whoever asks, a viewer unless said."""
    options = opening(given.get("options", {}))
    rule = options.pop("visible", None)
    table: Table[Any] = Table(recorder, given["table"], **options)
    if rule is None:
        return table
    ruled = VisibleTable[Any, dict[str, Any]](table, condition_of)
    match given.get("asked"):
        case "nobody":
            return cast("Table[Any]", ruled)
        case "unscoped":
            return ruled.unscoped()
        case _:
            return ruled.for_(rule)


async def sent(vector: dict[str, Any]) -> Sql:
    """What a vector's steps and the call it ends in send."""
    recorder = Recorder()
    table = opened(recorder, vector)
    query: Query[Any] = table
    for step in vector.get("steps", []):
        query = applied(query, step)
    if "update" in vector:
        await query.update(written(vector["update"]))
    elif vector.get("delete"):
        await query.delete()
    elif "insert" in vector:
        await table.insert([dict(row) for row in vector["insert"]])
    elif "upsert" in vector:
        pairs, options = vector["upsert"]
        await table.upsert(dict(pairs), **upserting(options))
    elif "upserts" in vector:
        rows, options = vector["upserts"]
        await table.upsert([dict(pairs) for pairs in rows], **upserting(options))
    elif vector.get("count"):
        await query.count()
    elif vector.get("restore"):
        await query.restore()
    elif vector.get("purge"):
        await query.purge()
    elif "list" in vector:
        await query.list(limit=vector["list"]["limit"])
    if recorder.last is not None:
        return recorder.last
    text, values = query.to_sql()
    return Sql(text, tuple(values))


@pytest.mark.parametrize("vector", VECTORS, ids=[v["name"] for v in VECTORS])
async def test_a_query_vector(vector: dict[str, Any]) -> None:
    if "refused" in vector:
        with pytest.raises(tinystore.InvalidError, match=re.escape(vector["refused"])):
            await sent(vector)
        return
    statement = await sent(vector)
    assert statement.text == vector["text"]
    assert [kept(value) for value in statement.values] == vector["values"]
    history = statement.history
    carried = None if history is None else {name: value for name, value in history.items() if value is not None}
    assert carried == vector.get("history")


def test_a_piece_written_into_another_ends_its_comment_at_a_newline() -> None:
    assert sql("? and b = ?", sql("a = 1 -- why"), 2).text == "a = 1 -- why\n and b = ?"
    assert sql("? and b = 2", sql("a = 1 -- why\n")).text == "a = 1 -- why\n and b = 2"


def test_a_selects_columns_are_named_by_themselves_or_by_their_as() -> None:
    select = 'p.id, "p"."the title", upper(p.status) as status, count(*) AS "n", \'a, b\' as c'
    assert names_of(select, "posts") == ["id", "the title", "status", "n", "c"]
    assert names_of('p.id  AS\n"a ""b""", x\tas y', "posts") == ['a "b"', "y"]
    for unnamed in ("p.id, count(*)", "p.id, o.id", "cast(p.id as text)", "p.title t", "p.*"):
        with pytest.raises(tinystore.InvalidError):
            names_of(unnamed, "posts")


def test_rows_read_back_from_their_literals() -> None:
    text = "(1,'it''s, (odd)',NULL),(-9223372036854775808,X'00FF27',1.5),(2,TX'610062',-9.0e+999)"
    rows = literal_rows(text)
    assert rows[:2] == [[1, "it's, (odd)", None], [-9223372036854775808, bytes([0, 255, 39]), 1.5]]
    assert rows[2][:2] == [2, "a\0b"]
    assert rows[2][2] == -math.inf
    assert literal_rows("") == []
    for broken in ("(1,'open", "(1)(2)", "(X'0g')", "(1,)"):
        with pytest.raises(tinystore.CorruptError):
            literal_rows(broken)


def test_a_condition_never_leaves_a_value_out_and_a_piece_counts_its_marks() -> None:
    table: Table[Any] = Table(Recorder(), "notes")
    with pytest.raises(tinystore.InvalidError):
        sql("select ?, ?", 1)
    with pytest.raises(tinystore.InvalidError):
        sql("where id = :id", 1)
    with pytest.raises(tinystore.InvalidError):
        sql("select ?", [1, 2])
    with pytest.raises(tinystore.InvalidError):
        sql("select ?", float("nan"))
    assert table.where(sql.and_()).to_sql() == ('select * from "notes" where 1', [])
