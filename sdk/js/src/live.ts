// Live queries, as docs/sql/live-and-logs.md has them: a query whose answer can
// be asked about later. Its tag says whether the answer stands, in another
// process, in a browser or inside a transaction, and its changes come as
// commits make them, one for each that the program asks for.

import { again } from './channels.ts'
import { InvalidError } from './errors.ts'
import { checkOptions, named } from './options.ts'
import type { Stream } from './session.ts'
import type { Sql } from './sql.ts'
import type { SqlValue } from './wire/codec.ts'
import {
	type Method,
	SqlChange,
	SqlChanges,
	SqlCurrent,
	SqlExpect,
	SqlLive,
	SqlSeen,
} from './wire/protocol.ts'

/** What changed of a live query's answer since the change before it. */
export interface Change<T> {
	/** the rows whose keys the answer did not have; every row after a reset */
	added: T[]
	/** the rows of the same key that are not as they were, each as it is now */
	changed: T[]
	/** the keys of the rows the answer no longer has: a value each, or a list of them for a key of several columns */
	gone: unknown[]
	/**
	 * Forget what you held: `added` is the whole answer. So comes the first
	 * change, unless `since` is the answer's tag still, and one that keys
	 * cannot tell: rows that only changed places, or other columns.
	 */
	reset: boolean
	/** the answer's tag with this change in it: give it as `since` to go on from here */
	tag: string
}

export interface ChangesOptions {
	/** the column whose value names one row of the answer, or the columns that do together; a table's query knows its primary key */
	key?: string | readonly string[]
	/** the tag of the answer you hold already, from a read or the last change: nothing comes first while that is the answer still */
	since?: string | undefined
}

const changesNames = named<ChangesOptions>({ key: true, since: true })

/** The query a live query asks, and its database. */
interface Asked {
	link: LiveLink
	statement: Sql
}

// what a live query asks, kept out of its public shape, for a transaction's expectSame
const askedOf = new WeakMap<object, Asked>()

/** The request that expects `tag` to be the tag of `query`'s answer, inside a transaction of the database `label` names. */
export function expecting(
	query: Live<unknown>,
	tag: string,
	database: object,
	label: string,
): Uint8Array {
	const asked = askedOf.get(query)
	if (asked === undefined) {
		throw new InvalidError(`${label}: expectSame takes a live query, from db.live, and a tag of it`)
	}
	if (typeof tag !== 'string') {
		throw new InvalidError(
			`${label}: expectSame takes the tag of an answer, as the live query's read gave it`,
		)
	}
	if (asked.link.database !== database) {
		throw new InvalidError(
			`${label}: an answer of ${asked.link.label}, expected in another database`,
		)
	}
	const { text, values } = asked.statement
	return SqlExpect.encode({ text, values: [...values], tag })
}

/** What a live query asks of its database, each request made with the database's handle. */
export interface LiveLink {
	readonly database: object
	readonly label: string
	call(method: Method, asked: (handle: number) => Uint8Array): Promise<Uint8Array>
	/** every part of an answer */
	parts(method: Method, asked: (handle: number) => Uint8Array): Promise<Uint8Array[]>
	/** a stream that stays open, and what lets go of it at the store's close */
	follow(
		method: Method,
		asked: (handle: number) => Uint8Array,
	): Promise<{ stream: Stream; unfollow: () => void }>
}

/** How a live query's rows become the program's, and its keys. */
export interface LiveRows<T> {
	rows(columns: readonly string[], rows: readonly SqlValue[][]): T[] | Promise<T[]>
	key(columns: readonly string[], key: readonly SqlValue[]): unknown[]
	/** the table whose primary key names a row when none is given */
	table?: string | undefined
}

/**
 * A query whose answer can be asked about later, from `db.live` or a
 * table's query.
 *
 *     const tree = db.live<Page>`select id, title from pages where space = ${space} order by id`
 *     const { rows, tag } = await tree.read()
 *     for await (const change of tree.changes({ key: 'id', since: tag })) send(change)
 */
export class Live<T> {
	readonly #link: LiveLink
	readonly #statement: Sql
	readonly #as: LiveRows<T>

	/** Live queries come from `db.live` and a query's `live`. */
	constructor(link: LiveLink, statement: Sql, as: LiveRows<T>) {
		this.#link = link
		this.#statement = statement
		this.#as = as
		askedOf.set(this, { link, statement })
	}

