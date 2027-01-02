"""How a thread without an event loop uses what lives on one.

Every handle of ``tinystore.sync`` holds the async handle it stands for and a
bridge to the loop that one lives on. A call goes over as its coroutine, and
the thread waits for its end::

    a thread                                the loop
    settings.get("theme") ── a task ──────▶ await settings.get("theme")
      waits, and runs what the call hands it ◀── a function the program gave
    "dark" ◀──────────────── its answer ───

So the protocol and every engine's rules are written once, in the async
modules, and ``tools/write_sync.py`` writes the handles here from them.
"""

from __future__ import annotations

import asyncio
import contextlib
import contextvars
import inspect
import queue
import sys
import threading
import weakref
from collections.abc import Callable, Iterator, Mapping
from dataclasses import fields, is_dataclass
from functools import partial
from typing import TYPE_CHECKING, Any, ClassVar, Self, cast

from .._threads import Running, check_plain, in_thread, raisable, running_here, settle
from ..errors import CallCancelledError, ClosedError, InvalidError, mistake

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Awaitable
    from types import TracebackType

_LOOKS_EVERY = 0.1
"""How often a wait of Windows's main thread looks for a Ctrl-C, which wakes no lock there, in seconds."""

_GIVES_UP = 2.0
"""How long an interrupted call is waited for once it was cancelled, in seconds."""

_AHEAD = 0.002
"""How long a walk collects the items at hand for one trip to the loop, in seconds."""

_MOST_AHEAD = 500
"""The items one trip brings at most."""

type _Cleanup = Callable[[Any], Awaitable[Any]]
"""What lets go of an answer that came after its caller gave up."""


class _Waiter:
    """A thread waiting for a call: the functions the call hands it to run, then None once the call ended."""

    __slots__ = ("inbox", "over", "task")

    def __init__(self) -> None:
        self.inbox: queue.SimpleQueue[Callable[[], None] | None] = queue.SimpleQueue()
        self.over = False
        """set on the loop as the call ends: a function it left behind runs in a thread of its own"""
        self.task: asyncio.Task[Any] | None = None

    def next(self) -> Callable[[], None] | None:
        if sys.platform != "win32" or threading.current_thread() is not threading.main_thread():
            return self.inbox.get()
        while True:
            with contextlib.suppress(queue.Empty):
                return self.inbox.get(timeout=_LOOKS_EVERY)


_waiter: contextvars.ContextVar[_Waiter | None] = contextvars.ContextVar("tinystore sync waiter", default=None)
"""The thread that waits for the call a task of the loop works for."""


