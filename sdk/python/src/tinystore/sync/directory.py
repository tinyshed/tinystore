"""Directories, as docs/blobs/s3-and-directories.md has them.

Written by tools/write_sync.py from directory.py: change that, and run it again.
"""

from __future__ import annotations

from ..directory import Changes, FileChange, Scan
from ..directory import Directory as _Directory
from .blobs import FileReads

__all__ = ["Changes", "Directory", "FileChange", "Scan"]


class Directory(FileReads, of=_Directory):
    """A directory, or a folder of it.

    get, head, list and usage are a set of files' calls with a set of files'
    answers, answered from the list the last scan wrote but a get's bytes,
    which come from the disk. Directories come from ``store.directory``.
    """

    def scan(self) -> Scan:
        """Walks the folder and writes down what appeared, changed or went since the last scan."""
        return self._bridge.wait(self._it.scan)

    def changes(self, *, after: str | None = None) -> Changes:
        """The changes past a cursor, a page's next, or from the first file the directory listed."""
        return self._bridge.wait(self._it.changes, after=after)

    def forget(self) -> None:
        """Removes every file of the list, each told removed, and nothing on the disk."""
        return self._bridge.wait(self._it.forget)
