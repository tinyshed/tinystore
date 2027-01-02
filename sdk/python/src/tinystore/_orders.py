"""The order a store's calls go in, picked by a seed, for a test: ``open_temp``'s ``order`` and ``shuffle_calls``.

Embedded, answers come in nearly the same order each time, so a test of two
requests at once is a test of one order. Here every request is held as it
leaves and every answer as it arrives, and one at a time is let go, the one
the seed picks::

    the program          held                         the core
    get k ─────────────▶ 1 asked ─┐
    get k ─────────────▶ 2 asked ─┼─ the seed's pick ─▶ runs it alone
         ◀── the pick ── 1 answered ◀──────────────────

Each call is a stream of its own, which a server may run and answer in any
order, so no order here is one a real server could not give. The same seed
gives the same order because the next pick waits until the program has done
all it can with the last and the core has answered all it will. A call may
wait for another, a lock's for its holder's release, so no answer is waited
for without an end: past _PATIENCE it counts as waiting, and comes when it
comes.
"""

from __future__ import annotations

import asyncio
import contextvars
import random
from dataclasses import dataclass, field
from typing import TYPE_CHECKING

from ._calls import Asked, Declared, Names, declared_of, gist, goes_on, handle_in
from ._session import failure_of
from ._wire import frame as f
from ._wire.protocol import SqlTxCall, methods

if TYPE_CHECKING:
    from collections.abc import Callable

    from ._session import Session

_SURE = 5.0
"""How long a call that nothing holds up is waited for, in seconds: a slow machine's time, no order's."""

_PATIENCE = (0.015, 0.25)
"""The least and the most a call that may wait for another is waited for before it counts as waiting."""

_QUIET = (0.005, 0.05)
"""How long what a write may have let go on is waited for, at least and at most."""

_LOSSY = 8
"""One write in this many loses its answer, with faults."""


@dataclass(slots=True)
class _Leaving:
    """A frame, or a message's several, held on its way to the core."""

    frames: list[bytes]
    line: str
    request: bool
    end: bool


@dataclass(slots=True, eq=False)
class _Call:
    """A call as the scheduler knows it: what of it is held on each side, and when its next answer is due."""

    session: Session
    number: int
    declared: Declared | None
    label: str = ""
    """the call's number in the order asked and what it is, as its lines begin"""
    statement: str | None = None
    """the statement of a transaction that is answered next, as its lines begin"""
    name: str | None = None
    pieces: list[bytes] = field(default_factory=list[bytes])
    """a request in several frames, until its last came"""
    open: bytes | None = None
    """an open's request, which its answer gives a handle for"""
    leaving: list[_Leaving] = field(default_factory=list[_Leaving])
    arrived: list[tuple[f.Header, bytes]] = field(default_factory=list[tuple[f.Header, bytes]])
    begun: bool = False
    """the core has the request"""
    said: bool = False
    """the program said its last on the stream"""
    ended: bool = False
    """the core did"""
    commits: bool = False
    due: float | None = None
    """when the answer the core owes counts as waiting for another call; None while it owes none"""
    waiting: bool = False
    asked_at: float | None = None
    """when a call that nothing holds up went to the core, until its answer came"""

    @property
    def method(self) -> str:
        return "" if self.declared is None else self.declared.method

    @property
    def through(self) -> bool:
        """The SDK's own: its frames go through as they come."""
        return self.declared is None or self.declared.housekeeping

    @property
    def follows(self) -> bool:
        return self.declared is not None and self.declared.follows

    @property
    def under_way(self) -> bool:
        return self.begun and not self.ended

    @property
    def dormant(self) -> bool:
        """It is at the core, unanswered, and only another call or the world moves it."""
        return self.under_way and (self.follows or self.waiting)