class Bridge:
    """The way from threads to one loop, and back to them for the functions a program gives."""

    _awaited_there: ClassVar[bool] = True
    """whether a program's own coroutines run on the loop, and may await what the handles answer there"""
    _by_loop: ClassVar[weakref.WeakValueDictionary[int, Bridge]] = weakref.WeakValueDictionary()
    """each bridge by the id of its loop, which it keeps alive and the id so its own"""

    def __init__(self, loop: asyncio.AbstractEventLoop) -> None:
        self._loop: asyncio.AbstractEventLoop | None = loop
        Bridge._by_loop[id(loop)] = self

    @classmethod
    def of(cls, loop: asyncio.AbstractEventLoop) -> Bridge:
        """The bridge to a loop: a program's own, or the one ``tinystore.sync`` runs."""
        return cls._by_loop.get(id(loop)) or Bridge(loop)

    def loop(self) -> asyncio.AbstractEventLoop:
        """The loop the calls run on."""
        assert self._loop is not None
        return self._loop

    def refuse(self) -> bool:
        """Refuses a call from inside a running loop, which it would block.

        True on the bridge's own loop when that is the program's: a plain
        function may have given back an awaitable made with the handles of
        this module, which then answer with awaitables.
        """
        try:
            running = asyncio.get_running_loop()
        except RuntimeError:
            return False
        if running is self._loop and self._awaited_there:
            return True
        raise mistake(
            "sync/inside-loop", "tinystore.sync is called inside a running event loop, which the call would block"
        )

    def wait(self, call: Callable[..., Awaitable[Any]], /, *args: Any, **options: Any) -> Any:
        """Runs an async call on the loop, and waits for its answer."""
        return self.wait_for(partial(call, *args, **options))

    def wait_for(
        self, call: Callable[[], Awaitable[Any]], *, cleanup: _Cleanup | None = None, stoppable: bool = True
    ) -> Any:
        """Runs an async call on the loop, and waits for its answer, running here what the call hands over.

        An interrupt cancels the call, and ``cleanup`` lets go of an answer
        that came all the same. A call that lets something go is not
        ``stoppable``: the stop of a job's run leaves it alone.
        """
        if self.refuse():
            return call()
        waiter = _Waiter()
        running = running_here() if stoppable else None
        self._send(self._begin, waiter, call, running)
        try:
            while (piece := waiter.next()) is not None:
                piece()
        except BaseException:
            self._give_up(waiter, cleanup)
            raise
        task = waiter.task
        assert task is not None
        if task.cancelled():
            why = "" if running is None else ": the job's run it belongs to was stopped"
            raise CallCancelledError(f"the call was cancelled{why}")
        return task.result()

    def run(self, fn: Callable[..., Any], /, *args: Any, **options: Any) -> Any:
        """Runs a plain call of a handle on the loop, where it starts what it keeps running there."""
        if self.refuse():
            return fn(*args, **options)

        async def call() -> Any:
            return fn(*args, **options)

        return self.wait_for(call)

    def walk(self, items: AsyncIterator[Any], *, ahead: bool = False) -> Any:
        """An async iterator as a plain one; ``ahead`` takes what is at hand of it in one trip."""
        return items if self.refuse() else Walk[Any](self, items, ahead)

    def wrap(self, value: object) -> Any:
        """An async handle as this module's handle of it; any other value as it is."""
        made = _twin_of(type(value))
        return value if made is None else made(value, self)

    def here(self, fn: Any, what: str) -> Any:
        """A program's function as its async call takes it, run in the thread that waits for that call."""
        if fn is None or isinstance(fn, type | _Here):
            return cast("Any", fn)
        check_plain(fn, what)
        return _Here(self, fn, what)

    def relay(self, watcher: Any, what: str) -> _Relay:
        """A program's function as a plain callback of the loop's, which never waits for it."""
        check_plain(watcher, what)
        return _Relay(_Here(self, watcher, what))

    def soon(self, call: Callable[[], Awaitable[Any]]) -> None:
        """Runs an async call on the loop, and waits for nothing."""
        with contextlib.suppress(RuntimeError, ClosedError):
            self._send(lambda: _held(asyncio.ensure_future(_quietly(call))))

    def _send(self, fn: Callable[..., object], *args: Any) -> None:
        try:
            self.loop().call_soon_threadsafe(fn, *args)
        except RuntimeError as err:
            raise ClosedError(f"the loop the store lives on is closed: {err}") from err

    def _begin(self, waiter: _Waiter, call: Callable[[], Awaitable[Any]], running: Running | None) -> None:
        # in a copy of the caller's context, which the task copies in turn
        _waiter.set(waiter)

        async def made() -> Any:
            try:
                return await call()
            finally:
                waiter.over = True

        waiter.task = task = asyncio.ensure_future(made())
        if running is not None:
            running.waits_for(task)
        task.add_done_callback(lambda _: waiter.inbox.put(None))

    def _give_up(self, waiter: _Waiter, cleanup: _Cleanup | None) -> None:
        """Cancels a call whose caller was interrupted, and waits a moment for its end."""

        def ended(task: asyncio.Task[Any]) -> None:
            if task.cancelled() or task.exception() is not None or cleanup is None:
                return
            _held(asyncio.ensure_future(_quietly(partial(cleanup, task.result()))))

        def cancel() -> None:
            task = waiter.task
            assert task is not None
            task.cancel()
            task.add_done_callback(ended)

        self._send(cancel)
        with contextlib.suppress(queue.Empty):
            while waiter.inbox.get(timeout=_GIVES_UP) is not None:
                pass


_cleaning: set[asyncio.Future[Any]] = set()


def _held(task: asyncio.Future[Any]) -> None:
    """Holds a task nobody awaits until it ends, since a loop holds it only weakly."""
    _cleaning.add(task)
    task.add_done_callback(_cleaning.discard)


async def _quietly(call: Callable[[], Awaitable[Any]]) -> None:
    with contextlib.suppress(Exception):
        await call()


