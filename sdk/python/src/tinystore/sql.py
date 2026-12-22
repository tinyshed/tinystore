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
from collections.abc import Mapping
from dataclasses import KW_ONLY, dataclass, replace
from pathlib import Path
from typing import TYPE_CHECKING, Any, Literal, Protocol, TypedDict, cast, overload

from ._connection import Durability, check_durability, check_name, download, of_this_release
from ._handles import BoundStatement, Opener, Via, handle_on, via_link
from ._rows import SqlArg, SqlValue, cell_of, check_columns, named_values, reader, row_of, value_reader
from ._session import ConnectionLostError
from ._values import to_json, values_of
from ._wire.protocol import (
    Handle,
    SqlBatch,
    SqlBatched,
    SqlColumns,
    SqlDescribed,
    SqlDone,
    SqlOpen,
    SqlQuery,
    SqlReader,
    SqlRows,
    SqlStatement,
    SqlTxAnswer,
    SqlTxCall,
    SqlTxOpen,
    methods,
)
from .blobs import S3, Files, FilesOptions, Size, Slot, TxSlot, WhenFull, files_open
from .channels import Channel, TxChannel
from .errors import InvalidError, OutcomeUnknownError, error_of
from .jobs import Adding, Backoff, Concurrency, Dedupe, Gathered, Job, Queue, QueueOptions, Quiet, adding_in, open_queue
from .kv import Bucket, Parts, bucket_open
from .records import Appending, Events, TxEvents, appending_in, events_open
from .search import Fields, Hybrid, KeyboardLayout, TableIndex, Vectors, drop_index, index_open

if TYPE_CHECKING:
    import os
    from collections.abc import AsyncIterator, Awaitable, Callable, Iterable, Sequence

    from ._connection import Connection, Idempotence, Link
    from ._session import Stream
    from ._time import Duration
    from .jobs import Worker
    from .mirror import Mirror
    from .query import Table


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


def _stamped(piece: Sql, of_this_release: bool) -> dict[str, Any]:
    """A statement's text and values as they leave, and the store's time for its first ?.

    The server reads that time from its clock, a test's clock among them; a
    server older than this SDK reads no ``now``, so it gets this process's. A
    history leaves whatever the server's release: an older one refuses the
    write, where one sent without it would lose the old rows unsaid.
    """
    if piece.now is None or of_this_release:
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

    def embedded(self) -> Sql: ...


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
        raise InvalidError(f"{counted.positional} placeholders and {len(values)} values: each ? takes one value")
    if not any(isinstance(value, Sql) or _embeddable(value) for value in values):
        return Sql(text, tuple(cell_of(value, f"value {at + 1}") for at, value in enumerate(values)))
    written = _split_at_placeholders(text, counted.positional)
    result = written[0]
    out: list[SqlArg] = []
    for at, value in enumerate(values):
        inner = value if isinstance(value, Sql) else value.embedded() if _embeddable(value) else None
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
    return callable(getattr(value, "embedded", None))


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
            inner = value.embedded()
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
    """A column a statement answers: its name, and the type its table declares for it.

    The type is SQLite's, ``INTEGER`` or ``varchar(80)``, where the column is
    a table's own, and None for an expression.
    """

    name: str
    type: str | None = None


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

    async def rows(self, statement: Sql, want: Want) -> Answered: ...

    async def exec_piece(self, statement: Sql) -> Done: ...

    def each_piece(
        self, statement: Sql, order: list[Ordered] | None = None
    ) -> AsyncIterator[dict[str, SqlValue]] | None: ...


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

    database: Database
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
) -> Database:
    """Opens a database by its name, its migrations applied and checked before it returns."""
    check_name(name, "database")
    check_durability(durability, f"sql {name}")
    files = None if migrations is None else await _migration_files(migrations)
    opener = SqlOpen.encode(name=name, migrations=files, durability=durability, backup=None if backup else False)
    db = Database(link, workers, name, opener)
    await link.run("read", db.handle)
    return db


