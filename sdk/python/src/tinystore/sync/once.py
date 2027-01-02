"""A function run once a key, its answer kept.

Written by tools/write_sync.py from once.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any

from ..once import (
    NO_INPUT,  # pyright: ignore[reportPrivateUsage]
    Fetched,
)
from ..once import Once as _Once
from ..once import TxOnce as _TxOnce
from .kv import Branch

if TYPE_CHECKING:
    from collections.abc import Callable

    from .._wire.codec import Key

__all__ = ["Fetched", "Once", "TxOnce"]


class TxOnce[T](Branch, of=_TxOnce):
    """Once's calls that a transaction of their database takes too, from ``tx.with_(answers)``.

    There an answer commits with the rows its function writes through the same
    ``tx``, or neither does::

        def place(tx: tinystore.SqlTx) -> int:
            return tx.with_(orders).run(key, lambda: insert(tx, body), input=body)
    """

    def run(self, key: Key, fn: Callable[[], T], *, input: Any = NO_INPUT) -> T:
        """The answer kept for key, or fn's, which is kept.

        A run of a key that another runs, here or in another process, waits for
        it and gets its answer; an exception of fn keeps nothing and is raised,
        so the next run runs fn again. A connection lost after fn returned and
        before its answer was kept is OutcomeUnknownError.

        Inside a transaction the answer is kept by the commit, and an exception
        of fn rolls it back unless it is caught. A run of the key under way
        outside is ConflictError there, since it may need the writer the
        transaction holds.

        ``input`` is what the answer is made from, a request's body: the store
        keeps a digest of its JSON beside the answer, and the key run with
        another input is ConflictError, while its answer is kept and while the
        first still runs. The order of a mapping's keys does not matter::

            receipt = charges.run(request_id, lambda: pay.charge(order), input=order)
        """
        return self._bridge.wait(self._it.run, key, self._bridge.here(fn, "TxOnce.run: its fn"), input=input)

    def get(self, key: Key) -> T | None:
        """The answer kept for key, None when none is."""
        return self._bridge.wait(self._it.get, key)

    def delete(self, key: Key) -> bool:
        """Forgets the answer kept for key, so that its next run runs fn again; says whether there was one."""
        return self._bridge.wait(self._it.delete, key)


class Once[T](TxOnce[T], of=_Once):
    """Answers kept once a key: open them with ``store.once(name, type)``, or ``db.once`` in a database's file."""

    def fetch(self, key: Key, fn: Callable[[], T], *, input: Any = NO_INPUT) -> Fetched[T]:
        """run's answer with how old it is.

        Opened with ``fresh``, a kept answer older than it comes back at once,
        stale, and fn may make the next one in the background: its answer
        replaces the kept one, and its exception, which no caller sees, keeps it
        until ``keep`` ends.
        """
        return self._bridge.wait(self._it.fetch, key, self._bridge.here(fn, "Once.fetch: its fn"), input=input)

    def clear(self) -> None:
        """Forgets every answer of this branch and of the branches under it, in one commit.

        A run under way meanwhile keeps its answer once it ends.
        """
        return self._bridge.wait(self._it.clear)

    def reseal(self) -> int:
        """Seals again with the store's sealing key what an older key sealed, and says how many.

        Every answer of this branch, and of the branches under it, as an
        encrypted bucket's ``reseal`` does; answers opened without
        ``encrypted`` are an InvalidError.
        """
        return self._bridge.wait(self._it.reseal)
