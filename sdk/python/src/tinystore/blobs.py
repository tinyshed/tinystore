"""The application's files, as docs/blobs/README.md has them.

Files by path in named sets, written whole and replaced whole. A file's bytes
go in pieces within the credit of the side that takes them, and a whole read
fails CorruptError before its last piece when its bytes changed::

    avatars = store.files("avatars")
    info = await avatars.put(f"{user.id}.png", png, content_type="image/png")
    avatar = await avatars.get(f"{user.id}.png")
    data = await avatar.read() if avatar else None
"""

from __future__ import annotations

import asyncio
import contextlib
import copy
import inspect
import io
import json
import re
from dataclasses import dataclass, field
from datetime import UTC, datetime
from functools import partial
from typing import TYPE_CHECKING, Any, Literal, Protocol, Self, cast

from ._builds import in_background
from ._connection import check_name, piece_of
from ._handles import Place, TakenIn, handle_on, via_link
from ._input import NO_INPUT, input_json
from ._page import Page, page_of
from ._session import ConnectionLostError, Stream
from ._time import Duration, date_of, moment, ms, spelled, unix_ms
from ._unawaited import noted
from ._wire.protocol import (
    BlobsAt,
    BlobsClaim,
    BlobsDelete,
    BlobsExpire,
    BlobsFilled,
    BlobsFolder,
    BlobsFound,
    BlobsGot,
    BlobsHead,
    BlobsInfo,
    BlobsLink,
    BlobsLinked,
    BlobsList,
    BlobsMove,
    BlobsOpen,
    BlobsPage,
    BlobsPiece,
    BlobsRead,
    BlobsReserve,
    BlobsSetMaxSize,
    BlobsSlot,
    BlobsSlotAt,
    BlobsSlotFound,
    BlobsTrim,
    BlobsTrimmed,
    BlobsUsage,
    BlobsWrite,
    BlobsWritten,
    methods,
)
from .errors import CallCancelledError, ClosedError, InvalidError, TinystoreError, mistake

if TYPE_CHECKING:
    import os
    from collections.abc import AsyncIterable, AsyncIterator, Awaitable, Callable, Iterable, Mapping
    from types import TracebackType

    from ._connection import Connection, Idempotence, Link
    from ._handles import Home, Opener, Via

Size = int | str
"""A size: bytes, or text in binary units, "64KiB" or "2GiB"; "2GB" is refused, being 10⁹ to some and 2³⁰ to others."""


class _Readable(Protocol):
    def read(self, size: int = -1, /) -> bytes: ...


type _Handed = tuple[Stream, Connection, StoredFile | None]
"""A run the core handed over: its stream, its connection, and the old file its caller gets at once."""

type Body = bytes | bytearray | memoryview | str | _Readable | AsyncIterable[bytes] | Iterable[bytes]
"""What a write takes: bytes, text as UTF-8, a file object opened for bytes, or an iterator of bytes, async or plain."""


@dataclass(frozen=True, slots=True)
class FileInfo:
    """What a file carries: what serving it needs."""

    path: str
    """its path within the folder it was asked from"""
    size: int
    etag: str
    """the SHA-256 of its bytes in hex, quoted, as an HTTP ETag is"""
    content_type: str
    last_modified: datetime
    expires: datetime | None
    """None for a file that does not expire"""
    meta: dict[str, str] = field(default_factory=dict[str, str])


@dataclass(frozen=True, slots=True)
class Fill:
    """What a get_or_create's function gives: the file's bytes, or a file of this machine to read them from.

    Its content_type and meta take the place of the call's::

        Fill(pdf, content_type="application/pdf")
        Fill(path="/tmp/7f3a.pdf")  # streamed, never whole in memory
    """

    data: Body | None = None
    """bytes, text as UTF-8, a file object opened for bytes, or an iterator of bytes, async or plain"""
    path: str | os.PathLike[str] | None = field(default=None, kw_only=True)
    content_type: str | None = field(default=None, kw_only=True)
    meta: Mapping[str, str] | None = field(default=None, kw_only=True)
    cache: bool = field(default=True, kw_only=True)
    """False gives the file to this call and to those that waited for it, and writes it nowhere: an older file at the
    path stays, and the next call runs its function again. For a stand-in made while what makes the real one is
    down. It travels whole, so it is held in memory here and in the store."""

    def __post_init__(self) -> None:
        if (self.data is None) == (self.path is None):
            raise InvalidError("a Fill takes its bytes or a file's path, one of the two")


@dataclass(frozen=True, slots=True)
class Usage:
    """The files of a folder and their bytes, as it is now, and the set's ceiling and what it evicted."""

    count: int
    size: int
    max_size: int | None = None
    """the set's ceiling, None when it keeps none"""
    evictions: int = 0
    """the files the ceiling removed since the store opened"""
    reserved: int = 0
    """the bytes slots hold for files to come, which count toward the ceilings beside size"""


@dataclass(frozen=True, slots=True)
class Trim:
    """What a trim removed: its files, and their sizes as usage counts them."""

    evictions: int
    freed: int


type WhenFull = Literal["evict", "refuse"]
"""What a write past a set's max_size does: "evict", the default, or "refuse", a LimitError that removes nothing."""


@dataclass(frozen=True, slots=True, kw_only=True)
class Builds:
    """The bound of a set's builds, the functions its get_or_creates run, every program's counted::

    store.files("pdfs", builds=tinystore.Builds(concurrency=2, max_waiting=20))
    """

    concurrency: int
    """how many run at once, one at least"""
    max_waiting: int | None = None
    """how many more builds wait for their turn, not how many callers of one file: those join its build. A call that
    needs one more build is LimitError at once. Any number when None."""


