# KV API for Bun and Node

Every public class, function and type of the KV engine in `@tinyshed/tinystore`, generated from its source. The [KV guide](../../kv/README.md) explains how to use them, and the [Python](../python/kv.md), [Go](../go/kv.md) and [Rust](../rust/kv.md) pages list the same API.

## ValueType

```ts
type ValueType = 'string' | 'bytes' | 'int' | 'bigint' | 'float' | 'bool'
```

How a bucket keeps a value that is not JSON, as the core keeps a Rust type,
so that every language reads the others' rows:

    'string'   its UTF-8 bytes
    'bytes'    the bytes
    'int'      an integer a number holds exactly
    'bigint'   an integer past what a number holds
    'float'    its eight bytes, big-endian, every bit kept
    'bool'     1 or 0

## BucketOptions

```ts
interface BucketOptions {
    /** a key expires this long after it was written, unless its write gives its own */
    ttl?: Duration | undefined
    /** a key expires this long after it was last read or written; not beside ttl */
    idle?: Duration | undefined
    /** how values are kept when they are not JSON */
    type?: ValueType | undefined
    /**
     * Keeps every value sealed with the store's encryption key, as a password or a
     * token is kept: the file holds what nobody reads without the key. The
     * store seals and opens, so this program never holds the key. A key is not
     * sealed, so a secret is a value and never a key, and a name keeps whether
     * it is encrypted.
     */
    encrypted?: boolean | undefined
}
```

## WriteOptions

```ts
interface WriteOptions {
    /** the key expires this long from now */
    ttl?: Duration | undefined
    /** the key expires at this time */
    expiresAt?: Time | undefined
    /** writes only while the key is at this version: ConflictError otherwise */
    ifVersion?: string
}
```

## Entry

```ts
interface Entry<T> {
    key: string
    value: T
    /** compared only for equality: give it back to ifVersion */
    version: string
    /** undefined for a key that never expires */
    expiresAt: Date | undefined
}
```

## CountersOptions

```ts
interface CountersOptions {
    /** a counter lasts this long from its first add */
    ttl?: Duration | undefined
    /**
     * keeps counts in memory and writes them this often, so that an add costs
     * no commit and a crash loses at most this span: attempts and hits, not money
     */
    flushEvery?: Duration | undefined
}
```

## TxBucket

```ts
class TxBucket<T> {
    readonly name: string
}
```

The calls of a bucket that a transaction takes in, from `tx.with(bucket)`; a
`Bucket` has them too. Inside `store.tx` a read answers at once, and a write
waits for the commit, which a later read of the transaction sees already.

### TxBucket.under

```ts
under(...owners: Key[]): this
```

The branch the owners name below this one: whose keys these are.

### TxBucket.get

```ts
get(key: Key): Promise<T | undefined>
```

The key's value, undefined when it holds none.

### TxBucket.entry

```ts
entry(key: Key): Promise<Entry<T> | undefined>
```

The key's value with its version and expiry, undefined when it holds none.

### TxBucket.has

```ts
has(key: Key): Promise<boolean>
```

### TxBucket.set

```ts
set(key: Key, value: T, options?: WriteOptions): Promise<void>
```

Writes the value; a key that exists keeps its expiry unless the options give one.

### TxBucket.create

```ts
create(key: Key, value: T, options?: Omit<WriteOptions, 'ifVersion'>): Promise<boolean>
```

Writes the value only where no live key is, and says whether it did.

### TxBucket.add

```ts
add(key: Key, options?: Omit<WriteOptions, 'ifVersion'>): Promise<boolean>
```

Puts the key in a bucket used as a set; false when it was there.

### TxBucket.take

```ts
take(key: Key, options?: Pick<WriteOptions, 'ifVersion'>): Promise<T | undefined>
```

Reads the value and removes the key in one commit: of two callers taking
a one-time code at once, one gets it.

### TxBucket.delete

```ts
delete(key: Key, options?: Pick<WriteOptions, 'ifVersion'>): Promise<boolean>
```

Removes the key, and says whether it was there.

### TxBucket.expire

