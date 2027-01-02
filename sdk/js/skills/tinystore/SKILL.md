---
name: tinystore
description: Use when writing, changing or fixing code that imports @tinyshed/tinystore in Bun or Node - SQL databases, key-value, jobs, files, search, logs and metrics in one directory - or when a TinyStore error or a slow or lost write needs an explanation. Says which call does what, and the mistakes to avoid.
---

# TinyStore in Bun and Node

One directory holds everything a program keeps. The API changes between minor
releases until `1.0`, so trust the installed package over memory: every call
with its comment is in `node_modules/@tinyshed/tinystore/dist/*.d.ts`, an
engine a file (`sql.d.ts`, `jobs.d.ts`, `kv.d.ts`, `blobs.d.ts`).

## A whole program

```ts
import { open } from '@tinyshed/tinystore'

interface Order {
	id: number
	item: string
}

await using store = await open('./data') // once a process; several processes may open one directory
const db = await store.database('app', {
	migrations: { '0001_orders.sql': 'create table orders (id integer primary key, item text not null)' },
})
const emails = db.queue<{ order: number }>('emails') // from db, so that it commits with db's rows

await db.tx(async tx => {
	const order = await tx.one<Order>`insert into orders (item) values (${'book'}) returning *`
	await tx.with(emails).add({ order: order!.id }) // both are saved, or neither
})

const send = async ({ order }: { order: number }) => {
	const row = await db.one<Order>`select * from orders where id = ${order}`
	console.log('sent', row?.item)
}
await emails.runDue(send) // a script or a test: runs what is due, then goes on
// a server: const worker = emails.work(send), and await worker.stop() at its end
```

## Three rules

1. **Inside `db.tx`, every call goes through `tx`, and every call is
   awaited**: `tx.exec`, `tx.one`, `tx.table(name)`, and `tx.with(handle)` for
   a bucket, a queue, files or a log. Nothing slow belongs there: fetch first,
   then open the transaction.
2. **What must commit together is opened from the same place.** `db.queue`,
   `db.bucket`, `db.files` and `db.once` live in the database's file and join
   `db.tx`. Those of `store` have files of their own and join `store.tx`.
3. **Open handles once**, where the program starts, and share them. Names are
   fixed words; what varies, such as a user's id, is a key or a branch:
   `store.bucket('drafts').under(userId)`.

## Which call

| To                                               | Write                                                                                                                                                                                                        |
|--------------------------------------------------|--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| read rows, one row, one value                    | `` db.all<T>`…` ``, `` db.one<T>`…` ``, `` db.scalar<number>`…` ``                                                                                                                                           |
| write, or several writes in one commit           | `` db.exec`…` ``, `` db.batch([sql`…`, queue.adding(job)]) ``                                                                                                                                                |
| a page of any list                               | `const { items, next } = await x.list({ limit: 50, after })`                                                                                                                                                 |
| follow a query's answer                          | `` db.live<T>`…`.changes({ key: 'id' }) ``, a loop that waits for the next change                                                                                                                            |
| write only if what was read still holds          | `await tx.expectSame(live, tag)`, the tag from `await live.read()`                                                                                                                                           |
| take an action back later                        | `const undo = await tx.undoable('1h')` first in the transaction, then `db.undo(undo)`                                                                                                                        |
| an append-only list a key, numbered              | `const log = db.log<T>('edits')`: `log.append(key, v, { ifSeq })`, `log.list(key)`, `log.tail(key)`                                                                                                          |
| a copy of another system's list                  | `const mirror = db.mirror<T>(table, { key: 'id', gone: 'gone_at' })`: `mirror.diff(scope, rows)`, `mirror.replace(scope, rows)`                                                                              |
| rows that only some may see                      | `db.table<T, Viewer>(name, { visible })`, then `.for(viewer)`                                                                                                                                                |
| do a thing once for a key                        | `store.once(name).run(key, { input }, fn)`; another input is a `ConflictError`                                                                                                                               |
| make a file once, and again when its source does | `files.getOrCreate(path, () => ({ data }), { input })`                                                                                                                                                       |
| claim a key that must be first                   | `await bucket.create(key, value)`, `false` when it is taken                                                                                                                                                  |
| count, limit, spend a budget                     | `store.counters(name)`, `store.rateLimit(name, { rate: '10/m', burst })`, `store.quota(name, { daily: '100/1d' })`                                                                                           |
| a job's answer                                   | `return run.done(result)`, then `(await queue.get(id))?.result`, kept `keepDone`, an hour by default                                                                                                         |
| hear of a job that failed for good               | `store.queue(name, { attempts: 5, failedTo: otherQueue })`                                                                                                                                                   |
| wait for a person's answer inside a job          | `await run.waitFor<T>('approval', { timeout: '7d' })`, answered by `queue.answer(id, 'approval', value)`                                                                                                     |
| find by words, or by a vector                    | `store.index<T>(name, { fields: { title: 2, body: 1 } })`, `await index.set(id, doc)`, `index.search('red pears')`; a word found nowhere as written is read in its other English forms: `pear` finds `pears` |
| a test's store, with a clock that moves          | `openTemp()` and `recordCalls(store, work)` from `@tinyshed/tinystore/testing`                                                                                                                               |

## Mistakes

| Wrong                                          | Right                                                                                                  |
|------------------------------------------------|--------------------------------------------------------------------------------------------------------|
| editing a migration that ran                   | the next one, `'0002_what_it_does.sql'`; an applied one is never edited                                |
| `` db.exec`…` `` inside `db.tx`                | `` tx.exec`…` ``                                                                                       |
| `tx.exec(…)` without `await`                   | `await` it; the transaction refuses to commit otherwise                                                |
| reading, then `bucket.set`                     | `bucket.update(key, v => change(v))`, or `set` with `{ ifVersion }`                                    |
| counting or sending inside `update`'s function | it runs again when another write came first: compute and return there, act on what `update` answers    |
| `setTimeout` or cron for later work            | `queue.add(job, { delay: '10m' })`, `store.schedule(name, { cron: '0 3 * * *', timeZone: 'UTC' }, fn)` |
| a loop of `await bucket.set`, 10,000 keys      | the loop inside `store.tx`, one commit                                                                 |
| `ttl: 60000`                                   | `{ ttl: '1m' }`; a time is text with its unit, a `Date` is a moment                                    |
| a row's text joined into SQL                   | `${value}` in the template is bound; `sql.list(ids)` for `in (…)`                                      |

## When it fails

Every error has a class (`ConflictError`, `LimitError`, `NotFoundError`,
`InvalidError`), a `message` that names what failed, and for a mistake in the
code a `reason` and a `fix`. Do what `fix` says; do not catch the error and go
on. A `ConflictError` means that somebody was first: read again and decide
again. Turn off neither durability nor a table's `visible` rule to make an
error go away.

To see what a store holds: `bunx @tinyshed/tinystore status ./data`, and `bunx
@tinyshed/tinystore sql ./data app "select …"`; `npx` under Node.

The guides, for what this page leaves out: <https://tinyshed.org/tinystore/docs>.
What each release renamed: <https://tinyshed.org/tinystore/docs/releases>.
