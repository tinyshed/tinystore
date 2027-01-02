// A connection is a transport and the session over it; a link is what gives
// the store its connection, dialling again once the last one ended: the
// directory's sidecar, found through SERVE or started, a private child, or a
// remote server.

import { randomBytes } from 'node:crypto'
import { mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'

import manifest from '../package.json' with { type: 'json' }
import { checkSignal, currentSignal, unlessCancelled, withoutSignal } from './cancel.ts'
import {
	CancelledError,
	ClosedError,
	InvalidError,
	mistake,
	TinystoreError,
	UnavailableError,
} from './errors.ts'
import { lastLines, notStarted } from './runtime/shared.ts'
import type { Detached, PrivateChild, Runtime, TlsOptions, Transport } from './runtime.ts'
import {
	ConnectionLostError,
	type Gate,
	protocol,
	Session,
	type SessionOptions,
	type Stream,
	type Watcher,
	watch,
} from './session.ts'
import type { NodeOptions } from './store.ts'
import { Empty, methods, StoreOptions } from './wire/protocol.ts'

/**
 * How far a commit goes before it returns, for the files of a store or of
 * one database:
 *
 *     'full'   synced to the disk: it survives a crash of the operating
 *              system and a power loss. What kv, jobs, files, search and
 *              every database are unless told.
 *     'os'     written to the operating system, synced a little later: it
 *              survives the program's crash, and a power loss may take the
 *              last commits, never the file. What records and metrics are
 *              unless told.
 */
export type Durability = 'full' | 'os'

/** Refuses a count of series no store can hold, before anything leaves. */
export function checkMaxSeries(maxSeries: number | undefined): void {
	if (maxSeries !== undefined && !(Number.isSafeInteger(maxSeries) && maxSeries > 0)) {
		throw new InvalidError(`open: maxSeries ${maxSeries}: a whole count above 0`)
	}
}

/** Refuses a durability that is neither word, before anything leaves. */
export function checkDurability(durability: Durability | undefined, of: string): void {
	if (durability !== undefined && durability !== 'full' && durability !== 'os') {
		throw new InvalidError(`${of}: durability ${JSON.stringify(durability)}: it is 'full' or 'os'`)
	}
}

/**
 * Dials as `dial` does, and refuses a store whose files commit another way
 * than this program asked for: a store has one durability, its first
 * opener's, and a program that needs another must not be told it has it.
 */
export function asking(dial: Dialer, dir: string, durability: Durability | undefined): Dialer {
	if (durability === undefined) {
		return dial
	}
	return async dialling => {
		const connection = await dial(dialling)
		const opened = (await connection.session.welcomed).durability
		if (opened !== durability) {
			await connection.close()
			const as =
				opened === undefined
					? 'with no durability set, full but os for records and metrics'
					: `with durability '${opened}'`
			throw mistake(
				'store/opened-otherwise',
				`the store in ${dir} is open ${as}, and this program asked for '${durability}': ` +
					`open it without durability, or start its server with --durability ${durability}`,
			)
		}
		return connection
	}
}

/** How long a server may take to answer HELLO. */
const handshakeTime = 5000

export class Connection {
	readonly session: Session
	readonly #transport: Transport
	/** what close waits for once the transport has ended: a private child's exit */
	readonly #closing: () => Promise<unknown>
	#transportClosed = false
	/** the handles this connection opened, by what they are: a bucket's name and options */
	readonly handles = new Map<string, Promise<number>>()
	/** the handle each open was answered, once it was: what a call made in place reads without waiting */
	readonly opened = new Map<object, number>()

	constructor(
		session: Session,
		transport: Transport,
		closing: () => Promise<unknown> = () => Promise.resolve(),
	) {
		this.session = session
		this.#transport = transport
		this.#closing = closing
	}

	/**
	 * Connects, shakes hands, and gives up after the handshake's time, or once
	 * the signal aborts: before the socket connects, its connect is let go, and
	 * after, the socket.
	 */
	static async dial(
		runtime: Runtime,
		endpoint: string,
		options: SessionOptions,
		tls?: TlsOptions,
		signal?: AbortSignal,
	) {
		if (signal?.aborted) {
			throw signal.reason
		}
		let session: Session | undefined
		const early: Uint8Array[] = []
		const transport = await runtime
			.connect(
				endpoint,
				{
					data: bytes =>
						session === undefined ? early.push(bytes.slice()) : session.receive(bytes),
					end: err => session?.end(err),
				},
				tls,
				signal,
			)
			.catch((err: unknown) => {
				// a socket that refuses fails as the platform says it; a caller sees one kind
				if (err instanceof TinystoreError || signal?.aborted) {
					throw err
				}
				throw new ClosedError(`cannot reach ${endpoint}: ${(err as Error).message}`)
			})
		session = sessionOver(transport, options)
		for (const bytes of early) {
			session.receive(bytes)
		}
		const connection = new Connection(session, transport)
		await connection.#handshake(signal)
		return connection
	}

	/** Shakes hands over a pipe to the core in this process. */
	static async overPipe(
		session: Session,
		transport: Transport,
		signal?: AbortSignal,
	): Promise<Connection> {
		const connection = new Connection(session, transport)
		await connection.#handshake(signal)
		return connection
	}

	/**
	 * Shakes hands over a private child's stdin and stdout. Closing waits for
	 * the child's exit, since until then it holds the directory: its LOCK, and
	 * on Windows every file it opened, which a removal fails on.
	 */
	static async overChild(
		child: PrivateChild,
		session: Session,
		signal?: AbortSignal,
	): Promise<Connection> {
		const connection = new Connection(session, child.transport, () => child.exited)
		await connection.#handshake(signal)
		return connection
	}

	// a signal that aborts ends the session with its reason, as the time does
	async #handshake(signal?: AbortSignal): Promise<void> {
		const timer = setTimeout(
			() => this.session.end(new ClosedError(`no WELCOME within ${handshakeTime / 1000} s`)),
			handshakeTime,
		)
		const abort = () => this.session.end(signal?.reason as Error)
		if (signal?.aborted) {
			abort()
		}
		signal?.addEventListener('abort', abort, { once: true })
		try {
			await this.session.welcomed
		} catch (err) {
			this.#closeTransport()
			throw err
		} finally {
			clearTimeout(timer)
			signal?.removeEventListener('abort', abort)
		}
		this.session.onEnd(() => this.#closeTransport())
	}

	/** Ends the connection; a private child is waited for until it has exited. */
	async close(): Promise<void> {
		this.session.end(mistake('store/closed', 'the store closed'))
		this.#closeTransport()
		await this.#closing()
	}

	/** Ends the connection without waiting for the server, which no longer keeps the program running. */
	abandon(why: Error): void {
		this.session.end(why)
		this.#closeTransport()
		this.#transport.hold(false)
	}

	// once: a close holds the event loop until the transport has gone, which
	// one after an abandon must not do again
	#closeTransport(): void {
		if (!this.#transportClosed) {
			this.#transportClosed = true
			this.#transport.close()
		}
	}
}

