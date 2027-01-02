"""The application's own SQLite databases, sql/<name>.db, as docs/guides/sql/README.md has them.

The application writes its SQL, or builds it with a table's queries, and the
store owns the file, its connections and its migrations, which every open
applies and checks. A statement leaves as its text and the values of its
``?``s, each as SQLite keeps it::

    db = await store.database("app", migrations=Path(__file__).parent / "migrations")
    mine = await db.all(Note, "select * from notes where author_id = ? order by created_at desc", user_id)
    result = await db.exec("update notes set done = 1 where id = ?", note_id)
"""

from __future__ import annotations

import asyncio
import contextlib
import contextvars
import math
import re
import struct
import sys
import time
import weakref
from collections.abc import Mapping
from dataclasses import KW_ONLY, dataclass, replace
from pathlib import Path
from typing import TYPE_CHECKING, Any, Literal, Protocol, TypedDict, cast, overload

from ._connection import Durability, check_durability, check_name, download, server_knows
from ._handles import BoundStatement, Opener, Place, TakenIn, Via, handle_on, inside, place_of, via_link
from ._openers import Openers
from ._rows import SqlArg, SqlValue, cell_of, check_columns, named_values, reader, row_of, value_reader
from ._session import ConnectionLostError
from ._threads import awaited
from ._time import ms
from ._unawaited import Asked, noted, noting
from ._values import to_json
from ._wire.protocol import (
    Empty,
    Handle,
    SqlBatch,
    SqlBatched,
    SqlColumns,
    SqlDescribed,
    SqlDone,
    SqlDropFork,
    SqlDropped,
    SqlFork,
    SqlLogDrop,
    SqlLogOpen,
    SqlMirror,
    SqlOpen,
    SqlQuery,
    SqlReader,
    SqlRowChanges,
    SqlRows,
    SqlStatement,
    SqlTableFollow,
    SqlTableUnfollow,
    SqlTrack,
    SqlTxAnswer,
    SqlTxCall,
    SqlTxOpen,
    SqlUndo,
    SqlUndoable,
    SqlUndoId,
    SqlUndone,
    methods,
)
from .channels import Channel, TxChannel, sent_through
from .errors import InvalidError, error_of, mistake
from .jobs import Adding, Queue, adding_in
from .logs import Log, LogLink, TableChanges, TxLog, keep_of
from .records import Appending, Events, TxEvents, appending_in, events_open
from .search import Fields, Hybrid, KeyboardLayout, TableIndex, Vectors, drop_index, index_open
from .undo import Preview, RowChange, Undone, row_change_of, undone_of

if TYPE_CHECKING:
    import os
    from collections.abc import AsyncGenerator, AsyncIterator, Awaitable, Callable, Iterable, Sequence

    from ._connection import Connection, Idempotence, Link
    from ._handles import Home
    from ._live import Live, LiveLink
    from ._session import Stream
    from ._time import Duration
    from .blobs import Files, Slot, TxSlot
    from .jobs import TxQueue, Worker
    from .kv import Bucket
    from .mirror import Mirror, TxMirror
    from .once import Once, TxOnce
    from .query import Table, VisibleTable
    from .sync.sql import SqlTx as SyncSqlTx


@dataclass(frozen=True, slots=True)
class Sql:
    """A piece of SQL and the values of its ``?``s, which are always values and never SQL.

    ``sql`` makes one; a call, a batch and a table's query take it.
    """

    text: str
    values: tuple[SqlArg, ...] = ()
    bare: bool = False
    """whether it stands beside others in an and or an or without parentheses: one column's comparison"""
    now: Unit | None = None
    """the unit of the store's time that the first ? takes, before values: what a table's delete marks with"""
    history: Keeping | None = None
    """what a write of a table's handle keeps of the rows it changes, on a handle with a history"""


type Unit = Literal["s", "ms"]
"""What a mark's number counts since 1970: seconds, as SQLite's ``unixepoch()`` gives them, or milliseconds."""


@dataclass(frozen=True, slots=True)
class Mark:
    """A column that marks a row with when it was marked, by the store's clock, and the unit it keeps that time in.

    ``sql.Mark("deleted_at", unit="s")``: a column's name alone keeps milliseconds.
    """

    column: str
    unit: Unit = "ms"


@dataclass(frozen=True, slots=True)
class History:
    """Where a table's handle keeps the past versions of its rows, and how many.

    ``sql.History("tasks_history", keep=50, merge="10m", by="updated_by")``.
    """

    table: str
    """the table a migration made for them: every column of the table it is the history of, ``changed_at``, an
    integer, and the primary key of that table with its version column last"""
    _: KW_ONLY
    keep: int | None = None
    """the past versions kept of a row, the newest ones; every one unless said"""
    merge: Duration | None = None
    """edits this soon after a row's newest past version add none of their own, so that a person who saves every
    few seconds leaves one version and not fifty: with ``by``, only while the same one edits"""
    by: str | None = None
    """the table's column that names who made a version: an update and an upsert must set it, since one that
    forgot would pass for the one before"""


class Keeping(TypedDict):
    """What the server keeps of the rows a write changes: each as it was, in the write's own savepoint.

    The names are the tables' and columns' own, unquoted; ``merge`` is
    milliseconds, None for a write that merges with none before it, and
    ``unit`` what ``changed_at`` counts in, the table's mark's.
    """

    table: str
    history: str
    version: str
    keep: int | None
    merge: int | None
    by: str | None
    unit: Unit


def mark_of(given: str | Mark | None, what: str) -> Mark | None:
    """A mark from a column's name or a Mark: an empty column, or a unit other than s and ms, is InvalidError."""
    if given is None:
        return None
    mark = Mark(given) if isinstance(given, str) else given
    if not isinstance(mark, Mark) or not isinstance(mark.column, str) or not mark.column:  # pyright: ignore[reportUnnecessaryIsInstance]
        raise InvalidError(f"{what} is a column's name, or a Mark")
    if mark.unit not in ("s", "ms"):
        raise InvalidError(f"{what}: a unit {mark.unit!r}: a mark's time is 's' or 'ms'")
    return mark


def _stamped(piece: Sql, knows_now: bool) -> dict[str, Any]:
    """A statement's text and values as they leave, and the store's time for its first ?.

    The server reads that time from its clock, a test's clock among them; a
    server older than 0.13.1 reads no ``now``, so it gets this process's. A
    history leaves whatever the server's release: an older one refuses the
    write, where one sent without it would lose the old rows unsaid.
    """
    if piece.now is None or knows_now:
        return {"text": piece.text, "values": list(piece.values), "now": piece.now, "history": piece.history}
    now = time.time_ns() // (1_000_000_000 if piece.now == "s" else 1_000_000)
    return {"text": piece.text, "values": [now, *piece.values], "history": piece.history}


Condition = Sql | Mapping[str, Any]
"""A condition: equal values by column, or a piece of SQL."""


class Template(Protocol):
    """A t-string of Python 3.14, ``t"... {value}"``: its text in strings, and its values in interpolations."""

    @property
    def strings(self) -> tuple[str, ...]: ...

    @property
    def interpolations(self) -> tuple[Any, ...]: ...


type Statement = str | Sql | Template
"""A statement as a call takes it: text, then the values of its ?s; a piece from sql; or a t-string."""


class Embeddable(Protocol):
    """Something that writes itself as SQL inside another piece: a table's query."""

    def _embedded(self) -> Sql: ...


def _is_template(value: object) -> bool:
    """Whether a value is a t-string of Python 3.14, its text in strings and its values in interpolations."""
    return hasattr(value, "strings") and hasattr(value, "interpolations")


def grouped(text: str) -> bool:
    """Whether text is one group in parentheses, or a bare 0 or 1, which may stand beside others as it is."""
    if not text.startswith("(") or not text.endswith(")"):
        return text in ("0", "1")
    # A parenthesis inside quotes or a comment counts for nothing: ('(') or ('x') is two groups, not one.
    depth = 0
    at = 0
    while at < len(text):
        c = text[at]
        if c in "'\"`":
            at = _closing(text, at, c) + 1
            continue
        if text.startswith("--", at):
            at = text.find("\n", at)
            if at < 0:
                break
            at += 1
            continue
        if text.startswith("/*", at):
            at = text.find("*/", at + 2)
            if at < 0:
                break
            at += 2
            continue
        if c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
        if depth == 0 and at < len(text) - 1:
            return False
        at += 1
    return depth == 0


_WORD = re.compile(r"[A-Za-z_][A-Za-z0-9_$]*")


