"""The application's own SQLite databases, sql/<name>.db, as docs/guides/sql/README.md has them.

Written by tools/write_sync.py from sql.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any, overload

from ..sql import Column, Condition, Done, History, Mark, Migrations, Sql, Statement, Unit, sql
from ..sql import Database as _Database
from ..sql import DatabaseReader as _DatabaseReader
from ..sql import Reading as _Reading
from ..sql import SqlTx as _SqlTx
from ..sql import Statements as _Statements
from ..sql import Writing as _Writing
from ._bridge import Block, Bridge, Handle, bare
from ._openers import Openers

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator, Mapping, Sequence
    from types import TracebackType
    from typing import Literal

    from .._handles import BoundStatement
    from .._time import Duration
    from ..blobs import Files as _Files
    from ..blobs import Slot as _Slot
    from ..channels import Channel as _Channel
    from ..jobs import Adding
    from ..jobs import Queue as _Queue
    from ..kv import Bucket as _Bucket
    from ..logs import Log as _Log
    from ..mirror import Mirror as _Mirror
    from ..once import Once as _Once
    from ..query import Table as _Table
    from ..query import VisibleTable as _VisibleTable
    from ..records import Appending
    from ..records import Events as _Events
    from ..search import Fields, Hybrid, KeyboardLayout, Vectors
    from ..undo import Preview, Undone
    from ._live import Live
    from .blobs import Files, Slot, TxSlot
    from .channels import Channel, TxChannel
    from .jobs import Queue, TxQueue
    from .kv import Bucket
    from .logs import Log, TableChanges, TxLog
    from .mirror import Mirror, TxMirror
    from .once import Once, TxOnce
    from .query import Table, VisibleTable
    from .records import Events, TxEvents
    from .search import TableIndex

__all__ = [
    "Column",
    "Condition",
    "Database",
    "DatabaseReader",
    "Done",
    "History",
    "Mark",
    "Migrations",
    "Reading",
    "Sql",
    "SqlTx",
    "Statement",
    "Statements",
    "TxBlock",
    "Unit",
    "Writing",
    "sql",
]


class Statements(Handle, of=_Statements):
    """What reads a statement's rows: a database, several read together, or a transaction."""

    @overload
    def all[T](self, of: type[T], statement: Statement, /, *values: Any) -> list[T]: ...

    @overload
    def all(self, statement: Statement, /, *values: Any) -> list[dict[str, Any]]: ...

    def all(self, first: Any, /, *rest: Any) -> list[Any]:
        """Every row a statement gives: ``db.all(Note, "select * from notes where author_id = ?", user_id)``."""
        return self._bridge.wait(self._it.all, first, *rest)

    @overload
    def one[T](self, of: type[T], statement: Statement, /, *values: Any) -> T | None: ...

    @overload
    def one(self, statement: Statement, /, *values: Any) -> dict[str, Any] | None: ...

    def one(self, first: Any, /, *rest: Any) -> Any:
        """The one row a statement gives, or None; two are InvalidError, and a write that gave them rolls back."""
        return self._bridge.wait(self._it.one, first, *rest)

    @overload
    def scalar[T](self, of: type[T], statement: Statement, /, *values: Any) -> T: ...

    @overload
    def scalar(self, statement: Statement, /, *values: Any) -> Any: ...

    def scalar(self, first: Any, /, *rest: Any) -> Any:
        """The one value of the one row a statement gives, as count(*) does; None as SQL answers it."""
        return self._bridge.wait(self._it.scalar, first, *rest)


