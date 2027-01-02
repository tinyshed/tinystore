// The calls of a trace, `traceCalls` at open and `store.calls`: what a store
// was asked inside `withTrace`, summed by what it is and kept in a stream of
// records, `tinystore_calls`, where another process and the command line read
// it. Nothing here is loaded unless a store opens with traceCalls.
//
//     withTrace(t) ─▶ 51 calls ─▶ 2 sums in memory ─▶ quiet for a second ─▶ one event of trace t
//
// A trace has no end a store could see, in Go above all, so its calls are
// written once it has made none for a second, or has gone on for ten.

import { randomBytes } from 'node:crypto'

import { FailureLog } from './background.ts'
import {
	type Asked,
	addSum,
	type CallSum,
	counted,
	declaredOf,
	goesOn,
	handleIn,
	isHousekeeping,
	Names,
	spelledMs,
	spellSums,
} from './calls.ts'
import type { Link } from './connection.ts'
import { InvalidError } from './errors.ts'
import { sayOwn } from './logger.ts'
import { asOwnWork, isOwnWork } from './own-work.ts'
import { lasts } from './recording.ts'
import { AllEvents, type Events, type NewEvent, openEvents } from './records.ts'
import type { Watcher } from './session.ts'
import { type Duration, ms } from './time.ts'
import { currentTrace, hexOf, type Trace } from './trace.ts'
import { insideStoreTx } from './tx.ts'

/** Which traces' calls a store keeps; a trace either takes is kept. */
export interface TraceCallsOptions {
	/** the share of traces kept, 0.01 one in a hundred: the same ones in every process, picked by the trace's id */
	sample?: number
	/** keeps a trace whose calls took longer than this, from its first call to its last answer */
	slowerThan?: Duration
}

/** The calls of one trace, as `store.calls` gives them. */
export interface TraceCalls {
	/** how many calls there were, 0 for a trace nothing was kept of */
	count: number
	/** how long it took from its first call to its last answer, in milliseconds; the longest of them when several processes had a part */
	took: number
	/** the calls summed by what they are, the most repeated first */
	calls: CallSum[]
	/** the same as text, a line for each sum */
	summary(): string
}

const stream = 'tinystore_calls'
const keep = '7d'

/** How long a trace makes no call before its calls are written, and the longest it gathers them, in milliseconds. */
const settled = 1_000
const longest = 10_000

/** Different calls of one trace told apart; those past them are summed by their method alone. */
const mostSums = 100

/** Traces gathered at once; past them the oldest is written early. */
const mostTraces = 10_000

/** Events an append of several traces carries. */
const batch = 200

/** A trace as the tracer knows it: its ids, and whether its share of traces is kept. */
interface Known {
	traceId: string
	spanId: string
	sampled: boolean
}

/** A trace's calls until they are written. */
interface Gathered {
	traceId: string
	/** the span its first call was made in, or one of its own: the store keeps a trace with a span alone */
	spanId: string
	sampled: boolean
	sums: Map<string, CallSum>
	began: number
	last: number
	underWay: number
}

/** A call of a trace under way. */
interface Asking {
	trace: Gathered | undefined
	asked: Asked | undefined
	inTx: boolean
	at: number
	took: number | undefined
	method: number
	open: Uint8Array | undefined
	statement: { asked: Asked; at: number } | undefined
}

/** Gathers the calls of each trace and writes those of the traces that are kept. */
export class CallTracer {
	readonly #sample: number
	readonly #slowerThan: number
	readonly #events: Events
	readonly #traces = new Map<string, Gathered>()
	readonly #ids = new WeakMap<Trace, Known | undefined>()
	readonly #failures = new FailureLog('the calls of traces', sayOwn)
	#timer: ReturnType<typeof setInterval> | undefined

	constructor(link: Link, options: true | TraceCallsOptions) {
		const { sample, slowerThan } = options === true ? { sample: 1 } : checked(options)
		this.#sample = sample ?? 0
		this.#slowerThan = slowerThan === undefined ? Number.POSITIVE_INFINITY : ms(slowerThan)
		this.#events = openEvents(link, stream, { keep })
		link.watch(() => new Tracing(this))
	}

