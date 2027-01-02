"""The calls of a trace, ``trace_calls`` at open and ``store.calls``.

What a store was asked inside ``tinystore.trace``, summed by what it is and
kept in a stream of records, tinystore_calls, where another process and the
command line read it. Nothing here runs unless a store opens with
trace_calls::

    with trace(t): 51 calls ─▶ 2 sums in memory ─▶ quiet for a second ─▶ one event of trace t

A trace has no end a store could see in every language, so its calls are
written once it has made none for a second, or has gone on for ten.
"""

from __future__ import annotations

import asyncio
import contextvars
import functools
import secrets
import time
from dataclasses import dataclass, field
from datetime import timedelta
from typing import TYPE_CHECKING, Any, TypedDict

from ._background import FailureLog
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
    sorted_sums,
    spell_sums,
    spelled_ms,
)
from ._fields import keys_of, refuse_unknown
from ._own_work import is_own_work, own_work
from ._time import Duration, ms
from .errors import InvalidError
from .records import AllEvents, Event, open_events
from .trace import current_trace
from .tx import inside_store_tx

if TYPE_CHECKING:
    from collections.abc import Iterable

    from ._connection import Link

STREAM = "tinystore_calls"
KEEP = "7d"

_SETTLED = 1.0
"""How long a trace makes no call before its calls are written, in seconds."""
_LONGEST = 10.0
"""The longest a trace's calls are gathered before they are written."""
_MOST_SUMS = 100
"""Different calls of one trace told apart; those past them are summed by their method alone."""
_MOST_TRACES = 10_000
"""Traces gathered at once; past them the oldest is written early."""
_BATCH = 200
"""Events an append of several traces carries."""
_MS = timedelta(milliseconds=1)


class TraceCallsOptions(TypedDict, total=False):
    """Which traces' calls a store keeps; a trace either takes is kept."""

    sample: float
    """the share of traces kept, 0.01 one in a hundred: the same ones in every process, picked by the trace's id"""
    slower_than: Duration
    """keeps a trace whose calls took longer than this, from its first call to its last answer"""


@dataclass(frozen=True, slots=True)
class TraceCalls:
    """The calls of one trace, as ``store.calls`` gives them."""

    count: int
    """how many calls there were, 0 for a trace nothing was kept of"""
    took: timedelta
    """from its first call to its last answer; the longest of them when several processes had a part"""
    calls: list[CallSum]
    """the calls summed by what they are, the most repeated first"""

    def summary(self) -> str:
        """The same as text, a line for each sum."""
        return spell_sums(f"{counted(self.count)}, {spelled_ms(self.took)}", self.calls)


@dataclass(slots=True, eq=False)
class _Gathered:
    """A trace's calls until they are written."""

    trace_id: str
    span_id: str
    """the span its first call was made in, or one of its own: the store keeps a trace with a span alone"""
    sampled: bool
    began: float
    last: float
    sums: Sums = field(default_factory=dict[Any, CallSum])
    under_way: int = 0