class Database:
    """An application's database: ``await store.database("app", migrations=...)``.

    The verb says what comes back: all the rows, one or none, one value, or
    what a write changed. A write with ``returning`` goes through a read's
    verb and runs on the writer, its rows given once it is durable.
    """

    def __init__(
        self, link: Link, workers: set[Worker], name: str, opener: Opener, open_method: int | None = None
    ) -> None:
        self.name = name
        self._open_method = methods["sql.open"] if open_method is None else open_method
        self._label = f"sql {name}"
        self._link = link
        self._workers = workers
        self._opener = opener
        self._guests: dict[tuple[int, bytes], tuple[int, Opener]] = {}
        """the buckets and queues kept in the file, by their open: a transaction opens them first"""

    @property
    def label(self) -> str:
        return self._label

    async def handle(self, connection: Connection) -> int:
        return await handle_on(connection, self._open_method, self._opener)

    def reached_by(self, link: Link) -> bool:
        """Whether the database is one of the store the link reaches."""
        return self._link is link

    def statement(self, statement: Statement, /, *values: Any) -> BoundStatement:
        """A statement bound to this database, for a stream's where: it keeps a key to its one column's values.

        Nothing runs until a query reads it, once as the query starts, on a reader of this file.

            teachers = db.statement("select id from teachers")
            await events.count(since="1d", where={"userId": teachers})
        """
        piece = statement_of(statement, values)
        return BoundStatement(self, piece.text, piece.values)

    def keep(self, method: int, body: bytes, make: Callable[[Connection], Awaitable[bytes]]) -> Opener:
        kept = self._guests.get((method, body))
        if kept is not None:
            return kept[1]
        self._guests[(method, body)] = (method, make)
        return make

    def via(self, what: str) -> Via:
        return _GuardedVia(self, what, via_link(self._link))

    def refuse_around(self, what: str) -> None:
        """Refuses a call made around the database's transaction from inside its function.

        It would wait for the writer the transaction holds until the store
        rolled the transaction back, and then commit alone.
        """
        if any(each.database is self and not each.ended for each in _running.get()):
            raise InvalidError(
                f"{self._label}: {what}: made around the database's transaction from inside it, where it would "
                "wait for the writer the transaction holds: make it through the transaction, as tx.exec or "
                "tx.with_(queue).add"
            )

    @overload
    def bucket[T](
        self,
        name: str,
        of: type[T],
        *,
        ttl: Duration | None = None,
        idle: Duration | None = None,
        encrypted: bool = False,
    ) -> Bucket[T]: ...
    @overload
    def bucket(
        self,
        name: str,
        of: None = None,
        *,
        ttl: Duration | None = None,
        idle: Duration | None = None,
        encrypted: bool = False,
    ) -> Bucket[Any]: ...
    def bucket(
        self,
        name: str,
        of: Any = None,
        *,
        ttl: Duration | None = None,
        idle: Duration | None = None,
        encrypted: bool = False,
    ) -> Bucket[Any]:
        """A bucket of values by key kept in this database's file, beside its tables.

        The same calls as ``store.bucket``'s, and its writes commit with the
        rows in ``db.tx``, through ``tx.with_(bucket)``::

            sessions = db.bucket("sessions", Session, idle="30d")
        """
        body = bucket_open(name, ttl, idle, encrypted, None)

        async def make(connection: Connection) -> bytes:
            return bucket_open(name, ttl, idle, encrypted, await self.handle(connection))

        opener = self.keep(methods["kv.bucket.open"], body, make)
        parts = Parts(self._link, name, opener, "kv.bucket.open", (), values_of(of), self)
        return Bucket(parts, self.via(f"kv bucket {name}"))

    def files(
        self,
        name: str,
        *,
        ttl: Duration | None = None,
        idle: Duration | None = None,
        max_file_size: Size | None = None,
        max_size: Size | None = None,
        when_full: WhenFull | None = None,
        max_folder_size: Size | None = None,
        s3: S3 | None = None,
    ) -> Files:
        """A set of files kept in this database's file, as ``store.files`` keeps one in blobs.db.

        The same calls, and its writes commit with the rows in ``db.tx``,
        through ``tx.with_(files)``. A file's bytes past 16 KiB lie in the
        folder beside the database's file::

            packages = db.files("packages", max_file_size="10MiB")
            pages = cache.files("pages", idle="30d", max_size="512MiB")

        ``max_folder_size`` is the most each folder directly in the set may
        hold, its files and its slots together, for writes through this
        handle: past it a write is LimitError and removes nothing. ``s3``
        keeps the files' bytes in a bucket, their rows here as ever.
        """
        options = FilesOptions(ttl, idle, max_file_size, max_size, when_full, max_folder_size, s3)
        body = files_open(name, options)

        async def make(connection: Connection) -> bytes:
            return files_open(name, options, await self.handle(connection))

        opener = self.keep(methods["blobs.open"], body, make)
        return Files(self._link, name, opener, (), self)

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
        body = events_open(stream, keep)

        async def make(connection: Connection) -> bytes:
            return events_open(stream, keep, await self.handle(connection))

        return Events(self._link, stream, self.keep(methods["records.open"], body, make), self)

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
        body = index_open(name, **settings)

        async def make(connection: Connection) -> bytes:
            return index_open(name, **settings, database=await self.handle(connection))

        opener = self.keep(methods["search.open"], body, make)
        return TableIndex(self._link, self.via(f"index {name}"), name, opener, of)

    async def drop_search_index(self, name: str) -> bool:
        """Drops a table's index this database keeps, its triggers off the table; says whether there was one."""
        return await drop_index(self._link, name, self.handle)

    @overload
    def queue[T](
        self,
        name: str,
        of: type[T],
        *,
        attempts: int | None = None,
        backoff: Backoff | None = None,
        timeout: Duration | None = None,
        concurrency: int | Concurrency | None = None,
        rate: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        max_waiting: int | None = None,
        group_rate: str | None = None,
        quiet: Quiet | None = None,
    ) -> Queue[T]: ...
    @overload
    def queue(
        self,
        name: str,
        of: None = None,
        *,
        attempts: int | None = None,
        backoff: Backoff | None = None,
        timeout: Duration | None = None,
        concurrency: int | Concurrency | None = None,
        rate: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        max_waiting: int | None = None,
        group_rate: str | None = None,
        quiet: Quiet | None = None,
    ) -> Queue[Any]: ...
    def queue(
        self,
        name: str,
        of: Any = None,
        *,
        attempts: int | None = None,
        backoff: Backoff | None = None,
        timeout: Duration | None = None,
        concurrency: int | Concurrency | None = None,
        rate: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        max_waiting: int | None = None,
        group_rate: str | None = None,
        quiet: Quiet | None = None,
    ) -> Queue[Any]:
        """A queue of jobs kept in this database's file, as ``store.queue`` keeps one in jobs.db.

        The same calls and workers, and its jobs commit with the rows in
        ``db.tx``, through ``tx.with_(queue)``. It shares the database's
        writer, which is the point and its cost.
        """
        options = QueueOptions(
            attempts, backoff, timeout, concurrency, rate, dedupe, keep, max_waiting, group_rate, quiet
        )
        return open_queue(self._link, self._workers, name, of, options, self)

    @overload
    async def all[T](self, of: type[T], statement: Statement, /, *values: Any) -> list[T]: ...
    @overload
    async def all(self, statement: Statement, /, *values: Any) -> list[dict[str, Any]]: ...
    async def all(self, first: Any, /, *rest: Any) -> list[Any]:
        """Every row a statement gives: ``await db.all(Note, "select * from notes where author_id = ?", user_id)``."""
        of, statement, values = _split(first, rest)
        return await _all(self, of, statement_of(statement, values))

    @overload
    async def one[T](self, of: type[T], statement: Statement, /, *values: Any) -> T | None: ...
    @overload
    async def one(self, statement: Statement, /, *values: Any) -> dict[str, Any] | None: ...
    async def one(self, first: Any, /, *rest: Any) -> Any:
        """The one row a statement gives, or None; two are InvalidError, and a write that gave them rolls back."""
        of, statement, values = _split(first, rest)
        return await _one(self, of, statement_of(statement, values))

    @overload
    async def scalar[T](self, of: type[T], statement: Statement, /, *values: Any) -> T: ...
    @overload
    async def scalar(self, statement: Statement, /, *values: Any) -> Any: ...
    async def scalar(self, first: Any, /, *rest: Any) -> Any:
        """The one value of the one row a statement gives, as count(*) does; None as SQL answers it."""
        of, statement, values = _split(first, rest)
        return await _scalar(self, of, statement_of(statement, values))

    async def describe(self, statement: Statement, /, *values: Any) -> list[Column]:
        """The columns a statement answers, in its order, whether or not it answers a row.

        The server compiles it and runs nothing: the values of its ``?``s are
        not read and may be left out. A statement that writes is InvalidError.

            columns = await db.describe("select id, title from notes where author_id = ?")
            # [Column(name='id', type='TEXT'), Column(name='title', type='TEXT')]
        """
        self.refuse_around("a read")
        # text alone is described as it is, its ?s without values
        is_text = isinstance(statement, str) and not values and not _is_template(statement)
        piece = Sql(cast("str", statement), ()) if is_text else statement_of(statement, values)

        async def attempt(connection: Connection) -> bytes:
            handle = await self.handle(connection)
            body = SqlStatement.encode(handle=handle, text=piece.text, values=list(piece.values))
            return await connection.session.call(methods["sql.describe"], body)

        described = SqlDescribed.decode(await self._link.run("read", attempt))
        return [Column(column.get("name", ""), column.get("declared")) for column in described.get("columns", [])]

    async def columns(self, statement: Statement, /, *values: Any) -> dict[str, list[Any]]:
        """What ``all`` gives, by its columns: a list a column, by the column's name.

        For rows by the thousand, a chart's points: they come faster, and
        nobody turns rows into columns after.
        """
        piece = statement_of(statement, values)

        def body(handle: int) -> bytes:
            return SqlStatement.encode(handle=handle, text=piece.text, values=list(piece.values))

        return _columns_of(await self._answered(piece, methods["sql.columns"], body))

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
            async for row in self._each(piece):
                yield read(row)

        return rows()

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

        async def call(body: Callable[[int], bytes]) -> bytes:
            self.refuse_around(f"mirror {table}")

            async def attempt(connection: Connection) -> bytes:
                return await connection.session.call(methods["sql.mirror"], body(await self.handle(connection)))

            return await self._link.run("write", attempt)

        # a run is its connection's: every call of it goes on the one it began on, never again on another
        async def begin(body: Callable[[int], bytes]) -> tuple[int, Connection]:
            self.refuse_around(f"mirror {table}")
            connection = await self._link.connection()
            begun = await connection.session.call(methods["sql.begin"], body(await self.handle(connection)))
            return Handle.decode(begun).get("handle", 0), connection

        options = (list(key), mark, None if change_on is None else list(change_on))
        return Mirror(table, of, options, call, begin)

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
    def table(
        self,
        name: str,
        of: None = None,
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
    ) -> Table[dict[str, Any]]: ...
    def table(
        self,
        name: str,
        of: Any = None,
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
    ) -> Table[Any]:
        """A table of the database, typed where it opens: its rows' inserts and upserts, and queries.

        It costs nothing until its first call; open each once, in the module
        that owns it: ``notes = db.table("notes", Note)``. ``deleted`` and
        ``version`` name the columns that mark a deleted row and count a row's
        versions: ``db.table("tasks", Task, deleted="deleted_at", version="version")``.
        A delete marks with the store's clock, in milliseconds, or seconds
        with ``deleted=sql.Mark("deleted_at", unit="s")``. ``history`` keeps
        each row as it was before an edit of the handle changed it, in a table
        beside this one: ``history=sql.History("tasks_history", keep=50)``.
        """
        from .query import Table

        return Table(self, name, of, deleted=deleted, version=version, history=history)

    async def exec(self, statement: Statement, /, *values: Any) -> Done:
        """Runs a write once it is durable; writes from many callers share a commit, each failing alone."""
        return await self.exec_piece(statement_of(statement, values))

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
                parts.append(adding_in(each, self))
            elif isinstance(each, Appending):  # pyright: ignore[reportUnnecessaryIsInstance]
                parts.append(appending_in(each, self))
            else:
                raise InvalidError("a batch takes pieces of SQL, sql(...), a queue's adding and a stream's appending")
        self.refuse_around("a batch")

        async def attempt(connection: Connection) -> bytes:
            statements = [await part(connection) if callable(part) else part for part in parts]
            body = SqlBatch.encode(handle=await self.handle(connection), statements=statements)
            return await connection.session.call(methods["sql.batch"], body)

        answered = await self._link.run("write", attempt)
        return [_done_of(done) for done in SqlBatched.decode(answered).get("done", [])]

    async def tx[R](self, fn: Callable[[SqlTx], Awaitable[R]]) -> R:
        """Runs fn in a transaction that holds the writer, for writes that depend on what its reads found.

        Returning commits, an exception rolls back. It runs once, five seconds
        at most, past which the store rolls it back; inside it, call nothing
        that waits on the world.
        """
        self.refuse_around("a transaction")
        connection = await self._link.connection()
        handle = await self.handle(connection)
        guests = await self._open_guests(connection)
        stream = await connection.session.open(methods["sql.tx"], SqlTxOpen.encode(handle=handle), False)
        await stream.next()
        tx = SqlTx(stream, self, connection, guests)
        inside = _Running(self)
        token = _running.set((*_running.get(), inside))
        try:
            value = await fn(tx)
        except BaseException:
            inside.ended = True
            with contextlib.suppress(Exception):
                await tx.end(False)
            raise
        finally:
            inside.ended = True
            _running.reset(token)
        await tx.end(True)
        return value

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

        return _joined(await self._answered(statement, methods["sql.query"], body))

    async def exec_piece(self, statement: Sql) -> Done:
        self.refuse_around("a write")

        async def attempt(connection: Connection) -> bytes:
            handle = await self.handle(connection)
            body = SqlStatement.encode(handle=handle, **_stamped(statement, of_this_release(connection)))
            return await connection.session.call(methods["sql.exec"], body)

        return _done_of(SqlDone.decode(await self._link.run("write", attempt)))

    def each_piece(
        self, statement: Sql, order: list[Ordered] | None = None
    ) -> AsyncIterator[dict[str, SqlValue]] | None:
        return self._each(statement, order)

    async def _each(self, statement: Sql, order: list[Ordered] | None = None) -> AsyncIterator[dict[str, SqlValue]]:
        """A statement's rows as the server reads them, a part at a time from one snapshot.

        Ordered by ``order``, a unique column last, the server reads on past
        the snapshot's five seconds after the last row it sent.
        """
        self.refuse_around("a read")
        connection = await self._link.connection()
        handle = await self.handle(connection)
        values = list(statement.values)
        body = SqlQuery.encode(handle=handle, text=statement.text, values=values, want="each", order=order)
        stream = await connection.session.open(methods["sql.query"], body, True)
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

    async def _answered(self, statement: Sql, method: int, asked: Callable[[int], bytes]) -> list[bytes]:
        """The parts of a statement's answer: a read may be asked again of another connection, a write not."""
        self.refuse_around("a statement")
        idempotence: Idempotence = "write" if _may_write(statement.text) else "read"

        async def attempt(connection: Connection) -> list[bytes]:
            downloaded = await download(connection, method, asked(await self.handle(connection)))
            return [*downloaded.items, downloaded.trailer]

        return await self._link.run(idempotence, attempt)


