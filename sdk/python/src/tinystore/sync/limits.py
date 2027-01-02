"""May this request pass.

Written by tools/write_sync.py from limits.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING

from ..limits import Allowance, CalendarWindow, WindowUse
from ..limits import KeyLimit as _KeyLimit
from ..limits import Quota as _Quota
from ..limits import RateLimit as _RateLimit
from .kv import Branch

if TYPE_CHECKING:
    from datetime import datetime

    from .._time import Duration
    from .._wire.codec import Key

__all__ = ["Allowance", "CalendarWindow", "KeyLimit", "Quota", "RateLimit", "WindowUse"]


class KeyLimit(Branch, of=_KeyLimit):
    """What a rate limit and a quota are both asked: whether a use of a key passes."""

    def allow(self, key: Key, n: int = 1) -> Allowance:
        """Asks for n uses of key, one unless given: all pass or none.

        A quota counts them in every window of key, or in none when one has no
        room. More than a rate limit's burst, or a window's limit, is
        InvalidError.
        """
        return self._bridge.wait(self._it.allow, key, n)

    def peek(self, key: Key) -> Allowance:
        """The answer one use would get, using nothing."""
        return self._bridge.wait(self._it.peek, key)

    def reset(self, key: Key) -> None:
        """Forgets key, a rate limit's pause of it too, so that its next use starts afresh."""
        return self._bridge.wait(self._it.reset, key)


class RateLimit(KeyLimit, of=_RateLimit):
    """A rate of requests a key: open it with ``store.rate_limit(name, rate=...)``."""

    def allow(self, key: Key, n: int = 1, *, wait: Duration | None = None) -> Allowance:
        """Asks for n requests of key, one unless given: all pass or none.

        More than the burst is InvalidError. With ``wait`` the call waits for
        its turn::

            turn = api.allow("account-1", wait="10s")  # turn.ok, turn.retry_at

        Who came first goes first, whichever process of the store it came from,
        and a call that does not wait is refused while others do. One whose
        turn cannot come within the wait, as when the key is paused for longer,
        is answered at once with its ``retry_at``. A task cancelled while it
        waits uses nothing. Inside a transaction a wait is InvalidError. Past
        512 calls of this program that wait, one more is answered without
        waiting.
        """
        return self._bridge.wait(self._it.allow, key, n, wait=wait)

    def pause(self, key: Key, *, until: Duration | datetime) -> None:
        """Lets no request of key through before until, a datetime or a span from now, whoever asks.

        It is what a service that answered 429 asked for:
        ``api.pause("account-1", until=retry_at)``. A shorter pause than the
        key's changes nothing, and reset ends it. It is on disk when this returns.
        """
        return self._bridge.wait(self._it.pause, key, until=until)


class Quota(KeyLimit, of=_Quota):
    """Uses by key in named windows: open it with ``store.quota(name, daily="100/1d")``."""

    def charge(self, key: Key, n: int) -> Allowance:
        """Counts n uses in key's every window, past their limits too: a cost known once the work is done.

        The answer is how key stands after it, its ``ok`` whether one use more would pass.
        """
        return self._bridge.wait(self._it.charge, key, n)

    def refund(self, key: Key, n: int = 1, *, of: Allowance | None = None) -> None:
        """Gives n uses back, one unless given, and never below none.

        With ``of``, what the allow or the charge answered, they go to the
        windows they were counted in, and a window that reset since is left
        alone; without it, to every window of key as it is now::

            held = tokens.allow("team-1", 400)
            tokens.refund("team-1", 400 - used, of=held)
        """
        return self._bridge.wait(self._it.refund, key, n, of=of)
