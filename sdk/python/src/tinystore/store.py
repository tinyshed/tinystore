"""The store in a directory, and how a program reaches it.

::

    async with await tinystore.open("data") as store:
        sessions = store.bucket("sessions", Session, idle="30d")
        await sessions.under(user.id).set(digest(token), session)
"""

from __future__ import annotations

import asyncio
import os
import re
import stat
from dataclasses import dataclass
from functools import partial
from typing import TYPE_CHECKING, Any, Literal, Self, TypedDict, overload

from . import _runtime
from ._background import message_of, say_own
from ._connection import (
    Durability,
    Link,
    Started,
    asking,
    check_durability,
    check_max_series,
    in_process,
    private_child,
    remote,
    sidecar,
)
from ._fields import keys_of, refuse_unknown
from ._openers import Openers
from ._time import Duration, ms, spelled
from ._trace_calls import CallTracer, TraceCalls, TraceCallsOptions, read_calls
from .backup import Backup, backup
from .blobs import Size, bytes_of
from .channels import Channel
from .clock import Clock
from .config import Config, LoadedConfig, loaded_on, open_config
from .directory import Directory, open_directory
from .errors import InvalidError
from .instruments import Instruments
from .jobs import (
    Alert,
    Backoff,
    Notice,
    Outcome,
    Queue,
    Run,
    Schedule,
    ScheduleOptions,
    open_alert,
    open_schedule,
)
from .kv import Counters, Parts, counters_open
from .limits import CalendarWindow, Quota, RateLimit, quota_open, rate_limit_open
from .locks import Breaker, Lock, Semaphore
from .logger import Level, Levels, Logger, LoggerOptions, LogHandler, new_store_logger
from .metrics import Metrics
from .records import AllEvents, Events, append_lines, open_events
from .search import (
    Among,
    Fields,
    Hybrid,
    IndexInfo,
    KeyboardLayout,
    ManyResult,
    SearchIndex,
    Vectors,
    drop_index,
    index_open,
    list_indexes,
    search_many,
)
from .sql import Database, DatabaseReader, Migrations, open_database, open_reader
from .tx import Tx, run_tx

if TYPE_CHECKING:
    import ssl
    from collections.abc import Awaitable, Callable, Iterable, Mapping, Sequence
    from datetime import datetime
    from types import TracebackType
    from typing import TextIO

    from ._connection import Connection
    from ._console import Console, ConsoleTime
    from .config import Layer
    from .sync.jobs import Run as SyncRun
    from .sync.tx import Tx as SyncTx


class SelfMetrics(TypedDict, total=False):
    """What a store opened with ``self_metrics`` measures beside its own."""

    system: bool
    """the machine it runs on: its process's memory and processor, the system's; True unless said"""


@dataclass(frozen=True, slots=True)
class Status:
    """What a server is, as its WELCOME said it to this store's connection."""

    server: str
    """its version: v0.1.0, or (devel) for one built from a checkout"""
    protocol: int
    engines: list[str]
    """the engines it serves"""
    capability: Literal["admin", "data", "read"]
    """admin may change a schema and drop records; data reads and writes; read only reads"""


