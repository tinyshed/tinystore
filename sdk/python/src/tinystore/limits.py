"""May this request pass.

A rate limit lets a smooth rate of requests a key through, the generic cell
rate algorithm with its times in the core's memory; a quota counts uses in
windows that reset, all of them or none in one durable write. Both answer
rather than raise, with one Allowance::

    api = store.rate_limit("api", rate="100/s", burst=20)
    answer = await api.allow(user_id)                       # answer.ok, answer.left, answer.retry_at
    ai = store.quota("ai", daily="100/1d", weekly="300/7d")
    answer = await ai.allow(user_id)                        # answer.windows["weekly"].left
"""

from __future__ import annotations

import re
from dataclasses import dataclass, field
from datetime import datetime, timedelta
from typing import TYPE_CHECKING, Any

from ._connection import check_name
from ._time import Calendar, Duration, date_of, ms, unix_ms
from ._wire.protocol import KvAllowance, KvQuotaOpen, KvRateLimitOpen
from .errors import InvalidError, mistake
from .kv import Branch, call_on

if TYPE_CHECKING:
    from ._connection import Idempotence
    from ._wire.codec import Key


@dataclass(frozen=True, slots=True)
class CalendarWindow:
    """A quota's window of a local day, week from Monday or month, reset for every key as it ends.

    ``daily=tinystore.CalendarWindow(1000, calendar="day", time_zone="Europe/Moscow")``;
    a rate, ``daily="1000/1d"``, counts from each key's first use instead.
    """

    limit: int
    calendar: Calendar
    time_zone: str


@dataclass(frozen=True, slots=True)
class WindowUse:
    """One window of a quota as a key stands in it."""

    used: int
    """what was counted, more than limit after a charge past it"""
    limit: int
    left: int
    resets_at: datetime | None
    """when the window resets; None for a span not started, which begins at a key's first use"""


@dataclass(frozen=True, slots=True)
class Allowance:
    """What a rate limit or a quota answers a request."""

    ok: bool
    left: int
    """how many more would pass now"""
    retry_at: datetime | None
    """when a refused request may try again; None when it passed"""
    windows: dict[str, WindowUse] = field(default_factory=dict[str, WindowUse])
    """a quota's windows by name; none for a rate limit"""


_RATE = re.compile(r"(\d+)/(\d*)([a-z]+)")


def rate_of(rate: str) -> tuple[int, int]:
    """A rate's count and span in milliseconds: "100/s" is 100 a 1000 ms, "5/10s" 5 a 10000."""
    parts = _RATE.fullmatch(rate) if isinstance(rate, str) else None  # pyright: ignore[reportUnnecessaryIsInstance]
    if parts is None:
        raise InvalidError(f"the rate {rate!r}; write it as 100/s, 5/10s or 1000/h")
    return int(parts[1]), ms(f"{parts[2] or '1'}{parts[3]}", f"the rate {rate!r}")


def rate_limit_open(name: str, rate: str, burst: int | None) -> bytes:
    check_name(name, "rate limit")
    count, per = rate_of(rate)
    if count < 1 or per < 1:
        raise InvalidError(f"kv rate limit {name}: a rate of {rate}")
    if burst is not None and (isinstance(burst, bool) or not isinstance(burst, int) or burst < 1):  # pyright: ignore[reportUnnecessaryIsInstance]
        raise InvalidError(f"kv rate limit {name}: a burst of {burst!r}")
    return KvRateLimitOpen.encode(name=name, rate=count, per=per, burst=burst)


def quota_open(name: str, windows: dict[str, str | CalendarWindow]) -> bytes:
    """A quota's open: its windows by name, in the order they were given."""
    check_name(name, "quota")
    named: list[dict[str, Any]] = []
    for window, lasts in windows.items():
        if isinstance(lasts, CalendarWindow):
            limit = lasts.limit
            if isinstance(limit, bool) or not isinstance(limit, int) or limit < 1:  # pyright: ignore[reportUnnecessaryIsInstance]
                raise InvalidError(f"kv quota {name}: window {window}: a limit of {limit!r}")
            calendar = {"calendar": lasts.calendar, "time_zone": lasts.time_zone}
            named.append({"name": window, "limit": limit, **calendar})
            continue
        count, per = rate_of(lasts)
        named.append({"name": window, "limit": count, "per": per})
    return KvQuotaOpen.encode(name=name, windows=named)


def _allowance_of(body: bytes) -> Allowance:
    answer = KvAllowance.decode(body)
    windows = {
        window.get("name", ""): WindowUse(
            used=window.get("used", 0),
            limit=window.get("limit", 0),
            left=window.get("left", 0),
            resets_at=date_of(window.get("resets_at")),
        )
        for window in answer.get("windows", [])
    }
    return Allowance(
        ok=answer.get("ok", False),
        left=answer.get("left", 0),
        retry_at=date_of(answer.get("retry_at")),
        windows=windows,
    )


