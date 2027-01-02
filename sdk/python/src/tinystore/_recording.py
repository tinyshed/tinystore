"""What a store was asked while a piece of work ran, call by call, for a test: ``record_calls``.

Each call is read where it leaves and timed to its answer.
"""

from __future__ import annotations

import os
import sys
import time
from dataclasses import dataclass
from datetime import timedelta
from pathlib import Path
from typing import TYPE_CHECKING

from ._calls import (
    Asked,
    CallSum,
    Names,
    Sums,
    add_sum,
    counted,
    declared_of,
    goes_on,
    handle_in,
    lasts,
    spell_sums,
)
from ._own_work import is_own_work
from .tx import inside_store_tx

if TYPE_CHECKING:
    from types import TracebackType

    from ._connection import Connection, Link


@dataclass(slots=True)
class Call:
    """One call a store got."""

    method: str
    """the method, a statement's kind for SQL: ``kv.get``, ``sql.all``, ``jobs.add``"""
    name: str | None
    """the bucket's, the database's or the queue's name; None for a call on none"""
    text: str | None
    """the statement in one line, a ? where each value was; None for a call that has none"""
    in_tx: bool
    """it was made inside a transaction"""
    place: str | None
    """where the program made it, ``src/pages.py:15``; None for a call given to a task by itself"""
    took: timedelta | None = None
    """how long it took to answer: to the first answer for a stream that stays open, and None when none came"""


class Calls(list[Call]):
    """The calls a store got, in the order they were made."""

    def summed(self) -> list[CallSum]:
        """The same calls summed: the same method on the same handle with the same statement from the same place."""
        sums: Sums = {}
        for call in self:
            took = call.took or timedelta()
            add_sum(sums, CallSum(call.method, call.name, call.text, call.in_tx, call.place, 1, took, took))
        return list(sums.values())

    def summary(self) -> str:
        """The calls as text, the most repeated first, for a test to print when it fails::

        51 calls
          ×50 sql.one app select title from pages where id = ?  (9 ms, src/pages.py:15)
           ×1 sql.all app select id from pages  (1 ms, src/pages.py:14)
        """
        return spell_sums(counted(len(self)), self.summed())


class Recording:
    """A block whose calls are kept: of whoever made them, until it ends."""

    def __init__(self, link: Link) -> None:
        self._link = link
        self._calls = Calls()

    async def __aenter__(self) -> Calls:
        current = self._link.ready()
        names = Names() if current is None else await Names.of(current)

        def made(connection: Connection) -> _Recorder:
            return _Recorder(self._calls, names if connection is current else Names())

        self._stop = self._link.watch(made)
        return self._calls

    async def __aexit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        self._stop()


@dataclass(slots=True)
class _Asking:
    """A call under way: when it was asked, and how its stream goes on."""

    method: int
    at: float
    call: Call | None = None
    open: bytes | None = None
    """an open's request, until its answer says the handle"""
    statement: tuple[Call, float] | None = None
    """a transaction's statement whose answer comes next"""


class _Recorder:
    def __init__(self, calls: Calls, names: Names) -> None:
        self._calls = calls
        self._names = names
        self._under: dict[int, _Asking] = {}

    def asked(self, stream: int, method: int, body: bytes) -> None:
        known = declared_of(method)
        asking = self._under[stream] = _Asking(method, time.perf_counter())
        if known is None:
            return
        asking.open = body if known.opens else None
        if not known.housekeeping and not is_own_work():
            # a transaction of the store's reads kv alone as it runs, and writes in one call at its end
            in_tx = known.method.startswith("kv.") and inside_store_tx()
            asking.call = self._keep(self._names.ask(method, body), in_tx)

    def sent(self, stream: int, body: bytes, end: bool) -> None:
        asking = self._under.get(stream)
        if asking is None or asking.call is None or asking.call.method != "sql.tx" or end:
            return
        asked = self._names.ask_in_tx(body, asking.call.name)
        if asked is not None:
            asking.statement = (self._keep(asked, True), time.perf_counter())

    def answered(self, stream: int, body: bytes, end: bool, failed: bool) -> None:
        asking = self._under.get(stream)
        if asking is None:
            return
        now = time.perf_counter()
        if asking.statement is not None and (end or not goes_on(body)):
            call, at = asking.statement
            call.took = timedelta(seconds=now - at)
            asking.statement = None
        if asking.call is not None and (asking.call.took is None or lasts(asking.method, end)):
            asking.call.took = timedelta(seconds=now - asking.at)
        if not end:
            return
        del self._under[stream]
        if asking.open is not None and not failed:
            self._names.opened(asking.method, asking.open, handle_in(body))

    def ended(self) -> None:
        self._under.clear()

    def _keep(self, asked: Asked, in_tx: bool) -> Call:
        call = Call(asked.method, asked.name, asked.text, in_tx, _place())
        self._calls.append(call)
        return call


_SDK = str(Path(__file__).parent) + os.sep
_LOOPS = ("events.py", "runners.py", "base_events.py")
"""Where asyncio runs a task from: the frames past it are the loop's caller's, and made no call."""


def _place() -> str | None:
    """The nearest caller outside the SDK, its file as the program's directory knows it.

    A coroutine that awaits is a frame under the one it awaits, so the walk
    goes through every await of its task, and ends with it.
    """
    frame = sys._getframe(1)  # pyright: ignore[reportPrivateUsage]
    while frame is not None:
        file = frame.f_code.co_filename
        in_asyncio = Path(file).parent.name == "asyncio"
        if in_asyncio and file.endswith(_LOOPS):
            return None
        if not file.startswith(_SDK) and not in_asyncio:
            return f"{_known_here(file)}:{frame.f_lineno}"
        frame = frame.f_back
    return None


def _known_here(file: str) -> str:
    try:
        return Path(file).relative_to(Path.cwd()).as_posix()
    except ValueError:
        return file
