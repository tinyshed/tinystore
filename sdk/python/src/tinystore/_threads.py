"""Plain functions beside an event loop, each run in a thread while the loop goes on.

A program hands the SDK its functions: a job's handler, a transaction's. An
``async def`` runs on the loop. A plain one may block, in an ORM or in
``requests``, so it runs in a thread, and the loop awaits its end::

    the loop      ── await in_thread(refresh, account) ─────────── its answer ──
    a thread         └─ refresh(account) … run.step("sync", …) ─┘

The threads are daemons, so that a function that never returns keeps no
program from ending.
"""

from __future__ import annotations

import asyncio
import contextvars
import functools
import inspect
import os
import queue
import sys
import threading
from typing import TYPE_CHECKING, Any, cast

from .errors import CallCancelledError, InvalidError

if TYPE_CHECKING:
    from collections.abc import Awaitable, Callable

_IDLE = 10.0
"""How long a thread waits for another function before it ends, in seconds."""


class Threads:
    """Daemon threads, each kept a moment after its function for the next one, and ``kept`` of them for good."""

    def __init__(self, kept: int = 0) -> None:
        self._kept = kept
        self._jobs: queue.SimpleQueue[Callable[[], None]] = queue.SimpleQueue()
        self._lock = threading.Lock()
        self._free = 0
        """the threads that wait, less the functions on their way to them"""

    def run(self, job: Callable[[], None]) -> None:
        """Runs job, which raises nothing, in a thread that waits, or in a new one."""
        with self._lock:
            waits = self._free > 0
            if waits:
                self._free -= 1
        if waits:
            self._jobs.put(job)
            return
        try:
            threading.Thread(target=self._work, args=(job,), name="tinystore function", daemon=True).start()
        except RuntimeError:
            # the interpreter is ending and starts no thread: the next one free takes it
            with self._lock:
                self._free -= 1
            self._jobs.put(job)

    def keep_ready(self) -> None:
        """Starts the threads kept for good, for the work of a close while the interpreter ends."""
        for _ in range(self._kept):
            threading.Thread(target=self._work, args=(lambda: None,), name="tinystore function", daemon=True).start()

    def forget(self) -> None:
        """Counts no thread: a fork's child has none of its parent's."""
        self._jobs, self._lock, self._free = queue.SimpleQueue(), threading.Lock(), 0

    def _work(self, job: Callable[[], None]) -> None:
        while True:
            job()
            with self._lock:
                self._free += 1
            found = self._next()
            if found is None:
                return
            job = found

    def _next(self) -> Callable[[], None] | None:
        while True:
            try:
                return self._jobs.get(timeout=_IDLE)
            except queue.Empty:
                with self._lock:
                    # a function on its way to this thread leaves none free
                    if self._free > self._kept:
                        self._free -= 1
                        return None


threads = Threads()
"""The threads plain functions run in."""
if sys.platform != "win32":  # pyright knows a platform only by this test
    os.register_at_fork(after_in_child=threads.forget)


def is_async(fn: object) -> bool:
    """Whether fn is an async function: an ``async def``, a partial of one, or an object whose call is one."""
    while isinstance(fn, functools.partial):
        fn = cast("functools.partial[Any]", fn).func
    return inspect.iscoroutinefunction(fn) or inspect.iscoroutinefunction(getattr(type(fn), "__call__", None))  # noqa: B004


def check_function(fn: object, what: str) -> None:
    """Refuses what never runs when it is called: no function at all, or one that yields."""
    if not callable(fn):
        hint = ": give the function, not what it returned" if inspect.isawaitable(fn) else ""
        if inspect.iscoroutine(fn):
            fn.close()
        raise InvalidError(f"{what} is a {type(fn).__name__}, not a function{hint}")
    if inspect.isgeneratorfunction(fn) or inspect.isasyncgenfunction(fn):
        raise InvalidError(f"{what} yields, and a function that yields runs nothing when it is called")