@dataclass(frozen=True, slots=True, kw_only=True)
class S3:
    """A bucket of S3, or of a service that speaks as it does: R2, Yandex Object Storage, MinIO.

    A set of files opened with one keeps its bytes there, their rows in the
    store as ever. The set remembers which bucket and never its keys, which
    no repr shows::

        tinystore.S3(
            endpoint="https://storage.yandexcloud.net",
            region="ru-central1",
            bucket="app",
            prefix="prod/",
            access_key=os.environ["S3_ACCESS_KEY"],
            secret_key=os.environ["S3_SECRET_KEY"],
        )
    """

    endpoint: str
    """the service's address without the bucket in it, https://s3.eu-west-1.amazonaws.com"""
    bucket: str
    addressing: Literal["path", "virtual"] = "path"
    """where requests and links name the bucket: "path" is https://host/bucket/key, and "virtual" is
    https://bucket.host/key, which some services ask for before a browser may use a link. The same bucket either way, so
    a set may change it."""
    region: str = ""
    """the region requests are signed for: us-east-1 when empty"""
    prefix: str = ""
    """what every object's key starts with, prod/, so that several stores share a bucket"""
    access_key: str = field(repr=False)
    secret_key: str = field(repr=False)
    keep: Duration | None = None
    """how long an object stays once no file names it, for the backups that do: 7 days when None"""
    adopt: bool = False
    """takes the prefix over from the store that wrote it first, for one restored in its place"""


@dataclass(frozen=True, slots=True)
class FilesOptions:
    """How a set of files opens: its files' terms and bounds, and the ceiling of them all."""

    ttl: Duration | None = None
    idle: Duration | None = None
    max_file_size: Size | None = None
    max_size: Size | None = None
    when_full: WhenFull | None = None
    max_folder_size: Size | None = None
    """the most each folder directly in the set may hold, its files and its slots together"""
    builds: Builds | None = None
    """how many get_or_creates of the set run their function at once"""
    s3: S3 | None = None
    """the bucket the files' bytes lie in; the store's disk when None"""


_BUILD_TIMEOUT = 600_000
"""How long a call holds its path while its function runs, unless its timeout says, in milliseconds."""

_BINARY = {"KiB": 1 << 10, "MiB": 1 << 20, "GiB": 1 << 30, "TiB": 1 << 40}
_SIZE = re.compile(r"(\d+(?:\.\d+)?)(KiB|MiB|GiB|TiB)")


def bytes_of(size: Size) -> int:
    """A size's bytes. "2GB" is refused: it is 10⁹ bytes to some and 2³⁰ to others."""
    if isinstance(size, bool) or not isinstance(size, int | str):  # pyright: ignore[reportUnnecessaryIsInstance]
        raise InvalidError(f"a size of {size!r}")
    if isinstance(size, int):
        if size < 0:
            raise InvalidError(f"a size of {size} bytes")
        return size
    parts = _SIZE.fullmatch(size.strip())
    if parts is None:
        raise InvalidError(f"the size {size!r}; write it in bytes, or as 64KiB, 10MiB, 2GiB or 1TiB")
    return int(float(parts[1]) * _BINARY[parts[2]])


def info_of(info: dict[str, Any]) -> FileInfo:
    return FileInfo(
        path=info.get("path", ""),
        size=info.get("size", 0),
        etag=info.get("etag", ""),
        content_type=info.get("content_type", ""),
        last_modified=moment(info.get("last_modified", 0)),
        expires=date_of(info.get("expires")),
        meta=dict(info.get("meta", {})),
    )


def _written_of(body: bytes) -> FileInfo | None:
    info = BlobsWritten.decode(body).get("info")
    return None if info is None else info_of(info)


def segment_of(segment: str | int) -> str:
    """A folder's segment as text, an integer its decimal spelling; the store refuses one that is not a segment."""
    if isinstance(segment, bool) or not isinstance(segment, int | str):  # pyright: ignore[reportUnnecessaryIsInstance]
        raise InvalidError(f"the folder segment {segment!r}: a segment is text or an integer")
    return str(segment)


def open_files(link: Link, name: str, options: FilesOptions) -> Files:
    """Files as ``store.files`` opens them."""
    body = files_open(name, options)
    if options.s3 is None:
        return Files(link, name, body, ())

    async def make(_: Connection) -> bytes:
        return body

    # a function's repr shows none of the bucket's keys, which the open's bytes hold
    return Files(link, name, make, ())


def files_open(name: str, options: FilesOptions, database: int | None = None) -> bytes:
    """The open of a set of files, kept in the database of the handle ``database`` when it is given."""
    check_name(name, "files")
    if options.ttl is not None and options.idle is not None:
        raise InvalidError(f"files {name}: ttl and idle are one or the other")
    if options.when_full not in (None, "evict", "refuse"):
        raise InvalidError(f"files {name}: when_full {options.when_full!r}: evict or refuse")
    return BlobsOpen.encode(
        name=name,
        ttl=None if options.ttl is None else ms(options.ttl, f"files {name}: ttl"),
        max_file_size=None if options.max_file_size is None else bytes_of(options.max_file_size),
        database=database,
        idle=None if options.idle is None else ms(options.idle, f"files {name}: idle"),
        max_size=None if options.max_size is None else bytes_of(options.max_size),
        when_full=options.when_full,
        max_folder_size=None if options.max_folder_size is None else bytes_of(options.max_folder_size),
        builds=None
        if options.builds is None
        else {"concurrency": options.builds.concurrency, "max_waiting": options.builds.max_waiting},
        s3=None if options.s3 is None else _bucket_of(options.s3, name),
    )


def _bucket_of(s3: S3, name: str) -> dict[str, Any]:
    """A bucket as the open of the set ``name`` carries it."""
    return {
        "endpoint": s3.endpoint,
        "bucket": s3.bucket,
        # a server before this option takes the default alone, which needs no word
        "addressing": None if s3.addressing == "path" else s3.addressing,
        "region": s3.region,
        "prefix": s3.prefix,
        "access_key": s3.access_key,
        "secret_key": s3.secret_key,
        "keep": None if s3.keep is None else ms(s3.keep, f"files {name}: a bucket's keep"),
        "adopt": s3.adopt,
    }