```ts
expire(key: Key, when: Duration | Date, options?: Pick<WriteOptions, 'ifVersion'>): Promise<boolean>
```

Gives a live key a new expiry, a span from now or a time, keeping its
value; false when it holds none.

### TxBucket.clear

```ts
clear(): Promise<void>
```

Removes this branch's keys and every branch under it, at once however many.

## Bucket

```ts
class Bucket<T> extends TxBucket<T> {}
```

A bucket's values under one branch of owners, the bucket's own when there
are none: the calls a transaction takes too, and those that walk the branch.

### Bucket.under

```ts
under(...owners: Key[]): this
```

The branch the owners name below this one: whose keys these are.

### Bucket.get

```ts
get(key: Key): Promise<T | undefined>
```

The key's value, undefined when it holds none.

### Bucket.entry

```ts
entry(key: Key): Promise<Entry<T> | undefined>
```

The key's value with its version and expiry, undefined when it holds none.

### Bucket.has

```ts
has(key: Key): Promise<boolean>
```

### Bucket.set

```ts
set(key: Key, value: T, options?: WriteOptions): Promise<void>
```

Writes the value; a key that exists keeps its expiry unless the options give one.

### Bucket.create

```ts
create(key: Key, value: T, options?: Omit<WriteOptions, 'ifVersion'>): Promise<boolean>
```

Writes the value only where no live key is, and says whether it did.

### Bucket.add

```ts
add(key: Key, options?: Omit<WriteOptions, 'ifVersion'>): Promise<boolean>
```

Puts the key in a bucket used as a set; false when it was there.

### Bucket.take

```ts
take(key: Key, options?: Pick<WriteOptions, 'ifVersion'>): Promise<T | undefined>
```

Reads the value and removes the key in one commit: of two callers taking
a one-time code at once, one gets it.

### Bucket.delete

```ts
delete(key: Key, options?: Pick<WriteOptions, 'ifVersion'>): Promise<boolean>
```

Removes the key, and says whether it was there.

### Bucket.expire

```ts
expire(key: Key, when: Duration | Date, options?: Pick<WriteOptions, 'ifVersion'>): Promise<boolean>
```

Gives a live key a new expiry, a span from now or a time, keeping its
value; false when it holds none.

### Bucket.clear

```ts
clear(): Promise<void>
```

Removes this branch's keys and every branch under it, at once however many.

### Bucket.update

```ts
update(key: Key, change: (current: T | undefined) => T | undefined): Promise<T | undefined>
```

Writes what `change` makes of the key's value without losing a write
made meanwhile: it reads the key, calls `change` with its value, or
undefined where it holds none, and writes what `change` returns at the
version it read, or creates the key. When another write came first it
waits a moment, reads again and calls `change` again: `change` may run
more than once, so it must do nothing else. It throws ConflictError
only once other writes came first for 30 seconds. A change that returns undefined, or the very value it was given,
writes nothing. It returns the value written, or the one there when
nothing was. A key that is there keeps its expiry, and one it creates
takes the bucket's, as set and create do.

    await pinned.update(studentId, courses => [...(courses ?? []), 2518])

### Bucket.reseal

```ts
reseal(): Promise<number>
```

Seals again with the store's sealing key every value of this branch, and
of the branches under it, that an older key sealed, and says how many.
Once every value of the bucket is, the older key can leave the store's
options. A value sealed with a key the store does not hold stops it with
an `InvalidError` that names the key, and a reseal after the key is given
goes on.

### Bucket.count

```ts
count(): Promise<number>
```

How many keys `all` would walk now: this branch's own, not those of the
branches under it. An expired key not yet swept and a cleared one are
not counted, and an idle key is counted without being renewed. A large
branch is counted in several reads, so a key written meanwhile may or
may not be.

### Bucket.list

```ts
list(options?: {
        limit?: number | undefined
        after?: Key | undefined
    }): Promise<Page<Entry<T>>>
```

One page of this branch's own keys, in the byte order of their text: `"10"` before `"9"`.

### Bucket.all

```ts
all(options?: {
        limit?: number | undefined
    }): AsyncGenerator<Entry<T>>
```

