"""Live queries, as docs/sql/live-and-logs.md has them: a query whose answer can be asked about later.

Its tag says whether the answer stands, in another process, in a browser or
inside a transaction, and its changes come as commits make them, one for each
that the program asks for.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import TYPE_CHECKING, Any, cast

from ._connection import download
from ._rows import check_columns, reader, row_of
from ._session import ConnectionLostError
from ._wire.protocol import SqlChange, SqlChanges, SqlCurrent, SqlExpect, SqlLive, SqlSeen, methods
from .errors import InvalidError, UnavailableError

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Callable, Sequence

    from ._connection import Connection, Link
    from ._handles import Home
    from ._rows import SqlValue
    from ._session import Stream
    from .sql import Sql

    Rows = Callable[[list[str], list[list[SqlValue]]], list[Any]]
    """What makes the program's rows of a query's columns and values."""


@dataclass(frozen=True, slots=True)
class LiveChange[T]:
    """What changed of a live query's answer since the change before it."""

    added: list[T]
    """the rows whose keys the answer did not have; every row after a reset"""
    changed: list[T]
    """the rows of the same key that are not as they were, each as it is now"""
    gone: list[Any]
    """the keys of the rows the answer no longer has: a value each, or a tuple for a key of several columns"""
    reset: bool
    """forget what you held, ``added`` is the whole answer: the first change, unless ``since`` is the answer's
    tag still, and one that keys cannot tell, rows that only changed places or other columns"""
    tag: str
    """the answer's tag with this change in it: give it as ``since`` to go on from here"""


@dataclass(frozen=True, slots=True)
class Seen[T]:
    """An answer of a live query: its rows, and the tag that says later whether this is the answer still."""

    rows: list[T]
    tag: str
    """a digest of the answer's rows, columns and order, as text: the same for the same answer everywhere"""


class LiveLink:
    """What a live query asks its database through, each request made with the database's handle."""

    def __init__(self, database: Home, link: Link) -> None:
        self.database = database
        self._link = link

    async def call(self, method: int, body: Callable[[int], bytes]) -> bytes:
        self.database.refuse_around("a live query")

        async def attempt(connection: Connection) -> bytes:
            return await connection.session.call(method, body(await self.database.handle(connection)))

        return await self._link.run("read", attempt)

    async def parts(self, method: int, body: Callable[[int], bytes]) -> list[bytes]:
        self.database.refuse_around("a live query")

        async def attempt(connection: Connection) -> list[bytes]:
            downloaded = await download(connection, method, body(await self.database.handle(connection)))
            return [*downloaded.items, downloaded.trailer]

        return await self._link.run("read", attempt)

    async def follow(self, method: int, body: Callable[[int], bytes]) -> tuple[Stream, Callable[[], None]]:
        """A stream that stays open, and what lets go of it at the store's close."""
        self.database.refuse_around("a live query's changes")

        async def attempt(connection: Connection) -> Stream:
            stream = await connection.session.open(method, body(await self.database.handle(connection)), True)
            try:
                await stream.next()
            except BaseException:
                stream.cancel()
                raise
            return stream

        stream = await self._link.run("read", attempt)
        return stream, self._link.follow(stream)


