// The application's files, as docs/guides/blobs/README.md has them: files by path in
// named sets, written whole and replaced whole, over the protocol. A file's
// bytes go in pieces within the credit of the side that takes them, and a
// whole read ends CorruptError before its last piece when its bytes changed.

import { createReadStream } from 'node:fs'

import { currentSignal, withSignal } from './cancel.ts'
import { type Connection, type Idempotence, type Link, pieceOf } from './connection.ts'
import { ClosedError, InvalidError, OutcomeUnknownError, TinystoreError } from './errors.ts'
import { checkName, type Home, handleOn, type Open, type Via, viaLink } from './handles.ts'
import { ConnectionLostError, type Stream, watch } from './session.ts'
import { type Duration, dateOf, ms, unixMs } from './time.ts'
import {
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
} from './wire/protocol.ts'

/** A size in bytes: a number, or text in binary units, 64KiB or 2GiB; '2GB' does not compile. */
export type Size = number | `${number}${'KiB' | 'MiB' | 'GiB' | 'TiB'}`

export interface FilesOptions {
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

/** A bucket of S3, or of a service that speaks as it does: R2, Yandex Object Storage, MinIO. */
export interface S3Options {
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

/** What a write past a set's maxSize does. */
export type WhenFull = 'evict' | 'refuse'

/** What a folder holds now, and the set's ceiling and what it evicted since the store opened. */
export interface FilesUsage {
	count: number
	size: number
	/** undefined when the set keeps no ceiling */
	maxSize: number | undefined
	/** the files the ceiling removed since the store opened */
	evictions: number
	/** the bytes slots hold for files to come, which count toward the ceilings beside size */
	reserved: number
}

/** What a trim removed: its files, and their sizes as usage counts them. */
export interface Trim {
	evictions: number
	freed: number
}

/** What a file carries: what serving it needs. */
export interface FileInfo {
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

export interface FileOptions {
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

export interface ReserveOptions {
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

export interface LinkOptions {
	/** how long the address works: 7 days at most */
	ttl: Duration
	/** the name a browser saves the file under, rather than show it */
	download?: string | undefined
	signal?: AbortSignal | undefined
}

/** What a write takes: text, bytes, a Blob or a file, or a stream of bytes. */
export type Body =
	| string
	| Uint8Array
	| ArrayBuffer
	| Blob
	| ReadableStream<Uint8Array>
	| AsyncIterable<Uint8Array>

/**
 * What a getOrCreate's function gives: the file's bytes as data, or the
 * path of a file of this machine, streamed as it is written; its type and
 * meta win over the call's.
 */
export interface Fill {
	data?: Body | undefined
	path?: string | undefined
	contentType?: string | undefined
	meta?: Record<string, string> | undefined
}

export interface GetOrCreateOptions {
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

export interface FileListOptions {
	/** text within the folder: 'photos/1' finds photos/10.jpg too */
	prefix?: string | undefined
	/** a page's next */
	after?: string | undefined
	/** 1000 at most, and when absent */
	limit?: number | undefined
}

/** A page of a folder's files in the byte order of their paths, and where the next starts. */
export interface FilePage {
	files: FileInfo[]
	/** undefined on the last page */
	next: string | undefined
}

const encoder = new TextEncoder()
const decoder = new TextDecoder()
const nothing = new Uint8Array(0)

/** Files as `store.files` opens them. */
export function openFiles(link: Link, name: string, options?: FilesOptions): Files {
	return new Files(link, name, filesOpen(name, options), [])
}

/** The open of a set of files, kept in the database of the handle `database` when it is given. */
export function filesOpen(name: string, options?: FilesOptions, database?: number): Uint8Array {
	checkName(name, 'files')
	if (options?.ttl !== undefined && options.idle !== undefined) {
		throw new InvalidError(`files ${name}: ttl and idle are one or the other`)
	}
	return BlobsOpen.encode({
		name,
		ttl: options?.ttl === undefined ? undefined : ms(options.ttl),
		maxFileSize: options?.maxFileSize === undefined ? undefined : bytesOf(options.maxFileSize),
		database,
		idle: options?.idle === undefined ? undefined : ms(options.idle),
		maxSize: options?.maxSize === undefined ? undefined : bytesOf(options.maxSize),
		whenFull: options?.whenFull,
		maxFolderSize:
			options?.maxFolderSize === undefined ? undefined : bytesOf(options.maxFolderSize),
		s3:
			options?.s3 === undefined
				? undefined
				: { ...options.s3, keep: options.s3.keep === undefined ? undefined : ms(options.s3.keep) },
	})
}

/** What a transaction needs of a set of files it takes in. */
export interface FilesParts {
	readonly name: string
	readonly open: Open
	/** the database whose file keeps the files; the store's own when undefined */
	readonly home: Home | undefined
	/** the same files, their calls through the transaction's `via` */
	inside(via: Via): Files
}

// a set of files' parts, kept out of its public shape, for db.tx
const parts = new WeakMap<object, FilesParts>()

export function filesParts(handle: object): FilesParts | undefined {
	return parts.get(handle)
}

/** What a transaction needs of a slot it takes in: its files, and its ends through the transaction. */
export interface SlotParts extends Omit<FilesParts, 'inside'> {
	inside(via: Via): TxSlot
}

// a slot's parts, kept out of its public shape, for db.tx
const slots = new WeakMap<object, SlotParts>()

export function slotParts(handle: object): SlotParts | undefined {
	return slots.get(handle)
}

/**
 * A named set of files by path, or a folder of it, whose calls are the
 * folder's: a path in it is the folder's segments and then its own.
 */
export class Files {
	readonly name: string
	readonly #link: Link
	readonly #via: Via
	readonly #open: Open
	readonly #folder: string[]
	readonly #home: Home | undefined
	/** whether its calls go through a database's transaction */
	readonly #inside: boolean

