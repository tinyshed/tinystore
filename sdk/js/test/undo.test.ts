// Undo and preview as docs/sql/history-and-undo.md has them, through each way a
// store is reached: what one person did taken back while another went on
// working, and what a statement would change before it runs.

import { afterAll, beforeAll, beforeEach, describe, expect, test } from 'bun:test'
import { mkdtempSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import {
	ConflictError,
	type Database,
	InvalidError,
	NotFoundError,
	type Store,
} from '../src/index.ts'
import { caught, removed, ways } from './ways.ts'

const TASKS = `create table tasks (
	id      integer primary key,
	list    integer not null,
	title   text not null,
	status  text not null default 'open',
	version integer not null default 0
);
create table tasks_past (
	id integer, list integer, title text, status text, version integer, changed_at integer,
	primary key (id, version)
)`

interface Task {
	id: number
	list: number
	title: string
	status: string
	version: number
}

for (const way of ways) {
	describe.skipIf(!way.ready)(`undo and preview through ${way.name}`, () => {
		let dir: string
		let store: Store
		let db: Database

		beforeAll(async () => {
			dir = mkdtempSync(join(tmpdir(), 'tinystore-undo-'))
			store = await way.open(dir)
			db = await store.database('app', { migrations: [{ name: '0001_tasks.sql', sql: TASKS }] })
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await removed(dir)
		})

		beforeEach(async () => {
			await db.exec`delete from tasks`
			await db.exec`insert into tasks (id, list, title) values (1, 4, 'Read'), (2, 4, 'Write'), (3, 5, 'Rest')`
		})

		const done = (list: number) =>
			db.tx(async tx => {
				const undo = await tx.undoable('1h')
				const tasks = tx.table<Task>('tasks', { version: 'version' })
				await tasks.where({ list }).update({ status: 'done' })
				await tx.exec`insert into tasks (id, list, title) values (9, ${list}, 'Rest')`
				return undo
			})

		// contract: SQL-60, SQL-62, SQL-65
		test('takes back what one transaction did and leaves what others did since', async () => {
			const undo = await done(4)
			await db
				.table<Task>('tasks', { version: 'version' })
				.where({ id: 1 })
				.update({ title: 'Read on' })
			await db.exec`update tasks set status = 'late' where id = 2`

			const back = await db.undo(undo)
			expect(back).toMatchObject({
				undone: 2,
				skipped: [{ table: 'tasks', key: 2, columns: ['status'] }],
			})
			expect(await db.all('select id, title, status, version from tasks order by id')).toEqual([
				{ id: 1, title: 'Read on', status: 'open', version: 3 },
				{ id: 2, title: 'Write', status: 'late', version: 1 },
				{ id: 3, title: 'Rest', status: 'open', version: 0 },
			])
			expect(await db.undo(undo)).toEqual({ undone: 0, skipped: [] })
			expect((await db.undo(back.redo!)).undone).toBe(2)
			expect(await db.scalar<string>('select status from tasks where id = 1')).toBe('done')
		})

		// contract: SQL-63
		test('takes back all of it or none when asked to', async () => {
			const undo = await done(4)
			await db.exec`delete from tasks where id = 2`
			expect(await caught(db.undo(undo, { ifUnchanged: true }))).toBeInstanceOf(ConflictError)
			expect(await db.scalar<string>('select status from tasks where id = 1')).toBe('done')
			expect((await db.undo(undo)).skipped).toEqual([
				{ table: 'tasks', key: 2, columns: ['status'] },
			])
			expect(await caught(db.undo('never'))).toBeInstanceOf(NotFoundError)
			expect(await caught(db.tx(tx => tx.undoable(0 as never)))).toBeInstanceOf(InvalidError)
		})

		// contract: SQL-66
		test('a preview says every row and keeps none, its jobs among them', async () => {
			const queue = db.queue<number>('mails')
			const { value, changes } = await db.preview(async tx => {
				await tx.exec`update tasks set status = 'done' where id = 1`
				await tx.exec`delete from tasks where id = 3`
				await tx.with(queue).add(7)
				return 'seen'
			})
			expect(value).toBe('seen')
			expect(changes).toEqual([
				{
					table: 'tasks',
					key: 1,
					op: 'update',
					before: { status: 'open' },
					after: { status: 'done' },
				},
				{
					table: 'tasks',
					key: 3,
					op: 'delete',
					before: { id: 3, list: 5, title: 'Rest', status: 'open', version: 0 },
				},
			])
			expect(await db.scalar<number>('select count(*) from tasks')).toBe(3)
			expect((await queue.list()).items).toEqual([])
			expect(await caught(db.preview(tx => tx.exec('no sql')))).toBeInstanceOf(InvalidError)
		})

		// contract: SQL-29, SQL-65
		test('SQL by hand keeps the history a handle declared, and an undo leaves versions', async () => {
			const history = { table: 'tasks_past' }
			const tasks = db.table<Task>('tasks', { version: 'version', history })
			await db.exec`update tasks set title = 'by hand' where id = 1`
			const undo = await done(4)
			await db.undo(undo)
			const past = await tasks.history(1)
			expect(past.map(({ row }) => [row.version, row.title, row.status])).toEqual([
				[2, 'by hand', 'done'],
				[1, 'by hand', 'open'],
				[0, 'Read', 'open'],
			])
			expect((await tasks.where({ id: 1 }).one())?.version).toBe(3)
		})
	})
}