def stands_alone(text: str) -> bool:
    """Whether a piece keeps its meaning beside others in an and or an or.

    One group, or text with no and or or of its own outside quotes, comments
    and parentheses, which would bind with its neighbours'.
    """
    if grouped(text):
        return True
    depth = 0
    at = 0
    while at < len(text):
        c = text[at]
        if c in "'\"`":
            at = _closing(text, at, c)
        elif text.startswith("--", at):
            at = text.find("\n", at)
            if at < 0:
                break
        elif text.startswith("/*", at):
            at = text.find("*/", at + 2)
            if at < 0:
                break
            at += 1
        elif c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
        elif depth == 0 and c.isascii() and c.isalpha() and (at == 0 or not _word_char(text[at - 1])):
            word = _WORD.match(text, at)
            assert word is not None
            if word[0].lower() in ("and", "or"):
                return False
            at += len(word[0]) - 1
        at += 1
    return True


def _word_char(c: str) -> bool:
    return c.isascii() and (c.isalnum() or c in "_$")


def checked(piece: Sql) -> Sql:
    """A piece as a query takes it.

    What the query writes after a piece, an and, a ), a desc or a where, must
    stay SQL: a piece that ends inside a -- comment gets the newline that ends
    it, and one that ends inside a /* comment, which only a */ ends, is refused.
    """
    comment = _comment_at_end(piece.text)
    if comment == "block":
        why = "a piece of SQL ends inside a /* comment, which would hide what the query writes after it"
        raise InvalidError(f"{why}: {piece.text}")
    return replace(piece, text=piece.text + "\n") if comment == "line" else piece


def _ended(text: str) -> str:
    """Text written into another piece, a -- comment at its end ended by a newline."""
    return text + "\n" if _comment_at_end(text) == "line" else text


def _comment_at_end(text: str) -> Literal["line", "block"] | None:
    """The comment text ends inside, outside quotes and brackets, if it ends inside one: a = 1 -- why."""
    at = 0
    while at < len(text):
        c = text[at]
        if c in "'\"`":
            at = _closing(text, at, c)
        elif c == "[":
            at = text.find("]", at + 1)
            if at < 0:
                return None
        elif text.startswith("--", at):
            at = text.find("\n", at)
            if at < 0:
                return "line"
        elif text.startswith("/*", at):
            at = text.find("*/", at + 2)
            if at < 0:
                return "block"
            at += 1
        at += 1
    return None


def joined_with(pieces: Sequence[Sql], joiner: str) -> Sql:
    """Pieces joined with and or or, each in parentheses unless it may stand as it is."""
    several = len(pieces) > 1
    text = f" {joiner} ".join(
        f"({each.text})" if several and not each.bare and not stands_alone(each.text) else each.text for each in pieces
    )
    return Sql(text, tuple(value for each in pieces for value in each.values))


def _closing(text: str, at: int, quote: str) -> int:
    """The index of the quote that ends a quoted run starting at at, a doubled quote inside it kept."""
    following = at + 1
    while following < len(text):
        if text[following] == quote:
            if following + 1 < len(text) and text[following + 1] == quote:
                following += 2
                continue
            return following
        following += 1
    return len(text)


@dataclass(frozen=True, slots=True)
class Placeholders:
    positional: int
    named: list[str]
    numbered: bool


def placeholders(text: str) -> Placeholders:
    """What a text's placeholders are, counted outside quotes and comments."""
    positional = 0
    numbered = False
    named: list[str] = []
    at = 0
    while at < len(text):
        c = text[at]
        following = text[at + 1] if at + 1 < len(text) else ""
        if c in "'\"`":
            at = _closing(text, at, c)
        elif c == "[":
            at = text.find("]", at + 1)
            if at < 0:
                break
        elif c == "-" and following == "-":
            at = text.find("\n", at)
            if at < 0:
                break
        elif c == "/" and following == "*":
            at = text.find("*/", at + 2)
            if at < 0:
                break
            at += 1
        elif c == "?":
            if following.isdigit():
                numbered = True
            else:
                positional += 1
        elif c in ":@$" and (following.isalpha() or following == "_"):
            word = _WORD.match(text, at + 1)
            assert word is not None
            if word[0] not in named:
                named.append(word[0])
            at += len(word[0])
        at += 1
    return Placeholders(positional, named, numbered)


def _piece(text: str, values: Sequence[Any]) -> Sql:
    """A piece of SQL from text and the values of its ?s; a piece or a query in a ?'s place is written in."""
    counted = placeholders(text)
    if counted.named or counted.numbered:
        raise InvalidError(f"a piece of SQL takes its values at ? alone: {text}")
    if counted.positional != len(values):
        raise mistake(
            "sql/placeholders", f"{counted.positional} placeholders and {len(values)} values: each ? takes one value"
        )
    if not any(isinstance(value, Sql) or _embeddable(value) for value in values):
        return Sql(text, tuple(cell_of(value, f"value {at + 1}") for at, value in enumerate(values)))
    written = _split_at_placeholders(text, counted.positional)
    result = written[0]
    out: list[SqlArg] = []
    for at, value in enumerate(values):
        inner = value if isinstance(value, Sql) else value._embedded() if _embeddable(value) else None
        if inner is None:
            result += "?"
            out.append(cell_of(value, f"value {at + 1}"))
        else:
            result += _ended(inner.text)
            out.extend(inner.values)
        result += written[at + 1]
    return Sql(result, tuple(out))


def _split_at_placeholders(text: str, count: int) -> list[str]:
    """Text cut at its ?s outside quotes and comments, count + 1 parts."""
    parts: list[str] = []
    start = 0
    at = 0
    while at < len(text):
        c = text[at]
        following = text[at + 1] if at + 1 < len(text) else ""
        if c in "'\"`":
            at = _closing(text, at, c)
        elif c == "[":
            at = max(text.find("]", at + 1), at)
        elif c == "-" and following == "-":
            end = text.find("\n", at)
            at = len(text) if end < 0 else end
        elif c == "/" and following == "*":
            end = text.find("*/", at + 2)
            at = len(text) if end < 0 else end + 1
        elif c == "?":
            parts.append(text[start:at])
            start = at + 1
        at += 1
    parts.append(text[start:])
    assert len(parts) == count + 1
    return parts


def _embeddable(value: object) -> bool:
    return callable(getattr(value, "_embedded", None))


def _template_piece(template: Any) -> Sql:
    """A t-string's text with a ? where each value was, a piece or a query written in its place."""
    strings: Sequence[str] = template.strings
    interpolations: Sequence[Any] = template.interpolations
    text = strings[0]
    out: list[SqlArg] = []
    for at, interpolation in enumerate(interpolations):
        value = interpolation.value
        if isinstance(value, Sql):
            text += _ended(value.text)
            out.extend(value.values)
        elif _embeddable(value):
            inner = value._embedded()
            text += inner.text
            out.extend(inner.values)
        else:
            text += "?"
            out.append(cell_of(value, f"value {at + 1}"))
        text += strings[at + 1]
    return Sql(text, tuple(out))


def ident_of(name: str) -> str:
    """A name as SQL quotes it: "u"."created_at", each part on its own."""
    if not isinstance(name, str) or not name or "\0" in name:  # pyright: ignore[reportUnnecessaryIsInstance]
        raise InvalidError(f"the name {name!r}: a name is text without NUL")
    return ".".join('"' + part.replace('"', '""') + '"' for part in name.split("."))


def _equal(name: str, value: Any) -> Sql:
    column = ident_of(name)
    if value is None:
        return Sql(f"{column} is null", (), True)
    if isinstance(value, list | tuple | set | frozenset):
        listed = sql.list(cast("Iterable[Any]", value))
        return Sql(f"{column} in {listed.text}", listed.values, True)
    return Sql(f"{column} = ?", (cell_of(value, name),), True)


def condition_of(condition: Condition | str) -> Sql:
    """A condition as a piece of SQL: equal values written in the order of their columns' names."""
    if isinstance(condition, Sql):
        return condition
    if isinstance(condition, str):
        return _piece(condition, ())
    if not isinstance(condition, Mapping):  # pyright: ignore[reportUnnecessaryIsInstance]
        raise InvalidError(f"a condition is a dict of equal values or a piece of SQL, not a {type(condition).__name__}")
    pieces = [_equal(name, condition[name]) for name in sorted(condition)]
    if len(pieces) == 1:
        return pieces[0]
    return _group(pieces, "and", "1")


def _group(conditions: Sequence[Condition], joiner: str, empty: str) -> Sql:
    pieces = [checked(condition_of(each)) for each in conditions]
    if not pieces:
        return Sql(empty)
    joined = joined_with(pieces, joiner)
    return Sql(f"({joined.text})", joined.values)


def _listed(value: Any) -> Any:
    """A list's item as JSON keeps it: a time as its milliseconds, bytes refused."""
    if value is None or isinstance(value, bool | int | float | str):
        return value
    if isinstance(value, bytes | bytearray):
        raise InvalidError("a list for in (...) holds text, numbers, booleans and None")
    return cell_of(value, "a list's item")