@noted
class FileReads:
    """What a set of files and a directory are both read by, each path within the folder they are on."""

    def __init__(
        self, link: Link, name: str, open_method: int, opener: Opener, folder: tuple[str, ...], via: Via
    ) -> None:
        self.name = name
        self._link = link
        self._open_method = open_method
        self._opener = opener
        self._folder = folder
        self._via = via

    def folder(self, *segments: str | int) -> Self:
        """The folder of these segments, one each: ``folder("users", 42)`` is users/42, never users/420."""
        inner = copy.copy(self)
        inner._folder = (*self._folder, *(segment_of(s) for s in segments))
        return inner

    async def get(self, path: str) -> StoredFile | None:
        """What the file carries, and its bytes; None when the path holds none.

        A file up to about a megabyte comes with them, and a larger one's are
        read when they are read, on its ETag, as S3's GET with If-Match reads
        them. A directory's file is as a scan listed it and as the disk holds
        it now, None when no scan listed it or it is gone; a read of one that
        moved since is ConflictError, but in a growing directory, which reads
        up to the size now.
        """
        answer = await self._call("blobs.get", lambda h: BlobsAt.encode(handle=h, folder=list(self._folder), path=path))
        return self._stored(path, BlobsGot.decode(answer))

    def _stored(self, path: str, got: dict[str, Any]) -> StoredFile | None:
        """The file a get's answer carries, or a getOrCreate's, which numbers its info and bytes the same."""
        found = got.get("info")
        if found is None:
            return None
        info = info_of(found)
        whole: bytes | None = got.get("bytes", b"")
        if whole is not None and len(whole) != info.size:
            whole = None
        return StoredFile(
            info,
            whole,
            lambda offset, length: self._read(path, info.etag, offset, length),
            stale=bool(got.get("stale")),
        )

    async def head(self, path: str) -> FileInfo | None:
        """What the file carries and none of its bytes; None when the path holds none.

        A directory answers what its last scan wrote down, and reads no disk.
        """
        answer = await self._call(
            "blobs.head", lambda h: BlobsAt.encode(handle=h, folder=list(self._folder), path=path)
        )
        found = BlobsHead.decode(answer).get("info")
        return None if found is None else info_of(found)

    async def list(self, *, prefix: str = "", after: str | None = None, limit: int | None = None) -> Page[FileInfo]:
        """A page of the files in the folder and in the folders in it, in the byte order of their paths."""
        answer = await self._call(
            "blobs.list",
            lambda h: BlobsList.encode(handle=h, folder=list(self._folder), prefix=prefix, after=after, limit=limit),
        )
        page = BlobsPage.decode(answer)
        return page_of("FilePage", [info_of(each) for each in page.get("files", [])], page.get("next"))

    async def usage(self) -> Usage:
        """The files in the folder and their bytes, as it is now, with a set's ceiling and its evictions.

        It renews nothing. A directory's are those its last scan listed.
        """
        answer = await self._call("blobs.usage", lambda h: BlobsFolder.encode(handle=h, folder=list(self._folder)))
        usage = BlobsUsage.decode(answer)
        return Usage(
            usage.get("count", 0),
            usage.get("size", 0),
            usage.get("max_size"),
            usage.get("evictions", 0),
            usage.get("reserved", 0),
        )

    async def _handle(self, connection: Connection) -> int:
        return await handle_on(connection, self._open_method, self._opener)

    async def _call(self, method: str, body: Callable[[int], bytes], idempotence: Idempotence = "read") -> bytes:
        return await self._via.call(self._open_method, self._opener, methods[method], body, idempotence)

    def _read(self, path: str, if_match: str, offset: int | None, length: int | None) -> AsyncIterator[bytes]:
        """A file's bytes on the ETag a get gave, as read_stream reads them."""
        at = ReadAt(self._folder, path, if_match, offset, length)
        return read_stream(self._link, self._handle, at)


