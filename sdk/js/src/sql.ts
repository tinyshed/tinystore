// The application's own SQLite databases, sql/<name>.db, as docs/guides/sql/README.md
// has them: the application writes its SQL, or builds it with a table's
// queries, and the server owns the file, its connections and its migrations,
// which every open applies and checks. A statement leaves as its text and the
// values of its ?s, each as SQLite keeps it.

import { AsyncLocalStorage } from 'node:async_hooks'
import { readdir, readFile } from 'node:fs/promises'
import { join } from 'node:path'

import {
	Files,
	type FilesOptions,
	filesOpen,
	filesParts,
	type Slot,
	slotParts,
	type TxSlot,
} from './blobs.ts'
import { type Channel, channelParts, type TxChannel, txChannel } from './channels.ts'
import type { Connection, Durability, Idempotence, Link } from './connection.ts'
import { checkDurability, download, ofThisRelease } from './connection.ts'
import { CancelledError, errorOf, InvalidError, OutcomeUnknownError } from './errors.ts'
import {
	askByCall,
	checkName,
	type Home,
	handleOn,
	type Open,
	type Via,
	viaLink,
} from './handles.ts'
import {
	Adding,
	addingIn,
	openQueue,
	type Queue,
	type QueueOptions,
	queueParts,
	queueVia,
	type TxQueue,
	type Worker,
} from './jobs.ts'
import { Bucket, type BucketOptions, bucketOpen, partsOf, type Values, valuesOf } from './kv.ts'
import {
	Mirror,
	type MirrorBegin,
	type MirrorCall,
	type MirrorOptions,
	type RunLink,
} from './mirror.ts'
import { Table, type TableOptions } from './query.ts'
import {
	Appending,
	appendingIn,
	Events,
	type EventsOptions,
	eventsOpen,
	eventsParts,
	TxEvents,
} from './records.ts'
import type { StandardSchemaV1 } from './schema.ts'
import { TableIndex, type TableIndexOptions, tableIndexOpen } from './search.ts'
import { ConnectionLostError, type Stream } from './session.ts'
import type { SqlArg, SqlValue } from './wire/codec.ts'
import { int64Of } from './wire/msgpack.ts'
import {
	Handle,
	methods,
	SearchDropped,
	SearchName,
	SqlBatch,
	SqlBatched,
	SqlColumns,
	SqlDescribed,
	SqlDone,
	SqlOpen,
	SqlQuery,
	SqlReader,
	SqlRows,
	SqlStatement,
	SqlTxAnswer,
	SqlTxCall,
	SqlTxOpen,
} from './wire/protocol.ts'

export type { SqlArg, SqlValue }

/** A row type's columns: an array of each of its fields. */
export type Columns<T> = { [K in keyof T]: T[K][] }

/** A row as SQLite gave it, by its columns' names. */
export type Row = Record<string, SqlValue>

/**
 * A database's migrations: a directory of .sql files named 0001_notes.sql,
 * 0002_tags.sql, or the files themselves by name, for a program bundled into
 * one file. A relative directory is the working directory's.
 */
export type Migrations = string | Record<string, string> | readonly { name: string; sql: string }[]

export interface DatabaseOptions {
	/** applied when the file has not, and checked at every open; without them the file opens as it is */
	migrations?: Migrations
	/**
	 * How far this database's commits go before they return, where the
	 * store's own is not this file's: `'os'` for what may be lost to a power
	 * loss, beside a store of what may not. Its buckets and queues commit
	 * with it. A database open already keeps what it was opened with.
	 */
	durability?: Durability
	/**
	 * Whether backups take the database; `false` keeps its file and the
	 * bytes of its files in `local/` rather than `sql/`, where no backup
	 * looks, open or not, and no node copies it: each node that opens it
	 * writes its own. A name lives in one folder: one whose file lies in the
	 * other is InvalidError, naming both.
	 */
	backup?: boolean
}

/**
 * A column a statement answers: its name as its rows name it, and the type
 * its table declares for it where it is a table's own column, as SQLite keeps
 * it, `INTEGER` or `varchar(80)`; none for an expression.
 */
export interface Column {
	name: string
	type?: string
}

/** What a write changed: the rows, and SQLite's rowid of the row it inserted, 0 when none. */
export interface Done {
	changes: number
	lastInsertRowid: number | bigint
}

/**
 * A statement in any of the ways a call takes it: a template whose values are
 * its values, the text and the values of its ?s, the text and one object of
 * named values, or a piece of SQL from `sql`.
 *
 *     db.all`select * from notes where id = ${id}`
 *     db.all('select * from notes where id = ?', id)
 *     db.all('select * from notes where id = :id', { id })
 */
export type Statement = [text: string | TemplateStringsArray | Sql, ...values: unknown[]]

/**
 * A piece of SQL and the values of its ?s, which are always values and never
 * SQL. `sql` makes one; a call, a batch and a table's query take it.
 */
export class Sql {
	readonly text: string
	readonly values: readonly SqlArg[]
	/** whether it stands beside others in an and or an or without parentheses: one column's comparison */
	readonly bare: boolean
	/** the unit of the store's time that the first ? takes, before values: what a table's delete marks with */
	readonly now: Unit | undefined
	/** what a write of a table's handle keeps of the rows it changes, on a handle with a history */
	readonly history: Keeping | undefined

	/** Pieces come from `sql`. */
	constructor(
		text: string,
		values: readonly SqlArg[],
		bare = false,
		now?: Unit,
		history?: Keeping,
	) {
		this.text = text
		this.values = values
		this.bare = bare
		this.now = now
		this.history = history
	}
}

/**
 * What the server keeps of the rows a write changes: each as it was, in the
 * table `history`, in the write's own savepoint. The names are the tables'
 * and columns' own, unquoted.
 */
export interface Keeping {
	table: string
	history: string
	version: string
	keep?: number | undefined
	/** milliseconds; none for a write that merges with none before it */
	merge?: number | undefined
	by?: string | undefined
	/** what `changed_at` counts in, the table's mark's unit */
	unit: Unit
}

/** What a mark's number counts since 1970: seconds, as SQLite's `unixepoch()` gives them, or milliseconds. */
export type Unit = 's' | 'ms'

/**
 * A statement as it leaves on a connection: the store's time for its first
 * ?, which the server reads from its clock, a test's clock among them; a
 * server older than this SDK, which reads no `now`, takes this process's. A
 * history leaves whatever the server's release: an older one refuses the
 * write, where one sent without it would lose the old rows unsaid.
 */
function stampedOn(
	connection: Connection,
	{ text, values, now, history }: Sql,
): { text: string; values: SqlArg[]; now?: Unit | undefined; history?: Keeping | undefined } {
	if (now === undefined || ofThisRelease(connection)) {
		return { text, values: [...values], now, history }
	}
	const taken = now === 's' ? Math.floor(Date.now() / 1000) : Date.now()
	return { text, values: [taken, ...values], history }
}

/**
 * A statement bound to the database that runs it, from `db.statement`: what
 * a stream's `where` keeps a key to, as SQL's `in (select …)` does. A stream
 * lives in records.db and belongs to no database, so the statement says
 * whose it is. Nothing runs until a query reads it.
 */
export class BoundStatement {
	readonly database: Home
	readonly text: string
	readonly values: readonly SqlArg[]

