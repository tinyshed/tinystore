import { mkdtempSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { open, type Store } from '../../sdk/js/src/index.ts'

const library = 'D:/dev/projects/tinystore/target/debug/tinystore_ffi.dll'
const port = 20000 + Math.floor(Math.random() * 20000)
const node = (serve: string | undefined, from: string[]) =>
	open(mkdtempSync(join(tmpdir(), 'tinystore-node-')), { embedded: true, library, node: { serve, from } })
const home = await node(`127.0.0.1:${port}`, [])
await home.bucket<string>('sessions').set('seed', 'x')
const between = await node(`127.0.0.1:${port + 1}`, [`127.0.0.1:${port}`])
const far = await node(undefined, [`127.0.0.1:${port + 1}`])
console.log(await far.bucket<string>('sessions').get('seed'))
for (const [name, store] of [['far', far], ['between', between], ['home', home]] as [string, Store][]) {
	const t = performance.now()
	await store.close()
	console.log(name, 'closed in', (performance.now() - t).toFixed(0), 'ms')
}
