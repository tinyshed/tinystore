# KV API for Python

Every public class, function and type of the KV engine in `tinystore`, generated from its source. The [KV guide](../../kv/README.md) explains how to use them, and the [Bun and Node](../bun/kv.md), [Go](../go/kv.md) and [Rust](../rust/kv.md) pages list the same API.

## IfVersion

```python
class IfVersion(TypedDict):
    if_version: NotRequired[Version]
```

Writes only while the key is at this version: ConflictError otherwise.

It takes a version and never None, so that an absent key never writes
without its check.

## Entry

```python
@dataclass(frozen=True, slots=True)
class Entry[T]:
    key: str
    value: T
    version: Version  # compared only for equality: give it back to if_version
    expires_at: datetime | None  # None for a key that never expires
```

A key's value with its version and expiry.

## TxBucket

```python
@noted
class TxBucket[T]:
    name: str
```

A bucket's calls that a transaction takes too, from ``tx.with_(bucket)`` in ``store.tx``.

There a read answers at once, the transaction's own writes over what the
store held, and a write waits for its commit.

### TxBucket.under

```python
def under(*owners: Key) -> Self: ...
```

The branch the owners name below this one, whose keys are apart from the same keys elsewhere.

### TxBucket.get

```python
async def get(key: Key) -> T | None: ...
```

The key's value, None when it holds none.

### TxBucket.entry

```python
async def entry(key: Key) -> Entry[T] | None: ...
```

The key's value with its version and expiry, None when it holds none.

### TxBucket.has

```python
async def has(key: Key) -> bool: ...
```

### TxBucket.set

```python
async def set(
    key: Key,
    value: T,
    *,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    **check: Unpack[IfVersion],
) -> None: ...
```

Writes the value; a key that exists keeps its expiry unless the call gives one.

### TxBucket.create

```python
async def create(
    key: Key,
    value: T,
    *,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
) -> bool: ...
```

Writes the value only where no live key is, and says whether it did.

### TxBucket.add

```python
async def add(
    key: Key,
    *,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
) -> bool: ...
```

Puts the key in a bucket used as a set; False when it was there.

### TxBucket.take

```python
async def take(key: Key, **check: Unpack[IfVersion]) -> T | None: ...
```

Reads the value and removes the key in one commit: of two callers taking a code at once, one gets it.

### TxBucket.delete

```python
async def delete(key: Key, **check: Unpack[IfVersion]) -> bool: ...
```

Removes the key, and says whether it was there.

### TxBucket.expire

```python
async def expire(
    key: Key,
    when: Duration | datetime,
    **check: Unpack[IfVersion],
) -> bool: ...
```

Gives a live key a new expiry, a span from now or a time, keeping its value; False when it holds none.

### TxBucket.clear

```python
async def clear() -> None: ...
```

Removes this branch's keys and every branch under it, at once however many.

## Bucket

```python
@noted
class Bucket[T](TxBucket[T]):
    ...
```

A bucket's values under one branch of owners, the bucket's own when there are none.

Buckets come from ``store.bucket``, ``db.bucket`` and their ``under``;
inside a database's transaction, from ``tx.with_(bucket)``, whose calls go
through the transaction.

### Bucket.under

```python
def under(*owners: Key) -> Self: ...
```

The branch the owners name below this one, whose keys are apart from the same keys elsewhere.

### Bucket.get

```python
async def get(key: Key) -> T | None: ...
```

The key's value, None when it holds none.

### Bucket.entry

```python
async def entry(key: Key) -> Entry[T] | None: ...
```

The key's value with its version and expiry, None when it holds none.

### Bucket.has

```python
async def has(key: Key) -> bool: ...
```

### Bucket.set

```python
async def set(
    key: Key,
    value: T,
    *,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
    **check: Unpack[IfVersion],
) -> None: ...
```

Writes the value; a key that exists keeps its expiry unless the call gives one.

### Bucket.create

```python
async def create(
    key: Key,
    value: T,
    *,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
) -> bool: ...
```

Writes the value only where no live key is, and says whether it did.

### Bucket.add

```python
async def add(
    key: Key,
    *,
    ttl: Duration | None = None,
    expires_at: datetime | None = None,
) -> bool: ...
```

Puts the key in a bucket used as a set; False when it was there.

### Bucket.take

```python
async def take(key: Key, **check: Unpack[IfVersion]) -> T | None: ...
```

Reads the value and removes the key in one commit: of two callers taking a code at once, one gets it.

