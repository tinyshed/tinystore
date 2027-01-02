// Logs, as docs/sql/live-and-logs.md has them: entries appended under a key,
// numbered 1, 2, 3 … within it, read from any number and on as they come, and
// folded into a state once there are many. A table's changes, as
// docs/sql/live-and-logs.md has them, are such a log its own triggers write.

import { again } from './channels.ts'
import { InvalidError } from './errors.ts'
import type { Home, Open, Page, Via } from './handles.ts'
import { keyText } from './kv.ts'
import { checkOptions, named } from './options.ts'
import type { Stream } from './session.ts'
import { type Duration, ms } from './time.ts'
import type { Key, SqlValue } from './wire/codec.ts'
import {
	type Method,
	methods,
	SqlDropped,
	SqlLogAppend,
	SqlLogAppended,
	SqlLogCompact,
	SqlLogDelete,
	SqlLogPage,
	SqlLogRead,
	SqlTableChanges,
	SqlTableRead,
} from './wire/protocol.ts'

/** An entry of a log. */
export interface LogEntry<T> {
	/** its number among the entries of its key: 1, 2, 3 …, with never a hole */
	seq: number
	value: T
	/** when it was appended, by the store's clock */
	at: Date
	reset?: undefined
}

/**
 * Forget what you held of the key: the entries after the number asked about
 * are not all there any more, and this stands for those up to `seq`.
 */
export interface LogReset<T> {
	reset: true
	/** the entries after this number follow */
	seq: number
	/** what `compact` made of the entries up to `seq`; undefined where `keep` dropped them or `delete` deleted them */
	state?: T
}

/** A page of a key's entries, in their order. */
export interface LogPage<T> extends Page<LogEntry<T>, number> {
	/** the number of the key's newest entry as the page was read; 0 before the first */
	newest: number
	/** what stands for the entries asked about that are not there any more */
	reset?: LogReset<T>
}

export interface LogOptions {
	/** how long the log keeps an entry: its own, kept in the file; for ever until an open says */
	keep?: Duration
}

const logNames = named<LogOptions>({ keep: true })

export interface AppendIf {
	/** appends only while the key's newest entry has this number, 0 for none yet: ConflictError when somebody was first */
	ifSeq?: number | undefined
}

export interface AfterOptions {
	/** the number of the last entry you hold, as `seq` gave it; from the first kept when left out */
	after?: number | undefined
}

const afterNames = named<AfterOptions>({ after: true })

export interface LogPageOptions extends AfterOptions {
	/** the entries at most: 100 when left out, and never more than 1000 or, past the first, a megabyte */
	limit?: number
}

const pageNames = named<LogPageOptions>({ after: true, limit: true })

/** A change of one row of a table. */
export interface TableChange {
	/** its number: 1, 2, 3 … of this table, in the order of the commits */
	seq: number
	op: 'insert' | 'update' | 'delete'
	/** the row's primary key: a value, or a list of them for a key of several columns */
	key: SqlValue | SqlValue[]
	reset?: undefined
}

/** The changes asked about are not all there any more: read the table again, and go on with those after `seq`. */
export interface TableReset {
	reset: true
	seq: number
}

/** A page of a table's changes, in their order. */
export interface TableChangePage extends Page<TableChange, number> {
	/** the number of the newest change as the page was read */
	newest: number
	reset?: TableReset
}

/** What a log asks of its database. */
export interface LogLink {
	readonly via: Via
	readonly home: Home
	/** a stream that stays open, and what lets go of it at the store's close */
	follow(
		openMethod: Method,
		open: Open,
		method: Method,
		body: (handle: number) => Uint8Array,
	): Promise<{ stream: Stream; unfollow: () => void }>
}

/** What a transaction needs of a log it takes in. */
export interface LogParts {
	readonly home: Home
	readonly open: Open
	readonly name: string
	inside(via: Via): TxLog<unknown>
}

const logs = new WeakMap<object, LogParts>()

/** A log's parts, for a transaction that takes it in; undefined for anything else. */
export function logParts(handle: object): LogParts | undefined {
	return logs.get(handle)
}

const utf8 = new TextDecoder()

/** A value as a log keeps it: bytes as they are, anything else as its JSON. */
function kept(what: string, value: unknown): string | Uint8Array {
	if (value instanceof Uint8Array) {
		return value
	}
	if (value instanceof ArrayBuffer) {
		return new Uint8Array(value)
	}
	let json: string | undefined
	try {
		json = JSON.stringify(value)
	} catch (err) {
		throw new InvalidError(`${what}: a value JSON cannot write: ${(err as Error).message}`)
	}
	if (json === undefined) {
		throw new InvalidError(
			`${what}: a value JSON cannot write: undefined, a function or a symbol; null is a value`,
		)
	}
	return json
}

