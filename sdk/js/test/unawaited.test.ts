// A call that a transaction's function made and left. Before this was
// refused, one that was queued committed unseen, one that failed left the
// others to commit without it, and its error ended the program as an
// unhandled rejection.

import { afterAll, beforeAll, beforeEach, expect, test } from 'bun:test'
import { setTimeout as sleep } from 'node:timers/promises'

import {
	type Database,
	InvalidError,
	type SqlTx,
	type Store,
	sql,
	type TinystoreError,
} from '../src/index.ts'
import { openTemp } from '../src/testing.ts'
import { caught } from './ways.ts'

interface Note {
	id: number
	title: string
}

let store: Store
let db: Database
const unhandled: unknown[] = []
const keep = (err: unknown) => void unhandled.push(err)

beforeAll(async () => {
	process.on('unhandledRejection', keep)
	store = await openTemp()
	db = await store.database('app', {
		migrations: { '0001_notes.sql': 'create table notes (id integer primary key, title text)' },
	})
})

beforeEach(() => db.exec`delete from notes where 1`)

afterAll(async () => {
	await store.close()
	process.off('unhandledRejection', keep)
})

const titles = async () =>
	(await db.all<Note>`select title from notes order by title`).map(({ title }) => title)

/** What a transaction that left a call fails with, nothing of it kept and nothing left to the runtime. */
async function left(fn: (tx: SqlTx) => unknown): Promise<TinystoreError> {
	const error = (await caught(db.tx(fn))) as TinystoreError
	// a rejection nobody handled is told a turn of the loop later
	await sleep(20)
	expect(unhandled.splice(0)).toEqual([])
	expect(error).toBeInstanceOf(InvalidError)
	expect(error.reason).toBe('tx/unawaited')
	expect(await titles()).toEqual([])
	return error
}

// contract: ERR-10
test('a statement never awaited is named without its values, and nothing commits', async () => {
	const error = await left(async tx => {
		await tx.exec`insert into notes (title) values ('kept')`
		tx.exec`insert into notes (title) values (${'secret'})`
	})
	expect(error.message).toBe(
		'sql app: the transaction\'s function ended before tx.exec "insert into notes (title) values (?)" was awaited, so nothing was committed',
	)
	const spelled = await left(tx => {
		tx.exec("insert into notes (title) values ('secret')")
	})
	expect(spelled.message).not.toContain('secret')
})

test('one that failed unseen takes the rest with it', async () => {
	const error = await left(async tx => {
		tx.exec`insert into nots (title) values ('a')`
		await tx.exec`insert into notes (title) values ('b')`
	})
	expect(error.message).toContain('tx.exec "insert into nots')
})

test('a handle’s call, a table’s and a query’s last step are named as they were written', async () => {
	const bucket = db.bucket('drafts')
	const queue = db.queue('sends')
	const notes = db.table<Note>('notes')
	const named = async (fn: (tx: SqlTx) => unknown, name: string) =>
		expect((await left(fn)).message).toContain(`ended before ${name} was awaited`)
	await named(async tx => void tx.with(bucket).set('k', 1), 'tx.with(drafts).set')
	await named(async tx => void tx.with(bucket).under('ann').get('k'), 'tx.with(drafts).get')
	await named(async tx => void tx.with(queue).add(1), 'tx.with(sends).add')
	await named(async tx => void tx.with(notes).insert({ title: 'a' }), 'tx.with(notes).insert')
	await named(
		async tx => void tx.table<Note>('notes').where({ id: 1 }).update({ title: 'a' }),
		'tx.table(notes).update',
	)
	expect(await bucket.has('k')).toBe(false)
	expect((await queue.counts()).waiting).toBe(0)
})

test('several are counted, the first three named', async () => {
	const error = await left(async tx => {
		for (let id = 1; id <= 5; id++) {
			tx.exec`insert into notes (id) values (${id})`
		}
	})
	expect(error.message).toContain('and 2 more were awaited')
})

