"""A transaction of the store's own files, which never holds the writer while the program awaits.

A read goes at once and is kept with what it found; a write waits, and when
the function returns the writes commit in one call, after a check that every
key it read is still as it read it. A check that fails runs the function
again a moment later::

    async def sell(tx: tinystore.Tx) -> None:
        left = await tx.with_(stock).get(sku) or 0
        if left < 1:
            raise SoldOut
        await tx.with_(stock).set(sku, left - 1)

    await store.tx(sell)
"""

from __future__ import annotations

import asyncio
import contextvars
from dataclasses import dataclass
from datetime import UTC, datetime
from typing import TYPE_CHECKING, Any, Literal, overload

from ._handles import Place, handle_on, key_text, place_of
from ._race import Race
from ._threads import awaited
from ._time import unix_ms
from ._unawaited import Asked, noted, noting
from ._wire.protocol import KvCall, KvEntry, KvTx, methods
from .channels import Channel, TxChannel, sent_through
from .errors import ConflictError, InvalidError, mistake
from .jobs import JobOp, Queue, StoreTxQueue, commit_jobs
from .kv import Branch, Bucket, Counters, Parts, TxBucket, parts_of, under_field

if TYPE_CHECKING:
    from collections.abc import Awaitable, Callable

    from ._connection import Connection, Link
    from ._wire.codec import Key

_inside: contextvars.ContextVar[bool] = contextvars.ContextVar("tinystore store tx", default=False)


def inside_store_tx() -> bool:
    """Whether the caller runs inside the function of a store's transaction: a lock's hold refuses to wait there."""
    return _inside.get()


async def run_tx(link: Link, fn: Callable[[Any], Any]) -> Any:
    """Runs fn as one transaction and gives back what it returns: its writes all commit or none do."""
    run_once = awaited(fn, "store.tx: a transaction's function")
    race = Race()
    while True:
        calls = _KeptCalls(link)
        token = _inside.set(True)
        try:
            returned = await run_once(Tx(calls))
            calls.asked.refuse_unawaited("store.tx")
        finally:
            calls.ended = True
            _inside.reset(token)
        try:
            await calls.commit()
        except ConflictError as err:
            if "check" not in err.what:
                raise
            if not await race.next_try():
                gave_up = "other writes came first each time it was tried, for 30 seconds"
                raise ConflictError(f"store.tx: {gave_up}: {err}", err.what) from err
            continue
        return returned


_ABSENT: dict[str, Any] = {"found": False}


@dataclass(slots=True)
class _Op:
    method: str
    parts: Parts
    fields: dict[str, Any]


class Tx:
    """The calls of a transaction, each through ``tx.with_(handle)``."""

    def __init__(self, calls: _KeptCalls) -> None:
        self._calls = calls

    @overload
    def with_[T](self, handle: Bucket[T]) -> TxBucket[T]: ...
    @overload
    def with_(self, handle: Counters) -> TxCounters: ...
    @overload
    def with_[T](self, handle: Queue[T]) -> StoreTxQueue[T]: ...
    @overload
    def with_[T](self, handle: Channel[T]) -> TxChannel[T]: ...
    def with_(
        self, handle: Bucket[Any] | Counters | Queue[Any] | Channel[Any]
    ) -> TxBucket[Any] | TxCounters | StoreTxQueue[Any] | TxChannel[Any]:
        """Takes a handle into the transaction: its calls then go through it."""
        if isinstance(handle, Channel):
            # a store's transaction commits in one kv.tx, which carries no
            # message: its messages leave once its commit answered
            return self._taken(sent_through(handle, self._calls.publish), f"channel {handle.name}")
        if isinstance(handle, Queue):
            place = place_of(handle)
            self._calls.take_in(place, "jobs.db")
            return self._taken(StoreTxQueue(handle, self._calls.keep_job), place.what)
        if isinstance(handle, Bucket):
            place = place_of(handle)
            self._calls.take_in(place, "kv.db")
            return self._taken(TxBucket(parts_of(handle), self._calls), place.what)
        if isinstance(handle, Counters):  # pyright: ignore[reportUnnecessaryIsInstance]
            parts = parts_of(handle)
            place = Place(parts.link, parts.home, parts.opener, f"kv counters {handle.name}")
            self._calls.take_in(place, "kv.db")
            return self._taken(TxCounters(parts, self._calls), place.what)
        raise InvalidError(f"tx.with_ takes a bucket, counters or a queue, not a {type(handle).__name__}")

    def _taken[H](self, handle: H, what: str) -> H:
        return noting(handle, self._calls.asked, what)


