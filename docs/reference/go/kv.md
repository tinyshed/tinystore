# KV API for Go

Every public type, function and constant of the KV engine in `tinyshed.org/tinystore/kv`, generated from its source. The [KV guide](../../kv/README.md) explains how to use them, and the [Bun and Node](../bun/kv.md), [Python](../python/kv.md) and [Rust](../rust/kv.md) pages list the same API.

## After

```go
func After(key string) after
```

After starts a page after a key: the page before's Next.

## Burst

```go
func Burst(n int) burst
```

Burst is how many requests a rate limit lets through at once.

## Encrypted

```go
func Encrypted() encrypted
```

Encrypted keeps every value of the bucket, or every answer of a once, sealed with the store's encryption key; a name keeps whether it is.

## ExpiresAt

```go
func ExpiresAt(t time.Time) expiresAt
```

ExpiresAt is when a key a write gives expires, as a time.

## FlushEvery

```go
func FlushEvery(d time.Duration) flushEvery
```

FlushEvery keeps counts in memory and writes them that often, so that an add costs no commit and a crash loses at most that span.

## Fresh

```go
func Fresh(d time.Duration) fresh
```

Fresh is how long an answer is answered without making a new one, shorter than Keep: past it, the kept answer is answered at once and one new one is made in the background.

## Idle

```go
func Idle(d time.Duration) idle
```

Idle is how long a key lives from its last read or write: a session gone unused. A bucket has a TTL or an Idle, not both.

## IfVersion

```go
func IfVersion(v Version) ifVersion
```

IfVersion writes only while the key is at this version, an entry's Version: tinystore.ErrConflict otherwise.

## Input

```go
func Input(value any) input
```

Input is what a run's answer is made from, a request's body: the store keeps a digest of its JSON beside the answer. The key run with another input is tinystore.ErrConflict, while its answer is kept and while the first still runs. The order of a map's keys does not matter, and a \[]byte is the list of its numbers.

	id, err := orders.Run(ctx, key, place, kv.Input(body))

## Keep

```go
func Keep(d time.Duration) keep
```

Keep is how long an answer is kept: a day unless given.

## Limit

```go
func Limit(n int) limit
```

Limit is how many keys a page holds: 1000, and 10,000 at most.

## Of

```go
func Of(answer Allowance) of
```

Of has a Refund give the uses back to the windows they were counted in, as the Allow or the Charge that counted them answered.

## Rate

```go
func Rate(n int, per time.Duration) rate
```

Rate is a rate limit's smooth rate: n requests a per, kv.Rate(100, time.Second).

## TTL

```go
func TTL(d time.Duration) ttl
```

TTL is how long a key lives from its last write: a bucket's or counters' for every key, or one write's own.

## Uses

```go
func Uses(n int64) uses
```

Uses is how many requests or uses a call asks for, or gives back, in place of one: tokens.Allow(ctx, "team-1", kv.Uses(400)).

## Wait

```go
func Wait(d time.Duration) wait
```

Wait is how long a rate limit's Allow waits for its turn; not at all unless given.

## Window

```go
func Window(name string, n int, per time.Duration) windowOption
```

Window is a quota's window: n uses a per, counted from a key's first use, kv.Window("daily", 100, 24\*time.Hour).

## WindowCalendar

```go
func WindowCalendar(name string, n int, c tinystore.Calendar, timeZone string) windowOption
```

WindowCalendar is a quota's window of n uses every local day, week or month in a time zone, an IANA name, reset for every key as it ends: kv.WindowCalendar("daily", 1000, tinystore.Day, "Europe/Moscow").

## AllowOption

```go
type AllowOption interface {
	// contains filtered or unexported methods
}
```

AllowOption is what a rate limit is asked besides the key: Uses and Wait.

## Allowance

```go
type Allowance struct {
	OK bool
	// Left is how many more would pass now.
	Left uint64
	// RetryAt is when a refused request may try again; the zero time when it passed.
	RetryAt time.Time
	// Windows are a quota's windows by name; none for a rate limit.
	Windows map[string]WindowUse
}
```

