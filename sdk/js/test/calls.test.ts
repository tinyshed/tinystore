// What a store was asked: a test's recording, through every way a store is
// reached, and the calls kept of a trace.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { mkdtempSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

import { InvalidError, open, type Store, sql, withTrace } from '../src/index.ts'
import { openTemp, recordCalls } from '../src/testing.ts'
import { shareOf } from '../src/trace-calls.ts'
import { caught, removed, ways } from './ways.ts'

const library = process.env.TINYSTORE_LIBRARY
const pages = {
	migrations: [
		{
			name: '0001_pages.sql',
			sql: 'create table pages (id integer primary key, space integer, title text)',
		},
	],
}
const traceId = 'a1'.repeat(16)

for (const way of ways) {
	describe.skipIf(!way.ready)(`the calls recorded through ${way.name}`, () => {
		let dir: string
		let store: Store

		beforeAll(async () => {
			dir = mkdtempSync(join(tmpdir(), 'tinystore-calls-'))
			store = await way.open(dir)
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await removed(dir)
		})

		// contract: WIRE-17
		test('a read in a loop shows as one line of fifty, its values left out', async () => {
			const db = await store.database('app', pages)
			await db.batch(
				Array.from(
					{ length: 50 },
					(_, i) => sql`insert into pages values (${i}, 1, ${`page ${i}`})`,
				),
			)
			const calls = await recordCalls(store, async () => {
				const all = await db.all<{ id: number }>`select id from pages`
				for (const { id } of all) {
					await db.one`select title
						from pages where id = ${id}`
				}
			})
			expect(calls.length).toBe(51)
			expect(calls[0]).toMatchObject({
				method: 'sql.all',
				name: 'app',
				text: 'select id from pages',
				inTx: false,
				place: expect.stringMatching(/test\/calls\.test\.ts:\d+$/),
			})
			expect(calls.every(call => call.took! > 0)).toBe(true)
			const [loop] = calls.summed().filter(sum => sum.count === 50)
			expect(loop).toMatchObject({
				method: 'sql.one',
				text: 'select title from pages where id = ?',
			})
			expect(calls.summary()).toMatch(
				/^51 calls\n {2}×50 sql\.one app select title from pages where id = \? {2}\(.* ms, .*calls\.test\.ts:\d+\)\n {3}×1 sql\.all/,
			)
		})

		test('every engine is named by its handle, one opened before the recording too', async () => {
			const sessions = store.bucket<number>('sessions', { type: 'int' })
			await sessions.set('before', 1)
			const queue = store.queue<number>('emails')
			const calls = await recordCalls(store, async () => {
				await sessions.get('before')
				await queue.add(1)
				await store.files('reports').put('a.txt', 'a')
				await store.channel('chat').publish('hi')
				await store.events('audit').append('opened')
				await store.lock('invoices').hold('42', () => {})
			})
			expect(calls.map(({ method, name }) => `${method} ${name}`)).toEqual([
				'kv.get sessions',
				'jobs.add emails',
				'blobs.put reports',
				'channels.publish chat',
				'records.append audit',
				'locks.hold invoices',
				'locks.release undefined',
			])
		})

		test('a transaction is one call, and each statement in it another', async () => {
			const db = await store.database('app', pages)
			const sessions = store.bucket<number>('sessions', { type: 'int' })
			const calls = await recordCalls(store, async () => {
				await db.tx(async tx => {
					await tx.scalar`select count(*) from pages`
					await tx.exec`update pages set space = ${2} where id = ${3}`
				})
				await store.tx(async tx => {
					const held = (await tx.with(sessions).get('a')) ?? 0
					await tx.with(sessions).set('a', held + 1)
				})
			})
			expect(calls.map(({ method, name, inTx }) => [method, name, inTx])).toEqual([
				['sql.tx', 'app', false],
				['sql.scalar', 'app', true],
				['sql.exec', 'app', true],
				['kv.get', 'sessions', true],
				['kv.tx', 'sessions', false],
			])
			const [whole, ...inside] = calls
			expect(whole!.took!).toBeGreaterThanOrEqual(inside[0]!.took! + inside[1]!.took!)
		})
	})
}

