"""The application's current state, as docs/guides/kv/README.md has it.

Written by tools/write_sync.py from kv.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Self

from ..kv import Branch as _Branch
from ..kv import Bucket as _Bucket
from ..kv import Counters as _Counters
from ..kv import Entry, IfVersion
from ..kv import TxBucket as _TxBucket
from ._bridge import Handle

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator
    from datetime import datetime
    from typing import Unpack

    from .._page import Page
    from .._time import Duration
    from .._wire.codec import Key

__all__ = ["Branch", "Bucket", "Counters", "Entry", "IfVersion", "TxBucket"]


class Branch(Handle, of=_Branch):
    """What keeps its keys in branches of owners: a bucket, counters, kept answers, a rate limit, a quota."""

    @property
    def name(self) -> str:
        return self._it.name

    def under(self, *owners: Key) -> Self:
        """The branch the owners name below this one, whose keys are apart from the same keys elsewhere."""
        return self._bridge.wrap(self._it.under(*owners))


class TxBucket[T](Branch, of=_TxBucket):
    """A bucket's calls that a transaction takes too, from ``tx.with_(bucket)`` in ``store.tx``.

    There a read answers at once, the transaction's own writes over what the
    store held, and a write waits for its commit.
    """

    def get(self, key: Key) -> T | None:
        """The key's value, None when it holds none."""
        return self._bridge.wait(self._it.get, key)

    def entry(self, key: Key) -> Entry[T] | None:
        """The key's value with its version and expiry, None when it holds none."""
        return self._bridge.wait(self._it.entry, key)

    def has(self, key: Key) -> bool:
        return self._bridge.wait(self._it.has, key)

    def set(
        self,
        key: Key,
        value: T,
        *,
        ttl: Duration | None = None,
        expires_at: datetime | None = None,
        **check: Unpack[IfVersion],
    ) -> None:
        """Writes the value; a key that exists keeps its expiry unless the call gives one."""
        return self._bridge.wait(self._it.set, key, value, ttl=ttl, expires_at=expires_at, **check)

    def create(self, key: Key, value: T, *, ttl: Duration | None = None, expires_at: datetime | None = None) -> bool:
        """Writes the value only where no live key is, and says whether it did."""
        return self._bridge.wait(self._it.create, key, value, ttl=ttl, expires_at=expires_at)

    def add(self, key: Key, *, ttl: Duration | None = None, expires_at: datetime | None = None) -> bool:
        """Puts the key in a bucket used as a set; False when it was there."""
        return self._bridge.wait(self._it.add, key, ttl=ttl, expires_at=expires_at)

    def take(self, key: Key, **check: Unpack[IfVersion]) -> T | None:
        """Reads the value and removes the key in one commit: of two callers taking a code at once, one gets it."""
        return self._bridge.wait(self._it.take, key, **check)

    def delete(self, key: Key, **check: Unpack[IfVersion]) -> bool:
        """Removes the key, and says whether it was there."""
        return self._bridge.wait(self._it.delete, key, **check)

    def expire(self, key: Key, when: Duration | datetime, **check: Unpack[IfVersion]) -> bool:
        """Gives a live key a new expiry, a span from now or a time, keeping its value; False when it holds none."""
        return self._bridge.wait(self._it.expire, key, when, **check)

    def clear(self) -> None:
        """Removes this branch's keys and every branch under it, at once however many."""
        return self._bridge.wait(self._it.clear)


class Bucket[T](TxBucket[T], of=_Bucket):
    """A bucket's values under one branch of owners, the bucket's own when there are none.

    Buckets come from ``store.bucket``, ``db.bucket`` and their ``under``;
    inside a database's transaction, from ``tx.with_(bucket)``, whose calls go
    through the transaction.
    """

    def update(self, key: Key, change: Callable[[T | None], T | None]) -> T | None:
        """Writes what change makes of the key's value without losing a write made meanwhile.

        It reads the key, calls change with its value, or None where it holds
        none, and writes what change returns at the version it read, or
        creates the key. When another write came first it waits a moment,
        reads again and calls change again: change may run more than once, so
        it must do nothing else. It raises ConflictError only once other
        writes came first for 30 seconds. It runs in the thread that
        calls this. A change
        that
        returns None, or the very value it was given, writes nothing. It
        returns the value written, or the one there when nothing was. A key
        that is there keeps its expiry, and one it creates takes the bucket's,
        as set and create do::

            pinned.update(student_id, lambda courses: [*(courses or []), 2518])
        """
        return self._bridge.wait(self._it.update, key, self._bridge.here(change, "Bucket.update: its change"))

    def reseal(self) -> int:
        """Seals again with the store's sealing key what an older key sealed, and says how many.

        Every value of this branch, and of the branches under it, that an older
        key sealed: once every value of the bucket is, the older key can leave
        the store's options. A value sealed with a key the store does not hold
        stops it with an InvalidError that names the key, and a reseal after
        the key is given goes on.
        """
        return self._bridge.wait(self._it.reseal)

    def count(self) -> int:
        """How many keys ``all`` would walk now: this branch's own, not those of the branches under it.

        An expired key not yet swept and a cleared one are not counted, and an
        idle key is counted without being renewed. A large branch is counted in
        several reads, so a key written meanwhile may or may not be.
        """
        return self._bridge.wait(self._it.count)

    def list(self, *, limit: int | None = None, after: Key | None = None) -> Page[Entry[T]]:
        """One page of this branch's own keys, in the byte order of their text: "10" before "9"."""
        return self._bridge.wait(self._it.list, limit=limit, after=after)

    def all(self, *, limit: int | None = None) -> Iterator[Entry[T]]:
        """Walks this branch's own keys a page at a time, holding nothing between pages.

        A key written during the walk may or may not be met. It renews no idle key.
        """
        return self._bridge.walk(self._it.all(limit=limit), ahead=True)


class Counters(Branch, of=_Counters):
    """Numbers by key that only add up: 0 for one never added to, or expired. They come from ``store.counters``."""

    def add(self, key: Key, n: int = 1) -> int:
        """Adds n, 1 unless given, and gives the new count."""
        return self._bridge.wait(self._it.add, key, n)

    def get(self, key: Key) -> int:
        return self._bridge.wait(self._it.get, key)

    def delete(self, key: Key) -> bool:
        """Removes the counter, and says whether it was there."""
        return self._bridge.wait(self._it.delete, key)

    def clear(self) -> None:
        """Removes this branch's counters and every branch's under it."""
        return self._bridge.wait(self._it.clear)
