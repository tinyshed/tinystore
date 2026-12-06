import { connect } from '../../sdk/js/src/index.ts'

const token = (await Bun.file(`${import.meta.dir}/client.token`).text()).trim()
const home = await connect('tcp://127.0.0.1:27071', { token })
const far = await connect('tcp://127.0.0.1:27070', { token })
const ms = (t: number) => `${(performance.now() - t).toFixed(1)} ms`
const median = (xs: number[]) => xs.sort((a, b) => a - b)[Math.floor(xs.length / 2)]

const homeDocs = await home.index<{ title: string }>('docs', { fields: { title: 1 } })
await homeDocs.set('seed', { title: 'planted in Finland' })
const farDocs = await far.index<{ title: string }>('docs', { fields: { title: 1 } })
let t = performance.now()
while ((await farDocs.search('planted')).hits.length === 0) await Bun.sleep(10)
console.log('search index reached Russia in', ms(t))
const sets: number[] = []
for (let i = 0; i < 10; i++) {
	const s = performance.now()
	await farDocs.set(`far-${i}`, { title: `indexed from Russia number ${i}` })
	sets.push(performance.now() - s)
}
console.log('far index set, median of 10:', median(sets).toFixed(1), 'ms; far finds', (await farDocs.search('Russia')).hits.length, 'hits; home finds', (await homeDocs.search('Russia')).hits.length)

const farMail = far.queue<{ to: number }>('mail')
t = performance.now()
await farMail.add({ to: 1 }, { id: 'welcome-1' })
console.log('far job add:', ms(t))
const homeMail = home.queue<{ to: number }>('mail')
console.log('home sees the job:', (await homeMail.get('welcome-1'))?.value)

const big = new Uint8Array(4_000_000).map((_, i) => i % 251)
t = performance.now()
await home.files('media').put('film.bin', big)
console.log('home put 4 MB in', ms(t))
t = performance.now()
for (;;) {
	try {
		const got = await far.files('media').get('film.bin')
		if (got !== undefined) {
			const bytes = new Uint8Array(await got.bytes())
			if (bytes.length === big.length) break
		}
	} catch {}
	await Bun.sleep(50)
}
console.log('4 MB file readable in Russia after', ms(t))
await Promise.all([home.close(), far.close()])
