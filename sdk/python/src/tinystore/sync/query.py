"""A table's queries, built from pieces into the SQL a person would write.

Written by tools/write_sync.py from query.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any, overload

from ..query import Past
from ..query import Query as _Query
from ..query import Table as _Table
from ..query import VisibleTable as _VisibleTable
from ._bridge import Handle, bare

if TYPE_CHECKING:
    from collections.abc import Iterator, Mapping, Sequence

    from .._page import Page
    from .._rows import SqlArg
    from ..query import Direction
    from ..sql import Condition, Done, Sql
    from ._live import Live

__all__ = ["Past", "Query", "Table", "VisibleTable"]


class Query[T](Handle, of=_Query):
    """A query on a table: a value, each call returning a new one, so that the first stays as it was.

    ``all``, ``one``, ``scalar``, ``count``, ``each`` and ``list`` read;
    ``update`` and ``delete`` write.
    """

    def where(self, condition: Condition | str | None = None, /, *values: Any, **equal: Any) -> Query[T]:
        """Adds a condition with and.

        Equal values, as keywords or a dict, None as is null and a list as in
        (...); a piece of SQL from ``sql``; or text and the values of its ``?``s.
        """
        return self._bridge.wrap(self._it.where(condition, *values, **equal))

    @overload
    def select[R](self, of: type[R], columns: str | Sql, /) -> Query[R]: ...

    @overload
    def select(self, columns: str | Sql, /) -> Query[dict[str, Any]]: ...

    def select(self, first: Any, /, *rest: Any) -> Query[Any]:
        """The columns a row holds, as SQL text, and the type of the row they make."""
        return self._bridge.wrap(self._it.select(first, *rest))

    def include(self, name: str, query: Query[Any]) -> Query[T]:
        """Gives each row the rows of another query as a list under name, from the same statement.

        The query names the row it belongs to in its where, by this table's
        alias, names its columns with select, and has a limit, which counts
        for each row. Every value comes back as it is kept.
        """
        return self._bridge.wrap(self._it.include(name, bare(query)))

    def join(self, table: str | Query[Any], on: str | Sql) -> Query[T]:
        """Joins a table on a condition as SQL text or a piece of SQL.

        By its name, "users as u", it reads every row of it; by its handle,
        ``pages.for_(viewer)``, the rows the handle shows. A table with a rule
        of who sees its rows is joined by its handle, and InvalidError by its
        name.
        """
        return self._bridge.wrap(self._it.join(bare(table), on))

    def left_join(self, table: str | Query[Any], on: str | Sql) -> Query[T]:
        """Joins a table whose columns may be None where no row of it meets the condition."""
        return self._bridge.wrap(self._it.left_join(bare(table), on))

    def group_by(self, *columns: str) -> Query[T]:
        """Groups the rows by columns, quoted as names."""
        return self._bridge.wrap(self._it.group_by(*columns))

    def having(self, condition: Condition | str, /, *values: Any) -> Query[T]:
        """A condition on the groups, as where takes one."""
        return self._bridge.wrap(self._it.having(condition, *values))

    def order_by(self, column: str | Sql, direction: Direction = "asc") -> Query[T]:
        """Orders the rows by a column, quoted as a name, or by a piece of SQL: order_by(sql("lower(title)"))."""
        return self._bridge.wrap(self._it.order_by(column, direction))

    def limit(self, rows: int) -> Query[T]:
        return self._bridge.wrap(self._it.limit(rows))

    def offset(self, rows: int) -> Query[T]:
        return self._bridge.wrap(self._it.offset(rows))

    def to_sql(self) -> tuple[str, list[SqlArg]]:
        """The text and the values the query sends, to read or to log."""
        return self._it.to_sql()

    def all(self) -> list[T]:
        return self._bridge.wait(self._it.all)

    def one(self) -> T | None:
        return self._bridge.wait(self._it.one)

    def scalar(self, of: Any = None) -> Any:
        return self._bridge.wait(self._it.scalar, of)

    def live(self) -> Live[T]:
        """The query as one whose answer can be asked about later, as ``db.live`` makes one.

        Its ``changes`` tell its rows apart by the table's primary key, which
        the select names::

            for change in pages.where(space=space).live().changes():
                send(change)
        """
        return self._bridge.wrap(self._it.live())

    def count(self) -> int:
        """Every row the conditions match, without the order and the limit."""
        return self._bridge.wait(self._it.count)

    def each(self) -> Iterator[T]:
        """The rows one at a time, as their parts arrive: for more than fits in memory.

        The server reads them from one snapshot of five seconds at most.
        Ordered by columns by their names, a unique one last, as ``list`` is,
        it reads on past that after the last row it sent, and any other walk
        fails ``limit`` there. Inside a transaction it reads the rows ``all``
        does.
        """
        return self._bridge.walk(self._it.each(), ahead=True)

    def list(self, *, limit: int = 100, after: str | None = None) -> Page[T]:
        """A page after the last row of the one before, by the query's order.

        An order that ends in a unique column, ``created_at`` then ``id``,
        never repeats or hides a row whatever is written between two pages; an
        order whose last column rows share still gives every row once, as long
        as none of those rows is written between the pages. next reads the
        next page, and only of this query; it is None when no row follows.
        """
        return self._bridge.wait(self._it.list, limit=limit, after=after)

    def explain(self) -> list[str]:
        """SQLite's plan for the query, a line a step."""
        return self._bridge.wait(self._it.explain)

    def update(
        self, values: Mapping[str, Any] | None = None, /, *, if_version: int | None = None, **columns: Any
    ) -> Done:
        """Sets columns of the rows the conditions match, and says how many changed.

        A versioned table's version goes up by one. With ``if_version``, the update
        writes every row only if each is at that version, and otherwise
        nothing, raising ConflictError: ``one.update({"title": t}, if_version=seen.version)``.
        """
        return self._bridge.wait(self._it.update, values, if_version=if_version, **columns)

    def delete(self, *, if_version: int | None = None) -> Done:
        """Deletes the rows the conditions match, and says how many it deleted.

        On a table with a deleted column it marks the live ones instead, with
        the store's time in the mark's unit, and raises a versioned table's
        version; ``if_version`` is update's.
        """
        return self._bridge.wait(self._it.delete, if_version=if_version)

    def with_deleted(self) -> Query[T]:
        """The query of every row, those the deleted column marks among them."""
        return self._bridge.wrap(self._it.with_deleted())

    def deleted_only(self) -> Query[T]:
        """The query of the rows the deleted column marks, and of no other."""
        return self._bridge.wrap(self._it.deleted_only())

    def restore(self) -> Done:
        """Clears the mark of the marked rows the conditions match, whichever rows the handle shows.

        It says how many came back; a versioned table's version goes up by one.
        """
        return self._bridge.wait(self._it.restore)

    def purge(self) -> Done:
        """Deletes for good the rows the conditions match of those the handle shows.

        Those are the marked ones of ``deleted_only()``, or every one of
        ``with_deleted()``. A handle that shows the live rows alone refuses it,
        so that nothing live is purged by a handle that forgot to ask.
        """
        return self._bridge.wait(self._it.purge)

    def _embedded(self) -> Any:
        """The query inside another piece of SQL, which ``sql`` asks of whatever it is given."""
        return self._it._embedded()