	/** Bound statements come from `db.statement`. */
	constructor(database: Home, piece: Sql) {
		this.database = database
		this.text = piece.text
		this.values = piece.values
	}
}

/**
 * What a stream's read asks of a database it names: the store's link it is
 * on, so that a statement of another store's database is refused, and the
 * guard around its transaction, which a stream opened from it keeps.
 */
const reaches = new WeakMap<Home, { link: Link; refuseAround: (what: string) => void }>()

/** How a database of this module is reached; none for a home made elsewhere. */
export function reachOf(
	home: Home,
): { link: Link; refuseAround: (what: string) => void } | undefined {
	return reaches.get(home)
}

/** Whether text is one group in parentheses, or a bare 0 or 1, which may stand beside others as it is. */
export function grouped(text: string): boolean {
	if (!text.startsWith('(') || !text.endsWith(')')) {
		return /^[01]$/.test(text)
	}
	// A parenthesis inside quotes or a comment counts for nothing: ('(') or ('x') is two groups, not one.
	let depth = 0
	for (let at = 0; at < text.length; at++) {
		const c = text[at]!
		if (c === "'" || c === '"' || c === '`') {
			at = closing(text, at, c)
			continue
		}
		if (c === '-' && text[at + 1] === '-') {
			at = text.indexOf('\n', at)
			if (at < 0) break
			continue
		}
		if (c === '/' && text[at + 1] === '*') {
			at = text.indexOf('*/', at + 2)
			if (at < 0) break
			at++
			continue
		}
		if (c === '(') depth++
		if (c === ')') depth--
		if (depth === 0 && at < text.length - 1) {
			return false
		}
	}
	return depth === 0
}

/** Pieces joined with and or or, each in parentheses unless it may stand as it is. */
export function joinedWith(pieces: readonly Sql[], joiner: string): Sql {
	const several = pieces.length > 1
	return new Sql(
		pieces
			.map(each =>
				several && !each.bare && !standsAlone(each.text) ? `(${each.text})` : each.text,
			)
			.join(` ${joiner} `),
		pieces.flatMap(each => each.values),
	)
}

/**
 * Whether a piece of SQL keeps its meaning beside others in an and or an or:
 * one group, or text with no and or or of its own outside quotes, comments
 * and parentheses, which would bind with its neighbours'.
 */
export function standsAlone(text: string): boolean {
	if (grouped(text)) {
		return true
	}
	let depth = 0
	for (let at = 0; at < text.length; at++) {
		const c = text[at]!
		if (c === "'" || c === '"' || c === '`') {
			at = closing(text, at, c)
		} else if (c === '-' && text[at + 1] === '-') {
			at = text.indexOf('\n', at)
			if (at < 0) break
		} else if (c === '/' && text[at + 1] === '*') {
			at = text.indexOf('*/', at + 2)
			if (at < 0) break
			at++
		} else if (c === '(') {
			depth++
		} else if (c === ')') {
			depth--
		} else if (depth === 0 && /[a-z]/i.test(c) && !/[a-z0-9_$]/i.test(text[at - 1] ?? '')) {
			const word = /^[a-z_][a-z0-9_$]*/i.exec(text.slice(at))![0]
			if (/^(and|or)$/i.test(word)) {
				return false
			}
			at += word.length - 1
		}
	}
	return true
}

/**
 * A piece as a query takes it. What the query writes after a piece, an and,
 * a ), a desc or a where, must stay SQL: a piece that ends inside a --
 * comment gets the newline that ends it, and one that ends inside a block
 * comment, which only its closing mark ends, is refused.
 */
export function checked(piece: Sql): Sql {
	switch (commentAtEnd(piece.text)) {
		case 'line':
			return new Sql(`${piece.text}\n`, piece.values, piece.bare)
		case 'block':
			throw new InvalidError(
				`a piece of SQL ends inside a /* comment, which would hide what the query writes after it: ${piece.text}`,
			)
	}
	return piece
}

/** Text written into another piece, a -- comment at its end ended by a newline. */
function ended(text: string): string {
	return commentAtEnd(text) === 'line' ? `${text}\n` : text
}

/**
 * The comment text ends inside, outside quotes and brackets, if it ends
 * inside one: `a = 1 -- why` ends inside a line comment.
 */
function commentAtEnd(text: string): 'line' | 'block' | undefined {
	for (let at = 0; at < text.length; at++) {
		const c = text[at]!
		if (c === "'" || c === '"' || c === '`') {
			at = closing(text, at, c)
		} else if (c === '[') {
			at = text.indexOf(']', at + 1)
			if (at < 0) return undefined
		} else if (c === '-' && text[at + 1] === '-') {
			at = text.indexOf('\n', at)
			if (at < 0) return 'line'
		} else if (c === '/' && text[at + 1] === '*') {
			at = text.indexOf('*/', at + 2)
			if (at < 0) return 'block'
			at++
		}
	}
	return undefined
}

/** Something that writes itself as SQL inside another piece: a table's query. */
export interface Embeddable {
	/** its text and values, wrapped as a subquery is */
	embedded(): Sql
}

function isEmbeddable(value: unknown): value is Embeddable {
	return (
		typeof value === 'object' &&
		value !== null &&
		typeof (value as Embeddable).embedded === 'function'
	)
}

/** A piece of SQL from a template, or from text and the values of its ?s. */
function piece(first: TemplateStringsArray | string, values: unknown[]): Sql {
	if (typeof first === 'string') {
		const counted = placeholders(first)
		if (counted.named.length > 0 || counted.numbered) {
			throw new InvalidError(`a piece of SQL takes its values at ? alone: ${first}`)
		}
		if (counted.positional !== values.length) {
			throw new InvalidError(
				`${counted.positional} placeholders and ${values.length} values: each ? takes one value`,
			)
		}
		return new Sql(
			first,
			values.map((value, at) => cellOf(value, `value ${at + 1}`)),
		)
	}
	let text = first[0] ?? ''
	const out: SqlArg[] = []
	values.forEach((value, at) => {
		if (value instanceof Sql) {
			text += ended(value.text)
			out.push(...value.values)
		} else if (isEmbeddable(value)) {
			const inner = value.embedded()
			text += inner.text
			out.push(...inner.values)
		} else {
			text += '?'
			out.push(cellOf(value, `value ${at + 1}`))
		}
		text += first[at + 1] ?? ''
	})
	return new Sql(text, out)
}

/** A condition: equal values in an object, or a piece of SQL. */
export type Condition = Sql | Record<string, unknown>

/**
 * A piece of SQL: `` sql`total >= ${min}` ``, or `sql('total >= ?', min)`.
 * Its helpers build the pieces a query's conditions are made of.
 */
export interface SqlTag {
	(strings: TemplateStringsArray, ...values: unknown[]): Sql
	(text: string, ...values: unknown[]): Sql
	/** conditions joined with or, in parentheses; an empty or finds nothing */
	or(...conditions: Condition[]): Sql
	/** conditions joined with and, in parentheses; an empty and finds everything */
	and(...conditions: Condition[]): Sql
	/** a list for in (…), as one value SQLite reads with json_each: any length, the same statement */
	list(values: readonly unknown[]): Sql
	/** a value kept as its JSON */
	json(value: unknown): Sql
	/** a name, quoted, never SQL: a column a request chooses */
	ident(name: string): Sql
	/** a JSON list in column `name` holding `value` */
	has(name: string, value: unknown): Sql
}

