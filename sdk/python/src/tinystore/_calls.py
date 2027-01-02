"""A call read from its bytes: which method, which handle, which statement.

It is what a recording, a trace and a test of orders know of a call, and the
one place that knows it, so that no engine's own calls say anything of it.
"""

from __future__ import annotations

import asyncio
from dataclasses import dataclass, replace
from datetime import timedelta
from typing import TYPE_CHECKING, Any, NamedTuple

from ._wire.msgpack import Reader
from ._wire.protocol import Handle, SqlTxAnswer, SqlTxCall, declared, methods

if TYPE_CHECKING:
    from collections.abc import Iterable

    from ._connection import Connection
    from ._wire.codec import Message


class Asked(NamedTuple):
    """What a request says of itself."""

    method: str
    """the method, its statement's kind for SQL: kv.get, sql.all, sql.exec"""
    name: str | None
    """the handle's name: a bucket's, a database's, a queue's"""
    text: str | None
    """a statement's text, a ? for each value"""
    item: str | None
    """the key, the id or the path it is about, which a test may print and nothing keeps"""


class Declared(NamedTuple):
    """A method as the schema declares it."""

    method: str
    request: Message
    answer: Message
    shape: str
    writes: bool

    @property
    def opens(self) -> bool:
        """Whether it opens a handle, which the SDK does once a connection and no program asks for.

        A mirror's run is answered with a handle too, and is the program's own call.
        """
        return self.answer is Handle and self.method != "sql.begin"

    @property
    def housekeeping(self) -> bool:
        """Whether it is the SDK's own and no call of the program's."""
        return self.opens or self.method in _OF_THE_SDK

    @property
    def follows(self) -> bool:
        """Whether its stream stays open and says more as it happens: its first answer is the call's."""
        return self.method in _FOLLOWING


_OF_THE_SDK = frozenset(("config.open", "config.follow", "metrics.instruments", "locks.renew"))
_FOLLOWING = frozenset(
    (
        "channels.subscribe",
        "config.follow",
        "jobs.watch",
        "jobs.work",
        "metrics.instruments",
        "records.lines",
        "records.tail",
        "sql.live.changes",
    )
)

_BY_NUMBER = {number: Declared(*line) for number, line in declared.items()}


def declared_of(method: int) -> Declared | None:
    """What the schema declares of a method by its number."""
    return _BY_NUMBER.get(method)


_TELLING = frozenset(
    (
        "handle",
        "name",
        "stream",
        "text",
        "statements",
        "want",
        "method",
        "body",
        "commit",
        "key",
        "id",
        "path",
        "table",
        "query",
        "call",
        "writes",
        "checks",
        "databases",
    )
)
"""The fields of a request that say what it is; the rest, a value above all, is skipped unread."""


def _glance(message: Message, body: bytes, wanted: Iterable[str]) -> dict[str, Any]:
    """Reads the named fields of a message and skips the others."""
    fields = {message.fields[name][0]: (name, message.fields[name][1]) for name in wanted if name in message.fields}
    read: dict[str, Any] = {}
    r = Reader(body)

    def each(key: int) -> bool:
        found = fields.get(key)
        if found is None:
            return False
        read[found[0]] = found[1].read(r)
        return True

    r.fields(each)
    return read


class Names:
    """What the handles of a connection are called, learnt from the opens that made them."""

    def __init__(self) -> None:
        # by engine, a method's high byte, which numbers its handles itself: 1 is a bucket and a database both
        self._names: dict[tuple[int, int], str] = {}

    @classmethod
    async def of(cls, connection: Connection) -> Names:
        """The names of the handles a connection has opened already."""
        names = cls()
        for (method, body), opening in list(connection.handles.items()):
            try:
                answer = await asyncio.shield(opening)
            except Exception:
                continue
            names.opened(method, body, handle_in(answer))
        return names

    def opened(self, method: int, body: bytes, handle: int) -> None:
        """A handle was opened by this request."""
        name = self.ask(method, body).name
        if name is not None:
            self._names[method >> 8, handle] = name

    def ask(self, method: int, body: bytes) -> Asked:
        """What a request says of itself."""
        known = _BY_NUMBER.get(method)
        if known is None:
            return Asked(f"method {method}", None, None, None)
        said = _glance(known.request, body, _TELLING)
        spelled = f"sql.{said.get('want')}" if known.method == "sql.query" else known.method
        return Asked(spelled, self._name_of(method, said), _text_of(said), _item_of(said))

    def ask_in_tx(self, body: bytes, database: str | None) -> Asked | None:
        """What a transaction's DATA says: its statement or the call inside it, or None for its end."""
        said = _glance(SqlTxCall, body, _TELLING)
        want = said.get("want")
        if want is None:
            return None
        if want == "call":
            return self.ask(said["method"], said.get("body", b""))
        return Asked(f"sql.{want}", database, _text_of(said), None)

    def _name_of(self, method: int, said: dict[str, Any]) -> str | None:
        own = said.get("name", said.get("stream"))
        if isinstance(own, str):
            return own
        names = [self._names.get((method >> 8, handle)) for handle in _handles_in(said)]
        return ", ".join(dict.fromkeys(name for name in names if name is not None)) or None


