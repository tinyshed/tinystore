# Blobs API for Python

Every public class, function and type of the Blobs engine in `tinystore`, generated from its source. The [Blobs guide](../../blobs/README.md) explains how to use them, and the [Bun and Node](../bun/blobs.md), [Go](../go/blobs.md) and [Rust](../rust/blobs.md) pages list the same API.

## FileInfo

```python
@dataclass(frozen=True, slots=True)
class FileInfo:
    path: str  # its path within the folder it was asked from
    size: int
    etag: str  # the SHA-256 of its bytes in hex, quoted, as an HTTP ETag is
    content_type: str
    last_modified: datetime
    expires: datetime | None  # None for a file that does not expire
    meta: dict[str, str] = field(default_factory=dict[str, str])
```

What a file carries: what serving it needs.

## Fill

```python
@dataclass(frozen=True, slots=True)
class Fill:
    data: Body | None = None  # bytes, text as UTF-8, a file object opened for bytes, or an iterator of bytes, async or plain
    path: str | os.PathLike[str] | None = field(default=None, kw_only=True)
    content_type: str | None = field(default=None, kw_only=True)
    meta: Mapping[str, str] | None = field(default=None, kw_only=True)
    cache: bool = field(default=True, kw_only=True)  # False gives the file to this call and to those that waited for it, and writes it nowhere: an older file at the path stays, and the next call runs its function again. For a stand-in made while what makes the real one is down. It travels whole, so it is held in memory here and in the store.
```

What a get_or_create's function gives: the file's bytes, or a file of this machine to read them from.

Its content_type and meta take the place of the call's:

    Fill(pdf, content_type="application/pdf")
    Fill(path="/tmp/7f3a.pdf")  # streamed, never whole in memory

## Usage

```python
@dataclass(frozen=True, slots=True)
class Usage:
    count: int
    size: int
    max_size: int | None = None  # the set's ceiling, None when it keeps none
    evictions: int = 0  # the files the ceiling removed since the store opened
    reserved: int = 0  # the bytes slots hold for files to come, which count toward the ceilings beside size
```

The files of a folder and their bytes, as it is now, and the set's ceiling and what it evicted.

## Trim

```python
@dataclass(frozen=True, slots=True)
class Trim:
    evictions: int
    freed: int
```

What a trim removed: its files, and their sizes as usage counts them.

## Builds

```python
@dataclass(frozen=True, slots=True, kw_only=True)
class Builds:
    concurrency: int  # how many run at once, one at least
    max_waiting: int | None = None  # how many more builds wait for their turn, not how many callers of one file: those join its build. A call that needs one more build is LimitError at once. Any number when None.
```

The bound of a set's builds, the functions its get_or_creates run, every program's counted:

store.files("pdfs", builds=tinystore.Builds(concurrency=2, max_waiting=20))

## S3

```python
@dataclass(frozen=True, slots=True, kw_only=True)
class S3:
    endpoint: str  # the service's address without the bucket in it, https://s3.eu-west-1.amazonaws.com
    bucket: str
    addressing: Literal['path', 'virtual'] = 'path'  # where requests and links name the bucket: "path" is https://host/bucket/key, and "virtual" is https://bucket.host/key, which some services ask for before a browser may use a link. The same bucket either way, so a set may change it.
    region: str = ''  # the region requests are signed for: us-east-1 when empty
    prefix: str = ''  # what every object's key starts with, prod/, so that several stores share a bucket
    access_key: str = field(repr=False)
    secret_key: str = field(repr=False)
    keep: Duration | None = None  # how long an object stays once no file names it, for the backups that do: 7 days when None
    adopt: bool = False  # takes the prefix over from the store that wrote it first, for one restored in its place
```

A bucket of S3, or of a service that speaks as it does: R2, Yandex Object Storage, MinIO.

A set of files opened with one keeps its bytes there, their rows in the
store as ever. The set remembers which bucket and never its keys, which
no repr shows:

    tinystore.S3(
        endpoint="https://storage.yandexcloud.net",
        region="ru-central1",
        bucket="app",
        prefix="prod/",
        access_key=os.environ["S3_ACCESS_KEY"],
        secret_key=os.environ["S3_SECRET_KEY"],
    )

## Files

```python
@noted
class Files:
    name: str
```

A named set of files by path, or a folder of it, whose calls are the folder's.

A path in a folder is the folder's segments and then its own. Files come
from ``store.files`` and ``db.files``; inside a database's transaction,
from ``tx.with_(files)``, whose writes go through the transaction.

