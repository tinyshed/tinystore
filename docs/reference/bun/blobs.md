# Blobs API for Bun and Node

Every public class, function and type of the Blobs engine in `@tinyshed/tinystore`, generated from its source. The [Blobs guide](../../guides/blobs/README.md) explains how to use them, and the [Python](../python/blobs.md), [Go](../go/blobs.md) and [Rust](../rust/blobs.md) pages list the same API.

## Size

```ts
type Size = number | `${number}${'KiB' | 'MiB' | 'GiB' | 'TiB'}`
```

A size in bytes: a number, or text in binary units, 64KiB or 2GiB; '2GB' does not compile.

## FilesOptions

```ts
interface FilesOptions {
    /** the term of every file written without its own, from its write; not a ceiling */
    ttl?: Duration | undefined
    /** the term of every file written without its own, from its last get or head; not beside ttl */
    idle?: Duration | undefined
    /** the largest file a write may leave: past it, a write is refused and leaves nothing */
    maxFileSize?: Size | undefined
    /**
     * the most the set's files hold together, kept in the set: a write past it
     * removes the files used least recently, and an open with another is ConflictError
     */
    maxSize?: Size | undefined
    /** what a write past maxSize does: 'evict', the default, or 'refuse', a LimitError that removes nothing */
    whenFull?: WhenFull | undefined
    /**
     * the most each folder directly in the set may hold, its files and its
     * slots together, for writes through this handle: past it a write is
     * LimitError and removes nothing
     */
    maxFolderSize?: Size | undefined
    /**
     * keeps the files' bytes in a bucket of S3, their rows here as ever: the
     * set remembers which bucket and never its keys. A set that holds files on
     * the store's disk takes no bucket, and one of another is ConflictError
     */
    s3?: S3Options | undefined
}
```

## S3Options