def _handles_in(said: Any) -> list[int]:
    """Every handle a request holds, in itself, in the calls inside it and in a reader's databases."""
    if isinstance(said, list):
        return [handle for each in said for handle in _handles_in(each)]  # pyright: ignore[reportUnknownVariableType]
    if not isinstance(said, dict):
        return []
    handles: list[int] = []
    for field, value in said.items():  # pyright: ignore[reportUnknownVariableType]
        if field == "handle":
            handles.append(value)  # pyright: ignore[reportUnknownArgumentType]
        elif field == "databases":
            handles.extend(value)  # pyright: ignore[reportUnknownArgumentType]
        else:
            handles.extend(_handles_in(value))
    return handles


def _text_of(said: dict[str, Any]) -> str | None:
    """A request's statement in one line, or a batch's, each different one once."""
    texts: list[str | None] = [said.get("text")]
    if "statements" in said:
        texts = [each.get("text") or _name_of_method(each.get("method", 0)) for each in said["statements"]]
    lines = dict.fromkeys(" ".join(text.split()) for text in texts if text)
    return "; ".join(line for line in lines if line) or None


def _name_of_method(method: int) -> str | None:
    known = _BY_NUMBER.get(method)
    return None if known is None else known.method


def _item_of(said: dict[str, Any]) -> str | None:
    """The key, the id or the path a request is about, or the table a mirror writes."""
    for place in (said, said.get("call") or {}):
        for field in ("key", "id", "path", "table"):
            if isinstance(place.get(field), str):
                return place[field]
    return None


def handle_in(answer: bytes) -> int:
    """The handle an open was answered with."""
    return _glance(Handle, answer, ("handle",)).get("handle", 0)


def goes_on(answer: bytes) -> bool:
    """Whether a statement's rows go on in the transaction's next answer."""
    return _glance(SqlTxAnswer, answer, ("more",)).get("more") is True


def gist(method: str, answer: bytes) -> str | None:
    """What an answer says in a word, its first yes or no: ``found: false``, ``written: true``."""
    message = _BY_NUMBER[methods[method]].answer
    for name, (_, codec) in message.fields.items():
        if codec.kind == "bool":
            return f"{name}: {'true' if _glance(message, answer, (name,)).get(name) else 'false'}"
    return None


def lasts(method: int, end: bool) -> bool:
    """Whether a stream's end is its call's: not a subscription's, nor that of a run handed to the program."""
    known = _BY_NUMBER.get(method)
    return end and known is not None and known.shape != "handover" and not known.follows


@dataclass(slots=True)
class CallSum:
    """Calls that are the same, summed: the same method on the same handle with the same statement."""

    method: str
    """the method, a statement's kind for SQL: ``kv.get``, ``sql.all``, ``jobs.add``"""
    name: str | None = None
    """the bucket's, the database's or the queue's name; None for a call on none"""
    text: str | None = None
    """the statement, a ? where each value was; None for a call that has none"""
    in_tx: bool = False
    """they were made inside a transaction"""
    place: str | None = None
    """where the program made them, ``src/pages.py:15``, in a recording that can say"""
    count: int = 1
    """how many there were"""
    took: timedelta = timedelta()
    """how long they took together"""
    longest: timedelta = timedelta()
    """how long the longest took"""


type Sums = dict[tuple[str, str | None, str | None, bool, str | None], CallSum]


def add_sum(sums: Sums, more: CallSum, most: int | None = None) -> None:
    """Adds a call, or several already summed, to the sums by what they are.

    Past most different ones, one not met before is summed by its method alone.
    """
    key = (more.method, more.name, more.text, more.in_tx, more.place)
    known = sums.get(key)
    if known is None and most is not None and len(sums) >= most and (more.name or more.text):
        add_sum(sums, replace(more, name=None, text=None))
        return
    if known is None:
        sums[key] = replace(more)
        return
    known.count += more.count
    known.took += more.took
    known.longest = max(known.longest, more.longest)


def sorted_sums(sums: Iterable[CallSum]) -> list[CallSum]:
    """The most repeated first, and of those as many the longest."""
    return sorted(sums, key=lambda each: (-each.count, -each.took))


def spell_sums(head: str, sums: Iterable[CallSum]) -> str:
    """Sums as people and failing tests read them, the most repeated first."""
    ordered = sorted_sums(sums)
    counts = [f"×{each.count}" for each in ordered]
    width = max((len(count) for count in counts), default=0)
    lines = [head]
    for count, each in zip(counts, ordered, strict=True):
        what = " ".join(part for part in (each.method, each.name, each.text) if part is not None)
        tx = ", in a transaction" if each.in_tx else ""
        place = "" if each.place is None else f", {each.place}"
        lines.append(f"  {count:>{width}} {what}  ({spelled_ms(each.took)}{tx}{place})")
    return "\n".join(lines)


def spelled_ms(took: timedelta) -> str:
    """A duration as a person reads it: ``0.3 ms``, ``14 ms``."""
    ms = took / timedelta(milliseconds=1)
    return f"{round(ms, 1):g} ms" if ms < 10 else f"{round(ms)} ms"


def counted(calls: int) -> str:
    """``1 call``, ``51 calls``."""
    return f"{calls} {'call' if calls == 1 else 'calls'}"
