// Each way a store is reached, for the suites that run through all of them:
// the core in this process, when TINYSTORE_LIBRARY names the library `cargo
// build -p tinystore-ffi` made, and a private child, a sidecar and a remote
// server, when TINYSTORE_BIN names the tinystore that test/binary.ts or `just
// sdk` built.

import { type ChildProcess, spawn } from 'node:child_process'
import {
	closeSync,
	existsSync,
	mkdirSync,
	openSync,
	readFileSync,
	rmSync,
	writeFileSync,
} from 'node:fs'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

import { connect, open, type Store } from '../src/index.ts'

const library = process.env.TINYSTORE_LIBRARY
const binary = process.env.TINYSTORE_BIN
const served = binary !== undefined && binary !== 'unused'

/** A remote server's tokens, in a tokens file of the test's own, by what each may do. */
export const tokens = {
	admin: '4dGQ6tR2kq0SxVZpLWn8E1yHf7cJmB3aUoN9Tz5Ki0E',
	data: '5dGQ6tR2kq0SxVZpLWn8E1yHf7cJmB3aUoN9Tz5Ki0E',
	read: '6dGQ6tR2kq0SxVZpLWn8E1yHf7cJmB3aUoN9Tz5Ki0E',
} as const

/** Each way a store is reached: how a test opens one in a directory, and lets go of it after. */
export interface Way {
	name: string
	ready: boolean
	open(dir: string): Promise<Store>
	/** Waits until whatever served the directory has let go of it. */
	leave(dir: string): Promise<void>
	/** The store's own directory inside the test's: the test's, but a remote server's. */
	home(dir: string): string
	/** Whether it came with a token, which names no path: a directory `movies` is the server's `<dir>/movies`. */
	token?: boolean
}

const remotes = new Map<string, ChildProcess>()

export const ways: Way[] = [
	{
		name: 'the core in this process',
		ready: library !== undefined,
		open: dir => open(dir, { embedded: true, library }),
		leave: async () => {},
		home: dir => dir,
	},
	{
		name: 'a private child',
		ready: served,
		open: dir => open(dir, { private: true }),
		leave: async () => {},
		home: dir => dir,
	},
	{
		name: 'a sidecar',
		ready: served,
		// gone at once once the store closes, so that its directory can go
		open: dir => open(dir, { idle: 1 }),
		leave: dir => until(() => !existsSync(join(dir, 'server', 'SERVE'))),
		home: dir => dir,
	},
	{
		name: 'a remote server over TCP',
		ready: served,
		open: async dir => {
			const lines = Object.entries(tokens).map(([capability, token]) => `${capability} ${token}\n`)
			writeFileSync(join(dir, 'tokens'), lines.join(''))
			// a token names no path: the server is given the folder a directory's tests use
			mkdirSync(join(dir, 'movies'), { recursive: true })
			const args = [
				'serve',
				join(dir, 'store'),
				'--listen',
				'tcp://127.0.0.1:0',
				'--tokens',
				join(dir, 'tokens'),
				'--directory',
				`movies=${join(dir, 'movies')}`,
			]
			// its stderr kept in a file, so that a server that died or would not
			// stop says what it was doing; the child holds its own handle, ours closes at once
			const stderr = openSync(join(dir, 'serve.stderr'), 'w')
			try {
				remotes.set(dir, spawn(binary!, args, { stdio: ['ignore', 'ignore', stderr] }))
			} finally {
				closeSync(stderr)
			}
			const serve = join(dir, 'store', 'server', 'SERVE')
			let endpoints: string[] = []
			// the server may still be writing SERVE when it appears: Windows
			// refuses a read meanwhile, and one elsewhere may find it half written
			await until(() => {
				try {
					endpoints = JSON.parse(readFileSync(serve, 'utf8')).endpoints ?? []
				} catch {
					return false
				}
				return endpoints.length >= 2
			})
			// a store the suite never had is a server no leave stops
			return connect(endpoints[1]!, { token: tokens.admin }).catch(async (err: unknown) => {
				await stopRemote(dir, true)
				throw err
			})
		},
		leave: dir => stopRemote(dir),
		home: dir => join(dir, 'store'),
		token: true,
	},
]

/** How long a server told to stop may take before its stderr is printed, while the stop still waits. */
const slowStop = 2_000

/**
 * Stops a remote server, and prints what it wrote to stderr when it had died
 * before it was told to, when `failed`, or when a step of the stop failed or
 * is slow: the Windows runner's stalls left nothing else of what it was doing.
 */
async function stopRemote(dir: string, failed = false): Promise<void> {
	const server = remotes.get(dir)
	if (server === undefined) {
		return
	}
	remotes.delete(dir)
	const died = server.exitCode !== null || server.signalCode !== null
	if (died || failed) {
		printStderr(dir, died ? `died before it was stopped (${exitOf(server)})` : 'failed to start')
	}
	if (died) {
		return
	}
	const exited = new Promise(done => server.once('exit', done))
	const slow = setTimeout(() => printStderr(dir, `not stopped after ${slowStop} ms`), slowStop)
	try {
		if (!server.kill()) {
			printStderr(dir, 'refused the signal to stop')
		}
		await exited
	} catch (err) {
		printStderr(dir, `failed to stop: ${String(err)}`)
		throw err
	} finally {
		clearTimeout(slow)
	}
}

function exitOf(server: ChildProcess): string {
	return server.signalCode === null ? `exit code ${server.exitCode}` : `signal ${server.signalCode}`
}

/** Prints the last 200 lines a remote server wrote to stderr, read and closed at once. */
function printStderr(dir: string, what: string): void {
	let lines: string[]
	try {
		lines = readFileSync(join(dir, 'serve.stderr'), 'utf8').split('\n')
	} catch (err) {
		process.stderr.write(
			`the remote server of ${dir} ${what}; its stderr is unread: ${String(err)}\n`,
		)
		return
	}
	const last = lines.slice(-200).join('\n')
	process.stderr.write(`the remote server of ${dir} ${what}; the end of its stderr:\n${last}\n`)
}

export async function until(done: () => boolean | Promise<boolean>): Promise<void> {
	const deadline = Date.now() + 10_000
	while (!(await done()) && Date.now() < deadline) {
		await sleep(20)
	}
}

/**
 * What a promise rejected with. Bun's expect(...).rejects waits for a
 * promise without running the event loop's I/O, so a call answered by the
 * core never settles inside it.
 */
export async function caught(promise: Promise<unknown>): Promise<unknown> {
	return promise.then(
		() => undefined,
		(err: unknown) => err,
	)
}

/** Removes a directory, again while Windows still holds a file in it a moment after its server. */
export async function removed(dir: string): Promise<void> {
	const deadline = Date.now() + 10_000
	for (;;) {
		try {
			rmSync(dir, { recursive: true, force: true })
			return
		} catch (err) {
			if (Date.now() > deadline) {
				throw err
			}
			await sleep(20)
		}
	}
}
