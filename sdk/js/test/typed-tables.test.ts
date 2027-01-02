// A database opened with the types `tinystore types` writes from its
// migrations: each table has its row's type by its name, and what the
// migrations do not make does not compile, which tsc checks here.

import { afterAll, beforeAll, expect, test } from 'bun:test'

import type { Database, SqlTx, Store } from '../src/index.ts'
import type { Table } from '../src/query.ts'
import type { Row } from '../src/sql.ts'
import { openTemp } from '../src/testing.ts'

const FILES = `create table files (
	id         integer primary key,
	name       text not null,
	width      integer,
	settings   text not null,    -- json: Settings
	hidden     integer not null, -- bool
	created_at integer not null  -- time
);
create table tags (tag text primary key)`

interface Settings {
	crop: boolean
}

// as `tinystore types` writes it
interface Files {
	id: number
	name: string
	width: number | null
	settings: Settings
	hidden: boolean
	created_at: Date
}
const filesTypes = { settings: 'json', hidden: 'bool', created_at: 'time' } as const
interface Tags {
	tag: string
}
interface App {
	files: { row: Files; types: typeof filesTypes }
	tags: { row: Tags }
}

interface Mine {
	tag: string
	note?: string
}

/** Compiles only where the two types are one. */
function is<A, B>(
	_same: (<X>() => X extends A ? 1 : 2) extends <X>() => X extends B ? 1 : 2 ? true : false,
) {}

let store: Store
let db: Database<App>
let plain: Database

beforeAll(async () => {
	store = await openTemp()
	db = await store.database<App>('app', { migrations: { '0001_files.sql': FILES } })
	plain = await store.database('app')
})

afterAll(() => store.close())

// contract: CLI-17
test('a table of a typed database reads and writes its own row type', async () => {
	const files = db.table('files', { types: filesTypes })
	is<typeof files, Table<Files>>(true)
	const at = new Date(1_790_000_000_000)
	const row = { id: 1, name: 'a.png', settings: { crop: true }, hidden: false, created_at: at }
	await files.insert(row)
	const [read] = await files.where({ hidden: false }).all()
	expect(read).toEqual({ ...row, width: null })
	await db.tx(async tx => {
		const tags = tx.table('tags')
		is<typeof tags, Table<Tags>>(true)
		await tags.insert({ tag: 'new' })
	})
	const aliased = db.table('tags as t')
	is<typeof aliased, Table<Tags>>(true)
	expect(await aliased.where("t.tag = 'new'").count()).toBe(1)
})

test('a table no migration makes, and one without the types its row stands on, do not compile', () => {
	// @ts-expect-error: no such table
	db.table('fils')
	// @ts-expect-error: no such table, whatever its rows are said to be
	db.table<Mine>('fils')
	// @ts-expect-error: its handle needs filesTypes
	db.table('files')
	// @ts-expect-error: and all of them
	db.table('files', { types: { hidden: 'bool' } })
	const mine = db.table<Mine>('tags')
	is<typeof mine, Table<Mine>>(true)
})

test('a database that names no tables takes any, and a typed one goes where it is taken', async () => {
	const rows = plain.table('tags')
	is<typeof rows, Table<Row>>(true)
	const mine = plain.table<Mine>('tags')
	is<typeof mine, Table<Mine>>(true)
	const given: Table<Mine> = plain.table('tags')
	const generic = <T>(of: Database, name: string): Table<T> => of.table<T>(name)
	expect(given.name).toBe(generic<Mine>(db, 'tags').name)
	const inside = (tx: SqlTx) => tx.scalar<number>`select count(*) from tags`
	expect(await db.tx(tx => inside(tx))).toBeGreaterThanOrEqual(0)
})
