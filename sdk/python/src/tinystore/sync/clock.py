"""A test's clock: the time a private server opened with ``clock`` runs on.

Written by tools/write_sync.py from clock.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING

from ..clock import Clock as _Clock
from ._bridge import Handle

if TYPE_CHECKING:
    from datetime import datetime

    from .._time import Duration

__all__ = ["Clock"]


class Clock(Handle, of=_Clock):
    """The clock of a store opened with ``private=True, clock=...``.

    Moving it forward expires keys, makes jobs due and ages records at once;
    a store on the system's time refuses it with InvalidError::

        store = tinystore.open(dir, private=True, clock=datetime(2026, 10, 9, 9, tzinfo=UTC))
        store.clock.advance("1h")
    """

    def now(self) -> datetime:
        """The time the server's clock reads."""
        return self._bridge.wait(self._it.now)

    def advance(self, by: Duration) -> datetime:
        """Moves the clock forward by a while, and gives the time it then reads."""
        return self._bridge.wait(self._it.advance, by)

    def set(self, to: datetime) -> datetime:
        """Sets the clock to a time, which may not be before its own, and gives it."""
        return self._bridge.wait(self._it.set, to)
