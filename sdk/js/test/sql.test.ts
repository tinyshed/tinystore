// sql as docs/guides/sql/README.md has it over the protocol, through each way a store
// is reached: migrations checked at every open, the verbs that say what comes
// back, writes, batches and transactions, and the values between JavaScript
// and SQLite.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

import { Connection, Link } from '../src/connection.ts'
import {
	CancelledError,
	ClosedError,
	ConflictError,
	type Constraint,
	type Database,
	type FileInfo,
	InvalidError,
	LimitError,
	OutcomeUnknownError,
	open,
	type Page,
	type Query,
	type SqlTx,
	type Store,
	sql,
	type TableOptions,
	type TinystoreError,
	withSignal,
} from '../src/index.ts'
import { Session } from '../src/session.ts'
import { openDatabase } from '../src/sql.ts'
import type { OpenOptions } from '../src/store.ts'
import { openTemp } from '../src/testing.ts'
import { Flag, frame, headerSize, Kind, parseHeader } from '../src/wire/frame.ts'
import { Empty, Handle, methods, SqlTxAnswer, SqlTxCall, Welcome } from '../src/wire/protocol.ts'
import { caught, removed, until, type Way, ways } from './ways.ts'

/** A test that writes tens of MiB: a CI runner's disk once held 70 of them past the 5 s a test has. */
const HEAVY_WRITE = 30_000

const NOTES = `create table notes (
	id         text primary key,
	author_id  integer not null,
	title      text not null,
	done       integer not null default 0 check (done in (0, 1)),
	tags       text not null default '[]' check (json_valid(tags)),
	created_at integer not null default 0,
	raw        blob
) strict`

const TASKS = `create table tasks (
	id         integer primary key,
	title      text not null,
	deleted_at integer,
	version    integer not null default 0
) strict`

interface Task {
	id: number
	title: string
	deleted_at: number | null
	version: number
}

const PAST = `create table tasks (
	id         integer primary key,
	title      text not null,
	done       integer not null default 0,
	updated_by text,
	deleted_at integer,
	version    integer not null default 0
) strict;
create table tasks_history (
	id         integer not null,
	title      text not null,
	done       integer not null,
	updated_by text,
	deleted_at integer,
	version    integer not null,
	changed_at integer not null,
	primary key (id, version)
) strict;
create table grades (
	student text not null,
	course  integer not null,
	mark    integer not null,
	version integer not null default 0,
	primary key (course, student)
) strict;
create table grades_history (
	student    text not null,
	course     integer not null,
	mark       integer not null,
	version    integer not null,
	changed_at integer not null,
	primary key (course, student, version)
) strict`

interface Versioned {
	id: number
	title: string
	done: boolean
	updated_by: string | null
	deleted_at: Date | null
	version: number
}

const tracked: TableOptions = {
	deleted: 'deleted_at',
	version: 'version',
	types: { done: 'bool', deleted_at: 'time' },
}

/** The versions a history gave, the newest first: each its number and its title. */
const versions = (past: { row: Versioned }[]) => past.map(({ row }) => [row.version, row.title])

interface Note {
	id: string
	author_id: number
	title: string
	done: number
	tags: string
	created_at: number
	raw: Uint8Array | null
}