class _Here:
    """A program's plain function as an async one: run by the thread that waits for the call it was given to.

    So it finds what it keeps by thread, an ORM's connection, where it left
    it. Once that call is over, as for the build a stale answer starts, it
    runs in a thread of its own. Two of the same function are equal.
    """

    def __init__(self, bridge: Bridge, fn: Callable[..., Any], what: str) -> None:
        self._bridge = bridge
        self._fn = fn
        self._what = what

    def __eq__(self, other: object) -> bool:
        return isinstance(other, _Here) and self._fn == other._fn

    def __hash__(self) -> int:
        return hash(self._fn)

    async def __call__(self, *given: Any) -> Any:
        args = [self._bridge.wrap(each) for each in given]
        waiter = _waiter.get()
        if waiter is None or waiter.over:
            return self._answer(await in_thread(self._fn, *args))
        ended: asyncio.Future[Any] = asyncio.get_running_loop().create_future()
        context = contextvars.copy_context()

        def piece() -> None:
            # an interrupt goes on through the thread it came to, and cancels the call
            try:
                answer = context.run(self._fn, *args)
            except Exception as err:
                settle(ended, None, raisable(err))
            else:
                settle(ended, answer, None)

        waiter.inbox.put(piece)
        return self._answer(await ended)

    def _answer(self, answer: Any) -> Any:
        """What the function gave, refused when it is awaitable: a lambda's around an async one, which nobody awaits."""
        if not inspect.isawaitable(answer):
            return answer
        if inspect.iscoroutine(answer):
            answer.close()
        raise InvalidError(f"{self._what} gave back an awaitable, and nothing of tinystore.sync awaits one")


class _Relay:
    """A callback that hands its calls to a program's function, one at a time and in order."""

    def __init__(self, watcher: _Here) -> None:
        self._watcher = watcher
        self._calls: list[tuple[Any, ...]] = []
        self._calling: asyncio.Task[None] | None = None

    def __call__(self, *args: Any) -> None:
        self._calls.append(args)
        if self._calling is None:
            self._calling = asyncio.ensure_future(self._call_each())

    async def first(self) -> None:
        """Waits for the calls made so far, an error of them its own."""
        if self._calling is not None:
            await self._calling

    async def _call_each(self) -> None:
        failed: Exception | None = None
        while self._calls:
            try:
                await self._watcher(*self._calls.pop(0))
            except Exception as err:
                failed = err
        self._calling = None
        if failed is not None:
            raise failed


class Handle:
    """What every handle of this module is: the async one it stands for, and the bridge to its loop.

    A class says which async class it stands for: ``class Lock(Handle, of=locks.Lock)``.
    """

    def __init__(self, it: Any, bridge: Bridge) -> None:
        self._it = it
        self._bridge = bridge

    def __init_subclass__(cls, of: type | None = None, **options: Any) -> None:
        super().__init_subclass__(**options)
        if of is not None:
            _twins[of] = cls

    def __repr__(self) -> str:
        return f"<tinystore.sync {type(self).__name__}>"


_twins: dict[type, type[Handle]] = {}
"""This module's class of each async one."""

_given: dict[type, type] = {}
"""The async class of each dataclass a program makes with a handle of this module in it."""


def _twin_of(of: type) -> type[Handle] | None:
    return next((_twins[each] for each in of.__mro__ if each in _twins), None)


def stands_for(made: type, of: type) -> None:
    """Says which async dataclass one of this module's is given as."""
    _given[made] = of


def bare(value: Any) -> Any:
    """What a program gave, with each handle of this module as the async one it stands for."""
    if isinstance(value, Handle):
        return value._it  # pyright: ignore[reportPrivateUsage]
    if isinstance(value, list | tuple):
        return [bare(each) for each in cast("list[Any]", value)]
    if isinstance(value, Mapping):
        return {key: bare(each) for key, each in cast("Mapping[Any, Any]", value).items()}
    of = _given.get(type(cast("object", value)))
    if of is None or not is_dataclass(value):
        return value
    return of(**{each.name: bare(getattr(value, each.name)) for each in fields(value)})