class Table[T](Query[T], of=_Table):
    """A table: its queries, and its rows' inserts and upserts.

    ``notes = db.table("notes", Note)``, a dataclass, a TypedDict or a
    pydantic model, whose fields are the table's columns.

    ``deleted`` names a nullable integer column that marks a row deleted with
    the store's time, in unix milliseconds or, with ``sql.Mark("deleted_at",
    unit="s")``, seconds: every query and write of the handle passes the
    marked rows by, unless ``with_deleted()`` or ``deleted_only()`` asks for
    them, and ``delete`` marks rather than deletes. ``version`` names an
    integer column, not null, default 0, that every update of the handle
    raises by one, and that ``if_version`` checks. ``history``, a
    ``sql.History``, names a table beside this one that keeps each row as it
    was before an edit of the handle changed it, which ``history()`` reads: an
    update, a delete that marks, a restore and an upsert's update keep the
    rows they change in the same write, both or neither, and a row deleted for
    good takes its history with it. It needs ``version``. Once the table is
    opened so, SQL by hand, a batch, a mirror and a trigger of this store keep
    the rows they change too: a write that leaves the version as it was has it
    raised, and one that does not set ``by`` leaves it None where it may be.
    """

    @property
    def name(self) -> str:
        return self._it.name

    @overload
    def insert(self, row: T | Mapping[str, Any], /) -> T: ...

    @overload
    def insert(self, rows: Sequence[T | Mapping[str, Any]], /) -> list[T]: ...

    def insert(self, given: Any, /) -> Any:
        """Inserts a row and gives it back as the file keeps it; a list of rows is one write, all or none.

        On a versioned table the row starts at version 0, whatever it gives for the column.
        """
        return self._bridge.wait(self._it.insert, given)

    @overload
    def upsert(
        self,
        row: T | Mapping[str, Any],
        /,
        *,
        conflict: str | Sequence[str],
        update: Sequence[str],
        where: Condition | None = None,
    ) -> T | None: ...

    @overload
    def upsert(
        self,
        rows: Sequence[T | Mapping[str, Any]],
        /,
        *,
        conflict: str | Sequence[str],
        update: Sequence[str],
        where: Condition | None = None,
    ) -> list[T]: ...

    def upsert(
        self, given: Any, /, *, conflict: str | Sequence[str], update: Sequence[str], where: Condition | None = None
    ) -> Any:
        """Inserts a row, or, when its key is taken, sets the columns update names on the row that holds it.

        It does so when that row meets where, and gives back the row as the
        file keeps it, or None when where kept it. A list of rows is one
        statement, all of them or none, and gives back the rows it wrote,
        without those whose key where kept. On a table with a deleted column
        the update clears a row's mark, since the row came back, and on a
        versioned one it raises the version.
        """
        return self._bridge.wait(self._it.upsert, given, conflict=conflict, update=update, where=where)

    def history(self, *key: Any) -> list[Past[T]]:
        """The past versions of the row under key, the newest first, from the table the history option names.

        Each is the row as it was, as ``all`` reads one, and when an edit
        replaced it. The key is the primary key's value, or the values of a
        key of several columns in its order, ``history(7, "a")``. The row as it
        is now is not among them, nor need it be there: a marked row's history
        reads on.
        """
        return self._bridge.wait(self._it.history, *key)


