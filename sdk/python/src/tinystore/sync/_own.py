"""The one loop under every store that ``tinystore.sync`` opens in a process, on one daemon thread.

It starts with the first call that needs it and runs until the process ends.
A fork copies neither the thread nor the connections, so the handles made
before one refuse every call in the child, where a new open starts a new loop.
"""

from __future__ import annotations

import asyncio
import atexit
import contextlib
import os
import sys
import threading
import weakref
from concurrent.futures import Future, ThreadPoolExecutor
from functools import partial
from typing import TYPE_CHECKING, Any

from .._threads import Threads
from ..errors import ClosedError
from ._bridge import Bridge

if TYPE_CHECKING:
    from collections.abc import Awaitable, Callable

    from ..store import Store

_LEAVES = 5.0
"""How long the end of the process waits for the stores still open to close, in seconds."""

_FORKS = 1.0
"""How long a fork waits for the loop to stand still, in seconds."""


class _Daemons(ThreadPoolExecutor):
    """The loop's blocking work, on daemon threads.

    The standard executor takes nothing once the main thread has ended, and a
    store the program left open closes after that. Two threads stay ready,
    since an interpreter that is ending starts none.
    """

    def __init__(self) -> None:
        super().__init__(max_workers=1)
        self._threads_ready = Threads(kept=2)
        self._threads_ready.keep_ready()

    def submit[**P, R](self, fn: Callable[P, R], /, *args: P.args, **kwargs: P.kwargs) -> Future[R]:
        ended: Future[R] = Future()

        def job() -> None:
            if not ended.set_running_or_notify_cancel():
                return
            try:
                answer = fn(*args, **kwargs)
            except BaseException as err:
                ended.set_exception(err)
            else:
                ended.set_result(answer)

        self._threads_ready.run(job)
        return ended


class Own(Bridge):
    """The bridge to the loop this module runs, started by the first call over it."""

    _awaited_there = False

    def __init__(self) -> None:
        self._loop = None
        self._thread: threading.Thread | None = None
        self._starting = threading.Lock()
        self._forked_from: int | None = None
        self._stores: weakref.WeakSet[Store] = weakref.WeakSet()

    def loop(self) -> asyncio.AbstractEventLoop:
        if self._forked_from is not None:
            raise ClosedError(
                f"the store was opened in process {self._forked_from}, before this one was forked from it: "
                "open it again here, in celery's worker_process_init or gunicorn's post_fork"
            )
        if self._loop is not None:
            return self._loop
        with self._starting:
            return self._loop or self._started()

    def _started(self) -> asyncio.AbstractEventLoop:
        # a Windows named pipe and a child's stdio need the Proactor loop, whatever policy the program set
        loop = asyncio.ProactorEventLoop() if sys.platform == "win32" else asyncio.SelectorEventLoop()
        loop.set_default_executor(_Daemons())
        Bridge._by_loop[id(loop)] = self
        self._thread = threading.Thread(target=loop.run_forever, name="tinystore loop", daemon=True)
        self._thread.start()
        self._loop = loop
        return loop

    def opened(self, opening: Callable[..., Awaitable[Store]], /, *args: Any, **options: Any) -> Any:
        """Opens a store, which the end of the process closes unless the program does."""
        store: Store = self.wait_for(partial(opening, *args, **options), cleanup=lambda made: made.close())
        self._stores.add(store)
        return self.wrap(store)

    def leave(self) -> None:
        """Closes the stores still open, so that what they hold for a later write is kept, and ends the loop."""
        loop = self._loop
        if loop is None or self._forked_from is not None:
            return

        async def close() -> None:
            closing = (store.close() for store in list(self._stores))
            await asyncio.wait_for(asyncio.gather(*closing, return_exceptions=True), _LEAVES)

        with contextlib.suppress(Exception):
            self.wait_for(close)
        with contextlib.suppress(RuntimeError):
            loop.call_soon_threadsafe(loop.stop)
        if self._thread is not None:
            self._thread.join(1.0)

    def hold_still(self) -> Callable[[], None]:
        """Keeps the loop from running until the call it gives, so that a fork copies no lock it holds."""
        if self._loop is None or self._thread is threading.current_thread():
            return lambda: None
        still, over = threading.Event(), threading.Event()

        def stand() -> None:
            still.set()
            over.wait(_FORKS)

        with contextlib.suppress(RuntimeError):
            self._loop.call_soon_threadsafe(stand)
            still.wait(_FORKS)
        return over.set

    def forked(self, parent: int) -> bool:
        """Says in a fork's child that the loop stayed in its parent; False for one that had not started."""
        if self._loop is None:
            self._starting = threading.Lock()
            return False
        self._forked_from = parent
        return True


class _Process:
    """The process's own bridge, and what a fork and the end of the process do with it."""

    def __init__(self) -> None:
        self.own = Own()
        self._left: list[Own] = []
        """the parents' bridges, kept: an end of theirs in this process would touch what the parent still uses"""
        self._go_on: Callable[[], None] = lambda: None
        self._pid = os.getpid()
        atexit.register(self._leave)
        if sys.platform != "win32":  # pyright knows a platform only by this test
            os.register_at_fork(before=self._before, after_in_parent=self._after, after_in_child=self._in_child)

    def _leave(self) -> None:
        self.own.leave()

    def _before(self) -> None:
        self._go_on = self.own.hold_still()

    def _after(self) -> None:
        self._go_on()

    def _in_child(self) -> None:
        parent, self._pid = self._pid, os.getpid()
        if self.own.forked(parent):
            self._left.append(self.own)
            self.own = Own()


_process = _Process()


def own() -> Own:
    """The bridge every store of this process opens on."""
    return _process.own