Allowance is what a rate limit or a quota answers a request.

## Bucket

```go
type Bucket[T any] struct{ TxBucket[T] }
```

Bucket is a bucket's values under one branch of owners, the bucket's own when there are none. It reads and writes by TxBucket's calls.

### OpenBucket

```go
func OpenBucket[T any](home tinystore.Home, name string, opts ...BucketOption) (*Bucket[T], error)
```

OpenBucket opens a bucket of values of type T by key, on a store or on a database whose file then keeps it. It opens at its first call; its error is a name or an option it refuses.

	sessions, err := kv.OpenBucket[Session](store, "sessions", kv.Idle(30*24*time.Hour))
	codes, err := kv.OpenBucket[int64](store, "login-codes", kv.TTL(15*time.Minute))
	seen, err := kv.OpenBucket[struct{}](store, "stripe-events", kv.TTL(7*24*time.Hour))

A string, \[]byte, integer, float or bool is kept as itself, struct{} as keys alone, and any other type as JSON.

### Bucket.Add

```go
func (b *Bucket[T]) Add(ctx context.Context, key string, opts ...CreateOption) (bool, error)
```

Add puts the key in a bucket used as a set, a bucket of struct{}; false when it was there.

### Bucket.All

```go
func (b *Bucket[T]) All(ctx context.Context, opts ...ListOption) iter.Seq2[Entry[T], error]
```

All walks this branch's own keys a page at a time, holding nothing between pages. A key written during the walk may or may not be met; it renews no idle key.

### Bucket.Clear

```go
func (b *Bucket[T]) Clear(ctx context.Context) error
```

Clear removes this branch's keys and every branch under it, at once however many.

### Bucket.Count

```go
func (b *Bucket[T]) Count(ctx context.Context) (int64, error)
```

Count is how many keys All would walk now: this branch's own, not those of the branches under it. An expired key not yet swept and a cleared one are not counted, and an idle key is counted without being renewed. A large branch is counted in several reads, so a key written meanwhile may or may not be.

### Bucket.Create

```go
func (b *Bucket[T]) Create(ctx context.Context, key string, value T, opts ...CreateOption) (bool, error)
```

Create writes the value only where no live key is, and says whether it did.

### Bucket.Delete

```go
func (b *Bucket[T]) Delete(ctx context.Context, key string, opts ...CheckOption) (bool, error)
```

Delete removes the key, and says whether it was there.

### Bucket.Entry

```go
func (b *Bucket[T]) Entry(ctx context.Context, key string) (Entry[T], bool, error)
```

Entry is the key's value with its version and expiry, and whether it holds one.

### Bucket.Expire

```go
func (b *Bucket[T]) Expire(ctx context.Context, key string, d time.Duration, opts ...CheckOption) error
```

Expire gives a live key a new expiry, d from now, keeping its value.

### Bucket.ExpireAt

```go
func (b *Bucket[T]) ExpireAt(ctx context.Context, key string, at time.Time, opts ...CheckOption) error
```

ExpireAt gives a live key a new expiry at a time, keeping its value.

### Bucket.Get

```go
func (b *Bucket[T]) Get(ctx context.Context, key string) (T, bool, error)
```

Get is the key's value, and whether it holds one.

### Bucket.Has

```go
func (b *Bucket[T]) Has(ctx context.Context, key string) (bool, error)
```

Has says whether the key holds a value.

### Bucket.In

```go
func (b *Bucket[T]) In(tx tinystore.InTx) *TxBucket[T]
```

In is the bucket inside a transaction: the store's, whose writes commit together when its function returns, or a database's, whose writes commit with its rows.

### Bucket.List

```go
func (b *Bucket[T]) List(ctx context.Context, opts ...ListOption) (tinystore.Page[Entry[T]], error)
```

List is one page of this branch's own keys, in the byte order of their text: "10" before "9". Inside a database's transaction it sees what the transaction wrote, and inside the store's it does not.

### Bucket.Name

```go
func (b *Bucket[T]) Name() string
```

Name is the bucket's name.