class CallTracer:
    """Gathers the calls of each trace and writes those of the traces that are kept."""

    def __init__(self, link: Link, options: bool | TraceCallsOptions) -> None:
        asked = TraceCallsOptions(sample=1) if isinstance(options, bool) else _checked(options)
        self._sample = asked.get("sample", 0)
        slower = asked.get("slower_than")
        self._slower_than = None if slower is None else ms(slower, "trace_calls: slower_than") / 1000
        self._events = open_events(link, STREAM, KEEP)
        self._traces: dict[str, _Gathered] = {}
        self._failures = FailureLog("the calls of traces")
        self._timer: asyncio.TimerHandle | None = None
        self._writing: set[asyncio.Task[None]] = set()
        link.watch(lambda _: _Tracing(self))

    def current(self) -> _Gathered | None:
        """The trace a call is made in, when its calls are gathered."""
        trace = current_trace()
        if trace is None or is_own_work():
            return None
        trace_id, span_id = trace
        sampled = share_of(trace_id) < self._sample
        if not sampled and self._slower_than is None:
            return None
        return self._traces.get(trace_id) or self._gather(trace_id, span_id, sampled)

    def _gather(self, trace_id: str, span_id: str | None, sampled: bool) -> _Gathered:
        if len(self._traces) >= _MOST_TRACES:
            self._write_soon([next(iter(self._traces.values()))])
        now = time.perf_counter()
        gathered = _Gathered(trace_id, span_id or secrets.token_hex(8), sampled, now, now)
        self._traces[trace_id] = gathered
        self._look_later()
        return gathered

    def _look_later(self) -> None:
        if self._timer is None:
            loop = asyncio.get_running_loop()
            self._timer = loop.call_later(_SETTLED / 4, self._write_settled, context=contextvars.Context())

    def _write_settled(self) -> None:
        self._timer = None
        now = time.perf_counter()
        self._write_soon(
            [
                each
                for each in self._traces.values()
                if (each.under_way == 0 and now - each.last >= _SETTLED) or now - each.began >= _LONGEST
            ]
        )
        if self._traces:
            self._look_later()

    def _write_soon(self, traces: list[_Gathered]) -> None:
        kept = self._take(traces)
        if kept:
            loop = asyncio.get_running_loop()
            writing = loop.create_task(self._write(kept), context=contextvars.Context())
            self._writing.add(writing)
            writing.add_done_callback(self._writing.discard)

    async def flush(self, trace_id: str | None = None) -> None:
        """Writes what was gathered of one trace, or of every one, rather than wait for it to settle."""
        if self._writing:
            await asyncio.wait(list(self._writing))
        await self._write(self._take([t for t in self._traces.values() if trace_id in (None, t.trace_id)]))

    async def close(self) -> None:
        """Writes what is left and stops."""
        if self._timer is not None:
            self._timer.cancel()
        await self.flush()

    def _take(self, traces: list[_Gathered]) -> list[Event]:
        """The events of those of the traces that are kept, none of them gathered any more."""
        kept: list[Event] = []
        for trace in traces:
            self._traces.pop(trace.trace_id, None)
            slow = self._slower_than is not None and trace.last - trace.began > self._slower_than
            if trace.sums and (trace.sampled or slow):
                kept.append(_event_of(trace))
        return kept

    async def _write(self, kept: list[Event]) -> None:
        for at in range(0, len(kept), _BATCH):
            try:
                with own_work():
                    await self._events.append(kept[at : at + _BATCH])
                self._failures.succeeded()
            except Exception as err:
                self._failures.failed(err)


@dataclass(slots=True)
class _Asking:
    """A call under way: of a trace, or an open, whose handle's name is learnt whoever asks."""

    method: int
    at: float
    trace: _Gathered | None
    asked: Asked | None
    in_tx: bool
    open: bytes | None
    took: float | None = None
    statement: tuple[Asked, float] | None = None


class _Tracing:
    """One connection's calls, each told to the trace it was made in."""

    def __init__(self, tracer: CallTracer) -> None:
        self._tracer = tracer
        self._names = Names()
        self._under: dict[int, _Asking] = {}

    def asked(self, stream: int, method: int, body: bytes) -> None:
        known = declared_of(method)
        if known is None:
            return
        trace = None if known.housekeeping else self._tracer.current()
        if trace is None and not known.opens:
            return
        now = time.perf_counter()
        asked = None if trace is None else self._names.ask(method, body)
        in_tx = known.method.startswith("kv.") and inside_store_tx()
        self._under[stream] = _Asking(method, now, trace, asked, in_tx, body if known.opens else None)
        if trace is not None:
            trace.under_way += 1
            trace.last = now

    def sent(self, stream: int, body: bytes, end: bool) -> None:
        asking = self._under.get(stream)
        if asking is not None and asking.asked is not None and asking.asked.method == "sql.tx" and not end:
            asked = self._names.ask_in_tx(body, asking.asked.name)
            asking.statement = None if asked is None else (asked, time.perf_counter())

    def answered(self, stream: int, body: bytes, end: bool, failed: bool) -> None:
        asking = self._under.get(stream)
        if asking is None:
            return
        now = time.perf_counter()
        if asking.trace is not None:
            asking.trace.last = now
            if asking.statement is not None and (end or not goes_on(body)):
                asked, at = asking.statement
                _sum(asking.trace, asked, True, now - at)
                asking.statement = None
        if asking.took is None or lasts(asking.method, end):
            asking.took = now - asking.at
        # a stream that stays open is its first answer, and none of its trace's calls under way
        if end or not lasts(asking.method, True):
            self._settle(stream, asking)
        if end and asking.open is not None and not failed:
            self._names.opened(asking.method, asking.open, handle_in(body))

    def ended(self) -> None:
        for stream, asking in list(self._under.items()):
            self._settle(stream, asking)

    def _settle(self, stream: int, asking: _Asking) -> None:
        del self._under[stream]
        if asking.trace is not None and asking.asked is not None:
            asking.trace.under_way -= 1
            _sum(asking.trace, asking.asked, asking.in_tx, asking.took or 0)