```ts
interface S3Options {
    /** the service's address, `https://s3.eu-west-1.amazonaws.com` */
    endpoint: string
    bucket: string
    /** the region requests are signed for: us-east-1 when absent */
    region?: string | undefined
    /** what every object's key starts with, `prod/`, so that several stores share a bucket */
    prefix?: string | undefined
    accessKey: string
    secretKey: string
    /** how long an object stays once no file names it, for the backups that do: 7 days when absent */
    keep?: Duration | undefined
    /** takes the prefix over from the store that wrote it first, for one restored in its place */
    adopt?: boolean | undefined
}
```

A bucket of S3, or of a service that speaks as it does: R2, Yandex Object Storage, MinIO.

## WhenFull

```ts
type WhenFull = 'evict' | 'refuse'
```

What a write past a set's maxSize does.

## FilesUsage

```ts
interface FilesUsage {
    count: number
    size: number
    /** undefined when the set keeps no ceiling */
    maxSize: number | undefined
    /** the files the ceiling removed since the store opened */
    evictions: number
    /** the bytes slots hold for files to come, which count toward the ceilings beside size */
    reserved: number
}
```

What a folder holds now, and the set's ceiling and what it evicted since the store opened.

## Trim

```ts
interface Trim {
    evictions: number
    freed: number
}
```

What a trim removed: its files, and their sizes as usage counts them.

## FileInfo

```ts
interface FileInfo {
    /** its path within the folder it was asked from */
    path: string
    size: number
    /** the SHA-256 of its bytes in hex, quoted, as an HTTP ETag is */
    etag: string
    contentType: string
    lastModified: Date
    /** undefined for a file that does not expire */
    expires: Date | undefined
    meta: Record<string, string>
}
```

What a file carries: what serving it needs.

## FileOptions

```ts
interface FileOptions {
    contentType?: string | undefined
    meta?: Record<string, string> | undefined
    /** the file's own term, from this write */
    ttl?: Duration | undefined
    /** the ETag of the one file this write may replace: another is ConflictError */
    ifMatch?: string | undefined
    /** the body's length: one longer or shorter is refused and leaves nothing */
    size?: number | undefined
    signal?: AbortSignal | undefined
}
```

## ReserveOptions

```ts
interface ReserveOptions {
    /** what the file's body is exactly: one longer or shorter is refused */
    size: Size
    /** how long the place is held: a little longer than the slowest upload to accept */
    hold: Duration
    contentType?: string | undefined
    meta?: Record<string, string> | undefined
    /** the file's own term, from its commit */
    ttl?: Duration | undefined
    signal?: AbortSignal | undefined
}
```

## LinkOptions

```ts
interface LinkOptions {
    /** how long the address works: 7 days at most */
    ttl: Duration
    /** the name a browser saves the file under, rather than show it */
    download?: string | undefined
    signal?: AbortSignal | undefined
}
```

## Body

```ts
type Body = string | Uint8Array | ArrayBuffer | Blob | ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>
```

What a write takes: text, bytes, a Blob or a file, or a stream of bytes.

## Fill

```ts
interface Fill {
    data?: Body | undefined
    path?: string | undefined
    contentType?: string | undefined
    meta?: Record<string, string> | undefined
}
```

What a getOrCreate's function gives: the file's bytes as data, or the
path of a file of this machine, streamed as it is written; its type and
meta win over the call's.

## GetOrCreateOptions

```ts
interface GetOrCreateOptions {
    /** the file's type when the function gives none */
    contentType?: string | undefined
    /** the file's meta when the function gives none */
    meta?: Record<string, string> | undefined
    /** the file's own term, from its write */
    ttl?: Duration | undefined
    /** how long the claim of the path is renewed while the function runs: 10 minutes when absent */
    timeout?: Duration | undefined
    /** stops this call's wait; a run it waits for goes on */
    signal?: AbortSignal | undefined
}
```

## FileListOptions

```ts
interface FileListOptions {
    /** text within the folder: 'photos/1' finds photos/10.jpg too */
    prefix?: string | undefined
    /** a page's next */
    after?: string | undefined
    /** 1000 at most, and when absent */
    limit?: number | undefined
}
```

## FilePage

```ts
interface FilePage {
    files: FileInfo[]
    /** undefined on the last page */
    next: string | undefined
}
```

A page of a folder's files in the byte order of their paths, and where the next starts.

## Files

```ts
class Files {
    readonly name: string
}
```

A named set of files by path, or a folder of it, whose calls are the
folder's: a path in it is the folder's segments and then its own.

### Files.folder

```ts
folder(...segments: (string | number | bigint)[]): Files
```

The folder of these segments, one each: `folder('users', 42)` is users/42, never users/420.

### Files.put

```ts
put(path: string, body: Body, options?: FileOptions): Promise<FileInfo>
```

Writes the file whole and replaces whatever the path held, returning
once it is on disk as the store's durability says. Nobody sees half of
it, while it is written or after a crash.

### Files.create

```ts
create(path: string, body: Body, options?: Omit<FileOptions, 'ifMatch'>): Promise<boolean>
```

Writes the file only where the path holds none, and says whether it did.

### Files.get

```ts
get(path: string): Promise<StoredFile | undefined>
```

What the file carries, and its bytes: a file up to about a megabyte comes
with them, and a larger one's are read when they are read, on its ETag,
as S3's GET with If-Match reads them. Undefined when the path holds none.

### Files.head

```ts
head(path: string): Promise<FileInfo | undefined>
```

What the file carries and none of its bytes; undefined when the path holds none.

### Files.delete

```ts
delete(path: string, options?: {
        ifMatch?: string | undefined
    }): Promise<void>
```

Deletes the file, or with ifMatch only that version of it; no file there is not an error.

### Files.copy

```ts
copy(from: string, to: string, options?: {
        ifMatch?: string | undefined
    }): Promise<FileInfo>
```

A copy at `to` that shares the bytes, which are not copied. A file at
`to` is ConflictError unless ifMatch names the version to replace.

### Files.rename

```ts
rename(from: string, to: string, options?: {
        ifMatch?: string | undefined
    }): Promise<FileInfo>