class Store(Openers):
    """The store in a directory, as this process reaches it. Close it once: ``async with`` does."""

    def __init__(self, link: Link) -> None:
        super().__init__(link, set(), None)
        self._following: set[asyncio.Future[None]] = set()
        self._loggers: list[Logger] = []
        self._configs: dict[tuple[str, type | None, str, bool], tuple[asyncio.Future[Config[Any]], object]] = {}
        """the configs open, by what opened them, so that the same open shares one stream"""
        self._tracer: CallTracer | None = None
        self._instruments = Instruments(link)
        self.metrics = Metrics(link, self._instruments)
        """Series by name and labels, their reads and aggregates, and the program's instruments."""
        self.clock = Clock(link)
        """The test's clock of a store opened with ``clock``, private or embedded; on any other, InvalidError."""

    def counters(self, name: str, *, ttl: Duration | None = None, flush_every: Duration | None = None) -> Counters:
        """Numbers by key that only add up: ``store.counters("login-attempts", ttl="15m")``.

        ``flush_every`` keeps counts in memory and writes them that often, so
        that an add costs no commit and a crash loses at most that span.
        """
        opener = counters_open(name, ttl, flush_every)
        return Counters(Parts(self._link, name, opener, "kv.counters.open", (), None, None))

    def rate_limit(self, name: str, *, rate: str, burst: int | None = None) -> RateLimit:
        """A smooth rate of requests a key: ``store.rate_limit("api", rate="100/s", burst=20)``."""
        opener = rate_limit_open(name, rate, burst)
        return RateLimit(Parts(self._link, name, opener, "kv.rateLimit.open", (), None, None))

    def quota(self, name: str, **windows: str | CalendarWindow) -> Quota:
        """Uses by key in named windows, all or none, each counted from a key's first use.

        ``store.quota("ai", daily="100/1d", weekly="300/7d")``; or in a local day,
        week or month: ``daily=tinystore.CalendarWindow(100, calendar="day", time_zone="Europe/Moscow")``.
        """
        opener = quota_open(name, windows)
        return Quota(Parts(self._link, name, opener, "kv.quota.open", (), None, None))

    @overload
    def schedule(
        self,
        name: str,
        handler: Callable[[Run], Awaitable[Outcome | None]] | Callable[[SyncRun], Outcome | None],
        *,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        attempts: int | None = None,
        backoff: Backoff | None = None,
        timeout: Duration | None = None,
        keep_runs: Duration | None = None,
    ) -> Schedule: ...
    @overload
    def schedule(
        self,
        name: str,
        handler: Callable[[], Awaitable[Outcome | None]] | Callable[[], Outcome | None],
        *,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        attempts: int | None = None,
        backoff: Backoff | None = None,
        timeout: Duration | None = None,
        keep_runs: Duration | None = None,
    ) -> Schedule: ...
    def schedule(
        self,
        name: str,
        handler: Callable[..., Any],
        *,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        attempts: int | None = None,
        backoff: Backoff | None = None,
        timeout: Duration | None = None,
        keep_runs: Duration | None = None,
    ) -> Schedule:
        """A repeat the code owns: one repeating job under name, and handler run at each of its times.

        It starts at once, as a queue's work does, and a plain handler runs in
        a thread as one of ``work`` does. The code's repeat replaces the one
        kept each time the program opens it. A handler that has no use for its
        run takes no parameter::

            cleanup = store.schedule("cleanup", cleanup_deleted, cron="10 3 * * *", time_zone="Europe/Berlin")

        ``keep_runs="90d"`` keeps each run that long, for its ``runs``.
        """
        return open_schedule(
            self._link,
            self._workers,
            name,
            handler,
            every=every,
            cron=cron,
            time_zone=time_zone,
            attempts=attempts,
            backoff=backoff,
            timeout=timeout,
            keep_runs=keep_runs,
        )

    @overload
    def alert(
        self,
        name: str,
        check: Callable[[Run], Awaitable[bool]] | Callable[[SyncRun], bool],
        *,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        for_: Duration | None = None,
        notify: Queue[Notice],
        attempts: int | None = None,
        backoff: Backoff | None = None,
        timeout: Duration | None = None,
    ) -> Alert: ...
    @overload
    def alert(
        self,
        name: str,
        check: Callable[[], Awaitable[bool]] | Callable[[], bool],
        *,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        for_: Duration | None = None,
        notify: Queue[Notice],
        attempts: int | None = None,
        backoff: Backoff | None = None,
        timeout: Duration | None = None,
    ) -> Alert: ...
    def alert(
        self,
        name: str,
        check: Callable[..., Any],
        *,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        for_: Duration | None = None,
        notify: Queue[Notice],
        attempts: int | None = None,
        backoff: Backoff | None = None,
        timeout: Duration | None = None,
    ) -> Alert:
        """A condition the program checks on a repeat, started at once as a schedule is.

        Once every check has found it for as long as ``for_``, one ``Notice``
        goes to the ``notify`` queue, and one more once a check no longer
        finds it. What the checks found is kept through a restart::

            async def too_long(run: tinystore.Run) -> bool:
                return (await emails.counts()).waiting > 1000

            notices = store.queue("notices", tinystore.Notice)
            store.alert("queue-long", too_long, every="1m", for_="5m", notify=notices)

        - ``check``: whether the condition holds now. One that raises, or
          answers no bool, runs again after its backoff and leaves the alert
          as it was. A plain one runs in a thread, as a handler of ``work``.
          It may take no parameter, when it has no use for its run.
        - ``for_``: how long the condition holds before the alert fires; the
          first check that finds it fires without one.
        - ``notify``: one queue may take the notices of many alerts. One kept
          in a database is ``InvalidError``.
        """
        options = ScheduleOptions(every, cron, time_zone, attempts, backoff, timeout)
        return open_alert(self._link, self._workers, name, check, options, for_=for_, notify=notify)

    @overload
    def channel[T](self, name: str, of: type[T]) -> Channel[T]: ...
    @overload
    def channel(self, name: str, of: None = None) -> Channel[Any]: ...
    def channel(self, name: str, of: Any = None) -> Channel[Any]:
        """A channel of messages of one type, JSON, which every subscriber listening at that moment receives::

        messages = store.channel("messages", Chat)
        await messages.under(room_id).publish(Chat(sender="ann", text="hi"))
        sub = await messages.under(room_id).subscribe(lambda m: show(m.value))
        """
        return Channel(self._link, name, of)

    def lock(self, name: str, *, ttl: Duration = "10s", max_hold: Duration | None = None) -> Lock:
        """Keys held one holder at a time, across every program of the store::

            invoices = store.lock("invoices", ttl="10s")
            async with invoices.hold(invoice.id) as lease:
                await charge(invoice, fence=lease.fence)

        - ``ttl``: how long a lease lasts from its last renewal, 1 s to 1 hour;
          this program renews it at a third of it while the block runs.
        - ``max_hold``: how long a lease lasts from its grant, however it is
          renewed: past it the next in line holds the key.
        """
        return Lock(self._link, name, ttl, max_hold)

    def semaphore(
        self,
        name: str,
        *,
        limit: int,
        background: int | None = None,
        breaker: Breaker | None = None,
        ttl: Duration = "10s",
        max_hold: Duration | None = None,
    ) -> Semaphore:
        """Keys held by up to limit holders at a time, 1 to 1000::

        uploads = store.semaphore("uploads", limit=3, ttl="30s")
        async with uploads.hold(user.id):
            await upload(file)

        ``background`` is how many of a key's places background holds may take
        at once, 1 to limit; every place unless given. ``breaker`` puts a key
        down for a pause once its holds failed so many times in a row.
        """
        return Semaphore(self._link, name, limit, ttl, max_hold, background, breaker)

    def directory(
        self,
        name: str,
        *,
        path: str | None = None,
        every: Duration | None = None,
        ignore: list[str] | None = None,
        growing: bool = False,
    ) -> Directory:
        """A folder of the store's machine under a name, which the store lists and reads and never writes::

        movies = store.directory("movies", path="D:/Movies")
        photos = store.directory("photos", path="/mnt/photos", every="15m", ignore=["*.part", ".*"])

        Over a token, path is left out: the directory is the server's own, by its name.
        """
        return open_directory(self._link, name, path, every, ignore, growing)

    @overload
    def events(self) -> AllEvents: ...
    @overload
    def events(self, stream: str, *, keep: Duration | None = None) -> Events: ...
    def events(self, stream: str | None = None, *, keep: Duration | None = None) -> Events | AllEvents:
        """A stream of events by name, made with its first event; without a name, every stream, to read::

        audit = store.events("audit", keep="365d")
        await audit.append("role.changed", {"user": 42, "role": "admin"})
        page = await store.events().list(since="1h", min_level="warn")
        """
        if stream is None:
            if keep is not None:
                raise InvalidError("keep is a stream's: name the stream")
            return AllEvents(self._link)
        return open_events(self._link, stream, keep)

    def logger(
        self,
        stream: str,
        *,
        level: Level | Levels | None = None,
        console: Console | None = None,
        time: ConsoleTime | None = None,
        hide_stream: bool = False,
        to: TextIO | None = None,
        redact: Iterable[str] = (),
        keep_url_passwords: bool = False,
        replace: Callable[[str, Any], Any] | None = None,
        source: bool = False,
        env: str | bool = True,
        buffer: int = 1024,
        keep: Duration | None = None,
    ) -> Logger:
        """A logger of the stream: each line printed as it is logged and kept within a second.

        A call never waits; what its buffer has no room for is dropped and
        counted. The store's close hands over what it holds::

            log = store.logger("api", redact=tinystore.secrets)
            log.info("signed in", user=42)

        ``level`` is the least level kept and printed, or each apart:
        ``level={"store": "info", "console": "warning"}`` keeps every line
        from info and prints warnings and errors. LOG_LEVEL wins over the
        level kept, and LOG_CONSOLE_LEVEL over the level printed.
        """
        options = LoggerOptions(
            level=level,
            console=console,
            time=time,
            hide_stream=hide_stream,
            to=to,
            redact=redact,
            keep_url_passwords=keep_url_passwords,
            replace=replace,
            source=source,
            env=env,
            buffer=buffer,
        )
        events = open_events(self._link, stream, keep)
        made, log = new_store_logger(partial(append_lines, events), stream, options)
        self._loggers.append(made)
        follows = asyncio.ensure_future(self._follow_log(log.layers, log.take))
        self._following.add(follows)
        follows.add_done_callback(self._following.discard)
        return made

    async def _follow_log(self, layers: list[Any], take: Callable[[str], None]) -> None:
        """Sets a logger's level from the config log, which a change of any process sets for every logger."""
        global _unfollowed
        try:
            log = await self.config("log", layers)
        except Exception as err:
            if not self._link.closed and not _unfollowed:
                _unfollowed = True
                say_own("warn", "a logger follows no config log", {"error": message_of(err)})
            return
        log.on_change(lambda value: take(value.level))

    def log_handler(self, stream: str, level: Level | Levels | None = None, **options: Any) -> LogHandler:
        """A handler for a program that logs through logging, its lines printed and kept as the store's logger's::

        logging.getLogger("worker").addHandler(store.log_handler("worker", level={"console": "warning"}))

        A record's extra are its fields, its logger's name in its context.
        The level and the options are the store's logger's, so LOG_LEVEL and
        the config log reach the handler too. Leave the handler's own logging
        level unset: it drops a record before the logger sees it.
        """
        return LogHandler(self.logger(stream, level=level, **options))

    async def database(
        self,
        name: str,
        *,
        migrations: Migrations | None = None,
        durability: Durability | None = None,
        backup: bool = True,
        migration_copies: int = 0,
    ) -> Database:
        """The application's database name, sql/<name>.db, once its migrations are applied and checked.

        A migration that fails, or one changed after it was applied, is told
        here, at the start. Without migrations the file opens as it is, an
        empty one when there is none::

            db = await store.database("app", migrations=Path(__file__).parent / "migrations")

        ``migrations`` is a directory of .sql files, or the files themselves
        by name. Each is named by its number and what it does, in code too::

            notes = {"0001_notes.sql": "create table notes (id integer primary key, title text not null)"}
            db = await store.database("app", migrations=notes)

        ``backup=False`` keeps its file and the bytes of its files in
        local/<name>.db rather than sql/, where no backup looks, open or not,
        and no node copies it: each node that opens it writes its own. A name
        lives in one folder: one whose file lies in the other is InvalidError,
        naming both::

            uploads = await store.database("uploads", backup=False)

        ``migration_copies=2`` keeps a copy of the database as it was before an
        open applies migrations that shipped, and of those copies the newest
        two, ``sql/<name>.before-0007``. ``tinystore migrate <store>
        <database> --take-back`` takes the database back to the newest, and
        loses what was written since. Each is a full copy, made while nothing
        else writes the database; one the disk has no room for is LimitError,
        with nothing applied.
        """
        return await open_database(self._link, self._workers, name, migrations, durability, backup, migration_copies)

    def reader(self, databases: Sequence[Database]) -> DatabaseReader:
        """Reads several of the store's databases in one statement, each by its name as SQL's schema.

        Up to ten. It only reads: a write goes through a database of its own,
        and no transaction is over two. Each is read as it stood when the
        statement first read it, which is no one moment of them all::

            both = store.reader([lms, university])
            enrolled = await both.all(
                Enrolled,
                "select e.user_id, c.title from lms.enrolments e "
                "join university.courses c on c.id = e.course_id where e.user_id = ?",
                user_id,
            )

        A name SQL reads as something else is quoted, ``"my-app".notes``. Open
        it once, beside the databases.
        """
        return open_reader(self._link, databases)

    @overload
    def index[T](
        self,
        name: str,
        of: type[T],
        *,
        fields: Fields | None = None,
        filters: Sequence[str] = (),
        typo_tolerance: bool | None = None,
        layouts: Sequence[KeyboardLayout] = (),
        synonyms: Mapping[str, str] | None = None,
        vectors: Vectors | None = None,
        hybrid: Hybrid | None = None,
        rebuild: Literal["automatic", "manual"] | None = None,
    ) -> SearchIndex[T]: ...
    @overload
    def index(
        self,
        name: str,
        of: None = None,
        *,
        fields: Fields | None = None,
        filters: Sequence[str] = (),
        typo_tolerance: bool | None = None,
        layouts: Sequence[KeyboardLayout] = (),
        synonyms: Mapping[str, str] | None = None,
        vectors: Vectors | None = None,
        hybrid: Hybrid | None = None,
        rebuild: Literal["automatic", "manual"] | None = None,
    ) -> SearchIndex[Any]: ...
    def index(
        self,
        name: str,
        of: Any = None,
        *,
        fields: Fields | None = None,
        filters: Sequence[str] = (),
        typo_tolerance: bool | None = None,
        layouts: Sequence[KeyboardLayout] = (),
        synonyms: Mapping[str, str] | None = None,
        vectors: Vectors | None = None,
        hybrid: Hybrid | None = None,
        rebuild: Literal["automatic", "manual"] | None = None,
    ) -> SearchIndex[Any]:
        """An index of documents of one type by id, found again by their words, vectors or both::

            articles = store.index("articles", Article, fields={"title": 2, "body": 1})
            result = await articles.search("как испечь хлеб")

        Change an index by opening it with other options under the same name,
        and never version its name.

        Opening an index with other settings than it holds changes it, and
        one that needs every document read again does so beside it, the old
        rows answering until the new ones switch in; ``rebuild="manual"``
        waits for ``store.reindex``. A word the index holds nowhere as written
        is read as another English form of it, "pear" as "pears", or as the
        nearest to a misspelt one; ``typo_tolerance=False`` reads words as
        written alone, as for codes and ids. With ``layouts=["ru", "en"]``, a word
        that finds nothing as typed is read as the same keys type in the
        other keyboard layout, when it finds something there, and
        ``corrected`` says so. With ``synonyms={"ml": "machine learning"}``,
        a search for each short form, one word, finds a document that holds
        its phrase, of 1 to 8 words adjacent and in order, and a search for
        the phrase's words one that holds the short form.
        """
        opener = index_open(
            name,
            fields=fields,
            filters=filters,
            typo_tolerance=typo_tolerance,
            layouts=layouts,
            synonyms=synonyms,
            vectors=vectors,
            hybrid=hybrid,
            rebuild=rebuild,
        )
        return SearchIndex(self._link, name, opener, of)

    async def reindex(
        self,
        name: str,
        of: Any = None,
        *,
        fields: Fields | None = None,
        filters: Sequence[str] = (),
        typo_tolerance: bool | None = None,
        layouts: Sequence[KeyboardLayout] = (),
        synonyms: Mapping[str, str] | None = None,
        vectors: Vectors | None = None,
        hybrid: Hybrid | None = None,
        rebuild: Literal["automatic", "manual"] | None = None,
    ) -> SearchIndex[Any]:
        """Opens an index as index does and reads it again beside itself in the background, as a change would."""
        opener = index_open(
            name,
            fields=fields,
            filters=filters,
            typo_tolerance=typo_tolerance,
            layouts=layouts,
            synonyms=synonyms,
            vectors=vectors,
            hybrid=hybrid,
            rebuild=rebuild,
            reindex=True,
        )
        index: SearchIndex[Any] = SearchIndex(self._link, name, opener, of)
        await index.status()
        return index

    async def search(self, text: str, *, among: Sequence[Among]) -> ManyResult:
        """One question asked of several indexes in one call, each with its own options::

            found = await store.search("algebra", among=[search.Among(courses, boost=2, limit=5), search.Among(people)])

        ``groups`` holds each index's hits in the order asked, with ``more``,
        or the error it failed with while the others answer; ``merged`` merges
        every group's hits by reciprocal rank fusion, the hit at rank r of its
        group weighing boost / (60 + r), since scores of two indexes cannot be
        compared. The store's indexes are searched in one snapshot; a table's
        index in its database's, and groups of different files are not one moment.
        """
        return await search_many(self._link, text, among)

    async def drop_index(self, name: str) -> bool:
        """Drops an index and every document it holds, in the background; says whether there was one."""
        return await drop_index(self._link, name)

    async def indexes(self) -> list[IndexInfo]:
        """Every index the store holds: its documents and vectors, when it was last opened, and a rebuild under way."""
        return await list_indexes(self._link)

    @overload
    async def tx[R](self, fn: Callable[[Tx], Awaitable[R]]) -> R: ...
    @overload
    async def tx[R](self, fn: Callable[[SyncTx], R]) -> R: ...
    async def tx(self, fn: Callable[[Any], Any]) -> Any:
        """Runs fn as one transaction over the handles it takes in with ``tx.with_(handle)``, and gives what it returns.

        Reads go at once; writes commit together when fn returns, after a check
        that nothing it read has changed, and fn runs again a moment later when
        something did, so it does nothing else that must happen once. It raises
        ConflictError only once other writes came first for 30 seconds. A plain
        function runs in a thread, its tx that of ``tinystore.sync``,
        whose calls it makes without await.
        """
        return await run_tx(self._link, fn)

    @overload
    async def config[T](
        self,
        name: str,
        layers: Sequence[type[T] | Layer],
        *,
        validate: Callable[[T], object] | type | None = None,
        strict: bool = False,
    ) -> Config[T]: ...
    @overload
    async def config(
        self,
        name: str,
        layers: Sequence[Any],
        *,
        validate: Callable[[Any], object] | type | None = None,
        strict: bool = False,
    ) -> Config[Any]: ...
    async def config(
        self,
        name: str,
        layers: Sequence[Any],
        *,
        validate: Callable[[Any], object] | type | None = None,
        strict: bool = False,
    ) -> Config[Any]:
        """A program's settings as one typed value: the declaration first, then dicts, files and the environment.

        Each layer goes over the ones before it, and a live setting's change
        over them all::

            config = await store.config("app", [Settings, file("app.yaml"), env("APP", vars={"port": "PORT"})])

        It follows every change, whoever makes it, until the store closes; the
        same config opened again in the process shares its one stream.
        ``validate``, a function that raises or a pydantic model, checks the
        whole value at open and before a change is kept; ``strict`` refuses to
        open while a kept change no longer fits, rather than ignoring it.
        """
        # the declaration by itself, since two classes of one name may declare apart
        key = (name, layers[0] if layers and isinstance(layers[0], type) else None, repr(list(layers[1:])), strict)
        found = self._configs.get(key)
        if found is not None and found[1] == validate:
            return await asyncio.shield(found[0])
        opening = asyncio.ensure_future(open_config(self._link, name, layers, validate, strict))
        self._configs[key] = (opening, validate)
        try:
            return await asyncio.shield(opening)
        except BaseException:
            if key in self._configs and self._configs[key][0] is opening:
                del self._configs[key]
            raise

    async def backup(
        self,
        path: str | os.PathLike[str],
        *,
        include: Sequence[str] = (),
        include_encryption_key: bool = False,
    ) -> Backup:
        """A backup of every engine of the store as one zip, made while the store keeps working.

        It is written beside path and renamed once whole, so that a backup
        that fails leaves no zip. A file of the program's goes in only when
        ``include`` names it by its path in the store's directory, and the
        store's encryption key only with ``include_encryption_key``, the zip
        not being encrypted::

            backup = await store.backup("backup-2026-10-13.zip", include=["secret.key"])
            if backup.key_left_out:
                print("keep encryption.key apart: the backup opens with it alone")
        """
        return await backup(self._link, path, include, include_encryption_key)

    async def status(self) -> Status:
        """What the server this store reaches is: its version, protocol, engines and capability.

        A client newer than its server learns here what it may ask for; a call
        past it is UnimplementedError, naming the server's version.
        """
        agreed = await (await self._link.connection()).session.welcomed
        capability: Literal["admin", "data", "read"] = (
            "admin" if agreed.capability == "admin" else "read" if agreed.capability == "read" else "data"
        )
        return Status(agreed.server, agreed.protocol, list(agreed.engines), capability)

    async def calls(self, *, trace_id: str) -> TraceCalls:
        """The calls made inside a trace, summed by what they are, of whichever process made them.

        Kept by a store opened with ``trace_calls``, for seven days. A trace
        nothing was kept of has a ``count`` of 0::

            seen = await store.calls(trace_id=trace_id)
            print(seen.summary())
            # 51 calls, 14 ms
            #   ×50 sql.one app select title from pages where id = ?  (9 ms)
            #    ×1 sql.all app select id from pages  (1 ms)
        """
        # what this program gathered is read at once, rather than once it settled
        if self._tracer is not None:
            await self._tracer.flush(trace_id.lower())
        return await read_calls(self._link, trace_id)

    async def close(self) -> None:
        """Stops every worker, each once its handlers under way have answered, then closes the connection.

        Before the connection closes it cancels every subscription, ``each``
        loop, tail and watch, whose loops end with ClosedError. A private
        child or the core in this process lets the directory go before this
        returns; the directory's sidecar goes once it has been idle.
        """
        await asyncio.gather(*(worker.stop() for worker in list(self._workers)), return_exceptions=True)
        await self._instruments.stop()
        await asyncio.gather(*(each.stop() for each in self._loggers), return_exceptions=True)
        opened = [
            opening.result() for opening, _ in self._configs.values() if opening.done() and not opening.exception()
        ]
        await asyncio.gather(*(config.stop() for config in opened), return_exceptions=True)
        if self._tracer is not None:
            await self._tracer.close()
        await self._link.close()

    async def __aenter__(self) -> Self:
        return self

    async def __aexit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        await self.close()


