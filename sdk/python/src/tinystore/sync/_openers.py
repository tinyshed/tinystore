"""What a store and a database both open.

Written by tools/write_sync.py from _openers.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any, overload

from .._openers import Openers as _Openers
from ._bridge import Handle, bare

if TYPE_CHECKING:
    from .._time import Duration
    from ..blobs import S3, Builds, Size, WhenFull
    from ..jobs import Backoff, Concurrency, Dedupe, Quiet
    from .blobs import Files
    from .jobs import Queue
    from .kv import Bucket
    from .once import Once

__all__ = ["Openers"]


class Openers(Handle, of=_Openers):
    """The handles ``store`` and ``db`` both open: kept in the store's own files, or in the database's."""

    @overload
    def bucket[T](
        self,
        name: str,
        of: type[T],
        *,
        ttl: Duration | None = None,
        idle: Duration | None = None,
        encrypted: bool = False,
    ) -> Bucket[T]: ...

    @overload
    def bucket(
        self,
        name: str,
        of: None = None,
        *,
        ttl: Duration | None = None,
        idle: Duration | None = None,
        encrypted: bool = False,
    ) -> Bucket[Any]: ...

    def bucket(
        self,
        name: str,
        of: Any = None,
        *,
        ttl: Duration | None = None,
        idle: Duration | None = None,
        encrypted: bool = False,
    ) -> Bucket[Any]:
        """A bucket of values of one type by key; without a type, any JSON value, or keys alone as a set::

            sessions = store.bucket("sessions", Session, idle="30d")
            codes = store.bucket("login-codes", int, ttl="15m")
            seen = store.bucket("stripe-events", ttl="7d")

        A str, bytes, int, float or bool is kept as itself; a dataclass, a
        TypedDict, a pydantic model or a list or dict of them as JSON.
        ``encrypted=True`` keeps every value sealed with the store's
        encryption key. One of a database, ``db.bucket``, is kept in its file
        beside its tables, and its writes commit with the rows in ``db.tx``,
        through ``tx.with_(sessions)``.
        """
        return self._bridge.wrap(self._it.bucket(name, of, ttl=ttl, idle=idle, encrypted=encrypted))

    @overload
    def once[T](
        self,
        name: str,
        of: type[T],
        *,
        keep: Duration | None = None,
        fresh: Duration | None = None,
        encrypted: bool = False,
    ) -> Once[T]: ...

    @overload
    def once(
        self,
        name: str,
        of: None = None,
        *,
        keep: Duration | None = None,
        fresh: Duration | None = None,
        encrypted: bool = False,
    ) -> Once[Any]: ...

    def once(
        self,
        name: str,
        of: Any = None,
        *,
        keep: Duration | None = None,
        fresh: Duration | None = None,
        encrypted: bool = False,
    ) -> Once[Any]:
        """Functions run once a key, their JSON answers kept a day unless keep says.

        ``store.once("charges", Receipt)``; with fresh, shorter than keep, an
        answer older than it is answered at once while one new one is made in
        the background. With encrypted, every answer is sealed with the store's
        encryption key, as an encrypted bucket's values are, and a name keeps
        whether it is encrypted.

        Those of a database, ``db.once``, are kept in its file: inside
        ``db.tx``, ``tx.with_(orders).run(…)`` keeps the answer in the commit of
        the rows its function writes, or neither, so a request sent twice makes
        one row whenever the process dies::

            orders = db.once("orders", Order, keep="1d")
        """
        return self._bridge.wrap(self._it.once(name, of, keep=keep, fresh=fresh, encrypted=encrypted))

    @overload
    def queue[T](
        self,
        name: str,
        of: type[T],
        *,
        attempts: int | None = None,
        backoff: Backoff | None = None,
        timeout: Duration | None = None,
        concurrency: int | Concurrency | None = None,
        rate: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        max_waiting: int | None = None,
        group_rate: str | None = None,
        quiet: Quiet | None = None,
        failed_to: Queue[Any] | None = None,
        keep_done: Duration | None = None,
        keep_runs: Duration | None = None,
    ) -> Queue[T]: ...

    @overload
    def queue(
        self,
        name: str,
        of: None = None,
        *,
        attempts: int | None = None,
        backoff: Backoff | None = None,
        timeout: Duration | None = None,
        concurrency: int | Concurrency | None = None,
        rate: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        max_waiting: int | None = None,
        group_rate: str | None = None,
        quiet: Quiet | None = None,
        failed_to: Queue[Any] | None = None,
        keep_done: Duration | None = None,
        keep_runs: Duration | None = None,
    ) -> Queue[Any]: ...

    def queue(
        self,
        name: str,
        of: Any = None,
        *,
        attempts: int | None = None,
        backoff: Backoff | None = None,
        timeout: Duration | None = None,
        concurrency: int | Concurrency | None = None,
        rate: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        max_waiting: int | None = None,
        group_rate: str | None = None,
        quiet: Quiet | None = None,
        failed_to: Queue[Any] | None = None,
        keep_done: Duration | None = None,
        keep_runs: Duration | None = None,
    ) -> Queue[Any]:
        """A queue of jobs of one type, JSON, run in the order of their time::

            emails = store.queue("emails", Email, attempts=20, backoff=Backoff(initial="5s", max="30m"))
            refreshes = store.queue("refreshes", Refresh, concurrency=Concurrency(total=8, group=2))

        ``failed_to`` is another queue kept in the same file, of
        ``Failed[Email]``, which a job that failed for good is added to in the
        commit that fails it. ``keep_done`` is how long a done job with an id is
        kept to be read: without it or ``dedupe``, an hour for a job with a
        result, and not at all for one without. ``keep_runs`` keeps each run,
        for ``runs``.

        One of a database, ``db.queue``, is kept in its file, and its jobs
        commit with the rows in ``db.tx``, through ``tx.with_(queue)``. It
        shares the database's writer, which is the point and its cost.
        """
        return self._bridge.wrap(
            self._it.queue(
                name,
                of,
                attempts=attempts,
                backoff=backoff,
                timeout=timeout,
                concurrency=concurrency,
                rate=rate,
                dedupe=dedupe,
                keep=keep,
                max_waiting=max_waiting,
                group_rate=group_rate,
                quiet=quiet,
                failed_to=bare(failed_to),
                keep_done=keep_done,
                keep_runs=keep_runs,
            )
        )

    def files(
        self,
        name: str,
        *,
        ttl: Duration | None = None,
        idle: Duration | None = None,
        max_file_size: Size | None = None,
        max_size: Size | None = None,
        when_full: WhenFull | None = None,
        max_folder_size: Size | None = None,
        builds: Builds | None = None,
        s3: S3 | None = None,
    ) -> Files:
        """A named set of files by path, written whole and replaced whole::

            avatars = store.files("avatars")
            reports = store.files("reports", ttl="24h", max_file_size="2GiB")

        ``idle`` counts a file's term from its last get or head; ``max_size``
        is the ceiling of the set's files together, kept in the set, past
        which a write evicts the files used least recently, or with
        ``when_full="refuse"`` fails LimitError. ``max_folder_size`` is the
        most each folder directly in the set may hold, its files and its
        slots together, for writes through this handle: a write past it fails
        LimitError and removes nothing. ``builds`` bounds how many of its
        get_or_creates run at once. ``s3`` keeps the files' bytes in a bucket,
        their rows in the store as ever.

        Those of a database, ``db.files``, are kept in its file, a file's bytes
        past 16 KiB in the folder beside it, and their writes commit with the
        rows in ``db.tx``, through ``tx.with_(files)``.
        """
        return self._bridge.wrap(
            self._it.files(
                name,
                ttl=ttl,
                idle=idle,
                max_file_size=max_file_size,
                max_size=max_size,
                when_full=when_full,
                max_folder_size=max_folder_size,
                builds=builds,
                s3=s3,
            )
        )
