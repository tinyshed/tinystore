// Rows that somebody may see: one rule, where the table opens, which every
// call of the table, a join, an include and a search of its index keep to.

import { afterAll, beforeAll, beforeEach, describe, expect, test } from 'bun:test'

import type { Database, Store } from '../src/index.ts'
import type { Table, VisibleTable } from '../src/query.ts'
import { type Condition, sql } from '../src/sql.ts'
import { openTemp } from '../src/testing.ts'

interface Page {
	id: number
	book: number
	title: string
	closed: boolean
	deleted_at: number | null
	version: number
}
interface Viewer {
	editor: boolean
}

const PAGES = `create table pages (
	id integer primary key, book integer not null, title text not null,
	closed integer not null default 0, deleted_at integer, version integer not null default 0
);
create table pages_history (
	id integer, book integer, title text, closed integer, deleted_at integer, version integer,
	changed_at integer not null, primary key (id, version)
);
create table notes (id integer primary key, page integer not null)`

const reader: Viewer = { editor: false }
const editor: Viewer = { editor: true }
/** The rule has an `or` of its own, which must widen nothing beside it. */
const rule = (who: Viewer) => (who.editor ? sql`1` : sql`closed = ${0} or closed = ${-1}`)

let store: Store
let db: Database
let pages: VisibleTable<Page, Viewer>
let databases = 0

beforeAll(async () => {
	store = await openTemp()
})
afterAll(() => store.close())
beforeEach(async () => {
	db = await store.database(`app${++databases}`, { migrations: { '0001_pages.sql': PAGES } })
	pages = db.table<Page, Viewer>('pages', {
		deleted: 'deleted_at',
		version: 'version',
		types: { closed: 'bool' },
		history: { table: 'pages_history' },
		visible: rule,
	})
	await pages.unscoped().insert([page(1, 'Limits'), page(2, 'Series'), page(3, 'Answers', true)])
})

function page(id: number, title: string, closed = false): Partial<Page> {
	return { id, book: 1, title, closed }
}

const ids = (rows: readonly Page[]) => rows.map(row => row.id)

async function caught(asked: () => unknown): Promise<Error & { code?: string }> {
	try {
		await asked()
	} catch (error) {
		return error as Error
	}
	throw new Error('nothing was refused')
}

/** Compiles only where the two types are one. */
function is<A, B>(
	_same: (<X>() => X extends A ? 1 : 2) extends <X>() => X extends B ? 1 : 2 ? true : false,
) {}

// contract: SQL-80
test('a table with a rule is asked nothing without a viewer: it does not compile, and is InvalidError', async () => {
	// @ts-expect-error a table with a rule has no queries of its own
	const forgot = () => pages.where({ book: 1 }).all()
	const untyped = pages as unknown as Table<Page>
	const calls: (() => unknown)[] = [
		forgot,
		() => untyped.count(),
		() => untyped.orderBy('id').list(),
		() => untyped.each().next(),
		() => untyped.where({ id: 1 }).live(),
		() => untyped.history(1),
		() => untyped.insert(page(9, 'x')),
		() => untyped.upsert(page(1, 'x'), { conflict: 'id', update: ['title'] }),
		() => untyped.where({ id: 1 }).update({ title: 'x' }),
		() => untyped.where({ id: 1 }).delete(),
		() => untyped.where({ id: 1 }).restore(),
		() => untyped.withDeleted().where({ id: 1 }).purge(),
		() => db.table('notes').join(untyped, '1').all(),
		() => db.table('notes').include('pages', untyped.select('id').limit(1)),
	]
	for (const call of calls) {
		const error = await caught(call)
		expect(error.name).toBe('InvalidError')
		expect(error.message).toContain('it is read for somebody, and nobody was named')
	}
	// @ts-expect-error the second type argument says who asks
	void (() => pages.for('ann'))
	is<ReturnType<typeof pages.for>, Table<Page>>(true)
	const inferred = db.table('notes', { visible: (who: Viewer) => rule(who) })
	is<Parameters<typeof inferred.for>, [who: Viewer]>(true)
	expect(await pages.unscoped().count()).toBe(3)
})

// contract: SQL-80
test('a rule that gives nothing is refused, and never every row', async () => {
	for (const nothing of [
		undefined,
		null,
		{},
		[],
		'',
		'closed = 0',
		sql``,
		sql` `,
		Promise.resolve(sql`1`),
	]) {
		const table = db.table('pages', { visible: () => nothing as unknown as Condition })
		const error = await caught(() => table.for(reader).all())
		expect(error.name).toBe('InvalidError')
		expect(error.message).toContain('it gave no SQL')
	}
	expect((await caught(() => db.table('pages', { visible: 'closed' as never }))).name).toBe(
		'InvalidError',
	)
})

// contract: SQL-81
test('every read for a viewer finds what the rule shows, and no more', async () => {
	const mine = pages.for(reader)
	const wide = mine.where('book = 1 or 1').orderBy('id')
	expect(ids(await wide.all())).toEqual([1, 2])
	expect(await mine.where({ id: 3 }).one()).toBeUndefined()
	expect(await mine.count()).toBe(2)
	expect(await mine.select('sum(id)').scalar<number>()).toBe(3)
	const walked: number[] = []
	for await (const row of wide.each()) walked.push(row.id)
	expect(walked).toEqual([1, 2])
	expect(ids((await wide.live().read()).rows)).toEqual([1, 2])
	const inside = await db.all<{ n: number }>`select count(*) as n from ${mine.select('id')}`
	expect(inside[0]!.n).toBe(2)
	expect(await pages.for(editor).count()).toBe(3)
	expect(await db.scalar<number>`select count(*) from pages`).toBe(3)
})

