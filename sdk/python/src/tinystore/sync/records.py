"""Streams of events, as docs/guides/records/README.md has them.

Written by tools/write_sync.py from records.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any, Self, overload

from ..records import AllEvents as _AllEvents
from ..records import (
    Appending,
    Damage,
    Event,
    FieldInfo,
    NameCount,
    Percentile,
    PollBatch,
    Query,
    Row,
    Session,
    Stats,
    StreamFields,
    StreamInfo,
    TailBatch,
    TailQuery,
    Top,
)
from ..records import Events as _Events
from ..records import Lines as _Lines
from ..records import Reads as _Reads
from ..records import TxEvents as _TxEvents
from ._bridge import Handle

if TYPE_CHECKING:
    from collections.abc import Iterator, Mapping, Sequence
    from datetime import datetime
    from types import TracebackType
    from typing import Unpack

    from .._page import Page
    from .._time import Duration
    from ..records import Aggregated, Counted, EventLevel, Named, Sessioned, Topped

__all__ = [
    "AllEvents",
    "Appending",
    "Damage",
    "Event",
    "Events",
    "FieldInfo",
    "Lines",
    "NameCount",
    "Percentile",
    "PollBatch",
    "Query",
    "Reads",
    "Row",
    "Session",
    "Stats",
    "StreamFields",
    "StreamInfo",
    "TailBatch",
    "TailQuery",
    "Top",
    "TxEvents",
]


class Reads(Handle, of=_Reads):
    """What every read takes: a stream's handle, or every stream without one."""

    def list(self, **query: Unpack[Query]) -> Page[Event]:
        """One page: Page(items, next), its limit of events that match, fewer only on the last, without a next."""
        return self._bridge.wait(self._it.list, **query)

    def all(self, **query: Unpack[Query]) -> Iterator[Event]:
        """Every event the query finds, a page after another."""
        return self._bridge.walk(self._it.all(**query), ahead=True)

    def delete(self, **query: Unpack[Counted]) -> int:
        """Deletes every event the query finds, of those appended before the call, and answers how many.

        It takes a where, and no search: what the store keeps only for those events goes with them, a context of their
        own, their keys and counts, the bytes they lay in. It cannot be undone, and run again it deletes what is left:
        no poll's cursor moves, and an event's id stays held until the stream's keep passes its time. A backup taken
        before it, and another node's store, keep the events.

            store.events().delete(streams=["activity"], where={"userId": 97516})
        """
        return self._bridge.wait(self._it.delete, **query)

    def count(self, **query: Unpack[Counted]) -> int:
        """How many events the query finds."""
        return self._bridge.wait(self._it.count, **query)

    def top(self, key: str, /, **query: Unpack[Topped]) -> list[Top]:
        """A key's most frequent values and how many events hold each: ten unless limit asks for more, 1000 at most.

        The key is a field's or a context's, or stream, name, level or message.
        """
        return self._bridge.wait(self._it.top, key, **query)

    def largest(self, key: str, /, **query: Unpack[Topped]) -> list[Event]:
        """The events whose value at key is a number, the largest first: ten unless limit asks for more, 1000 at most.

        The key is a field's, else a context's; an event without a number there is passed over, and events of one
        number come in the order a list gives them.
        """
        return self._bridge.wait(self._it.largest, key, **query)

    def aggregate(self, **query: Unpack[Aggregated]) -> list[Row]:
        """A row for each span of every and each value of the keys of by, with its count."""
        return self._bridge.wait(self._it.aggregate, **query)

    def sessions(self, *, by: str | Sequence[str], gap: Duration, **query: Unpack[Sessioned]) -> list[Session]:
        """The events the query finds cut into sessions by a pause, in the order of their first events.

        A session is the events of one value of each key of by, each within gap of the one before. The answer is whole,
        not paged, its sessions and the events they keep held of the store's memory, which alone refuses it with
        LimitError.

            events.sessions(since="30d", by="userId", gap="30m", max="4h", first_sessions=1, max_events=50)
        """
        return self._bridge.wait(self._it.sessions, by=by, gap=gap, **query)

    def field_names(self, **query: Unpack[Named]) -> list[str]:
        """The keys the events hold, in fields and in context, sorted; prefix narrows them."""
        return self._bridge.wait(self._it.field_names, **query)

    def tail(self, **query: Unpack[TailQuery]) -> Iterator[TailBatch]:
        """The events written from now on that the query finds, a batch as they are written.

        A reader slower than the writers skips what left the store's hold, and
        the batch after says how many. It ends when its loop is left, and when
        the store closes.
        """
        return self._bridge.walk(self._it.tail(**query))


