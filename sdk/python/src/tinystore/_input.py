"""What an answer or a file is made from, as it crosses to the core: its JSON.

The core digests it, so that every language gives one digest for one input,
whatever the order of a mapping's keys.
"""

from __future__ import annotations

from typing import Any, Final, cast

from ._values import to_json
from .errors import InvalidError


class _NoInput:
    """The mark of a call that gives no input: None is one, JSON's null."""

    def __repr__(self) -> str:
        return "NO_INPUT"


NO_INPUT: Final[Any] = _NoInput()


def input_json(given: Any, what: str) -> bytes | None:
    """The bytes an ``input`` goes as: bytes as the list of their numbers, and
    any other value as a bucket writes its JSON."""
    if given is NO_INPUT:
        return None
    if isinstance(given, bytes | bytearray | memoryview):
        given = list(bytes(cast("bytes", given)))
    try:
        return to_json(given).encode()
    except InvalidError as err:
        raise InvalidError(f"{what}: an input: {err}") from None
