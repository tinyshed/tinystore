// May this request pass: a rate limit lets a smooth rate of requests a key
// through, the generic cell rate algorithm with its times in the core's memory;
// a quota counts uses in windows that reset, all of them or none in one
// durable write. Both answer rather than throw, with one Allowance.

import type { Link } from './connection.ts'
import { InvalidError, mistake } from './errors.ts'
import { checkName } from './handles.ts'
import { type CallFields, callOn, keyText } from './kv.ts'
import { checkOptions, named } from './options.ts'
import { insideDatabaseTx } from './sql.ts'
import {
	type Calendar,
	type Duration,
	type DurationText,
	dateOf,
	ms,
	type Unit,
	unixMs,
} from './time.ts'
import { insideStoreTx } from './tx.ts'
import type { Key } from './wire/codec.ts'
import { KvAllowance, KvQuotaOpen, KvRateLimitOpen, type Method } from './wire/protocol.ts'

/**
 * How many pass a span: '100/s', '5/10s', '1000/h', '300/7d', a span of one
 * unit leaving out its 1. The type checks it as it is written.
 */
export type Rate = `${number}/${Unit}` | `${number}/${number}${Unit}`

export interface RateLimitOptions {
	/** how many requests a key passes a span */
	rate: Rate
	/** how many may pass at once before the rate holds the next; the rate's count when absent */
	burst?: number | undefined
}

const rateLimitNames = named<RateLimitOptions>({ rate: true, burst: true })

/**
 * A quota's window of a calendar: up to limit uses every local day, week from
 * Monday or month in timeZone, an IANA name, reset for every key as it ends:
 * `{ limit: 1000, calendar: 'day', timeZone: 'Europe/Moscow' }`.
 */
export interface CalendarWindow {
	limit: number
	calendar: Calendar
	timeZone: string
}

const windowNames = named<CalendarWindow>({ limit: true, calendar: true, timeZone: true })

interface AllowOptions {
	wait?: Duration | undefined
}

const allowNames = named<AllowOptions>({ wait: true })

interface RefundOptions<W extends string = string> {
	of?: Allowance<W> | undefined
}

const refundNames = named<RefundOptions>({ of: true })

/** One window of a quota as a key stands in it. */
export interface WindowUse {
	/** what was counted, more than limit after a charge past it */
	used: number
	limit: number
	left: number
	/** when the window resets; undefined for a span not started, which begins at a key's first use */
	resetsAt: Date | undefined
}

/** What a rate limit or a quota answers a request. */
export interface Allowance<W extends string = never> {
	ok: boolean
	/** how many more would pass now */
	left: number
	/** when a refused request may try again; undefined when it passed */
	retryAt: Date | undefined
	/** a quota's windows by name; none for a rate limit */
	windows: Record<W, WindowUse>
}

/**
 * A rate's count and span in milliseconds: a span of one unit may leave out
 * its 1.
 *
 *     '100/s' → 100 a 1000 ms, '5/10s' → 5 a 10000 ms
 */
export function rateOf(rate: string): { count: number; per: number } {
	const parts = /^(\d+)\/(\d*)([a-z]+)$/.exec(rate)
	if (parts === null) {
		throw new InvalidError(`the rate ${JSON.stringify(rate)}; write it as 100/s, 5/10s or 1000/h`)
	}
	const [, count, span, unit] = parts
	return { count: Number(count), per: ms(`${span === '' ? '1' : span}${unit}`) }
}

/** What a rate limit and a quota ask alike, each answer with the quota's windows `W`; a rate limit has none. */
abstract class Limit<W extends string> {
	readonly name: string
	readonly #link: Link
	readonly #openMethod: 'kv.rateLimit.open' | 'kv.quota.open'
	readonly #open: Uint8Array
	readonly #under: readonly string[]

	constructor(
		link: Link,
		name: string,
		openMethod: 'kv.rateLimit.open' | 'kv.quota.open',
		open: Uint8Array,
		under: readonly string[],
	) {
		this.#link = link
		this.name = name
		this.#openMethod = openMethod
		this.#open = open
		this.#under = under
	}

