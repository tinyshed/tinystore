// Logs and a table's changes as docs/guides/sql/logs.md and changes.md have
// them, through each way a store is reached: numbers within a key, a tail with
// no gap and nothing twice, a compaction, and a connection lost under a tail.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { mkdtempSync, readFileSync } from 'node:fs'
import { createServer, connect as dial, type Socket } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import {
	ConflictError,
	connect,
	type Database,
	InvalidError,
	type Store,
	sql,
} from '../src/index.ts'
import { caught, removed, tokens, ways } from './ways.ts'

const ORDERS = `create table orders (id integer primary key, item text not null);
create table seats (flight integer, seat text, primary key (flight, seat))`

interface Edit {
	by: number
}

/** The next of a loop that does not end. */
async function next<T>(loop: AsyncGenerator<T>): Promise<T> {
	const { value, done } = await loop.next()
	if (done) {
		throw new Error('the loop ended')
	}
	return value
}

const sum = (state: Edit | undefined, entries: { value: Edit }[]) => ({
	by: entries.reduce((total, each) => total + each.value.by, state?.by ?? 0),
})

for (const way of ways) {
	describe.skipIf(!way.ready)(`logs through ${way.name}`, () => {
		let dir: string
		let store: Store
		let db: Database

		beforeAll(async () => {
			dir = mkdtempSync(join(tmpdir(), 'tinystore-log-'))
			store = await way.open(dir)
			db = await store.database('app', { migrations: [{ name: '0001_orders.sql', sql: ORDERS }] })
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await removed(dir)
		})

		// contract: SQL-70
		// contract: SQL-71
		test('each key numbers its own, in a transaction too, and ifSeq conflicts', async () => {
			const edits = db.log<Edit>('numbers', { keep: '30d' })
			expect(await edits.append(7, { by: 1 })).toEqual({ seq: 1 })
			expect(await edits.append('other', { by: 1 })).toEqual({ seq: 1 })
			const seq = await db.tx(async tx => {
				await tx.exec`insert into orders (item) values ('lamp')`
				return (await tx.with(edits).append(7, { by: 2 }, { ifSeq: 1 })).seq
			})
			expect(seq).toBe(2)
			await caught(
				db.tx(tx =>
					tx
						.with(edits)
						.append(7, { by: 3 })
						.then(() => Promise.reject(new Error('no'))),
				),
			)
			expect(await caught(edits.append(7, { by: 3 }, { ifSeq: 1 }))).toBeInstanceOf(ConflictError)
			const all = await Promise.all(Array.from({ length: 50 }, () => edits.append(8, { by: 1 })))
			expect(all.map(each => each.seq).sort((a, b) => a - b)).toEqual(all.map((_, at) => at + 1))

			const page = await edits.list(7, { limit: 1 })
			expect(page).toMatchObject({ items: [{ seq: 1, value: { by: 1 } }], next: 1, newest: 2 })
			expect(Math.abs(Date.now() - (page.items[0]?.at.getTime() ?? 0))).toBeLessThan(60_000)
			const rest = await edits.list(7, { after: page.next })
			expect([rest.items.map(each => each.seq), rest.next, rest.reset]).toEqual([
				[2],
				undefined,
				undefined,
			])
			expect(await caught(edits.list(7, { after: Number.NaN }))).toBeInstanceOf(InvalidError)
			expect(await caught(edits.append(7, undefined as never))).toBeInstanceOf(InvalidError)
		})

		// contract: SQL-72
		test('a tail gives the rows, then each commit, with no gap and nothing twice', async () => {
			const edits = db.log<Edit>('tailed')
			for (let n = 1; n <= 3; n++) await edits.append(7, { by: n })
			const tail = edits.tail(7, { after: 1 })
			expect([(await next(tail)).seq, (await next(tail)).seq]).toEqual([2, 3])
			const waiting = next(tail)
			await edits.append(8, { by: 9 })
			await db.tx(tx => tx.with(edits).append(7, { by: 4 }))
			expect(await waiting).toMatchObject({ seq: 4, value: { by: 4 } })
			const writing = Promise.all(Array.from({ length: 100 }, (_, by) => edits.append(7, { by })))
			for (let seq = 5; seq <= 104; seq++) expect((await next(tail)).seq).toBe(seq)
			await writing
			await tail.return(undefined)
		})

		// contract: SQL-73
		test('a compaction becomes the state a reader behind begins with', async () => {
			const edits = db.log<Edit>('compacted')
			expect(await edits.compact(7, sum)).toEqual({ seq: 0 })
			for (let n = 1; n <= 3; n++) await edits.append(7, { by: n })
			const made = await edits.compact(7, async (state, entries) => {
				await edits.append(7, { by: 100 })
				return sum(state, entries)
			})
			expect(made).toEqual({ seq: 3, state: { by: 6 } })
			const tail = edits.tail(7, { after: 2 })
			expect(await next(tail)).toEqual({ reset: true, seq: 3, state: { by: 6 } })
			expect((await next(tail)).seq).toBe(4)
			await tail.return(undefined)
			const beaten = edits.compact(7, async (state, entries) => {
				await edits.compact(7, sum)
				return sum(state, entries)
			})
			expect(await caught(beaten)).toBeInstanceOf(ConflictError)
			expect((await edits.list(7)).reset).toEqual({ reset: true, seq: 4, state: { by: 106 } })
		})

		// contract: SQL-79
		test('a deleted key resets a tail that had it all, and goes with its row', async () => {
			const edits = db.log<Edit>('deleted')
			await edits.append(7, { by: 1 })
			const tail = edits.tail(7)
			expect((await next(tail)).seq).toBe(1)
			const waiting = next(tail)
			await db.exec`insert into orders (id, item) values (700, 'lamp')`
			const remove = (fails: boolean) =>
				db.tx(async tx => {
					await tx.exec`delete from orders where id = 700`
					expect(await tx.with(edits).delete(7)).toBe(true)
					if (fails) throw new Error('no')
				})
			await caught(remove(true))
			expect((await edits.list(7)).items).toHaveLength(1)
			await remove(false)
			expect(await waiting).toEqual({ reset: true, seq: 2 })
			expect(await edits.delete(7)).toBe(false)
			expect(await edits.append(7, { by: 2 })).toEqual({ seq: 3 })
			expect((await next(tail)).seq).toBe(3)
			await tail.return(undefined)
			expect(await edits.delete(7)).toBe(true)
			expect((await edits.list(7, { after: 1 })).reset).toEqual({ reset: true, seq: 4 })
		})

		// contract: SQL-73
		test('bytes stay bytes, and a state past one message comes whole', async () => {
			const updates = db.log<Uint8Array>('bytes')
			await updates.append(1, new Uint8Array([0, 255, 7]))
			expect((await updates.list(1)).items[0]?.value).toEqual(new Uint8Array([0, 255, 7]))
			await updates.append(1, new Uint8Array())
			expect((await updates.list(1, { after: 1 })).items[0]?.value).toEqual(new Uint8Array())
			const large = new Uint8Array(3_000_000).map((_, at) => at)
			await updates.compact(1, () => large)
			const tail = updates.tail(1)
			const first = await next(tail)
			expect(first.reset && first.seq).toBe(2)
			expect(
				Buffer.compare(first.reset ? (first.state ?? large.slice(1)) : large.slice(1), large),
			).toBe(0)
			await tail.return(undefined)
			expect(Buffer.compare((await updates.list(1)).reset?.state ?? large.slice(1), large)).toBe(0)
			expect(await db.dropLog('bytes')).toBe(true)
			expect(await db.dropLog('bytes')).toBe(false)
		})

		// contract: SQL-76
		test("a table's changes name every row written, live and from a number", async () => {
			const orders = db.changes('orders', { keep: '7d' })
			const { newest } = await orders.list()
			const tail = orders.tail({ after: newest })
			const first = next(tail)
			await db.exec`insert into orders (id, item) values (70, 'desk')`
			expect(await first).toEqual({ seq: newest + 1, op: 'insert', key: 70 })
			await db.batch([
				sql`update orders set item = 'x' where id = 70`,
				sql`delete from orders where id = 70`,
			])
			expect([await next(tail), await next(tail)]).toEqual([
				{ seq: newest + 2, op: 'update', key: 70 },
				{ seq: newest + 3, op: 'delete', key: 70 },
			])
			await tail.return(undefined)
			const seats = db.changes('seats')
			await seats.list()
			await db.exec`insert into seats values (7, 'A1')`
			expect((await seats.list()).items).toEqual([{ seq: 1, op: 'insert', key: [7, 'A1'] }])
			expect(await db.dropChanges('seats')).toBe(true)
		})
	})
}

