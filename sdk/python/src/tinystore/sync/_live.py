"""Live queries, as docs/sql/live-and-logs.md has them: a query whose answer can be asked about later.

Written by tools/write_sync.py from _live.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING

from .._live import Live as _Live
from .._live import LiveChange, Seen
from ._bridge import Handle

if TYPE_CHECKING:
    from collections.abc import Iterator, Sequence

__all__ = ["Live", "LiveChange", "Seen"]


class Live[T](Handle, of=_Live):
    """A query whose answer can be asked about later, from ``db.live`` or a table's query.

    tree = db.live(Page, "select id, title from pages where space = ? order by id", space)
    seen = tree.read()
    for change in tree.changes(key="id", since=seen.tag):
        send(change)
    """

    def read(self) -> Seen[T]:
        """The answer as it stands: its rows, and the tag that says later whether it is the answer still."""
        return self._bridge.wait(self._it.read)

    def is_current(self, tag: str) -> bool:
        """Whether the answer is still the one ``tag`` is of: the query runs again, and sends no row."""
        return self._bridge.wait(self._it.is_current, tag)

    def changes(self, *, key: str | Sequence[str] | None = None, since: str | None = None) -> Iterator[LiveChange[T]]:
        """What changes of the answer, whichever statement, batch, job or process wrote.

        First comes the whole answer with ``reset``, unless ``since`` is its
        tag, then a change for each commit that moved it, those of a burst as
        one. The next is computed only once its turn of the loop comes, so a
        slow reader gets fewer and larger ones. The loop waits for as long as
        it takes, goes on over a lost connection from the last tag, and ends
        when it is left or the store closes. A server that cannot be reached
        again ends it with ClosedError: call it once more with the last tag.
        ``key`` names the column, or the
        columns, whose values name one row; a table's query knows its primary
        key::

            for change in tree.changes(key="id", since=tag):
                send(change)
        """
        return self._bridge.walk(self._it.changes(key=key, since=since))
