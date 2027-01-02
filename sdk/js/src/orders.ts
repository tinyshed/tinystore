// The order a store's calls go in, picked by a seed, for a test: `openTemp`'s
// `order` and `shuffleCalls`.
//
// Embedded, answers come in nearly the same order each time, so a test of two
// requests at once is a test of one order. Here every request is held as it
// leaves and every answer as it arrives, and one at a time is let go, the one
// the seed picks:
//
//     the program          held                         the core
//     get k ─────────────▶ 1 asked ─┐
//     get k ─────────────▶ 2 asked ─┼─ the seed's pick ─▶ runs it alone
//          ◀── the pick ── 1 answered ◀──────────────────
//
// Each call is a stream of its own, which a server may run and answer in any
// order, so no order here is one a real server could not give. The same seed
// gives the same order because the next pick waits until the program has done
// all it can with the last and the core has answered all it will. A call may
// wait for another, a lock's for its holder's release, so no answer is waited
// for without an end: past `patience` it counts as waiting, and comes when it
// comes.

import {
	type Asked,
	type Declared,
	declaredOf,
	following,
	gist,
	goesOn,
	handleIn,
	isHousekeeping,
	Names,
} from './calls.ts'
import { failureOf, type Gate, type Session } from './session.ts'
import { Flag, type Header, headerSize, Kind, parseHeader } from './wire/frame.ts'
import { methods, SqlTxCall } from './wire/protocol.ts'

/** What picks the order of a store's calls. */
export interface Picking {
	seed: number
	/** loses a write's answer after its commit now and then */
	faults: boolean
}

/** How long a call that nothing holds up is waited for, in milliseconds: a slow machine's time, no order's. */
const sure = 5_000

/** The least and the most a call that may wait for another is waited for before it counts as waiting. */
const patience = { least: 15, most: 250 }

/** How long what a write may have let go on is waited for, at least and at most. */
const quiet = { least: 5, most: 50 }

/** One write in this many loses its answer, with faults. */
const lossy = 8

/** A frame, or a message's several, held on its way to the core. */
interface Leaving {
	frames: Uint8Array[]
	line: string
	request: boolean
	end: boolean
}

/** A call as the scheduler knows it: what of it is held on each side, and when its next answer is due. */
class Call {
	readonly session: Session
	readonly id: number
	readonly declared: Declared | undefined
	/** the SDK's own: its frames go through as they come */
	readonly through: boolean
	/** stays open and says more as it happens */
	readonly follows: boolean
	/** the call's number in the order asked and what it is, as its lines begin */
	label = ''
	/** the statement of a transaction that is answered next, as its lines begin */
	statement: string | undefined
	/** the handle's name, a transaction's database */
	name: string | undefined
	/** a request in several frames, until its last came */
	pieces: Uint8Array[] = []
	/** an open's request, which its answer gives a handle for */
	open: Uint8Array | undefined
	readonly leaving: Leaving[] = []
	readonly arrived: { header: Header; body: Uint8Array }[] = []
	/** the core has the request */
	begun = false
	/** the program said its last on the stream */
	said = false
	/** the core did */
	ended = false
	commits = false
	/** when the answer the core owes counts as waiting for another call; undefined while it owes none */
	due: number | undefined
	waiting = false
	/** when a call that nothing holds up went to the core, until its answer came */
	askedAt: number | undefined

	constructor(session: Session, id: number, method: number) {
		this.session = session
		this.id = id
		this.declared = declaredOf(method)
		this.through = this.declared === undefined || isHousekeeping(this.declared)
		this.follows = this.declared !== undefined && following.has(this.declared.method)
	}

	/** It is at the core, unanswered, and only another call or the world moves it. */
	get dormant(): boolean {
		return this.begun && !this.ended && (this.follows || this.waiting)
	}

	/** It holds a database's writer until it ends. */
	get holdsWriter(): boolean {
		return this.begun && !this.ended && this.declared?.method === 'sql.tx'
	}
}

