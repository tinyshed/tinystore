"""Logs: entries appended under a key, numbered 1, 2, 3 … within it, and a table's changes, as docs/guides/sql has them.

A log is read from any number and on as it grows, and folded into a state once
it is long. A table's changes are such a log, which the table's own triggers
write.
"""

from __future__ import annotations

import inspect
from dataclasses import dataclass, field
from typing import TYPE_CHECKING, Any, Literal, cast

from ._handles import Place, TakenIn, handle_on, key_text
from ._session import ConnectionLostError
from ._time import moment, ms
from ._unawaited import noted
from ._values import from_json, to_json
from ._wire.protocol import (
    SqlDropped,
    SqlLogAppend,
    SqlLogAppended,
    SqlLogCompact,
    SqlLogDelete,
    SqlLogPage,
    SqlLogRead,
    SqlTableChanges,
    SqlTableRead,
    methods,
)
from .errors import InvalidError, UnavailableError

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Awaitable, Callable
    from datetime import datetime

    from ._connection import Connection, Link
    from ._handles import Home, Key, Opener, Via
    from ._session import Stream
    from ._time import Duration
    from ._wire.codec import SqlValue


@dataclass(frozen=True, slots=True)
class LogEntry[T]:
    """An entry of a log."""

    seq: int
    """its number among the entries of its key: 1, 2, 3 …, with never a hole"""
    value: T
    at: datetime
    """when it was appended, by the store's clock"""
    reset: Literal[False] = field(default=False, init=False, repr=False)


@dataclass(frozen=True, slots=True)
class LogReset[T]:
    """Forget what you held of the key: this stands for its entries up to ``seq``, which are not all there any more."""

    seq: int
    """the entries after this number follow"""
    state: T | None = None
    """what ``compact`` made of the entries up to ``seq``; None where ``keep`` dropped or ``delete`` deleted them"""
    reset: Literal[True] = field(default=True, init=False, repr=False)


@dataclass(frozen=True, slots=True)
class LogPage[T]:
    """A page of a key's entries, in their order."""

    items: list[LogEntry[T]]
    next: int | None
    """the next page's ``after``; None once this holds the newest entry"""
    newest: int
    """the number of the key's newest entry as the page was read; 0 before the first"""
    reset: LogReset[T] | None
    """what stands for the entries asked about that are not there any more"""


@dataclass(frozen=True, slots=True)
class TableChange:
    """A change of one row of a table."""

    seq: int
    """its number: 1, 2, 3 … of this table, in the order of the commits"""
    op: Literal["insert", "update", "delete"]
    key: Any
    """the row's primary key: a value, or a tuple of them for a key of several columns"""
    reset: Literal[False] = field(default=False, init=False, repr=False)


@dataclass(frozen=True, slots=True)
class TableReset:
    """The changes asked about are not all there any more: read the table again, and go on with those after ``seq``."""

    seq: int
    reset: Literal[True] = field(default=True, init=False, repr=False)


@dataclass(frozen=True, slots=True)
class TableChangePage:
    """A page of a table's changes, in their order."""

    items: list[TableChange]
    next: int | None
    """the next page's ``after``; None once this holds the newest change"""
    newest: int
    """the number of the newest change as the page was read"""
    reset: TableReset | None


class LogLink:
    """What a log asks of its database."""

    def __init__(self, home: Home, link: Link, what: str) -> None:
        self.home = home
        self.via: Via = home.via(what)
        self.link = link
        self._what = what

    async def follow(
        self, open_method: int, opener: Opener, method: int, body: Callable[[int], bytes]
    ) -> tuple[Stream, Callable[[], None]]:
        """A stream that stays open, and what lets go of it at the store's close."""
        self.home.refuse_around(self._what)

        async def attempt(connection: Connection) -> Stream:
            handle = await handle_on(connection, open_method, opener)
            stream = await connection.session.open(method, body(handle), True)
            try:
                await stream.next()
            except BaseException:
                stream.cancel()
                raise
            return stream

        stream = await self.link.run("read", attempt)
        return stream, self.link.follow(stream)