class SqlMaker:
    """``sql("total >= ?", minimum)``: a piece of SQL, and the helpers a query's conditions are made of."""

    Mark = Mark
    """``sql.Mark("deleted_at", unit="s")``: a table's deleted column or a mirror's gone, and its unit"""
    History = History
    """``sql.History("tasks_history", keep=50)``: where a table keeps its rows' past versions, and how many"""

    def __call__(self, text: str | Any, /, *values: Any) -> Sql:
        """A piece of SQL from text and the values of its ``?``s, or from a t-string of Python 3.14."""
        if _is_template(text):
            if values:
                raise InvalidError("a t-string carries its values: pass it alone")
            return _template_piece(text)
        if not isinstance(text, str):
            raise InvalidError(f"a piece of SQL is text, not a {type(text).__name__}")
        return _piece(text, values)

    def or_(self, *conditions: Condition) -> Sql:
        """Conditions joined with or, in parentheses; an empty or finds nothing."""
        return _group(conditions, "or", "0")

    def and_(self, *conditions: Condition) -> Sql:
        """Conditions joined with and, in parentheses; an empty and finds everything."""
        return _group(conditions, "and", "1")

    def list(self, values: Iterable[Any]) -> Sql:
        """A list for in (...), as one value SQLite reads with json_each: any length, the same statement."""
        return Sql("(select value from json_each(?))", (to_json([_listed(value) for value in values]),))

    def json(self, value: Any) -> Sql:
        """A value kept as its JSON."""
        return Sql("?", (to_json(value),))

    def ident(self, name: str) -> Sql:
        """A name, quoted, never SQL: a column a request chooses."""
        return Sql(ident_of(name))

    def has(self, name: str, value: Any) -> Sql:
        """A JSON list in column name holding value."""
        return Sql(
            f"exists (select 1 from json_each({ident_of(name)}) where value = ?)", (cell_of(value, f"{name}'s value"),)
        )


sql = SqlMaker()


def statement_of(first: str | Sql | Any, values: Sequence[Any]) -> Sql:
    """A statement as a piece of SQL, in whichever way it was given.

    Text and the values of its ``?``s, text and one dict of ``:name`` values, a
    piece from ``sql``, or a t-string.
    """
    if isinstance(first, Sql):
        if values:
            raise InvalidError("a piece of SQL carries its values: pass it alone")
        return first
    if _is_template(first) or not isinstance(first, str):
        return sql(first, *values)
    if len(values) == 1 and isinstance(values[0], Mapping):
        counted = placeholders(first)
        if counted.positional or counted.numbered:
            raise InvalidError("named values and ? in one statement: give the values one way")
        return Sql(first, tuple(named_values(cast("Mapping[str, Any]", values[0]), counted.named)))
    return _piece(first, values)


_WRITES = re.compile(r"\b(insert|update|delete|replace|returning|create|drop|alter|vacuum|reindex|analyze)\b", re.I)


def _may_write(text: str) -> bool:
    """Whether a statement may write, which says whether a lost connection may send it again."""
    return _WRITES.search(text) is not None


@dataclass(frozen=True, slots=True)
class Done:
    """What a write changed: the rows, and SQLite's rowid of the row it inserted, 0 when none."""

    changes: int
    last_insert_rowid: int


@dataclass(frozen=True, slots=True)
class Column:
    """A column a statement answers."""

    name: str
    """its name as the statement's rows name it"""
    type: str | None = None
    """the type its table declares for it, as SQLite keeps it, ``INTEGER`` or ``varchar(80)``; None for an expression"""
    nullable: bool | None = None
    """whether a row may hold None there: False where none can, True where the table's column takes it or the
    statement may make it, as a left join that finds no row does, and None where the statement does not tell"""
    table: str | None = None
    """the table whose own column it is, through any view or subquery; None for an expression"""
    column: str | None = None
    """the column of that table, whatever the statement calls it"""


def _done_of(done: Mapping[str, Any]) -> Done:
    return Done(done.get("changes", 0), done.get("last_insert_rowid", 0))


@dataclass(frozen=True, slots=True)
class Answered:
    """What one query answered: its columns, and its rows' values."""

    columns: list[str]
    rows: list[list[SqlValue]]


def _joined(parts: Iterable[bytes]) -> Answered:
    answered = Answered([], [])
    for body in parts:
        part = SqlRows.decode(body)
        if not answered.columns:
            answered.columns.extend(part.get("columns", []))
        answered.rows.extend(part.get("rows", []))
    return answered


_LITTLE = sys.byteorder == "little"


def _columns_of(parts: Iterable[bytes]) -> dict[str, list[SqlValue]]:
    """A statement's rows by their columns, from the parts of its answer."""
    names: list[str] = []
    columns: list[list[SqlValue]] = []
    for body in parts:
        part = SqlColumns.decode(body)
        for index, held in enumerate(part.get("columns", [])):
            if len(columns) <= index:
                names.append(held.get("name", ""))
                columns.append([])
            into = columns[index]
            if "reals" in held:
                # SQLite keeps no NaN: the store writes one where a row holds NULL
                into.extend(None if math.isnan(real) else real for real in _numbers(held["reals"], "d"))
            elif "integers" in held:
                nulls: bytes | None = held.get("nulls")
                integers = _numbers(held["integers"], "q")
                into.extend(
                    None if nulls is not None and nulls[row >> 3] >> (row & 7) & 1 else integer
                    for row, integer in enumerate(integers)
                )
            else:
                into.extend(held.get("values", []))
    check_columns(names)
    return dict(zip(names, columns, strict=True))


def _numbers(packed: bytes, code: str) -> tuple[Any, ...]:
    """A column's eight-byte numbers, little-endian, as the store packs them."""
    if len(packed) % 8:
        raise InvalidError(f"a column of {len(packed)} bytes, which holds no whole number of values")
    return struct.unpack(f"<{len(packed) // 8}{code}", packed)


Want = Literal["all", "one", "scalar"]


class Runner(Protocol):
    """What reads and writes a database: the database itself, or a transaction of it."""

    @property
    def label(self) -> str: ...

    @property
    def asked(self) -> Asked | None:
        """The calls a transaction's function made; None for a database itself."""
        ...

    async def rows(self, statement: Sql, want: Want) -> Answered: ...

    async def exec_piece(self, statement: Sql) -> Done: ...

    def each_piece(
        self, statement: Sql, order: list[Ordered] | None = None
    ) -> AsyncIterator[dict[str, SqlValue]] | None: ...

    def track(self, table: str, version: str, history: Keeping | None) -> None: ...

    def ruled(self) -> set[str]:
        """The tables a handle gave a rule of who sees their rows: a join that names one alone is refused."""
        ...

    async def in_tx[R](self, fn: Callable[[Runner], Awaitable[R]]) -> R:
        """Runs fn in a transaction: one of its own, or the one this is."""
        ...

    def live_link(self) -> LiveLink | None:
        """What a live query asks through; None in a transaction, which it would outlive."""
        ...


class Ordered(TypedDict):
    """A column a walk's rows are ordered by, as the rows name it."""

    column: str
    descending: bool


async def _all(runner: Runner, of: Any, statement: Sql) -> list[Any]:
    answered = await runner.rows(statement, "all")
    check_columns(answered.columns)
    read = reader(of)
    return [read(row_of(answered.columns, values)) for values in answered.rows]


async def _one(runner: Runner, of: Any, statement: Sql) -> Any:
    answered = await runner.rows(statement, "one")
    check_columns(answered.columns)
    if not answered.rows:
        return None
    return reader(of)(row_of(answered.columns, answered.rows[0]))


async def _scalar(runner: Runner, of: Any, statement: Sql) -> Any:
    answered = await runner.rows(statement, "scalar")
    value = answered.rows[0][0] if answered.rows and answered.rows[0] else None
    return value_reader(of)(value)


def _split(first: Any, rest: tuple[Any, ...]) -> tuple[Any, Any, tuple[Any, ...]]:
    """A call's type, when it gives one first, its statement and the statement's values."""
    if isinstance(first, str | Sql) or _is_template(first):
        return None, first, rest
    if not rest:
        raise InvalidError("a call gives its statement, after the row's type when it gives one")
    return first, rest[0], rest[1:]


@dataclass
class _Running:
    """A transaction whose function is running."""

    database: _DatabaseFile
    ended: bool = False
    """set once the function returned or raised: what it left running is outside the transaction"""


_running: contextvars.ContextVar[tuple[_Running, ...]] = contextvars.ContextVar("tinystore db tx", default=())


def inside_database_tx() -> bool:
    """Whether the caller runs inside the function of a database's transaction."""
    return any(not each.ended for each in _running.get())


type Migrations = str | os.PathLike[str] | Mapping[str, str]
"""A database's migrations: a directory of .sql files named 0001_notes.sql, or the files themselves by name."""


