// Forks and the copies kept from before a migration, as docs/sql/history-and-undo.md
// and migrations.md have them, through each way a store is reached.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { existsSync, mkdtempSync, readdirSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import {
	ClosedError,
	ConflictError,
	type Database,
	InvalidError,
	type Store,
} from '../src/index.ts'
import { caught, removed, ways } from './ways.ts'

const ORDERS = 'create table orders (id integer primary key, paid integer not null)'
const migrations = { '0001_orders.sql': ORDERS }

/** A fork waits for the disk file by file, which a slow one answers after seconds. */
const slowDisk = 30_000

for (const way of ways) {
	describe.skipIf(!way.ready)(`forks through ${way.name}`, () => {
		let dir: string
		let store: Store
		let app: Database

		beforeAll(async () => {
			dir = mkdtempSync(join(tmpdir(), 'tinystore-fork-'))
			store = await way.open(dir)
			app = await store.database('app', { migrations })
			await app.exec`insert into orders (paid) values (0), (1)`
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await removed(dir)
		})

		const orders = (db: Database) => db.scalar<number>`select count(*) from orders`

		// contract: SQL-90, SQL-91
		test(
			'a fork is its own database until it is dropped',
			async () => {
				const trial = await app.fork('app-trial', { ttl: '2h' })
				await trial.exec`delete from orders where paid = 0`
				await app.exec`insert into orders (paid) values (1)`
				expect([await orders(app), await orders(trial)]).toEqual([3, 1])
				expect(await caught(app.fork('app-trial'))).toBeInstanceOf(ConflictError)
				const again = await store.database('app-trial', { backup: false, migrations })
				expect(await orders(again)).toBe(1)

				await trial.drop()
				expect(await caught(orders(trial))).toBeInstanceOf(ClosedError)
				expect(await caught(app.drop())).toBeInstanceOf(InvalidError)
				expect(await orders(app)).toBe(3)
			},
			slowDisk,
		)

		// contract: SQL-92
		test(
			"a fork's worker takes no job unless the fork runs them",
			async () => {
				const mail = app.queue<string>('mail')
				await mail.add('copied')
				const ran: string[] = []
				const handle = (job: string) => {
					ran.push(job)
				}
				const quiet = await app.fork('quiet')
				expect(await quiet.queue<string>('mail').runDue(handle)).toBe(0)
				const running = await app.fork('running', { runJobs: true })
				expect(await running.queue<string>('mail').runDue(handle)).toBe(1)
				expect(ran).toEqual(['copied'])
				await quiet.drop()
				await running.drop()
			},
			slowDisk,
		)

		// contract: SQL-94, SQL-96
		test(
			'an open keeps a copy from before a migration, and an additive one is no wall',
			async () => {
				const first = await store.database('shop', { migrations })
				await first.exec`insert into orders (paid) values (1)`
				const week = '-- additive\nalter table orders add column week integer'
				const all = { ...migrations, '0002_week.sql': week }
				await store.database('shop', { migrations: all, migrationCopies: 2 })
				if (existsSync(join(dir, 'sql'))) {
					expect(readdirSync(join(dir, 'sql'))).toContain('shop.before-0002')
				}
				expect(await orders(await store.database('shop', { migrations }))).toBe(1)
				const marked = { ...all, '0003_drop.sql': '-- additive\ndrop table orders' }
				const refused = await caught(store.database('shop', { migrations: marked }))
				expect(String(refused)).toContain('it drops the table orders')
				expect(await caught(store.database('shop', { migrationCopies: -1 }))).toBeInstanceOf(
					InvalidError,
				)
			},
			slowDisk,
		)
	})
}
