"""The application's files, as docs/blobs/README.md has them.

Written by tools/write_sync.py from blobs.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any, Self

from ..blobs import (
    NO_INPUT,  # pyright: ignore[reportPrivateUsage]
    S3,
    Body,
    Builds,
    FileInfo,
    Fill,
    Trim,
    Usage,
    WhenFull,
)
from ..blobs import FileBytes as _FileBytes
from ..blobs import FileReads as _FileReads
from ..blobs import Files as _Files
from ..blobs import Slot as _Slot
from ..blobs import StoredFile as _StoredFile
from ..blobs import TxSlot as _TxSlot
from ..blobs import Upload as _Upload
from ._bridge import Handle

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator
    from datetime import datetime
    from types import TracebackType

    from .._page import Page
    from .._time import Duration
    from ..blobs import Size

__all__ = [
    "S3",
    "Body",
    "Builds",
    "FileBytes",
    "FileInfo",
    "FileReads",
    "Files",
    "Fill",
    "Slot",
    "StoredFile",
    "Trim",
    "TxSlot",
    "Upload",
    "Usage",
    "WhenFull",
]


class FileReads(Handle, of=_FileReads):
    """What a set of files and a directory are both read by, each path within the folder they are on."""

    @property
    def name(self) -> str:
        return self._it.name

    def folder(self, *segments: str | int) -> Self:
        """The folder of these segments, one each: ``folder("users", 42)`` is users/42, never users/420."""
        return self._bridge.wrap(self._it.folder(*segments))

    def get(self, path: str) -> StoredFile | None:
        """What the file carries, and its bytes; None when the path holds none.

        A file up to about a megabyte comes with them, and a larger one's are
        read when they are read, on its ETag, as S3's GET with If-Match reads
        them. A directory's file is as a scan listed it and as the disk holds
        it now, None when no scan listed it or it is gone; a read of one that
        moved since is ConflictError, but in a growing directory, which reads
        up to the size now.
        """
        return self._bridge.wrap(self._bridge.wait(self._it.get, path))

    def head(self, path: str) -> FileInfo | None:
        """What the file carries and none of its bytes; None when the path holds none.

        A directory answers what its last scan wrote down, and reads no disk.
        """
        return self._bridge.wait(self._it.head, path)

    def list(self, *, prefix: str = "", after: str | None = None, limit: int | None = None) -> Page[FileInfo]:
        """A page of the files in the folder and in the folders in it, in the byte order of their paths."""
        return self._bridge.wait(self._it.list, prefix=prefix, after=after, limit=limit)

    def usage(self) -> Usage:
        """The files in the folder and their bytes, as it is now, with a set's ceiling and its evictions.

        It renews nothing. A directory's are those its last scan listed.
        """
        return self._bridge.wait(self._it.usage)


class Files(FileReads, of=_Files):
    """A named set of files by path, or a folder of it, whose calls are the folder's.

    A path in a folder is the folder's segments and then its own. Files come
    from ``store.files`` and ``db.files``; inside a database's transaction,
    from ``tx.with_(files)``, whose writes go through the transaction.
    """

    def put(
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
        return self._bridge.wait(
            self._it.put, path, body, content_type=content_type, meta=meta, ttl=ttl, if_match=if_match, size=size
        )

    def create(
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
        return self._bridge.wait(self._it.create, path, body, content_type=content_type, meta=meta, ttl=ttl, size=size)

    def get_or_create(
        self,
        path: str,
        fn: Callable[[], Fill],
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

            page = pages.get_or_create(f"{hash}.pdf", lambda: Fill(convert(doc), content_type="application/pdf"))

        ``input`` is what the file is made from: its source, its style, the
        version of the code that makes it. A digest of its JSON is kept beside
        the file, and a call with another input makes the file again, as it
        does over one put by hand or made without an input.
        ``serve_stale`` gives the file made from another input at once, its
        ``stale`` True, while one call's fn makes the new one in the
        background. ``backoff`` is how long after a failure of fn its
        input is not built again: until then its calls fail with the kept
        error and run nothing::

            pdf = pdfs.get_or_create(
                "book/42.pdf", build, input=[pages, style, 30], serve_stale=True, backoff="10m"
            )
        """
        return self._bridge.wrap(
            self._bridge.wait(
                self._it.get_or_create,
                path,
                self._bridge.here(fn, "Files.get_or_create: its fn"),
                content_type=content_type,
                meta=meta,
                ttl=ttl,
                timeout=timeout,
                input=input,
                serve_stale=serve_stale,
                backoff=backoff,
            )
        )

    def delete(self, path: str, *, if_match: str | None = None) -> None:
        """Deletes the file, or with if_match only that version of it; no file there is not an error."""
        return self._bridge.wait(self._it.delete, path, if_match=if_match)

    def copy(self, source: str, to: str, *, if_match: str | None = None) -> FileInfo:
        """A copy at to that shares the bytes, which are not copied.

        A file at to is ConflictError unless if_match names the version to
        replace.
        """
        return self._bridge.wait(self._it.copy, source, to, if_match=if_match)

    def rename(self, source: str, to: str, *, if_match: str | None = None) -> FileInfo:
        """The file moved to to in one write.

        A file there is ConflictError unless if_match names the version to
        replace, and none at source NotFoundError.
        """
        return self._bridge.wait(self._it.rename, source, to, if_match=if_match)

    def expire(self, path: str, after: Duration | datetime) -> bool:
        """Sets when the file expires, a span from now or a time; says whether there was a file."""
        return self._bridge.wait(self._it.expire, path, after)

    def all(self, *, prefix: str = "") -> Iterator[FileInfo]:
        """Every file of the folder, a page at a time, holding nothing between pages."""
        return self._bridge.walk(self._it.all(prefix=prefix), ahead=True)

    def set_max_size(self, size: Size, *, if_current: Size | None = None, when_full: WhenFull | None = None) -> None:
        """Changes the set's ceiling for every handle, "none" removing it; a lower one evicts at once.

        With ``if_current`` it changes only while the set keeps that ceiling,
        and another is ConflictError; one the set keeps already writes nothing::

            pages.set_max_size("1GiB", if_current="512MiB")
        """
        return self._bridge.wait(self._it.set_max_size, size, if_current=if_current, when_full=when_full)

    def trim(self, *, to: Size) -> Trim:
        """Removes files in the eviction's order until the set holds at most ``to``; its ceiling stays.

        A set whose ceiling refuses is InvalidError::

            trimmed = pages.trim(to="300MiB")  # Trim(evictions=184, freed=220000000)
        """
        return self._bridge.wait(self._it.trim, to=to)

    def clear(self) -> None:
        """Removes the folder's every file, slot and folder in it, at once for every reader."""
        return self._bridge.wait(self._it.clear)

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

        ``with files.upload(path) as upload``, and leaving the block
        without commit aborts it.
        """
        return self._bridge.wrap(
            self._it.upload(path, content_type=content_type, meta=meta, ttl=ttl, if_match=if_match, size=size)
        )

    def reserve(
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

            slot = files.reserve("report.pdf", size=size, hold="15m", content_type="application/pdf")
            slot.put(request.stream())  # no reader sees it yet
            slot.commit()
        """
        return self._bridge.wrap(
            self._bridge.wait(
                self._it.reserve, path, size=size, hold=hold, content_type=content_type, meta=meta, ttl=ttl
            )
        )

    def slot(self, path: str) -> Slot | None:
        """The slot that holds the path, found again after a restart too; None when none does or its hold ran out."""
        return self._bridge.wrap(self._bridge.wait(self._it.slot, path))

    def link(self, path: str, *, ttl: Duration, download: str | None = None) -> str | None:
        """An address that reads the file straight from the set's bucket, whoever has it; None when there is no file.

        It works until its ttl ends, 7 days at most. A browser shows the
        file, or saves it under the name ``download`` gives. Files on the
        store's disk have none: InvalidError::

            url = files.link("42/report.pdf", ttl="5m", download="Report.pdf")
        """
        return self._bridge.wait(self._it.link, path, ttl=ttl, download=download)


