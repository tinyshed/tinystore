// A program that never closes its store, which exit.test.ts runs: `left-open.ts
// <scenario> <way> <where> [token] [certificate]`. It prints a line a step.

import { readFileSync } from 'node:fs'

import { connect, live, type OpenOptions, open, type Store } from '../src/index.ts'
import { closeAtExit } from '../src/runtime/exit.ts'
import { openTemp } from '../src/testing.ts'

const [scenario, way, where = '', token = '', certificate] = process.argv.slice(2)

const said = (line: string): void => void process.stdout.write(`${line}\n`)

/** A wait that holds no event loop: it ends only while the store holds it. */
const unheld = (ms: number): Promise<void> =>
	new Promise(resolve => void setTimeout(resolve, ms).unref())

const ways: Record<string, () => Promise<Store>> = {
	'the core in this process': () => opened({ embedded: true }),
	'a private child': () => opened({ private: true }),
	'a sidecar': () => opened({ idle: 1 }),
	'a remote server': () => {
		const tls = certificate === undefined ? undefined : { ca: readFileSync(certificate, 'utf8') }
		return connect(where, { token, ...(tls === undefined ? {} : { tls }) })
	},
	openTemp: async () => {
		const store = await openTemp()
		said(`dir ${store.dir}`)
		return store
	},
}

function opened(options: OpenOptions): Promise<Store> {
	return open(where, options)
}

const scenarios: Record<string, (store: Store) => Promise<void>> = {
	async opens() {},

	/** Its last write, line and count are under way or in memory at its last line. */
	async ends(store) {
		await store.config('app', [{ port: 8080 }])
		store.logger('api', { console: 'off' }).info('the last line logged')
		store.metrics.counter('visits').add(3)
		void store
			.bucket<number>('seen')
			.set('late', 2)
			.then(() => said('the call under way answered'))
	},

	/** Only the store holds the loop: through a job to come, a message to come, a lock and a config's watch. */
	async holds(store) {
		const jobs = store.queue<string>('jobs')
		const chat = store.channel<string>('chat')
		const listen = async () => {
			const subscription = await chat.subscribe(() => {
				said('the subscription took its message')
				void subscription.stop().then(lock)
			})
			await unheld(300)
			await chat.publish('hello')
		}
		const lock = () =>
			store.lock('invoices').hold('42', async () => {
				await unheld(300)
				said('the lock was held')
				await watched()
			})
		const watched = async () => {
			const config = await store.config('live', [{ rps: live(1) }])
			const stop = config.watch(({ rps }) => {
				if (rps === 2) {
					said('the watch saw its change')
					stop()
				}
			})
			void unheld(300).then(() => config.update({ rps: 2 }))
		}
		await jobs.add('one', { delay: '300ms' })
		const worker = jobs.work(async () => {
			said('the worker ran its job')
			void worker.stop().then(listen)
		})
	},

	/** What it does once its loop is empty still finds the store open. */
	async 'ends with a listener of its own'(store) {
		process.once('beforeExit', () => {
			void (async () => {
				await pause()
				await store.bucket<number>('seen').set('late', 2)
				said('the listener wrote')
			})()
		})
	},
}

/** Work of the program's own, which holds the loop by itself. */
const pause = (): Promise<void> => new Promise(resolve => setTimeout(resolve, 50))

if (scenario === 'a close that hangs') {
	const hanging = setInterval(() => {}, 1000).unref()
	const store = {
		close: () => {
			hanging.ref()
			return new Promise<void>(() => {})
		},
	}
	const link = {
		abandon: (why: Error) => {
			clearInterval(hanging)
			said(why.message)
		},
	}
	closeAtExit(store, link, 200)
} else {
	const store = await ways[way!]!()
	await scenarios[scenario!]!(store)
}
said('last line')