async def _migration_files(given: Migrations) -> list[dict[str, str]]:
    if isinstance(given, Mapping):
        return [{"name": name, "sql": given[name]} for name in sorted(given)]
    directory = Path(given)

    def read() -> list[dict[str, str]]:
        files = sorted(path for path in directory.iterdir() if path.is_file() and path.suffix == ".sql")
        return [{"name": path.name, "sql": path.read_text(encoding="utf-8")} for path in files]

    return await asyncio.to_thread(read)


async def open_database(
    link: Link,
    workers: set[Worker],
    name: str,
    migrations: Migrations | None,
    durability: Durability | None,
    backup: bool = True,
    migration_copies: int = 0,
) -> Database:
    """Opens a database by its name, its migrations applied and checked before it returns."""
    check_name(name, "database")
    check_durability(durability, f"sql {name}")
    files = None if migrations is None else await _migration_files(migrations)
    if migration_copies < 0:
        raise InvalidError(f"sql {name}: migration_copies {migration_copies}: a count, 0 or more")
    opener = SqlOpen.encode(
        name=name,
        migrations=files,
        durability=durability,
        backup=None if backup else False,
        # left out for none, which an older server takes too
        migration_copies=migration_copies or None,
    )
    db = Database(link, workers, name, opener)
    await link.run("read", db._file.handle)  # pyright: ignore[reportPrivateUsage]
    return db


@noted
class Statements:
    """What reads a statement's rows: a database, several read together, or a transaction."""

    def __init__(self, runner: Runner) -> None:
        self._runner = runner

    @overload
    async def all[T](self, of: type[T], statement: Statement, /, *values: Any) -> list[T]: ...
    @overload
    async def all(self, statement: Statement, /, *values: Any) -> list[dict[str, Any]]: ...
    async def all(self, first: Any, /, *rest: Any) -> list[Any]:
        """Every row a statement gives: ``await db.all(Note, "select * from notes where author_id = ?", user_id)``."""
        of, statement, values = _split(first, rest)
        return await _all(self._runner, of, statement_of(statement, values))

    @overload
    async def one[T](self, of: type[T], statement: Statement, /, *values: Any) -> T | None: ...
    @overload
    async def one(self, statement: Statement, /, *values: Any) -> dict[str, Any] | None: ...
    async def one(self, first: Any, /, *rest: Any) -> Any:
        """The one row a statement gives, or None; two are InvalidError, and a write that gave them rolls back."""
        of, statement, values = _split(first, rest)
        return await _one(self._runner, of, statement_of(statement, values))

    @overload
    async def scalar[T](self, of: type[T], statement: Statement, /, *values: Any) -> T: ...
    @overload
    async def scalar(self, statement: Statement, /, *values: Any) -> Any: ...
    async def scalar(self, first: Any, /, *rest: Any) -> Any:
        """The one value of the one row a statement gives, as count(*) does; None as SQL answers it."""
        of, statement, values = _split(first, rest)
        return await _scalar(self._runner, of, statement_of(statement, values))


class Reading(Statements):
    """What a database and several read together read outside a transaction alone."""

    def __init__(self, file: _DatabaseFile) -> None:
        Statements.__init__(self, file)
        self._file = file

    async def describe(self, statement: Statement, /, *values: Any) -> list[Column]:
        """The columns a statement answers, in its order, whether or not it answers a row.

        The server compiles it and runs nothing: the values of its ``?``s are
        not read and may be left out. A statement that writes is InvalidError.

            columns = await db.describe("select id, title from notes where author_id = ?")
            # [Column(name='id', type='TEXT', nullable=False, table='notes', column='id'), …]
        """
        # text alone is described as it is, its ?s without values
        is_text = isinstance(statement, str) and not values and not _is_template(statement)
        piece = Sql(cast("str", statement), ()) if is_text else statement_of(statement, values)

        def body(handle: int) -> bytes:
            return SqlStatement.encode(handle=handle, text=piece.text, values=list(piece.values))

        described = SqlDescribed.decode(await self._file.ask("a read", "sql.describe", body, "read"))
        return [
            Column(
                column.get("name", ""),
                column.get("declared"),
                column.get("nullable"),
                column.get("table"),
                column.get("column"),
            )
            for column in described.get("columns", [])
        ]

    async def columns(self, statement: Statement, /, *values: Any) -> dict[str, list[Any]]:
        """What ``all`` gives, by its columns: a list a column, by the column's name.

        For rows by the thousand, a chart's points: they come faster, and
        nobody turns rows into columns after.
        """
        piece = statement_of(statement, values)

        def body(handle: int) -> bytes:
            return SqlStatement.encode(handle=handle, text=piece.text, values=list(piece.values))

        return _columns_of(await self._file.answered(piece, methods["sql.columns"], body))

    @overload
    def each[T](self, of: type[T], statement: Statement, /, *values: Any) -> AsyncIterator[T]: ...
    @overload
    def each(self, statement: Statement, /, *values: Any) -> AsyncIterator[dict[str, Any]]: ...
    def each(self, first: Any, /, *rest: Any) -> AsyncIterator[Any]:
        """The rows a statement gives, one at a time as their parts arrive.

        An export holds a part, not every row, however many there are. The
        server reads them a part at a time from one snapshot, which lasts five
        seconds at most: a walk that takes longer fails ``limit``, and is read
        a page at a time with a table's ``list``, or ordered by its key with a
        table's ``each``, which reads on past it.
        """
        of, statement, values = _split(first, rest)
        piece = statement_of(statement, values)
        read = reader(of)

        async def rows() -> AsyncIterator[Any]:
            async for row in self._file.each_piece(piece):
                yield read(row)

        return rows()


@noted
class Writing(Statements):
    """What a database and its transaction both write by: a statement, or a table's calls."""

    @overload
    def table[T](
        self,
        name: str,
        of: type[T],
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
    ) -> Table[T]: ...
    @overload
    def table[T, W](
        self,
        name: str,
        of: type[T],
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
        visible: Callable[[W], Condition],
    ) -> VisibleTable[T, W]: ...
    @overload
    def table(
        self,
        name: str,
        of: None = None,
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
    ) -> Table[dict[str, Any]]: ...
    @overload
    def table[W](
        self,
        name: str,
        of: None = None,
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
        visible: Callable[[W], Condition],
    ) -> VisibleTable[dict[str, Any], W]: ...
    def table(
        self,
        name: str,
        of: Any = None,
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
        visible: Callable[[Any], Condition] | None = None,
    ) -> Table[Any] | VisibleTable[Any, Any]:
        """A table of the database, typed where it opens: its rows' inserts and upserts, and queries.

        It costs nothing until its first call; open each once, in the module
        that owns it: ``notes = db.table("notes", Note)``. ``deleted`` and
        ``version`` name the columns that mark a deleted row and count a row's
        versions: ``db.table("tasks", Task, deleted="deleted_at", version="version")``.
        A delete marks with the store's clock, in milliseconds, or seconds
        with ``deleted=sql.Mark("deleted_at", unit="s")``. ``history`` keeps
        each row as it was before an edit of the handle changed it, in a table
        beside this one: ``history=sql.History("tasks_history", keep=50)``.

        ``visible`` is a rule of who sees which rows, a condition written for
        who asks. The table then reads and writes nothing until it is told who
        does, ``pages.for_(viewer)``, or that nobody in particular does,
        ``pages.unscoped()``: see ``VisibleTable``.
        """
        from .query import Table, VisibleTable

        table = Table[Any](self._runner, name, of, deleted=deleted, version=version, history=history)
        return table if visible is None else VisibleTable(table, visible)

    async def exec(self, statement: Statement, /, *values: Any) -> Done:
        """Runs a write once it is durable; writes from many callers share a commit, each failing alone."""
        return await self._runner.exec_piece(statement_of(statement, values))