```

The file moved to `to` in one write: a file there is ConflictError
unless ifMatch names the version to replace, and none at `from` NotFoundError.

### Files.expire

```ts
expire(path: string, after: Duration | Date): Promise<boolean>
```

Sets when the file expires, a span from now or a moment; says whether there was a file.

### Files.list

```ts
list(options?: FileListOptions): Promise<FilePage>
```

A page of the files in the folder and in the folders in it, in the byte order of their paths.

### Files.all

```ts
all(options?: {
        prefix?: string | undefined
    }): AsyncGenerator<FileInfo>
```

Every file of the folder, a page at a time, holding nothing between pages.

### Files.usage

```ts
usage(): Promise<FilesUsage>
```

The files in the folder and their bytes, as it is now, with the set's
ceiling and what it evicted since the store opened. It renews nothing.

### Files.setMaxSize

```ts
setMaxSize(size: Size | 'none', options?: {
        ifCurrent?: Size | undefined
        whenFull?: WhenFull | undefined
    }): Promise<void>
```

Changes the set's ceiling for every handle, 'none' removing it; a lower
one evicts at once. With ifCurrent it changes only while the set keeps
that ceiling, and another is ConflictError; one the set keeps already
writes nothing.

### Files.trim

```ts
trim(options: {
        to: Size
    }): Promise<Trim>
```

Removes files in the eviction's order until the set holds at most `to`,
and leaves its ceiling where it was; a set whose ceiling refuses is InvalidError.

### Files.clear

```ts
clear(): Promise<void>
```

Removes the folder's every file, slot and folder in it, at once for every reader.

### Files.upload

```ts
upload(path: string, options?: FileOptions): Promise<Upload>
```

Begins a file written a piece at a time, which appears at `commit` and
never before: `await using upload = await files.upload(path)`, and
leaving the block without commit aborts it.

### Files.reserve

```ts
reserve(path: string, options: ReserveOptions): Promise<Slot>
```

Holds the place of a file before a byte of it comes: its size counts
toward maxSize and maxFolderSize at once, its bytes land in the slot, and
the slot's `commit` makes them the file. One past a ceiling is
LimitError, and a path that holds a slot already ConflictError.

    const slot = await files.reserve('report.pdf', { size, hold: '15m', contentType: 'application/pdf' })
    await slot.put(request.body!) // no reader sees it yet
    await slot.commit()

### Files.slot

```ts
slot(path: string): Promise<Slot | undefined>
```

The slot that holds the path, found again after a restart too; undefined
when none does or its hold ran out.

### Files.link

```ts
link(path: string, options: LinkOptions): Promise<string | undefined>
```

An address that reads the file straight from the set's bucket until its
`ttl` ends, whoever has it; undefined when the path holds none. Files on
the store's disk have none: InvalidError.

    const url = await files.link('42/report.pdf', { ttl: '5m', download: 'Report.pdf' })

### Files.getOrCreate

```ts
getOrCreate(path: string, fn: () => Fill | Promise<Fill>, options?: GetOrCreateOptions): Promise<StoredFile>
```

The file at the path, or, on a miss, the one fn's Fill makes. While
one call runs fn, every other getOrCreate of the path, in this process
or another, waits for it and gets the file it wrote. The call claims
the path and the store renews the claim while fn runs, up to
`timeout`; fn's file lands only while the claim still holds the path
and no file is there. A put of the path meanwhile wins, and the calls
get the put's file; a delete ends the claim, fn's file is dropped and
one of the calls runs fn again, so fn may run more than once, as it
may after a lost connection. A throw of fn is this call's own error
and the ConflictError of every call that waited for it, with its
message, or the store's own error as it is; the next call runs fn
again.

    const page = await pages.getOrCreate(`${hash}.pdf`, async () => ({ data: await convert(doc), contentType: 'application/pdf' }))

## Upload

```ts
class Upload implements AsyncDisposable {}
```

A file written a piece at a time, as `files.upload` begins it: bytes go in
with `write`, the file appears at `commit` and never before, and an upload
that ends otherwise leaves nothing.

### Upload.write

```ts
write(bytes: Uint8Array | string): Promise<void>
```

Takes bytes, text as UTF-8, waiting while the server catches up.

### Upload.commit

```ts
commit(): Promise<FileInfo>
```

Publishes the file whole, replacing what the path held as `put` does,
once it is on disk as the store's durability says.

### Upload.abort

```ts
abort(): Promise<void>
```

Ends the upload, which leaves nothing; after `commit` it does nothing.

### Upload.[Symbol.asyncDispose]

```ts
[Symbol.asyncDispose](): Promise<void>
```

## TxSlot

```ts
interface TxSlot {
    /** Makes the bytes put the file, once the transaction commits. */
    commit(): Promise<FileInfo>
    /** Gives the place back, once the transaction commits. */
    cancel(): Promise<void>
}
```

A slot inside a database's transaction, from `tx.with(slot)`: its end commits with the rows.

## Slot

```ts
class Slot {
    readonly path: string
    readonly size: number
    readonly contentType: string
    readonly meta: Record<string, string>
    readonly expires: Date
}
```

A place held for a file, as `files.reserve` takes it and `files.slot` finds
it again: its bytes go in with `put` or `upload`, and `commit` makes them
the file. Once its hold ran out its place is anyone's, and its `put` and
`commit` are LostError.

### Slot.put

```ts
put(body: Body, options?: {
        signal?: AbortSignal | undefined
    }): Promise<FileInfo>
