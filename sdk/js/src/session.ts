// A connection's protocol, without its bytes' way there and back: frames in,
// frames out, streams, credit both ways, PING, GOAWAY and cancelling, as
// docs/wire.md says them. The transport hands it what it read and takes what
// it writes; nothing here waits on a socket, so the same code serves a Unix
// socket, a Windows pipe, a child's stdio and TLS.

import { createHmac, timingSafeEqual } from 'node:crypto'

import { checkSignal, currentSignal, unlessCancelled } from './cancel.ts'
import {
	CancelledError,
	ClosedError,
	errorOf,
	LimitError,
	limits,
	mistake,
	ProtocolError,
	type TinystoreError,
	UnavailableError,
} from './errors.ts'
import type { Read } from './wire/codec.ts'
import {
	bodyLength,
	checkHeader,
	credit,
	Flag,
	frame,
	granted,
	type Header,
	headerSize,
	Kind,
	kindName,
	parseHeader,
	putHeader,
} from './wire/frame.ts'
import { Reader, Writer } from './wire/msgpack.ts'
import { Failure, GoAway, Hello, methods, Welcome } from './wire/protocol.ts'

export const protocol = 1

/** Each method's name by its number, as the schema spells it: `search.setMany`. */
const methodNames = new Map<number, string>(
	Object.entries(methods).map(([name, number]) => [number, name]),
)

/** A method's name as the schema spells it, for an error the SDK says itself. */
function methodName(method: number): string {
	return methodNames.get(method) ?? `method ${method}`
}

/** What this client lets the server send on a stream before it grants more: a body at least. */
export const downloadWindow = 2 << 20

/**
 * The largest message this client sends and takes in several frames, each
 * within the agreed body: a server that agrees none, released before them,
 * takes and sends a message of one frame.
 */
export const maxMessage = 64 << 20

/** The largest body a WELCOME may come in, before a body is agreed. */
const welcomeMost = 1 << 20

/**
 * The streams the SDK keeps open for itself as long as the store is: what
 * follows a config, and what an instrument's changes go on. A program that
 * did all it had to must end though they are open, so each keeps the event
 * loop alive only while the server owes it an answer.
 */
const ownStreams: ReadonlySet<number> = new Set([
	methods['config.follow'],
	methods['metrics.instruments'],
])

/** A frame past this leaves by itself, so that what a turn's calls are written into stays small. */
const largeFrame = 1 << 15

export type Agreed = Given<Omit<Read<typeof Welcome.fields>, 'proof' | 'durability'>> & {
	/** how far the store's files' commits go, when it was opened with one: full or os */
	durability: string | undefined
}

/** Every field of a message read, each with a value: one the message left out is at its zero. */
type Given<T> = { [K in keyof T]-?: Exclude<T[K], undefined> }

export interface SessionOptions {
	/** a name and version, for the server's logs */
	client: string
	/** a remote connection's token */
	token?: string | undefined
	/** SERVE's secret, whose proof a local server must give before any call */
	secret?: Uint8Array | undefined
	/** sixteen random bytes the proof answers; given with the secret */
	challenge?: Uint8Array | undefined
}

/**
 * The connection was lost with a stream on it. Sent says whether its REQUEST
 * had left: one that had not may go on another connection whatever it was,
 * and one that had is a read to send again or a write whose outcome is
 * unknown.
 */
export class ConnectionLostError extends ClosedError {
	readonly sent: boolean

	constructor(message: string, sent: boolean) {
		super(message)
		this.sent = sent
	}
}

/** A frame of a stream's answer: the RESPONSE, a DATA, or the error that ends it. */
export interface Event {
	kind: 'response' | 'data'
	body: Uint8Array
	end: boolean
}

/**
 * What looks on as a connection's calls go by, a recording or a trace. It is
 * told of a request and of a stream's DATA in the caller's own async context,
 * as they are made, and keeps none of the bodies it is shown.
 */
export interface Watcher {
	/** a stream opens with this request */
	asked(stream: number, method: number, body: Uint8Array): void
	/** the client sends this DATA on it */
	sent(stream: number, body: Uint8Array, end: boolean): void
	/** the server sent a part of its answer, the last with end; an error is a last one that failed */
	answered(stream: number, body: Uint8Array, end: boolean, failed: boolean): void
	/** the connection ended, and every stream with it */
	ended(): void
}

/**
 * What stands between a session and its transport and lets frames through in
 * an order of its own: whole frames that leave, which it hands on with
 * `session.pass`, and each frame that arrives, with `session.take`.
 */
export interface Gate {
	leaving(frames: Uint8Array): void
	arriving(header: Header, body: Uint8Array): void
}

/** How long a call waits for a stream of the connection before the log says what holds them; a test waits less. */
export const longWait = { ms: 10_000 }

type Waiter<T> = { resolve: (v: T) => void; reject: (e: Error) => void }

/**
 * One stream: a client's REQUEST from its frame to the server's final frame,
 * the one span in which its number is in use.
 */