@noted
class Files(FileReads, TakenIn):
    """A named set of files by path, or a folder of it, whose calls are the folder's.

    A path in a folder is the folder's segments and then its own. Files come
    from ``store.files`` and ``db.files``; inside a database's transaction,
    from ``tx.with_(files)``, whose writes go through the transaction.
    """

    def __init__(
        self,
        link: Link,
        name: str,
        opener: Opener,
        folder: tuple[str, ...],
        home: Home | None = None,
        via: Via | None = None,
    ) -> None:
        reached = via or (home.via(f"files {name}") if home is not None else via_link(link))
        super().__init__(link, name, methods["blobs.open"], opener, folder, reached)
        self._home = home
        """the database whose file keeps the files; the store's own when None"""
        self._in_tx = via is not None

    def _place(self) -> Place:
        return Place(self._link, self._home, self._opener, f"files {self.name}")

    def _inside(self, via: Via) -> Files:
        return Files(self._link, self.name, self._opener, self._folder, self._home, via)

    def _outside(self, what: str) -> None:
        """Refuses what streams a file's bytes inside a transaction, which takes a put's bytes whole."""
        if self._in_tx:
            raise mistake("tx/streams-inside", f"files {self.name}: {what} inside a transaction")

    async def put(
        self,
        path: str,
        body: Body,
        *,
        content_type: str | None = None,
        meta: dict[str, str] | None = None,
        ttl: Duration | None = None,
        if_match: str | None = None,
        size: int | None = None,
    ) -> FileInfo:
        """Writes the file whole and replaces whatever the path held.

        It returns once the file is on disk as the store's durability says.
        Nobody sees half of it, while it is written or after a crash.
        """
        written = await self._write(path, body, self._fields(path, content_type, meta, ttl, if_match, size), False)
        assert written is not None
        return written

    async def create(
        self,
        path: str,
        body: Body,
        *,
        content_type: str | None = None,
        meta: dict[str, str] | None = None,
        ttl: Duration | None = None,
        size: int | None = None,
    ) -> bool:
        """Writes the file only where the path holds none, and says whether it did."""
        fields = self._fields(path, content_type, meta, ttl, None, size)
        return await self._write(path, body, fields, True) is not None

    async def get_or_create(
        self,
        path: str,
        fn: Callable[[], Fill | Awaitable[Fill]],
        *,
        content_type: str | None = None,
        meta: dict[str, str] | None = None,
        ttl: Duration | None = None,
        timeout: Duration | None = None,
        input: Any = NO_INPUT,
        serve_stale: bool = False,
        backoff: Duration | None = None,
    ) -> StoredFile:
        """The file at the path, or, on a miss, the one fn makes, written once while every other call waits.

        While one call runs fn, every other get_or_create of the path, in
        this process or another, waits for it and gets the file it wrote.
        The call holds the path while fn runs, up to timeout, 10 minutes
        unless given; what fn gives lands only while it still does. A put of
        the path meanwhile wins, and the calls get the put's file, unless
        they have an input, which it is not known to be made from; a delete
        drops what fn gave, and one of the calls runs it again, so fn may run
        more than once. An async fn is cancelled once its timeout is over, the
        store closes or the caller's task is cancelled; past the timeout this
        raises CallCancelledError, and the calls that waited ask again. A
        plain fn runs to its end. An exception of fn is raised here, and every call
        that waited for that run gets a ConflictError with its text, or the
        store's own error as it is; the next call runs fn again::

            page = await pages.get_or_create(f"{hash}.pdf", lambda: Fill(convert(doc), content_type="application/pdf"))

        ``input`` is what the file is made from: its source, its style, the
        version of the code that makes it. A digest of its JSON is kept beside
        the file, and a call with another input makes the file again, as it
        does over one put by hand or made without an input.
        ``serve_stale`` gives the file made from another input at once, its
        ``stale`` True, while one call's fn makes the new one in the
        background. ``backoff`` is how long after a failure of fn its
        input is not built again: until then its calls fail with the kept
        error and run nothing::

            pdf = await pdfs.get_or_create(
                "book/42.pdf", build, input=[pages, style, 30], serve_stale=True, backoff="10m"
            )
        """
        self._outside("a getOrCreate")
        what = f"files {self.name}: {path!r}"
        holds = None if timeout is None else ms(timeout, f"{what}: a getOrCreate's timeout")
        asked = {
            "timeout": holds,
            "input": input_json(input, what),
            "serve_stale": serve_stale,
            "backoff": None if backoff is None else ms(backoff, f"{what}: a getOrCreate's backoff"),
        }
        given = (content_type, meta, ttl)
        build = partial(self._made, what, fn, _BUILD_TIMEOUT if holds is None else holds)
        while True:
            claimed = await self._claim(path, asked)
            if isinstance(claimed, StoredFile):
                return claimed
            stream, connection, old = claimed
            if old is not None:
                in_background(self._link, stream, partial(self._run, stream, connection, path, build, given))
                return old
            try:
                landed = await self._run(stream, connection, path, build, given)
            except ConnectionLostError:
                # the run went with the connection: it is asked for again on the next
                continue
            if isinstance(landed, StoredFile):
                return landed
            if landed:
                found = await self.get(path)
                if found is not None:
                    return found

    async def _claim(self, path: str, asked: dict[str, Any]) -> StoredFile | _Handed:
        """The file at the path, or the run the core handed over and the connection it holds its path on."""

        async def attempt(connection: Connection) -> StoredFile | _Handed:
            handle = await self._handle(connection)
            claim = BlobsClaim.encode(asked, handle=handle, folder=list(self._folder), path=path)
            stream = await connection.session.open(methods["blobs.getOrCreate"], claim, False)
            try:
                first = await stream.next()
                answer = BlobsFilled.decode(first.body)
                found = self._stored(path, answer)
                if not first.end:
                    return stream, connection, found if answer.get("refresh") else None
                if found is None:
                    raise InvalidError(f"files {self.name}: {path!r}: a getOrCreate ended without its file")
                return found
            except BaseException:
                stream.cancel()
                raise

        return await self._link.run("read", attempt)

    async def _run(
        self,
        stream: Stream,
        connection: Connection,
        path: str,
        build: Callable[[Stream], Awaitable[Fill]],
        given: tuple[str | None, dict[str, str] | None, Duration | None],
    ) -> bool | StoredFile:
        """Builds for the run handed over, writes what it gave on the run's connection, and ends the run.

        It says whether the write landed, which one the run no longer held its
        path for does not; or gives the file fn said not to keep.
        """
        content_type, meta, ttl = given
        try:
            fill = await build(stream)
            if not isinstance(fill, Fill):  # pyright: ignore[reportUnnecessaryIsInstance]
                raise InvalidError(f"files {self.name}: {path!r}: a getOrCreate's function gives a Fill")
            fields = self._fields(
                path,
                fill.content_type or content_type,
                dict(fill.meta) if fill.meta is not None else meta,
                ttl,
                None,
                None,
            )
            unkept = None if fill.cache else await self._give(connection, stream.id, fields, fill)
            written = None if unkept is not None else await self._fill(connection, stream.id, fields, fill)
        except ConnectionLostError:
            raise
        except asyncio.CancelledError:
            stream.cancel()
            raise
        except BaseException as err:
            # fn's own error is the one to raise; the calls that waited get its text
            with contextlib.suppress(Exception):
                await _end_run(stream, _failure_of(err))
            raise
        await _end_run(stream, None)
        return unkept if unkept is not None else written is not None

    async def _made(self, what: str, fn: Callable[[], Fill | Awaitable[Fill]], timeout: int, stream: Stream) -> Fill:
        """What fn gives, an async one cancelled once timeout, its milliseconds, is over or its run's stream ended."""
        made = fn()
        if not inspect.isawaitable(made):
            return made
        loop = asyncio.get_running_loop()
        finishing = asyncio.ensure_future(stream.finishing())
        limit = asyncio.timeout(timeout / 1000)

        def stop(_: object) -> None:
            limit.reschedule(loop.time())

        try:
            async with limit:
                finishing.add_done_callback(stop)
                try:
                    return await made
                finally:
                    finishing.remove_done_callback(stop)
        except TimeoutError:
            if not limit.expired():
                raise
            if stream.finished:
                # the run went with its connection, whose failure says whether the call asks again
                await stream.next()
            # it goes back, and is no failure of the file
            stream.cancel()
            late = f"{what}: a getOrCreate's function was told to stop: it ran past its timeout of {spelled(timeout)}"
            raise CallCancelledError(late) from None
        finally:
            finishing.cancel()

    async def _give(self, connection: Connection, run: int, fields: dict[str, Any], fill: Fill) -> StoredFile:
        """Gives a file not to be kept to the calls that wait for the run, and to this one."""
        file = None if fill.path is None else await asyncio.to_thread(open, fill.path, "rb")
        try:
            source = _source_of(cast("Body", file if file is not None else fill.data))
            whole = b"".join([piece async for piece in source.chunks()])
        finally:
            if file is not None:
                file.close()
        handle = await self._handle(connection)
        write = BlobsWrite.encode(fields, handle=handle, bytes=whole, fill=run, uncached=True)
        info = _written_of(await connection.session.call(methods["blobs.put"], write))
        if info is None:
            raise InvalidError(f"files {self.name}: a getOrCreate's file given to nobody")
        return StoredFile(info, whole, lambda _offset, _length: _one(whole))

    async def _fill(self, connection: Connection, run: int, fields: dict[str, Any], fill: Fill) -> FileInfo | None:
        """Writes a Fill on the connection that holds the run's claim, naming the run it lands."""
        file = None if fill.path is None else await asyncio.to_thread(open, fill.path, "rb")
        try:
            source = _source_of(cast("Body", file if file is not None else fill.data))
            fields = {**fields, "size": source.size, "fill": run}
            handle = await self._handle(connection)
            piece = piece_of(connection)
            whole = await source.whole(piece)
            if whole is not None:
                write = BlobsWrite.encode(fields, handle=handle, bytes=whole)
                return _written_of(await connection.session.call(methods["blobs.put"], write))
            write = BlobsWrite.encode(fields, handle=handle)
            upload = await connection.session.open(methods["blobs.upload"], write, False)
            return await _uploaded(upload, source, piece)
        finally:
            if file is not None:
                file.close()

    async def delete(self, path: str, *, if_match: str | None = None) -> None:
        """Deletes the file, or with if_match only that version of it; no file there is not an error."""
        await self._call(
            "blobs.delete",
            lambda h: BlobsDelete.encode(handle=h, folder=list(self._folder), path=path, if_match=if_match),
            "write",
        )

    async def copy(self, source: str, to: str, *, if_match: str | None = None) -> FileInfo:
        """A copy at to that shares the bytes, which are not copied.

        A file at to is ConflictError unless if_match names the version to
        replace.
        """
        return await self._move("blobs.copy", source, to, if_match)

    async def rename(self, source: str, to: str, *, if_match: str | None = None) -> FileInfo:
        """The file moved to to in one write.

        A file there is ConflictError unless if_match names the version to
        replace, and none at source NotFoundError.
        """
        return await self._move("blobs.rename", source, to, if_match)

    async def expire(self, path: str, after: Duration | datetime) -> bool:
        """Sets when the file expires, a span from now or a time; says whether there was a file."""
        if isinstance(after, datetime):
            span = max(0, unix_ms(after, "a file's expiry") - unix_ms(datetime.now(UTC)))
        else:
            span = ms(after, "a file's expiry")
        answer = await self._call(
            "blobs.expire",
            lambda h: BlobsExpire.encode(handle=h, folder=list(self._folder), path=path, after=span),
            "write",
        )
        return BlobsFound.decode(answer).get("found", False)

    async def all(self, *, prefix: str = "") -> AsyncIterator[FileInfo]:
        """Every file of the folder, a page at a time, holding nothing between pages."""
        after: str | None = None
        while True:
            page = await self.list(prefix=prefix, after=after)
            for file in page.items:
                yield file
            if page.next is None:
                return
            after = page.next

    async def set_max_size(
        self, size: Size, *, if_current: Size | None = None, when_full: WhenFull | None = None
    ) -> None:
        """Changes the set's ceiling for every handle, "none" removing it; a lower one evicts at once.

        With ``if_current`` it changes only while the set keeps that ceiling,
        and another is ConflictError; one the set keeps already writes nothing::

            await pages.set_max_size("1GiB", if_current="512MiB")
        """
        max_size = None if size == "none" else bytes_of(size)
        current = None if if_current is None else bytes_of(if_current)
        if when_full not in (None, "evict", "refuse"):
            raise InvalidError(f"files {self.name}: when_full {when_full!r}: evict or refuse")
        await self._call(
            "blobs.setMaxSize",
            lambda h: BlobsSetMaxSize.encode(handle=h, max_size=max_size, when_full=when_full, if_current=current),
            "write",
        )

    async def trim(self, *, to: Size) -> Trim:
        """Removes files in the eviction's order until the set holds at most ``to``; its ceiling stays.

        A set whose ceiling refuses is InvalidError::

            trimmed = await pages.trim(to="300MiB")  # Trim(evictions=184, freed=220000000)
        """
        bound = bytes_of(to)
        answer = await self._call("blobs.trim", lambda h: BlobsTrim.encode(handle=h, to=bound), "write")
        trimmed = BlobsTrimmed.decode(answer)
        return Trim(trimmed.get("evictions", 0), trimmed.get("freed", 0))

    async def clear(self) -> None:
        """Removes the folder's every file, slot and folder in it, at once for every reader."""
        await self._call("blobs.clear", lambda h: BlobsFolder.encode(handle=h, folder=list(self._folder)), "write")

    def upload(
        self,
        path: str,
        *,
        content_type: str | None = None,
        meta: dict[str, str] | None = None,
        ttl: Duration | None = None,
        if_match: str | None = None,
        size: int | None = None,
    ) -> Upload:
        """A file written a piece at a time, which appears at commit and never before.

        ``async with files.upload(path) as upload``, and leaving the block
        without commit aborts it.
        """
        self._outside("an upload")
        return self._begin(self._fields(path, content_type, meta, ttl, if_match, size))

    def _begin(self, fields: dict[str, Any]) -> Upload:
        """An upload of what the fields write, opened as its block is entered."""

        async def begin() -> tuple[Stream, int, Callable[[], None]]:
            connection = await self._link.connection()
            write = BlobsWrite.encode(fields, handle=await self._handle(connection))
            stream = await connection.session.open(methods["blobs.upload"], write, False)
            return stream, piece_of(connection), self._link.follow(stream)

        return Upload(begin)

    async def reserve(
        self,
        path: str,
        *,
        size: Size,
        hold: Duration,
        content_type: str | None = None,
        meta: dict[str, str] | None = None,
        ttl: Duration | None = None,
    ) -> Slot:
        """Holds the place of a file before a byte of it comes.

        Its size counts toward max_size and max_folder_size at once, its
        bytes land in the slot, and the slot's commit makes them the file.
        ``hold`` is how long the place is held, and ``ttl`` the file's own
        term, from its commit. One past a ceiling is LimitError, and a path
        that holds a slot already ConflictError::

            slot = await files.reserve("report.pdf", size=size, hold="15m", content_type="application/pdf")
            await slot.put(request.stream())  # no reader sees it yet
            await slot.commit()
        """
        fields = self._fields(path, content_type, meta, ttl, None, bytes_of(size))
        held_for = ms(hold, f"files {self.name}: a reservation's hold")
        answer = await self._call(
            "blobs.reserve", lambda h: BlobsReserve.encode(fields, handle=h, hold=held_for), "write"
        )
        return self._slot(BlobsSlot.decode(answer))

    async def slot(self, path: str) -> Slot | None:
        """The slot that holds the path, found again after a restart too; None when none does or its hold ran out."""
        answer = await self._call(
            "blobs.slot", lambda h: BlobsAt.encode(handle=h, folder=list(self._folder), path=path)
        )
        found = BlobsSlotFound.decode(answer).get("slot")
        return None if found is None else self._slot(found)

    async def link(self, path: str, *, ttl: Duration, download: str | None = None) -> str | None:
        """An address that reads the file straight from the set's bucket, whoever has it; None when there is no file.

        It works until its ttl ends, 7 days at most. A browser shows the
        file, or saves it under the name ``download`` gives. Files on the
        store's disk have none: InvalidError::

            url = await files.link("42/report.pdf", ttl="5m", download="Report.pdf")
        """
        lasts = ms(ttl, f"files {self.name}: a link's ttl")
        folder = list(self._folder)
        answer = await self._call(
            "blobs.link",
            lambda h: BlobsLink.encode(handle=h, folder=folder, path=path, ttl=lasts, download=download),
        )
        return BlobsLinked.decode(answer).get("url")

    def _slot(self, held: dict[str, Any]) -> Slot:
        """A slot of these files, as the wire carries it.

        One reserved inside a transaction takes its bytes after it, so its
        calls go outside, and ``tx.with_(slot)`` takes it in again.
        """
        files = Files(self._link, self.name, self._opener, self._folder, self._home) if self._in_tx else self
        path: str = held.get("path", "")
        at: dict[str, Any] = {"folder": list(self._folder), "path": path, "id": held.get("id", 0)}
        fields = {"folder": at["folder"], "path": path, "size": held.get("size", 0), "slot": at["id"]}

        async def put(body: Body) -> FileInfo:
            written = await files._write(path, body, fields, False)
            assert written is not None
            return written

        def asking(via: Via) -> _AskSlot:
            return lambda method: via.call(
                methods["blobs.open"],
                self._opener,
                methods[method],
                lambda h: BlobsSlotAt.encode(at, handle=h),
                "write",
            )

        parts = SlotParts(
            self._link, self.name, self._opener, self._home, put, lambda: files._begin(fields), asking, files._via
        )
        return Slot(held, parts)

    async def _move(self, method: str, source: str, to: str, if_match: str | None) -> FileInfo:
        answer = await self._call(
            method,
            lambda h: BlobsMove.encode({"from": source}, handle=h, folder=list(self._folder), to=to, if_match=if_match),
            "write",
        )
        return info_of(BlobsInfo.decode(answer))

    def _fields(
        self,
        path: str,
        content_type: str | None,
        meta: dict[str, str] | None,
        ttl: Duration | None,
        if_match: str | None,
        size: int | None,
    ) -> dict[str, Any]:
        return {
            "folder": list(self._folder),
            "path": path,
            "content_type": content_type,
            "meta": meta,
            "ttl": None if ttl is None else ms(ttl, f"files {self.name}: a file's ttl"),
            "if_match": if_match,
            "size": size,
        }

    async def _write(self, path: str, body: Body, fields: dict[str, Any], create: bool) -> FileInfo | None:
        """Writes a body: in one call when it fits a piece, else as an upload over a stream.

        It gives what it wrote, None when a create found a file.
        """
        source = _source_of(body)
        fields = {**fields, "create": create or None}
        if fields["size"] is None:
            fields["size"] = source.size
        if self._in_tx:
            data = b"".join([chunk async for chunk in source.chunks()])
            written = await self._call(
                "blobs.put", lambda handle: BlobsWrite.encode(fields, handle=handle, bytes=data), "write"
            )
            return _written_of(written)

        async def attempt(connection: Connection) -> FileInfo | None:
            handle = await self._handle(connection)
            piece = piece_of(connection)
            whole = await source.whole(piece)
            if whole is not None:
                write = BlobsWrite.encode(fields, handle=handle, bytes=whole)
                return _written_of(await connection.session.call(methods["blobs.put"], write))
            write = BlobsWrite.encode(fields, handle=handle)
            stream = await connection.session.open(methods["blobs.upload"], write, False)
            return await _uploaded(stream, source, piece)

        return await self._link.run("write", attempt)


