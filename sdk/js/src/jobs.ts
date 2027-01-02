// Work an application must do later, or now but outside the request that
// asked for it, as docs/guides/jobs/README.md has it: queues of JSON values run in the
// order of their time, ids that find a job again, repeats, schedules and
// limits. A worker's handlers run here while the server's loop claims the
// queue's jobs and hands each over on one stream, the answers going back on
// it. A handle opens with its first call on a connection.

import { FailureLog, messageOf } from './background.ts'
import type { Connection, Idempotence, Link } from './connection.ts'
import {
	CancelledError,
	CorruptError,
	errorOf,
	InvalidError,
	LimitError,
	limits,
	mistake,
	UnavailableError,
} from './errors.ts'
import {
	checkName,
	type Home,
	handleOn,
	type Open,
	type Page,
	paged,
	type Via,
	viaLink,
} from './handles.ts'
import { type Rate, rateOf } from './limits.ts'
import { sayOwn } from './logger.ts'
import { checkOptions, named } from './options.ts'
import { check, type StandardSchemaV1 } from './schema.ts'
import { ConnectionLostError, type Stream } from './session.ts'
import { type Calendar, type Duration, ms, type Time, unixMs } from './time.ts'
import type { Read, Written } from './wire/codec.ts'
import {
	Handle,
	JobsAlert,
	JobsAlertOpen,
	JobsAnswer,
	JobsAnswerTo,
	JobsAwait,
	JobsAwaited,
	JobsCall,
	JobsChanged,
	JobsCounts,
	JobsGather,
	JobsGathered,
	JobsHeld,
	JobsId,
	JobsJob,
	JobsKept,
	JobsList,
	JobsPage,
	JobsQueueOpen,
	JobsRuns,
	JobsRunsPage,
	JobsScheduleOpen,
	JobsSettle,
	JobsStep,
	JobsTx,
	JobsWork,
	methods,
} from './wire/protocol.ts'
import { reasons } from './wire/reasons.ts'

/** How many jobs of a queue run at once: in all, across every worker of the store, and in each group. */
export interface Concurrency {
	total?: number | undefined
	/** at most this many jobs of one group at once: one customer's backlog holds back no other */
	group?: number | undefined
}

const concurrencyNames = named<Concurrency>({ total: true, group: true })

/** The wait before a retry: initial, doubling each time up to max, a tenth longer or shorter at random. */
export interface Backoff {
	initial: Duration
	max: Duration
}

const backoffNames = named<Backoff>({ initial: true, max: true })

export interface QueueOptions<T = unknown> {
	/** runs a job gets before it fails for good, the first counted: 10 */
	attempts?: number | undefined
	/** 1s doubling up to 1h */
	backoff?: Backoff | undefined
	/** how long one run may take before its signal aborts: a minute */
	timeout?: Duration | undefined
	/** jobs running at once across every worker of the store: 8, or { total: 8, group: 2 }; one a worker unless given */
	concurrency?: number | Concurrency | undefined
	/** jobs started in any span: '30/s' */
	rate?: Rate | undefined
	/** jobs of each group started in any span, beside rate: '2/s', each account's own limit; it lives in memory */
	groupRate?: Rate | undefined
	/** how long a done job's id stays taken, so that an add of it adds nothing: '10m', or { calendar: 'day', timeZone } */
	dedupe?: Dedupe | undefined
	/** how long a failed job stays, to be found and started again: a week; '0s' not at all */
	keep?: Duration | undefined
	/** jobs that may wait; an add past it is LimitError: ten million */
	maxWaiting?: number | undefined
	/** hours in which the queue's jobs do not run: a time inside them, a retry's or a repeat's too, becomes their end */
	quiet?: Quiet | undefined
	/**
	 * the queue a job that failed for good is added to, in the commit that fails it and whichever way it
	 * failed, a run whose process died too: another queue of the same store or database, `queue<Failed<Import>>(…)`
	 */
	failedTo?: Queue<Failed<T>> | undefined
	/**
	 * how long a done job with an id is kept to be read, with its result; it holds no id, as dedupe does.
	 * Without either, an hour for a job with a result, and not at all for one without; '0s' keeps neither
	 */
	keepDone?: Duration | undefined
	/** keeps each run of the queue's jobs this long, for `queue.runs`: `{ keep: '90d' }`; not at all unless given */
	runs?: KeepRuns | undefined
}

/** How long each run is kept, which `runs` then reads. */
export interface KeepRuns {
	keep: Duration
}

const keepRunsNames = named<KeepRuns>({ keep: true })

/** What a `failedTo` queue's job says of the job that failed for good. */
export interface Failed<T> {
	/** the job's id, null for one added without */
	id: string | null
	/** the queue it failed in: one queue may take the failures of many */
	queue: string
	value: T
	/** why its last run failed */
	error: string
	/** the attempts it had */
	attempts: number
}

/**
 * Hours in which a job does not run, two wall-clock times of a day in a time
 * zone: `{ from: '23:00', to: '07:00', timeZone: 'Europe/Moscow' }`. A from
 * after to wraps midnight; the same two, or a zone no one has, is InvalidError.
 */
export interface Quiet {
	from: string
	to: string
	timeZone: string
}

const quietNames = named<Quiet>({ from: true, to: true, timeZone: true })

/**
 * How long a done job holds its id: a span from when it was done, '10m', or
 * until the local day, week or month it was done in ends, in its zone:
 * `{ calendar: 'day', timeZone: 'Europe/Moscow' }`.
 */
export type Dedupe = Duration | { calendar: Calendar; timeZone: string }
const dedupeNames = named<Exclude<Dedupe, Duration>>({ calendar: true, timeZone: true })

const queueNames = named<QueueOptions & { schema?: StandardSchemaV1 }>({
	attempts: true,
	timeout: true,
	rate: true,
	groupRate: true,
	keep: true,
	maxWaiting: true,
	failedTo: true,
	keepDone: true,
	schema: true,
	backoff: backoffNames,
	concurrency: concurrencyNames,
	dedupe: dedupeNames,
	quiet: quietNames,
	runs: keepRunsNames,
})

/** A job's time, group, repeat and options of its own, as an add, a set and an update take them. */
export interface JobOptions {
	/** runs at this time, one past now; not beside delay */
	at?: Time | undefined
	/** runs this long from now */
	delay?: Duration | undefined
	/** the group whose running jobs the queue's concurrency.group bounds */
	group?: string | undefined
	/** repeats every span, each id at a phase of its own within it; needs an id */
	every?: Duration | undefined
	/** repeats by five cron fields, or @daily and its kind, on timeZone's wall clock; needs an id */
	cron?: string | undefined
	/** an IANA name, 'UTC' among them, which a cron needs: one given as undefined is InvalidError, never UTC */
	timeZone?: string | undefined
	/** how long this job holds its id once done, in the place of its queue's dedupe */
	dedupe?: Dedupe | undefined
	/** how long this job is kept once it failed for good, in the place of its queue's: '0s' not at all */
	keep?: Duration | undefined
	/** it leaves its queue this long after its last write unless written again: an upsert, a set or an update renews it */
	ttl?: Duration | undefined
	/** it leaves its queue at this time; not beside ttl */
	expiresAt?: Time | undefined
	/** this job's own hours in which it does not run, in the place of its queue's; false: no hours hold it */
	quiet?: Quiet | false | undefined
}

const jobNames = named<JobOptions>({
	at: true,
	delay: true,
	group: true,
	every: true,
	cron: true,
	timeZone: true,
	keep: true,
	ttl: true,
	expiresAt: true,
	dedupe: dedupeNames,
	quiet: quietNames,
})

export interface AddOptions extends JobOptions {
	/** the job's id, 1 to 1024 bytes: what finds it again, and adds it once */
	id?: string | undefined
}

const addNames = named<AddOptions>({
	id: true,
	at: true,
	delay: true,
	group: true,
	every: true,
	cron: true,
	timeZone: true,
	keep: true,
	ttl: true,
	expiresAt: true,
	dedupe: dedupeNames,
	quiet: quietNames,
})

/** How a gather waits, and the options of its own a job it adds or changes takes. */
export interface GatherOptions {
	/** the job runs this long after the last gather under its id */
	settle: Duration
	/** and never later than this long after the gather that started its list */
	max?: Duration | undefined
	/** the group whose running jobs the queue's concurrency.group bounds */
	group?: string | undefined
	/** how long this job holds its id once done, in the place of its queue's dedupe */
	dedupe?: Dedupe | undefined
	/** how long this job is kept once it failed for good, in the place of its queue's: '0s' not at all */
	keep?: Duration | undefined
	/** it leaves its queue this long after its last write unless written again */
	ttl?: Duration | undefined
	/** it leaves its queue at this time; not beside ttl */
	expiresAt?: Time | undefined
	/** this job's own hours in which it does not run, in the place of its queue's; false: no hours hold it */
	quiet?: Quiet | false | undefined
}

const gatherNames = named<GatherOptions>({
	settle: true,
	max: true,
	group: true,
	keep: true,
	ttl: true,
	expiresAt: true,
	dedupe: dedupeNames,
	quiet: quietNames,
})

/** What a gather did: whether it started the job, the items it holds now, and when it is due. */
export interface Gathered {
	added: boolean
	/** 0 when a done job its dedupe holds keeps the id, and nothing was gathered */
	count: number
	at: Date
}

/**
 * blocked: its run ended to wait for an answer, which `waitsFor` names;
 * unknown: its last run ended without an answer, and nobody could say yet
 * whether its work was done; done: while dedupe or keepDone keeps
 * it, or for an hour with a result;
 * cancelled only a watcher sees.
 */
export type JobState =
	| 'scheduled'
	| 'waiting'
	| 'running'
	| 'blocked'
	| 'unknown'
	| 'done'
	| 'failed'
	| 'cancelled'