	/** The trace a call is made in, when its calls are gathered. */
	current(): Gathered | undefined {
		const trace = currentTrace()
		if (trace === undefined || isOwnWork()) {
			return undefined
		}
		let known = this.#ids.get(trace)
		if (known === undefined && !this.#ids.has(trace)) {
			const ids = hexOf(trace)
			known = ids && {
				traceId: ids.traceId,
				spanId: ids.spanId ?? randomBytes(8).toString('hex'),
				sampled: shareOf(ids.traceId) < this.#sample,
			}
			this.#ids.set(trace, known)
		}
		if (known === undefined || (!known.sampled && this.#slowerThan === Number.POSITIVE_INFINITY)) {
			return undefined
		}
		return this.#traces.get(known.traceId) ?? this.#gather(known)
	}

	#gather(known: Known): Gathered {
		if (this.#traces.size >= mostTraces) {
			const [oldest] = this.#traces.values()
			void this.#write([oldest!])
		}
		const now = performance.now()
		const gathered = { ...known, sums: new Map(), began: now, last: now, underWay: 0 }
		this.#traces.set(known.traceId, gathered)
		// on no caller's trace, and keeping no program running
		this.#timer ??= asOwnWork(() => setInterval(() => this.#writeSettled(), settled / 4))
		this.#timer.unref()
		return gathered
	}

	#writeSettled(): void {
		const now = performance.now()
		const done = [...this.#traces.values()].filter(
			trace =>
				(trace.underWay === 0 && now - trace.last >= settled) || now - trace.began >= longest,
		)
		void this.#write(done)
		if (this.#traces.size === 0) {
			clearInterval(this.#timer)
			this.#timer = undefined
		}
	}

