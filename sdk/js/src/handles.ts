import { type Connection, goesAgain, type Idempotence, type Link } from './connection.ts'
import { type GonePage, InvalidError, mistake, withGone } from './errors.ts'
import { ConnectionLostError } from './session.ts'
import type { Key } from './wire/codec.ts'
import { Reader, Writer } from './wire/msgpack.ts'
import { Handle } from './wire/protocol.ts'

/**
 * What opens a handle: its open's bytes, or, for a bucket or a queue kept in
 * a database's file, what makes them once the database is open on the
 * connection, since the open names the database by its handle there.
 */
export type Open = Uint8Array | ((connection: Connection) => Promise<Uint8Array>)

/** A database a bucket or a queue is kept in: its handle on a connection, and its name as errors say it. */
export interface Home {
	readonly label: string
	/** @internal */
	handle(connection: Connection): Promise<number>
	/**
	 * The opener of a handle kept in the database's file: the one made first
	 * for the same open, so that the database's transaction opens each once,
	 * before it holds the writer, and knows the handles it opened.
	 * @internal
	 */
	keep(
		method: number,
		bytes: Uint8Array,
		make: (connection: Connection) => Promise<Uint8Array>,
	): Open
	/**
	 * How a handle kept in the database's file reaches the server outside a
	 * transaction: on the link's connection, and refused from inside the
	 * database's own transaction, where it would wait for the writer the
	 * transaction holds.
	 * @internal
	 */
	via(what: string): Via
}

/**
 * How a handle's calls reach the server: on the link's connection, the handle
 * opened there first, or inside a database's transaction, on its stream.
 */
export interface Via {
	call(
		openMethod: number,
		open: Open,
		method: number,
		body: (handle: number) => Uint8Array,
		idempotence: Idempotence,
	): Promise<Uint8Array>
	/**
	 * The same call, its body written by `write` and its answer read by `read`
	 * where the bytes are: on a connection that takes it at once it costs a
	 * promise and no copy. What `read` returns holds none of the bytes it read.
	 */
	ask<T>(
		openMethod: number,
		open: Open,
		method: number,
		write: (w: Writer, handle: number) => void,
		read: (r: Reader) => T,
		idempotence: Idempotence,
	): Promise<T>
	/**
	 * Throws where a call through this via would be refused before it is made:
	 * a database's, from inside its own transaction. A search of several indexes
	 * asks it of each before it calls them all on one connection.
	 */
	refuse?(): void
}

/** Asks through `call`, the body and the answer each in bytes of their own. */
export function askByCall<T>(
	call: Via['call'],
	openMethod: number,
	open: Open,
	method: number,
	write: (w: Writer, handle: number) => void,
	read: (r: Reader) => T,
	idempotence: Idempotence,
): Promise<T> {
	const body = (handle: number) => {
		const w = new Writer()
		write(w, handle)
		return w.bytes()
	}
	return call(openMethod, open, method, body, idempotence).then(answer => {
		const r = new Reader(answer)
		const value = read(r)
		r.end()
		return value
	})
}

/** Calls on whichever connection the link has, dialled again as it says. */
export function viaLink(link: Link): Via {
	const call: Via['call'] = (openMethod, open, method, body, idempotence) =>
		link.run(idempotence, async connection => {
			const handle = await handleOn(connection, openMethod, open)
			return connection.session.call(method, body(handle))
		})
	return {
		call,
		ask: (openMethod, open, method, write, read, idempotence) => {
			const waiting = () => askByCall(call, openMethod, open, method, write, read, idempotence)
			const connection = link.ready()
			const handle = connection?.opened.get(open)
			if (connection === undefined || handle === undefined) {
				return waiting()
			}
			return new Promise((resolve, reject) => {
				// a call that fails here goes on as its first try through the link would
				const failed = (err: Error) => {
					try {
						if (!goesAgain(err, idempotence)) {
							return reject(err)
						}
					} catch (unknown) {
						return reject(unknown)
					}
					waiting().then(resolve, reject)
				}
				if (!connection.session.direct(method, w => write(w, handle), read, resolve, failed)) {
					waiting().then(resolve, reject)
				}
			})
		},
	}
}

// the base64 of an open's bytes, made once: a database's open holds its migrations
const openKeys = new WeakMap<Uint8Array, string>()

// what an opener of a database's file opened, by connection
const opened = new WeakMap<object, WeakMap<Connection, Promise<number>>>()

/**
 * The handle an open answers on a connection, opened once a connection: the
 * open's own bytes name it, so a bucket opened twice with the same options
 * shares its handle. An open that fails is tried again by the next call.
 */
