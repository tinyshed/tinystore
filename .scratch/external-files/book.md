# directories: the API book

Draft, 15 November 2026, after a newcomer check and, on 16 November, a
second review (both below), before the code. A directory is a folder of the program's on this machine, a film library, a
photo archive, a dataset, which the store lists and reads and never writes.
Today a file is the store's only once its bytes are copied into `blobs/`,
and two terabytes of films are not copied. This book is the API first;
research's `plan/dx.md` has the rules it follows, and the blobs book the
words it keeps. It belongs to the blobs engine: its tables are in
`blobs/blobs.db`, and a file read from a directory is the `StoredFile` a
program already serves.

Nothing here is built. The first version is the scan a program runs or the
store runs on a period; what the system tells about a folder as it changes
is [later](#later).

## What a newcomer learns

| Concept     | In one line                                                                                  |
|-------------|----------------------------------------------------------------------------------------------|
| a directory | a folder of this machine under a name, as `store.directory('movies', { path })` opens it     |
| a scan      | a walk of the folder that writes down what appeared, changed or went since the last one      |
| a path      | text such as `Dune (2021)/Dune.mkv`, relative to the folder, `/` between segments everywhere |
| a change    | `{ path, change, info }`, `change` one of `added`, `changed`, `removed`                      |
| a cursor    | `next` of a page of changes: where the program read to, kept by the program                  |
| not written | `get`, `head`, `list`, `usage`; no `put`, no `delete`: the folder's owner writes it          |

## Open a directory

```ts
const movies = store.directory('movies', { path: 'D:/Movies' })
const photos = store.directory('photos', { path: '/mnt/photos', every: '15m', ignore: ['*.part', '.*'] })
```

```python
movies = store.directory("movies", path="D:/Movies")
photos = store.directory("photos", path="/mnt/photos", every="15m", ignore=["*.part", ".*"])
```

```go
movies, err := blobs.OpenDirectory(store, "movies", "D:/Movies") // *blobs.Directory
photos, err := blobs.OpenDirectory(store, "photos", "/mnt/photos", blobs.Every(15*time.Minute), blobs.Ignore("*.part", ".*"))
```

```rust
let movies = store.directory("movies").path("D:/Movies").open()?;
let photos = store.directory("photos").path("/mnt/photos").every(Duration::from_mins(15)).ignore(["*.part", ".*"]).open()?;
```

- A name is a set of files' name, `[a-z0-9][a-z0-9_-]{0,63}`, and the two
  share it: `store.files('movies')` and `store.directory('movies')` of one
  store is `invalid`.
- `path` is this machine's and is not kept in the store, which moves between
  machines in a backup. A folder that moved to another disk is opened with
  its new path, and its files are the files it listed before, since a file's
  path is relative to the folder.
- Opening walks nothing. A directory opened for the first time lists no file
  until its first scan.
- `every` runs a scan on the store's background work, the first a period
  after the open. Without it the program scans when it chooses, from a job's
  cron or at its start. `background: false` on the store stops it, as it
  stops every engine's.
- `ignore` is names the scan passes over, a file's or a folder's, `*` for
  any run of characters within one name. A folder ignored is not entered.
  There is no pattern of a whole path in the first version.
- `growing: true` is for a folder whose files are written while they are
  read: downloads under way, a camera's recordings. Its reads hold to no
  version ([Read](#read)). Without it a file that changes under a read
  fails the read, as a stored file's does, so that an HTTP range never
  joins two versions of one film.
- A path that is not a folder, or one the process cannot read, fails the
  open `invalid`, naming it.

### Over a server

A program on the machine, in its own process, a private child or a sidecar
of its own user, gives a path with its own rights. A connection that came
with a token gives none: it would read any file the server's user can.

```sh
tinystore serve ./data --listen tls://0.0.0.0:7443 … --directory movies=/mnt/media --directory photos=/mnt/photos
```

```ts
const movies = store.directory('movies') // over a token: the server's own, by its name
```

A token's connection that names a path, or a directory the server was not
given, is `invalid`. `read` lists, reads and follows changes; a scan takes
`data`, since it writes the list.

## Scan

```ts
const scan = await movies.scan() // { added: 3, changed: 1, removed: 0, skipped: 0, count: 1842, size: 2_104_332_118_016 }
```

```python
scan = await movies.scan()  # Scan(added=3, changed=1, removed=0, skipped=0, count=1842, size=2104332118016)
```

```go
scan, err := movies.Scan(ctx) // blobs.Scan{Added, Changed, Removed, Skipped, Count, Size}
```

```rust
let scan = movies.scan()?; // Scan { added, changed, removed, skipped, count, size }
```

- A scan walks the folder and compares each file's size and modification
  time with what the last scan wrote down. A file with either one new is
  `changed`; a file the list did not hold is `added`; a file the list holds
  and the folder does not is `removed`.
- **A file changed with its size and its time both kept is not seen.** This
  is rsync's quick check, and its blind spot: a tool that writes in place
  and sets the time back, or a file system whose times are two seconds
  apart. Reading every byte of two terabytes each scan is the alternative,
  and [hashing](#later) is where it would come.
- **What a scan could not read is not gone.** A folder that is missing or
  unreadable fails the scan `unavailable` and changes nothing: a disk
  unplugged or a share offline must not remove a library. A folder inside
  it that cannot be read keeps the files it listed, and counts in `skipped`.
- The directory's own folder found empty while its list holds files is
  refused the same way, `unavailable`: on Linux a mount point without its
  disk is an empty folder, and no call can tell the two apart. A folder
  that was truly emptied is told with `movies.forget()`, the one call that
  removes every file of the list at once.
- **A scan stays on its folder's disk**, as `find -xdev` does. A folder on
  another file system, a disk or a share mounted inside, is not entered: it
  counts in `skipped`, the store logs it once, and the program opens it as
  a directory of its own. Its files were never listed here, so when its
  disk drops off and leaves an empty folder behind, nothing of this
  directory is told `removed`; the directory of its own finds its top
  folder empty and refuses, as above. Inside one disk a folder that is gone
  or empty is believed, since removing a film's folder is what people do.
- Links are not followed, a symbolic link or a junction: a link is neither
  listed nor entered, so a loop ends and nothing outside the folder is read.
- `skipped` counts what the scan met and could not list: a folder it could
  not read, a link, a folder on another disk, a name that is not text, bytes that are not UTF-8 on
  Unix or half a surrogate pair on Windows, a path past 1 KiB or 16
  segments. The store logs the first of each kind in a scan. What `ignore`
  names is not counted: the program asked for it.
- A name is kept as the disk gives it, byte for byte, and no form of
  Unicode is made another: the name is what opens the file.
- One scan of a directory runs at a time; a second call waits for the first
  and returns its answer. A cancel stops it at the folder it is in, and
  what it wrote stays: the next scan goes on from the list as it is.
- The store writes, renames and removes nothing under the path, and holds
  no file open after a scan.

## Changes

```ts
let cursor = await state.get('movies.cursor') // the program's own, in kv or its database
while (true) {
	const page = await movies.changes({ after: cursor }) // { items, next }
	for (const { path, change, info } of page.items) await catalog.apply(path, change, info)
	if (page.items.length === 0) break
	await state.set('movies.cursor', (cursor = page.next))
}
```

```python
cursor = await state.get("movies.cursor")
while True:
    page = await movies.changes(after=cursor)  # Page(items, next)
    for item in page.items:
        await catalog.apply(item.path, item.change, item.info)
    if not page.items:
        break
    cursor = page.next
    await state.set("movies.cursor", cursor)
```

```go
page, err := movies.Changes(ctx, blobs.After(cursor)) // blobs.Changes{Items, Next}
for _, item := range page.Items {
	err = catalog.Apply(ctx, item.Path, item.Change, item.Info) // blobs.Added, blobs.Changed, blobs.Removed
}
```

```rust
let page = movies.changes().after(&cursor).page()?; // Changes { items, next }
for item in &page.items {
    catalog.apply(&item.path, item.change, item.info.as_ref())?; // Change::Added, Changed, Removed
}
```

- A page is `{ items, next }` as every page is, up to 1000 items, in the
  order the scans wrote them. `next` is always there: with no items it is
  the cursor to ask from after the next scan.
- Without `after` the changes start from the first file the directory ever
  listed: a new program reads the whole library as `added`.
- **Changes keep a copy in step, they are not a log of events.** A path
  is told once for what it is now, however often it changed since the
  cursor: added and then changed is one `added`; changed twice is one
  `changed`; added and removed before the program read is one `removed`,
  which a program that never saw it ignores.
- `info` is the file's `FileInfo`, absent for `removed`.
- A removed file's line is kept 30 days, so that a program that was off for
  a week still hears of it. A cursor older than that fails `too old`: the
  program reads the changes again without `after`, which tells every file
  the directory holds now as `added`, and drops what it kept that was not
  told. That walk needs no snapshot beside it: every row carries the number
  of its last change, so a file that changes or goes while the program
  walks is met again later in the same walk, at its new number.
- The cursor is the program's to keep. Kept in the transaction that applies
  the page, each change is applied once; kept after, a crash between the
  two applies a page again, which a catalog keyed by path takes.

There is no `moved`: a file renamed is `removed` at one path and `added` at
another. [Later](#later) says what would pair them.

## Read

```ts
const file = await movies.get('Dune (2021)/Dune.mkv') // StoredFile | undefined
return new Response(file.slice(start, end).stream(), { status: 206, headers: { etag: file.etag } })

const info = await movies.head('Dune (2021)/Dune.mkv') // FileInfo | undefined
const page = await movies.folder('Dune (2021)').list() // { files, next }
const { count, size } = await movies.usage()
```

```python
file = await movies.get("Dune (2021)/Dune.mkv")  # StoredFile | None
info = await movies.head("Dune (2021)/Dune.mkv")  # FileInfo | None
page = await movies.folder("Dune (2021)").list()  # Page(files, next)
usage = await movies.usage()  # Usage(count, size)
```

```go
file, found, err := movies.Get(ctx, "Dune (2021)/Dune.mkv") // *blobs.StoredFile: io.ReadSeekCloser, io.ReaderAt
http.ServeContent(w, r, "", file.LastModified, file)
info, found, err := movies.Head(ctx, "Dune (2021)/Dune.mkv")
page, err := movies.Folder("Dune (2021)").List(ctx)
```

```rust
let file: Option<StoredFile> = movies.get("Dune (2021)/Dune.mkv")?; // Read + Seek
let info: Option<FileInfo> = movies.head("Dune (2021)/Dune.mkv")?;
let page = movies.folder("Dune (2021)").list().page()?;
```

- These are a set of files' calls with a set of files' answers, so what
  serves a stored file serves a film: ranges, `If-None-Match`, Go's
  `ServeContent`.
- `list`, `head` and `usage` answer from the list the last scan wrote, and
  touch no disk. A file dropped into the folder a minute ago is not there
  until a scan.
- `get` reads the disk. It opens only a path the list holds, and its
  `size`, `lastModified` and `etag` are the file's as `get` opened it,
  which the list may not have yet. A file gone since the scan is
  `undefined`.
- **An ETag here names a version, not the bytes**: the file's size and
  modification time, as `"d-1f4a2c0000-18c3a9e2b7f1d40"`. Two folders'
  copies of one film have two ETags, and the blind spot of a scan is this
  ETag's too. A stored file's ETag stays the SHA-256 of its bytes.
- `contentType` is `application/octet-stream` and `meta` is empty: nobody
  wrote this file through the store. A program that serves it knows its
  types.
- **No read is checked against a hash**: there is none. What a read holds
  to is the version `get` opened. Each piece read looks at the file's size
  and time, one `fstat` of the open file in the program's process and of
  the file it opens over the wire, and a file that moved since `get` fails
  `conflict`, as a stored file replaced since its `get` does. A response
  already streaming ends cut short, never joined from two versions.
- **In a `growing` directory a read holds to no version.** A piece is the
  bytes there when it is read, and brings the file's size and time then, so
  that the reader sees that it moved; a read may go past the size `get`
  gave, up to the size now. A film still arriving plays. What no read can
  tell is which bytes have arrived: a torrent's file is its whole length
  from the start, with zeros where a piece is still missing, and only its
  client knows where.
- The paths are the list's, compared byte for byte: on a disk that folds
  case, `get('dune.mkv')` of a file listed as `Dune.mkv` is `undefined`.

## On nodes

A copy of `blobs.db` on another node carries a directory's list with every
other page, and none of its bytes: a node copies the files the store wrote
under `blobs/objects/`, and a film was never there.

- The path is each node's own, since the store keeps none. A node that
  sees the same folder, a share mounted on both machines, opens the
  directory with its path there and reads the films from its own disk,
  from the list the home scanned. It reads a file only when its size and
  time are the list's: a file of the same name that differs, another film
  or one the home has not scanned yet, is `unavailable`, never served as
  the home's. A `growing` directory, whose files differ by design, is read
  on its home alone.
- A node without the folder opens the directory and lists it; its `get` is
  `unavailable`, naming the folder it was not given.
- A scan writes the list, so it runs on the home of `blobs.db`; `every` on
  a copy runs nothing.

## What a directory does not do

`put`, `create`, `upload`, `copy`, `rename`, `delete`, `expire` and `ttl`
are not there: the type has no such call, and over the wire they are
`invalid`. The scrub passes directories over, and `keepFree` counts nothing
of theirs.

**A backup holds a directory's list and none of its bytes**: the films are
the folder's owner's to keep, and a store's one zip restores what the store
owns. A restored store's directory lists what it listed, and reads nothing
until the program opens it with a path on this machine, since the store
keeps none; the first scan there compares the folder with the list as any
scan does, and a folder that is empty or missing refuses it. The backup's
answer says which directories it holds lists of, beside `keyLeftOut`.

`forget()` removes the list of a folder, every file of it told `removed`,
and nothing on the disk. It is not `clear`, a set of files' word for
removing its files.

## Errors

| Error         | When                                                                              | What to do                         |
|---------------|-----------------------------------------------------------------------------------|------------------------------------|
| `invalid`     | a bad name, path or pattern; a name a set of files has; a path given over a token | fix the call                       |
| `unavailable` | a scan of a folder that is missing, unreadable, or empty while its list is not    | bring the disk back and scan again |
| `unavailable` | on a copy, a file that differs from the list, or a directory without its folder   | read it on the home                |
| `conflict`    | a read of a file that changed since its `get`, in a directory that is not growing | `get` again                        |
| `too old`     | a cursor of changes older than 30 days                                            | read the changes without `after`   |
| `io`          | the disk failed under a read                                                      | read again                         |
| `cancelled`   | a scan cancelled                                                                  | scan again; what it wrote stays    |

Every error names the directory and the path: `directory movies: "Dune (2021)/Dune.mkv": io`.

## Bounds

| What                  | Bound                                     |
|-----------------------|-------------------------------------------|
| a path                | 1 KiB and 16 segments, as a stored file's |
| a page of changes     | 1000 items                                |
| a removed file's line | 30 days                                   |
| `ignore`              | 64 patterns of 256 bytes                  |
| a scan's memory       | a buffer of names, not a folder's entries |
| files of a directory  | none                                      |

## What it promises

Drafts of the lines CONTRACTS.md would take, numbered on from BLOB-09:

- **BLOB-10** The store MUST NOT write, rename or remove anything under a
  directory's path.
- **BLOB-11** A file that appeared, went, or whose size or modification time
  changed MUST be told by the next scan that reads its folder, and a reader
  that follows its cursor, or walks from the start, MUST end with what the
  list holds.
- **BLOB-12** A scan MUST NOT tell a file removed whose folder it could not
  read, MUST NOT enter a folder on another file system, and a scan of a
  missing, unreadable or newly empty folder MUST fail and change nothing.
- **BLOB-13** A read MUST hand back only bytes of the version its `get`
  opened, and fail `conflict` once the file moved; in a `growing` directory
  each piece MUST bring the size and the time of the file as it was read.
  A copy MUST NOT serve a file whose size or time is not the list's.
- **BLOB-14** No read MUST leave the directory's folder, through a link or a
  path, even one swapped for a link between the scan and the read.
- **BLOB-15** A connection that came with a token MUST NOT name a path of
  the server's machine.
- **BLOB-16** A scan's memory MUST NOT follow the number of files.

## What the engine chooses

- The list is a row a file in `blobs.db`, in a table with a rowid: its
  path, size and time, and the number of the change that last touched it,
  which is what a cursor is, with a unique index on the path and one on the
  change number, so that the path is not kept twice. A removed file's row stays, marked, for its
  30 days. No table of events grows with every change.
- A scan sorts a folder's names in memory up to a few thousand, and past
  that reads them a few thousand at a time into a table of its own, which
  SQLite sorts; it walks the sorted names beside the list in one pass,
  folder by folder in the byte order of whole paths. A folder of a
  million files then holds a buffer of names in memory, never the million.
  It writes its differences a thousand rows a commit, so that no write of
  the program's files waits long behind it.
- **A read opens its path a segment at a time, from the folder it opened,
  following no link**: `openat` with `O_NOFOLLOW` on Unix (`openat2`'s
  `RESOLVE_BENEATH` where Linux has it), and on Windows each segment opened
  relative to its parent's handle with `FILE_FLAG_OPEN_REPARSE_POINT`, a
  reparse point refused. A path checked at the scan and swapped for a link
  before the read is refused at the read. std has none of this, so it is a
  new place of `unsafe` or a new dependency (open question 2).
- A folder on another file system is told by its device: `st_dev` on Unix,
  the volume's serial number on Windows, where a volume mounted in a folder
  is a reparse point and never entered anyway.
- The tables are a new step of `blobs.db`'s migrations, so that a release
  before refuses the file rather than read it wrong (the `format-change`
  skill).
- On Windows a file is opened sharing its read, write and delete, as Rust
  opens every file, so that the folder's owner can replace a film while it
  plays. A folder that holds an open file still cannot be renamed there:
  a reader in the program's process holds the film's folder in place while
  it plays, and a reader over the wire, which opens for each piece, does
  not.

## Later

Not in the first version, and each its own decision:

- **The system's own word of a change**, inotify, `ReadDirectoryChangesW`,
  FSEvents: a scan of one folder the moment it changes, where a period is
  minutes late. It is three implementations and their limits, watches per
  user on Linux, a buffer that overflows on Windows, a share that tells
  nothing, and each falls back to the scan, so the scan comes first.
- **Hashes and `moved`.** A background pass that reads each file once and
  keeps its SHA-256 would make a rename one change rather than two, find a
  byte that rotted, and close the scan's blind spot at a month's delay. At a
  disk's 150 MB/s two terabytes are four hours, so it is asked for where a
  directory opens, never by default.
- **A directory in a database**, `db.directory(…)`, whose list commits with
  the program's rows, so that a cursor and a catalog move in one transaction
  without the program keeping the cursor.
- **Writing through**: `delete` and `rename` of a file in the folder, for a
  program that manages what it lists.
- **Files still arriving, in the list.** `growing` lets them be read; a
  download under way is still `changed` at every scan until it ends. A term
  a file must stay unchanged before it is told would quiet that, and is
  wrong for a copy that keeps an old time.
- **Links followed**, for libraries built of them, with the loop and the
  escape each answered.
- **What was passed over, by name**: a list beside the count, for a
  program that shows its user why a film is missing.
- **A scan's progress**, for a first walk of a million files.
- **A read passed home.** A node that holds a copy of `blobs.db` and no
  folder asks the home for the bytes, as it passes a write there today.

## Open, for the owner

1. **The word.** `directory` here. `library` reads well for films and
   photos and oddly for a dataset or a source tree; `mount` is a verb where
   every other handle opens by a noun.
2. **A read that follows no link needs the system's calls**: `openat`
   and `O_NOFOLLOW` through `libc`, already a dependency on Unix, and
   `NtCreateFile` or a reparse point check through `windows-sys`, which only
   the command line links today. Both are a new place of `unsafe` in the
   library, or one dependency that wraps them, such as `rustix` and
   `cap-std`. Either is the owner's.
3. **`get` of a path no scan listed**: `undefined`, as written, so that
   `list` and `get` agree and a link is never read; or read whatever the
   folder holds.
4. **A type from the name**, `.mkv` to `video/x-matroska`: a table of thirty
   lines, and the first product vocabulary in blobs. Written as no.
5. **`every`** in the first version, or the program's own cron alone.
6. **The word `growing`**, for a folder whose files are read while they are
   written; `live` reads as fresher data, `appending` as a log.

Decided:

- 15 November: a file read while it is written, a torrent still arriving or
  a camera's recording, can be read, over the wire as in the program's
  process. 16 November: only in a directory opened `growing`; elsewhere a
  read holds to its version ([Read](#read)).
- 16 November: a disk that shows less is believed inside one file system,
  and a scan does not cross into another. The term `removedAfter` and a
  share of the list are dropped: a delay tells a true removal late and a
  disk off for longer wrong all the same.

## Newcomer check, 15 November

Three Haiku agents with no other context: one said what each of twelve call
sites does, one ranked spellings blind, one reviewed the book as a developer
burned by a media server's scanner.

| They found                                                                          | Change                                                                               |
|-------------------------------------------------------------------------------------|--------------------------------------------------------------------------------------|
| `clear()`: the list or the films? Two of three would not call it on live data       | `forget()`, the blind ranking's first                                                |
| `skipped` read as what `ignore` passed over; a link passed over was counted nowhere | `skipped` is what could not be listed, links among it; ignored names are not counted |
| after `too old` the book sent the program to a cursor `list` does not give          | read the changes without `after`: every file as `added`                              |
| the empty folder rule: the top folder or any?                                       | the top folder alone, said; since 16 November a scan stays on its disk               |
| BLOB-13 "describes the bytes" beside "no read is checked"                           | the promise is the size and time at `get`'s open                                     |
| `get` of a missing file: an error expected, `undefined` given                       | kept, as a set of files' `get`                                                       |
| a film replaced with its size and time kept is never `changed`                      | kept and said; hashes are Later                                                      |
| a file still copying is `added` half written                                        | kept; Later's "files still arriving"                                                 |
| names in NFD from a Mac beside NFC                                                  | kept as the disk gives them, said: the name is what opens the file                   |
| a library over several disks                                                        | a directory a disk; not one handle over many                                         |

Kept as they are: `directory`, second in the blind ranking to `folder`,
which a set of files already uses for a path inside it; `scan`, `changes`,
`every`, `ignore` and `added`, `changed`, `removed`, each first in its
group. `mount`, `sync`, `deleted` and `files(…, { external })` each read as
the store writing the folder.

## Second review, 16 November

GPT read the plan this book was summed up in, with no other context.

| It found                                                                  | Change                                                                                      |
|---------------------------------------------------------------------------|---------------------------------------------------------------------------------------------|
| a disk mounted inside the folder that drops off is told `removed`         | a scan stays on its folder's disk; a disk inside is a directory of its own                  |
| `removedAfter` only puts the mistake off                                  | dropped                                                                                     |
| a range of a film replaced while it plays joins two versions              | a read holds to its version and fails `conflict`; `growing` is asked for where it opens     |
| a path swapped for a link between the scan and the read leaves the folder | a read opens a segment at a time from the folder, following no link; BLOB-14 says so        |
| one folder of a million files is not bounded memory                       | a folder's names go through a sorted table of the scan's, a buffer at a time                |
| a copy with another file under the same name serves it as the home's      | a copy reads only a file whose size and time are the list's                                 |
| a restore lists films its disk may not hold                               | said: the list is restored, the bytes are the owner's, nothing reads before a path is given |
| "told once" beside "collapsed to what it is now"                          | changes keep a copy in step and are not a log of events, said; BLOB-11 says what it ends at |

Already in the book, which the plan's summary left out: after `too old` a
walk from the start tells every file and the program drops what was not
told, so a film removed while it was away does not stay; that walk is
consistent without a snapshot, since a row that changes is met again later;
`forget()` is the call that empties a list on purpose; a name that is not
UTF-8 is passed over and counted in `skipped`.

Its verdict on the call sites: keep `store.directory` as it is; the
argument is about what it guarantees, not its shape.

## What the round measured, 16 November

Research's `tinystore/reports/dir-scan-2026-11-16.md` (research `dd2dee9`):
a prototype of this scan, std and rusqlite, on a Ryzen 7 7700 with a Samsung
990 PRO, Windows 11 26300 NTFS natively and ext4 on a Docker volume in WSL2,
5 to 7 runs, medians in seconds.

| 1,000,000 files                   | NTFS, warm | ext4, warm | ext4, cold |
|-----------------------------------|------------|------------|------------|
| a bare walk                       | 2.36       | 2.04       | 22.1       |
| the first scan, every row written | 13.1       | 7.98       | 26.8       |
| a scan that finds nothing         | 4.40       | 3.44       | 23.7       |
| a scan that finds 1 % changed     | 4.80       | 4.59       | 20.0       |
| peak memory of the scan, MiB      | 7.5        | 6.2        |            |

- **`every: '15m'` is cheap**: a scan that finds nothing over a million
  files is 0.4–0.5 % of a core warm and about 1.4 % cold; `'1m'` would be
  6–7 %. The default stays none, and the guide says a period is minutes.
- **The sorted table bounds memory**, 6–9 MiB at any count, and costs 35–55
  % of a scan against sorting in memory, which held 60 bytes a name, 6 MiB
  more for one folder of 100,000. So a folder's names sort in memory up to a
  few thousand and go to the table past that; the crossover is not measured.
- **The list is 275 bytes a file**: 142 its table, 133 the index by change
  number, which in a table without rowid carries the whole path again. A
  table with a rowid, a unique index on `(directory, path)` and the index by
  change number on the rowid saves about 100 bytes a file; not measured.
- **Not crossing a file system works**: a tmpfs mounted over a folder and a
  link beside it were both passed over, and none of the 974 files under the
  mount was told `removed`.
- Not measured: Windows cold, which needs a reboot; APFS and an SMB share,
  which this machine has not; and ext4 "cold" is the VM's cache dropped,
  while Windows may still hold its disk file.

## Slices

1. The core: the migration, `directory`, `scan` with its sorted table
   and its disk's bound, the opener that follows no link on three systems,
   `list`, `head`, `get` with versions and `growing`, `usage`, `forget`,
   `changes`, with tests naming BLOB-10 to BLOB-16 but the wire's.
2. `every`, the removed lines' upkeep, the store's own metrics of a scan.
3. The wire and `serve --directory`, the command line's `files` beside it.
4. Bun and Node, Python, Go.
5. The guide, `docs/guides/blobs/directories.md`, CONTRACTS.md, AGENTS.md's
   row.

Not measured: three to four weeks for the five, after the round. The
opener and the scan's sorted table are the week the second review added.
It ships whole, in one release of its own, never half its calls.

## Approved, 16 November

The owner put external directories in 0.9.0 and left the names and the open
calls to me once the newcomer check had run. Approved: `store.directory`,
`scan`, `changes`, `list`, `head`, `get`, `usage`, `forget`, `every`,
`ignore`, `growing`; `get` of a path no scan listed is absent; no type from a
file's name; `every` in the first version, none by default. The opener that
follows no link is the library's own `unsafe`, in one module, through `libc`
on Unix and `windows-sys` on Windows, where the command line already links
the release tokio builds: a tenth place of `unsafe`, which AGENTS.md's list
gains, rather than a dependency that wraps more than is needed.
- **A scan by descriptors.** The first version's scan walks by paths, so a
  folder swapped for a link while a scan walks it can list names from
  outside the folder; reading them is refused, since a read follows no
  link. A scan that opens each folder from its parent's handle, as a read
  does, would list nothing outside it.