### Files.folder

```python
def folder(*segments: str | int) -> Self: ...
```

The folder of these segments, one each: ``folder("users", 42)`` is users/42, never users/420.

### Files.get

```python
async def get(path: str) -> StoredFile | None: ...
```

What the file carries, and its bytes; None when the path holds none.

A file up to about a megabyte comes with them, and a larger one's are
read when they are read, on its ETag, as S3's GET with If-Match reads
them. A directory's file is as a scan listed it and as the disk holds
it now, None when no scan listed it or it is gone; a read of one that
moved since is ConflictError, but in a growing directory, which reads
up to the size now.

### Files.head

```python
async def head(path: str) -> FileInfo | None: ...
```

What the file carries and none of its bytes; None when the path holds none.

A directory answers what its last scan wrote down, and reads no disk.

### Files.list

```python
async def list(
    *,
    prefix: str = '',
    after: str | None = None,
    limit: int | None = None,
) -> Page[FileInfo]: ...
```

A page of the files in the folder and in the folders in it, in the byte order of their paths.

### Files.usage

```python
async def usage() -> Usage: ...
```

The files in the folder and their bytes, as it is now, with a set's ceiling and its evictions.

It renews nothing. A directory's are those its last scan listed.

### Files.put

```python
async def put(
    path: str,
    body: Body,
    *,
    content_type: str | None = None,
    meta: dict[str, str] | None = None,
    ttl: Duration | None = None,
    if_match: str | None = None,
    size: int | None = None,
) -> FileInfo: ...
```

Writes the file whole and replaces whatever the path held.

It returns once the file is on disk as the store's durability says.
Nobody sees half of it, while it is written or after a crash.

### Files.create

```python
async def create(
    path: str,
    body: Body,
    *,
    content_type: str | None = None,
    meta: dict[str, str] | None = None,
    ttl: Duration | None = None,
    size: int | None = None,
) -> bool: ...
```

Writes the file only where the path holds none, and says whether it did.

### Files.get_or_create

```python
async def get_or_create(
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
) -> StoredFile: ...
```

The file at the path, or, on a miss, the one fn makes, written once while every other call waits.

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
store's own error as it is; the next call runs fn again:

    page = await pages.get_or_create(f"{hash}.pdf", lambda: Fill(convert(doc), content_type="application/pdf"))

``input`` is what the file is made from: its source, its style, the
version of the code that makes it. A digest of its JSON is kept beside
the file, and a call with another input makes the file again, as it
does over one put by hand or made without an input.
``serve_stale`` gives the file made from another input at once, its
``stale`` True, while one call's fn makes the new one in the
background. ``backoff`` is how long after a failure of fn its
input is not built again: until then its calls fail with the kept
error and run nothing:

    pdf = await pdfs.get_or_create(
        "book/42.pdf", build, input=[pages, style, 30], serve_stale=True, backoff="10m"
    )

### Files.delete

```python
async def delete(path: str, *, if_match: str | None = None) -> None: ...
```

Deletes the file, or with if_match only that version of it; no file there is not an error.

### Files.copy

```python
async def copy(source: str, to: str, *, if_match: str | None = None) -> FileInfo: ...
```

A copy at to that shares the bytes, which are not copied.

A file at to is ConflictError unless if_match names the version to
replace.

### Files.rename

```python
async def rename(source: str, to: str, *, if_match: str | None = None) -> FileInfo: ...
```

The file moved to to in one write.

A file there is ConflictError unless if_match names the version to
replace, and none at source NotFoundError.

### Files.expire

```python
async def expire(path: str, after: Duration | datetime) -> bool: ...
```

Sets when the file expires, a span from now or a time; says whether there was a file.

### Files.all

```python
async def all(*, prefix: str = '') -> AsyncIterator[FileInfo]: ...
```

Every file of the folder, a page at a time, holding nothing between pages.

### Files.set_max_size

```python
async def set_max_size(
    size: Size,
    *,
    if_current: Size | None = None,
    when_full: WhenFull | None = None,
) -> None: ...
```

Changes the set's ceiling for every handle, "none" removing it; a lower one evicts at once.

With ``if_current`` it changes only while the set keeps that ceiling,
and another is ConflictError; one the set keeps already writes nothing:

    await pages.set_max_size("1GiB", if_current="512MiB")

### Files.trim

```python
async def trim(*, to: Size) -> Trim: ...
```

Removes files in the eviction's order until the set holds at most ``to``; its ceiling stays.

