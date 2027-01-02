// A file, a walk or an upload the program left half way: the store's close
// lets go of it at once, and a call that waits long behind a connection full of
// them has the log say what holds it.

import { expect, test } from 'bun:test'
import { mkdtempSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import type { Store, TinystoreError } from '../src/index.ts'
import { longWait } from '../src/session.ts'
import { openTemp } from '../src/testing.ts'
import { caught, removed, until, ways } from './ways.ts'

const mebibyte = 1 << 20

const leaves: Record<string, (store: Store) => Promise<() => Promise<unknown>>> = {
	'a file half read': async store => {
		const files = store.files('films')
		await files.put('a.bin', new Uint8Array(8 * mebibyte))
		const reader = (await files.get('a.bin'))!.stream().getReader()
		await reader.read()
		return async () => {
			while (!(await reader.read()).done) {}
		}
	},
	'a walk half read': async store => {
		const db = await store.database('app')
		await db.exec('create table n (t text)')
		await db.exec(
			'insert into n with recursive c(x) as (select 1 union all select x + 1 from c where x < 100000) select hex(randomblob(40)) from c',
		)
		const rows = db.each`select * from n`
		await rows.next()
		return async () => {
			while (!(await rows.next()).done) {}
		}
	},
	'an upload never ended': async store => {
		const upload = await store.files('films').upload('b.bin')
		await upload.write(new Uint8Array(mebibyte))
		return () => upload.commit()
	},
}

for (const way of ways) {
	for (const [what, leave] of Object.entries(leaves)) {
		test.skipIf(!way.ready)(
			`${what} holds no close: ${way.name}`,
			async () => {
				const dir = mkdtempSync(join(tmpdir(), 'tinystore-left-'))
				const store = await way.open(dir)
				const readOn = await leave(store)
				const began = Date.now()
				await store.close()
				// a server drains what is under way for ten seconds
				expect(Date.now() - began).toBeLessThan(5_000)
				expect(((await caught(readOn())) as TinystoreError).code).toBe('closed')
				await way.leave(dir)
				await removed(dir)
			},
			30_000,
		)
	}
}

test('a call that waits long behind streams left open has the log say what holds them', async () => {
	const store = await openTemp()
	const files = store.files('films')
	await files.put('a.bin', new Uint8Array(4 * mebibyte))
	const file = (await files.get('a.bin'))!
	const said: string[] = []
	const [write, wait] = [process.stderr.write, longWait.ms]
	process.stderr.write = ((line: unknown) => said.push(String(line)) > 0) as typeof write
	longWait.ms = 100
	try {
		const readers: ReadableStreamDefaultReader<Uint8Array>[] = []
		while (said.length === 0) {
			const reader = file.stream().getReader()
			readers.push(reader)
			const first = reader.read().then(() => {})
			await Promise.race([first, until(() => said.length > 0)])
		}
		const line = said.join('')
		expect(line).toContain('every stream of the connection is in use')
		expect(line).toContain(`blobs.read ×${readers.length - 1}`)
		// one let go frees the stream that the call waits for
		await readers[0]!.cancel()
		await readers.at(-1)!.read()
		await readers[1]!.cancel()
		expect(await store.bucket('b').has('k')).toBe(false)
		expect(said).toHaveLength(1)
	} finally {
		process.stderr.write = write
		longWait.ms = wait
		await store.close()
	}
}, 30_000)