class Walk[T](Iterator[T]):
    """An async iterator as a plain one. Left before its end, it lets go of what it read from."""

    def __init__(self, bridge: Bridge, items: AsyncIterator[T], ahead: bool) -> None:
        self._bridge = bridge
        self._items = items.__aiter__()
        self._ahead = ahead
        self._held: list[T] = []
        """what the last trip brought, the next item last"""
        self._failed: Exception | None = None
        self._over = False

    def __iter__(self) -> Self:
        return self

    def __next__(self) -> T:
        if not self._held and self._failed is None and not self._over:
            self._bridge.wait(self._fetch)
        if self._held:
            return self._held.pop()
        failed, self._failed = self._failed, None
        if failed is not None:
            raise failed
        raise StopIteration

    def close(self) -> None:
        """Ends the walk, as the end of its loop does."""
        over, self._over = self._over, True
        self._held.clear()
        if not over:
            self._bridge.wait_for(self._let_go, stoppable=False)

    async def _fetch(self) -> None:
        """Brings the next item, and ahead those that follow without a wait worth the name."""
        found: list[T] = []
        loop = asyncio.get_running_loop()
        until = loop.time() + _AHEAD
        try:
            found.append(await anext(self._items))
            while self._ahead and len(found) < _MOST_AHEAD and loop.time() < until:
                found.append(await anext(self._items))
        except StopAsyncIteration:
            self._over = True
        except Exception as err:
            self._failed = err
        finally:
            found.reverse()
            self._held = found

    async def _let_go(self) -> None:
        close = getattr(self._items, "aclose", None)
        if close is not None:
            await close()

    def __del__(self) -> None:
        if not self._over:
            self._over = True
            self._bridge.soon(self._let_go)


class Block[T]:
    """An ``async with`` of the loop's, entered and left by a thread.

    One task of the loop enters it, waits and leaves it, since a hold and a
    transaction each keep to the task and the context they began in. What
    entering set in that context, the keys held or the transaction open, holds
    in the thread's own until the block ends, so that the calls inside are
    refused what they would be refused there.
    """

    def __init__(self, bridge: Bridge, block: Any) -> None:
        self._bridge = bridge
        self._block = block
        self._task: asyncio.Task[bool | None] | None = None
        self._leaving: asyncio.Future[tuple[Any, Any, Any]] | None = None
        self._set: dict[contextvars.ContextVar[Any], Any] = {}
        self._tokens: list[contextvars.Token[Any]] = []

    def enter(self) -> T:
        if self._bridge.refuse():
            raise mistake(
                "sync/inside-loop", "a with block of tinystore.sync inside a running event loop, which it would block"
            )
        value = self._bridge.wait_for(self._begin, cleanup=lambda _: self._end(None, None, None))
        self._tokens = [variable.set(value) for variable, value in self._set.items()]
        return value

    def leave(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> bool | None:
        tokens, self._tokens = self._tokens, []
        for token in reversed(tokens):
            # left in another context than it was entered in, a generator's: nothing there to put back
            with contextlib.suppress(ValueError):
                token.var.reset(token)
        return self._bridge.wait_for(partial(self._end, kind, error, trace), stoppable=False)

    async def _begin(self) -> T:
        loop = asyncio.get_running_loop()
        entered: asyncio.Future[T] = loop.create_future()
        self._leaving = loop.create_future()
        self._task = task = asyncio.ensure_future(self._hold(entered, self._leaving))
        try:
            await asyncio.wait((task, entered), return_when=asyncio.FIRST_COMPLETED)
        except asyncio.CancelledError:
            if entered.done():
                await self._end(None, None, None)
            else:
                task.cancel()
                await asyncio.wait((task,))
            raise
        if not entered.done():
            task.result()
            raise ClosedError("the block ended before it was entered")
        return entered.result()

    async def _hold(self, entered: asyncio.Future[T], leaving: asyncio.Future[tuple[Any, Any, Any]]) -> bool | None:
        before = contextvars.copy_context()
        value = await self._block.__aenter__()
        now = contextvars.copy_context()
        self._set = {each: now[each] for each in now if each not in before or before[each] is not now[each]}
        entered.set_result(value)
        while not leaving.done():
            # a lease lost cancels the task that holds it: the thread runs on, and its block's end says so
            with contextlib.suppress(asyncio.CancelledError):
                await asyncio.wait((leaving,))
        return await self._block.__aexit__(*leaving.result())

    async def _end(self, kind: Any, error: Any, trace: Any) -> bool | None:
        if self._task is None or self._leaving is None:
            return None
        if not self._leaving.done():
            self._leaving.set_result((kind, error, trace))
        await asyncio.wait((self._task,))
        return self._task.result()


def plain(fn: Any, what: str) -> Any:
    """A program's function that the async call runs in threads by itself; an async one is refused.

    None and a word, a check's "unknown", stand in a function's place: the async call says which it takes.
    """
    if fn is None or isinstance(fn, str):
        return fn
    check_plain(fn, what)
    return fn