class _DatabaseFile:
    """A database's file as the SDK's modules reach it: what ``Database`` and every handle kept in the file stand on."""

    asked = None

    def __init__(self, link: Link, name: str, opener: Opener, open_method: int | None = None) -> None:
        self.name = name
        self._open_method = methods["sql.open"] if open_method is None else open_method
        self.label = f"sql {name}"
        self.link = link
        self._opener = opener
        self._guests: dict[tuple[int, bytes], tuple[int, Opener]] = {}
        """the buckets and queues kept in the file, by their open: a transaction opens them first"""
        self._tracked: dict[str, dict[str, Any]] = {}
        """what the database's tables declared, each once"""
        self._ruled: set[str] = set()
        """the tables a handle gave a rule of who sees their rows"""
        self._told: weakref.WeakKeyDictionary[Connection, int] = weakref.WeakKeyDictionary()
        """how many of them each connection was told of"""

    async def handle(self, connection: Connection) -> int:
        handle = await handle_on(connection, self._open_method, self._opener)
        count = len(self._tracked)
        if self._told.get(connection, 0) < count and server_knows(connection, "track"):
            tables = list(self._tracked.values())
            await connection.session.call(methods["sql.track"], SqlTrack.encode(handle=handle, tables=tables))
            self._told[connection] = count
        return handle

    def track(self, table: str, version: str, history: Keeping | None) -> None:
        """Keeps what a table's handle declares, which the next call tells the store.

        It then stands for every write of the table, whoever makes it.
        """
        self._tracked[repr((table, version, history))] = {"table": table, "version": version, "history": history}

    def ruled(self) -> set[str]:
        return self._ruled

    def keep(self, method: int, body: bytes, make: Callable[[Connection], Awaitable[bytes]]) -> Opener:
        kept = self._guests.get((method, body))
        if kept is not None:
            return kept[1]
        self._guests[(method, body)] = (method, make)
        return make

    def via(self, what: str) -> Via:
        return _GuardedVia(self, what, via_link(self.link))

    def refuse_around(self, what: str) -> None:
        """Refuses a call made around the database's transaction from inside its function.

        It would wait for the writer the transaction holds until the store
        rolled the transaction back, and then commit alone.
        """
        if any(each.database is self and not each.ended for each in _running.get()):
            raise mistake(
                "tx/bypassed",
                f"{self.label}: {what}: made around the database's transaction from inside it, where it would "
                "wait for the writer the transaction holds",
            )

    def live_link(self) -> LiveLink:
        from ._live import LiveLink

        return LiveLink(self, self.link)

    async def ask(
        self, what: str, method: str, body: Callable[[int], bytes], idempotence: Idempotence = "write"
    ) -> bytes:
        """Makes a call on the database, refused as ``what`` from inside its own transaction."""
        self.refuse_around(what)

        async def attempt(connection: Connection) -> bytes:
            return await connection.session.call(methods[method], body(await self.handle(connection)))

        return await self.link.run(idempotence, attempt)

    async def in_tx[R](self, fn: Callable[[Runner], Awaitable[R]]) -> R:
        async with self.transaction() as tx:
            return await fn(tx)

    @contextlib.asynccontextmanager
    async def transaction(self, *, preview: bool = False) -> AsyncGenerator[_TxCalls]:
        """A transaction for a block: its end commits, unless it is a preview, and an exception rolls back."""
        self.refuse_around("a preview" if preview else "a transaction")
        connection = await self.link.connection()
        handle = await self.handle(connection)
        guests = await self._open_guests(connection)
        # left out of a transaction, which a server before 0.16 runs still
        opened = SqlTxOpen.encode(handle=handle, preview=preview or None)
        stream = await connection.session.open(methods["sql.tx"], opened, False)
        await stream.next()
        tx = _TxCalls(stream, self, connection, guests)
        inside = _Running(self)
        token = _running.set((*_running.get(), inside))
        try:
            yield tx
            tx.asked.refuse_unawaited(self.label)
        except BaseException:
            inside.ended = tx.ended = True
            with contextlib.suppress(Exception):
                await tx.end(False)
            raise
        finally:
            inside.ended = tx.ended = True
            _running.reset(token)
        await tx.end(not preview)

    async def _open_guests(self, connection: Connection) -> dict[int, BaseException | None]:
        """Opens on connection the buckets and queues kept in the file, before a transaction holds its writer.

        A first open writes the file, and would wait for the writer the
        transaction holds. One that fails is told when the transaction takes
        it in.
        """
        kept = list(self._guests.values())
        settled = await asyncio.gather(
            *(handle_on(connection, method, opener) for method, opener in kept), return_exceptions=True
        )
        return {
            id(opener): outcome if isinstance(outcome, BaseException) else None
            for (_, opener), outcome in zip(kept, settled, strict=True)
        }

    async def rows(self, statement: Sql, want: Want) -> Answered:
        def body(handle: int) -> bytes:
            values = list(statement.values)
            return SqlQuery.encode(
                handle=handle, text=statement.text, values=values, want=want, history=statement.history
            )

        return _joined(await self.answered(statement, methods["sql.query"], body))

    async def exec_piece(self, statement: Sql) -> Done:
        self.refuse_around("a write")

        async def attempt(connection: Connection) -> bytes:
            handle = await self.handle(connection)
            body = SqlStatement.encode(handle=handle, **_stamped(statement, server_knows(connection, "now")))
            return await connection.session.call(methods["sql.exec"], body)

        return _done_of(SqlDone.decode(await self.link.run("write", attempt)))

    def each_piece(self, statement: Sql, order: list[Ordered] | None = None) -> AsyncIterator[dict[str, SqlValue]]:
        return self._each(statement, order)

    async def _each(self, statement: Sql, order: list[Ordered] | None = None) -> AsyncIterator[dict[str, SqlValue]]:
        """A statement's rows as the server reads them, a part at a time from one snapshot.

        Ordered by ``order``, a unique column last, the server reads on past
        the snapshot's five seconds after the last row it sent.
        """
        self.refuse_around("a read")
        connection = await self.link.connection()
        handle = await self.handle(connection)
        values = list(statement.values)
        body = SqlQuery.encode(handle=handle, text=statement.text, values=values, want="each", order=order)
        stream = await connection.session.open(methods["sql.query"], body, True)
        unfollow = self.link.follow(stream)
        try:
            head = await stream.next()
            if head.end:
                whole = _joined([head.body])
                check_columns(whole.columns)
                for values in whole.rows:
                    yield row_of(whole.columns, values)
                return
            columns: list[str] = []
            while True:
                event = await stream.next()
                stream.consumed(len(event.body))
                part = _joined([event.body])
                if not columns:
                    columns = part.columns
                    check_columns(columns)
                for values in part.rows:
                    yield row_of(columns, values)
                if event.end:
                    return
        finally:
            stream.cancel()
            unfollow()

    async def answered(self, statement: Sql, method: int, asked: Callable[[int], bytes]) -> list[bytes]:
        """The parts of a statement's answer: a read may be asked again of another connection, a write not."""
        self.refuse_around("a statement")
        idempotence: Idempotence = "write" if _may_write(statement.text) else "read"

        async def attempt(connection: Connection) -> list[bytes]:
            downloaded = await download(connection, method, asked(await self.handle(connection)))
            return [*downloaded.items, downloaded.trailer]

        return await self.link.run(idempotence, attempt)


class _ReadTogether(_DatabaseFile):
    """Several databases as one connection reads them."""

    def __init__(self, link: Link, name: str, opener: Opener, files: list[_DatabaseFile]) -> None:
        super().__init__(link, name, opener, methods["sql.reader"])
        self._files = files

    def refuse_around(self, what: str) -> None:
        """Refuses a read inside a transaction of one of them, whose writes it would not see."""
        for file in self._files:
            file.refuse_around("a read of several databases")