def _failure_of(err: BaseException) -> dict[str, str]:
    """What the calls that waited for a run get of its failure: a store's error as it is, any other conflict."""
    code = err.code if isinstance(err, TinystoreError) else "conflict"
    return {"code": code, "message": str(err)}


async def _end_run(stream: Stream, failure: dict[str, str] | None) -> None:
    """Sends the run's last DATA, with its failure when it failed, and waits for the core's end of it."""
    ended = BlobsFilled.encode() if failure is None else BlobsFilled.encode(failure=failure)
    await stream.send(ended, True)
    await stream.next()


class _Source:
    """A body as its bytes come, its size when it says it, and whether it reads again from its start."""

    def __init__(
        self,
        size: int | None,
        replayable: bool,
        chunks: Callable[[], AsyncIterator[bytes]],
        whole: Callable[[int], Any],
    ) -> None:
        self.size = size
        self.replayable = replayable
        self.chunks = chunks
        self.whole = whole


async def _one(data: bytes) -> AsyncIterator[bytes]:
    if data:
        yield data


def _source_of(body: Body) -> _Source:
    if isinstance(body, str):
        body = body.encode()
    if isinstance(body, bytes | bytearray | memoryview):
        data = bytes(cast("bytes", body))

        async def fits(piece: int) -> bytes | None:
            return data if len(data) <= piece else None

        return _Source(len(data), True, lambda: _one(data), fits)
    if hasattr(body, "read"):
        return _file_source(cast("_Readable", body))

    async def never(piece: int) -> bytes | None:
        return None

    if hasattr(body, "__aiter__"):
        return _Source(None, False, cast("AsyncIterable[bytes]", body).__aiter__, never)
    if not hasattr(body, "__iter__"):
        raise InvalidError(
            f"a file's body of {type(body).__name__}: bytes, text, a file object or an iterator of bytes"
        )
    return _Source(None, False, lambda: _from_plain(cast("Iterable[bytes]", body)), never)


