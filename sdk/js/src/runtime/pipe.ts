// The core in this process, through its C ABI: the frames a socket would
// carry go to tinystore_send, and those the core owes are written into bytes
// of ours, by that call or by tinystore_recv once the core wakes us. No
// memory of the core's comes back: it reads our frames where they are and
// writes its own where we say. Bun alone: bun:ffi.

import { dlopen, FFIType, JSCallback, type Library, type Pointer, ptr } from 'bun:ffi'

import { mistake } from '../errors.ts'
import type { Transport } from '../runtime.ts'
import { bodyLength, headerSize } from '../wire/frame.ts'
import { openFailure, turning } from './shared.ts'

const symbols = {
	tinystore_open: {
		args: [
			FFIType.ptr,
			FFIType.u64,
			FFIType.ptr,
			FFIType.u64,
			FFIType.function,
			FFIType.ptr,
			FFIType.ptr,
			FFIType.ptr,
			FFIType.u64,
		],
		returns: FFIType.u64_fast,
	},
	tinystore_send: {
		args: [FFIType.ptr, FFIType.ptr, FFIType.u64, FFIType.ptr, FFIType.u64],
		returns: FFIType.u64_fast,
	},
	tinystore_recv: {
		args: [FFIType.ptr, FFIType.u32, FFIType.ptr, FFIType.u64],
		returns: FFIType.u64_fast,
	},
	tinystore_close: { args: [FFIType.ptr], returns: FFIType.void },
} as const

type Core = Library<typeof symbols>

/** What the pipe tells the session reading it. */
export interface PipeEvents {
	/**
	 * Reads the frames whole in the first `length` bytes and says how many
	 * bytes they were. The bytes are the pipe's, written over by its next
	 * read: nothing of them may be kept.
	 */
	frames(bytes: Uint8Array, length: number): number
	/** Reads one whole frame in bytes of its own, which the session may keep. */
	frame(bytes: Uint8Array): void
	/** the store closed; called once */
	end(err: Error): void
}

/** The room for what the core owes: a frame longer than it is written into bytes of its own. */
const room = 1 << 16

/**
 * Opens a pipe to the store in a directory, the core loaded from `library`.
 * `options` is the wire's store.Options, how this process opens the store.
 */
export function openPipe(
	library: string,
	dir: string,
	options: Uint8Array,
	events: PipeEvents,
): Transport {
	const lib = dlopen(library, symbols)
	const pipe = new CorePipe(lib, new Inbox(events))
	const wake = new JSCallback(() => pipe.readOn(undefined), {
		args: [FFIType.ptr],
		returns: FFIType.void,
		threadsafe: true,
	})
	pipe.connection = connect(lib, dir, options, wake)
	// Bun's loop with no timer armed spins while it waits for a threadsafe
	// callback from another thread: a write waiting for its sync burned a
	// whole processor (research release-2026-10-23). A timer armed, however
	// far off, lets the loop sleep until the core wakes it. It is also what
	// holds the loop, since a threadsafe callback does not: while a call is
	// under way, as a sidecar's socket does.
	const sleeps = setInterval(() => {}, 2 ** 30)
	return {
		write: turning(bytes => pipe.send(bytes)),
		hold: held => void (held ? sleeps.ref() : sleeps.unref()),
		close() {
			const closing = pipe.connection
			if (closing === null) {
				return
			}
			pipe.connection = null
			clearInterval(sleeps)
			lib.symbols.tinystore_close(closing)
			wake.close()
			events.end(mistake('store/closed', 'the store closed'))
		},
	}
}