/** A job as its queue holds it. */
export interface Job<T> {
	id: string | undefined
	value: T
	state: JobState
	/**
	 * when it runs next; for one done or failed, when its last run was for; for one blocked, when its
	 * wait is over, the end of 9999 without a timeout; for one unknown, when its check is asked again
	 */
	at: Date
	/** its attempts, a running one included */
	attempt: number
	/** the jobs that run before a waiting one, exactly up to 10,000 */
	ahead: number
	/** counting `ahead` stopped at 10,000, more being there: past it `ahead` is 10,000, never an estimate */
	aheadAtLeast?: boolean
	/** what its handler last reported of a running job */
	progress: unknown
	/** why its last run failed */
	error: string | undefined
	group: string | undefined
	/** a repeating job's repeat as it keeps it: '@every 30s +6178ms', '10 3 * * * Europe/Berlin' */
	repeat: string | undefined
	/** when the last run a handler finished started and ended */
	lastRun: { startedAt: Date; endedAt: Date } | undefined
	/** the last run of a schedule, or of a job that repeats, that went well, however many failed since */
	lastSuccess: { startedAt: Date; endedAt: Date } | undefined
	/** what a done job answered with `run.done(result)`, or its check or `settle` said; kept an hour unless the queue says */
	result: unknown
	/** the name of the answer a blocked job waits for */
	waitsFor: string | undefined
	/** when it leaves its queue unless written again: its ttl's end, or its expiresAt */
	expiresAt: Date | undefined
}

export interface ListOptions {
	/** ids that start with it, in their byte order: end it with a separator, 'chat:4:' */
	prefix?: string | undefined
	/** the jobs in this state alone; 'failed' with no prefix lists the last failed first; done ones are listed by it alone */
	state?: Exclude<JobState, 'cancelled'> | undefined
	/** where the page before ended: its next */
	after?: string | undefined
	/** jobs a page holds at most: 100, 1000 at most */
	limit?: number | undefined
}

const listNames = named<ListOptions>({ prefix: true, state: true, after: true, limit: true })

/** How many jobs a queue holds in each state, from one snapshot; a done job has left it. */
export interface JobCounts {
	/** due later */
	scheduled: number
	/** due, and no handler runs it yet */
	waiting: number
	running: number
	/** kept for the queue's keep */
	failed: number
	/** waiting for an answer */
	blocked: number
	/** ended without an answer, and not settled yet */
	unknown: number
}

/** How a run ended; died: its process did, or its worker vanished. */
export type RunOutcome =
	| 'running'
	| 'done'
	| 'failed'
	| 'retried'
	| 'snoozed'
	| 'blocked'
	| 'unknown'
	| 'died'
	| 'cancelled'

/** One run of a job, as its queue or its schedule keeps it. */
export interface PastRun {
	/** the job's id; a schedule's is its name */
	id: string | undefined
	/** when it was due */
	at: Date
	/** its number among its job's attempts, the first being 1 */
	attempt: number
	startedAt: Date
	/** undefined while it runs; for one whose process died, up to half a minute after */
	endedAt: Date | undefined
	outcome: RunOutcome
	error: string | undefined
	/** what `run.done(result)` answered */
	result: unknown
}

export interface RunsOptions {
	/** runs a page holds at most: 100, 1000 at most */
	limit?: number | undefined
	/** where the page before ended: its next */
	after?: string | undefined
}

const runsNames = named<RunsOptions & { id?: string | undefined }>({
	id: true,
	limit: true,
	after: true,
})

/**
 * Where a job without an id lies, which a cancel names it by: kept on the job
 * a page gave, out of sight, and not on a copy of it.
 */
const ROW = Symbol('tinystore.job.row')

/** What a cancel sends of a job: its id, or for one without, its row. */
function namedBy(job: Job<unknown> | string, describe: string): { id?: string; row?: string } {
	if (typeof job === 'string') {
		return { id: job }
	}
	if (job.id !== undefined) {
		return { id: job.id }
	}
	const row = (job as { [ROW]?: string })[ROW]
	if (row === undefined) {
		throw new InvalidError(
			`${describe}: a job without an id names no row: cancel the job a list gave, not a copy`,
		)
	}
	return { row }
}

export interface WorkOptions<T = unknown> {
	/** the handlers this worker runs at once, under the queue's bound: its total, or one */
	concurrency?: number | undefined
	/**
	 * Asked before a job whose last run ended without an answer runs again, a throw, a lost worker or a
	 * process that died: whether its work was done all the same. 'unknown' in its place, for a remote
	 * that cannot be asked, leaves such a job unknown until `settle`. Give every worker of the queue the same.
	 */
	check?: Check<T> | 'unknown' | undefined
}

const workNames = named<WorkOptions>({ concurrency: true, check: true })

/**
 * What a check found of the run that ended without an answer, or a person
 * says to `settle`: done, with the job's result; not done, after which it
 * runs, or fails with no attempt left; or unknown, which leaves it so.
 */
export type Found = { done: unknown } | 'not-done' | 'unknown'

/** Says whether a job's last run did its work; one that throws could not say, as 'unknown'. */
export type Check<T> = (value: T, run: Run) => Found | Promise<Found>

/**
 * What runs a job: it gets the job's value and its run. Returning ends the
 * job done, throwing runs it again after its backoff, and returning what
 * run.done, run.retry, run.snooze or run.fail made ends it so.
 */
export type Handler<T> = (value: T, run: Run) => unknown

/** When a schedule runs: every span, or by a cron on a time zone's wall clock. */
export type ScheduleWhen = { every: Duration } | { cron: string; timeZone: string }

export interface ScheduleOptions {
	/** runs a time gets before it fails, the first counted: 10; the schedule goes on */
	attempts?: number | undefined
	backoff?: Backoff | undefined
	/** how long one run may take before its signal aborts: a minute */
	timeout?: Duration | undefined
	/** keeps each run this long, for `schedule.runs`: `{ keep: '90d' }`; not at all unless given */
	runs?: KeepRuns | undefined
}

const scheduleNames = named<ScheduleOptions>({
	attempts: true,
	timeout: true,
	backoff: backoffNames,
	runs: keepRunsNames,
})
const whenNames = named<ScheduleWhen>({ every: true, cron: true, timeZone: true })

/**
 * How an alert opens: when it is checked, as a schedule runs, by `every` or
 * by `cron` with its `timeZone`, for how long its condition holds before it
 * fires, the queue it tells and the check.
 */
export type AlertOptions = ScheduleWhen &
	Omit<ScheduleOptions, 'runs'> & {
		/** how long every check finds the condition before the alert fires: the first that finds it fires without one */
		for?: Duration | undefined
		/** the queue its notices go to, `store.queue<Notice>(…)`, which may take many alerts'; one kept in a database is refused */
		notify: Queue<Notice>
		/** whether the condition holds now: one that throws, or answers no boolean, runs again and leaves the alert as it was */
		check: (run: Run) => boolean | Promise<boolean>
	}

const alertNames = named<AlertOptions>({
	every: true,
	cron: true,
	timeZone: true,
	attempts: true,
	timeout: true,
	for: true,
	notify: true,
	check: true,
	backoff: backoffNames,
})

/** What an alert's job says: that its condition has held long enough, or that it no longer holds. */
export interface Notice {
	/** the alert's name */
	alert: string
	/** true when it fires, false when it cleared */
	firing: boolean
	/** when a check first found the condition, '2026-12-22T14:05:00.012Z': the notice that it cleared repeats it, which pairs the two */
	since: string
	/** when the check that decided it began */
	at: string
}

/** clear when the last check found nothing; pending while the condition has not held for long enough */
export type AlertState = 'clear' | 'pending' | 'firing'

/** Where an alert stands, as its last check left it. */
export interface AlertStatus {
	state: AlertState
	/** when a check first found the condition that holds now */
	since?: Date | undefined
	/** when the last check began, one that failed among them */
	checkedAt?: Date | undefined
	/** when the next check is due */
	next: Date
	/** why the last check failed, when it did: the state is of the check before it */
	error?: string | undefined
}

/** A run's answer as the stream carries it. */
type AnswerFields = Omit<Written<typeof JobsAnswer.fields>, 'run'>

/** The handlers a client's worker runs at once at most, as the server bounds them. */
const mostHandlers = 1024

/** The pause before a worker dials again after a failure, doubling up to the last. */
const firstPause = 100
const lastPause = 30_000

/**
 * Ends the run that waits for an answer, `run.waitFor`'s: the job starts again
 * once the answer comes. A catch-all in a handler must let it through, and a
 * run that catches it and goes on has failed its attempt:
 *
 *     catch (err) {
 *       if (err instanceof WaitingError) throw err
 *       …
 *     }
 */
export class WaitingError extends Error {
	/** what to write where a handler caught it, as a TinystoreError's */
	readonly fix: string = reasons['jobs/caught-wait'].fix
	readonly reason: string = 'jobs/caught-wait'
	/** the name of the answer the job waits for */
	readonly answer: string

	/** Comes from `run.waitFor`. */
	constructor(answer: string) {
		super(
			`the run ends here and its job waits for the answer ${JSON.stringify(answer)}: let this through`,
		)
		this.name = 'WaitingError'
		this.answer = answer
	}
}

/** How a run ends, made by run.done, run.retry, run.snooze or run.fail: its handler returns it. */
export class Answer {
	readonly #how: string

	/** Answers come from a run. */
	constructor(how: string) {
		this.#how = how
	}

	toString(): string {
		return `run.${this.#how}(…)`
	}
}

/** What a run is made of, which its worker gives it. */
interface RunParts {
	held: Read<typeof JobsHeld.fields>
	signal: AbortSignal
	steps: Steps
	reporter: Reporter
	/** the answers the run made, which the worker reads what the handler returned against */
	made: Made
}

/** What a run made that may end it: its answers, and the wait it came to. */
class Made {
	readonly answers = new Map<Answer, AnswerFields>()
	waits: { error: WaitingError; fields: AnswerFields } | undefined
}

// ends an alert's run with what its check found, which only this module does
let checked: (run: Run, holds: boolean) => Answer