	/** Writes what was gathered of one trace, or of every one, rather than wait for it to settle. */
	async flush(traceId?: string): Promise<void> {
		const all = [...this.#traces.values()]
		await this.#write(all.filter(each => traceId === undefined || each.traceId === traceId))
	}

	/** Writes what is left and stops. */
	async close(): Promise<void> {
		clearInterval(this.#timer)
		await this.flush()
	}

	async #write(traces: readonly Gathered[]): Promise<void> {
		const kept: NewEvent[] = []
		for (const trace of traces) {
			this.#traces.delete(trace.traceId)
			if (trace.sums.size > 0 && (trace.sampled || trace.last - trace.began > this.#slowerThan)) {
				kept.push(eventOf(trace))
			}
		}
		for (let at = 0; at < kept.length; at += batch) {
			try {
				await asOwnWork(() => this.#events.append(kept.slice(at, at + batch)))
				this.#failures.succeeded()
			} catch (err) {
				this.#failures.failed(err)
			}
		}
	}
}

/** One connection's calls, each told to the trace it was made in. */
class Tracing implements Watcher {
	readonly #tracer: CallTracer
	readonly #under = new Map<number, Asking>()
	readonly #names = new Names()

	constructor(tracer: CallTracer) {
		this.#tracer = tracer
	}

	asked(id: number, method: number, body: Uint8Array): void {
		const declared = declaredOf(method)
		if (declared === undefined) {
			return
		}
		const trace = isHousekeeping(declared) ? undefined : this.#tracer.current()
		if (trace === undefined && !declared.opens) {
			return
		}
		const at = performance.now()
		const asking: Asking = {
			trace,
			asked: trace === undefined ? undefined : this.#names.ask(method, body),
			inTx: declared.method.startsWith('kv.') && insideStoreTx(),
			at,
			took: undefined,
			method,
			open: declared.opens ? body.slice() : undefined,
			statement: undefined,
		}
		if (trace !== undefined) {
			trace.underWay++
			trace.last = at
		}
		this.#under.set(id, asking)
	}

	sent(id: number, body: Uint8Array, end: boolean): void {
		const asking = this.#under.get(id)
		if (asking?.asked?.method === 'sql.tx' && !end) {
			const asked = this.#names.askInTx(body, asking.asked.name)
			asking.statement = asked === undefined ? undefined : { asked, at: performance.now() }
		}
	}

	answered(id: number, body: Uint8Array, end: boolean, failed: boolean): void {
		const asking = this.#under.get(id)
		if (asking === undefined) {
			return
		}
		const now = performance.now()
		const { trace, statement } = asking
		if (trace !== undefined) {
			trace.last = now
			if (statement !== undefined && (end || !goesOn(body))) {
				sum(trace, statement.asked, true, now - statement.at)
				asking.statement = undefined
			}
		}
		if (asking.took === undefined || lasts(asking.method, end)) {
			asking.took = now - asking.at
		}
		// a stream that stays open is its first answer, and none of its trace's calls under way
		if (end || !staysCounted(asking.method)) {
			this.#settle(id, asking)
		}
		if (end && asking.open !== undefined && !failed) {
			this.#names.opened(asking.method, asking.open, handleIn(body))
		}
	}

	ended(): void {
		for (const [id, asking] of this.#under) {
			this.#settle(id, asking)
		}
	}

	#settle(id: number, { trace, asked, inTx, took }: Asking): void {
		this.#under.delete(id)
		if (trace !== undefined && asked !== undefined) {
			trace.underWay--
			sum(trace, asked, inTx, took ?? 0)
		}
	}
}

/** Whether a call is under way until its stream ends, rather than to its first answer. */
function staysCounted(method: number): boolean {
	return lasts(method, true)
}

function sum(trace: Gathered, asked: Asked, inTx: boolean, took: number): void {
	const { method, name, text } = asked
	const call = { method, name, text, inTx, place: undefined, count: 1, took, longest: took }
	addSum(trace.sums, call, mostSums)
}

/** The event a trace's calls are kept as, the same from every SDK. */
function eventOf(trace: Gathered): NewEvent {
	const sums = [...trace.sums.values()]
	const count = countOf(sums)
	const took = rounded(trace.last - trace.began)
	return {
		name: 'calls',
		message: `${counted(count)}, ${spelledMs(took)}`,
		traceId: trace.traceId,
		spanId: trace.spanId,
		fields: {
			count,
			took,
			calls: sums.map(({ place: _, name, text, inTx, ...rest }) => ({
				...rest,
				...(name === undefined ? {} : { name }),
				...(text === undefined ? {} : { text }),
				...(inTx ? { inTx } : {}),
				took: rounded(rest.took),
				longest: rounded(rest.longest),
			})),
		},
	}
}

function countOf(sums: readonly CallSum[]): number {
	return sums.reduce((count, sum) => count + sum.count, 0)
}

/** Milliseconds to the microsecond, past which a clock says nothing. */
function rounded(ms: number): number {
	return Math.round(ms * 1000) / 1000
}

/** The calls kept of a trace, whichever processes made them. */
export async function readCalls(link: Link, traceId: string): Promise<TraceCalls> {
	const sums = new Map<string, CallSum>()
	let took = 0
	const events = new AllEvents(link)
	for (let after: string | undefined; ; ) {
		const page = await events.list({
			streams: [stream],
			traceId,
			...(after === undefined ? {} : { after }),
		})
		for (const event of page.items) {
			const fields = event.fields as { took: number; calls: Partial<CallSum>[] }
			took = Math.max(took, fields.took)
			for (const kept of fields.calls) {
				addSum(sums, {
					name: undefined,
					text: undefined,
					inTx: false,
					place: undefined,
					...(kept as Pick<CallSum, 'method' | 'count' | 'took' | 'longest'>),
				})
			}
		}
		after = page.next
		if (after === undefined) {
			break
		}
	}
	const calls = [...sums.values()].sort((a, b) => b.count - a.count || b.took - a.took)
	const count = countOf(calls)
	return {
		count,
		took,
		calls,
		summary: () => spellSums(`${counted(count)}, ${spelledMs(took)}`, calls),
	}
}

/** Refuses options that keep no trace, and a share that is none. */
function checked(options: TraceCallsOptions): TraceCallsOptions {
	const { sample, slowerThan } = options
	if (sample === undefined && slowerThan === undefined) {
		throw new InvalidError('open: traceCalls keeps no trace without a sample or a slowerThan')
	}
	if (sample !== undefined && !(sample >= 0 && sample <= 1)) {
		throw new InvalidError(`open: traceCalls sample ${sample}: a share of the traces, 0 to 1`)
	}
	return options
}

/**
 * Where a trace falls among all of them, 0 to 1, by its id alone, so that
 * every process keeps the same traces: FNV-1a over its hex digits, since not
 * every maker of ids makes all of them random.
 */
export function shareOf(traceId: string): number {
	let hash = 0x811c9dc5
	for (let i = 0; i < traceId.length; i++) {
		hash = Math.imul(hash ^ traceId.charCodeAt(i), 0x01000193) >>> 0
	}
	return hash / 2 ** 32
}