def _kept(what: str, value: Any) -> str | bytes:
    """A value as a log keeps it: bytes as they are, anything else as its JSON."""
    if isinstance(value, bytes | bytearray | memoryview):
        return bytes(cast("bytes", value))
    try:
        return to_json(value)
    except (TypeError, ValueError) as error:
        raise InvalidError(f"{what}: a value JSON cannot write: {error}") from error


def _numbered(what: str, option: str, seq: int | None) -> int | None:
    if seq is None or (not isinstance(seq, bool) and isinstance(seq, int) and seq >= 0):  # pyright: ignore[reportUnnecessaryIsInstance]
        return seq
    raise InvalidError(f"{what}: {option} is the number of an entry, 0 or more, and not {seq!r}")


@noted
class TxLog[T]:
    """A log's calls that a transaction of its database takes too, from ``tx.with_(edits)``."""

    def __init__(self, via: Via, opener: Opener, shown: str) -> None:
        self._via = via
        self._opener = opener
        self._shown = shown

    async def append(self, key: Key, value: T, *, if_seq: int | None = None) -> int:
        """Appends value under key and gives its number, the next after the key's newest.

        Appends made at once share a commit, and one inside a transaction goes
        in the transaction's: a number a rollback gives back is the next
        append's. With ``if_seq`` it appends only while that is the newest
        entry's number, 0 for none yet, and is ConflictError when somebody was
        first.
        """
        text = key_text(key)
        what = f'{self._shown}: key "{text}"'
        expected, kept = _numbered(what, "if_seq", if_seq), _kept(what, value)

        def body(log: int) -> bytes:
            return SqlLogAppend.encode(log=log, key=text, value=kept, if_seq=expected)

        method = methods["sql.log.append"]
        answer = await self._via.call(methods["sql.log.open"], self._opener, method, body, "write")
        return SqlLogAppended.decode(answer).get("seq", 0)

    async def delete(self, key: Key) -> bool:
        """Deletes every entry of a key and its state in one commit, and says whether it had any.

        For a page that is deleted, or a person who asks. A reader of the key,
        one that holds its newest entry too, is given a LogReset with no
        state. The delete takes that number, and what is appended next goes on
        after it. The key's name and that number stay, so that no number is
        given twice::

            async def remove(tx):
                await tx.exec("delete from pages where id = ?", page_id)
                await tx.with_(edits).delete(page_id)

            await db.tx(remove)
        """
        text = key_text(key)
        answer = await self._via.call(
            methods["sql.log.open"],
            self._opener,
            methods["sql.log.delete"],
            lambda log: SqlLogDelete.encode(log=log, key=text),
            "write",
        )
        return SqlDropped.decode(answer).get("dropped", False)


