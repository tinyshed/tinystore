// What a store was asked while a piece of work ran, call by call, for a test:
// `recordCalls`. Each call is read where it leaves and timed to its answer.

import { AsyncLocalStorage } from 'node:async_hooks'
import { dirname, relative, sep } from 'node:path'
import { fileURLToPath } from 'node:url'

import {
	addSum,
	type CallSum,
	counted,
	declaredOf,
	following,
	goesOn,
	handleIn,
	isHousekeeping,
	Names,
	spellSums,
} from './calls.ts'
import type { Link } from './connection.ts'
import { isOwnWork } from './own-work.ts'
import type { Watcher } from './session.ts'
import { insideStoreTx } from './tx.ts'

/** One call a store got. */
export interface Call {
	/** the method, a statement's kind for SQL: `kv.get`, `sql.all`, `jobs.add` */
	method: string
	/** the bucket's, the database's or the queue's name; undefined for a call on none */
	name: string | undefined
	/** the statement in one line, a ? where each value was; undefined for a call that has none */
	text: string | undefined
	/** it was made inside a transaction */
	inTx: boolean
	/** where the program made it, `src/pages.ts:15`, when the runtime can say */
	place: string | undefined
	/**
	 * how long it took to answer, in milliseconds: to the first answer for a
	 * stream that stays open, as a subscription does, and undefined when none came
	 */
	took: number | undefined
}

/** The calls a store got, in the order they were made. */
export class Calls extends Array<Call> {
	// a map's or a filter's answer is a plain array, which a test compares as one
	static override get [Symbol.species](): ArrayConstructor {
		return Array
	}

	/** The same calls summed: the same method on the same handle with the same statement from the same place. */
	summed(): CallSum[] {
		const sums = new Map<string, CallSum>()
		for (const { took = 0, ...call } of this) {
			addSum(sums, { ...call, count: 1, took, longest: took })
		}
		return [...sums.values()]
	}

	/**
	 * The calls as text, the most repeated first, for a test to print when it fails:
	 *
	 *     51 calls
	 *       ×50 sql.one app select title from pages where id = ?  (9 ms, src/pages.ts:15)
	 *        ×1 sql.all app select id from pages  (1 ms, src/pages.ts:14)
	 */
	summary(): string {
		return spellSums(counted(this.length), this.summed())
	}
}

/** Runs work and gives every call the store got meanwhile, of whoever made it. */
export async function recordOn(link: Link, work: () => unknown): Promise<Calls> {
	const calls = new Calls()
	const open = link.ready()
	const names = open === undefined ? new Names() : await Names.of(open)
	const stop = link.watch(
		connection => new Recorder(calls, connection === open ? names : new Names()),
	)
	const placedBefore = link.placed
	link.placed = call => placing.run(placing.getStore() ?? placeNow(), call)
	try {
		await work()
	} finally {
		link.placed = placedBefore
		stop()
	}
	return calls
}

/** A call under way: when it was asked, and how its stream goes on. */
interface Asking {
	call: Call | undefined
	at: number
	method: number
	/** an open's request, until its answer says the handle */
	open: Uint8Array | undefined
	/** a transaction's statement whose answer comes next */
	statement: { call: Call; at: number } | undefined
}

class Recorder implements Watcher {
	readonly #calls: Calls
	readonly #names: Names
	readonly #under = new Map<number, Asking>()

	constructor(calls: Calls, names: Names) {
		this.#calls = calls
		this.#names = names
	}

	asked(stream: number, method: number, body: Uint8Array): void {
		const declared = declaredOf(method)
		const asking: Asking = {
			call: undefined,
			at: performance.now(),
			method,
			open: declared?.opens ? body.slice() : undefined,
			statement: undefined,
		}
		this.#under.set(stream, asking)
		if (declared !== undefined && !isHousekeeping(declared) && !isOwnWork()) {
			// a transaction of the store's reads kv alone as it runs, and writes in one call at its end
			const inTx = declared.method.startsWith('kv.') && insideStoreTx()
			asking.call = this.#keep(this.#names.ask(method, body), inTx)
		}
	}

	sent(stream: number, body: Uint8Array, end: boolean): void {
		const asking = this.#under.get(stream)
		if (asking?.call?.method !== 'sql.tx' || end) {
			return
		}
		const asked = this.#names.askInTx(body, asking.call.name)
		if (asked !== undefined) {
			asking.statement = { call: this.#keep(asked, true), at: performance.now() }
		}
	}

	answered(stream: number, body: Uint8Array, end: boolean, failed: boolean): void {
		const asking = this.#under.get(stream)
		if (asking === undefined) {
			return
		}
		const now = performance.now()
		if (asking.statement !== undefined && (failed || end || !goesOn(body))) {
			asking.statement.call.took = now - asking.statement.at
			asking.statement = undefined
		}
		if (
			asking.call !== undefined &&
			(asking.call.took === undefined || lasts(asking.method, end))
		) {
			asking.call.took = now - asking.at
		}
		if (!end) {
			return
		}
		this.#under.delete(stream)
		if (asking.open !== undefined && !failed) {
			this.#names.opened(asking.method, asking.open, handleIn(body))
		}
	}

	ended(): void {
		this.#under.clear()
	}

	#keep(
		asked: { method: string; name: string | undefined; text: string | undefined },
		inTx: boolean,
	): Call {
		const { method, name, text } = asked
		const place = placing.getStore() ?? placeNow()
		const call: Call = { method, name, text, inTx, place, took: undefined }
		this.#calls.push(call)
		return call
	}
}

/** Whether a stream's end is the end of its call: not of a subscription, nor of a run handed to the program. */
export function lasts(method: number, end: boolean): boolean {
	const declared = declaredOf(method)
	return (
		end &&
		declared !== undefined &&
		declared.shape !== 'handover' &&
		!following.has(declared.method)
	)
}

// Where the call under way was made, taken as it set out: the stack at the
// connection has lost it under Bun, whose stacks end at the last await.
const placing = new AsyncLocalStorage<string | undefined>()

const sdk = dirname(fileURLToPath(import.meta.url)) + sep

/** The first place of the stack outside the SDK, its file as the program's directory knows it. */
function placeNow(): string | undefined {
	const kept = Error.stackTraceLimit
	// the SDK's own frames alone may be more than the ten an error keeps
	Error.stackTraceLimit = 40
	const stack = new Error().stack ?? ''
	Error.stackTraceLimit = kept
	for (const line of stack.split('\n').slice(1)) {
		const found = /(?:\(|at (?:async )?)((?:file:\/\/|\/|[A-Za-z]:[\\/]).*):(\d+):\d+\)?$/.exec(
			line,
		)
		if (found === null) {
			continue
		}
		const file = found[1]!.startsWith('file:') ? fileURLToPath(found[1]!) : found[1]!
		if (!file.startsWith(sdk)) {
			return `${relative(process.cwd(), file).replaceAll('\\', '/')}:${found[2]}`
		}
	}
	return undefined
}
