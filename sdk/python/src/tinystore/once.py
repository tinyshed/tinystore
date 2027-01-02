"""A function run once a key, its answer kept.

A request sent twice is answered as the first was rather than done twice. The
core lets one run of a key go at a time, every client of the store included:
it answers the kept answer, or hands the run to this client and keeps what it
sends back::

    charges = store.once("charges", Receipt, keep="1d")
    receipt = await charges.run(request_id, lambda: pay.charge(order, request_id))

Opened with ``fresh``, a kept answer older than it is answered at once, and the
core may hand this client the build of the next one, which runs in the
background::

    books = store.once("cabinet-books", GradeBook, fresh="10m", keep="12h")
    answer = await books.fetch(str(user_id), lambda: cabinet.book(user_id))

Answers kept in a database's file, from ``db.once``, are run inside its
transaction too, where they commit with its rows.
"""

from __future__ import annotations

import contextlib
import inspect
from dataclasses import dataclass
from datetime import timedelta
from typing import TYPE_CHECKING, Any, cast

from ._builds import in_background
from ._connection import check_name
from ._handles import Place, TakenIn, handle_on, via_link
from ._input import NO_INPUT, input_json
from ._session import ConnectionLostError, Stream
from ._time import Duration, ms
from ._unawaited import noted
from ._wire.protocol import KvAnswer, KvBranch, KvCall, KvFound, KvKept, KvOnceOpen, KvResealed, methods
from .errors import ProtocolError, mistake
from .kv import Branch, Parts, under_field

if TYPE_CHECKING:
    from collections.abc import Awaitable, Callable

    from ._connection import Connection, Idempotence
    from ._handles import Opener, Via
    from ._values import Values
    from ._wire.codec import Key


@dataclass(frozen=True, slots=True)
class OnceOpens:
    """What a once's opens send: ``aged`` asks for each answer's age, which
    ``fetch`` reads and ``run`` does not, so that ``run`` without ``fresh``
    opens as an older client did and still reaches an older server."""

    plain: bytes
    aged: bytes


def once_open(
    name: str,
    keep: Duration | None,
    fresh: Duration | None = None,
    *,
    encrypted: bool = False,
    database: int | None = None,
) -> OnceOpens:
    """Only this client, which reads ``refresh``, sends ``fresh``: the core hands
    a build in the background only to a handle opened with it, so an older client
    never reads one as a run of its own. A handle with ``fresh`` opens aged."""
    check_name(name, "once")
    kept = None if keep is None else ms(keep, f"kv once {name}: keep")
    fresh_ms = None if fresh is None else ms(fresh, f"kv once {name}: fresh")
    aged = KvOnceOpen.encode(name=name, keep=kept, fresh=fresh_ms, aged=True, encrypted=encrypted, database=database)
    if fresh_ms is not None:
        return OnceOpens(aged, aged)
    plain = KvOnceOpen.encode(name=name, keep=kept, encrypted=encrypted, database=database)
    return OnceOpens(plain, aged)


@dataclass(frozen=True, slots=True)
class Fetched[T]:
    """An answer with how old it is: stale once older than the ``fresh`` its answers opened with."""

    value: T
    age: timedelta
    stale: bool


