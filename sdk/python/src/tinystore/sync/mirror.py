"""A table that mirrors another system: it takes the source's list and says what changed.

Written by tools/write_sync.py from mirror.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any, Self

from ..mirror import Added, Changed, Diff
from ..mirror import Mirror as _Mirror
from ..mirror import MirrorRun as _MirrorRun
from ..mirror import TxMirror as _TxMirror
from ._bridge import Handle

if TYPE_CHECKING:
    from collections.abc import Mapping, Sequence
    from types import TracebackType

__all__ = ["Added", "Changed", "Diff", "Mirror", "MirrorRun", "TxMirror"]


class TxMirror[T](Handle, of=_TxMirror):
    """A mirror's calls that a transaction of its database takes too, from ``tx.with_(mirror)``.

    There what they write commits with the transaction or not at all, and they
    see what it wrote.
    """

    def replace(
        self,
        scope: Mapping[str, Any],
        rows: Sequence[T | Mapping[str, Any]],
        *,
        min_kept: float | None = None,
        if_same: Diff[Any] | str | None = None,
    ) -> Diff[T]:
        """Makes the scope, the rows whose columns hold its values, what ``rows`` lists.

        ``{}`` is the whole table. It adds what the table lacks, writes what
        changed, and deletes, or marks gone, what the list leaves out; a row
        outside the scope is InvalidError. With ``min_kept``, a list that would
        leave fewer than that fraction of the scope's live rows live writes
        nothing and answers ``suspect``. With ``if_same``, what ``diff``
        answered or its ``tag``, it writes that difference and no other:
        ConflictError, and nothing written, when it is another by now. Values
        compare as the table keeps them: ``4`` given to a text column is
        ``"4"``, and a key's text compares by its unique index's collation; a
        key holding None is InvalidError. A list, or an answer, past one
        message goes in the parts of a run, as ``begin`` makes one, and writes
        in one commit all the same. Inside a transaction a list of any size is
        one call, within the transaction's five seconds.
        """
        return self._bridge.wait(self._it.replace, scope, rows, min_kept=min_kept, if_same=if_same)

    def diff(
        self, scope: Mapping[str, Any], rows: Sequence[T | Mapping[str, Any]], *, min_kept: float | None = None
    ) -> Diff[T]:
        """What ``replace`` would change by now, and nothing is written: the same answer, its ``tag`` among it.

        Show it to a person, and give it, or its tag, back to ``replace`` as
        ``if_same``. The list is one message of 64 MiB at most: past it,
        LimitError, ask about a narrower scope.

            plan = prices.diff({"shop": 1}, listed)
            prices.replace({"shop": 1}, listed, if_same=plan)  # ConflictError if it is another by now
        """
        return self._bridge.wait(self._it.diff, scope, rows, min_kept=min_kept)

    def upsert(self, rows: Sequence[T | Mapping[str, Any]], *, gone: Sequence[Any] | None = None) -> Diff[T]:
        """Writes what ``rows`` adds and changes, a delta of the source's, and marks gone the keys ``gone`` names.

        All of it is one write, and no other row is marked gone. A key is a
        mapping or a row that carries the key's columns, a tuple in the key's
        order, or the value of a key of one column. One the table does not
        hold live is ignored, and one among ``rows`` is InvalidError.

            prices.upsert(page.changed, gone=[{"shop": 1, "sku": "c"}])
        """
        return self._bridge.wait(self._it.upsert, rows, gone=gone)


class Mirror[T](TxMirror[T], of=_Mirror):
    """A table that mirrors another system, from ``db.mirror``.

    Its ``replace`` takes the source's list of a scope, its ``upsert`` a change
    of some rows, and each answers what was added, changed and gone. A row the
    list gives as it is held is not written at all. ``tx.with_(mirror)`` has
    the same calls inside a transaction of its database.

        works = db.mirror("works", Work, key=["course_id", "id"], gone=sql.Mark("gone_at", unit="s"))
        diff = works.replace({"course_id": 1}, fetched)
    """

    @property
    def table(self) -> str:
        return self._it.table

    def begin(
        self, scope: Mapping[str, Any], *, min_kept: float | None = None, if_same: Diff[Any] | str | None = None
    ) -> MirrorRun[T]:
        """Begins a ``replace`` of the scope whose list comes in parts.

        Each ``add`` gives a part, and ``commit`` makes the scope what every
        part listed, in one write, so that only what no part named is gone. A
        run never committed writes nothing: closed, dropped, idle for five
        minutes, its connection lost or the store closed. Nothing is sent
        until the first ``add`` or ``commit``.

            with works.begin({"course_id": 1}) as run:
                for page in pages: run.add(page)
                diff = run.commit()
        """
        return self._bridge.wrap(self._it.begin(scope, min_kept=min_kept, if_same=if_same))


class MirrorRun[T](Handle, of=_MirrorRun):
    """A mirror's ``replace`` whose list comes in parts, from ``mirror.begin``.

    Its parts wait on the server, outside the table, until ``commit``; one
    never committed writes nothing, and ``close``, or the end of an ``async
    with``, lets go of it at once. Every call of a run goes on the connection
    it began on, since the server keeps the parts there.
    """

    def __enter__(self) -> Self:
        self._bridge.wait(self._it.__aenter__)
        return self

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        self._bridge.wait_for(lambda: self._it.__aexit__(kind, error, trace), stoppable=False)

    def add(self, rows: Sequence[T | Mapping[str, Any]]) -> None:
        """Gives a part of the list: rows of the first part's shape, inside the scope, each key once in the whole run.

        A part past one message goes as several. A part that fails ends the run.
        """
        return self._bridge.wait(self._it.add, rows)

    def commit(self) -> Diff[T]:
        """Makes the scope what every part listed, in one write, and answers what changed."""
        return self._bridge.wait(self._it.commit)

    def close(self) -> None:
        """Lets go of a run not committed, which writes nothing; nothing after a commit, or before a begin."""
        return self._bridge.wait(self._it.close)