def link_of(store: Store) -> Link:
    """A store's link, for the testing module, which watches its calls."""
    return store._link  # pyright: ignore[reportPrivateUsage]


async def _trace_calls_of(store: Store, link: Link, asked: bool | TraceCallsOptions) -> None:
    """Starts keeping the calls of traces when asked; no call looks at any of it when not."""
    if asked is False:
        return
    try:
        store._tracer = CallTracer(link, asked)  # pyright: ignore[reportPrivateUsage]
    except BaseException:
        await link.close()
        raise


async def open(
    directory: str | os.PathLike[str],
    *,
    private: bool = False,
    embedded: bool = False,
    cli: bool = False,
    library: str | None = None,
    binary: str | None = None,
    idle: Duration | None = None,
    clock: datetime | None = None,
    durability: Durability | None = None,
    encryption_key_file: str | os.PathLike[str] | None = None,
    older_encryption_keys: Sequence[str | os.PathLike[str]] = (),
    self_metrics: bool | SelfMetrics = False,
    max_series: int | None = None,
    memory: Size | None = None,
    trace_calls: bool | TraceCallsOptions = False,
) -> Store:
    """Opens the store in a directory, and returns once it answers.

    Through the directory's sidecar, found through its SERVE file or started,
    unless asked otherwise: ``private=True`` starts a server of this process's
    own, a child that lives and dies with it, for tests and scripts;
    ``embedded=True`` runs the core inside this process, through the module
    this platform's wheel carries or the ``library`` given. A directory that
    cannot be served fails here: one that another process holds, embedded or
    through a private server, for the 15 s a sidecar is waited for is
    InUseError, naming that process. A cancel or a timeout around it, such as
    ``asyncio.timeout``, stops it at once and keeps no connection; the
    ``CancelledError`` carries a note of what it waited for.

    - ``cli``: lets the ``tinystore`` command line write to this store while
      the program runs: the store listens on a socket, or on Windows a named
      pipe, that only the user it runs as may reach. Needs ``embedded``: a
      sidecar lets the command line in already.
    - ``binary``: the tinystore binary; TINYSTORE_BIN, this platform's wheel's
      or PATH's when absent.
    - ``idle``: how long a sidecar this process starts stays once its last
      connection has gone; 30 s unless given, ``"0s"`` for ever. One found
      running keeps its own.
    - ``clock``: runs the store on a test's clock, starting at this time,
      which ``store.clock`` moves forward instead of a test waiting; a
      private or an embedded store's.
    - ``durability``: how far a commit of the store's files goes before it
      returns. Unless given, kv, jobs, files, search and every database commit
      ``"full"``, and records and metrics ``"os"``; given, every file commits
      so. ``"os"`` does not wait for the disk. It is the store's, set by
      whoever opens it first: one found open with another, or with none when
      this asks one, is refused.
    - ``encryption_key_file``: the file of the store's encryption key, 64 hex
      digits, kept apart from the data; the store reads it and never makes it.
    - ``older_encryption_keys``: the files of the store's older keys, which
      open the values they sealed and seal nothing new: a key being rotated
      out, until ``reseal`` has sealed every value again, or one found after a
      restore that left it out. Each file must be there. A sidecar found
      running keeps the keys it was started with.
    - ``self_metrics``: measures the store into its own metrics, under names
      that start with ``tinystore_``: its commits and their waits, its files,
      its memory and the machine it runs on, which ``{"system": False}``
      leaves out. Off unless asked for; a sidecar found running keeps its own.
    - ``max_series``: the metrics series the store holds at most, a new
      series past them a LimitError; 100,000 unless given. A sidecar found
      running keeps its own.
    - ``memory``: what the store's work holds at once, in bytes or as
      ``"1GiB"``: a call that alone wants more is a LimitError naming
      ``store memory``. 256 MiB unless given; a sidecar found running keeps
      its own.
    - ``trace_calls``: keeps the calls this program makes inside
      ``tinystore.trace``, for ``store.calls(trace_id=…)`` to read: a
      statement's text and never its values. ``True`` keeps every trace's, for
      development; ``{"sample": 0.01, "slower_than": "200ms"}`` one trace in a
      hundred and every slow one. They are kept seven days in the stream
      ``tinystore_calls``. Off unless asked for.
    """
    return await opened_as(
        Store,
        directory,
        private=private,
        embedded=embedded,
        cli=cli,
        library=library,
        binary=binary,
        idle=idle,
        clock=clock,
        durability=durability,
        encryption_key_file=encryption_key_file,
        older_encryption_keys=older_encryption_keys,
        self_metrics=self_metrics,
        max_series=max_series,
        memory=memory,
        trace_calls=trace_calls,
    )