### Bucket.delete

```python
async def delete(key: Key, **check: Unpack[IfVersion]) -> bool: ...
```

Removes the key, and says whether it was there.

### Bucket.expire

```python
async def expire(
    key: Key,
    when: Duration | datetime,
    **check: Unpack[IfVersion],
) -> bool: ...
```

Gives a live key a new expiry, a span from now or a time, keeping its value; False when it holds none.

### Bucket.clear

```python
async def clear() -> None: ...
```

Removes this branch's keys and every branch under it, at once however many.

### Bucket.update

```python
async def update(
    key: Key,
    change: Callable[[T | None], Awaitable[T | None] | T | None],
) -> T | None: ...
```

Writes what change makes of the key's value without losing a write made meanwhile.

It reads the key, calls change with its value, or None where it holds
none, and writes what change returns at the version it read, or
creates the key. When another write came first it waits a moment,
reads again and calls change again: change may run more than once, so
it must do nothing else. It raises ConflictError only once other
writes came first for 30 seconds. It may be async. A change that
returns None, or the very value it was given, writes nothing. It
returns the value written, or the one there when nothing was. A key
that is there keeps its expiry, and one it creates takes the bucket's,
as set and create do:

    await pinned.update(student_id, lambda courses: [*(courses or []), 2518])

### Bucket.reseal

```python
async def reseal() -> int: ...
```

Seals again with the store's sealing key what an older key sealed, and says how many.

Every value of this branch, and of the branches under it, that an older
key sealed: once every value of the bucket is, the older key can leave
the store's options. A value sealed with a key the store does not hold
stops it with an InvalidError that names the key, and a reseal after
the key is given goes on.

### Bucket.count

```python
async def count() -> int: ...
```

How many keys ``all`` would walk now: this branch's own, not those of the branches under it.

An expired key not yet swept and a cleared one are not counted, and an
idle key is counted without being renewed. A large branch is counted in
several reads, so a key written meanwhile may or may not be.

### Bucket.list

```python
async def list(
    *,
    limit: int | None = None,
    after: Key | None = None,
) -> Page[Entry[T]]: ...
```

One page of this branch's own keys, in the byte order of their text: "10" before "9".

### Bucket.all

```python
async def all(*, limit: int | None = None) -> AsyncIterator[Entry[T]]: ...
```

Walks this branch's own keys a page at a time, holding nothing between pages.

A key written during the walk may or may not be met. It renews no idle key.

## Counters

```python
class Counters:
    name: str
```

Numbers by key that only add up: 0 for one never added to, or expired. They come from ``store.counters``.

### Counters.under

```python
def under(*owners: Key) -> Self: ...
```

The branch the owners name below this one, whose keys are apart from the same keys elsewhere.

### Counters.add

```python
async def add(key: Key, n: int = 1) -> int: ...
```

Adds n, 1 unless given, and gives the new count.

### Counters.get

```python
async def get(key: Key) -> int: ...
```

### Counters.delete

```python
async def delete(key: Key) -> bool: ...
```

Removes the counter, and says whether it was there.

### Counters.clear

```python
async def clear() -> None: ...
```

Removes this branch's counters and every branch's under it.

## CalendarWindow

```python
@dataclass(frozen=True, slots=True)
class CalendarWindow:
    limit: int
    calendar: Calendar
    time_zone: str
```

A quota's window of a local day, week from Monday or month, reset for every key as it ends.

``daily=tinystore.CalendarWindow(1000, calendar="day", time_zone="Europe/Moscow")``;
a rate, ``daily="1000/1d"``, counts from each key's first use instead.

## WindowUse

```python
@dataclass(frozen=True, slots=True)
class WindowUse:
    used: int  # what was counted, more than limit after a charge past it
    limit: int
    left: int
    resets_at: datetime | None  # when the window resets; None for a span not started, which begins at a key's first use
```

One window of a quota as a key stands in it.

## Allowance

```python
@dataclass(frozen=True, slots=True)
class Allowance:
    ok: bool
    left: int  # how many more would pass now
    retry_at: datetime | None  # when a refused request may try again; None when it passed
    windows: dict[str, WindowUse] = field(default_factory=dict[str, WindowUse])  # a quota's windows by name; none for a rate limit
```

What a rate limit or a quota answers a request.

## RateLimit

```python
class RateLimit:
    name: str
```

A rate of requests a key: open it with ``store.rate_limit(name, rate=...)``.