### Bucket.Reseal

```go
func (b *Bucket[T]) Reseal(ctx context.Context) (uint64, error)
```

Reseal seals again with the store's sealing key every value of this branch, and of the branches under it, that an older key sealed, and says how many. Once every value of the bucket is, the older key can leave the store's options. A value sealed with a key the store does not hold stops it with an Invalid error that names the key, and a reseal after the key is given goes on.

### Bucket.Set

```go
func (b *Bucket[T]) Set(ctx context.Context, key string, value T, opts ...SetOption) error
```

Set writes the value; a key that exists keeps its expiry unless the call gives one.

### Bucket.Take

```go
func (b *Bucket[T]) Take(ctx context.Context, key string, opts ...CheckOption) (T, bool, error)
```

Take reads the value and removes the key in one commit: of two callers taking a code at once, one gets it.

### Bucket.Under

```go
func (b *Bucket[T]) Under(owners ...any) *Bucket[T]
```

Under is the branch the owners name below this one: whose keys these are.

### Bucket.Update

```go
func (b *Bucket[T]) Update(ctx context.Context, key string, change func(current T, found bool) (T, bool)) (T, bool, error)
```

Update writes what change makes of the key's value without losing a write made meanwhile: it reads the key, calls change with its value and whether it holds one, and writes what change returns at the version it read, or creates the key. When another write came first it waits a moment, reads again and calls change again: change may run more than once, so it must do nothing else. It fails with a Conflict only once other writes came first for 30 seconds, and ctx ends its wait. A change that returns false writes nothing. Update returns the value written, or the one there when nothing was, and whether there is one. A key that is there keeps its expiry, and one it creates takes the bucket's, as Set and Create do.

	pinned, _, err := courses.Update(ctx, studentID, func(pinned []int, found bool) ([]int, bool) {
		return append(pinned, 2518), true
	})

A store's transaction refuses it, since the transaction runs its function again when a key it read changed: read with Get and write with Set there.

## BucketOption

```go
type BucketOption interface {
	// contains filtered or unexported methods
}
```

BucketOption is how a bucket opens.

## CheckOption

```go
type CheckOption interface {
	// contains filtered or unexported methods
}
```

CheckOption is the version a Take, a Delete or an Expire needs the key at.

## Counters

```go
type Counters struct{ TxCounters }
```

Counters are numbers by key that only add up: 0 for one never added to, or expired. They add by TxCounters' Add.

### OpenCounters

```go
func OpenCounters(home tinystore.Home, name string, opts ...CountersOption) (*Counters, error)
```

OpenCounters opens counters by key on the store.

	attempts, err := kv.OpenCounters(store, "login-attempts", kv.TTL(15*time.Minute))

### Counters.Add

```go
func (c *Counters) Add(ctx context.Context, key string, n int64) (int64, error)
```

Add adds n and gives the new count; inside a transaction the count is known once it committed, and Add gives 0.

### Counters.Clear

```go
func (c *Counters) Clear(ctx context.Context) error
```

Clear removes this branch's counters and every branch's under it.

### Counters.Delete

```go
func (c *Counters) Delete(ctx context.Context, key string) (bool, error)
```

Delete removes the counter, and says whether it was there.

### Counters.Get

```go
func (c *Counters) Get(ctx context.Context, key string) (int64, error)
```

Get is the key's count.

### Counters.In

```go
func (c *Counters) In(tx tinystore.InTx) *TxCounters
```

In is the counters inside the store's transaction: an add commits with its writes.

### Counters.Under

```go
func (c *Counters) Under(owners ...any) *Counters
```

Under is the counters of a branch, each key apart from the same key elsewhere.

## CountersOption

```go
type CountersOption interface {
	// contains filtered or unexported methods
}
```

CountersOption is how counters open.

## CreateOption

```go
type CreateOption interface {
	// contains filtered or unexported methods
}
```

CreateOption is what a Create or an Add gives besides its value: an expiry.

## Entry

```go
type Entry[T any] struct {
	Key     string
	Value   T
	Version Version
	// ExpiresAt is the zero time for a key that never expires.
	ExpiresAt time.Time
}
```

