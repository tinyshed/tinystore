// The session without a server: a peer in the test reads the frames it
// writes and answers with frames of its own.

import { describe, expect, test } from 'bun:test'
import { createHmac } from 'node:crypto'
import { createServer } from 'node:net'
import { setTimeout as sleep } from 'node:timers/promises'

import { Channel } from '../src/channels.ts'
import { Connection, knows, Link } from '../src/connection.ts'
import {
	CancelledError,
	ClosedError,
	ConflictError,
	LimitError,
	ProtocolError,
	UnavailableError,
} from '../src/errors.ts'
import { ConnectionLostError, Session, type SessionOptions } from '../src/session.ts'
import { connect } from '../src/store.ts'
import { credit, Flag, frame, headerSize, Kind, parseHeader } from '../src/wire/frame.ts'
import { Empty, Failure, GoAway, Hello, KvEntry, Welcome } from '../src/wire/messages.ts'
import * as protocol from '../src/wire/protocol.ts'

/**
 * What a promise rejected with. Bun's expect(...).rejects waits for a
 * promise without running the event loop's I/O, so a call answered by a
 * server never settles inside it.
 */
async function caught(promise: Promise<unknown>): Promise<unknown> {
	return promise.then(
		() => undefined,
		(err: unknown) => err,
	)
}

interface Frame {
	kind: number
	flags: number
	method: number
	stream: number
	body: Uint8Array
}

/** The other end of a session: what it wrote, a write at a time, and a way to answer. */
class Peer {
	writes: Uint8Array[] = []
	session: Session
	/** whether the session keeps the event loop running, as a transport begins */
	held = true

	constructor(options: Partial<SessionOptions> = {}) {
		this.session = new Session(
			bytes => this.writes.push(bytes),
			{ client: 'test', ...options },
			held => {
				this.held = held
			},
		)
	}

	/** Every frame written since the last look, once the turn's writes have left. */
	async frames(): Promise<Frame[]> {
		await sleep(0)
		const frames: Frame[] = []
		for (const bytes of this.writes.splice(0)) {
			let at = 0
			while (at < bytes.length) {
				const h = parseHeader(bytes, at)
				frames.push({ ...h, body: bytes.slice(at + headerSize, at + headerSize + h.length) })
				at += headerSize + h.length
			}
		}
		return frames
	}

	welcome(fields: Partial<Parameters<typeof Welcome.encode>[0]> = {}): void {
		this.session.receive(
			frame(
				Kind.welcome,
				0,
				0,
				0,
				Welcome.encode({
					protocol: 1,
					server: 'test',
					capability: 'admin',
					maxBody: 1 << 20,
					inFlight: 4,
					connectionCredit: 1 << 20,
					streamCredit: 1 << 16,
					now: Date.now(),
					...fields,
				}),
			),
		)
	}

	answer(
		stream: number,
		body: Uint8Array,
		flags: number = Flag.end,
		kind: number = Kind.response,
	): void {
		this.session.receive(frame(kind, flags, 0, stream, body))
	}
}

const entry = (found: boolean) => KvEntry.encode({ found })

test('a server knows a field from the release that added it on, whatever the release of this SDK', () => {
	const cases: [server: string, field: 'parts' | 'now', known: boolean][] = [
		['v0.10.0', 'parts', false],
		['v0.11.0-rc.1', 'parts', false],
		['v0.11.0', 'parts', true],
		['v0.13.0', 'parts', true],
		['v0.13.0', 'now', false],
		['v0.13.1-rc.1', 'now', false],
		['v0.13.1', 'now', true],
		['v0.14.0', 'now', true],
		['(devel)', 'now', true],
	]
	for (const [server, field, known] of cases) {
		expect(knows(server, field), `${field} by ${server}`).toBe(known)
	}
})

describe('the handshake', () => {
	test('a HELLO leaves first, stating the download window', async () => {
		const peer = new Peer()
		const [hello] = await peer.frames()
		expect(hello?.kind).toBe(Kind.hello)
		const decoded = Hello.decode(hello!.body)
		expect(decoded.protocol).toBe(1)
		expect(decoded.streamCredit).toBe(2 << 20)
	})

	test('a proof that checks lets the calls go; one that does not ends the connection', async () => {
		const secret = new Uint8Array(32).fill(7)
		const challenge = new Uint8Array(16).fill(9)
		const proof = createHmac('sha256', secret).update(challenge).digest()

		const good = new Peer({ secret, challenge })
		good.welcome({ proof })
		expect((await good.session.welcomed).capability).toBe('admin')

		const bad = new Peer({ secret, challenge })
		bad.welcome({ proof: new Uint8Array(32) })
		expect(await caught(bad.session.welcomed)).toBeInstanceOf(ProtocolError)
	})

	test('a GOAWAY where the WELCOME belongs is its code', async () => {
		const peer = new Peer()
		peer.session.receive(
			frame(
				Kind.goaway,
				0,
				0,
				0,
				GoAway.encode({ code: 'limit', message: 'too many connections' }),
			),
		)
		expect(await caught(peer.session.welcomed)).toBeInstanceOf(LimitError)
	})
})