class Database(Reading, Writing, Openers):
    """An application's database: ``await store.database("app", migrations=...)``.

    The verb says what comes back: all the rows, one or none, one value, or
    what a write changed. A write with ``returning`` goes through a read's
    verb and runs on the writer, its rows given once it is durable.
    """

    def __init__(self, link: Link, workers: set[Worker], name: str, opener: Opener) -> None:
        self.name = name
        file = _DatabaseFile(link, name, opener)
        Reading.__init__(self, file)
        Openers.__init__(self, link, workers, file)

    def statement(self, statement: Statement, /, *values: Any) -> BoundStatement:
        """A statement bound to this database, for a stream's where: it keeps a key to its one column's values.

        Nothing runs until a query reads it, once as the query starts, on a reader of this file.

            teachers = db.statement("select id from teachers")
            await events.count(since="1d", where={"userId": teachers})
        """
        piece = statement_of(statement, values)
        return BoundStatement(self._file, piece.text, piece.values)

    def events(self, stream: str, *, keep: Duration | None = None) -> Events:
        """The store's stream of events, opened through this database.

        The same calls and reads as ``store.events(stream)`` gives, the stream
        in records.db where every stream lives. Its appends inside ``db.tx``,
        through ``tx.with_(audit)``, and in ``db.batch``, through
        ``audit.appending``, are kept in this database's file with the rows
        and reach the stream once they commit, before the call returns: an
        event exists exactly when the change it records does::

            audit = db.events("audit")
        """
        opener = self._opener("records.open", lambda database: events_open(stream, keep, database))
        return Events(self._link, stream, opener, self._file)

    @overload
    def search_index[T](
        self,
        name: str,
        of: type[T],
        *,
        table: str,
        key: str | Sequence[str] | None = None,
        fields: Fields,
        filters: Sequence[str] = (),
        typo_tolerance: bool | None = None,
        layouts: Sequence[KeyboardLayout] = (),
        synonyms: Mapping[str, str] | None = None,
        vectors: Vectors | None = None,
        hybrid: Hybrid | None = None,
        rebuild: Literal["automatic", "manual"] | None = None,
    ) -> TableIndex[T]: ...
    @overload
    def search_index(
        self,
        name: str,
        of: None = None,
        *,
        table: str,
        key: str | Sequence[str] | None = None,
        fields: Fields,
        filters: Sequence[str] = (),
        typo_tolerance: bool | None = None,
        layouts: Sequence[KeyboardLayout] = (),
        synonyms: Mapping[str, str] | None = None,
        vectors: Vectors | None = None,
        hybrid: Hybrid | None = None,
        rebuild: Literal["automatic", "manual"] | None = None,
    ) -> TableIndex[dict[str, Any]]: ...
    def search_index(
        self,
        name: str,
        of: Any = None,
        *,
        table: str,
        key: str | Sequence[str] | None = None,
        fields: Fields,
        filters: Sequence[str] = (),
        typo_tolerance: bool | None = None,
        layouts: Sequence[KeyboardLayout] = (),
        synonyms: Mapping[str, str] | None = None,
        vectors: Vectors | None = None,
        hybrid: Hybrid | None = None,
        rebuild: Literal["automatic", "manual"] | None = None,
    ) -> TableIndex[Any]:
        """An index of a table of this database, kept in its file: its rows found again by their words or vectors.

        Each hit's value is its row as ``all`` reads it. The table owns the
        rows and the index follows them: every change of a row, by any
        statement, trigger or migration, reaches it in the commit that makes
        it, and one by a process beside the store within a second::

            articles = db.search_index("articles_search", Article, table="articles", fields={"title": 2, "body": 1})
        """
        settings: dict[str, Any] = {
            "fields": fields,
            "filters": filters,
            "typo_tolerance": typo_tolerance,
            "layouts": layouts,
            "synonyms": synonyms,
            "vectors": vectors,
            "hybrid": hybrid,
            "rebuild": rebuild,
            "table": table,
            "key": key,
        }
        opener = self._opener("search.open", lambda database: index_open(name, **settings, database=database))
        return TableIndex(self._link, self._file.via(f"index {name}"), name, opener, of)

    async def drop_search_index(self, name: str) -> bool:
        """Drops a table's index this database keeps, its triggers off the table; says whether there was one."""
        return await drop_index(self._link, name, self._file.handle)

    @overload
    def live[T](self, of: type[T], statement: Statement, /, *values: Any) -> Live[T]: ...
    @overload
    def live(self, statement: Statement, /, *values: Any) -> Live[dict[str, Any]]: ...
    def live(self, first: Any, /, *rest: Any) -> Live[Any]:
        """A query whose answer can be asked about later: its ``read`` gives the rows with a tag.

        ``is_current`` says whether a tag's answer stands, and ``changes``
        waits for what changes of it, whoever wrote.

            tree = db.live(Page, "select id, title from pages where space = ? order by id", space)
            seen = await tree.read()
        """
        from ._live import Live, rows_as

        of, statement, values = _split(first, rest)
        return Live(self._file.live_link(), statement_of(statement, values), rows_as(of))

    @overload
    def log[T](self, name: str, of: type[T], *, keep: Duration | None = None) -> Log[T]: ...
    @overload
    def log(self, name: str, of: None = None, *, keep: Duration | None = None) -> Log[Any]: ...
    def log(self, name: str, of: Any = None, *, keep: Duration | None = None) -> Log[Any]:
        """A log of values by key kept in this database's file.

        Entries are appended and never changed, each key numbers its own 1, 2,
        3 … with no hole, and a reader follows one from any number on. Inside
        ``db.tx`` an append commits with the rows, through
        ``tx.with_(edits)``. A value is kept as JSON, and bytes as they are.
        ``keep`` is how long the log keeps an entry, for ever until an open
        says::

            edits = db.log("edits", Edit, keep="30d")
            seq = await edits.append(page_id, edit)
            async for e in edits.tail(page_id, after=seq):
                show(e)
        """
        kept = keep_of(keep)

        opener = self._opener(
            "sql.log.open", lambda database: SqlLogOpen.encode(handle=database or 0, log=name, keep=kept)
        )
        return Log(LogLink(self._file, self._link, "a log"), name, opener, of)

    async def drop_log(self, name: str) -> bool:
        """Drops the log ``name`` with every entry of it; says whether there was one."""
        return await self._dropped("sql.log.drop", lambda handle: SqlLogDrop.encode(handle=handle, log=name))

    def changes(self, table: str, *, keep: Duration | None = None) -> TableChanges:
        """Every row written of a table from the first read of this on, kept.

        What happened to it and its primary key, in the order of the commits,
        by any statement, batch, trigger, cascade or process. It puts three
        triggers on the table, which stay until ``drop_changes``::

            orders = db.changes("orders", keep="7d")
            async for change in orders.tail(after=cursor):
                ...  # change.seq, change.op, change.key
        """
        kept = keep_of(keep)

        async def make(connection: Connection) -> bytes:
            return SqlTableFollow.encode(handle=await self._file.handle(connection), table=table, keep=kept)

        return TableChanges(LogLink(self._file, self._link, "a table's changes"), table, make)

    async def drop_changes(self, table: str) -> bool:
        """Takes the triggers of ``changes`` off a table and forgets its changes; says whether there were any."""
        return await self._dropped(
            "sql.table.unfollow", lambda handle: SqlTableUnfollow.encode(handle=handle, table=table)
        )

    async def _dropped(self, method: str, body: Callable[[int], bytes]) -> bool:
        return SqlDropped.decode(await self._file.ask("a drop", method, body)).get("dropped", False)

    @overload
    def mirror[T](
        self,
        table: str,
        of: type[T],
        *,
        key: Sequence[str],
        gone: str | Mark | None = None,
        change_on: Sequence[str] | None = None,
    ) -> Mirror[T]: ...
    @overload
    def mirror(
        self,
        table: str,
        of: None = None,
        *,
        key: Sequence[str],
        gone: str | Mark | None = None,
        change_on: Sequence[str] | None = None,
    ) -> Mirror[dict[str, Any]]: ...
    def mirror(
        self,
        table: str,
        of: Any = None,
        *,
        key: Sequence[str],
        gone: str | Mark | None = None,
        change_on: Sequence[str] | None = None,
    ) -> Mirror[Any]:
        """A table that mirrors another system: its ``replace`` and ``upsert`` answer what was added, changed and gone.

        ``key`` names a row at the source, and a unique index or the table's
        primary key covers it; ``gone`` marks what the source dropped with the
        store's clock instead of deleting it, in unix milliseconds or seconds
        with ``sql.Mark("gone_at", unit="s")``; ``change_on`` names the columns
        whose change makes a row changed, every column the rows carry but the
        key's when not given.

            works = db.mirror("works", Work, key=["course_id", "id"], gone=sql.Mark("gone_at", unit="s"))
        """
        from .mirror import Mirror

        mark = mark_of(gone, "a mirror's gone option")

        async def call(method: str, asked: dict[str, Any]) -> list[bytes]:
            self._file.refuse_around(f"mirror {table}")

            async def attempt(connection: Connection) -> list[bytes]:
                body = SqlMirror.encode(handle=await self._file.handle(connection), **asked)
                downloaded = await download(connection, methods[method], body)
                return [*downloaded.items, downloaded.trailer]

            return await self._link.run("write" if method == "sql.mirror" else "read", attempt)

        # a run is its connection's: every call of it goes on the one it began on, never again on another
        async def begin(body: Callable[[int], bytes]) -> tuple[int, Connection]:
            self._file.refuse_around(f"mirror {table}")
            connection = await self._link.connection()
            begun = await connection.session.call(methods["sql.begin"], body(await self._file.handle(connection)))
            return Handle.decode(begun).get("handle", 0), connection

        options = (list(key), mark, None if change_on is None else list(change_on))
        return Mirror(self._file, table, of, options, (call, begin))

    async def batch(self, writes: Sequence[Sql | Adding | Appending]) -> list[Done]:
        """Writes known before they run, written as one: all of them or none, in a shared commit.

        A write is a statement, a job's add of a queue opened from the
        database, ``queue.adding``, which commits with the rows and changed 1
        job, or 0 when its id was taken, or an event's append of a stream
        opened from it, ``audit.appending``, which reaches the stream before
        the batch returns. The answer says what each did, in their order.

            await db.batch([sql("update notes set body = ? where id = ?", body, id), indexing.adding(Index(id))])
        """
        parts: list[dict[str, Any] | Callable[[Connection], Awaitable[dict[str, Any]]]] = []
        for each in writes:
            if isinstance(each, Sql):
                parts.append({"text": each.text, "values": list(each.values)})
            elif isinstance(each, Adding):
                parts.append(adding_in(each, self._file))
            elif isinstance(each, Appending):  # pyright: ignore[reportUnnecessaryIsInstance]
                parts.append(appending_in(each, self._file))
            else:
                raise InvalidError("a batch takes pieces of SQL, sql(...), a queue's adding and a stream's appending")
        self._file.refuse_around("a batch")

        async def attempt(connection: Connection) -> bytes:
            statements = [await part(connection) if callable(part) else part for part in parts]
            body = SqlBatch.encode(handle=await self._file.handle(connection), statements=statements)
            return await connection.session.call(methods["sql.batch"], body)

        answered = await self._link.run("write", attempt)
        return [_done_of(done) for done in SqlBatched.decode(answered).get("done", [])]

    @overload
    async def tx[R](self, fn: Callable[[SqlTx], Awaitable[R]]) -> R: ...
    @overload
    async def tx[R](self, fn: Callable[[SyncSqlTx], R]) -> R: ...
    async def tx(self, fn: Callable[[Any], Any]) -> Any:
        """Runs fn in a transaction that holds the writer, for writes that depend on what its reads found.

        Returning commits, an exception rolls back. It runs once, five seconds
        at most, past which the store rolls it back; inside it, call nothing
        that waits on the world. A plain function runs in a thread, its tx
        that of ``tinystore.sync``, whose calls it makes without await.
        """
        run = awaited(fn, f"{self._file.label}: a transaction's function")
        async with self._transaction() as tx:
            return await run(tx)

    @overload
    async def preview[R](self, fn: Callable[[SqlTx], Awaitable[R]]) -> Preview[R]: ...
    @overload
    async def preview[R](self, fn: Callable[[SyncSqlTx], R]) -> Preview[R]: ...
    async def preview(self, fn: Callable[[Any], Any]) -> Preview[Any]:
        """Runs fn as a transaction, says every row it changed, by whatever statement, and rolls it back.

        What a large update or an import would do, before anybody lets it.
        Messages, jobs and events of handles in it never leave. What a virtual
        table keeps, and a change of the schema, run and are not among the
        changes::

            preview = await db.preview(lambda tx: tx.exec("update tasks set status = 'done' where list = ?", 4))
            # preview.changes[0]: RowChange("tasks", 3, "update", {"status": "open"}, {"status": "done"})
        """
        run = awaited(fn, f"{self._file.label}: a preview's function")
        async with self._file.transaction(preview=True) as tx:
            value = await run(SqlTx(tx))
            tx.asked.refuse_unawaited(self._file.label)
            return Preview(value, await tx.changed())

    async def undo(self, undo: str, *, if_unchanged: bool = False) -> Undone:
        """Takes back what the transaction that gave ``undo`` changed, and only that, in a transaction of its own.

        A column goes back if it still holds what the transaction left there, a
        row it inserted goes if nobody touched it, and one it deleted comes
        back. What others changed since stays, and ``skipped`` says which::

            back = await db.undo(undo)
            # Undone(undone=11, skipped=[Skipped("tasks", 3, ["status"])], redo="9f86…")

        ``if_unchanged`` takes back all of it or none: ConflictError, and
        nothing changed, when anything was changed since. A second undo of one
        id changes nothing and has no ``redo``; an id whose time ran out is
        NotFoundError.
        """
        answer = await self._file.ask(
            "an undo", "sql.undo", lambda handle: SqlUndo.encode(handle=handle, undo=undo, if_unchanged=if_unchanged)
        )
        return undone_of(SqlUndone.decode(answer))

    async def fork(
        self, name: str, *, ttl: Duration | None = None, backup: bool = False, run_jobs: bool = False
    ) -> Database:
        """Copies this database whole, as it stands at one moment, and opens the copy under ``name``.

        A name the store holds is ConflictError. It is for trying something on
        real data and throwing it away: what is written to either after that,
        the other does not see::

            trial = await db.fork("app-trial", ttl="2h")
            await trial.exec("delete from orders where paid = 0")
            await trial.drop()

        It is a full copy, made while the database is read and written as
        before: at once on a disk that shares blocks between files, and else
        as long as writing the database once takes. All that lives in the file comes along, its buckets, answers
        of ``once``, files, logs and tables' indexes. There is no merge: to
        keep what was tried, run the same statements on the database.

        ``ttl`` is how long the fork is kept: once it is over the store
        removes it within a minute, in use or not; without it the fork stays
        until ``drop``. Backups take it only with ``backup=True``. Its queues'
        workers take no job unless ``run_jobs=True``: the jobs were copied,
        and run in the database they were added to as well. After a restart
        it is ``store.database(name, backup=False)``.
        """
        check_name(name, "database")
        kept = None if ttl is None else ms(ttl)

        def body(handle: int) -> bytes:
            return SqlFork.encode(handle=handle, name=name, ttl=kept, backup=backup, run_jobs=run_jobs)

        await self._file.ask("a fork", "sql.fork", body)
        # on another connection it is opened again, and not made
        opener = SqlOpen.encode(name=name, backup=None if backup else False, fork=True)
        return Database(self._link, self._workers, name, opener)

    async def drop(self) -> None:
        """Removes this fork at once, its files with it.

        Every handle of it is ClosedError from then on, and the database it
        was made of is as it was. A database that is no fork is InvalidError,
        and stays.
        """
        await self._file.ask("a drop", "sql.fork.drop", lambda handle: SqlDropFork.encode(handle=handle))

    @contextlib.asynccontextmanager
    async def _transaction(self) -> AsyncGenerator[SqlTx]:
        """A transaction for a block, as ``tinystore.sync`` has them: its end commits, and an exception rolls back."""
        async with self._file.transaction() as tx:
            yield SqlTx(tx)