class _Gate:
    """What a connection's frames go through."""

    def __init__(self, orders: Orders, session: Session) -> None:
        self.orders = orders
        self.session = session
        self.names = Names()
        self.calls: dict[int, _Call] = {}
        session.on_end(lambda _: orders.ended(self))

    def leaving(self, frames: bytes) -> None:
        self.orders.leaving(self, frames)

    def arriving(self, header: f.Header, body: bytes) -> None:
        self.orders.arriving(self, header, body)


class Orders:
    """One seed's order over a store: the gate of each of its connections, and the one turn at a time."""

    def __init__(self, seed: int, faults: bool) -> None:
        self._random = random.Random(seed)
        self._faults = faults
        self._calls: dict[_Call, None] = {}
        self.lines: list[str] = []
        """the calls in the order they went, a line for each that reached the core or the program"""
        self._asked = 0
        self._locks = 0
        """keys of locks held, which another hold may wait for"""
        self._running: asyncio.Task[None] | None = None
        self._open = False
        self._slowest = 0.0
        """the slowest answer so far of a call nothing held up, in seconds"""
        self._stirred = False
        """a write went in while a call was dormant, which it may have woken"""
        self._arrival: asyncio.Future[None] | None = None
        """ends the wait for an answer that is due"""

    def gate(self, session: Session) -> _Gate:
        """The gate of a connection: what leaves and what arrives waits here for its turn."""
        return _Gate(self, session)

    def let_all(self) -> None:
        """Lets everything held go and holds nothing from now on, as the store's close needs."""
        self._open = True
        for call in list(self._calls):
            self._drain(call)
        self._wake()

    def ended(self, gate: _Gate) -> None:
        for call in gate.calls.values():
            self._calls.pop(call, None)
        self._wake()

    def leaving(self, gate: _Gate, frames: bytes) -> None:
        at = 0
        while at < len(frames):
            header = f.parse_header(frames, at)
            stop = at + f.HEADER_SIZE + header.length
            self._one_leaving(gate, header, frames[at:stop])
            at = stop
        self._kick()

    def _one_leaving(self, gate: _Gate, header: f.Header, frame: bytes) -> None:
        if header.kind == f.REQUEST and header.stream not in gate.calls:
            call = _Call(gate.session, header.stream, declared_of(header.method))
            gate.calls[header.stream] = call
            self._calls[call] = None
        call = gate.calls.get(header.stream)
        if call is None or header.kind == f.CREDIT:
            gate.session.let_out(frame)
        elif header.kind == f.CANCEL:
            # a call the program gave up goes as it would without a test
            self._drain(call)
            gate.session.let_out(frame)
        else:
            self._hold(call, gate.names, header, frame)

    def _hold(self, call: _Call, names: Names, header: f.Header, frame: bytes) -> None:
        """Holds a frame that leaves, a request in several until its last is there."""
        call.pieces.append(frame)
        if header.flags & f.MORE:
            return
        frames, call.pieces = call.pieces, []
        body = b"".join(each[f.HEADER_SIZE :] for each in frames)
        request, end = header.kind == f.REQUEST, bool(header.flags & f.END)
        line = self._asks(call, names, body) if request else self._says(call, names, body, end)
        call.leaving.append(_Leaving(frames, line, request, end))
        if call.through or self._open:
            self._drain(call)

    def _asks(self, call: _Call, names: Names, body: bytes) -> str:
        if call.declared is None or call.through:
            call.open = body if call.declared is not None and call.declared.opens else None
            return ""
        asked = names.ask(methods[call.method], body)
        call.name = asked.name
        call.label = self._labelled(asked)
        return f"{call.label}  asked"

    def _says(self, call: _Call, names: Names, body: bytes, end: bool) -> str:
        """What a stream's DATA says: a transaction's statement or its end, a worker's or a run's answer."""
        if call.method != "sql.tx":
            return f"{call.label}  {'ends' if end else 'sends'}"
        asked = names.ask_in_tx(body, call.name)
        if asked is not None:
            call.statement = self._labelled(asked)
            return f"{call.statement}  asked"
        call.commits = SqlTxCall.decode(body).get("commit") is True
        return f"{call.label}  {'commits' if call.commits else 'rolls back'}"

    def _labelled(self, asked: Asked) -> str:
        self._asked += 1
        parts = (asked.method, asked.name, asked.item, asked.text)
        return " ".join((str(self._asked), *(part for part in parts if part is not None)))

    def arriving(self, gate: _Gate, header: f.Header, body: bytes) -> None:
        call = gate.calls.get(header.stream)
        if call is None or header.kind == f.CREDIT:
            gate.session.let_in(header, body)
            return
        if header.flags & f.END:
            call.ended = True
            del gate.calls[header.stream]
            if call.open is not None and not header.flags & f.ERROR:
                gate.names.opened(methods[call.method], call.open, handle_in(body))
        # a lock given is one its next asker waits for
        if call.method == "locks.hold" and not header.flags & f.ERROR and _gist_of(call, body) == "acquired: true":
            self._locks += 1
        call.arrived.append((header, body))
        self._answered(call, header, body)
        if call.through or self._open:
            self._drain(call)
        self._wake()
        self._kick()

    def _answered(self, call: _Call, header: f.Header, body: bytes) -> None:
        """Settles what the core still owes the call once this part of its answer came."""
        now = asyncio.get_running_loop().time()
        call.waiting = False
        if call.asked_at is not None:
            self._slowest = max(self._slowest, now - call.asked_at)
            call.asked_at = None
        parts = call.said and not call.follows
        rows = call.method == "sql.tx" and header.kind == f.DATA and not call.ended and goes_on(body)
        if call.ended or not (header.flags & f.MORE or parts or rows):
            call.due = None
        else:
            # a stream that stays open unknown to _FOLLOWING says no more, and is not waited for long
            call.due = now + (_SURE if header.flags & f.MORE or rows else _PATIENCE[1])

    def _drain(self, call: _Call) -> None:
        """Lets all that is held of a call go at once."""
        leaving, call.leaving = call.leaving, []
        for each in leaving:
            self._pass(call, each)
        arrived, call.arrived = call.arrived, []
        for header, body in arrived:
            call.session.let_in(header, body)
        if call.ended:
            self._calls.pop(call, None)

    def _wake(self) -> None:
        if self._arrival is not None and not self._arrival.done():
            self._arrival.set_result(None)

    def _kick(self) -> None:
        if self._running is None and not self._open:
            # in a context of its own, not that of the call which began it
            loop = asyncio.get_running_loop()
            self._running = loop.create_task(self._run(), context=contextvars.Context())

    async def _run(self) -> None:
        """One turn after another: the program does all it can, the core answers, and one thing held goes."""
        while not self._open:
            await _program_ran()
            due = min((call.due for call in self._calls if call.due is not None), default=None)
            if due is not None:
                await self._answer_by(due)
            elif self._stirred:
                self._stirred = False
                await asyncio.sleep(_within(2 * self._slowest, _QUIET))
            elif not self._turn():
                break
        self._running = None

    async def _answer_by(self, due: float) -> None:
        """Waits for an answer until due, past which the calls due by then count as waiting for another."""
        loop = asyncio.get_running_loop()
        self._arrival = loop.create_future()
        timer = loop.call_at(due, self._wake)
        await self._arrival
        timer.cancel()
        self._arrival = None
        for call in self._calls:
            if call.due is not None and call.due <= loop.time():
                call.due = None
                call.waiting = True

    def _turn(self) -> bool:
        """Lets one held thing go, a request to the core or an answer to the program; False when nothing is held."""
        turns: list[tuple[Callable[[_Call], None], _Call]] = []
        for call in self._calls:
            if call.leaving:
                turns.append((self._pass_next, call))
            if call.arrived:
                turns.append((self._answer, call))
        if not turns:
            return False
        turn, call = turns[int(self._random.random() * len(turns))]
        turn(call)
        return True

    def _pass_next(self, call: _Call) -> None:
        self._pass(call, call.leaving.pop(0))

    def _pass(self, call: _Call, leaving: _Leaving) -> None:
        if leaving.line:
            self.lines.append(leaving.line)
        now = asyncio.get_running_loop().time()
        # before this one counts as begun, so that it does not wait for itself
        waits = self._may_wait(call)
        call.begun, call.said = True, leaving.end
        if leaving.request or (leaving.end and not call.follows) or call.method == "sql.tx":
            call.due = now + (_within(4 * self._slowest, _PATIENCE) if waits else _SURE)
            call.asked_at = None if waits or call.through else now
        if call.method == "locks.release":
            self._locks -= 1
        writes = call.declared is not None and call.declared.writes
        if writes and any(each is not call and each.dormant for each in self._calls):
            self._stirred = True
        for frame in leaving.frames:
            call.session.let_out(frame)

    def _may_wait(self, call: _Call) -> bool:
        """Whether the core may answer the call only once another has gone on."""
        if call.declared is None:
            return False
        others = [each for each in self._calls if each is not call and each.under_way]
        if call.method == "locks.hold":
            return self._locks > 0
        if call.declared.shape == "handover":
            return any(each.method == call.method for each in others)
        if call.declared.shape == "exchange" and call.method not in ("sql.tx", "jobs.work"):
            return True
        return (call.declared.writes or call.declared.opens) and any(each.method == "sql.tx" for each in others)

    def _answer(self, call: _Call) -> None:
        """Gives the program what arrived of a call: a message of one that stays open, or the whole answer."""
        taken = 1 if call.follows else len(call.arrived)
        answer, call.arrived = call.arrived[:taken], call.arrived[taken:]
        header, body = answer[-1]
        if call.ended and not call.arrived:
            self._calls.pop(call, None)
        label = call.label if call.ended else (call.statement or call.label)
        if self._loses(call, header):
            self.lines.append(f"{label}  done, its answer lost")
            call.session.lose(call.number)
            return
        self.lines.append(f"{label}  {_said_of(call, header, body)}")
        for each in answer:
            call.session.let_in(*each)

    def _loses(self, call: _Call, header: f.Header) -> bool:
        """Whether the answer is one that faults lose: a write's that succeeded, or a transaction's commit's."""
        assert call.declared is not None
        commits = call.method == "sql.tx" and call.commits
        write = call.declared.writes and (call.declared.shape == "call" or commits)
        succeeded = bool(header.flags & f.END) and not header.flags & f.ERROR
        return self._faults and write and succeeded and self._random.random() * _LOSSY < 1