A set whose ceiling refuses is InvalidError:

    trimmed = await pages.trim(to="300MiB")  # Trim(evictions=184, freed=220000000)

### Files.clear

```python
async def clear() -> None: ...
```

Removes the folder's every file, slot and folder in it, at once for every reader.

### Files.upload

```python
def upload(
    path: str,
    *,
    content_type: str | None = None,
    meta: dict[str, str] | None = None,
    ttl: Duration | None = None,
    if_match: str | None = None,
    size: int | None = None,
) -> Upload: ...
```

A file written a piece at a time, which appears at commit and never before.

``async with files.upload(path) as upload``, and leaving the block
without commit aborts it.

### Files.reserve

```python
async def reserve(
    path: str,
    *,
    size: Size,
    hold: Duration,
    content_type: str | None = None,
    meta: dict[str, str] | None = None,
    ttl: Duration | None = None,
) -> Slot: ...
```

Holds the place of a file before a byte of it comes.

Its size counts toward max_size and max_folder_size at once, its
bytes land in the slot, and the slot's commit makes them the file.
``hold`` is how long the place is held, and ``ttl`` the file's own
term, from its commit. One past a ceiling is LimitError, and a path
that holds a slot already ConflictError:

    slot = await files.reserve("report.pdf", size=size, hold="15m", content_type="application/pdf")
    await slot.put(request.stream())  # no reader sees it yet
    await slot.commit()

### Files.slot

```python
async def slot(path: str) -> Slot | None: ...
```

The slot that holds the path, found again after a restart too; None when none does or its hold ran out.

### Files.link

```python
async def link(
    path: str,
    *,
    ttl: Duration,
    download: str | None = None,
) -> str | None: ...
```

An address that reads the file straight from the set's bucket, whoever has it; None when there is no file.

It works until its ttl ends, 7 days at most. A browser shows the
file, or saves it under the name ``download`` gives. Files on the
store's disk have none: InvalidError:

    url = await files.link("42/report.pdf", ttl="5m", download="Report.pdf")

## Upload

```python
class Upload:
    ...
```

A file written a piece at a time, as ``files.upload`` begins it.

Bytes go in with write, the file appears at commit and never before, and
an upload that ends otherwise leaves nothing.

### Upload.write

```python
async def write(data: bytes | str) -> None: ...
```

Takes bytes, text as UTF-8, waiting while the store catches up.

### Upload.commit

```python
async def commit() -> FileInfo: ...
```

Publishes the file whole, replacing what the path held as put does, once it is on disk.

### Upload.abort

```python
async def abort() -> None: ...
```

Ends the upload, which leaves nothing; after commit it does nothing.

## TxSlot

```python
@noted
class TxSlot:
    ...
```

A slot's calls that a transaction of its database takes too, from ``tx.with_(slot)``: they commit with it.

### TxSlot.commit

```python
async def commit() -> FileInfo: ...
```

Makes the bytes put the file, replacing what the path held.

It never fails for room, which was held; without bytes it is
InvalidError and the slot stays.

### TxSlot.cancel

```python
async def cancel() -> None: ...
```

Gives the place back and lets the bytes put go; a slot that ended already is not an error.

## Slot

```python
class Slot(TxSlot):
    expires: moment  # when its hold runs out
```

A place held for a file, as ``files.reserve`` takes it and ``files.slot`` finds it again.

Its bytes go in with put or upload, and commit makes them the file. Once
its hold ran out its place is anyone's, and its put and commit are
LostError.

### Slot.commit

```python
async def commit() -> FileInfo: ...
```

Makes the bytes put the file, replacing what the path held.

It never fails for room, which was held; without bytes it is
InvalidError and the slot stays.

### Slot.cancel

```python
async def cancel() -> None: ...
```

Gives the place back and lets the bytes put go; a slot that ended already is not an error.

### Slot.put

```python
async def put(body: Body) -> FileInfo: ...
```

Lands the file's bytes in the place held, over any put before, and says what the commit publishes.

No reader sees them until then. A body that is not the slot's size
is InvalidError and leaves the slot as it was.

### Slot.upload

```python
def upload() -> Upload: ...
```

The file's bytes a piece at a time, as files.upload takes them: ``async with slot.upload() as upload``.

They land in the slot at the upload's commit, and the slot's own
commit makes them the file.

### Slot.link

```python
async def link() -> str: ...
```

An address a browser puts the file's bytes to, straight into the set's bucket, until the hold ends.