class _GuardedVia:
    """The link's calls of a handle kept in a database's file, refused from inside its own transaction."""

    def __init__(self, database: _DatabaseFile, what: str, link: Via) -> None:
        self._database = database
        self._what = what
        self._link = link

    async def call(
        self,
        open_method: int,
        opener: Opener,
        method: int,
        body: Callable[[int], bytes],
        idempotence: Idempotence,
    ) -> bytes:
        self._database.refuse_around(self._what)
        return await self._link.call(open_method, opener, method, body, idempotence)


class _TxVia:
    """A handle's calls inside a database's transaction, on its stream."""

    def __init__(self, tx: _TxCalls, connection: Connection) -> None:
        self._tx = tx
        self._connection = connection

    async def call(
        self,
        open_method: int,
        opener: Opener,
        method: int,
        body: Callable[[int], bytes],
        idempotence: Idempotence,
    ) -> bytes:
        handle = await handle_on(self._connection, open_method, opener)
        return await self._tx.nested(method, body(handle))


class _TxCalls:
    """A transaction under way: its calls, one at a time on its stream, which every handle taken into it stands on."""

    def __init__(
        self, stream: Stream, database: _DatabaseFile, connection: Connection, guests: dict[int, BaseException | None]
    ) -> None:
        self._stream = stream
        self.database = database
        self._guests = guests
        self.via = _TxVia(self, connection)
        self._turn = asyncio.Lock()
        self._knows_parts = server_knows(connection, "parts")
        self._knows_now = server_knows(connection, "now")
        agreed = connection.session.agreed
        # the server may hold back half a stream's credit before it grants it again
        self._most_sent = 0 if agreed is None else min(agreed.max_body, agreed.stream_credit) // 2 - 64
        self.label = database.label
        self.asked = Asked()
        """the calls the transaction's function made"""
        self.ended = False
        """set once the function returned or raised: no call goes after it"""

    def track(self, table: str, version: str, history: Keeping | None) -> None:
        self.database.track(table, version, history)

    def ruled(self) -> set[str]:
        return self.database.ruled()

    async def rows(self, statement: Sql, want: Want) -> Answered:
        answer = await self._call(statement, want)
        rows = answer.get("rows", {})
        return Answered(list(rows.get("columns", [])), list(rows.get("rows", [])))

    async def exec_piece(self, statement: Sql) -> Done:
        return _done_of((await self._call(statement, "exec")).get("done", {}))

    def each_piece(self, statement: Sql, order: list[Ordered] | None = None) -> None:
        return None

    async def in_tx[R](self, fn: Callable[[Runner], Awaitable[R]]) -> R:
        return await fn(self)

    def live_link(self) -> None:
        return None

    async def end(self, commit: bool) -> None:
        """Sends the last call, commit or roll back, and waits for the store's word.

        A commit that left and lost its connection before the answer may have
        committed: its outcome is unknown. One lost before it left was rolled
        back by the store, and is the loss itself.
        """
        async with self._turn:
            await self._stream.send(SqlTxCall.encode(commit=commit), True)
            try:
                await self._stream.next()
            except ConnectionLostError as err:
                if not commit:
                    raise
                raise mistake(
                    "store/outcome-unknown", f"{self.label}: the transaction's commit left with no answer: {err}"
                ) from err

    def take_in(self, place: Place) -> None:
        """Refuses a handle kept elsewhere, and one made after the transaction began.

        The first's writes would not commit with the rows, and the second's
        first open would wait for the writer the transaction holds.
        """
        self.belongs(place.home, place.what)
        if id(place.opener) not in self._guests:
            raise mistake("tx/new-handle", f"{self.label}: {place.what}: made after the transaction began")
        failed = self._guests[id(place.opener)]
        if failed is not None:
            raise failed

    def belongs(self, home: Home | Runner | None, what: str) -> None:
        if home is not self.database:
            kept = "the store" if home is None else home.label
            raise mistake("tx/other-file", f"{what}: kept in {kept}, outside this transaction of {self.label}")

    async def mirrored(self, method: str, asked: dict[str, Any]) -> list[bytes]:
        """A mirror's call in the transaction, a list past one DATA in parts, and the parts of its answer."""
        from .mirror import mirror_in_tx

        async def send(called: int, body: bytes) -> list[bytes]:
            answers = await self._answers(SqlTxCall.encode(want="call", method=called, body=body))
            return [answer.get("body", b"") for answer in answers]

        return await mirror_in_tx(send, self._most_sent, method, asked)

    async def nested(self, method: int, body: bytes) -> bytes:
        """A call of kv or jobs in the transaction: its method and its request, and the method's answer."""
        answer = await self._send(SqlTxCall.encode(want="call", method=method, body=body))
        return answer.get("body", b"")

    async def _call(self, statement: Sql, want: str) -> dict[str, Any]:
        # rows past one answer come in several, from a server that knows parts
        parts = want == "all" and self._knows_parts
        stamped = _stamped(statement, self._knows_now)
        return await self._send(SqlTxCall.encode(**stamped, want=want, parts=parts))

    async def _send(self, body: bytes) -> dict[str, Any]:
        """Sends a call and reads its answer, the rows of every part joined into one."""
        answer, *parts = await self._answers(body)
        for part in parts:
            answer["rows"]["rows"].extend(part.get("rows", {}).get("rows", []))
        return answer

    async def _answers(self, body: bytes) -> list[dict[str, Any]]:
        """Sends a call and reads its answers: one, or as many as it says follow."""
        async with self._turn:
            if self.ended:
                raise mistake("tx/ended", f"{self.label}: a call of a transaction after its function ended")
            await self._stream.send(body, False)
            answers = [await self._answer()]
            while answers[-1].get("more", False):
                answers.append(await self._answer())
        return answers

    async def _answer(self) -> dict[str, Any]:
        event = await self._stream.next()
        self._stream.consumed(len(event.body))
        answer = SqlTxAnswer.decode(event.body)
        failure = answer.get("failure")
        if failure is not None:
            raise error_of(failure.get("code", "internal"), failure.get("message", ""), failure.get("what"))
        return answer

    async def changed(self) -> list[RowChange]:
        """Every row a preview's transaction changed so far, which ``db.preview`` reads."""
        asked = SqlTxCall.encode(want="call", method=methods["sql.preview"], body=Empty.encode())
        answers = await self._answers(asked)
        parts = [SqlRowChanges.decode(answer.get("body", b"")).get("changes", []) for answer in answers]
        return [row_change_of(change) for part in parts for change in part]