async def opened_as[S: Store](
    made: Callable[[Link], S],
    directory: str | os.PathLike[str],
    *,
    private: bool = False,
    embedded: bool = False,
    cli: bool = False,
    library: str | None = None,
    binary: str | None = None,
    idle: Duration | None = None,
    clock: datetime | None = None,
    durability: Durability | None = None,
    encryption_key_file: str | os.PathLike[str] | None = None,
    older_encryption_keys: Sequence[str | os.PathLike[str]] = (),
    self_metrics: bool | SelfMetrics = False,
    max_series: int | None = None,
    memory: Size | None = None,
    trace_calls: bool | TraceCallsOptions = False,
) -> S:
    """Opens as ``open`` does, the store made by ``made``: a test's, which removes its directory at close."""
    where = _directory(directory)
    _check_open(durability, max_series, clock, private=private, embedded=embedded, cli=cli)
    started = _started(
        cli=cli,
        durability=durability,
        encryption_key_file=encryption_key_file,
        older_encryption_keys=older_encryption_keys,
        idle=idle,
        self_metrics=self_metrics,
        max_series=max_series,
        memory=_memory(memory),
    )
    dial = _dial(where, started, private=private, embedded=embedded, library=library, binary=binary, clock=clock)
    link = Link(asking(dial, where, durability))
    store = made(link)
    await _reached(link, f"open {directory}")
    await _trace_calls_of(store, link, trace_calls)
    return store