/** One seed's order over a store: the gate of each of its connections, and the one turn at a time. */
export class Orders {
	readonly #random: () => number
	readonly #faults: boolean
	readonly #calls = new Set<Call>()
	readonly #lines: string[] = []
	#asked = 0
	/** keys of locks held, which another hold may wait for */
	#locks = 0
	#running = false
	#open = false
	/** the slowest answer so far of a call nothing held up, in milliseconds */
	#slowest = 0
	/** a write went in while a call was dormant, which it may have woken */
	#stirred = false
	/** ends the wait for an answer that is due */
	#wake: () => void = () => {}

	constructor({ seed, faults }: Picking) {
		this.#random = randomFrom(seed)
		this.#faults = faults
	}

	/** The gate of a connection: what leaves and what arrives waits here for its turn. */
	gate(session: Session): Gate {
		const names = new Names()
		const calls = new Map<number, Call>()
		session.onEnd(() => {
			for (const call of calls.values()) {
				this.#calls.delete(call)
			}
			this.#wake()
		})
		return {
			leaving: frames => this.#leaving(session, names, calls, frames),
			arriving: (header, body) => this.#arriving(session, names, calls, header, body),
		}
	}

	/** The calls in the order they went, a line for each that reached the core or the program. */
	lines(): readonly string[] {
		return this.#lines
	}

	/** Lets everything held go and holds nothing from now on, as the store's close needs. */
	letAll(): void {
		this.#open = true
		for (const call of this.#calls) {
			this.#drain(call)
		}
		this.#wake()
	}

