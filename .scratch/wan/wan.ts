import { connect } from '../../sdk/js/src/index.ts'

const token = (await Bun.file(`${import.meta.dir}/client.token`).text()).trim()
const home = await connect('tcp://127.0.0.1:27071', { token })
const far = await connect('tcp://127.0.0.1:27070', { token })
const migrations = `${import.meta.dir}/migrations`
const ms = (t: number) => `${(performance.now() - t).toFixed(1)} ms`
const median = (xs: number[]) => xs.sort((a, b) => a - b)[Math.floor(xs.length / 2)]

const homeSessions = home.bucket<string>('sessions')
const farSessions = far.bucket<string>('sessions')
let t = performance.now()
await homeSessions.set('seed', 'from Finland')
console.log('home set (client → FI):', ms(t))
t = performance.now()
while ((await farSessions.get('seed')) !== 'from Finland') await Bun.sleep(5)
console.log('the far copy sees it after', ms(t))

const reads: number[] = []
for (let i = 0; i < 20; i++) {
	const r = performance.now()
	await farSessions.get('seed')
	reads.push(performance.now() - r)
}
console.log('far get, median of 20 (client → RU, local read):', median(reads).toFixed(1), 'ms')

const writes: number[] = []
for (let i = 0; i < 20; i++) {
	const w = performance.now()
	await farSessions.set(`far-${i}`, `written in Russia ${i}`)
	writes.push(performance.now() - w)
	if ((await farSessions.get(`far-${i}`)) !== `written in Russia ${i}`) throw new Error('not read back')
}
console.log('far set, median of 20 (RU → PL → FI and back, then read back):', median(writes).toFixed(1), 'ms')
console.log('home holds far-19:', await homeSessions.get('far-19'))

const views = far.counters('views')
t = performance.now()
console.log('far counter add:', await views.add('page', 3), ms(t), '; home reads', await home.counters('views').get('page'))

const homeDb = await home.database('app', { migrations })
await homeDb.exec('insert into notes (body, at) values (?, ?)', 'from Finland', Date.now())
const farDb = await far.database('app', { migrations })
t = performance.now()
await farDb.exec('insert into notes (body, at) values (?, ?)', 'from Russia', Date.now())
console.log('far sql insert:', ms(t), '; far reads', (await farDb.all<{ body: string }>('select body from notes order by id')).map(r => r.body))
try {
	await farDb.exec('insert into notes (body, at) values (?, ?)', 'from Russia', Date.now())
} catch (err) {
	console.log('a duplicate from far:', (err as Error).name, (err as Error).message.slice(0, 90))
}
const lags: number[] = []
for (let i = 0; i < 10; i++) {
	await homeSessions.set('lag', `${i}`)
	const l = performance.now()
	while ((await farSessions.get('lag')) !== `${i}`) await Bun.sleep(2)
	lags.push(performance.now() - l)
}
console.log('home write → visible on the far copy, median of 10:', median(lags).toFixed(1), 'ms (includes the client polls)')
await Promise.all([home.close(), far.close()])
