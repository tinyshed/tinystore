import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { open, type Store } from '../../sdk/js/src/index.ts'

const library = 'D:/dev/projects/tinystore/target/debug/tinystore_ffi.dll'
const port = 20000 + Math.floor(Math.random() * 20000)
const dirs: string[] = []
const node = (serve: string | undefined, from: string[]) => {
	const dir = mkdtempSync(join(tmpdir(), 'tinystore-node-'))
	dirs.push(dir)
	return open(dir, { embedded: true, library, node: { serve, from } })
}
const home = await node(`127.0.0.1:${port}`, [])
await home.bucket<string>('sessions').set('seed', 'x')
const between = await node(`127.0.0.1:${port + 1}`, [`127.0.0.1:${port}`])
const far = await node(undefined, [`127.0.0.1:${port + 1}`])
const sessions = far.bucket<string>('sessions')
console.log(await sessions.get('seed'))
await sessions.set('far', 'y')
console.log(await far.counters('views').add('page', 2), await home.counters('views').get('page'))
for (const [name, store] of [['far', far], ['between', between], ['home', home]] as [string, Store][]) {
	const t = performance.now()
	await store.close()
	console.log(name, 'closed in', (performance.now() - t).toFixed(0), 'ms')
}
for (const dir of dirs) {
	try { rmSync(dir, { recursive: true }); console.log('removed', dir) } catch (err) { console.log('remove failed', dir, (err as Error).message) }
}
