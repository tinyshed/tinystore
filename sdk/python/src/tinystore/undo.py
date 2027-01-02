"""What a transaction changed, as docs/sql/history-and-undo.md has it.

An undo takes it back column by column, and a preview says every row it would
change and keeps none of it.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import TYPE_CHECKING, Any, Literal

if TYPE_CHECKING:
    from collections.abc import Mapping, Sequence

    from ._rows import SqlValue


@dataclass(frozen=True, slots=True)
class Skipped:
    """A row that an undo left, or left in part, as others made it since."""

    table: str
    key: Any
    """its primary key's value, a tuple for a key of several columns, or its rowid in a table without one"""
    columns: list[str]
    """the columns somebody changed since; none when the row as a whole cannot go back: another holds its key or
    a unique value of it, other rows refer to it, or the row it refers to is gone"""


@dataclass(frozen=True, slots=True)
class Undone:
    """What an undo took back."""

    undone: int
    """the rows that went back, in whole or in some of their columns"""
    skipped: list[Skipped] = field(default_factory=list[Skipped])
    """what stayed, since somebody changed it after the transaction did"""
    redo: str | None = None
    """takes this undo back in its turn, given to ``db.undo``; None when it changed nothing, as the second undo of
    one id does"""


@dataclass(frozen=True, slots=True)
class RowChange:
    """What a transaction would do to one row."""

    table: str
    key: Any
    """its primary key's value, a tuple for a key of several columns, or its rowid in a table without one"""
    op: Literal["insert", "update", "delete"]
    before: Mapping[str, SqlValue] | None
    """the columns an update changes as they are, or the whole row a delete takes; None for an insert"""
    after: Mapping[str, SqlValue] | None
    """the same columns as they would be, or the whole row an insert adds; None for a delete"""


@dataclass(frozen=True, slots=True)
class Preview[R]:
    """What a transaction returned, and every row it would have changed."""

    value: R
    changes: list[RowChange]
    """one a row, in the order the transaction first touched each"""


def _key_of(values: Sequence[Any]) -> Any:
    return values[0] if len(values) == 1 else tuple(values)


def undone_of(answer: Mapping[str, Any]) -> Undone:
    skipped = [
        Skipped(one.get("table", ""), _key_of(one.get("key", [])), list(one.get("columns", [])))
        for one in answer.get("skipped", [])
    ]
    return Undone(answer.get("undone", 0), skipped, answer.get("redo"))


def row_change_of(change: Mapping[str, Any]) -> RowChange:
    columns = change.get("columns", [])

    def cells(values: Sequence[Any] | None) -> dict[str, SqlValue] | None:
        return None if values is None else dict(zip(columns, values, strict=True))

    return RowChange(
        change.get("table", ""),
        _key_of(change.get("key", [])),
        change.get("op", "update"),
        cells(change.get("before")),
        cells(change.get("after")),
    )
