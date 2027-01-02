"""The calls of a transaction that its function ended without.

``tx.exec(…)`` without ``await`` makes a coroutine and runs nothing, and a task
started for one may not be done when the function returns. Either way the
commit would leave the write out and say nothing. So a transaction notes each
call as it is made, and looks at them before it commits::

    the function    tx.exec("insert …")   await tx.exec("update …")   return
    what it noted   made, never run       ran to its end              the first is named, and nothing commits

A handle outside a transaction has nobody to tell, and is as it was.
"""

from __future__ import annotations

import asyncio
import functools
import inspect
from typing import TYPE_CHECKING, Any, NamedTuple, cast

from .errors import mistake

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator
    from types import CoroutineType

    type _Made = CoroutineType[Any, Any, Any]

_SHOWN = 3
"""The calls an error names; of more it says how many."""

_TEXT = 80
"""The characters of a statement an error shows."""


class _Call(NamedTuple):
    made: _Made
    name: str
    """'tx.exec', or 'jobs queue sends: add' of a handle taken in"""
    text: str | None
    """the statement, a ? for each value, which is never shown"""


class Asked:
    """The calls a transaction's function made, each until it ended."""

    def __init__(self) -> None:
        self._calls: list[_Call] = []
        self._look_at = 64

    def note(self, made: _Made, name: str, text: str | None) -> None:
        self._calls.append(_Call(made, name, text))
        if len(self._calls) >= self._look_at:
            # a transaction of many calls keeps those under way alone
            self._calls = list(self._unfinished())
            self._look_at = max(64, 2 * len(self._calls))

    def refuse_unawaited(self, label: str) -> None:
        """Refuses the commit when a call is not done: never run, or left to a task that nobody awaited."""
        left = list(self._unfinished())
        if not left:
            return
        inner = {id(each) for call in left for each in _awaited_by(call.made)}
        names = list(dict.fromkeys(_shown(call) for call in left if id(call.made) not in inner))
        more = f" and {len(names) - _SHOWN} more" if len(names) > _SHOWN else ""
        _close_unrun(left)
        raise mistake(
            "tx/unawaited",
            f"{label}: the transaction's function ended before a call it made was awaited: "
            f"{', '.join(names[:_SHOWN])}{more}; nothing was committed",
        )

    def _unfinished(self) -> Iterator[_Call]:
        return (call for call in self._calls if inspect.getcoroutinestate(call.made) != inspect.CORO_CLOSED)


def _awaited_by(made: _Made) -> Iterator[_Made]:
    """The calls a call waits in, which are its own and not the program's to await."""
    inner: object = made.cr_await
    while inspect.iscoroutine(inner):
        yield inner
        inner = inner.cr_await


def _shown(call: _Call) -> str:
    if call.text is None:
        return call.name
    line = " ".join(call.text.split())
    return f'{call.name}("{line if len(line) <= _TEXT else line[:_TEXT] + "…"}")'


def _close_unrun(left: list[_Call]) -> None:
    """Closes what no task will run, so that Python does not warn of it too, far from the error that names it."""
    run_by_tasks = {id(task.get_coro()) for task in asyncio.all_tasks()}
    for call in left:
        if inspect.getcoroutinestate(call.made) == inspect.CORO_CREATED and id(call.made) not in run_by_tasks:
            call.made.close()


class Noting(NamedTuple):
    """Where a handle inside a transaction notes its calls."""

    asked: Asked
    what: str | None
    """'jobs queue sends', as an error names the handle; None for the transaction itself"""


def noting[H](handle: H, asked: Asked, what: str | None) -> H:
    """The handle with its calls noted, and those of every branch and query made of it."""
    vars(handle)["_noting"] = Noting(asked, what)
    return handle


def noted[C: type](cls: C) -> C:
    """A class whose calls to await are noted where its handle is a transaction's.

    Every class a transaction gives is marked with it, and a test says which is not.
    """
    for name, call in list(vars(cls).items()):
        if name[0] != "_" and inspect.iscoroutinefunction(call):
            setattr(cls, name, _noted(name, call))
    return cls


def _noted(name: str, call: Callable[..., _Made]) -> Callable[..., _Made]:
    @functools.wraps(call)
    def made(self: Any, *args: Any, **options: Any) -> _Made:
        coroutine = call(self, *args, **options)
        found: Noting | None = getattr(self, "_noting", None)
        if found is not None:
            if found.what is None:
                found.asked.note(coroutine, f"tx.{name}", _statement_in(args))
            else:
                found.asked.note(coroutine, f"{found.what}: {name}", None)
        return coroutine

    return inspect.markcoroutinefunction(made)


def _statement_in(args: tuple[Any, ...]) -> str | None:
    """The text of the statement a call was given, first or after the type of its rows."""
    for each in args[:2]:
        if isinstance(each, str):
            return each
        text, strings = getattr(each, "text", None), getattr(each, "strings", None)
        if isinstance(text, str):
            return text
        if isinstance(strings, tuple):
            return "?".join(cast("tuple[str, ...]", strings))
    return None
