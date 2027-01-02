// Every query of testdata/sql/queries.json, built with this SDK's builder from
// its steps: the text, the values and what a write keeps in a history, which
// every SDK's builder must send alike. A runner that records what it is given stands for a database.

import { describe, expect, test } from 'bun:test'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'

import { CorruptError, InvalidError } from '../src/errors.ts'
import {
	literalRows,
	namesOf,
	openTable,
	type Query,
	type Table,
	type TableOptions,
	type UpsertOptions,
	type VisibleTable,
} from '../src/query.ts'
import {
	type Condition,
	type Done,
	type Keeping,
	type Runner,
	type Sql,
	type SqlArg,
	sql,
} from '../src/sql.ts'

type Step = Record<string, unknown>

interface Upserting {
	conflict: string
	update?: string[]
	where?: unknown
}

/** A table as a vector opens it: its rule as it reads for whoever asks, and who does, a viewer unless said. */
interface Opening {
	table: string
	options?: Omit<TableOptions, 'visible'> & { visible?: unknown }
	asked?: 'unscoped' | 'nobody'
}

interface Case extends Opening {
	name: string
	steps?: Step[]
	update?: [string, unknown][]
	delete?: true
	insert?: [string, unknown][][]
	upsert?: [[string, unknown][], Upserting]
	upserts?: [[string, unknown][][], Upserting]
	count?: true
	restore?: true
	purge?: true
	list?: { limit: number }
	text?: string
	values?: unknown[]
	history?: Keeping
	refused?: string
}

const vectors: { queries: Case[] } = JSON.parse(
	readFileSync(resolve(import.meta.dirname, '../../../testdata/sql/queries.json'), 'utf8'),
)

/** A runner that keeps the last statement it was given and answers nothing. */
class Recorder implements Runner {
	readonly label = 'sql vectors'
	last: Sql | undefined

	async rows(statement: Sql) {
		this.last = statement
		return { columns: [], rows: [] }
	}

	async exec(statement: Sql): Promise<Done> {
		this.last = statement
		return { changes: 0, lastInsertRowid: 0 }
	}
}

function conditionOf(given: unknown): Condition {
	const condition = given as Record<string, unknown>
	if ('equal' in condition) return condition.equal as Record<string, unknown>
	if ('sql' in condition) {
		const [text, ...values] = condition.sql as [string, ...unknown[]]
		return sql(text, ...values)
	}
	if ('or' in condition) return sql.or(...(condition.or as unknown[]).map(conditionOf))
	if ('and' in condition) return sql.and(...(condition.and as unknown[]).map(conditionOf))
	if ('has' in condition) {
		const [name, value] = condition.has as [string, unknown]
		return sql.has(name, value)
	}
	throw new Error(`no condition ${JSON.stringify(given)}`)
}

function apply(query: Query<Record<string, unknown>>, step: Step): Query<Record<string, unknown>> {
	const [verb, argument] = Object.entries(step)[0]!
	switch (verb) {
		case 'where':
			return query.where(conditionOf(argument))
		case 'having':
			return query.having(conditionOf(argument))
		case 'select':
			return query.select(argument as string)
		case 'join': {
			const [table, on] = argument as [string | Opening, unknown]
			return query.join(joinedTo(table), typeof on === 'string' ? on : (conditionOf(on) as Sql))
		}
		case 'leftJoin': {
			const [table, on] = argument as [string | Opening, unknown]
			return query.leftJoin(joinedTo(table), typeof on === 'string' ? on : (conditionOf(on) as Sql))
		}
		case 'groupBy':
			return query.groupBy(...(argument as string[]))
		case 'orderBy': {
			const [column, direction] = argument as [unknown, 'asc' | 'desc']
			return query.orderBy(
				typeof column === 'string' ? column : (conditionOf(column) as Sql),
				direction,
			)
		}
		case 'withDeleted':
			return query.withDeleted()
		case 'deletedOnly':
			return query.deletedOnly()
		case 'limit':
			return query.limit(argument as number)
		case 'offset':
			return query.offset(argument as number)
		case 'include': {
			const [name, included] = argument as [string, Opening & { steps: Step[] }]
			const table: Query<Record<string, unknown>> = opened(new Recorder(), included)
			return query.include(name, included.steps.reduce(apply, table))
		}
	}
	throw new Error(`no step ${verb}`)
}

function joinedTo(table: string | Opening): string | Query<Record<string, unknown>> {
	return typeof table === 'string' ? table : opened(new Recorder(), table)
}

function opened(
	recorder: Recorder,
	{ table, options = {}, asked }: Opening,
): Table<Record<string, unknown>> {
	const { visible, ...others } = options
	if (visible === undefined) {
		return openTable(recorder, table, others) as Table<Record<string, unknown>>
	}
	const rule = { ...others, visible: conditionOf }
	const ruled = openTable(recorder, table, rule) as Table<Record<string, unknown>> &
		VisibleTable<Record<string, unknown>, unknown>
	if (asked === 'nobody') {
		return ruled
	}
	return asked === 'unscoped' ? ruled.unscoped() : ruled.for(visible)
}

