// What a mistake of a program's author is told: a reason and a fix on the
// error, however it is printed, an option the call does not know, and a name
// an earlier release had.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { spawnSync } from 'node:child_process'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { inspect } from 'node:util'

import { errorOf, mistake, withGone } from '../src/errors.ts'
import {
	type BucketOptions,
	type Database,
	InvalidError,
	LimitError,
	type LogPage,
	limits,
	live,
	logger,
	type Migrations,
	type Page,
	type Query,
	type Store,
	sql,
	TinystoreError,
	WaitingError,
} from '../src/index.ts'
import { checkOptions, named } from '../src/options.ts'
import { openTemp } from '../src/testing.ts'
import { reasons } from '../src/wire/reasons.ts'
import { caught } from './ways.ts'

let store: Store
let db: Database

beforeAll(async () => {
	store = await openTemp()
	db = await store.database('app', {
		migrations: { '0001_notes.sql': 'create table notes (id integer primary key, title text)' },
	})
})

afterAll(() => store.close())

/** What a call throws, whether at once or as its promise. */
async function thrown(call: () => unknown): Promise<TinystoreError> {
	const error = await caught((async () => call())())
	expect(error).toBeInstanceOf(TinystoreError)
	return error as TinystoreError
}

// contract: ERR-08
describe('a reason and a fix', () => {
	test('an error says what to write instead, its message as it was', async () => {
		const error = await thrown(() => db.all`select * from orders`)
		expect(error).toBeInstanceOf(InvalidError)
		expect(error.reason).toBe('sql/missing-table')
		expect(error.fix).toBe(reasons['sql/missing-table'].fix)
		expect(error.message).toContain('no such table: orders')
		expect(error.message).not.toContain('\n')
		expect(String(error)).toBe(
			`InvalidError: ${error.message}\n${error.fix}\n(reason sql/missing-table)`,
		)
	})

	test('a bound an older server names is its reason, and one unknown is none', () => {
		const old = errorOf('limit', 'too many', { limit: 'set_many documents', bound: '1000' })
		expect(old).toBeInstanceOf(LimitError)
		expect(old.reason).toBe('limit/set-many-documents')
		expect(old.fix).toBe(reasons['limit/set-many-documents'].fix)
		expect('reason' in errorOf('limit', 'too many', { limit: 'a bound of tomorrow' })).toBe(false)
	})

	test('a reason of a newer server is kept, without a fix', () => {
		const error = errorOf('invalid', 'no', { reason: 'sql/of-tomorrow' })
		expect(error.reason).toBe('sql/of-tomorrow')
		expect('fix' in error).toBe(false)
		expect(String(error)).toBe('InvalidError: no\n(reason sql/of-tomorrow)')
	})

	test('an error that has no reason prints as it did', () => {
		const error = new InvalidError('no')
		expect(String(error)).toBe('InvalidError: no')
		expect(Object.keys(error)).not.toContain('reason')
	})

	test('console.error and JSON have the fix and the reason, and a clone its message', () => {
		const error = mistake('tx/bypassed', 'made around')
		const shown = inspect(error)
		expect(shown.indexOf('fix:')).toBeGreaterThan(shown.indexOf('made around'))
		expect(shown.indexOf('reason:')).toBeGreaterThan(shown.indexOf('fix:'))
		expect(JSON.parse(JSON.stringify(error))).toMatchObject({
			code: 'invalid',
			fix: reasons['tx/bypassed'].fix,
			reason: 'tx/bypassed',
		})
		expect(structuredClone(error).message).toBe('made around')
	})

	test('an uncaught one ends the program with the fix on a line of its own', () => {
		const errors = pathToFileURL(join(import.meta.dirname, '..', 'src', 'errors.ts')).href
		const code = `import { mistake } from ${JSON.stringify(errors)}; throw mistake('tx/bypassed', 'made around')`
		const args = process.versions.bun === undefined ? ['--input-type=module', '-e'] : ['-e']
		const ran = spawnSync(process.execPath, [...args, code], { encoding: 'utf8' })
		expect(ran.status).not.toBe(0)
		const lines = ran.stderr.split('\n').map(line => line.trim())
		const at = (start: string) => lines.findIndex(line => line.startsWith(start))
		expect(at('InvalidError: made around')).toBeGreaterThan(-1)
		expect(at('fix: ')).toBeGreaterThan(at('InvalidError: made around'))
		expect(at('reason: ')).toBe(at('fix: ') + 1)
	})

	test('a line of a logger stays one line', () => {
		const lines: string[] = []
		const log = logger('app', {
			console: 'json',
			to: { write: line => lines.push(line) },
			env: false,
		})
		log.error('refused', { err: mistake('tx/bypassed', 'made around') })
		expect(lines).toHaveLength(1)
		expect(lines[0]!.trimEnd()).not.toContain('\n')
		expect(lines[0]).toContain('made around')
	})

	test('a run that waits says to let it through', () => {
		const error = new WaitingError('approved')
		expect(error.reason).toBe('jobs/caught-wait')
		expect(error.fix).toBe(reasons['jobs/caught-wait'].fix)
	})
})

