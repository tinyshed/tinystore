"""A table's queries, built from pieces into the SQL a person would write.

The builder adds the ands, the parentheses, the placeholders and the quotes
around names, and nothing else. It runs in this process; the store sees the
text and the values, as it would a statement written by hand::

    urgent = await (
        orders.where(status="pending", deleted=False)
        .where(sql.or_(sql("amount >= ?", 1000), {"priority": "high"}))
        .order_by("created_at", "desc")
        .limit(50)
        .all()
    )
"""

from __future__ import annotations

import base64
import copy
import json
import re
from collections.abc import Mapping
from dataclasses import dataclass, field, replace
from typing import TYPE_CHECKING, Any, Literal, cast, overload

from ._page import Page, page_of
from ._rows import SqlArg, SqlValue, cell_of, check_columns, field_of, fields_of, reader, row_of, value_reader
from ._time import moment, ms
from ._unawaited import Noting, noted
from .errors import ConflictError, CorruptError, InvalidError, mistake
from .sql import (
    Answered,
    Condition,
    Done,
    History,
    Keeping,
    Mark,
    Sql,
    Unit,
    checked,
    condition_of,
    grouped,
    ident_of,
    joined_with,
    mark_of,
    placeholders,
    sql,
)

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Callable, Container, Sequence
    from datetime import datetime

    from ._live import Live
    from .sql import Ordered, Runner

Direction = Literal["asc", "desc"]
_Sees = Literal["live", "all", "deleted"]


@dataclass(frozen=True, slots=True)
class Past[T]:
    """A past version of a row: the row as it was, its version with it, and when an edit replaced it."""

    row: T
    at: datetime


@dataclass(frozen=True, slots=True)
class _Kept:
    """A condition of a query, and whether it may stand in an and without parentheses."""

    piece: Sql
    bare: bool


@dataclass(frozen=True, slots=True)
class _Order:
    piece: Sql
    direction: Direction
    column: str | None = None


@dataclass(frozen=True, slots=True)
class _Join:
    """A table a query joins, with what its handle keeps its rows to, and on what."""

    kind: Literal["join", "left join"]
    table: _Parts
    on: Sql


@dataclass(frozen=True, slots=True)
class _Included:
    """A query whose rows each row of another holds as a list under a name."""

    name: str
    parts: _Parts
    of: Any
    """how the included rows read"""
    columns: list[str]
    """the names of the columns its select gives, in their order"""


@dataclass(frozen=True, slots=True)
class _Parts:
    table: str
    alias: str | None = None
    select: Sql | None = None
    joins: tuple[_Join, ...] = ()
    conditions: tuple[_Kept, ...] = ()
    groups: tuple[str, ...] = ()
    having: tuple[_Kept, ...] = ()
    order: tuple[_Order, ...] = ()
    limit: int | None = None
    offset: int | None = None
    includes: tuple[_Included, ...] = field(default=())
    deleted: str | None = None
    """the column that marks a deleted row"""
    unit: Unit = "ms"
    """the unit of the store's time a delete marks the deleted column with"""
    sees: _Sees = "live"
    """which rows a table with a deleted column shows"""
    history: Keeping | None = None
    """what the handle's edits keep of the rows they change"""
    rule: _Kept | None = None
    """the condition that shows the rows somebody may see, of a table with a rule asked for them"""


