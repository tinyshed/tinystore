// What the SDK does for itself on a timer, a logger's write or a trace's,
// rather than for a call of the program's: a recording leaves it out, and no
// trace takes it for its own, though its timer began inside one.

import { AsyncLocalStorage } from 'node:async_hooks'

const own = new AsyncLocalStorage<true>()

/** Runs fn as the SDK's own work: the calls it makes are nobody's. */
export function asOwnWork<T>(fn: () => T): T {
	return own.run(true, fn)
}

/** Whether the caller runs inside the SDK's own work. */
export function isOwnWork(): boolean {
	return own.getStore() === true
}
