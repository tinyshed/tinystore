// A write made at the version it read, an update of a key or of a config or a
// transaction's commit, made again when another write came first: as the
// core's crates/tinystore/src/race.rs has it, which says why, by its numbers.

import { currentSignal, unlessCancelled } from './cancel.ts'

/** How long a write may go on losing, which a test shortens. */
export const patience = { ms: 30_000 }

/** The tries it has however long they take, as a slow function of the program's takes. */
const leastTries = 8

/** The window a pause is picked from doubles this many times at most, to 128 ms. */
const doublings = 7

/** The tries one write has lost, and since when. */
export class Race {
	#lost = 0
	#since: number | undefined

	/**
	 * Waits before the next try of a write that lost one, for a time chance
	 * picks, so that callers in step part; false once it gives up. The
	 * caller's signal ends the wait with CancelledError.
	 */
	async nextTry(): Promise<boolean> {
		this.#since ??= performance.now()
		this.#lost++
		if (this.#lost >= leastTries && performance.now() - this.#since >= patience.ms) {
			return false
		}
		const pause = Math.random() * 2 ** Math.min(this.#lost, doublings)
		await unlessCancelled(new Promise(resolve => setTimeout(resolve, pause)), currentSignal())
		return true
	}
}