@noted
class Query[T]:
    """A query on a table: a value, each call returning a new one, so that the first stays as it was.

    ``all``, ``one``, ``scalar``, ``count``, ``each`` and ``list`` read;
    ``update`` and ``delete`` write.
    """

    def __init__(self, runner: Runner, of: Any, parts: _Parts, version: str | None = None) -> None:
        self._runner = runner
        self._of = of
        self._parts = parts
        self._version = version

    @property
    def _noting(self) -> Noting | None:
        """Where the query's calls are noted: its transaction, when it is one's."""
        asked = self._runner.asked
        return None if asked is None else Noting(asked, f"table {self._parts.table}")

    def where(self, condition: Condition | str | None = None, /, *values: Any, **equal: Any) -> Query[T]:
        """Adds a condition with and.

        Equal values, as keywords or a dict, None as is null and a list as in
        (...); a piece of SQL from ``sql``; or text and the values of its ``?``s.
        """
        kept = list(self._parts.conditions)
        if condition is not None:
            kept.extend(_kept(condition, values))
        elif values:
            raise InvalidError("values without the text of their ?s")
        if equal:
            kept.extend(_kept(equal, ()))
        return self._with(conditions=tuple(kept))

    @overload
    def select[R](self, of: type[R], columns: str | Sql, /) -> Query[R]: ...
    @overload
    def select(self, columns: str | Sql, /) -> Query[dict[str, Any]]: ...
    def select(self, first: Any, /, *rest: Any) -> Query[Any]:
        """The columns a row holds, as SQL text, and the type of the row they make."""
        of, columns = (None, first) if not rest else (first, rest[0])
        piece = checked(Sql(columns) if isinstance(columns, str) else cast("Sql", columns))
        return Query(self._runner, of, replace(self._parts, select=piece), self._version)

    def include(self, name: str, query: Query[Any]) -> Query[T]:
        """Gives each row the rows of another query as a list under name, from the same statement.

        The query names the row it belongs to in its where, by this table's
        alias, names its columns with select, and has a limit, which counts
        for each row. Every value comes back as it is kept.
        """
        describe = f"the included {name!r}"
        parts = query._parts
        if parts.select is None:
            raise InvalidError(f"{describe}: it names its columns with select('p.id, p.title')")
        if parts.limit is None:
            raise InvalidError(f"{describe}: it needs a limit, which counts for each row")
        if parts.includes:
            raise InvalidError(f"{describe}: an included query includes nothing itself")
        if not name or any(each.name == name for each in self._parts.includes):
            raise InvalidError(f"{describe}: an included list has a name of its own")
        included = _Included(name, parts, query._of, names_of(parts.select.text, describe))
        return self._with(includes=(*self._parts.includes, included))

    def join(self, table: str | Query[Any], on: str | Sql) -> Query[T]:
        """Joins a table on a condition as SQL text or a piece of SQL.

        By its name, "users as u", it reads every row of it; by its handle,
        ``pages.for_(viewer)``, the rows the handle shows. A table with a rule
        of who sees its rows is joined by its handle, and InvalidError by its
        name.
        """
        return self._joined("join", table, on)

    def left_join(self, table: str | Query[Any], on: str | Sql) -> Query[T]:
        """Joins a table whose columns may be None where no row of it meets the condition."""
        return self._joined("left join", table, on)

    def group_by(self, *columns: str) -> Query[T]:
        """Groups the rows by columns, quoted as names."""
        return self._with(groups=(*self._parts.groups, *(ident_of(each) for each in columns)))

    def having(self, condition: Condition | str, /, *values: Any) -> Query[T]:
        """A condition on the groups, as where takes one."""
        return self._with(having=(*self._parts.having, *_kept(condition, values)))

    def order_by(self, column: str | Sql, direction: Direction = "asc") -> Query[T]:
        """Orders the rows by a column, quoted as a name, or by a piece of SQL: order_by(sql("lower(title)"))."""
        if direction not in ("asc", "desc"):
            raise InvalidError(f"an order is asc or desc, not {direction!r}")
        order = (
            _Order(checked(column), direction)
            if isinstance(column, Sql)
            else _Order(Sql(ident_of(column)), direction, column)
        )
        return self._with(order=(*self._parts.order, order))

    def limit(self, rows: int) -> Query[T]:
        return self._with(limit=_whole(rows, "a limit"))

    def offset(self, rows: int) -> Query[T]:
        return self._with(offset=_whole(rows, "an offset"))

    def to_sql(self) -> tuple[str, list[SqlArg]]:
        """The text and the values the query sends, to read or to log."""
        rendered = _render(self._parts)
        return rendered.text, list(rendered.values)

    def _embedded(self) -> Sql:
        """The query inside another piece of SQL: a subquery, in parentheses."""
        rendered = _render(self._parts)
        return Sql(f"({rendered.text})", rendered.values)

    async def all(self) -> list[T]:
        answered = await self._runner.rows(_render(self._parts), "all")
        return self._rows(answered)

    async def one(self) -> T | None:
        answered = await self._runner.rows(_render(self._parts), "one")
        rows = self._rows(answered)
        return rows[0] if rows else None

    async def scalar(self, of: Any = None) -> Any:
        answered = await self._runner.rows(_render(self._parts), "scalar")
        value = answered.rows[0][0] if answered.rows and answered.rows[0] else None
        return value_reader(of)(value)

    def live(self) -> Live[T]:
        """The query as one whose answer can be asked about later, as ``db.live`` makes one.

        Its ``changes`` tell its rows apart by the table's primary key, which
        the select names::

            async for change in pages.where(space=space).live().changes():
                await send(change)
        """
        from ._live import Live

        link = self._runner.live_link()
        if link is None:
            raise self._refusal("a live query of a transaction, which ends with it: make it of the database")
        return Live(
            link, _render(self._parts), lambda columns, rows: self._rows(Answered(columns, rows)), self._parts.table
        )

    async def count(self) -> int:
        """Every row the conditions match, without the order and the limit."""
        counted = replace(self._parts, select=Sql("count(*)"), order=(), limit=None, offset=None, includes=())
        if not counted.groups:
            statement = _render(counted)
        else:
            inner = _render(replace(counted, select=Sql("1")))
            statement = Sql(f"select count(*) from ({inner.text})", inner.values)
        answered = await self._runner.rows(statement, "scalar")
        value = answered.rows[0][0] if answered.rows and answered.rows[0] else 0
        return int(cast("int", value or 0))

    async def each(self) -> AsyncIterator[T]:
        """The rows one at a time, as their parts arrive: for more than fits in memory.

        The server reads them from one snapshot of five seconds at most.
        Ordered by columns by their names, a unique one last, as ``list`` is,
        it reads on past that after the last row it sent, and any other walk
        fails ``limit`` there. Inside a transaction it reads the rows ``all``
        does.
        """
        rows = self._runner.each_piece(_render(self._parts), _walk_order(self._parts.order))
        if rows is None:
            for row in await self.all():
                yield row
            return
        async for row in rows:
            yield self._read(row)

    async def list(self, *, limit: int = 100, after: str | None = None) -> Page[T]:
        """A page after the last row of the one before, by the query's order.

        An order that ends in a unique column, ``created_at`` then ``id``,
        never repeats or hides a row whatever is written between two pages; an
        order whose last column rows share still gives every row once, as long
        as none of those rows is written between the pages. next reads the
        next page, and only of this query; it is None when no row follows.
        """
        order = self._parts.order
        if not order or any(each.column is None for each in order):
            raise InvalidError("a page is read by the query order, of columns by their names: order_by(...) first")
        # A page reads its limit's rows after its cursor: the query's own limit or
        # offset would be dropped, and limit(100) page through every row.
        if self._parts.limit is not None or self._parts.offset is not None:
            raise InvalidError("list after a limit or an offset: list pages the rows itself and takes its own limit")
        limit = _whole(limit, "a page limit")
        digest = _digest(_render(_without_rules(self._parts)))
        # One row more than the page's: whether it shares the last row's order says where the next page starts.
        parts = replace(self._parts, limit=limit + 1 if limit > 0 else 0)
        cursor = _cursor_of(after, digest) if after is not None else None
        if cursor is not None:
            keyset = _keyset(order, cursor.values, at=cursor.given > 0)
            parts = replace(parts, conditions=(*parts.conditions, _Kept(keyset, True)))
            parts = replace(parts, offset=cursor.given or None)
        answered = await self._runner.rows(_render(parts), "all")
        following = _next_cursor(answered, order, limit, cursor)
        rows = self._rows(replace(answered, rows=answered.rows[:limit]))
        return page_of("RowPage", rows, None if following is None else _cursor_text(following, digest))

    async def explain(self) -> list[str]:
        """SQLite's plan for the query, a line a step."""
        rendered = _render(self._parts)
        answered = await self._runner.rows(Sql(f"explain query plan {rendered.text}", rendered.values), "all")
        detail = answered.columns.index("detail")
        return [str(row[detail]) for row in answered.rows]

    async def update(
        self, values: Mapping[str, Any] | None = None, /, *, if_version: int | None = None, **columns: Any
    ) -> Done:
        """Sets columns of the rows the conditions match, and says how many changed.

        A versioned table's version goes up by one. With ``if_version``, the update
        writes every row only if each is at that version, and otherwise
        nothing, raising ConflictError: ``await one.update({"title": t}, if_version=seen.version)``.
        """
        self._refuse_every_row("an update")
        sets = {**(values or {}), **columns}
        if not sets:
            raise InvalidError("an update sets at least one column")
        texts: list[str] = []
        out: list[SqlArg] = []
        for name, value in sets.items():
            if name == self._version:
                raise self._refusal("the version column is the handle's to raise: set the others")
            if isinstance(value, Sql):
                piece = checked(value)
                texts.append(f"{ident_of(name)} = {piece.text}")
                out.extend(piece.values)
            else:
                texts.append(f"{ident_of(name)} = ?")
                out.append(field_of(value, name))
        self._names_its_author("an update", sets)
        return await self._edit(texts, out, self._parts.sees, if_version, merges=True)

    async def delete(self, *, if_version: int | None = None) -> Done:
        """Deletes the rows the conditions match, and says how many it deleted.

        On a table with a deleted column it marks the live ones instead, with
        the store's time in the mark's unit, and raises a versioned table's
        version; ``if_version`` is update's.
        """
        self._refuse_every_row("a delete")
        deleted = self._parts.deleted
        if deleted is None:
            if if_version is not None:
                raise self._refusal("if_version on a delete is a mark's: open the table with a deleted column")
            return await self._delete_for_good()
        marks = [f"{ident_of(deleted)} = ?"]
        return await self._edit(marks, [], "live", if_version, now=self._parts.unit, merges=False)

    def with_deleted(self) -> Query[T]:
        """The query of every row, those the deleted column marks among them."""
        return self._seeing("all")

    def deleted_only(self) -> Query[T]:
        """The query of the rows the deleted column marks, and of no other."""
        return self._seeing("deleted")

    async def restore(self) -> Done:
        """Clears the mark of the marked rows the conditions match, whichever rows the handle shows.

        It says how many came back; a versioned table's version goes up by one.
        """
        self._refuse_every_row("a restore")
        deleted = self._parts.deleted
        if deleted is None:
            raise self._refusal("a restore clears a mark: open the table with a deleted column")
        return await self._edit([f"{ident_of(deleted)} = null"], [], "deleted", None, merges=False)

    async def purge(self) -> Done:
        """Deletes for good the rows the conditions match of those the handle shows.

        Those are the marked ones of ``deleted_only()``, or every one of
        ``with_deleted()``. A handle that shows the live rows alone refuses it,
        so that nothing live is purged by a handle that forgot to ask.
        """
        self._refuse_every_row("a purge")
        if self._parts.sees == "live":
            raise self._refusal(
                "a purge deletes for good, and only what deleted_only() or with_deleted() shows: ask one first"
            )
        return await self._delete_for_good()

    async def _delete_for_good(self) -> Done:
        """Deletes from the file the rows the conditions match, of those the handle shows, their history with them."""
        where = _conditions_text((*self._parts.conditions, *_shown(self._parts, self._parts.sees)))
        statement = Sql(f"delete from {ident_of(self._parts.table)} where {where.text}", where.values)
        return await self._runner.exec_piece(self._keeping(statement, merges=False))

    def _keeping(self, statement: Sql, *, merges: bool) -> Sql:
        """A write of the handle's, keeping the rows it changes when the handle has a history.

        merges is false for a delete and a restore, which name no one.
        """
        history = self._parts.history
        if history is None:
            return statement
        return replace(statement, history=history if merges else Keeping({**history, "merge": None}))

    def _names_its_author(self, what: str, sets: Container[str]) -> None:
        """Refuses a write that leaves unsaid who makes it, on a handle whose history says who made each version."""
        by = None if self._parts.history is None else self._parts.history["by"]
        if by is not None and by not in sets:
            raise self._refusal(f"{what} sets {by}, who makes it: the history tells versions by it")

    async def _edit(
        self,
        sets: list[str],
        values: list[SqlArg],
        sees: _Sees,
        if_version: int | None,
        *,
        now: Unit | None = None,
        merges: bool,
    ) -> Done:
        """An update of the rows sees shows of those the conditions match: update, a marking delete, restore.

        A versioned table's version goes up by one. With if_version, one statement
        writes every row the conditions match or none, guarded by a read of a
        row at another version, and after one that wrote none, the same read
        in the same transaction tells a conflict from no row at all. With now
        the store's time in that unit goes first, the value of the first set's ?.
        merges is whether a history may take the edit into the one before it.
        """
        version = None if self._version is None else ident_of(self._version)
        if version is not None:
            sets.append(f"{version} = {version} + 1")
        table = ident_of(self._parts.table)
        named = (*self._parts.conditions, *_shown(self._parts, sees))

        def updating(conditions: tuple[_Kept, ...]) -> Sql:
            where = _conditions_text(conditions)
            text = f"update {table} set {', '.join(sets)} where {where.text}"
            return self._keeping(Sql(text, (*values, *where.values), now=now), merges=merges)

        if if_version is None:
            return await self._runner.exec_piece(updating(named))
        if version is None:
            raise self._refusal("if_version is a versioned table's: open the table with a version column")
        at = _whole(if_version, "a version")
        other = _conditions_text((*named, _Kept(Sql(f"{version} is not ?", (at,)), True)))
        guard = _Kept(Sql(f"not exists (select 1 from {table} where {other.text})", other.values), True)
        statement = updating((*named, _Kept(Sql(f"{version} = ?", (at,)), True), guard))
        why = Sql(f"select {version} from {table} where {other.text} limit 1", other.values)
        label, name = self._runner.label, self._parts.table

        async def edit(on: Runner) -> Done:
            done = await on.exec_piece(statement)
            if done.changes > 0:
                return done
            found = await on.rows(why, "one")
            if not found.rows:
                return done
            raise ConflictError(f"{label}: table {name}: the row is at version {found.rows[0][0]}, not {at}")

        return await self._runner.in_tx(edit)

    def _seeing(self, sees: _Sees) -> Query[T]:
        if self._parts.deleted is None:
            raise self._refusal("only a table with a deleted column has marked rows to show")
        return self._with(sees=sees)

    def _refusal(self, why: str) -> InvalidError:
        return InvalidError(f"{self._runner.label}: table {self._parts.table}: {why}")

    def _read(self, row: dict[str, Any]) -> T:
        return cast("T", reader(self._of)(row))

    def _rows(self, answered: Answered) -> list[T]:
        check_columns(answered.columns)
        includes = {each.name: each for each in self._parts.includes}
        out: list[T] = []
        for values in answered.rows:
            row = row_of(answered.columns, values)
            for name, included in includes.items():
                if name in row:
                    row[name] = _included_rows(included, row[name])
            out.append(self._read(row))
        return out

    def _with(self, **changed: Any) -> Query[T]:
        return Query(self._runner, self._of, replace(self._parts, **changed), self._version)

    def _joined(self, kind: Literal["join", "left join"], table: str | Query[Any], on: str | Sql) -> Query[T]:
        condition = checked(Sql(on) if isinstance(on, str) else on)
        joined = self._named(table) if isinstance(table, str) else table._parts
        if joined.conditions or joined.joins or _is_shaped(joined):
            raise InvalidError(f"a join of {joined.table} with a query's steps: say them in the query that joins it")
        return self._with(joins=(*self._parts.joins, _Join(kind, joined, condition)))

    def _named(self, table: str) -> _Parts:
        """A table a join names: refused when a handle gave it a rule, which a name alone would read past."""
        name, alias = _table_ref(table)
        if _known_as(name) in self._runner.ruled():
            raise mistake("sql/no-viewer", f"a join of {name} by its name, which would read the rows its rule hides")
        return _Parts(name, alias)

    def _refuse_every_row(self, what: str) -> None:
        """Refuses an update or a delete of every row, which SQL says plainly."""
        if not [each for each in self._parts.conditions if each.piece.text != "1"]:
            raise mistake("sql/no-condition", f"{what} without a condition")
        if self._parts.joins:
            raise InvalidError(f"{what} of a join: write it in SQL")
        # SQLite's update and delete take none of these: limit(10).delete()
        # would delete every row the conditions match.
        if _is_shaped(self._parts):
            raise InvalidError(
                f"{what} with a limit, offset, order, group, select or include: "
                "narrow it by conditions, or write it in SQL"
            )