class _GuardedVia:
    """The link's calls of a handle kept in a database's file, refused from inside its own transaction."""

    def __init__(self, database: Database, what: str, link: Via) -> None:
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

    def __init__(self, tx: SqlTx, connection: Connection) -> None:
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


class TxQueue[T]:
    """A queue's calls inside a database's transaction, from ``tx.with_(queue)``.

    A job it adds is there only if the transaction commits, and the queue's
    workers find it once it has. A worker, a watch and a page work outside.
    """

    def __init__(self, queue: Queue[T]) -> None:
        self.name = queue.name
        self._queue = queue

    async def add(self, value: T, **options: Any) -> bool:
        """Adds a job unless its id is taken, as queue.add does, with the transaction."""
        return await self._queue.add(value, **options)

    async def set(self, id: str, value: T, **options: Any) -> None:
        await self._queue.set(id, value, **options)

    async def update(self, id: str, value: T, **options: Any) -> bool:
        return await self._queue.update(id, value, **options)

    async def gather(self, id: str, items: T, **options: Any) -> Gathered:
        """Gathers items into the job under id, as queue.gather does, with the transaction."""
        return await self._queue.gather(id, items, **options)

    async def cancel(self, job: Job[T] | str) -> bool:
        return await self._queue.cancel(job)

    async def get(self, id: str) -> Job[T] | None:
        """The job under id as the transaction sees it, its own writes among it."""
        return await self._queue.get(id)