export const sql: SqlTag = Object.assign(
	(first: TemplateStringsArray | string, ...values: unknown[]) => piece(first, values),
	{
		or: (...conditions: Condition[]) => group(conditions, 'or', '0'),
		and: (...conditions: Condition[]) => group(conditions, 'and', '1'),
		list: (values: readonly unknown[]) =>
			new Sql('(select value from json_each(?))', [JSON.stringify(values.map(listed))]),
		json: (value: unknown) => new Sql('?', [JSON.stringify(value)]),
		ident: (name: string) => new Sql(identOf(name), []),
		has: (name: string, value: unknown) =>
			new Sql(`exists (select 1 from json_each(${identOf(name)}) where value = ?)`, [
				cellOf(value, `${name}'s value`),
			]),
	},
)

/** A list's item as JSON keeps it: a Date as its milliseconds, bytes refused. */
function listed(value: unknown): unknown {
	if (value instanceof Date) {
		return value.getTime()
	}
	if (typeof value === 'bigint') {
		return Number(value)
	}
	if (value === undefined || value instanceof Uint8Array) {
		throw new InvalidError('a list for in (…) holds text, numbers, booleans and null')
	}
	return value
}

function group(conditions: Condition[], joiner: 'or' | 'and', empty: string): Sql {
	const pieces = conditions.map(condition => checked(conditionOf(condition)))
	if (pieces.length === 0) {
		return new Sql(empty, [])
	}
	const joined = joinedWith(pieces, joiner)
	return new Sql(`(${joined.text})`, joined.values)
}

/** A condition as a piece of SQL: equal values written in the order of their columns' names. */
export function conditionOf(condition: Condition | string): Sql {
	if (condition instanceof Sql) {
		return condition
	}
	if (typeof condition === 'string') {
		return piece(condition, [])
	}
	const names = Object.keys(condition).sort()
	const pieces = names.map(name => equal(name, condition[name]))
	if (pieces.length === 1) {
		return pieces[0]!
	}
	return group(pieces, 'and', '1')
}

function equal(name: string, value: unknown): Sql {
	const column = identOf(name)
	if (value === undefined) {
		throw new InvalidError(
			`${name} is undefined, which a filter never leaves out: a missing value is a bug, or an if`,
		)
	}
	if (value === null) {
		return new Sql(`${column} is null`, [], true)
	}
	if (Array.isArray(value)) {
		const list = sql.list(value)
		return new Sql(`${column} in ${list.text}`, list.values, true)
	}
	return new Sql(`${column} = ?`, [cellOf(value, name)], true)
}

/** A name as SQL quotes it: "u"."created_at", each part on its own. */
export function identOf(name: string): string {
	if (name.length === 0 || name.includes('\0')) {
		throw new InvalidError(`the name ${JSON.stringify(name)}: a name is text without NUL`)
	}
	return name
		.split('.')
		.map(part => `"${part.replaceAll('"', '""')}"`)
		.join('.')
}

/**
 * A value as it leaves: SQLite's five, a boolean, kept as 1 or 0, and a Date,
 * kept as its unix milliseconds. Anything that would arrive changed is
 * refused here, before anything is sent.
 */
export function cellOf(value: unknown, where: string): SqlArg {
	if (value === undefined) {
		throw new InvalidError(`${where} is undefined: a value that is missing is null, said so`)
	}
	if (typeof value === 'number' && Number.isInteger(value) && !Number.isSafeInteger(value)) {
		throw new InvalidError(
			`${where}, ${value}, is past 2^53, where a number has lost digits: pass a bigint`,
		)
	}
	if (
		value === null ||
		typeof value === 'string' ||
		typeof value === 'number' ||
		typeof value === 'boolean' ||
		typeof value === 'bigint' ||
		value instanceof Uint8Array ||
		value instanceof Date
	) {
		return value
	}
	if (Array.isArray(value)) {
		throw new InvalidError(
			`${where} is an array: a list for in (…) is sql.list(…), a JSON value sql.json(…)`,
		)
	}
	throw new InvalidError(`${where} is an object: a JSON value is sql.json(…)`)
}

/** What a text's placeholders are, counted outside quotes and comments. */
export function placeholders(text: string): {
	positional: number
	named: string[]
	numbered: boolean
} {
	let positional = 0
	let numbered = false
	const named: string[] = []
	for (let at = 0; at < text.length; at++) {
		const c = text[at]!
		if (c === "'" || c === '"' || c === '`') {
			at = closing(text, at, c)
		} else if (c === '[') {
			at = text.indexOf(']', at + 1)
			if (at < 0) break
		} else if (c === '-' && text[at + 1] === '-') {
			at = text.indexOf('\n', at)
			if (at < 0) break
		} else if (c === '/' && text[at + 1] === '*') {
			at = text.indexOf('*/', at + 2)
			if (at < 0) break
			at++
		} else if (c === '?') {
			if (/[0-9]/.test(text[at + 1] ?? '')) {
				numbered = true
			} else {
				positional++
			}
		} else if ((c === ':' || c === '@' || c === '$') && /[A-Za-z_]/.test(text[at + 1] ?? '')) {
			const name = /^[A-Za-z_][A-Za-z0-9_]*/.exec(text.slice(at + 1))![0]
			if (!named.includes(name)) {
				named.push(name)
			}
			at += name.length
		}
	}
	return { positional, named, numbered }
}

/** The index of the quote that ends a quoted run starting at `at`, a doubled quote inside it kept. */
function closing(text: string, at: number, quote: string): number {
	for (let next = at + 1; next < text.length; next++) {
		if (text[next] === quote) {
			if (text[next + 1] === quote) {
				next++
				continue
			}
			return next
		}
	}
	return text.length
}

/** A statement as a piece of SQL, in whichever way it was given. */
export function statementOf(given: Statement): Sql {
	const [first, ...rest] = given
	if (first instanceof Sql) {
		if (rest.length > 0) {
			throw new InvalidError('a piece of SQL carries its values: pass it alone')
		}
		return first
	}
	if (typeof first !== 'string') {
		return piece(first, rest)
	}
	const only = rest[0]
	if (rest.length === 1 && isNamed(only)) {
		return namedPiece(first, only as Record<string, unknown>)
	}
	return piece(first, rest)
}

function isNamed(value: unknown): boolean {
	return (
		typeof value === 'object' &&
		value !== null &&
		!(value instanceof Date) &&
		!(value instanceof Uint8Array) &&
		!(value instanceof Sql) &&
		!Array.isArray(value)
	)
}

/** Text with :name values, which SQLite numbers in the order the names first appear. */
function namedPiece(text: string, values: Record<string, unknown>): Sql {
	const counted = placeholders(text)
	if (counted.positional > 0 || counted.numbered) {
		throw new InvalidError('named values and ? in one statement: give the values one way')
	}
	return new Sql(
		text,
		counted.named.map(name => cellOf(values[name], `:${name}`)),
	)
}

