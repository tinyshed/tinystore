import { open } from '../../sdk/js/src/index.ts'

const [a, b, c] = await Promise.all(['a', 'b', 'c'].map(dir => open(`${import.meta.dir}/${dir}`)))
const home = a.bucket<string>('sessions')
await home.set('seed', 'written at the home')
const db = await a.database('app', { migrations: `${import.meta.dir}/migrations` })
await db.exec('insert into notes (body) values (?)', 'from the home')

const far = c.bucket<string>('sessions')
console.log('far reads the home:', await far.get('seed'))
let started = performance.now()
await far.set('far', 'written two links away')
console.log('far set in', (performance.now() - started).toFixed(1), 'ms; reads it back:', await far.get('far'))
console.log('the home holds it:', await home.get('far'))
const views = c.counters('views')
console.log('far counts:', await views.add('page', 5), 'home sees', await a.counters('views').get('page'))
const farDb = await c.database('app', { migrations: `${import.meta.dir}/migrations` })
started = performance.now()
await farDb.exec('insert into notes (body) values (?)', 'from far')
console.log('far exec in', (performance.now() - started).toFixed(1), 'ms; far reads', await farDb.all('select body from notes order by id'))
console.log('home reads', await db.all('select body from notes order by id'))
try {
	await farDb.exec('insert into notes (body) values (?)', 'from far')
} catch (err) {
	console.log('a duplicate from far:', (err as Error).message)
}
await Promise.all([a.close(), b.close(), c.close()])