/** Opens the store through the core; a store that does not open lets the core and the wake go. */
function connect(lib: Core, dir: string, options: Uint8Array, wake: JSCallback): Pointer {
	const name = new TextEncoder().encode(dir)
	const opened = new BigUint64Array(1)
	const failure = new Uint8Array(1024)
	const failed = Number(
		lib.symbols.tinystore_open(
			// no directory is no store, and no bytes have no pointer
			name.length === 0 ? null : ptr(name),
			name.length,
			ptr(options),
			options.length,
			wake,
			null,
			ptr(opened),
			ptr(failure),
			failure.length,
		),
	)
	if (failed > 0) {
		const message = new TextDecoder().decode(failure.subarray(0, failed))
		wake.close()
		lib.close()
		throw openFailure(dir, message)
	}
	return Number(opened[0]) as Pointer
}

/**
 * Where the core writes what it owes: whole frames are read from the front,
 * and a frame's first part is held there for its rest.
 */
class Inbox {
	readonly #events: PipeEvents
	readonly #inbox = new Uint8Array(room)
	#held = 0
	// A frame longer than the inbox, in bytes as long as it is, and how much
	// of it came: the core writes its rest there, and the session keeps them,
	// so that a file's mebibyte is written once here rather than copied out
	// of an inbox grown for it (issue #10).
	#large: Uint8Array | undefined
	#filledLarge = 0

	constructor(events: PipeEvents) {
		this.#events = events
	}

	/** Where the core writes next, and how many bytes it may. */
	into(): [Uint8Array, number, number] {
		return this.#large === undefined
			? [this.#inbox, this.#held, this.#inbox.length - this.#held]
			: [this.#large, this.#filledLarge, this.#large.length - this.#filledLarge]
	}

	/**
	 * Reads what the core wrote where `into` said, and says whether it filled
	 * that room, which means more may wait.
	 */
	read(written: number): boolean {
		if (this.#large !== undefined) {
			this.#filledLarge += written
			if (this.#filledLarge < this.#large.length) {
				return false
			}
			const whole = this.#large
			this.#large = undefined
			this.#events.frame(whole)
			return true
		}
		const length = this.#held + written
		const filled = length === this.#inbox.length
		const taken = written === 0 ? 0 : this.#events.frames(this.#inbox, length)
		this.#inbox.copyWithin(0, taken, length)
		this.#held = length - taken
		const frameLength = this.#held < headerSize ? 0 : headerSize + bodyLength(this.#inbox)
		if (frameLength > this.#inbox.length) {
			this.#large = new Uint8Array(frameLength)
			this.#large.set(this.#inbox.subarray(0, this.#held))
			this.#filledLarge = this.#held
			this.#held = 0
		}
		return filled
	}
}

/** One connection's calls into the core, which write what it owes into the inbox. */
class CorePipe {
	connection: Pointer | null = null
	readonly #lib: Core
	readonly #inbox: Inbox
	// What the session writes while it reads: its frames wait for the read's
	// end, since a call of the core made meanwhile would write over the bytes
	// being read.
	#reading = false
	readonly #waiting: Uint8Array[] = []

	constructor(lib: Core, inbox: Inbox) {
		this.#lib = lib
		this.#inbox = inbox
	}

	/**
	 * Reads what a call of the core wrote, and on while the core fills the
	 * room, since no wake comes for what waits; then sends what was written
	 * meanwhile.
	 */
	readOn(written: number | undefined): void {
		this.#reading = true
		try {
			let filled = written === undefined || this.#inbox.read(written)
			while (filled && this.connection !== null) {
				const [bytes, at, free] = this.#inbox.into()
				const read = this.#lib.symbols.tinystore_recv(this.connection, 0, ptr(bytes, at), free)
				filled = this.#inbox.read(Number(read))
			}
		} finally {
			this.#reading = false
		}
		const next = this.#waiting.shift()
		if (next !== undefined) {
			this.send(next)
		}
	}

	send(bytes: Uint8Array): void {
		if (this.connection === null) {
			return
		}
		if (this.#reading) {
			this.#waiting.push(bytes)
			return
		}
		const [owed, at, free] = this.#inbox.into()
		const written = this.#lib.symbols.tinystore_send(
			this.connection,
			ptr(bytes),
			bytes.length,
			ptr(owed, at),
			free,
		)
		this.readOn(Number(written))
	}
}