``fetch(url, { method: 'PUT', body })``, a body of the slot's size, 5
GiB at most. What it writes after the bytes landed changes nothing.
Files on the store's disk have none: InvalidError.

### Slot.check

```python
async def check() -> bool: ...
```

Whether the slot's bytes are there: those sent to its link land in it here.

A commit outside a transaction does it by itself, and one inside
needs it before, since no transaction waits for a bucket.

## FileBytes

```python
class FileBytes:
    size: int
```

Bytes of a file, read when they are read: ``async for chunk in file``, or all of them with read().

### FileBytes.read

```python
async def read() -> bytes: ...
```

Every byte, held in memory: a large file is read a chunk at a time with async for.

### FileBytes.text

```python
async def text() -> str: ...
```

### FileBytes.json

```python
async def json() -> Any: ...
```

## StoredFile

```python
class StoredFile(FileBytes):
    info: FileInfo
    path: str
    etag: str
    content_type: str
    last_modified: datetime
    expires: datetime | None
    meta: dict[str, str]
    stale: bool  # a get_or_create with serve_stale gave it while the file of its input is to be made
```

A file as get found it: what it carries, and its bytes.

A whole read is checked against its SHA-256 and fails CorruptError
before its last bytes when they changed; slice reads a range, which is
not checked.

### StoredFile.read

```python
async def read() -> bytes: ...
```

Every byte, held in memory: a large file is read a chunk at a time with async for.

### StoredFile.text

```python
async def text() -> str: ...
```

### StoredFile.json

```python
async def json() -> Any: ...
```

### StoredFile.slice

```python
def slice(start: int | None = None, end: int | None = None) -> FileBytes: ...
```

A range of its bytes, as Python slices them: slice(-500) is the last 500 bytes.

## Scan

```python
@dataclass(frozen=True)
class Scan:
    added: int
    changed: int
    removed: int
    skipped: int  # what it met and could not list: a link, a folder it cannot read, another disk
    count: int
    size: int
```

What a scan found, and what the list holds once it ended.

## FileChange

```python
@dataclass(frozen=True)
class FileChange:
    path: str
    change: Change
    info: FileInfo | None
```

A file's change since a cursor: its path in the directory, and what it carries now, None once removed.

## Changes

```python
@dataclass(frozen=True)
class Changes:
    items: list[FileChange]
    next: str
```

A page of changes in the order the scans wrote them; next is always there.

## Directory

```python
class Directory:
    name: str
```

A directory, or a folder of it.

get, head, list and usage are a set of files' calls with a set of files'
answers, answered from the list the last scan wrote but a get's bytes,
which come from the disk. Directories come from ``store.directory``.

### Directory.folder

```python
def folder(*segments: str | int) -> Self: ...
```

The folder of these segments, one each: ``folder("users", 42)`` is users/42, never users/420.

### Directory.get

```python
async def get(path: str) -> StoredFile | None: ...
```

What the file carries, and its bytes; None when the path holds none.

A file up to about a megabyte comes with them, and a larger one's are
read when they are read, on its ETag, as S3's GET with If-Match reads
them. A directory's file is as a scan listed it and as the disk holds
it now, None when no scan listed it or it is gone; a read of one that
moved since is ConflictError, but in a growing directory, which reads
up to the size now.

### Directory.head

```python
async def head(path: str) -> FileInfo | None: ...
```

What the file carries and none of its bytes; None when the path holds none.

A directory answers what its last scan wrote down, and reads no disk.

### Directory.list

```python
async def list(
    *,
    prefix: str = '',
    after: str | None = None,
    limit: int | None = None,
) -> Page[FileInfo]: ...
```

A page of the files in the folder and in the folders in it, in the byte order of their paths.

### Directory.usage

```python
async def usage() -> Usage: ...
```

The files in the folder and their bytes, as it is now, with a set's ceiling and its evictions.

It renews nothing. A directory's are those its last scan listed.

### Directory.scan

```python
async def scan() -> Scan: ...
```

Walks the folder and writes down what appeared, changed or went since the last scan.

### Directory.changes

```python
async def changes(*, after: str | None = None) -> Changes: ...
```

The changes past a cursor, a page's next, or from the first file the directory listed.

### Directory.forget

```python
async def forget() -> None: ...
```

Removes every file of the list, each told removed, and nothing on the disk.

<!-- Generated by `bun run reference` in web/ from sdk/python/src/tinystore/blobs.py, sdk/python/src/tinystore/directory.py. Edit the doc comments there, not this file. -->
