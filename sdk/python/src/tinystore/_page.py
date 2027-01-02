"""One page of a list, whichever engine keeps what it lists."""

from __future__ import annotations

from dataclasses import dataclass
from typing import TYPE_CHECKING, Any

from ._gone import missing


class _Formerly:
    """The type an engine's pages were of before they shared one, by its name: no field of the page itself."""

    __slots__ = ("_formerly",)


@dataclass(frozen=True, slots=True)
class Page[T](_Formerly):
    """One page of a list: a bucket's entries, files, jobs, runs, events, a table's rows, metrics' names.

    ::

        def shown[T](page: tinystore.Page[T]) -> str:
            return f"{page.items}{', and more' if page.next else ''}"
    """

    items: list[T]
    next: str | None
    """where the next page starts, the list's ``after``; None on the last page"""

    if not TYPE_CHECKING:  # which would take any name of a page for one it has

        def __getattr__(self, name: str) -> Any:
            # one a program made, copied or unpickled was never of another type
            owner = "" if name == "_formerly" else getattr(self, "_formerly", "")
            raise missing(self, owner, name)


def page_of[T](formerly: str, items: list[T], following: str | None) -> Page[T]:
    """A page of an engine whose pages a release had under a type of their own, by that type's name."""
    page = Page(items, following)
    object.__setattr__(page, "_formerly", formerly)
    return page
