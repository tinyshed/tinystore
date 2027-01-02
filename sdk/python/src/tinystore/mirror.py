"""A table that mirrors another system: it takes the source's list and says what changed.

The server compares the list with what the table holds by the source's key
and writes only the difference, in one commit; this module only says the
call in Python, and cuts a list past one message into the parts of a run,
or, inside a transaction, of its one call.
"""

from __future__ import annotations

import contextlib
import itertools
from dataclasses import dataclass
from typing import TYPE_CHECKING, Any, cast

from ._connection import download
from ._rows import SqlArg, cell_of, field_of, fields_of, reader, row_of
from ._unawaited import noted
from ._wire.protocol import SqlAdd, SqlBegin, SqlDiff, SqlMirror, SqlMirrorPart, SqlRun, methods
from .bounds import ANSWER_BYTES, REQUEST_BYTES
from .errors import InvalidError, LimitError

if TYPE_CHECKING:
    from collections.abc import Awaitable, Callable, Mapping, Sequence
    from types import TracebackType

    from ._connection import Connection
    from ._handles import Home
    from .sql import Mark

    MirrorCall = Callable[[str, dict[str, Any]], Awaitable[list[bytes]]]
    """What sends a mirror's request, sql.mirror or sql.mirror.diff, by its fields but the handle, which whoever
    sends it knows, and gives back its answer's parts."""

    MirrorBegin = Callable[[Callable[[int], bytes]], Awaitable[tuple[int, Connection]]]
    """What sends a run's begin with the database's handle, and gives the run's handle and the connection it is on."""


@dataclass(frozen=True, slots=True)
class Changed[T]:
    """A row that changed: as the table held it, and as the source gave it."""

    before: T
    after: T


@dataclass(frozen=True, slots=True)
class Added[T]:
    """A row that was added: as the source gave it, and as it was before when it came back after it was marked gone."""

    after: T
    before: T | None = None
    """None for a new row"""


@dataclass(frozen=True, slots=True)
class Diff[T]:
    """What a mirror's call changed, or what ``diff`` says it would; a suspect answer wrote nothing."""

    added: list[Added[T]]
    changed: list[Changed[T]]
    gone: list[T]
    same: int
    suspect: bool
    tag: str
    """a digest of what was added, changed and gone, as text, for ``if_same``"""


class _Calls[T]:
    """A mirror's calls said on the wire, wherever they go."""

    def __init__(self, read: Callable[[dict[str, Any]], T], shape: dict[str, Any], call: MirrorCall) -> None:
        self.read = read
        self.shape = shape
        self._call = call

    def through(self, call: MirrorCall) -> _Calls[T]:
        return _Calls(self.read, self.shape, call)

    async def replace(
        self,
        method: str,
        scope: Mapping[str, Any],
        rows: Sequence[T | Mapping[str, Any]],
        *,
        min_kept: float | None,
        if_same: Diff[Any] | str | None = None,
    ) -> Diff[T]:
        asked = {"mode": "replace", **_scope_of(scope), **_guard_of(min_kept, if_same)}
        return await self._run(method, asked, rows)

    async def upsert(self, rows: Sequence[T | Mapping[str, Any]], gone: Sequence[Any] | None) -> Diff[T]:
        keys = [_key_of(key, at, self.shape["key"]) for at, key in enumerate(gone or ())]
        # a server older than gone keys takes an upsert that has none
        return await self._run("sql.mirror", {"mode": "upsert", "gone_keys": keys or None}, rows)

    async def _run(self, method: str, asked: dict[str, Any], rows: Sequence[Any]) -> Diff[T]:
        given = {name: value for name, value in asked.items() if value is not None}
        return _diff_of(await self._call(method, {**self.shape, **given, "rows": _list_of(rows)}), self.read)


