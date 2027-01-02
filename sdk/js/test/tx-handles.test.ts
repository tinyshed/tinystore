// What tx.with gives of a handle: the calls its base declares and no other, so
// that a worker, a subscription or a walk inside a transaction does not
// compile, which tsc checks here, and is not there either.

import { afterAll, beforeAll, expect, test } from 'bun:test'

import type { Database, Store, TxQueue } from '../src/index.ts'
import { openTemp } from '../src/testing.ts'

let store: Store
let db: Database

beforeAll(async () => {
	store = await openTemp()
	db = await store.database('app', {
		migrations: { '0001_prices.sql': 'create table prices (sku text primary key, price integer)' },
	})
})

afterAll(() => store.close())

/** The calls of `names` that the handle has all the same. */
const held = (handle: object, ...names: string[]) => names.filter(name => name in handle)

test('a database’s transaction gives a handle’s own base', async () => {
	const emails = db.queue<string>('emails')
	const orders = db.once<number>('orders')
	const edits = db.log<string>('edits')
	const prices = db.mirror<{ sku: string; price: number }>('prices', { key: 'sku' })
	const chat = store.channel<string>('chat')
	const slot = await db.files('reports').reserve('a.txt', { size: 1, hold: '1m' })

	await db.tx(async tx => {
		const queue = tx.with(emails)
		// @ts-expect-error a worker takes jobs outside a transaction
		queue.work
		// @ts-expect-error a page of jobs is read outside a transaction
		queue.list
		expect(held(queue, 'work', 'list', 'all', 'watch', 'runDue')).toEqual([])
		expect(await queue.add('hi', { id: 'a' })).toBe(true)

		const answers = tx.with(orders)
		// @ts-expect-error an answer's age is asked outside a transaction
		answers.fetch
		expect(held(answers, 'fetch', 'clear', 'reseal')).toEqual([])
		expect(await answers.under('eu').run('k', () => 7)).toBe(7)

		const log = tx.with(edits)
		// @ts-expect-error a log is followed outside a transaction
		log.tail
		expect(held(log, 'tail', 'list', 'compact')).toEqual([])
		expect(await log.append('page', 'first')).toEqual({ seq: 1 })

		const mirror = tx.with(prices)
		// @ts-expect-error a run of a mirror commits by itself
		mirror.begin
		expect(held(mirror, 'begin')).toEqual([])
		expect((await mirror.replace({}, [{ sku: 'a', price: 1 }])).added).toHaveLength(1)

		const messages = tx.with(chat).under('room')
		// @ts-expect-error a transaction does not listen
		messages.subscribe
		expect(held(messages, 'subscribe', 'each', 'subscribers')).toEqual([])
		await messages.publish('hi')

		const place = tx.with(slot)
		// @ts-expect-error a slot takes its bytes outside a transaction
		place.put
		expect(held(place, 'put', 'upload', 'link', 'check')).toEqual([])
		await place.cancel()
	})

	expect((await emails.get('a'))?.value).toBe('hi')
	expect(await orders.under('eu').get('k')).toBe(7)
	expect((await edits.list('page')).items).toHaveLength(1)
	expect(await db.scalar<number>`select count(*) from prices`).toBe(1)
})

test('a store’s transaction gives a bucket its keys’ calls, the branch’s own among them', async () => {
	const stock = store.bucket<number>('stock')
	await store.tx(async tx => {
		const staged = tx.with(stock).under('eu')
		// @ts-expect-error a branch is walked outside a transaction
		staged.list
		expect(held(staged, 'list', 'all', 'count', 'update', 'reseal')).toEqual([])
		await staged.set('tea', 3)
		// its own write, which no other reader sees before the commit
		expect(await staged.get('tea')).toBe(3)
		expect(await stock.under('eu').get('tea')).toBeUndefined()
	})
	expect(await stock.under('eu').get('tea')).toBe(3)
})

test('what takes a transaction’s handle takes the whole handle too', async () => {
	const emails = db.queue<string>('emails')
	const invite = (queue: TxQueue<string>) => queue.add('welcome', { id: 'invite' })
	expect(await invite(emails)).toBe(true)
	expect(await db.tx(tx => invite(tx.with(emails)))).toBe(false)
})
