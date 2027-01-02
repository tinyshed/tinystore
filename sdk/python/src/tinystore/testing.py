"""What a test needs of a store: one of its own, the calls a block made, and a check run in many orders.

from tinystore.testing import open_temp, record_calls, shuffle_calls

async with open_temp(clock=datetime(2026, 11, 19, 9, tzinfo=UTC)) as store:
    await store.clock.advance("1h")
    async with record_calls(store) as calls:
        await client.get("/documents")
    assert len(calls) < 10, calls.summary()
"""

from __future__ import annotations

import asyncio
import shutil
import tempfile
import time
from pathlib import Path
from typing import TYPE_CHECKING, Any

from ._calls import CallSum
from ._orders import Orders
from ._recording import Call, Calls, Recording
from .errors import InUseError, InvalidError
from .store import Store, link_of, opened_as

if TYPE_CHECKING:
    from collections.abc import Awaitable, Callable, Generator
    from types import TracebackType

    from ._connection import Link

_LET_GO = 1.0
"""How long a removal tries again while a file stays held: Windows lets go of a closed file a moment late."""


class TempStore(Store):
    """A store in a directory of its own, which its close removes."""

    def __init__(self, link: Link, directory: Path, orders: Orders | None = None) -> None:
        super().__init__(link)
        self._orders = orders
        if orders is not None:
            link.gated = lambda connection: orders.gate(connection.session)
        self.dir = directory
        """The store's directory, for a test that looks at its files."""

    async def close(self) -> None:
        """Closes the store, then removes its directory.

        A file still held a second after the close is a handle the test
        leaked, and fails the close with InUseError rather than leave the
        directory behind unsaid.
        """
        if self._orders is not None:
            self._orders.let_all()
        await super().close()
        await _removed(self.dir)


class _Opening:
    """An open_temp, awaited for the store or entered with ``async with``, which closes it at the end."""

    def __init__(self, options: dict[str, Any], orders: Orders | None) -> None:
        self._options = options
        self._orders = orders
        self._store: TempStore | None = None

    def __await__(self) -> Generator[Any, None, TempStore]:
        return self._open().__await__()

    async def __aenter__(self) -> TempStore:
        self._store = await self._open()
        return self._store

    async def __aexit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        if self._store is not None:
            await self._store.close()

    async def _open(self) -> TempStore:
        directory = Path(tempfile.mkdtemp(prefix="tinystore-"))
        options: dict[str, Any] = {"embedded": not self._options.get("private", False), **self._options}
        try:
            return await opened_as(lambda link: TempStore(link, directory, self._orders), directory, **options)
        except BaseException:
            await _removed(directory)
            raise


def open_temp(*, order: int | None = None, faults: bool = False, **options: Any) -> _Opening:
    """Opens a store in a new, empty directory under the system's temporary one, which its close removes.

    The directory is named ``tinystore-`` and a random part (contract
    STORE-12). It opens embedded, the core in this process, unless
    ``private=True`` asks for a child; every keyword of ``open`` passes
    through, ``clock`` among them. Await it for the store, or enter it with
    ``async with``, which closes the store at the end.

    - ``order``: holds every request and every answer, and lets one go at a
      time, the one this seed picks among those a real server could give next:
      the same seed gives the same order. ``shuffle_calls`` runs a check under many.
    - ``faults``: with ``order``, loses a write's answer after its commit now
      and then, which the program sees as OutcomeUnknownError.
    """
    if order is None and faults:
        raise InvalidError("open_temp: faults come in an order: give its seed, order=1, faults=True")
    return _Opening(options, None if order is None else _orders_of(order, faults))


def _orders_of(seed: int, faults: bool) -> Orders:
    if seed < 0:
        raise InvalidError(f"the seed {seed}: a whole number, 0 or more")
    return Orders(seed, faults)


def record_calls(store: Store) -> Recording:
    """Keeps every call the store gets while the block runs, in the order they were made.

    So that a test can say how many a request may make::

        async with record_calls(store) as calls:
            await client.get("/documents")
        assert len(calls) < 10, calls.summary()

    It counts what the program asked of the store and not what the SDK does
    for itself: the open of a handle, a logger's write, a lock's renewal.
    """
    return Recording(link_of(store))


async def shuffle_calls(
    check: Callable[[TempStore], Awaitable[object]],
    *,
    runs: int | None = None,
    seed: int | None = None,
    faults: bool = False,
    **options: Any,
) -> None:
    """Runs a check many times, each on a new store whose answers come in another order.

    It stops at the first run that fails: the check's own error is raised,
    with a note of the seed that gives the same order again and the calls in
    the order they went::

        async def one_build(store: TempStore) -> None:
            get = keeper(store.bucket("kept"), build)
            await asyncio.gather(get("k"), get("k"), get("k"))
            assert builds == 1

        await shuffle_calls(one_build, runs=200)

    Only the store's calls are ordered: a fetch or a timer comes when it comes.

    - ``runs``: how many orders to try: 100 unless given, or 1 with a seed.
    - ``seed``: the first run's, 1 unless given; each run after it takes the next.
    - ``faults``: loses a write's answer after its commit now and then, which
      the program sees as OutcomeUnknownError.

    Every keyword of ``open`` passes through, to the store of each run.
    """
    runs = (100 if seed is None else 1) if runs is None else runs
    first = 1 if seed is None else seed
    if runs < 1:
        raise InvalidError(f"shuffle_calls: runs {runs}: a whole number, 1 or more")
    # no order waits for the disk, and a run that did would take several times as long
    options = {"durability": "os", **options}
    for run in range(runs):
        orders = _orders_of(first + run, faults)
        async with _Opening(options, orders) as store:
            try:
                await check(store)
            except BaseException as err:
                again = f"seed={first + run}{', faults=True' if faults else ''}"
                err.add_note(
                    f"failed on run {run + 1} of {runs}; the same order again: shuffle_calls(…, {again})\n"
                    + "\n".join(("the calls in the order they went:", *(f"  {line}" for line in orders.lines)))
                )
                raise


async def _removed(directory: Path) -> None:
    deadline = time.monotonic() + _LET_GO
    while True:
        try:
            shutil.rmtree(directory)
            return
        except FileNotFoundError:
            return
        except OSError as err:
            if time.monotonic() > deadline:
                raise InUseError(f"open_temp {directory}: a file stays held after the store closed: {err}") from err
            await asyncio.sleep(0.02)


__all__ = ["Call", "CallSum", "Calls", "TempStore", "open_temp", "record_calls", "shuffle_calls"]