### RateLimit.under

```python
def under(*owners: Key) -> Self: ...
```

The branch the owners name below this one, whose keys are apart from the same keys elsewhere.

### RateLimit.allow

```python
async def allow(key: Key, n: int = 1, *, wait: Duration | None = None) -> Allowance: ...
```

Asks for n requests of key, one unless given: all pass or none.

More than the burst is InvalidError. With ``wait`` the call waits for
its turn:

    turn = await api.allow("account-1", wait="10s")  # turn.ok, turn.retry_at

Who came first goes first, whichever process of the store it came from,
and a call that does not wait is refused while others do. One whose
turn cannot come within the wait, as when the key is paused for longer,
is answered at once with its ``retry_at``. A task cancelled while it
waits uses nothing. Inside a transaction a wait is InvalidError. Past
512 calls of this program that wait, one more is answered without
waiting.

### RateLimit.peek

```python
async def peek(key: Key) -> Allowance: ...
```

The answer one use would get, using nothing.

### RateLimit.reset

```python
async def reset(key: Key) -> None: ...
```

Forgets key, a rate limit's pause of it too, so that its next use starts afresh.

### RateLimit.pause

```python
async def pause(key: Key, *, until: Duration | datetime) -> None: ...
```

Lets no request of key through before until, a datetime or a span from now, whoever asks.

It is what a service that answered 429 asked for:
``await api.pause("account-1", until=retry_at)``. A shorter pause than the
key's changes nothing, and reset ends it. It is on disk when this returns.

## Quota

```python
class Quota:
    name: str
```

Uses by key in named windows: open it with ``store.quota(name, daily="100/1d")``.

### Quota.under

```python
def under(*owners: Key) -> Self: ...
```

The branch the owners name below this one, whose keys are apart from the same keys elsewhere.

### Quota.allow

```python
async def allow(key: Key, n: int = 1) -> Allowance: ...
```

Asks for n uses of key, one unless given: all pass or none.

A quota counts them in every window of key, or in none when one has no
room. More than a rate limit's burst, or a window's limit, is
InvalidError.

### Quota.peek

```python
async def peek(key: Key) -> Allowance: ...
```

The answer one use would get, using nothing.

### Quota.reset

```python
async def reset(key: Key) -> None: ...
```

Forgets key, a rate limit's pause of it too, so that its next use starts afresh.

### Quota.charge

```python
async def charge(key: Key, n: int) -> Allowance: ...
```

Counts n uses in key's every window, past their limits too: a cost known once the work is done.

The answer is how key stands after it, its ``ok`` whether one use more would pass.

### Quota.refund

```python
async def refund(key: Key, n: int = 1, *, of: Allowance | None = None) -> None: ...
```

Gives n uses back, one unless given, and never below none.

With ``of``, what the allow or the charge answered, they go to the
windows they were counted in, and a window that reset since is left
alone; without it, to every window of key as it is now:

    held = await tokens.allow("team-1", 400)
    await tokens.refund("team-1", 400 - used, of=held)

## Fetched

```python
@dataclass(frozen=True, slots=True)
class Fetched[T]:
    value: T
    age: timedelta
    stale: bool
```

An answer with how old it is: stale once older than the ``fresh`` its answers opened with.

## TxOnce

```python
@noted
class TxOnce[T]:
    name: str
```

Once's calls that a transaction of their database takes too, from ``tx.with_(answers)``.

There an answer commits with the rows its function writes through the same
``tx``, or neither does:

    async def place(tx: tinystore.SqlTx) -> int:
        return await tx.with_(orders).run(key, lambda: insert(tx, body), input=body)

### TxOnce.under

```python
def under(*owners: Key) -> Self: ...
```

The branch the owners name below this one, whose keys are apart from the same keys elsewhere.

### TxOnce.run

```python
async def run(
    key: Key,
    fn: Callable[[], Awaitable[T] | T],
    *,
    input: Any = NO_INPUT,
) -> T: ...
```

The answer kept for key, or fn's, which is kept.

A run of a key that another runs, here or in another process, waits for
it and gets its answer; an exception of fn keeps nothing and is raised,
so the next run runs fn again. A connection lost after fn returned and
before its answer was kept is OutcomeUnknownError.

Inside a transaction the answer is kept by the commit, and an exception
of fn rolls it back unless it is caught. A run of the key under way
outside is ConflictError there, since it may need the writer the
transaction holds.