for (const way of ways) {
	describe.skipIf(!way.ready)(`sql through ${way.name}`, () => {
		let dir: string
		let store: Store
		let app: Database
		let sp: Database

		beforeAll(async () => {
			dir = mkdtempSync(join(tmpdir(), 'tinystore-sql-'))
			const migrations = join(dir, 'migrations')
			mkdirSync(migrations)
			writeFileSync(join(migrations, '0001_notes.sql'), NOTES)
			const tasks = join(dir, 'tasks')
			mkdirSync(tasks)
			writeFileSync(join(tasks, '0001_tasks.sql'), TASKS)
			store = await way.open(dir)
			app = await store.database('app', { migrations })
			sp = await store.database('sp', { migrations: tasks })
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await removed(dir)
		})

		test('a write returns once it is durable, and the verbs say what comes back', async () => {
			const written =
				await app.exec`insert into notes (id, author_id, title) values (${'n1'}, ${42}, ${'Buy milk'})`
			expect(written.changes).toBe(1)
			await app.exec(
				'insert into notes (id, author_id, title) values (?, ?, ?)',
				'n2',
				42,
				'Call mom',
			)

			const mine = await app.all<Note>`select * from notes where author_id = ${42} order by id`
			expect(mine.map(note => note.title)).toEqual(['Buy milk', 'Call mom'])
			expect(await app.one<Note>`select * from notes where id = ${'none'}`).toBeUndefined()
			expect(await app.scalar<number>`select count(*) from notes`).toBe(2)
			const named = await app.one<Note>(
				'select * from notes where id = :id and author_id = :author',
				{
					id: 'n2',
					author: 42,
				},
			)
			expect(named?.title).toBe('Call mom')

			const done = await app.one<Note>`update notes set done = 1 where id = ${'n1'} returning *`
			expect(done?.done).toBe(1)
			const two = await caught(app.one`update notes set done = 1 returning id`)
			expect(two).toBeInstanceOf(InvalidError)
			expect(await app.scalar<number>`select count(*) from notes where done = 1`).toBe(1)
		})

		test('a key already held is a conflict, and the error names the database and the constraint', async () => {
			await app.exec`insert into notes (id, author_id, title) values (${'k1'}, 1, 'a')`
			const taken = await caught(
				app.exec`insert into notes (id, author_id, title) values (${'k1'}, 1, 'b')`,
			)
			expect(taken).toBeInstanceOf(ConflictError)
			expect((taken as Error).message).toContain('sql app')
			const key: Constraint = {
				kind: 'primaryKey',
				table: 'notes',
				columns: ['id'],
				name: undefined,
			}
			expect((taken as ConflictError).constraint).toEqual(key)
			const checked = await caught(
				app.tx(
					tx => tx.exec`insert into notes (id, author_id, title, done) values ('k2', 1, 'b', 7)`,
				),
			)
			expect(checked).toBeInstanceOf(InvalidError)
			expect((checked as InvalidError).constraint).toEqual({
				kind: 'check',
				table: undefined,
				columns: [],
				name: 'done in (0, 1)',
			})
			const missing = await caught(app.all`select * from no_such_table`)
			expect((missing as Error).message).toContain('no_such_table')
			expect((missing as InvalidError).constraint).toBeUndefined()
		})

		test('a batch writes all of its statements or none', async () => {
			const done = await app.batch([
				sql`insert into notes (id, author_id, title) values (${'b1'}, 7, 'a')`,
				sql('insert into notes (id, author_id, title) values (?, ?, ?)', 'b2', 7, 'b'),
			])
			expect(done.map(each => each.changes)).toEqual([1, 1])
			const refused = await caught(
				app.batch([
					sql`insert into notes (id, author_id, title) values (${'b3'}, 7, 'c')`,
					sql`insert into notes (id, author_id, title) values (${'b1'}, 7, 'taken')`,
				]),
			)
			expect(refused).toBeInstanceOf(ConflictError)
			expect(await app.scalar<number>`select count(*) from notes where author_id = 7`).toBe(2)
		})

		test('a statement changes nothing of the connection it runs on', async () => {
			const before = await app.scalar<number>`select count(*) from notes`
			for (const text of [
				"attach database 'other.db' as other",
				'commit',
				'pragma query_only = off',
			]) {
				expect(await caught(app.all(sql(text)))).toBeInstanceOf(InvalidError)
				expect(await caught(app.exec(sql(text)))).toBeInstanceOf(InvalidError)
			}
			const kept = sql`insert into notes (id, author_id, title) values (${'g1'}, 11, 'before the commit')`
			expect(await caught(app.batch([kept, sql`commit`]))).toBeInstanceOf(InvalidError)
			expect(await app.scalar<number>`select count(*) from notes`).toBe(before)
			expect((await app.all`pragma table_info(notes)`).length).toBeGreaterThan(0)
		})

		test('a transaction sees its own writes, commits what it returns and rolls back a throw', async () => {
			const titles = await app.tx(async tx => {
				await tx.exec`insert into notes (id, author_id, title) values (${'t1'}, 9, 'a')`
				const taken = await caught(
					tx.exec`insert into notes (id, author_id, title) values (${'t1'}, 9, 'b')`,
				)
				expect(taken).toBeInstanceOf(ConflictError)
				return tx.all<{ title: string }>`select title from notes where author_id = 9`
			})
			expect(titles).toEqual([{ title: 'a' }])
			expect(await app.scalar<number>`select count(*) from notes where author_id = 9`).toBe(1)

			const refused = await caught(
				app.tx(async tx => {
					await tx.exec`delete from notes where author_id = 9`
					throw new Error('sold out')
				}),
			)
			expect((refused as Error).message).toBe('sold out')
			expect(await app.scalar<number>`select count(*) from notes where author_id = 9`).toBe(1)
		})

		// contract: SQL-14
		test('a read in a transaction carries the rows it carries outside one, past one answer', async () => {
			await app.exec(`with recursive n(i) as (select 1 union all select i + 1 from n where i < 20000)
				insert into notes (id, author_id, title) select printf('tx%05d', i), 14, printf('%0200d', i) from n`)
			const outside =
				await app.all<Note>`select id, title from notes where author_id = 14 order by id`
			const inside = await app.tx(async tx => {
				const read =
					await tx.all<Note>`select id, title from notes where author_id = 14 order by id`
				await tx.exec`delete from notes where author_id = 14`
				return read
			})
			expect(inside.length).toBe(20000)
			expect(inside).toEqual(outside)
			expect(await app.scalar<number>`select count(*) from notes where author_id = 14`).toBe(0)
		})

		test('a value goes as SQLite keeps it, and one it would change is refused before it leaves', async () => {
			const raw = new Uint8Array([0, 255, 7])
			const at = new Date('2026-10-10T12:00:00.123Z')
			await app.exec`insert into notes (id, author_id, title, done, tags, created_at, raw)
				values (${'v1'}, ${2n ** 60n}, ${'x'}, ${true}, ${sql.json(['home'])}, ${at}, ${raw})`
			const kept = await app.one<
				Omit<Note, 'author_id'> & { author_id: bigint }
			>`select * from notes where id = ${'v1'}`
			expect(kept?.author_id).toBe(2n ** 60n)
			expect(kept?.done).toBe(1)
			expect(kept?.tags).toBe('["home"]')
			expect(kept?.created_at).toBe(at.getTime())
			expect(kept?.raw).toEqual(raw)

			for (const refused of [undefined, ['a'], { a: 1 }, 2 ** 60, Number.NaN]) {
				const error = await caught(app.all`select ${refused}`)
				expect(error).toBeInstanceOf(InvalidError)
			}
			expect(await caught(app.all('select ?, ?', 1))).toBeInstanceOf(InvalidError)
		})

		test('a database opens without migrations as it is, and refuses a migration changed after it was applied', async () => {
			const scratch = await store.database('scratch')
			expect(await scratch.scalar<number>`select 1`).toBe(1)
			const edited = await caught(
				store.database('app', { migrations: { '0001_notes.sql': `${NOTES};` } }),
			)
			expect(edited).toBeInstanceOf(InvalidError)
			expect((edited as Error).message).toContain('0001_notes.sql changed after it was applied')
		})

		test('each reads a query past one message a part at a time', async () => {
			// a batch is one message, so three of a thousand rows each
			for (let batch = 0; batch < 3; batch++) {
				const rows = Array.from(
					{ length: 1000 },
					(_, n) =>
						sql`insert into notes (id, author_id, title) values (${`e${batch}-${n}`}, 3, ${'x'.repeat(1000)})`,
				)
				await app.batch(rows)
			}
			let count = 0
			for await (const note of app.each<Note>`select * from notes where author_id = 3 order by id`) {
				expect(note.title.length).toBe(1000)
				count++
			}
			expect(count).toBe(3000)
			expect((await app.all`select id from notes where author_id = 3`).length).toBe(3000)
		})

		// contract: SQL-13
		test(
			'each reads rows a part at a time, as the server reads them',
			async () => {
				await app.exec('create table big (id integer primary key, data blob not null)')
				await app.exec(`with recursive n(i) as (select 1 union all select i + 1 from n where i < 280)
				insert into big (id, data) select i, zeroblob(262144) from n`)
				// all reads them whole too: the store's memory alone bounds a call's rows
				expect((await app.all`select id, data from big`).length).toBe(280)

				let [rows, bytes] = [0, 0]
				for await (const row of app
					.table<{ id: number; data: Uint8Array }>('big')
					.orderBy('id')
					.each()) {
					rows++
					expect(row.id).toBe(rows)
					bytes += row.data.length
				}
				expect([rows, bytes]).toEqual([280, 280 * 262144])
				let raw = 0
				for await (const row of app.each<{ data: Uint8Array }>`select data from big`) {
					raw += row.data.length
				}
				expect(raw).toBe(280 * 262144)
				await app.exec('drop table big')
			},
			HEAVY_WRITE,
		)

		// contract: WIRE-10
		test('queries a signal aborts stop on the server, and the next one answers at once', async () => {
			// more queries of minutes than the server has threads and the file readers
			const slow =
				'with recursive c(x) as (select 1 union all select x + 1 from c where x < 1000000000) select count(*) from c'
			const visitor = new AbortController()
			const panels = withSignal(visitor.signal, () =>
				Array.from({ length: 20 }, () => caught(app.scalar<number>(slow))),
			)
			await sleep(100)
			visitor.abort()
			for (const err of await Promise.all(panels)) {
				expect(err).toBeInstanceOf(CancelledError)
			}
			const timedOut = await caught(
				withSignal(AbortSignal.timeout(100), () => app.scalar<number>(slow)),
			)
			expect(timedOut).toBeInstanceOf(CancelledError)
			const next = performance.now()
			expect(await app.scalar<number>`select 1`).toBe(1)
			expect(performance.now() - next).toBeLessThan(2000)
		})

		test('a statement gives by its columns what it gives by its rows', async () => {
			await app.exec`create table samples (ts integer not null, cpu real, hits integer, host text, raw blob) strict`
			await app.batch([
				sql`insert into samples values (${1000}, ${0.5}, ${7}, ${'a'}, ${new Uint8Array([1])})`,
				sql`insert into samples values (${2000}, ${null}, ${null}, ${null}, ${null})`,
				sql`insert into samples values (${3000}, ${2.5}, ${9}, ${'c'}, ${null})`,
			])
			interface Sample {
				ts: number
				cpu: number | null
				hits: number | null
				host: string | null
				raw: Uint8Array | null
				either: number
			}

			const read = sql`select ts, cpu, hits, host, raw, coalesce(cpu, 0) as either from samples order by ts`
			const columns = await app.columns<Sample>(read)
			expect<unknown>(columns).toEqual({
				ts: [1000, 2000, 3000],
				cpu: [0.5, null, 2.5],
				hits: [7, null, 9],
				host: ['a', null, 'c'],
				raw: [new Uint8Array([1]), null, null],
				// an INTEGER beside REALs
				either: [0.5, 0, 2.5],
			})
			const rows = await app.all<Sample>(read)
			for (const [name, column] of Object.entries(columns)) {
				expect(Array.isArray(column)).toBe(true)
				expect<unknown>(column).toEqual(rows.map(row => row[name as keyof Sample]))
			}

			const written =
				await app.columns`insert into samples (ts, cpu) values (${4000}, ${4.5}) returning ts, cpu`
			expect<unknown>(written).toEqual({ ts: [4000], cpu: [4.5] })
			const twice = await caught(app.columns`select ts, ts from samples`)
			expect(twice).toBeInstanceOf(InvalidError)
			expect((twice as Error).message).toContain('two columns named ts')
		})

		// contract: SQL-17, SQL-20
		test('a mirror answers what was added, changed and gone, and its guard writes nothing', async () => {
			await app.exec`create table works (course_id integer, id text, title text, grade real, gone_at integer, primary key (course_id, id))`
			interface Work {
				course_id: number
				id: string
				title: string
				grade: number | null
			}
			const works = app.mirror<Work>('works', {
				key: ['course_id', 'id'],
				gone: 'gone_at',
				changeOn: ['grade'],
			})
			const work = (id: string, grade: number | null, title = 'Essay'): Work => ({
				course_id: 1,
				id,
				title,
				grade,
			})
			const first = await works.replace({ course_id: 1 }, [
				work('a', 4),
				work('b', null),
				work('c', 3),
			])
			expect(first).toEqual({
				added: [{ after: work('a', 4) }, { after: work('b', null) }, { after: work('c', 3) }],
				changed: [],
				gone: [],
				same: 0,
				suspect: false,
				tag: first.tag,
			})

			const diff = await works.replace({ course_id: 1 }, [
				work('a', 4, 'Essay (v2)'),
				work('b', 5),
				work('d', null),
			])
			expect(diff.added).toEqual([{ after: work('d', null) }])
			expect(diff.changed).toEqual([{ before: work('b', null), after: work('b', 5) }])
			expect(diff.gone).toEqual([work('c', 3)])
			expect([diff.same, diff.suspect]).toEqual([1, false])
			const marked = await app.scalar<number | null>`select gone_at from works where id = 'c'`
			expect(typeof marked).toBe('number')
			expect(await app.scalar<string>`select title from works where id = 'a'`).toBe('Essay')

			const held = await works.replace({ course_id: 1 }, [], { minKept: 0.5 })
			expect([held.gone.length, held.suspect]).toEqual([3, true])
			expect(await app.scalar<number>`select count(*) from works where gone_at is null`).toBe(3)

			const upserted = await works.upsert([work('e', 1)])
			expect([upserted.added, upserted.gone]).toEqual([[{ after: work('e', 1) }], []])
			const outside = await caught(works.replace({ course_id: 2 }, [work('a', 4)]))
			expect(outside).toBeInstanceOf(InvalidError)
			expect((outside as Error).message).toContain(
				'sql app: mirror works: row (course_id 1, id "a")',
			)
			const inside = await caught(app.tx(async () => works.upsert([work('f', 1)])))
			expect(inside).toBeInstanceOf(InvalidError)
			await app.exec('drop table works')
		})

		interface Price {
			shop: number
			sku: string
			price: number
		}
		const price = (sku: string, price = 10): Price => ({ shop: 1, sku, price })
		const prices = async () => {
			await app.exec`create table prices (shop integer, sku text, price integer, gone_at integer, primary key (shop, sku))`
			const mirror = app.mirror<Price>('prices', { key: ['shop', 'sku'], gone: 'gone_at' })
			await mirror.replace({ shop: 1 }, [price('a'), price('b'), price('c')])
			return mirror
		}

		// contract: SQL-51
		test('a diff writes nothing, and ifSame writes the difference it showed or none', async () => {
			const mirror = await prices()
			await mirror.replace({ shop: 1 }, [price('a'), price('b')]) // c is marked gone
			const list = [price('a', 11), price('c', 12), price('d')]
			const plan = await mirror.diff({ shop: 1 }, list)
			expect(plan.added).toEqual([
				{ after: price('d') },
				{ before: price('c'), after: price('c', 12) },
			])
			expect(plan.changed).toEqual([{ before: price('a'), after: price('a', 11) }])
			expect(plan.gone).toEqual([price('b')])
			expect(await app.scalar<number>`select max(price) from prices`).toBe(10)
			expect((await mirror.diff({ shop: 1 }, [], { minKept: 0.5 })).suspect).toBe(true)

			await app.exec`update prices set price = 9 where sku = 'b'`
			const moved = await caught(mirror.replace({ shop: 1 }, list, { ifSame: plan }))
			expect(moved).toBeInstanceOf(ConflictError)
			expect(await app.scalar<number>`select max(price) from prices`).toBe(10)
			const { tag } = await mirror.diff({ shop: 1 }, list)
			expect((await mirror.replace({ shop: 1 }, list, { ifSame: tag })).tag).toBe(tag)
			await app.exec`drop table prices`
		})

		// contract: SQL-52
		test('an upsert marks the keys it is given gone in the same write', async () => {
			const mirror = await prices()
			const keys = [{ shop: 1, sku: 'b' }, [1, 'c'], { shop: 1, sku: 'never' }] as const
			const diff = await mirror.upsert([price('a', 11)], { gone: keys })
			expect([diff.changed.length, diff.gone]).toEqual([1, [price('b'), price('c')]])
			const both = await caught(mirror.upsert([price('a')], { gone: [price('a')] }))
			expect(both).toBeInstanceOf(InvalidError)
			expect((both as Error).message).toContain('given among the rows, and among the gone')
			const short = await caught(mirror.upsert([], { gone: [{ shop: 1 }] }))
			expect((short as Error).message).toContain(
				'gone key 1: it carries no column "sku" of the key',
			)
			await app.exec`drop table prices`
		})

		// contract: SQL-50
		test(
			'a mirror in a transaction commits with its rows, whatever its list weighs',
			async () => {
				const mirror = await prices()
				await app.exec`create table syncs (shop integer primary key, cursor text)`
				const failed = await caught(
					app.tx(async tx => {
						await tx.with(mirror).replace({ shop: 1 }, [])
						await tx.exec`insert into syncs values (1, 'page-1')`
						throw new InvalidError('stop')
					}),
				)
				expect(failed).toBeInstanceOf(InvalidError)
				expect(await app.scalar<number>`select count(*) from prices where gone_at is null`).toBe(3)

				const long = 'x'.repeat(160)
				const many = Array.from({ length: 20_000 }, (_, n) => price(`${n}:${long}`)) // ~4 MB, past one DATA
				const [diff, gone] = await app.tx(async tx => {
					const inside = tx.with(mirror)
					const plan = await inside.diff({ shop: 1 }, many)
					// two at once: neither takes the other's parts
					const [diff, other] = await Promise.all([
						inside.replace({ shop: 1 }, many, { ifSame: plan }),
						inside.upsert(many.map(row => ({ ...row, shop: 2 }))),
					])
					expect(other.added.length).toBe(20_000)
					const gone = await inside.upsert([], { gone: many })
					await tx.exec`insert into syncs values (1, 'page-2')`
					return [diff, gone]
				})
				expect([diff?.added.length, diff?.gone.length]).toEqual([20_000, 3])
				expect(gone?.gone.length).toBe(20_000)
				expect(await app.scalar<string>`select cursor from syncs`).toBe('page-2')
				const other = await store.database('other')
				const outside = await caught(other.tx(async tx => tx.with(mirror).upsert([])))
				expect((outside as Error).message).toContain('mirror prices: kept in sql app')
				await app.exec`drop table prices`
				await app.exec`drop table syncs`
			},
			HEAVY_WRITE,
		)

		test('a mirror reads its answer by the types it opens with, as a table does', async () => {
			await app.exec`create table chores (id text primary key, done integer, due integer, tags text)`
			interface Chore {
				id: string
				done: boolean
				due: Date
				tags: string[]
			}
			const chores = app.mirror<Chore>('chores', {
				key: 'id',
				types: { done: 'bool', due: 'time', tags: 'json' },
			})
			const chore = (done: boolean): Chore => ({
				id: 'c1',
				done,
				due: new Date(1_000),
				tags: ['home'],
			})
			expect((await chores.replace({}, [chore(false)])).added).toEqual([{ after: chore(false) }])
			const diff = await chores.replace({}, [chore(true)])
			expect(diff.changed).toEqual([{ before: chore(false), after: chore(true) }])
			expect((await chores.replace({}, [chore(true)])).same).toBe(1)
			expect((await chores.replace({}, [])).gone).toEqual([chore(true)])
			await app.exec('drop table chores')
		})

		// contract: SQL-16
		// contract: SQL-28
		test('a reader joins two databases by their names, and neither writes nor reads inside a transaction of one', async () => {
			const lms = await store.database('lms')
			const university = await store.database('university')
			await lms.exec`create table enrolments (user_id integer, course_id integer) strict`
			await university.exec`create table courses (id integer primary key, title text) strict`
			await university.exec`insert into courses values (1, 'Algebra'), (2, 'Physics')`
			await lms.exec`insert into enrolments values (7, 2), (7, 1), (8, 1)`
			const both = store.reader([lms, university])
			const of = (user: number) =>
				sql`select c.title from lms.enrolments e join university.courses c on c.id = e.course_id
					where e.user_id = ${user} order by c.title`
			expect(await both.all<{ title: string }>(of(7))).toEqual([
				{ title: 'Algebra' },
				{ title: 'Physics' },
			])
			expect(await both.one<{ title: string }>(of(8))).toEqual({ title: 'Algebra' })
			expect(await both.scalar<number>`select count(*) from university.courses`).toBe(2)
			expect(await both.columns<{ title: string }>(of(7))).toEqual({
				title: ['Algebra', 'Physics'],
			})
			expect(await both.describe(of(7))).toEqual([
				{
					name: 'title',
					type: 'TEXT',
					nullable: true,
					table: 'university.courses',
					column: 'title',
				},
			])
			expect(await Array.fromAsync(both.each<{ title: string }>(of(7)))).toHaveLength(2)

			const written = await caught(both.all`delete from lms.enrolments returning user_id`)
			expect(written).toBeInstanceOf(InvalidError)
			expect((written as Error).message).toContain('only reads')
			await university.tx(async () => {
				expect(await caught(both.all(of(7)))).toBeInstanceOf(InvalidError)
			})
			expect(await lms.scalar<number>`select count(*) from enrolments`).toBe(3)
		})

		test('describe names the columns of a statement that answers no row, in its order', async () => {
			const columns =
				await app.describe`select host, ts, cpu * 2 as twice from samples where ts = ${-1}`
			const ts = { name: 'ts', type: 'INTEGER', nullable: false, table: 'samples', column: 'ts' }
			expect(columns).toEqual([
				{ name: 'host', type: 'TEXT', nullable: true, table: 'samples', column: 'host' },
				ts,
				{ name: 'twice', nullable: true },
			])
			expect(
				await app.all`select host, ts, cpu * 2 as twice from samples where ts = ${-1}`,
			).toEqual([])
			// the ?s' values are not read
			expect(await app.describe('select ts from samples where ts = ?')).toEqual([ts])
			// contract: SQL-38
			const made =
				await app.describe`select max(ts) as last, count(*) as rows, ${1} as given from samples`
			expect(made).toEqual([
				{ name: 'last', nullable: true },
				{ name: 'rows', nullable: false },
				{ name: 'given' },
			])
			const writes = await caught(app.describe`delete from samples returning ts`)
			expect(writes).toBeInstanceOf(InvalidError)
			expect(await app.scalar<number>`select count(*) from samples`).toBeGreaterThan(0)
			const mistyped = await caught(app.describe`select tss from samples`)
			expect(mistyped).toBeInstanceOf(InvalidError)
			expect((mistyped as Error).message).toContain('no such column: tss')
		})

		test('a column of no value is an array as any other, and an integer past 2^53 a bigint', async () => {
			const none = await app.columns`select ts, cpu, host, cpu + 1 as more from samples where 0`
			expect<unknown>(none).toEqual({ ts: [], cpu: [], host: [], more: [] })
			const nulls =
				await app.columns`select cpu, hits, host, cpu + 1 as more from samples where ts = 2000`
			expect<unknown>(nulls).toEqual({ cpu: [null], hits: [null], host: [null], more: [null] })

			const edges = await app.columns`
				select 9007199254740991 as most, -9007199254740991 as least, -9007199254740992 as below`
			expect<unknown>(edges).toEqual({
				most: [Number.MAX_SAFE_INTEGER],
				least: [Number.MIN_SAFE_INTEGER],
				below: [-9007199254740992n],
			})
			// a row's integer is a number as far as a number holds it, in every size it travels in
			const sizes = [0, 127, 128, 65_535, 65_536, 4_294_967_295, 4_294_967_296, 1_700_000_000_000]
			const signed = [
				...sizes,
				...sizes.map(size => -size),
				-32,
				-33,
				-129,
				-32_769,
				-2_147_483_649,
			]
			const exact = [...signed, Number.MAX_SAFE_INTEGER, Number.MIN_SAFE_INTEGER]
			const past = [
				9007199254740992n,
				-9007199254740992n,
				9223372036854775807n,
				-9223372036854775808n,
			]
			for (const integer of [...exact, ...past]) {
				expect<unknown>(await app.scalar`select ${integer}`).toBe(integer)
			}
			const late = sql`select case ts when 1000 then null when 3000 then 9007199254740993 else ts end as late
				from samples where ts <= 3000 order by ts`
			expect<unknown>(await app.columns(late)).toEqual({ late: [null, 2000, 9007199254740993n] })
			expect((await app.all(late)).map(row => row.late)).toEqual([null, 2000, 9007199254740993n])
		})

		test('columns past one message come in parts, and are whole', async () => {
			const rows = 150_000
			const columns = await app.columns<{
				i: number
				half: number
				even: number | null
				name: string
			}>`with recursive n(i) as (select 1 union all select i + 1 from n where i < ${rows})
				select i, i / 2.0 as half, iif(i % 2, null, i) as even, 'r' || i as name from n`
			expect(Object.values(columns).map(column => column.length)).toEqual([rows, rows, rows, rows])
			for (const row of [0, 1, 77, 65_535, 65_536, 149_998, 149_999]) {
				expect(columns.i[row]).toBe(row + 1)
				expect(columns.half[row]).toBe((row + 1) / 2)
				expect(columns.even[row]).toBe(row % 2 === 0 ? null : row + 1)
				expect(columns.name[row]).toBe(`r${row + 1}`)
			}
			// no row was left unfilled between two parts
			expect(columns.half.findIndex(half => half === undefined)).toBe(-1)
		})

		// The store's memory alone bounds a call's rows, 256 MiB here, 1 GiB
		// a server on the network holds: 64 MiB were once the most a call read.
		test('a query reads rows past 64 MiB whole, and one row past a message is a limit', async () => {
			const rows = sql`with recursive n(i) as (select 1 union all select i + 1 from n where i < 280)
				select i, zeroblob(262144) as data from n`
			expect((await app.all(rows)).length).toBe(280)
			expect((await app.columns<{ i: number; data: Uint8Array }>(rows)).data.length).toBe(280)
			// a row is sent in one part of a message, whatever the store's memory holds
			const error = await caught(app.all`select zeroblob(70 * 1024 * 1024)`)
			expect(error).toBeInstanceOf(LimitError)
			const limit = error as LimitError
			expect(limit.limit).toBe('row bytes')
			expect(limit.wanted).toBeGreaterThan(70 * 1024 * 1024)
		})

		interface Typed {
			id: string
			author_id: number
			title: string
			done: boolean
			tags: string[]
			created_at: Date
			raw: Uint8Array | null
		}
		const types = { done: 'bool', tags: 'json', created_at: 'time' } as const

		test('a table inserts rows and gives them back in their types', async () => {
			const notes = app.table<Typed>('notes', { types })
			const at = new Date(1_791_547_200_123)
			const note = await notes.insert({
				id: 'tb1',
				author_id: 5,
				title: 'Buy milk',
				done: false,
				tags: ['home'],
				created_at: at,
			})
			expect(note).toEqual({
				id: 'tb1',
				author_id: 5,
				title: 'Buy milk',
				done: false,
				tags: ['home'],
				created_at: at,
				raw: null,
			})
			const two = await notes.insert([
				{ id: 'tb2', author_id: 5, title: 'Call mom', done: true, tags: [], created_at: at },
				{ id: 'tb3', author_id: 5, title: 'Read', done: false, tags: ['books'], created_at: at },
			])
			expect(two.map(row => row.done)).toEqual([true, false])
			expect(await notes.where({ author_id: 5, done: false }).count()).toBe(2)
			const titles = await notes
				.where({ author_id: 5 })
				.orderBy('id', 'desc')
				.select<{ title: string }>('title')
				.all()
			expect(titles).toEqual([{ title: 'Read' }, { title: 'Call mom' }, { title: 'Buy milk' }])
			const taken = await caught(
				notes.insert({ id: 'tb1', author_id: 5, title: 'again', created_at: at }),
			)
			expect(taken).toBeInstanceOf(ConflictError)
			let seen = 0
			for await (const row of notes.where({ author_id: 5 }).where(sql.has('tags', 'home')).each()) {
				expect(row.tags).toEqual(['home'])
				seen++
			}
			expect(seen).toBe(1)
		})

		// contract: SQL-26
		test(
			'a replace past one message goes in parts, and a run writes only at its commit',
			async () => {
				await app.exec`create table items (id text primary key, course_id integer not null, name text not null)`
				interface Item {
					id: string
					course_id: number
					name: string
				}
				const items = app.mirror<Item>('items', { key: 'id' })
				const item = (n: number, name = `Lecture ${n}: ${'x'.repeat(160)}`): Item => ({
					id: `a:${n}`,
					course_id: 1,
					name,
				})
				const rows = Array.from({ length: 20_000 }, (_, n) => item(n))
				const first = await items.replace({ course_id: 1 }, rows) // ~4 MB, past one 2 MiB message
				expect([first.added.length, first.gone.length]).toEqual([20_000, 0])
				expect(first.added[19_999]).toEqual({ after: item(19_999) })
				const again = await items.replace({ course_id: 1 }, rows.slice(1))
				expect([again.same, again.gone]).toEqual([19_999, [item(0)]])

				const run = items.begin({ course_id: 1 })
				await run.add(rows.slice(0, 2))
				await run.add([item(2, 'renamed')])
				expect(await app.scalar<number>`select count(*) from items`).toBe(19_999) // no part writes the table
				const diff = await run.commit()
				expect(diff.added).toEqual([{ after: item(0) }])
				expect(diff.changed).toEqual([{ before: item(2), after: item(2, 'renamed') }])
				expect([diff.same, diff.gone.length]).toEqual([1, 19_997])
				expect(await caught(run.add([item(3)]))).toBeInstanceOf(InvalidError)

				const closed = items.begin({ course_id: 1 })
				await closed.add([item(9)])
				await closed.close()
				expect(await app.scalar<number>`select count(*) from items`).toBe(3) // a run closed wrote nothing
				await app.exec`drop table items`
			},
			HEAVY_WRITE,
		)

		test('an update or a delete changes what its condition says, and refuses every row', async () => {
			const notes = app.table<Typed>('notes', { types })
			await notes.insert({ id: 'ud1', author_id: 6, title: 'a', created_at: new Date() })
			await notes.insert({ id: 'ud2', author_id: 6, title: 'b', created_at: new Date() })
			const updated = await notes
				.where({ id: 'ud1' })
				.update({ done: true, title: sql`title || '!'` })
			expect(updated.changes).toBe(1)
			expect(await notes.where({ id: 'ud1' }).one()).toMatchObject({ done: true, title: 'a!' })

			expect(await caught(notes.delete())).toBeInstanceOf(InvalidError)
			expect(await caught(notes.where({}).delete())).toBeInstanceOf(InvalidError)
			expect(await caught(notes.where(sql.and()).update({ title: 'x' }))).toBeInstanceOf(
				InvalidError,
			)
			expect(() => notes.where({ author_id: undefined })).toThrow(InvalidError)
			expect(
				await caught(notes.where({ id: 'ud1' }).update({ title: undefined as unknown as string })),
			).toBeInstanceOf(InvalidError)
			expect((await notes.where({ author_id: 6, done: true }).delete()).changes).toBe(1)
			expect(await notes.where({ author_id: 6 }).count()).toBe(1)
		})

		// contract: SQL-21, SQL-23, SQL-24
		test('a second writer from the old version is refused, and a deleted row is gone from the handle', async () => {
			const tasks = sp.table<Task>('tasks', { deleted: 'deleted_at', version: 'version' })
			await tasks.insert({ id: 1, title: 'first' })
			const one = tasks.where({ id: 1 })
			const seen = (await one.one())!.version
			expect((await one.update({ title: 'from a' }, { ifVersion: seen })).changes).toBe(1)
			const b = await caught(one.update({ title: 'from b' }, { ifVersion: seen }))
			expect(b).toBeInstanceOf(ConflictError)
			expect((b as Error).message).toBe('sql sp: table tasks: the row is at version 1, not 0')
			expect((await one.one())?.title).toBe('from a')

			expect((await one.delete()).changes).toBe(1)
			expect(await tasks.count()).toBe(0)
			expect(await one.one()).toBeUndefined()
			const marked = await tasks.withDeleted().where({ id: 1 }).one()
			expect(marked?.version).toBe(2)
			expect(typeof marked?.deleted_at).toBe('number')
			expect((await one.restore()).changes).toBe(1)
			expect((await one.one())?.version).toBe(3)
			expect(await sp.scalar<number>`select count(*) from tasks`).toBe(1)
			await sp.exec`delete from tasks`
		})

		// contract: SQL-21, SQL-22
		test('every call of a handle with a deleted column passes the marked rows by unless asked', async () => {
			const tasks = sp.table<Task>('tasks', { deleted: 'deleted_at' })
			await tasks.insert([
				{ id: 1, title: 'a' },
				{ id: 2, title: 'b' },
				{ id: 3, title: 'c' },
			])
			expect((await tasks.where({ id: 2 }).delete()).changes).toBe(1)
			expect((await tasks.where({ id: 2 }).delete()).changes).toBe(0)
			const byId = tasks.orderBy('id')
			const titles = (rows: Task[]) => rows.map(row => row.title)
			expect(titles(await byId.all())).toEqual(['a', 'c'])
			expect(titles((await byId.list({ limit: 10 })).items)).toEqual(['a', 'c'])
			const walked: Task[] = []
			for await (const row of byId.each()) walked.push(row)
			expect(titles(walked)).toEqual(['a', 'c'])
			expect((await tasks.where('id > ?', 0).update({ title: 'x' })).changes).toBe(2)
			expect((await tasks.where({ id: 2 }).update({ title: 'x' })).changes).toBe(0)
			expect(titles(await tasks.deletedOnly().all())).toEqual(['b'])
			expect(await tasks.withDeleted().count()).toBe(3)

			const live = await caught(tasks.where('id > ?', 0).purge())
			expect(live).toBeInstanceOf(InvalidError)
			expect((live as Error).message).toContain('sql sp: table tasks: a purge deletes for good')
			expect((await tasks.deletedOnly().where('id > ?', 0).purge()).changes).toBe(1)
			await tasks.where({ id: 3 }).delete()
			expect((await tasks.withDeleted().where('id > ?', 0).purge()).changes).toBe(2)
			expect(() => sp.table<Task>('tasks').withDeleted()).toThrow(InvalidError)
		})

		// contract: SQL-21, SQL-24
		test('an insert starts a row at version 0, and a marked row keeps its key from an insert', async () => {
			const tasks = sp.table<Task>('tasks', { deleted: 'deleted_at', version: 'version' })
			expect((await tasks.insert({ id: 1, title: 'a', version: 7 })).version).toBe(0)
			const upserted = await tasks.upsert(
				{ id: 2, title: 'b', version: 5 },
				{ conflict: 'id', update: ['title'] },
			)
			expect(upserted?.version).toBe(0)
			await tasks.where({ id: 1 }).delete()
			expect(await caught(tasks.insert({ id: 1, title: 'again' }))).toBeInstanceOf(ConflictError)
			const back = await tasks.upsert(
				{ id: 1, title: 'again' },
				{ conflict: 'id', update: ['title'] },
			)
			expect([back?.title, back?.deleted_at]).toEqual(['again', null])
			await sp.exec`delete from tasks`
		})

		// contract: SQL-23, SQL-24
		test('an upsert onto a marked row brings it back, and an ifVersion writes every row or none', async () => {
			const tasks = sp.table<Task>('tasks', { deleted: 'deleted_at', version: 'version' })
			await tasks.insert([
				{ id: 1, title: 'a' },
				{ id: 2, title: 'b' },
			])
			await tasks.where({ id: 1 }).delete()
			const back = await tasks.upsert(
				{ id: 1, title: 'back' },
				{ conflict: 'id', update: ['title'] },
			)
			expect([back?.title, back?.deleted_at, back?.version]).toEqual(['back', null, 2])
			expect(
				await caught(tasks.upsert({ id: 1, version: 5 }, { conflict: 'id', update: ['version'] })),
			).toBeInstanceOf(InvalidError)
			expect(await caught(tasks.where({ id: 1 }).update({ version: 9 }))).toBeInstanceOf(
				InvalidError,
			)

			const both = tasks.where({ id: [1, 2] })
			const refused = await caught(both.update({ title: 'z' }, { ifVersion: 0 }))
			expect((refused as Error).message).toBe('sql sp: table tasks: the row is at version 2, not 0')
			expect((await tasks.where({ id: 2 }).one())?.title).toBe('b')
			await tasks.where({ id: 2 }).update({ title: 'b2' })
			await tasks.where({ id: 2 }).update({ title: 'b3' })
			expect((await both.update({ title: 'z' }, { ifVersion: 2 })).changes).toBe(2)
			expect((await tasks.where({ id: 9 }).update({ title: 'z' }, { ifVersion: 0 })).changes).toBe(
				0,
			)
			const plain = sp.table<Task>('tasks').where({ id: 1 })
			expect(await caught(plain.update({ title: 'z' }, { ifVersion: 3 }))).toBeInstanceOf(
				InvalidError,
			)

			await sp.tx(async tx => {
				const inside = tx.table<Task>('tasks', { deleted: 'deleted_at', version: 'version' })
				const one = inside.where({ id: 1 })
				expect((await one.update({ title: 'in tx' }, { ifVersion: 3 })).changes).toBe(1)
				expect(await caught(one.delete({ ifVersion: 3 }))).toBeInstanceOf(ConflictError)
				expect((await one.delete({ ifVersion: 4 })).changes).toBe(1)
			})
			expect((await tasks.deletedOnly().where({ id: 1 }).one())?.title).toBe('in tx')
			await sp.exec`delete from tasks`
		})

		// contract: SQL-29
		test('every edit of a handle keeps the row as it was, as the table reads one, and when', async () => {
			const db = await store.database('past', { migrations: { '0001_past.sql': PAST } })
			const tasks = db.table<Versioned>('tasks', {
				...tracked,
				history: { table: 'tasks_history' },
			})
			await tasks.insert({ id: 1, title: 'v0' })
			expect(await tasks.history(1)).toEqual([])
			const one = tasks.where({ id: 1 })
			const started = Date.now()
			await one.update({ title: 'v1', done: true })
			await one.update({ title: 'v2' }, { ifVersion: 1 })
			await one.delete()
			await one.restore()
			const back = await tasks.upsert({ id: 1, title: 'v5' }, { conflict: 'id', update: ['title'] })
			expect(back?.version).toBe(5)

			const past = await tasks.history(1)
			expect(versions(past)).toEqual([
				[4, 'v2'],
				[3, 'v2'],
				[2, 'v2'],
				[1, 'v1'],
				[0, 'v0'],
			])
			expect(past.map(({ row }) => row.done)).toEqual([true, true, true, true, false])
			expect(past[1]?.row.deleted_at).toBeInstanceOf(Date)
			expect(past[2]?.row.deleted_at).toBeNull()
			expect(past[0]?.row).not.toHaveProperty('changed_at')
			for (const { at } of past) {
				expect(at).toBeInstanceOf(Date)
				expect(Math.abs(at.getTime() - started)).toBeLessThan(60_000)
			}

			await db.exec`update tasks set title = 'by hand' where id = 1`
			await db.batch([sql`update tasks set title = 'in a batch' where id = 1`])
			expect(versions(await tasks.history(1))[0]).toEqual([6, 'by hand'])
			await one.update({ title: 'v8' })
			expect(versions(await tasks.history(1)).slice(0, 2)).toEqual([
				[7, 'in a batch'],
				[6, 'by hand'],
			])
		})

		// contract: SQL-29
		test('an edit that conflicts, meets no row or rolls back keeps nothing', async () => {
			const db = await store.database('past', { migrations: { '0001_past.sql': PAST } })
			const options = { ...tracked, history: { table: 'tasks_history' } }
			const tasks = db.table<Versioned>('tasks', options)
			await tasks.insert({ id: 20, title: 'v0' })
			const one = tasks.where({ id: 20 })
			expect(await caught(one.update({ title: 'late' }, { ifVersion: 7 }))).toBeInstanceOf(
				ConflictError,
			)
			expect((await tasks.where({ id: 21 }).update({ title: 'no one' })).changes).toBe(0)
			const undone = await caught(
				db.tx(async tx => {
					const inside = tx.table<Versioned>('tasks', options)
					await inside.where({ id: 20 }).update({ title: 'undone' }, { ifVersion: 0 })
					await inside.upsert({ id: 20, title: 'too' }, { conflict: 'id', update: ['title'] })
					expect(versions(await inside.history(20))).toEqual([
						[1, 'undone'],
						[0, 'v0'],
					])
					throw new Error('changed my mind')
				}),
			)
			expect((undone as Error).message).toBe('changed my mind')
			expect(await tasks.history(20)).toEqual([])
			await db.tx(async tx => {
				await tx.table<Versioned>('tasks', options).where({ id: 20 }).delete()
			})
			expect(versions(await tasks.history(20))).toEqual([[0, 'v0']])
		})

		// contract: SQL-30
		test('a history holds the newest versions of each row, and a row deleted for good takes its own', async () => {
			const db = await store.database('past', { migrations: { '0001_past.sql': PAST } })
			const history = { table: 'tasks_history', keep: 3 }
			const tasks = db.table<Versioned>('tasks', { ...tracked, history })
			await tasks.insert([
				{ id: 30, title: 'v0' },
				{ id: 31, title: 'v0' },
			])
			for (let edit = 1; edit <= 5; edit++) {
				const both = await tasks.where({ id: [30, 31] }).update({ title: `v${edit}` })
				expect(both.changes).toBe(2)
			}
			const newest = [
				[4, 'v4'],
				[3, 'v3'],
				[2, 'v2'],
			]
			expect(versions(await tasks.history(30))).toEqual(newest)
			expect(versions(await tasks.history(31))).toEqual(newest)

			await tasks.where({ id: 30 }).delete()
			expect(await tasks.history(30)).toHaveLength(3)
			expect((await tasks.deletedOnly().where({ id: 30 }).purge()).changes).toBe(1)
			expect(await tasks.history(30)).toEqual([])
			expect(await tasks.history(31)).toHaveLength(3)
			const unmarked = db.table<Versioned>('tasks', { version: 'version', history })
			expect((await unmarked.where({ id: 31 }).delete()).changes).toBe(1)
			expect(await tasks.history(31)).toEqual([])
		})

		test('the history of a key of several columns takes their values in its order', async () => {
			const db = await store.database('past', { migrations: { '0001_past.sql': PAST } })
			const grades = db.table<{ student: string; course: number; mark: number }>('grades', {
				version: 'version',
				history: { table: 'grades_history' },
			})
			await grades.insert({ student: 'ada', course: 7, mark: 3 })
			await grades.where({ student: 'ada' }).update({ mark: 5 })
			expect((await grades.history(7, 'ada')).map(({ row }) => row.mark)).toEqual([3])
			expect(await grades.history(8, 'ada')).toEqual([])
			const short = await caught(grades.history(7))
			expect(short).toBeInstanceOf(InvalidError)
			expect((short as Error).message).toBe(
				'sql past: table grades: its key is (course, student), and history was given 1 values',
			)
		})

		// contract: SQL-31
		test('a history that cannot hold its table, and an edit whose author is unsaid, are refused', async () => {
			const db = await store.database('lacking', { migrations: { '0001_past.sql': PAST } })
			const open = (options: TableOptions) => db.table<Versioned>('tasks', options)
			const tasks = open({
				version: 'version',
				history: { table: 'tasks_history', by: 'updated_by' },
			})
			await tasks.insert({ id: 1, title: 'v0', updated_by: 'ann' })
			const one = tasks.where({ id: 1 })
			const unsaid = async (edit: Promise<unknown>, why: string) => {
				const error = await caught(edit)
				expect(error).toBeInstanceOf(InvalidError)
				expect((error as Error).message).toBe(
					`sql lacking: table tasks: ${why} sets updated_by, who makes it: the history tells versions by it`,
				)
			}
			await unsaid(one.update({ title: 'whose?' }), 'an update')
			const whose = { id: 1, title: 'whose?', updated_by: 'ben' }
			await unsaid(tasks.upsert(whose, { conflict: 'id', update: ['title'] }), 'an upsert')

			await db.exec`alter table tasks add column priority integer`
			const lacks = await caught(one.update({ title: 'v1', updated_by: 'ben' }))
			expect(lacks).toBeInstanceOf(InvalidError)
			expect((lacks as Error).message).toContain(
				'table tasks: its history tasks_history has no column priority: add it in a migration',
			)
			expect(await db.scalar<string>`select title from tasks`).toBe('v0')
			expect(await db.scalar<number>`select count(*) from tasks_history`).toBe(0)

			const history = { table: 'tasks_history' }
			expect(() => open({ history })).toThrow('open the table with a version column')
			for (const keep of [0, -1, 1.5]) {
				expect(() => open({ version: 'version', history: { ...history, keep } })).toThrow(
					'a history keeps 1 version at least',
				)
			}
			expect(() => open({ version: 'version', history: { table: '' } })).toThrow(InvalidError)
			const none = await caught(open({ version: 'version' }).history(1))
			expect((none as Error).message).toContain('open the table with the history option')
		})

		test('an upsert sets only what it names, on the row its owner holds', async () => {
			const notes = app.table<Typed>('notes', { types })
			const options = { conflict: 'id', update: ['title'] as const, where: { author_id: 1 } }
			const made = await notes.upsert(
				{ id: 'up1', author_id: 1, title: 'mine', created_at: new Date() },
				options,
			)
			expect(made?.title).toBe('mine')
			const changed = await notes.upsert(
				{ id: 'up1', author_id: 1, title: 'still mine', done: true },
				options,
			)
			expect([changed?.title, changed?.done]).toEqual(['still mine', false])
			const stolen = await notes.upsert(
				{ id: 'up1', author_id: 2, title: 'stolen' },
				{ ...options, where: { author_id: 2 } },
			)
			expect(stolen).toBeUndefined()
			expect((await notes.where({ id: 'up1' }).one())?.title).toBe('still mine')
		})

		// contract: SQL-15
		test('an upsert of rows writes every row or none, in one statement', async () => {
			const notes = app.table<Typed>('notes', { types })
			const owners = (author: number) =>
				({ conflict: 'id', update: ['title'] as const, where: { author_id: author } }) as const
			await notes.insert([
				{ id: 'ul1', author_id: 1, title: 'mine' },
				{ id: 'ul2', author_id: 2, title: 'theirs' },
			])
			const written = await notes.upsert(
				[
					{ id: 'ul1', author_id: 1, title: 'still mine' },
					{ id: 'ul2', author_id: 1, title: 'stolen' },
					{ id: 'ul3', author_id: 1, title: 'new' },
				],
				owners(1),
			)
			expect(written.map(row => row.title)).toEqual(['still mine', 'new'])
			expect((await notes.where({ id: 'ul2' }).one())?.title).toBe('theirs')
			const broken = await caught(
				notes.upsert(
					[
						{ id: 'ul4', author_id: 1, title: 'a' },
						{ id: 'ul5', author_id: 1, title: null as never },
					],
					owners(1),
				),
			)
			expect(broken).toBeInstanceOf(InvalidError)
			expect(await notes.where({ id: 'ul4' }).one()).toBeUndefined()
			expect(await notes.upsert([], owners(1))).toEqual([])
			// a caller without types who leaves out update gets the store's error, not a TypeError
			const unnamed = await caught(
				notes.upsert(
					[{ id: 'ul6', author_id: 1, title: 'a' }] as never,
					{ conflict: ['id'] } as never,
				),
			)
			expect(unnamed).toBeInstanceOf(InvalidError)
			expect((unnamed as Error).message).toContain('the columns its update sets')
			expect(await caught(notes.upsert({ id: 'ul6' } as never, undefined as never))).toBeInstanceOf(
				InvalidError,
			)
		})

		test('a page reads after the last row of the one before, and only its own query', async () => {
			const notes = app.table<Typed>('notes', { types })
			for (let n = 0; n < 5; n++) {
				await notes.insert({
					id: `pg${n}`,
					author_id: 8,
					title: `${n}`,
					created_at: new Date(1000 + Math.floor(n / 2)),
				})
			}
			const query = notes
				.where({ author_id: 8 })
				.orderBy('created_at', 'desc')
				.orderBy('id', 'desc')
			const first = await query.list({ limit: 2 })
			const second = await query.list({ limit: 2, after: first.next })
			const third = await query.list({ limit: 2, after: second.next })
			expect([first, second, third].flatMap(page => page.items.map(row => row.id))).toEqual([
				'pg4',
				'pg3',
				'pg2',
				'pg1',
				'pg0',
			])
			expect(third.next).toBeUndefined()
			const other = notes
				.where({ author_id: 9 })
				.orderBy('created_at', 'desc')
				.orderBy('id', 'desc')
			expect(await caught(other.list({ limit: 2, after: first.next }))).toBeInstanceOf(InvalidError)
		})

		test('pages read on past a null and an infinity in their order', async () => {
			const shop = await store.database('shop', {
				migrations: {
					'0001_orders.sql':
						'create table orders (id integer primary key, shipped_at integer, total real)',
				},
			})
			await shop.exec`insert into orders values (1, null, 1.0), (2, null, 9e999), (3, null, -9e999), (4, 10, 2.0), (5, 20, 9e999)`
			const orders = shop.table<{ id: number }>('orders')
			const paged = async (query: Query<{ id: number }>) => {
				const ids: number[] = []
				let after: string | undefined
				do {
					const page = await query.list({ limit: 2, after })
					ids.push(...page.items.map(row => Number(row.id)))
					after = page.next
				} while (after !== undefined)
				return ids
			}
			expect(await paged(orders.orderBy('shipped_at', 'asc').orderBy('id', 'asc'))).toEqual([
				1, 2, 3, 4, 5,
			])
			expect(await paged(orders.orderBy('shipped_at', 'desc').orderBy('id', 'desc'))).toEqual([
				5, 4, 3, 2, 1,
			])
			expect(await paged(orders.orderBy('total', 'asc').orderBy('id', 'asc'))).toEqual([
				3, 1, 4, 2, 5,
			])
		})

		// contract: SQL-27
		test('pages by an order rows share give every row once, and a unique order skips none past a row gone', async () => {
			const parcels = await store.database('parcels', {
				migrations: {
					'0001_orders.sql':
						'create table orders (id integer primary key, shipped_at integer, weight)',
				},
			})
			// shipped_at: two nulls, five of 10, one of 20, three of 30; weight: an integer and the real that equals it
			await parcels.exec`insert into orders values (1, null, 1), (2, null, 1.0), (3, 10, 1), (4, 10, 1.0), (5, 10, 2),
				(6, 10, 2.0), (7, 10, 2), (8, 20, 3), (9, 30, 3.0), (10, 30, 4), (11, 30, 4.5)`
			const orders = parcels.table<{ id: number }>('orders')
			const paged = async (query: Query<{ id: number }>, limit: number) => {
				const ids: number[] = []
				let pages = 0
				let after: string | undefined
				do {
					const page = await query.list({ limit, after })
					ids.push(...page.items.map(row => Number(row.id)))
					pages++
					after = page.next
				} while (after !== undefined)
				return { ids, pages }
			}
			for (const column of ['shipped_at', 'weight']) {
				for (const direction of ['asc', 'desc'] as const) {
					const query = orders.orderBy(column, direction)
					const whole = (await query.all()).map(row => Number(row.id))
					for (let limit = 1; limit <= 12; limit++) {
						const { ids, pages } = await paged(query, limit)
						expect(ids, `${column} ${direction}, pages of ${limit}`).toEqual(whole)
						// a page has a next only when a row follows it
						expect(pages).toBe(Math.ceil(11 / limit))
					}
				}
			}
			// by a unique column a page starts past its cursor's row, though that row is gone
			const byId = orders.orderBy('id', 'asc')
			const first = await byId.list({ limit: 2 })
			await parcels.exec`delete from orders where id = 2`
			const second = await byId.list({ limit: 2, after: first.next })
			expect(second.items.map(row => Number(row.id))).toEqual([3, 4])
		})

		test('a join reads its first table, a query in a piece is a subquery, and a plan explains it', async () => {
			const library = await store.database('library', {
				migrations: {
					'0001_books.sql': `create table authors (id integer primary key, name text not null, active integer not null) strict;
						create table books (id integer primary key, author_id integer not null, title text not null) strict;`,
				},
			})
			await library.batch([
				sql`insert into authors (id, name, active) values (1, 'Le Guin', 1), (2, 'Lem', 0)`,
				sql`insert into books (id, author_id, title) values (1, 1, 'The Dispossessed'), (2, 2, 'Solaris')`,
			])
			const books = await library
				.table<{ id: number; title: string }>('books as b')
				.join('authors as a', 'a.id = b.author_id')
				.where({ 'a.active': 1 })
				.all()
			expect(books).toEqual([{ id: 1, author_id: 1, title: 'The Dispossessed' } as never])
			const written = library.table('books as b').select('1').where('b.author_id = a.id')
			const writers = await library
				.table<{ name: string }>('authors as a')
				.where(sql`exists ${written}`)
				.orderBy('name')
				.all()
			expect(writers.map(writer => writer.name)).toEqual(['Le Guin', 'Lem'])
			const plan = await library.table('books').where({ author_id: 1 }).explain()
			expect(plan.length).toBeGreaterThan(0)
		})

		test('a table inside a transaction writes with it, and rolls back with it', async () => {
			const refused = await caught(
				app.tx(async tx => {
					await tx
						.table<Typed>('notes', { types })
						.insert({ id: 'tx1', author_id: 4, title: 'a', created_at: new Date() })
					expect(await tx.table('notes').where({ id: 'tx1' }).count()).toBe(1)
					throw new Error('changed my mind')
				}),
			)
			expect((refused as Error).message).toBe('changed my mind')
			expect(await app.table('notes').where({ id: 'tx1' }).count()).toBe(0)
		})

		test('an included query gives each row its rows, every value as it is kept', async () => {
			const db = await store.database('included', {
				migrations: {
					'0001_included.sql': `create table authors (id integer primary key, name text not null) strict;
						create table posts (id integer primary key, author_id integer not null, title text not null,
							score real, big integer, raw blob, done integer not null default 0) strict;`,
				},
			})
			const odd = `it's, (odd)\u0000 "text"`
			await db.exec`insert into authors (id, name) values (1, 'ann'), (2, 'bob'), (3, 'eve')`
			await db.exec`insert into posts (id, author_id, title, score, big, raw, done) values
				(1, 1, 'first', ${0.1 + 0.2}, ${2n ** 60n + 1n}, ${new Uint8Array([0, 255, 39])}, 1),
				(2, 1, ${odd}, 1e308, null, null, 0),
				(3, 1, 'third', null, -5, x'', 0),
				(4, 2, 'only', 2.5, 7, null, 1)`

			interface Post {
				id: number
				title: string
				score: number | null
				big: number | bigint | null
				raw: Uint8Array | null
				done: boolean
			}
			const latest = db
				.table('posts as p', { types: { done: 'bool' } })
				.select<Post>('p.id, p.title, p.score, p.big, p.raw, p.done')
				.where('p.author_id = a.id')
				.orderBy('p.id', 'desc')
				.limit(2)
			const authors = await db
				.table<{ id: number; name: string }>('authors as a')
				.include('posts', latest)
				.orderBy('a.id')
				.all()
			expect(authors.map(author => [author.name, author.posts.map(post => post.id)])).toEqual([
				['ann', [3, 2]],
				['bob', [4]],
				['eve', []],
			])
			const [third, second] = authors[0]?.posts ?? []
			expect(second).toEqual({ id: 2, title: odd, score: 1e308, big: null, raw: null, done: false })
			expect(third).toEqual({
				id: 3,
				title: 'third',
				score: null,
				big: -5,
				raw: new Uint8Array(0),
				done: false,
			})

			const ann = await db
				.table('authors as a')
				.select<{ name: string }>('a.name')
				.include('posts', latest.limit(3))
				.where({ 'a.id': 1 })
				.one()
			expect(ann?.posts[2]).toEqual({
				id: 1,
				title: 'first',
				score: 0.1 + 0.2,
				big: 2n ** 60n + 1n,
				raw: new Uint8Array([0, 255, 39]),
				done: true,
			})
			const inTx = await db.tx(tx =>
				tx.table('authors as a').include('posts', latest).where({ 'a.id': 2 }).one(),
			)
			expect(inTx?.posts.map(post => post.title)).toEqual(['only'])

			const posts = db.table('posts as p')
			const authorsTable = db.table('authors as a')
			expect(() => authorsTable.include('posts', posts.limit(1))).toThrow(InvalidError)
			expect(() => authorsTable.include('posts', posts.select('p.id'))).toThrow(InvalidError)
			expect(() => authorsTable.include('posts', posts.select('count(*)').limit(1))).toThrow(
				InvalidError,
			)
		})

		test('a bucket and a queue opened from the database commit with its rows, or roll back with them', async () => {
			const sessions = app.bucket<{ user: string }>('sessions')
			const emails = app.queue<{ note: string }>('emails')
			await sessions.set('t-0', { user: 'ann' })
			expect(await sessions.get('t-0')).toEqual({ user: 'ann' })

			const insert = (tx: SqlTx) =>
				tx.exec`insert into notes (id, author_id, title) values ('q1', 5, 'a')`
			const refused = await caught(
				app.tx(async tx => {
					await insert(tx)
					await tx.with(sessions).set('t-1', { user: 'bob' })
					expect(await tx.with(emails).add({ note: 'q1' }, { id: 'q1' })).toBe(true)
					expect(await tx.with(sessions).get('t-1')).toEqual({ user: 'bob' })
					expect((await tx.with(emails).get('q1'))?.state).toBe('waiting')
					throw new Error('declined')
				}),
			)
			expect((refused as Error).message).toBe('declined')
			expect(await sessions.has('t-1')).toBe(false)
			expect(await emails.get('q1')).toBeUndefined()
			expect(await app.scalar<number>`select count(*) from notes where id = 'q1'`).toBe(0)

			await app.tx(async tx => {
				await insert(tx)
				await tx.with(sessions).set('t-1', { user: 'bob' })
				await tx.with(emails).add({ note: 'q1' }, { id: 'q1' })
			})
			expect(await sessions.get('t-1')).toEqual({ user: 'bob' })
			expect((await emails.get('q1'))?.value).toEqual({ note: 'q1' })
			expect(await store.bucket('sessions').has('t-1')).toBe(false)
		})

		// contract: KV-14
		test('an update of a bucket the database keeps keeps both changes, and runs inside its transaction', async () => {
			const carts = app.bucket<string[]>('carts')
			const add = (item: string) => (cart: string[] | undefined) => [...(cart ?? []), item]
			await Promise.all([carts.update('ann', add('tea')), carts.update('ann', add('milk'))])
			expect((await carts.get('ann'))?.sort()).toEqual(['milk', 'tea'])
			await app.tx(async tx => {
				expect(await tx.with(carts).update('ann', add('bread'))).toHaveLength(3)
			})
			expect(await carts.get('ann')).toHaveLength(3)
		})

		test('files opened from the database commit with its rows, or roll back with them', async () => {
			const packages = app.files('packages')
			const pkg = new Uint8Array(40 << 10).fill(7)
			const insert = (tx: SqlTx) =>
				tx.exec`insert into notes (id, author_id, title) values ('p1', 5, 'stripe')`
			const refused = await caught(
				app.tx(async tx => {
					await insert(tx)
					expect((await tx.with(packages).put('stripe.js', pkg)).size).toBe(pkg.length)
					expect(await tx.with(packages).head('stripe.js')).toBeDefined()
					throw new Error('declined')
				}),
			)
			expect((refused as Error).message).toBe('declined')
			expect(await packages.head('stripe.js')).toBeUndefined()

			await app.tx(async tx => {
				await insert(tx)
				await tx.with(packages).put('stripe.js', pkg)
			})
			const stripe = await packages.get('stripe.js')
			expect(stripe?.size).toBe(pkg.length)
			expect(await app.scalar<number>`select count(*) from notes where id = 'p1'`).toBe(1)
			const streamed = await caught(app.tx(async tx => tx.with(packages).upload('big.js')))
			expect(streamed).toBeInstanceOf(InvalidError)
		})

		// contract: BLOB-30
		test("a slot's commit and a reserve inside a transaction commit with its rows, or roll back", async () => {
			const spaces = app.files('spaces')
			const pdf = new Uint8Array(40 << 10).fill(7)
			const slot = await spaces.folder(42).reserve('report.pdf', { size: pdf.length, hold: '15m' })
			await slot.put(pdf)
			const publish = async (tx: SqlTx) => {
				expect((await tx.with(slot).commit()).size).toBe(pdf.length)
				await tx.exec`insert into notes (id, author_id, title) values ('r1', 5, 'report.pdf')`
			}
			const rows = () => app.scalar<number>`select count(*) from notes where id = 'r1'`
			const declined = (fn: (tx: SqlTx) => Promise<unknown>) =>
				caught(
					app.tx(async tx => {
						await fn(tx)
						throw new Error('declined')
					}),
				)
			expect(((await declined(publish)) as Error).message).toBe('declined')
			expect(await spaces.head('42/report.pdf')).toBeUndefined()
			expect(await spaces.folder(42).slot('report.pdf')).toBeDefined()
			expect(await rows()).toBe(0)

			await app.tx(publish)
			expect((await spaces.head('42/report.pdf'))?.size).toBe(pdf.length)
			expect(await spaces.folder(42).slot('report.pdf')).toBeUndefined()
			expect(await rows()).toBe(1)

			const hold = { size: pdf.length, hold: '15m' } as const
			await declined(tx => tx.with(spaces).reserve('next.pdf', hold))
			expect(await spaces.slot('next.pdf')).toBeUndefined()
			// reserved inside a transaction, a slot takes its bytes after it
			const next = await app.tx(tx => tx.with(spaces).reserve('next.pdf', hold))
			await next.put(pdf)
			await declined(tx => tx.with(next).cancel())
			expect(await spaces.slot('next.pdf')).toBeDefined()
			await app.tx(tx => tx.with(next).cancel())
			expect(await spaces.slot('next.pdf')).toBeUndefined()

			const elsewhere = await store.files('spaces').reserve('a.pdf', hold)
			const refused = await caught(app.tx(tx => tx.with(elsewhere).commit()))
			expect(refused).toBeInstanceOf(InvalidError)
			expect((refused as Error).message).toContain('kept in the store')
		})

		// contract: BLOB-25
		test('a folder is listed and cleared inside a transaction, as the transaction left it', async () => {
			const packs = app.files('packs')
			const svg = new TextEncoder().encode('<svg/>')
			const paths = (page: Page<FileInfo>) => page.items.map(file => file.path)
			await app.tx(async tx => {
				const brands = tx.with(packs.folder('brands'))
				await brands.put('icons/youtube.svg', svg)
				await brands.put('icons/vimeo.svg', svg)
				expect(paths(await brands.list())).toEqual(['icons/vimeo.svg', 'icons/youtube.svg'])
			})
			await app.tx(async tx => {
				const brands = tx.with(packs.folder('brands'))
				await brands.clear()
				expect(paths(await brands.list())).toEqual([])
				await brands.put('icons/youtube.svg', svg)
			})
			expect(paths(await packs.list())).toEqual(['brands/icons/youtube.svg'])
			const declined = await caught(
				app.tx(async tx => {
					await tx.with(packs).clear()
					throw new Error('declined')
				}),
			)
			expect((declined as Error).message).toBe('declined')
			expect(paths(await packs.list())).toEqual(['brands/icons/youtube.svg'])
		})

		test('a transaction refuses a handle kept elsewhere, or one made after it began', async () => {
			const kept = await caught(app.tx(tx => tx.with(store.bucket<number>('sessions')).set('k', 1)))
			expect(kept).toBeInstanceOf(InvalidError)
			expect((kept as Error).message).toContain(
				'kept in the store, outside this transaction of sql app',
			)
			const late = await caught(app.tx(tx => tx.with(app.bucket<number>('late')).set('k', 1)))
			expect(late).toBeInstanceOf(InvalidError)
			expect((late as TinystoreError).reason).toBe('tx/new-handle')
			const inDatabase = app.bucket<number>('sessions')
			expect(await caught(store.tx(tx => tx.with(inDatabase).set('k', 1)))).toBeInstanceOf(
				InvalidError,
			)
		})

		test('a call around a transaction from inside it is refused, and one beside it waits its turn', async () => {
			const emails = app.queue<{ note: string }>('around')
			const sessions = app.bucket<{ user: string }>('around')
			const notes = app.table('notes')
			const around = [
				() => app.exec`delete from notes where id = 'none'`,
				() => app.all`select 1`,
				() => app.batch([sql`delete from notes where id = 'none'`]),
				() => app.tx(async () => {}),
				() => notes.count(),
				() => emails.add({ note: 'around' }),
				() => sessions.get('k'),
			]
			let release = () => {}
			const gate = new Promise<void>(resolve => {
				release = resolve
			})
			const held = app.tx(async tx => {
				for (const call of around) {
					const refused = await caught(call())
					expect(refused).toBeInstanceOf(InvalidError)
					expect((refused as TinystoreError).reason).toBe('tx/bypassed')
				}
				await tx.with(emails).add({ note: 'inside' }, { id: 'inside' })
				await gate
			})
			// a call of another flow is no call from inside: it waits for the writer, and is made
			const beside = emails.add({ note: 'beside' }, { id: 'beside' })
			release()
			await held
			expect(await beside).toBe(true)
			expect((await emails.get('inside'))?.state).toBe('waiting')
			for (const call of around) {
				await call()
			}
		})

		test('transactions past the threads of the store wait their turn, and the one holding the writer goes on', async () => {
			const other = await store.database('other')
			let release = () => {}
			const gate = new Promise<void>(resolve => {
				release = resolve
			})
			const holding = app.tx(async tx => {
				await tx.exec`insert into notes (id, author_id, title) values ('turn-0', 1, 'held')`
				await gate
				// another database's query runs on one of the store's threads, while the others wait for the writer
				expect(await other.scalar<number>`select 1`).toBe(1)
			})
			const waiting = Array.from({ length: 40 }, (_, n) =>
				app.tx(async tx => {
					await tx.exec`insert into notes (id, author_id, title) values (${`turn-${n + 1}`}, 1, 'waited')`
				}),
			)
			// time for every transaction to reach the store before the one holding the writer goes on
			await sleep(100)
			release()
			await holding
			await Promise.all(waiting)
			expect(await app.scalar<number>`select count(*) from notes where id like 'turn-%'`).toBe(41)
		})

		test('a worker runs a job its transaction added, once the transaction commits', async () => {
			const sent = app.queue<{ note: string }>('sent')
			const seen: string[] = []
			const worker = sent.work(async email => {
				seen.push(email.note)
			})
			await app.tx(async tx => {
				await tx.with(sent).add({ note: 'w1' })
			})
			await until(() => seen.length === 1)
			await worker.stop()
			expect(seen).toEqual(['w1'])
		})

		// contract: JOB-02
		test("a batch writes its statements and a queue's adds together, or none of them", async () => {
			const indexing = app.queue<{ note: string }>('indexing')
			const insert = (id: string) =>
				sql`insert into notes (id, author_id, title) values (${id}, 13, 'a')`
			const done = await app.batch([
				insert('j1'),
				indexing.adding({ note: 'j1' }, { id: 'j1' }),
				indexing.adding({ note: 'again' }, { id: 'j1' }),
			])
			expect(done.map(each => each.changes)).toEqual([1, 1, 0])
			expect((await indexing.get('j1'))?.value).toEqual({ note: 'j1' })

			const taken = await caught(
				app.batch([indexing.adding({ note: 'j2' }, { id: 'j2' }), insert('j1')]),
			)
			expect(taken).toBeInstanceOf(ConflictError)
			expect(await indexing.get('j2')).toBeUndefined()

			const inJobs = store.queue<{ note: string }>('indexing')
			const elsewhere = await caught(app.batch([insert('j3'), inJobs.adding({ note: 'j3' })]))
			expect(elsewhere).toBeInstanceOf(InvalidError)
			expect((elsewhere as Error).message).toContain(
				'kept in jobs.db, outside this batch of sql app',
			)
			expect(await app.scalar<number>`select count(*) from notes where author_id = 13`).toBe(1)
		})

		// contract: REC-13
		test('a stream opened from the database appends with its transaction and its batch, or never', async () => {
			const audit = app.events('notes-audit')
			const streamed = async () =>
				(await store.events('notes-audit').list()).items.map(each => each.id)
			const insert = (tx: SqlTx, id: string) =>
				tx.exec`insert into notes (id, author_id, title) values (${id}, 21, 'a')`
			const rolledBack = await caught(
				app.tx(async tx => {
					await insert(tx, 'e1')
					expect(await tx.with(audit).append('note.added', { note: 'e1' }, { id: 'e0' })).toBe(true)
					await insert(tx, 'e1')
				}),
			)
			expect(rolledBack).toBeInstanceOf(ConflictError)
			expect(await streamed()).toEqual([])

			await app.tx(async tx => {
				await insert(tx, 'e1')
				expect(await tx.with(audit).append('note.added', { note: 'e1' }, { id: 'e1' })).toBe(true)
				expect(await tx.with(audit).append('note.added', { note: 'e1' }, { id: 'e1' })).toBe(false)
			})
			expect(await streamed()).toEqual(['e1'])

			const done = await app.batch([
				sql`insert into notes (id, author_id, title) values ('e2', 21, 'b')`,
				audit.appending('note.added', { note: 'e2' }, { id: 'e2' }),
				audit.appending('note.added', { note: 'e1' }, { id: 'e1' }),
			])
			expect(done.map(each => each.changes)).toEqual([1, 1, 0])
			expect(await streamed()).toEqual(['e1', 'e2'])

			const elsewhere = await caught(app.batch([store.events('notes-audit').appending('never')]))
			expect(elsewhere).toBeInstanceOf(InvalidError)
			expect((elsewhere as Error).message).toContain(
				'kept in records.db, outside this batch of sql app',
			)
			const around = await caught(app.tx(() => audit.append('around')))
			expect(around).toBeInstanceOf(InvalidError)
			expect(await audit.count()).toBe(2)
		})

		// contract: JOB-02
		test('a worker runs a job its batch added, once the batch commits', async () => {
			const sent = app.queue<{ note: string }>('batched')
			const seen: string[] = []
			const worker = sent.work(async email => {
				seen.push(email.note)
			})
			await app.batch([
				sql`insert into notes (id, author_id, title) values ('w2', 14, 'a')`,
				sent.adding({ note: 'w2' }),
			])
			await until(() => seen.length === 1)
			await worker.stop()
			expect(seen).toEqual(['w2'])
		})
	})
}