/** Whether a statement may write, which says whether a lost connection may send it again. */
function mayWrite(text: string): boolean {
	return /\b(insert|update|delete|replace|returning|create|drop|alter|vacuum|reindex|analyze)\b/i.test(
		text,
	)
}

async function migrationFiles(given: Migrations): Promise<{ name: string; sql: string }[]> {
	if (typeof given !== 'string') {
		const files = Array.isArray(given)
			? [...(given as readonly { name: string; sql: string }[])]
			: Object.entries(given as Record<string, string>).map(([name, sql]) => ({ name, sql }))
		return files.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))
	}
	const entries = await readdir(given, { withFileTypes: true })
	const names = entries
		.filter(entry => entry.isFile() && entry.name.endsWith('.sql'))
		.map(entry => entry.name)
		.sort()
	return Promise.all(
		names.map(async name => ({ name, sql: await readFile(join(given, name), 'utf8') })),
	)
}

/** Opens a database by its name, its migrations applied and checked before it resolves. */
export async function openDatabase(
	link: Link,
	workers: Set<Worker>,
	name: string,
	options: DatabaseOptions = {},
): Promise<Database> {
	checkName(name, 'database')
	checkDurability(options.durability, `sql ${name}`)
	const migrations =
		options.migrations === undefined ? undefined : await migrationFiles(options.migrations)
	const backup = options.backup === false ? false : undefined
	const open = SqlOpen.encode({ name, migrations, durability: options.durability, backup })
	const db = new Database(link, workers, name, open)
	await link.run('read', connection => db.handle(connection))
	return db
}

/** A query's rows as objects, refusing two columns of one name, which one object cannot hold. */
export function rowsOf<T>(columns: readonly string[], rows: readonly SqlValue[][]): T[] {
	if (new Set(columns).size !== columns.length) {
		const twice = columns.find((column, at) => columns.indexOf(column) !== at)
		throw new InvalidError(`two columns named ${twice}: name them apart with as`)
	}
	return rows.map(values => {
		const row: Record<string, SqlValue> = {}
		columns.forEach((column, at) => {
			row[column] = values[at] ?? null
		})
		return row as T
	})
}

/** What one query answered: its columns, and its rows' values. */
interface Answered {
	columns: string[]
	rows: SqlValue[][]
}

function joined(parts: Uint8Array[]): Answered {
	const answered: Answered = { columns: [], rows: [] }
	for (const body of parts) {
		const part = SqlRows.decode(body)
		if (answered.columns.length === 0) {
			answered.columns = [...(part.columns ?? [])]
		}
		for (const row of part.rows ?? []) {
			answered.rows.push(row as SqlValue[])
		}
	}
	return answered
}

/**
 * A statement's rows by their columns, from the parts of its answer: each
 * column the values `all` gives, in an array sized at the first part. A part
 * packs a column of numbers eight bytes a row, little-endian, as a typed
 * array of every machine Bun and Node run on is.
 */
function columnsOf(parts: readonly Uint8Array[]): Record<string, SqlValue[]> {
	const names: string[] = []
	const columns: SqlValue[][] = []
	let at = 0
	for (const body of parts) {
		const part = SqlColumns.decode(body)
		for (const [index, held] of (part.columns ?? []).entries()) {
			if (columns.length <= index) {
				names.push(held.name ?? '')
				columns.push(new Array(part.total ?? 0))
			}
			const into = columns[index] as SqlValue[]
			if (held.reals !== undefined) {
				takeReals(into, at, held.reals)
			} else if (held.integers !== undefined) {
				takeIntegers(into, at, held.integers, held.nulls)
			} else {
				const values = held.values ?? []
				for (let row = 0; row < values.length; row++) {
					into[at + row] = values[row] as SqlValue
				}
			}
		}
		at += part.rows ?? 0
	}
	if (new Set(names).size !== names.length) {
		const twice = names.find((name, index) => names.indexOf(name) !== index)
		throw new InvalidError(`two columns named ${twice}: name them apart with as`)
	}
	return Object.fromEntries(names.map((name, index) => [name, columns[index] as SqlValue[]]))
}

/**
 * A copy of packed bytes that starts at 0 of its own buffer, as a view of
 * wider elements needs; a Buffer's slice copies nothing.
 */
function aligned(packed: Uint8Array): ArrayBuffer {
	return new Uint8Array(packed).buffer
}

/**
 * Takes a part's float64s into a column, from its row `at`. A NaN among them
 * is a NULL: SQLite keeps no NaN, and the server writes one where a row
 * holds NULL.
 */
function takeReals(into: SqlValue[], at: number, reals: Uint8Array) {
	const floats = new Float64Array(aligned(reals))
	for (let row = 0; row < floats.length; row++) {
		const real = floats[row] as number
		into[at + row] = Number.isNaN(real) ? null : real
	}
}

/**
 * Takes a part's int64s into a column, from its row `at`, each as `all`
 * gives an integer: a number, or a bigint past what a number holds exactly.
 */
function takeIntegers(
	into: SqlValue[],
	at: number,
	integers: Uint8Array,
	nulls: Uint8Array | undefined,
) {
	const words = new Int32Array(aligned(integers))
	for (let row = 0; row < words.length / 2; row++) {
		const isNull = nulls !== undefined && (((nulls[row >> 3] as number) >> (row & 7)) & 1) === 1
		into[at + row] = isNull
			? null
			: int64Of(words[2 * row + 1] as number, (words[2 * row] as number) >>> 0)
	}
}

function doneOf(done: {
	changes?: number | undefined
	lastInsertRowid?: bigint | undefined
}): Done {
	const rowid = done.lastInsertRowid ?? 0n
	const exact = rowid >= BigInt(Number.MIN_SAFE_INTEGER) && rowid <= BigInt(Number.MAX_SAFE_INTEGER)
	return { changes: done.changes ?? 0, lastInsertRowid: exact ? Number(rowid) : rowid }
}

type Want = 'all' | 'one' | 'scalar'

/** A column a walk's rows are ordered by, as the rows name it. */
export interface Ordered {
	column: string
	descending: boolean
}

/** The database's walk of a statement's rows, which its table's `each` reads; a transaction has none. */
export const walk: unique symbol = Symbol('walk')

/** What reads and writes a database: the database itself, or a transaction of it. */
export interface Runner {
	readonly label: string
	rows(statement: Sql, want: Want): Promise<Answered>
	exec(statement: Sql): Promise<Done>
	[walk]?<T = Row>(statement: Sql, order: readonly Ordered[] | undefined): AsyncGenerator<T>
	/** the database's transaction, which a table's edit with `ifVersion` runs in; a transaction is one already */
	tx?<T>(fn: (tx: Runner) => Promise<T>): Promise<T>
}

/** The reads every runner shares: all, one and scalar over its rows. */
async function all<T>(runner: Runner, statement: Sql): Promise<T[]> {
	const answered = await runner.rows(statement, 'all')
	return rowsOf<T>(answered.columns, answered.rows)
}

async function one<T>(runner: Runner, statement: Sql): Promise<T | undefined> {
	const answered = await runner.rows(statement, 'one')
	return rowsOf<T>(answered.columns, answered.rows)[0]
}

async function scalar<T>(runner: Runner, statement: Sql): Promise<T> {
	const answered = await runner.rows(statement, 'scalar')
	return answered.rows[0]?.[0] as T
}