class Reading(Statements, of=_Reading):
    """What a database and several read together read outside a transaction alone."""

    def describe(self, statement: Statement, /, *values: Any) -> list[Column]:
        """The columns a statement answers, in its order, whether or not it answers a row.

        The server compiles it and runs nothing: the values of its ``?``s are
        not read and may be left out. A statement that writes is InvalidError.

            columns = db.describe("select id, title from notes where author_id = ?")
            # [Column(name='id', type='TEXT', nullable=False, table='notes', column='id'), …]
        """
        return self._bridge.wait(self._it.describe, statement, *values)

    def columns(self, statement: Statement, /, *values: Any) -> dict[str, list[Any]]:
        """What ``all`` gives, by its columns: a list a column, by the column's name.

        For rows by the thousand, a chart's points: they come faster, and
        nobody turns rows into columns after.
        """
        return self._bridge.wait(self._it.columns, statement, *values)

    @overload
    def each[T](self, of: type[T], statement: Statement, /, *values: Any) -> Iterator[T]: ...

    @overload
    def each(self, statement: Statement, /, *values: Any) -> Iterator[dict[str, Any]]: ...

    def each(self, first: Any, /, *rest: Any) -> Iterator[Any]:
        """The rows a statement gives, one at a time as their parts arrive.

        An export holds a part, not every row, however many there are. The
        server reads them a part at a time from one snapshot, which lasts five
        seconds at most: a walk that takes longer fails ``limit``, and is read
        a page at a time with a table's ``list``, or ordered by its key with a
        table's ``each``, which reads on past it.
        """
        return self._bridge.walk(self._it.each(first, *rest), ahead=True)


class Writing(Statements, of=_Writing):
    """What a database and its transaction both write by: a statement, or a table's calls."""

    @overload
    def table[T](
        self,
        name: str,
        of: type[T],
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
    ) -> Table[T]: ...

    @overload
    def table[T, W](
        self,
        name: str,
        of: type[T],
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
        visible: Callable[[W], Condition],
    ) -> VisibleTable[T, W]: ...

    @overload
    def table(
        self,
        name: str,
        of: None = None,
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
    ) -> Table[dict[str, Any]]: ...

    @overload
    def table[W](
        self,
        name: str,
        of: None = None,
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
        visible: Callable[[W], Condition],
    ) -> VisibleTable[dict[str, Any], W]: ...

    def table(
        self,
        name: str,
        of: Any = None,
        *,
        deleted: str | Mark | None = None,
        version: str | None = None,
        history: History | None = None,
        visible: Callable[[Any], Condition] | None = None,
    ) -> Table[Any] | VisibleTable[Any, Any]:
        """A table of the database, typed where it opens: its rows' inserts and upserts, and queries.

        It costs nothing until its first call; open each once, in the module
        that owns it: ``notes = db.table("notes", Note)``. ``deleted`` and
        ``version`` name the columns that mark a deleted row and count a row's
        versions: ``db.table("tasks", Task, deleted="deleted_at", version="version")``.
        A delete marks with the store's clock, in milliseconds, or seconds
        with ``deleted=sql.Mark("deleted_at", unit="s")``. ``history`` keeps
        each row as it was before an edit of the handle changed it, in a table
        beside this one: ``history=sql.History("tasks_history", keep=50)``.

        ``visible`` is a rule of who sees which rows, a condition written for
        who asks. The table then reads and writes nothing until it is told who
        does, ``pages.for_(viewer)``, or that nobody in particular does,
        ``pages.unscoped()``: see ``VisibleTable``.
        """
        return self._bridge.wrap(
            self._it.table(name, of, deleted=deleted, version=version, history=history, visible=visible)
        )

    def exec(self, statement: Statement, /, *values: Any) -> Done:
        """Runs a write once it is durable; writes from many callers share a commit, each failing alone."""
        return self._bridge.wait(self._it.exec, statement, *values)


