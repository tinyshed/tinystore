"""The application's current state, as docs/guides/kv/README.md has it.

Buckets of one value type by key, keys in branches, expiry by the store's
clock and versions that never repeat, with counters beside them. A handle
opens with its first call on a connection::

    sessions = store.bucket("sessions", Session, idle="30d")
    await sessions.under(user.id).set(digest(token), session)
    session = await sessions.under(user.id).get(digest(token))   # Session | None
"""

from __future__ import annotations

import copy
import inspect
import json
from dataclasses import dataclass
from datetime import datetime
from typing import TYPE_CHECKING, Any, NotRequired, Protocol, Self, TypedDict, Unpack, cast

from ._connection import check_name
from ._fields import keys_of, refuse_unknown
from ._handles import Home, Opener, Place, TakenIn, Via, key_text, via_link
from ._page import Page, page_of
from ._race import Race
from ._time import Duration, date_of, ms, unix_ms
from ._unawaited import noted
from ._wire.protocol import (
    KvBranch,
    KvBucketOpen,
    KvCall,
    KvCount,
    KvCountersOpen,
    KvEntry,
    KvFound,
    KvList,
    KvPage,
    KvResealed,
    KvWritten,
    methods,
)
from .errors import ConflictError, InvalidError

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Awaitable, Callable

    from ._connection import Idempotence, Link
    from ._values import Values
    from ._wire.codec import Key, Message

Version = bytes
"""What a key was when it was read: compared only for equality, given back to ``if_version``."""


class IfVersion(TypedDict):
    """Writes only while the key is at this version: ConflictError otherwise.

    It takes a version and never None, so that an absent key never writes
    without its check.
    """

    if_version: NotRequired[Version]


_CHECKS = keys_of(IfVersion)
_OF_A_SET = _CHECKS | {"ttl", "expires_at"}


@dataclass(frozen=True, slots=True)
class Entry[T]:
    """A key's value with its version and expiry."""

    key: str
    value: T
    version: Version
    """compared only for equality: give it back to if_version"""
    expires_at: datetime | None
    """None for a key that never expires"""


@dataclass(frozen=True, slots=True)
class Parts:
    """What a handle's calls name: the handle as it opens, and the branch of it they are on."""

    link: Link
    name: str
    opener: Opener
    open_method: str
    under: tuple[str, ...]
    values: Values[Any] | None
    """a bucket's values; None for counters"""
    home: Home | None
    """the database whose file keeps the handle; None for the store's own"""


def write_fields(
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    check: IfVersion | None = None,
    takes: frozenset[str] = _CHECKS,
) -> dict[str, Any]:
    """A write's expiry and condition as a call carries them."""
    fields: dict[str, Any] = {}
    if ttl is not None and expires_at is not None:
        raise InvalidError("a write gives ttl or expires_at, not both")
    if ttl is not None:
        fields["ttl"] = ms(ttl, "a key's ttl")
    if expires_at is not None:
        fields["expires_at"] = unix_ms(expires_at, "a key's expiry")
    if check is not None:
        refuse_unknown("a write of a bucket", check, takes)
    if check is not None and "if_version" in check:
        version = check["if_version"]
        if not isinstance(version, bytes):  # pyright: ignore[reportUnnecessaryIsInstance]
            raise InvalidError(f"if_version={version!r}: give the version an entry has, never None")
        fields["if_version"] = version
    return fields


def entry_of[T](key: Key, found: dict[str, Any], values: Values[T]) -> Entry[T]:
    return Entry(
        key=key_text(key),
        value=values.decode(found.get("value")),
        version=found.get("version", b""),
        expires_at=date_of(found.get("expires_at")),
    )


def under_field(under: tuple[str, ...]) -> list[str] | None:
    """A branch's owners as a call sends them: none at the root."""
    return list(under) if under else None


def bucket_open(name: str, ttl: Duration | None, idle: Duration | None, encrypted: bool, database: int | None) -> bytes:
    """What a bucket's open sends, checked before anything leaves."""
    check_name(name, "bucket")
    if ttl is not None and idle is not None:
        raise InvalidError(f"kv bucket {name}: ttl and idle are one or the other")
    return KvBucketOpen.encode(
        name=name,
        ttl=None if ttl is None else ms(ttl, f"kv bucket {name}: ttl"),
        idle=None if idle is None else ms(idle, f"kv bucket {name}: idle"),
        database=database,
        encrypted=encrypted or None,
    )