const library = process.env.TINYSTORE_LIBRARY
const served = process.env.TINYSTORE_BIN !== undefined && process.env.TINYSTORE_BIN !== 'unused'

/** The ways a test opens a store of 16 MiB: a remote server keeps the memory it was started with. */
const smallWays = [
	{ name: 'the core in this process', ready: library !== undefined, embedded: true, library },
	{ name: 'a private child', ready: served, private: true },
	{ name: 'a sidecar', ready: served, idle: 1 },
]

for (const { name, ready, ...how } of smallWays) {
	// contract: ERR-05
	test.skipIf(!ready)(
		`rows past the store's memory are a limit that names it, through ${name}`,
		async () => {
			// The store's memory alone bounds a call's rows: all, columns and a
			// transaction's reads hold them of it as they are read, and 70 MiB
			// of rows pass a store of 16 MiB, though no bound of their own.
			const dir = mkdtempSync(join(tmpdir(), 'tinystore-sql-memory-'))
			const store = await open(dir, { ...how, memory: '16MiB' })
			const app = await store.database('app')
			const rows = sql`with recursive n(i) as (select 1 union all select i + 1 from n where i < 280)
				select i, zeroblob(262144) as data from n`
			for (const refused of [
				await caught(app.all(rows)),
				await caught(app.columns(rows)),
				await caught(app.tx(tx => tx.all(rows))),
			]) {
				expect(refused).toBeInstanceOf(LimitError)
				const limit = refused as LimitError
				expect([limit.limit, limit.bound]).toEqual(['store memory', 16 << 20])
				expect(limit.wanted).toBeGreaterThan(16 << 20)
			}
			const ids = sql`with recursive n(i) as (select 1 union all select i + 1 from n where i < 280) select i from n`
			expect((await app.all(ids)).length).toBe(280)
			await store.close()
			await until(() => !existsSync(join(dir, 'server', 'SERVE')))
			await removed(dir)
		},
	)
}