Walks this branch's own keys a page at a time, holding nothing between
pages: a key written during the walk may or may not be met. It renews no
idle key.

## Counters

```ts
class Counters {
    readonly name: string
}
```

Numbers by key that only add up: 0 for one never added to or expired.

### Counters.under

```ts
under(...owners: Key[]): Counters
```

### Counters.add

```ts
add(key: Key, n?: number | bigint): Promise<number>
```

Adds n, 1 unless given, and gives the new count.

### Counters.get

```ts
get(key: Key): Promise<number>
```

### Counters.delete

```ts
delete(key: Key): Promise<boolean>
```

Removes the counter, and says whether it was there.

### Counters.clear

```ts
clear(): Promise<void>
```

Removes this branch's counters and every branch's under it.

## Rate

```ts
type Rate = `${number}/${Unit}` | `${number}/${number}${Unit}`
```

How many pass a span: '100/s', '5/10s', '1000/h', '300/7d', a span of one
unit leaving out its 1. The type checks it as it is written.

## RateLimitOptions

```ts
interface RateLimitOptions {
    /** how many requests a key passes a span */
    rate: Rate
    /** how many may pass at once before the rate holds the next; the rate's count when absent */
    burst?: number | undefined
}
```

## CalendarWindow

```ts
interface CalendarWindow {
    limit: number
    calendar: Calendar
    timeZone: string
}
```

A quota's window of a calendar: up to limit uses every local day, week from
Monday or month in timeZone, an IANA name, reset for every key as it ends:
`{ limit: 1000, calendar: 'day', timeZone: 'Europe/Moscow' }`.

## WindowUse

```ts
interface WindowUse {
    /** what was counted, more than limit after a charge past it */
    used: number
    limit: number
    left: number
    /** when the window resets; undefined for a span not started, which begins at a key's first use */
    resetsAt: Date | undefined
}
```

One window of a quota as a key stands in it.

## Allowance

```ts
interface Allowance<W extends string = never> {
    ok: boolean
    /** how many more would pass now */
    left: number
    /** when a refused request may try again; undefined when it passed */
    retryAt: Date | undefined
    /** a quota's windows by name; none for a rate limit */
    windows: Record<W, WindowUse>
}
```

What a rate limit or a quota answers a request.

## RateLimit

```ts
class RateLimit {
    readonly name: string
}
```

A rate of requests a key: open it with `store.rateLimit(name, { rate })`.

### RateLimit.under

```ts
under(...owners: Key[]): this
```

The limit of a branch, each key apart from the same key elsewhere.

### RateLimit.allow

```ts
allow(key: Key, options?: {
        wait?: Duration | undefined
    }): Promise<Allowance>
allow(key: Key, n: number, options?: {
        wait?: Duration | undefined
    }): Promise<Allowance>
```

Asks for n requests of key, one unless given: all pass or none. More than
the burst is InvalidError. With `wait` the call waits for its turn:

    const { ok, retryAt } = await api.allow('account-1', { wait: '10s' })

Who came first goes first, whichever process of the store it came from,
and a call that does not wait is refused while others do. One whose turn
cannot come within the wait, as when the key is paused for longer, is
answered at once with its retryAt. A withSignal around the call ends the
wait and uses nothing. Inside a transaction a wait is InvalidError. Past
512 calls of this program that wait, one more is answered without waiting.

### RateLimit.peek

```ts
peek(key: Key): Promise<Allowance<never>>
```

The answer one use would get, using nothing.

### RateLimit.reset

```ts
reset(key: Key): Promise<void>
```

Forgets what key used, and ends a rate limit's pause of it, so that its next use starts afresh.

### RateLimit.pause

```ts
pause(key: Key, options: {
        until: DurationText | Date
    }): Promise<void>
```

Lets no request of key through before until, a Date or a span from now,
whoever asks: what a service that answered 429 asked for.

    if (res.status === 429) await api.pause('account-1', { until: retryAt })

A shorter pause than the key's changes nothing, and reset ends it. It is
on disk when this resolves. A bare number is refused: a service's answer
in seconds and unix milliseconds look alike.

