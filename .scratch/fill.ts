// Fills a store through its running server, as a program would: kv values,
// log lines, an SQL database, a job and a search index.
import { open } from '../sdk/js/src/index.ts'

const dir = process.argv[2]
const store = await open(dir)
const sessions = store.bucket<{ user: number; seen: string }>('sessions')
await sessions.set('42', { user: 42, seen: '2026-10-18' })
await sessions.set('43', { user: 43, seen: '2026-10-17' })
const names = store.bucket<string>('names')
await names.set('ada', 'Ada Lovelace')
const counts = store.bucket<number>('counts')
await counts.set('visits', 1200)
const log = store.logger('api', { console: 'off' })
log.info('signed in', { user: 42 })
log.warn('slow request', { requestId: '7f3a', ms: 1200 })
log.error('payment failed', { orderId: 981, reason: 'card declined' })
const db = await store.database('app', {
	migrations: { '0001_users.sql': 'create table users (id integer primary key, email text not null, score real)' },
})
await db.exec("insert into users (email, score) values ('ada@example.com', 9.5), ('alan@example.com', null)")
const emails = store.queue<{ to: string }>('emails')
await emails.add({ to: 'ada@example.com' })
const posts = store.index<{ title: string }>('posts', { fields: { title: 1 } })
await posts.set('a', { title: 'hello world' })
await log.flush?.()
await new Promise(resolve => setTimeout(resolve, 1500))
await store.close()
console.log('filled')