	/**
	 * Files come from `store.files` and `db.files`; inside a database's
	 * transaction, from `tx.with(files)`, whose writes go through the
	 * transaction.
	 */
	constructor(link: Link, name: string, open: Open, folder: string[], home?: Home, via?: Via) {
		this.name = name
		this.#link = link
		this.#via = via ?? home?.via(`files ${name}`) ?? viaLink(link)
		this.#open = open
		this.#folder = folder
		this.#home = home
		this.#inside = via !== undefined
		const inside = (through: Via) => new Files(link, name, open, folder, home, through)
		parts.set(this, { name, open, home, inside })
	}

	/** The folder of these segments, one each: `folder('users', 42)` is users/42, never users/420. */
	folder(...segments: (string | number | bigint)[]): Files {
		const folder = [...this.#folder, ...segments.map(segmentOf)]
		return new Files(
			this.#link,
			this.name,
			this.#open,
			folder,
			this.#home,
			this.#inside ? this.#via : undefined,
		)
	}

	/** Refuses what streams a file's bytes inside a transaction, which takes a put's bytes whole. */
	#outside(what: string): void {
		if (this.#inside) {
			throw new InvalidError(
				`files ${this.name}: ${what} inside a transaction: put a file's bytes whole, and read them after its commit`,
			)
		}
	}

