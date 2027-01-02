// A table that mirrors another system: it takes the source's list and says
// what changed. The server compares the list with what the table holds by the
// source's key and writes only the difference, in one commit; this file only
// says the call in TypeScript, and cuts a list past one message into the
// parts of a run, or, inside a transaction, of its one call.

import { InvalidError, LimitError, limits } from './errors.ts'
import { checkOptions, named } from './options.ts'
import { type ColumnType, fieldOf, type Mark, markOption, typedRow } from './query.ts'
import { cellOf, rowsOf } from './sql.ts'
import type { SqlArg, SqlValue, Written } from './wire/codec.ts'
import {
	methods,
	SqlAdd,
	SqlBegin,
	SqlDiff,
	SqlMirror,
	SqlMirrorPart,
	SqlRun,
} from './wire/protocol.ts'

/** How a mirror opens: what names a row at the source, what marks it gone, and what makes it changed. */
export interface MirrorOptions {
	/** the columns that name a row at the source: a unique index or the table's primary key covers them */
	key: string | readonly string[]
	/** a column that marks what the source dropped with the store's time instead of deleting it: unix milliseconds, or seconds with `{ column, unit: 's' }` */
	gone?: string | Mark | undefined
	/** the columns whose change makes a row changed: every column the rows carry but the key's when absent */
	changeOn?: readonly string[] | undefined
	/** the columns SQLite keeps as 0 or 1, unix milliseconds, JSON text or an integer past 2^53, as a table's */
	types?: Record<string, ColumnType> | undefined
}

const mirrorNames = named<MirrorOptions>({
	key: true,
	changeOn: true,
	types: true,
	gone: named<Mark>({ column: true, unit: true }),
})

/** How a difference is asked about: what its replace would be guarded by. */
export interface DiffOptions {
	/** says `suspect` when fewer than this fraction of the scope's live rows would stay live */
	minKept?: number | undefined
}

const diffNames = named<DiffOptions>({ minKept: true })

/** What holds a replace back from writing. */
export interface ReplaceOptions {
	/** writes nothing, and answers `suspect`, when fewer than this fraction of the scope's live rows would stay live */
	minKept?: number | undefined
	/** writes this difference and no other: what `diff` answered, or its `tag`; ConflictError, and nothing written, when it is another by now */
	ifSame?: Diff<unknown> | string | undefined
}

const replaceNames = named<ReplaceOptions>({ minKept: true, ifSame: true })

/** What an upsert writes besides its rows. */
export interface DeltaOptions<T> {
	/** the keys of rows to mark gone in the same write: one the table does not hold live is ignored, and one among the rows is InvalidError */
	gone?: readonly MirrorKey<T>[] | undefined
}

const deltaNames = named<DeltaOptions<unknown>>({ gone: true })

/**
 * A row's key: an object that carries the key's columns, a row among them,
 * their values in the key's order, or, for a key of one column, its value.
 */
export type MirrorKey<T> =
	| Partial<T>
	| readonly (string | number | bigint)[]
	| string
	| number
	| bigint

/** What a mirror's call changed, or what `diff` says it would. A suspect answer wrote nothing. */
export interface Diff<T> {
	/** `before` is a row that came back after it was marked gone, as it was; a new row has none */
	added: { before?: T; after: T }[]
	changed: { before: T; after: T }[]
	gone: T[]
	same: number
	suspect: boolean
	/** a digest of what was added, changed and gone, as text, for `ifSame` */
	tag: string
}

/** A mirror's request but for its database, which whoever sends it knows. */
type Asked = Omit<Written<typeof SqlMirror.fields>, 'handle'>

/** What sends a mirror's request, on the database's connection or in its transaction, and gives back its answer's parts. */
export type MirrorCall = (
	method: 'sql.mirror' | 'sql.mirror.diff',
	asked: Asked,
) => Promise<Uint8Array[]>

/** What a database's transaction needs of a mirror it takes in. */
export interface MirrorParts {
	readonly home: object
	readonly table: string
	inside(call: MirrorCall): TxMirror<unknown>
}

const mirrors = new WeakMap<object, MirrorParts>()

/** A mirror's parts, for a transaction that takes it in; undefined for anything else. */
export function mirrorParts(handle: object): MirrorParts | undefined {
	return mirrors.get(handle)
}

