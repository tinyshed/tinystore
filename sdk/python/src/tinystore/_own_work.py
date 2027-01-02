"""What the SDK does for itself on a timer, a logger's write or a trace's, rather than for a call of the program's.

A recording leaves it out, and no trace takes it for its own, though its timer
began inside one.
"""

from __future__ import annotations

from contextlib import contextmanager
from contextvars import ContextVar
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from collections.abc import Generator

_OWN: ContextVar[bool] = ContextVar("tinystore own work", default=False)


@contextmanager
def own_work() -> Generator[None]:
    """Runs the block as the SDK's own work: the calls it makes are nobody's."""
    token = _OWN.set(True)
    try:
        yield
    finally:
        _OWN.reset(token)


def is_own_work() -> bool:
    """Whether the caller runs inside the SDK's own work."""
    return _OWN.get()