export class Stream {
	readonly id: number
	readonly method: number
	/** the REQUEST has left, so the server may have acted on it */
	sent = false
	/** the server's final frame came, or the connection ended */
	finished = false
	#events: Event[] = []
	#waiting: Waiter<Event> | undefined
	#failure: Error | undefined
	#session: Session
	#uploadCredit: number
	#creditWaiters: Waiter<void>[] = []
	#granting = 0
	#cancelled = false
	#finishing: (() => void)[] = []
	/**
	 * The answers the server owes one of the SDK's own streams, its REQUEST's
	 * and each DATA's; undefined on any other, which is under way to its end.
	 */
	#owed: number | undefined

	constructor(session: Session, id: number, method: number, uploadCredit: number) {
		this.#session = session
		this.id = id
		this.method = method
		this.#uploadCredit = uploadCredit
		this.#owed = ownStreams.has(method) ? 1 : undefined
	}

	/** Whether the program waits for the stream, and so the event loop must run on. */
	get underWay(): boolean {
		return !this.finished && this.#owed !== 0
	}

	/** The next frame of the answer, or its error. */
	next(): Promise<Event> {
		const event = this.#events.shift()
		if (event !== undefined) {
			return Promise.resolve(event)
		}
		if (this.#failure !== undefined) {
			return Promise.reject(this.#failure)
		}
		return new Promise((resolve, reject) => {
			this.#waiting = { resolve, reject }
		})
	}

	/**
	 * Sends a body of an upload as DATA once the stream's credit lets it go;
	 * end says it is the last. Only an empty body ending the upload may be
	 * empty.
	 */
	async send(body: Uint8Array, end: boolean): Promise<void> {
		while (!this.finished && this.#uploadCredit < body.length) {
			await new Promise<void>((resolve, reject) => this.#creditWaiters.push({ resolve, reject }))
		}
		if (this.finished) {
			throw this.#failure ?? new ClosedError('the stream ended before its upload did')
		}
		this.#uploadCredit -= body.length
		if (this.#owed !== undefined) {
			this.#session.changing(this, () => this.#owed!++)
		}
		this.#session.sending(this, body, end)
		this.#session.enqueue(this, frame(Kind.data, end ? Flag.end : 0, 0, this.id, body), body.length)
	}

	/**
	 * Gives back what a DATA the server sent took of the stream's credit, once
	 * the caller has done with it; a grant goes once half the window has.
	 */
	consumed(n: number): void {
		if (this.finished) {
			return
		}
		this.#granting += n
		if (this.#granting >= downloadWindow / 2) {
			this.#grant()
		}
	}

	/** `consumed`, its grant sent at once: a server that waits for it before it sends what comes next. */
	giveBack(n: number): void {
		if (!this.finished) {
			this.#granting += n
			this.#grant()
		}
	}

	#grant(): void {
		this.#session.post(credit(this.id, this.#granting))
		this.#granting = 0
	}

	/**
	 * Asks the server to stop. A stream whose REQUEST has not left never
	 * leaves; one that has keeps its number until the server's final frame,
	 * which is dropped. What waits on it fails with `failure`.
	 */
	cancel(failure: Error = new CancelledError('the call was cancelled')): void {
		if (this.finished || this.#cancelled) {
			return
		}
		this.#cancelled = true
		this.#session.cancel(this)
		this.fail(failure)
	}

	/** Resolves once the server's final frame came, or the connection ended. */
	finishing(): Promise<void> {
		if (this.finished) {
			return Promise.resolve()
		}
		return new Promise(resolve => this.#finishing.push(resolve))
	}

	get cancelled(): boolean {
		return this.#cancelled
	}

	deliver(event: Event): void {
		if (this.#owed !== undefined && this.#owed > 0) {
			this.#session.changing(this, () => this.#owed!--)
		}
		if (this.#cancelled) {
			return
		}
		const waiting = this.#waiting
		if (waiting !== undefined) {
			this.#waiting = undefined
			waiting.resolve(event)
			return
		}
		this.#events.push(event)
	}

	/** Ends what waits on the stream with err; events already arrived are read first. */
	fail(err: Error): void {
		this.#failure ??= err
		const waiting = this.#waiting
		this.#waiting = undefined
		waiting?.reject(err)
		for (const w of this.#creditWaiters.splice(0)) {
			w.reject(err)
		}
	}

	grant(n: number): void {
		this.#uploadCredit += n
		for (const w of this.#creditWaiters.splice(0)) {
			w.resolve()
		}
	}

	finish(): void {
		this.finished = true
		for (const w of this.#creditWaiters.splice(0)) {
			w.resolve()
		}
		for (const finished of this.#finishing.splice(0)) {
			finished()
		}
		this.#unwatch?.()
		this.#unwatch = undefined
	}

	/** Cancels the stream when the signal aborts, until the stream finishes. */
	watchSignal(signal: AbortSignal): void {
		this.#unwatch = watch(signal, this)
	}

	#unwatch: (() => void) | undefined
}

/**
 * A call that left the moment it was made, a REQUEST the RESPONSE answers:
 * its answer is read where it arrives and given to whoever asked, with no
 * stream's state between. Nothing cancels it.
 */
class Direct {
	readonly method: number
	readonly read: (r: Reader) => unknown
	readonly resolve: (value: never) => void
	readonly reject: (err: Error) => void

	constructor(
		method: number,
		read: (r: Reader) => unknown,
		resolve: (value: never) => void,
		reject: (err: Error) => void,
	) {
		this.method = method
		this.read = read
		this.resolve = resolve
		this.reject = reject
	}
}

/** A frame waiting for the connection's credit, in the order it was asked for. */
interface Queued {
	stream: Stream
	bytes: Uint8Array
	counted: number
	request: boolean
}

/**
 * The protocol of one connection. It writes through send, which the
 * transport takes whole, and reads what receive is given, frames split
 * anywhere.
 */
export class Session {
	readonly #send: (bytes: Uint8Array) => void
	readonly #holdLoop: (held: boolean) => void
	readonly #options: SessionOptions
	/** resolves with what the WELCOME agreed, or rejects with why there is none */
	readonly welcomed: Promise<Agreed>
	#welcome: Waiter<Agreed>
	#agreed: Agreed | undefined

	#streams = new Map<number, Stream | Direct>()
	#saidFull = false
	// the calls and streams the program waits for, the handshake the first:
	// the event loop is held from the first of them to the last
	#underWay = 1
	#next = 0
	#waitingToOpen: Waiter<void>[] = []
	#queue: Queued[] = []
	#credit = 0
	// the bytes of the requests in pieces whose streams have not ended, which
	// the server holds together within the max message, and who waits for room
	#sendingInPieces = 0
	#roomForPieces: (() => void)[] = []
	// the pieces of each answer that came in several frames, until its last
	#joining = new Map<number, { pieces: Uint8Array[]; length: number }>()

	// what leaves in this turn's one write: every frame asked for is written
	// here, a call's body straight from its fields
	#out = new Writer(1 << 12)
	#flushing = false
	readonly #leave = () => this.#flush()
	readonly #reader = new Reader(new Uint8Array(0))

	// a frame's first part, as long as the whole frame, and how much of it came
	#partial: Uint8Array | undefined
	#gathered = 0
	#goingAway = false
	#ended: Error | undefined
	// both undefined unless a test or a trace asked: a call then costs one look at each
	#watchers: readonly Watcher[] | undefined
	#gate: Gate | undefined
	readonly #endListeners: ((err: Error) => void)[] = []

	/**
	 * `hold` keeps the program's event loop running for the server's answers,
	 * or lets it go: held as the session begins, let go once nothing is under
	 * way, and held again by the next call.
	 */
	constructor(
		send: (bytes: Uint8Array) => void,
		options: SessionOptions,
		hold: (held: boolean) => void = () => {},
	) {
		this.#send = send
		this.#holdLoop = hold
		this.#options = options
		let welcome!: Waiter<Agreed>
		this.welcomed = new Promise<Agreed>((resolve, reject) => {
			welcome = { resolve, reject }
		})
		this.#welcome = welcome
		// a caller that never awaits the handshake still hears of its end
		this.welcomed.catch(() => {})
		this.post(
			frame(
				Kind.hello,
				0,
				0,
				0,
				Hello.encode({
					protocol,
					client: options.client,
					token: options.token,
					streamCredit: downloadWindow,
					challenge: options.challenge,
					maxMessage,
				}),
			),
		)
	}

	get agreed(): Agreed | undefined {
		return this.#agreed
	}

	/** The server said GOAWAY: no stream opens here any more. */
	get goingAway(): boolean {
		return this.#goingAway
	}

	/** Why the connection ended, once it has. */
	get ended(): Error | undefined {
		return this.#ended
	}

	/** Tells watcher of every call from now on, until what it returns is called. */
	watch(watcher: Watcher): () => void {
		this.#watchers = [...(this.#watchers ?? []), watcher]
		return () => {
			const left = this.#watchers?.filter(each => each !== watcher) ?? []
			this.#watchers = left.length === 0 ? undefined : left
		}
	}

	/** Has every frame after the handshake go through gate. */
	gated(gate: Gate): void {
		this.#gate = gate
	}

	/** Lets frames the gate held leave. */
	pass(frames: Uint8Array): void {
		if (this.#ended === undefined) {
			this.#send(frames)
		}
	}

	/** Takes a frame the gate held, as if it arrived now. */
	take(header: Header, body: Uint8Array): void {
		if (this.#ended !== undefined) {
			return
		}
		try {
			this.#takeFrame(header, body, 0, body.length, true)
		} catch (err) {
			this.fault(err instanceof Error ? err : new ProtocolError(String(err)))
		}
	}

	/**
	 * Ends one stream as a lost connection ends them all, its request sent and
	 * its answer never to come: what a test that loses answers does.
	 */
	lose(id: number): void {
		const stream = this.#streams.get(id)
		const lost = new ConnectionLostError('the connection ended: a test lost this answer', true)
		if (stream instanceof Stream) {
			this.#release(stream)
			stream.fail(lost)
		} else if (stream !== undefined) {
			this.#streams.delete(id)
			this.#done()
			this.#waitingToOpen.shift()?.resolve()
			stream.reject(lost)
		}
	}

	/** A stream's DATA leaves, told to whoever watches. */
	sending(stream: Stream, body: Uint8Array, end: boolean): void {
		for (const watcher of this.#watchers ?? []) {
			watcher.sent(stream.id, body, end)
		}
	}

	#write(frames: Uint8Array): void {
		if (this.#gate === undefined) {
			this.#send(frames)
		} else {
			this.#gate.leaving(frames)
		}
	}

	/** Streams in use, their final frames not yet come. */
	get streams(): number {
		return this.#streams.size
	}

	#began(): void {
		this.#underWay++
		if (this.#underWay === 1) {
			this.#holdLoop(true)
		}
	}