Entry is a key's value with its version and expiry.

## Fetched

```go
type Fetched[T any] struct {
	Value T
	Age   time.Duration
	Stale bool
}
```

Fetched is an answer with how old it is: Stale once it is older than the Fresh its answers opened with.

## ListOption

```go
type ListOption interface {
	// contains filtered or unexported methods
}
```

ListOption is how a page of keys reads.

## Once

```go
type Once[T any] struct {
	TxOnce[T]
	// contains filtered or unexported fields
}
```

Once runs a function once a key and keeps its answer: a request sent twice is answered as the first was rather than done twice. The core lets one run of a key go at a time, every client of the store included: it answers the kept answer, or hands the run to this client and keeps what it sends back. Opened with Fresh, a kept answer older than it is answered at once, and the core may hand this client the build of the next one, which runs in the background.

### OpenOnce

```go
func OpenOnce[T any](home tinystore.Home, name string, opts ...OnceOption) (*Once[T], error)
```

OpenOnce opens answers of type T kept once a key, a day unless Keep says: in the store's kv.db, or in a database's file, where In takes them into its transaction.

	charges, err := kv.OpenOnce[Receipt](store, "charges", kv.Keep(24*time.Hour))
	books, err := kv.OpenOnce[GradeBook](store, "cabinet-books", kv.Fresh(10*time.Minute), kv.Keep(12*time.Hour))
	grades, err := kv.OpenOnce[GradeBook](store, "grade-books", kv.Encrypted())
	orders, err := kv.OpenOnce[int64](db, "orders") // commits with db's rows, by In

### Once.Clear

```go
func (o *Once[T]) Clear(ctx context.Context) error
```

Clear forgets every answer of this branch and of the branches under it, in one commit. A run under way meanwhile keeps its answer once it ends.

### Once.Delete

```go
func (o *Once[T]) Delete(ctx context.Context, key string) (bool, error)
```

Delete forgets the answer kept for key, so that its next run runs fn again, and says whether there was one.

### Once.Fetch

```go
func (o *Once[T]) Fetch(ctx context.Context, key string, fn func(ctx context.Context) (T, error), opts ...RunOption) (Fetched[T], error)
```

Fetch is Run's answer with how old it is. Opened with Fresh, a kept answer older than it comes back at once, Stale, and fn may make the next one in the background, on a context that the caller's cancel does not reach: its answer replaces the kept one, and its error, which no caller sees, keeps it until Keep ends.

	book, err := books.Fetch(ctx, userID, func(ctx context.Context) (GradeBook, error) { return cabinet.Book(ctx, userID) })

### Once.Get

```go
func (o *Once[T]) Get(ctx context.Context, key string) (T, bool, error)
```

Get is the answer kept for key, and whether one is; a transaction sees what it kept itself.

### Once.In

```go
func (o *Once[T]) In(tx tinystore.InTx) *TxOnce[T]
```

In is the answers inside a transaction of the database that keeps them: an answer commits with the rows its function writes through the same tx, or neither does.

	err = db.Tx(ctx, func(tx *sqldb.Tx) error {
		id, err := orders.In(tx).Run(ctx, key, func(ctx context.Context) (int64, error) {
			return sqldb.Scalar[int64](ctx, tx, "insert into orders (item) values (?) returning id", body.Item)
		}, kv.Input(body))
		return err
	})

### Once.Reseal

```go
func (o *Once[T]) Reseal(ctx context.Context) (uint64, error)
```

Reseal seals again with the store's sealing key every answer of this branch, and of the branches under it, that an older key sealed, and says how many, as an encrypted bucket's Reseal does; answers opened without Encrypted are an Invalid error.

### Once.Run

```go
func (o *Once[T]) Run(ctx context.Context, key string, fn func(ctx context.Context) (T, error), opts ...RunOption) (T, error)
```

Run is the answer kept for key, or fn's, which is kept. A run of a key that another runs, here or in another process, waits for it and gets its answer; an error of fn keeps nothing and is Run's, so the next run runs fn again. A connection lost after fn returned and before its answer was kept is OutcomeUnknown. Input has a key run with another input fail.

