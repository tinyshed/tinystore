"""A store for a test without asyncio: a directory of its own, the core in this process, removed at close.

from tinystore.sync.testing import open_temp

with open_temp(clock=datetime(2026, 11, 19, 9, tzinfo=UTC)) as store:
    store.clock.advance("1h")
"""

from __future__ import annotations

from contextlib import contextmanager
from typing import TYPE_CHECKING, Any

from .. import testing as _testing
from ._bridge import bare
from ._own import own
from .store import Store

if TYPE_CHECKING:
    from collections.abc import Generator
    from pathlib import Path


class TempStore(Store, of=_testing.TempStore):
    """A store in a directory of its own, which its close removes."""

    @property
    def dir(self) -> Path:
        """The store's directory, for a test that looks at its files."""
        return self._it.dir


def open_temp(**options: Any) -> TempStore:
    """Opens a store in a new, empty directory under the system's temporary one, which its close removes.

    As ``tinystore.testing.open_temp`` does, the core in this process unless
    ``private=True`` asks for a child. ``with open_temp() as store`` closes it
    at the block's end.
    """

    async def opening() -> _testing.TempStore:
        return await _testing.open_temp(**options)

    return own().opened(opening)


@contextmanager
def record_calls(store: Store) -> Generator[_testing.Calls]:
    """Keeps every call the store gets while the block runs, of every thread, in the order they were made.

    As ``tinystore.testing.record_calls`` does; where the program made a call
    is not known here, since a thread's calls are made on the loop::

        with record_calls(store) as calls:
            client.get("/documents")
        assert len(calls) < 10, calls.summary()
    """
    bridge = store._bridge  # pyright: ignore[reportPrivateUsage]
    recording = _testing.record_calls(bare(store))
    calls = bridge.wait(recording.__aenter__)
    try:
        yield calls
    finally:
        bridge.wait(recording.__aexit__, None, None, None)


__all__ = ["TempStore", "open_temp", "record_calls"]