/** The connection a run began on: every call of the run goes on it, and a run dies with it. */
export interface RunLink {
	call(method: number, body: Uint8Array): Promise<Uint8Array>
	/** a call whose answer comes in parts: every part's body */
	download(method: number, body: Uint8Array): Promise<Uint8Array[]>
}

/** Sends a run's begin with the database's handle on a connection, and gives the run's handle and that connection. */
export type MirrorBegin = (
	asked: (handle: number) => Uint8Array,
) => Promise<{ run: number; link: RunLink }>

/** A mirror as every call names it: its table, key, mark and compared columns. */
function shapeOf(table: string, options: MirrorOptions) {
	const gone = markOption(options.gone, "a mirror's gone option")
	return {
		table,
		key: typeof options.key === 'string' ? [options.key] : [...options.key],
		gone: gone?.column,
		// milliseconds go unnamed, which a server older than the unit reads too
		goneUnit: gone?.unit === 's' ? 's' : undefined,
		changeOn: options.changeOn === undefined ? undefined : [...options.changeOn],
	}
}

/** A mirror's calls said on the wire, wherever they go. */
class Calls<T> {
	readonly #table: string
	readonly #options: MirrorOptions
	readonly #call: MirrorCall

	constructor(table: string, options: MirrorOptions, call: MirrorCall) {
		this.#table = table
		this.#options = options
		this.#call = call
	}

	get types(): Record<string, ColumnType> {
		return this.#options.types ?? {}
	}

	async replace(
		method: 'sql.mirror' | 'sql.mirror.diff',
		scope: Record<string, unknown>,
		rows: readonly Partial<T>[],
		options: ReplaceOptions,
	): Promise<Diff<T>> {
		return this.#run(method, {
			...shapeOf(this.#table, this.#options),
			mode: 'replace',
			...scopeOf(scope),
			...guardOf(options),
			rows: this.#list(rows),
		})
	}

	async upsert(rows: readonly Partial<T>[], options: DeltaOptions<T>): Promise<Diff<T>> {
		const shape = shapeOf(this.#table, this.#options)
		const goneKeys = options.gone?.map((key, at) => keyOf(key, at, shape.key, this.types))
		// a server older than gone keys takes an upsert that has none
		const gone = goneKeys === undefined || goneKeys.length === 0 ? {} : { goneKeys }
		return this.#run('sql.mirror', { ...shape, mode: 'upsert', rows: this.#list(rows), ...gone })
	}

	#list(rows: readonly Partial<T>[]) {
		return listOf(rows as readonly Record<string, unknown>[], this.types)
	}

	async #run(method: 'sql.mirror' | 'sql.mirror.diff', asked: Asked): Promise<Diff<T>> {
		return diffOf<T>(await this.#call(method, asked), this.types)
	}
}

/**
 * The calls of a mirror that a transaction of its database takes in, from
 * `tx.with(mirror)`: what they write commits with the transaction or not at
 * all, and they see what it wrote. A `Mirror` has them too.
 */
export class TxMirror<T = Record<string, SqlValue>> {
	readonly #calls: Calls<T>
	readonly #what: string

	/** They come from `tx.with(mirror)`. */
	constructor(table: string, options: MirrorOptions, call: MirrorCall) {
		this.#what = `mirror ${table}`
		this.#calls = new Calls(table, options, call)
	}

	/**
	 * Makes the scope, the rows whose columns hold its values, `{}` for the
	 * whole table, what `rows` lists: adds what the table lacks, writes what
	 * changed, and deletes, or marks gone, what the list leaves out. A row
	 * outside the scope is InvalidError, and so is one whose key holds a null.
	 * Values compare as the table keeps them: `4` given to a text column is
	 * `'4'`, and a key's text compares by its unique index's collation. A
	 * list, or an answer, past one message goes in the parts of a run, as
	 * `begin` makes one, and writes in one commit all the same. Inside a
	 * transaction a list of any size is one call, within its five seconds.
	 *
	 * With `ifSame`, it writes the difference `diff` showed and no other.
	 */
	async replace(
		scope: Record<string, unknown>,
		rows: readonly Partial<T>[],
		options: ReplaceOptions = {},
	): Promise<Diff<T>> {
		checkOptions(`${this.#what}: replace`, options, replaceNames)
		return this.replaced(scope, rows, options)
	}