class Branch:
    """What keeps its keys in branches of owners: a bucket, counters, kept answers, a rate limit, a quota."""

    def __init__(self, parts: Parts) -> None:
        self.name = parts.name
        self._parts = parts

    def under(self, *owners: Key) -> Self:
        """The branch the owners name below this one, whose keys are apart from the same keys elsewhere."""
        branch = copy.copy(self)
        branch._parts = below(self._parts, owners)
        return branch


def parts_of(handle: Branch) -> Parts:
    return handle._parts  # pyright: ignore[reportPrivateUsage]


class Calls(Protocol):
    """How a bucket's calls are made: sent at once, or kept for the commit of the store's transaction."""

    async def call(self, parts: Parts, method: str, fields: dict[str, Any]) -> dict[str, Any]:
        """Makes a call on a branch and gives its answer's fields."""
        ...


_SENT: dict[str, tuple[Message, Message | None, Idempotence]] = {
    "kv.get": (KvCall, KvEntry, "read"),
    "kv.has": (KvCall, KvFound, "read"),
    "kv.set": (KvCall, None, "write"),
    "kv.create": (KvCall, KvWritten, "write"),
    "kv.take": (KvCall, KvEntry, "write"),
    "kv.delete": (KvCall, KvFound, "write"),
    "kv.expire": (KvCall, KvFound, "write"),
    "kv.clear": (KvBranch, None, "write"),
}
"""The calls a bucket has inside a transaction too: the message each sends, and the one that answers it."""


class _Sent:
    """Calls that go to the store at once."""

    def __init__(self, via: Via) -> None:
        self._via = via

    async def call(self, parts: Parts, method: str, fields: dict[str, Any]) -> dict[str, Any]:
        asked, answered, idempotence = _SENT[method]
        under = under_field(parts.under)
        body = await self._via.call(
            methods[parts.open_method],
            parts.opener,
            methods[method],
            lambda handle: asked.encode(fields, handle=handle, under=under),
            idempotence,
        )
        return {} if answered is None else answered.decode(body)


@noted
class TxBucket[T](Branch):
    """A bucket's calls that a transaction takes too, from ``tx.with_(bucket)`` in ``store.tx``.

    There a read answers at once, the transaction's own writes over what the
    store held, and a write waits for its commit.
    """

    def __init__(self, parts: Parts, calls: Calls) -> None:
        super().__init__(parts)
        self._calls = calls
        assert parts.values is not None
        self._values: Values[T] = parts.values

    async def get(self, key: Key) -> T | None:
        """The key's value, None when it holds none."""
        found = await self._ask("kv.get", {"key": key})
        return self._values.decode(found.get("value")) if found.get("found") else None

    async def entry(self, key: Key) -> Entry[T] | None:
        """The key's value with its version and expiry, None when it holds none."""
        found = await self._ask("kv.get", {"key": key})
        return entry_of(key, found, self._values) if found.get("found") else None

    async def has(self, key: Key) -> bool:
        return bool((await self._ask("kv.has", {"key": key})).get("found"))

    async def set(
        self,
        key: Key,
        value: T,
        *,
        ttl: Duration | None = None,
        expires_at: datetime | None = None,
        **check: Unpack[IfVersion],
    ) -> None:
        """Writes the value; a key that exists keeps its expiry unless the call gives one."""
        fields = {"key": key, "value": self._values.encode(value), **write_fields(ttl, expires_at, check, _OF_A_SET)}
        await self._ask("kv.set", fields)

    async def create(
        self, key: Key, value: T, *, ttl: Duration | None = None, expires_at: datetime | None = None
    ) -> bool:
        """Writes the value only where no live key is, and says whether it did."""
        fields = {"key": key, "value": self._values.encode(value), **write_fields(ttl, expires_at)}
        return bool((await self._ask("kv.create", fields)).get("written"))

    async def add(self, key: Key, *, ttl: Duration | None = None, expires_at: datetime | None = None) -> bool:
        """Puts the key in a bucket used as a set; False when it was there."""
        return bool((await self._ask("kv.create", {"key": key, **write_fields(ttl, expires_at)})).get("written"))

    async def take(self, key: Key, **check: Unpack[IfVersion]) -> T | None:
        """Reads the value and removes the key in one commit: of two callers taking a code at once, one gets it."""
        found = await self._ask("kv.take", {"key": key, **write_fields(check=check)})
        return self._values.decode(found.get("value")) if found.get("found") else None

    async def delete(self, key: Key, **check: Unpack[IfVersion]) -> bool:
        """Removes the key, and says whether it was there."""
        return bool((await self._ask("kv.delete", {"key": key, **write_fields(check=check)})).get("found"))

    async def expire(self, key: Key, when: Duration | datetime, **check: Unpack[IfVersion]) -> bool:
        """Gives a live key a new expiry, a span from now or a time, keeping its value; False when it holds none."""
        expiry = write_fields(expires_at=when) if isinstance(when, datetime) else write_fields(ttl=when)
        return bool((await self._ask("kv.expire", {"key": key, **expiry, **write_fields(check=check)})).get("found"))

    async def clear(self) -> None:
        """Removes this branch's keys and every branch under it, at once however many."""
        await self._ask("kv.clear", {})

    async def _ask(self, method: str, fields: dict[str, Any]) -> dict[str, Any]:
        return await self._calls.call(self._parts, method, fields)


