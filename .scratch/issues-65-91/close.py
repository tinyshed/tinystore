"""Writes one closing comment an issue into close/<n>.md: what landed, the call, what was declined."""

import pathlib

out = pathlib.Path(__file__).parent / "close"
out.mkdir(exist_ok=True)

C = {
    65: ("43744f95, ef0e3865", """A table index's `where` takes a statement of its own database, read in the search's snapshot, with no bound of 100 values:

```ts
const mine = sql`select user_id from course_members where course_id in ${sql.list(courseIds)}`
const found = await users.search({ text: 'ива', prefix: true, where: { id: mine }, limit: 20 })
```

The statement's rows are bounded at 100,000 (`FILTER_ROWS`, in `limits`). The list form keeps its 100 values, but its cost now grows as n log n rather than n², and the message says which bound broke: `a filter of 101 values, past 100`.""", "Raising the list bound to 10,000: the statement has no such ceiling and doesn't ship the ids over the wire on every keystroke."),
    66: ("1a60d24a", """`total: true` counts what a search finds, under its `where`, whatever its page:

```ts
const found = await people.search({ text: 'иванов', where: { role: 'teacher' }, limit: 20, total: true })
found.total // { count: 340, atLeast: false }; { count: 10000, atLeast: true } once counting stops
```

Exact up to 10,000, then a lower bound that says so; never an estimate. It is asked for, like `matches`, because it costs a walk of every posting the search reads. Marked `!` because Rust's `Found` became `#[non_exhaustive]`.""", "`exact: false`: the newcomer check read `atLeast` right where `exact` read as \"off either way\"."),
    67: ("9672273f", """A table index takes a key of several columns, the primary key by default:

```ts
const tasks = db.searchIndex<Task>('tasks_search', { table: 'tasks', key: ['space_id', 'n'], fields: { title: 1 } })
// hits[0].id === '[1,1]', hits[0].value.space_id === 1
```

The refusal now names no language's syntax: `table tasks has no primary key: give the index a key, a column or columns of unique values`. The SDKs still open a handle at its first call; the guide says to call `await index.status()` once at start-up to see such a mistake then. Search's migrations gain 0003, so 0.10.0 refuses a file 0.11.0 wrote this way.""", None),
    68: ("9687392a, 9c1cd53f", """Most of this already worked: an index keeps its whole definition, and opening it again under the same name with other fields, weights or layouts changes it in place, a field added read beside and switched in. The guides now say \"never version an index's name\" where you'd look.

New in 0.11.0:
- a table index opened with another table or key is read beside while the old rows answer, then switched in;
- a table a migration dropped drops its index at the file's next start;
- an index of documents opened with other vector dimensions is still refused, but the message says what to do.

```ts
const tasks = db.searchIndex<Task>('tasks_search', { table: 'tasks_v2', key: ['space_id', 'n'], fields: { title: 2, body: 1 } })
```

Known gap: a migration that rebuilds the new table while it is read beside loses the triggers of the rows beside.""", "A fingerprint of the options: the store keeps the options themselves and knows which change needs what."),
    69: ("ee3e46f9", """A bug: over the wire, the embedded pipe included, a read inside a transaction was bound to one answer, 1 MiB, against 64 MiB outside, and its advice (\"read them outside the transaction\") was the one that loses a write. Now its rows come in parts and the SDK joins them, up to the same 64 MiB:

```ts
await db.tx(async tx => {
	const stored = await tx.all<Work>`select * from works where course = ${course}` // 7,000 rows
	// …
})
```

An SDK of 0.10.0 still gets one answer, and a refusal that says a 0.11 client reads them whole.""", "`each` inside a transaction: it would hold the file's writer for as long as it walks."),
    70: ("fb24092b", """`upsert` takes a list of rows, one statement, all or none, in every language:

```ts
await works.upsert(rows, { conflict: 'id', update: ['grade', 'status'] })
```

Go has `UpsertMany`, Rust `upsert_all`. Bun's `TypeError` without `update` is now `InvalidError`. Note: within one list, two rows with the same key are applied in order, the last one winning, as SQLite does.""", "`update` left out, and `update: 'all'`: a newcomer could not tell what such an upsert does to a stored row, so `update` stays named. `keep: [...]` (keep a value when the new one is empty): `keep` means retention elsewhere; a column set by SQL (`set: { login: sql`…` }`) may come later."),
    71: ("e916543b", """`upsert` adds a job, or brings the one there to the call where it differs, its time, attempts and steps kept, so it can be called on every request:

```ts
const changed = await polls.upsert(`group:${g}`, { group: g }, { every: '3m' }) // false when it already was so
```

A changed repeat moves a job not yet due to the new repeat's next time; one that is due stays due.""", "`ensure` and `add({ update: true })`: `upsert` is BullMQ's word and the sql engine's."),
    72: ("e07ae094", """A failed job no longer holds its id for the queue's `keep`: the next `add` of that id starts a new job in its place, its `error` showing the last failure until its first run ends. `keep` is for looking, not for holding.

Marked `!`: what `add` returns after a failure changes. For \"look now\" without a window in the id, `set` was already right: many in a row are one job, one during a run gets one run more.""", "`replace: 'failed'` on every call."),
    73: ("6fec2d0d", """`dedupe` can be a job's own, and a local calendar:

```ts
const crawl = store.queue<Crawl>('schedule-fetch', { dedupe: { calendar: 'day', timeZone: 'Europe/Moscow' } })
await crawl.add({ group: g }, { id: `crawl:${g}` }) // false until Moscow's midnight after it was done
await crawl.add({ group: g }, { id: `now:${g}`, dedupe: '10m' })
```

It counts from when the job was done, the same `Calendar` the aggregates take. jobs.db gains migration 0002.""", None),
    74: ("11a2bdb2", """A job can have a term: `ttl` counts from its last write, and `upsert` renews it; `expiresAt` is a fixed time. A job doesn't start at or after its term, and a repeat ends at it:

```ts
await polls.upsert(`group:${g}`, { group: g }, { every: '3m', ttl: '14d' }) // each sighting renews the 14 days
await reports.add(report, { id: `report:${term}`, every: '1d', expiresAt: endOfTerm })
```

A renewal is written at most once a thirtieth of the `ttl`, as kv's idle keys are.""", "`idle` and `until`: `ttl` and `expiresAt` are kv's words for exactly this. A day/night interval: two ids with a cron each and the same `ttl` do it."),
    75: ("6fec2d0d", """`keep` can be a job's own, and zero keeps a failed job not at all:

```ts
await pushes.add({ to, text }, { keep: '0s' }) // fails for good: gone at once; its watcher still sees failed and the error
```

The guide says plainly that a deleted row's bytes stay in the file's free pages until SQLite reuses them, and shows keeping a reference rather than the text.""", "`keepValue: false`: it would make every job's `value` possibly absent, a `!` change in four languages, for a case a reference in the value covers."),
    76: ("46f3e63c", """`runNow` runs a schedule once as soon as a worker is free, never beside a run under way, its later times unchanged:

```ts
await night.runNow()
if (!(await night.get())?.lastRun) await night.runNow() // the first deploy: run once if it never ran
```

Found on the way and fixed: a run missed while the program was down was lost when the same deploy changed the schedule's repeat. A missed run already ran once at start otherwise.""", "`catchUp: 'once'`: missed runs already run once; \"never ran\" is the two lines above. The name: the newcomer check read `trigger` hesitantly, and a schedule already has `runDue`."),
    77: ("5fc57eb8", """A read sees what the program's own instruments counted before it, with no `flush`: before `read`, `aggregate` or `latest`, the SDK sends its pending changes and the core writes the totals, only when an instrument the query can find changed.

```ts
calls.inc({ op: 'a' })
const { groups } = await store.metrics.aggregate({ name: 'calls', since: '1h', op: 'increase' }) // 1
```

No option: it is how a read behaves.""", "`fresh: true`, and adding pending totals to an answer without writing them (a sample no snapshot holds)."),
    78: ("85afad95, 752b3cfb", """A bug: Bun and Python dropped a query field they didn't know, so `names` on a metrics query reached the core as no condition and got a message about `Not`. Now both SDKs refuse an unknown field of a metrics or a records query by name, with the near one:

```
InvalidError: metrics query: no field `names`; did you mean `name`?
```

and the core has its own message for a query with no condition at all.""", "Accepting both `name` and `names` in both engines: more surface for symmetry alone."),
    79: ("e12e59c6, dbd75780", """`fill: true` on metrics and records aggregates gives a bucket for every span of the range retention keeps, and a calendar's bucket carries its local `date`:

```ts
const days = await store.events('api').aggregate({ names: ['call'], since: '30d', calendar: 'day', timeZone: 'Europe/Moscow', fill: true })
// [{ at, date: '2026-10-21', count: 0, … }, …]
```

A week's `date` is its Monday, a month's its first. An empty records row counts 0; an empty metrics bucket has `samples: 0` and no `value`, since an unknown `increase` is not zero — a chart writes `value ?? 0`. `fill` needs a start, and goes without `limit` in this step.""", None),
    80: ("2fd58195", """- A bug: a walk of an aggregate's pages yielded a group once per page it spanned. Now `for await` / `all()` yields each group once, whole, in every language.
- A total for a range already exists: an aggregate without `every` is one bucket per group. The guide now shows it first.
- `by` dropping a label already merges timers' series exactly, adding their bucket counts before ranking. The guide says so.""", "Several ops in one read: it changes a bucket's shape in four languages for one decode saved; deferred."),
    81: ("8a765e75", """The 2,000-label-set bound and `__overflow` already existed, but an embedded SDK never heard the core's warning. Now each SDK says an instrument's first overflow once in TinyStore's own lines, and an instrument takes its own bound:

```ts
const calls = store.metrics.counter('op_people', { keep: '90d', maxSeries: 200 })
```

`names()` already gives each name's `seriesCount` for an admin page.""", "Renaming `__overflow` to `other`: it is the store's own label."),
    82: ("5d8f5212", """A bug: a list in a records `where` was compared as one value, so it matched nothing, silently. Now a records `where` takes what metrics' does:

```ts
await events.list({ since: '1d', where: { userId: [7, 12, 31], route: { prefix: '/admin' }, env: { not: 'test' } } })
await events.list({ since: '1d', where: { tags: [['a', 'b']] } }) // the list value itself
```

`{ not }` also finds events without the key. An object that is not a condition is refused rather than matching nothing. Marked `!`: a list changed meaning.""", None),
    84: ("ffd8c509", """`largest` gives the events with the largest numbers in a field, largest first:

```ts
const slowest = await pages.largest('ms', { names: ['page-open'], since: '7d', limit: 20 })
const errors = await clientErrors.top('message', { since: '1d' }) // the event's message
```

`message` is now a key of `top`, `by` and `distinct`, falling back to a field named `message` so old answers stay the same.""", "`list({ orderBy })`: a list stays pages in time order."),
    85: ("402f2602", """A lease and a permit say how long their hold waited, as a duration:

```ts
await moodle.hold('requests', async permit => { queue.record(permit.waited); return fetch(permit.signal) })
```

The store's own metrics gain `tinystore_locks_waiting` and `tinystore_locks_held` by `lock`, and `tinystore_locks_lost_total` got the `lock` label its guide promised.""", "A hold without a key (one key, `'all'`, is the recipe, and Go and Rust would need another verb), and a breaker: the locks guide now has the recipe of a key with a `ttl`, which every process shares."),
    86: ("a131429d", """`ms` and `spelled` are exported from the package root, the same parser the store uses:

```ts
import { ms, spelled } from '@tinyshed/tinystore'
ms('60d') // 5184000000
```

Python, Go and Rust configs already give their own duration types.""", "A `duration()` setting giving milliseconds: a config duration stays its text, and `ms(setting)` is the number."),
    87: ("1a81aa8d", """`subscribers()` counts the subscriptions a publish on a branch now would reach, of every process that reaches the store:

```ts
const watched = (await live.under(courseId).subscribers()) > 0
```

Two processes that share a store reach it through its sidecar or server, so the count is already across them.""", "`presence` (first-subscriber and last-unsubscribe events): later, when something needs to act at once rather than at its next tick."),
    88: ("7d8bd821", """A store opened with `cli` lets the command line write while its program runs, through a socket or a named pipe only the same user can reach:

```ts
const store = await open('./data', { embedded: true, cli: true })
```
```sh
tinystore jobs ./data add teacher-reviews '{"teacher":4353}'
```

It runs on blocking threads the store starts and stops, no async runtime in the library; `tinystore stop` is refused, the program decides when its store closes. At most 4 connections. Off by default.""", None),
    89: ("3463a63f, b2f18f67", """A store for a test, in a directory its close removes, on a test clock that now works embedded too:

```ts
import { openTemp } from '@tinyshed/tinystore/testing'
await using store = await openTemp({ clock: new Date('2026-11-19T09:00:00Z') })
await store.clock.advance('1h')
```

Python `open_temp`, Go `tinystoretest.Open(t, …)`, Rust `testing::open_temp` behind the `testing` feature. Fixed on the way: Bun dropped the clock of `{ private, embedded }` silently; that pair is refused now. One `ingest` takes 100,000 samples and 32 MiB in one write; one series' head still holds 16,384 unpacked samples, which the guide says.""", "`ingest` splitting a big batch itself: several writes behind one call would break \"every one or none\"."),
    90: ("ea17bd50", """`with` replacing a key is the logger's contract (LOG-10), and `log.error('…', { err })` already took any thrown value. What was broken in JS: an `Error`'s `cause` was lost and an `Error` nested in an object was written `{}`. Now an Error is its stack, then `Caused by:` and each cause's, ten at most. `logger(stream)` refuses a stream that is not text.""", "`log.named()`: it would make the store own a context key and a separator, in no other SDK; the guide shows the two-line helper. `error(msg, err: unknown)`: the second argument is the fields, and a thrown object and fields cannot be told apart."),
    91: ("2603d75a", """`count()` gives the keys `all` would walk: a branch's own live keys, never expired or cleared ones:

```ts
const left = await sessions.count()
const mine = await sessions.under(userId).count()
```

The count per bucket was already in `tinystore status --names`; its help now says so.""", None),
}

for n, (commits, body, declined) in C.items():
    text = f"Built on main for 0.11.0 ({commits}).\n\n{body}\n"
    if declined:
        text += f"\nNot done: {declined}\n"
    (out / f"{n}.md").write_text(text, encoding="utf-8", newline="")
print(len(C))