	/**
	 * Writes the file whole and replaces whatever the path held, returning
	 * once it is on disk as the store's durability says. Nobody sees half of
	 * it, while it is written or after a crash.
	 */
	async put(path: string, body: Body, options?: FileOptions): Promise<FileInfo> {
		// a put that returned wrote: only a create writes nothing
		return (await this.#write(path, body, options, false)) as FileInfo
	}

	/** Writes the file only where the path holds none, and says whether it did. */
	async create(path: string, body: Body, options?: Omit<FileOptions, 'ifMatch'>): Promise<boolean> {
		return (await this.#write(path, body, options, true)) !== undefined
	}

	/**
	 * What the file carries, and its bytes: a file up to about a megabyte comes
	 * with them, and a larger one's are read when they are read, on its ETag,
	 * as S3's GET with If-Match reads them. Undefined when the path holds none.
	 */
	async get(path: string): Promise<StoredFile | undefined> {
		const answer = await this.#call(
			'blobs.get',
			handle => BlobsAt.encode({ handle, folder: this.#folder, path }),
			'read',
		)
		// the answer is this call's alone: the file's bytes stay where they came
		const got = BlobsGot.view(answer)
		if (got.info === undefined) {
			return undefined
		}
		const info = infoOf(got.info)
		const bytes = got.bytes ?? nothing
		const whole = bytes.length === info.size ? bytes : undefined
		return new StoredFile(info, whole, (offset, length) =>
			this.#read(path, info.etag, offset, length),
		)
	}

	/** What the file carries and none of its bytes; undefined when the path holds none. */
	async head(path: string): Promise<FileInfo | undefined> {
		const answer = await this.#call(
			'blobs.head',
			handle => BlobsAt.encode({ handle, folder: this.#folder, path }),
			'read',
		)
		const head = BlobsHead.decode(answer)
		return head.info === undefined ? undefined : infoOf(head.info)
	}

	/** Deletes the file, or with ifMatch only that version of it; no file there is not an error. */
	async delete(path: string, options?: { ifMatch?: string | undefined }): Promise<void> {
		await this.#call(
			'blobs.delete',
			handle =>
				BlobsDelete.encode({ handle, folder: this.#folder, path, ifMatch: options?.ifMatch }),
			'write',
		)
	}

	/**
	 * A copy at `to` that shares the bytes, which are not copied. A file at
	 * `to` is ConflictError unless ifMatch names the version to replace.
	 */
	copy(from: string, to: string, options?: { ifMatch?: string | undefined }): Promise<FileInfo> {
		return this.#move('blobs.copy', from, to, options?.ifMatch)
	}

	/**
	 * The file moved to `to` in one write: a file there is ConflictError
	 * unless ifMatch names the version to replace, and none at `from` NotFoundError.
	 */
	rename(from: string, to: string, options?: { ifMatch?: string | undefined }): Promise<FileInfo> {
		return this.#move('blobs.rename', from, to, options?.ifMatch)
	}

	/** Sets when the file expires, a span from now or a moment; says whether there was a file. */
	async expire(path: string, after: Duration | Date): Promise<boolean> {
		const span = after instanceof Date ? Math.max(0, unixMs(after) - Date.now()) : ms(after)
		const answer = await this.#call(
			'blobs.expire',
			handle => BlobsExpire.encode({ handle, folder: this.#folder, path, after: span }),
			'write',
		)
		return BlobsFound.decode(answer).found === true
	}

	/** A page of the files in the folder and in the folders in it, in the byte order of their paths. */
	async list(options?: FileListOptions): Promise<FilePage> {
		const answer = await this.#call(
			'blobs.list',
			handle =>
				BlobsList.encode({
					handle,
					folder: this.#folder,
					prefix: options?.prefix ?? '',
					after: options?.after,
					limit: options?.limit,
				}),
			'read',
		)
		const page = BlobsPage.decode(answer)
		return { files: (page.files ?? []).map(infoOf), next: page.next }
	}

	/** Every file of the folder, a page at a time, holding nothing between pages. */
	async *all(options?: { prefix?: string | undefined }): AsyncGenerator<FileInfo> {
		let after: string | undefined
		for (;;) {
			const page = await this.list({ prefix: options?.prefix, after })
			yield* page.files
			if (page.next === undefined) {
				return
			}
			after = page.next
		}
	}

	/**
	 * The files in the folder and their bytes, as it is now, with the set's
	 * ceiling and what it evicted since the store opened. It renews nothing.
	 */
	async usage(): Promise<FilesUsage> {
		const answer = await this.#call(
			'blobs.usage',
			handle => BlobsFolder.encode({ handle, folder: this.#folder }),
			'read',
		)
		const usage = BlobsUsage.decode(answer)
		return {
			count: usage.count ?? 0,
			size: usage.size ?? 0,
			maxSize: usage.maxSize,
			evictions: usage.evictions ?? 0,
			reserved: usage.reserved ?? 0,
		}
	}

	/**
	 * Changes the set's ceiling for every handle, 'none' removing it; a lower
	 * one evicts at once. With ifCurrent it changes only while the set keeps
	 * that ceiling, and another is ConflictError; one the set keeps already
	 * writes nothing.
	 */
	async setMaxSize(
		size: Size | 'none',
		options?: { ifCurrent?: Size | undefined; whenFull?: WhenFull | undefined },
	): Promise<void> {
		const maxSize = size === 'none' ? undefined : bytesOf(size)
		const ifCurrent = options?.ifCurrent === undefined ? undefined : bytesOf(options.ifCurrent)
		await this.#call(
			'blobs.setMaxSize',
			handle => BlobsSetMaxSize.encode({ handle, maxSize, whenFull: options?.whenFull, ifCurrent }),
			'write',
		)
	}

	/**
	 * Removes files in the eviction's order until the set holds at most `to`,
	 * and leaves its ceiling where it was; a set whose ceiling refuses is InvalidError.
	 */
	async trim(options: { to: Size }): Promise<Trim> {
		const to = bytesOf(options.to)
		const answer = await this.#call(
			'blobs.trim',
			handle => BlobsTrim.encode({ handle, to }),
			'write',
		)
		const trimmed = BlobsTrimmed.decode(answer)
		return { evictions: trimmed.evictions ?? 0, freed: trimmed.freed ?? 0 }
	}

	/** Removes the folder's every file, slot and folder in it, at once for every reader. */
	async clear(): Promise<void> {
		await this.#call(
			'blobs.clear',
			handle => BlobsFolder.encode({ handle, folder: this.#folder }),
			'write',
		)
	}

	/**
	 * Begins a file written a piece at a time, which appears at `commit` and
	 * never before: `await using upload = await files.upload(path)`, and
	 * leaving the block without commit aborts it.
	 */
	async upload(path: string, options?: FileOptions): Promise<Upload> {
		this.#outside('an upload')
		return this.#begin(this.#fields(path, options), options?.signal)
	}

	/**
	 * Holds the place of a file before a byte of it comes: its size counts
	 * toward maxSize and maxFolderSize at once, its bytes land in the slot, and
	 * the slot's `commit` makes them the file. One past a ceiling is
	 * LimitError, and a path that holds a slot already ConflictError.
	 *
	 *     const slot = await files.reserve('report.pdf', { size, hold: '15m', contentType: 'application/pdf' })
	 *     await slot.put(request.body!) // no reader sees it yet
	 *     await slot.commit()
	 */
	async reserve(path: string, options: ReserveOptions): Promise<Slot> {
		const reserve = {
			folder: this.#folder,
			path,
			size: bytesOf(options.size),
			hold: ms(options.hold),
			contentType: options.contentType,
			meta: options.meta,
			ttl: options.ttl === undefined ? undefined : ms(options.ttl),
		}
		const answer = await under(options.signal, () =>
			this.#call('blobs.reserve', handle => BlobsReserve.encode({ ...reserve, handle }), 'write'),
		)
		return this.#slot(BlobsSlot.decode(answer))
	}

	/**
	 * The slot that holds the path, found again after a restart too; undefined
	 * when none does or its hold ran out.
	 */
	async slot(path: string): Promise<Slot | undefined> {
		const answer = await this.#call(
			'blobs.slot',
			handle => BlobsAt.encode({ handle, folder: this.#folder, path }),
			'read',
		)
		const found = BlobsSlotFound.decode(answer).slot
		return found === undefined ? undefined : this.#slot(found)
	}

	/**
	 * An address that reads the file straight from the set's bucket until its
	 * `ttl` ends, whoever has it; undefined when the path holds none. Files on
	 * the store's disk have none: InvalidError.
	 *
	 *     const url = await files.link('42/report.pdf', { ttl: '5m', download: 'Report.pdf' })
	 */
	async link(path: string, options: LinkOptions): Promise<string | undefined> {
		const link = { folder: this.#folder, path, ttl: ms(options.ttl), download: options.download }
		const answer = await under(options.signal, () =>
			this.#call('blobs.link', handle => BlobsLink.encode({ ...link, handle }), 'read'),
		)
		return BlobsLinked.decode(answer).url
	}

	/**
	 * The file at the path, or, on a miss, the one fn's Fill makes. While
	 * one call runs fn, every other getOrCreate of the path, in this process
	 * or another, waits for it and gets the file it wrote. The call claims
	 * the path and the store renews the claim while fn runs, up to
	 * `timeout`; fn's file lands only while the claim still holds the path
	 * and no file is there. A put of the path meanwhile wins, and the calls
	 * get the put's file; a delete ends the claim, fn's file is dropped and
	 * one of the calls runs fn again, so fn may run more than once, as it
	 * may after a lost connection. A throw of fn is this call's own error
	 * and the ConflictError of every call that waited for it, with its
	 * message, or the store's own error as it is; the next call runs fn
	 * again.
	 *
	 *     const page = await pages.getOrCreate(`${hash}.pdf`, async () => ({ data: await convert(doc), contentType: 'application/pdf' }))
	 */
	async getOrCreate(
		path: string,
		fn: () => Fill | Promise<Fill>,
		options?: GetOrCreateOptions,
	): Promise<StoredFile> {
		this.#outside('a getOrCreate')
		this.#via.refuse?.()
		for (;;) {
			const asked = await this.#claim(path, options)
			if (asked instanceof StoredFile) {
				return asked
			}
			const made = await this.#fill(path, asked, fn, options)
			if (made !== undefined) {
				return made
			}
		}
	}

	/** Asks for the path: the file there, or the run the server handed to this client. */
	#claim(path: string, options: GetOrCreateOptions | undefined): Promise<StoredFile | Handed> {
		const signal = options?.signal ?? currentSignal()
		return this.#link.run(
			'read',
			async connection => {
				const handle = await this.#handle(connection)
				const timeout = options?.timeout === undefined ? undefined : ms(options.timeout)
				const claim = BlobsClaim.encode({ handle, folder: this.#folder, path, timeout })
				const stream = await connection.session.open(methods['blobs.getOrCreate'], claim, false)
				const unwatch = watch(signal, stream)
				try {
					const first = await stream.next()
					if (!first.end) {
						return { stream, connection, handle }
					}
					return this.#stored(path, first.body)
				} catch (err) {
					stream.cancel()
					throw err
				} finally {
					unwatch()
				}
			},
			signal,
		)
	}

	/**
	 * Runs fn for a run handed over, lands its file on the run's connection,
	 * and ends the run: the file it made, or undefined to ask again, when the
	 * write was dropped or the connection lost.
	 */
	async #fill(
		path: string,
		run: Handed,
		fn: () => Fill | Promise<Fill>,
		options: GetOrCreateOptions | undefined,
	): Promise<StoredFile | undefined> {
		let fill: Fill
		try {
			fill = await fn()
		} catch (err) {
			await ended(run.stream, failureOf(err)).catch(() => {})
			throw err
		}
		let written: FileInfo | undefined
		try {
			written = await this.#land(path, run, fill, options)
		} catch (err) {
			if (!(await ended(run.stream, failureOf(err)).then(() => true, lost))) {
				return undefined
			}
			throw err
		}
		if (!(await ended(run.stream, undefined).then(() => true, lost))) {
			return undefined
		}
		return written === undefined ? undefined : this.get(path)
	}

	/** Writes a Fill as the run handed on `run.stream` lands it: only while its claim holds the path. */
	async #land(
		path: string,
		run: Handed,
		fill: Fill,
		options: GetOrCreateOptions | undefined,
	): Promise<FileInfo | undefined> {
		if ((fill.data === undefined) === (fill.path === undefined)) {
			throw new InvalidError(
				`files ${this.name}: a getOrCreate's Fill gives data or a path, one of them`,
			)
		}
		const source = fill.path === undefined ? sourceOf(fill.data as Body) : fileSource(fill.path)
		const fields = {
			...this.#fields(path, {
				contentType: fill.contentType ?? options?.contentType,
				meta: fill.meta ?? options?.meta,
				ttl: options?.ttl,
			}),
			contentType: fill.contentType ?? options?.contentType ?? source.contentType,
			size: source.size,
			create: true,
			fill: run.stream.id,
			handle: run.handle,
		}
		const piece = pieceOf(run.connection)
		const whole = await source.whole(piece)
		if (whole !== undefined) {
			const write = BlobsWrite.encode({ ...fields, bytes: whole })
			return writtenOf(await run.connection.session.call(methods['blobs.put'], write))
		}
		const stream = await run.connection.session.open(
			methods['blobs.upload'],
			BlobsWrite.encode(fields),
			false,
		)
		return uploaded(stream, source, piece, undefined)
	}

	/** The file a getOrCreate's stream ended with, as `get` makes it of its answer. */
	#stored(path: string, body: Uint8Array): StoredFile {
		const found = BlobsFilled.decode(body)
		if (found.info === undefined) {
			throw new InvalidError(`files ${this.name}: a getOrCreate that ended without its file`)
		}
		const info = infoOf(found.info)
		const bytes = found.bytes ?? nothing
		const whole = bytes.length === info.size ? bytes : undefined
		return new StoredFile(info, whole, (offset, length) =>
			this.#read(path, info.etag, offset, length),
		)
	}

	/**
	 * A slot of these files. One reserved inside a transaction takes its bytes
	 * after it, so its calls go outside, and `tx.with(slot)` takes it in again.
	 */
	#slot(held: Held): Slot {
		const files = this.#inside
			? new Files(this.#link, this.name, this.#open, this.#folder, this.#home)
			: this
		const at = { folder: this.#folder, path: held.path ?? '', id: held.id ?? 0 }
		const fields = { folder: at.folder, path: at.path, size: held.size ?? 0, slot: at.id }
		return new Slot(held, {
			// a put that returned wrote: only a create writes nothing
			put: async (body, signal) => (await files.#send(sourceOf(body), fields, signal)) as FileInfo,
			upload: () => files.#begin(fields, undefined),
			ask: files.#asking(at, files.#via),
			parts: {
				name: this.name,
				open: this.#open,
				home: this.#home,
				inside: via => endsOf(files.#asking(at, via)),
			},
		})
	}

	/** The calls that name a slot and nothing more, through `via`. */
	#asking(at: { folder: string[]; path: string; id: number }, via: Via): AskSlot {
		return method =>
			via.call(
				methods['blobs.open'],
				this.#open,
				methods[method],
				handle => BlobsSlotAt.encode({ ...at, handle }),
				'write',
			)
	}

	#handle(connection: Connection): Promise<number> {
		return handleOn(connection, methods['blobs.open'], this.#open)
	}

	#call(
		method: keyof typeof methods,
		body: (handle: number) => Uint8Array,
		idempotence: Idempotence,
	): Promise<Uint8Array> {
		return this.#via.call(methods['blobs.open'], this.#open, methods[method], body, idempotence)
	}

	/**
	 * A file's bytes as S3's GET reads them with a range and If-Match: on the
	 * ETag a get gave, ConflictError once the path holds another file or none;
	 * the whole file checked, a range not. Nothing is asked before the first read.
	 */
	#read(
		path: string,
		ifMatch: string,
		offset?: number,
		length?: number,
	): ReadableStream<Uint8Array> {
		const at = { folder: this.#folder, path, ifMatch, offset, length }
		return readStream(this.#link, connection => this.#handle(connection), at)
	}

	async #move(
		method: 'blobs.copy' | 'blobs.rename',
		from: string,
		to: string,
		ifMatch: string | undefined,
	): Promise<FileInfo> {
		const answer = await this.#call(
			method,
			handle => BlobsMove.encode({ handle, folder: this.#folder, from, to, ifMatch }),
			'write',
		)
		return infoOf(BlobsInfo.decode(answer))
	}

	#fields(path: string, options: FileOptions | undefined) {
		return {
			folder: this.#folder,
			path,
			contentType: options?.contentType,
			meta: options?.meta,
			ttl: options?.ttl === undefined ? undefined : ms(options.ttl),
			ifMatch: options?.ifMatch,
			size: options?.size,
		}
	}

	/** Writes a body as a put or a create gives it, its own size and type where they give none. */
	async #write(
		path: string,
		body: Body,
		options: FileOptions | undefined,
		create: boolean,
	): Promise<FileInfo | undefined> {
		const source = sourceOf(body)
		const fields = {
			...this.#fields(path, options),
			contentType: options?.contentType ?? source.contentType,
			size: options?.size ?? source.size,
			create,
		}
		return this.#send(source, fields, options?.signal)
	}

	/** Opens an upload of what `fields` write. */
	async #begin(fields: WriteFields, signal: AbortSignal | undefined): Promise<Upload> {
		this.#via.refuse?.()
		const connection = await this.#link.connection()
		const write = BlobsWrite.encode({ ...fields, handle: await this.#handle(connection) })
		const stream = await connection.session.open(methods['blobs.upload'], write, false)
		return new Upload(stream, pieceOf(connection), signal)
	}

	/**
	 * Writes a body: in one call when it fits a piece, else as an upload over
	 * a stream. What it wrote, nothing when a create found a file.
	 */
	async #send(
		source: Source,
		fields: WriteFields,
		signal: AbortSignal | undefined,
	): Promise<FileInfo | undefined> {
		if (this.#inside) {
			const bytes = await allOf(source)
			const answer = await this.#call(
				'blobs.put',
				handle => BlobsWrite.encode({ ...fields, handle, bytes }),
				'write',
			)
			return writtenOf(answer)
		}
		this.#via.refuse?.()
		return this.#link.run(
			'write',
			async connection => {
				const handle = await this.#handle(connection)
				const piece = pieceOf(connection)
				const whole = await source.whole(piece)
				if (whole !== undefined) {
					const write = BlobsWrite.encode({ ...fields, handle, bytes: whole })
					return writtenOf(await connection.session.call(methods['blobs.put'], write))
				}
				const write = BlobsWrite.encode({ ...fields, handle })
				const stream = await connection.session.open(methods['blobs.upload'], write, false)
				return uploaded(stream, source, piece, signal)
			},
			signal,
		)
	}
}

/**
 * A file written a piece at a time, as `files.upload` begins it: bytes go in
 * with `write`, the file appears at `commit` and never before, and an upload
 * that ends otherwise leaves nothing.
 */
export class Upload implements AsyncDisposable {
	readonly #stream: Stream
	readonly #piece: Uint8Array
	readonly #unwatch: () => void
	#filled = 0
	/** the writes so far, one after another, so that two writes never interleave */
	#writing: Promise<void> = Promise.resolve()
	#done = false