	#leaving(session: Session, names: Names, calls: Map<number, Call>, frames: Uint8Array): void {
		for (let at = 0; at < frames.length; ) {
			const header = parseHeader(frames, at)
			const bytes = frames.slice(at, at + headerSize + header.length)
			at += bytes.length
			if (header.kind === Kind.request && !calls.has(header.stream)) {
				const call = new Call(session, header.stream, header.method)
				calls.set(call.id, call)
				this.#calls.add(call)
			}
			const call = calls.get(header.stream)
			if (call === undefined || header.kind === Kind.credit) {
				session.pass(bytes)
			} else if (header.kind === Kind.cancel) {
				// a call the program gave up goes as it would without a test
				this.#drain(call)
				session.pass(bytes)
			} else {
				this.#hold(call, names, header, bytes)
			}
		}
		this.#kick()
	}

	/** Holds a frame that leaves, a request in several until its last is there. */
	#hold(call: Call, names: Names, header: Header, bytes: Uint8Array): void {
		call.pieces.push(bytes)
		if ((header.flags & Flag.more) !== 0) {
			return
		}
		const frames = call.pieces
		call.pieces = []
		const body = joined(frames.map(frame => frame.subarray(headerSize)))
		const request = header.kind === Kind.request
		const line = request ? this.#asks(call, names, body) : this.#says(call, names, header, body)
		call.leaving.push({ frames, line, request, end: (header.flags & Flag.end) !== 0 })
		if (call.through || this.#open) {
			this.#drain(call)
		}
	}

	#asks(call: Call, names: Names, body: Uint8Array): string {
		if (call.declared === undefined || call.through) {
			call.open = call.declared?.opens ? body : undefined
			return ''
		}
		const asked = names.ask(methods[call.declared.method], body)
		call.name = asked.name
		call.label = this.#labelled(asked)
		return `${call.label}  asked`
	}

	/** What a stream's DATA says: a transaction's statement or its end, a worker's or a run's answer. */
	#says(call: Call, names: Names, header: Header, body: Uint8Array): string {
		if (call.declared?.method !== 'sql.tx') {
			return `${call.label}  ${(header.flags & Flag.end) !== 0 ? 'ends' : 'sends'}`
		}
		const asked = names.askInTx(body, call.name)
		if (asked !== undefined) {
			call.statement = this.#labelled(asked)
			return `${call.statement}  asked`
		}
		call.commits = SqlTxCall.decode(body).commit === true
		return `${call.label}  ${call.commits ? 'commits' : 'rolls back'}`
	}

	#labelled({ method, name, item, text }: Asked): string {
		this.#asked++
		return [this.#asked, method, name, item, text].filter(part => part !== undefined).join(' ')
	}

	#arriving(
		session: Session,
		names: Names,
		calls: Map<number, Call>,
		header: Header,
		body: Uint8Array,
	): void {
		const call = calls.get(header.stream)
		if (call === undefined || header.kind === Kind.credit) {
			session.take(header, body)
			return
		}
		if ((header.flags & Flag.end) !== 0) {
			call.ended = true
			calls.delete(call.id)
			if (call.open !== undefined && (header.flags & Flag.error) === 0) {
				names.opened(methods[call.declared!.method], call.open, handleIn(body))
			}
		}
		if (call.declared?.method === 'locks.hold' && holds(call, header, body)) {
			this.#locks++
		}
		call.arrived.push({ header, body })
		this.#answered(call, header, body)
		if (call.through || this.#open) {
			this.#drain(call)
		}
		this.#wake()
		this.#kick()
	}

	/** Settles what the core still owes the call once this part of its answer came. */
	#answered(call: Call, header: Header, body: Uint8Array): void {
		call.waiting = false
		if (call.askedAt !== undefined) {
			this.#slowest = Math.max(this.#slowest, performance.now() - call.askedAt)
			call.askedAt = undefined
		}
		const more = (header.flags & Flag.more) !== 0
		const parts = call.said && !call.follows
		const rows =
			call.declared?.method === 'sql.tx' && header.kind === Kind.data && !call.ended && goesOn(body)
		if (!call.ended && (more || parts || rows)) {
			// a stream that stays open unknown to `following` says no more, and is not waited for long
			call.due = performance.now() + (more || rows ? sure : patience.most)
			return
		}
		call.due = undefined
	}

	/** Lets all that is held of a call go at once. */
	#drain(call: Call): void {
		for (const leaving of call.leaving.splice(0)) {
			this.#pass(call, leaving)
		}
		for (const { header, body } of call.arrived.splice(0)) {
			call.session.take(header, body)
		}
		if (call.ended) {
			this.#calls.delete(call)
		}
	}

	#kick(): void {
		if (!this.#running && !this.#open) {
			this.#running = true
			void this.#run()
		}
	}

	/**
	 * One turn after another: the program does all it can, the core answers all
	 * it will, and then one thing held, the seed's pick, goes.
	 */
	async #run(): Promise<void> {
		while (!this.#open) {
			await programRan()
			const due = Math.min(...[...this.#calls].map(call => call.due ?? Number.POSITIVE_INFINITY))
			if (due !== Number.POSITIVE_INFINITY) {
				await this.#answerBy(due)
			} else if (this.#stirred) {
				this.#stirred = false
				await passed(within(2 * this.#slowest, quiet))
			} else if (!this.#turn()) {
				break
			}
		}
		// at once, so that what the next microtask asks begins a run of its own
		this.#running = false
	}

	/** Waits for an answer until `due`, past which the calls due by then count as waiting for another. */
	async #answerBy(due: number): Promise<void> {
		await new Promise<void>(resolve => {
			const timer = setTimeout(resolve, Math.max(0, due - performance.now()))
			this.#wake = () => {
				clearTimeout(timer)
				resolve()
			}
		})
		this.#wake = () => {}
		for (const call of this.#calls) {
			if (call.due !== undefined && call.due <= performance.now()) {
				call.due = undefined
				call.waiting = true
			}
		}
	}

	/** Lets one held thing go, a request to the core or an answer to the program; false when nothing is held. */
	#turn(): boolean {
		const turns: (() => void)[] = []
		for (const call of this.#calls) {
			if (call.leaving.length > 0) {
				turns.push(() => this.#pass(call, call.leaving.shift()!))
			}
			if (call.arrived.length > 0) {
				turns.push(() => this.#answer(call))
			}
		}
		turns[Math.floor(this.#random() * turns.length)]?.()
		return turns.length > 0
	}

	#pass(call: Call, leaving: Leaving): void {
		if (leaving.line !== '') {
			this.#lines.push(leaving.line)
		}
		const method = call.declared?.method
		// before this one counts as begun, so that it does not wait for itself
		const limit = this.#mayWait(call) ? within(4 * this.#slowest, patience) : sure
		call.begun = true
		call.said = leaving.end
		if (leaving.request || (leaving.end && !call.follows) || method === 'sql.tx') {
			call.due = performance.now() + limit
			call.askedAt = limit === sure && !call.through ? performance.now() : undefined
		}
		if (method === 'locks.release') {
			this.#locks--
		}
		if (call.declared?.writes && [...this.#calls].some(each => each !== call && each.dormant)) {
			this.#stirred = true
		}
		for (const frame of leaving.frames) {
			call.session.pass(frame)
		}
	}

	/** Whether the core may answer the call only once another has gone on. */
	#mayWait(call: Call): boolean {
		const { method, shape, writes, opens } = call.declared ?? {}
		const others = [...this.#calls].filter(each => each !== call)
		if (method === 'locks.hold') {
			return this.#locks > 0
		}
		if (shape === 'handover') {
			return others.some(each => each.declared?.method === method && each.begun && !each.ended)
		}
		if (shape === 'exchange' && method !== 'sql.tx' && method !== 'jobs.work') {
			return true
		}
		return (writes === true || opens === true) && others.some(each => each.holdsWriter)
	}

	/** Gives the program what arrived of a call: a message of a stream that stays open, or the whole answer. */
	#answer(call: Call): void {
		const answer = call.follows ? call.arrived.splice(0, 1) : call.arrived.splice(0)
		const last = answer.at(-1)!
		if (call.ended && call.arrived.length === 0) {
			this.#calls.delete(call)
		}
		const label = call.ended ? call.label : (call.statement ?? call.label)
		if (this.#loses(call, last.header)) {
			this.#lines.push(`${label}  done, its answer lost`)
			call.session.lose(call.id)
			return
		}
		this.#lines.push(`${label}  ${saidOf(call, last.header, last.body)}`)
		for (const { header, body } of answer) {
			call.session.take(header, body)
		}
	}

	/** Whether the answer is one that faults lose: a write's that succeeded, or a transaction's commit's. */
	#loses(call: Call, { flags }: Header): boolean {
		const { shape, writes, method } = call.declared ?? {}
		const write = writes === true && (shape === 'call' || (method === 'sql.tx' && call.commits))
		const succeeded = (flags & Flag.end) !== 0 && (flags & Flag.error) === 0
		return this.#faults && write && succeeded && this.#random() * lossy < 1
	}
}

/** Whether an answer gives its asker the lock, which its next asker waits for. */
function holds(call: Call, { flags }: Header, body: Uint8Array): boolean {
	return (flags & Flag.error) === 0 && gistOf(call, body) === 'acquired: true'
}

/** What an answer's line says of it. */
function saidOf(call: Call, { kind, flags }: Header, body: Uint8Array): string {
	if ((flags & Flag.error) !== 0) {
		return `failed: ${failureOf(body).message}`
	}
	if (call.follows && kind === Kind.data) {
		return call.ended ? 'ended' : 'a message'
	}
	const said = gistOf(call, body)
	return said === undefined ? 'answered' : `answered, ${said}`
}

function gistOf(call: Call, body: Uint8Array): string | undefined {
	const { shape, method } = call.declared!
	return shape === 'call' || (shape === 'handover' && call.ended)
		? gist(methods[method], body)
		: undefined
}

function joined(pieces: readonly Uint8Array[]): Uint8Array {
	return pieces.length === 1 ? pieces[0]! : new Uint8Array(Buffer.concat(pieces))
}

function within(ms: number, { least, most }: { least: number; most: number }): number {
	return Math.min(most, Math.max(least, ms))
}

function passed(ms: number): Promise<void> {
	return new Promise(resolve => setTimeout(resolve, ms))
}

/**
 * Waits until the program has done all it can without the store: every await
 * that is ready runs before the event loop turns, and the second turn is for
 * what the first one's own callbacks began.
 */
async function programRan(): Promise<void> {
	await new Promise(resolve => setImmediate(resolve))
	await new Promise(resolve => setImmediate(resolve))
}

/** Numbers from 0 to 1, the same ones for the same seed: mulberry32. */
function randomFrom(seed: number): () => number {
	let state = seed >>> 0
	return () => {
		state = (state + 0x6d2b79f5) >>> 0
		let t = Math.imul(state ^ (state >>> 15), state | 1)
		t ^= t + Math.imul(t ^ (t >>> 7), t | 61)
		return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32
	}
}