/** A transaction whose function is running. */
interface Running {
	database: Database
	/** set once the function returned or threw: what it left running is outside the transaction */
	ended: boolean
}

// The transactions whose functions the caller runs inside, as its async
// context carries them: a thread's own stack, for a runtime of one thread.
const running = new AsyncLocalStorage<readonly Running[]>()

/** Whether the caller runs inside the function of a database's transaction. */
export function insideDatabaseTx(): boolean {
	return running.getStore()?.some(each => !each.ended) === true
}

/**
 * An application's database: `await store.database('app', { migrations })`.
 * The verb says what comes back: all the rows, one or none, one value, or
 * what a write changed. A write with `returning` goes through a read's verb
 * and runs on the writer, its rows given once it is durable.
 */
export class Database implements Runner, Home {
	readonly name: string
	readonly label: string
	readonly #link: Link
	readonly #open: Open
	readonly #openMethod: number
	readonly #workers: Set<Worker>
	/** the buckets and queues kept in the file, by their open: a transaction opens them first */
	readonly #guests = new Map<string, { method: number; open: Open }>()

	/** Databases come from `store.database`. */
	constructor(
		link: Link,
		workers: Set<Worker>,
		name: string,
		open: Open,
		openMethod: number = methods['sql.open'],
	) {
		this.#link = link
		this.#openMethod = openMethod
		this.#workers = workers
		this.name = name
		this.label = `sql ${name}`
		this.#open = open
		reaches.set(this, { link, refuseAround: what => this.#refuseAround(what) })
	}

	handle(connection: Connection): Promise<number> {
		return handleOn(connection, this.#openMethod, this.#open)
	}

	keep(
		method: number,
		bytes: Uint8Array,
		make: (connection: Connection) => Promise<Uint8Array>,
	): Open {
		const key = `${method}:${Buffer.from(bytes).toString('base64')}`
		const kept = this.#guests.get(key)
		if (kept !== undefined) {
			return kept.open
		}
		this.#guests.set(key, { method, open: make })
		return make
	}

	via(what: string): Via {
		const link = viaLink(this.#link)
		return {
			call: async (openMethod, open, method, body, idempotence) => {
				this.#refuseAround(what)
				return link.call(openMethod, open, method, body, idempotence)
			},
			ask: async (openMethod, open, method, write, read, idempotence) => {
				this.#refuseAround(what)
				return link.ask(openMethod, open, method, write, read, idempotence)
			},
			refuse: () => this.#refuseAround(what),
		}
	}

	/**
	 * Refuses a call made around the database's transaction from inside its
	 * function. It would wait for the writer the transaction holds until the
	 * server rolled the transaction back, and then commit alone.
	 */
	#refuseAround(what: string): void {
		if (running.getStore()?.some(each => each.database === this && !each.ended)) {
			throw new InvalidError(
				`${this.label}: ${what}: made around the database's transaction from inside it, where it would wait for the writer the transaction holds: make it through the transaction, as tx.exec or tx.with(queue).add`,
			)
		}
	}

	/**
	 * A statement bound to this database, for a stream's `where`, which keeps
	 * a key to the values its one column gives: nothing runs until a query
	 * reads it, once as the query starts, on a reader of this file.
	 *
	 *     const teachers = db.statement`select id from teachers`
	 *     await events.count({ since: '1d', where: { userId: teachers } })
	 */
	statement(...given: Statement): BoundStatement {
		return new BoundStatement(this, statementOf(given))
	}

	/**
	 * A bucket of values by key kept in this database's file, beside its
	 * tables, as `store.bucket` keeps one in kv.db: the same calls, and its
	 * writes commit with the rows in `db.tx`, through `tx.with(bucket)`.
	 *
	 *     const sessions = db.bucket<Session>('sessions', { idle: '30d' })
	 */
	bucket<T = unknown>(name: string, options?: BucketOptions): Bucket<T> {
		const bytes = bucketOpen(name, options)
		const open = this.keep(methods['kv.bucket.open'], bytes, async connection =>
			bucketOpen(name, options, await this.handle(connection)),
		)
		return new Bucket<T>(this.#link, name, open, valuesOf(options?.type) as Values<T>, [], this)
	}

	/**
	 * A queue of jobs kept in this database's file, as `store.queue` keeps one
	 * in jobs.db: the same calls and workers, and its jobs commit with the
	 * rows in `db.tx`, through `tx.with(queue)`. It shares the database's
	 * writer, which is the point and its cost.
	 *
	 *     const emails = db.queue<Email>('emails', { attempts: 5 })
	 */
	queue<S extends StandardSchemaV1>(
		name: string,
		options: QueueOptions & { schema: S },
	): Queue<StandardSchemaV1.InferOutput<S>>
	queue<T = unknown>(name: string, options?: QueueOptions): Queue<T>
	queue(name: string, options: QueueOptions & { schema?: StandardSchemaV1 } = {}): Queue<unknown> {
		return openQueue(this.#link, this.#workers, name, options, this)
	}

	/**
	 * A set of files kept in this database's file, as `store.files` keeps one
	 * in blobs.db: the same calls, and its writes commit with the rows in
	 * `db.tx`, through `tx.with(files)`. A file's bytes past 16 KiB lie in the
	 * folder beside the database's file.
	 *
	 *     const packages = db.files('packages', { maxFileSize: '10MiB' })
	 */
	files(name: string, options?: FilesOptions): Files {
		const bytes = filesOpen(name, options)
		const open = this.keep(methods['blobs.open'], bytes, async connection =>
			filesOpen(name, options, await this.handle(connection)),
		)
		return new Files(this.#link, name, open, [], this)
	}

	/**
	 * The store's stream of events `stream`, opened through this database:
	 * the same calls and reads as `store.events(stream)` gives, the stream in
	 * records.db where every stream lives. Its appends inside `db.tx`,
	 * through `tx.with(audit)`, and in `db.batch`, through `audit.appending`,
	 * are kept in this database's file with the rows and reach the stream
	 * once they commit, before the call returns: an event exists exactly when
	 * the change it records does.
	 *
	 *     const audit = db.events('audit')
	 */
	events(stream: string, options?: EventsOptions): Events {
		const bytes = eventsOpen(stream, options)
		const open = this.keep(methods['records.open'], bytes, async connection =>
			eventsOpen(stream, options, await this.handle(connection)),
		)
		return new Events(this.#link, stream, open, this)
	}

	/**
	 * An index of a table of this database, kept in its file: its rows found
	 * again by their words, vectors or both, each hit's value its row as
	 * `all` reads it. The table owns the rows and the index follows them:
	 * every change of a row, by any statement, trigger or migration, reaches
	 * it in the commit that makes it, and one by a process beside the store
	 * within a second. Change it by opening it with other options under the
	 * same name, and never version its name.
	 *
	 *     const articles = db.searchIndex<Article>('articles_search', { table: 'articles', fields: { title: 2, body: 1 } })
	 */
	searchIndex<T = Row>(name: string, options: TableIndexOptions): TableIndex<T> {
		const bytes = tableIndexOpen(name, options)
		const open = this.keep(methods['search.open'], bytes, async connection =>
			tableIndexOpen(name, options, await this.handle(connection)),
		)
		return new TableIndex<T>(this.#link, this.via(`index ${name}`), name, open)
	}

	/**
	 * A table that mirrors another system: its `replace` takes the source's
	 * list of a scope and its `upsert` a change of some rows, and each answers
	 * what was added, changed and gone, writing only the difference.
	 *
	 *     const works = db.mirror<Work>('works', { key: ['course_id', 'id'], gone: 'gone_at', changeOn: ['grade'] })
	 */
	mirror<T = Row>(table: string, options: MirrorOptions): Mirror<T> {
		const call: MirrorCall = async asked => {
			this.#refuseAround(`mirror ${table}`)
			return this.#link.run('write', async connection =>
				connection.session.call(methods['sql.mirror'], asked(await this.handle(connection))),
			)
		}
		// a run is its connection's: every call of it goes on the one it began on, never again on another
		const begin: MirrorBegin = async asked => {
			this.#refuseAround(`mirror ${table}`)
			const connection = await this.#link.connection()
			const begun = await connection.session.call(
				methods['sql.begin'],
				asked(await this.handle(connection)),
			)
			const link: RunLink = {
				call: (method, body) => connection.session.call(method, body),
				download: async (method, body) => {
					const { items, trailer } = await download(connection, method, body)
					return [...items, trailer]
				},
			}
			return { run: Handle.decode(begun).handle ?? 0, link }
		}
		return new Mirror<T>(table, options, call, begin)
	}

	/** Drops a table's index this database keeps, its triggers off the table; says whether there was one. */
	async dropSearchIndex(name: string): Promise<boolean> {
		const answer = await this.#link.run('write', async connection =>
			connection.session.call(
				methods['search.dropIndex'],
				SearchName.encode({ name, database: await this.handle(connection) }),
			),
		)
		return SearchDropped.decode(answer).dropped ?? false
	}

	/** Every row a statement gives: `db.all<Note>\`select * from notes where author_id = ${id}\`` */
	async all<T = Row>(...statement: Statement): Promise<T[]> {
		return all<T>(this, statementOf(statement))
	}

	/** The one row a statement gives, or undefined; two are InvalidError, and a write that gave them rolls back. */
	async one<T = Row>(...statement: Statement): Promise<T | undefined> {
		return one<T>(this, statementOf(statement))
	}

	/** The one value of the one row a statement gives, as count(*) does; null as SQL answers it. */
	async scalar<T = SqlValue>(...statement: Statement): Promise<T> {
		return scalar<T>(this, statementOf(statement))
	}

	/**
	 * The columns a statement answers, in its order, whether or not it
	 * answers a row: the server compiles it and runs nothing. Values of its
	 * ?s are not read and may be left out; a statement that writes is
	 * InvalidError.
	 *
	 *     const columns = await db.describe`select id, title from notes where author_id = ${id}`
	 *     // [{ name: 'id', type: 'TEXT' }, { name: 'title', type: 'TEXT' }]
	 */
	async describe(...statement: Statement): Promise<Column[]> {
		this.#refuseAround('a read')
		// text alone is described as it is, its ?s without values
		const [first] = statement
		const piece =
			statement.length === 1 && typeof first === 'string'
				? new Sql(first, [])
				: statementOf(statement)
		const answered = await this.#link.run('read', async connection => {
			const handle = await this.handle(connection)
			const body = SqlStatement.encode({ handle, text: piece.text, values: [...piece.values] })
			return connection.session.call(methods['sql.describe'], body)
		})
		return (SqlDescribed.decode(answered).columns ?? []).map(({ name = '', declared }) =>
			declared === undefined ? { name } : { name, type: declared },
		)
	}

	/**
	 * What `all` gives, by its columns: an array a column where `all` gives
	 * an object a row, for rows by the thousand, a chart's points. It comes
	 * faster, and a chart takes it as it is.
	 *
	 *     const { ts, cpu } = await db.columns<Sample>`select ts, cpu from samples where host = ${host} order by ts`
	 */
	async columns<T = Row>(...statement: Statement): Promise<Columns<T>> {
		const piece = statementOf(statement)
		const parts = await this.#answered(piece, methods['sql.columns'], handle =>
			SqlStatement.encode({ handle, text: piece.text, values: [...piece.values] }),
		)
		return columnsOf(parts) as Columns<T>
	}

	/**
	 * The rows a statement gives, one at a time as their parts arrive: an
	 * export that holds a part, not every row, however many there are. The
	 * server reads them a part at a time from one snapshot, which lasts five
	 * seconds at most: a walk that takes longer fails `limit`, and is read a
	 * page at a time with a table's `list`, or ordered by its key with a
	 * table's `each`, which reads on past it.
	 */
	async *each<T = Row>(...statement: Statement): AsyncGenerator<T> {
		yield* this[walk]<T>(statementOf(statement), undefined)
	}

	/**
	 * A statement's rows as the server reads them, `want: each`; ordered by
	 * `order`, a unique column last, the server reads on past one snapshot.
	 */
	async *[walk]<T = Row>(piece: Sql, order: readonly Ordered[] | undefined): AsyncGenerator<T> {
		this.#refuseAround('a read')
		const connection = await this.#link.connection()
		const handle = await this.handle(connection)
		const body = SqlQuery.encode({
			handle,
			text: piece.text,
			values: [...piece.values],
			want: 'each',
			order: order === undefined ? undefined : [...order],
		})
		const stream = await connection.session.open(methods['sql.query'], body, true)
		try {
			const head = await stream.next()
			if (head.end) {
				const whole = joined([head.body])
				yield* rowsOf<T>(whole.columns, whole.rows)
				return
			}
			let columns: string[] = []
			for (;;) {
				const event = await stream.next()
				stream.consumed(event.body.length)
				const part = joined([event.body])
				if (columns.length === 0) {
					columns = part.columns
				}
				yield* rowsOf<T>(columns, part.rows)
				if (event.end) {
					return
				}
			}
		} finally {
			stream.cancel()
		}
	}

	/**
	 * A table of the database, typed where it opens: its rows' inserts and
	 * upserts, and queries built without SQL text. It costs nothing until its
	 * first call; open each once, in the module that owns it.
	 *
	 *     const notes = db.table<Note>('notes', { types: { done: 'bool', created_at: 'time' } })
	 */
	table<S extends StandardSchemaV1>(
		name: string,
		options: TableOptions & { schema: S },
	): Table<StandardSchemaV1.InferOutput<S>>
	table<T = Row>(name: string, options?: TableOptions): Table<T>
	table(name: string, options?: TableOptions): Table<unknown> {
		return new Table(this, name, options)
	}

	/**
	 * Writes known before they run, written as one: all of them or none, in a
	 * shared commit, and what each did, in their order. A write is a statement,
	 * a job's add of a queue opened from the database, `queue.adding`, which
	 * commits with the rows and changed 1 job, or 0 when its id was taken, or
	 * an event's append of a stream opened from it, `audit.appending`, which
	 * reaches the stream before the batch returns.
	 *
	 *     await db.batch([sql`update notes set body = ${body} where id = ${id}`, indexing.adding({ noteId: id })])
	 */
	async batch(writes: readonly (Sql | Adding | Appending)[]): Promise<Done[]> {
		const parts = writes.map(each => {
			if (each instanceof Sql) {
				return { text: each.text, values: [...each.values] }
			}
			if (each instanceof Adding) {
				return addingIn(each, this)
			}
			if (each instanceof Appending) {
				return appendingIn(each, this)
			}
			throw new InvalidError(
				"a batch takes pieces of SQL, sql`…`, a queue's adding and a stream's appending",
			)
		})
		this.#refuseAround('a batch')
		const answered = await this.#link.run('write', async connection => {
			const handle = await this.handle(connection)
			const statements = []
			for (const part of parts) {
				statements.push(typeof part === 'function' ? await part(connection) : part)
			}
			return connection.session.call(methods['sql.batch'], SqlBatch.encode({ handle, statements }))
		})
		return (SqlBatched.decode(answered).done ?? []).map(doneOf)
	}

	/**
	 * Runs fn in a transaction that holds the writer, for writes that depend on
	 * what its reads found: returning commits, a throw rolls back. It runs
	 * once, five seconds at most, past which the server rolls it back; inside
	 * it, call nothing that waits on the world.
	 *
	 *     await db.tx(async tx => {
	 *       const left = await tx.scalar<number>`select stock from items where sku = ${sku}`
	 *       if (left < 1) throw new SoldOut()
	 *       await tx.exec`update items set stock = stock - 1 where sku = ${sku}`
	 *     })
	 */
	async tx<T>(fn: (tx: SqlTx) => T | Promise<T>): Promise<T> {
		this.#refuseAround('a transaction')
		const connection = await this.#link.connection()
		const handle = await this.handle(connection)
		const guests = await this.#openGuests(connection)
		const stream = await connection.session.open(
			methods['sql.tx'],
			SqlTxOpen.encode({ handle }),
			false,
		)
		await stream.next()
		const tx = new SqlTx(stream, this, connection, guests)
		const inside: Running = { database: this, ended: false }
		let value: T
		try {
			value = await running.run([...(running.getStore() ?? []), inside], () => fn(tx))
		} catch (err) {
			inside.ended = true
			await tx.end(false).catch(() => {})
			throw err
		}
		inside.ended = true
		await tx.end(true)
		return value
	}

	/**
	 * Opens on `connection` the buckets and queues kept in the file, before a
	 * transaction holds its writer: a first open writes the file, and would
	 * wait for the writer the transaction holds. One that fails is told when
	 * the transaction takes it in.
	 */
	async #openGuests(connection: Connection): Promise<Guests> {
		const guests: Guests = new Map()
		const kept = [...this.#guests.values()]
		const settled = await Promise.allSettled(
			kept.map(guest => handleOn(connection, guest.method, guest.open)),
		)
		settled.forEach((outcome, at) => {
			const open = kept[at]?.open
			if (open !== undefined) {
				guests.set(open, outcome.status === 'fulfilled' ? undefined : outcome.reason)
			}
		})
		return guests
	}

	async rows(statement: Sql, want: Want): Promise<Answered> {
		const { text, values, history } = statement
		const parts = await this.#answered(statement, methods['sql.query'], handle =>
			SqlQuery.encode({ handle, text, values: [...values], want, history }),
		)
		return joined(parts)
	}

