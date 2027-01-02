// A call read from its bytes: which method, which handle, which statement. It
// is what a recording, a trace and a test of orders know of a call, and the
// one place that knows it, so that no engine's own calls say anything of it.

import type { Connection } from './connection.ts'
import type { Codec } from './wire/codec.ts'
import { Reader } from './wire/msgpack.ts'
import {
	declared,
	Handle,
	type Method,
	methods,
	type Shape,
	SqlTxAnswer,
	SqlTxCall,
} from './wire/protocol.ts'

/** What a request says of itself. */
export interface Asked {
	/** the method, its statement's kind for SQL: `kv.get`, `sql.all`, `sql.exec` */
	method: string
	/** the handle's name: a bucket's, a database's, a queue's */
	name: string | undefined
	/** a statement's text, a ? for each value */
	text: string | undefined
	/** the key, the id or the path it is about, which a test may print and nothing keeps */
	item: string | undefined
}

/** A method as the schema declares it. */
export interface Declared {
	method: Method
	shape: Shape
	writes: boolean
	/** it opens a handle, which the SDK does once a connection and no program asks for */
	opens: boolean
}

type Body = Record<string, unknown>
type AnyMessage = { fields: Record<string, readonly [number, Codec<unknown, never>]> }

const byNumber = new Map<number, Declared & { request: AnyMessage; answer: AnyMessage }>(
	(Object.keys(declared) as Method[]).map(method => {
		const [request, answer, shape, writes] = declared[method]
		// a mirror's run is answered with a handle too, and is the program's own call
		const opens = (answer as unknown) === Handle && method !== 'sql.begin'
		return [methods[method], { method, request, answer, shape, writes, opens }]
	}),
)

/** What the schema declares of a method by its number. */
export function declaredOf(method: number): Declared | undefined {
	return byNumber.get(method)
}

/** The fields of a request that say what it is; the rest, a value above all, is skipped unread. */
const telling = new Set(
	'handle name stream text statements want method body commit key id path table query call writes checks databases'.split(
		' ',
	),
)
const handleOnly = new Set(['handle'])
const moreOnly = new Set(['more'])

/** What the SDK asks of its own accord, for no call of the program's. */
const ofTheSdk: ReadonlySet<Method> = new Set<Method>([
	'config.open',
	'config.follow',
	'metrics.instruments',
	'locks.renew',
])

/** Whether a method is the SDK's housekeeping and no call of the program's. */
export function isHousekeeping(method: Declared): boolean {
	return method.opens || ofTheSdk.has(method.method)
}

/**
 * Streams that stay open and say more as it happens, a subscription's or a
 * worker's: their first answer is the call's.
 */
export const following: ReadonlySet<string> = new Set([
	'channels.subscribe',
	'config.follow',
	'jobs.watch',
	'jobs.work',
	'metrics.instruments',
	'records.lines',
	'records.tail',
	'sql.live.changes',
])

/** Reads the named fields of a message and skips the others. */
function glance(message: AnyMessage, body: Uint8Array, wanted: ReadonlySet<string>): Body {
	const read: Body = {}
	const r = new Reader(body)
	r.fields(key => {
		for (const name in message.fields) {
			const [number, codec] = message.fields[name]!
			if (number === key && wanted.has(name)) {
				read[name] = codec.read(r)
				return true
			}
		}
		return false
	})
	return read
}

/** What the handles of a connection are called, learnt from the opens that made them. */
export class Names {
	// by engine, which numbers its handles itself: 1 is a bucket and a database both
	readonly #names = new Map<string, string>()

	/** The names of the handles a connection has opened already. */
	static async of(connection: Connection): Promise<Names> {
		const names = new Names()
		for (const [key, opening] of [...connection.handles]) {
			const split = key.indexOf(':')
			const open = Buffer.from(key.slice(split + 1), 'base64')
			const handle = await opening.catch(() => undefined)
			if (handle !== undefined) {
				names.opened(Number(key.slice(0, split)), open, handle)
			}
		}
		return names
	}

	/** A handle was opened by this request. */
	opened(method: number, open: Uint8Array, handle: number): void {
		const name = this.ask(method, open).name
		if (name !== undefined) {
			this.#names.set(placeOf(method, handle), name)
		}
	}

	/** What a request says of itself. */
	ask(method: number, body: Uint8Array): Asked {
		const known = byNumber.get(method)
		if (known === undefined) {
			return { method: `method ${method}`, name: undefined, text: undefined, item: undefined }
		}
		const said = glance(known.request, body, telling)
		return {
			method: known.method === 'sql.query' ? `sql.${said.want}` : known.method,
			name: this.#nameOf(method, said),
			text: textOf(said),
			item: itemOf(said),
		}
	}

	/** What a transaction's DATA says: its statement or the call inside it, or nothing for its end. */
	askInTx(body: Uint8Array, database: string | undefined): Asked | undefined {
		const said = glance(SqlTxCall, body, telling)
		if (said.want === undefined) {
			return undefined
		}
		if (said.want === 'call') {
			return this.ask(said.method as number, (said.body as Uint8Array) ?? new Uint8Array(0))
		}
		return { method: `sql.${said.want}`, name: database, text: textOf(said), item: undefined }
	}