@noted
class SqlTx(Writing):
    """A database's transaction, from ``db.tx``.

    Its reads see its writes, and a call that fails leaves it as it was
    before the call. Its calls go one at a time, in order.
    """

    def __init__(self, calls: _TxCalls) -> None:
        super().__init__(calls)
        self._calls = calls
        noting(self, calls.asked, None)

    @overload
    def with_[T](self, handle: Bucket[T]) -> Bucket[T]: ...
    @overload
    def with_[T](self, handle: Once[T]) -> TxOnce[T]: ...
    @overload
    def with_[T](self, handle: Queue[T]) -> TxQueue[T]: ...
    @overload
    def with_[T](self, handle: Channel[T]) -> TxChannel[T]: ...
    @overload
    def with_(self, handle: Files) -> Files: ...
    @overload
    def with_(self, handle: Slot) -> TxSlot: ...
    @overload
    def with_(self, handle: Events) -> TxEvents: ...
    @overload
    def with_[T](self, handle: Log[T]) -> TxLog[T]: ...
    @overload
    def with_[T](self, handle: Mirror[T]) -> TxMirror[T]: ...
    @overload
    def with_[T](self, handle: Table[T]) -> Table[T]: ...
    @overload
    def with_[T, W](self, handle: VisibleTable[T, W]) -> VisibleTable[T, W]: ...
    def with_(
        self,
        handle: Bucket[Any]
        | Once[Any]
        | Queue[Any]
        | Channel[Any]
        | Files
        | Slot
        | Events
        | Log[Any]
        | Mirror[Any]
        | Table[Any]
        | VisibleTable[Any, Any],
    ) -> (
        Bucket[Any]
        | TxOnce[Any]
        | TxQueue[Any]
        | TxChannel[Any]
        | Files
        | TxSlot
        | TxEvents
        | TxLog[Any]
        | TxMirror[Any]
        | Table[Any]
        | VisibleTable[Any, Any]
    ):
        """A handle opened from this database, or a channel, inside the transaction.

        It takes a bucket, once's answers, a queue, files, a slot, events, a
        log, a mirror or a table. A table comes with all it was opened with, its
        deleted column and its rule among them, which ``tx.table`` would have
        to be told again.

        What it writes commits with the rows or not at all, and what it reads
        sees what the transaction wrote; a message is handed over at the
        commit, and an event reaches its stream then.
        """
        calls = self._calls
        if isinstance(handle, TakenIn):
            place = place_of(handle)
            calls.take_in(place)
            return noting(inside(handle, calls.via), calls.asked, place.what)
        if isinstance(handle, Channel):

            async def publish(body: bytes) -> None:
                await calls.nested(methods["channels.publish"], body)

            return noting(sent_through(handle, publish), calls.asked, f"channel {handle.name}")
        from .mirror import Mirror, home_of, mirror_inside
        from .query import Table, VisibleTable, runner_of, table_on

        if isinstance(handle, Mirror):
            calls.belongs(home_of(handle), f"mirror {handle.table}")
            return noting(mirror_inside(handle, calls.mirrored), calls.asked, f"mirror {handle.table}")
        if isinstance(handle, Table | VisibleTable):  # pyright: ignore[reportUnnecessaryIsInstance]
            if runner_of(handle) is not calls:
                calls.belongs(runner_of(handle), f"table {handle.name}")
            return table_on(handle, calls)
        raise InvalidError(
            f"{calls.label}: a transaction takes in a bucket, once's answers, a queue, files, a slot, events, "
            "a log, a mirror or a table opened from its database"
        )

    async def undoable(self, keep: Duration) -> str:
        """Has everything the transaction changes from here on be taken back for as long as ``keep`` says.

        The id it gives is what ``db.undo`` takes. Every statement is seen, a
        batch's, a trigger's and a cascade's among them, in every table of
        rows. Asked twice in a transaction, it gives the same id, kept for the
        longer of the two::

            async def finish(tx: tinystore.SqlTx) -> str:
                undo = await tx.undoable("1h")
                await tx.exec("update tasks set status = 'done' where list = ?", 4)
                return undo
        """
        answer = await self._calls.nested(methods["sql.undoable"], SqlUndoable.encode(keep=ms(keep)))
        return SqlUndoId.decode(answer).get("undo", "")

    async def expect_same(self, tree: Live[Any], tag: str) -> None:
        """Fails ConflictError when a live query's answer is another now than the one ``tag`` is of.

        The tag is one a read or a change of it gave, or one a browser sent
        back. The query runs again here, where nothing can change it before
        the commit, and sees what the transaction wrote so far. Raised out of
        the function, it rolls the transaction back::

            async def remove(tx: tinystore.SqlTx) -> None:
                await tx.expect_same(tree, tag)
                await tx.exec("delete from pages where id = ?", id)
        """
        from ._live import expect_body

        await self._calls.nested(methods["sql.live.expect"], expect_body(tree, tag, self._calls.database))


def open_reader(link: Link, databases: Sequence[Database]) -> DatabaseReader:
    """Opens a reader of databases, each a database of the store the link reaches."""
    joined_name = ", ".join(database.name for database in databases)
    for database in databases:
        if database._link is not link:  # pyright: ignore[reportPrivateUsage]
            raise InvalidError(
                f"sql {joined_name}: a reader reads its own store's databases, and {database.name} is another's"
            )

    files = [database._file for database in databases]  # pyright: ignore[reportPrivateUsage]

    async def opener(connection: Connection) -> bytes:
        return SqlReader.encode(databases=[await file.handle(connection) for file in files])

    return DatabaseReader(_ReadTogether(link, joined_name, opener, files))


class DatabaseReader(Reading):
    """Several databases read by one statement, from ``store.reader``: each by its name as SQL's schema.

    It only reads: a write goes through a database of its own.
    """
