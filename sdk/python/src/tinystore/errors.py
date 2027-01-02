"""What failed, as the store's error or the SDK's own says it.

Each code is a class of its own, so a caller catches ``ConflictError`` as a Go
program asks ``errors.Is(err, tinystore.ErrConflict)``::

    try:
        await settings.set("home", page, if_version=entry.version)
    except tinystore.ConflictError:
        ...  # read again, then decide
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from typing import TYPE_CHECKING, ClassVar, Literal

from ._wire.reasons import reasons

if TYPE_CHECKING:
    from ._wire.reasons import Reason

What = dict[str, str | bytes]
"""The item a failure is about, by the names the store gives: a bucket and a
key, a queue and an id, a series' labels, a table and a constraint. A value
whose bytes are not UTF-8, as a key of bytes may be, comes as its bytes."""


@dataclass(frozen=True, slots=True)
class Constraint:
    """A constraint a database's write broke, as SQLite names it.

    A unique or a primary key already held is a ConflictError, any other an
    InvalidError::

        except tinystore.ConflictError as err:
            if err.constraint and "email" in err.constraint.columns:
                return "that email is taken"
    """

    kind: Literal["unique", "primaryKey", "foreignKey", "check", "notNull"]
    table: str | None
    """the table, when SQLite names it"""
    columns: list[str]
    """the columns, when SQLite names them"""
    name: str | None
    """a check's name, or its text when it has none; the index of a unique key on an expression"""


_CONSTRAINTS = ("unique", "primaryKey", "foreignKey", "check", "notNull")


def _constraint_of(what: What) -> Constraint | None:
    def text(name: str) -> str | None:
        value = what.get(name)
        return value if isinstance(value, str) else None

    kind = text("constraint")
    if kind not in _CONSTRAINTS:
        return None
    columns = text("columns")
    return Constraint(
        kind,  # type: ignore[arg-type]
        text("table"),
        [] if columns is None else columns.split(", "),
        text("name"),
    )


def _reason_of(what: What) -> str | None:
    """The reason an error's facts give: its own, or the limit's that a server older than the reasons names alone."""
    reason, limit = what.get("reason"), what.get("limit")
    if isinstance(reason, str):
        return reason
    if not isinstance(limit, str):
        return None
    named = f"limit/{re.sub('[^a-zA-Z0-9]+', '-', limit)}"
    return named if named in reasons else None


class TinystoreError(Exception):
    code: ClassVar[str] = "internal"

    def __init__(self, message: str, what: What | None = None) -> None:
        super().__init__(message)
        self.message = message
        self.what: What = what if what is not None else {}
        self.constraint: Constraint | None = _constraint_of(self.what)
        """the constraint a database's write broke; None for any other failure"""
        self.reason: str | None = _reason_of(self.what)
        """the name of this mistake, which stays the same: ``tx/bypassed``; None where there is nothing to repair"""
        remedy = None if self.reason is None else reasons.get(self.reason)
        self.fix: str | None = None if remedy is None else remedy.fix
        """what to write instead, as a traceback says it under the message; None for an error without a reason"""
        self._say_the_way_on()

    def __repr__(self) -> str:
        reason = "" if self.reason is None else f", reason={self.reason!r}"
        return f"{type(self).__name__}({self.message!r}{reason})"

    def _say_the_way_on(self) -> None:
        """Gives a traceback its lines under the message, which ``str`` leaves out so that a log's line stays one."""
        notes = [] if self.fix is None else [self.fix]
        self.__notes__ = notes if self.reason is None else [*notes, f"(reason {self.reason})"]


class InvalidError(TinystoreError):
    """The request cannot be done as asked."""

    code = "invalid"


class NotFoundError(TinystoreError):
    """What the call needs is not there: a file to copy or rename."""

    code = "not_found"