	/** The parts of a statement's answer, all of them: a read may be asked again of another connection, a write not. */
	async #answered(
		statement: Sql,
		method: number,
		asked: (handle: number) => Uint8Array,
	): Promise<Uint8Array[]> {
		this.#refuseAround('a statement')
		const idempotence: Idempotence = mayWrite(statement.text) ? 'write' : 'read'
		return this.#link.run(idempotence, async connection => {
			const body = asked(await this.handle(connection))
			const { items, trailer } = await download(connection, method, body)
			return [...items, trailer]
		})
	}

	/** Runs a write once it is durable; writes from many callers share a commit, each failing alone. */
	async exec(...statement: Statement): Promise<Done> {
		this.#refuseAround('a write')
		const piece = statementOf(statement)
		const answered = await this.#link.run('write', async connection => {
			const handle = await this.handle(connection)
			const body = SqlStatement.encode({ handle, ...stampedOn(connection, piece) })
			return connection.session.call(methods['sql.exec'], body)
		})
		return doneOf(SqlDone.decode(answered))
	}
}

/** Opens a reader of `databases`, each a database of the store `link` reaches. */
export function openReader(
	link: Link,
	workers: Set<Worker>,
	databases: readonly Database[],
): DatabaseReader {
	const name = databases.map(database => database.name).join(', ')
	for (const database of databases) {
		if (reachOf(database)?.link !== link) {
			throw new InvalidError(
				`sql ${name}: a reader reads its own store's databases, and ${database.name} is another's`,
			)
		}
	}
	const open: Open = async connection =>
		SqlReader.encode({
			databases: await Promise.all(databases.map(each => each.handle(connection))),
		})
	const joined = new Database(link, workers, name, open, methods['sql.reader'])
	return new DatabaseReader(joined, databases)
}