	/** @internal */
	protected replaced(
		scope: Record<string, unknown>,
		rows: readonly Partial<T>[],
		options: ReplaceOptions,
	): Promise<Diff<T>> {
		return this.#calls.replace('sql.mirror', scope, rows, options)
	}

	/**
	 * What `replace` would change by now, and nothing is written: the same
	 * answer, its `tag` among it. Show it to a person, and give it, or its
	 * tag, back to `replace` as `ifSame`. The list is one message of 64 MiB at
	 * most: past it, LimitError, ask about a narrower scope. Inside a
	 * transaction it compares with what that wrote so far.
	 *
	 *     const plan = await prices.diff({ shop: 1 }, list)
	 *     await prices.replace({ shop: 1 }, list, { ifSame: plan }) // ConflictError if it is another by now
	 */
	async diff(
		scope: Record<string, unknown>,
		rows: readonly Partial<T>[],
		options: DiffOptions = {},
	): Promise<Diff<T>> {
		checkOptions(`${this.#what}: diff`, options, diffNames)
		return this.#calls.replace('sql.mirror.diff', scope, rows, { minKept: options.minKept })
	}

	/**
	 * Writes what `rows` adds and changes, a delta of the source's, and marks
	 * gone the keys `gone` names and no other row, all in one write.
	 *
	 *     await prices.upsert(page.changed, { gone: page.deleted }) // deleted: [{ shop: 1, sku: 'c' }]
	 */
	async upsert(rows: readonly Partial<T>[], options: DeltaOptions<T> = {}): Promise<Diff<T>> {
		checkOptions(`${this.#what}: upsert`, options, deltaNames)
		return this.#calls.upsert(rows, options)
	}
}

/**
 * A table that mirrors another system, from `db.mirror`: its `replace` takes
 * the source's list of a scope, its `upsert` a change of some rows, and each
 * answers what was added, changed and gone. A row the list gives as it is
 * held is not written at all.
 *
 *     const works = db.mirror<Work>('works', { key: ['course_id', 'id'], gone: { column: 'gone_at', unit: 's' } })
 *     const diff = await works.replace({ course_id: 1 }, fetched)
 */
export class Mirror<T = Record<string, SqlValue>> extends TxMirror<T> {
	readonly table: string
	readonly #options: MirrorOptions
	readonly #begin: MirrorBegin

	/** Mirrors come from `db.mirror`. */
	constructor(
		home: object,
		table: string,
		options: MirrorOptions,
		call: MirrorCall,
		begin: MirrorBegin,
	) {
		checkOptions(`mirror ${table}`, options, mirrorNames)
		super(table, options, call)
		this.table = table
		this.#options = options
		this.#begin = begin
		mirrors.set(this, {
			home,
			table,
			inside: call => new TxMirror<unknown>(table, options, call),
		})
	}

	/**
	 * A replace outside a transaction, whose list past one message goes in parts.
	 * @internal
	 */
	protected override async replaced(
		scope: Record<string, unknown>,
		rows: readonly Partial<T>[],
		options: ReplaceOptions,
	): Promise<Diff<T>> {
		try {
			return await super.replaced(scope, rows, options)
		} catch (err) {
			if (!pastOneMessage(err)) {
				throw err
			}
		}
		// refused before it was written: the same list, in parts over one run
		const run = this.begin(scope, options)
		try {
			await run.add(rows)
			return await run.commit()
		} finally {
			await run.close()
		}
	}