/** A session that writes to a transport, and holds the event loop through it while a call is under way. */
function sessionOver(transport: Transport, options: SessionOptions): Session {
	return new Session(
		bytes => transport.write(bytes),
		options,
		held => transport.hold(held),
	)
}

/**
 * What a dial is given: a cancel of its own, which only its link's close
 * aborts, never a caller's, and where it says what it waits for, which a
 * caller who gives up on it is told.
 */
export interface Dialling {
	readonly signal: AbortSignal
	waiting(what: string): void
}

/** Where a link dials. */
export type Dialer = (dialling: Dialling) => Promise<Connection>

/** SERVE, where a directory's sidecar says it listens. */
interface Published {
	protocol: number
	server: string
	pid: number
	instance: string
	secret: string
	endpoints: string[]
	/** a server started for its clients, which a client of a newer release replaces */
	sidecar?: boolean
	/** a program that opened its store embedded with cli, for the command line alone */
	embedded?: boolean
}

/** How long a client waits for a sidecar to answer, its own or another's, before it gives up. */
const startTime = 15_000

/** The pause before a start that found the directory held starts again, doubling up to a second. */
const heldPause = 100

/**
 * Finds the directory's sidecar through SERVE or starts one, as docs/wire.md
 * "Finding a local server" says: a sidecar found proves itself before the
 * first call, and one started exits with 3 when another holds the directory,
 * whose SERVE the client then waits for. A sidecar of an older release than
 * this SDK's is stopped and replaced with this SDK's binary; another server
 * of an older release, a person's or a program's own, is told of once.
 */
export function sidecar(
	runtime: Runtime,
	dir: string,
	binary: () => string,
	started: Started = {},
	older: (server: string) => boolean = server => olderRelease(server, manifest.version),
): Dialer {
	const absolute = resolve(dir)
	const serve = join(absolute, 'server', 'SERVE')
	const log = join(absolute, 'server', 'serve.log')
	const idling = started.idle === undefined ? [] : ['--idle', `${started.idle}ms`]
	let told = false
	return async dialling => {
		dialling.waiting('the sidecar starts')
		const found = await reachServe(runtime, serve, dialling.signal)
		await refuseEmbedded(found, serve)
		let stoppedInstance: string | undefined
		if (found !== undefined) {
			const server = (await found.connection.session.welcomed).server
			if (!older(server)) {
				return found.connection
			}
			if (found.sidecar && (await stopped(found.connection, dialling.signal))) {
				process.stderr.write(`${replacedSidecar(server, manifest.version, dir)}\n`)
				stoppedInstance = found.instance
			} else {
				if (!told) {
					process.stderr.write(`${olderServer(server, manifest.version, dir)}\n`)
				}
				told = true
				return found.connection
			}
		}
		const flags = [...idling, ...storeFlags(started, absolute)]
		const command = [binary(), 'serve', '--dir', absolute, '--local', '--log-file', log, ...flags]
		return startSidecar(runtime, serve, log, command, dialling, stoppedInstance)
	}
}