// contract: ERR-09
describe('an option the call does not know', () => {
	test('a misspelt one is refused with the nearest', async () => {
		// @ts-expect-error the type refuses it too, where types are checked
		const error = await thrown(() => store.bucket('sessions', { tll: '30d' }))
		expect(error).toBeInstanceOf(InvalidError)
		expect(error.reason).toBe('option/unknown')
		expect(error.message).toBe('kv bucket sessions: no option `tll`; did you mean `ttl`?')
	})

	test('one near none is told which there are', async () => {
		const error = await thrown(() => store.lock('invoices', { colour: 'red' } as never))
		expect(error.message).toBe('lock invoices: no option `colour`; it takes `ttl`, `maxHold`')
	})

	test('openers, calls, options inside options and a query’s steps all refuse', async () => {
		const wrong = { zzz: 1 } as never
		const notes = db.table('notes')
		const bucket = store.bucket('b')
		const queue = store.queue('q')
		const files = store.files('f')
		const calls: Record<string, () => unknown> = {
			counters: () => store.counters('c', wrong),
			rateLimit: () => store.rateLimit('r', { rate: '1/s', zzz: 1 } as never),
			quota: () =>
				store.quota('q', { day: { limit: 1, calendar: 'day', timeZone: 'UTC', zzz: 1 } as never }),
			index: () => store.index('i', wrong),
			'index vectors': () => store.index('i', { vectors: { dimensions: 3, zzz: 1 } } as never),
			semaphore: () => store.semaphore('s', { limit: 1, zzz: 1 } as never),
			once: () => store.once('o', wrong),
			queue: () => store.queue('q', wrong),
			backoff: () => store.queue('q', { backoff: { initial: '1s', max: '2s', zzz: 1 } } as never),
			schedule: () => store.schedule('s', { every: '1h', zzz: 1 } as never, () => {}),
			alert: () =>
				store.alert('a', { every: '1h', notify: queue, check: () => true, zzz: 1 } as never),
			files: () => store.files('f', wrong),
			directory: () => store.directory('d', wrong),
			events: () => store.events('e', wrong),
			logger: () => logger('l', wrong),
			'store.logger': () => store.logger('l', wrong),
			counter: () => store.metrics.counter('m', wrong),
			timer: () => store.metrics.timer('t', wrong),
			database: () => store.database('app', wrong),
			backup: () => store.backup('never.zip', wrong),
			config: () => store.config('c', [{ a: 1 }], wrong),
			openTemp: () => openTemp(wrong),
			table: () => db.table('notes', wrong),
			'table deleted': () => db.table('notes', { deleted: { column: 'd', zzz: 1 } } as never),
			mirror: () => db.mirror('notes', { key: 'id', zzz: 1 } as never),
			log: () => db.log('l', wrong),
			changes: () => db.changes('notes', wrong),
			fork: () => db.fork('other', wrong),
			undo: () => db.undo('none', wrong),
			'bucket.set': () => bucket.set('k', 1, wrong),
			'bucket.create': () => bucket.create('k', 1, { ifVersion: 'x' } as never),
			'bucket.take': () => bucket.take('k', wrong),
			'bucket.expire': () => bucket.expire('k', '1h', wrong),
			'bucket.list': () => bucket.list(wrong),
			'bucket.all': () => bucket.all(wrong).next(),
			'queue.add': () => queue.add(1, wrong),
			'queue.adding': () => queue.adding(1, wrong),
			'queue.runs': () => queue.runs(wrong),
			'queue.work': () => queue.work(() => {}, wrong),
			'queue.list': () => queue.list(wrong),
			'files.put': () => files.put('a', 'b', wrong),
			'files.list': () => files.list(wrong),
			'files.rename': () => files.rename('a', 'b', wrong),
			'lock.hold': () => store.lock('l').hold('k', () => {}, wrong),
			'channel.subscribe': () => store.channel('c').subscribe(() => {}, wrong),
			'events.append': () => store.events('e').append('x', {}, wrong),
			'table.list': () => notes.orderBy('id').list(wrong),
			'table.update': () => notes.where({ id: 1 }).update({ title: 'a' }, wrong),
			'table.delete': () => notes.where({ id: 1 }).delete(wrong),
			// @ts-expect-error a restore takes no options
			'table.restore': () => notes.where({ id: 1 }).restore(wrong),
			// @ts-expect-error nor does a purge
			'table.purge': () => notes.where({ id: 1 }).purge(wrong),
			'table.upsert': () =>
				notes.upsert({ id: 1 }, { conflict: 'id', update: ['title'], zzz: 1 } as never),
			'live.changes': () => db.live`select 1 as one`.changes(wrong).next(),
			'metrics.names': () => store.metrics.names(wrong),
			'tx bucket.set': () => store.tx(tx => tx.with(bucket).set('k', 1, wrong)),
		}
		const passed: string[] = []
		for (const [name, call] of Object.entries(calls)) {
			const error = (await caught((async () => call())())) as TinystoreError | undefined
			if (error?.reason !== 'option/unknown') {
				passed.push(`${name}: ${error?.message}`)
			}
		}
		expect(passed).toEqual([])
		expect(await bucket.has('k')).toBe(false)
	})

	test('a call that takes no options says so', async () => {
		const marked = db.table('marked', { deleted: 'deleted_at' }).where({ id: 1 })
		// @ts-expect-error a restore has no version to keep to
		const error = await thrown(() => marked.restore({ ifVersion: 1 }))
		expect(error.message).toBe('table marked: restore: no option `ifVersion`; it takes none')
	})

	test('a misspelt condition of a write is refused, and nothing is written', async () => {
		const rows = db.table<{ id: number; title: string }>('notes')
		await db.exec`insert or replace into notes values (1, 'kept')`
		const bucket = store.bucket<string>('conditions')
		await bucket.set('k', 'kept')
		const files = store.files('conditions')
		await files.put('a', 'kept')
		const edits = db.log<string>('conditions')
		const mirror = db.mirror<{ id: number; title: string }>('notes', { key: 'id' })
		const settings = await store.config('conditions', [{ rate: live(1) }])
		const wrong = (name: string) => ({ [name]: 'x' }) as never
		const list = [{ id: 1, title: 'lost' }]
		const where = { id: 1 }
		const writes: Record<string, () => unknown> = {
			'bucket.set': () => bucket.set('k', 'lost', wrong('ifVersoin')),
			'bucket.take': () => bucket.take('k', wrong('ifVersoin')),
			'bucket.delete': () => bucket.delete('k', wrong('ifVersoin')),
			'bucket.expire': () => bucket.expire('k', '1ms', wrong('ifVersoin')),
			'store.tx bucket.delete': () =>
				store.tx(tx => tx.with(bucket).delete('k', wrong('ifVersoin'))),
			'files.put': () => files.put('a', 'lost', wrong('ifMacth')),
			'files.delete': () => files.delete('a', wrong('ifMacth')),
			'files.copy': () => files.copy('a', 'a', wrong('ifMacth')),
			'files.rename': () => files.rename('a', 'b', wrong('ifMacth')),
			'files.setMaxSize': () => files.setMaxSize('1MiB', wrong('ifCurent')),
			'files.upload': () => files.upload('a', wrong('ifMacth')),
			'table.update': () => rows.where(where).update({ title: 'lost' }, wrong('ifVersoin')),
			'table.delete': () => rows.where(where).delete(wrong('ifVersoin')),
			'table.upsert': () =>
				rows.upsert(list, { conflict: 'id', update: ['title'], were: { title: 'x' } } as never),
			'tx.table.delete': () =>
				db.tx(tx => tx.table('notes').where(where).delete(wrong('ifVersoin'))),
			'log.append': () => edits.append('p', 'lost', wrong('ifSqe')),
			'mirror.replace': () => mirror.replace({}, list, wrong('ifSaem')),
			'mirror.replace minKept': () => mirror.replace({}, list, wrong('minKetp')),
			'mirror.begin': () => mirror.begin({}, wrong('ifSaem')),
			'mirror.upsert': () => mirror.upsert(list, wrong('gnoe')),
			'db.undo': () => db.undo('x', wrong('ifUnchagned')),
			'config.update': () => settings.update({ rate: 2 }, wrong('ifVersoin')),
			'queue.add': () => store.queue('conditions').add(1, wrong('dedupee')),
		}
		for (const [name, write] of Object.entries(writes)) {
			const error = (await caught((async () => write())())) as TinystoreError | undefined
			expect([name, error?.reason]).toEqual([name, 'option/unknown'])
			expect(error?.message).toContain('did you mean')
		}
		expect(await bucket.get('k')).toBe('kept')
		expect(await (await files.get('a'))?.text()).toBe('kept')
		expect(await rows.all()).toEqual([{ id: 1, title: 'kept' }])
		expect((await edits.list('p')).newest).toBe(0)
		expect(settings.value.rate).toBe(1)
		expect((await store.queue('conditions').counts()).waiting).toBe(0)
	})

	test('undefined says nothing, and a class’s own fields are not options', () => {
		const names = named<BucketOptions>({ ttl: true, idle: true, type: true, encrypted: true })
		class Defaults {
			ttl = '1d'
			owner = 'ann'
		}
		checkOptions('a bucket', { tll: undefined }, names)
		checkOptions('a bucket', new Defaults(), names)
		checkOptions('a bucket', undefined, names)
		checkOptions('a bucket', Object.assign(Object.create(null), { ttl: '1d' }), names)
		expect(() => checkOptions('a bucket', { constructor: 1 }, names)).toThrow('no option')
	})

	test('the nearest is found past case, underscores, a swap and a longer name', () => {
		const names = named<{ contentType: 1; ttl: 1; expiresAt: 1; limit: 1 }>({
			contentType: true,
			ttl: true,
			expiresAt: true,
			limit: true,
		})
		const near = {
			content_type: 'contentType',
			TTL: 'ttl',
			defaultTtl: 'ttl',
			expires: 'expiresAt',
			limti: 'limit',
		}
		for (const [given, known] of Object.entries(near)) {
			expect(() => checkOptions('a put', { [given]: 1 }, names)).toThrow(
				`did you mean \`${known}\`?`,
			)
		}
	})
})

