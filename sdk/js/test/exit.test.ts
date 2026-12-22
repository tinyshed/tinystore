// A program that leaves its store open ends by itself once nothing of it is
// under way, whichever way it reached the store, and loses nothing the store
// had taken: test/left-open.ts, run as a process of its own.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { type ChildProcess, spawn, spawnSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { type AddressInfo, createServer, type Socket } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import { connect, open, type Store } from '../src/index.ts'
import { openTemp } from '../src/testing.ts'
import { frame, Kind } from '../src/wire/frame.ts'
import { Welcome } from '../src/wire/protocol.ts'
import { caught, removed, until } from './ways.ts'

const library = process.env.TINYSTORE_LIBRARY
const binary = process.env.TINYSTORE_BIN
const served = binary !== undefined && binary !== 'unused'
const token = '4dGQ6tR2kq0SxVZpLWn8E1yHf7cJmB3aUoN9Tz5Ki0E'

let base: string
const servers: ChildProcess[] = []

beforeAll(() => {
	base = mkdtempSync(join(tmpdir(), 'tinystore-exit-'))
})

afterAll(async () => {
	await Promise.all(
		servers.map(server => {
			const exited = new Promise(done => server.once('exit', done))
			return server.exitCode === null && server.kill() ? exited : undefined
		}),
	)
	await removed(base)
})

/** Where a program finds its store, and how the test reads it after. */
interface Place {
	args: string[]
	again(): Promise<Store>
}

const newDir = (): string => mkdtempSync(join(base, 'store-'))

const ways: { name: string; way: string; ready: boolean; place(): Promise<Place | undefined> }[] = [
	{
		name: 'the core in this process',
		way: 'the core in this process',
		ready: library !== undefined,
		place: async () => {
			const dir = newDir()
			return { args: [dir], again: () => open(dir, { embedded: true, library }) }
		},
	},
	{
		name: 'a private child',
		way: 'a private child',
		ready: served,
		place: async () => {
			const dir = newDir()
			return { args: [dir], again: () => open(dir, { private: true }) }
		},
	},
	{
		name: 'a sidecar',
		way: 'a sidecar',
		ready: served,
		place: async () => {
			const dir = newDir()
			return { args: [dir], again: () => open(dir, { idle: 1 }) }
		},
	},
	{
		name: 'a remote server over TCP',
		way: 'a remote server',
		ready: served,
		place: () => remote('tcp'),
	},
	{
		name: 'a remote server over TLS',
		way: 'a remote server',
		ready: served,
		place: () => remote('tls'),
	},
]

/** A server on a port of its own choosing; none over TLS where no openssl makes a certificate. */
async function remote(scheme: 'tcp' | 'tls'): Promise<Place | undefined> {
	const dir = newDir()
	const certificate = scheme === 'tls' ? selfSigned(dir) : undefined
	if (scheme === 'tls' && certificate === undefined) {
		return undefined
	}
	const tokens = join(dir, 'tokens')
	writeFileSync(tokens, `admin ${token}\n`)
	const flags =
		certificate === undefined ? [] : ['--tls-cert', certificate.cert, '--tls-key', certificate.key]
	const args = ['--listen', `${scheme}://127.0.0.1:0`, '--tokens', tokens, ...flags]
	const server = spawn(binary!, ['serve', join(dir, 'store'), ...args], { stdio: 'ignore' })
	servers.push(server)
	let endpoint: string | undefined
	await until(() => {
		try {
			const serve = readFileSync(join(dir, 'store', 'server', 'SERVE'), 'utf8')
			const endpoints: string[] = JSON.parse(serve).endpoints
			endpoint = endpoints.find(at => at.startsWith(`${scheme}://`))
		} catch {
			// not there yet, or half written
		}
		return endpoint !== undefined
	})
	const tls =
		certificate === undefined ? {} : { tls: { ca: readFileSync(certificate.cert, 'utf8') } }
	return {
		args: [endpoint!, token, ...(certificate === undefined ? [] : [certificate.cert])],
		again: () => connect(endpoint!, { token, ...tls }),
	}
}

/** A certificate for 127.0.0.1 and its key; undefined without openssl. */
function selfSigned(dir: string): { cert: string; key: string } | undefined {
	const cert = join(dir, 'cert.pem')
	const key = join(dir, 'key.pem')
	const curve = ['-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:P-256', '-nodes', '-days', '1']
	const name = ['-subj', '/CN=localhost', '-addext', 'subjectAltName=DNS:localhost,IP:127.0.0.1']
	const made = spawnSync(
		'openssl',
		['req', '-x509', ...curve, ...name, '-keyout', key, '-out', cert],
		{ encoding: 'utf8' },
	)
	return made.status === 0 ? { cert, key } : undefined
}