/** A number of an entry as a program gives it, a browser's Last-Event-ID among them, read by Number. */
function numbered(what: string, option: string, seq: number | undefined): number | undefined {
	if (seq !== undefined && !(Number.isSafeInteger(seq) && seq >= 0)) {
		throw new InvalidError(
			`${what}: ${option} is the number of an entry, 0 or more, and not ${seq}`,
		)
	}
	return seq
}

type WirePage = ReturnType<typeof SqlLogPage.decode>

function entriesOf<T>(page: WirePage): LogEntry<T>[] {
	return (page.entries ?? []).map(({ seq = 0, at = 0, value }) => ({
		seq,
		value: (typeof value === 'string'
			? JSON.parse(value)
			: (value as Uint8Array | undefined)?.slice()) as T,
		at: new Date(at),
	}))
}

function resetOf<T>(seq: number, state: Uint8Array | undefined, bytes: boolean): LogReset<T> {
	if (state === undefined) {
		return { reset: true, seq }
	}
	return { reset: true, seq, state: (bytes ? state.slice() : JSON.parse(utf8.decode(state))) as T }
}

/** An append's request, its value checked before it leaves. */
function appending(shown: string, value: unknown, options: AppendIf, key: Key) {
	const what = `${shown}: key "${keyText(key)}"`
	const ifSeq = numbered(what, 'ifSeq', options.ifSeq)
	const asked = { key: keyText(key), value: kept(what, value), ifSeq }
	return (log: number) => SqlLogAppend.encode({ log, ...asked })
}

/**
 * The calls of a log that a transaction of its database takes in, from
 * `tx.with(edits)`, which commit with its rows. A `Log` has them too.
 */
export class TxLog<T> {
	readonly #via: Via
	readonly #open: Open
	readonly #shown: string

	/** Comes from `tx.with(edits)`. */
	constructor(via: Via, open: Open, shown: string) {
		this.#via = via
		this.#open = open
		this.#shown = shown
	}

	/**
	 * Appends `value` under `key` and gives its number, the next after the
	 * key's newest. Appends made at once share a commit; one in a transaction
	 * is in its commit, and a number a rollback gives back is the next
	 * append's. With `ifSeq` it appends only while that is the newest entry's
	 * number.
	 */
	async append(key: Key, value: T, options: AppendIf = {}): Promise<{ seq: number }> {
		checkOptions(`${this.#shown}: append`, options, named<AppendIf>({ ifSeq: true }))
		const body = appending(this.#shown, value, options, key)
		const answer = await this.#via.call(
			methods['sql.log.open'],
			this.#open,
			methods['sql.log.append'],
			body,
			'write',
		)
		return { seq: SqlLogAppended.decode(answer).seq ?? 0 }
	}

	/**
	 * Deletes every entry of a key and its state in one commit, and says
	 * whether it had any: for a page that is deleted, or a person who asks. A
	 * reader of the key, one that holds its newest entry too, is given
	 * `{ reset: true, seq }` with no state. The delete takes that number, and
	 * what is appended next goes on after it. The key's name and that number
	 * stay, so that no number is given twice.
	 *
	 *     await db.tx(async tx => {
	 *       await tx.exec`delete from pages where id = ${pageId}`
	 *       await tx.with(edits).delete(pageId)
	 *     })
	 */
	async delete(key: Key): Promise<boolean> {
		const answer = await this.#via.call(
			methods['sql.log.open'],
			this.#open,
			methods['sql.log.delete'],
			log => SqlLogDelete.encode({ log, key: keyText(key) }),
			'write',
		)
		return SqlDropped.decode(answer).dropped === true
	}
}

/**
 * An append-only log of values by key, from `db.log`. An entry is never
 * changed; each key numbers its own from 1, and a reader follows one from any
 * number on.
 *
 *     const edits = db.log<Edit>('edits')
 *     const { seq } = await edits.append(pageId, edit)
 *     for await (const e of edits.tail(pageId, { after: seq })) show(e)
 */
export class Log<T> extends TxLog<T> {
	readonly name: string
	readonly #link: LogLink
	readonly #open: Open
	readonly #shown: string

	/** Logs come from `db.log`. */
	constructor(link: LogLink, name: string, open: Open) {
		const shown = `${link.home.label}: log ${name}`
		super(link.via, open, shown)
		this.name = name
		this.#link = link
		this.#open = open
		this.#shown = shown
		const inside = (via: Via) => new TxLog<unknown>(via, open, shown)
		logs.set(this, { home: link.home, open, name, inside })
	}