class Live[T]:
    """A query whose answer can be asked about later, from ``db.live`` or a table's query.

    tree = db.live(Page, "select id, title from pages where space = ? order by id", space)
    seen = await tree.read()
    async for change in tree.changes(key="id", since=seen.tag):
        await send(change)
    """

    def __init__(self, link: LiveLink, statement: Sql, rows: Rows, table: str | None = None) -> None:
        self._link = link
        self._statement = statement
        self._rows = rows
        self._table = table

    async def read(self) -> Seen[T]:
        """The answer as it stands: its rows, and the tag that says later whether it is the answer still."""
        columns: list[str] = []
        rows: list[list[SqlValue]] = []
        tag = ""
        for body in await self._link.parts(methods["sql.live.read"], self._asked):
            part = SqlSeen.decode(body)
            held = part.get("rows", {})
            columns = columns or list(held.get("columns", []))
            rows.extend(held.get("rows", []))
            tag = part.get("tag", tag)
        return Seen(cast("list[T]", self._rows(columns, rows)), tag)

    async def is_current(self, tag: str) -> bool:
        """Whether the answer is still the one ``tag`` is of: the query runs again, and sends no row."""
        answer = await self._link.call(methods["sql.live.current"], lambda handle: self._asked(handle, tag))
        return SqlCurrent.decode(answer).get("same", False)

    async def changes(
        self, *, key: str | Sequence[str] | None = None, since: str | None = None
    ) -> AsyncIterator[LiveChange[T]]:
        """What changes of the answer, whichever statement, batch, job or process wrote.

        First comes the whole answer with ``reset``, unless ``since`` is its
        tag, then a change for each commit that moved it, those of a burst as
        one. The next is computed only once its turn of the loop comes, so a
        slow reader gets fewer and larger ones. The loop waits for as long as
        it takes, goes on over a lost connection from the last tag, and ends
        when it is left or the store closes. A server that cannot be reached
        again ends it with ClosedError: call it once more with the last tag.
        ``key`` names the column, or the
        columns, whose values name one row; a table's query knows its primary
        key::

            async for change in tree.changes(key="id", since=tag):
                await send(change)
        """
        columns = [key] if isinstance(key, str) else list(key or [])
        table = None if columns else self._table
        statement = self._statement
        opened = False
        while True:
            asked: dict[str, Any] = {"text": statement.text, "values": list(statement.values), "key": columns}

            def body(handle: int, asked: dict[str, Any] = asked, since: str | None = since) -> bytes:
                return SqlChanges.encode(handle=handle, table=table, since=since, **asked)

            try:
                stream, unfollow = await self._link.follow(methods["sql.live.changes"], body)
            except (ConnectionLostError, UnavailableError):
                if opened:
                    continue
                raise
            opened = True
            try:
                while True:
                    taken = await self._next(stream)
                    if taken is None:
                        return
                    change, size = taken
                    since = change.tag
                    yield change
                    # the program asks for the next: only now does the store look for it
                    stream.give_back(size)
            except (ConnectionLostError, UnavailableError):
                continue
            finally:
                stream.cancel()
                unfollow()

    async def _next(self, stream: Stream) -> tuple[LiveChange[T], int] | None:
        """The next change, its parts joined, and the bytes of its last; None once the store closed."""
        columns: list[str] = []
        added: list[list[SqlValue]] = []
        changed: list[list[SqlValue]] = []
        gone: list[list[SqlValue]] = []
        while True:
            event = await stream.next()
            if event.end:
                return None
            part = SqlChange.decode(event.body)
            columns = columns or list(part.get("columns", []))
            added.extend(part.get("added", []))
            changed.extend(part.get("changed", []))
            gone.extend(part.get("gone", []))
            if part.get("more", False):
                stream.give_back(len(event.body))
                continue
            change = LiveChange(
                cast("list[T]", self._rows(columns, added)),
                cast("list[T]", self._rows(columns, changed)),
                [values[0] if len(values) == 1 else tuple(values) for values in gone],
                part.get("reset", False),
                part.get("tag", ""),
            )
            return change, len(event.body)

    def _asked(self, handle: int, tag: str | None = None) -> bytes:
        return SqlLive.encode(handle=handle, text=self._statement.text, values=list(self._statement.values), tag=tag)


def expect_body(tree: Live[Any], tag: str, home: Home) -> bytes:
    """The request that holds a live query's answer to a tag inside a transaction of home."""
    if not isinstance(tag, str):  # pyright: ignore[reportUnnecessaryIsInstance]
        raise InvalidError(f"{home.label}: expect_same takes a live query and the tag of an answer, not {tag!r}")
    of, statement = tree._link.database, tree._statement  # pyright: ignore[reportPrivateUsage]
    if of is not home:
        raise InvalidError(f"{home.label}: an answer of {of.label}, expected in another database")
    return SqlExpect.encode(text=statement.text, values=list(statement.values), tag=tag)


def rows_as(of: Any) -> Rows:
    """What reads a statement's rows as values of the program's type."""
    read = reader(of)

    def rows(columns: list[str], values: list[list[SqlValue]]) -> list[Any]:
        check_columns(columns)
        return [read(row_of(columns, each)) for each in values]

    return rows