/** What a server this process starts is started with; one found running keeps its own. */
export interface Started {
	/** how long a sidecar stays once its last connection has gone, in milliseconds */
	idle?: number | undefined
	durability?: Durability | undefined
	/** the file of the store's encryption key, when it is not the store's own */
	encryptionKeyFile?: string | undefined
	/** the files of the store's older keys, which open what they sealed */
	olderEncryptionKeys?: string[] | undefined
	/** the node the store is, when it is one */
	node?: NodeOptions | undefined
	/** measures the store into its own metrics, the machine too unless it says system: false */
	selfMetrics?: SelfMetrics | undefined
	/** the metrics series the store holds at most, when not the store's own 100,000 */
	maxSeries?: number | undefined
	/** the bytes the store's work holds at once, when not the store's own 256 MiB */
	memory?: number | undefined
}

/**
 * What a store measures of itself: `true` its commits, files and memory and
 * the machine it runs on, `{ system: false }` the same without the machine.
 */
export type SelfMetrics = boolean | { system?: boolean }

/** What selfMetrics asks for, none when it asks for nothing. */
function selfMetricsOf(given: SelfMetrics | undefined): { system: boolean } | undefined {
	if (given === undefined || given === false) {
		return undefined
	}
	return { system: given === true || given.system !== false }
}

/** The flags of `tinystore serve` that say how the store in `dir` opens. */
function storeFlags(started: Started, dir: string): string[] {
	const committing = started.durability === undefined ? [] : ['--durability', started.durability]
	const key = started.encryptionKeyFile
	const sealing =
		key === undefined ? committing : [...committing, '--encryption-key-file', resolve(key)]
	const older = (started.olderEncryptionKeys ?? []).flatMap(file => [
		'--older-encryption-key',
		resolve(file),
	])
	const keyed = [...sealing, ...older]
	const asked = selfMetricsOf(started.selfMetrics)
	const measured =
		asked === undefined
			? keyed
			: [...keyed, '--self-metrics', ...(asked.system ? [] : ['--no-system-metrics'])]
	const series =
		started.maxSeries === undefined
			? measured
			: [...measured, '--max-series', String(started.maxSeries)]
	const sized =
		started.memory === undefined ? series : [...series, '--memory', String(started.memory)]
	return [...sized, ...nodeFlags(started.node, join(dir, 'server', 'node.toml'))]
}

/**
 * A node's options as `tinystore serve` takes them: where it listens and the
 * nodes it copies as flags, and the rest in a node config written to
 * `config`, which the server reads at its start.
 */
function nodeFlags(node: NodeOptions | undefined, config: string): string[] {
	if (node === undefined) {
		return []
	}
	if (node.token !== undefined) {
		throw new InvalidError(
			"a node's token reaches a server this process starts through a file: give tokenFile, or open embedded",
		)
	}
	const flags: string[] = []
	for (const from of node.from ?? []) {
		flags.push('--from', from)
	}
	if (node.serve !== undefined) {
		flags.push('--node-listen', node.serve)
	}
	// a JSON string or list of strings is TOML's too
	const settings: string[] = []
	if (node.files !== undefined) {
		settings.push(`files = ${JSON.stringify(node.files)}`)
	}
	if (node.tokenFile !== undefined) {
		settings.push(`token-file = ${JSON.stringify(resolve(node.tokenFile))}`)
	}
	if (node.synchronous === true) {
		settings.push('synchronous = true')
	}
	if (node.synchronousWith !== undefined && node.synchronousWith.length > 0) {
		settings.push(`synchronous-with = ${JSON.stringify(node.synchronousWith)}`)
	}
	if (node.insecure === true) {
		settings.push('insecure = true')
	}
	if (node.catalog === true) {
		settings.push('catalog = true')
	}
	if (node.advertise !== undefined) {
		settings.push(`advertise = ${JSON.stringify(node.advertise)}`)
	}
	try {
		mkdirSync(join(config, '..'), { recursive: true })
		writeFileSync(config, `${settings.join('\n')}\n`)
	} catch (err) {
		throw new ClosedError(`cannot write the node's config ${config}: ${(err as Error).message}`)
	}
	flags.push('--node-config', config)
	return flags
}

/**
 * Starts a sidecar and waits for SERVE to name one that answers, its own or
 * another client's that won the start. One that exits with 3 found the
 * directory held, by a winner about to publish or by a sidecar still letting
 * go, and is started again after a pause; still held at the end of the wait,
 * the directory is in use. Any other exit is an error. A
 * sidecar told to stop answers for a moment after it agreed, until SERVE
 * goes, so the one of the instance stopped is passed over. The dial's signal
 * stops it at its next turn, before it starts another, and a sidecar already
 * started is left to its idle time.
 */