### Once.Under

```go
func (o *Once[T]) Under(owners ...any) *Once[T]
```

Under is the answers of a branch, each key apart from the same key elsewhere.

## OnceOption

```go
type OnceOption interface {
	// contains filtered or unexported methods
}
```

OnceOption is how answers kept once a key open.

## Quota

```go
type Quota struct {
	// contains filtered or unexported fields
}
```

Quota counts uses by key in named windows that reset, all of them or none in one durable write.

### OpenQuota

```go
func OpenQuota(home tinystore.Home, name string, opts ...QuotaOption) (*Quota, error)
```

OpenQuota opens a quota of windows, each counted from a key's first use: kv.OpenQuota(store, "ai", kv.Window("daily", 100, 24\*time.Hour)); or in a local day, week or month, as kv.WindowCalendar gives one.

### Quota.Allow

```go
func (q *Quota) Allow(ctx context.Context, key string, n ...uses) (Allowance, error)
```

Allow counts one use of key, or the Uses given, in every window or in none. More than a window's limit is Invalid.

### Quota.Charge

```go
func (q *Quota) Charge(ctx context.Context, key string, n int64) (Allowance, error)
```

Charge counts n uses in key's every window, past their limits too: a cost known once the work is done. The answer is how key stands after it, its OK whether one use more would pass.

### Quota.Peek

```go
func (l *Quota) Peek(ctx context.Context, key string) (Allowance, error)
```

Peek is how key stands, in every window of a quota, using nothing: its OK is whether one request would pass.

### Quota.Refund

```go
func (q *Quota) Refund(ctx context.Context, key string, opts ...RefundOption) error
```

Refund gives one use back, or the Uses given, and never below none. Given Of, what the Allow or the Charge answered, they go to the windows they were counted in, and a window that reset since is left alone; without it, to every window of key as it is now.

	held, err := tokens.Allow(ctx, "team-1", kv.Uses(400))
	err = tokens.Refund(ctx, "team-1", kv.Uses(400-used), kv.Of(held))

### Quota.Reset

```go
func (l *Quota) Reset(ctx context.Context, key string) error
```

Reset forgets key, so that its next request starts afresh: a rate limit's pause ends, and a quota's uses go in every window.

### Quota.Under

```go
func (q *Quota) Under(owners ...any) *Quota
```

Under is the quota of a branch, each key apart from the same key elsewhere.

## QuotaOption

```go
type QuotaOption interface {
	// contains filtered or unexported methods
}
```

QuotaOption is how a quota opens.

## RateLimit

```go
type RateLimit struct {
	// contains filtered or unexported fields
}
```

RateLimit is a smooth rate of requests a key, the generic cell rate algorithm with its times in the core's memory.

### OpenRateLimit

```go
func OpenRateLimit(home tinystore.Home, name string, opts ...RateLimitOption) (*RateLimit, error)
```

OpenRateLimit opens a rate limit: kv.OpenRateLimit(store, "api", kv.Rate(100, time.Second), kv.Burst(20)).

### RateLimit.Allow

```go
func (r *RateLimit) Allow(ctx context.Context, key string, opts ...AllowOption) (Allowance, error)
```

Allow asks for one request of key, or for the Uses given: all pass or none. More than the burst is Invalid. With Wait the call waits for its turn:

	turn, err := api.Allow(ctx, "account-1", kv.Wait(10*time.Second))

Who came first goes first, whichever process of the store it came from, and a call that does not wait is refused while others do. One whose turn cannot come within the wait, as when the key is paused for longer, is answered at once with its RetryAt. The end of ctx ends the wait and uses nothing. Past 512 calls of this program that wait, one more is answered without waiting. A wait inside Store.Tx keeps the transaction's writer meanwhile: ask before it.

### RateLimit.Pause

```go
func (r *RateLimit) Pause(ctx context.Context, key string, until time.Time) error
```