	/**
	 * The answer as it stands: its rows, and the tag that says later whether it
	 * is the answer still. The tag is text, a digest of the rows, the columns
	 * and the order, and the same for the same answer everywhere.
	 */
	async read(): Promise<{ rows: T[]; tag: string }> {
		const parts = await this.#link.parts('sql.live.read', handle => this.#asked(handle))
		let columns: readonly string[] = []
		let tag = ''
		const rows: SqlValue[][] = []
		for (const body of parts) {
			const part = SqlSeen.decode(body)
			columns = columns.length === 0 ? (part.rows?.columns ?? []) : columns
			for (const row of part.rows?.rows ?? []) rows.push(row as SqlValue[])
			tag = part.tag ?? tag
		}
		return { rows: await this.#as.rows(columns, rows), tag }
	}

	/** Whether the answer is still the one `tag` is of: the query runs again, and sends no row. */
	async isCurrent(tag: string): Promise<boolean> {
		const answer = await this.#link.call('sql.live.current', handle => this.#asked(handle, tag))
		return SqlCurrent.decode(answer).same === true
	}

	/**
	 * What changes of the answer, whichever statement, batch, job or process
	 * wrote: first the whole answer with `reset`, unless `since` is its tag,
	 * then a change for each commit that moved it, those of a burst as one.
	 * The next is computed only once its turn of the loop comes, so a slow
	 * reader gets fewer and larger ones. The loop waits for as long as it
	 * takes, goes on over a lost connection from the last tag, and ends when
	 * it is left or the store closes. A server that cannot be reached again
	 * ends it with ClosedError: call it once more with the last tag.
	 *
	 *     for await (const change of tree.changes({ key: 'id', since: tag })) send(change)
	 */
	async *changes(options: ChangesOptions = {}): AsyncGenerator<Change<T>> {
		checkOptions(`${this.#link.label}: a live query's changes`, options, changesNames)
		const key = typeof options.key === 'string' ? [options.key] : [...(options.key ?? [])]
		const table = key.length === 0 ? this.#as.table : undefined
		const { text, values } = this.#statement
		let since = options.since
		for (let opened = false; ; opened = true) {
			const asked = (handle: number) =>
				SqlChanges.encode({ handle, text, values: [...values], key, table, since })
			let following: Awaited<ReturnType<LiveLink['follow']>>
			try {
				following = await this.#link.follow('sql.live.changes', asked)
			} catch (err) {
				if (opened && again(err)) {
					continue
				}
				throw err
			}
			const { stream, unfollow } = following
			try {
				for (;;) {
					const change = await this.#next(stream)
					if (change === undefined) {
						return
					}
					since = change.change.tag
					yield change.change
					// the program asks for the next: only now does the server look for it
					stream.giveBack(change.bytes)
				}
			} catch (err) {
				if (!again(err)) {
					throw err
				}
			} finally {
				stream.cancel()
				unfollow()
			}
		}
	}

	/** The next change, its parts joined, and the bytes of its last; none once the store closed. */
	async #next(stream: Stream): Promise<{ change: Change<T>; bytes: number } | undefined> {
		let columns: readonly string[] = []
		let key: readonly string[] = []
		const added: SqlValue[][] = []
		const changed: SqlValue[][] = []
		const gone: SqlValue[][] = []
		for (;;) {
			const event = await stream.next()
			if (event.end) {
				return undefined
			}
			const part = SqlChange.decode(event.body)
			if (columns.length === 0) {
				columns = part.columns ?? []
				key = part.key ?? []
			}
			for (const row of part.added ?? []) added.push(row as SqlValue[])
			for (const row of part.changed ?? []) changed.push(row as SqlValue[])
			for (const row of part.gone ?? []) gone.push(row as SqlValue[])
			if (part.more === true) {
				stream.giveBack(event.body.length)
				continue
			}
			const change = {
				added: await this.#as.rows(columns, added),
				changed: await this.#as.rows(columns, changed),
				gone: gone.map(each => {
					const values = this.#as.key(key, each)
					return values.length === 1 ? values[0] : values
				}),
				reset: part.reset === true,
				tag: part.tag ?? '',
			}
			return { change, bytes: event.body.length }
		}
	}

	#asked(handle: number, tag?: string): Uint8Array {
		const { text, values } = this.#statement
		return SqlLive.encode({ handle, text, values: [...values], tag })
	}
}