async function startSidecar(
	runtime: Runtime,
	serve: string,
	log: string,
	command: string[],
	dialling: Dialling,
	stoppedInstance?: string,
): Promise<Connection> {
	const deadline = Date.now() + startTime
	/** what the last start that found the directory held said, which names the holder's pid */
	let held: string | undefined
	for (let pause = heldPause; ; pause = Math.min(pause * 2, 1000)) {
		// a probe of SERVE that the close cut short finds nothing, and says
		// nothing of it: before the first start and between two, start none
		dialling.signal.throwIfAborted()
		const child = new Spawned(runtime, command, log)
		try {
			const reached = await child.served(serve, deadline, pause, stoppedInstance, dialling)
			if (reached !== undefined) {
				return reached
			}
			if (child.exited?.code === 3) {
				held = await child.failure()
			}
			if (Date.now() >= deadline) {
				if (held !== undefined) {
					throw heldElsewhere(join(serve, '..', '..'), held)
				}
				throw new ClosedError(
					`no sidecar answered in ${startTime / 1000} s: ${await child.failure()}`,
				)
			}
		} finally {
			child.release()
		}
	}
}

/** Why a directory another process kept through the whole wait does not open, and the way to share it. */
function heldElsewhere(dir: string, said: string): TinystoreError {
	return mistake(
		'store/in-use',
		`another process holds ${dir}, and no sidecar answered in ${startTime / 1000} s: ${said}`,
	)
}

/** A sidecar this process started, and how it ended once it has, read without waiting. */
class Spawned {
	exited: { code: number; stderr: string } | undefined
	#failed: { err: unknown } | undefined
	readonly #runtime: Runtime
	readonly #child: Detached
	readonly #binary: string
	readonly #log: string
	/** serve.log's size before it started: the log keeps every run's lines, so this one's begin here */
	readonly #logged: number

	constructor(runtime: Runtime, command: string[], log: string) {
		this.#runtime = runtime
		this.#binary = command[0]!
		this.#log = log
		this.#logged = sizeOf(log)
		this.#child = runtime.spawnDetached(command)
		this.#child.exited.then(
			ended => {
				this.exited = ended
			},
			(err: unknown) => {
				this.#failed = { err }
			},
		)
	}

	/**
	 * The sidecar SERVE names once one answers, this one or a winner; none
	 * once this one found the directory held and the pause passed, or at the
	 * deadline. Any other exit of this one is the error.
	 */
	async served(
		serve: string,
		deadline: number,
		pause: number,
		stoppedInstance: string | undefined,
		dialling: Dialling,
	): Promise<Connection | undefined> {
		const signal = dialling.signal
		let again: number | undefined
		for (let wait = 5; Date.now() < deadline; wait = Math.min(wait * 2, 100)) {
			if (signal.aborted) {
				throw signal.reason
			}
			const reached = await reachServe(this.#runtime, serve, signal)
			await refuseEmbedded(reached, serve)
			if (reached !== undefined && reached.instance !== stoppedInstance) {
				return reached.connection
			}
			await reached?.connection.close()
			if (this.#failed !== undefined) {
				throw new ClosedError(
					`cannot start the sidecar ${this.#binary}: ${notStarted(this.#failed.err)}`,
				)
			}
			if (this.exited !== undefined && this.exited.code !== 3) {
				throw new ClosedError(
					`the sidecar exited with ${this.exited.code}: ${await this.failure()}`,
				)
			}
			if (this.exited?.code === 3) {
				if (again === undefined) {
					dialling.waiting('another process holds the directory and no sidecar answers')
					again = Date.now() + pause
				}
				if (Date.now() >= again) {
					return undefined
				}
			}
			await sleep(wait, signal)
		}
		return undefined
	}

	/** Why it stopped without serving, as startFailure says it. */
	async failure(): Promise<string> {
		const stderr = this.exited?.stderr ?? this.#child.stderr()
		const log =
			stderr.trim() === ''
				? await this.#runtime.readFile(this.#log).catch(() => undefined)
				: undefined
		return startFailure(stderr, log, this.#logged)
	}

	/** Stops reading its stderr once the start is over. */
	release(): void {
		this.#child.release()
	}
}

/**
 * Why a sidecar that never served stopped: the last lines it wrote to
 * stderr, which say a failure before its log opened, or else the lines its
 * log gained since it started, when it was `logged` bytes long.
 */
export function startFailure(stderr: string, log: Uint8Array | undefined, logged: number): string {
	if (stderr.trim() !== '') {
		return lastLines(stderr)
	}
	// a log shorter than it was is another file, every line of it new
	const from = log === undefined || log.length < logged ? 0 : logged
	const gained = log === undefined ? '' : new TextDecoder().decode(log.subarray(from))
	return gained.trim() === '' ? 'it wrote no log' : lastLines(gained)
}

function sizeOf(path: string): number {
	try {
		return statSync(path).size
	} catch {
		return 0
	}
}

/**
 * Asks a sidecar to stop as tinystore stop does, closing the connection once
 * it has answered; false when it refuses, and the connection stays open.
 */
async function stopped(connection: Connection, signal: AbortSignal): Promise<boolean> {
	try {
		await connection.session.call(methods['server.stop'], Empty.encode({}), signal)
	} catch {
		return false
	}
	await connection.close()
	return true
}

/**
 * Whether a server's release is older than the SDK's own; a build that is no
 * release, a development copy's or a Go pseudo-version, is neither.
 */
export function olderRelease(server: string, own: string): boolean {
	const theirs = release(server)
	const ours = release(own)
	return theirs !== undefined && ours !== undefined && compareReleases(theirs, ours) < 0
}

/** The release that added each field a server may be too old for: one before it refuses the field as unimplemented. */
const addedIn = {
	/** rows past one answer of a transaction's read, in several */
	parts: '0.11.0',
	/** the store's time as a statement's first ? */
	now: '0.13.1',
	/** what a client's tables declare: the version columns and the histories */
	track: '0.16.0',
} as const

/** Whether a server of this release knows a field; one that is no release, a development copy's, does. */
export function knows(server: string, field: keyof typeof addedIn): boolean {
	return !olderRelease(server, addedIn[field])
}

/** Whether the connection's server knows a field. */
export function serverKnows(connection: Connection, field: keyof typeof addedIn): boolean {
	return knows(connection.session.agreed?.server ?? '', field)
}

/** What a program whose SDK replaced a sidecar of an older release is told. */
export function replacedSidecar(server: string, own: string, dir: string): string {
	return (
		`tinystore: the sidecar serving ${dir} was ${server}, older than this SDK's ${own}; it finishes ` +
		"its calls, and this SDK's binary serves the directory from now on"
	)
}

/** What a program whose SDK found a server of an older release that is no sidecar is told. */
export function olderServer(server: string, own: string, dir: string): string {
	return (
		`tinystore: ${dir} is served by ${server}, older than this SDK's ${own}; a person or a program ` +
		'started that server, and it runs until they stop it'
	)
}

interface Release {
	core: number[]
	pre: string[]
}

/**
 * A release's version, its v optional: 0.2.0, v0.2.0-rc.1. A development copy's
 * 0.0.0, a Go pseudo-version and (devel) are none.
 */
function release(version: string): Release | undefined {
	const parts = /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.]+))?$/.exec(version)
	if (parts === null) {
		return undefined
	}
	const core = [Number(parts[1]), Number(parts[2]), Number(parts[3])]
	return core.every(n => n === 0)
		? undefined
		: { core, pre: parts[4] === undefined ? [] : parts[4].split('.') }
}