@noted
class TxMirror[T]:
    """A mirror's calls that a transaction of its database takes too, from ``tx.with_(mirror)``.

    There what they write commits with the transaction or not at all, and they
    see what it wrote.
    """

    def __init__(self, calls: _Calls[T]) -> None:
        self._calls = calls

    async def replace(
        self,
        scope: Mapping[str, Any],
        rows: Sequence[T | Mapping[str, Any]],
        *,
        min_kept: float | None = None,
        if_same: Diff[Any] | str | None = None,
    ) -> Diff[T]:
        """Makes the scope, the rows whose columns hold its values, what ``rows`` lists.

        ``{}`` is the whole table. It adds what the table lacks, writes what
        changed, and deletes, or marks gone, what the list leaves out; a row
        outside the scope is InvalidError. With ``min_kept``, a list that would
        leave fewer than that fraction of the scope's live rows live writes
        nothing and answers ``suspect``. With ``if_same``, what ``diff``
        answered or its ``tag``, it writes that difference and no other:
        ConflictError, and nothing written, when it is another by now. Values
        compare as the table keeps them: ``4`` given to a text column is
        ``"4"``, and a key's text compares by its unique index's collation; a
        key holding None is InvalidError. A list, or an answer, past one
        message goes in the parts of a run, as ``begin`` makes one, and writes
        in one commit all the same. Inside a transaction a list of any size is
        one call, within the transaction's five seconds.
        """
        return await self._replaced(scope, rows, min_kept, if_same)

    async def diff(
        self, scope: Mapping[str, Any], rows: Sequence[T | Mapping[str, Any]], *, min_kept: float | None = None
    ) -> Diff[T]:
        """What ``replace`` would change by now, and nothing is written: the same answer, its ``tag`` among it.

        Show it to a person, and give it, or its tag, back to ``replace`` as
        ``if_same``. The list is one message of 64 MiB at most: past it,
        LimitError, ask about a narrower scope.

            plan = await prices.diff({"shop": 1}, listed)
            await prices.replace({"shop": 1}, listed, if_same=plan)  # ConflictError if it is another by now
        """
        return await self._calls.replace("sql.mirror.diff", scope, rows, min_kept=min_kept)

    async def upsert(self, rows: Sequence[T | Mapping[str, Any]], *, gone: Sequence[Any] | None = None) -> Diff[T]:
        """Writes what ``rows`` adds and changes, a delta of the source's, and marks gone the keys ``gone`` names.

        All of it is one write, and no other row is marked gone. A key is a
        mapping or a row that carries the key's columns, a tuple in the key's
        order, or the value of a key of one column. One the table does not
        hold live is ignored, and one among ``rows`` is InvalidError.

            await prices.upsert(page.changed, gone=[{"shop": 1, "sku": "c"}])
        """
        return await self._calls.upsert(rows, gone)

    async def _replaced(
        self,
        scope: Mapping[str, Any],
        rows: Sequence[T | Mapping[str, Any]],
        min_kept: float | None,
        if_same: Diff[Any] | str | None,
    ) -> Diff[T]:
        return await self._calls.replace("sql.mirror", scope, rows, min_kept=min_kept, if_same=if_same)


class Mirror[T](TxMirror[T]):
    """A table that mirrors another system, from ``db.mirror``.

    Its ``replace`` takes the source's list of a scope, its ``upsert`` a change
    of some rows, and each answers what was added, changed and gone. A row the
    list gives as it is held is not written at all. ``tx.with_(mirror)`` has
    the same calls inside a transaction of its database.

        works = db.mirror("works", Work, key=["course_id", "id"], gone=sql.Mark("gone_at", unit="s"))
        diff = await works.replace({"course_id": 1}, fetched)
    """

    def __init__(
        self,
        home: Home,
        table: str,
        of: Any,
        options: tuple[list[str], Mark | None, list[str] | None],
        calls: tuple[MirrorCall, MirrorBegin],
    ) -> None:
        self._home = home
        self.table = table
        key, gone, change_on = options
        shape = {
            "table": table,
            "key": key,
            "gone": None if gone is None else gone.column,
            # milliseconds go unnamed, which a server older than the unit reads too
            "gone_unit": "s" if gone is not None and gone.unit == "s" else None,
            "change_on": change_on,
        }
        call, self._begin = calls
        super().__init__(_Calls(reader(of), shape, call))

    async def _replaced(
        self,
        scope: Mapping[str, Any],
        rows: Sequence[T | Mapping[str, Any]],
        min_kept: float | None,
        if_same: Diff[Any] | str | None,
    ) -> Diff[T]:
        try:
            return await super()._replaced(scope, rows, min_kept, if_same)
        except LimitError as err:
            if err.limit not in (REQUEST_BYTES.name, ANSWER_BYTES.name):
                raise
        # refused before it was written: the same list, in parts over one run
        async with self.begin(scope, min_kept=min_kept, if_same=if_same) as run:
            await run.add(rows)
            return await run.commit()

    def begin(
        self,
        scope: Mapping[str, Any],
        *,
        min_kept: float | None = None,
        if_same: Diff[Any] | str | None = None,
    ) -> MirrorRun[T]:
        """Begins a ``replace`` of the scope whose list comes in parts.

        Each ``add`` gives a part, and ``commit`` makes the scope what every
        part listed, in one write, so that only what no part named is gone. A
        run never committed writes nothing: closed, dropped, idle for five
        minutes, its connection lost or the store closed. Nothing is sent
        until the first ``add`` or ``commit``.

            async with works.begin({"course_id": 1}) as run:
                async for page in pages: await run.add(page)
                diff = await run.commit()
        """
        asked = {**self._calls.shape, **_scope_of(scope), **_guard_of(min_kept, if_same)}

        async def begun() -> tuple[int, Connection]:
            return await self._begin(lambda handle: SqlBegin.encode(handle=handle, **asked))

        return MirrorRun(begun, self._calls.read)