```

Lands the file's bytes in the place held, over any put before, and says
what the commit publishes; no reader sees them until then. A body that is
not the slot's size is InvalidError and leaves the slot as it was.

### Slot.upload

```ts
upload(): Promise<Upload>
```

Begins the file's bytes a piece at a time: they land in the slot at the
upload's `commit`, and the slot's own `commit` makes them the file.

### Slot.commit

```ts
commit(): Promise<FileInfo>
```

Makes the bytes put the file, replacing what the path held. It never
fails for room, which was held; without bytes it is InvalidError and the
slot stays.

### Slot.cancel

```ts
cancel(): Promise<void>
```

Gives the place back and lets the bytes put go; a slot that ended already is not an error.

### Slot.link

```ts
link(): Promise<string>
```

An address a browser puts the file's bytes to, straight into the set's
bucket, until the hold ends: `fetch(url, { method: 'PUT', body })`, a body
of the slot's size, 5 GiB at most. What it writes after the bytes landed
changes nothing. Files on the store's disk have none: InvalidError.

### Slot.check

```ts
check(): Promise<boolean>
```

Whether the slot's bytes are there: those sent to its `link` land in it
here. A `commit` outside a transaction does it by itself, and one inside
needs it before, since no transaction waits for a bucket.

## FileBytes

```ts
class FileBytes {
    readonly size: number
}
```

Bytes of a file, read when they are read, as a Blob's are: `stream()`, or
all of them with `bytes()`, `text()`, `json()` or `arrayBuffer()`, which
hold them in memory. Each read is a read of its own.

### FileBytes.stream

```ts
stream(): ReadableStream<Uint8Array>
```

Its bytes as they come, the credit of each given back once it is taken.

### FileBytes.bytes

```ts
bytes(): Promise<Uint8Array<ArrayBuffer>>
```

### FileBytes.arrayBuffer

```ts
arrayBuffer(): Promise<ArrayBuffer>
```

### FileBytes.text

```ts
text(): Promise<string>
```

### FileBytes.json

```ts
json(): Promise<unknown>
```

## StoredFile

```ts
class StoredFile extends FileBytes implements FileInfo {
    readonly path: string
    readonly etag: string
    readonly contentType: string
    readonly lastModified: Date
    readonly expires: Date | undefined
    readonly meta: Record<string, string>
}
```

A file as `get` found it: what it carries, and its bytes. A whole read is
checked against its SHA-256 and fails CorruptError before its last bytes
when they changed; `slice` reads a range, which is not checked.

### StoredFile.slice

```ts
slice(start?: number, end?: number): FileBytes
```

A range of its bytes, as Blob.slice takes one: an end left out is the
file's, and a negative place counts back from it, so `slice(-500)` is the
last 500 bytes.

<!-- Generated by `bun run reference` in web/ from sdk/js/src/blobs.ts. Edit the doc comments there, not this file. -->