@noted
class Table[T](Query[T]):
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

    def __init__(
        self,
        runner: Runner,
        name: str,
        of: Any = None,
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
    ) -> None:
        table, alias = _table_ref(name)
        if version is not None and (not isinstance(version, str) or not version):  # pyright: ignore[reportUnnecessaryIsInstance]
            raise InvalidError("a table's version option is a column's name")
        mark = mark_of(deleted, "a table's deleted option")
        parts = _Parts(table, alias) if mark is None else _Parts(table, alias, deleted=mark.column, unit=mark.unit)
        super().__init__(runner, of, parts, version)
        self.name = table
        if history is not None:
            self._parts = replace(parts, history=self._kept_in(history))
        if version is not None:
            runner.track(table, version, self._parts.history)

    @overload
    async def insert(self, row: T | Mapping[str, Any], /) -> T: ...
    @overload
    async def insert(self, rows: Sequence[T | Mapping[str, Any]], /) -> list[T]: ...
    async def insert(self, given: Any, /) -> Any:
        """Inserts a row and gives it back as the file keeps it; a list of rows is one write, all or none.

        On a versioned table the row starts at version 0, whatever it gives for the column.
        """
        many = isinstance(given, list | tuple)
        rows = cast("Sequence[Any]", given) if many else [given]
        if not rows:
            return []
        statement = _insert_of(self.name, [fields_of(row) for row in rows], self._version)
        answered = await self._runner.rows(Sql(f"{statement.text} returning *", statement.values), "all")
        read = self._rows(answered)
        return read if many else read[0]

    @overload
    async def upsert(
        self,
        row: T | Mapping[str, Any],
        /,
        *,
        conflict: str | Sequence[str],
        update: Sequence[str],
        where: Condition | None = None,
    ) -> T | None: ...
    @overload
    async def upsert(
        self,
        rows: Sequence[T | Mapping[str, Any]],
        /,
        *,
        conflict: str | Sequence[str],
        update: Sequence[str],
        where: Condition | None = None,
    ) -> list[T]: ...
    async def upsert(
        self,
        given: Any,
        /,
        *,
        conflict: str | Sequence[str],
        update: Sequence[str],
        where: Condition | None = None,
    ) -> Any:
        """Inserts a row, or, when its key is taken, sets the columns update names on the row that holds it.

        It does so when that row meets where, and gives back the row as the
        file keeps it, or None when where kept it. A list of rows is one
        statement, all of them or none, and gives back the rows it wrote,
        without those whose key where kept. On a table with a deleted column
        the update clears a row's mark, since the row came back, and on a
        versioned one it raises the version.
        """
        if not conflict:
            raise InvalidError("an upsert names its conflict columns, the key")
        if not update:
            raise InvalidError("an upsert names the columns its update sets")
        many = isinstance(given, list | tuple)
        rows = cast("Sequence[Any]", given) if many else [given]
        if not rows:
            return []
        keys = [ident_of(each) for each in ([conflict] if isinstance(conflict, str) else conflict)]
        insert = _insert_of(self.name, [fields_of(row) for row in rows], self._version)
        if self._version is not None and self._version in update:
            raise self._refusal("the version column is the handle's to raise: update the others")
        self._names_its_author("an upsert", update)
        named = [f"{ident_of(name)} = excluded.{ident_of(name)}" for name in update]
        if self._parts.deleted is not None:
            named.append(f"{ident_of(self._parts.deleted)} = null")
        if self._version is not None:
            named.append(f"{ident_of(self._version)} = {ident_of(self._version)} + 1")
        sets = ", ".join(named)
        text = f"{insert.text} on conflict ({', '.join(keys)}) do update set {sets}"
        values = list(insert.values)
        # in an upsert's update, a column is the row's that holds the key
        conditions = [] if where is None else [_kept_of(where)]
        if self._parts.rule is not None:
            conditions.append(self._parts.rule)
        if conditions:
            condition = _conditions_text(conditions)
            text += f" where {condition.text}"
            values.extend(condition.values)
        statement = self._keeping(Sql(f"{text} returning *", tuple(values)), merges=True)
        answered = await self._runner.rows(statement, "all" if many else "one")
        read = self._rows(answered)
        return read if many else read[0] if read else None

    async def history(self, *key: Any) -> list[Past[T]]:
        """The past versions of the row under key, the newest first, from the table the history option names.

        Each is the row as it was, as ``all`` reads one, and when an edit
        replaced it. The key is the primary key's value, or the values of a
        key of several columns in its order, ``history(7, "a")``. The row as it
        is now is not among them, nor need it be there: a marked row's history
        reads on.
        """
        history = self._parts.history
        if history is None:
            raise self._refusal("a history is a handle's that keeps one: open the table with the history option")
        values = tuple(cell_of(value, "a row's key") for value in key)
        named = await self._runner.rows(
            Sql("select name from pragma_table_info(?) where pk > 0 order by pk", (self.name,)), "all"
        )
        columns = [str(row[0]) for row in named.rows]
        if not columns:
            raise self._refusal("a history needs a primary key, and the table has none")
        if len(columns) != len(values):
            raise self._refusal(f"its key is ({', '.join(columns)}), and history was given {len(values)} values")
        row = Sql(" and ".join(f"{_whole_ident(column)} = ?" for column in columns), values, True)
        return self._past(await self._runner.rows(_past_sql(self._parts, history, row), "all"))

    def _past(self, answered: Answered) -> list[Past[T]]:
        """The past versions a history's rows hold, each with when it was replaced."""
        if not answered.rows:
            return []
        if _CHANGED_AT not in answered.columns:
            raise self._refusal(f"its history has no column {_CHANGED_AT}")
        place = answered.columns.index(_CHANGED_AT)
        columns = [column for column in answered.columns if column != _CHANGED_AT]
        times = [row[place] for row in answered.rows]
        rows = self._rows(
            replace(answered, columns=columns, rows=[[*r[:place], *r[place + 1 :]] for r in answered.rows])
        )
        return [Past(row, self._changed_at(at)) for row, at in zip(rows, times, strict=True)]

    def _changed_at(self, kept: SqlValue) -> datetime:
        """When a past version was replaced, as changed_at keeps it in the unit of the table's mark."""
        if not isinstance(kept, int):
            raise self._refusal(f"a history's {_CHANGED_AT} that is no integer")
        return moment(kept * 1000 if self._parts.unit == "s" else kept)

    def _kept_in(self, given: History) -> Keeping:
        """What the handle's edits keep, from the table's history option."""
        if not isinstance(given, History) or not isinstance(given.table, str) or not given.table:  # pyright: ignore[reportUnnecessaryIsInstance]
            raise self._refusal("a history is a sql.History, which names its table")
        if given.keep is not None and (not isinstance(given.keep, int) or given.keep < 1):  # pyright: ignore[reportUnnecessaryIsInstance]
            raise self._refusal(f"a history keeps 1 version at least, a whole number of them, not {given.keep}")
        if given.by is not None and (not isinstance(given.by, str) or not given.by):  # pyright: ignore[reportUnnecessaryIsInstance]
            raise self._refusal("a history's by is a column's name")
        if self._version is None:
            raise self._refusal("a history keeps a row's versions: open the table with a version column")
        return {
            "table": self.name,
            "history": given.table,
            "version": self._version,
            "keep": given.keep,
            "merge": None if given.merge is None else ms(given.merge, "a history's merge"),
            "by": given.by,
            "unit": self._parts.unit,
        }


