// jobs as docs/guides/jobs/README.md has it over the protocol, through each way a store
// is reached: ids, answers, steps, progress, cancels, schedules, alerts, pages, a
// schema, concurrency and dedupe, the handlers running here while the
// server's loop claims their jobs.

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { mkdtempSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

import {
	CancelledError,
	CorruptError,
	type Failed,
	InvalidError,
	LimitError,
	NotFoundError,
	type Notice,
	open,
	type StandardSchemaV1,
	type Store,
	WaitingError,
} from '../src/index.ts'
import { caught, removed, until, ways } from './ways.ts'

function fail(): never {
	throw new Error('push service 503')
}

/** A check that finds what the test set last, or throws it. */
function finding(first: unknown): { finds: unknown; check: () => boolean } {
	const answer = {
		finds: first,
		check: () => {
			if (answer.finds instanceof Error) {
				throw answer.finds
			}
			return answer.finds as boolean
		},
	}
	return answer
}

interface Reminder {
	userId: number
	text: string
}

/** A Standard Schema of reminders, as zod's or valibot's would check them. */
const reminderSchema: StandardSchemaV1<unknown, Reminder> = {
	'~standard': {
		version: 1,
		vendor: 'test',
		validate: value => {
			const reminder = value as Partial<Reminder> | null
			return typeof reminder?.userId === 'number' && typeof reminder.text === 'string'
				? { value: reminder as Reminder }
				: { issues: [{ message: 'a reminder has a userId and a text', path: ['userId'] }] }
		},
	},
}

for (const way of ways) {
	describe.skipIf(!way.ready)(`jobs through ${way.name}`, () => {
		let dir: string
		let store: Store

		beforeAll(async () => {
			dir = mkdtempSync(join(tmpdir(), 'tinystore-jobs-'))
			store = await way.open(dir)
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await removed(dir)
		})

		test('an id adds a job once, set makes it whatever it was, update changes one not started, cancel takes it', async () => {
			const later = store.queue<{ text: string }>('later')
			const id = 'chat:42:draft-1'
			expect(await later.add({ text: 'hi' }, { id, delay: '1h' })).toBe(true)
			expect(await later.add({ text: 'hi again' }, { id, delay: '1h' })).toBe(false)
			const added = await later.get(id)
			expect([added?.state, added?.value, added?.attempt]).toEqual(['scheduled', { text: 'hi' }, 0])

			await later.set(id, { text: 'edited' }, { delay: '2h' })
			expect((await later.get(id))?.value).toEqual({ text: 'edited' })
			expect(await later.update(id, { text: 'edited twice' })).toBe(true)
			const updated = await later.get(id)
			expect([updated?.value, updated?.state]).toEqual([{ text: 'edited twice' }, 'scheduled'])

			expect(await later.cancel(id)).toBe(true)
			expect(await later.get(id)).toBeUndefined()
			expect(await later.update(id, { text: 'too late' })).toBe(false)
			expect(await later.cancel(id)).toBe(false)
		})

		// contract: JOB-24
		test("a job due inside its quiet hours is due at their end, and a call's own wins over its queue's", async () => {
			const zone = 'UTC'
			const now = new Date()
			const hour = (n: number) => `${String((now.getUTCHours() + n + 24) % 24).padStart(2, '0')}:00`
			const quiet = { from: hour(-1), to: hour(2), timeZone: zone }
			const pushes = store.queue<{ text: string }>('pushes-at-night', { quiet })
			await pushes.add({ text: 'held' }, { id: 'held' })
			await pushes.add({ text: 'urgent' }, { id: 'urgent', quiet: false })
			const end = new Date(now)
			end.setUTCHours(now.getUTCHours() + 2, 0, 0, 0)
			expect((await pushes.get('held'))?.at).toEqual(end)
			expect(((await pushes.get('urgent'))?.at.getTime() ?? 0) - now.getTime()).toBeLessThan(60_000)
			const refused = pushes.add(
				{ text: 'x' },
				{ quiet: { from: '23:00', to: '23:00', timeZone: zone } },
			)
			expect(await caught(refused)).toBeInstanceOf(InvalidError)
		})

		// contract: JOB-17
		test('upsert adds a job, or brings the one there to the call and keeps its time', async () => {
			const polls = store.queue<{ group: string }>('polls')
			expect(await polls.upsert('group:1', { group: '241-327' }, { every: '3m' })).toBe(true)
			const added = await polls.get('group:1')
			expect(await polls.upsert('group:1', { group: '241-327' }, { every: '3m' })).toBe(false)
			expect(await polls.upsert('group:1', { group: 'renamed' }, { every: '3m' })).toBe(true)
			const renamed = await polls.get('group:1')
			expect([renamed?.value, renamed?.at]).toEqual([{ group: 'renamed' }, added?.at])
			expect(await polls.upsert('group:1', { group: 'renamed' }, { every: '1h' })).toBe(true)
			expect((await polls.get('group:1'))?.repeat?.startsWith('@every 1h')).toBe(true)
			await store.tx(async tx => {
				await tx.with(polls).upsert('group:2', { group: '2' }, { every: '1h' })
			})
			expect((await polls.get('group:2'))?.state).toBe('scheduled')
		})

		// contract: JOB-22, JOB-23
		test('gather appends what arrives under one id to one job, due settle after the last', async () => {
			const batch = store.queue<{ course: number }[]>('notify-batch')
			const first = await batch.gather('grades:7', [{ course: 1 }], { settle: '5m', max: '1h' })
			await sleep(20)
			const second = await batch.gather('grades:7', [{ course: 2 }], { settle: '5m', max: '1h' })
			expect([first.added, first.count, second.added, second.count]).toEqual([true, 1, false, 2])
			expect(second.at.getTime()).toBeGreaterThan(first.at.getTime())
			const job = await batch.get('grades:7')
			expect([job?.value, job?.at]).toEqual([[{ course: 1 }, { course: 2 }], second.at])

			const notes = store.queue<{ course: number }>('notify-one')
			await notes.add({ course: 1 }, { id: 'one' })
			// @ts-expect-error a gather compiles only for a queue whose value is a list
			expect(await caught(notes.gather('one', [{ course: 2 }], { settle: '5m' }))).toBeInstanceOf(
				InvalidError,
			)
		})

		// contract: JOB-19
		test("a job's term shows, and a job past it is gone with its id free", async () => {
			const polls = store.queue<{ group: string }>('terms')
			const before = Date.now()
			await polls.upsert('group:1', { group: '241-327' }, { every: '3m', ttl: '14d' })
			const term = (await polls.get('group:1'))?.expiresAt?.getTime() ?? 0
			expect(term - before).toBeGreaterThanOrEqual(14 * 24 * 3600 * 1000 - 1000)
			expect(
				await polls.add({ group: 'x' }, { id: 'past', expiresAt: new Date(Date.now() - 1000) }),
			).toBe(true)
			expect(await polls.get('past')).toBeUndefined()
			expect(await polls.add({ group: 'x' }, { id: 'past' })).toBe(true)
			const both = polls.add({ group: 'x' }, { id: 'both', ttl: '1h', expiresAt: new Date() })
			expect(await caught(both)).toBeInstanceOf(InvalidError)
		})

		test('a worker runs each job as it falls due, the value first and the run second', async () => {
			const reminders = store.queue<Reminder>('reminders')
			const ran: [number, string | undefined, number][] = []
			const worker = reminders.work(async ({ userId }, run) => {
				ran.push([userId, run.id, run.attempt])
			})
			await reminders.add({ userId: 1, text: 'Call mom' }, { id: 'r1' })
			await reminders.add({ userId: 2, text: 'Drink water' })
			await until(() => ran.length === 2)
			await worker.stop()
			expect(ran).toEqual([
				[1, 'r1', 1],
				[2, undefined, 1],
			])
			expect(await reminders.get('r1')).toBeUndefined()
		})

		test('what a handler returns settles its job: a throw retries, retry counts its run, snooze does not, fail ends it', async () => {
			const pushes = store.queue<string>('pushes', { backoff: { initial: '1h', max: '2h' } })
			for (const id of ['done', 'thrown', 'retry', 'snooze', 'fail', 'unreturned']) {
				await pushes.add(id, { id })
			}
			const ran = await pushes.runDue(async (how, run) => {
				switch (how) {
					case 'thrown':
						throw new Error('the provider is down')
					case 'retry':
						return run.retry('10m')
					case 'snooze':
						return run.snooze('10m')
					case 'fail':
						return run.fail('the provider no longer knows the token')
					case 'unreturned':
						run.snooze('10m')
				}
			})
			expect(ran).toBe(6)

			expect(await pushes.get('done')).toBeUndefined()
			const thrown = await pushes.get('thrown')
			expect([thrown?.state, thrown?.attempt, thrown?.error]).toEqual([
				'scheduled',
				1,
				'the provider is down',
			])
			const retry = await pushes.get('retry')
			expect([retry?.state, retry?.attempt]).toEqual(['scheduled', 1])
			const snooze = await pushes.get('snooze')
			expect([snooze?.state, snooze?.attempt]).toEqual(['scheduled', 0])
			const fail = await pushes.get('fail')
			expect([fail?.state, fail?.error]).toEqual([
				'failed',
				'the provider no longer knows the token',
			])
			const unreturned = await pushes.get('unreturned')
			expect([unreturned?.state, unreturned?.attempt]).toEqual(['scheduled', 1])
			expect(unreturned?.error).toContain('run.snooze(…)')

			// contract: JOB-03
			expect(await pushes.add('fail', { id: 'fail' })).toBe(true) // a failed job holds no id
			const again = await pushes.get('fail')
			expect([again?.state, again?.attempt, again?.error]).toEqual([
				'waiting',
				0,
				'the provider no longer knows the token',
			])
		})

		test('a step one attempt kept is found by the next, which runs only the steps left', async () => {
			const orders = store.queue<{ order: number }>('orders')
			await orders.add({ order: 7 }, { id: 'order:7' })
			let charged = 0
			const attempts: string[] = []
			const ran = await orders.runDue(async (_, run) => {
				const charge = await run.step('charge', () => {
					charged++
					return { charge: 'ch_1' }
				})
				attempts.push(`${run.attempt}:${charge.charge}`)
				if (run.attempt === 1) {
					return run.retry(new Date(0))
				}
			})
			expect(ran).toBe(2)
			expect(attempts).toEqual(['1:ch_1', '2:ch_1'])
			expect(charged).toBe(1)
		})

		test('what a handler reports shows while its job runs, and a report past 4 KiB is refused', async () => {
			const videos = store.queue<{ video: number }>('videos')
			await videos.add({ video: 3 }, { id: 'video:3' })
			let release!: () => void
			const released = new Promise<void>(resolve => {
				release = resolve
			})
			let refused: unknown
			const worker = videos.work(async (_, run) => {
				try {
					run.setProgress('x'.repeat(5000))
				} catch (err) {
					refused = err
				}
				run.setProgress({ frames: 120 })
				await released
			})
			await until(async () => (await videos.get('video:3'))?.progress !== undefined)
			const running = await videos.get('video:3')
			expect([running?.state, running?.progress]).toEqual(['running', { frames: 120 }])
			expect(refused).toBeInstanceOf(LimitError)
			expect((refused as LimitError).reason).toBe('limit/progress-bytes')
			release()
			await worker.stop()
			expect(await videos.get('video:3')).toBeUndefined()
		})

		test('a cancel tells a running handler to stop, and what it returns then settles nothing', async () => {
			const exports = store.queue<{ report: number }>('exports')
			await exports.add({ report: 9 }, { id: 'export:9' })
			let reason: unknown
			const worker = exports.work(async (_, run) => {
				await new Promise<void>(resolve => run.signal.addEventListener('abort', () => resolve()))
				reason = run.signal.reason
				return run.fail('it should settle nothing')
			})
			await until(async () => (await exports.get('export:9'))?.state === 'running')
			expect(await exports.cancel('export:9')).toBe(true)
			await until(() => reason !== undefined)
			expect(reason).toBeInstanceOf(CancelledError)
			await worker.stop()
			expect(await exports.get('export:9')).toBeUndefined()
		})

		// contract: JOB-29
		test("a done job's result is in get, a watch and a list of done jobs while keepDone keeps it", async () => {
			const syncs = store.queue<{ account: number }>('syncs', { keepDone: '1h' })
			await syncs.add({ account: 1 }, { id: 'account-1' })
			await syncs.runDue((_, run) => run.done({ rows: 812 }))
			const job = await syncs.get('account-1')
			expect([job?.state, job?.result]).toEqual(['done', { rows: 812 }])
			const { items: jobs } = await syncs.list({ state: 'done' })
			expect(jobs.map(job => job.id)).toEqual(['account-1'])
			expect((await syncs.list()).items).toEqual([])
			expect(await syncs.add({ account: 1 }, { id: 'account-1' })).toBe(true) // it holds no id
			await syncs.runDue((_, run) => {
				expect(() => run.done('x'.repeat(1 << 20))).toThrow(LimitError)
			})

			const plain = store.queue<number>('syncs-not-kept', { keepDone: '0s' })
			await plain.add(1, { id: 'a' })
			const watch = plain.watch('a')
			await watch.next()
			await plain.runDue((_, run) => run.done(42))
			let last: unknown
			for await (const job of watch) last = [job.state, job.result]
			expect(last).toEqual(['done', 42])
			expect(await plain.get('a')).toBeUndefined()
		})

		// contract: JOB-29
		test('a result is kept where the queue says nothing, and a job without one is gone', async () => {
			const db = await store.database('sums')
			for (const sums of [store.queue<number>('sums'), db.queue<number>('sums')]) {
				await sums.add(1, { id: 'sum-1' })
				await sums.add(2, { id: 'no-result' })
				await sums.runDue((n, run) => (n === 1 ? run.done(42) : undefined))
				expect((await sums.get('sum-1'))?.result).toBe(42)
				expect(await sums.get('no-result')).toBeUndefined()
				expect(await sums.add(1, { id: 'sum-1' })).toBe(true) // it holds no id
			}
		})

		// contract: JOB-30
		test('a job that failed for good goes to the queue for it, and a queue of its own or another file is refused', async () => {
			const failed = store.queue<Failed<{ id: number }>>('imports-failed')
			const imports = store.queue<{ id: number }>('imports', { attempts: 1, failedTo: failed })
			await imports.add({ id: 1 }, { id: 'import-1' })
			const lasts: boolean[] = []
			await imports.runDue((_, run) => {
				lasts.push(run.lastAttempt)
				throw new Error('no such file')
			})
			expect(lasts).toEqual([true])
			const told: Failed<{ id: number }>[] = []
			await failed.runDue(job => void told.push(job))
			expect(told).toEqual([
				{ id: 'import-1', queue: 'imports', value: { id: 1 }, error: 'no such file', attempts: 1 },
			])
			const db = await store.database('elsewhere')
			expect(() => db.queue('imports', { failedTo: failed })).toThrow('a queue of its own file')
			expect(() => store.queue('imports-failed', { failedTo: failed })).toThrow('not to itself')
		})

		// contract: JOB-30, JOB-33
		test("a database's queue fails into another of its file, and an answer commits with its rows", async () => {
			const db = await store.database('approvals', {
				migrations: [{ name: '0001_approved.sql', sql: 'create table approved (id text)' }],
			})
			const failed = db.queue<Failed<number>>('refunds-failed')
			const refunds = db.queue<number>('refunds', { attempts: 1, failedTo: failed, keepDone: '1h' })
			await refunds.add(1, { id: '41' })
			const refund = () =>
				refunds.runDue(async (_, run) => {
					const ok = await run.waitFor<boolean>('approval')
					return ok ? run.done('paid') : run.fail('refused')
				})
			await refund()
			await db.tx(async tx => {
				await tx.exec`insert into approved values ('41')`
				expect(await tx.with(refunds).answer('41', 'approval', false)).toBe(true)
			})
			await refund()
			expect((await failed.list()).items.map(job => job.value.error)).toEqual(['refused'])
		})

		// contract: JOB-31, JOB-32
		test('a check is asked before a job whose last run threw runs again, and what it cannot say a person settles', async () => {
			const courses = store.queue<string>('courses', {
				backoff: { initial: '1ms', max: '1ms' },
				keepDone: '1h',
			})
			const remote: string[] = []
			const create = (name: string) => {
				remote.push(name)
				throw new TypeError('fetch failed: socket closed')
			}
			await courses.add('physics', { id: 'physics' })
			const asked: unknown[] = []
			const check = (name: string) => {
				asked.push(name)
				return remote.includes(name) ? { done: remote.indexOf(name) } : ('not-done' as const)
			}
			await until(async () => {
				await courses.runDue(create, { check })
				return (await courses.get('physics'))?.state === 'done'
			})
			expect([remote, asked, (await courses.get('physics'))?.result]).toEqual([
				['physics'],
				['physics'],
				0,
			])

			await courses.add('a message', { id: 'sent?' })
			await courses.runDue(create, { check: 'unknown' })
			expect((await courses.get('sent?'))?.state).toBe('unknown')
			expect(await courses.add('a message', { id: 'sent?' })).toBe(false)
			expect((await courses.counts()).unknown).toBe(1)
			expect(await courses.settle('sent?', { done: 42 })).toBe(true)
			expect(await courses.settle('sent?', 'not-done')).toBe(false)
			const settled = await courses.get('sent?')
			expect([settled?.state, settled?.result]).toEqual(['done', 42])
			expect(remote).toEqual(['physics', 'a message'])
		})

		// contract: JOB-33
		test('a run that waits for an answer ends, and its job starts again with it, its steps kept', async () => {
			const refunds = store.queue<{ cents: number }>('refunds', { keepDone: '1h' })
			await refunds.add({ cents: 100 }, { id: 'refund:41' })
			let quoted = 0
			const caughtByAll: unknown[] = []
			const worker = refunds.work(async (_, run) => {
				await run.step('quote', () => ++quoted)
				try {
					const told = await run.waitFor<{ approved: boolean }>('approval', { timeout: '7d' })
					return run.done(told)
				} catch (err) {
					if (err instanceof WaitingError) throw err
					caughtByAll.push(err)
				}
			})
			await until(async () => (await refunds.get('refund:41'))?.state === 'blocked')
			const blocked = await refunds.get('refund:41')
			expect([blocked?.waitsFor, blocked?.attempt]).toEqual(['approval', 0])
			expect((await refunds.list({ state: 'blocked' })).items.length).toBe(1)
			expect(await refunds.answer('refund:41', 'approval', { approved: true })).toBe(true)
			await until(async () => (await refunds.get('refund:41'))?.state === 'done')
			await worker.stop()
			expect((await refunds.get('refund:41'))?.result).toEqual({ approved: true })
			expect([quoted, caughtByAll]).toEqual([1, []])
			expect(await caught(refunds.answer('refund:41', 'approval', 1))).toBeInstanceOf(NotFoundError)
		})

		// contract: JOB-33
		test('a wait that is over gives undefined, and a handler that swallows its end fails its attempt', async () => {
			const waits = store.queue<string>('waits', { attempts: 1, keepDone: '1h' })
			await waits.add('over', { id: 'over' })
			await waits.add('swallowed', { id: 'swallowed' })
			await waits.add('wrapped', { id: 'wrapped' })
			const given: unknown[] = []
			const handle = () =>
				waits.runDue(async (how, run) => {
					if (how === 'over') {
						given.push(await run.waitFor('approval', { timeout: '1ms' }))
						return
					}
					try {
						await run.waitFor('approval')
					} catch (cause) {
						if (how === 'wrapped') throw new Error('the refund stopped', { cause })
					}
				})
			await until(async () => {
				await handle()
				return given.length > 0
			})
			expect(given).toEqual([undefined])
			const swallowed = await waits.get('swallowed')
			expect(swallowed?.state).toBe('failed')
			expect(swallowed?.error).toContain('let a WaitingError through')
			expect((await waits.get('wrapped'))?.state).toBe('blocked')
		})

		// contract: JOB-34
		test('a schedule keeps its runs and says when one last went well', async () => {
			let fails = false
			const sync = store.schedule(
				'sync-runs',
				{ every: '1h' },
				(run): unknown => {
					if (fails) throw new Error('the remote is down')
					return run.done({ rows: 812 })
				},
				{ attempts: 1, runs: { keep: '90d' } },
			)
			await sync.runNow()
			await until(async () => (await sync.get())?.lastSuccess !== undefined)
			fails = true
			await sync.runNow()
			await until(async () => (await sync.get())?.error !== undefined)
			const page = await sync.runs({ limit: 1 })
			expect(page.items.map(run => [run.outcome, run.error])).toEqual([
				['failed', 'the remote is down'],
			])
			const rest = await sync.runs({ after: page.next })
			expect(rest.items.map(run => [run.outcome, run.result, run.id])).toEqual([
				['done', { rows: 812 }, 'sync-runs'],
			])
			expect((await sync.get())?.lastSuccess).toEqual({
				startedAt: rest.items[0]?.startedAt as Date,
				endedAt: rest.items[0]?.endedAt as Date,
			})
			await sync.stop()
		})

		test('a watch follows its job through its progress to its end, and an id with no job yields nothing', async () => {
			const clips = store.queue<{ clip: number }>('clips')
			await clips.add({ clip: 1 }, { id: 'clip:1' })
			const seen: string[] = []
			const watching = (async () => {
				for await (const job of clips.watch('clip:1')) {
					seen.push(job.progress === undefined ? job.state : `${job.state} ${job.progress}`)
				}
			})()
			await until(() => seen.length > 0)
			let release!: () => void
			const released = new Promise<void>(resolve => {
				release = resolve
			})
			const worker = clips.work(async (_, run) => {
				run.setProgress(0.5)
				await released
			})
			await until(() => seen.at(-1) === 'running 0.5')
			release()
			await watching
			expect([seen[0], seen.at(-1)]).toEqual(['waiting', 'done 0.5'])
			await worker.stop()

			const nothing: unknown[] = []
			for await (const job of clips.watch('clip:never')) {
				nothing.push(job)
			}
			expect(nothing).toEqual([])
		})

		test('a watch of a job a cancel took ends cancelled', async () => {
			const clips = store.queue<{ clip: number }>('clips')
			await clips.add({ clip: 2 }, { id: 'clip:2', delay: '1h' })
			const states: string[] = []
			const watching = (async () => {
				for await (const job of clips.watch('clip:2')) {
					states.push(job.state)
				}
			})()
			await until(() => states.length > 0)
			expect(await clips.cancel('clip:2')).toBe(true)
			await watching
			expect(states).toEqual(['scheduled', 'cancelled'])
		})

		test('a schedule keeps its one job, and a cron needs a time zone', async () => {
			const nightly = store.schedule(
				'nightly',
				{ cron: '10 3 * * *', timeZone: 'Europe/Berlin' },
				async run => run.at,
			)
			await until(async () => (await nightly.get()) !== undefined)
			const job = await nightly.get()
			expect([job?.state, job?.repeat]).toEqual(['scheduled', '10 3 * * * Europe/Berlin'])
			// contract: JOB-21
			await nightly.runNow()
			await until(async () => (await nightly.get())?.lastRun !== undefined)
			const after = await nightly.get()
			expect([after?.state, after?.at]).toEqual(['scheduled', job?.at]) // its later times as they were
			await nightly.stop()
			expect(await nightly.cancel()).toBe(true)
			expect(await caught(nightly.runNow())).toBeInstanceOf(NotFoundError)

			const user: { timeZone?: string } = {}
			const zoneless = () =>
				store.schedule(
					'digest',
					{ cron: '0 20 * * *', timeZone: user.timeZone as string },
					() => {},
				)
			expect(zoneless).toThrow(InvalidError)
			const later = store.queue('digests')
			const err = await caught(
				later.set('user:42', {}, { cron: '0 20 * * *', timeZone: user.timeZone }),
			)
			expect(err).toBeInstanceOf(InvalidError)
			expect((err as Error).message).toContain('time zone')
		})

		// contract: JOB-26, JOB-27
		test('an alert tells the worker of its queue when it fires and when it clears, and a cancel forgets it', async () => {
			const notices = store.queue<Notice>('notices')
			const heard: Notice[] = []
			const hearing = notices.work(notice => {
				heard.push(notice)
			})
			const probe = finding(true)
			const disk = store.alert('disk', { every: '1h', notify: notices, check: probe.check })
			await disk.runNow()
			await until(() => heard.length === 1)
			const [fired] = heard
			expect(fired).toEqual({ alert: 'disk', firing: true, since: fired!.at, at: fired!.at })
			const firing = await disk.get()
			expect([firing?.state, firing?.since]).toEqual(['firing', new Date(fired!.since)])

			for (const [answer, why] of [
				[new Error('disk: timed out'), 'disk: timed out'],
				[undefined, 'the check answered undefined, not a boolean'],
			] as const) {
				probe.finds = answer
				await disk.runNow()
				await until(async () => (await disk.get())?.error?.includes(why) === true)
				const failed = await disk.get()
				expect(failed?.error).toContain(why)
				expect([failed?.state, failed?.since]).toEqual(['firing', firing?.since])
			}

			probe.finds = false
			await disk.runNow()
			await until(() => heard.length === 2)
			expect(heard[1]).toMatchObject({ alert: 'disk', firing: false, since: fired!.since })
			const clear = await disk.get()
			expect([clear?.state, clear?.since, clear?.error]).toEqual(['clear', undefined, undefined])
			expect(clear!.checkedAt!.getTime()).toBeGreaterThanOrEqual(Date.parse(heard[1]!.at))

			await disk.stop()
			await hearing.stop()
			expect(await disk.cancel()).toBe(true)
			expect(await disk.get()).toBeUndefined()
			expect(await caught(disk.runNow())).toBeInstanceOf(NotFoundError)
		})

		test('an alert without a queue it can tell is refused', async () => {
			const { check } = finding(false)
			const untold = { every: '1m', check } as unknown as Parameters<Store['alert']>[1]
			expect(() => store.alert('untold', untold)).toThrow(InvalidError)
			const db = await store.database('alerted')
			const notify = db.queue<Notice>('notices')
			const kept = store.alert('kept', { every: '1h', notify, check })
			const err = await caught(kept.get())
			expect(err).toBeInstanceOf(InvalidError)
			expect((err as Error).message).toContain('sql alerted: jobs queue notices')
			await kept.stop()
		})

		test('a page reads the ids under a prefix, and the failed jobs the last failed first', async () => {
			const chats = store.queue<number>('chats')
			for (const n of [1, 2, 3]) {
				await chats.add(n, { id: `chat:4:${n}`, delay: '1h' })
			}
			await chats.add(42, { id: 'chat:42:1', delay: '1h' })
			const first = await chats.list({ prefix: 'chat:4:', limit: 2 })
			expect(first.items.map(job => job.id)).toEqual(['chat:4:1', 'chat:4:2'])
			const second = await chats.list({ prefix: 'chat:4:', limit: 2, after: first.next })
			expect(second.items.map(job => job.id)).toEqual(['chat:4:3'])
			expect(second.next).toBeUndefined()
			const all: (string | undefined)[] = []
			for await (const job of chats.all({ prefix: 'chat:' })) {
				all.push(job.id)
			}
			// byte order: '2' is 0x32, before ':' at 0x3a
			expect(all).toEqual(['chat:42:1', 'chat:4:1', 'chat:4:2', 'chat:4:3'])
		})

		test('a page with no prefix lists the jobs without ids after those with', async () => {
			const notifications = store.queue<{ n: number }>('notifications')
			await notifications.add({ n: 1 })
			await notifications.add({ n: 2 }, { id: 'two' })
			const every: number[] = []
			for await (const job of notifications.all()) every.push(job.value.n)
			const waiting: (string | undefined)[] = []
			for await (const job of notifications.all({ state: 'waiting' })) waiting.push(job.id)
			expect({ every, waiting }).toEqual({ every: [2, 1], waiting: ['two', undefined] })
		})

		// contract: JOB-15
		test('cancel takes a listed job without an id by its row and no other, in a transaction too', async () => {
			const emails = store.queue<{ to: string }>('emails-unnamed')
			for (const to of ['typo@example.com', 'ada@example.com', 'grace@example.com']) {
				await emails.add({ to }, { delay: '1h' })
			}
			const listed = []
			for await (const job of emails.all({ state: 'scheduled' })) listed.push(job)
			const typo = listed.find(job => job.value.to === 'typo@example.com')
			expect(typo?.id).toBeUndefined()
			expect(await emails.cancel(typo!)).toBe(true)
			expect(await emails.cancel(typo!)).toBe(false)
			expect(await caught(emails.cancel({ ...typo! }))).toBeInstanceOf(InvalidError)

			const ada = listed.find(job => job.value.to === 'ada@example.com')!
			await store.tx(async tx => {
				await tx.with(emails).cancel(ada)
			})
			const left: string[] = []
			for await (const job of emails.all()) left.push(job.value.to)
			expect(left).toEqual(['grace@example.com'])
		})

		// contract: JOB-16
		test('counts say how many jobs are in each state', async () => {
			const counted = store.queue<number>('counted')
			expect(await counted.counts()).toEqual({
				scheduled: 0,
				waiting: 0,
				running: 0,
				failed: 0,
				blocked: 0,
				unknown: 0,
			})
			await counted.add(1, { delay: '1h' })
			await counted.add(2)
			await counted.add(3)
			let seen: unknown
			await counted.runDue(async n => {
				if (n === 2) seen = await counted.counts()
			})
			expect(seen).toEqual({
				scheduled: 1,
				waiting: 1,
				running: 1,
				failed: 0,
				blocked: 0,
				unknown: 0,
			})
			expect(await counted.counts()).toEqual({
				scheduled: 1,
				waiting: 0,
				running: 0,
				failed: 0,
				blocked: 0,
				unknown: 0,
			})
		})

		// contract: JOB-12
		test('a walk meets a job whose value no longer meets the schema as its error, and goes on', async () => {
			const loose = store.queue('walked')
			await loose.add({ userId: 1, text: 'first' }, { delay: '1h' })
			await loose.add({ userId: 'not a number' }, { delay: '1h' })
			await loose.add({ userId: 3, text: 'last' }, { delay: '1h' })
			const checked = store.queue('walked', { schema: reminderSchema })
			expect(await caught(checked.list())).toBeInstanceOf(CorruptError)

			const walk = checked.all()
			const texts: string[] = []
			const errors: unknown[] = []
			for (;;) {
				try {
					for await (const reminder of walk) texts.push(reminder.value.text)
					break
				} catch (err) {
					errors.push(err)
				}
			}
			expect(texts).toEqual(['first', 'last'])
			expect(errors).toHaveLength(1)
			expect(errors[0]).toBeInstanceOf(CorruptError)
			expect((errors[0] as Error).message).toContain('without an id')
		})

		test("a group rate starts each group's count a span, and a group past it holds back no other", async () => {
			const messages = store.queue<{ bot: string; n: number }>('messages', { groupRate: '2/m' })
			for (const [bot, n] of [
				['a', 0],
				['a', 1],
				['a', 2],
				['b', 0],
				['b', 1],
			] as const) {
				await messages.add({ bot, n }, { group: bot })
			}
			const sent: string[] = []
			expect(await messages.runDue(async message => sent.push(`${message.bot}${message.n}`))).toBe(
				4,
			)
			expect(sent).toEqual(['a0', 'a1', 'b0', 'b1'])
			expect(await messages.runDue(async () => {})).toBe(0)
		})

		test('a schema checks each value before a handler gets it, and one that no longer meets it fails its job, not its queue', async () => {
			const loose = store.queue('checked')
			await loose.add({ userId: 'not a number' }, { id: 'bad' })
			const checked = store.queue('checked', { schema: reminderSchema })
			await checked.add({ userId: 5, text: 'Call mom' }, { id: 'good' })
			const got: string[] = []
			expect(await checked.runDue(async reminder => got.push(reminder.text))).toBe(2)
			expect(got).toEqual(['Call mom'])
			const bad = await loose.get('bad')
			expect(bad?.state).toBe('failed')
			expect(bad?.error).toContain("no longer meets the queue's schema")
		})

		test('a worker runs as many handlers at once as its concurrency says', async () => {
			const refreshes = store.queue<number>('refreshes')
			for (const n of [1, 2, 3, 4]) {
				await refreshes.add(n)
			}
			let running = 0
			let most = 0
			let finished = 0
			const worker = refreshes.work(
				async () => {
					running++
					most = Math.max(most, running)
					await sleep(50)
					running--
					finished++
				},
				{ concurrency: 2 },
			)
			await until(() => finished === 4)
			await worker.stop()
			expect([finished, most]).toEqual([4, 2])
		})

		test('dedupe keeps a done id taken, so that adding it again adds nothing, and the job its last run', async () => {
			const once = store.queue<string>('welcome', { dedupe: '1h' })
			expect(await once.add('ada', { id: 'welcome:ada' })).toBe(true)
			expect(await once.runDue(() => {})).toBe(1)
			expect(await once.add('ada', { id: 'welcome:ada' })).toBe(false)
			const done = await once.get('welcome:ada')
			expect([done?.state, done?.value]).toEqual(['done', 'ada'])
			const { startedAt, endedAt } = done?.lastRun ?? {}
			expect(endedAt!.getTime()).toBeGreaterThanOrEqual(startedAt!.getTime())
		})

		// contract: JOB-18, JOB-20
		test("a job's own dedupe holds its id by a local calendar, and its own keep of zero keeps it not at all", async () => {
			const crawl = store.queue<string>('crawl', { attempts: 1 })
			const day = { calendar: 'day', timeZone: 'Europe/Moscow' } as const
			expect(await crawl.add('241-327', { id: 'crawl:241-327', dedupe: day })).toBe(true)
			expect(await crawl.add('push', { id: 'push:1', keep: '0s' })).toBe(true)
			expect(await crawl.runDue(value => (value === 'push' ? fail() : undefined))).toBe(2)
			expect(await crawl.add('241-327', { id: 'crawl:241-327' })).toBe(false) // until Moscow's midnight
			expect(await crawl.get('push:1')).toBeUndefined() // failed, and kept not at all
			const nowhere = { calendar: 'day', timeZone: 'Mars/Olympus' } as const
			expect(await caught(crawl.add('x', { id: 'x', dedupe: nowhere }))).toBeInstanceOf(
				InvalidError,
			)
		})

		test('a value JSON cannot write is refused before it leaves', async () => {
			const odd = store.queue<unknown>('odd')
			expect(await caught(odd.add(undefined))).toBeInstanceOf(InvalidError)
			expect(await caught(odd.add({ big: 1n }))).toBeInstanceOf(InvalidError)
		})

		// contract: JOB-25
		test('ahead counts exactly to 10,000 and aheadAtLeast says when it stopped', async () => {
			const videos = store.queue<{ at: number }>('videos')
			await store.tx(async tx => {
				for (let at = 0; at < 10_000; at++) {
					await tx.with(videos).add({ at }, { id: String(at).padStart(5, '0') })
				}
			})
			await videos.add({ at: 10_000 }, { id: '10000' })
			await videos.add({ at: 10_001 }, { id: '10001' })
			const ahead = async (id: string) => {
				const job = await videos.get(id)
				return [job?.ahead, job?.aheadAtLeast]
			}
			expect(await ahead('00000')).toEqual([0, false])
			expect(await ahead('10000')).toEqual([10_000, false])
			expect(await ahead('10001')).toEqual([10_000, true])
		})

		test('a transaction of the store makes its jobs together, or none of them', async () => {
			const fanout = store.queue<{ member: string }>('fanout')
			await store.tx(async tx => {
				for (const member of ['ann', 'bob']) {
					await tx.with(fanout).add({ member }, { id: member })
				}
				await tx.with(fanout).cancel('bob')
			})
			expect((await fanout.get('ann'))?.value).toEqual({ member: 'ann' })
			expect(await fanout.get('bob')).toBeUndefined()

			const refused = await caught(
				store.tx(async tx => {
					await tx.with(fanout).add({ member: 'eve' }, { id: 'eve' })
					await tx.with(fanout).set('', { member: 'nobody' })
				}),
			)
			expect(refused).toBeInstanceOf(InvalidError)
			expect((refused as InvalidError).what.write).toBe('1')
			expect(await fanout.get('eve')).toBeUndefined()

			const mixed = await caught(
				store.tx(async tx => {
					await tx.with(fanout).add({ member: 'zed' }, { id: 'zed' })
					await tx.with(store.bucket<boolean>('seen')).set('zed', true)
				}),
			)
			expect((mixed as Error).message).toContain(
				'kept in kv.db, outside this transaction of jobs.db',
			)
			expect(await fanout.get('zed')).toBeUndefined()
		})
	})
}

const clock = new Date('2026-12-22T14:00:00Z')
const library = process.env.TINYSTORE_LIBRARY
const clocked = [
	{ way: ways[0]!, options: { embedded: true, library, clock } },
	{ way: ways[1]!, options: { private: true, clock } },
]

for (const { way, options } of clocked) {
	describe.skipIf(!way.ready)(`alerts on a test's clock through ${way.name}`, () => {
		/** An alert checked every minute that fires after five, each check run when the test says. */
		async function fiveMinutes(store: Store) {
			const notices = store.queue<Notice>('notices')
			const probe = finding(false)
			const slow = store.alert('slow', {
				every: '1m',
				for: '5m',
				notify: notices,
				check: probe.check,
			})
			await slow.stop()
			/** Moves the clock to the next check, unless it is past it, and answers it, giving the time it ran at. */
			const check = async (finds: unknown): Promise<Date> => {
				probe.finds = finds
				const { next } = (await slow.get())!
				const now = await store.clock.now()
				const at = next > now ? await store.clock.set(next) : now
				expect(await slow.runDue()).toBe(1)
				return at
			}
			const told = async () => {
				const { items: jobs } = await notices.list()
				return jobs.map(({ value }) => ({
					...value,
					since: new Date(value.since),
					at: new Date(value.at),
				}))
			}
			return { slow, check, told }
		}

		async function opened(): Promise<Store> {
			return open(mkdtempSync(join(tmpdir(), 'tinystore-alerts-')), options)
		}

		// contract: JOB-26
		test('an alert fires once its condition held for long enough, and clears once', async () => {
			await using store = await opened()
			const { slow, check, told } = await fiveMinutes(store)
			await check(false)
			expect((await slow.get())?.state).toBe('clear')
			const since = await check(true)
			for (let minute = 1; minute < 5; minute++) {
				await check(true)
				expect([(await slow.get())?.state, await told()]).toEqual(['pending', []])
			}
			const at = await check(true)
			const fired = { alert: 'slow', firing: true, since, at }
			expect(await told()).toEqual([fired])

			const still = await check(true)
			const status = await slow.get()
			expect([status?.state, status?.since, status?.checkedAt]).toEqual(['firing', since, still])
			expect(status!.next.getTime()).toBe(still.getTime() + 60_000)

			const cleared = { alert: 'slow', firing: false, since, at: await check(false) }
			await check(false)
			expect(await told()).toEqual([fired, cleared])
		})

		// contract: JOB-27
		test('a check that throws or answers no boolean leaves its alert as it was and says why', async () => {
			await using store = await opened()
			const { slow, check, told } = await fiveMinutes(store)
			const since = await check(true)
			for (const [answer, why] of [
				[new Error('the disk is asleep'), 'the disk is asleep'],
				[undefined, 'not a boolean'],
				[0, 'not a boolean'],
			] as const) {
				await check(answer)
				const status = await slow.get()
				expect([status?.state, status?.since]).toEqual(['pending', since])
				expect(status?.error).toContain(why)
			}
			await store.clock.advance('5m')
			await check(true)
			const status = await slow.get()
			expect([status?.state, status?.error]).toEqual(['firing', undefined])
			expect((await told()).length).toBe(1)
		})
	})
}