describe('a name an earlier release had', () => {
	test('reading it says what to write now', () => {
		const error = (() => {
			try {
				// its type is never, which an editor strikes through
				return limits.querySeries as unknown
			} catch (err) {
				return err as TinystoreError
			}
		})() as TinystoreError
		expect(error).toBeInstanceOf(InvalidError)
		expect(error.reason).toBe('name/gone')
		expect(error.message).toBe('limits.querySeries is gone since 0.14.0')
		expect(error.fix).toContain('Take the cut out')
	})

	test('every page is { items, next }, and the field its engine gave it says so', async () => {
		const held = await openTemp()
		const file = await held.database('pages', {
			migrations: { '0001_notes.sql': 'create table notes (id integer primary key)' },
		})
		await file.exec`insert into notes values (1), (2)`
		const bucket = held.bucket<number>('b')
		const queue = held.queue<number>('q')
		const files = held.files('f')
		const events = held.events('e')
		const { metrics } = held
		for (const each of [1, 2]) {
			await bucket.set(each, each)
			await queue.add(each, { id: `${each}` })
			await files.put(`${each}`, 'text')
			await events.append('opened', { each })
			const labels = { host: `${each}`, [`of_${each}`]: 'yes' }
			const samples = [[Date.now() - 1000, each]] as const
			await metrics.ingest({ name: `m${each}`, kind: 'gauge', labels, samples })
		}
		const range = { since: '1h', where: {}, limit: 1 } as const
		const grouped = { ...range, name: 'm1', op: 'avg' } as const
		const rows = file.table<{ id: number }>('notes').orderBy('id')
		const pages: [string, string, Page<unknown>][] = [
			['KvPage', 'entries', await bucket.list({ limit: 1 })],
			['JobPage', 'jobs', await queue.list({ limit: 1 })],
			['FilePage', 'files', await files.list({ limit: 1 })],
			['EventsPage', 'events', await events.list({ limit: 1 })],
			['RowPage', 'rows', await rows.list({ limit: 1 })],
			['NamePage', 'names', await metrics.names({ prefix: 'm', limit: 1 })],
			['LabelPage', 'labels', await metrics.labelNames('m1', { limit: 1 })],
			['ValuePage', 'values', await metrics.labelValues('m1', 'host')],
			['SeriesPage', 'series', await metrics.read({ ...range, name: 'm1' })],
			['AggregatePage', 'groups', await metrics.aggregate(grouped)],
			[
				'ComparePage',
				'groups',
				await metrics.compareGroups({
					name: 'm1',
					op: 'avg',
					window: '15m',
					against: '1h',
					limit: 1,
				}),
			],
		]
		const fields = new Set(pages.map(([, field]) => field))
		for (const [owner, field, page] of pages) {
			expect([owner, page.items.length]).toEqual([owner, 1])
			const read = page as Page<unknown> & Record<string, unknown>
			const error = await thrown(() => {
				const { [field]: had } = read
				return had
			})
			expect(error.message).toBe(`${owner}.${field} is gone since 0.16.0`)
			expect([error.reason, error.fix]).toEqual(['name/gone', 'Read `page.items`.'])
			for (const other of fields) {
				expect([owner, other, other !== field && read[other] !== undefined]).toEqual([
					owner,
					other,
					false,
				])
			}
			const shown = page.next === undefined ? ['items'] : ['items', 'next']
			expect(Object.keys({ ...page })).toEqual(shown)
			expect(Object.keys(JSON.parse(JSON.stringify(page)))).toEqual(shown)
			expect(inspect(page)).not.toContain('gone')
		}
		expect(pages.filter(([, , { next }]) => next !== undefined).map(([owner]) => owner)).toEqual([
			'KvPage',
			'JobPage',
			'FilePage',
			'EventsPage',
			'RowPage',
			'NamePage',
			'LabelPage',
		])
		// new in the same release, so that no earlier field is gone: a run's page and a log's
		const edits = file.log<string>('edits')
		await edits.append('p', 'a')
		const log: LogPage<string> = await edits.list('p')
		const numbered: Page<unknown, number> = log
		expect(numbered).toEqual({ items: [expect.objectContaining({ seq: 1 })], newest: 1 } as never)
		expect((log as unknown as { entries?: unknown }).entries).toBeUndefined()
		expect(await queue.runs()).toEqual({ items: [] })
		await held.close()
	})

	test('nothing that prints, copies, compares or spreads the value meets it', () => {
		const plain = () => ({ items: [1], next: 'n' })
		const page = withGone('limits', plain()) as ReturnType<typeof plain>
		expect(Object.keys(page)).toEqual(['items', 'next'])
		expect({ ...page }).toEqual(plain())
		expect(page).toEqual(plain())
		expect(plain()).toEqual(page)
		expect(JSON.stringify(page)).toBe(JSON.stringify(plain()))
		expect(structuredClone(page)).toEqual(plain())
		for (const options of [{}, { showHidden: true }, { getters: true }]) {
			expect(inspect(page, options)).toContain('items')
		}
		expect(inspect(page)).toBe(inspect(plain()))
		expect(inspect(limits)).toContain('valueBytes')
		const printed = spawnSync(
			process.execPath,
			[
				'-e',
				"const o = Object.defineProperties({ a: 1 }, { b: { get() { throw new Error('met') } } }); console.log(o)",
			],
			{ encoding: 'utf8' },
		)
		expect(printed.stderr).toBe('')
		// Bun before 1.5 names the getter, and no runtime may call it
		expect(printed.stdout.replace(/\s|,/g, '')).toMatch(/^\{a:1(b:\[Getter\])?\}$/)
	})
})