class _KeptCalls:
    """What a transaction's function asked for: reads with what they found, and writes kept for its commit."""

    def __init__(self, link: Link) -> None:
        self._link = link
        self._reads: dict[tuple[Any, ...], asyncio.Future[tuple[Parts, str, dict[str, Any]]]] = {}
        self._written: dict[tuple[Any, ...], tuple[dict[str, Any], int]] = {}
        self._cleared: list[tuple[tuple[str, bytes], tuple[str, ...], int]] = []
        self._ops: list[_Op] = []
        self._extra: list[Callable[[], Awaitable[None]]] = []
        self._jobs: list[JobOp] = []
        self._file: Literal["kv.db", "jobs.db"] | None = None
        self.asked = Asked()
        """the calls the function made"""
        self.ended = False
        """set once the function returned or raised: no call goes after it"""

    async def publish(self, body: bytes) -> None:
        """Keeps a message, which is handed over once the commit answered."""

        async def publish() -> None:
            await self._link.run("write", lambda c: c.session.call(methods["channels.publish"], body))

        self._open()
        self._extra.append(publish)

    def keep_job(self, op: JobOp) -> None:
        self._open()
        self._jobs.append(op)

    def take_in(self, place: Place, file: Literal["kv.db", "jobs.db"]) -> None:
        """Refuses a handle of another store, one kept in a database's file, and one of the store's other file."""
        what = place.what
        if place.link is not self._link:
            raise InvalidError(f"{what}: a handle of another store, in a transaction of this one")
        if place.home is not None:
            raise mistake(
                "tx/other-file",
                f"{place.home.label}: {what}: kept in the database's file, outside this transaction of the store",
            )
        if self._file is not None and self._file != file:
            raise mistake("tx/other-file", f"{what}: kept in {file}, outside this transaction of {self._file}")
        self._file = file

    async def call(self, parts: Parts, method: str, fields: dict[str, Any]) -> dict[str, Any]:
        """Answers a bucket's call as the store would, by what the transaction sees and what it will write."""
        if method == "kv.clear":
            self._write(method, parts, {})
            self._cleared.append((_handle_of(parts), parts.under, len(self._ops)))
            return {}
        if method == "kv.set":
            self._write(method, parts, fields, {"found": True, "value": fields["value"]})
            return {}
        found = await self._read(parts, fields["key"])
        there = bool(found.get("found"))
        if method == "kv.create":
            if not there:
                self._write(method, parts, fields, {"found": True, "value": fields.get("value")})
            return {"written": not there}
        # without the key it changes nothing, unless the caller named the version it must be at
        if method not in ("kv.get", "kv.has") and (there or "if_version" in fields):
            self._write(method, parts, fields, _expiring(found, fields) if method == "kv.expire" else _ABSENT)
        return found

    def add(self, parts: Parts, key: Key, n: int) -> None:
        """Keeps what counters add."""
        self._write("kv.counters.add", parts, {"key": key, "n": n})

    async def _read(self, parts: Parts, key: Key) -> dict[str, Any]:
        """What the key holds as this transaction sees it: its own writes over what the store held."""
        self._open()
        text = key_text(key)
        own = self._own(parts, text)
        if own is not None:
            return own
        place = _place(parts, text)
        reading = self._reads.get(place)
        if reading is None:
            reading = asyncio.ensure_future(self._fetch(parts, text))
            # a read the function never awaited still fails the commit, which awaits it
            reading.add_done_callback(lambda f: f.cancelled() or f.exception())
            self._reads[place] = reading
        return (await asyncio.shield(reading))[2]

    def _write(self, method: str, parts: Parts, fields: dict[str, Any], found: dict[str, Any] | None = None) -> None:
        """Keeps a write for the commit; found is what a read of its key answers after it."""
        self._open()
        self._ops.append(_Op(method, parts, fields))
        if found is not None and "key" in fields:
            self._written[_place(parts, key_text(fields["key"]))] = (found, len(self._ops))

    async def commit(self) -> None:
        """Commits the writes, then does what waited for the commit."""
        await self._commit_writes()
        for fn in self._extra:
            await fn()

    async def _commit_writes(self) -> None:
        if self._jobs:
            await commit_jobs(self._link, self._jobs)
            return
        reads = [await reading for reading in self._reads.values()]
        if not reads and not self._ops:
            return

        async def attempt(connection: Connection) -> bytes:
            async def handle(parts: Parts) -> int:
                return await handle_on(connection, methods[parts.open_method], parts.opener)

            checks: list[dict[str, Any]] = []
            for parts, key, found in reads:
                version = found.get("version") if found.get("found") else None
                checks.append(
                    {"handle": await handle(parts), "under": under_field(parts.under), "key": key, "version": version}
                )
            writes: list[dict[str, Any]] = []
            for op in self._ops:
                call = {**op.fields, "handle": await handle(op.parts), "under": under_field(op.parts.under)}
                writes.append({"method": methods[op.method], "call": call})
            return await connection.session.call(methods["kv.tx"], KvTx.encode(checks=checks, writes=writes))

        await self._link.run("write" if self._ops else "read", attempt)

    def _open(self) -> None:
        if self.ended:
            raise mistake("tx/ended", "store.tx: a call of a transaction after its function ended")

    def _own(self, parts: Parts, key: str) -> dict[str, Any] | None:
        # the transaction's own word on a key: a write of it, or a clear of a
        # branch above it, whichever came last
        written = self._written.get(_place(parts, key))
        cleared = 0
        for handle, under, at in self._cleared:
            if handle == _handle_of(parts) and parts.under[: len(under)] == under:
                cleared = max(cleared, at)
        if written is not None and written[1] > cleared:
            return written[0]
        return _ABSENT if cleared > 0 else None

    async def _fetch(self, parts: Parts, key: str) -> tuple[Parts, str, dict[str, Any]]:
        async def attempt(connection: Connection) -> dict[str, Any]:
            handle = await handle_on(connection, methods[parts.open_method], parts.opener)
            call = KvCall.encode(handle=handle, under=under_field(parts.under), key=key)
            return KvEntry.decode(await connection.session.call(methods["kv.get"], call))

        return parts, key, await self._link.run("read", attempt)


def _handle_of(parts: Parts) -> tuple[str, bytes]:
    if not isinstance(parts.opener, bytes):
        raise InvalidError(f"kv {parts.name}: a handle of a database, in a transaction of kv.db")
    return parts.open_method, parts.opener


def _place(parts: Parts, key: str) -> tuple[Any, ...]:
    """A key's place: its handle, its owners and itself, each kept apart."""
    return (*_handle_of(parts), parts.under, key)


def _expiring(found: dict[str, Any], fields: dict[str, Any]) -> dict[str, Any] | None:
    """What a read of a key finds after its expire: what it held, ending then; None where it held nothing."""
    if not found.get("found"):
        return None
    ends = fields.get("expires_at")
    return {**found, "expires_at": unix_ms(datetime.now(UTC)) + fields["ttl"] if ends is None else ends}


@noted
class TxCounters(Branch):
    """Counters inside a transaction: an add commits with its writes."""

    def __init__(self, parts: Parts, calls: _KeptCalls) -> None:
        super().__init__(parts)
        self._calls = calls

    async def add(self, key: Key, n: int = 1) -> None:
        """Adds n, 1 unless given, with the commit; the count is known once it has."""
        self._calls.add(self._parts, key, n)
