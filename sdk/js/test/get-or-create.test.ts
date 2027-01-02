// files.getOrCreate as docs/blobs/get-or-create.md has it, through each way a
// store is reached: a miss made once while every other call of the path
// waits for it, a failure every waiting call gets, a put that wins over a
// run, and what a function gives as a stream or a file of this machine.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

import {
	CancelledError,
	ConflictError,
	InvalidError,
	LimitError,
	type Store,
	TinystoreError,
} from '../src/index.ts'
import { caught, removed, ways } from './ways.ts'

function pattern(n: number, seed = 7): Uint8Array<ArrayBuffer> {
	return Uint8Array.from({ length: n }, (_, i) => (i * 31 + seed) & 0xff)
}

const text = (bytes: Uint8Array) => new TextDecoder().decode(bytes)

/** A promise and what resolves it, for a function that waits for the test. */
function gate(): { opened: Promise<void>; open: () => void } {
	let open = () => {}
	const opened = new Promise<void>(resolve => {
		open = resolve
	})
	return { opened, open }
}

for (const way of ways) {
	describe.skipIf(!way.ready)(`getOrCreate through ${way.name}`, () => {
		let dir: string
		let store: Store

		beforeAll(async () => {
			dir = mkdtempSync(join(tmpdir(), 'tinystore-fill-'))
			store = await way.open(dir)
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await removed(dir)
		})

		test('a miss runs the function once and the next call reads its file', async () => {
			const pages = store.files('pages')
			let runs = 0
			const convert = async () => {
				runs++
				return { data: '%PDF-1.7', contentType: 'application/pdf' }
			}
			const page = await pages.getOrCreate('a.pdf', convert, { meta: { doc: '42' } })
			expect(page.contentType).toBe('application/pdf')
			expect(page.meta).toEqual({ doc: '42' })
			expect(text(await page.bytes())).toBe('%PDF-1.7')
			const again = await pages.getOrCreate('a.pdf', convert)
			expect(again.etag).toBe(page.etag)
			expect(runs).toBe(1)

			const typed = await pages.getOrCreate('b.txt', () => ({ data: 'b' }), {
				contentType: 'text/plain',
			})
			expect(typed.contentType).toBe('text/plain')
		})

		// contract: BLOB-21
		test('concurrent calls of one path run the function once and all get its file', async () => {
			const pages = store.files('once')
			const { opened, open } = gate()
			let runs = 0
			const convert = async () => {
				runs++
				await opened
				return { data: 'made once' }
			}
			const calls = Array.from({ length: 6 }, () => pages.getOrCreate('a.pdf', convert))
			await sleep(200)
			open()
			const pages_ = await Promise.all(calls)
			for (const page of pages_) {
				expect(text(await page.bytes())).toBe('made once')
			}
			expect(runs).toBe(1)
		})

		// contract: BLOB-22
		test("a throw is the caller's own error, every waiting call's conflict, and the next call runs again", async () => {
			const pages = store.files('failing')
			const { opened, open } = gate()
			// the second call waits for the first to hold the key, not for a time a slow runner may pass
			const started = gate()
			class Parse extends Error {}
			// each failure is caught as it is made: node fails a test on a rejection no one held
			// yet, and the waiting call's conflict may come before the failing call's own end
			const failing = caught(
				pages.getOrCreate('bad.pdf', async () => {
					started.open()
					await opened
					throw new Parse('the document does not parse')
				}),
			)
			await started.opened
			const waiting = caught(pages.getOrCreate('bad.pdf', () => ({ data: 'never' })))
			await sleep(200)
			open()
			expect(await failing).toBeInstanceOf(Parse)
			const waited = await waiting
			expect(waited).toBeInstanceOf(ConflictError)
			expect((waited as Error).message).toContain('the document does not parse')
			const next = await pages.getOrCreate('bad.pdf', () => ({ data: 'parsed' }))
			expect(text(await next.bytes())).toBe('parsed')
		})

		// contract: BLOB-22
		test("a put during a run wins, and the run's call gets the put's file", async () => {
			const pages = store.files('put')
			const { opened, open } = gate()
			const started = gate()
			const run = pages.getOrCreate('a.pdf', async () => {
				started.open()
				await opened
				return { data: 'made' }
			})
			await started.opened
			await pages.put('a.pdf', 'put')
			open()
			expect(text(await (await run).bytes())).toBe('put')
			expect(text(await (await pages.get('a.pdf'))!.bytes())).toBe('put')
		})

		test('a stream and a file of this machine past 300 KB land and read back', async () => {
			const pages = store.files('large')
			const bytes = pattern(320_000)
			const streamed = await pages.getOrCreate('stream.bin', () => ({
				data: new ReadableStream<Uint8Array>({
					start(controller) {
						for (let at = 0; at < bytes.length; at += 50_000) {
							controller.enqueue(bytes.slice(at, at + 50_000))
						}
						controller.close()
					},
				}),
			}))
			expect(streamed.size).toBe(bytes.length)
			expect(await streamed.bytes()).toEqual(bytes)
			const source = join(dir, 'source.bin')
			writeFileSync(source, bytes)
			const fromFile = await pages.getOrCreate('file.bin', () => ({
				path: source,
				contentType: 'application/pdf',
			}))
			expect(fromFile.etag).toBe(streamed.etag)
			expect(fromFile.contentType).toBe('application/pdf')
			expect(await (await pages.get('file.bin'))!.bytes()).toEqual(bytes)
		})

		test('a signal stops a waiting call, and the run it waited for goes on', async () => {
			const pages = store.files('aborted')
			const { opened, open } = gate()
			const { opened: running, open: started } = gate()
			const run = pages.getOrCreate('a.pdf', async () => {
				started()
				await opened
				return { data: 'made' }
			})
			await running
			const controller = new AbortController()
			const waiting = pages.getOrCreate('a.pdf', () => ({ data: 'never' }), {
				signal: controller.signal,
			})
			await sleep(100)
			controller.abort()
			expect(await caught(waiting)).toBeInstanceOf(Error)
			open()
			expect(text(await (await run).bytes())).toBe('made')
		})

		// contract: BLOB-40, BLOB-41
		// contract: BLOB-45
		test('a function is told to stop as its timeout passes, and by its caller', async () => {
			const pages = store.files('stopped')
			const until = async ({ signal }: { signal: AbortSignal }) => {
				await new Promise((_, reject) =>
					signal.addEventListener('abort', () => reject(signal.reason)),
				)
				return { data: 'never' }
			}
			const late = await caught(pages.getOrCreate('a.pdf', until, { timeout: '200ms' }))
			expect(late).toBeInstanceOf(CancelledError)
			expect((late as Error).message).toContain('ran past its timeout of 200ms')
			const gone = new AbortController()
			const call = caught(pages.getOrCreate('a.pdf', until, { signal: gone.signal }))
			await sleep(100)
			const waiting = pages.getOrCreate('a.pdf', async () => ({ data: 'its own' }))
			await sleep(100)
			gone.abort(new Error('the visitor left'))
			expect(((await call) as Error).message).toBe('the visitor left')
			expect(await (await waiting).text()).toBe('its own')
		})

		test('a file is made again when its input differs, the old one served meanwhile', async () => {
			const pdfs = store.files('inputs')
			const made = (data: string) => () => ({ data })
			const one = await pdfs.getOrCreate('book.pdf', made('one'), {
				input: { pages: 12, style: 'mono' },
			})
			expect(one.stale).toBe(false)
			const same = { input: { style: 'mono', pages: 12 } }
			expect(text(await (await pdfs.getOrCreate('book.pdf', made('no'), same)).bytes())).toBe('one')

			const { opened, open } = gate()
			const next = { input: { pages: 13, style: 'mono' }, serveStale: true }
			let builds = 0
			const slow = async () => {
				builds++
				await opened
				return { data: 'two' }
			}
			const old = await pdfs.getOrCreate('book.pdf', slow, next)
			expect([old.stale, text(await old.bytes())]).toEqual([true, 'one'])
			expect((await pdfs.getOrCreate('book.pdf', slow, next)).stale).toBe(true)
			open()
			let now = await pdfs.getOrCreate('book.pdf', slow, next)
			for (let tries = 0; now.stale && tries < 500; tries++) {
				await sleep(10)
				now = await pdfs.getOrCreate('book.pdf', slow, next)
			}
			expect([now.stale, text(await now.bytes()), builds]).toEqual([false, 'two', 1])

			await pdfs.put('book.pdf', 'by hand')
			const over = await pdfs.getOrCreate('book.pdf', made('three'), { input: 3 })
			expect(text(await over.bytes())).toBe('three')
			const none = await caught(pdfs.getOrCreate('book.pdf', made('no'), { serveStale: true }))
			expect(none).toBeInstanceOf(InvalidError)
		})

		// contract: BLOB-42
		test('a failure kept with backoff answers its input and runs nothing', async () => {
			const pdfs = store.files('failures')
			let tries = 0
			const broken = () => {
				tries++
				throw new Error('line 12: undefined command')
			}
			const options = { input: 1, backoff: '10m' } as const
			for (let asked = 0; asked < 5; asked++) {
				const failed = (await caught(pdfs.getOrCreate('a.pdf', broken, options))) as Error
				expect(failed.message).toContain('line 12: undefined command')
			}
			expect(tries).toBe(1)
			const fixed = await pdfs.getOrCreate('a.pdf', () => ({ data: 'fixed' }), { input: 2 })
			expect(text(await fixed.bytes())).toBe('fixed')
		})

		// contract: BLOB-43
		test('a file given with cache false reaches every call that waited and is kept nowhere', async () => {
			const pdfs = store.files('uncached')
			const { opened, open } = gate()
			const large = pattern(3 << 20)
			const first = pdfs.getOrCreate('a.pdf', async () => {
				await opened
				return { data: large, contentType: 'application/pdf', cache: false }
			})
			await sleep(100)
			const second = pdfs.getOrCreate('a.pdf', () => ({ data: 'ran again' }))
			await sleep(200)
			open()
			for (const given of await Promise.all([first, second])) {
				expect([given.size, given.contentType]).toEqual([large.length, 'application/pdf'])
				expect(Buffer.compare(await given.bytes(), large)).toBe(0)
				expect((await given.slice(1, 4).bytes()).length).toBe(3)
			}
			expect(await pdfs.head('a.pdf')).toBeUndefined()
		})

		// contract: BLOB-44
		test('a build past its bound waits its turn, and past maxWaiting is a LimitError at once', async () => {
			const pdfs = store.files('bounded', { builds: { concurrency: 2, maxWaiting: 3 } })
			let now = 0
			let peak = 0
			const build = async () => {
				peak = Math.max(peak, ++now)
				await sleep(150)
				now--
				return { data: 'x' }
			}
			const asked = Array.from({ length: 12 }, (_, i) =>
				pdfs.getOrCreate(`${i}.pdf`, build).then(
					() => 'made',
					(err: unknown) => (err instanceof LimitError ? 'busy' : String(err)),
				),
			)
			const came = await Promise.all(asked)
			expect(came.filter(one => one === 'made').length).toBe(5)
			expect(came.filter(one => one === 'busy').length).toBe(7)
			expect(peak).toBe(2)
		})
	})
}

// contract: BLOB-45
test.skipIf(!ways[0]?.ready)(
	'a store that closes tells the function of a build to stop',
	async () => {
		const dir = mkdtempSync(join(tmpdir(), 'tinystore-fill-'))
		const store = await (ways[0] as (typeof ways)[0]).open(dir)
		const began = gate()
		const building = caught(
			store.files('pages').getOrCreate('a.pdf', async ({ signal }) => {
				began.open()
				await new Promise((_, reject) =>
					signal.addEventListener('abort', () => reject(signal.reason)),
				)
				return { data: 'never' }
			}),
		)
		await began.opened
		await store.close()
		expect(await building).toBeInstanceOf(TinystoreError)
		await removed(dir)
	},
)