class Upload(Handle, of=_Upload):
    """A file written a piece at a time, as ``files.upload`` begins it.

    Bytes go in with write, the file appears at commit and never before, and
    an upload that ends otherwise leaves nothing.
    """

    def __enter__(self) -> Self:
        self._bridge.wait(self._it.__aenter__)
        return self

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        self._bridge.wait_for(lambda: self._it.__aexit__(kind, error, trace), stoppable=False)

    def write(self, data: bytes | str) -> None:
        """Takes bytes, text as UTF-8, waiting while the store catches up."""
        return self._bridge.wait(self._it.write, data)

    def commit(self) -> FileInfo:
        """Publishes the file whole, replacing what the path held as put does, once it is on disk."""
        return self._bridge.wait(self._it.commit)

    def abort(self) -> None:
        """Ends the upload, which leaves nothing; after commit it does nothing."""
        return self._bridge.wait(self._it.abort)


class TxSlot(Handle, of=_TxSlot):
    """A slot's calls that a transaction of its database takes too, from ``tx.with_(slot)``: they commit with it."""

    def commit(self) -> FileInfo:
        """Makes the bytes put the file, replacing what the path held.

        It never fails for room, which was held; without bytes it is
        InvalidError and the slot stays.
        """
        return self._bridge.wait(self._it.commit)

    def cancel(self) -> None:
        """Gives the place back and lets the bytes put go; a slot that ended already is not an error."""
        return self._bridge.wait(self._it.cancel)