def _check_open(
    durability: Durability | None,
    max_series: int | None,
    clock: datetime | None,
    *,
    private: bool,
    embedded: bool,
    cli: bool,
) -> None:
    """Refuses what open was given that no store opens with, before anything starts."""
    check_durability(durability, "open")
    check_max_series(max_series)
    if private and embedded:
        raise InvalidError("a store is private or embedded, not both")
    if cli and not embedded:
        raise InvalidError("cli is for an embedded store: a sidecar or a server lets the command line write already")
    if clock is not None and not private and not embedded:
        raise InvalidError("a clock is a private or an embedded store's: a shared sidecar runs on the system's time")


def _memory(memory: Size | None) -> int | None:
    """The bytes open's memory says, refused when no store works in them, before anything starts."""
    if memory is None:
        return None
    held = bytes_of(memory)
    if held == 0:
        raise InvalidError("open: a memory of 0 bytes, which holds no work")
    return held


def _started(
    *,
    cli: bool,
    durability: Durability | None,
    encryption_key_file: str | os.PathLike[str] | None,
    older_encryption_keys: Sequence[str | os.PathLike[str]],
    idle: Duration | None,
    self_metrics: bool | SelfMetrics,
    max_series: int | None,
    memory: int | None,
) -> Started:
    """What a server or a core that open starts is started with, as open's options say."""
    key = None if encryption_key_file is None else str(encryption_key_file)
    if isinstance(self_metrics, dict):
        refuse_unknown("open: self_metrics", self_metrics, keys_of(SelfMetrics))
    return Started(
        durability=durability,
        encryption_key_file=key,
        older_encryption_keys=tuple(str(older) for older in older_encryption_keys),
        idle=None if idle is None else spelled(ms(idle, "a sidecar's idle")),
        self_metrics=self_metrics is not False,
        system_metrics=isinstance(self_metrics, bool) or self_metrics.get("system", True),
        max_series=max_series,
        memory=memory,
        cli=cli,
    )