export function handleOn(connection: Connection, method: number, open: Open): Promise<number> {
	if (typeof open === 'function') {
		let byConnection = opened.get(open)
		if (byConnection === undefined) {
			byConnection = new WeakMap()
			opened.set(open, byConnection)
		}
		let opening = byConnection.get(connection)
		if (opening === undefined) {
			const kept = byConnection
			opening = open(connection).then(bytes => handleOn(connection, method, bytes))
			kept.set(connection, opening)
			opening.then(
				handle => connection.opened.set(open, handle),
				() => kept.delete(connection),
			)
		}
		return opening
	}
	let encoded = openKeys.get(open)
	if (encoded === undefined) {
		encoded = Buffer.from(open).toString('base64')
		openKeys.set(open, encoded)
	}
	const key = `${method}:${encoded}`
	let opening = connection.handles.get(key)
	if (opening === undefined) {
		opening = connection.session.call(method, open).then(
			body => Handle.decode(body).handle ?? 0,
			(err: unknown) => {
				throw unsent(err)
			},
		)
		connection.handles.set(key, opening)
		opening.catch(() => connection.handles.delete(key))
	}
	// by these bytes themselves too: a second handle of the same open has bytes of its own
	if (!connection.opened.has(open)) {
		opening.then(
			handle => connection.opened.set(open, handle),
			() => {},
		)
	}
	return opening
}

/**
 * A connection lost while a handle opened, as the call that needed the handle
 * meets it: the open's REQUEST had left, the call's own had not, so the call
 * goes again on the next connection, where the handle opens again.
 */
export function unsent(err: unknown): unknown {
	return err instanceof ConnectionLostError && err.sent
		? new ConnectionLostError(err.message, false)
		: err
}

const named = /^[a-z0-9][a-z0-9_-]{0,63}$/

/**
 * A bucket's or a queue's name, as every engine takes it: [a-z0-9][a-z0-9_-]{0,63},
 * with the nearest name that is when there is one: `focusroom.rooms` as `focusroom_rooms`.
 */
export function checkName(name: string, of: string): void {
	if (!named.test(name)) {
		const nearest = name
			.toLowerCase()
			.replace(/[^a-z0-9_-]/g, '_')
			.replace(/^[_-]+/, '')
			.slice(0, 64)
		const offered = named.test(nearest) ? `, as ${JSON.stringify(nearest)}` : ''
		throw mistake(
			'name/invalid',
			`the ${of} name ${JSON.stringify(name)}: a name is [a-z0-9][a-z0-9_-]{0,63}${offered}`,
		)
	}
}

/**
 * What a batch's or a view's function returned, once the batch has settled: a
 * promise its answer, an array or a tuple each element's as Promise.all gives
 * them, and anything else itself.
 */
export type Settled<T> =
	T extends PromiseLike<infer V>
		? V
		: T extends readonly unknown[]
			? { -readonly [K in keyof T]: Awaited<T[K]> }
			: T

/** Answers what a batch's function returned, once the batch's calls have settled. */
export async function settle<T>(returned: T): Promise<Settled<T>> {
	return (Array.isArray(returned) ? await Promise.all(returned) : await returned) as Settled<T>
}

/**
 * One page of a list. Every list of every engine answers one, so a function of
 * a program's own takes them all:
 *
 *     function table<T>({ items, next }: Page<T>, columns: (keyof T)[]) { … }
 *     table(await sessions.list({ limit: 50 }), ['key', 'expiresAt'])
 */
export interface Page<T, After = string> {
	items: T[]
	/** the next page's `after`; absent on the last page */
	next?: After | undefined
}

/**
 * A page as a call answers it. `had` is its type in the releases that gave
 * each engine's page one of its own: that type's field, `entries` of a
 * bucket's, says to read `items`.
 */
export function paged<T>(items: T[], next: string | undefined, had?: GonePage): Page<T> {
	const page: Page<T> = next === undefined ? { items } : { items, next }
	return had === undefined ? page : withGone(had, page)
}

/** A key's owners, each its text: an integer is its decimal spelling, as Go's Of takes it. */
export function ownerText(owner: Key): string | Uint8Array {
	if (typeof owner === 'number' || typeof owner === 'bigint') {
		if (typeof owner === 'number' && !Number.isSafeInteger(owner)) {
			throw new InvalidError(`the owner ${owner} is not an integer; an owner is text or an integer`)
		}
		return String(owner)
	}
	return owner
}