async def _from_plain(body: Iterable[bytes]) -> AsyncIterator[bytes]:
    """A plain iterator's bytes, each asked for on a thread, since it may block."""
    chunks = iter(body)
    while (chunk := await asyncio.to_thread(next, chunks, None)) is not None:
        yield chunk


def _file_source(file: _Readable) -> _Source:
    """A file object's bytes, read on a thread, from its start again for a second try when it seeks."""
    seekable = isinstance(file, io.IOBase) and file.seekable()
    start = file.tell() if seekable and isinstance(file, io.IOBase) else 0

    async def chunks() -> AsyncIterator[bytes]:
        if seekable and isinstance(file, io.IOBase):
            await asyncio.to_thread(file.seek, start)
        while chunk := await asyncio.to_thread(file.read, 1 << 20):
            yield chunk

    async def never(piece: int) -> bytes | None:
        return None

    return _Source(None, seekable, chunks, never)


async def _pieces(chunks: AsyncIterator[bytes], size: int) -> AsyncIterator[bytes]:
    """The bytes of chunks again in pieces of size bytes, the last shorter."""
    held = bytearray()
    async for chunk in chunks:
        held += chunk
        while len(held) >= size:
            yield bytes(held[:size])
            del held[:size]
    if held:
        yield bytes(held)