	#done(): void {
		this.#underWay--
		if (this.#underWay === 0) {
			this.#holdLoop(false)
		}
	}

	/** Makes a change that may begin or end a stream's being under way, and holds the event loop accordingly. */
	changing(stream: Stream, change: () => void): void {
		const before = stream.underWay
		change()
		if (stream.underWay !== before) {
			if (before) {
				this.#done()
			} else {
				this.#began()
			}
		}
	}

	onEnd(listener: (err: Error) => void): void {
		if (this.#ended !== undefined) {
			listener(this.#ended)
			return
		}
		this.#endListeners.push(listener)
	}

	/**
	 * Opens a stream with its REQUEST. End says the REQUEST is the client's
	 * whole side; an upload's DATA follows through the stream otherwise. It
	 * waits for the WELCOME, and while the streams in flight are all in use,
	 * each wait until the caller's signal aborts.
	 */
	async open(method: number, body: Uint8Array, end: boolean): Promise<Stream> {
		const signal = currentSignal()
		checkSignal(signal)
		const agreed = await unlessCancelled(this.welcomed, signal)
		const most = agreed.maxMessage > 0 ? agreed.maxMessage : agreed.maxBody
		if (body.length > most) {
			const holds = agreed.maxMessage > 0 ? 'a message holds' : 'a body holds'
			throw new LimitError(
				`${methodName(method)}: a request of ${body.length} bytes, past the ${most} ${holds}`,
				{ limit: limits.requestBytes.name, wanted: String(body.length), bound: String(most) },
			)
		}
		const inPieces = body.length > agreed.maxBody
		while (inPieces && !this.#roomInPieces(body.length, agreed) && this.#usable() === undefined) {
			await new Promise<void>(resolve => this.#roomForPieces.push(resolve))
		}
		while (this.#streams.size >= agreed.inFlight && this.#usable() === undefined) {
			await this.#streamFreed(signal)
		}
		const refused = this.#usable()
		if (refused !== undefined) {
			throw refused
		}
		const stream = new Stream(this, this.#nextID(), method, agreed.streamCredit)
		this.#streams.set(stream.id, stream)
		this.#began()
		for (const watcher of this.#watchers ?? []) {
			watcher.asked(stream.id, method, body)
		}
		if (inPieces) {
			this.#sendInPieces(stream, body, end ? Flag.end : 0, agreed.maxBody)
		} else {
			this.#enqueue({
				stream,
				bytes: frame(Kind.request, end ? Flag.end : 0, method, stream.id, body),
				counted: body.length,
				request: true,
			})
		}
		if (signal !== undefined) {
			stream.watchSignal(signal)
		}
		return stream
	}

	/**
	 * Whether a request of `length` bytes may go in pieces now: the server
	 * holds the messages a connection sends in pieces together within the max
	 * message, from a first piece to its stream's end, and refuses one past
	 * it, so a request waits for those before it to end. One alone always may.
	 */
	#roomInPieces(length: number, agreed: Agreed): boolean {
		return this.#sendingInPieces === 0 || this.#sendingInPieces + length <= agreed.maxMessage
	}

	/**
	 * Queues a request's pieces, each within the body, the last with `last`'s
	 * flags and the rest with MORE: one after another in the queue, so that no
	 * other frame that waits for credit goes between them.
	 */
	#sendInPieces(stream: Stream, body: Uint8Array, last: number, maxBody: number): void {
		this.#sendingInPieces += body.length
		void stream.finishing().then(() => {
			this.#sendingInPieces -= body.length
			for (const resolve of this.#roomForPieces.splice(0)) {
				resolve()
			}
		})
		for (let at = 0; at < body.length; at += maxBody) {
			const piece = body.subarray(at, Math.min(at + maxBody, body.length))
			const flags = at + maxBody >= body.length ? last : Flag.more
			const bytes = frame(Kind.request, flags, stream.method, stream.id, piece)
			this.#queue.push({ stream, bytes, counted: piece.length, request: at === 0 })
		}
		this.#drain()
	}

	/**
	 * Waits for a stream to free; a caller whose signal aborts gives up its
	 * place in the line, which the next caller then has. A long wait is said.
	 */
	#streamFreed(signal: AbortSignal | undefined): Promise<void> {
		return new Promise<void>((resolve, reject) => {
			const abort = () => {
				const at = this.#waitingToOpen.indexOf(waiter)
				if (at >= 0) {
					this.#waitingToOpen.splice(at, 1)
				}
				waiter.reject(new CancelledError('the call was cancelled'))
			}
			const long = setTimeout(() => this.#sayFull(), longWait.ms)
			const done = () => {
				clearTimeout(long)
				signal?.removeEventListener('abort', abort)
			}
			const waiter: Waiter<void> = {
				resolve: () => {
					done()
					resolve()
				},
				reject: err => {
					done()
					reject(err)
				},
			}
			this.#waitingToOpen.push(waiter)
			if (signal?.aborted) {
				abort()
				return
			}
			signal?.addEventListener('abort', abort, { once: true })
		})
	}

	/** Says once a connection what is on its streams: a call waits long, and a file or a loop left half read frees none. */
	#sayFull(): void {
		if (this.#saidFull) {
			return
		}
		this.#saidFull = true
		const counts = new Map<string, number>()
		for (const { method } of this.#streams.values()) {
			const name = methodName(method)
			counts.set(name, (counts.get(name) ?? 0) + 1)
		}
		const most = [...counts].sort(([, a], [, b]) => b - a).slice(0, 3)
		const fields = {
			streams: this.#streams.size,
			in_use: most.map(([name, count]) => `${name} ×${count}`).join(', '),
		}
		// the logger stands on a session in its turn, so it is loaded when there is something to say
		void import('./logger.ts').then(({ sayOwn }) =>
			sayOwn(
				'warn',
				'a call waits, since every stream of the connection is in use: ' +
					"read a file's stream and a loop to its end, or cancel the one that is kept",
				fields,
			),
		)
	}

	/** Why no stream may open now: the connection ended or is going away. */
	#usable(): Error | undefined {
		if (this.#ended !== undefined) {
			return new ConnectionLostError(`the connection ended: ${this.#ended.message}`, false)
		}
		if (this.#goingAway) {
			return new UnavailableError('the server is closing this connection')
		}
		return undefined
	}

	/**
	 * Makes a call in place when nothing makes it wait: `write` writes its
	 * body into the bytes that leave next, and `read` reads its answer where
	 * it arrived, for `resolve`. It says false, having sent nothing, when the
	 * call must wait or may be cancelled: before the WELCOME, under a signal,
	 * with every stream in use, or past the connection's credit. Then `call`
	 * makes it.
	 *
	 * A call an event loop makes costs it a promise and nothing more this way.
	 * Through a stream it cost five, and a copy of its body three times.
	 */
	direct<T>(
		method: number,
		write: (w: Writer) => void,
		read: (r: Reader) => T,
		resolve: (value: T) => void,
		reject: (err: Error) => void,
	): boolean {
		const agreed = this.#agreed
		if (
			agreed === undefined ||
			this.#ended !== undefined ||
			this.#goingAway ||
			this.#queue.length > 0 ||
			this.#streams.size >= agreed.inFlight ||
			currentSignal() !== undefined
		) {
			return false
		}
		const out = this.#out
		const start = out.reserve(headerSize)
		let length: number
		try {
			write(out)
			length = out.length - start - headerSize
		} catch (err) {
			out.truncate(start)
			throw err
		}
		if (length > agreed.maxBody || length > this.#credit) {
			out.truncate(start)
			return false
		}
		const id = this.#nextID()
		putHeader(out.buffer, start, Kind.request, Flag.end, method, id, length)
		this.#credit -= length
		this.#streams.set(id, new Direct(method, read, resolve as (value: never) => void, reject))
		this.#began()
		if (this.#watchers !== undefined) {
			const body = out.buffer.subarray(start + headerSize, start + headerSize + length)
			for (const watcher of this.#watchers) {
				watcher.asked(id, method, body)
			}
		}
		this.#soon()
		return true
	}

	/** A call: one REQUEST, and the RESPONSE that answers it. */
	async call(method: number, body: Uint8Array, signal?: AbortSignal): Promise<Uint8Array> {
		checkSignal(signal)
		const stream = await this.open(method, body, true)
		const unwatch = watch(signal, stream)
		try {
			const event = await stream.next()
			if (event.kind !== 'response' || !event.end) {
				this.fault(
					new ProtocolError(`a ${event.kind} without END answering a call on stream ${stream.id}`),
				)
			}
			return event.body
		} finally {
			unwatch()
		}
	}

	// a stream's number: from 1, never 0 and never one in use, so that a frame
	// for a stream that has ended never reaches the next one
	#nextID(): number {
		for (;;) {
			this.#next = this.#next === 0xffff_ffff ? 1 : this.#next + 1
			if (!this.#streams.has(this.#next)) {
				return this.#next
			}
		}
	}

	enqueue(stream: Stream, bytes: Uint8Array, counted: number): void {
		this.#enqueue({ stream, bytes, counted, request: false })
	}

	#enqueue(q: Queued): void {
		this.#queue.push(q)
		this.#drain()
	}

	// frames that count against the connection's credit leave in the order
	// they were asked for, as far as the credit goes
	#drain(): void {
		while (this.#queue.length > 0) {
			const q = this.#queue[0]!
			if (q.counted > this.#credit) {
				return
			}
			this.#queue.shift()
			this.#credit -= q.counted
			if (q.request) {
				q.stream.sent = true
			}
			this.post(q.bytes)
		}
	}

	/** Writes a frame that does not wait for credit: a CREDIT, a CANCEL, a PONG. */
	post(bytes: Uint8Array): void {
		if (this.#ended !== undefined) {
			return
		}
		if (bytes.length > largeFrame) {
			this.#flush()
			this.#write(bytes)
			return
		}
		this.#out.raw(bytes)
		this.#soon()
	}

	#soon(): void {
		if (!this.#flushing) {
			this.#flushing = true
			queueMicrotask(this.#leave)
		}
	}

	// the frames asked for in one turn leave in one write
	#flush(): void {
		this.#flushing = false
		if (this.#out.length === 0 || this.#ended !== undefined) {
			return
		}
		const bytes = this.#out.bytes()
		this.#out.truncate(0)
		this.#write(bytes)
	}

	cancel(stream: Stream): void {
		if (!stream.sent) {
			this.#release(stream)
			return
		}
		this.post(frame(Kind.cancel, 0, 0, stream.id, new Uint8Array(0)))
	}

	// takes a stream out of use, dropping what of it has not left, its
	// REQUEST too: its number may be named again at once, and a REQUEST left
	// queued would leave on a number the session no longer knows
	#release(stream: Stream): void {
		this.changing(stream, () => stream.finish())
		if (this.#streams.get(stream.id) === stream) {
			this.#streams.delete(stream.id)
		}
		this.#queue = this.#queue.filter(q => q.stream !== stream)
		this.#waitingToOpen.shift()?.resolve()
	}

	/** Takes bytes the transport read: any part of a frame, or several. */
	receive(chunk: Uint8Array): void {
		if (this.#ended !== undefined) {
			return
		}
		const at = this.#partial === undefined ? 0 : this.#gather(chunk)
		if (at === chunk.length || this.#ended !== undefined) {
			return
		}
		const rest = chunk.subarray(at)
		const taken = this.read(rest, rest.length)
		if (taken < rest.length && this.#ended === undefined) {
			this.#hold(rest.subarray(taken))
		}
	}

	// Keeps a frame's first part in bytes as long as the whole frame, once
	// its header has come, which `read` has checked: the rest is written
	// behind it as it comes. A mebibyte that came in sixteen pieces was
	// copied again for each piece before (issue #10).
	#hold(part: Uint8Array): void {
		const length = part.length < headerSize ? headerSize : headerSize + bodyLength(part)
		this.#partial = new Uint8Array(length)
		this.#partial.set(part)
		this.#gathered = part.length
	}

	// writes the chunk's first bytes behind the frame held, reads the frame
	// once it is whole, and says how many of the chunk's bytes it took
	#gather(chunk: Uint8Array): number {
		let at = 0
		for (;;) {
			const partial = this.#partial
			if (partial === undefined) {
				return at
			}
			const taken = Math.min(chunk.length - at, partial.length - this.#gathered)
			partial.set(chunk.subarray(at, at + taken), this.#gathered)
			this.#gathered += taken
			at += taken
			if (this.#gathered < partial.length) {
				return at
			}
			this.#partial = undefined
			if (partial.length === headerSize && bodyLength(partial) > 0) {
				// only its header had come, which says how long the frame is
				this.read(partial, headerSize)
				if (this.#ended === undefined) {
					this.#hold(partial)
				}
				continue
			}
			this.read(partial, partial.length, true)
		}
	}

	/**
	 * Takes the frames whole in the first `length` bytes and says how many
	 * bytes they were: the rest is a frame's first part, which whoever owns
	 * the bytes keeps for its end. Nothing of the bytes is kept here, so their
	 * owner may write them over once this returns, unless they are `kept`:
	 * bytes given to the session, whose bodies are views of them.
	 */
	read(bytes: Uint8Array, length: number, kept = false): number {
		if (this.#ended !== undefined) {
			return length
		}
		let at = 0
		try {
			while (length - at >= headerSize) {
				const h = parseHeader(bytes, at)
				checkHeader(h, this.#agreed?.maxBody ?? welcomeMost)
				const stop = at + headerSize + h.length
				if (stop > length) {
					break
				}
				if (this.#gate === undefined || this.#agreed === undefined) {
					this.#takeFrame(h, bytes, at + headerSize, stop, kept)
				} else {
					this.#gate.arriving(h, bytes.slice(at + headerSize, stop))
				}
				at = stop
			}
		} catch (err) {
			this.fault(err instanceof Error ? err : new ProtocolError(String(err)))
			return length
		}
		return at
	}

	// takes the frame whose body is the bytes from `from` to `to`
	#takeFrame(
		h: ReturnType<typeof parseHeader>,
		bytes: Uint8Array,
		from: number,
		to: number,
		kept: boolean,
	): void {
		if (
			this.#agreed !== undefined &&
			h.kind === Kind.response &&
			((h.flags & Flag.more) !== 0 || this.#joining.has(h.stream))
		) {
			this.#join(h, bytes.slice(from, to))
			return
		}
		if (this.#agreed !== undefined && (h.kind === Kind.response || h.kind === Kind.data)) {
			this.#answer(h, bytes, from, to, kept)
			return
		}
		const body = bytes.slice(from, to)
		if (this.#agreed === undefined) {
			this.#handshake(h.kind, body)
			return
		}
		switch (h.kind) {
			case Kind.credit:
				this.#credited(h.stream, granted(body))
				return
			case Kind.ping:
				this.post(frame(Kind.pong, 0, 0, 0, body))
				return
			case Kind.pong:
				return
			case Kind.goaway:
				this.#goAway(body)
				return
		}
		throw new ProtocolError(`a ${kindName(h.kind)} from the server`)
	}

	// joins a piece of an answer to those before it, and takes the answer as
	// one frame once its last piece came
	#join(h: ReturnType<typeof parseHeader>, piece: Uint8Array): void {
		const most = this.#agreed?.maxMessage ?? 0
		if (most === 0) {
			throw new ProtocolError(`a RESPONSE with MORE on stream ${h.stream}, where none was agreed`)
		}
		const joining = this.#joining.get(h.stream) ?? { pieces: [], length: 0 }
		joining.pieces.push(piece)
		joining.length += piece.length
		if (joining.length > most) {
			throw new ProtocolError(
				`an answer on stream ${h.stream} past the ${most} bytes a message holds`,
			)
		}
		if ((h.flags & Flag.more) !== 0) {
			this.#joining.set(h.stream, joining)
			return
		}
		this.#joining.delete(h.stream)
		const message = new Uint8Array(joining.length)
		let at = 0
		for (const part of joining.pieces) {
			message.set(part, at)
			at += part.length
		}
		this.#answer({ ...h, length: message.length }, message, 0, message.length, true)
	}

	#handshake(kind: number, body: Uint8Array): void {
		if (kind === Kind.goaway) {
			const away = GoAway.decode(body)
			this.end(
				errorOf(away.code ?? 'unavailable', away.message ?? 'the server refused the connection'),
			)
			return
		}
		if (kind !== Kind.welcome) {
			throw new ProtocolError(`a ${kindName(kind)} where the WELCOME belongs`)
		}
		const welcome = Welcome.decode(body)
		if (welcome.protocol !== protocol) {
			throw new ProtocolError(`the server speaks protocol ${welcome.protocol}, not ${protocol}`)
		}
		const { secret, challenge } = this.#options
		if (
			secret !== undefined &&
			challenge !== undefined &&
			!proves(secret, challenge, welcome.proof)
		) {
			throw new ProtocolError(
				'the server cannot prove it read SERVE: another process holds its endpoint',
			)
		}
		const agreed: Agreed = {
			protocol: welcome.protocol,
			server: welcome.server ?? '',
			instance: welcome.instance ?? new Uint8Array(0),
			capability: welcome.capability ?? 'data',
			maxBody: welcome.maxBody ?? 0,
			inFlight: welcome.inFlight ?? 1,
			connectionCredit: welcome.connectionCredit ?? 0,
			streamCredit: welcome.streamCredit ?? 0,
			maxMessage: welcome.maxMessage ?? 0,
			engines: welcome.engines ?? [],
			now: welcome.now ?? 0,
			durability: welcome.durability,
		}
		this.#agreed = agreed
		this.#credit = agreed.connectionCredit
		this.#welcome.resolve(agreed)
		this.#done()
	}

	#answer(
		h: ReturnType<typeof parseHeader>,
		bytes: Uint8Array,
		from: number,
		to: number,
		kept: boolean,
	): void {
		const { kind, flags, stream: id } = h
		const stream = this.#streams.get(id)
		if (stream === undefined) {
			throw new ProtocolError(`a ${kindName(kind)} on stream ${id}, which is not in use`)
		}
		for (const watcher of this.#watchers ?? []) {
			const body = bytes.subarray(from, to)
			watcher.answered(id, body, (flags & Flag.end) !== 0, (flags & Flag.error) !== 0)
		}
		if (stream instanceof Direct) {
			this.#answerDirect(stream, h, bytes, from, to)
			return
		}
		// a body of its own, since events outlive the read's buffer
		const body = kept ? bytes.subarray(from, to) : bytes.slice(from, to)
		const end = (flags & Flag.end) !== 0
		if (end) {
			this.#release(stream)
		}
		if ((flags & Flag.error) !== 0) {
			stream.fail(failureOf(body))
			return
		}
		stream.deliver({ kind: kind === Kind.response ? 'response' : 'data', body, end })
		if (stream.cancelled && kind === Kind.data) {
			stream.consumed(body.length)
		}
	}

	// reads a call's answer where it arrived: what `read` returns holds none of these bytes
	#answerDirect(
		call: Direct,
		h: ReturnType<typeof parseHeader>,
		bytes: Uint8Array,
		from: number,
		to: number,
	): void {
		if (h.kind !== Kind.response || (h.flags & Flag.end) === 0) {
			throw new ProtocolError(
				`a ${kindName(h.kind)} without END answering a call on stream ${h.stream}`,
			)
		}
		this.#streams.delete(h.stream)
		this.#done()
		this.#waitingToOpen.shift()?.resolve()
		if ((h.flags & Flag.error) !== 0) {
			call.reject(failureOf(bytes.slice(from, to)))
			return
		}
		const reader = this.#reader
		reader.reset(bytes, from, to)
		let value: unknown
		try {
			value = call.read(reader)
			reader.end()
		} catch (err) {
			call.reject(err instanceof Error ? err : new ProtocolError(String(err)))
			return
		}
		call.resolve(value as never)
	}

	#credited(id: number, n: number): void {
		if (id === 0) {
			this.#credit += n
			this.#drain()
			return
		}
		const stream = this.#streams.get(id)
		if (stream instanceof Stream) {
			stream.grant(n)
		}
	}

	// after a GOAWAY no stream opens; a REQUEST still waiting for credit goes
	// nowhere and may be sent on another connection
	#goAway(body: Uint8Array): void {
		const away = GoAway.decode(body)
		this.#goingAway = true
		const unsent = new UnavailableError(away.message ?? 'the server is closing this connection')
		for (const q of this.#queue.filter(q => q.request)) {
			q.stream.fail(unsent)
			this.#release(q.stream)
		}
		for (const w of this.#waitingToOpen.splice(0)) {
			w.reject(unsent)
		}
	}

	/** A frame broke the protocol: the connection ends, and whoever runs it closes it. */
	fault(err: Error): void {
		this.end(err instanceof ProtocolError ? err : new ProtocolError(err.message))
	}

	/**
	 * Ends the session: the transport closed, or a frame broke the protocol.
	 * Every stream still open learns whether its REQUEST had left.
	 */
	end(err: Error): void {
		if (this.#ended !== undefined) {
			return
		}
		this.#ended = err
		this.#welcome.reject(err)
		for (const stream of this.#streams.values()) {
			if (stream instanceof Direct) {
				stream.reject(new ConnectionLostError(`the connection ended: ${err.message}`, true))
				continue
			}
			stream.fail(new ConnectionLostError(`the connection ended: ${err.message}`, stream.sent))
			stream.finish()
		}
		this.#streams.clear()
		this.#queue = []
		this.#joining.clear()
		for (const resolve of this.#roomForPieces.splice(0)) {
			resolve()
		}
		for (const w of this.#waitingToOpen.splice(0)) {
			w.reject(new ConnectionLostError(`the connection ended: ${err.message}`, false))
		}
		for (const watcher of this.#watchers ?? []) {
			watcher.ended()
		}
		for (const listener of this.#endListeners.splice(0)) {
			listener(err)
		}
	}
}

/** Cancels a stream when a signal aborts; returns what stops watching. */
export function watch(signal: AbortSignal | undefined, stream: Stream): () => void {
	if (signal === undefined) {
		return () => {}
	}
	const cancel = () => stream.cancel()
	if (signal.aborted) {
		cancel()
		return () => {}
	}
	signal.addEventListener('abort', cancel, { once: true })
	return () => signal.removeEventListener('abort', cancel)
}

/** The error a final frame with ERROR carries. */
export function failureOf(body: Uint8Array): TinystoreError {
	const failure = Failure.decode(body)
	const { code = 'internal', message = '', what = {} } = failure
	// a server that lacks the method lacks its reason too
	return code === 'unimplemented'
		? mistake('store/older-server', message, what)
		: errorOf(code, message, what)
}

/** A WELCOME's proof is the HMAC-SHA256 of the challenge keyed with SERVE's secret. */
export function proves(
	secret: Uint8Array,
	challenge: Uint8Array,
	proof: Uint8Array | undefined,
): boolean {
	if (proof === undefined || proof.length !== 32) {
		return false
	}
	return timingSafeEqual(createHmac('sha256', secret).update(challenge).digest(), proof)
}