	#nameOf(method: number, said: Body): string | undefined {
		const own = said.name ?? said.stream
		if (typeof own === 'string') {
			return own
		}
		const names = handlesIn(said)
			.map(handle => this.#names.get(placeOf(method, handle)))
			.filter(name => name !== undefined)
		return names.length === 0 ? undefined : [...new Set(names)].join(', ')
	}
}

/** Where a handle stands among those of a connection: its engine, a method's high byte, and its number. */
function placeOf(method: number, handle: number): string {
	return `${method >> 8}:${handle}`
}

/** Every handle a request holds, in itself, in the calls inside it and in a reader's databases. */
function handlesIn(said: unknown): number[] {
	if (Array.isArray(said)) {
		return said.flatMap(handlesIn)
	}
	if (said === null || typeof said !== 'object' || said instanceof Uint8Array) {
		return []
	}
	return Object.entries(said).flatMap(([field, value]) =>
		field === 'handle'
			? [value as number]
			: field === 'databases'
				? (value as number[])
				: handlesIn(value),
	)
}

/** A request's statement in one line, or a batch's, each different one once. */
function textOf(said: Body): string | undefined {
	const texts = Array.isArray(said.statements)
		? (said.statements as Body[]).map(
				each => each.text ?? byNumber.get(each.method as number)?.method,
			)
		: [said.text]
	const lines = new Set(
		texts
			.filter(text => typeof text === 'string')
			.map(text => text.replace(/\s+/g, ' ').trim())
			.filter(text => text !== ''),
	)
	return lines.size === 0 ? undefined : [...lines].join('; ')
}

/** The key, the id or the path a request is about, or the table a mirror writes. */
function itemOf(said: Body): string | undefined {
	const call = said.call as Body | undefined
	const item = said.key ?? said.id ?? said.path ?? said.table ?? call?.key ?? call?.id
	return typeof item === 'string' ? item : undefined
}

/** The handle an open was answered with. */
export function handleIn(answer: Uint8Array): number {
	return (glance(Handle, answer, handleOnly).handle as number | undefined) ?? 0
}

/** Whether a statement's rows go on in the transaction's next answer. */
export function goesOn(answer: Uint8Array): boolean {
	return glance(SqlTxAnswer, answer, moreOnly).more === true
}

/** What an answer says in a word, its first yes or no: `found: false`, `written: true`. */
export function gist(method: number, answer: Uint8Array): string | undefined {
	const message = byNumber.get(method)?.answer
	for (const name in message?.fields) {
		if (message.fields[name]![1].kind === 'bool') {
			return `${name}: ${glance(message, answer, new Set([name]))[name] === true}`
		}
	}
	return undefined
}

/** Calls that are the same, summed: the same method on the same handle with the same statement. */
export interface CallSum {
	/** the method, a statement's kind for SQL: `kv.get`, `sql.all`, `jobs.add` */
	method: string
	/** the bucket's, the database's or the queue's name; undefined for a call on none */
	name: string | undefined
	/** the statement, a ? where each value was; undefined for a call that has none */
	text: string | undefined
	/** they were made inside a transaction */
	inTx: boolean
	/** where the program made them, `src/pages.ts:15`, in a recording whose runtime can say */
	place: string | undefined
	/** how many there were */
	count: number
	/** how long they took together, in milliseconds */
	took: number
	/** how long the longest took, in milliseconds */
	longest: number
}

/**
 * Adds a call, or several already summed, to the sums by what they are. Past
 * `most` different ones, one not met before is summed by its method alone.
 */
export function addSum(
	sums: Map<string, CallSum>,
	more: CallSum,
	most = Number.POSITIVE_INFINITY,
): void {
	const key = JSON.stringify([more.method, more.name, more.text, more.inTx, more.place])
	const sum = sums.get(key)
	if (sum === undefined && sums.size >= most && (more.name ?? more.text) !== undefined) {
		addSum(sums, { ...more, name: undefined, text: undefined })
		return
	}
	if (sum === undefined) {
		sums.set(key, { ...more })
		return
	}
	sum.count += more.count
	sum.took += more.took
	sum.longest = Math.max(sum.longest, more.longest)
}

/** Sums as people and failing tests read them, the most repeated first. */
export function spellSums(head: string, sums: readonly CallSum[]): string {
	const sorted = [...sums].sort((a, b) => b.count - a.count || b.took - a.took)
	const counts = sorted.map(sum => `×${sum.count}`)
	const width = Math.max(0, ...counts.map(count => count.length))
	const lines = sorted.map((sum, i) => {
		const what = [sum.method, sum.name, sum.text].filter(part => part !== undefined).join(' ')
		const tx = sum.inTx ? ', in a transaction' : ''
		const place = sum.place === undefined ? '' : `, ${sum.place}`
		return `  ${counts[i]!.padStart(width)} ${what}  (${spelledMs(sum.took)}${tx}${place})`
	})
	return [head, ...lines].join('\n')
}

/** Milliseconds as a person reads them: `0.3 ms`, `14 ms`. */
export function spelledMs(ms: number): string {
	return `${ms < 10 ? Math.round(ms * 10) / 10 : Math.round(ms)} ms`
}

/** `1 call`, `51 calls`. */
export function counted(calls: number): string {
	return `${calls} ${calls === 1 ? 'call' : 'calls'}`
}