	/**
	 * Begins a `replace` of the scope whose list comes in parts: each `add`
	 * gives a part, and `commit` makes the scope what every part listed, in
	 * one write, so that only what no part named is gone. A run never
	 * committed writes nothing: closed, dropped, idle for five minutes, its
	 * connection lost or the store closed.
	 *
	 *     await using run = works.begin({ course_id: 1 })
	 *     for await (const page of pages) await run.add(page)
	 *     const diff = await run.commit()
	 */
	begin(scope: Record<string, unknown>, options: ReplaceOptions = {}): MirrorRun<T> {
		checkOptions(`mirror ${this.table}: begin`, options, replaceNames)
		const begun = () =>
			this.#begin(handle =>
				SqlBegin.encode({
					handle,
					...shapeOf(this.table, this.#options),
					...scopeOf(scope),
					...guardOf(options),
				}),
			)
		return new MirrorRun<T>(begun, this.#options.types ?? {})
	}
}

/** The number the parts of a list go under, each call's its own. */
let listsInParts = 0

/**
 * Sends a mirror's request inside a transaction by `send`, whose calls are of
 * `most` bytes at most: whole, or its rows and its gone keys in parts that the
 * request then names.
 */
export async function mirrorInTx(
	send: (method: number, body: Uint8Array) => Promise<Uint8Array[]>,
	most: number,
	...[method, asked]: Parameters<MirrorCall>
): Promise<Uint8Array[]> {
	const whole = SqlMirror.encode(asked)
	if (whole.length <= most) {
		return send(methods[method], whole)
	}
	const parts = ++listsInParts
	const { columns = [], rows = [] } = asked.rows ?? {}
	const part = (body: Uint8Array) => send(methods['sql.mirror.part'], body)
	await inParts(
		rows,
		most,
		some => SqlMirrorPart.encode({ parts, rows: { columns, rows: some } }),
		part,
	)
	await inParts(
		asked.goneKeys ?? [],
		most,
		goneKeys => SqlMirrorPart.encode({ parts, goneKeys }),
		part,
	)
	const { rows: _rows, goneKeys: _goneKeys, ...rest } = asked
	return send(methods[method], SqlMirror.encode({ ...rest, parts }))
}

/** Sends items in as few bodies of `most` bytes as halving them finds. */
async function inParts<I>(
	items: readonly I[],
	most: number,
	encode: (items: readonly I[]) => Uint8Array,
	send: (body: Uint8Array) => Promise<unknown>,
): Promise<void> {
	if (items.length === 0) {
		return
	}
	const body = encode(items)
	if (body.length <= most) {
		await send(body)
		return
	}
	if (items.length === 1) {
		throw new LimitError(
			`a row of ${body.length} bytes, past the ${most} a part of a list takes inside a transaction`,
			{ limit: limits.requestBytes.name, wanted: String(body.length), bound: String(most) },
		)
	}
	const half = Math.ceil(items.length / 2)
	await inParts(items.slice(0, half), most, encode, send)
	await inParts(items.slice(half), most, encode, send)
}

/**
 * A mirror's `replace` whose list comes in parts, from `mirror.begin`. Its
 * parts wait on the server, outside the table, until `commit`; one never
 * committed writes nothing, and `close` lets go of it at once.
 */
export class MirrorRun<T = Record<string, SqlValue>> implements AsyncDisposable {
	readonly #begin: () => Promise<{ run: number; link: RunLink }>
	readonly #types: Record<string, ColumnType>
	#begun: Promise<{ run: number; link: RunLink }> | undefined
	#ended = false

	/** Runs come from `mirror.begin`. */
	constructor(
		begin: () => Promise<{ run: number; link: RunLink }>,
		types: Record<string, ColumnType>,
	) {
		this.#begin = begin
		this.#types = types
	}

	/**
	 * Gives a part of the list: rows of the first part's shape, inside the
	 * scope, each key once in the whole run. A part past one message goes as
	 * several. A part that fails ends the run.
	 */
	async add(rows: readonly Partial<T>[]): Promise<void> {
		this.#refuseEnded()
		const begun = await this.#started()
		await this.#send(begun, rows as readonly Record<string, unknown>[])
	}

	/** Makes the scope what every part listed, in one write, and answers what changed. */
	async commit(): Promise<Diff<T>> {
		this.#refuseEnded()
		this.#ended = true
		const { run, link } = await this.#started()
		return diffOf<T>(
			await link.download(methods['sql.commit'], SqlRun.encode({ run })),
			this.#types,
		)
	}

	/** Lets go of a run not committed, which writes nothing; nothing after a commit. */
	async close(): Promise<void> {
		if (this.#ended) {
			return
		}
		this.#ended = true
		const begun = await this.#begun?.catch(() => undefined)
		// a connection lost let go of the run already
		await begun?.link.call(methods['sql.drop'], SqlRun.encode({ run: begun.run })).catch(() => {})
	}

	async [Symbol.asyncDispose](): Promise<void> {
		await this.close()
	}

	#started(): Promise<{ run: number; link: RunLink }> {
		this.#begun ??= this.#begin()
		return this.#begun
	}