@noted
class Bucket[T](TxBucket[T], TakenIn):
    """A bucket's values under one branch of owners, the bucket's own when there are none.

    Buckets come from ``store.bucket``, ``db.bucket`` and their ``under``;
    inside a database's transaction, from ``tx.with_(bucket)``, whose calls go
    through the transaction.
    """

    def __init__(self, parts: Parts, via: Via | None = None) -> None:
        self._via = via or via_link(parts.link)
        super().__init__(parts, _Sent(self._via))

    def _place(self) -> Place:
        return Place(self._parts.link, self._parts.home, self._parts.opener, f"kv bucket {self.name}")

    def _inside(self, via: Via) -> Bucket[T]:
        return Bucket(self._parts, via)

    async def update(self, key: Key, change: Callable[[T | None], Awaitable[T | None] | T | None]) -> T | None:
        """Writes what change makes of the key's value without losing a write made meanwhile.

        It reads the key, calls change with its value, or None where it holds
        none, and writes what change returns at the version it read, or
        creates the key. When another write came first it waits a moment,
        reads again and calls change again: change may run more than once, so
        it must do nothing else. It raises ConflictError only once other
        writes came first for 30 seconds. It may be async. A change that
        returns None, or the very value it was given, writes nothing. It
        returns the value written, or the one there when nothing was. A key
        that is there keeps its expiry, and one it creates takes the bucket's,
        as set and create do::

            await pinned.update(student_id, lambda courses: [*(courses or []), 2518])
        """
        race = Race()
        while True:
            entry = await self.entry(key)
            current = None if entry is None else entry.value
            answered = change(current)
            changed = cast("T | None", await answered) if inspect.isawaitable(answered) else answered
            if changed is None or (entry is not None and changed is current):
                return current
            if await self._written(key, changed, None if entry is None else entry.version):
                return changed
            if not await race.next_try():
                shown = self._shown(key)
                raise ConflictError(f"{shown}: other writes came first each time it was tried, for 30 seconds")

    async def reseal(self) -> int:
        """Seals again with the store's sealing key what an older key sealed, and says how many.

        Every value of this branch, and of the branches under it, that an older
        key sealed: once every value of the bucket is, the older key can leave
        the store's options. A value sealed with a key the store does not hold
        stops it with an InvalidError that names the key, and a reseal after
        the key is given goes on.
        """
        under = under_field(self._parts.under)
        answer = await self._via.call(
            methods["kv.bucket.open"],
            self._parts.opener,
            methods["kv.reseal"],
            lambda handle: KvBranch.encode(handle=handle, under=under),
            "write",
        )
        return KvResealed.decode(answer).get("count", 0)

    async def count(self) -> int:
        """How many keys ``all`` would walk now: this branch's own, not those of the branches under it.

        An expired key not yet swept and a cleared one are not counted, and an
        idle key is counted without being renewed. A large branch is counted in
        several reads, so a key written meanwhile may or may not be.
        """
        under = under_field(self._parts.under)
        answer = await self._via.call(
            methods["kv.bucket.open"],
            self._parts.opener,
            methods["kv.count"],
            lambda handle: KvBranch.encode(handle=handle, under=under),
            "read",
        )
        return KvCount.decode(answer).get("value", 0)

    async def list(self, *, limit: int | None = None, after: Key | None = None) -> Page[Entry[T]]:
        """One page of this branch's own keys, in the byte order of their text: "10" before "9"."""
        under = under_field(self._parts.under)
        body = await self._via.call(
            methods["kv.bucket.open"],
            self._parts.opener,
            methods["kv.list"],
            lambda handle: KvList.encode(handle=handle, under=under, after=after, limit=limit),
            "read",
        )
        page = KvPage.decode(body)
        entries = [entry_of(found.get("key", ""), found, self._values) for found in page.get("entries", [])]
        following = page.get("next")
        return page_of("Page", entries, None if following is None else key_text(following))

    async def all(self, *, limit: int | None = None) -> AsyncIterator[Entry[T]]:
        """Walks this branch's own keys a page at a time, holding nothing between pages.

        A key written during the walk may or may not be met. It renews no idle key.
        """
        after: str | None = None
        while True:
            page = await self.list(limit=limit, after=after)
            for entry in page.items:
                yield entry
            if page.next is None:
                return
            after = page.next

    async def _written(self, key: Key, value: T, version: Version | None) -> bool:
        """One try of an update: False when another write came first, at the key or creating it."""
        try:
            if version is None:
                return await self.create(key, value)
            await self.set(key, value, if_version=version)
            return True
        except ConflictError:
            return False

    def _shown(self, key: Key) -> str:
        """The bucket and the key as the core's errors show them, the key after its branch's owners."""
        path = "/".join((*self._parts.under, key_text(key)))
        shown = f"kv bucket {self.name}: key {json.dumps(path, ensure_ascii=False)}"
        return shown if self._parts.home is None else f"{self._parts.home.label}: {shown}"