class Log[T](TxLog[T], TakenIn):
    """An append-only log of values by key, from ``db.log``.

    An entry is never changed; each key numbers its own from 1, and a reader
    follows one from any number on::

        edits = db.log("edits", Edit)
        seq = await edits.append(page_id, edit)
        async for e in edits.tail(page_id, after=seq):
            show(e)
    """

    def __init__(self, link: LogLink, name: str, opener: Opener, of: Any) -> None:
        super().__init__(link.via, opener, f"{link.home.label}: log {name}")
        self.name = name
        self._link = link
        self._of = of

    def _place(self) -> Place:
        return Place(self._link.link, self._link.home, self._opener, f"log {self.name}")

    def _inside(self, via: Via) -> TxLog[T]:
        return TxLog(via, self._opener, self._shown)

    async def list(self, key: Key, *, after: int | None = None, limit: int = 100) -> LogPage[T]:
        """A page of a key's entries after a number, without waiting for more.

        Go on with ``after=page.next``, and with ``tail`` from the last
        entry's ``seq``. A page with a ``reset`` begins with what stands for
        the entries that are not there any more. Never more than 1000 entries
        or, past the first, a megabyte.
        """
        text, start = key_text(key), _numbered(self._shown, "after", after)
        page = SqlLogPage.decode(
            await self._call(
                "sql.log.list", lambda log: SqlLogRead.encode(log=log, key=text, after=start, limit=limit), "read"
            )
        )
        reset = page.get("reset")
        stands = None if reset is None else self._reset(reset.get("seq", 0), reset.get("state"), reset.get("bytes"))
        return LogPage(self._entries(page), page.get("next"), page.get("newest", 0), stands)

    async def tail(self, key: Key, *, after: int | None = None) -> AsyncIterator[LogEntry[T] | LogReset[T]]:
        """A key's entries after a number, and then each as its commit makes it: no gap between the two, none twice.

        The loop never ends by itself: it waits for the next entry until it is
        left or the store closes. First comes a LogReset where the entries
        after ``after`` were compacted or dropped. A reader slower than the
        writers holds its place, not the entries, and a lost connection goes
        on from that place; a server that cannot be reached again ends the
        loop with ClosedError::

            async for e in edits.tail(page_id, after=last_event_id):
                if isinstance(e, tinystore.LogReset):
                    begin(e.state)
                else:
                    show(e.value)
        """
        text = key_text(key)
        pieces: list[bytes] = []

        def read(body: bytes) -> list[LogEntry[T] | LogReset[T]]:
            page = SqlLogPage.decode(body)
            reset = page.get("reset")
            piece = None if reset is None else reset.get("state")
            if piece is not None:
                pieces.append(bytes(piece))
            if page.get("more", False):
                return []
            entries: list[LogEntry[T] | LogReset[T]] = [*self._entries(page)]
            if reset is None:
                return entries
            state = b"".join(pieces) if pieces else None
            pieces.clear()
            return [self._reset(reset.get("seq", 0), state, reset.get("bytes")), *entries]

        def asked(start: int) -> Callable[[int], bytes]:
            pieces.clear()
            return lambda log: SqlLogRead.encode(log=log, key=text, after=start)

        async def follow(start: int) -> tuple[Stream, Callable[[], None]]:
            return await self._link.follow(methods["sql.log.open"], self._opener, methods["sql.log.tail"], asked(start))

        async for each in _following(_numbered(self._shown, "after", after) or 0, follow, read):
            yield each

    async def compact(self, key: Key, work: Callable[[T | None, list[LogEntry[T]]], Awaitable[T] | T]) -> LogReset[T]:
        """Puts what work makes of a key's entries in their place.

        ``work`` is given the state it made the last time, None at first, and
        the entries after it, and returns the state with them in it; a long
        log comes in several runs, each given the state the one before made::

            await edits.compact(page_id, lambda state, entries: merge(state, entries))

        The state is written and the entries let go in one commit, or neither.
        What is appended while ``work`` runs stays, and ConflictError says
        that somebody else compacted the key meanwhile and nothing was
        written. It gives the state as it stands; a key without entries runs
        nothing.
        """
        page = await self.list(key, limit=1000)
        newest = page.newest
        began = through = 0 if page.reset is None else page.reset.seq
        state = None if page.reset is None else page.reset.state
        while page.items:
            made = work(state, page.items)
            state = cast("T", await made if inspect.isawaitable(made) else made)
            through = page.items[-1].seq
            if through >= newest:
                break
            page = await self.list(key, after=through, limit=1000)
            if page.reset is not None:
                # compacted by somebody else: the write below finds it so, and says it
                break
        if through > began:
            text = key_text(key)
            kept = _kept(f'{self._shown}: key "{text}": its state', state)
            await self._call(
                "sql.log.compact",
                lambda log: SqlLogCompact.encode(log=log, key=text, began=began, through=through, state=kept),
                "write",
            )
        return LogReset(through, state)

    async def _call(self, method: str, body: Callable[[int], bytes], idempotence: Literal["read", "write"]) -> bytes:
        return await self._via.call(methods["sql.log.open"], self._opener, methods[method], body, idempotence)

    def _entries(self, page: Any) -> list[LogEntry[T]]:
        return [
            LogEntry(each.get("seq", 0), self._value(each.get("value")), moment(each.get("at", 0)))
            for each in page.get("entries", [])
        ]

    def _reset(self, seq: int, state: bytes | None, is_bytes: bool | None) -> LogReset[T]:
        if state is None:
            return LogReset(seq)
        return LogReset(seq, cast("T", bytes(state)) if is_bytes else cast("T", from_json(state, self._of)))

    def _value(self, value: Any) -> T:
        if isinstance(value, str):
            return cast("T", from_json(value, self._of))
        return cast("T", bytes(value))


