// Files in a bucket of S3 as docs/blobs/s3-and-directories.md has them, through each
// way a store is reached: the bytes in the bucket and the rows in the store,
// links a browser follows, a server's client that names no bucket, and keys
// nothing prints. The bucket is a double on this machine, at localhost/app/
// and at app.localhost/, that checks no signature, which the core's own tests do.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { createHash } from 'node:crypto'
import { mkdtempSync } from 'node:fs'
import { createServer, type IncomingMessage, request, type ServerResponse } from 'node:http'
import type { AddressInfo } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { inspect } from 'node:util'

import {
	ConflictError,
	type FilesOptions,
	InvalidError,
	type S3Options,
	type Store,
} from '../src/index.ts'
import { caught, removed, ways } from './ways.ts'

const accessKey = 'AKOFTHETESTS'
const secretKey = 'a+secret/of-the-tests'

/** Whether a text shows a key: as it is, or as an encoded open's bytes, hex or base64 would. */
function shows(text: string): boolean {
	return [accessKey, secretKey].some(key => {
		const bytes = Buffer.from(key)
		// three places a key may start at in base64, its ends left out
		const encoded = [0, 1, 2].map(at =>
			Buffer.concat([Buffer.alloc(at), bytes])
				.toString('base64')
				.slice(4, -4),
		)
		const spelled = [key, bytes.toString('hex'), [...bytes].join(', '), ...encoded]
		return spelled.some(each => text.includes(each))
	})
}

/** What a browser does with an address under localhost, which not every system's resolver finds. */
function browse(url: string, body?: Buffer): Promise<{ status: number | undefined; body: Buffer }> {
	const { host, port, pathname, search } = new URL(url)
	const method = body === undefined ? 'GET' : 'PUT'
	const headers = { host, 'content-length': body?.length ?? 0 }
	return new Promise((done, failed) => {
		request({ host: '127.0.0.1', port, path: pathname + search, method, headers }, answer => {
			const pieces: Buffer[] = []
			answer.on('data', piece => pieces.push(piece))
			answer.on('end', () => done({ status: answer.statusCode, body: Buffer.concat(pieces) }))
		})
			.on('error', failed)
			.end(body)
	})
}

/** A bucket named app: its objects by key, and the service it answers at. */
class Bucket {
	readonly objects = new Map<string, Buffer>()
	/** the hosts requests named, without their port */
	readonly hosts = new Set<string>()
	readonly #server = createServer((request, response) => {
		const pieces: Buffer[] = []
		request.on('data', piece => pieces.push(piece))
		request.on('end', () => this.#answer(request, Buffer.concat(pieces), response))
	})

	async start(): Promise<void> {
		await new Promise<void>(done => this.#server.listen(0, '127.0.0.1', done))
	}

	async stop(): Promise<void> {
		this.#server.closeAllConnections()
		await new Promise(done => this.#server.close(done))
	}

	get options(): S3Options {
		const { port } = this.#server.address() as AddressInfo
		return {
			endpoint: `http://127.0.0.1:${port}`,
			bucket: 'app',
			prefix: 'prod/',
			accessKey,
			secretKey,
			keep: '1h',
		}
	}

	/** The same bucket, which requests name in the host. */
	get hosted(): S3Options {
		const { port } = this.#server.address() as AddressInfo
		return { ...this.options, endpoint: `http://localhost:${port}`, addressing: 'virtual' }
	}

	/** The bytes of the files' objects, but the one that names the prefix's owner. */
	kept(set: string): Buffer[] {
		const files = [...this.objects].filter(
			([key]) => key.startsWith(`prod/${set}/`) && !key.endsWith('-owner'),
		)
		return files.map(([, b]) => b)
	}

	#answer(request: IncomingMessage, body: Buffer, response: ServerResponse): void {
		const url = new URL(request.url ?? '/', 'http://bucket')
		const host = String(request.headers.host).split(':')[0]!
		this.hosts.add(host)
		const key = decodeURIComponent(url.pathname).replace(
			host === 'app.localhost' ? '/' : '/app/',
			'',
		)
		const source = request.headers['x-amz-copy-source']
		const found = this.objects.get(
			source === undefined ? key : decodeURIComponent(String(source)).replace('/app/', ''),
		)
		const etag = (bytes: Buffer) => `"${createHash('md5').update(bytes).digest('hex')}"`
		if (request.method === 'DELETE') {
			this.objects.delete(key)
			response.writeHead(204).end()
		} else if (request.method === 'PUT' && source === undefined) {
			this.objects.set(key, body)
			response.writeHead(200, { etag: etag(body), 'content-length': 0 }).end()
		} else if (found === undefined) {
			response.writeHead(404).end('<Error><Code>NoSuchKey</Code></Error>')
		} else if (request.method === 'PUT') {
			this.objects.set(key, found)
			const copied = `<CopyObjectResult><ETag>${etag(found)}</ETag></CopyObjectResult>`
			response.writeHead(200).end(copied)
		} else {
			const from = /^bytes=(\d+)-$/.exec(request.headers.range ?? '')?.[1]
			const bytes = found.subarray(Number(from ?? 0))
			const headers: Record<string, string | number> = {
				etag: etag(found),
				'content-length': bytes.length,
			}
			for (const name of ['content-type', 'content-disposition']) {
				const asked = url.searchParams.get(`response-${name}`)
				if (asked !== null) {
					headers[name] = asked
				}
			}
			response.writeHead(from === undefined ? 200 : 206, headers)
			response.end(request.method === 'HEAD' ? undefined : bytes)
		}
	}
}