/**
 * Several databases read by one statement, from `store.reader`: each by its
 * name as SQL's schema. It only reads: a write goes through a database of
 * its own.
 */
export class DatabaseReader {
	readonly #joined: Database
	readonly #databases: readonly Database[]

	/** Readers come from `store.reader`. */
	constructor(joined: Database, databases: readonly Database[]) {
		this.#joined = joined
		this.#databases = databases
	}

	/** What reads them, refused inside a transaction of one of them, whose writes it would not see. */
	#reads(): Database {
		for (const database of this.#databases) {
			reachOf(database)?.refuseAround('a read of several databases')
		}
		return this.#joined
	}

	/** Every row a statement gives, as a database's `all` reads them. */
	async all<T = Row>(...statement: Statement): Promise<T[]> {
		return this.#reads().all<T>(...statement)
	}

	/** The one row a statement gives, or undefined, as a database's `one` reads it. */
	async one<T = Row>(...statement: Statement): Promise<T | undefined> {
		return this.#reads().one<T>(...statement)
	}

	/** The one value of the one row a statement gives, as a database's `scalar` reads it. */
	async scalar<T = SqlValue>(...statement: Statement): Promise<T> {
		return this.#reads().scalar<T>(...statement)
	}

	/** What `all` gives, by its columns, as a database's `columns` reads them. */
	async columns<T = Row>(...statement: Statement): Promise<Columns<T>> {
		return this.#reads().columns<T>(...statement)
	}

	/** The columns a statement answers, its rows unread, as a database's `describe` says them. */
	async describe(...statement: Statement): Promise<Column[]> {
		return this.#reads().describe(...statement)
	}

	/** The rows a statement gives, one at a time, as a database's `each` walks them: five seconds at most. */
	async *each<T = Row>(...statement: Statement): AsyncGenerator<T> {
		yield* this.#reads().each<T>(...statement)
	}
}

/** The buckets and queues a transaction opened before it began, each with why its open failed, if it did. */
type Guests = Map<Open, unknown>

/**
 * A database's transaction, from `db.tx`: its reads see its writes, and a
 * call that fails leaves it as it was before the call. Its calls go one at a
 * time, in order.
 */
export class SqlTx implements Runner {
	readonly label: string
	readonly #stream: Stream
	readonly #database: Database
	readonly #connection: Connection
	readonly #guests: Guests
	readonly #via: Via
	#last: Promise<unknown> = Promise.resolve()