## Quota

```ts
class Quota<W extends string = string> {
    readonly name: string
}
```

Uses by key in named windows: open it with `store.quota(name, { daily: '100/1d' })`.

### Quota.under

```ts
under(...owners: Key[]): this
```

The limit of a branch, each key apart from the same key elsewhere.

### Quota.allow

```ts
allow(key: Key, n?: number): Promise<Allowance<W>>
```

Asks for n uses of key, one unless given: all pass or none, in every
window of a quota. More than a rate limit's burst, or than a window's
limit, is InvalidError.

    const { ok, retryAt } = await api.allow(user.id)

### Quota.peek

```ts
peek(key: Key): Promise<Allowance<W>>
```

The answer one use would get, using nothing.

### Quota.reset

```ts
reset(key: Key): Promise<void>
```

Forgets what key used, and ends a rate limit's pause of it, so that its next use starts afresh.

### Quota.charge

```ts
charge(key: Key, n: number): Promise<Allowance<W>>
```

Counts n uses in key's every window, past their limits too: a cost known
once the work is done. The answer is how key stands after it, its ok
whether one use more would pass.

    if (!(await tokens.peek('team-1')).ok) return tooMany()
    await tokens.charge('team-1', used)

### Quota.refund

```ts
refund(key: Key, options?: {
        of?: Allowance<W> | undefined
    }): Promise<void>
refund(key: Key, n: number, options?: {
        of?: Allowance<W> | undefined
    }): Promise<void>
```

Gives n uses back, one unless given, and never below none. With `of`,
what the allow or the charge answered, they go to the windows they were
counted in, and a window that reset since is left alone; without it, to
every window of key as it is now.

    const held = await tokens.allow('team-1', 400)
    await tokens.refund('team-1', 400 - used, { of: held })

## OnceOptions

```ts
interface OnceOptions {
    /** how long an answer is kept: a day when absent */
    keep?: Duration | undefined
    /**
     * how long an answer is answered without making a new one, shorter than
     * keep: past it, the kept answer is answered at once and one new one is
     * made in the background
     */
    fresh?: Duration | undefined
    /**
     * Keeps every answer sealed with the store's encryption key, as an
     * encrypted bucket keeps its values: the file holds what nobody reads
     * without the key. A name keeps whether it is encrypted.
     */
    encrypted?: boolean | undefined
}
```

## OnceRunOptions

```ts
interface OnceRunOptions {
    /**
     * What the answer is made from, a request's body: the store keeps a digest
     * of its JSON beside the answer. The key run with another input is
     * ConflictError, while its answer is kept and while the first still runs.
     * The order of an object's keys does not matter.
     */
    input?: unknown
}
```

## Fetched

```ts
interface Fetched<T> {
    value: T
    age: DurationText
    stale: boolean
}
```

An answer with how old it is: stale once older than the `fresh` its answers opened with.

## TxOnce

```ts
class TxOnce<T> {}
```

The calls of answers that a transaction of their database takes in, from
`tx.with(answers)`: an answer commits with the rows its function writes
through the same `tx`, or neither does. A `Once` has them too.

### TxOnce.under

```ts
under(...owners: Key[]): this
```

The answers of a branch, each key apart from the same key elsewhere.

### TxOnce.run

```ts
run(key: Key, fn: () => T | Promise<T>): Promise<T>
run(key: Key, options: OnceRunOptions, fn: () => T | Promise<T>): Promise<T>
```

The answer kept for key, or fn's, which is kept. A run of a key that
another runs, here or in another process, waits for it and gets its
answer; a throw of fn keeps nothing and is thrown, so the next run runs
fn again. A connection lost after fn returned and before its answer was
kept is OutcomeUnknownError.

    const receipt = await charges.run(requestId, () => pay.charge(order, requestId))
    const receipt = await charges.run(requestId, { input: order }, () => pay.charge(order, requestId))

