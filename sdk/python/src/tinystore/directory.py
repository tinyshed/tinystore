"""Directories, as docs/guides/blobs/directories.md has them.

A folder of the store's machine under a name, which the store lists and
reads and never writes. A scan writes down what appeared, changed or went;
changes keep a copy in step from a cursor; a read comes from the disk, held
to the version its get opened, or in a growing directory to none::

    movies = store.directory("movies", path="D:/Movies")
    scan = await movies.scan()
    page = await movies.changes(after=cursor)
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import TYPE_CHECKING, Any, Literal

from ._connection import check_name
from ._handles import via_link
from ._time import Duration, ms
from ._wire.protocol import (
    BlobsChanges,
    BlobsDirectory,
    BlobsFolder,
    BlobsScanned,
    BlobsSince,
    methods,
)
from .blobs import FileInfo, FileReads, ReadAt, StoredFile, info_of, read_stream

if TYPE_CHECKING:
    from ._connection import Link

Change = Literal["added", "changed", "removed"]


@dataclass(frozen=True)
class Scan:
    """What a scan found, and what the list holds once it ended."""

    added: int
    changed: int
    removed: int
    skipped: int
    """what it met and could not list: a link, a folder it cannot read, another disk"""
    count: int
    size: int


@dataclass(frozen=True)
class FileChange:
    """A file's change since a cursor: its path in the directory, and what it carries now, None once removed."""

    path: str
    change: Change
    info: FileInfo | None


@dataclass(frozen=True)
class Changes:
    """A page of changes in the order the scans wrote them; next is always there."""

    items: list[FileChange]
    next: str


def open_directory(
    link: Link,
    name: str,
    path: str | None,
    every: Duration | None,
    ignore: list[str] | None,
    growing: bool,
) -> Directory:
    """A directory as ``store.directory`` opens it."""
    check_name(name, "directory")
    opener = BlobsDirectory.encode(
        name=name,
        path=path,
        every=None if every is None else ms(every, f"directory {name}: every"),
        ignore=list(ignore or []),
        growing=growing,
    )
    return Directory(link, name, opener, growing)


class Directory(FileReads):
    """A directory, or a folder of it.

    get, head, list and usage are a set of files' calls with a set of files'
    answers, answered from the list the last scan wrote but a get's bytes,
    which come from the disk. Directories come from ``store.directory``.
    """

    def __init__(self, link: Link, name: str, opener: bytes, growing: bool) -> None:
        super().__init__(link, name, methods["blobs.directory"], opener, (), via_link(link))
        self._growing = growing

    async def scan(self) -> Scan:
        """Walks the folder and writes down what appeared, changed or went since the last scan."""
        answer = await self._call(
            "blobs.scan", lambda h: BlobsFolder.encode(handle=h, folder=list(self._folder)), "write"
        )
        scan = BlobsScanned.decode(answer)
        return Scan(
            added=scan.get("added", 0),
            changed=scan.get("changed", 0),
            removed=scan.get("removed", 0),
            skipped=scan.get("skipped", 0),
            count=scan.get("count", 0),
            size=scan.get("size", 0),
        )

    async def changes(self, *, after: str | None = None) -> Changes:
        """The changes past a cursor, a page's next, or from the first file the directory listed."""
        answer = await self._call("blobs.changes", lambda h: BlobsSince.encode(handle=h, after=after))
        page = BlobsChanges.decode(answer)
        items = [
            FileChange(
                path=item.get("path", ""),
                change=item.get("change", "added"),
                info=None if item.get("info") is None else info_of(item["info"]),
            )
            for item in page.get("items", [])
        ]
        return Changes(items, page.get("next", "0"))

    async def forget(self) -> None:
        """Removes every file of the list, each told removed, and nothing on the disk."""
        await self._call("blobs.forget", lambda h: BlobsFolder.encode(handle=h, folder=list(self._folder)), "write")

    def _stored(self, path: str, got: dict[str, Any]) -> StoredFile | None:
        if not self._growing or got.get("info") is None:
            return super()._stored(path, got)
        # a growing file's bytes come from the disk as it is when they are read, and hold to no version of it
        return StoredFile(
            info_of(got["info"]),
            None,
            lambda offset, length: read_stream(
                self._link, self._handle, ReadAt(self._folder, path, None, offset, length)
            ),
        )