class LimitError(TinystoreError):
    """A bound: memory, size or count. Later, or smaller, it may go through.

    A limit the store names says which, what the call would have taken of it,
    and the bound: ``set_many documents``, 1001, 1000.
    """

    code = "limit"

    def __init__(self, message: str, what: What | None = None) -> None:
        super().__init__(message, what)
        limit, wanted, bound = self.what.get("limit"), self.what.get("wanted"), self.what.get("bound")
        self.limit: str | None = limit if isinstance(limit, str) else None
        self.wanted: int | None = int(wanted) if isinstance(wanted, str) else None
        self.bound: int | None = int(bound) if isinstance(bound, str) else None


class ClosedError(TinystoreError):
    """The store, the handle or the connection closed."""

    code = "closed"


class InUseError(TinystoreError):
    """A name is taken, or another process holds what was asked for."""

    code = "in_use"


class ConflictError(TinystoreError):
    """A condition or a version no longer holds: read again, then decide."""

    code = "conflict"


class CorruptError(TinystoreError):
    """Stored bytes no longer read."""

    code = "corrupt"


class TooOldError(TinystoreError):
    """A time before its engine's window."""

    code = "too_old"


class TooNewError(TinystoreError):
    """A time past its engine's window, ahead of the store's clock."""

    code = "too_new"


class SuspendedError(TinystoreError):
    """A metrics series whose bytes no longer read, set aside until it is deleted."""

    code = "suspended"


class OutcomeUnknownError(TinystoreError):
    """A write whose commit may or may not have happened.

    The connection was lost while it was in flight, or the store's commit
    failed. Read what it wrote before writing again.
    """

    code = "outcome_unknown"


class CommittedLocallyError(TinystoreError):
    """A synchronous commit its home made that no copy it waits for held in time.

    The write stands, and losing that home's disk would lose it.
    """

    code = "committed_locally"


class LostError(TinystoreError):
    """A lease that ran out or was revoked at its max_hold while its function ran.

    Another holder may have run beside it. The function's work stands, and a
    system that compares fences refused what came late.
    """

    code = "lost"


class PermissionDeniedError(TinystoreError):
    """The connection's capability does not allow it: a data token changing a schema."""

    code = "permission"


class UnimplementedError(TinystoreError):
    """A method the server does not have."""

    code = "unimplemented"


class CallCancelledError(TinystoreError):
    """A call the store cancelled; named apart from asyncio's, which a cancelled task raises."""

    code = "cancelled"


class UnavailableError(TinystoreError):
    """The server is closing; the call was not run and may be sent on another connection."""

    code = "unavailable"


class InternalError(TinystoreError):
    """A fault of the store's own."""

    code = "internal"


class ProtocolError(TinystoreError):
    """A frame or a message that breaks the protocol; the connection ends with it."""

    code = "protocol"


class UnauthenticatedError(TinystoreError):
    """A remote connection whose token the server does not know."""

    code = "unauthenticated"


_classes: dict[str, type[TinystoreError]] = {
    cls.code: cls
    for cls in (
        InvalidError,
        NotFoundError,
        LimitError,
        ClosedError,
        InUseError,
        ConflictError,
        CorruptError,
        TooOldError,
        TooNewError,
        SuspendedError,
        OutcomeUnknownError,
        CommittedLocallyError,
        LostError,
        PermissionDeniedError,
        UnimplementedError,
        CallCancelledError,
        UnavailableError,
        InternalError,
        ProtocolError,
        UnauthenticatedError,
    )
}

codes: tuple[str, ...] = tuple(_classes)
"""The codes this SDK knows, as the store's errors name them."""


def error_of(code: str, message: str, what: What | None = None) -> TinystoreError:
    """The error a code names; one this SDK does not know yet is internal, keeping the code."""
    known = _classes.get(code)
    if known is None:
        return InternalError(f"{code}: {message}", what)
    return known(message, what)


def mistake(reason: Reason, message: str, what: What | None = None) -> TinystoreError:
    """An error the SDK raises itself by the reason the catalogue gives it, which says its class."""
    return error_of(reasons[reason].code, message, {**(what or {}), "reason": reason})