/** Semantic versioning's order: a release after its pre-releases, rc.2 before rc.10. */
function compareReleases(a: Release, b: Release): number {
	for (let i = 0; i < 3; i++) {
		if (a.core[i] !== b.core[i]) {
			return a.core[i]! - b.core[i]!
		}
	}
	if (a.pre.length === 0 || b.pre.length === 0) {
		return b.pre.length - a.pre.length
	}
	for (let i = 0; i < Math.min(a.pre.length, b.pre.length); i++) {
		const x = a.pre[i]!
		const y = b.pre[i]!
		const numbers = /^\d+$/.test(x) && /^\d+$/.test(y)
		if (x !== y) {
			return numbers ? Number(x) - Number(y) : x < y ? -1 : 1
		}
	}
	return a.pre.length - b.pre.length
}

/** What SERVE named, its proof checked. */
interface Reached {
	connection: Connection
	sidecar: boolean
	instance: string
	/** the pid of the program that opened the store embedded with cli */
	embedded: number | undefined
}

/**
 * Refuses a store a program holds embedded, which it opened with cli: its
 * endpoint is the command line's, and a client tied to it would start a
 * sidecar when that program exits, which then keeps it from opening again.
 */
async function refuseEmbedded(reached: Reached | undefined, serve: string): Promise<void> {
	if (reached?.embedded === undefined) {
		return
	}
	await reached.connection.close()
	throw mistake(
		'store/in-use',
		`a program holds ${join(serve, '..', '..')} inside its own process, pid ${reached.embedded}, ` +
			'and lets the command line alone in',
	)
}

/** The sidecar SERVE names, once its proof checks; undefined on any failure. */
async function reachServe(
	runtime: Runtime,
	serve: string,
	signal: AbortSignal,
): Promise<Reached | undefined> {
	let published: Published
	try {
		const text = await runtime.readFile(serve)
		if (text === undefined) {
			return undefined
		}
		published = JSON.parse(new TextDecoder().decode(text))
	} catch {
		return undefined
	}
	const endpoint = published.endpoints?.[0]
	const secret = Buffer.from(published.secret ?? '', 'base64url')
	if (published.protocol !== protocol || endpoint === undefined || secret.length !== 32) {
		return undefined
	}
	try {
		const asked = {
			client: runtime.client,
			secret: new Uint8Array(secret),
			challenge: new Uint8Array(randomBytes(16)),
		}
		const connection = await Connection.dial(runtime, endpoint, asked, undefined, signal)
		const embedded = published.embedded === true ? published.pid : undefined
		return {
			connection,
			sidecar: published.sidecar === true,
			instance: published.instance,
			embedded,
		}
	} catch {
		return undefined
	}
}

/** A pause, which the signal ends early with its reason. */
function sleep(ms: number, signal: AbortSignal): Promise<void> {
	if (signal.aborted) {
		return Promise.reject(signal.reason)
	}
	return new Promise((resolve, reject) => {
		const abort = () => {
			clearTimeout(timer)
			reject(signal.reason)
		}
		const timer = setTimeout(() => {
			signal.removeEventListener('abort', abort)
			resolve()
		}, ms)
		signal.addEventListener('abort', abort, { once: true })
	})
}

