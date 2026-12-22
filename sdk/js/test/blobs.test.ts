// files as docs/guides/blobs/README.md has them over the protocol, through each way a
// store is reached: writes in one call and in pieces, whole reads checked,
// folders, conditions, copies, expiry, and uploads that appear at their
// commit and leave nothing otherwise.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { createHash } from 'node:crypto'
import {
	existsSync,
	mkdtempSync,
	readdirSync,
	readFileSync,
	statSync,
	writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import {
	ConflictError,
	CorruptError,
	InvalidError,
	LimitError,
	LostError,
	NotFoundError,
	type Size,
	type Store,
} from '../src/index.ts'
import { caught, removed, ways } from './ways.ts'

function pattern(n: number, seed = 7): Uint8Array<ArrayBuffer> {
	return Uint8Array.from({ length: n }, (_, i) => (i * 31 + seed) & 0xff)
}

function joined(chunks: Uint8Array[]): Uint8Array<ArrayBuffer> {
	const whole = new Uint8Array(chunks.reduce((n, chunk) => n + chunk.length, 0))
	let at = 0
	for (const chunk of chunks) {
		whole.set(chunk, at)
		at += chunk.length
	}
	return whole
}

/** A term's end as the server set it, within a minute of what the test expects. */
function about(expires: Date | undefined, from: number, term: number): boolean {
	return expires !== undefined && Math.abs(expires.getTime() - (from + term)) < 60_000
}

const hour = 3_600_000

for (const way of ways) {
	describe.skipIf(!way.ready)(`files through ${way.name}`, () => {
		let dir: string
		let store: Store

		beforeAll(async () => {
			dir = mkdtempSync(join(tmpdir(), 'tinystore-files-'))
			store = await way.open(dir)
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await removed(dir)
		})

		test('a file comes back byte for byte, empty, inline, in one call and in pieces', async () => {
			const sizes = store.files('sizes')
			for (const size of [0, 1, 16 << 10, 70_000, (3 << 20) + 17]) {
				const bytes = pattern(size)
				const put = await sizes.put(`f${size}`, bytes)
				expect(put.size).toBe(size)
				expect(put.etag).toBe(`"${createHash('sha256').update(bytes).digest('hex')}"`)
				expect(put.contentType).toBe('application/octet-stream')
				expect(await sizes.head(`f${size}`)).toEqual(put)
				const file = await sizes.get(`f${size}`)
				expect(file?.etag).toBe(put.etag)
				expect(await file?.bytes()).toEqual(bytes)
			}
			expect(await sizes.get('nothing')).toBeUndefined()
			expect(await sizes.head('nothing')).toBeUndefined()
		})

		test("each read of a file's bytes is its own, the bytes changed in one in no other", async () => {
			const sizes = store.files('own')
			const bytes = pattern(1 << 20)
			await sizes.put('a', bytes)
			const file = (await sizes.get('a'))!
			const first = await file.bytes()
			first.fill(0)
			expect(await file.bytes()).toEqual(bytes)
			const buffer = await file.arrayBuffer()
			expect(buffer.byteLength).toBe(bytes.length)
			expect(new Uint8Array(buffer)).toEqual(bytes)
			const part = file.slice(10, 20)
			const piece = await part.bytes()
			piece.fill(0)
			expect(await part.bytes()).toEqual(bytes.slice(10, 20))
		})

		test('a Blob gives its type, and a stream of unknown length goes in pieces', async () => {
			const bodies = store.files('bodies')
			const note = await bodies.put('note.txt', new Blob(['hello'], { type: 'text/plain' }))
			// Bun spells a Blob's text type with its charset, and the file keeps it so
			expect(note.contentType).toStartWith('text/plain')
			expect(await (await bodies.get('note.txt'))?.text()).toBe('hello')

			const chunks = [pattern(100_000), pattern(3), pattern(3 << 20, 11)]
			async function* iterated() {
				yield* chunks
			}
			const put = await bodies.put('iterated.bin', iterated(), {
				contentType: 'application/x-test',
			})
			expect(put.size).toBe(joined(chunks).length)
			const iteratedFile = await bodies.get('iterated.bin')
			expect(iteratedFile?.contentType).toBe('application/x-test')
			expect(await iteratedFile?.bytes()).toEqual(joined(chunks))

			const left = [...chunks]
			const stream = new ReadableStream<Uint8Array>({
				pull(controller) {
					const next = left.shift()
					if (next === undefined) {
						controller.close()
						return
					}
					controller.enqueue(next)
				},
			})
			await bodies.put('streamed.bin', stream)
			const read: Uint8Array[] = []
			for await (const piece of (await bodies.get('streamed.bin'))!.stream()) {
				read.push(piece)
			}
			expect(joined(read)).toEqual(joined(chunks))

			await bodies.put('data.json', JSON.stringify({ a: 1 }), { meta: { name: 'Data.json' } })
			const data = await bodies.get('data.json')
			expect(data?.meta).toEqual({ name: 'Data.json' })
			expect(await data?.json()).toEqual({ a: 1 })
			expect(await data?.text()).toBe('{"a":1}')
		})

		test('a small file keeps the bytes its get brought, and a large one read after a replace is ConflictError', async () => {
			const kept = store.files('kept-bytes')
			await kept.put('small.txt', 'first')
			const small = await kept.get('small.txt')
			await kept.put('small.txt', 'second')
			await kept.delete('small.txt')
			expect(await small?.text()).toBe('first')

			const large = pattern(3 << 20)
			await kept.put('large.bin', large)
			const file = await kept.get('large.bin')
			expect(await file?.bytes()).toEqual(large)
			expect(await file?.bytes()).toEqual(large)
			await kept.put('large.bin', pattern(5))
			expect(await caught(file!.bytes())).toBeInstanceOf(ConflictError)
			await kept.delete('large.bin')
			expect(await caught(file!.slice(0, 10).bytes())).toBeInstanceOf(ConflictError)
		})

		test('slice reads a range as Blob.slice takes one, from a large file or a small one', async () => {
			const videos = store.files('videos')
			const film = pattern(5 << 20, 13)
			await videos.put('film.mp4', film)
			const file = (await videos.get('film.mp4'))!
			expect(await file.slice(1_000_000, 4_000_000).bytes()).toEqual(
				film.slice(1_000_000, 4_000_000),
			)
			expect(await file.slice(-500).bytes()).toEqual(film.slice(-500))
			expect(file.slice(10, 5).size).toBe(0)
			expect(await file.slice(film.length + 10).bytes()).toEqual(new Uint8Array(0))

			await videos.put('note.txt', 'hello world')
			const note = (await videos.get('note.txt'))!
			expect(await note.slice(6).text()).toBe('world')
			expect(await note.slice(-5, -1).text()).toBe('worl')
		})

		test('a folder is whole segments, listed, counted and cleared', async () => {
			const media = store.files('media')
			await media.folder('users', 42).put('photos/1.jpg', 'one')
			expect(await (await media.get('users/42/photos/1.jpg'))?.text()).toBe('one')
			await media.put('users/42/photos/10.jpg', 'ten')
			await media.put('users/420/photos/1.jpg', 'other')
			const user = media.folder('users', 42)

			const page = await user.list({ prefix: 'photos/1' })
			expect(page.files.map(file => file.path)).toEqual(['photos/1.jpg', 'photos/10.jpg'])
			expect(page.next).toBeUndefined()
			const first = await user.list({ limit: 1 })
			expect(first.files.map(file => file.path)).toEqual(['photos/1.jpg'])
			const rest = await user.list({ after: first.next })
			expect(rest.files.map(file => file.path)).toEqual(['photos/10.jpg'])
			const all: string[] = []
			for await (const file of media.all()) {
				all.push(file.path)
			}
			expect(all).toEqual([
				'users/42/photos/1.jpg',
				'users/42/photos/10.jpg',
				'users/420/photos/1.jpg',
			])

			const none = { maxSize: undefined, evictions: 0, reserved: 0 }
			expect(await user.usage()).toEqual({ count: 2, size: 6, ...none })
			await user.clear()
			expect(await user.usage()).toEqual({ count: 0, size: 0, ...none })
			expect(await media.head('users/420/photos/1.jpg')).toBeDefined()
			expect(await caught(media.folder('users', '').put('a', 'x'))).toBeInstanceOf(InvalidError)
			expect(await caught(media.folder('users/42').put('a', 'x'))).toBeInstanceOf(InvalidError)
			expect(await caught(media.put('../a', 'x'))).toBeInstanceOf(InvalidError)
		})

		test('ifMatch and create write only as they say', async () => {
			const docs = store.files('conditions')
			const first = await docs.put('notes.md', 'v1')
			await docs.put('notes.md', 'v2', { ifMatch: first.etag })
			expect(await caught(docs.put('notes.md', 'v3', { ifMatch: first.etag }))).toBeInstanceOf(
				ConflictError,
			)
			expect(await (await docs.get('notes.md'))?.text()).toBe('v2')
			expect(await docs.create('new.md', 'a')).toBe(true)
			expect(await docs.create('new.md', 'b')).toBe(false)
			expect(await (await docs.get('new.md'))?.text()).toBe('a')
		})

		test('a copy shares the bytes, and a copy or a rename replaces a file only by its ETag', async () => {
			const docs = store.files('moves')
			const source = await docs.put('a.md', 'alpha')
			const copy = await docs.copy('a.md', 'b.md')
			expect([copy.path, copy.etag]).toEqual(['b.md', source.etag])
			expect(await caught(docs.copy('a.md', 'b.md'))).toBeInstanceOf(ConflictError)
			const target = await docs.put('c.md', 'gamma')
			const renamed = await docs.rename('a.md', 'c.md', { ifMatch: target.etag })
			expect(renamed.etag).toBe(source.etag)
			expect(await docs.head('a.md')).toBeUndefined()
			expect(await caught(docs.rename('a.md', 'd.md'))).toBeInstanceOf(NotFoundError)
			await docs.delete('b.md')
			await docs.delete('b.md')
			expect(await docs.head('b.md')).toBeUndefined()
		})

		test('a file expires by its own term or its files', async () => {
			const reports = store.files('reports', { ttl: '24h' })
			const now = Date.now()
			expect(about((await reports.put('a.csv', 'a')).expires, now, 24 * hour)).toBe(true)
			expect(
				about((await reports.put('b.csv', 'b', { ttl: '7d' })).expires, now, 7 * 24 * hour),
			).toBe(true)
			expect(await reports.expire('a.csv', '1h')).toBe(true)
			expect(about((await reports.head('a.csv'))?.expires, now, hour)).toBe(true)
			expect(await reports.expire('none.csv', '1h')).toBe(false)
			expect((await store.files('kept').put('a', 'a')).expires).toBeUndefined()
		})

		test('an upload appears at its commit, and one left without it leaves nothing', async () => {
			const uploads = store.files('uploads')
			const line = `${'x'.repeat(100_000)}\n`
			{
				await using upload = await uploads.upload('2026-10/report.csv', { contentType: 'text/csv' })
				for (let i = 0; i < 40; i++) {
					await upload.write(line)
				}
				expect(await uploads.head('2026-10/report.csv')).toBeUndefined()
				const info = await upload.commit()
				expect([info.size, info.contentType]).toEqual([40 * line.length, 'text/csv'])
			}
			expect((await uploads.head('2026-10/report.csv'))?.size).toBe(40 * line.length)
			{
				await using upload = await uploads.upload('left.bin')
				await upload.write(pattern(3 << 20))
			}
			expect(await uploads.head('left.bin')).toBeUndefined()

			const sized = await uploads.upload('sized.bin', { size: 10 })
			await sized.write(pattern(11))
			expect(await caught(sized.commit())).toBeInstanceOf(InvalidError)
			expect(await uploads.head('sized.bin')).toBeUndefined()
		})

		test('a file past maxFileSize is refused and leaves nothing', async () => {
			const small = store.files('small', { maxFileSize: '64KiB' })
			expect(await caught(small.put('big', pattern(65_537)))).toBeInstanceOf(LimitError)
			async function* growing() {
				yield pattern(40_000)
				yield pattern(40_000)
			}
			expect(await caught(small.put('big', growing()))).toBeInstanceOf(LimitError)
			expect(await small.head('big')).toBeUndefined()
			expect(() => store.files('wrong', { maxFileSize: '2GB' as Size })).toThrow(InvalidError)
		})

		// contract: BLOB-29
		test('a slot takes exactly its size, and its commit makes the bytes put the file', async () => {
			const spaces = store.files('slots').folder('42')
			const bytes = pattern(70_000)
			const now = Date.now()
			const slot = await spaces.reserve('report.pdf', {
				size: bytes.length,
				hold: '15m',
				contentType: 'application/pdf',
				meta: { name: 'Report.pdf' },
				ttl: '24h',
			})
			expect([slot.path, slot.size, slot.contentType]).toEqual([
				'report.pdf',
				bytes.length,
				'application/pdf',
			])
			expect(slot.meta).toEqual({ name: 'Report.pdf' })
			expect(about(slot.expires, now, hour / 4)).toBe(true)
			expect(await caught(slot.commit())).toBeInstanceOf(InvalidError)
			expect(await caught(slot.put(pattern(10)))).toBeInstanceOf(InvalidError)
			// a Blob's own type stays out of the write: the file's was given to reserve
			await slot.put(new Blob([pattern(bytes.length, 3)], { type: 'text/plain' }))
			const put = await slot.put(bytes)
			expect(await spaces.head('report.pdf')).toBeUndefined()

			const info = await slot.commit()
			expect(info.etag).toBe(put.etag)
			expect(about(info.expires, now, 24 * hour)).toBe(true)
			const file = await spaces.get('report.pdf')
			expect(await file?.bytes()).toEqual(bytes)
			expect([file?.contentType, file?.meta]).toEqual(['application/pdf', { name: 'Report.pdf' }])
			expect(await caught(slot.commit())).toBeInstanceOf(LostError)
			expect(await caught(slot.put(bytes))).toBeInstanceOf(LostError)
			await slot.cancel()
			expect(await spaces.head('report.pdf')).toBeDefined()
		})

		// contract: BLOB-29
		test('a slot is found again by its path, takes its bytes in pieces, and a path holds one', async () => {
			const films = store.files('found-slots')
			const film = pattern((3 << 20) + 17)
			expect(await films.slot('film.mp4')).toBeUndefined()
			await films.reserve('film.mp4', { size: film.length, hold: '1h' })
			expect(await caught(films.reserve('film.mp4', { size: 1, hold: '1h' }))).toBeInstanceOf(
				ConflictError,
			)

			const slot = (await films.slot('film.mp4'))!
			expect(slot.size).toBe(film.length)
			{
				await using upload = await slot.upload()
				await upload.write(film.subarray(0, 2 << 20))
				await upload.write(film.subarray(2 << 20))
				await upload.commit()
			}
			expect(await films.head('film.mp4')).toBeUndefined()
			await slot.commit()
			expect(await (await films.get('film.mp4'))?.bytes()).toEqual(film)
			expect(await films.slot('film.mp4')).toBeUndefined()

			const left = await films.reserve('left.mp4', { size: film.length, hold: '1h' })
			async function* pieces() {
				yield film.subarray(0, 100_000)
				yield film.subarray(100_000)
			}
			expect((await left.put(pieces())).size).toBe(film.length)
			await left.cancel()
			await left.cancel()
			expect(await films.slot('left.mp4')).toBeUndefined()
			expect(await films.head('left.mp4')).toBeUndefined()
		})

		// contract: BLOB-26, BLOB-27
		test('maxFolderSize bounds each folder, its files and its slots together', async () => {
			const spaces = store.files('folder-bound', { maxFolderSize: '1KiB' })
			const space = spaces.folder('42')
			await space.put('a.bin', pattern(400))
			const slot = await space.reserve('2026/b.bin', { size: 600, hold: '15m' })
			expect(await space.usage()).toEqual({
				count: 1,
				size: 400,
				maxSize: undefined,
				evictions: 0,
				reserved: 600,
			})
			expect(await caught(space.reserve('c.bin', { size: 25, hold: '15m' }))).toBeInstanceOf(
				LimitError,
			)
			expect(await caught(space.put('c.bin', pattern(25)))).toBeInstanceOf(LimitError)
			await spaces.folder('420').put('c.bin', pattern(1024))
			await slot.cancel()
			await space.put('c.bin', pattern(25))
			expect((await space.usage()).reserved).toBe(0)
		})

		test("a write of files around their database's transaction from inside it is refused", async () => {
			const app = await store.database('around')
			const files = app.files('around')
			const slot = await files.reserve('slot', { size: 1, hold: '15m' })
			const around = [
				() => files.head('a'),
				() => files.put('a', 'a'),
				() => files.create('a', 'a'),
				() => files.upload('a'),
				() => files.getOrCreate('a', () => ({ data: 'a' })),
				() => slot.put('a'),
				() => slot.upload(),
				() => slot.commit(),
			]
			await app.tx(async tx => {
				for (const call of around) {
					const refused = await caught(call())
					expect(refused).toBeInstanceOf(InvalidError)
					expect((refused as Error).message).toContain('from inside it')
				}
				await tx.with(files).put('b', 'b')
			})
			expect(await files.head('a')).toBeUndefined()
			await slot.put('s')
			await slot.commit()
			expect((await files.list()).files.map(file => file.path)).toEqual(['b', 'slot'])
		})

		test('a whole read of a changed byte fails CorruptError before its end', async () => {
			const checked = store.files('checked')
			const bytes = pattern((2 << 20) + 5, 3)
			await checked.put('a.bin', bytes)
			const root = existsSync(join(dir, 'store', 'blobs')) ? join(dir, 'store') : dir
			const stored = readdirSync(join(root, 'blobs', 'objects'), {
				recursive: true,
				withFileTypes: true,
			})
				.filter(entry => entry.isFile())
				.map(entry => join(entry.parentPath, entry.name))
				.filter(path => statSync(path).size === bytes.length)
			expect(stored).toHaveLength(1)
			const changed = readFileSync(stored[0]!)
			changed[4096]! ^= 0x5a
			writeFileSync(stored[0]!, changed)

			const read: Uint8Array[] = []
			const failed = await caught(
				(async () => {
					for await (const piece of (await checked.get('a.bin'))!.stream()) {
						read.push(piece)
					}
				})(),
			)
			expect(failed).toBeInstanceOf(CorruptError)
			expect(joined(read).length).toBeLessThan(bytes.length)
			const range = await (await checked.get('a.bin'))!.slice(0, 8192).bytes()
			expect(range.length).toBe(8192)
		})
	})
}