	/**
	 * A page of a key's entries after a number, without waiting for more: go
	 * on with `after: page.next`, and with `tail` from the last entry's `seq`.
	 * A page that says `reset` begins with what stands for the entries that
	 * are not there any more.
	 */
	async list(key: Key, options: LogPageOptions = {}): Promise<LogPage<T>> {
		checkOptions(`${this.#shown}: list`, options, pageNames)
		const after = numbered(this.#shown, 'after', options.after)
		const page = SqlLogPage.decode(
			await this.#call('sql.log.list', 'read', log =>
				SqlLogRead.encode({ log, key: keyText(key), after, limit: options.limit ?? 100 }),
			),
		)
		const { reset, next, newest = 0 } = page
		return {
			items: entriesOf<T>(page),
			newest,
			...(next === undefined ? {} : { next }),
			...(reset && { reset: resetOf<T>(reset.seq ?? 0, reset.state, reset.bytes === true) }),
		}
	}

	/**
	 * A key's entries after a number, and then each as its commit makes it:
	 * no gap between the two, and none twice. The loop never ends by itself:
	 * it waits for the next entry until it is left or the store closes. First
	 * comes `{ reset: true, seq, state }` where the entries after `after` were
	 * compacted or dropped. A reader slower than the writers holds its place,
	 * not the entries, and a lost connection goes on from that place; a server
	 * that cannot be reached again ends the loop with ClosedError.
	 *
	 *     for await (const e of edits.tail(pageId, { after: lastEventId })) {
	 *       if (e.reset) begin(e.state)
	 *       else show(e.value)
	 *     }
	 */
	async *tail(key: Key, options: AfterOptions = {}): AsyncGenerator<LogEntry<T> | LogReset<T>> {
		checkOptions(`${this.#shown}: tail`, options, afterNames)
		const body = (after: number) => (log: number) =>
			SqlLogRead.encode({ log, key: keyText(key), after })
		const pieces: Uint8Array[] = []
		const read = (bytes: Uint8Array) => {
			const page = SqlLogPage.decode(bytes)
			const { reset } = page
			if (reset?.state !== undefined) {
				pieces.push(reset.state.slice())
			}
			if (page.more === true) {
				return undefined
			}
			const state = pieces.length === 0 ? undefined : Buffer.concat(pieces.splice(0))
			const given: (LogEntry<T> | LogReset<T>)[] = entriesOf<T>(page)
			if (reset !== undefined) {
				given.unshift(resetOf<T>(reset.seq ?? 0, state, reset.bytes === true))
			}
			return given
		}
		const opened = () => pieces.splice(0)
		const after = numbered(this.#shown, 'after', options.after) ?? 0
		const follow = (from: number) =>
			this.#link.follow('sql.log.open', this.#open, 'sql.log.tail', body(from))
		yield* following(after, follow, read, opened)
	}

	/**
	 * Puts what `work` makes of a key's entries in their place. `work` is
	 * given the state it made the last time, undefined at first, and the
	 * entries after it, and returns the state with them in it; a long log
	 * comes in several runs, each given the state the one before made.
	 *
	 *     await edits.compact(pageId, (state, entries) => merge(state, entries))
	 *
	 * The state is written and the entries let go in one commit, or neither.
	 * What is appended while `work` runs stays, and ConflictError says that
	 * somebody else compacted the key meanwhile and nothing was written. It
	 * gives the state as it stands; a key without entries runs nothing.
	 */
	async compact(
		key: Key,
		work: (state: T | undefined, entries: LogEntry<T>[]) => T | Promise<T>,
	): Promise<{ seq: number; state?: T }> {
		let page = await this.list(key, { limit: 1000 })
		const { newest } = page
		const began = page.reset?.seq ?? 0
		let state = page.reset?.state
		let through = began
		for (;;) {
			const last = page.items.at(-1)
			if (last === undefined) {
				break
			}
			state = await work(state, page.items)
			through = last.seq
			if (through >= newest) {
				break
			}
			page = await this.list(key, { after: through, limit: 1000 })
			// compacted by somebody else: the write below finds it so, and says it
			if (page.reset !== undefined) {
				break
			}
		}
		if (through > began) {
			const made = kept(`${this.#shown}: key "${keyText(key)}": its state`, state)
			await this.#call('sql.log.compact', 'write', log =>
				SqlLogCompact.encode({ log, key: keyText(key), began, through, state: made }),
			)
		}
		return state === undefined ? { seq: through } : { seq: through, state }
	}