Pause lets no request of key through before until, whoever asks: what a service that answered 429 asked for. A shorter pause than the key's changes nothing, and Reset ends it. It is on disk when this returns.

### RateLimit.Peek

```go
func (l *RateLimit) Peek(ctx context.Context, key string) (Allowance, error)
```

Peek is how key stands, in every window of a quota, using nothing: its OK is whether one request would pass.

### RateLimit.Reset

```go
func (l *RateLimit) Reset(ctx context.Context, key string) error
```

Reset forgets key, so that its next request starts afresh: a rate limit's pause ends, and a quota's uses go in every window.

### RateLimit.Under

```go
func (r *RateLimit) Under(owners ...any) *RateLimit
```

Under is the rate limit of a branch, each key apart from the same key elsewhere.

## RateLimitOption

```go
type RateLimitOption interface {
	// contains filtered or unexported methods
}
```

RateLimitOption is how a rate limit opens.

## RefundOption

```go
type RefundOption interface {
	// contains filtered or unexported methods
}
```

RefundOption is what a quota is given back besides the key: Uses and Of.

## RunOption

```go
type RunOption interface {
	// contains filtered or unexported methods
}
```

RunOption is what a once's Run or Fetch gives besides its function.

## SetOption

```go
type SetOption interface {
	// contains filtered or unexported methods
}
```

SetOption is what a Set gives besides its value: an expiry, or the version the key must still be at.

## TxBucket

```go
type TxBucket[T any] struct {
	// contains filtered or unexported fields
}
```

TxBucket is what a bucket can do inside a transaction too, from In, where its calls go through the transaction. Every Bucket has them.

### TxBucket.Add

```go
func (b *TxBucket[T]) Add(ctx context.Context, key string, opts ...CreateOption) (bool, error)
```

Add puts the key in a bucket used as a set, a bucket of struct{}; false when it was there.

### TxBucket.All

```go
func (b *TxBucket[T]) All(ctx context.Context, opts ...ListOption) iter.Seq2[Entry[T], error]
```

All walks this branch's own keys a page at a time, holding nothing between pages. A key written during the walk may or may not be met; it renews no idle key.

### TxBucket.Clear

```go
func (b *TxBucket[T]) Clear(ctx context.Context) error
```

Clear removes this branch's keys and every branch under it, at once however many.

### TxBucket.Create

```go
func (b *TxBucket[T]) Create(ctx context.Context, key string, value T, opts ...CreateOption) (bool, error)
```

Create writes the value only where no live key is, and says whether it did.

### TxBucket.Delete

```go
func (b *TxBucket[T]) Delete(ctx context.Context, key string, opts ...CheckOption) (bool, error)
```

Delete removes the key, and says whether it was there.

### TxBucket.Entry

```go
func (b *TxBucket[T]) Entry(ctx context.Context, key string) (Entry[T], bool, error)
```

Entry is the key's value with its version and expiry, and whether it holds one.

### TxBucket.Expire

```go
func (b *TxBucket[T]) Expire(ctx context.Context, key string, d time.Duration, opts ...CheckOption) error
```

Expire gives a live key a new expiry, d from now, keeping its value.

### TxBucket.ExpireAt

```go
func (b *TxBucket[T]) ExpireAt(ctx context.Context, key string, at time.Time, opts ...CheckOption) error
```

ExpireAt gives a live key a new expiry at a time, keeping its value.

### TxBucket.Get

```go
func (b *TxBucket[T]) Get(ctx context.Context, key string) (T, bool, error)
```

Get is the key's value, and whether it holds one.

### TxBucket.Has

```go
func (b *TxBucket[T]) Has(ctx context.Context, key string) (bool, error)
```

Has says whether the key holds a value.

### TxBucket.List

```go
func (b *TxBucket[T]) List(ctx context.Context, opts ...ListOption) (tinystore.Page[Entry[T]], error)
```

List is one page of this branch's own keys, in the byte order of their text: "10" before "9". Inside a database's transaction it sees what the transaction wrote, and inside the store's it does not.

### TxBucket.Name

```go
func (b *TxBucket[T]) Name() string
```