def _dial(
    where: str,
    started: Started,
    *,
    private: bool,
    embedded: bool,
    library: str | None,
    binary: str | None,
    clock: datetime | None,
) -> Callable[[], Awaitable[Connection]]:
    """How open reaches the store: the core in this process, a private child, or the directory's sidecar."""

    def find() -> str:
        return _runtime.find_binary(binary)

    if embedded:
        # an empty path is the working directory here, where in_process opens no store
        return in_process(where or os.curdir, library, started, clock)
    if private:
        return private_child(where, find, clock, started)
    return sidecar(where, find, started)


@overload
async def load_config[T](
    name: str,
    layers: Sequence[type[T] | Layer],
    *,
    validate: Callable[[T], object] | type | None = None,
    library: str | None = None,
) -> LoadedConfig[T]: ...
@overload
async def load_config(
    name: str,
    layers: Sequence[Any],
    *,
    validate: Callable[[Any], object] | type | None = None,
    library: str | None = None,
) -> LoadedConfig[Any]: ...
async def load_config(
    name: str,
    layers: Sequence[Any],
    *,
    validate: Callable[[Any], object] | type | None = None,
    library: str | None = None,
) -> LoadedConfig[Any]:
    """Reads a program's settings as ``store.config`` does, with no store.

    It needs no directory, writes nothing, and leaves nothing to close::

        config = await tinystore.load_config("worker", [Settings, env("WORKER")])
        config.value.concurrency

    It reads its layers once, so a ``live`` setting is refused. ``validate``
    checks the whole value, as ``store.config``'s does. The core runs inside
    this process, as an ``embedded`` store's: from this platform's wheel, or
    the ``library`` given.
    """
    link = Link(in_process("", library, Started()))
    try:
        return await loaded_on(await link.connection(), name, layers, validate)
    finally:
        await link.close()


