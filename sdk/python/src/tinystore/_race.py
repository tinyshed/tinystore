"""A write made at the version it read, made again when another write came first.

An update of a key or of a config, or a transaction's commit: as the core's
crates/tinystore/src/race.rs has it, which says why, by its numbers.
"""

from __future__ import annotations

import asyncio
import random
import time

PATIENCE = 30.0
"""The seconds a write may go on losing, which a test shortens."""

_LEAST_TRIES = 8
"""The tries it has however long they take, as a slow function of the program's takes."""

_DOUBLINGS = 7
"""The window a pause is picked from doubles this many times at most, to 128 ms."""


class Race:
    """The tries one write has lost, and since when."""

    def __init__(self) -> None:
        self._lost = 0
        self._since: float | None = None

    async def next_try(self) -> bool:
        """Waits before the next try of a write that lost one; False once it gives up.

        The wait is a time chance picks, so that callers in step part, and a
        cancel of the caller's task ends it.
        """
        now = time.monotonic()
        if self._since is None:
            self._since = now
        self._lost += 1
        if self._lost >= _LEAST_TRIES and now - self._since >= PATIENCE:
            return False
        await asyncio.sleep(random.random() * 2 ** min(self._lost, _DOUBLINGS) / 1000)
        return True