class Events(Reads, of=_Events):
    """A stream of events: written with append, which waits for the file, and read back."""

    @property
    def stream(self) -> str:
        return self._it.stream

    def appending(
        self,
        name: str,
        fields: Mapping[str, Any] | None = None,
        /,
        *,
        id: str | None = None,
        at: datetime | None = None,
        context: Mapping[str, Any] | None = None,
        level: EventLevel | None = None,
        message: str | None = None,
        trace_id: str | None = None,
        span_id: str | None = None,
    ) -> Appending:
        """An event's append for a batch of the database the stream was opened from, ``db.events``.

        It is kept with the batch's rows and reaches the stream once they
        commit, before the batch returns, or never::

            changed = sql("update roles set role = ? where user_id = ?", role, user_id)
            db.batch([changed, audit.appending("role.changed", {"user_id": user_id})])
        """
        return self._it.appending(
            name,
            fields,
            id=id,
            at=at,
            context=context,
            level=level,
            message=message,
            trace_id=trace_id,
            span_id=span_id,
        )

    @overload
    def append(
        self,
        name_or_events: str,
        fields: Mapping[str, Any] | None = None,
        /,
        *,
        id: str | None = None,
        at: datetime | None = None,
        context: Mapping[str, Any] | None = None,
        level: EventLevel | None = None,
        message: str | None = None,
        trace_id: str | None = None,
        span_id: str | None = None,
    ) -> bool: ...

    @overload
    def append(self, name_or_events: Sequence[Event], /) -> int: ...

    def append(
        self,
        name_or_events: str | Sequence[Event],
        fields: Mapping[str, Any] | None = None,
        /,
        *,
        id: str | None = None,
        at: datetime | None = None,
        context: Mapping[str, Any] | None = None,
        level: EventLevel | None = None,
        message: str | None = None,
        trace_id: str | None = None,
        span_id: str | None = None,
    ) -> bool | int:
        """Writes an event, or a list of them whole or not at all.

        It returns once they are written, and a read finds them at once. An
        event whose id the stream holds, or an earlier event of the list
        has, is written as nothing: one event answers whether it was
        written, a list how many of its events were. A refused event names
        its place in the list and its name.
        """
        return self._bridge.wait(
            self._it.append,
            name_or_events,
            fields,
            id=id,
            at=at,
            context=context,
            level=level,
            message=message,
            trace_id=trace_id,
            span_id=span_id,
        )

    def lines(self) -> Lines:
        """A writer of another program's output into this stream, each line an event at the time it arrived.

        A stack trace's or a JSON value's lines make one, and a write never waits::

            with store.events("worker").lines() as out:
                for chunk in child.stdout:
                    out.write(chunk)
        """
        return self._bridge.wrap(self._it.lines())


class TxEvents(Handle, of=_TxEvents):
    """A stream's appends inside a transaction of the database it was opened from, ``tx.with_(audit)``.

    Each is kept with the transaction's rows and reaches the stream once it
    commits, before ``db.tx`` returns. A read goes through the stream itself,
    and finds what committed.
    """

    @property
    def stream(self) -> str:
        return self._it.stream

    def append(
        self,
        name: str,
        fields: Mapping[str, Any] | None = None,
        /,
        *,
        id: str | None = None,
        at: datetime | None = None,
        context: Mapping[str, Any] | None = None,
        level: EventLevel | None = None,
        message: str | None = None,
        trace_id: str | None = None,
        span_id: str | None = None,
    ) -> bool:
        """Appends an event once the transaction commits.

        It says whether it will be written: False when its stream, or this
        transaction, holds its id.
        """
        return self._bridge.wait(
            self._it.append,
            name,
            fields,
            id=id,
            at=at,
            context=context,
            level=level,
            message=message,
            trace_id=trace_id,
            span_id=span_id,
        )


class AllEvents(Reads, of=_AllEvents):
    """Every stream's events, to read: ``store.events()``."""

    def streams(self) -> list[StreamInfo]:
        """Every stream with events, by name, with what it keeps, where that begins and its newest event's time."""
        return self._bridge.wait(self._it.streams)

    def fields(self, stream: str) -> StreamFields:
        """What the events of ``stream`` carry, none of it read from a packed event.

        Each name with how many events have it, and each key of their fields
        and contexts with the kinds of value it holds and how many events
        carry it. A stream with no events carries nothing.
        """
        return self._bridge.wait(self._it.fields, stream)

    def poll(self, cursor: str | None = None, *, limit: int | None = None) -> PollBatch:
        """Every event once, a batch a call, from a cursor the program keeps, the oldest event kept without one.

        With no event past the cursor, the batch is empty and its cursor the
        one given.
        """
        return self._bridge.wait(self._it.poll, cursor, limit=limit)

    def damaged(self) -> list[Damage]:
        """What reads met that no longer reads, which drop removes: each head row and segment with its times."""
        return self._bridge.wait(self._it.damaged)

    def drop(self, damage: Damage) -> None:
        """Removes a head row or a segment that damaged listed, so that the reads over it work again."""
        return self._bridge.wait(self._it.drop, damage)


class Lines(Handle, of=_Lines):
    """A writer of another program's output into a stream, as ``events.lines()`` begins it.

    Each line becomes an event, and a write never waits. It sends whole
    lines, so that what it has no room for, dropped counts as lines.
    """

    @property
    def dropped(self) -> int:
        """The lines dropped: past what the writer holds, and, once it ended, by the store."""
        return self._it.dropped

    def __enter__(self) -> Self:
        self._bridge.wait(self._it.__aenter__)
        return self

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        self._bridge.wait_for(lambda: self._it.__aexit__(kind, error, trace), stoppable=False)

    def write(self, chunk: bytes | str) -> None:
        """Takes a piece of output, cut anywhere; it never waits."""
        return self._bridge.wait(self._it.write, chunk)

    def end(self) -> None:
        """Ends the writer: what it holds goes, a last line without its newline too, once the store wrote them."""
        return self._bridge.wait(self._it.end)
