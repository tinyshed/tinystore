// Each call skills/tinystore/SKILL.md names outside its program, so that
// `bun run check` holds it to the types. skill.test.ts fails on one that is
// not written here. Nothing runs this file.

import {
	ConflictError,
	type Database,
	type Files,
	InvalidError,
	LimitError,
	NotFoundError,
	type Queue,
	type Run,
	type Store,
	sql,
	type TinystoreError,
} from '../src/index.ts'
import { openTemp, recordCalls } from '../src/testing.ts'

interface T {
	id: number
	title: string
}
interface Viewer {
	editor: boolean
}

interface Handles {
	store: Store
	db: Database
	queue: Queue<T>
	files: Files
}

const value = 1
const name = 'some'
const key = 'a'

export async function statements({ db, queue }: Handles, job: T, ids: number[]) {
	await db.all<T>`…`
	await db.one<T>`…`
	await db.scalar<number>`…`
	await db.exec`…`
	await db.batch([sql`…`, queue.adding(job)])
	await db.all<T>`select * from some where id in ${sql.list(ids)} and id > ${value}`
}

export async function transactions({ store, db, queue }: Handles, job: T) {
	const live = db.live<T>`…`
	const { tag } = await live.read()
	const handle = queue
	const id = await db.tx(async tx => {
		const undo = await tx.undoable('1h')
		await tx.expectSame(live, tag)
		await tx.exec`…`
		await tx.one`…`
		await tx.table(name).count()
		await tx.with(handle).add(job)
		return undo
	})
	const undo = id
	await db.undo(undo)
	await store.tx(tx => tx.with(store.bucket<number>(name)).set(key, value))
	for await (const change of db.live<T>`…`.changes({ key: 'id' })) return change
}

export async function handles({ store, db }: Handles, rows: T[], viewer: Viewer, userId: string) {
	const v = rows[0]!
	const log = db.log<T>('edits')
	const { seq: ifSeq } = await log.append(key, v)
	await log.append(key, v, { ifSeq })
	await log.list(key)
	log.tail(key)

	const table = name
	const scope = { space: 1 }
	const mirror = db.mirror<T>(table, { key: 'id', gone: 'gone_at' })
	await mirror.diff(scope, rows)
	await mirror.replace(scope, rows)

	const visible = (who: Viewer) => (who.editor ? sql`1` : sql`0`)
	await db.table<T, Viewer>(name, { visible }).for(viewer).all()

	store.bucket('drafts').under(userId)
	return [db.queue(name), db.bucket(name), db.files(name), db.once(name)]
}

export async function keys({ store, files }: Handles, input: T, burst: number, after: string) {
	const path = 'a.pdf'
	const data = 'text'
	const fn = () => data
	await store.once(name).run(key, { input }, fn)
	await files.getOrCreate(path, () => ({ data }), { input })

	const bucket = store.bucket<number>(name, { ttl: '1m' })
	const taken = await bucket.create(key, value)
	const x = bucket
	const { items, next } = await x.list({ limit: 50, after })
	const change = (held: number | undefined) => (held ?? 0) + 1
	await bucket.update(key, v => change(v))
	const ifVersion = (await bucket.entry(key))?.version
	if (ifVersion !== undefined) await bucket.set(key, value, { ifVersion })

	store.counters(name)
	store.rateLimit(name, { rate: '10/m', burst })
	store.quota(name, { daily: '100/1d' })
	return { taken, items, next }
}

export async function jobs({ store, queue }: Handles, job: T, id: string, result: T) {
	const otherQueue = store.queue<never>('some-failed')
	store.queue(name, { attempts: 5, failedTo: otherQueue })
	store.queue(name, { keepDone: '7d' })
	queue.work(async (_job, run) => {
		await run.waitFor<T>('approval', { timeout: '7d' })
		return run.done(result)
	})
	await queue.answer(id, 'approval', value)
	await queue.add(job, { delay: '10m' })
	const fn = async (_run: Run) => {}
	store.schedule(name, { cron: '0 3 * * *', timeZone: 'UTC' }, fn)
	return (await queue.get(id))?.result
}

export async function search({ store }: Handles, id: string, doc: T) {
	const index = store.index<T>(name, { fields: { title: 2, body: 1 } })
	await index.set(id, doc)
	return index.search('red pears')
}

export async function tests(work: () => Promise<void>) {
	const store = await openTemp()
	return recordCalls(store, work)
}

export function told(error: TinystoreError): (string | undefined)[] {
	const classes = [ConflictError, LimitError, NotFoundError, InvalidError]
	return classes.some(kind => error instanceof kind)
		? [error.message, error.reason, error.fix]
		: [String(new Date())]
}