def runner_of(table: Table[Any] | VisibleTable[Any, Any]) -> Runner:
    """What reads and writes a table: its database, or a transaction of it."""
    return table._runner  # pyright: ignore[reportPrivateUsage]


def table_on(table: Table[Any] | VisibleTable[Any, Any], runner: Runner) -> Any:
    """The table as runner reads and writes it, with everything it was opened with."""
    if isinstance(table, VisibleTable):
        return VisibleTable(table_on(table._table, runner), table._visible)  # pyright: ignore[reportPrivateUsage]
    taken = copy.copy(table)
    taken._runner = runner  # pyright: ignore[reportPrivateUsage]
    return taken


def _kept_to[T](table: Table[T], rule: Condition) -> Table[T]:
    """The table with its rows kept to a condition its rule gave for somebody."""
    seen = copy.copy(table)
    seen._parts = replace(table._parts, rule=_kept_of(rule))  # pyright: ignore[reportPrivateUsage]
    return seen


class VisibleTable[T, W]:
    """A table some of whose rows only some may see, from ``db.table`` with ``visible``.

    It reads and writes nothing until it is told who asks: its queries are
    ``for_(viewer)``'s, or ``unscoped()``'s::

        def open_to(who: Viewer) -> tinystore.Condition:
            return sql("1") if who.editor else sql("opens_at is null or opens_at <= ?", now())


        pages = db.table("pages", Page, deleted="deleted_at", visible=open_to)
        await pages.for_(viewer).where(book=book).all()

    The rule is a condition written for who asks, a piece of SQL or equal
    values. Every query and write of ``for_(viewer)`` keeps to it, and so does
    a join, an include and the history of that handle. It names the table's
    columns plainly, or by the table's own name, ``pages.book``, where a
    subquery of its own needs it. One that gives nothing is InvalidError, and
    never every row: a rule that shows every row is ``sql("1")``. SQL by hand
    is not rewritten.
    """

    def __init__(self, table: Table[T], visible: Callable[[W], Condition]) -> None:
        self._table = table
        self._visible = visible
        self._runner = runner_of(table)
        self.name = table.name
        if not callable(visible):  # pyright: ignore[reportUnnecessaryComparison]
            raise InvalidError(f"{self._runner.label}: table {table.name}: visible is a function of who asks")
        self._runner.ruled().add(_known_as(table.name))

    def for_(self, who: W) -> Table[T]:
        """The table as who sees it.

        A row they may not see is not there: no query finds or counts it, and
        an update, a delete, a restore, a purge and an upsert's update leave it
        as it is. An insert is not asked about: it changes no row that is
        there, and gives back the row it wrote, one who may not see among them.
        The rule is asked here, once, a time in it too: make a handle for each
        request.
        """
        given = self._visible(who)
        if _is_nothing(given):
            raise InvalidError(
                f"{self._runner.label}: table {self.name}: its rule of who sees its rows: it gave no SQL: "
                'a rule that shows every row is sql("1")'
            )
        return _kept_to(self._table, given)

    def unscoped(self) -> Table[T]:
        """The table with every row, whoever may see it: a job's, an export's, an administrator's."""
        return self._table

    if not TYPE_CHECKING:

        def __getattr__(self, name: str) -> Any:
            """Refuses what a table would do, which a program without types may ask of this one."""
            # _parts and _embedded are what a join and a piece of SQL ask of a table
            if name != "_parts" and not hasattr(Table, name):
                raise AttributeError(f"a VisibleTable has no {name}")
            raise mistake("sql/no-viewer", f"table {self.name}: it is read for somebody, and nobody was named")


