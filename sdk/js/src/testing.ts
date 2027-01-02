// What a test needs of a store: one in a directory of its own, removed at
// close; the calls a piece of work made; and a test run in many orders.
//
//     import { openTemp, recordCalls, shuffleCalls } from '@tinyshed/tinystore/testing'
//
//     await using store = await openTemp({ clock: new Date('2026-11-19T09:00:00Z') })
//     await store.clock.advance('1h')
//     const calls = await recordCalls(store, () => app.request('/documents'))
//     await shuffleCalls({ runs: 200 }, async store => { … })

import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

import type { Link } from './connection.ts'
import { InUseError, InvalidError } from './errors.ts'
import { checkOptions, named } from './options.ts'
import { Orders } from './orders.ts'
import { type Calls, recordOn } from './recording.ts'
import { linkOf, type OpenOptions, openMade, openNames, Store } from './store.ts'

export type { CallSum } from './calls.ts'
export type { Call, Calls } from './recording.ts'

/** How long a removal tries again while a file stays held: Windows lets go of a closed file a moment late. */
const letGo = 1000

/** A store in a directory of its own, which its close removes. */
export class TempStore extends Store {
	/** the store's directory, for a test that looks at its files */
	readonly dir: string
	readonly #orders: Orders | undefined

	/** Temporary stores come from `openTemp`. */
	constructor(link: Link, dir: string, orders?: Orders) {
		super(link)
		this.dir = dir
		this.#orders = orders
		if (orders !== undefined) {
			link.gated(connection => orders.gate(connection.session))
		}
	}

	/**
	 * Closes the store, then removes its directory. A file still held a
	 * second after the close is a handle the test leaked, and fails the
	 * close with InUseError rather than leave the directory behind unsaid.
	 */
	override async close(): Promise<void> {
		this.#orders?.letAll()
		await super.close()
		await removed(this.dir)
	}
}

/** How a test's store opens: as `open`'s options say, and its calls in an order. */
export interface TempOptions extends OpenOptions {
	/**
	 * Holds every request and every answer, and lets one go at a time, the one
	 * this seed picks among those a real server could give next: the same seed
	 * gives the same order. `shuffleCalls` runs a test under many.
	 */
	order?: number | undefined
	/** With `order`, loses a write's answer after its commit now and then, which the program sees as OutcomeUnknownError. */
	faults?: boolean | undefined
}

const tempNames = {
	...openNames,
	...named<Omit<TempOptions, keyof OpenOptions>>({ order: true, faults: true }),
}

/**
 * Opens a store in a new, empty directory under the system's temporary
 * one, named `tinystore-` and a random part, which the store's close
 * removes (contract STORE-12). It opens embedded, the core in this process,
 * unless `private` asks for a child; every option of `open` passes through,
 * `clock` among them.
 */
export async function openTemp(options: TempOptions = {}): Promise<TempStore> {
	checkOptions('openTemp', options, tempNames)
	const { order, faults, ...rest } = options
	if (order === undefined && faults === true) {
		throw new InvalidError(
			'openTemp: faults come in an order: give its seed, { order: 1, faults: true }',
		)
	}
	return openOrdered(rest, order === undefined ? undefined : ordersOf(order, faults))
}

function ordersOf(seed: number, faults = false): Orders {
	if (!Number.isSafeInteger(seed) || seed < 0) {
		throw new InvalidError(`the seed ${seed}: a whole number, 0 or more`)
	}
	return new Orders({ seed, faults })
}

async function openOrdered(options: OpenOptions, orders: Orders | undefined): Promise<TempStore> {
	const dir = await mkdtemp(join(tmpdir(), 'tinystore-'))
	const embedded = options.private !== true
	try {
		return await openMade(dir, { embedded, ...options }, link => new TempStore(link, dir, orders))
	} catch (err) {
		await removed(dir)
		throw err
	}
}