class Database(Reading, Writing, Openers, of=_Database):
    """An application's database: ``store.database("app", migrations=...)``.

    The verb says what comes back: all the rows, one or none, one value, or
    what a write changed. A write with ``returning`` goes through a read's
    verb and runs on the writer, its rows given once it is durable.
    """

    @property
    def name(self) -> str:
        return self._it.name

    def statement(self, statement: Statement, /, *values: Any) -> BoundStatement:
        """A statement bound to this database, for a stream's where: it keeps a key to its one column's values.

        Nothing runs until a query reads it, once as the query starts, on a reader of this file.

            teachers = db.statement("select id from teachers")
            events.count(since="1d", where={"userId": teachers})
        """
        return self._it.statement(statement, *values)

    def events(self, stream: str, *, keep: Duration | None = None) -> Events:
        """The store's stream of events, opened through this database.

        The same calls and reads as ``store.events(stream)`` gives, the stream
        in records.db where every stream lives. Its appends inside ``db.tx``,
        through ``tx.with_(audit)``, and in ``db.batch``, through
        ``audit.appending``, are kept in this database's file with the rows
        and reach the stream once they commit, before the call returns: an
        event exists exactly when the change it records does::

            audit = db.events("audit")
        """
        return self._bridge.wrap(self._it.events(stream, keep=keep))

    @overload
    def search_index[T](
        self,
        name: str,
        of: type[T],
        *,
        table: str,
        key: str | Sequence[str] | None = None,
        fields: Fields,
        filters: Sequence[str] = (),
        typo_tolerance: bool | None = None,
        layouts: Sequence[KeyboardLayout] = (),
        synonyms: Mapping[str, str] | None = None,
        vectors: Vectors | None = None,
        hybrid: Hybrid | None = None,
        rebuild: Literal["automatic", "manual"] | None = None,
    ) -> TableIndex[T]: ...

    @overload
    def search_index(
        self,
        name: str,
        of: None = None,
        *,
        table: str,
        key: str | Sequence[str] | None = None,
        fields: Fields,
        filters: Sequence[str] = (),
        typo_tolerance: bool | None = None,
        layouts: Sequence[KeyboardLayout] = (),
        synonyms: Mapping[str, str] | None = None,
        vectors: Vectors | None = None,
        hybrid: Hybrid | None = None,
        rebuild: Literal["automatic", "manual"] | None = None,
    ) -> TableIndex[dict[str, Any]]: ...

    def search_index(
        self,
        name: str,
        of: Any = None,
        *,
        table: str,
        key: str | Sequence[str] | None = None,
        fields: Fields,
        filters: Sequence[str] = (),
        typo_tolerance: bool | None = None,
        layouts: Sequence[KeyboardLayout] = (),
        synonyms: Mapping[str, str] | None = None,
        vectors: Vectors | None = None,
        hybrid: Hybrid | None = None,
        rebuild: Literal["automatic", "manual"] | None = None,
    ) -> TableIndex[Any]:
        """An index of a table of this database, kept in its file: its rows found again by their words or vectors.

        Each hit's value is its row as ``all`` reads it. The table owns the
        rows and the index follows them: every change of a row, by any
        statement, trigger or migration, reaches it in the commit that makes
        it, and one by a process beside the store within a second::

            articles = db.search_index("articles_search", Article, table="articles", fields={"title": 2, "body": 1})
        """
        return self._bridge.wrap(
            self._it.search_index(
                name,
                of,
                table=table,
                key=key,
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

    def drop_search_index(self, name: str) -> bool:
        """Drops a table's index this database keeps, its triggers off the table; says whether there was one."""
        return self._bridge.wait(self._it.drop_search_index, name)

    @overload
    def live[T](self, of: type[T], statement: Statement, /, *values: Any) -> Live[T]: ...

    @overload
    def live(self, statement: Statement, /, *values: Any) -> Live[dict[str, Any]]: ...

    def live(self, first: Any, /, *rest: Any) -> Live[Any]:
        """A query whose answer can be asked about later: its ``read`` gives the rows with a tag.

        ``is_current`` says whether a tag's answer stands, and ``changes``
        waits for what changes of it, whoever wrote.

            tree = db.live(Page, "select id, title from pages where space = ? order by id", space)
            seen = tree.read()
        """
        return self._bridge.wrap(self._it.live(first, *rest))

    @overload
    def log[T](self, name: str, of: type[T], *, keep: Duration | None = None) -> Log[T]: ...

    @overload
    def log(self, name: str, of: None = None, *, keep: Duration | None = None) -> Log[Any]: ...

    def log(self, name: str, of: Any = None, *, keep: Duration | None = None) -> Log[Any]:
        """A log of values by key kept in this database's file.

        Entries are appended and never changed, each key numbers its own 1, 2,
        3 … with no hole, and a reader follows one from any number on. Inside
        ``db.tx`` an append commits with the rows, through
        ``tx.with_(edits)``. A value is kept as JSON, and bytes as they are.
        ``keep`` is how long the log keeps an entry, for ever until an open
        says::

            edits = db.log("edits", Edit, keep="30d")
            seq = edits.append(page_id, edit)
            for e in edits.tail(page_id, after=seq):
                show(e)
        """
        return self._bridge.wrap(self._it.log(name, of, keep=keep))

    def drop_log(self, name: str) -> bool:
        """Drops the log ``name`` with every entry of it; says whether there was one."""
        return self._bridge.wait(self._it.drop_log, name)

    def changes(self, table: str, *, keep: Duration | None = None) -> TableChanges:
        """Every row written of a table from the first read of this on, kept.

        What happened to it and its primary key, in the order of the commits,
        by any statement, batch, trigger, cascade or process. It puts three
        triggers on the table, which stay until ``drop_changes``::

            orders = db.changes("orders", keep="7d")
            for change in orders.tail(after=cursor):
                ...  # change.seq, change.op, change.key
        """
        return self._bridge.wrap(self._it.changes(table, keep=keep))

    def drop_changes(self, table: str) -> bool:
        """Takes the triggers of ``changes`` off a table and forgets its changes; says whether there were any."""
        return self._bridge.wait(self._it.drop_changes, table)

    @overload
    def mirror[T](
        self,
        table: str,
        of: type[T],
        *,
        key: Sequence[str],
        gone: str | Mark | None = None,
        change_on: Sequence[str] | None = None,
    ) -> Mirror[T]: ...

    @overload
    def mirror(
        self,
        table: str,
        of: None = None,
        *,
        key: Sequence[str],
        gone: str | Mark | None = None,
        change_on: Sequence[str] | None = None,
    ) -> Mirror[dict[str, Any]]: ...

    def mirror(
        self,
        table: str,
        of: Any = None,
        *,
        key: Sequence[str],
        gone: str | Mark | None = None,
        change_on: Sequence[str] | None = None,
    ) -> Mirror[Any]:
        """A table that mirrors another system: its ``replace`` and ``upsert`` answer what was added, changed and gone.

        ``key`` names a row at the source, and a unique index or the table's
        primary key covers it; ``gone`` marks what the source dropped with the
        store's clock instead of deleting it, in unix milliseconds or seconds
        with ``sql.Mark("gone_at", unit="s")``; ``change_on`` names the columns
        whose change makes a row changed, every column the rows carry but the
        key's when not given.

            works = db.mirror("works", Work, key=["course_id", "id"], gone=sql.Mark("gone_at", unit="s"))
        """
        return self._bridge.wrap(self._it.mirror(table, of, key=key, gone=gone, change_on=change_on))

    def batch(self, writes: Sequence[Sql | Adding | Appending]) -> list[Done]:
        """Writes known before they run, written as one: all of them or none, in a shared commit.

        A write is a statement, a job's add of a queue opened from the
        database, ``queue.adding``, which commits with the rows and changed 1
        job, or 0 when its id was taken, or an event's append of a stream
        opened from it, ``audit.appending``, which reaches the stream before
        the batch returns. The answer says what each did, in their order.

            db.batch([sql("update notes set body = ? where id = ?", body, id), indexing.adding(Index(id))])
        """
        return self._bridge.wait(self._it.batch, writes)

    @overload
    def tx(self) -> TxBlock: ...
    @overload
    def tx[R](self, fn: Callable[[SqlTx], R]) -> R: ...
    def tx(self, fn: Callable[[SqlTx], Any] | None = None) -> Any:
        """A transaction that holds the writer, for writes that depend on what its reads found::

            with db.tx() as tx:
                left = tx.scalar(int, "select count from stock where sku = ?", sku)
                tx.exec("update stock set count = ? where sku = ?", left - 1, sku)

        The block's end commits, and an exception rolls back. It lasts five
        seconds at most, past which the store rolls it back; inside it, call
        nothing that waits on the world. Given a function, it runs that in the
        transaction and gives what it returns.
        """
        if fn is None:
            return TxBlock(self._bridge, self._it)
        return self._bridge.wait(self._it.tx, self._bridge.here(fn, "Database.tx: its function"))

    def preview[R](self, fn: Callable[[SqlTx], R]) -> Preview[R]:
        """Runs fn as a transaction, says every row it changed, by whatever statement, and rolls it back.

        What a large update or an import would do, before anybody lets it.
        Messages, jobs and events of handles in it never leave. What a virtual
        table keeps, and a change of the schema, run and are not among the
        changes::

            preview = db.preview(lambda tx: tx.exec("update tasks set status = 'done' where list = ?", 4))
            # preview.changes[0]: RowChange("tasks", 3, "update", {"status": "open"}, {"status": "done"})
        """
        return self._bridge.wait(self._it.preview, self._bridge.here(fn, "Database.preview: its fn"))

    def undo(self, undo: str, *, if_unchanged: bool = False) -> Undone:
        """Takes back what the transaction that gave ``undo`` changed, and only that, in a transaction of its own.

        A column goes back if it still holds what the transaction left there, a
        row it inserted goes if nobody touched it, and one it deleted comes
        back. What others changed since stays, and ``skipped`` says which::

            back = db.undo(undo)
            # Undone(undone=11, skipped=[Skipped("tasks", 3, ["status"])], redo="9f86…")

        ``if_unchanged`` takes back all of it or none: ConflictError, and
        nothing changed, when anything was changed since. A second undo of one
        id changes nothing and has no ``redo``; an id whose time ran out is
        NotFoundError.
        """
        return self._bridge.wait(self._it.undo, undo, if_unchanged=if_unchanged)

    def fork(self, name: str, *, ttl: Duration | None = None, backup: bool = False, run_jobs: bool = False) -> Database:
        """Copies this database whole, as it stands at one moment, and opens the copy under ``name``.

        A name the store holds is ConflictError. It is for trying something on
        real data and throwing it away: what is written to either after that,
        the other does not see::

            trial = db.fork("app-trial", ttl="2h")
            trial.exec("delete from orders where paid = 0")
            trial.drop()

        It is a full copy, made while the database is read and written as
        before: at once on a disk that shares blocks between files, and else
        as long as writing the database once takes. All that lives in the file comes along, its buckets, answers
        of ``once``, files, logs and tables' indexes. There is no merge: to
        keep what was tried, run the same statements on the database.

        ``ttl`` is how long the fork is kept: once it is over the store
        removes it within a minute, in use or not; without it the fork stays
        until ``drop``. Backups take it only with ``backup=True``. Its queues'
        workers take no job unless ``run_jobs=True``: the jobs were copied,
        and run in the database they were added to as well. After a restart
        it is ``store.database(name, backup=False)``.
        """
        return self._bridge.wrap(self._bridge.wait(self._it.fork, name, ttl=ttl, backup=backup, run_jobs=run_jobs))

    def drop(self) -> None:
        """Removes this fork at once, its files with it.

        Every handle of it is ClosedError from then on, and the database it
        was made of is as it was. A database that is no fork is InvalidError,
        and stays.
        """
        return self._bridge.wait(self._it.drop)


class SqlTx(Writing, of=_SqlTx):
    """A database's transaction, from ``db.tx``.

    Its reads see its writes, and a call that fails leaves it as it was
    before the call. Its calls go one at a time, in order.
    """

    @overload
    def with_[T](self, handle: Bucket[T] | _Bucket[T]) -> Bucket[T]: ...

    @overload
    def with_[T](self, handle: Once[T] | _Once[T]) -> TxOnce[T]: ...

    @overload
    def with_[T](self, handle: Queue[T] | _Queue[T]) -> TxQueue[T]: ...

    @overload
    def with_[T](self, handle: Channel[T] | _Channel[T]) -> TxChannel[T]: ...

    @overload
    def with_(self, handle: Files | _Files) -> Files: ...

    @overload
    def with_(self, handle: Slot | _Slot) -> TxSlot: ...

    @overload
    def with_(self, handle: Events | _Events) -> TxEvents: ...

    @overload
    def with_[T](self, handle: Log[T] | _Log[T]) -> TxLog[T]: ...

    @overload
    def with_[T](self, handle: Mirror[T] | _Mirror[T]) -> TxMirror[T]: ...

    @overload
    def with_[T](self, handle: Table[T] | _Table[T]) -> Table[T]: ...

    @overload
    def with_[T, W](self, handle: VisibleTable[T, W] | _VisibleTable[T, W]) -> VisibleTable[T, W]: ...

    def with_(
        self,
        handle: Bucket[Any]
        | Once[Any]
        | Queue[Any]
        | Channel[Any]
        | Files
        | Slot
        | Events
        | Log[Any]
        | Mirror[Any]
        | Table[Any]
        | VisibleTable[Any, Any]
        | _Bucket[Any]
        | _Once[Any]
        | _Queue[Any]
        | _Channel[Any]
        | _Files
        | _Slot
        | _Events
        | _Log[Any]
        | _Mirror[Any]
        | _Table[Any]
        | _VisibleTable[Any, Any],
    ) -> (
        Bucket[Any]
        | TxOnce[Any]
        | TxQueue[Any]
        | TxChannel[Any]
        | Files
        | TxSlot
        | TxEvents
        | TxLog[Any]
        | TxMirror[Any]
        | Table[Any]
        | VisibleTable[Any, Any]
    ):
        """A handle opened from this database, or a channel, inside the transaction.

        It takes a bucket, once's answers, a queue, files, a slot, events, a
        log, a mirror or a table. A table comes with all it was opened with, its
        deleted column and its rule among them, which ``tx.table`` would have
        to be told again.

        What it writes commits with the rows or not at all, and what it reads
        sees what the transaction wrote; a message is handed over at the
        commit, and an event reaches its stream then.
        """
        return self._bridge.wrap(self._it.with_(bare(handle)))

    def undoable(self, keep: Duration) -> str:
        """Has everything the transaction changes from here on be taken back for as long as ``keep`` says.

        The id it gives is what ``db.undo`` takes. Every statement is seen, a
        batch's, a trigger's and a cascade's among them, in every table of
        rows. Asked twice in a transaction, it gives the same id, kept for the
        longer of the two::

            def finish(tx: tinystore.SqlTx) -> str:
                undo = tx.undoable("1h")
                tx.exec("update tasks set status = 'done' where list = ?", 4)
                return undo
        """
        return self._bridge.wait(self._it.undoable, keep)

    def expect_same(self, tree: Live[Any], tag: str) -> None:
        """Fails ConflictError when a live query's answer is another now than the one ``tag`` is of.

        The tag is one a read or a change of it gave, or one a browser sent
        back. The query runs again here, where nothing can change it before
        the commit, and sees what the transaction wrote so far. Raised out of
        the function, it rolls the transaction back::

            def remove(tx: tinystore.SqlTx) -> None:
                tx.expect_same(tree, tag)
                tx.exec("delete from pages where id = ?", id)
        """
        return self._bridge.wait(self._it.expect_same, bare(tree), tag)


class DatabaseReader(Reading, of=_DatabaseReader):
    """Several databases read by one statement, from ``store.reader``: each by its name as SQL's schema.

    It only reads: a write goes through a database of its own.
    """


class TxBlock:
    """A database's transaction for the block of a ``with``, from ``db.tx()``: its end commits."""

    def __init__(self, bridge: Bridge, database: _Database) -> None:
        self._bridge = bridge
        self._database = database
        self._block: Block[_SqlTx] | None = None

    def __enter__(self) -> SqlTx:
        begun = self._database._transaction()  # pyright: ignore[reportPrivateUsage]
        self._block = Block(self._bridge, begun)
        return self._bridge.wrap(self._block.enter())

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        assert self._block is not None
        self._block.leave(kind, error, trace)