// contract: SQL-82
test('a write for a viewer leaves a row they may not see, and ifVersion answers as if it were not there', async () => {
	const mine = pages.for(reader)
	const held = () => pages.unscoped().withDeleted().where({ id: 3 }).one()
	const before = await held()
	const hidden = mine.where({ id: 3 })
	expect((await hidden.update({ title: 'x' })).changes).toBe(0)
	expect((await hidden.update({ title: 'x' }, { ifVersion: 9 })).changes).toBe(0)
	expect((await hidden.delete({ ifVersion: 0 })).changes).toBe(0)
	expect((await hidden.withDeleted().purge()).changes).toBe(0)
	const upserting = { conflict: 'id', update: ['title'] } as const
	expect(await mine.upsert(page(3, 'x'), upserting)).toBeUndefined()
	expect(await held()).toEqual(before!)
	await pages.unscoped().where({ id: 3 }).delete()
	expect((await hidden.restore()).changes).toBe(0)

	const error = await caught(() => mine.where({ id: 1 }).update({ title: 'x' }, { ifVersion: 9 }))
	expect(error.name).toBe('ConflictError')
	expect(await mine.insert(page(4, 'For the teacher', true))).toMatchObject({ id: 4, closed: true })
	expect(ids(await mine.orderBy('id').all())).toEqual([1, 2])
})

describe('beside other tables', () => {
	// contract: SQL-81
	test('a join takes the handle, hides what it hides, and is refused by the name', async () => {
		await db.exec`insert into notes (id, page) values (1, 1), (3, 3)`
		const notes = db.table('notes').select('notes.id, pages.title').orderBy('notes.id')
		const on = 'pages.id = notes.page'
		expect(await notes.join(pages.for(reader), on).all()).toEqual([{ id: 1, title: 'Limits' }])
		expect(await notes.leftJoin(pages.for(reader), on).all()).toEqual([
			{ id: 1, title: 'Limits' },
			{ id: 3, title: null },
		])
		expect(await notes.join(pages.unscoped(), on).count()).toBe(2)
		for (const name of ['pages', 'Pages as p', 'main.pages']) {
			const error = await caught(() => notes.join(name, '1').all())
			expect(error.name).toBe('InvalidError')
			expect(error.message).toContain('by its name')
		}
		const narrowed = pages.for(reader).where({ id: 1 })
		expect((await caught(() => notes.join(narrowed, on))).message).toContain(
			'say them in the query',
		)
		const marked = db.table('pages', { deleted: 'deleted_at' })
		await pages.unscoped().where({ id: 1 }).delete()
		expect(await notes.join(marked, on).count()).toBe(1)
	})

	// contract: SQL-81
	test("a search of the table's index keeps to a viewer's query", async () => {
		const index = db.searchIndex<Page>(`pages_search${databases}`, {
			table: 'pages',
			fields: { title: 1 },
		})
		await index.ready()
		const found = async (who: Viewer) =>
			(await index.search({ text: 'answers', where: { id: pages.for(who).select('id') } })).hits
				.length
		expect((await index.search('answers')).hits.length).toBe(1)
		expect(await found(reader)).toBe(0)
		expect(await found(editor)).toBe(1)
	})
})

// contract: SQL-83
test('a history shows the versions a viewer might have seen of a row they see', async () => {
	const all = pages.unscoped()
	await all.where({ id: 3 }).update({ title: 'Open', closed: false })
	await all.where({ id: 3 }).update({ title: 'Better' })
	await all.where({ id: 1 }).update({ closed: true })
	const titles = async (table: Table<Page>, id: number) =>
		(await table.history(id)).map(past => past.row.title)
	expect(await titles(all, 3)).toEqual(['Open', 'Answers'])
	expect(await titles(pages.for(reader), 3)).toEqual(['Open'])
	expect(await titles(all, 1)).toEqual(['Limits'])
	expect(await titles(pages.for(reader), 1)).toEqual([])
})

// contract: SQL-84
test('a cursor reads on when the rule gives another time by then', async () => {
	let clock = 1
	const opening = db.table<Page, Viewer>('pages', { visible: () => sql`closed <= ${clock++}` })
	const page = (after?: string) => opening.for(reader).orderBy('id').list({ limit: 2, after })
	const first = await page()
	expect(ids(first.items)).toEqual([1, 2])
	expect(ids((await page(first.next)).items)).toEqual([3])
})

// contract: SQL-84
test('a transaction takes the handle in with its rule and its deleted column', async () => {
	await db.tx(async tx => {
		const inside = tx.with(pages)
		is<typeof inside, VisibleTable<Page, Viewer>>(true)
		const mine = inside.for(reader)
		await mine.insert(page(4, 'Inside'))
		expect(await mine.count()).toBe(3)
		expect((await mine.where({ id: 3 }).delete()).changes).toBe(0)
		expect((await tx.with(pages.for(reader)).where({ id: 1 }).delete()).changes).toBe(1)
		expect(await tx.with(inside.unscoped()).withDeleted().count()).toBe(4)
		expect((await caught(() => tx.table('notes').join('pages', '1'))).message).toContain(
			'by its name',
		)
	})
	expect(await pages.unscoped().withDeleted().count()).toBe(4)
	const other = await store.database('other')
	const error = await caught(() => other.tx(async tx => tx.with(pages)))
	expect(error.name).toBe('InvalidError')
	expect(error.message).toContain('outside this transaction of sql other')
})