/** A frame the client sent: its header and its body. */
interface Sent {
	kind: number
	method: number
	stream: number
	body: Uint8Array
}

/**
 * A link to a server that answers by a script, a turn after each write as a
 * socket would: the frames it answers a REQUEST or a DATA with, or the
 * connection's end there. The session is handed to `dialled`.
 */
function scripted(script: (sent: Sent) => Uint8Array[] | 'end', dialled: (s: Session) => void) {
	const welcome = Welcome.encode({
		protocol: 1,
		server: 'script/0',
		instance: new Uint8Array(16),
		capability: 'admin',
		maxBody: 1 << 20,
		inFlight: 64,
		connectionCredit: 1 << 20,
		streamCredit: 1 << 20,
		engines: ['sql'],
		now: 0,
	})
	return new Link(async () => {
		let session: Session | undefined
		const answer = (bytes: Uint8Array) => {
			for (let at = 0; at < bytes.length; ) {
				const h = parseHeader(bytes, at)
				const body = bytes.slice(at + headerSize, at + headerSize + h.length)
				at += headerSize + h.length
				if (h.kind === Kind.hello) {
					session?.receive(frame(Kind.welcome, 0, 0, 0, welcome))
				}
				if (h.kind !== Kind.request && h.kind !== Kind.data) {
					continue
				}
				const answered = script({ kind: h.kind, method: h.method, stream: h.stream, body })
				if (answered === 'end') {
					session?.end(new Error('the script ended the connection'))
					return
				}
				for (const f of answered) {
					session?.receive(f)
				}
			}
		}
		const transport = {
			write: (bytes: Uint8Array) => queueMicrotask(() => answer(bytes)),
			hold: () => {},
			close: () => {},
		}
		session = new Session(bytes => transport.write(bytes), { client: 'test/0' })
		dialled(session)
		return Connection.overPipe(session, transport)
	})
}