class KeyLimit(Branch):
    """What a rate limit and a quota are both asked: whether a use of a key passes."""

    async def allow(self, key: Key, n: int = 1) -> Allowance:
        """Asks for n uses of key, one unless given: all pass or none.

        A quota counts them in every window of key, or in none when one has no
        room. More than a rate limit's burst, or a window's limit, is
        InvalidError.
        """
        return _allowance_of(await self._call("kv.allow", key, n, "write"))

    async def peek(self, key: Key) -> Allowance:
        """The answer one use would get, using nothing."""
        return _allowance_of(await self._call("kv.peek", key, None, "read"))

    async def reset(self, key: Key) -> None:
        """Forgets key, a rate limit's pause of it too, so that its next use starts afresh."""
        await self._call("kv.reset", key, None, "write")

    async def _call(self, method: str, key: Key, n: int | None, idempotence: Idempotence) -> bytes:
        return await call_on(self._parts, method, {"key": key, "n": None if n == 1 else n}, idempotence)


class RateLimit(KeyLimit):
    """A rate of requests a key: open it with ``store.rate_limit(name, rate=...)``."""

    async def allow(self, key: Key, n: int = 1, *, wait: Duration | None = None) -> Allowance:
        """Asks for n requests of key, one unless given: all pass or none.

        More than the burst is InvalidError. With ``wait`` the call waits for
        its turn::

            turn = await api.allow("account-1", wait="10s")  # turn.ok, turn.retry_at

        Who came first goes first, whichever process of the store it came from,
        and a call that does not wait is refused while others do. One whose
        turn cannot come within the wait, as when the key is paused for longer,
        is answered at once with its ``retry_at``. A task cancelled while it
        waits uses nothing. Inside a transaction a wait is InvalidError. Past
        512 calls of this program that wait, one more is answered without
        waiting.
        """
        from .sql import inside_database_tx
        from .tx import inside_store_tx

        if wait is None:
            return await super().allow(key, n)
        what = f"kv rate limit {self.name}: key {key!r}: a wait for a turn"
        if inside_store_tx() or inside_database_tx():
            raise mistake("tx/slow-call", f"{what} inside a transaction would keep its writer meanwhile")
        fields = {"key": key, "n": None if n == 1 else n, "wait": ms(wait, what)}
        return _allowance_of(await call_on(self._parts, "kv.allow", fields, "write"))

    async def pause(self, key: Key, *, until: Duration | datetime) -> None:
        """Lets no request of key through before until, a datetime or a span from now, whoever asks.

        It is what a service that answered 429 asked for:
        ``await api.pause("account-1", until=retry_at)``. A shorter pause than the
        key's changes nothing, and reset ends it. It is on disk when this returns.
        """
        if isinstance(until, datetime):
            # a pause ends no earlier than asked, and the wire carries whole milliseconds
            ends = {"expires_at": unix_ms(until + timedelta(microseconds=999), "a pause's end")}
        else:
            ends = {"ttl": ms(until, "a pause")}
        await call_on(self._parts, "kv.pause", {"key": key, **ends}, "write")


class Quota(KeyLimit):
    """Uses by key in named windows: open it with ``store.quota(name, daily="100/1d")``."""

    async def charge(self, key: Key, n: int) -> Allowance:
        """Counts n uses in key's every window, past their limits too: a cost known once the work is done.

        The answer is how key stands after it, its ``ok`` whether one use more would pass.
        """
        return _allowance_of(await self._call("kv.charge", key, n, "write"))

    async def refund(self, key: Key, n: int = 1, *, of: Allowance | None = None) -> None:
        """Gives n uses back, one unless given, and never below none.

        With ``of``, what the allow or the charge answered, they go to the
        windows they were counted in, and a window that reset since is left
        alone; without it, to every window of key as it is now::

            held = await tokens.allow("team-1", 400)
            await tokens.refund("team-1", 400 - used, of=held)
        """
        windows = None if of is None else _counted_in(f"kv quota {self.name}: a refund", of)
        fields = {"key": key, "n": None if n == 1 else n, "windows": windows}
        await call_on(self._parts, "kv.refund", fields, "write")


def _counted_in(what: str, answer: Allowance) -> list[dict[str, Any]]:
    """The windows an answer's uses were counted in, as a refund names them."""
    if not answer.windows:
        raise InvalidError(f"{what} of an answer without windows: give it what the quota's allow or charge answered")
    return [
        {"name": name, "resets_at": None if window.resets_at is None else unix_ms(window.resets_at)}
        for name, window in answer.windows.items()
    ]
