// Live queries as docs/sql/live-and-logs.md has them, through each way a store is
// reached: a read's tag, its changes, a transaction that expects an answer,
// and a connection lost under the changes.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { mkdtempSync, readFileSync } from 'node:fs'
import { createServer, connect as dial, type Socket } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

import {
	ConflictError,
	connect,
	type Database,
	InvalidError,
	type LiveChange,
	type Store,
	sql,
} from '../src/index.ts'
import { caught, removed, tokens, type Way, ways } from './ways.ts'

const PAGES = `create table pages (
	id    integer primary key,
	space integer not null,
	title text not null,
	open  integer not null default 0
)`

/** Long enough for a query opened from a tag to have run once, and to say that nothing came. */
const quiet = 300

interface Page {
	id: number
	title: string
}

/** The next change of a loop, its value. */
async function next<T>(changes: AsyncGenerator<LiveChange<T>>): Promise<LiveChange<T>> {
	const { value, done } = await changes.next()
	if (done) {
		throw new Error('the changes ended')
	}
	return value
}

for (const way of ways) {
	describe.skipIf(!way.ready)(`live queries through ${way.name}`, () => {
		let dir: string
		let store: Store
		let db: Database

		beforeAll(async () => {
			dir = mkdtempSync(join(tmpdir(), 'tinystore-live-'))
			store = await way.open(dir)
			db = await store.database('app', { migrations: [{ name: '0001_pages.sql', sql: PAGES }] })
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await removed(dir)
		})

		const tree = (space: number) =>
			db.live<Page>`select id, title from pages where space = ${space} order by id`

		const add = (id: number, space: number, title: string) =>
			db.exec`insert into pages (id, space, title) values (${id}, ${space}, ${title})`

		// contract: SQL-33
		test('a read gives its rows with a tag that says later whether they stand', async () => {
			await add(1, 1, 'Intro')
			const seen = await tree(1).read()
			expect(seen.rows).toEqual([{ id: 1, title: 'Intro' }])
			expect(JSON.parse(JSON.stringify(seen))).toEqual({
				rows: [{ id: 1, title: 'Intro' }],
				tag: seen.tag,
			})
			expect(await tree(1).isCurrent(seen.tag)).toBe(true)
			await add(2, 1, 'Limits')
			expect(await tree(1).isCurrent(seen.tag)).toBe(false)
		})

		// contract: SQL-34
		test('changes give the whole answer, then what moved, then go on from a tag', async () => {
			await add(20, 2, 'Intro')
			const changes = tree(2).changes({ key: 'id' })
			const first = await next(changes)
			expect(first).toMatchObject({ reset: true, added: [{ id: 20, title: 'Intro' }] })

			// while the program holds the first, what commits is one change
			await add(21, 2, 'New')
			await db.batch([
				sql`update pages set title = 'Start' where id = 20`,
				sql`insert into pages (id, space, title) values (22, 2, 'Third')`,
			])
			const moved = await next(changes)
			expect(moved).toMatchObject({
				reset: false,
				added: [
					{ id: 21, title: 'New' },
					{ id: 22, title: 'Third' },
				],
				changed: [{ id: 20, title: 'Start' }],
				gone: [],
			})
			await changes.return(undefined)

			const on = tree(2).changes({ key: ['id'], since: moved.tag })
			const waiting = next(on)
			// the answer it holds stands, and nothing comes
			expect(await Promise.race([waiting, sleep(quiet, 'nothing')])).toBe('nothing')
			await db.exec`delete from pages where id = 21`
			expect(await waiting).toMatchObject({ reset: false, added: [], changed: [], gone: [21] })
			await on.return(undefined)
		})

		test('an answer and a change past one message come whole', async () => {
			const wide = db.live<Page>`select id, title from pages where space = 3 order by id`
			const changes = wide.changes({ key: 'id' })
			expect((await next(changes)).added).toEqual([])
			await db.exec`with recursive n(i) as (select 1000 union all select i + 1 from n where i < 3999)
				insert into pages (id, space, title) select i, 3, hex(zeroblob(1000)) from n`
			const grown = await next(changes)
			expect(grown.added.length).toBe(3000)
			expect(grown.added.at(-1)?.id).toBe(3999)
			await changes.return(undefined)
			expect((await wide.read()).rows.length).toBe(3000)
		}, 30_000)

		// contract: SQL-35
		test("a table's query knows its key, and reads its rows as the table does", async () => {
			const pages = db.table<Page & { open: boolean }>('pages', { types: { open: 'bool' } })
			await add(40, 4, 'Intro')
			const changes = pages.where({ space: 4 }).live().changes()
			expect((await next(changes)).added).toMatchObject([{ id: 40, open: false }])
			await pages.where({ id: 40 }).update({ open: true })
			expect((await next(changes)).changed).toMatchObject([{ id: 40, open: true }])
			await changes.return(undefined)

			const keyless = (await caught(next(tree(4).changes()))) as Error
			expect(keyless).toBeInstanceOf(InvalidError)
			expect(keyless.message).toContain('key')
			const keyed = db.live`select space, id from pages where space = 3 limit 2`.changes({
				key: 'space',
			})
			const twice = (await caught(next(keyed))) as Error
			expect(twice.message).toContain('key space')
		})

		// contract: SQL-36
		test('a transaction that expects an answer is a conflict once it is another', async () => {
			await add(50, 5, 'Intro')
			const live = tree(5)
			const { tag } = await live.read()
			await db.tx(tx => tx.expectSame(live, tag))
			await add(51, 5, 'New')
			const conflict = await caught(
				db.tx(async tx => {
					await tx.expectSame(live, tag)
					await tx.exec`delete from pages where space = 5`
				}),
			)
			expect(conflict).toBeInstanceOf(ConflictError)
			expect(await db.scalar<number>`select count(*) from pages where space = 5`).toBe(2)
		})

		test('expectSame takes a live query of its own database, and a tag', async () => {
			const live = tree(5)
			const { rows, tag } = await live.read()
			const other = await store.database('other')
			const elsewhere = await caught(other.tx(tx => tx.expectSame(live, tag)))
			expect(elsewhere).toBeInstanceOf(InvalidError)
			expect((elsewhere as Error).message).toContain('expected in another database')
			const answer = { rows, tag } as never
			expect(await caught(db.tx(tx => tx.expectSame(answer, tag)))).toBeInstanceOf(InvalidError)
			expect(await caught(db.tx(tx => tx.expectSame(live, answer)))).toBeInstanceOf(InvalidError)
		})

		test('the changes end with the loop, and with the store', async () => {
			for await (const change of tree(5).changes({ key: 'id' })) {
				expect(change.reset).toBe(true)
				break
			}
			const other: Way = way
			const second = mkdtempSync(join(tmpdir(), 'tinystore-live-'))
			const closing = await other.open(second)
			const app = await closing.database('app', {
				migrations: [{ name: '0001_pages.sql', sql: PAGES }],
			})
			const changes = app.live`select id from pages`.changes({ key: 'id' })
			await next(changes)
			const waiting = changes.next().then(
				() => undefined,
				() => undefined,
			)
			await closing.close()
			await waiting
			await other.leave(second)
			await removed(second)
		}, 30_000)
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
	const address = server.address() as { port: number }
	return {
		port: address.port,
		cut: () => {
			for (const socket of sockets) socket.destroy()
		},
		close: () => server.close(),
	}
}

const remote = ways.find(way => way.name === 'a remote server over TCP')!

// contract: SQL-34
test.skipIf(!remote.ready)(
	'changes go on over a lost connection from the last tag, whole again only when the answer moved',
	async () => {
		const dir = mkdtempSync(join(tmpdir(), 'tinystore-live-cut-'))
		const keeper = await remote.open(dir)
		const migrations = [{ name: '0001_pages.sql', sql: PAGES }]
		const db = await keeper.database('app', { migrations })
		const { endpoints } = JSON.parse(
			readFileSync(join(remote.home(dir), 'server', 'SERVE'), 'utf8'),
		)
		const proxy = await proxied(Number(endpoints[1].split(':').at(-1)))
		const store = await connect(`tcp://127.0.0.1:${proxy.port}`, { token: tokens.admin })
		const tree = (await store.database('app')).live<Page>`select id, title from pages order by id`
		const changes = tree.changes({ key: 'id' })
		const first = await next(changes)

		const waiting = next(changes)
		await sleep(quiet)
		proxy.cut()
		expect(await Promise.race([waiting, sleep(quiet, 'nothing')])).toBe('nothing')
		await db.exec`insert into pages (id, space, title) values (1, 1, 'Intro')`
		const added = await waiting
		expect([first.reset, added.reset, added.added.length]).toEqual([true, false, 1])

		// written while the program holds the change, and its connection is gone
		proxy.cut()
		await db.exec`insert into pages (id, space, title) values (2, 1, 'Limits')`
		const whole = await next(changes)
		expect([whole.reset, whole.added.length]).toEqual([true, 2])

		await changes.return(undefined)
		await store.close()
		proxy.close()
		await keeper.close()
		await remote.leave(dir)
		await removed(dir)
	},
	30_000,
)
