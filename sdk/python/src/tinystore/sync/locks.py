"""Locks and semaphores, as docs/guides/locks/README.md has them.

Written by tools/write_sync.py from locks.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING

from ..locks import Breaker, KeyState, Lease, Permit, Priority
from ..locks import Holding as _Holding
from ..locks import Lock as _Lock
from ..locks import Semaphore as _Semaphore
from ._bridge import Block, Handle

if TYPE_CHECKING:
    from types import TracebackType

    from .._time import Duration
    from .._wire.codec import Key

__all__ = ["Breaker", "Holding", "KeyState", "Lease", "Lock", "Permit", "Priority", "Semaphore"]


class Holding[V](Handle, of=_Holding):
    """A hold of a key for the block of a ``with``, which gives what the block holds it by.

    A lease lost while the block runs does not stop it, since nothing stops a thread: the
    block's end is LostError, since another holder may have run beside it.
    """

    def __enter__(self) -> V:
        self._block = Block[V](self._bridge, self._it)
        return self._block.enter()

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> bool | None:
        return self._block.leave(kind, error, trace)


class Lock(Handle, of=_Lock):
    """Keys held one holder at a time: ``store.lock(name)``."""

    @property
    def name(self) -> str:
        return self._it.name

    def hold(self, key: Key, *, wait: Duration = "10s") -> Holding[Lease]:
        """Waits for key in line and holds it through the block: ``with invoices.hold(id) as lease:``.

        A key still held after wait is InUseError; a lease lost while the
        block ran is LostError, though the block succeeded.
        """
        return self._bridge.wrap(self._it.hold(key, wait=wait))

    def try_hold(self, key: Key) -> Holding[Lease | None]:
        """Holds key through the block if nobody holds it; the lease is None when somebody does."""
        return self._bridge.wrap(self._it.try_hold(key))


class Semaphore(Handle, of=_Semaphore):
    """Keys held by up to their limit at a time: ``store.semaphore(name, limit=3)``."""

    @property
    def name(self) -> str:
        return self._it.name

    @property
    def limit(self) -> int:
        return self._it.limit

    def state(self, key: Key) -> KeyState:
        """How key stands now: up or down and since when, its last failed hold, how many wait and hold it::

        state = cabinet.state("requests")
        if not state.up:
            print(f"the cabinet is down since {state.down_since}")
        """
        return self._bridge.wait(self._it.state, key)

    def hold(
        self, key: Key, *, wait: Duration = "10s", priority: Priority = "urgent", timeout: Duration | None = None
    ) -> Holding[Permit]:
        """Waits for one of key's places in line and holds it through the block.

        In the background it waits behind every urgent hold and takes no more
        than the semaphore's ``background`` places; past ``timeout`` from the
        grant the place goes to the next in line and the block ends LostError::

            with cabinet.hold("requests", priority="background", timeout="15s"):
                sync()
        """
        return self._bridge.wrap(self._it.hold(key, wait=wait, priority=priority, timeout=timeout))

    def try_hold(
        self, key: Key, *, priority: Priority = "urgent", timeout: Duration | None = None
    ) -> Holding[Permit | None]:
        """Holds one of key's places through the block if one is free; None when none is."""
        return self._bridge.wrap(self._it.try_hold(key, priority=priority, timeout=timeout))