test('a migration is named by its number and what it does', async () => {
	// @ts-expect-error a number alone is no name
	const numbered: Migrations = { '0001': 'create table a (id)' }
	const read: Record<string, string> = { '0001': 'create table a (id)' }
	const files: Migrations[] = [numbered, read]
	for (const migrations of files) {
		const error = await thrown(() => store.database('misnamed', { migrations }))
		expect(error.reason).toBe('sql/migration-name')
	}
	const inCode: Migrations = { '0001_a': 'create table a (id)' }
	await store.database('in-code', { migrations: inCode })
	// the same migration once it is a file
	await store.database('in-code', { migrations: { '0001_a.sql': 'create table a (id)' } })
})

test('the refusals the SDK makes itself have their reasons', async () => {
	const other = await store.database('other')
	const ruled = db.table('notes', { visible: () => sql`1` })
	const inFile = db.files('f')
	const late = () => db.tx(tx => tx.with(db.queue('late')).add(1))
	const expected: [string, () => unknown][] = [
		['option/duration', () => store.bucket('b', { ttl: '15 minutes' as never })],
		['name/invalid', () => store.bucket('My Bucket')],
		['sql/placeholders', () => db.all('select ?', 1, 2)],
		['sql/placeholders', () => db.table('notes').where('id = ?').all()],
		['sql/no-condition', () => db.table('notes').delete()],
		['sql/no-viewer', () => (ruled as never as Query).all()],
		['page/wrong-cursor', () => db.table('notes').orderBy('id').list({ after: 'x' })],
		['tx/bypassed', () => db.tx(() => db.exec`select 1`)],
		['tx/new-handle', late],
		['tx/other-file', () => db.tx(tx => tx.with(other.bucket('b')).get('k'))],
		['tx/other-file', () => db.batch([store.queue('q').adding(1)])],
		['tx/streams-inside', () => db.tx(tx => tx.with(inFile).upload('a'))],
		['tx/slow-call', () => db.tx(() => store.lock('l').hold('k', () => {}))],
		[
			'locks/nested-hold',
			() => store.lock('l').hold('k', () => store.lock('l').hold('k', () => {})),
		],
	]
	for (const [reason, call] of expected) {
		expect((await thrown(call)).reason).toBe(reason)
	}
	const closed = await openTemp()
	const bucket = closed.bucket('b')
	await closed.close()
	expect((await thrown(() => bucket.get('k'))).reason).toBe('store/closed')
})