async def connect(
    url: str,
    *,
    token: str,
    tls: ssl.SSLContext | None = None,
    trace_calls: bool | TraceCallsOptions = False,
) -> Store:
    """Connects to a remote server.

    ``tls://`` checks the server's certificate before the token leaves;
    ``tcp://`` sends the token in the clear, for a network its operator trusts.
    A cancel or a timeout around it stops it as it stops ``open``.
    ``trace_calls`` keeps the calls of its traces, as ``open``'s does.
    """
    link = Link(remote(url, token, tls))
    await _reached(link, f"connect {url}")
    store = Store(link)
    await _trace_calls_of(store, link, trace_calls)
    return store


async def _reached(link: Link, of: str) -> None:
    """Waits for the link's first connection.

    A caller who gives up, or a dial that fails, closes the link, which
    cancels the dial and closes what it made; the caller's cancel carries a
    note of what the dial waited for.
    """
    try:
        await link.connection()
    except BaseException as err:
        if isinstance(err, asyncio.CancelledError):
            err.add_note(f"{of}: cancelled while {link.waiting}")
        await link.close()
        raise


_unfollowed = False
"""Whether a logger that follows no config log has been said, once a process."""

# two letters or more before a colon: an address, never a Windows drive
_ADDRESS = re.compile(r"([a-z][a-z0-9+.-]+):", re.IGNORECASE)