def _is_nothing(given: object) -> bool:
    """Whether a rule gave no condition: nothing at all, no column or an empty text."""
    if isinstance(given, Sql):
        return not given.text.strip()
    return not isinstance(given, Mapping) or not given


_CHANGED_AT = "changed_at"
"""The history's own column: when its row was replaced."""


def _whole_ident(name: str) -> str:
    """A name quoted as one, a point in it its own: as SQLite gave it, or as the server reads a history's names."""
    return '"' + name.replace('"', '""') + '"'


_NAME = r'("(?:[^"]|"")+"|[A-Za-z_][\w$]*)'
_ALIASED = re.compile(rf"\s+as\s+{_NAME}\s*$", re.IGNORECASE)
_COLUMN = re.compile(rf"^(?:{_NAME}\.)?{_NAME}$")


def names_of(select: str, describe: str) -> list[str]:
    """The names of the columns a select's text gives, in their order: a column's own, or what follows its as."""

    def bare(quoted: str) -> str:
        return quoted[1:-1].replace('""', '"') if quoted.startswith('"') else quoted

    names: list[str] = []
    for item in _items_of(select):
        aliased = _ALIASED.search(item)
        column = _COLUMN.match(item)
        found = aliased[1] if aliased else column[2] if column else None
        if found is None:
            raise InvalidError(f"{describe}: the column {item!r} needs a name: write it as ... as name")
        if bare(found) in names:
            raise InvalidError(f"{describe}: two columns named {bare(found)}")
        names.append(bare(found))
    return names


