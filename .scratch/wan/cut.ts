import { connect } from '../../sdk/js/src/index.ts'

const token = (await Bun.file(`${import.meta.dir}/client.token`).text()).trim()
const home = await connect('tcp://127.0.0.1:27071', { token })
const far = await connect('tcp://127.0.0.1:27070', { token })
const phase = process.argv[2]
const homeSessions = home.bucket<string>('sessions')
const farSessions = far.bucket<string>('sessions')
if (phase === 'during') {
	for (let i = 0; i < 100; i++) await homeSessions.set(`cut-${i}`, `while the middle is down ${i}`)
	console.log('home wrote 100 keys; far reads cut-99:', await farSessions.get('cut-99'), '(stale, as it should be)')
	try {
		const t = performance.now()
		await farSessions.set('far-during', 'x')
		console.log('a far write while cut answered?', performance.now() - t)
	} catch (err) {
		console.log('a far write while cut:', (err as Error).name, (err as Error).message.slice(0, 100))
	}
} else {
	const t = performance.now()
	while ((await farSessions.get('cut-99')) == null) await Bun.sleep(20)
	console.log('after the middle came back, far reads cut-99 in', (performance.now() - t).toFixed(0), 'ms:', await farSessions.get('cut-99'))
}
await Promise.all([home.close(), far.close()])
