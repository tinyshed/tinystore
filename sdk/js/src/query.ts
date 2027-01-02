// A table's queries, built from pieces into the SQL a person would write: the
// builder adds the ands, the parentheses, the placeholders and the quotes
// around names, and nothing else. It runs in this process; the server sees
// the text and the values, as it would a statement written by hand.

import { ConflictError, CorruptError, InvalidError, mistake } from './errors.ts'
import { type Page, paged } from './handles.ts'
import { Live } from './live.ts'
import { checkOptions, named } from './options.ts'
import { check, type StandardSchemaV1 } from './schema.ts'
import {
	type Condition,
	cellOf,
	checked,
	conditionOf,
	type Done,
	grouped,
	identOf,
	joinedWith,
	type Keeping,
	live,
	type Ordered,
	placeholders,
	type Row,
	type Runner,
	ruled,
	Sql,
	type SqlArg,
	type SqlValue,
	tracks,
	type Unit,
	walk,
} from './sql.ts'
import { type Duration, ms } from './time.ts'

/** The same table read and written by another runner. */
export const inside: unique symbol = Symbol('inside')

/** What reads and writes a table: its database, or a transaction of it. */
export const runnerOf: unique symbol = Symbol('runnerOf')

/** How a column SQLite keeps otherwise reads in JavaScript. */
export type ColumnType = 'bool' | 'time' | 'json' | 'bigint'

/**
 * A column that marks a row with when it was marked, by the store's clock,
 * and the unit it keeps that time in: `{ column: 'deleted_at', unit: 's' }`.
 * A column's name alone, or no unit, keeps milliseconds.
 */
export interface Mark {
	column: string
	unit?: Unit | undefined
}

const markNames = named<Mark>({ column: true, unit: true })

/**
 * Where a table's handle keeps the past versions of its rows, and how many:
 * `{ table: 'tasks_history', keep: 50, merge: '10m', by: 'updated_by' }`.
 */
export interface History {
	/**
	 * the table a migration made for them: every column of the table it is
	 * the history of, `changed_at`, an integer, and the primary key of that
	 * table with its version column last
	 */
	table: string
	/** the past versions kept of a row, the newest ones; every one when left out */
	keep?: number | undefined
	/**
	 * edits this soon after a row's newest past version add none of their
	 * own, so that a person who saves every few seconds leaves one version and
	 * not fifty: with `by`, only while the same one edits
	 */
	merge?: Duration | undefined
	/**
	 * the table's column that names who made a version: an update and an
	 * upsert must set it, since one that forgot would pass for the one before
	 */
	by?: string | undefined
}

const historyNames = named<History>({ table: true, keep: true, merge: true, by: true })

/** A past version of a row: the row as it was, its version with it, and when an edit replaced it. */
export interface Past<T> {
	row: T
	at: Date
}

export interface TableOptions {
	/** the columns SQLite keeps as 0 or 1, unix milliseconds, JSON text or an integer past 2^53 */
	types?: Record<string, ColumnType>
	/** a Standard Schema, zod's or valibot's, that checks each row read */
	schema?: StandardSchemaV1
	/**
	 * a nullable integer column that marks a row deleted with the store's
	 * time, in unix milliseconds or, with `{ column, unit: 's' }`, seconds:
	 * every query and write of the handle passes the marked rows by, unless
	 * `withDeleted` or `deletedOnly` asks for them, and `delete` marks rather
	 * than deletes
	 */
	deleted?: string | Mark
	/**
	 * an integer column, not null, default 0, that every update of the handle
	 * raises by one; an update or a delete with `ifVersion` writes only rows at
	 * the version it names
	 */
	version?: string
	/**
	 * a table beside this one that keeps each row as it was before an edit
	 * of the handle changed it, which `history` reads: an update, a delete
	 * that marks, a restore and an upsert's update keep the rows they change
	 * in the same write, both or neither, and a row deleted for good takes
	 * its history with it. It needs `version`. Once the table is opened so,
	 * SQL by hand, a batch, a mirror and a trigger of this store keep the rows
	 * they change too: a write that leaves the version as it was has it
	 * raised, and one that does not set `by` leaves it null where it may be
	 */
	history?: History
	/** a rule of who sees the table's rows makes it a `VisibleTable`: see `VisibleOptions` */
	visible?: undefined
}

const tableNames = named<TableOptions>({
	types: true,
	schema: true,
	version: true,
	visible: true,
	deleted: markNames,
	history: historyNames,
})

/** How a table opens some of whose rows only some may see. */
export interface VisibleOptions<W> extends Omit<TableOptions, 'visible'> {
	/**
	 * the rule of who sees which rows, a condition written for who asks: a
	 * piece of SQL, or equal values. Every query and write of `for(viewer)`
	 * keeps to it, and so does a join, an include and the history of that
	 * handle. It names the table's columns plainly, or by the table's own name,
	 * `pages.book`, where a subquery of its own needs it. One that gives
	 * nothing is InvalidError, and never every row: a rule that shows every
	 * row is `` sql`1` ``. SQL by hand is not rewritten
	 */
	visible: (who: W) => Condition
}

/**
 * A table some of whose rows only some may see, from `db.table` with the
 * `visible` option. It reads and writes nothing until it is told who asks:
 * its queries are `for(viewer)`'s, or `unscoped()`'s.
 *
 *     const pages = db.table<Page, Viewer>('pages', {
 *       deleted: 'deleted_at',
 *       visible: who => (who.editor ? sql`1` : sql`opens_at is null or opens_at <= ${Date.now()}`),
 *     })
 *     await pages.for(viewer).where({ book }).all()
 */
export interface VisibleTable<T, W> {
	readonly name: string
	/**
	 * The table as `who` sees it. A row they may not see is not there: no
	 * query finds or counts it, and an update, a delete, a restore, a purge
	 * and an upsert's update leave it as it is. An insert is not asked about:
	 * it changes no row that is there, and gives back the row it wrote, one
	 * `who` may not see among them. The rule is asked here, once, a time in it
	 * too: make a handle for each request.
	 */
	for(who: W): Table<T>
	/** The table with every row, whoever may see it: a job's, an export's, an administrator's. */
	unscoped(): Table<T>
}

/** An edit made from the version a program saw: every row the where names must be at it. */
export interface EditOptions {
	/** the version every row must be at, or nothing is written and the call fails ConflictError */
	ifVersion?: number
}

const editNames = named<EditOptions>({ ifVersion: true })

/** What an upsert does when the row's key is taken. */
export interface UpsertOptions<T> {
	/** the columns whose value, taken, makes the insert an update: the key */
	conflict: string | readonly string[]
	/** the columns the update sets from the row; none other changes */
	update: readonly (keyof T & string)[]
	/** the condition the row that holds the key must meet, its owner's, or it stays as it is */
	where?: Condition | undefined
}

const upsertNames = named<UpsertOptions<unknown>>({ conflict: true, update: true, where: true })

const listNames = named<{ limit: number; after: string }>({ limit: true, after: true })

// a restore and a purge take no options: an `ifVersion` they let pass would guard nothing
const noNames = named<Record<never, never>>({})

type Direction = 'asc' | 'desc'

/** Which rows a table with a deleted column shows: the live ones, unless a handle asks for the marked ones too, or alone. */
type Sees = 'live' | 'all' | 'deleted'

/** A condition of a query, and whether it may stand in an and without parentheses. */
interface Kept {
	piece: Sql
	bare: boolean
}

/** A table a query joins, with what its handle keeps its rows to, and on what. */
interface Join {
	kind: 'join' | 'left join'
	table: Parts
	on: Sql
}

interface Parts {
	table: string
	alias?: string | undefined
	select?: Sql | undefined
	joins: Join[]
	conditions: Kept[]
	groups: string[]
	having: Kept[]
	order: { piece: Sql; column?: string | undefined; direction: Direction }[]
	limit?: number | undefined
	offset?: number | undefined
	includes: Included[]
	/** the column that marks a deleted row, and which rows the query shows */
	deleted?: string | undefined
	sees: Sees
	/** the condition that shows the rows somebody may see, of a table with a rule asked for them */
	rule?: Kept | undefined
	/** why the query reads nothing: its table has a rule, and nobody said who asks */
	unasked?: string | undefined
}

/** A query whose rows each row of another holds as a list under a name. */
interface Included {
	name: string
	parts: Parts
	/** how the included rows read: their table's types and schema */
	source: Source
	/** the names of the columns its select gives, in their order */
	columns: string[]
}

/** How a table reads and writes: its runner, how its rows read, its version column, the unit its delete marks in, and its history. */
interface Source {
	runner: Runner
	types: Record<string, ColumnType>
	schema?: StandardSchemaV1 | undefined
	version?: string | undefined
	unit: Unit
	history?: Keeping | undefined
}