describe('calls', () => {
	test('a call is a REQUEST and the RESPONSE that answers it, in any order', async () => {
		const peer = new Peer()
		peer.welcome()
		await peer.frames()
		const first = peer.session.call(0x0102, new Uint8Array([0x80]))
		const second = peer.session.call(0x0102, new Uint8Array([0x80]))
		const requests = await peer.frames()
		expect(requests.map(f => [f.kind, f.flags, f.method])).toEqual([
			[Kind.request, Flag.end, 0x0102],
			[Kind.request, Flag.end, 0x0102],
		])
		peer.answer(requests[1]!.stream, entry(true))
		peer.answer(requests[0]!.stream, entry(false))
		expect(KvEntry.decode(await second).found).toBe(true)
		expect(KvEntry.decode(await first).found).toBe(false)
	})

	test('the frames asked for in one turn leave in one write', async () => {
		const peer = new Peer()
		peer.welcome()
		await peer.frames()
		for (let i = 0; i < 3; i++) {
			peer.session.call(0x0102, new Uint8Array([0x80]))
		}
		await sleep(0)
		expect(peer.writes.length).toBe(1)
	})

	test('an error ends its call as its code', async () => {
		const peer = new Peer()
		peer.welcome()
		const call = peer.session.call(0x0104, new Uint8Array([0x80]))
		const [request] = (await peer.frames()).filter(f => f.kind === Kind.request)
		peer.answer(
			request!.stream,
			Failure.encode({ code: 'conflict', message: 'state changed', what: { bucket: 'sessions' } }),
			Flag.end | Flag.error,
		)
		const err = await call.catch(e => e)
		expect(err).toBeInstanceOf(ConflictError)
		expect(err.what).toEqual({ bucket: 'sessions' })
	})

	test('a request past the agreed body is refused before it leaves', async () => {
		const peer = new Peer()
		peer.welcome({ maxBody: 8 })
		expect(await caught(peer.session.call(0x0104, new Uint8Array(9)))).toBeInstanceOf(LimitError)
	})

	test('no more streams open than the WELCOME lets fly', async () => {
		const peer = new Peer()
		peer.welcome({ inFlight: 2 })
		await peer.frames()
		const calls = [0, 1, 2].map(() => peer.session.call(0x0102, new Uint8Array([0x80])))
		const flying = (await peer.frames()).filter(f => f.kind === Kind.request)
		expect(flying.length).toBe(2)
		peer.answer(flying[0]!.stream, entry(true))
		await calls[0]
		const third = (await peer.frames()).filter(f => f.kind === Kind.request)
		expect(third.length).toBe(1)
		expect(third[0]!.stream).not.toBe(flying[1]!.stream)
	})

	test("requests wait for the connection's credit, in the order they were asked for", async () => {
		const peer = new Peer()
		peer.welcome({ connectionCredit: 10 })
		await peer.frames()
		peer.session.call(0x0104, new Uint8Array(6))
		peer.session.call(0x0104, new Uint8Array(6))
		expect((await peer.frames()).length).toBe(1)
		peer.session.receive(credit(0, 6))
		const next = await peer.frames()
		expect(next.map(f => f.body.length)).toEqual([6])
	})
})

