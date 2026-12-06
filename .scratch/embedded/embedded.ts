import { open } from '../../sdk/js/src/index.ts'

const library = 'D:/dev/projects/tinystore/target/debug/tinystore_ffi.dll'
const at = (name: string) => `${import.meta.dir}/${name}`
const migrations = at('migrations')
const home = await open(at('home'))
await home.bucket<string>('sessions').set('seed', 'from the home process')
const homeDb = await home.database('app', { migrations })
await homeDb.exec('insert into notes (body) values (?)', 'seeded at home')

const first = await open(at('r1'), { embedded: true, library, node: { from: ['127.0.0.1:7454'], serve: '127.0.0.1:7455' } })
const others = await Promise.all(
	['r2', 'r3'].map(dir => open(at(dir), { embedded: true, library, node: { from: ['127.0.0.1:7455'] } })),
)
for (const [i, replica] of [first, ...others].entries()) {
	console.log(`replica ${i + 1} reads:`, await replica.bucket<string>('sessions').get('seed'))
}
const last = others[1]
let t = performance.now()
await last.bucket<string>('sessions').set('from r3', 'an embedded copy of a copy wrote this')
console.log('r3 set in', (performance.now() - t).toFixed(1), 'ms; r3 reads it:', await last.bucket<string>('sessions').get('from r3'))
console.log('home reads it:', await home.bucket<string>('sessions').get('from r3'))
const db = await last.database('app', { migrations })
t = performance.now()
await db.exec('insert into notes (body) values (?)', 'from r3')
console.log('r3 sql in', (performance.now() - t).toFixed(1), 'ms; r3 reads', await db.all('select body from notes order by id'))
await home.bucket<string>('sessions').set('late', 'written after')
t = performance.now()
while ((await others[0].bucket<string>('sessions').get('late')) == null) await Bun.sleep(2)
console.log('a home write reached r2 in', (performance.now() - t).toFixed(1), 'ms')
await Promise.all([home.close(), first.close(), ...others.map(o => o.close())])
