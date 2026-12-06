// The two tests of sdk/js/test/blobs.test.ts around the hang CI saw under Node on
// Windows, through a private child, again and again in one process: a large file
// read after a replace, then a slice of a 5 MiB file. A step that does not settle
// in 30 s is named and ends the run.
//
//   node stress-slice.ts <rounds>     with TINYSTORE_BIN naming tinystore

import { mkdtempSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import { ConflictError, open } from 'file:///D:/dev/projects/tinystore/sdk/js/src/index.ts'

function pattern(n: number, seed = 7): Uint8Array<ArrayBuffer> {
	return Uint8Array.from({ length: n }, (_, i) => (i * 31 + seed) & 0xff)
}

async function step<T>(name: string, promise: Promise<T>): Promise<T> {
	let timer: ReturnType<typeof setTimeout> | undefined
	const hung = new Promise<never>((_, reject) => {
		timer = setTimeout(() => reject(new Error(`hung at ${name}`)), 30_000)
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
const store = await open(dir, process.env.STRESS_WAY === 'sidecar' ? { idle: 1 } : { private: true })
const large = pattern(3 << 20)
const film = pattern(5 << 20, 13)
const began = Date.now()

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
	if (round % 50 === 0) {
		console.log(`round ${round} ok, ${Math.round((Date.now() - began) / 1000)} s`)
	}
}
await store.close()
console.log(`all ${rounds} rounds ok in ${Math.round((Date.now() - began) / 1000)} s`)