	/** Sends a part, halved until each half fits one message. */
	async #send(
		begun: { run: number; link: RunLink },
		rows: readonly Record<string, unknown>[],
	): Promise<void> {
		const body = SqlAdd.encode({ run: begun.run, rows: listOf(rows, this.#types) })
		try {
			await begun.link.call(methods['sql.add'], body)
		} catch (err) {
			if (
				rows.length < 2 ||
				!(err instanceof LimitError && err.limit === limits.requestBytes.name)
			) {
				throw err
			}
			const half = Math.ceil(rows.length / 2)
			await this.#send(begun, rows.slice(0, half))
			await this.#send(begun, rows.slice(half))
		}
	}

	#refuseEnded(): void {
		if (this.#ended) {
			throw new InvalidError('the run is committed or closed: begin another')
		}
	}
}

/** Whether a call was refused for a request or an answer past one message, which wrote nothing. */
function pastOneMessage(err: unknown): boolean {
	const limit = err instanceof LimitError ? err.limit : undefined
	return limit === limits.requestBytes.name || limit === limits.answerBytes.name
}

/** What guards a replace, as its request says it. */
function guardOf(options: ReplaceOptions): {
	minKept?: number | undefined
	ifSame?: string | undefined
} {
	const { minKept, ifSame } = options
	return { minKept, ifSame: typeof ifSame === 'object' ? ifSame.tag : ifSame }
}

/** A key to mark gone as its values in the key's order. */
function keyOf<T>(
	key: MirrorKey<T>,
	at: number,
	columns: readonly string[],
	types: Record<string, ColumnType>,
): SqlArg[] {
	const fields: Record<string, unknown> = Array.isArray(key)
		? Object.fromEntries(columns.map((column, place) => [column, key[place]]))
		: typeof key === 'object'
			? (key as Record<string, unknown>)
			: { [columns[0] ?? '']: key }
	return columns.map(column => {
		if (fields[column] === undefined) {
			throw new InvalidError(`gone key ${at + 1}: it carries no column "${column}" of the key`)
		}
		return fieldOf(fields[column], column, types)
	})
}

function scopeOf(scope: Record<string, unknown>): { scope: string[]; scopeValues: SqlArg[] } {
	const columns = Object.keys(scope)
	return {
		scope: columns,
		scopeValues: columns.map(column => cellOf(scope[column], `the scope's ${column}`)),
	}
}

/** A difference from its parts, each list joined in their order, a row as the table's handle with these types reads it. */
function diffOf<T>(parts: readonly Uint8Array[], types: Record<string, ColumnType>): Diff<T> {
	const diffs = parts.map(part => SqlDiff.decode(part))
	const columns = diffs.find(diff => (diff.columns ?? []).length > 0)?.columns ?? []
	const read = (
		list: (diff: (typeof diffs)[number]) => readonly (SqlValue | boolean)[][] | undefined,
	) =>
		diffs
			.flatMap(diff =>
				rowsOf<Record<string, SqlValue>>(columns, (list(diff) ?? []) as SqlValue[][]),
			)
			.map(row => typedRow(types, row) as T)
	const after = read(diff => diff.after)
	const added = read(diff => diff.added)
	// the last of the added came back, each as it was before
	const returned = read(diff => diff.returned)
	const fresh = added.length - returned.length
	return {
		added: added.map((row, at) =>
			at < fresh ? { after: row } : { before: returned[at - fresh] as T, after: row },
		),
		changed: read(diff => diff.before).map((before, at) => ({ before, after: after[at] as T })),
		gone: read(diff => diff.gone),
		same: diffs.reduce((same, diff) => same + (diff.same ?? 0), 0),
		suspect: diffs.some(diff => diff.suspect ?? false),
		tag: diffs.map(diff => diff.tag ?? '').join(''),
	}
}

/** The rows as cells, the first row's columns once: rows of another shape are InvalidError. */
function listOf(
	rows: readonly Record<string, unknown>[],
	types: Record<string, ColumnType>,
): { columns: string[]; rows: SqlArg[][] } {
	const first = rows[0]
	if (first === undefined) {
		return { columns: [], rows: [] }
	}
	const columns = Object.keys(first).filter(name => first[name] !== undefined)
	const cells = rows.map((row, at) => {
		const named = Object.keys(row).filter(name => row[name] !== undefined)
		if (named.length !== columns.length || named.some(name => !columns.includes(name))) {
			throw new InvalidError(`row ${at + 1}: not the first row's columns: give rows of one shape`)
		}
		return columns.map(column => fieldOf(row[column], column, types))
	})
	return { columns, rows: cells }
}