def _items_of(select: str) -> list[str]:
    """A select's items: its text cut at the commas outside quotes and parentheses."""
    items: list[str] = []
    depth = start = at = 0
    while at < len(select):
        c = select[at]
        if c in "'\"`":
            at = select.find(c, at + 1)
            if at < 0:
                break
        elif c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
        elif c == "," and depth == 0:
            items.append(select[start:at].strip())
            start = at + 1
        at += 1
    items.append(select[start:].strip())
    return items


def _included_text(included: _Included) -> Sql:
    """An included query as one value of its row: its rows as SQL literals, (1,'a'),(2,NULL), in its order.

    SQLite's quote() writes an integer, a float, a text and bytes so that each
    reads back as it is kept, where JSON would lose bytes and a float's last
    digits.
    """
    child = included.parts
    order = [(each, f'"$o{at + 1}"') for at, each in enumerate(child.order)]
    select = child.select
    assert select is not None
    inner = _render(
        replace(
            child,
            select=Sql(
                ", ".join([select.text, *(f"{each.piece.text} as {alias}" for each, alias in order)]),
                (*select.values, *(value for each, _ in order for value in each.piece.values)),
            ),
        )
    )
    row = " || ',' || ".join(_literal_of(column) for column in included.columns)
    ordered = "" if not order else " order by " + ", ".join(f"{alias} {each.direction}" for each, alias in order)
    return Sql(f"(select group_concat('(' || {row} || ')', ','{ordered}) from ({inner.text}))", inner.values)


def _literal_of(column: str) -> str:
    """A column as an SQL literal that keeps it whole: quote() cuts a text at a zero byte, so it goes as its bytes."""
    c = _whole_ident(column)
    return (
        f"case when typeof({c}) = 'text' and instr(cast({c} as blob), x'00') > 0 "
        f"then 'T' || quote(cast({c} as blob)) else quote({c}) end"
    )


def _included_rows(included: _Included, kept: Any) -> list[Any]:
    """The rows a row's included query gave, read as that query reads them."""
    if kept is None:
        return []
    if not isinstance(kept, str):
        raise CorruptError(f"the included {included.name!r} came back as no text")
    read = reader(included.of)
    return [read(row_of(included.columns, values)) for values in literal_rows(kept)]


def literal_rows(text: str) -> list[list[SqlValue]]:
    """The rows an included query gave, read from their literals: (1,'it''s',NULL),(2,X'00ff',1.5)."""
    reading = _Literals(text)
    rows: list[list[SqlValue]] = []
    while not reading.done:
        reading.expect("(")
        row = [reading.literal()]
        while reading.next == ",":
            reading.expect(",")
            row.append(reading.literal())
        reading.expect(")")
        rows.append(row)
        if not reading.done:
            reading.expect(",")
    return rows


class _Literals:
    """A reader of SQL literals as SQLite's quote() writes them."""

    def __init__(self, text: str) -> None:
        self._text = text
        self._at = 0

    @property
    def done(self) -> bool:
        return self._at >= len(self._text)

    @property
    def next(self) -> str:
        return self._text[self._at] if self._at < len(self._text) else ""

    def expect(self, wanted: str) -> None:
        if self.next != wanted:
            raise self._broken()
        self._at += 1

    def literal(self) -> SqlValue:
        match self.next:
            case "'":
                return self._quoted()
            case "X":
                return self._hex()
            case "T":
                self._at += 1
                return self._hex().decode()
            case _:
                if self._text.startswith("NULL", self._at):
                    self._at += 4
                    return None
                return self._number()

    def _quoted(self) -> str:
        """A text in single quotes, a quote inside it doubled."""
        value = ""
        self._at += 1
        while True:
            end = self._text.find("'", self._at)
            if end < 0:
                raise self._broken()
            value += self._text[self._at : end]
            self._at = end + 1
            if self.next != "'":
                return value
            value += "'"
            self._at += 1

    def _hex(self) -> bytes:
        """Bytes as X'00ff'."""
        end = self._text.find("'", self._at + 2)
        digits = self._text[self._at + 2 : max(end, 0)]
        if not self._text.startswith("X'", self._at) or end < 0 or not re.fullmatch(r"(?:[0-9A-Fa-f]{2})*", digits):
            raise self._broken()
        self._at = end + 1
        return bytes.fromhex(digits)

    def _number(self) -> int | float:
        """An integer, or a float, which quote() writes with a point or an exponent."""
        end = self._at
        while end < len(self._text) and self._text[end] not in ",)":
            end += 1
        word = self._text[self._at : end]
        self._at = end
        if re.fullmatch(r"-?\d+", word):
            return int(word)
        try:
            return float(word)
        except ValueError:
            raise self._broken() from None

    def _broken(self) -> CorruptError:
        return CorruptError(f"included rows that do not read at {self._at}: {self._text[self._at : self._at + 20]}")


_TABLE = re.compile(r"\s*([A-Za-z_][\w$]*(?:\.[A-Za-z_][\w$]*)?)(?:\s+(?:as\s+)?([A-Za-z_][\w$]*))?\s*", re.IGNORECASE)


def _table_ref(text: str) -> tuple[str, str | None]:
    """ "orders" or "orders as o": its name and its alias."""
    matched = _TABLE.fullmatch(text)
    if matched is None:
        raise InvalidError(f"the table {text!r}: a table is its name, and an alias after as")
    return matched[1], matched[2]


def _own_name(table: str) -> str:
    """A table's name without the schema before it."""
    return table.rsplit(".", 1)[-1]


def _known_as(table: str) -> str:
    """A table's name as SQLite finds it: whatever its case, ``main.`` before it or not."""
    return _own_name(table).lower()


def _is_shaped(parts: _Parts) -> bool:
    """Whether the query has what an update or a delete of SQLite's takes none of."""
    return bool(
        parts.limit is not None
        or parts.offset is not None
        or parts.order
        or parts.groups
        or parts.having
        or parts.select is not None
        or parts.includes
    )