/**
 * A query on a table: a value, each call returning a new one, so that the
 * first stays as it was. `all`, `one`, `scalar`, `count`, `each` and `list`
 * read; `update` and `delete` write.
 *
 *     const urgent = await orders
 *       .where({ status: 'pending', deleted: false })
 *       .where(sql.or(sql`amount >= ${1000}`, { priority: 'high' }))
 *       .orderBy('created_at', 'desc')
 *       .limit(50)
 *       .all()
 */
export class Query<T = Row> {
	readonly #source: Source
	readonly #parts: Parts

	/** Queries come from `db.table`. */
	constructor(source: Source, parts: Parts) {
		this.#source = source
		this.#parts = parts
	}

	/**
	 * Adds a condition with and: equal values, `null` as is null and a list
	 * as in (…); a piece of SQL from `sql`; or text and the values of its ?s.
	 * `undefined` is InvalidError, never a filter left out.
	 */
	where(condition: Condition | string, ...values: unknown[]): Query<T> {
		return this.#with({ conditions: [...this.#parts.conditions, ...kept(condition, values)] })
	}

	/** The columns a row holds, as SQL text, and the shape of the row they make. */
	select<R = Row>(columns: string | Sql): Query<R> {
		const select = checked(typeof columns === 'string' ? new Sql(columns, []) : columns)
		return new Query<R>(this.#source, { ...this.#parts, select })
	}

	/**
	 * Gives each row the rows of another query as a list under `name`, from
	 * the same statement: the query names the row it belongs to in its
	 * `where`, by this table's alias, names its columns with `select`, and has
	 * a `limit`, which counts for each row. Every value comes back as it is
	 * kept, bytes and integers past 2^53 among them.
	 *
	 *     const latest = db.table<Post>('posts as p').select<{ id: string; title: string }>('p.id, p.title')
	 *       .where('p.author_id = u.id').orderBy('p.id', 'desc').limit(3)
	 *     const authors = await db.table<User>('users as u').include('posts', latest).all()
	 */
	include<N extends string, C>(name: N, query: Query<C>): Query<T & Record<N, C[]>> {
		const describe = `the included ${JSON.stringify(name)}`
		const parts = query.parts
		refuseUnasked(parts)
		if (parts.select === undefined) {
			throw new InvalidError(`${describe}: it names its columns with select('p.id, p.title')`)
		}
		if (parts.limit === undefined) {
			throw new InvalidError(`${describe}: it needs a limit, which counts for each row`)
		}
		if (parts.includes.length > 0) {
			throw new InvalidError(`${describe}: an included query includes nothing itself`)
		}
		const included = {
			name,
			parts,
			source: query.source,
			columns: namesOf(parts.select.text, describe),
		}
		const taken = this.#parts.includes.some(each => each.name === name)
		if (taken || name.length === 0) {
			throw new InvalidError(`${describe}: an included list has a name of its own`)
		}
		return new Query<T & Record<N, C[]>>(this.#source, {
			...this.#parts,
			includes: [...this.#parts.includes, included],
		})
	}

	/**
	 * Joins a table on a condition as SQL text or a piece of SQL: by its name,
	 * `'users as u'`, which reads every row of it, or by its handle,
	 * `pages.for(viewer)`, which reads the rows the handle shows. A table with
	 * a rule of who sees its rows is joined by its handle, and InvalidError
	 * by its name.
	 */
	join<C>(table: string | Query<C>, on: string | Sql): Query<T> {
		return this.#joined('join', table, on)
	}

	/** Joins a table whose columns may be null where no row of it meets the condition. */
	leftJoin<C>(table: string | Query<C>, on: string | Sql): Query<T> {
		return this.#joined('left join', table, on)
	}

	/** Groups the rows by columns, quoted as names. */
	groupBy(...columns: string[]): Query<T> {
		return this.#with({ groups: [...this.#parts.groups, ...columns.map(identOf)] })
	}

	/** A condition on the groups, as `where` takes one. */
	having(condition: Condition | string, ...values: unknown[]): Query<T> {
		return this.#with({ having: [...this.#parts.having, ...kept(condition, values)] })
	}

	/**
	 * Orders the rows by a column, quoted as a name, so that a sort a request
	 * chooses cannot be SQL, or by a piece of SQL: `` orderBy(sql`lower(title)`) ``.
	 */
	orderBy(column: string | Sql, direction: Direction = 'asc'): Query<T> {
		if (direction !== 'asc' && direction !== 'desc') {
			throw new InvalidError(`an order is asc or desc, not ${JSON.stringify(direction)}`)
		}
		const order =
			column instanceof Sql
				? { piece: checked(column), direction }
				: { piece: new Sql(identOf(column), []), column, direction }
		return this.#with({ order: [...this.#parts.order, order] })
	}

	limit(rows: number): Query<T> {
		return this.#with({ limit: whole(rows, 'a limit') })
	}

	offset(rows: number): Query<T> {
		return this.#with({ offset: whole(rows, 'an offset') })
	}

	/** The text and the values the query sends, to read or to log. */
	toSQL(): { text: string; values: SqlArg[] } {
		const rendered = render(this.#parts)
		return { text: rendered.text, values: [...rendered.values] }
	}

	/**
	 * The query inside another piece of SQL: a subquery, in parentheses.
	 * @internal
	 */
	embedded(): Sql {
		const rendered = render(this.#parts)
		return new Sql(`(${rendered.text})`, rendered.values)
	}

	async all(): Promise<T[]> {
		const answered = await this.#source.runner.rows(render(this.#parts), 'all')
		return this.#rows(answered.columns, answered.rows)
	}

	async one(): Promise<T | undefined> {
		const answered = await this.#source.runner.rows(render(this.#parts), 'one')
		return (await this.#rows(answered.columns, answered.rows))[0]
	}

	async scalar<V = SqlValue>(): Promise<V> {
		const answered = await this.#source.runner.rows(render(this.#parts), 'scalar')
		return answered.rows[0]?.[0] as V
	}

	/**
	 * The query as one whose answer can be asked about later, as `db.live`
	 * makes one: its rows read as this query's, and its `changes` tell them
	 * apart by the table's primary key, which the select names.
	 *
	 *     for await (const change of pages.where({ space }).live().changes()) send(change)
	 */
	live(): Live<T> {
		const link = this.#source.runner[live]?.()
		if (link === undefined) {
			throw this.refusal(
				'a live query of a transaction, which ends with it: make it of the database',
			)
		}
		const types = this.#source.types
		return new Live<T>(link, render(this.#parts), {
			rows: (columns, rows) => this.#rows(columns, rows),
			key: (columns, key) =>
				key.map((value, at) => {
					const column = columns[at] ?? ''
					const type = types[column]
					return type === undefined ? value : typedOf(value, type, column)
				}),
			table: this.#parts.table,
		})
	}

	/** Every row the conditions match, without the order and the limit. */
	async count(): Promise<number> {
		const counted = {
			...this.#parts,
			select: new Sql('count(*)', []),
			order: [],
			limit: undefined,
			offset: undefined,
			includes: [],
		}
		const statement =
			counted.groups.length === 0
				? render(counted)
				: new Sql(
						`select count(*) from (${render({ ...counted, select: new Sql('1', []) }).text})`,
						render(counted).values,
					)
		const answered = await this.#source.runner.rows(statement, 'scalar')
		return Number(answered.rows[0]?.[0] ?? 0)
	}

	/**
	 * The rows one at a time, as their parts arrive: for more than fits in
	 * memory. The server reads them from one snapshot of five seconds at
	 * most; ordered by columns by their names, a unique one last, as `list`
	 * is, it reads on past that after the last row it sent, and any other
	 * walk fails `limit` there. Inside a transaction it reads the rows `all`
	 * does.
	 */
	async *each(): AsyncGenerator<T> {
		const runner = this.#source.runner
		if (runner[walk] === undefined) {
			yield* await this.all()
			return
		}
		for await (const row of runner[walk]<Row>(render(this.#parts), walkOrder(this.#parts.order))) {
			yield (await this.#rows(Object.keys(row), [Object.values(row)]))[0]!
		}
	}

	/**
	 * A page after the last row of the one before, by the query's order. An
	 * order that ends in a unique column, `created_at` then `id`, never repeats
	 * or hides a row whatever is written between two pages; an order whose
	 * last column rows share still gives every row once, as long as none of
	 * those rows is written between the pages. `next` reads the next page, and
	 * only of this query; it is absent when no row follows the page.
	 *
	 *     const first = await orders.orderBy('created_at', 'desc').orderBy('id', 'desc').list({ limit: 50 })
	 *     const second = await orders.orderBy('created_at', 'desc').orderBy('id', 'desc').list({ limit: 50, after: first.next })
	 */
	async list(
		options: { limit?: number | undefined; after?: string | undefined } = {},
	): Promise<Page<T>> {
		checkOptions(`table ${this.#parts.table}: list`, options, listNames)
		const order = this.#parts.order
		if (order.length === 0 || order.some(each => each.column === undefined)) {
			throw new InvalidError(
				'a page is read by the query order, of columns by their names: orderBy(…) first',
			)
		}
		// A page reads its limit's rows after its cursor: the query's own limit or
		// offset would be dropped, and limit(100) page through every row.
		if (this.#parts.limit !== undefined || this.#parts.offset !== undefined) {
			throw new InvalidError(
				'list after a limit or an offset: list pages the rows itself and takes its own limit',
			)
		}
		const limit = whole(options.limit ?? 100, 'a page limit')
		const digest = digestOf(render(withoutRules(this.#parts)))
		// One row more than the page's: whether it shares the last row's order
		// says where the next page starts.
		let parts: Parts = { ...this.#parts, limit: limit > 0 ? limit + 1 : 0 }
		const after = options.after === undefined ? undefined : cursorOf(options.after, digest)
		if (after !== undefined) {
			parts = {
				...parts,
				conditions: [
					...parts.conditions,
					{ piece: keyset(order, after.values, after.given > 0), bare: true },
				],
				offset: after.given > 0 ? after.given : undefined,
			}
		}
		const answered = await this.#source.runner.rows(render(parts), 'all')
		const next = nextCursor(order, answered, limit, after)
		const rows = await this.#rows(answered.columns, answered.rows.slice(0, limit))
		return paged(rows, next === undefined ? undefined : cursorText(next, digest), 'RowPage')
	}

	/** SQLite's plan for the query, a line a step. */
	async explain(): Promise<string[]> {
		const rendered = render(this.#parts)
		const answered = await this.#source.runner.rows(
			new Sql(`explain query plan ${rendered.text}`, rendered.values),
			'all',
		)
		const detail = answered.columns.indexOf('detail')
		return answered.rows.map(row => String(row[detail] ?? ''))
	}

	/**
	 * Sets columns of the rows the conditions match, and says how many
	 * changed. A versioned table's version goes up by one; with `ifVersion`, the
	 * update writes every row only if each is at that version, and otherwise
	 * nothing, failing ConflictError.
	 *
	 *     await tasks.where({ id: 1 }).update({ title: 'from b' }, { ifVersion: seen.version })
	 */
	async update(
		values: { [K in keyof T]?: T[K] | Sql } & Record<string, unknown>,
		options: EditOptions = {},
	): Promise<Done> {
		checkOptions(`table ${this.#parts.table}: update`, options, editNames)
		this.#refuseEveryRow('an update')
		const names = Object.keys(values)
		if (names.length === 0) {
			throw new InvalidError('an update sets at least one column')
		}
		const sets: string[] = []
		const out: SqlArg[] = []
		for (const name of names) {
			if (name === this.#source.version) {
				throw this.refusal("the version column is the handle's to raise: set the others")
			}
			const value = values[name]
			if (value instanceof Sql) {
				const set = checked(value)
				sets.push(`${identOf(name)} = ${set.text}`)
				out.push(...set.values)
			} else {
				sets.push(`${identOf(name)} = ?`)
				out.push(fieldOf(value, name, this.#source.types))
			}
		}
		this.namesItsAuthor('an update', names)
		return this.#edit(sets, out, this.#parts.sees, options.ifVersion, { merges: true })
	}

	/**
	 * Deletes the rows the conditions match, and says how many it deleted. On
	 * a table with a deleted column it marks the live ones instead, with the
	 * store's time in the mark's unit, and raises a versioned table's
	 * version; `ifVersion` is update's.
	 */
	async delete(options: EditOptions = {}): Promise<Done> {
		checkOptions(`table ${this.#parts.table}: delete`, options, editNames)
		this.#refuseEveryRow('a delete')
		const deleted = this.#parts.deleted
		if (deleted === undefined) {
			if (options.ifVersion !== undefined) {
				throw this.refusal(
					"ifVersion on a delete is a mark's: open the table with a deleted column",
				)
			}
			return this.#deleteForGood()
		}
		const marking = { now: this.#source.unit, merges: false }
		return this.#edit([`${identOf(deleted)} = ?`], [], 'live', options.ifVersion, marking)
	}

	/** The query of every row, those the deleted column marks among them. */
	withDeleted(): Query<T> {
		return this.#seeing('all')
	}

	/** The query of the rows the deleted column marks, and of no other. */
	deletedOnly(): Query<T> {
		return this.#seeing('deleted')
	}

	/**
	 * Clears the mark of the marked rows the conditions match, whichever rows
	 * the handle shows, and says how many came back; a versioned table's
	 * version goes up by one.
	 */
	async restore(): Promise<Done>
	async restore(options?: object): Promise<Done> {
		checkOptions(`table ${this.#parts.table}: restore`, options, noNames)
		this.#refuseEveryRow('a restore')
		const deleted = this.#parts.deleted
		if (deleted === undefined) {
			throw this.refusal('a restore clears a mark: open the table with a deleted column')
		}
		return this.#edit([`${identOf(deleted)} = null`], [], 'deleted', undefined, {
			merges: false,
		})
	}

	/**
	 * Deletes for good the rows the conditions match of those the handle
	 * shows: the marked ones of `deletedOnly()`, or every one of
	 * `withDeleted()`. A handle that shows the live rows alone refuses it, so
	 * that nothing live is purged by a handle that forgot to ask.
	 *
	 *     await tasks.deletedOnly().where`deleted_at < ${monthAgo}`.purge()
	 */
	async purge(): Promise<Done>
	async purge(options?: object): Promise<Done> {
		checkOptions(`table ${this.#parts.table}: purge`, options, noNames)
		this.#refuseEveryRow('a purge')
		if (this.#parts.sees === 'live') {
			throw this.refusal(
				'a purge deletes for good, and only what deletedOnly() or withDeleted() shows: ask one first',
			)
		}
		return this.#deleteForGood()
	}

	/** Deletes the rows the conditions match, of those the handle shows, from the file, their history with them. */
	#deleteForGood(): Promise<Done> {
		const where = conditionsText([
			...this.#parts.conditions,
			...shown(this.#parts, this.#parts.sees),
		])
		const statement = new Sql(
			`delete from ${tableName(this.#parts)} where ${where.text}`,
			where.values,
		)
		return this.#source.runner.exec(this.keeping(statement, false))
	}

	/**
	 * `statement`, a write of the handle's, keeping the rows it changes when
	 * the handle has a history; `merges` is false for a delete and a restore,
	 * which name no one.
	 */
	protected keeping(statement: Sql, merges: boolean): Sql {
		const { history } = this.#source
		if (history === undefined) {
			return statement
		}
		const kept = merges ? history : { ...history, merge: undefined }
		return new Sql(statement.text, statement.values, statement.bare, statement.now, kept)
	}

	/** Refuses a write that leaves unsaid who makes it, on a handle whose history says who made each version. */
	protected namesItsAuthor(what: string, sets: readonly string[]): void {
		const by = this.#source.history?.by
		if (by !== undefined && !sets.includes(by)) {
			throw this.refusal(`${what} sets ${by}, who makes it: the history tells versions by it`)
		}
	}

	/** A row as the table's types and schema read it. */
	protected async read(row: Row): Promise<T> {
		return (await readAs(this.#source, row)) as T
	}

	protected get source(): Source {
		return this.#source
	}

	protected get parts(): Parts {
		return this.#parts
	}

	async #rows(columns: readonly string[], rows: readonly SqlValue[][]): Promise<T[]> {
		const includes = this.#parts.includes
		const out: T[] = []
		for (const values of rows) {
			const row: Row = {}
			const lists: Record<string, unknown[]> = {}
			for (const [at, column] of columns.entries()) {
				const included = includes.find(each => each.name === column)
				if (included === undefined) {
					row[column] = values[at] ?? null
				} else {
					lists[column] = await includedRows(included, values[at] ?? null)
				}
			}
			out.push({ ...((await this.read(row)) as object), ...lists } as T)
		}
		return out
	}

	#with(changed: Partial<Parts>): Query<T> {
		return new Query<T>(this.#source, { ...this.#parts, ...changed })
	}

	#seeing(sees: Sees): Query<T> {
		if (this.#parts.deleted === undefined) {
			throw this.refusal('only a table with a deleted column has marked rows to show')
		}
		return this.#with({ sees })
	}

	protected refusal(why: string): InvalidError {
		return refusalOf(this.#source.runner, this.#parts.table, why)
	}

	/**
	 * An update of the rows `sees` shows of those the conditions match, which
	 * `update`, a marking `delete` and `restore` are. A versioned table's
	 * version goes up by one; with `ifVersion`, one statement writes every row
	 * the conditions match or none, guarded by a read of a row at another
	 * version, and after one that wrote none, the same read in the same
	 * transaction tells a conflict from no row at all. With `now` the store's
	 * time in that unit goes first, the value of the first set's ?. `merges`
	 * is whether a history may take the edit into the one before it.
	 */
	async #edit(
		sets: string[],
		values: SqlArg[],
		sees: Sees,
		ifVersion: number | undefined,
		{ now, merges }: { now?: Unit; merges: boolean },
	): Promise<Done> {
		const version = this.#source.version === undefined ? undefined : identOf(this.#source.version)
		if (version !== undefined) {
			sets.push(`${version} = ${version} + 1`)
		}
		const table = tableName(this.#parts)
		const named = [...this.#parts.conditions, ...shown(this.#parts, sees)]
		const runner = this.#source.runner
		const updating = (conditions: readonly Kept[]): Sql => {
			const where = conditionsText(conditions)
			const text = `update ${table} set ${sets.join(', ')} where ${where.text}`
			return this.keeping(new Sql(text, [...values, ...where.values], false, now), merges)
		}
		if (ifVersion === undefined) {
			return runner.exec(updating(named))
		}
		if (version === undefined) {
			throw this.refusal("ifVersion is a versioned table's: open the table with a version column")
		}
		const at = (test: string): Kept => ({
			piece: new Sql(`${version} ${test} ?`, [whole(ifVersion, 'a version')]),
			bare: true,
		})
		const other = conditionsText([...named, at('is not')])
		const guard = {
			piece: new Sql(`not exists (select 1 from ${table} where ${other.text})`, other.values),
			bare: true,
		}
		const statement = updating([...named, at('='), guard])
		const why = new Sql(`select ${version} from ${table} where ${other.text} limit 1`, other.values)
		const edit = async (on: Runner): Promise<Done> => {
			const done = await on.exec(statement)
			if (done.changes > 0) {
				return done
			}
			const found = await on.rows(why, 'one')
			if (found.rows.length === 0) {
				return done
			}
			throw new ConflictError(
				`${runner.label}: table ${this.#parts.table}: the row is at version ${found.rows[0]![0]}, not ${ifVersion}`,
			)
		}
		return runner.tx === undefined ? edit(runner) : runner.tx(edit)
	}

	#joined<C>(kind: Join['kind'], table: string | Query<C>, on: string | Sql): Query<T> {
		const condition = checked(typeof on === 'string' ? new Sql(on, []) : on)
		const joined = typeof table === 'string' ? this.#named(table) : table.parts
		refuseUnasked(joined)
		if (joined.conditions.length > 0 || joined.joins.length > 0 || isShaped(joined)) {
			throw new InvalidError(
				`a join of ${joined.table} with a query's steps: say them in the query that joins it`,
			)
		}
		return this.#with({ joins: [...this.#parts.joins, { kind, table: joined, on: condition }] })
	}

	/** A table a join names: refused when a handle gave it a rule, which a name alone would read past. */
	#named(table: string): Parts {
		const { name, alias } = tableRef(table)
		if (this.#source.runner[ruled]?.has(knownAs(name))) {
			throw mistake(
				'sql/no-viewer',
				`a join of ${name} by its name, which would read the rows its rule hides`,
			)
		}
		return emptyParts(name, alias)
	}

	/** Refuses an update or a delete of every row, which SQL says plainly. */
	#refuseEveryRow(what: string): void {
		refuseUnasked(this.#parts)
		const conditions = this.#parts.conditions.filter(each => each.piece.text !== '1')
		if (conditions.length === 0) {
			throw mistake('sql/no-condition', `${what} without a condition`)
		}
		if (this.#parts.joins.length > 0) {
			throw new InvalidError(`${what} of a join: write it in SQL`)
		}
		// SQLite's update and delete take none of these: limit(10).delete()
		// would delete every row the conditions match.
		if (isShaped(this.#parts)) {
			throw new InvalidError(
				`${what} with a limit, offset, order, group, select or include: narrow it by conditions, or write it in SQL`,
			)
		}
	}
}

/**
 * A table: its queries, and its rows' inserts and upserts.
 *
 *     const notes = db.table<Note>('notes', { types: { done: 'bool', tags: 'json', created_at: 'time' } })
 *     const note = await notes.insert({ id: uuidv7(), author_id: userId, title: 'Buy milk', done: false, tags: [], created_at: new Date() })
 */
export class Table<T = Row> extends Query<T> {
	readonly name: string
	readonly #opened: Opened

	/** Tables come from `db.table` and `tx.table`. */
	constructor(runner: Runner, name: string, options: TableOptions = {}, rule: Rule = {}) {
		const ref = tableRef(name)
		const deleted = markOption(options.deleted, "a table's deleted option")
		const version = columnOf(options.version, 'version')
		const unit = deleted?.unit ?? 'ms'
		super(
			{
				runner,
				types: options.types ?? {},
				schema: options.schema,
				version,
				unit,
				history: historyOption(options.history, version, unit, {
					table: ref.name,
					refusal: why => refusalOf(runner, ref.name, why),
				}),
			},
			{ ...emptyParts(ref.name, ref.alias), deleted: deleted?.column, ...rule },
		)
		this.name = ref.name
		this.#opened = { name, options, rule }
		if (version !== undefined) {
			runner[tracks]?.({ table: ref.name, version, history: this.source.history })
		}
	}

	/**
	 * The table as `runner` reads and writes it, with everything it was opened with: a transaction takes it in so.
	 * @internal
	 */
	[inside](runner: Runner): Table<T> {
		const { name, options, rule } = this.#opened
		return new Table<T>(runner, name, options, rule)
	}

	/** @internal */
	get [runnerOf](): Runner {
		return this.source.runner
	}

	/**
	 * Inserts a row and gives it back as the file keeps it; a list of rows is
	 * one write, all of them or none. On a versioned table the row starts at
	 * version 0, whatever it gives for the column.
	 */
	insert(row: Partial<T>): Promise<T>
	insert(rows: readonly Partial<T>[]): Promise<T[]>
	async insert(given: Partial<T> | readonly Partial<T>[]): Promise<T | T[]> {
		refuseUnasked(this.parts)
		const rows = Array.isArray(given) ? (given as readonly Partial<T>[]) : [given as Partial<T>]
		if (rows.length === 0) {
			return []
		}
		const statement = insertOf(this.name, this.#started(rows), this.source.types)
		const answered = await this.source.runner.rows(
			new Sql(`${statement.text} returning *`, statement.values),
			'all',
		)
		const read = await this.#rowsOf(answered)
		return Array.isArray(given) ? read : read[0]!
	}

	/**
	 * Inserts a row, or, when its key is taken, sets the columns `update`
	 * names on the row that holds it, if that row meets `where`. It gives
	 * back the row as the file keeps it, or undefined when `where` kept it.
	 * A list of rows is one statement, all of them or none, and gives back
	 * the rows it wrote, without those whose key `where` kept. On a table
	 * with a deleted column the update clears a row's mark, since the row
	 * came back, and on a versioned one it raises the version.
	 */
	upsert(row: Partial<T>, options: UpsertOptions<T>): Promise<T | undefined>
	upsert(rows: readonly Partial<T>[], options: UpsertOptions<T>): Promise<T[]>
	async upsert(
		given: Partial<T> | readonly Partial<T>[],
		options: UpsertOptions<T>,
	): Promise<T | undefined | T[]> {
		refuseUnasked(this.parts)
		checkOptions(`table ${this.name}: upsert`, options, upsertNames)
		// checked before anything is read of them: a caller without types may leave either out
		if (options?.conflict === undefined || options.conflict.length === 0) {
			throw new InvalidError('an upsert names its conflict columns, the key')
		}
		if (!Array.isArray(options.update) || options.update.length === 0) {
			throw new InvalidError('an upsert names the columns its update sets')
		}
		const many = Array.isArray(given)
		const rows = many ? (given as readonly Partial<T>[]) : [given as Partial<T>]
		if (rows.length === 0) {
			return []
		}
		const conflict = (
			typeof options.conflict === 'string' ? [options.conflict] : [...options.conflict]
		).map(identOf)
		const insert = insertOf(this.name, this.#started(rows), this.source.types)
		const { deleted } = this.parts
		const { version } = this.source
		if (version !== undefined && options.update.includes(version as keyof T & string)) {
			throw this.refusal("the version column is the handle's to raise: update the others")
		}
		this.namesItsAuthor('an upsert', options.update)
		const named = options.update.map(name => `${identOf(name)} = excluded.${identOf(name)}`)
		if (deleted !== undefined) {
			named.push(`${identOf(deleted)} = null`)
		}
		if (version !== undefined) {
			named.push(`${identOf(version)} = ${identOf(version)} + 1`)
		}
		const sets = named.join(', ')
		let text = `${insert.text} on conflict (${conflict.join(', ')}) do update set ${sets}`
		const values = [...insert.values]
		// in an upsert's update, a column is the row's that holds the key
		const conditions = [
			...(options.where === undefined ? [] : [keptOf(options.where)]),
			...(this.parts.rule === undefined ? [] : [this.parts.rule]),
		]
		if (conditions.length > 0) {
			const where = conditionsText(conditions)
			text += ` where ${where.text}`
			values.push(...where.values)
		}
		const answered = await this.source.runner.rows(
			this.keeping(new Sql(`${text} returning *`, values), true),
			many ? 'all' : 'one',
		)
		const read = await this.#rowsOf(answered)
		return many ? read : read[0]
	}

	/**
	 * The past versions of the row under `key`, the newest first, from the
	 * table the `history` option names: each the row as it was, as `all`
	 * reads one, and when an edit replaced it. The key is the primary key's
	 * value, or the values of a key of several columns in its order,
	 * `history(7, 'a')`. The row as it is now is not among them, nor need it
	 * be there: a marked row's history reads on.
	 *
	 *     for (const { row, at } of await tasks.history(1)) console.log(at, row.title)
	 */
	async history(...key: SqlArg[]): Promise<Past<T>[]> {
		refuseUnasked(this.parts)
		const { runner, history } = this.source
		if (history === undefined) {
			throw this.refusal(
				"a history is a handle's that keeps one: open the table with the history option",
			)
		}
		const values = key.map(value => cellOf(value, "a row's key"))
		const named = await runner.rows(
			new Sql('select name from pragma_table_info(?) where pk > 0 order by pk', [this.name]),
			'all',
		)
		const columns = named.rows.map(([name]) => String(name))
		if (columns.length === 0) {
			throw this.refusal('a history needs a primary key, and the table has none')
		}
		if (columns.length !== values.length) {
			throw this.refusal(
				`its key is (${columns.join(', ')}), and history was given ${values.length} values`,
			)
		}
		const row = columns.map(column => `${wholeIdentOf(column)} = ?`).join(' and ')
		const past = pastSql(this.parts, history, new Sql(row, values, true))
		return this.#past(await runner.rows(past, 'all'))
	}

	/** The past versions a history's rows hold, each with when it was replaced. */
	async #past({ columns, rows }: Awaited<ReturnType<Runner['rows']>>): Promise<Past<T>[]> {
		if (rows.length === 0) {
			return []
		}
		const place = columns.indexOf(CHANGED_AT)
		if (place < 0) {
			throw this.refusal(`its history has no column ${CHANGED_AT}`)
		}
		const read = await this.#rowsOf({
			columns: columns.toSpliced(place, 1),
			rows: rows.map(row => row.toSpliced(place, 1)),
		})
		return read.map((row, nth) => ({
			row,
			at: this.#changedAt(rows[nth]![place] ?? null),
		}))
	}

	/** When a past version was replaced, as `changed_at` keeps it in the unit of the table's mark. */
	#changedAt(kept: SqlValue): Date {
		if (typeof kept !== 'number' && typeof kept !== 'bigint') {
			throw this.refusal(`a history's ${CHANGED_AT} that is no integer`)
		}
		return new Date(Number(kept) * (this.source.unit === 's' ? 1000 : 1))
	}

	/** The rows as an insert writes them: on a versioned table each at version 0, whatever it gave. */
	#started(rows: readonly Partial<T>[]): readonly Record<string, unknown>[] {
		const given = rows as readonly Record<string, unknown>[]
		const { version } = this.source
		if (version === undefined) {
			return given
		}
		return given.map(row => (Object.hasOwn(row, version) ? { ...row, [version]: 0 } : row))
	}

	/** The rows a write gave back, each as the table's types and schema read it. */
	async #rowsOf(answered: Awaited<ReturnType<Runner['rows']>>): Promise<T[]> {
		const read: T[] = []
		for (const values of answered.rows) {
			const row: Row = {}
			answered.columns.forEach((column, at) => {
				row[column] = values[at] ?? null
			})
			read.push(await this.read(row))
		}
		return read
	}
}

/** A rule as a table's parts hold it: asked for somebody, for nobody yet, or, on a table with none, neither. */
type Rule = Pick<Parts, 'rule' | 'unasked'>

/** What a table was opened with, which opens it again inside a transaction. */
interface Opened {
	name: string
	options: TableOptions
	rule: Rule
}

/** A table `db.table` and `tx.table` open: one that waits to be told who asks, when its options have a rule. */
export function openTable(
	runner: Runner,
	name: string,
	options: TableOptions | VisibleOptions<unknown> = {},
): Table<unknown> {
	checkOptions(`${runner.label}: table ${name}`, options, tableNames)
	return options.visible === undefined
		? new Table(runner, name, options)
		: new RuledTable(runner, name, options)
}

/**
 * A table with a rule of who sees its rows, as JavaScript holds it: a table
 * whose every call is refused, so that a program without types is told what
 * one with them does not compile.
 */
class RuledTable<T, W> extends Table<T> implements VisibleTable<T, W> {
	readonly #reference: string
	readonly #options: VisibleOptions<W>

	constructor(runner: Runner, name: string, options: VisibleOptions<W>) {
		const { name: table } = tableRef(name)
		if (typeof options.visible !== 'function') {
			throw refusalOf(runner, table, 'the visible option is a function of who asks')
		}
		super(runner, name, unruled(options), {
			unasked: `${runner.label}: table ${table}: it is read for somebody, and nobody was named`,
		})
		this.#reference = name
		this.#options = options
		runner[ruled]?.add(knownAs(table))
	}

	for(who: W): Table<T> {
		const given = this.#options.visible(who)
		if (isNothing(given)) {
			throw this.refusal(
				'its rule of who sees its rows: it gave no SQL: a rule that shows every row is sql`1`',
			)
		}
		const rule = keptOf(given)
		return new Table<T>(this.source.runner, this.#reference, unruled(this.#options), { rule })
	}

	unscoped(): Table<T> {
		return new Table<T>(this.source.runner, this.#reference, unruled(this.#options))
	}

	override [inside](runner: Runner): RuledTable<T, W> {
		return new RuledTable<T, W>(runner, this.#reference, this.#options)
	}
}

function unruled<W>({ visible: _, ...options }: VisibleOptions<W>): TableOptions {
	return options
}

/** Whether a rule gave no condition: nothing at all, a promise of one, no column or an empty text. */
function isNothing(given: Condition | undefined | null): boolean {
	if (given instanceof Sql) {
		return given.text.trim().length === 0
	}
	return typeof given !== 'object' || given === null || Object.keys(given).length === 0
}

/** Refuses a query of a table with a rule that nobody said who reads. */
function refuseUnasked(parts: Parts): void {
	if (parts.unasked !== undefined) {
		throw mistake('sql/no-viewer', parts.unasked)
	}
}

/** The query as it reads without its rules, which whom it is read for and when change and its cursors do not. */
function withoutRules(parts: Parts): Parts {
	return {
		...parts,
		rule: undefined,
		joins: parts.joins.map(join => ({ ...join, table: { ...join.table, rule: undefined } })),
		includes: parts.includes.map(each => ({ ...each, parts: withoutRules(each.parts) })),
	}
}

/** Whether the query has what an update or a delete of SQLite's takes none of. */
function isShaped(parts: Parts): boolean {
	return (
		parts.limit !== undefined ||
		parts.offset !== undefined ||
		parts.order.length > 0 ||
		parts.groups.length > 0 ||
		parts.having.length > 0 ||
		parts.select !== undefined ||
		parts.includes.length > 0
	)
}

/**
 * The past versions of `row`, the newest first. A table's rule is asked
 * twice, of the row as it is now and of each version as it was: a page opened
 * today shows nothing of what it said while it was closed, and one closed
 * today nothing at all.
 */
function pastSql(parts: Parts, history: Keeping, row: Sql): Sql {
	const [past, version] = [wholeIdentOf(history.history), wholeIdentOf(history.version)]
	if (parts.rule === undefined) {
		return new Sql(`select * from ${past} where ${row.text} order by ${version} desc`, row.values)
	}
	const seen = conditionsText([{ piece: row, bare: true }, parts.rule])
	return new Sql(
		`select * from ${past} as ${identOf(ownName(parts.table))} where ${seen.text} and exists (select 1 from ${tableName(parts)} where ${seen.text}) order by ${version} desc`,
		[...seen.values, ...seen.values],
	)
}

/** The history's own column: when its row was replaced. */
const CHANGED_AT = 'changed_at'

/** A refusal of a table's handle, which names the database and the table. */
function refusalOf(runner: Runner, table: string, why: string): InvalidError {
	return new InvalidError(`${runner.label}: table ${table}: ${why}`)
}

/** What the handle's edits keep, from the table's history option: refused on a table that counts no versions. */
function historyOption(
	given: History | undefined,
	version: string | undefined,
	unit: Unit,
	{ table, refusal }: { table: string; refusal: (why: string) => InvalidError },
): Keeping | undefined {
	if (given === undefined) {
		return undefined
	}
	if (typeof given.table !== 'string' || given.table.length === 0) {
		throw refusal("a history names its table: { table: 'tasks_history' }")
	}
	const { keep, merge } = given
	if (keep !== undefined && !(Number.isSafeInteger(keep) && keep > 0)) {
		throw refusal(`a history keeps 1 version at least, a whole number of them, not ${keep}`)
	}
	if (version === undefined) {
		throw refusal("a history keeps a row's versions: open the table with a version column")
	}
	return {
		table,
		history: given.table,
		version,
		keep,
		merge: merge === undefined ? undefined : ms(merge),
		by: columnOf(given.by, 'history.by'),
		unit,
	}
}

function emptyParts(table: string, alias?: string): Parts {
	return {
		table,
		alias,
		joins: [],
		conditions: [],
		groups: [],
		having: [],
		order: [],
		includes: [],
		sees: 'live',
	}
}

/** A column a table's option names, checked where the table opens. */
function columnOf(column: string | undefined, option: string): string | undefined {
	if (column !== undefined && (typeof column !== 'string' || column.length === 0)) {
		throw new InvalidError(`a table's ${option} option is a column's name`)
	}
	return column
}

/**
 * A mark's column and its unit, from a column's name or a `Mark`: an empty
 * column, or a unit other than `s` and `ms`, is InvalidError.
 */
export function markOption(
	given: string | Mark | undefined,
	what: string,
): { column: string; unit: Unit } | undefined {
	if (given === undefined) {
		return undefined
	}
	const { column, unit = 'ms' } = typeof given === 'string' ? { column: given } : given
	if (typeof column !== 'string' || column.length === 0) {
		throw new InvalidError(`${what} is a column's name, or { column, unit }`)
	}
	if (unit !== 's' && unit !== 'ms') {
		throw new InvalidError(`${what}: a unit ${JSON.stringify(unit)}: a mark's time is 's' or 'ms'`)
	}
	return { column, unit }
}

/**
 * What a handle keeps its table's rows to, beside a query's own conditions,
 * where the table has its own name: the mark `sees` asks for, and the rule of
 * who sees them.
 */
function shown(parts: Parts, sees: Sees): Kept[] {
	return [markOf(parts, sees), parts.rule].filter(each => each !== undefined)
}

/**
 * The condition that shows the rows `sees` asks for of a table with a
 * deleted column, its column named by `owner`, a read's alias; none on a
 * table without one, or for every row.
 */
function markOf(parts: Parts, sees: Sees, owner?: string): Kept | undefined {
	if (parts.deleted === undefined || sees === 'all') {
		return undefined
	}
	const column = identOf(owner === undefined ? parts.deleted : `${owner}.${parts.deleted}`)
	return {
		piece: new Sql(`${column} ${sees === 'live' ? 'is null' : 'is not null'}`, []),
		bare: true,
	}
}

/** A row as a table's types and schema read it. */
async function readAs(source: Source, row: Row): Promise<unknown> {
	const typed: Record<string, unknown> = { ...row }
	for (const [column, type] of Object.entries(source.types)) {
		if (column in typed) {
			typed[column] = typedOf(typed[column] as SqlValue, type, column)
		}
	}
	if (source.schema === undefined) {
		return typed
	}
	const checked = await check(source.schema, typed)
	if ('issues' in checked) {
		throw new InvalidError(`a row does not meet the table's schema: ${checked.issues}`)
	}
	return checked.value
}

/** The rows a row's included query gave, read as that query's table reads them. */
async function includedRows(included: Included, kept: SqlValue): Promise<unknown[]> {
	if (kept === null) {
		return []
	}
	if (typeof kept !== 'string') {
		throw new CorruptError(`the included ${JSON.stringify(included.name)} came back as no text`)
	}
	const rows: unknown[] = []
	for (const values of literalRows(kept)) {
		const row: Row = {}
		included.columns.forEach((column, at) => {
			row[column] = values[at] ?? null
		})
		rows.push(await readAs(included.source, row))
	}
	return rows
}

/**
 * The names of the columns a select's text gives, in their order: a column's
 * own name, or what follows its `as`. An expression without a name is
 * refused, since its rows could not be given their fields.
 */
export function namesOf(select: string, describe: string): string[] {
	const name = `("(?:[^"]|"")+"|[A-Za-z_][\\w$]*)`
	const aliased = new RegExp(`\\s+as\\s+${name}\\s*$`, 'i')
	const column = new RegExp(`^(?:${name}\\.)?${name}$`)
	const bare = (quoted: string) =>
		quoted.startsWith('"') ? quoted.slice(1, -1).replaceAll('""', '"') : quoted
	const names: string[] = []
	for (const item of itemsOf(select)) {
		const found = aliased.exec(item)?.[1] ?? column.exec(item)?.[2]
		if (found === undefined) {
			throw new InvalidError(
				`${describe}: the column ${JSON.stringify(item)} needs a name: write it as … as name`,
			)
		}
		if (names.includes(bare(found))) {
			throw new InvalidError(`${describe}: two columns named ${bare(found)}`)
		}
		names.push(bare(found))
	}
	return names
}

/** A select's items: its text cut at the commas outside quotes and parentheses. */
function itemsOf(select: string): string[] {
	const items: string[] = []
	let [depth, from, at] = [0, 0, 0]
	while (at < select.length) {
		const c = select[at] as string
		if (c === "'" || c === '"' || c === '`') {
			at = select.indexOf(c, at + 1)
			if (at < 0) {
				break
			}
		} else if (c === '(') {
			depth++
		} else if (c === ')') {
			depth--
		} else if (c === ',' && depth === 0) {
			items.push(select.slice(from, at).trim())
			from = at + 1
		}
		at++
	}
	items.push(select.slice(from).trim())
	return items
}

/**
 * An included query as one value of its row: its rows as SQL literals,
 * `(1,'a'),(2,NULL)`, in the query's order. SQLite's quote() writes an
 * integer, a float, a text and bytes so that each reads back as it is kept,
 * where JSON would lose bytes and the last digits of a float.
 */
function includedText(included: Included): Sql {
	const child = included.parts
	const order = child.order.map((each, at) => ({ ...each, alias: `"$o${at + 1}"` }))
	const select = child.select as Sql
	const inner = render({
		...child,
		select: new Sql(
			[select.text, ...order.map(each => `${each.piece.text} as ${each.alias}`)].join(', '),
			[...select.values, ...order.flatMap(each => each.piece.values)],
		),
	})
	const row = included.columns.map(literalOf).join(" || ',' || ")
	const ordered =
		order.length === 0
			? ''
			: ` order by ${order.map(each => `${each.alias} ${each.direction}`).join(', ')}`
	return new Sql(
		`(select group_concat('(' || ${row} || ')', ','${ordered}) from (${inner.text}))`,
		inner.values,
	)
}

/** A name quoted as one, a point in it its own: as SQLite gave it, or as the server reads a history's names. */
function wholeIdentOf(name: string): string {
	return `"${name.replaceAll('"', '""')}"`
}

/** A column as an SQL literal that keeps it whole: quote() cuts a text at a zero byte, so such a text goes as its bytes. */
function literalOf(column: string): string {
	const c = wholeIdentOf(column)
	return `case when typeof(${c}) = 'text' and instr(cast(${c} as blob), x'00') > 0 then 'T' || quote(cast(${c} as blob)) else quote(${c}) end`
}

/** The rows an included query gave, read from their literals: `(1,'it''s',NULL),(2,X'00ff',1.5)`. */
export function literalRows(text: string): SqlValue[][] {
	const reader = new Literals(text)
	const rows: SqlValue[][] = []
	while (!reader.done) {
		reader.expect('(')
		const row = [reader.literal()]
		while (reader.next === ',') {
			reader.expect(',')
			row.push(reader.literal())
		}
		reader.expect(')')
		rows.push(row)
		if (!reader.done) {
			reader.expect(',')
		}
	}
	return rows
}

/** A reader of SQL literals as SQLite's quote() writes them. */
class Literals {
	readonly #text: string
	#at = 0

	constructor(text: string) {
		this.#text = text
	}

	get done(): boolean {
		return this.#at >= this.#text.length
	}

	get next(): string | undefined {
		return this.#text[this.#at]
	}

	expect(wanted: string): void {
		if (this.next !== wanted) {
			throw this.#broken()
		}
		this.#at++
	}

	literal(): SqlValue {
		switch (this.next) {
			case "'":
				return this.#quoted()
			case 'X':
				return this.#hex()
			case 'T':
				this.#at++
				return new TextDecoder().decode(this.#hex())
		}
		if (this.#text.startsWith('NULL', this.#at)) {
			this.#at += 4
			return null
		}
		return this.#number()
	}

	/** A text in single quotes, a quote inside it doubled. */
	#quoted(): string {
		let value = ''
		for (this.#at++; ; this.#at++) {
			const end = this.#text.indexOf("'", this.#at)
			if (end < 0) {
				throw this.#broken()
			}
			value += this.#text.slice(this.#at, end)
			this.#at = end + 1
			if (this.next !== "'") {
				return value
			}
			value += "'"
		}
	}

	/** Bytes as `X'00ff'`. */
	#hex(): Uint8Array {
		const end = this.#text.indexOf("'", this.#at + 2)
		const digits = this.#text.slice(this.#at + 2, Math.max(end, 0))
		if (
			!this.#text.startsWith("X'", this.#at) ||
			end < 0 ||
			!/^(?:[0-9A-Fa-f]{2})*$/.test(digits)
		) {
			throw this.#broken()
		}
		this.#at = end + 1
		return new Uint8Array(Buffer.from(digits, 'hex'))
	}

	/** An integer, a bigint past 2^53, or a float, which quote() writes with a point or an exponent. */
	#number(): number | bigint {
		let end = this.#at
		while (end < this.#text.length && this.#text[end] !== ',' && this.#text[end] !== ')') {
			end++
		}
		const word = this.#text.slice(this.#at, end)
		if (/^-?\d+$/.test(word)) {
			this.#at = end
			const whole = BigInt(word)
			return whole >= Number.MIN_SAFE_INTEGER && whole <= Number.MAX_SAFE_INTEGER
				? Number(whole)
				: whole
		}
		if (word.length === 0 || Number.isNaN(Number(word))) {
			throw this.#broken()
		}
		this.#at = end
		return Number(word)
	}

	#broken(): CorruptError {
		const shown = this.#text.slice(this.#at, this.#at + 20)
		return new CorruptError(`included rows that do not read at ${this.#at}: ${shown}`)
	}
}

/** `'orders'` or `'orders as o'`, quoted as names. */
function tableRef(text: string): { name: string; alias?: string | undefined; text: string } {
	const matched =
		/^\s*([A-Za-z_][\w$]*(?:\.[A-Za-z_][\w$]*)?)(?:\s+(?:as\s+)?([A-Za-z_][\w$]*))?\s*$/i.exec(text)
	if (matched === null) {
		throw new InvalidError(
			`the table ${JSON.stringify(text)}: a table is its name, and an alias after as`,
		)
	}
	const [, name, alias] = matched
	return {
		name: name!,
		alias,
		text: alias === undefined ? identOf(name!) : `${identOf(name!)} as ${identOf(alias)}`,
	}
}

/** A table's name without the schema before it. */
function ownName(table: string): string {
	return table.split('.').pop()!
}

/** A table's name as SQLite finds it: whatever its case, `main.` before it or not. */
function knownAs(table: string): string {
	return ownName(table).toLowerCase()
}

function tableName(parts: Parts): string {
	return identOf(parts.table)
}

/** A condition `where` takes, as the pieces an and joins. */
function kept(condition: Condition | string, values: unknown[]): Kept[] {
	if (typeof condition === 'string') {
		const counted = placeholders(condition)
		if (counted.positional !== values.length || counted.named.length > 0 || counted.numbered) {
			throw mistake(
				'sql/placeholders',
				`${counted.positional} placeholders and ${values.length} values: each ? takes one value`,
			)
		}
		const piece = new Sql(
			condition,
			values.map((value, at) => cellOf(value, `value ${at + 1}`)),
		)
		return [{ piece: checked(piece), bare: false }]
	}
	if (values.length > 0) {
		throw new InvalidError('a condition that is not text carries its values: pass it alone')
	}
	if (condition instanceof Sql) {
		return [keptOf(condition)]
	}
	return Object.keys(condition)
		.sort()
		.map(name => ({ piece: conditionOf({ [name]: condition[name] }), bare: true }))
}

/** A condition as one piece an and joins. */
function keptOf(condition: Condition): Kept {
	const piece = checked(conditionOf(condition))
	return { piece, bare: piece.bare || grouped(piece.text) }
}

function conditionsText(conditions: readonly Kept[]): Sql {
	return joinedWith(
		conditions.map(each =>
			each.bare ? new Sql(each.piece.text, each.piece.values, true) : each.piece,
		),
		'and',
	)
}

/** The name a query's own table goes by in a read. */
function readName(parts: Parts): string {
	return parts.alias ?? (parts.rule === undefined ? parts.table : ownName(parts.table))
}

/**
 * A table as a read names it after `from` or `join`: its name, or, when its
 * rows are kept to `conditions`, a query of those rows under that name. There
 * the conditions read as they do alone, whatever the query around joins, and
 * a left join gives a row it hides as it gives one that is not there. SQLite
 * reads such a query as part of the one around it, by the same indexes.
 *
 *     (select * from "pages" where "deleted_at" is null and (opens_at is null or opens_at <= ?)) as "p"
 */
function sourceOf(parts: Parts, conditions: readonly Kept[]): Sql {
	const name = tableName(parts)
	if (conditions.length === 0) {
		return new Sql(parts.alias === undefined ? name : `${name} as ${identOf(parts.alias)}`, [])
	}
	const where = conditionsText(conditions)
	const named = identOf(parts.alias ?? ownName(parts.table))
	return new Sql(`(select * from ${name} where ${where.text}) as ${named}`, where.values)
}

/** The query as one statement. */
function render(parts: Parts): Sql {
	refuseUnasked(parts)
	const values: SqlArg[] = []
	let columns = '*'
	if (parts.select !== undefined) {
		columns = parts.select.text
		values.push(...parts.select.values)
	} else if (parts.joins.length > 0 || parts.includes.length > 0) {
		columns = `${identOf(readName(parts))}.*`
	}
	for (const included of parts.includes) {
		const list = includedText(included)
		columns += `, ${list.text} as ${identOf(included.name)}`
		values.push(...list.values)
	}
	// a join's columns of the same name would make the bare column ambiguous
	const owner = parts.alias !== undefined || parts.joins.length > 0 ? readName(parts) : undefined
	const rule = parts.rule === undefined ? [] : [parts.rule]
	const from = sourceOf(parts, owner === undefined ? [] : rule)
	let text = `select ${columns} from ${from.text}`
	values.push(...from.values)
	for (const { kind, table, on } of parts.joins) {
		const source = sourceOf(table, shown(table, table.sees))
		text += ` ${kind} ${source.text} on ${on.text}`
		values.push(...source.values, ...on.values)
	}
	const mark = markOf(parts, parts.sees, owner)
	const conditions = [
		...parts.conditions,
		...(mark === undefined ? [] : [mark]),
		...(owner === undefined ? rule : []),
	]
	if (conditions.length > 0) {
		const where = conditionsText(conditions)
		text += ` where ${where.text}`
		values.push(...where.values)
	}
	if (parts.groups.length > 0) {
		text += ` group by ${parts.groups.join(', ')}`
	}
	if (parts.having.length > 0) {
		const having = conditionsText(parts.having)
		text += ` having ${having.text}`
		values.push(...having.values)
	}
	if (parts.order.length > 0) {
		text += ` order by ${parts.order.map(each => `${each.piece.text} ${each.direction}`).join(', ')}`
		values.push(...parts.order.flatMap(each => each.piece.values))
	}
	if (parts.limit !== undefined) {
		text += ' limit cast(? as integer)'
		values.push(parts.limit)
	}
	if (parts.offset !== undefined) {
		text += `${parts.limit === undefined ? ' limit -1' : ''} offset cast(? as integer)`
		values.push(parts.offset)
	}
	return new Sql(text, values)
}

/**
 * The columns a walk's rows are ordered by, as its rows name them, when each
 * is a column by its name: the server reads on past one snapshot by them, as
 * `list` pages by them.
 */
function walkOrder(order: Parts['order']): Ordered[] | undefined {
	if (order.length === 0 || order.some(each => each.column === undefined)) {
		return undefined
	}
	return order.map(each => ({
		column: each.column!.split('.').pop()!,
		descending: each.direction === 'desc',
	}))
}

/**
 * Where a page ends: its last row's order values. When the row after it
 * shares them, an order that ends in no unique column, `given` counts the
 * rows of those values the pages gave so far, and the next page reads from
 * the first of them and skips as many; otherwise it is 0, and the next page
 * reads the rows past those values.
 *
 *     order by views, pages of 2      views  1 1 | 1 2 | 2 3
 *     the first page's cursor         values [1], given 2: a third row of 1 follows
 *     the second page's cursor        values [2], given 1: a second row of 2 follows
 */
interface Cursor {
	values: SqlValue[]
	given: number
}

/**
 * The cursor of the page after a page's rows, which the statement read one
 * more of than the page holds: none when no row follows the page.
 */
function nextCursor(
	order: Parts['order'],
	answered: { columns: string[]; rows: SqlValue[][] },
	limit: number,
	after: Cursor | undefined,
): Cursor | undefined {
	const columns =
		answered.rows.length === 0 ? [] : order.map(each => placeOf(each.column!, answered.columns))
	if (limit === 0 || answered.rows.length <= limit) {
		return undefined
	}
	const valuesOf = (row: number) => columns.map(at => answered.rows[row]![at] ?? null)
	const tie = (a: number, b: number) => sameValues(valuesOf(a), valuesOf(b))
	const last = limit - 1
	const values = valuesOf(last)
	if (!tie(last, limit)) {
		return { values, given: 0 }
	}
	let run = 1
	while (run < limit && tie(last - run, last)) {
		run++
	}
	// A page that begins and ends among the rows its cursor's values name adds to what was given of them.
	const before =
		after !== undefined && run === limit && sameValues(after.values, values) ? after.given : 0
	return { values, given: before + run }
}

/** Where an order's column stands in a page's rows. */
function placeOf(column: string, columns: readonly string[]): number {
	const at = columns.indexOf(column.split('.').pop()!)
	if (at < 0) {
		throw new InvalidError(`the page is ordered by ${column}, which its rows lack: select it`)
	}
	return at
}

function sameValues(a: readonly SqlValue[], b: readonly SqlValue[]): boolean {
	return a.length === b.length && a.every((value, at) => sameValue(value, b[at]!))
}

/**
 * Whether SQLite orders two values as one: an integer and the real that is
 * exactly it are, as `1 is 1.0`, and a bigint and the number of its value.
 */
function sameValue(a: SqlValue, b: SqlValue): boolean {
	if (a instanceof Uint8Array && b instanceof Uint8Array) {
		return Buffer.from(a).equals(b)
	}
	const numeric = (value: SqlValue) => typeof value === 'number' || typeof value === 'bigint'
	// biome-ignore lint/suspicious/noDoubleEquals: == alone compares a bigint with a number by value
	return numeric(a) && numeric(b) ? a == b : a === b
}

/**
 * The condition that starts a page after a row's order values, or `at` them,
 * the rows that share them too. SQLite orders a null before every value,
 * first in ascending order and last in descending, and a comparison with a
 * null is never true: equal is `is`, and past a null is every value ascending
 * and nothing descending.
 *
 *     after   ("views" > ? or ("views" is ? and "id" > ?))
 *     at      ("views" > ? or ("views" is ? and "id" > ?) or ("views" is ? and "id" is ?))
 */
function keyset(order: Parts['order'], after: readonly SqlValue[], at = false): Sql {
	const alternatives: string[] = []
	const values: SqlArg[] = []
	order.forEach((each, place) => {
		const column = each.piece.text
		const value = after[place] ?? null
		if (value === null && each.direction === 'desc') {
			return
		}
		const equal = order.slice(0, place).map(earlier => `${earlier.piece.text} is ?`)
		values.push(...after.slice(0, place))
		let past = `${column} is not null`
		if (value !== null) {
			past = each.direction === 'asc' ? `${column} > ?` : `(${column} < ? or ${column} is null)`
			values.push(value)
		}
		alternatives.push(equal.length === 0 ? past : `(${[...equal, past].join(' and ')})`)
	})
	if (at) {
		const equal = order.map(each => `${each.piece.text} is ?`)
		alternatives.push(equal.length === 1 ? equal[0]! : `(${equal.join(' and ')})`)
		values.push(...order.map((_, place) => after[place] ?? null))
	}
	return new Sql(alternatives.length === 0 ? '0' : `(${alternatives.join(' or ')})`, values)
}

/** A short digest of a query, which a cursor carries so that another query refuses it. */
function digestOf(statement: Sql): string {
	let hash = 0x811c9dc5
	const text = `${statement.text}\u0000${JSON.stringify(statement.values, (_, v) => (typeof v === 'bigint' ? `${v}n` : v))}`
	for (let at = 0; at < text.length; at++) {
		hash ^= text.charCodeAt(at)
		hash = Math.imul(hash, 0x01000193) >>> 0
	}
	return hash.toString(36)
}

/**
 * A cursor as a page's `next` carries it: the query's digest `q`, the order
 * values `v`, a bigint and an infinity JSON has no number for as their text,
 * and, when rows share them, how many were given, `g`.
 */
function cursorText(cursor: Cursor, digest: string): string {
	const read = { q: digest, v: cursor.values, ...(cursor.given > 0 ? { g: cursor.given } : {}) }
	const json = JSON.stringify(read, (_, v) => {
		if (typeof v === 'bigint') {
			return { n: String(v) }
		}
		return typeof v === 'number' && !Number.isFinite(v) ? { r: String(v) } : v
	})
	return Buffer.from(json).toString('base64url')
}

function cursorOf(cursor: string, digest: string): Cursor {
	let read: { q?: string; v?: unknown[]; g?: unknown }
	try {
		read = JSON.parse(Buffer.from(cursor, 'base64url').toString())
	} catch {
		throw mistake('page/wrong-cursor', 'a cursor that is not one')
	}
	if (read.q !== digest || !Array.isArray(read.v)) {
		throw mistake(
			'page/wrong-cursor',
			"a cursor of another query: a page's next reads only the query that made it",
		)
	}
	const given = read.g ?? 0
	if (read.g !== undefined && !(Number.isSafeInteger(given) && (given as number) > 0)) {
		throw mistake('page/wrong-cursor', 'a cursor that is not one')
	}
	const values = read.v.map(v => {
		if (typeof v === 'object' && v !== null && 'n' in v) {
			return BigInt((v as { n: string }).n)
		}
		return typeof v === 'object' && v !== null && 'r' in v
			? Number((v as { r: string }).r)
			: (v as SqlValue)
	})
	return { values, given: given as number }
}

/** An insert of rows of the same columns, the first row's. */
function insertOf(
	table: string,
	rows: readonly Record<string, unknown>[],
	types: Record<string, ColumnType>,
): Sql {
	const names = Object.keys(rows[0]!).filter(name => rows[0]![name] !== undefined)
	if (names.length === 0) {
		throw new InvalidError('a row to insert with no column')
	}
	const values: SqlArg[] = []
	const tuples = rows.map((row, at) => {
		const extra = Object.keys(row).filter(name => !names.includes(name) && row[name] !== undefined)
		if (extra.length > 0) {
			throw new InvalidError(
				`row ${at + 1} has ${extra.join(', ')}, which the first row has not: insert rows of one shape`,
			)
		}
		for (const name of names) {
			values.push(fieldOf(row[name], name, types))
		}
		return `(${names.map(() => '?').join(', ')})`
	})
	return new Sql(
		`insert into ${identOf(table)} (${names.map(identOf).join(', ')}) values ${tuples.join(', ')}`,
		values,
	)
}

/** A row's field as it is written: an array or an object as its JSON. */
export function fieldOf(value: unknown, name: string, types: Record<string, ColumnType>): SqlArg {
	if (value === undefined) {
		throw new InvalidError(
			`${name} is undefined, which never sets a column to null: leave the field out, or say null`,
		)
	}
	if (
		types[name] === 'json' ||
		(typeof value === 'object' &&
			value !== null &&
			!(value instanceof Date) &&
			!(value instanceof Uint8Array))
	) {
		return JSON.stringify(value)
	}
	return cellOf(value, name)
}

/** A stored value as its column's type reads it. */
/** A row's cells as its columns' types read them, as a table's handle reads its rows. */
export function typedRow(types: Record<string, ColumnType>, row: Row): Row {
	const typed: Row = { ...row }
	for (const [column, type] of Object.entries(types)) {
		if (column in typed) {
			typed[column] = typedOf(typed[column] as SqlValue, type, column) as SqlValue
		}
	}
	return typed
}

function typedOf(value: SqlValue, type: ColumnType, column: string): unknown {
	if (value === null) {
		return null
	}
	switch (type) {
		case 'bool':
			if (value === 0 || value === 1) {
				return value === 1
			}
			break
		case 'time':
			if (typeof value === 'number' || typeof value === 'bigint') {
				return new Date(Number(value))
			}
			break
		case 'json':
			if (typeof value === 'string') {
				return JSON.parse(value)
			}
			break
		case 'bigint':
			if (typeof value === 'number' || typeof value === 'bigint') {
				return BigInt(value)
			}
			break
	}
	throw new InvalidError(`column ${column}: ${String(value)} does not read as ${type}`)
}

function whole(n: number, what: string): number {
	if (!Number.isSafeInteger(n) || n < 0) {
		throw new InvalidError(`${what} of ${n}: a whole number`)
	}
	return n
}