test('a helper left to run and a caught Promise.all that still runs are refused', async () => {
	await left(async tx => {
		const helper = async () => {
			await tx.exec`insert into notes (title) values ('first')`
			await tx.exec`insert into notes (title) values ('second')`
		}
		void helper().catch(() => {})
	})
	await left(async tx => {
		const both = [
			tx.exec`insert into nots (title) values ('a')`,
			tx.exec`insert into notes (title) values ('b')`,
		]
		await Promise.all(both).catch(() => {})
	})
})

test('each way of waiting for a call commits it', async () => {
	const add = (tx: SqlTx, title: string) => tx.exec`insert into notes (title) values (${title})`
	await db.tx(tx => add(tx, 'returned'))
	await db.tx(async tx => add(tx, 'returned from async'))
	await db.tx(async tx => {
		await Promise.all([add(tx, 'all 1'), add(tx, 'all 2')])
		await add(tx, 'then').then(done => done.changes)
		const later = add(tx, 'later')
		await add(tx, 'awaited before it')
		await later
		await Promise.allSettled([tx.exec`insert into nots values (1)`, add(tx, 'settled')])
		await add(tx, 'finally').finally(() => {})
		const refused = await add(tx, 'x').then(
			() => tx.exec`insert into nots values (1)`.catch((err: Error) => err.name),
			() => undefined,
		)
		expect(refused).toBe('InvalidError')
	})
	expect(await titles()).toHaveLength(10)
	expect(unhandled).toEqual([])
})

test('the function’s own error is the transaction’s, whatever it left', async () => {
	const error = await caught(
		db.tx(tx => {
			tx.exec`insert into notes (title) values ('a')`
			throw new RangeError('mine')
		}),
	)
	expect(error).toBeInstanceOf(RangeError)
	expect(await titles()).toEqual([])
	await sleep(20)
	expect(unhandled).toEqual([])
})

test('a preview that left a call is refused too', async () => {
	const error = (await caught(
		db.preview(tx => void tx.exec`insert into notes (title) values ('a')`),
	)) as TinystoreError
	expect(error.reason).toBe('tx/unawaited')
})

test('the store’s own transaction refuses it alike', async () => {
	const bucket = store.bucket('settings')
	const error = (await caught(
		store.tx(async tx => {
			await tx.with(bucket).set('kept', 1)
			tx.with(bucket).create('theme', 'dark')
		}),
	)) as TinystoreError
	expect(error.reason).toBe('tx/unawaited')
	expect(error.message).toBe(
		"a transaction of the store: the transaction's function ended before tx.with(settings).create was awaited, so nothing was committed",
	)
	await sleep(20)
	expect(unhandled).toEqual([])
	expect(await bucket.has('kept')).toBe(false)
	expect(await bucket.has('theme')).toBe(false)
})

test('a call after the transaction ended says so, in both', async () => {
	let kept: SqlTx | undefined
	await db.tx(tx => {
		kept = tx
	})
	const late = (await caught(kept!.exec`select 1`)) as TinystoreError
	expect(late.reason).toBe('tx/ended')
	const bucket = store.bucket('settings')
	const staged = await store.tx(tx => tx.with(bucket))
	expect(((await caught(staged.set('k', 1))) as TinystoreError).reason).toBe('tx/ended')
})

test('a transaction’s handle goes wherever the handle does', async () => {
	const notes = db.table<Note>('notes')
	await db.tx(async tx => {
		const inside = tx.with(notes)
		await inside.insert({ id: 1, title: 'a' })
		expect(await tx.with(inside).count()).toBe(1)
		expect(await tx.scalar<number>`select count(*) from ${inside.where({ id: 1 })}`).toBe(1)
		const latest = tx.table<Note>('notes as p').select('p.id').where('p.id = u.id').limit(1)
		const rows = await tx.table<Note>('notes as u').include('same', latest).all()
		expect(rows).toEqual([{ id: 1, title: 'a', same: [{ id: 1 }] }])
		expect(inside.where(sql`id = 1`).toSQL().text).toContain('id = 1')
	})
})