/** A private child: tinystore serve --stdio, living and dying with this process. */
export function privateChild(
	runtime: Runtime,
	dir: string,
	binary: () => string,
	clock?: Date,
	started: Started = {},
): Dialer {
	// a test's clock starts where the first child's did, and a child started again starts it there
	const clocked = clock === undefined ? [] : ['--clock', clock.toISOString()]
	return async dialling => {
		dialling.waiting('the private server starts')
		let session: Session | undefined
		const argv = [
			binary(),
			'serve',
			'--dir',
			resolve(dir),
			'--stdio',
			...clocked,
			...storeFlags(started, resolve(dir)),
		]
		const child = await runtime
			.spawnPrivate(argv, {
				data: bytes => session?.receive(bytes),
				end: err => session?.end(err),
			})
			.catch((err: unknown) => {
				throw new ClosedError(`cannot start the private server ${argv[0]}: ${notStarted(err)}`)
			})
		session = sessionOver(child.transport, { client: runtime.client })
		session.onEnd(() => {
			child.transport.close()
			// a child told to leave by the end of its stdin drains and exits; one that does not is killed
			const killer = setTimeout(() => child.kill(), 10_000)
			child.exited.finally(() => clearTimeout(killer))
		})
		try {
			return await Connection.overChild(child, session, dialling.signal)
		} catch (err) {
			child.kill()
			throw new ClosedError(`the private server did not start: ${(err as Error).message}`)
		}
	}
}

/**
 * The core in this process: no server and no socket, the frames handed to
 * the core and back, through bun:ffi under Bun and its addon under Node.
 * With `cli` the core also serves the command line on an endpoint of the
 * user's alone, which SERVE names until the store closes.
 */
export function embedded(
	runtime: Runtime,
	dir: string,
	library: () => string,
	started: Started = {},
	{ clock, cli = false }: { clock?: Date | undefined; cli?: boolean | undefined } = {},
): Dialer {
	const encryptionKeyFile =
		started.encryptionKeyFile === undefined ? undefined : resolve(started.encryptionKeyFile)
	const node = started.node
	const token =
		node?.token ??
		(node?.tokenFile === undefined
			? undefined
			: readFileSync(resolve(node.tokenFile), 'utf8').trim())
	const options = StoreOptions.encode({
		durability: started.durability,
		encryptionKeyFile,
		olderEncryptionKeys: (started.olderEncryptionKeys ?? []).map(file => resolve(file)),
		node: node !== undefined,
		from: node?.from ?? [],
		serve: node?.serve,
		files: node?.files ?? [],
		token,
		synchronous: node?.synchronous === true,
		catalog: node?.catalog === true,
		insecure: node?.insecure === true,
		advertise: node?.advertise,
		synchronousWith: node?.synchronousWith ?? [],
		selfMetrics: selfMetricsOf(started.selfMetrics) !== undefined,
		withoutSystem: selfMetricsOf(started.selfMetrics)?.system === false,
		maxSeries: started.maxSeries,
		memory: started.memory,
		cli,
		clock: clock?.getTime(),
	})
	// no directory is no store: a connection that loads a config and nothing else
	const at = dir === '' ? '' : resolve(dir)
	return async dialling => {
		dialling.waiting('the store opens')
		let session: Session | undefined
		const end = (err: Error) => session?.end(err)
		const transport =
			typeof Bun === 'undefined'
				? (await import('./runtime/addon.ts')).openAddon(library(), at, options, {
						data: bytes => session?.receive(bytes),
						end,
					})
				: (await import('./runtime/pipe.ts')).openPipe(library(), at, options, {
						frames: (bytes, length) => session?.read(bytes, length) ?? length,
						frame: bytes => session?.read(bytes, bytes.length, true),
						end,
					})
		session = sessionOver(transport, { client: runtime.client })
		return await Connection.overPipe(session, transport, dialling.signal)
	}
}

/** A remote server: tls:// checks its certificate before the token leaves; tcp:// does not. */
export function remote(runtime: Runtime, url: string, token: string, tls?: TlsOptions): Dialer {
	return dialling => {
		dialling.waiting('the server has not answered')
		return Connection.dial(runtime, url, { client: runtime.client, token }, tls, dialling.signal)
	}
}

/** What a call may do when its connection is lost: go again, or say its outcome is unknown. */
export type Idempotence = 'read' | 'write'

/**
 * Gives calls a connection, dialling again once the last one ended, and runs
 * a call so that a lost connection costs it what it must: a call whose
 * REQUEST had not left goes again, so does a read that had, and a write that
 * had is OutcomeUnknownError.
 */
export class Link {
	readonly #dial: Dialer
	readonly #followers = new Set<Stream>()
	#current: Promise<Connection> | undefined
	#dialled: Connection | undefined
	/** the last connection made, which its close leaves to its peer and an abandon does not */
	#last: Connection | undefined
	/** the cancel of the dial under way, which only close aborts */
	#dialling: AbortController | undefined
	/** what the dial under way waits for, which a caller who gives up on it is told */
	#waiting = 'the store has not answered'
	#closed = false
	/** what each connection's calls are told to, and what stops telling it on the one there now */
	readonly #watching = new Map<(connection: Connection) => Watcher, () => void>()
	#gate: ((connection: Connection) => Gate) | undefined
	/** runs each call where it says where the program made it, while a recording wants to know */
	placed: (<T>(call: () => T) => T) | undefined