async def _uploaded(stream: Stream, source: _Source, piece: int) -> FileInfo | None:
    """Sends an upload's pieces as DATA within the stream's credit, the last ending them.

    It waits for what the commit wrote. A connection lost before that last
    DATA left aborted the upload, which left nothing, and a body that reads
    again goes again on the next connection; lost after it, the commit's
    outcome is unknown.
    """
    ending = False
    try:
        last: bytes | None = None
        async for each in _pieces(source.chunks(), piece):
            if last is not None:
                await stream.send(BlobsPiece.encode(bytes=last), False)
            last = each
        ending = True
        await stream.send(BlobsPiece.encode(bytes=last or b""), True)
        # the RESPONSE that began it, and then what the commit wrote
        await stream.next()
        return _written_of((await stream.next()).body)
    except ConnectionLostError as err:
        if not ending and source.replayable:
            # the store aborted what it had of it, so the whole body goes again
            raise ConnectionLostError(str(err), sent=False) from err
        stream.cancel()
        raise _lost_as(err, ending) from err
    except BaseException:
        stream.cancel()
        raise


def _lost_as(err: ConnectionLostError, ending: bool) -> BaseException:
    """What a lost connection means for an upload: nothing left before its last DATA, unknown after."""
    if ending:
        return mistake("store/outcome-unknown", f"the connection was lost as the upload committed: {err}")
    return ClosedError(f"the connection was lost during the upload, which left nothing: {err}")


class Upload:
    """A file written a piece at a time, as ``files.upload`` begins it.

    Bytes go in with write, the file appears at commit and never before, and
    an upload that ends otherwise leaves nothing.
    """

    def __init__(self, begin: Callable[[], Any]) -> None:
        self._begin = begin
        self._stream: Stream | None = None
        self._piece = 1 << 20
        self._held = bytearray()
        self._done = False
        self._unfollow: Callable[[], None] = lambda: None

    async def __aenter__(self) -> Self:
        self._stream, self._piece, self._unfollow = await self._begin()
        return self

    async def __aexit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        await self.abort()

    async def write(self, data: bytes | str) -> None:
        """Takes bytes, text as UTF-8, waiting while the store catches up."""
        stream = self._open()
        self._held += data.encode() if isinstance(data, str) else data
        try:
            while len(self._held) >= self._piece:
                chunk = bytes(self._held[: self._piece])
                del self._held[: self._piece]
                await stream.send(BlobsPiece.encode(bytes=chunk), False)
        except ConnectionLostError as err:
            raise _lost_as(err, False) from err

    async def commit(self) -> FileInfo:
        """Publishes the file whole, replacing what the path held as put does, once it is on disk."""
        stream = self._open()
        self._done = True
        try:
            await stream.send(BlobsPiece.encode(bytes=bytes(self._held)), True)
            # the RESPONSE that began it, and then the file the commit wrote
            await stream.next()
            written = _written_of((await stream.next()).body)
        except ConnectionLostError as err:
            raise _lost_as(err, True) from err
        finally:
            self._unfollow()
        assert written is not None
        return written

    async def abort(self) -> None:
        """Ends the upload, which leaves nothing; after commit it does nothing."""
        if self._done or self._stream is None:
            return
        self._done = True
        self._stream.cancel()
        self._unfollow()

    def _open(self) -> Stream:
        if self._done:
            raise InvalidError("the upload has ended")
        if self._stream is None:
            raise InvalidError("an upload is written inside its async with")
        return self._stream


type _AskSlot = Callable[[str], Awaitable[bytes]]
"""Makes a call, by its method, that names a slot and nothing more."""


@noted
class TxSlot:
    """A slot's calls that a transaction of its database takes too, from ``tx.with_(slot)``: they commit with it."""

    def __init__(self, ask: _AskSlot) -> None:
        self._ask = ask

    async def commit(self) -> FileInfo:
        """Makes the bytes put the file, replacing what the path held.

        It never fails for room, which was held; without bytes it is
        InvalidError and the slot stays.
        """
        return info_of(BlobsInfo.decode(await self._ask("blobs.commit")))

    async def cancel(self) -> None:
        """Gives the place back and lets the bytes put go; a slot that ended already is not an error."""
        await self._ask("blobs.cancel")