def home_of(mirror: Mirror[Any]) -> Home:
    return mirror._home  # pyright: ignore[reportPrivateUsage]


def mirror_inside(mirror: Mirror[Any], call: MirrorCall) -> TxMirror[Any]:
    """The mirror's calls inside a transaction, which call carries."""
    return TxMirror(mirror._calls.through(call))  # pyright: ignore[reportPrivateUsage]


_lists = itertools.count(1)
"""The number the parts of a list go under, each call's its own."""


async def mirror_in_tx(
    send: Callable[[int, bytes], Awaitable[list[bytes]]], most: int, method: str, asked: dict[str, Any]
) -> list[bytes]:
    """Sends a mirror's request inside a transaction by ``send``, whose calls are of ``most`` bytes at most.

    It goes whole, or its rows and its gone keys go in parts that the request then names.
    """
    whole = SqlMirror.encode(**asked)
    if len(whole) <= most:
        return await send(methods[method], whole)
    parts = next(_lists)
    columns = asked["rows"]["columns"]

    async def part(body: bytes) -> None:
        await send(methods["sql.mirror.part"], body)

    def of_rows(rows: list[Any]) -> bytes:
        return SqlMirrorPart.encode(parts=parts, rows={"columns": columns, "rows": rows})

    def of_keys(keys: list[Any]) -> bytes:
        return SqlMirrorPart.encode(parts=parts, gone_keys=keys)

    await _in_parts(asked["rows"]["rows"], most, of_rows, part)
    await _in_parts(asked.get("gone_keys", []), most, of_keys, part)
    rest = {name: value for name, value in asked.items() if name not in ("rows", "gone_keys")}
    return await send(methods[method], SqlMirror.encode(**rest, parts=parts))


async def _in_parts(
    items: list[Any], most: int, encode: Callable[[list[Any]], bytes], send: Callable[[bytes], Awaitable[None]]
) -> None:
    """Sends items in as few bodies of ``most`` bytes as halving them finds."""
    if not items:
        return
    body = encode(items)
    if len(body) <= most:
        await send(body)
        return
    if len(items) == 1:
        raise LimitError(
            f"a row of {len(body)} bytes, past the {most} a part of a list takes inside a transaction",
            {"limit": REQUEST_BYTES.name, "wanted": str(len(body)), "bound": str(most)},
        )
    half = (len(items) + 1) // 2
    await _in_parts(items[:half], most, encode, send)
    await _in_parts(items[half:], most, encode, send)