/** This call on a job: what it is, its signal, its steps and progress, and the answers its handler returns. */
export class Run {
	/** the job's id, undefined for one added without */
	readonly id: string | undefined
	/** when the run was due, which "thirty days ago" counts from even when it starts late */
	readonly at: Date
	/** this run's number among the job's attempts, the first being 1 */
	readonly attempt: number
	/** whether this is the job's last attempt: a run that fails now fails its job for good */
	readonly lastAttempt: boolean
	readonly group: string | undefined
	/**
	 * aborts when the run passes its timeout, or when a cancel takes the job,
	 * whose reason is then a CancelledError: the handler should stop too
	 */
	readonly signal: AbortSignal
	readonly #steps: Steps
	readonly #reporter: Reporter
	readonly #made: Made

	/** Runs come to a handler from its worker. */
	constructor(parts: RunParts) {
		this.id = parts.held.id
		this.at = new Date(parts.held.at ?? 0)
		this.attempt = parts.held.attempt ?? 0
		this.lastAttempt = parts.held.lastAttempt === true
		this.group = parts.held.group
		this.signal = parts.signal
		this.#steps = parts.steps
		this.#reporter = parts.reporter
		this.#made = parts.made
	}

	/**
	 * Runs fn once in the job's run and keeps its answer, as JSON, across the
	 * job's attempts: the attempt after a retry, a lost worker or a restart
	 * gets the answer back without running fn again. A step whose attempt
	 * ends before its answer is kept runs again, so what fn does outside the
	 * store should bear doing twice. A name is the step's within its job,
	 * numbered in a loop: 'model:1', 'tool:1'.
	 *
	 *     const found = await run.step('search', () => search(question.text))
	 */
	step<R>(name: string, fn: () => R | Promise<R>): Promise<R> {
		return this.#steps.run(name, fn)
	}

	/**
	 * Shows how far the job got, any JSON within 4 KiB, to get: the latest
	 * goes, ten a second at most, and nothing waits for the server.
	 */
	setProgress(progress: unknown): void {
		this.#reporter.report(progressText(progress))
	}

	/**
	 * The answer `queue.answer` gave the job under `name`, or undefined once
	 * `timeout` passed without one. While there is neither, the run ends here
	 * with a WaitingError, which a catch-all must let through: nothing is held
	 * and no attempt counted, and the job starts again from its beginning when
	 * the answer comes or the wait is over, its steps kept. So what comes
	 * before the wait runs twice unless it is a step.
	 *
	 *     const ok = await run.waitFor<Decision>('approval', { timeout: '7d' })
	 *     if (!ok?.approved) return // refused, or nobody answered in a week
	 *
	 * The timeout counts from the first time the job came to this wait; without
	 * one it waits for as long as it takes. An answer that came before the
	 * wait is given at once.
	 */
	async waitFor<R>(
		name: string,
		options: { timeout?: Duration | undefined } = {},
	): Promise<R | undefined> {
		checkOptions(`run.waitFor ${name}`, options, named<{ timeout: Duration }>({ timeout: true }))
		if (this.#made.waits !== undefined) {
			throw this.#made.waits.error
		}
		const timeout = msOf(options.timeout)
		const { found, answer, over } = await this.#steps.awaited(name)
		if (found === true) {
			return JSON.parse(answer ?? 'null') as R
		}
		if (over === true) {
			return undefined
		}
		const error = new WaitingError(name)
		this.#made.waits = { error, fields: { how: 'wait', name, timeout } }
		throw error
	}

	/**
	 * Ends the job done with what came of it, JSON within 1 MiB, which `get`,
	 * a watch and a list of done jobs show as its `result`: return it. A job
	 * with an id is kept with its result for an hour, or as long as the
	 * queue's `keepDone` or `dedupe` says. One without an id is gone at once.
	 *
	 *     return run.done({ rows: 812 })
	 */
	done(result?: unknown): Answer {
		return this.#make('done', { result: result === undefined ? undefined : resultText(result) })
	}

	/** Runs the job again after its backoff, or at the time given, the run counted as an attempt: return it. */
	retry(when?: Duration | Date): Answer {
		return this.#make('retry', when === undefined ? {} : timing(when))
	}

	/** Runs the job again at the time given, the run not counted: return it. */
	snooze(when: Duration | Date): Answer {
		return this.#make('snooze', timing(when))
	}

	/** Fails the job for good now, its reason kept as its error: return it. */
	fail(reason: string | Error): Answer {
		return this.#make('fail', { error: messageOf(reason) })
	}

	#make(how: 'done' | 'retry' | 'snooze' | 'fail', fields: AnswerFields): Answer {
		const answer = new Answer(how)
		this.#made.answers.set(answer, { ...fields, how })
		return answer
	}

	static {
		checked = (run, holds) => run.#make('done', { holds })
	}
}

/** A retry's or a snooze's time: a Date at it, a span from now on the server's clock. */
function timing(when: Duration | Date): AnswerFields {
	return when instanceof Date ? { at: unixMs(when) } : { delay: ms(when) }
}

/**
 * How a handler's return ends its run: an answer it made, done for anything
 * else, and a failed run for an answer made and not returned, or for a wait
 * whose end it caught.
 */
function answerOf(returned: unknown, made: Made): AnswerFields {
	if (made.waits !== undefined) {
		return lost(swallowed(made.waits.error))
	}
	if (returned instanceof Answer) {
		return made.answers.get(returned) ?? lost('the handler returned an answer another run made')
	}
	const [unreturned] = made.answers.keys()
	if (unreturned !== undefined) {
		return lost(
			`the handler made ${unreturned} and returned something else: return the answer that ends the run`,
		)
	}
	return { how: 'done' }
}

/** How a handler's throw ends its run: a wait, when what ended it came through, in a cause too; a failed run else. */
function thrown(err: unknown, made: Made): AnswerFields {
	if (made.waits === undefined) {
		return lost(messageOf(err))
	}
	for (let at = err, depth = 0; at instanceof Error && depth < 16; at = at.cause, depth++) {
		if (at === made.waits.error) {
			return made.waits.fields
		}
	}
	return lost(`${swallowed(made.waits.error)}; it then threw: ${messageOf(err)}`)
}

function swallowed(error: WaitingError): string {
	return `the handler caught what its wait for the answer ${JSON.stringify(error.answer)} ended it with, and went on: let a WaitingError through`
}

/** A run that ended without an answer: whether its work was done is not known. */
function lost(error: string): AnswerFields {
	return { how: 'retry', error, unanswered: true }
}

/** What a check found, as the stream carries it; undefined when its job is to run. */
function foundOf(found: unknown, spent: boolean): AnswerFields | undefined {
	if (found === 'not-done') {
		return spent ? { how: 'not-done' } : undefined
	}
	if (found === 'unknown') {
		return { how: 'unknown' }
	}
	if (typeof found === 'object' && found !== null && 'done' in found) {
		return { how: 'done', result: found.done === undefined ? undefined : resultText(found.done) }
	}
	return { how: 'unknown', error: "the check answered neither { done }, 'not-done' nor 'unknown'" }
}

/** The JSON of a job's result or an answer to it, 1 MiB of it at most, or of what has a bound of its own. */
function boundedText(value: unknown, what: string, most = limits.jobBytes): string {
	const text = jsonText(value, what)
	const size = new TextEncoder().encode(text).length
	if (size > most.bound) {
		throw new LimitError(`${what} of ${size} bytes, past ${most.bound}`, {
			limit: most.name,
			wanted: String(size),
			bound: String(most.bound),
		})
	}
	return text
}

function resultText(result: unknown): string {
	return boundedText(result, "a job's result")
}

/** The JSON a handler reports of its job, 4 KiB of it at most. */
function progressText(progress: unknown): string {
	return boundedText(progress, "a job's progress", limits.progressBytes)
}

/**
 * Sends what a handler reports of its job: the latest, one send at a time
 * and at most one each 100 ms, so that a handler reporting each chunk it
 * reads costs the connection ten frames a second.
 */
class Reporter {
	readonly #send: (text: string) => Promise<void>
	#latest: string | undefined
	#sending: Promise<void> | undefined
	#timer: ReturnType<typeof setTimeout> | undefined
	#sent = 0
	#stopped = false

	constructor(send: (text: string) => Promise<void>) {
		this.#send = send
	}

	report(text: string): void {
		this.#latest = text
		this.#flush()
	}

	#flush(): void {
		if (this.#stopped || this.#sending !== undefined || this.#latest === undefined) {
			return
		}
		const wait = this.#sent + 100 - Date.now()
		if (wait > 0) {
			this.#timer ??= setTimeout(() => {
				this.#timer = undefined
				this.#flush()
			}, wait)
			return
		}
		const text = this.#latest
		this.#latest = undefined
		this.#sent = Date.now()
		this.#sending = this.#send(text)
			.catch(() => {})
			.finally(() => {
				this.#sending = undefined
				this.#flush()
			})
	}

	/** Drops what waits and lets what is being sent finish, before the run's answer follows it. */
	async stop(): Promise<void> {
		this.#stopped = true
		clearTimeout(this.#timer)
		await this.#sending
	}
}

/** Calls a method on the connection a job is held on, answering its body. */
type Call = (method: number, body: Uint8Array) => Promise<Uint8Array>

/** The steps of a held job's run, which the server keeps under the run's number on its connection. */
class Steps {
	readonly #call: Call
	readonly #run: number
	readonly #cancelled: AbortSignal

	constructor(call: Call, run: number, cancelled: AbortSignal) {
		this.#call = call
		this.#run = run
		this.#cancelled = cancelled
	}

