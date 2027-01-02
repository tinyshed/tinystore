// A function run once a key, its answer kept: a request sent twice is answered
// as the first was rather than done twice. The core lets one run of a key go
// at a time, every client of the store included: it answers the kept answer,
// or hands the run to this client and keeps what it sends back. Opened with
// `fresh`, a kept answer older than it is answered at once, and the core may
// hand this client the build of the next one, which runs in the background.
// Answers kept in a database's file are run inside its transaction too, where
// they commit with its rows.

import { currentSignal, withoutSignal } from './cancel.ts'
import type { Link } from './connection.ts'
import { mistake, ProtocolError } from './errors.ts'
import { checkName, type Home, handleOn, type Open, type Via, viaLink } from './handles.ts'
import { inputBytes } from './input.ts'
import { jsonValues, keyText, underField, type Values } from './kv.ts'
import { withoutHolding } from './locks.ts'
import { checkOptions, named } from './options.ts'
import { ConnectionLostError, type Stream, watch } from './session.ts'
import { type Duration, type DurationText, ms, spelled } from './time.ts'
import type { Key } from './wire/codec.ts'
import {
	KvAnswer,
	KvBranch,
	KvCall,
	KvFound,
	KvKept,
	KvOnceOpen,
	KvResealed,
	methods,
} from './wire/protocol.ts'

export interface OnceOptions {
	/** how long an answer is kept: a day when absent */
	keep?: Duration | undefined
	/**
	 * how long an answer is answered without making a new one, shorter than
	 * keep: past it, the kept answer is answered at once and one new one is
	 * made in the background
	 */
	fresh?: Duration | undefined
	/**
	 * Keeps every answer sealed with the store's encryption key, as an
	 * encrypted bucket keeps its values: the file holds what nobody reads
	 * without the key. A name keeps whether it is encrypted.
	 */
	encrypted?: boolean | undefined
}

/** The options a once takes: any other is refused by name, since it would go nowhere. */
const onceNames = named<OnceOptions>({ keep: true, fresh: true, encrypted: true })

export interface OnceRunOptions {
	/**
	 * What the answer is made from, a request's body: the store keeps a digest
	 * of its JSON beside the answer. The key run with another input is
	 * ConflictError, while its answer is kept and while the first still runs.
	 * The order of an object's keys does not matter.
	 */
	input?: unknown
}

const runNames = named<OnceRunOptions>({ input: true })

/** An answer with how old it is: stale once older than the `fresh` its answers opened with. */
export interface Fetched<T> {
	value: T
	age: DurationText
	stale: boolean
}

/**
 * What a once's open sends: `aged` asks for each answer's age, which `fetch`
 * reads and `run` does not, so that `run` without `fresh` opens as an older
 * client did and still reaches an older server.
 */
export interface OnceOpens {
	plain: Open
	aged: Open
}

/** What a transaction needs of answers it takes in. */
export interface OnceParts {
	readonly name: string
	readonly open: Open
	/** the database whose file keeps the answers; kv.db's when undefined */
	readonly home: Home | undefined
	/** the same answers, run through the transaction's `via` */
	inside(via: Via): TxOnce<unknown>
}

// the answers' parts, kept out of their public shape, for db.tx
const parts = new WeakMap<object, OnceParts>()

export function onceParts(handle: object): OnceParts | undefined {
	return parts.get(handle)
}

/** A run's options and its function, as the two shapes of a call give them. */
type Asked<T> = [fn: () => T | Promise<T>] | [options: OnceRunOptions, fn: () => T | Promise<T>]

function askedOf<T>(
	what: string,
	asked: Asked<T>,
): { input: Uint8Array | undefined; fn: () => T | Promise<T> } {
	if (asked.length === 1) {
		return { input: undefined, fn: asked[0] }
	}
	const [options, fn] = asked
	checkOptions(what, options, runNames)
	return { input: inputBytes(what, options), fn }
}

/** How the calls of kept answers reach the core: `what` is the call as a refusal names it, 'a get'. */
type OnceVia = (what: string) => Via

/**
 * The calls of answers that a transaction of their database takes in, from
 * `tx.with(answers)`: an answer commits with the rows its function writes
 * through the same `tx`, or neither does. A `Once` has them too.
 */
export class TxOnce<T> {
	readonly #via: OnceVia
	readonly #name: string
	readonly #open: Open
	readonly #under: readonly string[]
	readonly #values = jsonValues as Values<T>

