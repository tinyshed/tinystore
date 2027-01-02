// once given an input, and once of a database, as docs/guides/kv/once.md has
// them, through each way a store is reached: another request under a kept key
// is refused, and an answer commits with the rows its function wrote.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { mkdtempSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import { ConflictError, type Database, InvalidError, type SqlTx, type Store } from '../src/index.ts'
import { caught, removed, ways } from './ways.ts'

const migrations = [
	{
		name: '0001_orders.sql',
		sql: 'create table orders (id integer primary key, item text not null)',
	},
]

for (const way of ways) {
	describe.skipIf(!way.ready)(`once with an input through ${way.name}`, () => {
		let dir: string
		let store: Store
		let db: Database

		beforeAll(async () => {
			dir = mkdtempSync(join(tmpdir(), 'tinystore-once-'))
			store = await way.open(dir)
			db = await store.database('app', { migrations })
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await removed(dir)
		})

		// contract: KV-30
		test('the same request gets the kept answer and another under its key is refused', async () => {
			const charges = store.once<{ id: number }>('charges')
			let runs = 0
			const charge = () => ({ id: ++runs })
			const order = { item: 'lamp', count: 2 }
			expect(await charges.run('key-1', { input: order }, charge)).toEqual({ id: 1 })
			const again = { count: 2, item: 'lamp' }
			expect(await charges.run('key-1', { input: again }, charge)).toEqual({ id: 1 })
			expect((await charges.fetch('key-1', { input: order }, charge)).value).toEqual({ id: 1 })
			expect(await charges.run('key-1', charge)).toEqual({ id: 1 })
			expect(await charges.get('key-1')).toEqual({ id: 1 })
			const refused = await caught(charges.run('key-1', { input: { item: 'chair' } }, charge))
			expect(refused).toBeInstanceOf(ConflictError)
			expect((refused as Error).message).toContain('key-1')
			expect(runs).toBe(1)

			await charges.run('key-2', { input: new Uint8Array([1, 2]) }, charge)
			expect(await charges.run('key-2', { input: [1, 2] }, charge)).toEqual({ id: 2 })
			const unset = await caught(charges.run('key-3', { input: undefined }, charge))
			expect(unset).toBeInstanceOf(InvalidError)
		})

		// contract: KV-32
		test('an answer of a database commits with its rows or not at all', async () => {
			const answers = db.once<{ id: number }>('orders', { keep: '1d' })
			const place = (key: string, item: string, dies = false) =>
				db.tx(async (tx: SqlTx) => {
					const made = await tx.with(answers).run(key, { input: { item } }, async () => {
						return (await tx.one<{
							id: number
						}>`insert into orders (item) values (${item}) returning id`) as { id: number }
					})
					if (dies) {
						throw new Error('the process died here')
					}
					return made
				})
			expect(((await caught(place('key-1', 'lamp', true))) as Error).message).toContain('died')
			expect(await answers.get('key-1')).toBeUndefined()
			const first = await place('key-1', 'lamp')
			expect(await place('key-1', 'lamp')).toEqual(first)
			expect(await db.scalar<number>`select count(*) from orders`).toBe(1)
			expect(await caught(place('key-1', 'chair'))).toBeInstanceOf(ConflictError)

			// a second transaction waits for the writer, and then gets the kept answer
			const both = await Promise.all([place('key-2', 'desk'), place('key-2', 'desk')])
			expect(both[0]).toEqual(both[1] as { id: number })
			expect(await db.scalar<number>`select count(*) from orders`).toBe(2)

			// outside a transaction it runs as the store's own
			expect(await answers.run('key-3', () => ({ id: 9 }))).toEqual({ id: 9 })
			const around = await caught(db.tx(() => answers.run('key-4', () => ({ id: 1 }))))
			expect(around).toBeInstanceOf(InvalidError)
			expect(await answers.delete('key-3')).toBe(true)
		})

		// contract: KV-32
		test('a function that threw inside lets the transaction run the key again', async () => {
			const answers = db.once<number>('retried')
			const got = await db.tx(async tx => {
				const failed = await caught(
					tx.with(answers).run('k', () => Promise.reject(new Error('no stock'))),
				)
				expect((failed as Error).message).toBe('no stock')
				await tx.with(answers).run('k', () => 7)
				return tx.with(answers).get('k')
			})
			expect(got).toBe(7)
			expect(await answers.get('k')).toBe(7)
		})
	})
}
