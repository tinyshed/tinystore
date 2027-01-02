// The calls a transaction's function makes, and those it left: called and
// never awaited, or still running when it returned. Such a call may have
// failed unseen, or never have reached the store, so a commit beside it could
// leave a write out or take half, and the transaction is refused instead.

import { mistake } from './errors.ts'

/** A call the function made, until it has been answered and somebody has looked at the answer. */
interface Made {
	handle: string
	method: string
	/** what the call was given first, a statement's text among them */
	first: unknown
	awaited: boolean
	answered: boolean
}

type Class = abstract new (...args: never[]) => object

/** What a guarded handle stands before. */
const behind = new WeakMap<object, object>()

/** A handle itself, when it came from a transaction's `with`, `table` or a query's step. */
export function unguarded<T>(handle: T): T {
	return (behind.get(handle as object) as T | undefined) ?? handle
}

/** The calls of one transaction's function. */
export class TxCalls {
	readonly #label: string
	/** the classes whose calls are the transaction's: what its `with` and `table` give, and their steps */
	readonly #handles: readonly Class[]
	readonly #left = new Set<Made>()

	constructor(label: string, handles: readonly Class[]) {
		this.#label = label
		this.#handles = handles
	}

	/**
	 * `handle` as the function gets it: each call that answers a promise is
	 * kept, and a handle that a call gives, a branch or a query's next step, is
	 * guarded alike. `name` is how the function wrote the handle: `tx.with(codes)`.
	 */
	guard<T extends object>(handle: T, name: string): T {
		if (behind.has(handle)) {
			return handle
		}
		const guarded = new Proxy(handle, {
			get: (target, key) => {
				const value = Reflect.get(target, key, target)
				if (typeof value !== 'function') {
					return value
				}
				if (typeof key === 'symbol') {
					return value.bind(target)
				}
				return (...args: unknown[]) => {
					const given = value.apply(target, args)
					return given instanceof Promise
						? this.#kept({ handle: name, method: key, first: args[0] }, given)
						: this.#guardedIf(given, name, key)
				}
			},
		})
		behind.set(guarded, handle)
		return guarded
	}

	/**
	 * Fails when the function returned and left a call, which it names. A call
	 * it awaited through `Promise.all`, `then` or its own return was looked at
	 * and is done by now; one that was looked at and still runs, as the rest of
	 * a `Promise.all` whose failure was caught, is left too.
	 */
	check(): void {
		if (this.#left.size === 0) {
			return
		}
		const names = [...this.#left].map(callName)
		const more = names.length > 3 ? ` and ${names.length - 3} more` : ''
		throw mistake(
			'tx/unawaited',
			`${this.#label}: the transaction's function ended before ${names.slice(0, 3).join(', ')}${more} ` +
				`${names.length === 1 ? 'was' : 'were'} awaited, so nothing was committed`,
		)
	}

	/** What a call gave, guarded when it is a handle. */
	#guardedIf<T>(given: T, handle: string, method: string): T {
		if (typeof given !== 'object' || !this.#handles.some(each => given instanceof each)) {
			return given
		}
		return this.guard(given as T & object, stepName(handle, method, given)) as T
	}

	#kept<T>(
		{ handle, method, first }: Pick<Made, 'handle' | 'method' | 'first'>,
		promise: Promise<T>,
	): Promise<T> {
		const made: Made = { handle, method, first, awaited: false, answered: false }
		this.#left.add(made)
		const done = () => {
			if (made.awaited && made.answered) {
				this.#left.delete(made)
			}
		}
		const awaited = () => {
			made.awaited = true
			done()
		}
		const kept = new Watched<T>((resolve, reject) => {
			promise.then(
				answer => {
					made.answered = true
					done()
					resolve(this.#guardedIf(answer, handle, method))
				},
				err => {
					made.answered = true
					done()
					// taken here, so that a call left to fail is told by the transaction
					// and never by the runtime, as an unhandled rejection
					Promise.prototype.then.call(kept, undefined, () => {})
					reject(err)
				},
			)
		}, awaited)
		return kept
	}
}

type Executor<T> = (resolve: (value: T) => void, reject: (err: unknown) => void) => void

/**
 * A promise that says when somebody waits for it. `await`, `Promise.all`, a
 * return from an async function, `catch` and `finally` all call its `then`,
 * which a plain promise's `await` would not.
 */
class Watched<T> extends Promise<T> {
	readonly #awaited: () => void

	constructor(executor: Executor<T>, awaited: () => void) {
		super(executor)
		this.#awaited = awaited
	}

	// what `then` gives is a plain promise
	static override get [Symbol.species](): PromiseConstructor {
		return Promise
	}

	// biome-ignore lint/suspicious/noThenProperty: a promise's own, which tells that somebody waits
	override then<A = T, B = never>(
		onAnswer?: ((value: T) => A | PromiseLike<A>) | null,
		onFailure?: ((reason: unknown) => B | PromiseLike<B>) | null,
	): Promise<A | B> {
		this.#awaited()
		return super.then(onAnswer, onFailure)
	}
}

const takesStatement: ReadonlySet<string> = new Set(['all', 'one', 'scalar', 'exec'])

/** A call as its author would find it: a statement's by its text, whose values stay out. */
function callName({ handle, method, first }: Made): string {
	const text = handle === 'tx' && takesStatement.has(method) ? statementText(first) : undefined
	return text === undefined ? `${handle}.${method}` : `${handle}.${method} ${JSON.stringify(text)}`
}

/** A statement in one short line, its template's values as ? and what it quotes left out, as a value may be written there. */
function statementText(first: unknown): string | undefined {
	const given = Array.isArray(first)
		? first.join('?')
		: ((first as { text?: unknown })?.text ?? first)
	if (typeof given !== 'string') {
		return undefined
	}
	const line = given
		.replace(/'(?:[^']|'')*'/g, "'…'")
		.replace(/\s+/g, ' ')
		.trim()
	return line.length > 100 ? `${line.slice(0, 99)}…` : line
}

/** A handle as the function wrote it, `tx.table(notes)`; a query's steps keep their table's. */
function stepName(handle: string, method: string, given: unknown): string {
	const name = (given as { name?: unknown } | undefined)?.name
	return handle === 'tx' ? `tx.${method}(${typeof name === 'string' ? name : '…'})` : handle
}
