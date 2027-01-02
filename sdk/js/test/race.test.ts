// Writers of one key at the same moment, which the guides tell a program to
// make with update and store.tx: each way a store is reached keeps them all.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { mkdtempSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import { CancelledError, ConflictError, live, type Store, withSignal } from '../src/index.ts'
import { patience } from '../src/race.ts'
import { caught, removed, ways } from './ways.ts'

/** Longer than a race takes on a machine whose disk is slow, where a test has five seconds. */
const slowDisk = 60_000

const oneMore = (count: number | undefined) => (count ?? 0) + 1

/** Runs fn with writes that give up once they had their least tries. */
async function givingUpEarly<T>(fn: () => Promise<T>): Promise<T> {
	const before = patience.ms
	patience.ms = 0
	try {
		return await fn()
	} finally {
		patience.ms = before
	}
}

for (const way of ways) {
	describe.skipIf(!way.ready)(`writers of one key at once through ${way.name}`, () => {
		let dir: string
		let store: Store

		beforeAll(async () => {
			dir = mkdtempSync(join(tmpdir(), 'tinystore-race-'))
			store = await way.open(dir)
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await removed(dir)
		})

		// contract: KV-14
		test(
			'two hundred updates all count, and one whose change throws stops no other',
			async () => {
				const sold = store.bucket<number>('sold', { type: 'int' })
				const broken = caught(
					sold.update('pen', () => {
						throw new Error('a change of its own')
					}),
				)
				await Promise.all(Array.from({ length: 200 }, () => sold.update('pen', oneMore)))
				expect(((await broken) as Error).message).toBe('a change of its own')
				expect(await sold.get('pen')).toBe(200)
			},
			slowDisk,
		)

		// contract: KV-14
		test('a signal ends an update that other writes keep coming before', async () => {
			const visits = store.bucket<number>('visits', { type: 'int' })
			const read = visits.entry.bind(visits)
			visits.entry = async key => {
				const found = await read(key)
				await withSignal(new AbortController().signal, () => visits.set(key, -1))
				return found
			}
			const err = await caught(
				withSignal(AbortSignal.timeout(500), () => visits.update('ann', oneMore)),
			)
			expect(err).toBeInstanceOf(CancelledError)
		})

		// contract: KV-33
		test(
			'fifty transactions that read and write one key all commit',
			async () => {
				const stock = store.bucket<number>('stock', { type: 'int' })
				const sell = () =>
					store.tx(async tx => {
						const count = (await tx.with(stock).get('pen')) ?? 0
						await tx.with(stock).set('pen', count + 1)
					})
				await Promise.all(Array.from({ length: 50 }, sell))
				expect(await stock.get('pen')).toBe(50)
			},
			slowDisk,
		)

		// contract: KV-33
		test('a transaction a key it read changes under each time gives up with a ConflictError', async () => {
			const stock = store.bucket<number>('changing', { type: 'int' })
			let runs = 0
			const sell = () =>
				store.tx(async tx => {
					const count = (await tx.with(stock).get('pen')) ?? 0
					await stock.update('pen', () => ++runs)
					await tx.with(stock).set('pen', count - 1)
				})
			const err = await givingUpEarly(() => caught(sell()))
			expect(err).toBeInstanceOf(ConflictError)
			expect((err as Error).message).toStartWith(
				'store.tx: other writes came first each time it was tried, for 30 seconds: ',
			)
			expect((err as ConflictError).what.check).toBe('0')
			expect(runs).toBe(8)
			expect(await stock.get('pen')).toBe(8)
		})

		// contract: CFG-18
		test(
			'fifty changes of one config all go through',
			async () => {
				const config = await store.config('raced', [{ rps: live(1) }])
				const before = config.version
				const change = (_: unknown, n: number) => config.update({ rps: n + 2 })
				await Promise.all(Array.from({ length: 50 }, change))
				expect(config.version).toBeGreaterThan(before + 49)
			},
			slowDisk,
		)
	})
}
