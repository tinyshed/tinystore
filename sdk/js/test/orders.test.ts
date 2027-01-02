// A test run in many orders: the seed picks which call the store answers
// next, among the orders a real server could give.

import { describe, expect, test } from 'bun:test'

import { type Bucket, InvalidError, OutcomeUnknownError } from '../src/index.ts'
import { openTemp, shuffleCalls } from '../src/testing.ts'
import { caught } from './ways.ts'

const library = process.env.TINYSTORE_LIBRARY

/** One build at a time, and its answer kept: it looks right, and a late answer to the first read builds again. */
function keeper(bucket: Bucket<string>, build: () => Promise<string>) {
	const running = new Map<string, Promise<string>>()
	return async (key: string) => {
		const kept = await bucket.get(key)
		if (kept !== undefined) return kept
		const other = running.get(key)
		if (other) return other
		const run = build().then(async value => {
			await bucket.set(key, value)
			running.delete(key)
			return value
		})
		running.set(key, run)
		return run
	}
}

async function keptOnce(bucket: Bucket<string>): Promise<void> {
	let builds = 0
	const get = keeper(bucket, async () => {
		builds++
		return 'answer'
	})
	await Promise.all([get('k'), get('k'), get('k')])
	expect(builds).toBe(1)
}

describe.skipIf(library === undefined)('orders', () => {
	// contract: WIRE-18
	test('a keeper that builds twice is found, and its seed finds it again', async () => {
		const failed = (await caught(
			shuffleCalls({ library, runs: 50 }, store => keptOnce(store.bucket('kept'))),
		)) as Error
		const again =
			/failed on run (\d+) of 50; the same order again: shuffleCalls\(\{ seed: (\d+) \}/.exec(
				failed.message,
			)!
		expect(Number(again[1])).toBeLessThan(20)
		expect(failed.message).toMatch(/\n {2}\d kv\.get kept k {2}answered, found: false\n/)
		expect(failed.message).toContain('kv.set kept k  asked')
		const seed = Number(again[2])
		for (let i = 0; i < 5; i++) {
			const same = (await caught(
				shuffleCalls({ library, seed }, store => keptOnce(store.bucket('kept'))),
			)) as Error
			expect(orderIn(same)).toBe(orderIn(failed))
		}
	}, 30_000)

	test('a right one passes them all', async () => {
		await shuffleCalls({ library, runs: 30 }, async store => {
			let builds = 0
			const once = store.once<string>('kept')
			const build = async () => `built ${++builds}`
			await Promise.all([once.run('k', build), once.run('k', build), once.run('k', build)])
			expect(builds).toBe(1)
		})
	}, 30_000)

	// contract: WIRE-18
	test('calls that wait for others are not waited for', async () => {
		await shuffleCalls({ library, runs: 10 }, async store => {
			const db = await store.database('app')
			await db.exec`create table stock (left integer)`
			await db.exec`insert into stock values (${2})`
			const lock = store.lock('till')
			const sold: number[] = []
			const buy = () =>
				lock.hold('1', () =>
					db.tx(async tx => {
						const left = await tx.scalar<number>`select left from stock`
						await tx.exec`update stock set left = ${left! - 1}`
						sold.push(left!)
					}),
				)
			await Promise.all([buy(), buy(), db.exec`create index if not exists by_left on stock (left)`])
			expect(sold).toEqual([2, 1])
		})
	}, 30_000)

	test('a subscription, a worker and a loop over rows go on beside other calls', async () => {
		await shuffleCalls({ library, runs: 10 }, async store => {
			const heard: string[] = []
			const chat = store.channel<string>('chat')
			const jobs = store.queue<string>('jobs')
			const listening = await chat.subscribe(({ value }) => void heard.push(value))
			const ran = new Promise<string>(resolve => {
				jobs.work(value => resolve(value))
			})
			await Promise.all([chat.publish('hi'), jobs.add('one')])
			expect(await ran).toBe('one')
			while (heard.length === 0) {
				await new Promise(resolve => setTimeout(resolve, 5))
			}
			expect(heard).toEqual(['hi'])
			await listening.stop()
		})
	}, 30_000)

	// contract: WIRE-18
	test('faults lose a write that was made, now and then', async () => {
		let lost = 0
		await shuffleCalls({ library, runs: 40, faults: true }, async store => {
			const kept = store.bucket<number>('kept', { type: 'int' })
			try {
				await kept.set('k', 1)
			} catch (err) {
				expect(err).toBeInstanceOf(OutcomeUnknownError)
				lost++
			}
			expect(await kept.get('k')).toBe(1)
		})
		expect(lost).toBeGreaterThan(0)
		expect(lost).toBeLessThan(20)
	}, 30_000)

	test('openTemp takes an order by itself, and refuses what is none', async () => {
		await using store = await openTemp({ library, order: 7 })
		const kept = store.bucket<number>('kept', { type: 'int' })
		await Promise.all([kept.set('a', 1), kept.set('a', 2), kept.get('a')])
		expect([1, 2]).toContain((await kept.get('a'))!)
		expect(await caught(openTemp({ library, order: 1.5 }))).toBeInstanceOf(InvalidError)
		expect(await caught(openTemp({ library, faults: true }))).toBeInstanceOf(InvalidError)
		expect(await caught(shuffleCalls({ runs: 0 }, () => {}))).toBeInstanceOf(InvalidError)
	})

	test('what is thrown that is no error is kept as the cause', async () => {
		const failed = (await caught(
			shuffleCalls({ library, runs: 1 }, () => Promise.reject('just text')),
		)) as Error
		expect(failed.cause).toBe('just text')
		expect(failed.message).toStartWith('just text\n\nfailed on run 1 of 1')
	})
})

function orderIn(err: Error): string {
	return err.message.slice(err.message.indexOf('the calls in the order'))
}