/** Runs the program to its end; one still running after ten seconds is killed, its code then null. */
async function run(...args: string[]): Promise<{ code: number | null; lines: string[] }> {
	const program = join(import.meta.dirname, 'left-open.ts')
	const env = { ...process.env, NO_COLOR: '1' }
	const child = spawn(process.execPath, [program, ...args], {
		stdio: ['ignore', 'pipe', 'pipe'],
		env,
	})
	let out = ''
	let err = ''
	child.stdout.on('data', (data: Buffer) => {
		out += data
	})
	child.stderr.on('data', (data: Buffer) => {
		err += data
	})
	const late = setTimeout(() => child.kill(), 10_000)
	const code = await new Promise<number | null>(done => child.once('close', done))
	clearTimeout(late)
	if (code !== 0) {
		process.stderr.write(`left-open.ts ${args.join(' ')} ended with ${code}:\n${out}${err}\n`)
	}
	return { code, lines: out.trimEnd().split('\n') }
}

for (const { name, way, ready, place } of ways) {
	describe.skipIf(!ready)(`a program that leaves its store open, through ${name}`, () => {
		// contract: STORE-16
		test('ends after its last line, and loses no call, line or count', async () => {
			const at = await place()
			if (at === undefined) {
				return
			}
			const { code, lines } = await run('ends', way, ...at.args)
			expect(code).toBe(0)
			expect(lines.toSorted()).toEqual(['last line', 'the call under way answered'])

			const store = await at.again()
			try {
				expect(await store.bucket<number>('seen').get('late')).toBe(2)
				const logged = await store.events('api').list({ since: '1h' })
				expect(logged.events.map(event => event.message)).toEqual(['the last line logged'])
				const [visits] = await store.metrics.latest({ name: 'visits', since: '1h' })
				expect(visits?.value).toBe(3)
			} finally {
				await store.close()
			}
		}, 30_000)

		test('runs on for its worker, its subscription, its lock and its watch, then ends', async () => {
			const at = await place()
			if (at === undefined) {
				return
			}
			const { code, lines } = await run('holds', way, ...at.args)
			expect(lines).toEqual([
				'last line',
				'the worker ran its job',
				'the subscription took its message',
				'the lock was held',
				'the watch saw its change',
			])
			expect(code).toBe(0)
		}, 30_000)

		test('finds it open still in its own beforeExit listener', async () => {
			const at = await place()
			if (at === undefined) {
				return
			}
			const { code, lines } = await run('ends with a listener of its own', way, ...at.args)
			expect(lines).toEqual(['last line', 'the listener wrote'])
			expect(code).toBe(0)
		}, 30_000)
	})
}

test.skipIf(!library)(
	'a program that leaves a store of openTemp open ends, and its directory goes',
	async () => {
		const { code, lines } = await run('ends', 'openTemp')
		expect(code).toBe(0)
		const dir = lines.find(line => line.startsWith('dir '))!.slice('dir '.length)
		expect(existsSync(dir)).toBe(false)
	},
	30_000,
)

test('a close at the end of a program that hangs is given up on', async () => {
	const { code, lines } = await run('a close that hangs')
	expect(lines).toEqual(['last line', 'the store did not close in 0.2 s'])
	expect(code).toBe(0)
}, 30_000)

test('a program ends though its server neither answers at the end nor hangs up', async () => {
	const welcome = Welcome.encode({
		protocol: 1,
		server: 'test',
		capability: 'admin',
		maxBody: 1 << 20,
		inFlight: 4,
		connectionCredit: 1 << 20,
		streamCredit: 1 << 16,
		now: Date.now(),
	})
	const sockets: Socket[] = []
	const server = createServer({ allowHalfOpen: true }, socket => {
		sockets.push(socket)
		socket.on('error', () => {})
		socket.once('data', () => socket.write(frame(Kind.welcome, 0, 0, 0, welcome)))
	})
	await new Promise<void>(listening => server.listen(0, '127.0.0.1', listening))
	try {
		const { port } = server.address() as AddressInfo
		const { code, lines } = await run('opens', 'a remote server', `tcp://127.0.0.1:${port}`, token)
		expect(lines).toEqual(['last line'])
		expect(code).toBe(0)
	} finally {
		for (const socket of sockets) {
			socket.destroy()
		}
		await new Promise(closed => server.close(closed))
	}
}, 30_000)

test.skipIf(!library)(
	'stores share one listener of the process, which the last close removes',
	async () => {
		const before = process.listenerCount('beforeExit')
		const [first, second] = [await openTemp({ library }), await openTemp({ library })]
		expect(process.listenerCount('beforeExit')).toBe(before + 1)
		await first.close()
		expect(process.listenerCount('beforeExit')).toBe(before + 1)
		await second.close()
		expect(process.listenerCount('beforeExit')).toBe(before)
		expect(await caught(second.close())).toBeUndefined()
		expect(process.listenerCount('beforeExit')).toBe(before)
	},
)
