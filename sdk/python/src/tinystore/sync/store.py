"""The store in a directory, and how a program reaches it.

Written by tools/write_sync.py from store.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any, Self, overload

from ..store import SelfMetrics, Status
from ..store import Store as _Store
from ..store import connect as _connect
from ..store import load_config as _load_config
from ..store import open as _open
from ._bridge import bare, plain
from ._openers import Openers
from ._own import own

if TYPE_CHECKING:
    import os
    import ssl
    from collections.abc import Callable, Iterable, Mapping, Sequence
    from datetime import datetime
    from types import TracebackType
    from typing import Literal, TextIO

    from .._connection import Durability
    from .._console import Console, ConsoleTime
    from .._time import Duration
    from .._trace_calls import TraceCalls, TraceCallsOptions
    from ..backup import Backup
    from ..blobs import Size
    from ..config import Layer, LoadedConfig
    from ..jobs import Backoff, Notice, Outcome
    from ..limits import CalendarWindow
    from ..locks import Breaker
    from ..logger import Level, Levels
    from ..search import Fields, Hybrid, IndexInfo, KeyboardLayout, ManyResult, Vectors
    from ..sql import Migrations
    from .channels import Channel
    from .clock import Clock
    from .config import Config
    from .directory import Directory
    from .jobs import Alert, Queue, Run, Schedule
    from .kv import Counters
    from .limits import Quota, RateLimit
    from .locks import Lock, Semaphore
    from .logger import Logger, LogHandler
    from .metrics import Metrics
    from .records import AllEvents, Events
    from .search import Among, SearchIndex
    from .sql import Database, DatabaseReader
    from .tx import Tx

__all__ = ["SelfMetrics", "Status", "Store", "connect", "load_config", "open"]


class Store(Openers, of=_Store):
    """The store in a directory, as this process reaches it. Close it once: ``with`` does."""

    @property
    def metrics(self) -> Metrics:
        """Series by name and labels, their reads and aggregates, and the program's instruments."""
        return self._bridge.wrap(self._it.metrics)

    @property
    def clock(self) -> Clock:
        """The test's clock of a store opened with ``clock``, private or embedded; on any other, InvalidError."""
        return self._bridge.wrap(self._it.clock)

    def counters(self, name: str, *, ttl: Duration | None = None, flush_every: Duration | None = None) -> Counters:
        """Numbers by key that only add up: ``store.counters("login-attempts", ttl="15m")``.

        ``flush_every`` keeps counts in memory and writes them that often, so
        that an add costs no commit and a crash loses at most that span.
        """
        return self._bridge.wrap(self._it.counters(name, ttl=ttl, flush_every=flush_every))

    def rate_limit(self, name: str, *, rate: str, burst: int | None = None) -> RateLimit:
        """A smooth rate of requests a key: ``store.rate_limit("api", rate="100/s", burst=20)``."""
        return self._bridge.wrap(self._it.rate_limit(name, rate=rate, burst=burst))

    def quota(self, name: str, **windows: str | CalendarWindow) -> Quota:
        """Uses by key in named windows, all or none, each counted from a key's first use.

        ``store.quota("ai", daily="100/1d", weekly="300/7d")``; or in a local day,
        week or month: ``daily=tinystore.CalendarWindow(100, calendar="day", time_zone="Europe/Moscow")``.
        """
        return self._bridge.wrap(self._it.quota(name, **windows))

    @overload
    def schedule(
        self,
        name: str,
        handler: Callable[[Run], Outcome | None],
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
        handler: Callable[[], Outcome | None],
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

        It starts at once, as a queue's work does, each run in a thread of its own.
        The code's repeat replaces the one
        kept each time the program opens it. A handler that has no use for its
        run takes no parameter::

            cleanup = store.schedule("cleanup", cleanup_deleted, cron="10 3 * * *", time_zone="Europe/Berlin")

        ``keep_runs="90d"`` keeps each run that long, for its ``runs``.
        """
        return self._bridge.wrap(
            self._bridge.run(
                self._it.schedule,
                name,
                plain(handler, "Store.schedule: its handler"),
                every=every,
                cron=cron,
                time_zone=time_zone,
                attempts=attempts,
                backoff=backoff,
                timeout=timeout,
                keep_runs=keep_runs,
            )
        )

    @overload
    def alert(
        self,
        name: str,
        check: Callable[[Run], bool],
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
        check: Callable[[], bool],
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

            def too_long(run: tinystore.Run) -> bool:
                return (emails.counts()).waiting > 1000

            notices = store.queue("notices", tinystore.Notice)
            store.alert("queue-long", too_long, every="1m", for_="5m", notify=notices)

        - ``check``: whether the condition holds now. One that raises, or
          answers no bool, runs again after its backoff and leaves the alert
          as it was. Each check has a thread of its own.
          It may take no parameter, when it has no use for its run.
        - ``for_``: how long the condition holds before the alert fires; the
          first check that finds it fires without one.
        - ``notify``: one queue may take the notices of many alerts. One kept
          in a database is ``InvalidError``.
        """
        return self._bridge.wrap(
            self._bridge.run(
                self._it.alert,
                name,
                plain(check, "Store.alert: its check"),
                every=every,
                cron=cron,
                time_zone=time_zone,
                for_=for_,
                notify=bare(notify),
                attempts=attempts,
                backoff=backoff,
                timeout=timeout,
            )
        )

    @overload
    def channel[T](self, name: str, of: type[T]) -> Channel[T]: ...

    @overload
    def channel(self, name: str, of: None = None) -> Channel[Any]: ...

    def channel(self, name: str, of: Any = None) -> Channel[Any]:
        """A channel of messages of one type, JSON, which every subscriber listening at that moment receives::

        messages = store.channel("messages", Chat)
        messages.under(room_id).publish(Chat(sender="ann", text="hi"))
        sub = messages.under(room_id).subscribe(lambda m: show(m.value))
        """
        return self._bridge.wrap(self._it.channel(name, of))

    def lock(self, name: str, *, ttl: Duration = "10s", max_hold: Duration | None = None) -> Lock:
        """Keys held one holder at a time, across every program of the store::

            invoices = store.lock("invoices", ttl="10s")
            with invoices.hold(invoice.id) as lease:
                charge(invoice, fence=lease.fence)

        - ``ttl``: how long a lease lasts from its last renewal, 1 s to 1 hour;
          this program renews it at a third of it while the block runs.
        - ``max_hold``: how long a lease lasts from its grant, however it is
          renewed: past it the next in line holds the key.
        """
        return self._bridge.wrap(self._it.lock(name, ttl=ttl, max_hold=max_hold))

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
        with uploads.hold(user.id):
            upload(file)

        ``background`` is how many of a key's places background holds may take
        at once, 1 to limit; every place unless given. ``breaker`` puts a key
        down for a pause once its holds failed so many times in a row.
        """
        return self._bridge.wrap(
            self._it.semaphore(name, limit=limit, background=background, breaker=breaker, ttl=ttl, max_hold=max_hold)
        )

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
        return self._bridge.wrap(self._it.directory(name, path=path, every=every, ignore=ignore, growing=growing))

    @overload
    def events(self) -> AllEvents: ...

    @overload
    def events(self, stream: str, *, keep: Duration | None = None) -> Events: ...

    def events(self, stream: str | None = None, *, keep: Duration | None = None) -> Events | AllEvents:
        """A stream of events by name, made with its first event; without a name, every stream, to read::

        audit = store.events("audit", keep="365d")
        audit.append("role.changed", {"user": 42, "role": "admin"})
        page = store.events().list(since="1h", min_level="warn")
        """
        return self._bridge.wrap(self._it.events(stream, keep=keep))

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
        return self._bridge.wrap(
            self._bridge.run(
                self._it.logger,
                stream,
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
                keep=keep,
            )
        )

    def log_handler(self, stream: str, level: Level | Levels | None = None, **options: Any) -> LogHandler:
        """A handler for a program that logs through logging, its lines printed and kept as the store's logger's::

        logging.getLogger("worker").addHandler(store.log_handler("worker", level={"console": "warning"}))

        A record's extra are its fields, its logger's name in its context.
        The level and the options are the store's logger's, so LOG_LEVEL and
        the config log reach the handler too. Leave the handler's own logging
        level unset: it drops a record before the logger sees it.
        """
        from .logger import LogHandler

        return LogHandler(self.logger(stream, level=level, **options))

    def database(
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

            db = store.database("app", migrations=Path(__file__).parent / "migrations")

        ``migrations`` is a directory of .sql files, or the files themselves
        by name. Each is named by its number and what it does, in code too::

            notes = {"0001_notes.sql": "create table notes (id integer primary key, title text not null)"}
            db = store.database("app", migrations=notes)

        ``backup=False`` keeps its file and the bytes of its files in
        local/<name>.db rather than sql/, where no backup looks, open or not,
        and no node copies it: each node that opens it writes its own. A name
        lives in one folder: one whose file lies in the other is InvalidError,
        naming both::

            uploads = store.database("uploads", backup=False)

        ``migration_copies=2`` keeps a copy of the database as it was before an
        open applies migrations that shipped, and of those copies the newest
        two, ``sql/<name>.before-0007``. ``tinystore migrate <store>
        <database> --take-back`` takes the database back to the newest, and
        loses what was written since. Each is a full copy, made while nothing
        else writes the database; one the disk has no room for is LimitError,
        with nothing applied.
        """
        return self._bridge.wrap(
            self._bridge.wait(
                self._it.database,
                name,
                migrations=migrations,
                durability=durability,
                backup=backup,
                migration_copies=migration_copies,
            )
        )

    def reader(self, databases: Sequence[Database]) -> DatabaseReader:
        """Reads several of the store's databases in one statement, each by its name as SQL's schema.

        Up to ten. It only reads: a write goes through a database of its own,
        and no transaction is over two. Each is read as it stood when the
        statement first read it, which is no one moment of them all::

            both = store.reader([lms, university])
            enrolled = both.all(
                Enrolled,
                "select e.user_id, c.title from lms.enrolments e "
                "join university.courses c on c.id = e.course_id where e.user_id = ?",
                user_id,
            )

        A name SQL reads as something else is quoted, ``"my-app".notes``. Open
        it once, beside the databases.
        """
        return self._bridge.wrap(self._it.reader(bare(databases)))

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
            result = articles.search("как испечь хлеб")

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
        return self._bridge.wrap(
            self._it.index(
                name,
                of,
                fields=fields,
                filters=filters,
                typo_tolerance=typo_tolerance,
                layouts=layouts,
                synonyms=synonyms,
                vectors=vectors,
                hybrid=hybrid,
                rebuild=rebuild,
            )
        )

    def reindex(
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
        return self._bridge.wrap(
            self._bridge.wait(
                self._it.reindex,
                name,
                of,
                fields=fields,
                filters=filters,
                typo_tolerance=typo_tolerance,
                layouts=layouts,
                synonyms=synonyms,
                vectors=vectors,
                hybrid=hybrid,
                rebuild=rebuild,
            )
        )

    def search(self, text: str, *, among: Sequence[Among]) -> ManyResult:
        """One question asked of several indexes in one call, each with its own options::

            found = store.search("algebra", among=[search.Among(courses, boost=2, limit=5), search.Among(people)])

        ``groups`` holds each index's hits in the order asked, with ``more``,
        or the error it failed with while the others answer; ``merged`` merges
        every group's hits by reciprocal rank fusion, the hit at rank r of its
        group weighing boost / (60 + r), since scores of two indexes cannot be
        compared. The store's indexes are searched in one snapshot; a table's
        index in its database's, and groups of different files are not one moment.
        """
        return self._bridge.wait(self._it.search, text, among=bare(among))

    def drop_index(self, name: str) -> bool:
        """Drops an index and every document it holds, in the background; says whether there was one."""
        return self._bridge.wait(self._it.drop_index, name)

    def indexes(self) -> list[IndexInfo]:
        """Every index the store holds: its documents and vectors, when it was last opened, and a rebuild under way."""
        return self._bridge.wait(self._it.indexes)

    def tx[R](self, fn: Callable[[Tx], R]) -> R:
        """Runs fn as one transaction over the handles it takes in with ``tx.with_(handle)``, and gives what it returns.

        Reads go at once; writes commit together when fn returns, after a check
        that nothing it read has changed, and fn runs again a moment later when
        something did, so it does nothing else that must happen once. It raises
        ConflictError only once other writes came first for 30 seconds. It runs in the thread that calls this.
        """
        return self._bridge.wait(self._it.tx, self._bridge.here(fn, "Store.tx: its fn"))

    @overload
    def config[T](
        self,
        name: str,
        layers: Sequence[type[T] | Layer],
        *,
        validate: Callable[[T], object] | type | None = None,
        strict: bool = False,
    ) -> Config[T]: ...

    @overload
    def config(
        self,
        name: str,
        layers: Sequence[Any],
        *,
        validate: Callable[[Any], object] | type | None = None,
        strict: bool = False,
    ) -> Config[Any]: ...

    def config(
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

            config = store.config("app", [Settings, file("app.yaml"), env("APP", vars={"port": "PORT"})])

        It follows every change, whoever makes it, until the store closes; the
        same config opened again in the process shares its one stream.
        ``validate``, a function that raises or a pydantic model, checks the
        whole value at open and before a change is kept; ``strict`` refuses to
        open while a kept change no longer fits, rather than ignoring it.
        """
        return self._bridge.wrap(
            self._bridge.wait(
                self._it.config,
                name,
                layers,
                validate=self._bridge.here(validate, "Store.config: its validate"),
                strict=strict,
            )
        )

    def backup(
        self, path: str | os.PathLike[str], *, include: Sequence[str] = (), include_encryption_key: bool = False
    ) -> Backup:
        """A backup of every engine of the store as one zip, made while the store keeps working.

        It is written beside path and renamed once whole, so that a backup
        that fails leaves no zip. A file of the program's goes in only when
        ``include`` names it by its path in the store's directory, and the
        store's encryption key only with ``include_encryption_key``, the zip
        not being encrypted::

            backup = store.backup("backup-2026-10-13.zip", include=["secret.key"])
            if backup.key_left_out:
                print("keep encryption.key apart: the backup opens with it alone")
        """
        return self._bridge.wait(self._it.backup, path, include=include, include_encryption_key=include_encryption_key)

    def status(self) -> Status:
        """What the server this store reaches is: its version, protocol, engines and capability.

        A client newer than its server learns here what it may ask for; a call
        past it is UnimplementedError, naming the server's version.
        """
        return self._bridge.wait(self._it.status)

    def calls(self, *, trace_id: str) -> TraceCalls:
        """The calls made inside a trace, summed by what they are, of whichever process made them.

        Kept by a store opened with ``trace_calls``, for seven days. A trace
        nothing was kept of has a ``count`` of 0::

            seen = store.calls(trace_id=trace_id)
            print(seen.summary())
            # 51 calls, 14 ms
            #   ×50 sql.one app select title from pages where id = ?  (9 ms)
            #    ×1 sql.all app select id from pages  (1 ms)
        """
        return self._bridge.wait(self._it.calls, trace_id=trace_id)

    def close(self) -> None:
        """Stops every worker, each once its handlers under way have answered, then closes the connection.

        Before the connection closes it cancels every subscription, ``each``
        loop, tail and watch, whose loops end with ClosedError. A private
        child or the core in this process lets the directory go before this
        returns; the directory's sidecar goes once it has been idle.
        """
        return self._bridge.wait(self._it.close)

    def __enter__(self) -> Self:
        self._bridge.wait(self._it.__aenter__)
        return self

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        self._bridge.wait_for(lambda: self._it.__aexit__(kind, error, trace), stoppable=False)


def open(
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
    InUseError, naming that process. A Ctrl-C stops it at once and keeps no connection.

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
    return own().opened(
        _open,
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


@overload
def load_config[T](
    name: str,
    layers: Sequence[type[T] | Layer],
    *,
    validate: Callable[[T], object] | type | None = None,
    library: str | None = None,
) -> LoadedConfig[T]: ...


@overload
def load_config(
    name: str,
    layers: Sequence[Any],
    *,
    validate: Callable[[Any], object] | type | None = None,
    library: str | None = None,
) -> LoadedConfig[Any]: ...


def load_config(
    name: str,
    layers: Sequence[Any],
    *,
    validate: Callable[[Any], object] | type | None = None,
    library: str | None = None,
) -> LoadedConfig[Any]:
    """Reads a program's settings as ``store.config`` does, with no store.

    It needs no directory, writes nothing, and leaves nothing to close::

        config = tinystore.load_config("worker", [Settings, env("WORKER")])
        config.value.concurrency

    It reads its layers once, so a ``live`` setting is refused. ``validate``
    checks the whole value, as ``store.config``'s does. The core runs inside
    this process, as an ``embedded`` store's: from this platform's wheel, or
    the ``library`` given.
    """
    return own().wait(
        _load_config, name, layers, validate=own().here(validate, "load_config: its validate"), library=library
    )


def connect(
    url: str, *, token: str, tls: ssl.SSLContext | None = None, trace_calls: bool | TraceCallsOptions = False
) -> Store:
    """Connects to a remote server.

    ``tls://`` checks the server's certificate before the token leaves;
    ``tcp://`` sends the token in the clear, for a network its operator trusts.
    A Ctrl-C stops it as it stops ``open``.
    ``trace_calls`` keeps the calls of its traces, as ``open``'s does.
    """
    return own().opened(_connect, url, token=token, tls=tls, trace_calls=trace_calls)