	/** Transactions come from `db.tx`. */
	constructor(stream: Stream, database: Database, connection: Connection, guests: Guests) {
		this.#stream = stream
		this.#database = database
		this.#connection = connection
		this.#guests = guests
		this.label = database.label
		const call: Via['call'] = async (openMethod, open, method, body) => {
			const handle = await handleOn(this.#connection, openMethod, open)
			return this.#nested(method, body(handle))
		}
		this.#via = { call, ask: (...asked) => askByCall(call, ...asked) }
	}

	/**
	 * A bucket or a queue opened from this database, inside the transaction:
	 * what it writes commits with the rows or not at all, and what it reads
	 * sees what the transaction wrote.
	 *
	 *     await db.tx(async tx => {
	 *       const order = await tx.table<Order>('orders').insert({ user_id, total })
	 *       await tx.with(emails).add({ order: order.id, to })
	 *     })
	 */
	with<T>(bucket: Bucket<T>): Bucket<T>
	with<T>(queue: Queue<T>): TxQueue<T>
	with<T>(channel: Channel<T>): TxChannel<T>
	with(files: Files): Files
	with(slot: Slot): TxSlot
	with(events: Events): TxEvents
	with(
		handle: Bucket<unknown> | Queue<unknown> | Channel<unknown> | Files | Slot | Events,
	): Bucket<unknown> | TxQueue<unknown> | TxChannel<unknown> | Files | TxSlot | TxEvents {
		const channel = channelParts(handle)
		if (channel !== undefined) {
			// a message published here is handed over once the transaction commits, at the writer
			return txChannel(channel.name, channel.branch, async body => {
				await this.#nested(methods['channels.publish'], body)
			})
		}
		const bucket = partsOf(handle)
		if (bucket?.values !== undefined && bucket.openMethod === 'kv.bucket.open') {
			this.#takes(bucket.home, bucket.open, `kv bucket ${bucket.name}`)
			const { link, name, open, values, under, home } = bucket
			return new Bucket(link, name, open, values, under, home, this.#via)
		}
		const queue = queueParts(handle)
		if (queue !== undefined) {
			this.#takes(queue.source.home, queue.source.open, `jobs queue ${queue.name}`)
			return queueVia(queue, this.#via)
		}
		const files = filesParts(handle)
		if (files !== undefined) {
			this.#takes(files.home, files.open, `files ${files.name}`)
			return files.inside(this.#via)
		}
		const slot = slotParts(handle)
		if (slot !== undefined) {
			this.#takes(slot.home, slot.open, `files ${slot.name}`)
			return slot.inside(this.#via)
		}
		const events = eventsParts(handle)
		if (events !== undefined) {
			this.#takes(events.home, events.open, `events ${events.stream}`)
			return new TxEvents(events, this.#via)
		}
		throw new InvalidError(
			`${this.label}: a transaction takes in a bucket, a queue, files, a slot or events opened from its database`,
		)
	}

	async all<T = Row>(...statement: Statement): Promise<T[]> {
		return all<T>(this, statementOf(statement))
	}

	async one<T = Row>(...statement: Statement): Promise<T | undefined> {
		return one<T>(this, statementOf(statement))
	}

	async scalar<T = SqlValue>(...statement: Statement): Promise<T> {
		return scalar<T>(this, statementOf(statement))
	}

	async exec(...statement: Statement): Promise<Done> {
		return this.#call(statementOf(statement), 'exec').then(answer => doneOf(answer.done ?? {}))
	}

	/** A table inside the transaction: its calls are the transaction's. */
	table<T = Row>(name: string, options?: TableOptions): Table<T> {
		return new Table<T>(this, name, options)
	}

	async rows(statement: Sql, want: Want): Promise<Answered> {
		const answer = await this.#call(statement, want)
		return {
			columns: [...(answer.rows?.columns ?? [])],
			rows: (answer.rows?.rows ?? []) as SqlValue[][],
		}
	}

	/**
	 * Sends the last call: commit, or roll back, and waits for the server's
	 * word. A commit that left and was not answered, its connection lost or
	 * its wait cancelled, may have committed: its outcome is unknown. One that
	 * never left, its signal aborted or its connection lost first, was rolled
	 * back by the server, and fails as it ended.
	 */
	async end(commit: boolean): Promise<void> {
		await this.#last.catch(() => {})
		if (this.#stream.cancelled) {
			// the signal's CANCEL leaves ahead of a commit sent now, and the server rolls back at it
			throw new CancelledError(
				`${this.label}: the transaction was cancelled before its commit left`,
			)
		}
		await this.#stream.send(SqlTxCall.encode({ commit }), true)
		try {
			await this.#stream.next()
		} catch (err) {
			if (commit && (err instanceof ConnectionLostError || err instanceof CancelledError)) {
				throw new OutcomeUnknownError(
					`${this.label}: the transaction's commit left with no answer; read what it wrote before running it again: ${err.message}`,
				)
			}
			throw err
		}
	}

	/**
	 * Refuses a handle kept elsewhere, whose writes would not commit with the
	 * rows, and one made after the transaction began, whose first open would
	 * wait for the writer the transaction holds.
	 */
	#takes(home: Home | undefined, open: Open, what: string): void {
		if (home !== this.#database) {
			const kept = home === undefined ? 'the store' : home.label
			throw new InvalidError(`${what}: kept in ${kept}, outside this transaction of ${this.label}`)
		}
		if (!this.#guests.has(open)) {
			throw new InvalidError(
				`${this.label}: ${what}: made after the transaction began; make it before db.tx, which opens it first`,
			)
		}
		const failed = this.#guests.get(open)
		if (failed !== undefined) {
			throw failed
		}
	}

	/** A call of kv or jobs in the transaction: its method and its request, and the method's answer. */
	async #nested(method: number, body: Uint8Array): Promise<Uint8Array> {
		const answer = await this.#send(SqlTxCall.encode({ want: 'call', method, body }))
		return answer.body ?? new Uint8Array(0)
	}

	#call(statement: Sql, want: Want | 'exec') {
		// rows past one answer come in several, from a server that knows parts: 0.11 or later
		const parts = want === 'all' && ofThisRelease(this.#connection)
		return this.#send(SqlTxCall.encode({ ...stampedOn(this.#connection, statement), want, parts }))
	}

	/** Sends a call and reads its answer, the rows of every part joined into one. */
	#send(body: Uint8Array) {
		const call = async () => {
			await this.#stream.send(body, false)
			const answer = await this.#answer()
			const rows = answer.rows?.rows
			for (let more = answer.more; more; ) {
				const part = await this.#answer()
				// a row at a time: a part of a hundred thousand rows is past what a spread passes
				for (const row of part.rows?.rows ?? []) rows?.push(row)
				more = part.more
			}
			return answer
		}
		const next = this.#last.catch(() => {}).then(call)
		this.#last = next
		return next
	}

	async #answer() {
		const event = await this.#stream.next()
		this.#stream.consumed(event.body.length)
		const answer = SqlTxAnswer.decode(event.body)
		if (answer.failure !== undefined) {
			throw errorOf(
				answer.failure.code ?? 'internal',
				answer.failure.message ?? '',
				answer.failure.what ?? {},
			)
		}
		return answer
	}
}