class SqlTx:
    """A database's transaction, from ``db.tx``.

    Its reads see its writes, and a call that fails leaves it as it was
    before the call. Its calls go one at a time, in order.
    """

    def __init__(
        self, stream: Stream, database: Database, connection: Connection, guests: dict[int, BaseException | None]
    ) -> None:
        self._stream = stream
        self._database = database
        self._guests = guests
        self._via = _TxVia(self, connection)
        self._turn = asyncio.Lock()
        # a server of this release sends rows past one answer in several, 0.11 or later,
        # and reads a statement's now
        self._of_this_release = of_this_release(connection)

    @property
    def label(self) -> str:
        return self._database.label

    @overload
    def with_[T](self, handle: Bucket[T]) -> Bucket[T]: ...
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
    def with_(
        self, handle: Bucket[Any] | Queue[Any] | Channel[Any] | Files | Slot | Events
    ) -> Bucket[Any] | TxQueue[Any] | TxChannel[Any] | Files | TxSlot | TxEvents:
        """A bucket, a queue, files, a slot or events opened from this database, or a channel, inside the transaction.

        What it writes commits with the rows or not at all, and what it reads
        sees what the transaction wrote; a message is handed over at the
        commit, and an event reaches its stream then.
        """
        if isinstance(handle, Events):
            self._takes(handle.home, handle.opener, f"events {handle.stream}")
            return TxEvents(handle, self._via)
        if isinstance(handle, Channel):

            async def publish(body: bytes) -> None:
                await self.nested(methods["channels.publish"], body)

            return TxChannel(handle.name, handle.branch, publish)
        if isinstance(handle, Bucket):
            parts = handle.parts
            self._takes(parts.home, parts.opener, f"kv bucket {parts.name}")
            return Bucket(parts, self._via)
        if isinstance(handle, Queue):
            source = handle.source
            self._takes(source.home, source.opener, f"jobs queue {handle.name}")
            return TxQueue(Queue(replace(source, via=self._via), handle.name))
        if isinstance(handle, Slot):
            parts = handle.parts
            self._takes(parts.home, parts.opener, f"files {parts.name}")
            return parts.inside(self._via)
        if isinstance(handle, Files):  # pyright: ignore[reportUnnecessaryIsInstance]
            self._takes(handle.home, handle.opener, f"files {handle.name}")
            return handle.through(self._via)
        raise InvalidError(
            f"{self.label}: a transaction takes in a bucket, a queue, files, a slot or events opened from its database"
        )

    @overload
    async def all[T](self, of: type[T], statement: Statement, /, *values: Any) -> list[T]: ...
    @overload
    async def all(self, statement: Statement, /, *values: Any) -> list[dict[str, Any]]: ...
    async def all(self, first: Any, /, *rest: Any) -> list[Any]:
        of, statement, values = _split(first, rest)
        return await _all(self, of, statement_of(statement, values))

    @overload
    async def one[T](self, of: type[T], statement: Statement, /, *values: Any) -> T | None: ...
    @overload
    async def one(self, statement: Statement, /, *values: Any) -> dict[str, Any] | None: ...
    async def one(self, first: Any, /, *rest: Any) -> Any:
        of, statement, values = _split(first, rest)
        return await _one(self, of, statement_of(statement, values))

    @overload
    async def scalar[T](self, of: type[T], statement: Statement, /, *values: Any) -> T: ...
    @overload
    async def scalar(self, statement: Statement, /, *values: Any) -> Any: ...
    async def scalar(self, first: Any, /, *rest: Any) -> Any:
        of, statement, values = _split(first, rest)
        return await _scalar(self, of, statement_of(statement, values))

    async def exec(self, statement: Statement, /, *values: Any) -> Done:
        return await self.exec_piece(statement_of(statement, values))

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
    def table(
        self,
        name: str,
        of: None = None,
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
    ) -> Table[dict[str, Any]]: ...
    def table(
        self,
        name: str,
        of: Any = None,
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
    ) -> Table[Any]:
        """A table inside the transaction: its calls are the transaction's."""
        from .query import Table

        return Table(self, name, of, deleted=deleted, version=version, history=history)

    async def rows(self, statement: Sql, want: Want) -> Answered:
        answer = await self._call(statement, want)
        rows = answer.get("rows", {})
        return Answered(list(rows.get("columns", [])), list(rows.get("rows", [])))

    async def exec_piece(self, statement: Sql) -> Done:
        return _done_of((await self._call(statement, "exec")).get("done", {}))

    def each_piece(
        self, statement: Sql, order: list[Ordered] | None = None
    ) -> AsyncIterator[dict[str, SqlValue]] | None:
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
                raise OutcomeUnknownError(
                    f"{self.label}: the transaction's commit left with no answer; "
                    f"read what it wrote before running it again: {err}"
                ) from err

    def _takes(self, home: Any, opener: Opener, what: str) -> None:
        """Refuses a handle kept elsewhere, and one made after the transaction began.

        The first's writes would not commit with the rows, and the second's
        first open would wait for the writer the transaction holds.
        """
        if home is not self._database:
            kept = "the store" if home is None else home.label
            raise InvalidError(f"{what}: kept in {kept}, outside this transaction of {self.label}")
        if id(opener) not in self._guests:
            raise InvalidError(
                f"{self.label}: {what}: made after the transaction began; make it before db.tx, which opens it first"
            )
        failed = self._guests[id(opener)]
        if failed is not None:
            raise failed

    async def nested(self, method: int, body: bytes) -> bytes:
        """A call of kv or jobs in the transaction: its method and its request, and the method's answer."""
        answer = await self._send(SqlTxCall.encode(want="call", method=method, body=body))
        return answer.get("body", b"")

    async def _call(self, statement: Sql, want: str) -> dict[str, Any]:
        parts = want == "all" and self._of_this_release
        stamped = _stamped(statement, self._of_this_release)
        return await self._send(SqlTxCall.encode(**stamped, want=want, parts=parts))

    async def _send(self, body: bytes) -> dict[str, Any]:
        """Sends a call and reads its answer, the rows of every part joined into one."""
        async with self._turn:
            await self._stream.send(body, False)
            answer = await self._answer()
            more = answer.get("more", False)
            while more:
                part = await self._answer()
                answer["rows"]["rows"].extend(part.get("rows", {}).get("rows", []))
                more = part.get("more", False)
        return answer

    async def _answer(self) -> dict[str, Any]:
        event = await self._stream.next()
        self._stream.consumed(len(event.body))
        answer = SqlTxAnswer.decode(event.body)
        failure = answer.get("failure")
        if failure is not None:
            raise error_of(failure.get("code", "internal"), failure.get("message", ""), failure.get("what"))
        return answer


