// stress-slice.ts with a tap on the private child's pipes: every frame that
// leaves on its stdin and arrives on its stdout is parsed here, beside the SDK,
// and when a step hangs the last frames each way are printed, with how much of
// an unfinished frame has come.
//
//   node stress-tap.ts <rounds>     with TINYSTORE_BIN naming tinystore

import cp from 'node:child_process'
import { mkdtempSync } from 'node:fs'
import { syncBuiltinESMExports } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const kinds = ['?', 'HELLO', 'WELCOME', 'REQUEST', 'RESPONSE', 'DATA', 'CANCEL', 'CREDIT', 'PING', 'PONG', 'GOAWAY']

/** Parses the frames of one direction and keeps the last of them. */
class Tap {
	readonly name: string
	total = 0
	chunks = 0
	lastChunkAt = 0
	lastChunkSize = 0
	frames: string[] = []
	#header = new Uint8Array(12)
	#headerFilled = 0
	#bodyLeft = 0
	#current = ''
	constructor(name: string) {
		this.name = name
	}
	take(chunk: Uint8Array): void {
		this.total += chunk.length
		this.chunks++
		this.lastChunkAt = Date.now()
		this.lastChunkSize = chunk.length
		let at = 0
		while (at < chunk.length) {
			if (this.#bodyLeft > 0) {
				const taken = Math.min(this.#bodyLeft, chunk.length - at)
				this.#bodyLeft -= taken
				at += taken
				if (this.#bodyLeft === 0) {
					this.#done()
				}
				continue
			}
			const taken = Math.min(12 - this.#headerFilled, chunk.length - at)
			this.#header.set(chunk.subarray(at, at + taken), this.#headerFilled)
			this.#headerFilled += taken
			at += taken
			if (this.#headerFilled === 12) {
				const h = this.#header
				const length = (h[0]! | (h[1]! << 8) | (h[2]! << 16) | (h[3]! << 24)) >>> 0
				const stream = (h[8]! | (h[9]! << 8) | (h[10]! << 16) | (h[11]! << 24)) >>> 0
				const method = h[6]! | (h[7]! << 8)
				this.#current = `${kinds[h[4]!] ?? h[4]} flags=${h[5]} method=0x${method.toString(16)} stream=${stream} length=${length}`
				this.#headerFilled = 0
				this.#bodyLeft = length
				if (length === 0) {
					this.#done()
				}
			}
		}
	}
	#done(): void {
		this.frames.push(`${new Date().toISOString().slice(11, 23)} ${this.#current}`)
		if (this.frames.length > 14) {
			this.frames.shift()
		}
		this.#current = ''
	}
	report(): string {
		const unfinished =
			this.#bodyLeft > 0
				? `an unfinished frame: ${this.#current}, ${this.#bodyLeft} bytes of its body still to come`
				: this.#headerFilled > 0
					? `an unfinished header: ${this.#headerFilled} of 12 bytes`
					: 'no unfinished frame'
		const ago = this.lastChunkAt === 0 ? 'never' : `${Date.now() - this.lastChunkAt} ms ago, ${this.lastChunkSize} bytes`
		return [
			`${this.name}: ${this.total} bytes in ${this.chunks} chunks, the last ${ago}; ${unfinished}`,
			...this.frames.map(frame => `    ${frame}`),
		].join('\n')
	}
}

interface Tapped {
	proc: cp.ChildProcess
	to: Tap
	from: Tap
	stderr: string
	exit: string
}
const children: Tapped[] = []
const stamp = () => new Date().toISOString().slice(11, 23)

const spawn = cp.spawn
// biome-ignore lint/suspicious/noExplicitAny: a tap over spawn's every overload
;(cp as any).spawn = (...args: any[]) => {
	// biome-ignore lint/suspicious/noExplicitAny: as above
	const proc = (spawn as any)(...args) as cp.ChildProcess
	if (Array.isArray(args[1]) && args[1].includes('serve') && proc.stdout !== null && proc.stdin !== null) {
		const tapped: Tapped = {
			proc,
			to: new Tap(`to child ${proc.pid} (stdin)`),
			from: new Tap(`from child ${proc.pid} (stdout)`),
			stderr: '',
			exit: 'running',
		}
		children.push(tapped)
		const toChild = tapped.to
		const fromChild = tapped.from
		proc.once('exit', (code, signal) => {
			tapped.exit = `exited at ${stamp()} with code ${code === null ? code : `${code} (0x${(code >>> 0).toString(16)})`}, signal ${signal}`
		})
		proc.stderr?.on('data', (text: Uint8Array) => {
			tapped.stderr = (tapped.stderr + Buffer.from(text).toString('utf8')).slice(-2000)
		})
		const on = proc.stdout.on.bind(proc.stdout)
		// biome-ignore lint/suspicious/noExplicitAny: the listener's own type
		proc.stdout.on = ((event: string, listener: (...a: any[]) => void) => {
			if (event !== 'data') {
				return on(event, listener)
			}
			return on(event, (data: Uint8Array) => {
				fromChild.take(data)
				listener(data)
			})
		}) as typeof proc.stdout.on
		const write = proc.stdin.write.bind(proc.stdin)
		// biome-ignore lint/suspicious/noExplicitAny: write's every overload
		proc.stdin.write = ((bytes: Uint8Array, ...rest: any[]) => {
			toChild.take(bytes)
			return write(bytes, ...rest)
		}) as typeof proc.stdin.write
	}
	return proc
}
syncBuiltinESMExports()

const { ConflictError, open } = await import('file:///D:/dev/projects/tinystore/sdk/js/src/index.ts')

function pattern(n: number, seed = 7): Uint8Array<ArrayBuffer> {
	return Uint8Array.from({ length: n }, (_, i) => (i * 31 + seed) & 0xff)
}

class Hung extends Error {}

async function step<T>(name: string, promise: Promise<T>, patience = 15_000): Promise<T> {
	let timer: ReturnType<typeof setTimeout> | undefined
	const hung = new Promise<never>((_, reject) => {
		timer = setTimeout(() => reject(new Hung(`hung at ${name}`)), patience)
	})
	try {
		return await Promise.race([promise, hung])
	} finally {
		clearTimeout(timer)
	}
}

const caught = (promise: Promise<unknown>) =>
	promise.then(
		() => undefined,
		(err: unknown) => err,
	)

const rounds = Number(process.argv[2] ?? 200)
const dir = mkdtempSync(join(tmpdir(), 'tinystore-stress-'))
const store = await open(dir, { private: true })
const large = pattern(3 << 20)
const film = pattern(5 << 20, 13)
const began = Date.now()

try {
	for (let round = 1; round <= rounds; round++) {
		const at = (name: string) => `${name}, round ${round}`
		const kept = store.files('kept-bytes')
		await step(at('put large'), kept.put('large.bin', large))
		const file = (await step(at('get large'), kept.get('large.bin')))!
		await step(at('bytes'), file.bytes())
		await step(at('bytes again'), file.bytes())
		await step(at('replace'), kept.put('large.bin', pattern(5)))
		const conflict = await step(at('bytes after the replace'), caught(file.bytes()))
		if (!(conflict instanceof ConflictError)) {
			throw new Error(`${at('bytes after the replace')}: ${String(conflict)}`)
		}
		await step(at('delete'), kept.delete('large.bin'))
		await step(at('slice after the delete'), caught(file.slice(0, 10).bytes()))

		const videos = store.files('videos')
		await step(at('put film'), videos.put('film.mp4', film))
		const got = (await step(at('get film'), videos.get('film.mp4')))!
		const part = await step(at('slice of the film'), got.slice(1_000_000, 4_000_000).bytes())
		if (part.length !== 3_000_000) {
			throw new Error(`${at('slice of the film')}: ${part.length} bytes`)
		}
		await step(at('slice of the tail'), got.slice(-500).bytes())
	}
	console.log(`all ${rounds} rounds ok in ${Math.round((Date.now() - began) / 1000)} s`)
	await store.close()
} catch (err) {
	if (!(err instanceof Hung)) {
		throw err
	}
	console.log(`${err.message}, after ${Math.round((Date.now() - began) / 1000)} s`)
	const report = () => {
		for (const tapped of children) {
			const { proc } = tapped
			console.log(`--- child ${proc.pid}: ${tapped.exit}; stdout flowing=${proc.stdout?.readableFlowing} buffered=${proc.stdout?.readableLength}, stdin queued=${proc.stdin?.writableLength}`)
			console.log(tapped.to.report())
			console.log(tapped.from.report())
			if (tapped.stderr !== '') {
				console.log(`stderr: ${tapped.stderr.trimEnd()}`)
			}
		}
	}
	report()
	const hung = children.at(-1)!
	if (process.env.STRESS_THREADS === '1') {
		// each thread of the child and what it waits for, as Windows says it
		const threads = cp.spawnSync('powershell.exe', [
			'-NoProfile',
			'-Command',
			`(Get-Process -Id ${hung.proc.pid}).Threads | ForEach-Object { "$($_.Id) $($_.ThreadState) $($_.WaitReason)" }`,
		])
		console.log(`threads of child ${hung.proc.pid}:
${threads.stdout.toString().trimEnd()}`)
	}
	console.log(`${stamp()} a small put after the hang…`)
	// is the connection alive, as CI's later tests said it was?
	const again = await caught(step('a small put after the hang', store.files('after').put('note.txt', 'alive'), 5_000))
	console.log(`${stamp()} a small put after the hang: ${again === undefined ? 'answered' : String(again)}`)
	await new Promise(done => setTimeout(done, 500))
	report()
	process.exit(1)
}