def below(parts: Parts, owners: tuple[Key, ...]) -> Parts:
    return Parts(
        parts.link,
        parts.name,
        parts.opener,
        parts.open_method,
        (*parts.under, *(key_text(owner) for owner in owners)),
        parts.values,
        parts.home,
    )


def counters_open(name: str, ttl: Duration | None, flush_every: Duration | None) -> bytes:
    check_name(name, "counters")
    return KvCountersOpen.encode(
        name=name,
        ttl=None if ttl is None else ms(ttl, f"kv counters {name}: ttl"),
        flush_every=None if flush_every is None else ms(flush_every, f"kv counters {name}: flush_every"),
    )


class Counters(Branch):
    """Numbers by key that only add up: 0 for one never added to, or expired. They come from ``store.counters``."""

    async def add(self, key: Key, n: int = 1) -> int:
        """Adds n, 1 unless given, and gives the new count."""
        return KvCount.decode(await self._call("kv.counters.add", {"key": key, "n": n}, "write")).get("value", 0)

    async def get(self, key: Key) -> int:
        return KvCount.decode(await self._call("kv.counters.get", {"key": key}, "read")).get("value", 0)

    async def delete(self, key: Key) -> bool:
        """Removes the counter, and says whether it was there."""
        return KvFound.decode(await self._call("kv.counters.delete", {"key": key}, "write")).get("found", False)

    async def clear(self) -> None:
        """Removes this branch's counters and every branch's under it."""
        under = under_field(self._parts.under)
        await via_link(self._parts.link).call(
            methods["kv.counters.open"],
            self._parts.opener,
            methods["kv.counters.clear"],
            lambda handle: KvBranch.encode(handle=handle, under=under),
            "write",
        )

    async def _call(self, method: str, fields: dict[str, Any], idempotence: Idempotence) -> bytes:
        return await call_on(self._parts, method, fields, idempotence)


async def call_on(parts: Parts, method: str, fields: dict[str, Any], idempotence: Idempotence) -> bytes:
    """Calls a method of a handle's branch on the link's connection, the handle opened there first."""
    under = under_field(parts.under)
    return await via_link(parts.link).call(
        methods[parts.open_method],
        parts.opener,
        methods[method],
        lambda handle: KvCall.encode(fields, handle=handle, under=under),
        idempotence,
    )