	#call(
		method: Method,
		idempotence: 'read' | 'write',
		body: (log: number) => Uint8Array,
	): Promise<Uint8Array> {
		return this.#link.via.call(
			methods['sql.log.open'],
			this.#open,
			methods[method],
			body,
			idempotence,
		)
	}
}

/**
 * What is followed from a number on, over as many connections as it takes:
 * `read` gives a page's items, or nothing of a page whose rest is to come,
 * and `opened` is told of each connection's first. The credit of a page goes
 * back once the program asks past its last item, which is when the server
 * reads the next.
 */
async function* following<I extends { seq: number }>(
	after: number,
	follow: (after: number) => Promise<{ stream: Stream; unfollow: () => void }>,
	read: (body: Uint8Array) => I[] | undefined,
	opened: () => void = () => {},
): AsyncGenerator<I> {
	let place = after
	for (let before = false; ; before = true) {
		let followed: Awaited<ReturnType<typeof follow>>
		try {
			followed = await follow(place)
		} catch (err) {
			if (before && again(err)) {
				continue
			}
			throw err
		}
		const { stream, unfollow } = followed
		opened()
		try {
			for (;;) {
				const event = await stream.next()
				if (event.end) {
					return
				}
				for (const item of read(event.body) ?? []) {
					place = item.seq
					yield item
				}
				stream.giveBack(event.body.length)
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

function changesOf(page: ReturnType<typeof SqlTableChanges.decode>): TableChange[] {
	return (page.changes ?? []).map(({ seq = 0, op, key }) => {
		const values = [...((key ?? []) as SqlValue[])]
		return {
			seq,
			op: op as TableChange['op'],
			key: values.length === 1 ? (values[0] as SqlValue) : values,
		}
	})
}

/**
 * Every row of a table written since its changes were first read, by any
 * statement, trigger or process, from `db.changes`: what happened to it, and its key.
 *
 *     const orders = db.changes('orders', { keep: '7d' })
 *     for await (const c of orders.tail({ after: cursor })) {
 *       if (c.reset) await readAll()
 *       else await index(c.op, c.key)
 *     }
 */
export class TableChanges {
	readonly table: string
	readonly #link: LogLink
	readonly #open: Open

	/** A table's changes come from `db.changes`. */
	constructor(link: LogLink, table: string, open: Open) {
		this.table = table
		this.#link = link
		this.#open = open
	}

	/** A page of the changes after a number, without waiting for more: go on with `after: page.next`. */
	async list(options: LogPageOptions = {}): Promise<TableChangePage> {
		checkOptions(`${this.#shown}: list`, options, pageNames)
		const after = numbered(this.#shown, 'after', options.after)
		const answer = await this.#link.via.call(
			methods['sql.table.follow'],
			this.#open,
			methods['sql.table.changes'],
			changes => SqlTableRead.encode({ changes, after, limit: options.limit ?? 100 }),
			'read',
		)
		const page = SqlTableChanges.decode(answer)
		const { next, newest = 0, reset } = page
		return {
			items: changesOf(page),
			newest,
			...(next === undefined ? {} : { next }),
			...(reset === undefined ? {} : { reset: { reset: true, seq: reset } }),
		}
	}

	/**
	 * The changes after a number, and then each as its commit makes it. The
	 * loop never ends by itself: it waits for the next until it is left or the
	 * store closes. First comes `{ reset: true, seq }` where the changes after
	 * `after` are not all there any more: read the table again.
	 */
	async *tail(options: AfterOptions = {}): AsyncGenerator<TableChange | TableReset> {
		checkOptions(`${this.#shown}: tail`, options, afterNames)
		const after = numbered(this.#shown, 'after', options.after) ?? 0
		const follow = (from: number) =>
			this.#link.follow('sql.table.follow', this.#open, 'sql.table.tail', changes =>
				SqlTableRead.encode({ changes, after: from }),
			)
		yield* following<TableChange | TableReset>(after, follow, body => {
			const page = SqlTableChanges.decode(body)
			const given: (TableChange | TableReset)[] = changesOf(page)
			if (page.reset !== undefined) {
				given.unshift({ reset: true, seq: page.reset })
			}
			return given
		})
	}

	get #shown(): string {
		return `${this.#link.home.label}: changes of ${this.table}`
	}
}

/** How long entries are kept as the wire takes it, undefined where no open says. */
export function keepOf(what: string, options: LogOptions | undefined): number | undefined {
	checkOptions(what, options, logNames)
	return options?.keep === undefined ? undefined : ms(options.keep)
}