describe('streams', () => {
	test('a download grants its credit back once half the window is read', async () => {
		const peer = new Peer()
		peer.welcome()
		await peer.frames()
		const stream = await peer.session.open(0x010d, new Uint8Array([0x80]), true)
		await peer.frames()
		peer.answer(stream.id, Empty.encode({}), 0)
		const chunk = new Uint8Array(1 << 19)
		peer.answer(stream.id, chunk, 0, Kind.data)
		peer.answer(stream.id, chunk, 0, Kind.data)
		expect((await stream.next()).kind).toBe('response')
		stream.consumed((await stream.next()).body.length)
		expect((await peer.frames()).length).toBe(0)
		stream.consumed((await stream.next()).body.length)
		const [grant] = await peer.frames()
		expect(grant?.kind).toBe(Kind.credit)
		expect(new DataView(grant!.body.buffer).getUint32(0, true)).toBe(1 << 20)
	})

	test("an upload's DATA waits for the stream's credit", async () => {
		const peer = new Peer()
		peer.welcome({ streamCredit: 4 })
		await peer.frames()
		const stream = await peer.session.open(0x0309, new Uint8Array([0x80]), false)
		await stream.send(new Uint8Array(4), false)
		const sending = stream.send(new Uint8Array(4), true)
		const sent = await peer.frames()
		expect(sent.map(f => f.kind)).toEqual([Kind.request, Kind.data])
		peer.session.receive(credit(stream.id, 4))
		await sending
		expect((await peer.frames()).map(f => [f.kind, f.flags])).toEqual([[Kind.data, Flag.end]])
	})

	test('a call cancelled before its REQUEST leaves never leaves', async () => {
		const peer = new Peer()
		peer.welcome({ connectionCredit: 1 })
		await peer.frames()
		peer.session.call(0x0104, new Uint8Array([0x80])).catch(() => {})
		const controller = new AbortController()
		const cancelled = peer.session.call(0x0104, new Uint8Array(1), controller.signal)
		await sleep(0)
		controller.abort()
		expect(await caught(cancelled)).toBeInstanceOf(CancelledError)
		peer.session.receive(credit(0, 1))
		expect((await peer.frames()).filter(f => f.kind === Kind.request).length).toBe(1)
	})

	test('a call cancelled in flight sends CANCEL and keeps its number until the final frame', async () => {
		const peer = new Peer()
		peer.welcome()
		await peer.frames()
		const controller = new AbortController()
		const call = peer.session.call(0x0102, new Uint8Array([0x80]), controller.signal)
		const [request] = await peer.frames()
		controller.abort()
		expect(await caught(call)).toBeInstanceOf(CancelledError)
		const [cancel] = await peer.frames()
		expect([cancel?.kind, cancel?.stream]).toEqual([Kind.cancel, request!.stream])
		expect(peer.session.streams).toBe(1)
		peer.answer(request!.stream, entry(true))
		expect(peer.session.streams).toBe(0)
	})
})

describe('the event loop', () => {
	test('is held by the handshake, by each call and by a stream to its end', async () => {
		const peer = new Peer()
		expect(peer.held).toBe(true)
		peer.welcome()
		expect(peer.held).toBe(false)

		const calls = [1, 2].map(() => peer.session.call(protocol.methods['kv.get'], Empty.encode({})))
		await peer.frames()
		peer.answer(1, entry(true))
		expect(peer.held).toBe(true)
		peer.answer(2, entry(true))
		expect(peer.held).toBe(false)
		await Promise.all(calls)

		const subscribed = protocol.methods['channels.subscribe']
		const stream = await peer.session.open(subscribed, Empty.encode({}), true)
		await peer.frames()
		peer.answer(stream.id, Empty.encode({}), 0)
		expect(peer.held).toBe(true)
		stream.cancel()
		expect(peer.held).toBe(true)
		peer.answer(stream.id, Empty.encode({}), Flag.end, Kind.data)
		expect(peer.held).toBe(false)
	})

	test('is held by a stream of the SDK’s own only while it is owed an answer', async () => {
		const peer = new Peer()
		peer.welcome()
		const instruments = protocol.methods['metrics.instruments']
		const stream = await peer.session.open(instruments, Empty.encode({}), false)
		await peer.frames()
		expect(peer.held).toBe(true)
		peer.answer(stream.id, Empty.encode({}), 0)
		expect(peer.held).toBe(false)

		// two batches, each answered
		await stream.send(Uint8Array.of(0x80), false)
		await stream.send(Uint8Array.of(0x80), false)
		peer.answer(stream.id, Empty.encode({}), 0, Kind.data)
		expect(peer.held).toBe(true)
		peer.answer(stream.id, Empty.encode({}), 0, Kind.data)
		expect(peer.held).toBe(false)

		// what nobody asked for owes nothing
		peer.answer(stream.id, Empty.encode({}), 0, Kind.data)
		await stream.send(Uint8Array.of(0x80), false)
		expect(peer.held).toBe(true)
		peer.answer(stream.id, Empty.encode({}), Flag.end, Kind.data)
		expect(peer.held).toBe(false)
	})
})