def _directory(directory: str | os.PathLike[str]) -> str:
    """Refuses an address where a directory belongs, and a directory that is a file or sits under one.

    ``open("tcp://...")`` would make a folder of that name and start a server
    in it, rather than reach the one meant. A file is refused in the core's
    words before a server starts or the core loads, so that every way says it
    alike.
    """
    text = str(directory)
    scheme = _ADDRESS.match(text)
    if scheme is not None and scheme[1].lower() in ("tcp", "tls"):
        raise InvalidError(
            f"open takes a store's directory, and {text} is a server's address: connect({text!r}, token=...) reaches it"
        )
    if scheme is not None:
        raise InvalidError(
            f"open takes a store's directory, and {text} is an address: open the directory its server serves"
        )
    absolute = os.path.abspath(text)
    file = _file_in_the_way(absolute)
    if file == absolute:
        raise InvalidError(f"store {absolute} is a file, not a directory")
    if file is not None:
        raise InvalidError(f"store {absolute}: {file} is a file, not a directory")
    return text


def _file_in_the_way(directory: str) -> str | None:
    """The first of a directory and the folders above it that is there, when it is a file.

    That file keeps the directory from being made.
    """
    path = directory
    while True:
        try:
            found = os.stat(path)
        except OSError:
            parent = os.path.dirname(path)
            if parent == path:
                return None
            path = parent
            continue
        return None if stat.S_ISDIR(found.st_mode) else path