/** A value as SQLite keeps it, which is what the vectors say. */
function kept(value: SqlArg): unknown {
	if (typeof value === 'boolean') return value ? 1 : 0
	if (value instanceof Date) return value.getTime()
	return value
}

/** What a vector's write is given, its pieces of SQL made. */
function written(values: Record<string, unknown>): Record<string, unknown> {
	return Object.fromEntries(
		Object.entries(values).map(([name, value]) => [
			name,
			typeof value === 'object' && value !== null && 'sql' in value ? conditionOf(value) : value,
		]),
	)
}

/** An upsert's options as a vector gives them; one without update is what a caller without types sends. */
function upserting(options: Upserting): UpsertOptions<Record<string, unknown>> {
	return {
		...options,
		where: options.where === undefined ? undefined : conditionOf(options.where),
	} as UpsertOptions<Record<string, unknown>>
}

/** What a vector's steps and the call it ends in send. */
async function sent(
	vector: Case,
): Promise<{ text: string; values: readonly SqlArg[]; history?: Keeping | undefined }> {
	const recorder = new Recorder()
	const table = opened(recorder, vector)
	const query = (vector.steps ?? []).reduce(apply, table as Query<Record<string, unknown>>)
	if (vector.update !== undefined) {
		await query.update(written(Object.fromEntries(vector.update)))
	} else if (vector.delete) {
		await query.delete()
	} else if (vector.insert !== undefined) {
		await table.insert(vector.insert.map(row => Object.fromEntries(row)))
	} else if (vector.upsert !== undefined) {
		const [pairs, options] = vector.upsert
		await table.upsert(Object.fromEntries(pairs), upserting(options))
	} else if (vector.upserts !== undefined) {
		const [rows, options] = vector.upserts
		await table.upsert(
			rows.map(pairs => Object.fromEntries(pairs)),
			upserting(options),
		)
	} else if (vector.count) {
		await query.count()
	} else if (vector.restore) {
		await query.restore()
	} else if (vector.purge) {
		await query.purge()
	} else if (vector.list !== undefined) {
		await query.list({ limit: vector.list.limit })
	} else {
		return query.toSQL()
	}
	return recorder.last!
}

describe('the query vectors', () => {
	for (const vector of vectors.queries) {
		test(vector.name, async () => {
			if (vector.refused !== undefined) {
				let error: unknown
				try {
					await sent(vector)
				} catch (thrown) {
					error = thrown
				}
				expect(error).toBeInstanceOf(InvalidError)
				expect((error as InvalidError).message).toContain(vector.refused)
				return
			}
			const statement = await sent(vector)
			expect(statement.text).toBe(vector.text!)
			expect(statement.values.map(kept)).toEqual(vector.values!)
			expect(statement.history).toEqual(vector.history)
		})
	}
})

test('a piece written into another ends its comment at a newline', () => {
	expect(sql`${sql('a = 1 -- why')} and b = ${2}`.text).toBe('a = 1 -- why\n and b = ?')
	expect(sql`${sql('a = 1 -- why\n')} and b = 2`.text).toBe('a = 1 -- why\n and b = 2')
})

// The same cases as the core's own tests of sql/included.rs: both read a
// select's names and an included query's literals alike.
describe('an included query', () => {
	test("a select's columns are named by themselves or by their as", () => {
		const select = `p.id, "p"."the title", upper(p.status) as status, count(*) AS "n", 'a, b' as c`
		expect(namesOf(select, 'posts')).toEqual(['id', 'the title', 'status', 'n', 'c'])
		expect(namesOf('p.id  AS\n"a ""b""", x\tas y', 'posts')).toEqual(['a "b"', 'y'])
		for (const unnamed of [
			'p.id, count(*)',
			'p.id, o.id',
			'cast(p.id as text)',
			'p.title t',
			'p.*',
		]) {
			expect(() => namesOf(unnamed, 'posts')).toThrow(InvalidError)
		}
	})

	test('rows read back from their literals', () => {
		const text =
			"(1,'it''s, (odd)',NULL),(-9223372036854775808,X'00FF27',1.5),(2,TX'610062',-9.0e+999)"
		expect(literalRows(text)).toEqual([
			[1, "it's, (odd)", null],
			[-9223372036854775808n, new Uint8Array([0, 255, 39]), 1.5],
			[2, 'a\u0000b', Number.NEGATIVE_INFINITY],
		])
		expect(literalRows('')).toEqual([])
		for (const broken of ["(1,'open", '(1)(2)', "(X'0g')", '(1,)']) {
			expect(() => literalRows(broken)).toThrow(CorruptError)
		}
	})
})