for (const way of ways) {
	describe.skipIf(!way.ready)(`files in a bucket through ${way.name}`, () => {
		let dir: string
		let store: Store
		const bucket = new Bucket()
		const names = way.token !== true

		beforeAll(async () => {
			await bucket.start()
			dir = mkdtempSync(join(tmpdir(), 'tinystore-s3-'))
			store = await way.open(dir)
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await bucket.stop()
			await removed(dir)
		})

		// contract: SEC-09
		test.if(!names)('a connection that came with a token names no bucket', async () => {
			const refused = await caught(store.files('spaces', { s3: bucket.options }).head('a'))
			expect(refused).toBeInstanceOf(InvalidError)
			expect(shows(inspect(refused))).toBe(false)
			expect(bucket.objects.size).toBe(0)
		})

		// contract: BLOB-31
		test.if(names)('the bytes lie in the bucket and come back whole or by a range', async () => {
			const files = store.files('spaces', { s3: bucket.options })
			const large = new Uint8Array(100 << 10).map((_, i) => (i * 31) & 0xff)
			await files.put('42/a.txt', 'small', { contentType: 'text/plain' })
			await files.put('42/b.bin', large)
			expect(bucket.kept('spaces').map(bytes => bytes.length)).toEqual([5, large.length])
			expect(bucket.kept('spaces')[1]?.equals(large)).toBe(true)
			expect(await (await files.get('42/a.txt'))?.text()).toBe('small')
			const file = (await files.get('42/b.bin'))!
			expect(await file.bytes()).toEqual(large)
			expect(await file.slice(90_000, 90_100).bytes()).toEqual(large.slice(90_000, 90_100))
			expect((await files.folder(42).usage()).size).toBe(5 + large.length)

			const elsewhere = { ...bucket.options, prefix: 'other/' }
			const refused = await caught(store.files('spaces', { s3: elsewhere }).head('42/a.txt'))
			expect(refused).toBeInstanceOf(ConflictError)
			expect(shows(inspect(refused))).toBe(false)
		})

		test.if(names)('a link reads a file from the bucket, shown or saved under a name', async () => {
			const files = store.files('linked', { s3: bucket.options })
			await files.put('42/report.txt', 'the report', { contentType: 'text/plain' })
			const shown = await fetch((await files.folder(42).link('report.txt', { ttl: '5m' }))!)
			expect([shown.headers.get('content-type'), await shown.text()]).toEqual([
				'text/plain',
				'the report',
			])
			const link = await files.link('42/report.txt', { ttl: '5m', download: 'Report.txt' })
			const saved = await fetch(link!)
			expect(saved.headers.get('content-disposition')).toContain('filename="Report.txt"')
			expect(await saved.text()).toBe('the report')
			expect(await files.link('42/none.txt', { ttl: '5m' })).toBeUndefined()

			const here = store.files('on-this-disk')
			await here.put('a', 'a')
			expect(await caught(here.link('a', { ttl: '5m' }))).toBeInstanceOf(InvalidError)
		})

		// contract: BLOB-35
		test.if(names)('a bucket in the host takes its requests and its links there', async () => {
			const files = store.files('hosted', { s3: bucket.hosted })
			bucket.hosts.clear()
			await files.put('42/report.txt', 'the report')
			const link = (await files.link('42/report.txt', { ttl: '5m' }))!
			expect(link).toStartWith(`${bucket.hosted.endpoint.replace('//', '//app.')}/prod/hosted/`)
			expect((await browse(link)).body.toString()).toBe('the report')
			const slot = await files.reserve('film.mp4', { size: 4, hold: '1h' })
			expect((await browse(await slot.link(), Buffer.from('film'))).status).toBe(200)
			await slot.commit()
			expect(await (await files.get('film.mp4'))?.text()).toBe('film')
			expect([...bucket.hosts]).toEqual(['app.localhost'])

			const byPath = store.files('hosted', { s3: { ...bucket.hosted, addressing: 'path' } })
			expect(await byPath.link('film.mp4', { ttl: '5m' })).toContain('/app/prod/hosted/')

			const address = { ...bucket.options, addressing: 'virtual' as const }
			const refused = await caught(store.files('nowhere', { s3: address }).head('a'))
			expect(refused).toBeInstanceOf(InvalidError)
			expect((refused as InvalidError).reason).toBe('blobs/bucket-host')
		})

		// contract: BLOB-31, BLOB-33
		test.if(names)('a browser sends a slot its bytes, and its check lands them', async () => {
			const app = await store.database('app')
			const files = app.files('films', { s3: bucket.options })
			const film = Buffer.alloc(100 << 10, 7)
			const slot = await files.reserve('film.mp4', {
				size: film.length,
				hold: '1h',
				contentType: 'video/mp4',
			})
			const url = await slot.link()
			expect(await slot.check()).toBe(false)
			expect(await caught(slot.commit())).toBeInstanceOf(InvalidError)
			const send = (body: Buffer) => fetch(url, { method: 'PUT', body: new Uint8Array(body) })
			expect((await send(film)).status).toBe(200)
			expect(await slot.check()).toBe(true)
			expect(await slot.check()).toBe(true)
			expect(await files.head('film.mp4')).toBeUndefined()
			const info = await app.tx(tx => tx.with(slot).commit())
			expect([info.size, info.contentType]).toEqual([film.length, 'video/mp4'])

			// the link still works, and what it writes now is no file's
			expect((await send(Buffer.alloc(film.length, 8))).status).toBe(200)
			const kept = await (await files.get('film.mp4'))!.bytes()
			expect(film.equals(kept)).toBe(true)
			expect((await files.head('film.mp4'))?.etag).toBe(info.etag)
		})

		// contract: SEC-09
		test.if(names)('no debug print and no error shows the keys', async () => {
			const options: FilesOptions = { s3: bucket.options }
			const app = await store.database('app')
			for (const files of [store.files('hidden', options), app.files('hidden', options)]) {
				const slot = await files.reserve('a', { size: 1, hold: '1h' })
				const printed = [files, files.folder('b'), slot, store, app].map(each =>
					inspect(each, { depth: Number.POSITIVE_INFINITY, showHidden: true }),
				)
				expect(printed.filter(shows)).toEqual([])
				expect(shows(JSON.stringify([files, slot]))).toBe(false)
			}
			const wrong = { ...bucket.options, endpoint: 'ftp://nowhere/at/all' }
			const refused = await caught(store.files('wrong', { s3: wrong }).put('a', 'a'))
			expect(refused).toBeInstanceOf(InvalidError)
			expect(shows(inspect(refused))).toBe(false)
		})
	})
}