@dataclass(frozen=True, slots=True)
class SlotParts:
    """What a slot's calls send through the files it was reserved from."""

    link: Link
    name: str
    opener: Opener
    home: Home | None
    put: Callable[[Body], Awaitable[FileInfo]]
    upload: Callable[[], Upload]
    asking: Callable[[Via], _AskSlot]
    """its other calls, through the store or a transaction"""
    via: Via
    """how they go outside a transaction"""


class Slot(TxSlot, TakenIn):
    """A place held for a file, as ``files.reserve`` takes it and ``files.slot`` finds it again.

    Its bytes go in with put or upload, and commit makes them the file. Once
    its hold ran out its place is anyone's, and its put and commit are
    LostError.
    """

    def __init__(self, held: Mapping[str, Any], parts: SlotParts) -> None:
        super().__init__(parts.asking(parts.via))
        self.path: str = held.get("path", "")
        """the file's path within the folder it was reserved in"""
        self.size: int = held.get("size", 0)
        """what its body is exactly"""
        self.content_type: str = held.get("content_type", "")
        self.meta: dict[str, str] = dict(held.get("meta", {}))
        self.expires = moment(held.get("expires", 0))
        """when its hold runs out"""
        self._parts = parts

    def _place(self) -> Place:
        return Place(self._parts.link, self._parts.home, self._parts.opener, f"files {self._parts.name}")

    def _inside(self, via: Via) -> TxSlot:
        return TxSlot(self._parts.asking(via))

    async def put(self, body: Body) -> FileInfo:
        """Lands the file's bytes in the place held, over any put before, and says what the commit publishes.

        No reader sees them until then. A body that is not the slot's size
        is InvalidError and leaves the slot as it was.
        """
        return await self._parts.put(body)

    def upload(self) -> Upload:
        """The file's bytes a piece at a time, as files.upload takes them: ``async with slot.upload() as upload``.

        They land in the slot at the upload's commit, and the slot's own
        commit makes them the file.
        """
        return self._parts.upload()

    async def link(self) -> str:
        """An address a browser puts the file's bytes to, straight into the set's bucket, until the hold ends.

        ``fetch(url, { method: 'PUT', body })``, a body of the slot's size, 5
        GiB at most. What it writes after the bytes landed changes nothing.
        Files on the store's disk have none: InvalidError.
        """
        url: str = BlobsLinked.decode(await self._ask("blobs.slotLink"))["url"]
        return url

    async def check(self) -> bool:
        """Whether the slot's bytes are there: those sent to its link land in it here.

        A commit outside a transaction does it by itself, and one inside
        needs it before, since no transaction waits for a bucket.
        """
        return BlobsFound.decode(await self._ask("blobs.check")).get("found", False)


@dataclass(frozen=True)
class ReadAt:
    """Where a read of a file's bytes stands, and the ETag it holds to; None holds to no version."""

    folder: tuple[str, ...]
    path: str
    if_match: str | None
    offset: int | None
    length: int | None


async def read_stream(link: Link, handle: Callable[[Connection], Awaitable[int]], at: ReadAt) -> AsyncIterator[bytes]:
    """A file's bytes as S3's GET reads them with a range and If-Match.

    On the ETag a get gave, ConflictError once the path holds another file
    or none; the whole file checked, a range not. Nothing is asked before
    the first read.
    """

    async def open_read(connection: Connection) -> tuple[Stream, bytes, bool]:
        read = BlobsRead.encode(
            handle=await handle(connection),
            folder=list(at.folder),
            path=at.path,
            if_match=at.if_match,
            offset=at.offset,
            length=at.length,
        )
        stream = await connection.session.open(methods["blobs.read"], read, True)
        first = await stream.next()
        return stream, first.body, first.end

    stream, first, end = await link.run("read", open_read)
    unfollow = link.follow(stream)
    try:
        # the RESPONSE's piece is no DATA, so it takes none of the credit
        piece = BlobsPiece.decode(first).get("bytes", b"")
        if piece:
            yield piece
        while not end:
            event = await stream.next()
            end = event.end
            if end:
                return
            stream.consumed(len(event.body))
            piece = BlobsPiece.decode(event.body).get("bytes", b"")
            if piece:
                yield piece
    finally:
        stream.cancel()
        unfollow()


class FileBytes:
    """Bytes of a file, read when they are read: ``async for chunk in file``, or all of them with read()."""

    def __init__(self, size: int, chunks: Callable[[], AsyncIterator[bytes]]) -> None:
        self.size = size
        self._chunks = chunks

    def __aiter__(self) -> AsyncIterator[bytes]:
        """Its bytes as they come, the credit of each given back once it is taken; each a read of its own."""
        return self._chunks()

    async def read(self) -> bytes:
        """Every byte, held in memory: a large file is read a chunk at a time with async for."""
        whole = bytearray()
        async for chunk in self._chunks():
            whole += chunk
        return bytes(whole)

    async def text(self) -> str:
        return (await self.read()).decode()

    async def json(self) -> Any:
        return json.loads(await self.read())


class StoredFile(FileBytes):
    """A file as get found it: what it carries, and its bytes.

    A whole read is checked against its SHA-256 and fails CorruptError
    before its last bytes when they changed; slice reads a range, which is
    not checked.
    """

    def __init__(
        self,
        info: FileInfo,
        whole: bytes | None,
        read: Callable[[int | None, int | None], AsyncIterator[bytes]],
        *,
        stale: bool = False,
    ) -> None:
        super().__init__(info.size, (lambda: _one(whole)) if whole is not None else (lambda: read(None, None)))
        self.info = info
        self.path = info.path
        self.etag = info.etag
        self.content_type = info.content_type
        self.last_modified = info.last_modified
        self.expires = info.expires
        self.meta = info.meta
        self.stale = stale
        """a get_or_create with serve_stale gave it while the file of its input is to be made"""
        self._whole = whole
        self._range = read

    def slice(self, start: int | None = None, end: int | None = None) -> FileBytes:
        """A range of its bytes, as Python slices them: slice(-500) is the last 500 bytes."""
        first, last, _ = slice(start, end).indices(self.size)
        last = max(first, last)
        whole = self._whole
        if whole is not None:
            part = whole[first:last]
            return FileBytes(len(part), lambda: _one(part))
        return FileBytes(last - first, lambda: self._range(first, last - first))