	/** What the server has of the answer `name` the job's run waits for. */
	async awaited(name: string): Promise<Read<typeof JobsAwaited.fields>> {
		this.#cancelled.throwIfAborted()
		const asked = JobsAwait.encode({ run: this.#run, name })
		return JobsAwaited.decode(await this.#call(methods['jobs.await'], asked))
	}

	async run<R>(name: string, fn: () => R | Promise<R>): Promise<R> {
		this.#cancelled.throwIfAborted()
		const asked = JobsStep.encode({ run: this.#run, name })
		const kept = JobsKept.decode(await this.#call(methods['jobs.step'], asked))
		if (kept.found === true) {
			return JSON.parse(kept.answer ?? 'null') as R
		}
		const answer = await fn()
		const text = jsonText(answer, `step ${JSON.stringify(name)}'s answer`)
		await this.#call(methods['jobs.keep'], JobsStep.encode({ run: this.#run, name, answer: text }))
		return answer
	}
}

/** A value's JSON, the text every language reads; undefined writes as null, as a step's answer may be nothing. */
function jsonText(value: unknown, what: string): string {
	let text: string | undefined
	try {
		text = JSON.stringify(value)
	} catch (err) {
		throw new InvalidError(`${what} JSON cannot write: ${messageOf(err)}`)
	}
	if (text === undefined) {
		if (value === undefined) {
			return 'null'
		}
		throw new InvalidError(`${what} JSON cannot write: a function or a symbol`)
	}
	return text
}

/** A queue's values: JSON, checked by its schema when it has one. */
interface Values<T> {
	encode(value: T): string
	decode(text: string): Promise<T>
}

function valuesOf<T>(schema: StandardSchemaV1 | undefined): Values<T> {
	return {
		encode: value => {
			if (value === undefined) {
				throw new InvalidError('a value of undefined, which JSON cannot write: give null')
			}
			return jsonText(value, 'a value')
		},
		decode: async text => {
			let value: unknown
			try {
				value = JSON.parse(text)
			} catch (err) {
				throw new CorruptError(`a value that is not JSON any more: ${messageOf(err)}`)
			}
			if (schema === undefined) {
				return value as T
			}
			const checked = await check(schema, value)
			if ('issues' in checked) {
				throw new CorruptError(`a value that no longer meets the queue's schema: ${checked.issues}`)
			}
			return checked.value as T
		},
	}
}

/** What the calls and workers of a queue, a schedule or an alert need of it. */
interface Source<T> {
	link: Link
	/** 'jobs queue emails', which an error names */
	describe: string
	openMethod: number
	open: Open
	/** the database whose file keeps the queue; the store's jobs.db when undefined */
	home?: Home | undefined
	/** how its calls reach the server: the link's connection, or a database's transaction */
	via: Via
	values: Values<T>
	/** a run's timeout, in milliseconds */
	timeout: number
	/** the store's running workers, which its close stops */
	workers: Set<Worker>
}

function callOf<T>(
	source: Source<T>,
	method: number,
	body: (handle: number) => Uint8Array,
	idempotence: Idempotence,
): Promise<Uint8Array> {
	return source.via.call(source.openMethod, source.open, method, body, idempotence)
}

async function gatherInto<T>(
	source: Source<T>,
	id: string,
	items: T,
	options: GatherOptions,
): Promise<Gathered> {
	checkOptions(`${source.describe}: gather`, options, gatherNames)
	const { settle, max, ...own } = options
	const call = { ...jobFields(own), id, value: source.values.encode(items) }
	const body = await callOf(
		source,
		methods['jobs.gather'],
		handle => JobsGather.encode({ call: { ...call, handle }, settle: ms(settle), max: msOf(max) }),
		'write',
	)
	const { added, count, at } = JobsGathered.decode(body)
	return { added: added === true, count: count ?? 0, at: new Date(at ?? 0) }
}

async function getJob<T>(source: Source<T>, id: string): Promise<Job<T> | undefined> {
	const body = await callOf(
		source,
		methods['jobs.get'],
		handle => JobsId.encode({ handle, id }),
		'read',
	)
	const found = JobsJob.decode(body)
	return found.found === true ? jobOf(source, found) : undefined
}

async function cancelJob<T>(source: Source<T>, job: Job<T> | string): Promise<boolean> {
	const named = namedBy(job as Job<unknown> | string, source.describe)
	const body = await callOf(
		source,
		methods['jobs.cancel'],
		handle => JobsId.encode({ handle, ...named }),
		'write',
	)
	return JobsChanged.decode(body).changed === true
}

/**
 * A page of the queue's jobs. A walk's page has a job whose value no longer
 * reads as its error in its place; any other page fails on it.
 */
async function pageOf<T>(
	source: Source<T>,
	options: ListOptions,
	walk: boolean,
): Promise<Page<Job<T> | Error>> {
	const body = await callOf(
		source,
		methods['jobs.list'],
		handle => JobsList.encode({ handle, ...options, walk }),
		'read',
	)
	const page = JobsPage.decode(body)
	const jobs: (Job<T> | Error)[] = []
	for (const found of page.jobs ?? []) {
		if (found.failure !== undefined) {
			const { code, message, what } = found.failure
			jobs.push(errorOf(code ?? 'internal', message ?? '', what ?? {}))
			continue
		}
		const job = jobOf(source, found)
		jobs.push(walk ? await job.catch((err: Error) => err) : await job)
	}
	return paged(jobs, page.next, 'JobPage')
}

/**
 * Every job a filter names, a page at a time. A job whose value no longer
 * reads is its error in its place: `next()` rejects with it, and the call
 * after goes on past it, as a `for await` that catches it and iterates the
 * same walk again does.
 */
class Walk<T> implements AsyncGenerator<Job<T>, void, unknown> {
	readonly #source: Source<T>
	readonly #options: Omit<ListOptions, 'after'>
	#jobs: (Job<T> | Error)[] = []
	#after: string | undefined
	#ended = false

	constructor(source: Source<T>, options: Omit<ListOptions, 'after'>) {
		this.#source = source
		this.#options = options
	}

	async next(): Promise<IteratorResult<Job<T>, void>> {
		while (this.#jobs.length === 0 && !this.#ended) {
			const page = await pageOf(this.#source, { ...this.#options, after: this.#after }, true)
			this.#jobs = page.items
			this.#after = page.next
			this.#ended = page.next === undefined
		}
		const job = this.#jobs.shift()
		if (job === undefined) {
			return { done: true, value: undefined }
		}
		if (job instanceof Error) {
			throw job
		}
		return { done: false, value: job }
	}

	async return(): Promise<IteratorResult<Job<T>, void>> {
		this.#end()
		return { done: true, value: undefined }
	}

	async throw(err: unknown): Promise<IteratorResult<Job<T>, void>> {
		this.#end()
		throw err
	}

	[Symbol.asyncIterator](): this {
		return this
	}

	async [Symbol.asyncDispose](): Promise<void> {
		this.#end()
	}

	#end(): void {
		this.#jobs = []
		this.#ended = true
	}
}

/** A job as the server sent it, its value read as the queue reads one. */
async function jobOf<T>(source: Source<T>, found: Read<typeof JobsJob.fields>): Promise<Job<T>> {
	let value: T
	try {
		value = await source.values.decode(found.value ?? 'null')
	} catch (err) {
		const named = found.id === undefined ? 'a job without an id' : `id ${JSON.stringify(found.id)}`
		throw new CorruptError(`${source.describe}: ${named}: ${messageOf(err)}`)
	}
	const job: Job<T> = {
		id: found.id,
		value,
		state: (found.state ?? 'waiting') as JobState,
		at: new Date(found.at ?? 0),
		attempt: found.attempt ?? 0,
		ahead: found.ahead ?? 0,
		aheadAtLeast: found.aheadAtLeast ?? false,
		progress: found.progress === undefined ? undefined : JSON.parse(found.progress),
		error: found.error,
		group: found.group,
		repeat: found.repeat,
		lastRun: runBetween(found.startedAt, found.endedAt),
		lastSuccess: runBetween(found.successStartedAt, found.successEndedAt),
		result: found.result === undefined ? undefined : JSON.parse(found.result),
		waitsFor: found.waitsFor,
		expiresAt: found.expiresAt === undefined ? undefined : new Date(found.expiresAt),
	}
	if (found.row !== undefined) {
		Object.defineProperty(job, ROW, { value: found.row })
	}
	return job
}

function runBetween(startedAt: number | undefined, endedAt: number | undefined) {
	return startedAt === undefined
		? undefined
		: { startedAt: new Date(startedAt), endedAt: new Date(endedAt ?? startedAt) }
}

/** A page of the runs a queue or a schedule keeps. */
async function runsOf<T>(
	source: Source<T>,
	options: RunsOptions & { id?: string | undefined },
): Promise<Page<PastRun>> {
	checkOptions(`${source.describe}: runs`, options, runsNames)
	const body = await callOf(
		source,
		methods['jobs.runs'],
		handle => JobsRuns.encode({ handle, ...options }),
		'read',
	)
	const page = JobsRunsPage.decode(body)
	const runs = (page.runs ?? []).map(run => ({
		id: run.id,
		at: new Date(run.at ?? 0),
		attempt: run.attempt ?? 0,
		startedAt: new Date(run.startedAt ?? 0),
		endedAt: run.endedAt === undefined ? undefined : new Date(run.endedAt),
		outcome: (run.outcome ?? 'done') as RunOutcome,
		error: run.error,
		result: run.result === undefined ? undefined : JSON.parse(run.result),
	}))
	return paged(runs, page.next)
}

/** A call that says whether it changed its job, as an answer and a settlement do. */
async function changes<T>(
	source: Source<T>,
	method: number,
	body: (handle: number) => Uint8Array,
): Promise<boolean> {
	return JobsChanged.decode(await callOf(source, method, body, 'write')).changed === true
}

/**
 * Follows the job under id over the server's watch, until the stream's last
 * DATA. A lost connection or a server going away watches again, and the
 * first report of the new watch is left out when it shows what was seen.
 */
async function* watchJob<T>(source: Source<T>, id: string): AsyncGenerator<Job<T>> {
	let last: Read<typeof JobsJob.fields> | undefined
	for (;;) {
		const stream = await source.link.run('read', connection => openWatch(connection, source, id))
		const unfollow = source.link.follow(stream)
		try {
			for (;;) {
				const event = await stream.next()
				stream.consumed(event.body.length)
				if (event.end) {
					return
				}
				const found = JobsJob.decode(event.body)
				if (last === undefined || !showsTheSame(last, found)) {
					last = found
					yield await jobOf(source, found)
				}
			}
		} catch (err) {
			if (!(err instanceof ConnectionLostError || err instanceof UnavailableError)) {
				throw err
			}
		} finally {
			stream.cancel()
			unfollow()
		}
	}
}

/** Opens a watch of the job under id, once its RESPONSE came. */
async function openWatch<T>(
	connection: Connection,
	source: Source<T>,
	id: string,
): Promise<Stream> {
	const handle = await handleOn(connection, source.openMethod, source.open)
	const stream = await connection.session.open(
		methods['jobs.watch'],
		JobsId.encode({ handle, id }),
		true,
	)
	await stream.next()
	return stream
}

/** Whether two reports show a watcher the same: its state, place, attempt, time, progress, error and what it waits for. */
function showsTheSame(a: Read<typeof JobsJob.fields>, b: Read<typeof JobsJob.fields>): boolean {
	return (
		a.state === b.state &&
		a.ahead === b.ahead &&
		a.aheadAtLeast === b.aheadAtLeast &&
		a.attempt === b.attempt &&
		a.at === b.at &&
		a.progress === b.progress &&
		a.error === b.error &&
		a.waitsFor === b.waitsFor
	)
}

// a queue's source and name, kept out of its public shape, for a database's transaction and an alert that tells it
const queues = new WeakMap<object, QueueParts>()

/** What a database's transaction needs of a queue it takes in. */
export interface QueueParts {
	readonly name: string
	readonly source: Source<unknown>
}

/**
 * The calls of a queue that a database's transaction takes in, from
 * `tx.with(queue)`: a job it adds is there only if the transaction commits,
 * and the queue's workers find it once it has. A `Queue` has them too; its
 * worker, its watch and its pages work outside a transaction.
 */
export class TxQueue<T> {
	readonly name: string
	readonly #source: Source<T>

	/** Comes from `tx.with(queue)`. */
	constructor(source: Source<T>, name: string) {
		this.#source = source
		this.name = name
	}

	/**
	 * Adds a job unless its id is taken: by a job scheduled, waiting or
	 * running, or done while the queue's dedupe keeps it. A job failed for
	 * good holds no id: the new job takes its place. It returns once the job
	 * is on disk, and says whether it added one; a job without an id is
	 * always added.
	 *
	 *     await reminders.add({ userId: 42, text: 'Call mom' }, { delay: '1h' })
	 */
	async add(value: T, options: AddOptions = {}): Promise<boolean> {
		checkOptions(`${this.#source.describe}: add`, options, addNames)
		const fields = {
			...jobFields(options),
			id: options.id,
			value: this.#source.values.encode(value),
		}
		return (await this.#changed(methods['jobs.add'], fields)) === true
	}

	/**
	 * Makes the id's job this value at this time, whatever it was: one waiting
	 * is made new, a failed one starts again, and a running one runs once more
	 * after this run, with this value.
	 *
	 *     await checks.set(`check:${check.id}`, check, { delay: '25h' })
	 */
	async set(id: string, value: T, options: JobOptions = {}): Promise<void> {
		checkOptions(`${this.#source.describe}: set`, options, jobNames)
		const fields = { ...jobFields(options), id, value: this.#source.values.encode(value) }
		await callOf(
			this.#source,
			methods['jobs.set'],
			handle => JobsCall.encode({ ...fields, handle }),
			'write',
		)
	}

	/**
	 * Changes the id's job when it is not running: its value, the steps kept
	 * for the old one dropped with it, and its time, group or repeat when the
	 * options give them. It says whether it did: a job that runs, is done or
	 * failed, or never was answers false.
	 */
	async update(id: string, value: T, options: JobOptions = {}): Promise<boolean> {
		checkOptions(`${this.#source.describe}: update`, options, jobNames)
		const fields = { ...jobFields(options), id, value: this.#source.values.encode(value) }
		return (await this.#changed(methods['jobs.update'], fields)) === true
	}

	/**
	 * Adds the job under `id` when it is free, as `add` does, or brings the
	 * one there to this call: its value, group, repeat and options of its own
	 * where they differ, its time, attempts and steps as they were. A changed
	 * value drops the steps kept for the old one; a changed repeat moves a job
	 * not yet due to the repeat's next time. It says whether it added or
	 * changed anything: a job that already was so is not written, so it is
	 * cheap to call on every request. `at` and `delay` count only when it adds.
	 *
	 *     const changed = await polls.upsert(`group:${g}`, { group: g }, { every: '3m' })
	 */
	async upsert(id: string, value: T, options: JobOptions = {}): Promise<boolean> {
		checkOptions(`${this.#source.describe}: upsert`, options, jobNames)
		const fields = { ...jobFields(options), id, value: this.#source.values.encode(value) }
		return (await this.#changed(methods['jobs.upsert'], fields)) === true
	}

	/**
	 * Gathers items into the job under id, whose value is a list: a job
	 * scheduled or waiting takes them after its own, in the order they came,
	 * and is due settle after this gather, never later than max after the
	 * gather that started it. With no job there it adds one of these items;
	 * a running one runs on with what it read, and its next run takes only
	 * what is gathered meanwhile, at its settle time, once it ends well; a
	 * retry takes both, and a failure for good leaves the gathered ones a job
	 * of their own. A done job its dedupe holds keeps the id, count 0; a
	 * failed one gives it up, as to add. A
	 * value that is no list, there or here, or a job that repeats, is
	 * InvalidError. It compiles only for a queue whose value is a list.
	 *
	 *     const batch = store.queue<Notice[]>('notify-batch')
	 *     const { added, count, at } = await batch.gather('grades:7', [{ course: 1 }], { settle: '5m', max: '1h' })
	 */
	async gather<I>(
		this: TxQueue<I[]>,
		id: string,
		items: I[],
		options: GatherOptions,
	): Promise<Gathered> {
		return gatherInto(this.#source, id, items, options)
	}

	/**
	 * Takes a job, whatever its state, and says whether it was there: the job
	 * under an id, or a job a list gave, by its id or, for one without, by the
	 * row it was listed from. A job retried, run again for its repeat or
	 * cancelled since is in no row, and its cancel takes nothing, never another
	 * job. A running one's handler sees its signal abort, and what it returns
	 * then settles nothing; a repeating one stops.
	 *
	 *     for await (const job of emails.all({ state: 'scheduled' })) if (job.value.to === bounced) await emails.cancel(job)
	 */
	cancel(job: Job<T> | string): Promise<boolean> {
		return cancelJob(this.#source, job)
	}

	/**
	 * Gives the job under id the answer `name`, any JSON, which its run waits
	 * for with `run.waitFor`: a job that waits for it starts again at once, and
	 * one that has not come to its wait yet finds it there. The first answer
	 * counts: it says whether this one did, and not one before it or the end
	 * of the wait. A job that is gone, done or failed, is NotFoundError.
	 *
	 *     await refunds.answer('refund:41', 'approval', { approved: true })
	 */
	async answer(id: string, name: string, answer: unknown): Promise<boolean> {
		const text = boundedText(answer, 'an answer')
		return changes(this.#source, methods['jobs.answer'], handle =>
			JobsAnswerTo.encode({ handle, id, name, answer: text }),
		)
	}

	/**
	 * Settles the job under id whose state is unknown, as somebody who looked
	 * says: `{ done: 42 }`, done with this result, or 'not-done', after which it
	 * runs again, or fails for good with no attempt left. It says whether it
	 * did: false for a job that is not unknown, one settled meanwhile among them.
	 */
	async settle(id: string, found: Exclude<Found, 'unknown'>): Promise<boolean> {
		const said = foundOf(found, true)
		if (said?.how !== 'done' && said?.how !== 'not-done') {
			throw new InvalidError(
				`${this.#source.describe}: a job is settled as { done } or as 'not-done'`,
			)
		}
		const done = said.how === 'done'
		return changes(this.#source, methods['jobs.settle'], handle =>
			JobsSettle.encode({ handle, id, done, result: said.result }),
		)
	}

	/**
	 * Where the job under id is: scheduled, waiting and how many jobs are
	 * ahead of it, running and its progress, failed and why, or done while
	 * it is kept; undefined for an id with no job.
	 */
	get(id: string): Promise<Job<T> | undefined> {
		return getJob(this.#source, id)
	}

	async #changed(
		method: number,
		fields: Omit<Written<typeof JobsCall.fields>, 'handle'>,
	): Promise<boolean | undefined> {
		const body = await callOf(
			this.#source,
			method,
			handle => JobsCall.encode({ ...fields, handle }),
			'write',
		)
		return JobsChanged.decode(body).changed
	}
}

/** A queue of jobs of one type, run in the order of their time: open it with `store.queue(name)`. */
export class Queue<T> extends TxQueue<T> {
	readonly #source: Source<T>

	/** Queues come from `store.queue` and `db.queue`. */
	constructor(source: Source<T>, name: string) {
		super(source, name)
		this.#source = source
		queues.set(this, { name, source: source as Source<unknown> })
	}

	/**
	 * A job's add for a batch of the database the queue was opened from:
	 * `db.batch` writes it with the batch's statements, so the job commits
	 * with the rows or not at all, and shares the commit with every other
	 * write of the file, where `db.tx` holds the writer and pays a sync of
	 * its own. It adds as `add` does, unless its id is taken: its `Done` in
	 * the batch's answer changed 1 job, or 0.
	 *
	 *     await db.batch([sql`update notes set body = ${body} where id = ${id}`, indexing.adding({ noteId: id })])
	 */
	adding(value: T, options: AddOptions = {}): Adding {
		checkOptions(`${this.#source.describe}: adding`, options, addNames)
		const call = { ...jobFields(options), id: options.id, value: this.#source.values.encode(value) }
		return new Adding({ name: this.name, source: this.#source as Source<unknown>, call })
	}

	/**
	 * The runs the queue's jobs made, or those of the job under id alone, the
	 * last started first: when each started and ended, how, and why it failed,
	 * one whose process died among them. A queue opened without `runs` keeps none.
	 */
	runs(options: RunsOptions & { id?: string | undefined } = {}): Promise<Page<PastRun>> {
		return runsOf(this.#source, options)
	}

	/** How many jobs the queue holds in each state, from one snapshot; it reads no value. */
	async counts(): Promise<JobCounts> {
		const body = await callOf(
			this.#source,
			methods['jobs.counts'],
			handle => Handle.encode({ handle }),
			'read',
		)
		const { scheduled, waiting, running, failed, blocked, unknown } = JobsCounts.decode(body)
		return {
			scheduled: scheduled ?? 0,
			waiting: waiting ?? 0,
			running: running ?? 0,
			failed: failed ?? 0,
			blocked: blocked ?? 0,
			unknown: unknown ?? 0,
		}
	}

	/**
	 * The job under id as it is, then again each time its state, place,
	 * attempt, time, progress or error changes; it ends with the job: done,
	 * failed, or cancelled, a state only a watcher sees. An id with no job
	 * yields nothing. A watch whose connection is lost watches again on the
	 * next; a job that ended meanwhile ends it without its last state.
	 *
	 *     for await (const job of videos.watch(id)) send(job.state, job.ahead, job.progress)
	 */
	watch(id: string): AsyncGenerator<Job<T>> {
		return watchJob(this.#source, id)
	}

	/**
	 * A page of the queue's jobs: with no prefix every job, those with ids by id,
	 * then those without as they run, then those without that failed.
	 */
	async list(options: ListOptions = {}): Promise<Page<Job<T>>> {
		checkOptions(`${this.#source.describe}: list`, options, listNames)
		// only a walk's page holds an error in a job's place
		return (await pageOf(this.#source, options, false)) as Page<Job<T>>
	}

	/**
	 * Every job the options name, a page at a time, holding nothing between
	 * pages. A job whose value no longer reads is a CorruptError in its place,
	 * naming it, and iterating the same walk again goes on past it.
	 */
	all(options: Omit<ListOptions, 'after'> = {}): AsyncGenerator<Job<T>> {
		const known = named<Omit<ListOptions, 'after'>>({ prefix: true, state: true, limit: true })
		checkOptions(`${this.#source.describe}: all`, options, known)
		return new Walk(this.#source, options)
	}

	/**
	 * Runs handler on each job as it falls due, as many at once as the
	 * queue's concurrency lets, one when it sets none, and returns the running
	 * worker at once: stop it at shutdown, as store.close() does. A worker
	 * whose connection is lost reaches the store again, the jobs it held
	 * running again as a dead worker's would.
	 *
	 *     const worker = reminders.work(async ({ userId, text }) => push(userId, text))
	 *
	 * For work a second call would do twice, a payment or a message, give it a
	 * `check`: it is asked before a job whose last run ended without an answer
	 * runs again, past its last attempt too.
	 *
	 *     courses.work(create, { check: async job => {
	 *       const found = await remote.find(job.name)
	 *       return found ? { done: found.id } : 'not-done'
	 *     } })
	 */
	work(handler: Handler<T>, options: WorkOptions<T> = {}): Worker {
		checkOptions(`${this.#source.describe}: work`, options, workNames)
		const concurrency = handlersOf(options, this.#source.describe)
		const check = checkOf(options, this.#source.describe)
		return new Worker(
			working => keepWorking({ source: this.#source, handler, concurrency, check, working }),
			this.#source.workers,
		)
	}

	/**
	 * Runs what is due when it starts and what falls due meanwhile, then says
	 * how many jobs ran; it never waits for a later job. Tests, scripts and
	 * commands use it.
	 */
	runDue(handler: Handler<T>, options: WorkOptions<T> = {}): Promise<number> {
		checkOptions(`${this.#source.describe}: runDue`, options, workNames)
		const concurrency = handlersOf(options, this.#source.describe)
		const check = checkOf(options, this.#source.describe)
		return runDue({ source: this.#source, handler, concurrency, check })
	}
}

/** A queue's add as a database's batch carries it: the queue, and the add's call but its handle. */
interface AddingParts {
	name: string
	source: Source<unknown>
	call: Omit<Written<typeof JobsCall.fields>, 'handle'>
}

// reads an add's parts, which only this module sees
let partsOf: (adding: Adding) => AddingParts

/** A job's add that a database's batch carries, from `queue.adding`: it commits with the batch's statements, or not at all. */
export class Adding {
	readonly #parts: AddingParts

	/** Comes from `queue.adding`. */
	constructor(parts: AddingParts) {
		this.#parts = parts
	}

	static {
		partsOf = adding => adding.#parts
	}
}

/**
 * What a batch of `home` sends of an add, on the connection it goes on: the
 * add's call, its queue's handle opened there first. A queue kept outside
 * `home` is refused, since its job would not commit with the rows.
 */
export function addingIn(
	adding: Adding,
	home: Home,
): (connection: Connection) => Promise<{ method: number; body: Uint8Array }> {
	const { name, source, call } = partsOf(adding)
	if (source.home !== home) {
		const kept = source.home === undefined ? 'jobs.db' : source.home.label
		throw mistake(
			'tx/other-file',
			`${home.label}: jobs queue ${name}: kept in ${kept}, outside this batch of ${home.label}`,
		)
	}
	return async connection => {
		const handle = await handleOn(connection, source.openMethod, source.open)
		return { method: methods['jobs.add'], body: JobsCall.encode({ ...call, handle }) }
	}
}

/** A write the store's transaction keeps for its commit: its method, and its call or the job it cancels. */
export interface JobOp {
	source: Source<unknown>
	method: number
	call?: Omit<Written<typeof JobsCall.fields>, 'handle'>
	id?: { id?: string; row?: string }
}

/**
 * A queue's writes inside the store's transaction, from `tx.with(queue)` in
 * `store.tx`: each is kept for the commit, which makes them all or none, so
 * what one did is known once the transaction has committed.
 *
 *     await store.tx(async tx => {
 *       for (const member of members) await tx.with(pushes).add({ member, message }, { id: `${message}:${member}` })
 *     })
 */
export class StoreTxQueue<T> {
	readonly name: string
	readonly #source: Source<T>
	readonly #keep: (op: JobOp) => void

	/** Comes from `tx.with(queue)` in `store.tx`. */
	constructor(parts: QueueParts, keep: (op: JobOp) => void) {
		this.name = parts.name
		this.#source = parts.source as Source<T>
		this.#keep = keep
	}

	/** Adds a job unless its id is taken, with the commit. */
	async add(value: T, options: AddOptions = {}): Promise<void> {
		checkOptions(`${this.#source.describe}: add`, options, addNames)
		this.#write('jobs.add', { ...jobFields(options), id: options.id }, value)
	}

	/** Makes the id's job this value at this time, whatever it was, with the commit. */
	async set(id: string, value: T, options: JobOptions = {}): Promise<void> {
		checkOptions(`${this.#source.describe}: set`, options, jobNames)
		this.#write('jobs.set', { ...jobFields(options), id }, value)
	}

	/** Changes the id's job when it is not running, its old value's steps dropped, with the commit. */
	async update(id: string, value: T, options: JobOptions = {}): Promise<void> {
		checkOptions(`${this.#source.describe}: update`, options, jobNames)
		this.#write('jobs.update', { ...jobFields(options), id }, value)
	}

	/** Adds the job under id, or brings the one there to this call, its time kept, with the commit. */
	async upsert(id: string, value: T, options: JobOptions = {}): Promise<void> {
		checkOptions(`${this.#source.describe}: upsert`, options, jobNames)
		this.#write('jobs.upsert', { ...jobFields(options), id }, value)
	}

	/** Takes the job under id, or a job a list gave, whatever its state, with the commit. */
	async cancel(job: Job<T> | string): Promise<void> {
		const id = namedBy(job as Job<unknown> | string, this.#source.describe)
		this.#keep({ source: this.#source as Source<unknown>, method: methods['jobs.cancel'], id })
	}

	#write(
		method: 'jobs.add' | 'jobs.set' | 'jobs.update' | 'jobs.upsert',
		fields: Omit<Written<typeof JobsCall.fields>, 'handle' | 'value'>,
		value: T,
	): void {
		const call = { ...fields, value: this.#source.values.encode(value) }
		this.#keep({ source: this.#source as Source<unknown>, method: methods[method], call })
	}
}

/** Sends a transaction's writes of jobs as one jobs.tx: all of them are made, or none. */
export async function commitJobs(link: Link, ops: readonly JobOp[]): Promise<void> {
	await link.run('write', async connection => {
		const writes = []
		for (const op of ops) {
			const handle = await handleOn(connection, op.source.openMethod, op.source.open)
			writes.push({
				method: op.method,
				call: op.call === undefined ? undefined : { ...op.call, handle },
				id: op.id === undefined ? undefined : { handle, ...op.id },
			})
		}
		await connection.session.call(methods['jobs.tx'], JobsTx.encode({ writes }))
	})
}

/** A queue's parts, for a database's transaction that takes it in; undefined for anything else. */
export function queueParts(handle: object): QueueParts | undefined {
	return queues.get(handle)
}

/** The queue's calls inside a transaction, going through its stream. */
export function queueVia(parts: QueueParts, via: Via): TxQueue<unknown> {
	return new TxQueue({ ...parts.source, via }, parts.name)
}

/** What a schedule and an alert are alike: a job that repeats under its name, and the worker that runs it. */
abstract class Repeating {
	readonly name: string
	readonly #source: Source<null>
	readonly #handler: Handler<null>
	readonly #worker: Worker

	constructor(source: Source<null>, name: string, handler: (run: Run) => unknown) {
		this.#source = source
		this.name = name
		this.#handler = (_, run) => handler(run)
		const worked = { source, handler: this.#handler, concurrency: undefined, check: undefined }
		this.#worker = new Worker(working => keepWorking({ ...worked, working }), source.workers)
	}

	/** Runs it when it is due, as a queue's runDue runs what is due, and says how many ran. */
	runDue(): Promise<number> {
		return runDue({
			source: this.#source,
			handler: this.#handler,
			concurrency: undefined,
			check: undefined,
		})
	}

	/**
	 * Runs it once as soon as a worker is free, under its own rules, and
	 * leaves its later times as they were: run at 03:29, a schedule of 03:30
	 * runs again at 03:30. A run under way is followed by one more right after
	 * it, never beside it. One that a cancel took is `NotFoundError` until the
	 * program opens it again.
	 *
	 *     if (!(await night.get())?.lastRun) await night.runNow() // the first deploy: run once if it never ran
	 */
	async runNow(): Promise<void> {
		await callOf(this.#source, methods['jobs.runNow'], handle => Handle.encode({ handle }), 'write')
	}

	/** Stops its worker, as a worker's stop does; what the store keeps of it stays. */
	stop(): Promise<void> {
		return this.#worker.stop()
	}

	/**
	 * Removes it until the program opens it again: a schedule's job, or an
	 * alert and where it stood, which says nothing more though it fires.
	 */
	cancel(): Promise<boolean> {
		return cancelJob(this.#source, this.name)
	}
}

/** A repeat the code owns: one repeating job under its name, and the worker that runs it. */
export class Schedule extends Repeating {
	readonly #source: Source<null>

	/** Schedules come from `store.schedule`, started. */
	constructor(source: Source<null>, name: string, handler: (run: Run) => unknown) {
		super(source, name, handler)
		this.#source = source
	}

	/** When it runs next, how its last run went, and in lastSuccess when one last went well: what a page of cron jobs shows. */
	get(): Promise<Job<null> | undefined> {
		return getJob(this.#source, this.name)
	}

	/**
	 * The schedule's runs, the last started first, one whose process died among
	 * them: `const { items, next } = await sync.runs({ limit: 20 })`. A schedule
	 * opened without `runs` keeps none.
	 */
	runs(options: RunsOptions = {}): Promise<Page<PastRun>> {
		return runsOf(this.#source, options)
	}
}

/** A condition the program checks on a repeat, and the worker that checks it. */
export class Alert extends Repeating {
	readonly #source: Source<null>

	/** Alerts come from `store.alert`, started. */
	constructor(source: Source<null>, name: string, check: (run: Run) => unknown) {
		super(source, name, run => answered(run, check))
		this.#source = source
	}

	/** Where the alert stands; undefined once a cancel took it. */
	async get(): Promise<AlertStatus | undefined> {
		const body = await callOf(
			this.#source,
			methods['jobs.alert.get'],
			handle => Handle.encode({ handle }),
			'read',
		)
		const { found, state, since, checkedAt, next, error } = JobsAlert.decode(body)
		if (found !== true) {
			return undefined
		}
		return {
			state: state as AlertState,
			since: since === undefined ? undefined : new Date(since),
			checkedAt: checkedAt === undefined ? undefined : new Date(checkedAt),
			next: new Date(next ?? 0),
			error,
		}
	}
}

/** Runs an alert's check, whose answer says whether the condition holds and nothing else. */
async function answered(run: Run, check: (run: Run) => unknown): Promise<unknown> {
	const found = await check(run)
	if (found instanceof Answer) {
		return found
	}
	if (typeof found !== 'boolean') {
		const kind = found === null ? 'null' : typeof found
		throw new InvalidError(
			`the check answered ${kind}, not a boolean: it says whether the condition holds`,
		)
	}
	return checked(run, found)
}

/**
 * A queue, its open checked before anything leaves; `home` is the database
 * whose file keeps it, its open naming the database's handle on each
 * connection.
 */
export function openQueue<T>(
	link: Link,
	workers: Set<Worker>,
	name: string,
	options: QueueOptions<T> & { schema?: StandardSchemaV1 | undefined },
	home?: Home,
): Queue<T> {
	checkName(name, 'queue')
	const describe = home === undefined ? `jobs queue ${name}` : `${home.label}: jobs queue ${name}`
	checkOptions(describe, options, queueNames)
	const concurrency =
		typeof options.concurrency === 'number' ? { total: options.concurrency } : options.concurrency
	const fields = {
		name,
		attempts: whole(options.attempts, describe, 'attempts'),
		backoff: backoffOf(options.backoff),
		timeout: msOf(options.timeout),
		concurrency:
			concurrency === undefined
				? undefined
				: {
						total: whole(concurrency.total, describe, 'a concurrency'),
						group: whole(concurrency.group, describe, "a group's concurrency"),
					},
		rate: options.rate === undefined ? undefined : rateOf(options.rate),
		groupRate: options.groupRate === undefined ? undefined : rateOf(options.groupRate),
		...dedupeOf(options.dedupe),
		keep: msOf(options.keep),
		maxWaiting: whole(options.maxWaiting, describe, 'a maxWaiting'),
		quiet: options.quiet,
		keepDone: msOf(options.keepDone),
		keepRuns: msOf(options.runs?.keep),
	}
	const bytes = JobsQueueOpen.encode(fields)
	const told = options.failedTo && failuresIn(options.failedTo, { link, home, name, describe })
	const made = async (connection: Connection) =>
		JobsQueueOpen.encode({
			...fields,
			database: await home?.handle(connection),
			failedTo: told && (await handleOn(connection, told.openMethod, told.open)),
		})
	let open: Open = bytes
	if (home !== undefined) {
		open = home.keep(methods['jobs.queue.open'], bytes, made)
	} else if (told !== undefined) {
		open = made
	}
	const source: Source<T> = {
		link,
		describe,
		openMethod: methods['jobs.queue.open'],
		open,
		home,
		via: home === undefined ? viaLink(link) : home.via(`jobs queue ${name}`),
		values: valuesOf<T>(options.schema),
		timeout: options.timeout === undefined ? 60_000 : ms(options.timeout),
		workers,
	}
	return new Queue<T>(source, name)
}

/** The queue `failed` as its jobs' failures go to it: another queue, kept in the same file. */
function failuresIn<T>(
	failed: Queue<Failed<T>>,
	of: { link: Link; home: Home | undefined; name: string; describe: string },
): Source<unknown> {
	const told = queues.get(failed)
	if (told === undefined) {
		throw new InvalidError(`${of.describe}: failedTo is the queue its failed jobs go to`)
	}
	if (told.source.link !== of.link || told.source.home !== of.home) {
		throw new InvalidError(
			`${of.describe}: its failed jobs go to a queue of its own file, and not to ${told.source.describe}`,
		)
	}
	if (told.name === of.name) {
		throw new InvalidError(`${of.describe}: its failed jobs go to another queue, and not to itself`)
	}
	return told.source
}

/** A schedule, its open checked before anything leaves, and its worker started. */
export function openSchedule(
	link: Link,
	workers: Set<Worker>,
	name: string,
	when: ScheduleWhen,
	handler: (run: Run) => unknown,
	options: ScheduleOptions = {},
): Schedule {
	checkName(name, 'schedule')
	const describe = `jobs schedule ${name}`
	checkOptions(describe, when, whenNames)
	checkOptions(describe, options, scheduleNames)
	const keepRuns = msOf(options.runs?.keep)
	const open = JobsScheduleOpen.encode({ name, ...repeatOf(when, options, describe), keepRuns })
	const source = repeating(link, workers, describe, options)
	return new Schedule({ ...source, openMethod: methods['jobs.schedule.open'], open }, name, handler)
}

/**
 * An alert, its open checked before anything leaves, and its worker started.
 * The open names the queue it tells by that queue's handle, so it is made on
 * each connection.
 */
export function openAlert(
	link: Link,
	workers: Set<Worker>,
	name: string,
	options: AlertOptions,
): Alert {
	checkName(name, 'alert')
	const describe = `jobs alert ${name}`
	checkOptions(describe, options, alertNames)
	const told = queues.get(options.notify)?.source
	if (told === undefined) {
		throw new InvalidError(`${describe}: an alert needs notify, the queue it tells`)
	}
	if (told.link !== link) {
		throw new InvalidError(`${describe}: it tells a queue of its own store, not another's`)
	}
	const fields = { name, for: msOf(options.for), ...repeatOf(options, options, describe) }
	const open: Open = async connection =>
		JobsAlertOpen.encode({
			...fields,
			notify: await handleOn(connection, told.openMethod, told.open),
		})
	const source = repeating(link, workers, describe, options)
	const opened = { ...source, openMethod: methods['jobs.alert.open'], open }
	return new Alert(opened, name, options.check)
}

/** What a schedule's open and an alert's both send: when it runs, its attempts, backoff and timeout. */
function repeatOf(when: ScheduleWhen, options: ScheduleOptions, describe: string) {
	const repeat =
		'cron' in when
			? { cron: when.cron, timeZone: zoneOf(when.timeZone, describe) }
			: { every: ms(when.every) }
	return {
		...repeat,
		attempts: whole(options.attempts, describe, 'attempts'),
		backoff: backoffOf(options.backoff),
		timeout: msOf(options.timeout),
	}
}

/** What the calls and the worker of a schedule or an alert need of it, but its open. */
function repeating(
	link: Link,
	workers: Set<Worker>,
	describe: string,
	options: ScheduleOptions,
): Omit<Source<null>, 'openMethod' | 'open'> {
	return {
		link,
		describe,
		via: viaLink(link),
		values: valuesOf<null>(undefined),
		timeout: options.timeout === undefined ? 60_000 : ms(options.timeout),
		workers,
	}
}

/** A cron's zone, which an hour means nothing without: undefined, a user's never set, is refused. */
function zoneOf(zone: string | undefined, describe: string): string {
	if (typeof zone !== 'string' || zone === '') {
		throw new InvalidError(`${describe}: a cron needs a timeZone, 'UTC' among them`)
	}
	return zone
}

function jobFields(
	options: JobOptions,
): Omit<Written<typeof JobsCall.fields>, 'handle' | 'id' | 'value'> {
	return {
		at: options.at === undefined ? undefined : unixMs(options.at),
		delay: msOf(options.delay),
		group: options.group,
		every: msOf(options.every),
		cron: options.cron,
		timeZone: options.timeZone,
		...dedupeOf(options.dedupe),
		keep: msOf(options.keep),
		ttl: msOf(options.ttl),
		expiresAt: options.expiresAt === undefined ? undefined : unixMs(options.expiresAt),
		quiet: options.quiet === false ? undefined : options.quiet,
		noQuiet: options.quiet === false ? true : undefined,
	}
}

/** A dedupe as a queue's open and a job's call carry it: a span, or a calendar in its place. */
function dedupeOf(dedupe: Dedupe | undefined): {
	dedupe: number | undefined
	dedupeCalendar: { calendar: string; timeZone: string } | undefined
} {
	if (typeof dedupe !== 'object') {
		return { dedupe: msOf(dedupe), dedupeCalendar: undefined }
	}
	return {
		dedupe: undefined,
		dedupeCalendar: { calendar: dedupe.calendar, timeZone: dedupe.timeZone },
	}
}

function msOf(d: Duration | undefined): number | undefined {
	return d === undefined ? undefined : ms(d)
}

function backoffOf(backoff: Backoff | undefined): { initial: number; max: number } | undefined {
	return backoff === undefined ? undefined : { initial: ms(backoff.initial), max: ms(backoff.max) }
}

/** A count the server takes as a whole number; one that is none is refused here, naming what it was. */
function whole(n: number | undefined, describe: string, what: string): number | undefined {
	if (n !== undefined && (!Number.isSafeInteger(n) || n < 0)) {
		throw new InvalidError(`${describe}: ${what} of ${n}, which is no whole number`)
	}
	return n
}

function checkOf<T>(options: WorkOptions<T>, describe: string): Worked<T>['check'] {
	const check = options.check
	if (check !== undefined && check !== 'unknown' && typeof check !== 'function') {
		throw new InvalidError(`${describe}: a check is a function, or 'unknown'`)
	}
	return check
}

function handlersOf<T>(options: WorkOptions<T>, describe: string): number | undefined {
	const n = options.concurrency
	if (n !== undefined && (!Number.isSafeInteger(n) || n < 1 || n > mostHandlers)) {
		throw new InvalidError(`${describe}: a worker of ${n} handlers, not 1 to ${mostHandlers}`)
	}
	return n
}

/** A worker's state, which its loop and its stop share. */
interface Working {
	stopping: boolean
	/** the stream the worker runs on now, which a stop is sent on */
	stream: Stream | undefined
	/** wakes a loop pausing before it dials again */
	wake: (() => void) | undefined
}

/** A worker running a queue's handlers here while the server's loop claims their jobs. */
export class Worker implements AsyncDisposable {
	readonly #working: Working = { stopping: false, stream: undefined, wake: undefined }
	readonly #done: Promise<void>

	/** Workers come from a queue's work, store.schedule and store.alert, running. */
	constructor(run: (working: Working) => Promise<void>, workers: Set<Worker>) {
		workers.add(this)
		this.#done = run(this.#working).finally(() => workers.delete(this))
	}

	/**
	 * Takes no job more and waits for the handlers under way, each bounded by
	 * its timeout: the server gives back the jobs it held for them, and ends
	 * the worker once their answers are written.
	 */
	stop(): Promise<void> {
		const working = this.#working
		if (!working.stopping) {
			working.stopping = true
			working.stream?.send(JobsAnswer.encode({ how: 'stop' }), false).catch(() => {})
			working.wake?.()
		}
		return this.#done
	}

	[Symbol.asyncDispose](): Promise<void> {
		return this.stop()
	}
}

/** One worker's parts: what it runs, how many at once, and the state its stop shares. */
interface Worked<T> {
	source: Source<T>
	handler: Handler<T>
	concurrency: number | undefined
	/** asked before a job whose last run ended without an answer runs again */
	check: Check<T> | 'unknown' | undefined
	working: Working
}

/**
 * Runs a worker until it stops: a stream on the link's connection, and
 * another once a connection is lost or a server going away has ended one.
 * What fails between is said in TinyStore's own lines, as background work's
 * failures are.
 */
async function keepWorking<T>(worked: Worked<T>): Promise<void> {
	const { source, working } = worked
	const failures = new FailureLog(`${source.describe} worker`, sayOwn)
	let pause = firstPause
	while (!working.stopping) {
		try {
			await source.link.run('read', connection => WorkStream.serve(connection, worked, false))
			failures.succeeded()
			pause = firstPause
		} catch (err) {
			if (working.stopping) {
				return
			}
			failures.failed(err)
			pause = Math.min(pause * 2, lastPause)
		}
		await pausing(pause, working)
	}
}

/** Runs a stream that ends once nothing is due, and says how many jobs its handlers finished. */
async function runDue<T>(worked: Omit<Worked<T>, 'working'>): Promise<number> {
	const working: Working = { stopping: false, stream: undefined, wake: undefined }
	let finished = 0
	await worked.source.link.run('read', async connection => {
		finished += await WorkStream.serve(connection, { ...worked, working }, true)
	})
	return finished
}

/** Waits ms, or until the worker stops. */
function pausing(ms: number, working: Working): Promise<void> {
	if (working.stopping) {
		return Promise.resolve()
	}
	return new Promise(resolve => {
		const done = () => {
			clearTimeout(timer)
			working.wake = undefined
			resolve()
		}
		const timer = setTimeout(done, ms)
		working.wake = done
	})
}

/** A worker's stream on one connection: the jobs the server hands over, and the handlers they run here. */
class WorkStream<T> {
	readonly #worked: Worked<T>
	readonly #connection: Connection
	readonly #stream: Stream
	/** the runs under way, by number, and what cancels each */
	readonly #runs = new Map<number, AbortController>()
	#finished = 0

	constructor(worked: Worked<T>, connection: Connection, stream: Stream) {
		this.#worked = worked
		this.#connection = connection
		this.#stream = stream
	}

	/**
	 * Opens a worker's stream on a connection and runs it to its end, which
	 * the server sends: after a stop or a GOAWAY once the jobs in hand are
	 * answered, or once nothing is due when it ends when idle. It says how
	 * many jobs its handlers finished.
	 */
	static async serve<T>(
		connection: Connection,
		worked: Worked<T>,
		untilIdle: boolean,
	): Promise<number> {
		const handle = await handleOn(connection, worked.source.openMethod, worked.source.open)
		const asked = JobsWork.encode({
			handle,
			concurrency: worked.concurrency,
			untilIdle: untilIdle || undefined,
			check: typeof worked.check === 'function' ? 'ask' : worked.check,
		})
		const stream = await connection.session.open(methods['jobs.work'], asked, false)
		const { working } = worked
		working.stream = stream
		if (working.stopping) {
			stream.send(JobsAnswer.encode({ how: 'stop' }), false).catch(() => {})
		}
		try {
			return await new WorkStream(worked, connection, stream).#serve()
		} finally {
			if (working.stream === stream) {
				working.stream = undefined
			}
		}
	}

	async #serve(): Promise<number> {
		try {
			const started = await this.#stream.next()
			while (!started.end) {
				const event = await this.#stream.next()
				this.#stream.consumed(event.body.length)
				if (event.end) {
					break
				}
				this.#take(JobsHeld.decode(event.body))
			}
			return this.#finished
		} catch (err) {
			for (const cancel of this.#runs.values()) {
				cancel.abort(err)
			}
			throw err
		}
	}

	/** A job the server handed over, run at once, since it sends no more than the handlers; or a cancel of one. */
	#take(held: Read<typeof JobsHeld.fields>): void {
		const run = held.run ?? 0
		if (held.cancelled === true) {
			this.#runs.get(run)?.abort(new CancelledError('a cancel took the job while it ran'))
			this.#runs.delete(run)
			return
		}
		const cancel = new AbortController()
		this.#runs.set(run, cancel)
		void this.#run(held, cancel).finally(() => this.#runs.delete(run))
	}

	/**
	 * Asks one job's check, when its last run ended without an answer, runs its
	 * handler and sends the answer it ended with; a job a cancel took is the
	 * server's, and gets none.
	 */
	async #run(held: Read<typeof JobsHeld.fields>, cancel: AbortController): Promise<void> {
		const { source } = this.#worked
		const run = held.run ?? 0
		const reporter = new Reporter(progress =>
			this.#stream.send(JobsAnswer.encode({ run, how: 'progress', progress }), false),
		)
		const steps = new Steps(
			(method, body) => this.#connection.session.call(method, body),
			run,
			cancel.signal,
		)
		// a check and the handler after it each have the whole timeout
		const begin = (): RunParts => {
			const signal = AbortSignal.any([cancel.signal, AbortSignal.timeout(source.timeout)])
			return { held, signal, steps, reporter, made: new Made() }
		}
		let answer: AnswerFields
		try {
			// decoded for each: a handler never gets a value its check changed
			const value = () => source.values.decode(held.value ?? 'null')
			answer =
				(await this.#asked(held, value, begin)) ?? (await this.#handled(await value(), begin()))
		} catch (err) {
			answer = { how: 'fail', error: `its value no longer reads: ${messageOf(err)}` }
		}
		// only a worker with a check is asked what it knows of a run, and an older server knows no such field
		if (this.#worked.check === undefined) {
			answer = { ...answer, unanswered: undefined }
		}
		await reporter.stop()
		if (cancel.signal.aborted) {
			return
		}
		this.#finished++
		await this.#stream.send(JobsAnswer.encode({ run, ...answer }), false).catch(() => {})
	}

	async #handled(value: T, parts: RunParts): Promise<AnswerFields> {
		try {
			return answerOf(await this.#worked.handler(value, new Run(parts)), parts.made)
		} catch (err) {
			return thrown(err, parts.made)
		}
	}

	/**
	 * What the check says of a job whose last run ended without an answer, as
	 * the job's answer; undefined for any other job, and for one that was not
	 * done and runs now, which the server hears before the handler begins.
	 */
	async #asked(
		held: Read<typeof JobsHeld.fields>,
		value: () => Promise<T>,
		begin: () => RunParts,
	): Promise<AnswerFields | undefined> {
		const { check } = this.#worked
		if (held.ask !== true || typeof check !== 'function') {
			return undefined
		}
		const of = await value()
		let answer: AnswerFields | undefined
		try {
			answer = foundOf(await check(of, new Run(begin())), held.spent === true)
		} catch (err) {
			answer = { how: 'unknown', error: `the check failed: ${messageOf(err)}` }
		}
		if (answer === undefined) {
			const runs = JobsAnswer.encode({ run: held.run ?? 0, how: 'not-done' })
			await this.#stream.send(runs, false).catch(() => {})
		}
		return answer
	}
}