	/** The limit of a branch, each key apart from the same key elsewhere. */
	under(...owners: Key[]): this {
		return this.branch([...this.#under, ...owners.map(keyText)]) as this
	}

	/** @internal */
	protected abstract branch(under: readonly string[]): Limit<W>

	/**
	 * Asks for n uses of key, one unless given: all pass or none, in every
	 * window of a quota. More than a rate limit's burst, or than a window's
	 * limit, is InvalidError.
	 *
	 *     const { ok, retryAt } = await api.allow(user.id)
	 */
	async allow(key: Key, n = 1): Promise<Allowance<W>> {
		return allowanceOf(await this.ask('kv.allow', counted(key, n), 'write'))
	}

	/** The answer one use would get, using nothing. */
	async peek(key: Key): Promise<Allowance<W>> {
		return allowanceOf(await this.ask('kv.peek', { key }, 'read'))
	}

	/** Forgets what key used, and ends a rate limit's pause of it, so that its next use starts afresh. */
	async reset(key: Key): Promise<void> {
		await this.ask('kv.reset', { key }, 'write')
	}

	/** @internal */
	protected ask(
		method: Method,
		fields: CallFields,
		idempotence: 'read' | 'write',
	): Promise<Uint8Array> {
		return callOn(
			this.#link,
			this.#openMethod,
			this.#open,
			this.#under,
			method,
			fields,
			idempotence,
		)
	}
}

/** A call's n and options, given as `(n, options)`, `(n)` or `(options)`. */
function asked<O extends object>(
	n: number | O | undefined,
	options: O | undefined,
): [number, O | undefined] {
	return typeof n === 'object' ? [1, n] : [n ?? 1, options]
}

/** A key's n uses as a call carries them: one goes unsaid. */
function counted(key: Key, n: number): CallFields {
	return { key, n: n === 1 ? undefined : n }
}

/** A rate of requests a key: open it with `store.rateLimit(name, { rate })`. */
export class RateLimit extends Limit<never> {
	readonly #link: Link
	readonly #open: Uint8Array

	/** Rate limits come from `store.rateLimit` and their `under`. */
	constructor(link: Link, name: string, open: Uint8Array, under: readonly string[]) {
		super(link, name, 'kv.rateLimit.open', open, under)
		this.#link = link
		this.#open = open
	}

	/** @internal */
	protected override branch(under: readonly string[]): RateLimit {
		return new RateLimit(this.#link, this.name, this.#open, under)
	}

	/**
	 * Asks for n requests of key, one unless given: all pass or none. More than
	 * the burst is InvalidError. With `wait` the call waits for its turn:
	 *
	 *     const { ok, retryAt } = await api.allow('account-1', { wait: '10s' })
	 *
	 * Who came first goes first, whichever process of the store it came from,
	 * and a call that does not wait is refused while others do. One whose turn
	 * cannot come within the wait, as when the key is paused for longer, is
	 * answered at once with its retryAt. A withSignal around the call ends the
	 * wait and uses nothing. Inside a transaction a wait is InvalidError. Past
	 * 512 calls of this program that wait, one more is answered without waiting.
	 */
	override allow(key: Key, options?: { wait?: Duration | undefined }): Promise<Allowance>
	override allow(key: Key, n: number, options?: { wait?: Duration | undefined }): Promise<Allowance>
	override async allow(
		key: Key,
		n?: number | AllowOptions,
		options?: AllowOptions,
	): Promise<Allowance> {
		const [count, terms] = asked(n, options)
		checkOptions(`kv rate limit ${this.name}: allow`, terms, allowNames)
		if (terms?.wait === undefined) {
			return super.allow(key, count)
		}
		if (insideStoreTx() || insideDatabaseTx()) {
			throw mistake(
				'tx/slow-call',
				`kv rate limit ${this.name}: key ${JSON.stringify(keyText(key))}: a wait for a turn inside a transaction would keep its writer meanwhile`,
			)
		}
		const fields = { ...counted(key, count), wait: ms(terms.wait) }
		return allowanceOf(await this.ask('kv.allow', fields, 'write'))
	}

	/**
	 * Lets no request of key through before until, a Date or a span from now,
	 * whoever asks: what a service that answered 429 asked for.
	 *
	 *     if (res.status === 429) await api.pause('account-1', { until: retryAt })
	 *
	 * A shorter pause than the key's changes nothing, and reset ends it. It is
	 * on disk when this resolves. A bare number is refused: a service's answer
	 * in seconds and unix milliseconds look alike.
	 */
	async pause(key: Key, options: { until: DurationText | Date }): Promise<void> {
		checkOptions(
			`kv rate limit ${this.name}: pause`,
			options,
			named<typeof options>({ until: true }),
		)
		const { until } = options
		if (typeof until === 'number') {
			throw mistake(
				'option/duration',
				`kv rate limit ${this.name}: a pause until ${until}: neither a Date nor a span with its unit`,
			)
		}
		const ends = until instanceof Date ? { expiresAt: unixMs(until) } : { ttl: ms(until) }
		await this.ask('kv.pause', { key, ...ends }, 'write')
	}
}

/** Uses by key in named windows: open it with `store.quota(name, { daily: '100/1d' })`. */
export class Quota<W extends string = string> extends Limit<W> {
	readonly #link: Link
	readonly #open: Uint8Array

	/** Quotas come from `store.quota` and their `under`. */
	constructor(link: Link, name: string, open: Uint8Array, under: readonly string[]) {
		super(link, name, 'kv.quota.open', open, under)
		this.#link = link
		this.#open = open
	}

	/** @internal */
	protected override branch(under: readonly string[]): Quota<W> {
		return new Quota(this.#link, this.name, this.#open, under)
	}

	/**
	 * Counts n uses in key's every window, past their limits too: a cost known
	 * once the work is done. The answer is how key stands after it, its ok
	 * whether one use more would pass.
	 *
	 *     if (!(await tokens.peek('team-1')).ok) return tooMany()
	 *     await tokens.charge('team-1', used)
	 */
	async charge(key: Key, n: number): Promise<Allowance<W>> {
		return allowanceOf(await this.ask('kv.charge', counted(key, n), 'write'))
	}

	/**
	 * Gives n uses back, one unless given, and never below none. With `of`,
	 * what the allow or the charge answered, they go to the windows they were
	 * counted in, and a window that reset since is left alone; without it, to
	 * every window of key as it is now.
	 *
	 *     const held = await tokens.allow('team-1', 400)
	 *     await tokens.refund('team-1', 400 - used, { of: held })
	 */
	refund(key: Key, options?: { of?: Allowance<W> | undefined }): Promise<void>
	refund(key: Key, n: number, options?: { of?: Allowance<W> | undefined }): Promise<void>
	async refund(key: Key, n?: number | RefundOptions<W>, options?: RefundOptions<W>): Promise<void> {
		const [count, terms] = asked(n, options)
		checkOptions(`kv quota ${this.name}: refund`, terms, refundNames)
		const windows = terms?.of && countedIn(`kv quota ${this.name}: refund`, terms.of)
		await this.ask('kv.refund', { ...counted(key, count), windows }, 'write')
	}
}

/** The windows an answer's uses were counted in, as a refund names them. */
function countedIn(what: string, answer: Allowance<string>): CallFields['windows'] {
	const windows = Object.entries(answer.windows ?? {})
	if (windows.length === 0) {
		throw new InvalidError(
			`${what}: of an answer without windows: give it what the quota's allow or charge answered`,
		)
	}
	return windows.map(([name, { resetsAt }]) => ({
		name,
		resetsAt: resetsAt === undefined ? undefined : unixMs(resetsAt),
	}))
}

/** A rate limit's open: its name and rate, checked before anything leaves. */
export function rateLimitOpen(name: string, options: RateLimitOptions): Uint8Array {
	checkName(name, 'rate limit')
	checkOptions(`kv rate limit ${name}`, options, rateLimitNames)
	const { count, per } = rateOf(options.rate)
	if (count < 1 || per < 1) {
		throw new InvalidError(`kv rate limit ${name}: a rate of ${options.rate}`)
	}
	if (options.burst !== undefined && (!Number.isInteger(options.burst) || options.burst < 1)) {
		throw new InvalidError(`kv rate limit ${name}: a burst of ${options.burst}`)
	}
	return KvRateLimitOpen.encode({ name, rate: count, per, burst: options.burst })
}

/** A quota's open: its windows by name, in the order they were given. */
export function quotaOpen(
	name: string,
	windows: Record<string, Rate | CalendarWindow>,
): Uint8Array {
	checkName(name, 'quota')
	const named = Object.entries(windows).map(([window, lasts]) => {
		if (typeof lasts === 'object') {
			checkOptions(`kv quota ${name}: window ${window}`, lasts, windowNames)
			const { limit, calendar, timeZone } = lasts
			if (!Number.isSafeInteger(limit) || limit < 1) {
				throw new InvalidError(`kv quota ${name}: window ${window}: a limit of ${limit}`)
			}
			return { name: window, limit, calendar, timeZone }
		}
		const { count, per } = rateOf(lasts)
		return { name: window, limit: count, per }
	})
	return KvQuotaOpen.encode({ name, windows: named })
}

function allowanceOf<W extends string>(body: Uint8Array): Allowance<W> {
	const answer = KvAllowance.decode(body)
	const windows = {} as Record<W, WindowUse>
	for (const window of answer.windows ?? []) {
		windows[(window.name ?? '') as W] = {
			used: window.used ?? 0,
			limit: window.limit ?? 0,
			left: window.left ?? 0,
			resetsAt: dateOf(window.resetsAt),
		}
	}
	return {
		ok: answer.ok === true,
		left: answer.left ?? 0,
		retryAt: dateOf(answer.retryAt),
		windows,
	}
}