describe('a transaction whose connection is lost', () => {
	// opens the database, begins the transaction, answers each statement, and
	// ends the connection at the commit
	const committing = (sent: Sent): Uint8Array[] | 'end' => {
		if (sent.method === methods['sql.open']) {
			return [frame(Kind.response, Flag.end, 0, sent.stream, Handle.encode({ handle: 1 }))]
		}
		if (sent.method === methods['sql.tx']) {
			return [frame(Kind.response, 0, 0, sent.stream, Empty.encode({}))]
		}
		if (SqlTxCall.decode(sent.body).commit === true) {
			return 'end'
		}
		const done = SqlTxAnswer.encode({ done: { changes: 1 } })
		return [frame(Kind.data, 0, 0, sent.stream, done)]
	}

	// contract: WIRE-05
	test('once its commit left, its outcome is unknown', async () => {
		const db = await openDatabase(
			scripted(committing, () => {}),
			new Set(),
			'app',
		)
		const failed = await caught(
			db.tx(async tx => {
				await tx.exec`update items set stock = stock - 1 where sku = 'a'`
			}),
		)
		expect(failed).toBeInstanceOf(OutcomeUnknownError)
		expect((failed as Error).message).toContain('sql app')
	})

	// contract: WIRE-05
	test('once its commit left, a signal that ends its wait leaves its outcome unknown', async () => {
		const controller = new AbortController()
		const db = await openDatabase(
			scripted(
				sent => {
					if (sent.kind === Kind.data && SqlTxCall.decode(sent.body).commit === true) {
						// the commit has left, and the program gives up waiting for its answer
						controller.abort()
						return []
					}
					return committing(sent)
				},
				() => {},
			),
			new Set(),
			'app',
		)
		const failed = await caught(withSignal(controller.signal, () => db.tx(async () => {})))
		expect(failed).toBeInstanceOf(OutcomeUnknownError)
	})

	// contract: WIRE-06
	test('cancelled by a signal before its commit left, it is cancelled, since the server rolls it back', async () => {
		const controller = new AbortController()
		let commits = 0
		const db = await openDatabase(
			scripted(
				sent => {
					if (sent.kind === Kind.data && SqlTxCall.decode(sent.body).commit === true) {
						commits++
					}
					return committing(sent)
				},
				() => {},
			),
			new Set(),
			'app',
		)
		const failed = await caught(
			withSignal(controller.signal, () =>
				db.tx(async tx => {
					await tx.exec`update items set stock = stock - 1 where sku = 'a'`
					controller.abort()
				}),
			),
		)
		expect(failed).toBeInstanceOf(CancelledError)
		expect(failed).not.toBeInstanceOf(OutcomeUnknownError)
		expect(commits).toBe(0)
	})

	// contract: WIRE-06
	test('before its commit left, it is closed, since the server rolls it back', async () => {
		let session: Session | undefined
		const db = await openDatabase(
			scripted(committing, dialled => {
				session = dialled
			}),
			new Set(),
			'app',
		)
		const failed = await caught(
			db.tx(async tx => {
				await tx.exec`update items set stock = stock - 1 where sku = 'a'`
				session?.end(new Error('reset'))
			}),
		)
		expect(failed).toBeInstanceOf(ClosedError)
		expect(failed).not.toBeInstanceOf(OutcomeUnknownError)
	})
})