	/** Comes from `tx.with(answers)`. */
	constructor(via: OnceVia, name: string, open: Open, under: readonly string[]) {
		this.#via = via
		this.#name = name
		this.#open = open
		this.#under = under
	}

	/** The answers of a branch, each key apart from the same key elsewhere. */
	under(...owners: Key[]): this {
		return this.branch([...this.#under, ...owners.map(keyText)]) as this
	}

	/** @internal */
	protected branch(under: readonly string[]): TxOnce<T> {
		return new TxOnce(this.#via, this.#name, this.#open, under)
	}

	/**
	 * The answer kept for key, or fn's, which is kept. A run of a key that
	 * another runs, here or in another process, waits for it and gets its
	 * answer; a throw of fn keeps nothing and is thrown, so the next run runs
	 * fn again. A connection lost after fn returned and before its answer was
	 * kept is OutcomeUnknownError.
	 *
	 *     const receipt = await charges.run(requestId, () => pay.charge(order, requestId))
	 *     const receipt = await charges.run(requestId, { input: order }, () => pay.charge(order, requestId))
	 *
	 * Inside a transaction, through `tx.with(answers)`, its commit keeps the
	 * answer with everything else it writes, and a throw of fn rolls it back
	 * unless it is caught. Another transaction that runs the key waits for the
	 * writer, as any does; a run of the key under way outside one is
	 * ConflictError, since it may need the writer this transaction holds.
	 *
	 *     const id = await db.tx(tx => tx.with(orders).run(key, { input: body }, () => insert(tx, body)))
	 */
	run(key: Key, fn: () => T | Promise<T>): Promise<T>
	run(key: Key, options: OnceRunOptions, fn: () => T | Promise<T>): Promise<T>
	run(key: Key, ...asked: Asked<T>): Promise<T> {
		return this.answered(key, asked)
	}

	/**
	 * A run in the transaction: claimed, and ended with its answer there.
	 * @internal
	 */
	protected async answered(key: Key, asked: Asked<T>): Promise<T> {
		const { input, fn } = askedOf(`kv once ${this.#name}`, asked)
		const kept = KvAnswer.decode(await this.#call('kv.once.claim', 'a run', key, 'write', input))
		if (kept.found === true) {
			return this.#values.decode(kept.value ?? null)
		}
		let answer: T
		try {
			answer = await fn()
		} catch (err) {
			await this.#keep(key, undefined).catch(() => {})
			throw err
		}
		await this.#keep(key, this.#values.encode(answer))
		return answer
	}

	/** The answer kept for key, undefined when none is. */
	async get(key: Key): Promise<T | undefined> {
		const kept = KvAnswer.decode(await this.#call('kv.once.get', 'a get', key, 'read'))
		return kept.found === true ? this.#values.decode(kept.value ?? null) : undefined
	}

	/** Forgets the answer kept for key, so that its next run runs fn again; says whether there was one. */
	async delete(key: Key): Promise<boolean> {
		return (
			KvFound.decode(await this.#call('kv.once.delete', 'a delete', key, 'write')).found === true
		)
	}

	#call(
		method: 'kv.once.claim' | 'kv.once.get' | 'kv.once.delete',
		what: string,
		key: Key,
		idempotence: 'read' | 'write',
		input?: Uint8Array,
	): Promise<Uint8Array> {
		const body = (handle: number) =>
			KvCall.encode({ handle, under: underField(this.#under), key, input })
		return this.#via(what).call(
			methods['kv.once.open'],
			this.#open,
			methods[method],
			body,
			idempotence,
		)
	}

	// ends the run: its answer, or none when the function threw
	async #keep(key: Key, value: ReturnType<Values<T>['encode']> | undefined): Promise<void> {
		const body = (handle: number) =>
			KvKept.encode({
				handle,
				under: underField(this.#under),
				key,
				found: value !== undefined,
				value,
			})
		await this.#via('a run').call(
			methods['kv.once.open'],
			this.#open,
			methods['kv.once.keep'],
			body,
			'write',
		)
	}
}

/** Answers kept once a key: open them with `store.once(name)`, or `db.once(name)` in a database's file. */
export class Once<T> extends TxOnce<T> {
	readonly name: string
	readonly #link: Link
	readonly #opens: OnceOpens
	readonly #values: Values<T>
	readonly #under: readonly string[]
	readonly #home: Home | undefined

	/** Answers come from `store.once`, `db.once` and their `under`. */
	constructor(link: Link, name: string, opens: OnceOpens, under: readonly string[], home?: Home) {
		const linked = viaLink(link)
		super(what => home?.via(`kv once ${name}: ${what}`) ?? linked, name, opens.plain, under)
		this.#link = link
		this.name = name
		this.#opens = opens
		this.#values = jsonValues as Values<T>
		this.#under = under
		this.#home = home
		const inside = (via: Via) => new TxOnce<unknown>(() => via, name, opens.plain, under)
		parts.set(this, { name, open: opens.plain, home, inside })
	}

	/** @internal */
	protected override branch(under: readonly string[]): Once<T> {
		return new Once(this.#link, this.name, this.#opens, under, this.#home)
	}

	/**
	 * A run outside a transaction, which the core hands to one caller at a time.
	 * @internal
	 */
	protected override async answered(key: Key, asked: Asked<T>): Promise<T> {
		return (await this.#ask(key, asked, this.#opens.plain)).value
	}

	/**
	 * run's answer with how old it is. Opened with `fresh`, a kept answer older
	 * than it comes back at once, stale, and fn may make the next one in the
	 * background: its answer replaces the kept one, and its throw, which no
	 * caller sees, keeps it until `keep` ends.
	 *
	 *     const { value, age, stale } = await books.fetch(userId, () => cabinet.book(userId))
	 */
	fetch(key: Key, fn: () => T | Promise<T>): Promise<Fetched<T>>
	fetch(key: Key, options: OnceRunOptions, fn: () => T | Promise<T>): Promise<Fetched<T>>
	async fetch(key: Key, ...asked: Asked<T>): Promise<Fetched<T>> {
		return this.#ask(key, asked, this.#opens.aged)
	}

	async #ask(key: Key, asked: Asked<T>, open: Open): Promise<Fetched<T>> {
		this.#refuseAround('a run')
		const { input, fn } = askedOf(`kv once ${this.name}`, asked)
		const handed = await this.#claim(key, input, open)
		if (!(handed instanceof Run)) {
			return handed
		}
		if (handed.kept !== undefined) {
			background(handed, () => this.#made(fn))
			return handed.kept
		}
		let answer: T
		let kept: Uint8Array
		try {
			answer = await fn()
			kept = KvAnswer.encode({ found: true, value: this.#values.encode(answer) })
		} catch (err) {
			await handed.end(KvAnswer.encode({})).catch(() => {})
			throw err
		}
		await handed.end(kept)
		return { value: answer, age: '0s', stale: false }
	}

	/**
	 * Forgets every answer of this branch and of the branches under it, in one
	 * commit. A run under way meanwhile keeps its answer once it ends.
	 */
	async clear(): Promise<void> {
		this.#refuseAround('a clear')
		await this.#link.run('write', async connection => {
			const handle = await handleOn(connection, methods['kv.once.open'], this.#opens.plain)
			const branch = KvBranch.encode({ handle, under: underField(this.#under) })
			await connection.session.call(methods['kv.clear'], branch)
		})
	}

	/**
	 * Seals again with the store's sealing key every answer of this branch,
	 * and of the branches under it, that an older key sealed, and says how
	 * many, as an encrypted bucket's `reseal` does; answers opened without
	 * `encrypted` are an `InvalidError`.
	 */
	async reseal(): Promise<number> {
		this.#refuseAround('a reseal')
		return await this.#link.run('write', async connection => {
			const handle = await handleOn(connection, methods['kv.once.open'], this.#opens.plain)
			const branch = KvBranch.encode({ handle, under: underField(this.#under) })
			return (
				KvResealed.decode(await connection.session.call(methods['kv.reseal'], branch)).count ?? 0
			)
		})
	}

	// what fn answered as the run's last DATA, or not found when it threw
	async #made(fn: () => T | Promise<T>): Promise<Uint8Array> {
		try {
			return KvAnswer.encode({ found: true, value: this.#values.encode(await fn()) })
		} catch {
			return KvAnswer.encode({})
		}
	}

	// asks for key's run: the answer kept for it, or the run the core handed
	// over, which a connection lost before the answer asks for again
	async #claim(key: Key, input: Uint8Array | undefined, open: Open): Promise<Run | Fetched<T>> {
		return this.#link.run('read', async connection => {
			const handle = await handleOn(connection, methods['kv.once.open'], open)
			const call = KvCall.encode({ handle, under: underField(this.#under), key, input })
			// Opened under no signal and watched here: a build in the background
			// outlives its caller, whose signal would cancel the stream it ends on.
			const signal = currentSignal()
			const stream = await withoutSignal(() =>
				connection.session.open(methods['kv.once.run'], call, false),
			)
			const unwatch = watch(signal, stream)
			try {
				const first = await stream.next()
				const offered = KvAnswer.decode(first.body)
				if (!first.end) {
					if (offered.refresh === true) {
						return new Run(stream, this.#kept(offered))
					}
					// the caller's own run: its signal cancels it until it finishes
					if (signal !== undefined) {
						stream.watchSignal(signal)
					}
					return new Run(stream, undefined)
				}
				if (offered.found !== true) {
					throw new ProtocolError(`kv once ${this.name}: a run ended without its answer`)
				}
				return this.#kept(offered)
			} catch (err) {
				stream.cancel()
				throw err
			} finally {
				unwatch()
			}
		})
	}

	#kept(offered: ReturnType<typeof KvAnswer.decode>): Fetched<T> {
		return {
			value: this.#values.decode(offered.value ?? null),
			age: spelled(offered.age ?? 0),
			stale: offered.stale === true,
		}
	}

	/** Refuses a call from inside a transaction of the database that keeps the answers. */
	#refuseAround(what: string): void {
		this.#home?.via(`kv once ${this.name}: ${what}`).refuse?.()
	}
}

/**
 * Runs a build the core handed over in the background, its caller answered
 * already: what it makes, or its failure, goes back as the run's last DATA. A
 * connection lost or a store closed meanwhile ends it with nothing kept, and
 * nothing is thrown, since no caller waits for it.
 */
function background(run: Run, made: () => Promise<Uint8Array>): void {
	// the caller's signal and the keys it holds end with its call, which the build outlives
	withoutSignal(() =>
		withoutHolding(() => {
			void made()
				.then(answer => run.end(answer))
				.catch(() => {})
		}),
	)
}

/** A run the core handed to this client, until it sends what to keep. */
class Run {
	readonly #stream: Stream
	/** The stale answer the caller gets at once, for a build in the background. */
	readonly kept: Fetched<never> | undefined

	constructor(stream: Stream, kept: Fetched<unknown> | undefined) {
		this.#stream = stream
		this.kept = kept as Fetched<never> | undefined
	}

	/** Sends the run's answer as the stream's last DATA, and waits for the core's, once it is kept. */
	async end(answer: Uint8Array): Promise<void> {
		try {
			await this.#stream.send(answer, true)
			await this.#stream.next()
		} catch (err) {
			if (err instanceof ConnectionLostError) {
				throw mistake(
					'store/outcome-unknown',
					`the connection was lost before the answer was kept; the next run may run again: ${err.message}`,
				)
			}
			throw err
		}
	}
}

/**
 * What a once's opens send, checked before anything leaves. Only this client,
 * which reads `refresh`, sends `fresh`: the core hands a build in the
 * background only to a handle opened with it, so an older client never reads
 * one as a run of its own. A handle with `fresh` is always opened aged.
 */
export function onceOpen(name: string, options: OnceOptions = {}, database?: number): OnceBytes {
	checkName(name, 'once')
	checkOptions(`kv once ${name}`, options, onceNames)
	const keep = options.keep === undefined ? undefined : ms(options.keep)
	const fresh = options.fresh === undefined ? undefined : ms(options.fresh)
	const encrypted = options.encrypted === true
	const aged = KvOnceOpen.encode({ name, keep, fresh, aged: true, encrypted, database })
	const plain = fresh === undefined ? KvOnceOpen.encode({ name, keep, encrypted, database }) : aged
	return { plain, aged }
}

/** A once's opens as their bytes, where no database has yet to be opened for them. */
export interface OnceBytes {
	plain: Uint8Array
	aged: Uint8Array
}

/** Answers kept in the file of `home`, a database: each open names it by its handle on the connection. */
export function onceIn<T>(link: Link, home: Home, name: string, options?: OnceOptions): Once<T> {
	const bytes = onceOpen(name, options)
	const opener = (which: keyof OnceOpens) =>
		home.keep(methods['kv.once.open'], bytes[which], async connection => {
			return onceOpen(name, options, await home.handle(connection))[which]
		})
	return new Once<T>(link, name, { plain: opener('plain'), aged: opener('aged') }, [], home)
}