Name is the bucket's name.

### TxBucket.Set

```go
func (b *TxBucket[T]) Set(ctx context.Context, key string, value T, opts ...SetOption) error
```

Set writes the value; a key that exists keeps its expiry unless the call gives one.

### TxBucket.Take

```go
func (b *TxBucket[T]) Take(ctx context.Context, key string, opts ...CheckOption) (T, bool, error)
```

Take reads the value and removes the key in one commit: of two callers taking a code at once, one gets it.

### TxBucket.Under

```go
func (b *TxBucket[T]) Under(owners ...any) *TxBucket[T]
```

Under is the branch the owners name below this one: whose keys these are.

### TxBucket.Update

```go
func (b *TxBucket[T]) Update(ctx context.Context, key string, change func(current T, found bool) (T, bool)) (T, bool, error)
```

Update writes what change makes of the key's value without losing a write made meanwhile: it reads the key, calls change with its value and whether it holds one, and writes what change returns at the version it read, or creates the key. When another write came first it waits a moment, reads again and calls change again: change may run more than once, so it must do nothing else. It fails with a Conflict only once other writes came first for 30 seconds, and ctx ends its wait. A change that returns false writes nothing. Update returns the value written, or the one there when nothing was, and whether there is one. A key that is there keeps its expiry, and one it creates takes the bucket's, as Set and Create do.

	pinned, _, err := courses.Update(ctx, studentID, func(pinned []int, found bool) ([]int, bool) {
		return append(pinned, 2518), true
	})

A store's transaction refuses it, since the transaction runs its function again when a key it read changed: read with Get and write with Set there.

## TxCounters

```go
type TxCounters struct {
	// contains filtered or unexported fields
}
```

TxCounters is what counters can do inside the store's transaction too, from In. Counters have it.

### TxCounters.Add

```go
func (c *TxCounters) Add(ctx context.Context, key string, n int64) (int64, error)
```

Add adds n and gives the new count; inside a transaction the count is known once it committed, and Add gives 0.

### TxCounters.Under

```go
func (c *TxCounters) Under(owners ...any) *TxCounters
```

Under is the counters of a branch, each key apart from the same key elsewhere.

## TxOnce

```go
type TxOnce[T any] struct {
	// contains filtered or unexported fields
}
```

TxOnce is what once's answers can do inside a transaction of their database too, from In. Every Once has its Get and its Delete, and a Run of its own.

### TxOnce.Delete

```go
func (o *TxOnce[T]) Delete(ctx context.Context, key string) (bool, error)
```

Delete forgets the answer kept for key, so that its next run runs fn again, and says whether there was one.

### TxOnce.Get

```go
func (o *TxOnce[T]) Get(ctx context.Context, key string) (T, bool, error)
```

Get is the answer kept for key, and whether one is; a transaction sees what it kept itself.

### TxOnce.Run

```go
func (o *TxOnce[T]) Run(ctx context.Context, key string, fn func(ctx context.Context) (T, error), opts ...RunOption) (T, error)
```

Run is the answer kept for key, or fn's, which the transaction's commit keeps with everything else it writes. Another transaction that runs the key waits for the writer, as any does, and then gets the kept answer. A run of the key under way outside a transaction is tinystore.ErrConflict, since it may need the writer this transaction holds. An error of fn keeps nothing.

### TxOnce.Under

```go
func (o *TxOnce[T]) Under(owners ...any) *TxOnce[T]
```

Under is the answers of a branch, each key apart from the same key elsewhere.

## Version

```go
type Version []byte
```

Version is what a key was when it was read: compared only for equality, given back to IfVersion.

## WindowUse

```go
type WindowUse struct {
	// Used is what was counted, more than Limit after a Charge past it.
	Used, Limit, Left uint64
	// ResetsAt is when the window resets; the zero time for a span not
	// started, which begins at a key's first use.
	ResetsAt time.Time
}
```

WindowUse is one window of a quota as a key stands in it.

<!-- Generated by `bun run reference` in web/ from sdk/go/kv/. Edit the doc comments there, not this file. -->