def _without_rules(parts: _Parts) -> _Parts:
    """The query as it reads without its rules, which whom it is read for and when change and its cursors do not."""
    joins = tuple(replace(join, table=replace(join.table, rule=None)) for join in parts.joins)
    includes = tuple(replace(each, parts=_without_rules(each.parts)) for each in parts.includes)
    return replace(parts, rule=None, joins=joins, includes=includes)


def _past_sql(parts: _Parts, history: Keeping, row: Sql) -> Sql:
    """The past versions of row, the newest first.

    A table's rule is asked twice, of the row as it is now and of each version
    as it was: a page opened today shows nothing of what it said while it was
    closed, and one closed today nothing at all.
    """
    past, version = _whole_ident(history["history"]), _whole_ident(history["version"])
    if parts.rule is None:
        return Sql(f"select * from {past} where {row.text} order by {version} desc", row.values)
    seen = _conditions_text([_Kept(row, True), parts.rule])
    return Sql(
        f"select * from {past} as {ident_of(_own_name(parts.table))} where {seen.text} "
        f"and exists (select 1 from {ident_of(parts.table)} where {seen.text}) order by {version} desc",
        (*seen.values, *seen.values),
    )


def _kept_of(condition: Condition) -> _Kept:
    """A condition as one piece an and joins."""
    piece = checked(condition_of(condition))
    return _Kept(piece, piece.bare or grouped(piece.text))


def _kept(condition: Condition | str, values: Sequence[Any]) -> list[_Kept]:
    """A condition where takes, as the pieces an and joins."""
    if isinstance(condition, str):
        counted = placeholders(condition)
        if counted.positional != len(values) or counted.named or counted.numbered:
            raise mistake(
                "sql/placeholders",
                f"{counted.positional} placeholders and {len(values)} values: each ? takes one value",
            )
        return [_Kept(checked(sql(condition, *values)), False)]
    if values:
        raise InvalidError("a condition that is not text carries its values: pass it alone")
    if isinstance(condition, Sql):
        return [_kept_of(condition)]
    return [_Kept(condition_of({name: condition[name]}), True) for name in sorted(condition)]


def _shown(parts: _Parts, sees: _Sees) -> list[_Kept]:
    """What a handle keeps its table's rows to, beside a query's own conditions, where the table has its own name.

    That is the mark sees asks for, and the rule of who sees them.
    """
    return [each for each in (_mark(parts, sees), parts.rule) if each is not None]


def _mark(parts: _Parts, sees: _Sees, owner: str | None = None) -> _Kept | None:
    """The condition that shows the rows sees asks for, its column named by owner, a read's alias.

    None on a table without a deleted column, or for every row.
    """
    if parts.deleted is None or sees == "all":
        return None
    column = ident_of(parts.deleted if owner is None else f"{owner}.{parts.deleted}")
    return _Kept(Sql(f"{column} {'is null' if sees == 'live' else 'is not null'}"), True)


def _conditions_text(conditions: Sequence[_Kept]) -> Sql:
    return joined_with(
        [Sql(each.piece.text, each.piece.values, True) if each.bare else each.piece for each in conditions], "and"
    )


def _read_name(parts: _Parts) -> str:
    """The name a query's own table goes by in a read."""
    return parts.alias or (parts.table if parts.rule is None else _own_name(parts.table))


def _source_of(parts: _Parts, conditions: Sequence[_Kept]) -> Sql:
    """A table as a read names it after from or join.

    That is its name, or, when its rows are kept to conditions, a query of
    those rows under that name. There the conditions read as they do alone,
    whatever the query around joins, and a left join gives a row it hides as
    it gives one that is not there. SQLite reads such a query as part of the
    one around it, by the same indexes::

        (select * from "pages" where "deleted_at" is null and (opens_at is null or opens_at <= ?)) as "p"
    """
    name = ident_of(parts.table)
    if not conditions:
        return Sql(name if parts.alias is None else f"{name} as {ident_of(parts.alias)}")
    where = _conditions_text(conditions)
    return Sql(
        f"(select * from {name} where {where.text}) as {ident_of(parts.alias or _own_name(parts.table))}", where.values
    )


def _render(parts: _Parts) -> Sql:
    """The query as one statement."""
    values: list[SqlArg] = []
    columns = "*"
    if parts.select is not None:
        columns = parts.select.text
        values.extend(parts.select.values)
    elif parts.joins or parts.includes:
        columns = f"{ident_of(_read_name(parts))}.*"
    for included in parts.includes:
        listed = _included_text(included)
        columns += f", {listed.text} as {ident_of(included.name)}"
        values.extend(listed.values)
    # a join's columns of the same name would make the bare column ambiguous
    owner = _read_name(parts) if parts.alias or parts.joins else None
    rule = [] if parts.rule is None else [parts.rule]
    source = _source_of(parts, rule if owner else [])
    text = f"select {columns} from {source.text}"
    values.extend(source.values)
    for join in parts.joins:
        joined = _source_of(join.table, _shown(join.table, join.table.sees))
        text += f" {join.kind} {joined.text} on {join.on.text}"
        values.extend((*joined.values, *join.on.values))
    mark = _mark(parts, parts.sees, owner)
    conditions = [*parts.conditions, *([] if mark is None else [mark]), *([] if owner else rule)]
    if conditions:
        where = _conditions_text(conditions)
        text += f" where {where.text}"
        values.extend(where.values)
    if parts.groups:
        text += f" group by {', '.join(parts.groups)}"
    if parts.having:
        having = _conditions_text(parts.having)
        text += f" having {having.text}"
        values.extend(having.values)
    if parts.order:
        text += " order by " + ", ".join(f"{each.piece.text} {each.direction}" for each in parts.order)
        values.extend(value for each in parts.order for value in each.piece.values)
    if parts.limit is not None:
        text += " limit cast(? as integer)"
        values.append(parts.limit)
    if parts.offset is not None:
        text += f"{' limit -1' if parts.limit is None else ''} offset cast(? as integer)"
        values.append(parts.offset)
    return Sql(text, tuple(values))


def _walk_order(order: Sequence[_Order]) -> list[Ordered] | None:
    """The columns a walk's rows are ordered by, as its rows name them, when each is a column by its name.

    The server reads on past one snapshot by them, as ``list`` pages by them.
    """
    if not order or any(each.column is None for each in order):
        return None
    return [{"column": (each.column or "").split(".")[-1], "descending": each.direction == "desc"} for each in order]


