"""Builds in the background: what makes the next answer, or file, after an old one its caller was served.

The core hands a client the run behind an old answer; the caller has the
answer already, and no one waits for the build.
"""

from __future__ import annotations

import asyncio
import contextlib
import contextvars
from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
    from collections.abc import Callable, Coroutine

    from ._connection import Link
    from ._session import Stream

HOLDING: contextvars.ContextVar[tuple[tuple[int, str], ...]] = contextvars.ContextVar("tinystore holding", default=())
"""The keys of locks the caller holds or waits for, each with the link of the store it is of."""

_BUILDING: set[asyncio.Task[None]] = set()
"""The builds in the background under way, held until they end."""


def in_background(link: Link, stream: Stream, build: Callable[[], Coroutine[Any, Any, object]]) -> None:
    """Runs a build the core handed over on ``stream`` in the background.

    A connection lost or a store closed meanwhile ends it with nothing kept,
    and nothing is raised, since no caller waits for it.
    """

    async def quiet() -> None:
        with contextlib.suppress(Exception):
            await build()

    # the keys the caller holds end with its call, which the build outlives
    context = contextvars.copy_context()
    context.run(HOLDING.set, ())
    task = asyncio.get_running_loop().create_task(quiet(), context=context)
    # The store's close cancels the stream it follows, and with it the
    # build, which nobody else awaits; a task the loop alone holds may be
    # collected before its end.
    let_go = link.follow(stream)
    finishing = asyncio.ensure_future(stream.finishing())
    finishing.add_done_callback(lambda _: task.cancel())
    _BUILDING.add(task)

    def ended(_: asyncio.Task[None]) -> None:
        _BUILDING.discard(task)
        let_go()
        finishing.cancel()

    task.add_done_callback(ended)