``input`` is what the answer is made from, a request's body: the store
keeps a digest of its JSON beside the answer, and the key run with
another input is ConflictError, while its answer is kept and while the
first still runs. The order of a mapping's keys does not matter:

    receipt = await charges.run(request_id, lambda: pay.charge(order), input=order)

### TxOnce.get

```python
async def get(key: Key) -> T | None: ...
```

The answer kept for key, None when none is.

### TxOnce.delete

```python
async def delete(key: Key) -> bool: ...
```

Forgets the answer kept for key, so that its next run runs fn again; says whether there was one.

## Once

```python
class Once[T](TxOnce[T]):
    ...
```

Answers kept once a key: open them with ``store.once(name, type)``, or ``db.once`` in a database's file.

### Once.under

```python
def under(*owners: Key) -> Self: ...
```

The branch the owners name below this one, whose keys are apart from the same keys elsewhere.

### Once.run

```python
async def run(
    key: Key,
    fn: Callable[[], Awaitable[T] | T],
    *,
    input: Any = NO_INPUT,
) -> T: ...
```

The answer kept for key, or fn's, which is kept.

A run of a key that another runs, here or in another process, waits for
it and gets its answer; an exception of fn keeps nothing and is raised,
so the next run runs fn again. A connection lost after fn returned and
before its answer was kept is OutcomeUnknownError.

Inside a transaction the answer is kept by the commit, and an exception
of fn rolls it back unless it is caught. A run of the key under way
outside is ConflictError there, since it may need the writer the
transaction holds.

``input`` is what the answer is made from, a request's body: the store
keeps a digest of its JSON beside the answer, and the key run with
another input is ConflictError, while its answer is kept and while the
first still runs. The order of a mapping's keys does not matter:

    receipt = await charges.run(request_id, lambda: pay.charge(order), input=order)

### Once.get

```python
async def get(key: Key) -> T | None: ...
```

The answer kept for key, None when none is.

### Once.delete

```python
async def delete(key: Key) -> bool: ...
```

Forgets the answer kept for key, so that its next run runs fn again; says whether there was one.

### Once.fetch

```python
async def fetch(
    key: Key,
    fn: Callable[[], Awaitable[T] | T],
    *,
    input: Any = NO_INPUT,
) -> Fetched[T]: ...
```

run's answer with how old it is.

Opened with ``fresh``, a kept answer older than it comes back at once,
stale, and fn may make the next one in the background: its answer
replaces the kept one, and its exception, which no caller sees, keeps it
until ``keep`` ends.

### Once.clear

```python
async def clear() -> None: ...
```

Forgets every answer of this branch and of the branches under it, in one commit.

A run under way meanwhile keeps its answer once it ends.

### Once.reseal

```python
async def reseal() -> int: ...
```

Seals again with the store's sealing key what an older key sealed, and says how many.

Every answer of this branch, and of the branches under it, as an
encrypted bucket's ``reseal`` does; answers opened without
``encrypted`` are an InvalidError.

## Tx

```python
class Tx:
    ...
```

The calls of a transaction, each through ``tx.with_(handle)``.

### Tx.with_

```python
@overload
def with_[T](handle: Bucket[T]) -> TxBucket[T]: ...
@overload
def with_(handle: Counters) -> TxCounters: ...
@overload
def with_[T](handle: Queue[T]) -> StoreTxQueue[T]: ...
@overload
def with_[T](handle: Channel[T]) -> TxChannel[T]: ...
def with_(
    handle: Bucket[Any] | Counters | Queue[Any] | Channel[Any],
) -> TxBucket[Any] | TxCounters | StoreTxQueue[Any] | TxChannel[Any]: ...
```

Takes a handle into the transaction: its calls then go through it.

## TxCounters

```python
@noted
class TxCounters:
    name: str
```

Counters inside a transaction: an add commits with its writes.

### TxCounters.under

```python
def under(*owners: Key) -> Self: ...
```

The branch the owners name below this one, whose keys are apart from the same keys elsewhere.

### TxCounters.add

```python
async def add(key: Key, n: int = 1) -> None: ...
```

Adds n, 1 unless given, with the commit; the count is known once it has.

<!-- Generated by `bun run reference` in web/ from sdk/python/src/tinystore/kv.py, sdk/python/src/tinystore/limits.py, sdk/python/src/tinystore/once.py, sdk/python/src/tinystore/tx.py. Edit the doc comments there, not this file. -->