@dataclass(frozen=True, slots=True)
class _Cursor:
    """Where a page ends: its last row's order values.

    When the row after it shares them, an order that ends in no unique
    column, ``given`` counts the rows of those values the pages gave so far,
    and the next page reads from the first of them and skips as many;
    otherwise it is 0, and the next page reads the rows past those values::

        order by views, pages of 2      views  1 1 | 1 2 | 2 3
        the first page's cursor         values [1], given 2: a third row of 1 follows
        the second page's cursor        values [2], given 1: a second row of 2 follows
    """

    values: list[SqlValue]
    given: int = 0


def _next_cursor(answered: Answered, order: Sequence[_Order], limit: int, after: _Cursor | None) -> _Cursor | None:
    """The cursor of the page after a page's rows and the one read after them: None when no row follows."""
    ordered = _order_values(answered, order)
    if limit == 0 or len(ordered) <= limit:
        return None
    last = limit - 1
    values = ordered[last]
    if not _same_values(ordered[limit], values):
        return _Cursor(values)
    run = 0
    while run < limit and _same_values(ordered[last - run], values):
        run += 1
    # A page that begins and ends among the rows its cursor's values name adds to what was given of them.
    before = after.given if after is not None and run == limit and _same_values(after.values, values) else 0
    return _Cursor(values, before + run)


def _order_values(answered: Answered, order: Sequence[_Order]) -> list[list[SqlValue]]:
    """The values of the order's columns in each of the rows."""
    if not answered.rows:
        return []
    places: list[int] = []
    for each in order:
        column = each.column or ""
        name = column.split(".")[-1]
        if name not in answered.columns:
            raise InvalidError(f"the page is ordered by {column}, which its rows lack: select it")
        places.append(answered.columns.index(name))
    return [[row[place] for place in places] for row in answered.rows]


def _same_values(a: Sequence[SqlValue], b: Sequence[SqlValue]) -> bool:
    """Whether SQLite orders two rows' values as one: an integer and the real that is exactly it are, as ``1 is 1.0``.

    Python's ``==`` says the same: it compares an int and a float exactly, and text never equals bytes.
    """
    return len(a) == len(b) and all(x == y for x, y in zip(a, b, strict=True))


def _keyset(order: Sequence[_Order], after: Sequence[SqlValue], *, at: bool = False) -> Sql:
    """The condition that starts a page after a row's order values, or ``at`` them, the rows that share them too.

    SQLite orders a null before every value, first in ascending order and last
    in descending, and a comparison with a null is never true: equal is `is`,
    and past a null is every value ascending and nothing descending::

        after   ("views" > ? or ("views" is ? and "id" > ?))
        at      ("views" > ? or ("views" is ? and "id" > ?) or ("views" is ? and "id" is ?))
    """
    alternatives: list[str] = []
    values: list[SqlArg] = []
    for place, each in enumerate(order):
        column = each.piece.text
        value = after[place] if place < len(after) else None
        if value is None and each.direction == "desc":
            continue
        equal = [f"{earlier.piece.text} is ?" for earlier in order[:place]]
        values.extend(after[:place])
        if value is None:
            past = f"{column} is not null"
        else:
            past = f"{column} > ?" if each.direction == "asc" else f"({column} < ? or {column} is null)"
            values.append(value)
        alternatives.append(past if not equal else f"({' and '.join([*equal, past])})")
    if at:
        same = [f"{each.piece.text} is ?" for each in order]
        alternatives.append(same[0] if len(same) == 1 else f"({' and '.join(same)})")
        values.extend(after[place] if place < len(after) else None for place in range(len(order)))
    if not alternatives:
        return Sql("0", ())
    return Sql(f"({' or '.join(alternatives)})", tuple(values))


def _jsonable(value: Any) -> Any:
    return {"b": value.hex()} if isinstance(value, bytes) else value


def _digest(statement: Sql) -> str:
    """A short digest of a query, which a cursor carries so that another query refuses it."""
    text = f"{statement.text}\0{json.dumps([_jsonable(v) for v in statement.values])}"
    hash_ = 0x811C9DC5
    for byte in text.encode():
        hash_ = ((hash_ ^ byte) * 0x01000193) & 0xFFFFFFFF
    return format(hash_, "x")


def _cursor_text(cursor: _Cursor, digest: str) -> str:
    """A cursor as a page's next carries it.

    The query's digest q, the order values v and, when rows share them, how many were given, g.
    """
    written: dict[str, Any] = {"q": digest, "v": [_jsonable(v) for v in cursor.values]}
    if cursor.given > 0:
        written["g"] = cursor.given
    text = json.dumps(written, separators=(",", ":"))
    return base64.urlsafe_b64encode(text.encode()).decode().rstrip("=")


def _cursor_of(cursor: str, digest: str) -> _Cursor:
    not_one = "a cursor that is not one"
    try:
        read = json.loads(base64.urlsafe_b64decode(cursor + "=" * (-len(cursor) % 4)))
    except (ValueError, TypeError):
        raise mistake("page/wrong-cursor", not_one) from None
    kept = cast("dict[str, Any]", read) if isinstance(read, dict) else {}
    if kept.get("q") != digest or not isinstance(kept.get("v"), list):
        raise mistake("page/wrong-cursor", "a cursor of another query: a page's next reads only the query that made it")
    given = kept.get("g", 0)
    if "g" in kept and (isinstance(given, bool) or not isinstance(given, int) or given <= 0):
        raise mistake("page/wrong-cursor", not_one)
    items = cast("list[Any]", kept["v"])
    values = [bytes.fromhex(cast("dict[str, str]", v)["b"]) if isinstance(v, dict) else v for v in items]
    return _Cursor(values, given)


def _insert_of(table: str, rows: Sequence[dict[str, Any]], version: str | None) -> Sql:
    """An insert of rows of the same columns, the first row's, each row's version 0 whatever it gave."""
    names = list(rows[0])
    if not names:
        raise InvalidError("a row to insert with no column")
    values: list[SqlArg] = []
    tuples: list[str] = []
    for at, row in enumerate(rows):
        extra = [name for name in row if name not in names]
        if extra:
            raise InvalidError(
                f"row {at + 1} has {', '.join(extra)}, which the first row has not: insert rows of one shape"
            )
        values.extend(0 if name == version else field_of(row.get(name), name) for name in names)
        tuples.append(f"({', '.join('?' for _ in names)})")
    columns = ", ".join(ident_of(name) for name in names)
    return Sql(f"insert into {ident_of(table)} ({columns}) values {', '.join(tuples)}", tuple(values))


def _whole(n: int, what: str) -> int:
    if isinstance(n, bool) or not isinstance(n, int) or n < 0:  # pyright: ignore[reportUnnecessaryIsInstance]
        raise InvalidError(f"{what} of {n!r}: a whole number")
    return n
