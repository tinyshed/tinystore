// The end of a program that left a store open. An open store holds no event
// loop by itself, so a program ends once its last call has answered; what
// its loggers, its instruments and the core still hold in memory would be
// lost then, so the stores left open are closed first.

import { messageOf } from '../background.ts'
import { ClosedError, mistake } from '../errors.ts'
import { sayOwn } from '../logger.ts'

/** How long the closes at a program's end may take: past a private child's ten seconds to leave. */
const closingTime = 15_000

/** What a store left open closes with. */
interface Closing {
	close(): Promise<void>
}

/** What is let go of once its store closed, or did not in time. */
interface Abandoned {
	abandon(why: Error): void
}

const left = new Map<Closing, { link: Abandoned; inTime: number }>()
let turned = false

/** Closes a store when the program ends with it open; `process.exit()` and a signal skip it. */
export function closeAtExit(store: Closing, link: Abandoned, inTime = closingTime): void {
	if (left.size === 0) {
		turned = false
		process.on('beforeExit', closeLeft)
	}
	left.set(store, { link, inTime })
}

/** Forgets a store the program closes itself; the last one takes the process's listener with it. */
export function closedBefore(store: Closing): void {
	if (left.delete(store) && left.size === 0) {
		process.off('beforeExit', closeLeft)
	}
}

/**
 * The event loop has run dry. The program's own `beforeExit` listeners may
 * still use a store, so the first time only turns the loop once more: Node
 * and Bun say `beforeExit` again once what those began is done.
 */
function closeLeft(): void {
	if (!turned) {
		turned = true
		setImmediate(() => {})
		return
	}
	for (const [store, { link, inTime }] of [...left]) {
		closedBefore(store)
		void closeInTime(store, link, inTime)
	}
}

async function closeInTime(store: Closing, link: Abandoned, inTime: number): Promise<void> {
	const late = setTimeout(() => {
		link.abandon(new ClosedError(`the store did not close in ${inTime / 1000} s`))
	}, inTime)
	// a close that waits for nothing the loop knows of must not wait for this either
	late.unref()
	try {
		await store.close()
	} catch (err) {
		sayOwn('warn', 'a store left open did not close cleanly as the program ended', {
			error: messageOf(err),
		})
	} finally {
		clearTimeout(late)
		// a closed socket waits for its server to hang up, which one gone from the network never does
		link.abandon(mistake('store/closed', 'the store closed'))
	}
}