class MirrorRun[T]:
    """A mirror's ``replace`` whose list comes in parts, from ``mirror.begin``.

    Its parts wait on the server, outside the table, until ``commit``; one
    never committed writes nothing, and ``close``, or the end of an ``async
    with``, lets go of it at once. Every call of a run goes on the connection
    it began on, since the server keeps the parts there.
    """

    def __init__(
        self, begin: Callable[[], Awaitable[tuple[int, Connection]]], read: Callable[[dict[str, Any]], T]
    ) -> None:
        self._begin = begin
        self._read = read
        self._begun: tuple[int, Connection] | None = None
        self._ended = False

    async def __aenter__(self) -> MirrorRun[T]:
        return self

    async def __aexit__(
        self, kind: type[BaseException] | None, error: BaseException | None, traceback: TracebackType | None
    ) -> None:
        await self.close()

    async def add(self, rows: Sequence[T | Mapping[str, Any]]) -> None:
        """Gives a part of the list: rows of the first part's shape, inside the scope, each key once in the whole run.

        A part past one message goes as several. A part that fails ends the run.
        """
        self._refuse_ended()
        run, connection = await self._started()
        await self._send(run, connection, rows)

    async def commit(self) -> Diff[T]:
        """Makes the scope what every part listed, in one write, and answers what changed."""
        self._refuse_ended()
        self._ended = True
        run, connection = await self._started()
        downloaded = await download(connection, methods["sql.commit"], SqlRun.encode(run=run))
        return _diff_of([*downloaded.items, downloaded.trailer], self._read)

    async def close(self) -> None:
        """Lets go of a run not committed, which writes nothing; nothing after a commit, or before a begin."""
        if self._ended:
            return
        self._ended = True
        if self._begun is None:
            return
        run, connection = self._begun
        # a connection lost let go of the run already
        with contextlib.suppress(Exception):
            await connection.session.call(methods["sql.drop"], SqlRun.encode(run=run))

    async def _started(self) -> tuple[int, Connection]:
        if self._begun is None:
            self._begun = await self._begin()
        return self._begun

    async def _send(self, run: int, connection: Connection, rows: Sequence[Any]) -> None:
        """Sends a part, halved until each half fits one message."""
        body = SqlAdd.encode(run=run, rows=_list_of(rows))
        try:
            await connection.session.call(methods["sql.add"], body)
        except LimitError as err:
            if len(rows) < 2 or err.limit != REQUEST_BYTES.name:
                raise
            half = (len(rows) + 1) // 2
            await self._send(run, connection, rows[:half])
            await self._send(run, connection, rows[half:])

    def _refuse_ended(self) -> None:
        if self._ended:
            raise InvalidError("the run is committed or closed: begin another")


def _guard_of(min_kept: float | None, if_same: Diff[Any] | str | None) -> dict[str, Any]:
    """What guards a replace, as its request says it."""
    return {"min_kept": min_kept, "if_same": if_same.tag if isinstance(if_same, Diff) else if_same}


def _key_of(key: Any, at: int, columns: list[str]) -> list[SqlArg]:
    """A key to mark gone as its values in the key's order."""
    if isinstance(key, tuple):
        fields = dict(zip(columns, cast("tuple[Any, ...]", key), strict=False))
    elif len(columns) == 1 and isinstance(key, str | int | float | bytes):
        fields = {columns[0]: key}
    else:
        fields = fields_of(key)
    for column in columns:
        if column not in fields:
            raise InvalidError(f'gone key {at + 1}: it carries no column "{column}" of the key')
    return [field_of(fields[column], column) for column in columns]


def _scope_of(scope: Mapping[str, Any]) -> dict[str, Any]:
    columns = list(scope)
    return {"scope": columns, "scope_values": [cell_of(scope[column], f"the scope's {column}") for column in columns]}


def _diff_of[T](parts: Sequence[bytes], read: Callable[[dict[str, Any]], T]) -> Diff[T]:
    """A difference from its parts, each list joined in their order, a row as the mirror's type reads it."""
    diffs = [SqlDiff.decode(part) for part in parts]
    none: list[str] = []
    columns: list[str] = next((diff["columns"] for diff in diffs if diff.get("columns")), none)

    def rows(name: str) -> list[T]:
        return [read(row_of(columns, row)) for diff in diffs for row in diff.get(name, [])]

    changed = zip(rows("before"), rows("after"), strict=True)
    # the last of the added came back, each as it was before
    added, returned = rows("added"), rows("returned")
    new = [Added(after) for after in added[: len(added) - len(returned)]]
    came_back = zip(added[len(new) :], returned, strict=True)
    return Diff(
        added=new + [Added(after, before) for after, before in came_back],
        changed=[Changed(before, after) for before, after in changed],
        gone=rows("gone"),
        same=sum(diff.get("same", 0) for diff in diffs),
        suspect=any(diff.get("suspect", False) for diff in diffs),
        tag="".join(diff.get("tag", "") for diff in diffs),
    )


def _list_of(rows: Sequence[Any]) -> dict[str, Any]:
    """The rows as cells, the first row's columns once: rows of another shape are InvalidError."""
    fields = [fields_of(row) for row in rows]
    columns = list(fields[0]) if fields else []
    cells: list[list[SqlArg]] = []
    for at, row in enumerate(fields):
        if sorted(row) != sorted(columns):
            raise InvalidError(f"row {at + 1}: not the first row's columns: give rows of one shape")
        cells.append([field_of(row[column], column) for column in columns])
    return {"columns": columns, "rows": cells}