def _said_of(call: _Call, header: f.Header, body: bytes) -> str:
    """What an answer's line says of it."""
    if header.flags & f.ERROR:
        return f"failed: {failure_of(body)}"
    if call.follows and header.kind == f.DATA:
        return "ended" if call.ended else "a message"
    said = _gist_of(call, body)
    return "answered" if said is None else f"answered, {said}"


def _gist_of(call: _Call, body: bytes) -> str | None:
    shape = "" if call.declared is None else call.declared.shape
    return gist(call.method, body) if shape == "call" or (shape == "handover" and call.ended) else None


def _within(seconds: float, bounds: tuple[float, float]) -> float:
    return min(bounds[1], max(bounds[0], seconds))


_TURNS = 20
"""The turns of a loop that does not say what is ready, after which the program is taken to have run."""


async def _program_ran() -> None:
    """Waits until the program has done all it can without the store: no callback of the loop's is left but this.

    Each await takes the loop a turn, so a chain of them is several. asyncio's
    own loop keeps what is ready in _ready; a program that is never done, one
    that polls with sleep(0), is waited for a thousand turns.
    """
    ready = getattr(asyncio.get_running_loop(), "_ready", None)
    idle = 0
    for turn in range(1000):
        await asyncio.sleep(0)
        if ready is None and turn == _TURNS:
            return
        idle = 0 if ready is None or len(ready) > 0 else idle + 1
        if idle == 2:
            return