def open_reader(link: Link, workers: set[Worker], databases: Sequence[Database]) -> DatabaseReader:
    """Opens a reader of databases, each a database of the store the link reaches."""
    joined_name = ", ".join(database.name for database in databases)
    for database in databases:
        if not database.reached_by(link):
            raise InvalidError(
                f"sql {joined_name}: a reader reads its own store's databases, and {database.name} is another's"
            )

    async def opener(connection: Connection) -> bytes:
        return SqlReader.encode(databases=[await database.handle(connection) for database in databases])

    joined = Database(link, workers, joined_name, opener, methods["sql.reader"])
    return DatabaseReader(joined, tuple(databases))


class DatabaseReader:
    """Several databases read by one statement, from ``store.reader``: each by its name as SQL's schema.

    It only reads: a write goes through a database of its own.
    """

    def __init__(self, joined: Database, databases: tuple[Database, ...]) -> None:
        self._joined = joined
        self._databases = databases

    def _reads(self) -> Database:
        """What reads them, refused inside a transaction of one of them, whose writes it would not see."""
        for database in self._databases:
            database.refuse_around("a read of several databases")
        return self._joined

    @overload
    async def all[T](self, of: type[T], statement: Statement, /, *values: Any) -> list[T]: ...
    @overload
    async def all(self, statement: Statement, /, *values: Any) -> list[dict[str, Any]]: ...
    async def all(self, first: Any, /, *rest: Any) -> list[Any]:
        """Every row a statement gives, as a database's ``all`` reads them."""
        return await self._reads().all(first, *rest)

    @overload
    async def one[T](self, of: type[T], statement: Statement, /, *values: Any) -> T | None: ...
    @overload
    async def one(self, statement: Statement, /, *values: Any) -> dict[str, Any] | None: ...
    async def one(self, first: Any, /, *rest: Any) -> Any:
        """The one row a statement gives, or None, as a database's ``one`` reads it."""
        return await self._reads().one(first, *rest)

    @overload
    async def scalar[T](self, of: type[T], statement: Statement, /, *values: Any) -> T: ...
    @overload
    async def scalar(self, statement: Statement, /, *values: Any) -> Any: ...
    async def scalar(self, first: Any, /, *rest: Any) -> Any:
        """The one value of the one row a statement gives, as a database's ``scalar`` reads it."""
        return await self._reads().scalar(first, *rest)

    async def columns(self, statement: Statement, /, *values: Any) -> dict[str, list[Any]]:
        """What ``all`` gives, by its columns, as a database's ``columns`` reads them."""
        return await self._reads().columns(statement, *values)

    async def describe(self, statement: Statement, /, *values: Any) -> list[Column]:
        """The columns a statement answers, its rows unread, as a database's ``describe`` says them."""
        return await self._reads().describe(statement, *values)

    @overload
    def each[T](self, of: type[T], statement: Statement, /, *values: Any) -> AsyncIterator[T]: ...
    @overload
    def each(self, statement: Statement, /, *values: Any) -> AsyncIterator[dict[str, Any]]: ...
    def each(self, first: Any, /, *rest: Any) -> AsyncIterator[Any]:
        """The rows a statement gives, one at a time, as a database's ``each`` walks them: five seconds at most."""
        return self._reads().each(first, *rest)