Inside a transaction, through `tx.with(answers)`, its commit keeps the
answer with everything else it writes, and a throw of fn rolls it back
unless it is caught. Another transaction that runs the key waits for the
writer, as any does; a run of the key under way outside one is
ConflictError, since it may need the writer this transaction holds.

    const id = await db.tx(tx => tx.with(orders).run(key, { input: body }, () => insert(tx, body)))

### TxOnce.get

```ts
get(key: Key): Promise<T | undefined>
```

The answer kept for key, undefined when none is.

### TxOnce.delete

```ts
delete(key: Key): Promise<boolean>
```

Forgets the answer kept for key, so that its next run runs fn again; says whether there was one.

## Once

```ts
class Once<T> extends TxOnce<T> {
    readonly name: string
}
```

Answers kept once a key: open them with `store.once(name)`, or `db.once(name)` in a database's file.

### Once.under

```ts
under(...owners: Key[]): this
```

The answers of a branch, each key apart from the same key elsewhere.

### Once.run

```ts
run(key: Key, fn: () => T | Promise<T>): Promise<T>
run(key: Key, options: OnceRunOptions, fn: () => T | Promise<T>): Promise<T>
```

The answer kept for key, or fn's, which is kept. A run of a key that
another runs, here or in another process, waits for it and gets its
answer; a throw of fn keeps nothing and is thrown, so the next run runs
fn again. A connection lost after fn returned and before its answer was
kept is OutcomeUnknownError.

    const receipt = await charges.run(requestId, () => pay.charge(order, requestId))
    const receipt = await charges.run(requestId, { input: order }, () => pay.charge(order, requestId))

Inside a transaction, through `tx.with(answers)`, its commit keeps the
answer with everything else it writes, and a throw of fn rolls it back
unless it is caught. Another transaction that runs the key waits for the
writer, as any does; a run of the key under way outside one is
ConflictError, since it may need the writer this transaction holds.

    const id = await db.tx(tx => tx.with(orders).run(key, { input: body }, () => insert(tx, body)))

### Once.get

```ts
get(key: Key): Promise<T | undefined>
```

The answer kept for key, undefined when none is.

### Once.delete

```ts
delete(key: Key): Promise<boolean>
```

Forgets the answer kept for key, so that its next run runs fn again; says whether there was one.

### Once.fetch

```ts
fetch(key: Key, fn: () => T | Promise<T>): Promise<Fetched<T>>
fetch(key: Key, options: OnceRunOptions, fn: () => T | Promise<T>): Promise<Fetched<T>>
```

run's answer with how old it is. Opened with `fresh`, a kept answer older
than it comes back at once, stale, and fn may make the next one in the
background: its answer replaces the kept one, and its throw, which no
caller sees, keeps it until `keep` ends.

    const { value, age, stale } = await books.fetch(userId, () => cabinet.book(userId))

### Once.clear

```ts
clear(): Promise<void>
```

Forgets every answer of this branch and of the branches under it, in one
commit. A run under way meanwhile keeps its answer once it ends.

### Once.reseal

```ts
reseal(): Promise<number>
```

Seals again with the store's sealing key every answer of this branch,
and of the branches under it, that an older key sealed, and says how
many, as an encrypted bucket's `reseal` does; answers opened without
`encrypted` are an `InvalidError`.

## Tx

```ts
class Tx {}
```

The calls of a transaction, each through `tx.with(handle)`.

### Tx.with

```ts
with<T>(bucket: Bucket<T>): TxBucket<T>
with(counters: Counters): TxCounters
with<T>(queue: Queue<T>): StoreTxQueue<T>
with<T>(channel: Channel<T>): TxChannel<T>
```

## TxCounters

```ts
class TxCounters {}
```

Counters inside a transaction: an add commits with its writes.

### TxCounters.under

```ts
under(...owners: Key[]): TxCounters
```

### TxCounters.add

```ts
add(key: Key, n?: number | bigint): Promise<void>
```

Adds n, 1 unless given, with the commit; the count is known once it has.

<!-- Generated by `bun run reference` in web/ from sdk/js/src/kv.ts, sdk/js/src/limits.ts, sdk/js/src/once.ts, sdk/js/src/tx.ts. Edit the doc comments there, not this file. -->