async def _following[I: LogEntry[Any] | LogReset[Any] | TableChange | TableReset](
    after: int,
    follow: Callable[[int], Awaitable[tuple[Stream, Callable[[], None]]]],
    read: Callable[[bytes], list[I]],
) -> AsyncIterator[I]:
    """What is followed from a number on, over as many connections as it takes.

    A page's credit goes back once the program asks past its last item, which
    is when the server reads the next.
    """
    place = after
    opened = False
    while True:
        try:
            stream, unfollow = await follow(place)
        except (ConnectionLostError, UnavailableError):
            if opened:
                continue
            raise
        opened = True
        try:
            while True:
                event = await stream.next()
                if event.end:
                    return
                for item in read(event.body):
                    place = item.seq
                    yield item
                stream.give_back(len(event.body))
        except (ConnectionLostError, UnavailableError):
            continue
        finally:
            stream.cancel()
            unfollow()


def _changes_of(page: Any) -> list[TableChange]:
    changes: list[TableChange] = []
    for each in page.get("changes", []):
        key: list[SqlValue] = list(each.get("key", []))
        changes.append(TableChange(each.get("seq", 0), each.get("op"), key[0] if len(key) == 1 else tuple(key)))
    return changes


class TableChanges:
    """Every row of a table written since its changes were first read, from ``db.changes``.

    What happened to it and its key, by any statement, trigger or process::

        orders = db.changes("orders", keep="7d")
        async for change in orders.tail(after=cursor):
            if isinstance(change, tinystore.TableReset):
                await read_all()
            else:
                await index(change.op, change.key)
    """

    def __init__(self, link: LogLink, table: str, opener: Opener) -> None:
        self.table = table
        self._link = link
        self._opener = opener
        self._shown = f"{link.home.label}: changes of {table}"

    async def list(self, *, after: int | None = None, limit: int = 100) -> TableChangePage:
        """A page of the changes after a number, without waiting for more: go on with ``after=page.next``."""
        start = _numbered(self._shown, "after", after)
        answer = await self._link.via.call(
            methods["sql.table.follow"],
            self._opener,
            methods["sql.table.changes"],
            lambda changes: SqlTableRead.encode(changes=changes, after=start, limit=limit),
            "read",
        )
        page = SqlTableChanges.decode(answer)
        reset = page.get("reset")
        stands = None if reset is None else TableReset(reset)
        return TableChangePage(_changes_of(page), page.get("next"), page.get("newest", 0), stands)

    async def tail(self, *, after: int | None = None) -> AsyncIterator[TableChange | TableReset]:
        """The changes after a number, and then each as its commit makes it.

        The loop never ends by itself: it waits for the next until it is left
        or the store closes. First comes a TableReset where the changes after
        ``after`` are not all there any more: read the table again.
        """

        def read(body: bytes) -> list[TableChange | TableReset]:
            page = SqlTableChanges.decode(body)
            reset = page.get("reset")
            changes = _changes_of(page)
            return [*changes] if reset is None else [TableReset(reset), *changes]

        async def follow(start: int) -> tuple[Stream, Callable[[], None]]:
            return await self._link.follow(
                methods["sql.table.follow"],
                self._opener,
                methods["sql.table.tail"],
                lambda changes: SqlTableRead.encode(changes=changes, after=start),
            )

        async for each in _following(_numbered(self._shown, "after", after) or 0, follow, read):
            yield each


def keep_of(keep: Duration | None) -> int | None:
    """How long entries are kept as the wire takes it, None where no open says."""
    return None if keep is None else ms(keep, "keep")