describe('the end of a connection', () => {
	test('a GOAWAY refuses new streams and the REQUESTs that have not left', async () => {
		const peer = new Peer()
		peer.welcome({ connectionCredit: 1 })
		await peer.frames()
		const sent = peer.session.call(0x0104, new Uint8Array([0x80]))
		const unsent = peer.session.call(0x0104, new Uint8Array([0x80]))
		const [request] = (await peer.frames()).filter(f => f.kind === Kind.request)
		peer.session.receive(
			frame(Kind.goaway, 0, 0, 0, GoAway.encode({ code: 'unavailable', message: 'closing' })),
		)
		expect(await caught(unsent)).toBeInstanceOf(UnavailableError)
		await expect(peer.session.call(0x0102, new Uint8Array([0x80]))).rejects.toBeInstanceOf(
			UnavailableError,
		)
		peer.answer(request!.stream, entry(true))
		expect(KvEntry.decode(await sent).found).toBe(true)
	})

	// contract: WIRE-07
	test('a REQUEST a GOAWAY refused stays unsent when the credit comes back', async () => {
		const peer = new Peer()
		peer.welcome({ connectionCredit: 1 })
		await peer.frames()
		const sent = peer.session.call(0x0104, new Uint8Array([0x80]))
		const unsent = peer.session.call(0x0104, new Uint8Array([0x80]))
		const [request] = (await peer.frames()).filter(f => f.kind === Kind.request)
		peer.session.receive(
			frame(Kind.goaway, 0, 0, 0, GoAway.encode({ code: 'unavailable', message: 'closing' })),
		)
		expect(await caught(unsent)).toBeInstanceOf(UnavailableError)
		// the server grants credit back as it finishes the streams it still runs
		peer.session.receive(credit(0, 1))
		expect((await peer.frames()).filter(f => f.kind === Kind.request)).toEqual([])
		peer.answer(request!.stream, entry(true))
		expect(KvEntry.decode(await sent).found).toBe(true)
		expect(peer.session.ended).toBeUndefined()
	})

	test('a lost connection tells each stream whether its REQUEST had left', async () => {
		const peer = new Peer()
		peer.welcome({ connectionCredit: 1 })
		await peer.frames()
		const sent = peer.session.call(0x0104, new Uint8Array([0x80])).catch(e => e)
		const unsent = peer.session.call(0x0104, new Uint8Array([0x80])).catch(e => e)
		await peer.frames()
		peer.session.end(new Error('reset'))
		const [a, b] = await Promise.all([sent, unsent])
		expect(a).toBeInstanceOf(ConnectionLostError)
		expect(a.sent).toBe(true)
		expect(b).toBeInstanceOf(ConnectionLostError)
		expect(b.sent).toBe(false)
	})

	test('a PING is answered with its bytes', async () => {
		const peer = new Peer()
		peer.welcome()
		await peer.frames()
		const ping = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8])
		peer.session.receive(frame(Kind.ping, 0, 0, 0, ping))
		const [pong] = await peer.frames()
		expect(pong?.kind).toBe(Kind.pong)
		expect(pong?.body).toEqual(ping)
	})

	test('a frame that breaks the protocol ends the session', async () => {
		const peer = new Peer()
		peer.welcome()
		const call = peer.session.call(0x0102, new Uint8Array([0x80])).catch(e => e)
		await peer.frames()
		peer.session.receive(frame(Kind.request, Flag.end, 0x0102, 1, new Uint8Array([0x80])))
		expect(peer.session.ended).toBeInstanceOf(ProtocolError)
		expect(await call).toBeInstanceOf(ConnectionLostError)
	})

	test('frames split anywhere read as whole', async () => {
		const peer = new Peer()
		const welcome = frame(
			Kind.welcome,
			0,
			0,
			0,
			Welcome.encode({
				protocol: 1,
				maxBody: 1 << 20,
				inFlight: 1,
				connectionCredit: 1 << 20,
				streamCredit: 1,
			}),
		)
		for (const b of welcome) {
			peer.session.receive(new Uint8Array([b]))
		}
		expect((await peer.session.welcomed).inFlight).toBe(1)
	})

	test('a long answer in many pieces, its header split too, reads as whole', async () => {
		const peer = new Peer()
		peer.welcome()
		await peer.frames()
		const long = peer.session.call(0x0102, new Uint8Array([0x80]))
		const short = peer.session.call(0x0102, new Uint8Array([0x80]))
		const [first, second] = (await peer.frames()).filter(f => f.kind === Kind.request)
		const body = new Uint8Array(300_000).map((_, n) => n % 251)
		const bytes = new Uint8Array([
			...frame(Kind.response, Flag.end, 0, first!.stream, body),
			...frame(Kind.response, Flag.end, 0, second!.stream, entry(true)),
		])
		// a piece ends inside the first header, another inside the second
		const cuts = [0, 5, 70_000, 140_001, 300_011, 300_014, bytes.length]
		for (let n = 1; n < cuts.length; n++) {
			peer.session.receive(bytes.subarray(cuts[n - 1], cuts[n]))
		}
		expect(await long).toEqual(body)
		expect(KvEntry.decode(await short).found).toBe(true)
	})
})