class VisibleTable[T, W](Handle, of=_VisibleTable):
    """A table some of whose rows only some may see, from ``db.table`` with ``visible``.

    It reads and writes nothing until it is told who asks: its queries are
    ``for_(viewer)``'s, or ``unscoped()``'s::

        def open_to(who: Viewer) -> tinystore.Condition:
            return sql("1") if who.editor else sql("opens_at is null or opens_at <= ?", now())


        pages = db.table("pages", Page, deleted="deleted_at", visible=open_to)
        pages.for_(viewer).where(book=book).all()

    The rule is a condition written for who asks, a piece of SQL or equal
    values. Every query and write of ``for_(viewer)`` keeps to it, and so does
    a join, an include and the history of that handle. It names the table's
    columns plainly, or by the table's own name, ``pages.book``, where a
    subquery of its own needs it. One that gives nothing is InvalidError, and
    never every row: a rule that shows every row is ``sql("1")``. SQL by hand
    is not rewritten.
    """

    @property
    def name(self) -> str:
        return self._it.name

    def for_(self, who: W) -> Table[T]:
        """The table as who sees it.

        A row they may not see is not there: no query finds or counts it, and
        an update, a delete, a restore, a purge and an upsert's update leave it
        as it is. An insert is not asked about: it changes no row that is
        there, and gives back the row it wrote, one who may not see among them.
        The rule is asked here, once, a time in it too: make a handle for each
        request.
        """
        return self._bridge.wrap(self._it.for_(who))

    def unscoped(self) -> Table[T]:
        """The table with every row, whoever may see it: a job's, an export's, an administrator's."""
        return self._bridge.wrap(self._it.unscoped())

    if not TYPE_CHECKING:

        def __getattr__(self, name: str) -> Any:
            """Refuses what a table would do, as the async one does."""
            return getattr(object.__getattribute__(self, "_it"), name)