	constructor(dial: Dialer) {
		this.#dial = dial
	}

	/**
	 * Tells a watcher `make` makes for each connection of its calls, this one's
	 * from now on and those dialled later, until what it returns is called.
	 */
	watch(make: (connection: Connection) => Watcher): () => void {
		const current = this.ready()
		this.#watching.set(make, current?.session.watch(make(current)) ?? (() => {}))
		return () => {
			this.#watching.get(make)?.()
			this.#watching.delete(make)
		}
	}

	/** Has each connection's frames go through a gate `make` makes for it: set before the first is dialled. */
	gated(make: (connection: Connection) => Gate): void {
		this.#gate = make
	}

	// before any caller has the connection, so that its first call is seen
	#attach(connection: Connection): void {
		if (this.#gate !== undefined) {
			connection.session.gated(this.#gate(connection))
		}
		for (const make of this.#watching.keys()) {
			this.#watching.set(make, connection.session.watch(make(connection)))
		}
	}

	/**
	 * The connection a call goes on. A caller whose signal aborts stops
	 * waiting at once, CancelledError naming what the dial waits for, and
	 * the dial goes on for the others.
	 */
	connection(signal?: AbortSignal, of = 'a call'): Promise<Connection> {
		if (this.#closed) {
			return Promise.reject(mistake('store/closed', 'the store is closed'))
		}
		return unlessCancelled(
			this.#connected(),
			signal,
			() => new CancelledError(`${of}: cancelled while ${this.#waiting}`),
		)
	}

	#connected(): Promise<Connection> {
		if (this.#closed) {
			return Promise.reject(mistake('store/closed', 'the store is closed'))
		}
		const current = this.#current
		if (current !== undefined) {
			return current.then(
				c => (c.session.ended === undefined && !c.session.goingAway ? c : this.#redial(current)),
				() => this.#redial(current),
			)
		}
		return this.#redial(undefined)
	}

	/** The connection a call goes on, when one is there to take it without waiting. */
	ready(): Connection | undefined {
		const c = this.#dialled
		return c !== undefined && c.session.ended === undefined && !c.session.goingAway ? c : undefined
	}

	// one dial at a time: every caller that found the same dead connection
	// waits for the one new one
	#redial(dead: Promise<Connection> | undefined): Promise<Connection> {
		// a caller that waited on a dial the close let go of finds the link
		// closed: a dial now would be a connection nothing closes
		if (this.#closed) {
			return Promise.reject(mistake('store/closed', 'the store is closed'))
		}
		if (this.#current !== dead && this.#current !== undefined) {
			return this.#connected()
		}
		const dialled = this.#dialAnew()
		this.#current = dialled
		this.#dialled = undefined
		dialled.then(
			connection => {
				this.#last = connection
				if (this.#current === dialled) {
					this.#dialled = connection
				}
			},
			() => {
				if (this.#current === dialled) {
					this.#current = undefined
				}
			},
		)
		return dialled
	}

	/**
	 * A dial of the link's own, under a cancel that only close aborts: once
	 * it has, the dial fails with the close's ClosedError whatever it was
	 * doing, and a connection it made after is closed, since nobody takes it.
	 */
	#dialAnew(): Promise<Connection> {
		const controller = new AbortController()
		this.#dialling = controller
		this.#waiting = 'the store has not answered'
		const dialling: Dialling = {
			signal: controller.signal,
			waiting: what => {
				if (this.#dialling === controller) {
					this.#waiting = what
				}
			},
		}
		const settled = () => {
			if (this.#dialling === controller) {
				this.#dialling = undefined
			}
		}
		// no caller's withSignal reaches a dial that all of them share
		return withoutSignal(() => this.#dial(dialling)).then(
			async connection => {
				settled()
				if (!controller.signal.aborted) {
					this.#attach(connection)
					return connection
				}
				await connection.close()
				throw controller.signal.reason
			},
			(err: unknown) => {
				settled()
				throw controller.signal.aborted ? controller.signal.reason : err
			},
		)
	}

	/**
	 * Runs a call on the link's connection. build makes its REQUEST's body for
	 * that connection, whose handles it may open; run sends it.
	 */
	run<T>(
		idempotence: Idempotence,
		attempt: (connection: Connection) => Promise<T>,
		signal?: AbortSignal,
	): Promise<T> {
		const run = () => this.#run(idempotence, attempt, signal)
		return this.placed === undefined ? run() : this.placed(run)
	}

	async #run<T>(
		idempotence: Idempotence,
		attempt: (connection: Connection) => Promise<T>,
		signal: AbortSignal | undefined,
	): Promise<T> {
		const given = signal ?? currentSignal()
		for (let tries = 0; ; tries++) {
			checkSignal(given)
			const connection = await this.connection(given)
			try {
				return await attempt(connection)
			} catch (err) {
				if (tries < 2 && goesAgain(err, idempotence)) {
					continue
				}
				throw err
			}
		}
	}

	/**
	 * Keeps a stream that follows the store until it closes, a subscription's,
	 * a loop's, a tail's or a watch's, for close to cancel; it returns what
	 * lets the stream go. Once the link is closed it cancels the stream at
	 * once.
	 */
	follow(stream: Stream): () => void {
		if (this.#closed) {
			stream.cancel(mistake('store/closed', 'the store is closed'))
			return () => {}
		}
		this.#followers.add(stream)
		return () => this.#followers.delete(stream)
	}

	/**
	 * `follow` until the stream ends: for one the program may leave half way,
	 * a file's or a walk's it never reads on, or an upload it never ends.
	 */
	followToEnd(stream: Stream): void {
		void stream.finishing().then(this.follow(stream))
	}

	/** Keeps the event loop running until what it returns is called: for work under way between calls, as a lock's hold. */
	hold(): () => void {
		// far off and never meant to fire: only its being armed counts
		const holding = setInterval(() => {}, 2 ** 30)
		return () => clearInterval(holding)
	}

	/**
	 * Gives up on a close that takes too long, or on a server that never hangs
	 * up after one: every call waiting fails with `why`, no connection is
	 * dialled again, and the last one no longer keeps the program running.
	 */
	abandon(why: Error): void {
		this.#closed = true
		this.#dialling?.abort(why)
		this.#last?.abandon(why)
	}

	/**
	 * Closes the connection and every one to come. Each stream that follows
	 * the store is cancelled first, and its end waited for, a moment at most:
	 * one the server still ran would keep a private child, or a sidecar's
	 * connection, draining for ten seconds. A dial under way stops at its next
	 * wait, and every call waiting on it fails ClosedError.
	 */
	async close(): Promise<void> {
		this.#closed = true
		this.#dialling?.abort(mistake('store/closed', 'the store is closed'))
		const followers = [...this.#followers]
		this.#followers.clear()
		for (const stream of followers) {
			stream.cancel(mistake('store/closed', 'the store is closed'))
		}
		await within(
			followerWait,
			followers.map(stream => stream.finishing()),
		)
		const current = this.#current
		this.#current = undefined
		this.#dialled = undefined
		await current?.then(
			c => c.close(),
			() => {},
		)
	}
}