class Slot(TxSlot, of=_Slot):
    """A place held for a file, as ``files.reserve`` takes it and ``files.slot`` finds it again.

    Its bytes go in with put or upload, and commit makes them the file. Once
    its hold ran out its place is anyone's, and its put and commit are
    LostError.
    """

    @property
    def path(self) -> str:
        """the file's path within the folder it was reserved in"""
        return self._it.path

    @property
    def size(self) -> int:
        """what its body is exactly"""
        return self._it.size

    @property
    def content_type(self) -> str:
        return self._it.content_type

    @property
    def meta(self) -> dict[str, str]:
        return self._it.meta

    @property
    def expires(self) -> datetime:
        """when its hold runs out"""
        return self._it.expires

    def put(self, body: Body) -> FileInfo:
        """Lands the file's bytes in the place held, over any put before, and says what the commit publishes.

        No reader sees them until then. A body that is not the slot's size
        is InvalidError and leaves the slot as it was.
        """
        return self._bridge.wait(self._it.put, body)

    def upload(self) -> Upload:
        """The file's bytes a piece at a time, as files.upload takes them: ``with slot.upload() as upload``.

        They land in the slot at the upload's commit, and the slot's own
        commit makes them the file.
        """
        return self._bridge.wrap(self._it.upload())

    def link(self) -> str:
        """An address a browser puts the file's bytes to, straight into the set's bucket, until the hold ends.

        ``fetch(url, { method: 'PUT', body })``, a body of the slot's size, 5
        GiB at most. What it writes after the bytes landed changes nothing.
        Files on the store's disk have none: InvalidError.
        """
        return self._bridge.wait(self._it.link)

    def check(self) -> bool:
        """Whether the slot's bytes are there: those sent to its link land in it here.

        A commit outside a transaction does it by itself, and one inside
        needs it before, since no transaction waits for a bucket.
        """
        return self._bridge.wait(self._it.check)


class FileBytes(Handle, of=_FileBytes):
    """Bytes of a file, read when they are read: ``for chunk in file``, or all of them with read()."""

    @property
    def size(self) -> int:
        return self._it.size

    def __iter__(self) -> Iterator[bytes]:
        """Its bytes as they come, the credit of each given back once it is taken; each a read of its own."""
        return self._bridge.walk(self._it)

    def read(self) -> bytes:
        """Every byte, held in memory: a large file is read a chunk at a time with for."""
        return self._bridge.wait(self._it.read)

    def text(self) -> str:
        return self._bridge.wait(self._it.text)

    def json(self) -> Any:
        return self._bridge.wait(self._it.json)


class StoredFile(FileBytes, of=_StoredFile):
    """A file as get found it: what it carries, and its bytes.

    A whole read is checked against its SHA-256 and fails CorruptError
    before its last bytes when they changed; slice reads a range, which is
    not checked.
    """

    @property
    def info(self) -> FileInfo:
        return self._it.info

    @property
    def path(self) -> str:
        return self._it.path

    @property
    def etag(self) -> str:
        return self._it.etag

    @property
    def content_type(self) -> str:
        return self._it.content_type

    @property
    def last_modified(self) -> datetime:
        return self._it.last_modified

    @property
    def expires(self) -> datetime | None:
        return self._it.expires

    @property
    def meta(self) -> dict[str, str]:
        return self._it.meta

    @property
    def stale(self) -> bool:
        """a get_or_create with serve_stale gave it while the file of its input is to be made"""
        return self._it.stale

    def slice(self, start: int | None = None, end: int | None = None) -> FileBytes:
        """A range of its bytes, as Python slices them: slice(-500) is the last 500 bytes."""
        return self._bridge.wrap(self._it.slice(start, end))