describe('a subscription', () => {
	test('stopped while it subscribes again cancels the stream it then gets', async () => {
		const peers = [new Peer(), new Peer()]
		let dials = 0
		const link = new Link(() => {
			const peer = peers[dials++]!
			const transport = { write: () => {}, hold: () => {}, close: () => {} }
			return Connection.overPipe(peer.session, transport)
		})
		const [lost, next] = peers as [Peer, Peer]
		lost.welcome()
		const subscribing = new Channel<string>(link, 'chat').subscribe(() => {})
		const [first] = (await lost.frames()).filter(f => f.kind === Kind.request)
		lost.answer(first!.stream, Empty.encode({}), 0)
		const sub = await subscribing

		lost.session.end(new Error('reset'))
		next.welcome()
		const [again] = (await next.frames()).filter(f => f.kind === Kind.request)
		const stopping = sub.stop()
		next.answer(again!.stream, Empty.encode({}), 0)
		await stopping
		const cancels = (await next.frames()).filter(f => f.kind === Kind.cancel)
		expect(cancels.map(f => f.stream)).toEqual([again!.stream])
	})
})

// a server nobody listens on fails as the store's kind on every platform,
// not as the socket's error, which differs between them
test('an address nobody listens on is closed', async () => {
	const probe = createServer()
	await new Promise<void>(listening => probe.listen(0, '127.0.0.1', listening))
	const { port } = probe.address() as { port: number }
	await new Promise(closed => probe.close(closed))
	const err = await caught(connect(`tcp://127.0.0.1:${port}`, { token: 'unused' }))
	expect(err).toBeInstanceOf(ClosedError)
	expect((err as Error).message).toContain(`cannot reach tcp://127.0.0.1:${port}`)
})

describe('messages in several frames', () => {
	/** A WELCOME of the schema's, which a max message is a field of. */
	const welcome = (peer: Peer, fields: { maxBody: number; maxMessage?: number }) =>
		peer.session.receive(
			frame(
				Kind.welcome,
				0,
				0,
				0,
				protocol.Welcome.encode({
					protocol: 1,
					server: 'test',
					capability: 'admin',
					inFlight: 4,
					connectionCredit: 1 << 20,
					streamCredit: 1 << 16,
					now: Date.now(),
					...fields,
				}),
			),
		)

	// contract: WIRE-13
	test('a request past the body goes in pieces, and an answer in pieces is joined', async () => {
		const peer = new Peer()
		const [hello] = await peer.frames()
		expect(protocol.Hello.decode(hello!.body).maxMessage).toBe(64 << 20)
		welcome(peer, { maxBody: 4, maxMessage: 64 })
		const answered = peer.session.call(0x0104, Uint8Array.of(0, 1, 2, 3, 4, 5, 6, 7, 8, 9))
		const sent = (await peer.frames()).filter(f => f.kind === Kind.request)
		expect(sent.map(f => [f.flags, f.method, f.stream, f.body.length])).toEqual([
			[Flag.more, 0x0104, 1, 4],
			[Flag.more, 0x0104, 1, 4],
			[Flag.end, 0x0104, 1, 2],
		])
		peer.answer(1, Uint8Array.of(1, 2, 3, 4), Flag.more)
		peer.answer(1, Uint8Array.of(5, 6), Flag.end)
		expect(await answered).toEqual(Uint8Array.of(1, 2, 3, 4, 5, 6))
		expect(peer.session.streams).toBe(0)
	})

	// contract: WIRE-15
	test('a server that agrees no max message is sent one frame, and sends none in pieces', async () => {
		const peer = new Peer()
		welcome(peer, { maxBody: 4 })
		const refused = await caught(peer.session.call(0x0104, new Uint8Array(10)))
		expect(refused).toBeInstanceOf(LimitError)
		expect((refused as LimitError).bound).toBe(4)
		expect((refused as Error).message).toBe(
			'kv.set: a request of 10 bytes, past the 4 a body holds',
		)
		const asked = peer.session.call(0x0102, new Uint8Array(2))
		await peer.frames()
		peer.answer(1, Uint8Array.of(1, 2), Flag.more)
		expect(await caught(asked)).toBeInstanceOf(ClosedError)
		expect(peer.session.ended).toBeInstanceOf(ProtocolError)
	})
})