/**
 * Runs work and gives every call the store got meanwhile, in the order they
 * were made, so that a test can say how many a request may make:
 *
 *     const calls = await recordCalls(store, () => app.request('/documents'))
 *     expect(calls.length, calls.summary()).toBeLessThan(10)
 *
 * It counts what the program asked of the store and not what the SDK does for
 * itself: the open of a handle, a logger's write, a lock's renewal.
 */
export function recordCalls(store: Store, work: () => unknown): Promise<Calls> {
	return recordOn(linkOf(store), work)
}

/** How `shuffleCalls` runs a test, with any option of `open` for the store of each run. */
export interface OrdersOptions extends OpenOptions {
	/** how many orders to try: 100 unless given, or 1 with a seed */
	runs?: number
	/** the first run's seed, 1 unless given; each run after it takes the next */
	seed?: number
	/** loses a write's answer after its commit now and then, which the program sees as OutcomeUnknownError */
	faults?: boolean
}

const ordersNames = {
	...openNames,
	...named<Omit<OrdersOptions, keyof OpenOptions>>({ runs: true, seed: true, faults: true }),
}

/**
 * Runs a test many times, each on a new store whose answers come in another
 * order, and stops at the first that fails: its own error is thrown, with the
 * seed that gives the same order again and the calls in the order they went.
 *
 *     await shuffleCalls({ runs: 200 }, async store => {
 *       const get = keeper(store.bucket('kept'), build)
 *       await Promise.all([get('k'), get('k'), get('k')])
 *       expect(builds).toBe(1)
 *     })
 *
 * Only the store's calls are ordered: a fetch or a timer comes when it comes.
 */
export async function shuffleCalls(
	options: OrdersOptions,
	test: (store: TempStore) => unknown,
): Promise<void> {
	checkOptions('shuffleCalls', options, ordersNames)
	const { seed = 1, runs = options.seed === undefined ? 100 : 1, faults, ...rest } = options
	if (!Number.isSafeInteger(runs) || runs < 1) {
		throw new InvalidError(`shuffleCalls: runs ${runs}: a whole number, 1 or more`)
	}
	for (let run = 0; run < runs; run++) {
		const orders = ordersOf(seed + run, faults)
		// no order waits for the disk, and a run that did would take ten times as long
		const store = await openOrdered({ durability: 'os', ...rest }, orders)
		try {
			await test(store)
		} catch (err) {
			throw inOrder(err, { run: run + 1, runs, seed: seed + run, faults }, orders.lines())
		} finally {
			await store.close()
		}
	}
}

/** The program's own error, its message gone on with how to have the order again and what the order was. */
function inOrder(
	err: unknown,
	failed: { run: number; runs: number; seed: number; faults: boolean | undefined },
	lines: readonly string[],
): unknown {
	const again = `{ seed: ${failed.seed}${failed.faults ? ', faults: true' : ''} }`
	const said =
		`\n\nfailed on run ${failed.run} of ${failed.runs}; the same order again: shuffleCalls(${again}, …)\n` +
		`the calls in the order they went:\n${lines.map(line => `  ${line}`).join('\n')}\n`
	if (!(err instanceof Error)) {
		return new Error(`${String(err)}${said}`, { cause: err })
	}
	const message = err.message
	// a runner prints the stack, whose first lines are the message as it was thrown
	const stack = err.stack?.replace(message, () => `${message}${said}`)
	err.message = `${message}${said}`
	if (stack !== undefined) {
		err.stack = stack
	}
	return err
}

async function removed(dir: string): Promise<void> {
	const deadline = Date.now() + letGo
	for (;;) {
		try {
			// Bun's rm takes no maxRetries, so the loop tries again itself
			await rm(dir, { recursive: true, force: true })
			return
		} catch (err) {
			if (Date.now() > deadline) {
				const why = err instanceof Error ? err.message : String(err)
				throw new InUseError(`openTemp ${dir}: a file stays held after the store closed: ${why}`)
			}
			await sleep(20)
		}
	}
}