/** How long a store's close waits for the server's end of a stream it cancelled. */
const followerWait = 2_000

/** Waits for every promise, `ms` at most. */
async function within(ms: number, promises: Promise<unknown>[]): Promise<void> {
	if (promises.length === 0) {
		return
	}
	let timer: ReturnType<typeof setTimeout> | undefined
	const late = new Promise<void>(resolve => {
		timer = setTimeout(resolve, ms)
	})
	await Promise.race([Promise.all(promises), late])
	clearTimeout(timer)
}

/**
 * Whether a call that failed goes on another connection: one whose REQUEST
 * had not left, and a read that had. A write that had is OutcomeUnknownError,
 * thrown here; any other failure is the call's own.
 */
export function goesAgain(err: unknown, idempotence: Idempotence): boolean {
	if (!(err instanceof ConnectionLostError || err instanceof UnavailableError)) {
		return false
	}
	const sent = err instanceof ConnectionLostError && err.sent
	if (!sent || idempotence === 'read') {
		return true
	}
	throw mistake(
		'store/outcome-unknown',
		`the connection was lost with the write in flight: ${err.message}`,
	)
}

/** What a download sent: its header, its items, and the trailer that ended it. */
export interface Downloaded {
	header: Uint8Array
	items: Uint8Array[]
	trailer: Uint8Array
}

/**
 * Runs a download to its end: the RESPONSE that heads it, an item a DATA, and
 * the DATA that ends it, giving each item's credit back as it arrives, since
 * the server bounds a page before it sends it. A download the server answers
 * with a RESPONSE that ends it has no items and that RESPONSE for trailer.
 */
export async function download(
	connection: Connection,
	method: number,
	body: Uint8Array,
	signal?: AbortSignal,
): Promise<Downloaded> {
	checkSignal(signal)
	const stream = await connection.session.open(method, body, true)
	const unwatch = watch(signal, stream)
	try {
		const head = await stream.next()
		if (head.end) {
			return { header: head.body, items: [], trailer: head.body }
		}
		const items: Uint8Array[] = []
		for (;;) {
			const event = await stream.next()
			stream.consumed(event.body.length)
			if (event.end) {
				return { header: head.body, items, trailer: event.body }
			}
			items.push(event.body)
		}
	} finally {
		unwatch()
	}
}

export type { Stream }

/**
 * The bytes a piece carries: half what the server takes on a stream before
 * it grants more, so that one piece goes while the last is written, less a
 * piece's own few bytes.
 */
export function pieceOf(connection: Connection): number {
	const agreed = connection.session.agreed
	const most = Math.min(agreed?.maxBody ?? 1 << 20, agreed?.streamCredit ?? 1 << 20)
	return Math.max(1, Math.floor(most / 2) - 16)
}