	/** Uploads come from `files.upload`. */
	constructor(stream: Stream, piece: number, signal: AbortSignal | undefined) {
		this.#stream = stream
		this.#piece = new Uint8Array(piece)
		this.#unwatch = watch(signal, stream)
	}

	/** Takes bytes, text as UTF-8, waiting while the server catches up. */
	write(bytes: Uint8Array | string): Promise<void> {
		if (this.#done) {
			return Promise.reject(new InvalidError('the upload has ended'))
		}
		const written = this.#writing.then(() => this.#take(bytes))
		this.#writing = written.catch(() => {})
		return written
	}

	/**
	 * Publishes the file whole, replacing what the path held as `put` does,
	 * once it is on disk as the store's durability says.
	 */
	async commit(): Promise<FileInfo> {
		if (this.#done) {
			throw new InvalidError('the upload has ended')
		}
		this.#done = true
		let ending = false
		try {
			await this.#writing
			ending = true
			await this.#send(true)
			// the RESPONSE that began it, and then the file the commit wrote
			await this.#stream.next()
			return writtenOf((await this.#stream.next()).body) as FileInfo
		} catch (err) {
			throw lostAs(err, ending)
		} finally {
			this.#unwatch()
		}
	}

	/** Ends the upload, which leaves nothing; after `commit` it does nothing. */
	async abort(): Promise<void> {
		if (this.#done) {
			return
		}
		this.#done = true
		this.#stream.cancel()
		this.#unwatch()
	}

	async [Symbol.asyncDispose](): Promise<void> {
		await this.abort()
	}

	async #take(bytes: Uint8Array | string): Promise<void> {
		const chunk = typeof bytes === 'string' ? encoder.encode(bytes) : bytes
		try {
			for (let at = 0; at < chunk.length; ) {
				const taken = Math.min(this.#piece.length - this.#filled, chunk.length - at)
				this.#piece.set(chunk.subarray(at, at + taken), this.#filled)
				this.#filled += taken
				at += taken
				if (this.#filled === this.#piece.length) {
					await this.#send(false)
				}
			}
		} catch (err) {
			throw lostAs(err, false)
		}
	}

	/** Sends what the piece holds, the message a copy of it, so the piece fills again at once. */
	async #send(end: boolean): Promise<void> {
		const body = BlobsPiece.encode({ bytes: this.#piece.subarray(0, this.#filled) })
		this.#filled = 0
		await this.#stream.send(body, end)
	}
}

/** A slot as the wire carries it. */
type Held = ReturnType<typeof BlobsSlot.decode>

/** What a slot's calls send, through the files it was reserved from. */
interface SlotCalls {
	put(body: Body, signal: AbortSignal | undefined): Promise<FileInfo>
	upload(): Promise<Upload>
	ask: AskSlot
	parts: SlotParts
}

/** Makes a call that names a slot and nothing more. */
type AskSlot = (
	method: 'blobs.commit' | 'blobs.cancel' | 'blobs.slotLink' | 'blobs.check',
) => Promise<Uint8Array>

/** A slot inside a database's transaction, from `tx.with(slot)`: its end commits with the rows. */
export interface TxSlot {
	/** Makes the bytes put the file, once the transaction commits. */
	commit(): Promise<FileInfo>
	/** Gives the place back, once the transaction commits. */
	cancel(): Promise<void>
}

function endsOf(ask: AskSlot): TxSlot {
	return {
		commit: async () => infoOf(BlobsInfo.decode(await ask('blobs.commit'))),
		cancel: async () => {
			await ask('blobs.cancel')
		},
	}
}

/**
 * A place held for a file, as `files.reserve` takes it and `files.slot` finds
 * it again: its bytes go in with `put` or `upload`, and `commit` makes them
 * the file. Once its hold ran out its place is anyone's, and its `put` and
 * `commit` are LostError.
 */
export class Slot {
	/** the file's path within the folder it was reserved in */
	readonly path: string
	/** what its body is exactly */
	readonly size: number
	readonly contentType: string
	readonly meta: Record<string, string>
	/** when its hold runs out */
	readonly expires: Date
	readonly #calls: SlotCalls

	/** Slots come from `files.reserve` and `files.slot`. */
	constructor(held: Held, calls: SlotCalls) {
		this.path = held.path ?? ''
		this.size = held.size ?? 0
		this.contentType = held.contentType ?? ''
		this.meta = held.meta ?? {}
		this.expires = new Date(held.expires ?? 0)
		this.#calls = calls
		slots.set(this, calls.parts)
	}

	/**
	 * Lands the file's bytes in the place held, over any put before, and says
	 * what the commit publishes; no reader sees them until then. A body that is
	 * not the slot's size is InvalidError and leaves the slot as it was.
	 */
	put(body: Body, options?: { signal?: AbortSignal | undefined }): Promise<FileInfo> {
		return this.#calls.put(body, options?.signal)
	}

	/**
	 * Begins the file's bytes a piece at a time: they land in the slot at the
	 * upload's `commit`, and the slot's own `commit` makes them the file.
	 */
	upload(): Promise<Upload> {
		return this.#calls.upload()
	}

	/**
	 * Makes the bytes put the file, replacing what the path held. It never
	 * fails for room, which was held; without bytes it is InvalidError and the
	 * slot stays.
	 */
	commit(): Promise<FileInfo> {
		return endsOf(this.#calls.ask).commit()
	}

	/** Gives the place back and lets the bytes put go; a slot that ended already is not an error. */
	cancel(): Promise<void> {
		return endsOf(this.#calls.ask).cancel()
	}

	/**
	 * An address a browser puts the file's bytes to, straight into the set's
	 * bucket, until the hold ends: `fetch(url, { method: 'PUT', body })`, a body
	 * of the slot's size, 5 GiB at most. What it writes after the bytes landed
	 * changes nothing. Files on the store's disk have none: InvalidError.
	 */
	async link(): Promise<string> {
		// a slot's address is always there
		return BlobsLinked.decode(await this.#calls.ask('blobs.slotLink')).url as string
	}

	/**
	 * Whether the slot's bytes are there: those sent to its `link` land in it
	 * here. A `commit` outside a transaction does it by itself, and one inside
	 * needs it before, since no transaction waits for a bucket.
	 */
	async check(): Promise<boolean> {
		return BlobsFound.decode(await this.#calls.ask('blobs.check')).found === true
	}
}

/**
 * Bytes of a file, read when they are read, as a Blob's are: `stream()`, or
 * all of them with `bytes()`, `text()`, `json()` or `arrayBuffer()`, which
 * hold them in memory. Each read is a read of its own.
 */
export class FileBytes {
	readonly size: number
	readonly #stream: () => ReadableStream<Uint8Array>
	/** its bytes when they came with the get, which each read copies once */
	readonly #held: Uint8Array | undefined

	/** File bytes come from `files.get` and `slice`. */
	constructor(size: number, stream: () => ReadableStream<Uint8Array>, held?: Uint8Array) {
		this.size = size
		this.#stream = stream
		this.#held = held
	}

	/** Its bytes as they come, the credit of each given back once it is taken. */
	stream(): ReadableStream<Uint8Array> {
		return this.#stream()
	}

	async bytes(): Promise<Uint8Array<ArrayBuffer>> {
		if (this.#held !== undefined) {
			// a copy, which a Buffer's slice under Node is not
			return new Uint8Array(this.#held)
		}
		let whole = new Uint8Array(this.size)
		let at = 0
		for await (const piece of this.stream() as AsyncIterable<Uint8Array>) {
			// a growing directory's file reads past the size its get gave
			if (at + piece.length > whole.length) {
				const grown = new Uint8Array(Math.max(at + piece.length, whole.length * 2))
				grown.set(whole.subarray(0, at))
				whole = grown
			}
			whole.set(piece, at)
			at += piece.length
		}
		return at === whole.length ? whole : whole.slice(0, at)
	}

	async arrayBuffer(): Promise<ArrayBuffer> {
		return (await this.bytes()).buffer
	}

	async text(): Promise<string> {
		return decoder.decode(await this.bytes())
	}

	async json(): Promise<unknown> {
		return JSON.parse(await this.text())
	}
}

/**
 * A file as `get` found it: what it carries, and its bytes. A whole read is
 * checked against its SHA-256 and fails CorruptError before its last bytes
 * when they changed; `slice` reads a range, which is not checked.
 */
export class StoredFile extends FileBytes implements FileInfo {
	readonly path: string
	readonly etag: string
	readonly contentType: string
	readonly lastModified: Date
	readonly expires: Date | undefined
	readonly meta: Record<string, string>
	/** its bytes when they came with the get */
	readonly #whole: Uint8Array | undefined
	readonly #read: (offset?: number, length?: number) => ReadableStream<Uint8Array>

	/** Stored files come from `files.get`. */
	constructor(
		info: FileInfo,
		whole: Uint8Array | undefined,
		read: (offset?: number, length?: number) => ReadableStream<Uint8Array>,
	) {
		super(info.size, () => (whole === undefined ? read() : streamOf(whole)), whole)
		this.path = info.path
		this.etag = info.etag
		this.contentType = info.contentType
		this.lastModified = info.lastModified
		this.expires = info.expires
		this.meta = info.meta
		this.#whole = whole
		this.#read = read
	}

	/**
	 * A range of its bytes, as Blob.slice takes one: an end left out is the
	 * file's, and a negative place counts back from it, so `slice(-500)` is the
	 * last 500 bytes.
	 */
	slice(start?: number, end?: number): FileBytes {
		const from = placeOf(start, this.size, 0)
		const to = Math.max(from, placeOf(end, this.size, this.size))
		const whole = this.#whole
		if (whole !== undefined) {
			const bytes = whole.subarray(from, to)
			return new FileBytes(bytes.length, () => streamOf(bytes), bytes)
		}
		return new FileBytes(to - from, () => this.#read(from, to - from))
	}
}

/** Where a read of a file's bytes stands, and the ETag it holds to; none holds to no version. */
export interface ReadAt {
	folder: string[]
	path: string
	ifMatch: string | undefined
	offset?: number | undefined
	length?: number | undefined
}

/**
 * A file's bytes as S3's GET reads them with a range and If-Match, on the
 * handle `handle` opens on a connection; nothing is asked before the first read.
 */
export function readStream(
	link: Link,
	handle: (connection: Connection) => Promise<number>,
	at: ReadAt,
): ReadableStream<Uint8Array> {
	let stream: Stream | undefined
	const open = () =>
		link.run('read', async connection => {
			const read = BlobsRead.encode({ ...at, handle: await handle(connection) })
			const opened = await connection.session.open(methods['blobs.read'], read, true)
			return { opened, first: await opened.next() }
		})
	return new ReadableStream<Uint8Array>({
		async pull(controller) {
			try {
				if (stream === undefined) {
					// the RESPONSE's piece is no DATA, so it takes none of the credit
					const { opened, first } = await open()
					stream = opened
					enqueue(controller, first.body)
					if (first.end) {
						controller.close()
					}
					return
				}
				const event = await stream.next()
				if (event.end) {
					controller.close()
					return
				}
				stream.consumed(event.body.length)
				enqueue(controller, event.body)
			} catch (err) {
				controller.error(err)
			}
		},
		cancel() {
			stream?.cancel()
		},
	})
}

/** A place in bytes as Blob.slice reads one: negative from the end, and within the size. */
function placeOf(place: number | undefined, size: number, absent: number): number {
	if (place === undefined) {
		return absent
	}
	const at = Math.trunc(place)
	return at < 0 ? Math.max(size + at, 0) : Math.min(at, size)
}

/** Bytes in hand as a stream, a copy, so that a reader's changes stay its own. */
function streamOf(bytes: Uint8Array): ReadableStream<Uint8Array> {
	return new ReadableStream<Uint8Array>({
		start(controller) {
			if (bytes.length > 0) {
				controller.enqueue(new Uint8Array(bytes))
			}
			controller.close()
		},
	})
}

/** Enqueues a piece's bytes, none when it carries none. */
function enqueue(controller: ReadableStreamDefaultController<Uint8Array>, body: Uint8Array): void {
	const bytes = BlobsPiece.decode(body).bytes ?? nothing
	if (bytes.length > 0) {
		controller.enqueue(bytes)
	}
}

/** Runs a call under a signal of its own, or the caller's when it gives none. */
function under<T>(signal: AbortSignal | undefined, call: () => T): T {
	return signal === undefined ? call() : withSignal(signal, call)
}

/** What a write says of its file, before the handle and the bytes. */
type WriteFields = Omit<Parameters<typeof BlobsWrite.encode>[0], 'handle' | 'bytes'>

/**
 * A body as its bytes come, its size and type when it says them, and whether
 * it reads again from its start for a second try.
 */
interface Source {
	size: number | undefined
	contentType: string | undefined
	replayable: boolean
	chunks(): Iterable<Uint8Array> | AsyncIterable<Uint8Array>
	/** its bytes when they are known to fit a piece, for a write in one call */
	whole(piece: number): Promise<Uint8Array | undefined>
}

function sourceOf(body: Body): Source {
	const bytes =
		typeof body === 'string'
			? encoder.encode(body)
			: body instanceof ArrayBuffer
				? new Uint8Array(body)
				: body
	if (bytes instanceof Uint8Array) {
		return {
			size: bytes.length,
			contentType: undefined,
			replayable: true,
			chunks: () => [bytes],
			whole: async piece => (bytes.length <= piece ? bytes : undefined),
		}
	}
	if (bytes instanceof Blob) {
		const blob = bytes
		return {
			size: blob.size,
			contentType: blob.type === '' ? undefined : blob.type,
			replayable: true,
			chunks: () => blob.stream() as AsyncIterable<Uint8Array>,
			whole: async piece =>
				blob.size <= piece ? new Uint8Array(await blob.arrayBuffer()) : undefined,
		}
	}
	const stream = bytes as AsyncIterable<Uint8Array>
	return {
		size: undefined,
		contentType: undefined,
		replayable: false,
		chunks: () => stream,
		whole: async () => undefined,
	}
}

/** Every byte of a body at once, as a put inside a transaction sends it. */
async function allOf(source: Source): Promise<Uint8Array> {
	const chunks: Uint8Array[] = []
	let size = 0
	for await (const chunk of source.chunks()) {
		chunks.push(chunk)
		size += chunk.length
	}
	if (chunks.length === 1) {
		return chunks[0] as Uint8Array
	}
	const all = new Uint8Array(size)
	let at = 0
	for (const chunk of chunks) {
		all.set(chunk, at)
		at += chunk.length
	}
	return all
}

/**
 * The bytes of chunks again in pieces of `size` bytes, the last shorter. A
 * chunk that holds a whole piece goes as it is, without a copy.
 */
async function* pieces(
	chunks: Iterable<Uint8Array> | AsyncIterable<Uint8Array>,
	size: number,
): AsyncGenerator<Uint8Array> {
	let piece = new Uint8Array(size)
	let filled = 0
	for await (const chunk of chunks) {
		let at = 0
		while (at < chunk.length) {
			if (filled === 0 && chunk.length - at >= size) {
				yield chunk.subarray(at, at + size)
				at += size
				continue
			}
			const taken = Math.min(size - filled, chunk.length - at)
			piece.set(chunk.subarray(at, at + taken), filled)
			filled += taken
			at += taken
			if (filled === size) {
				yield piece
				piece = new Uint8Array(size)
				filled = 0
			}
		}
	}
	if (filled > 0) {
		yield piece.subarray(0, filled)
	}
}

/**
 * Sends an upload's pieces as DATA within the stream's credit, the last
 * ending them, and waits for what the commit wrote. A connection lost before
 * that last DATA left aborted the upload, which left nothing, and a body that
 * reads again goes again on the next connection; lost after it, the
 * commit's outcome is unknown.
 */
async function uploaded(
	stream: Stream,
	source: Source,
	piece: number,
	signal: AbortSignal | undefined,
): Promise<FileInfo | undefined> {
	const unwatch = watch(signal, stream)
	let ending = false
	try {
		let last: Uint8Array | undefined
		for await (const bytes of pieces(source.chunks(), piece)) {
			if (last !== undefined) {
				await stream.send(BlobsPiece.encode({ bytes: last }), false)
			}
			last = bytes
		}
		ending = true
		await stream.send(BlobsPiece.encode({ bytes: last ?? nothing }), true)
		// the RESPONSE that began it, and then what the commit wrote
		await stream.next()
		return writtenOf((await stream.next()).body)
	} catch (err) {
		if (err instanceof ConnectionLostError && !ending && source.replayable) {
			// the server aborted what it had of it, so the whole body goes again
			throw new ConnectionLostError(err.message, false)
		}
		stream.cancel()
		throw lostAs(err, ending)
	} finally {
		unwatch()
	}
}

/** What a lost connection means for an upload: nothing left before its last DATA, unknown after. */
function lostAs(err: unknown, ending: boolean): unknown {
	if (!(err instanceof ConnectionLostError)) {
		return err
	}
	if (ending) {
		return new OutcomeUnknownError(
			`the connection was lost as the upload committed: ${err.message}`,
		)
	}
	return new ClosedError(
		`the connection was lost during the upload, which left nothing: ${err.message}`,
	)
}

/** A run of a getOrCreate the server handed to this client, until its last DATA. */
interface Handed {
	stream: Stream
	connection: Connection
	handle: number
}

/** Ends a run handed over with its last DATA, a failure or none, and waits for the server's end. */
async function ended(
	stream: Stream,
	failure: { code: string; message: string } | undefined,
): Promise<void> {
	await stream.send(BlobsFilled.encode({ failure }), true)
	await stream.next()
}

/** What a run's failure tells the calls that waited for it: a store's error its code, any other conflict. */
function failureOf(err: unknown): { code: string; message: string } {
	const message = err instanceof Error ? err.message : String(err)
	return { code: err instanceof TinystoreError ? err.code : 'conflict', message }
}

/** Whether a run's end failed as its connection was lost, which asks again; any other failure is thrown. */
function lost(err: unknown): false {
	if (err instanceof ConnectionLostError) {
		return false
	}
	throw err
}

/** A file of this machine as a body, read as it is written. */
function fileSource(path: string): Source {
	return {
		size: undefined,
		contentType: undefined,
		replayable: false,
		chunks: () => createReadStream(path) as AsyncIterable<Uint8Array>,
		whole: async () => undefined,
	}
}

function writtenOf(body: Uint8Array): FileInfo | undefined {
	const written = BlobsWritten.decode(body)
	return written.info === undefined ? undefined : infoOf(written.info)
}

export function infoOf(info: ReturnType<typeof BlobsInfo.decode>): FileInfo {
	return {
		path: info.path ?? '',
		size: info.size ?? 0,
		etag: info.etag ?? '',
		contentType: info.contentType ?? '',
		lastModified: new Date(info.lastModified ?? 0),
		expires: dateOf(info.expires),
		meta: info.meta ?? {},
	}
}

/** A folder's segment as text, an integer its decimal spelling; the server refuses one that is not a segment. */
export function segmentOf(segment: string | number | bigint): string {
	if (typeof segment === 'number' && !Number.isSafeInteger(segment)) {
		throw new InvalidError(`the folder segment ${segment}: a segment is text or an integer`)
	}
	return String(segment)
}

const binary: Record<string, number> = { KiB: 2 ** 10, MiB: 2 ** 20, GiB: 2 ** 30, TiB: 2 ** 40 }

/** A size's bytes. '2GB' is refused: it is 10⁹ bytes to some and 2³⁰ to others. */
export function bytesOf(size: Size | string): number {
	if (typeof size === 'number') {
		if (!Number.isSafeInteger(size) || size < 0) {
			throw new InvalidError(`a size of ${size} bytes`)
		}
		return size
	}
	const parts = /^(\d+(?:\.\d+)?)(KiB|MiB|GiB|TiB)$/.exec(size.trim())
	if (parts === null) {
		throw new InvalidError(
			`the size ${JSON.stringify(size)}; write it in bytes, or as 64KiB, 10MiB, 2GiB or 1TiB`,
		)
	}
	return Math.floor(Number(parts[1]) * binary[parts[2]!]!)
}