// contract: SQL-30, SQL-31
describe("a history on the store's clock", () => {
	const [inProcess, child] = ways as [Way, Way]
	const clocked: { way: Way; options: OpenOptions }[] = [
		{ way: inProcess, options: { embedded: true, library: process.env.TINYSTORE_LIBRARY } },
		{ way: child, options: { private: true } },
	]
	for (const { way, options } of clocked) {
		test.skipIf(!way.ready)(`merges one author's edits within its span: ${way.name}`, async () => {
			const start = Date.parse('2026-12-01T09:00:00.750Z')
			const minute = 60_000
			await using store = await openTemp({ ...options, clock: new Date(start) })
			const db = await store.database('past', { migrations: { '0001_past.sql': PAST } })
			const tasks = db.table<Versioned>('tasks', {
				...tracked,
				history: { table: 'tasks_history', merge: '10m', by: 'updated_by' },
			})
			await tasks.insert({ id: 1, title: 'v0', updated_by: 'ann' })
			const one = tasks.where({ id: 1 })
			const edit = async (by: string, title: string) => {
				await one.update({ title, updated_by: by })
				await store.clock.advance('1m')
			}
			const kept = async () =>
				(await tasks.history(1)).map(({ row, at }) => [
					row.version,
					row.title,
					(at.getTime() - start) / minute,
				])

			await edit('ann', 'ann 1')
			await edit('ann', 'ann 2')
			await edit('ann', 'ann 3')
			expect(await kept()).toEqual([[0, 'v0', 0]])
			await edit('ben', 'ben 1')
			await edit('ben', 'ben 2')
			expect(await kept()).toEqual([
				[3, 'ann 3', 3],
				[0, 'v0', 0],
			])
			await store.clock.advance('10m')
			await edit('ben', 'ben 3')
			expect((await kept())[0]).toEqual([5, 'ben 2', 15])
			// a delete names no one, and merges with nothing
			await one.delete()
			expect((await kept())[0]).toEqual([6, 'ben 3', 16])

			const inSeconds = db.table<Versioned>('tasks', {
				version: 'version',
				deleted: { column: 'deleted_at', unit: 's' },
				history: { table: 'tasks_history' },
			})
			await inSeconds.insert({ id: 2, title: 'v0' })
			await inSeconds.where({ id: 2 }).update({ title: 'v1' })
			const second = Math.floor((start + 16 * minute) / 1000)
			expect(await db.scalar<number>`select changed_at from tasks_history where id = 2`).toBe(
				second,
			)
			expect((await inSeconds.history(2))[0]?.at).toEqual(new Date(second * 1000))
		})
	}
})
