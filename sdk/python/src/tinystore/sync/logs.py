"""Logs: entries appended under a key, numbered 1, 2, 3 … within it, and a table's changes, as docs/guides/sql has them.

Written by tools/write_sync.py from logs.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING

from ..logs import Log as _Log
from ..logs import LogEntry, LogPage, LogReset, TableChange, TableChangePage, TableReset
from ..logs import TableChanges as _TableChanges
from ..logs import TxLog as _TxLog
from ._bridge import Handle

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator

    from .._handles import Key

__all__ = [
    "Log",
    "LogEntry",
    "LogPage",
    "LogReset",
    "TableChange",
    "TableChangePage",
    "TableChanges",
    "TableReset",
    "TxLog",
]


class TxLog[T](Handle, of=_TxLog):
    """A log's calls that a transaction of its database takes too, from ``tx.with_(edits)``."""

    def append(self, key: Key, value: T, *, if_seq: int | None = None) -> int:
        """Appends value under key and gives its number, the next after the key's newest.

        Appends made at once share a commit, and one inside a transaction goes
        in the transaction's: a number a rollback gives back is the next
        append's. With ``if_seq`` it appends only while that is the newest
        entry's number, 0 for none yet, and is ConflictError when somebody was
        first.
        """
        return self._bridge.wait(self._it.append, key, value, if_seq=if_seq)

    def delete(self, key: Key) -> bool:
        """Deletes every entry of a key and its state in one commit, and says whether it had any.

        For a page that is deleted, or a person who asks. A reader of the key,
        one that holds its newest entry too, is given a LogReset with no
        state. The delete takes that number, and what is appended next goes on
        after it. The key's name and that number stay, so that no number is
        given twice::

            def remove(tx):
                tx.exec("delete from pages where id = ?", page_id)
                tx.with_(edits).delete(page_id)

            db.tx(remove)
        """
        return self._bridge.wait(self._it.delete, key)


class Log[T](TxLog[T], of=_Log):
    """An append-only log of values by key, from ``db.log``.

    An entry is never changed; each key numbers its own from 1, and a reader
    follows one from any number on::

        edits = db.log("edits", Edit)
        seq = edits.append(page_id, edit)
        for e in edits.tail(page_id, after=seq):
            show(e)
    """

    @property
    def name(self) -> str:
        return self._it.name

    def list(self, key: Key, *, after: int | None = None, limit: int = 100) -> LogPage[T]:
        """A page of a key's entries after a number, without waiting for more.

        Go on with ``after=page.next``, and with ``tail`` from the last
        entry's ``seq``. A page with a ``reset`` begins with what stands for
        the entries that are not there any more. Never more than 1000 entries
        or, past the first, a megabyte.
        """
        return self._bridge.wait(self._it.list, key, after=after, limit=limit)

    def tail(self, key: Key, *, after: int | None = None) -> Iterator[LogEntry[T] | LogReset[T]]:
        """A key's entries after a number, and then each as its commit makes it: no gap between the two, none twice.

        The loop never ends by itself: it waits for the next entry until it is
        left or the store closes. First comes a LogReset where the entries
        after ``after`` were compacted or dropped. A reader slower than the
        writers holds its place, not the entries, and a lost connection goes
        on from that place; a server that cannot be reached again ends the
        loop with ClosedError::

            for e in edits.tail(page_id, after=last_event_id):
                if isinstance(e, tinystore.LogReset):
                    begin(e.state)
                else:
                    show(e.value)
        """
        return self._bridge.walk(self._it.tail(key, after=after))

    def compact(self, key: Key, work: Callable[[T | None, list[LogEntry[T]]], T]) -> LogReset[T]:
        """Puts what work makes of a key's entries in their place.

        ``work`` is given the state it made the last time, None at first, and
        the entries after it, and returns the state with them in it; a long
        log comes in several runs, each given the state the one before made::

            edits.compact(page_id, lambda state, entries: merge(state, entries))

        The state is written and the entries let go in one commit, or neither.
        What is appended while ``work`` runs stays, and ConflictError says
        that somebody else compacted the key meanwhile and nothing was
        written. It gives the state as it stands; a key without entries runs
        nothing.
        """
        return self._bridge.wait(self._it.compact, key, self._bridge.here(work, "Log.compact: its work"))


class TableChanges(Handle, of=_TableChanges):
    """Every row of a table written since its changes were first read, from ``db.changes``.

    What happened to it and its key, by any statement, trigger or process::

        orders = db.changes("orders", keep="7d")
        for change in orders.tail(after=cursor):
            if isinstance(change, tinystore.TableReset):
                read_all()
            else:
                index(change.op, change.key)
    """

    @property
    def table(self) -> str:
        return self._it.table

    def list(self, *, after: int | None = None, limit: int = 100) -> TableChangePage:
        """A page of the changes after a number, without waiting for more: go on with ``after=page.next``."""
        return self._bridge.wait(self._it.list, after=after, limit=limit)

    def tail(self, *, after: int | None = None) -> Iterator[TableChange | TableReset]:
        """The changes after a number, and then each as its commit makes it.

        The loop never ends by itself: it waits for the next until it is left
        or the store closes. First comes a TableReset where the changes after
        ``after`` are not all there any more: read the table again.
        """
        return self._bridge.walk(self._it.tail(after=after))