@noted
class TxOnce[T](Branch):
    """Once's calls that a transaction of their database takes too, from ``tx.with_(answers)``.

    There an answer commits with the rows its function writes through the same
    ``tx``, or neither does::

        async def place(tx: tinystore.SqlTx) -> int:
            return await tx.with_(orders).run(key, lambda: insert(tx, body), input=body)
    """

    def __init__(self, parts: Parts, via: Via) -> None:
        super().__init__(parts)
        self._via = via
        assert parts.values is not None
        self._values: Values[T] = parts.values

    async def run(self, key: Key, fn: Callable[[], Awaitable[T] | T], *, input: Any = NO_INPUT) -> T:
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

            receipt = await charges.run(request_id, lambda: pay.charge(order), input=order)
        """
        return await self._run(key, fn, input)

    async def get(self, key: Key) -> T | None:
        """The answer kept for key, None when none is."""
        self._refuse_around("a get")
        kept = KvAnswer.decode(await self._call("kv.once.get", key, "read"))
        return self._values.decode(kept.get("value")) if kept.get("found") else None

    async def delete(self, key: Key) -> bool:
        """Forgets the answer kept for key, so that its next run runs fn again; says whether there was one."""
        self._refuse_around("a delete")
        return KvFound.decode(await self._call("kv.once.delete", key, "write")).get("found", False)

    def _refuse_around(self, what: str) -> None:
        """Refuses a call made around a transaction from inside it, which one through the transaction is not."""

    async def _run(self, key: Key, fn: Callable[[], Awaitable[T] | T], given: Any) -> T:
        made_from = input_json(given, f"kv once {self.name}")
        kept = KvAnswer.decode(await self._call("kv.once.claim", key, "write", made_from))
        if kept.get("found"):
            return self._values.decode(kept.get("value"))
        try:
            answer = await _called(fn)
        except BaseException:
            with contextlib.suppress(Exception):
                await self._keep(key, found=False)
            raise
        await self._keep(key, found=True, value=self._values.encode(answer))
        return answer

    async def _call(self, method: str, key: Key, idempotence: Idempotence, made_from: bytes | None = None) -> bytes:
        under = under_field(self._parts.under)
        return await self._via.call(
            methods["kv.once.open"],
            self._parts.opener,
            methods[method],
            lambda handle: KvCall.encode(handle=handle, under=under, key=key, input=made_from),
            idempotence,
        )

    async def _keep(self, key: Key, *, found: bool, value: Any = None) -> None:
        under = under_field(self._parts.under)
        await self._via.call(
            methods["kv.once.open"],
            self._parts.opener,
            methods["kv.once.keep"],
            lambda handle: KvKept.encode(handle=handle, under=under, key=key, found=found, value=value),
            "write",
        )


class Once[T](TxOnce[T], TakenIn):
    """Answers kept once a key: open them with ``store.once(name, type)``, or ``db.once`` in a database's file."""

    def __init__(self, parts: Parts, aged: Opener | None = None) -> None:
        super().__init__(parts, via_link(parts.link))
        self._aged = aged if aged is not None else parts.opener

    def _place(self) -> Place:
        return Place(self._parts.link, self._parts.home, self._parts.opener, f"kv once {self.name}")

    def _inside(self, via: Via) -> TxOnce[T]:
        return TxOnce(self._parts, via)

    async def fetch(self, key: Key, fn: Callable[[], Awaitable[T] | T], *, input: Any = NO_INPUT) -> Fetched[T]:
        """run's answer with how old it is.

        Opened with ``fresh``, a kept answer older than it comes back at once,
        stale, and fn may make the next one in the background: its answer
        replaces the kept one, and its exception, which no caller sees, keeps it
        until ``keep`` ends.
        """
        return await self._ask(key, fn, input, self._aged)

    async def _run(self, key: Key, fn: Callable[[], Awaitable[T] | T], given: Any) -> T:
        return (await self._ask(key, fn, given, self._parts.opener)).value

    async def _ask(self, key: Key, fn: Callable[[], Awaitable[T] | T], given: Any, opener: Opener) -> Fetched[T]:
        self._refuse_around("a run")
        handed = await self._claim(key, input_json(given, f"kv once {self.name}"), opener)
        if isinstance(handed, Fetched):
            return handed
        stream, stale = handed
        if stale is not None:
            self._background(stream, fn)
            return stale
        try:
            answer = await _called(fn)
            kept = KvAnswer.encode(found=True, value=self._values.encode(answer))
        except BaseException:
            # fn's own error is the one to raise
            with contextlib.suppress(Exception):
                await _end(stream, KvAnswer.encode())
            raise
        await _end(stream, kept)
        return Fetched(answer, timedelta(0), False)

    def _background(self, stream: Stream, fn: Callable[[], Awaitable[T] | T]) -> None:
        """Runs a build the core handed over in the background, its caller answered already."""

        async def build() -> None:
            try:
                kept = KvAnswer.encode(found=True, value=self._values.encode(await _called(fn)))
            except Exception:
                kept = KvAnswer.encode()
            await _end(stream, kept)

        in_background(self._parts.link, stream, build)

    async def clear(self) -> None:
        """Forgets every answer of this branch and of the branches under it, in one commit.

        A run under way meanwhile keeps its answer once it ends.
        """
        self._refuse_around("a clear")
        under = under_field(self._parts.under)
        await self._via.call(
            methods["kv.once.open"],
            self._parts.opener,
            methods["kv.clear"],
            lambda handle: KvBranch.encode(handle=handle, under=under),
            "write",
        )

    async def reseal(self) -> int:
        """Seals again with the store's sealing key what an older key sealed, and says how many.

        Every answer of this branch, and of the branches under it, as an
        encrypted bucket's ``reseal`` does; answers opened without
        ``encrypted`` are an InvalidError.
        """
        self._refuse_around("a reseal")
        under = under_field(self._parts.under)
        answer = await self._via.call(
            methods["kv.once.open"],
            self._parts.opener,
            methods["kv.reseal"],
            lambda handle: KvBranch.encode(handle=handle, under=under),
            "write",
        )
        return KvResealed.decode(answer).get("count", 0)

    def _refuse_around(self, what: str) -> None:
        """Refuses a call from inside a transaction of the database that keeps the answers."""
        if self._parts.home is not None:
            self._parts.home.refuse_around(f"kv once {self.name}: {what}")

    async def _claim(
        self, key: Key, made_from: bytes | None, opener: Opener
    ) -> tuple[Stream, Fetched[T] | None] | Fetched[T]:
        # asks for key's run: the answer kept for it, or the run the core handed
        # over, which a connection lost before the answer asks for again
        async def attempt(connection: Connection) -> tuple[Stream, Fetched[T] | None] | Fetched[T]:
            handle = await handle_on(connection, methods["kv.once.open"], opener)
            call = KvCall.encode(handle=handle, under=under_field(self._parts.under), key=key, input=made_from)
            stream = await connection.session.open(methods["kv.once.run"], call, False)
            try:
                first = await stream.next()
                offered: dict[str, Any] = KvAnswer.decode(first.body)
                if not first.end:
                    return (stream, self._kept(offered) if offered.get("refresh") else None)
                if not offered.get("found"):
                    raise ProtocolError(f"kv once {self.name}: a run ended without its answer")
                return self._kept(offered)
            except BaseException:
                stream.cancel()
                raise

        return await self._parts.link.run("read", attempt)

    def _kept(self, offered: dict[str, Any]) -> Fetched[T]:
        age = timedelta(milliseconds=offered.get("age", 0))
        return Fetched(self._values.decode(offered.get("value")), age, bool(offered.get("stale")))


async def _called[T](fn: Callable[[], Awaitable[T] | T]) -> T:
    answered = fn()
    return cast("T", await answered) if inspect.isawaitable(answered) else answered


async def _end(stream: Stream, answer: bytes) -> None:
    """Sends the run's answer as the stream's last DATA, and waits for the core's, once it is kept."""
    try:
        await stream.send(answer, True)
        await stream.next()
    except ConnectionLostError as err:
        raise mistake(
            "store/outcome-unknown",
            f"the connection was lost before the answer was kept; the next run may run again: {err}",
        ) from err