/** A TCP proxy before a server, whose `cut` ends every connection through it as a network does. */
async function proxied(port: number) {
	const sockets = new Set<Socket>()
	const server = createServer(near => {
		const far = dial(port, '127.0.0.1')
		for (const [socket, other] of [
			[near, far],
			[far, near],
		] as const) {
			sockets.add(socket)
			socket.on('data', bytes => other.write(bytes))
			socket.on('error', () => {})
			socket.on('close', () => {
				sockets.delete(socket)
				other.destroy()
			})
		}
	})
	await new Promise<void>(listening => server.listen(0, '127.0.0.1', listening))
	return {
		port: (server.address() as { port: number }).port,
		cut: () => {
			for (const socket of sockets) socket.destroy()
		},
		close: () => server.close(),
	}
}

const remote = ways.find(way => way.name === 'a remote server over TCP')!

// contract: SQL-72
test.skipIf(!remote.ready)(
	'a tail goes on over a lost connection from its place, with no gap and nothing twice',
	async () => {
		const dir = mkdtempSync(join(tmpdir(), 'tinystore-log-lost-'))
		const keeper = await remote.open(dir)
		const near = (await keeper.database('app')).log<Edit>('edits')
		for (let n = 1; n <= 3; n++) await near.append(7, { by: n })
		const serve = readFileSync(join(remote.home(dir), 'server', 'SERVE'), 'utf8')
		const proxy = await proxied(Number(JSON.parse(serve).endpoints[1].split(':').at(-1)))
		const store = await connect(`tcp://127.0.0.1:${proxy.port}`, { token: tokens.admin })
		const tail = (await store.database('app')).log<Edit>('edits').tail(7)
		expect((await next(tail)).seq).toBe(1)
		// in the middle of a page the program holds, and then while it waits
		proxy.cut()
		await near.append(7, { by: 4 })
		expect([(await next(tail)).seq, (await next(tail)).seq, (await next(tail)).seq]).toEqual([
			2, 3, 4,
		])
		const waiting = next(tail)
		proxy.cut()
		await near.append(7, { by: 5 })
		expect((await waiting).seq).toBe(5)
		await tail.return(undefined)
		await store.close()
		proxy.close()
		await keeper.close()
		await remote.leave(dir)
		await removed(dir)
	},
	30_000,
)