def _sum(trace: _Gathered, asked: Asked, in_tx: bool, seconds: float) -> None:
    took = timedelta(seconds=seconds)
    call = CallSum(asked.method, asked.name, asked.text, in_tx, None, 1, took, took)
    add_sum(trace.sums, call, _MOST_SUMS)


def _event_of(trace: _Gathered) -> Event:
    """The event a trace's calls are kept as, the same from every SDK."""
    count = sum(each.count for each in trace.sums.values())
    took = timedelta(seconds=trace.last - trace.began)
    return Event(
        "calls",
        {"count": count, "took": _rounded(took), "calls": [_kept(each) for each in trace.sums.values()]},
        message=f"{counted(count)}, {spelled_ms(took)}",
        trace_id=trace.trace_id,
        span_id=trace.span_id,
    )


def _kept(each: CallSum) -> dict[str, Any]:
    kept: dict[str, Any] = {"method": each.method, "count": each.count}
    if each.name is not None:
        kept["name"] = each.name
    if each.text is not None:
        kept["text"] = each.text
    if each.in_tx:
        kept["inTx"] = True
    return {**kept, "took": _rounded(each.took), "longest": _rounded(each.longest)}


def _rounded(took: timedelta) -> float:
    """Milliseconds to the microsecond, past which a clock says nothing."""
    return round(took / _MS, 3)


async def read_calls(link: Link, trace_id: str) -> TraceCalls:
    """The calls kept of a trace, whichever processes made them."""
    sums: Sums = {}
    took = timedelta()
    async for event in AllEvents(link).all(streams=[STREAM], trace_id=trace_id):
        took = max(took, event.fields["took"] * _MS)
        for each in _sums_of(event.fields["calls"]):
            add_sum(sums, each)
    return TraceCalls(sum(each.count for each in sums.values()), took, sorted_sums(sums.values()))


def _sums_of(kept: Iterable[dict[str, Any]]) -> Iterable[CallSum]:
    for each in kept:
        yield CallSum(
            each["method"],
            each.get("name"),
            each.get("text"),
            each.get("inTx", False),
            None,
            each["count"],
            each["took"] * _MS,
            each["longest"] * _MS,
        )


def _checked(options: TraceCallsOptions) -> TraceCallsOptions:
    """Refuses an option there is none of, options that keep no trace, and a share that is none."""
    refuse_unknown("open: trace_calls", options, keys_of(TraceCallsOptions))
    if "sample" not in options and "slower_than" not in options:
        raise InvalidError("open: trace_calls keeps no trace without a sample or a slower_than")
    sample = options.get("sample", 0)
    if not 0 <= sample <= 1:
        raise InvalidError(f"open: trace_calls sample {sample}: a share of the traces, 0 to 1")
    return options


@functools.lru_cache(4096)
def share_of(trace_id: str) -> float:
    """Where a trace falls among all of them, 0 to 1, by its id alone, so that every process keeps the same traces.

    FNV-1a over its hex digits, since not every maker of ids makes all of them random.
    """
    share = 0x811C9DC5
    for byte in trace_id.encode():
        share = ((share ^ byte) * 0x01000193) & 0xFFFFFFFF
    return share / 2**32