describe.skipIf(library === undefined)('a recording', () => {
	// contract: WIRE-17
	test('leaves out what the SDK does for itself, and ends with its work', async () => {
		await using store = await openTemp({ library })
		const log = store.logger('api', { console: 'off' })
		const kept = store.bucket('kept')
		const calls = await recordCalls(store, async () => {
			log.info('a line')
			await log.flush()
			await kept.get('a')
		})
		await kept.get('b')
		expect(calls.map(call => call.method)).toEqual(['kv.get'])
	})

	test('a stream that stays open took its first answer, and work that throws throws', async () => {
		await using store = await openTemp({ library })
		const chat = store.channel<string>('chat')
		const calls = await recordCalls(store, async () => {
			const listening = await chat.subscribe(() => {})
			await sleep(60)
			await listening.stop()
		})
		expect(calls[0]!.method).toBe('channels.subscribe')
		expect(calls[0]!.took!).toBeLessThan(50)
		const failed = await caught(recordCalls(store, () => Promise.reject(new Error('mine'))))
		expect((failed as Error).message).toBe('mine')
	})
})

describe.skipIf(library === undefined)('the calls of a trace', () => {
	// contract: WIRE-17
	test('are summed, with no value in them, and read beside its lines', async () => {
		await using store = await openTemp({ library, traceCalls: true })
		const db = await store.database('app', pages)
		await withTrace({ traceId }, async () => {
			for (let i = 1; i <= 20; i++) {
				await db.exec`insert into pages values (${i}, 1, ${'a secret'})`
			}
			await db.tx(tx => tx.all`select id from pages`)
		})
		await db.all`select 1`
		const seen = await store.calls({ traceId })
		expect(seen.count).toBe(22)
		expect(seen.calls[0]).toMatchObject({
			method: 'sql.exec',
			name: 'app',
			text: 'insert into pages values (?, 1, ?)',
			count: 20,
			inTx: false,
		})
		expect(seen.calls.find(call => call.inTx)?.method).toBe('sql.all')
		expect(seen.summary()).toMatch(/^22 calls, .* ms\n {2}×20 sql\.exec app insert/)
		const { items: events } = await store.events().list({ traceId })
		expect(events.map(event => [event.stream, event.name])).toEqual([['tinystore_calls', 'calls']])
		expect(JSON.stringify(events[0]!.fields)).not.toContain('secret')
	})

	test('are kept of a slow trace, and not of a quick one or one outside', async () => {
		await using store = await openTemp({ library, traceCalls: { slowerThan: '40ms' } })
		const kept = store.bucket('kept')
		await withTrace({ traceId }, () => kept.get('a'))
		const slow = 'b2'.repeat(16)
		await withTrace({ traceId: slow }, async () => {
			await kept.get('a')
			await sleep(80)
			await kept.get('a')
		})
		await withTrace({ traceId: 'no trace' }, () => kept.get('a'))
		expect((await store.calls({ traceId })).count).toBe(0)
		const seen = await store.calls({ traceId: slow })
		expect(seen.count).toBe(2)
		expect(seen.took).toBeGreaterThanOrEqual(75)
	})

	test('are written by themselves once the trace is quiet, and by the close', async () => {
		const dir = mkdtempSync(join(tmpdir(), 'tinystore-calls-'))
		const store = await open(dir, { embedded: true, library, traceCalls: true })
		const kept = store.bucket('kept')
		await withTrace({ traceId }, () => kept.get('a'))
		await sleep(1_700)
		expect(await store.events('tinystore_calls').count()).toBe(1)
		await withTrace({ traceId }, () => kept.get('a'))
		await store.close()
		const again = await open(dir, { embedded: true, library })
		expect((await again.calls({ traceId })).count).toBe(2)
		await again.close()
		await removed(dir)
	})

	test('past a hundred different calls, those not met before are summed by their method', async () => {
		await using store = await openTemp({ library, traceCalls: true })
		const db = await store.database('app', pages)
		await withTrace({ traceId }, async () => {
			for (let i = 0; i < 150; i++) {
				await db.all(`select ${i}`)
			}
			await db.all('select 0')
		})
		const seen = await store.calls({ traceId })
		expect(seen.count).toBe(151)
		expect(seen.calls.length).toBe(101)
		expect(seen.calls[0]).toMatchObject({ method: 'sql.all', count: 50, text: undefined })
		expect(seen.calls[1]).toMatchObject({ text: 'select 0', count: 2 })
	})

	test('a share of traces is the same everywhere, and about the share asked for', async () => {
		const ids = Array.from({ length: 20_000 }, (_, i) => i.toString(16).padStart(32, '0'))
		const kept = ids.filter(id => shareOf(id) < 0.1).length
		expect(kept).toBeGreaterThan(1_600)
		expect(kept).toBeLessThan(2_400)
		// what every SDK must answer, so that processes of several keep the same traces
		expect(shareOf(traceId).toFixed(6)).toBe('0.863974')
	})

	test('an open that would keep no trace is refused', async () => {
		for (const traceCalls of [{}, { sample: 2 }, { slowerThan: 'soon' as '1s' }]) {
			expect(await caught(openTemp({ library, traceCalls }))).toBeInstanceOf(InvalidError)
		}
	})
})