def check_plain(fn: object, what: str) -> None:
    """Refuses an async function where only a plain one is called, before its coroutine would be dropped."""
    check_function(fn, what)
    if is_async(fn):
        raise InvalidError(f"{what} is an async function, and a plain one is called here")


class Running:
    """A plain function's run in its thread, and what lets the loop stop it.

    Nothing stops a thread. A stop cancels the call of the store that the
    function waits in, or the next one it makes, once, as a cancel reaches a
    task at its next await: that call is CallCancelledError.
    """

    def __init__(self) -> None:
        self._calls: list[asyncio.Task[Any]] = []
        self._stopping = False

    def waits_for(self, call: asyncio.Task[Any]) -> None:
        """The function waits in a call, an inner one among them; the loop says so as it begins it."""
        self._calls = [*(each for each in self._calls if not each.done()), call]
        if self._stopping:
            self._stopping = False
            call.cancel()

    def stop(self) -> None:
        waiting = [each for each in self._calls if not each.done()]
        if waiting:
            waiting[-1].cancel()
        else:
            self._stopping = True


_here = threading.local()


def running_here() -> Running | None:
    """The run of a plain function whose thread this is."""
    return getattr(_here, "running", None)


def settle(future: asyncio.Future[Any], answer: Any, error: BaseException | None) -> None:
    """Ends a future of another thread's loop."""

    def end() -> None:
        if future.done():
            return
        if error is None:
            future.set_result(answer)
        else:
            future.set_exception(error)

    try:
        future.get_loop().call_soon_threadsafe(end)
    except RuntimeError:
        # the loop closed: nobody is left to answer
        return


def raisable(error: BaseException) -> Exception:
    """An error a task may end with: SystemExit would end the loop, and a future takes no StopIteration."""
    if isinstance(error, Exception) and not isinstance(error, StopIteration):
        return error
    made = RuntimeError(f"the function raised {type(error).__name__}: {error}")
    made.__cause__ = error
    return made


async def in_thread(fn: Callable[..., Any], *args: Any, grace: float | None = None) -> Any:
    """Runs fn in a thread and gives what it returns, its contextvars the caller's.

    A cancel stops the function at its next call of the store. Without
    ``grace`` nobody waits for it after that. With it, its end is waited for
    that many seconds and what it returned is given all the same, as a task
    that catches its cancel returns.
    """
    ended: asyncio.Future[Any] = asyncio.get_running_loop().create_future()
    running = Running()
    context = contextvars.copy_context()

    def body() -> None:
        _here.running = running
        try:
            answer = context.run(fn, *args)
        except BaseException as err:
            settle(ended, None, raisable(err))
        else:
            settle(ended, answer, None)
        finally:
            _here.running = None

    threads.run(body)
    try:
        await asyncio.wait((ended,))
    except asyncio.CancelledError:
        running.stop()
        # an error nobody waits for is no news once its caller gave up
        ended.add_done_callback(lambda _: ended.cancelled() or ended.exception())
        if grace is None:
            raise
        await asyncio.wait((ended,), timeout=grace)
        if not ended.done() or isinstance(ended.exception(), CallCancelledError):
            raise
    return ended.result()


def awaited(fn: Callable[..., Any], what: str, grace: float | None = None) -> Callable[..., Awaitable[Any]]:
    """A program's function as the loop awaits it: an async one as it is, any other called in a thread.

    What a plain function gives back may be awaitable, a lambda's around an
    async one: it is awaited on the loop, where the handles it was given
    answer with awaitables too.
    """
    check_function(fn, what)
    if is_async(fn):
        return fn

    async def called(*args: Any) -> Any:
        from .sync._bridge import Bridge

        bridge = Bridge.of(asyncio.get_running_loop())
        answer = await in_thread(fn, *(bridge.wrap(arg) for arg in args), grace=grace)
        return await answer if inspect.isawaitable(answer) else answer

    return called
