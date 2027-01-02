# Records API for Python

Every public class, function and type of the Records engine in `tinystore`, generated from its source. The [Records guide](../../guides/records/README.md) explains how to use them, and the [Bun and Node](../bun/records.md), [Go](../go/records.md) and [Rust](../rust/records.md) pages list the same API.

## Event

```python
@dataclass(frozen=True, slots=True)
class Event:
    name: str  # what happened; log for a logger's line
    fields: Mapping[str, Any] = field(default_factory=dict[str, Any])  # what happened, any object JSON writes
    at: datetime | None = None
    context: Mapping[str, Any] = field(default_factory=dict[str, Any])  # what it happened in: who asked, which request
    level: EventLevel | None = None
    message: str | None = None
    trace_id: str | None = None  # 32 hex digits: the current trace's unless given
    span_id: str | None = None  # 16 hex digits
    stream: str | None = None  # the stream a read found it in
    id: str | None = None  # what names it in its stream, 1 to 128 bytes: an append of an id the stream holds writes nothing
```

An event: what an append writes, and what a read gives back.

A read fills every field; an append gives a name and what it knows, its
time now unless given, from what the stream keeps to ten minutes ahead.

## Top

```python
@dataclass(frozen=True, slots=True)
class Top:
    value: Any
    count: int
```

One of a key's most frequent values, and how many events hold it.

## Stats

```python
@dataclass(frozen=True, slots=True)
class Stats:
    samples: int
    sum: int | float
    min: int | float
    max: int | float
    avg: float
```

A field's numbers in a row: samples are the numbers, which avg divides sum by.

## Percentile

```python
@dataclass(frozen=True, slots=True)
class Percentile:
    percent: float
    value: int | float
```

A percentile of a field's numbers in a row: the number at its nearest rank among them, exact.

## Session

```python
@dataclass(frozen=True, slots=True)
class Session:
    by: dict[str, Any]
    from_: datetime  # its first event's time
    to: datetime  # its last event's time
    count: int  # every event of it, however few it keeps
    events: list[Event]  # its first events, as many as max_events asked
    partial: bool  # whether it may go on outside what was read: its first event within gap of the range's start, or its last within gap of its end
```

A session: the events of one value of each key of by, each within gap of the one before.

## Row

```python
@dataclass(frozen=True, slots=True)
class Row:
    at: datetime  # where the row's span begins, counted from 1970 in UTC
    count: int
    by: dict[str, Any]
    stats: dict[str, Stats]
    distinct: dict[str, int]
    date: date | None = None  # the local date a calendar's row begins on: a week's Monday, a month's first; None without a calendar
    percentiles: dict[str, list[Percentile]] = field(default_factory=dict[str, list[Percentile]])  # each field's percentiles in the order asked; a field with no number in the row is absent
```

A row of an aggregate: a span of every and a value of each key of by, with its count.

## StreamInfo

```python
@dataclass(frozen=True, slots=True)
class StreamInfo:
    name: str
    keep: str
    retained_from: datetime  # its oldest event, or where its keep begins while it holds older
    newest: datetime
```

A stream with events: what it keeps, where that begins, and its newest event's time.

## NameCount

```python
@dataclass(frozen=True, slots=True)
class NameCount:
    name: str
    count: int
```

A name a stream's events have, and how many have it.

## FieldInfo

```python
@dataclass(frozen=True, slots=True)
class FieldInfo:
    name: str
    kinds: list[ValueKind]  # the kinds of value it holds, in the order ``ValueKind`` lists them
    count: int  # the events that carry it: one that writes it twice, once
```

A key of a stream's events' fields or contexts.

## StreamFields

```python
@dataclass(frozen=True, slots=True)
class StreamFields:
    event_names: list[NameCount]
    fields: list[FieldInfo]
    context: list[FieldInfo]
```

What a stream's events carry, each by name.

## PollBatch

```python
@dataclass(frozen=True, slots=True)
class PollBatch:
    events: list[Event]
    cursor: str  # where the next poll begins, kept once these events are safe
    expired: int  # the events keep removed before the cursor reached them
```

Every event once, a batch a call: its events, where the next poll begins, and what expired before it.

## TailBatch

```python
@dataclass(frozen=True, slots=True)
class TailBatch:
    events: list[Event]
    missed: int
```

A tail's batch: the events written since the last, and how many it missed.

## Damage

```python
@dataclass(frozen=True, slots=True)
class Damage:
    part: Literal['head row', 'segment']
    id: int
    stream: str
    first: datetime
    last: datetime
    error: str
```

A head row or a segment that no longer reads, as damaged lists it and drop takes it.

## Query

```python
class Query(total=False):
    streams: Sequence[str]  # any of these streams, for every stream's read
    names: Sequence[str]  # any of these names: ["log"] is the lines
    min_level: EventLevel  # this level and worse; an event without a level is not found
    trace_id: str
    where: Mapping[str, Any]  # each key, in fields or in context, with this value by the JSON it was written as; one of a list, [7, 12]; none of them with {"not": …}, the key absent too; or a text that starts with {"prefix": …}. A list or a dict as the value itself goes inside a list: [["a", "b"]].
    search: str  # this text in the message, the name or a value, its case ignored
    since: Duration  # the span before now, "1h"; or from_ and to
    from_: datetime  # the range's start, included
    to: datetime  # the range's end, excluded
    newest: bool  # newest first; oldest first without it
    limit: int  # the events of a page: 1000, and 10,000 at most
    after: str  # a page's next, with the rest of the query as it was
```

What a list finds, and how its page reads.

## Events

```python
class Events:
    stream: str
```

A stream of events: written with append, which waits for the file, and read back.

### Events.list

```python
async def list(**query: Unpack[Query]) -> Page[Event]: ...
```

One page: Page(items, next), its limit of events that match, fewer only on the last, without a next.

### Events.all

```python
async def all(**query: Unpack[Query]) -> AsyncIterator[Event]: ...
```

Every event the query finds, a page after another.

### Events.delete

```python
async def delete(**query: Unpack[Counted]) -> int: ...
```

Deletes every event the query finds, of those appended before the call, and answers how many.

It takes a where, and no search: what the store keeps only for those events goes with them, a context of their
own, their keys and counts, the bytes they lay in. It cannot be undone, and run again it deletes what is left:
no poll's cursor moves, and an event's id stays held until the stream's keep passes its time. A backup taken
before it, and another node's store, keep the events.

    await store.events().delete(streams=["activity"], where={"userId": 97516})

### Events.count

```python
async def count(**query: Unpack[Counted]) -> int: ...
```

How many events the query finds.

### Events.top

```python
async def top(key: str, /, **query: Unpack[Topped]) -> list[Top]: ...
```

A key's most frequent values and how many events hold each: ten unless limit asks for more, 1000 at most.

The key is a field's or a context's, or stream, name, level or message.

### Events.largest

```python
async def largest(key: str, /, **query: Unpack[Topped]) -> list[Event]: ...
```

The events whose value at key is a number, the largest first: ten unless limit asks for more, 1000 at most.

The key is a field's, else a context's; an event without a number there is passed over, and events of one
number come in the order a list gives them.

### Events.aggregate

```python
async def aggregate(**query: Unpack[Aggregated]) -> list[Row]: ...
```

A row for each span of every and each value of the keys of by, with its count.

### Events.sessions

```python
async def sessions(
    *,
    by: str | Sequence[str],
    gap: Duration,
    **query: Unpack[Sessioned],
) -> list[Session]: ...
```

The events the query finds cut into sessions by a pause, in the order of their first events.

A session is the events of one value of each key of by, each within gap of the one before. The answer is whole,
not paged, its sessions and the events they keep held of the store's memory, which alone refuses it with
LimitError.

    await events.sessions(since="30d", by="userId", gap="30m", max="4h", first_sessions=1, max_events=50)

### Events.field_names

```python
async def field_names(**query: Unpack[Named]) -> list[str]: ...
```

The keys the events hold, in fields and in context, sorted; prefix narrows them.

### Events.tail

```python
async def tail(**query: Unpack[TailQuery]) -> AsyncGenerator[TailBatch]: ...
```

The events written from now on that the query finds, a batch as they are written.

A reader slower than the writers skips what left the store's hold, and
the batch after says how many. It ends when its loop is left, and when
the store closes.

### Events.appending

```python
def appending(
    name: str,
    fields: Mapping[str, Any] | None = None,
    /,
    *,
    id: str | None = None,
    at: datetime | None = None,
    context: Mapping[str, Any] | None = None,
    level: EventLevel | None = None,
    message: str | None = None,
    trace_id: str | None = None,
    span_id: str | None = None,
) -> Appending: ...
```

An event's append for a batch of the database the stream was opened from, ``db.events``.

It is kept with the batch's rows and reaches the stream once they
commit, before the batch returns, or never:

    changed = sql("update roles set role = ? where user_id = ?", role, user_id)
    await db.batch([changed, audit.appending("role.changed", {"user_id": user_id})])

### Events.append

```python
@overload
async def append(
    name_or_events: str,
    fields: Mapping[str, Any] | None = None,
    /,
    *,
    id: str | None = None,
    at: datetime | None = None,
    context: Mapping[str, Any] | None = None,
    level: EventLevel | None = None,
    message: str | None = None,
    trace_id: str | None = None,
    span_id: str | None = None,
) -> bool: ...
@overload
async def append(name_or_events: Sequence[Event], /) -> int: ...
async def append(
    name_or_events: str | Sequence[Event],
    fields: Mapping[str, Any] | None = None,
    /,
    *,
    id: str | None = None,
    at: datetime | None = None,
    context: Mapping[str, Any] | None = None,
    level: EventLevel | None = None,
    message: str | None = None,
    trace_id: str | None = None,
    span_id: str | None = None,
) -> bool | int: ...
```

Writes an event, or a list of them whole or not at all.

It returns once they are written, and a read finds them at once. An
event whose id the stream holds, or an earlier event of the list
has, is written as nothing: one event answers whether it was
written, a list how many of its events were. A refused event names
its place in the list and its name.

### Events.lines

```python
def lines() -> Lines: ...
```

A writer of another program's output into this stream, each line an event at the time it arrived.

A stack trace's or a JSON value's lines make one, and a write never waits:

    async with store.events("worker").lines() as out:
        async for chunk in child.stdout:
            await out.write(chunk)

## TxEvents

```python
@noted
class TxEvents:
    stream: str
```

A stream's appends inside a transaction of the database it was opened from, ``tx.with_(audit)``.

Each is kept with the transaction's rows and reaches the stream once it
commits, before ``db.tx`` returns. A read goes through the stream itself,
and finds what committed.

### TxEvents.append

```python
async def append(
    name: str,
    fields: Mapping[str, Any] | None = None,
    /,
    *,
    id: str | None = None,
    at: datetime | None = None,
    context: Mapping[str, Any] | None = None,
    level: EventLevel | None = None,
    message: str | None = None,
    trace_id: str | None = None,
    span_id: str | None = None,
) -> bool: ...
```

Appends an event once the transaction commits.

It says whether it will be written: False when its stream, or this
transaction, holds its id.

## Appending

```python
@dataclass(frozen=True, slots=True)
class Appending:
    events: Events = field(repr=False)
    event: dict[str, Any] = field(repr=False)  # the event as the wire carries it
```

An event's append that a database's batch carries, from ``events.appending``.

## AllEvents

```python
class AllEvents:
    ...
```

Every stream's events, to read: ``store.events()``.

### AllEvents.list

```python
async def list(**query: Unpack[Query]) -> Page[Event]: ...
```

One page: Page(items, next), its limit of events that match, fewer only on the last, without a next.

### AllEvents.all

```python
async def all(**query: Unpack[Query]) -> AsyncIterator[Event]: ...
```

Every event the query finds, a page after another.

### AllEvents.delete

```python
async def delete(**query: Unpack[Counted]) -> int: ...
```

Deletes every event the query finds, of those appended before the call, and answers how many.

It takes a where, and no search: what the store keeps only for those events goes with them, a context of their
own, their keys and counts, the bytes they lay in. It cannot be undone, and run again it deletes what is left:
no poll's cursor moves, and an event's id stays held until the stream's keep passes its time. A backup taken
before it, and another node's store, keep the events.

    await store.events().delete(streams=["activity"], where={"userId": 97516})

### AllEvents.count

```python
async def count(**query: Unpack[Counted]) -> int: ...
```

How many events the query finds.

### AllEvents.top

```python
async def top(key: str, /, **query: Unpack[Topped]) -> list[Top]: ...
```

A key's most frequent values and how many events hold each: ten unless limit asks for more, 1000 at most.

The key is a field's or a context's, or stream, name, level or message.

### AllEvents.largest

```python
async def largest(key: str, /, **query: Unpack[Topped]) -> list[Event]: ...
```

The events whose value at key is a number, the largest first: ten unless limit asks for more, 1000 at most.

The key is a field's, else a context's; an event without a number there is passed over, and events of one
number come in the order a list gives them.

### AllEvents.aggregate

```python
async def aggregate(**query: Unpack[Aggregated]) -> list[Row]: ...
```

A row for each span of every and each value of the keys of by, with its count.

### AllEvents.sessions

```python
async def sessions(
    *,
    by: str | Sequence[str],
    gap: Duration,
    **query: Unpack[Sessioned],
) -> list[Session]: ...
```

The events the query finds cut into sessions by a pause, in the order of their first events.

A session is the events of one value of each key of by, each within gap of the one before. The answer is whole,
not paged, its sessions and the events they keep held of the store's memory, which alone refuses it with
LimitError.

    await events.sessions(since="30d", by="userId", gap="30m", max="4h", first_sessions=1, max_events=50)

### AllEvents.field_names

```python
async def field_names(**query: Unpack[Named]) -> list[str]: ...
```

The keys the events hold, in fields and in context, sorted; prefix narrows them.

### AllEvents.tail

```python
async def tail(**query: Unpack[TailQuery]) -> AsyncGenerator[TailBatch]: ...
```

The events written from now on that the query finds, a batch as they are written.

A reader slower than the writers skips what left the store's hold, and
the batch after says how many. It ends when its loop is left, and when
the store closes.

### AllEvents.streams

```python
async def streams() -> list[StreamInfo]: ...
```

Every stream with events, by name, with what it keeps, where that begins and its newest event's time.

### AllEvents.fields

```python
async def fields(stream: str) -> StreamFields: ...
```

What the events of ``stream`` carry, none of it read from a packed event.

Each name with how many events have it, and each key of their fields
and contexts with the kinds of value it holds and how many events
carry it. A stream with no events carries nothing.

### AllEvents.poll

```python
async def poll(cursor: str | None = None, *, limit: int | None = None) -> PollBatch: ...
```

Every event once, a batch a call, from a cursor the program keeps, the oldest event kept without one.

With no event past the cursor, the batch is empty and its cursor the
one given.

### AllEvents.damaged

```python
async def damaged() -> list[Damage]: ...
```

What reads met that no longer reads, which drop removes: each head row and segment with its times.

### AllEvents.drop

```python
async def drop(damage: Damage) -> None: ...
```

Removes a head row or a segment that damaged listed, so that the reads over it work again.

## Lines

```python
class Lines:
    ...
```

A writer of another program's output into a stream, as ``events.lines()`` begins it.

Each line becomes an event, and a write never waits. It sends whole
lines, so that what it has no room for, dropped counts as lines.

### Lines.dropped

```python
@property
def dropped() -> int: ...
```

The lines dropped: past what the writer holds, and, once it ended, by the store.

### Lines.write

```python
async def write(chunk: bytes | str) -> None: ...
```

Takes a piece of output, cut anywhere; it never waits.

### Lines.end

```python
async def end() -> None: ...
```

Ends the writer: what it holds goes, a last line without its newline too, once the store wrote them.

## secrets

```python
secrets = SECRETS
```

The names redact takes to hide the usual secrets: password, token, api key, connection string and the rest.

## Levels

```python
class Levels(TypedDict, total=False):
    store: Level  # the least level kept; LOG_LEVEL and the config log win over it
    console: Level  # the least level printed; LOG_CONSOLE_LEVEL wins over it
```

The least levels a store's logger keeps and prints, each part left out as the option is.

No store keeps every level, and no console prints what is kept,
following the config log's changes of it:

    level="info"                                   # keeps info+, prints info+
    level={"store": "info", "console": "warning"}  # keeps info+, prints warning+
    level={"console": "warning"}                   # keeps every level, prints warning+

## Logger

```python
class Logger:
    ...
```

A logger of one stream, as ``store.logger`` and ``tinystore.logger`` make it.

``info``, ``warning`` and the rest return at once; a line goes to the
console as it is logged, and when the logger is a store's becomes an
event named log, its message the line's text, the call's fields its
fields and bind's its context.

### Logger.stream

```python
@property
def stream() -> str: ...
```

### Logger.dropped

```python
@property
def dropped() -> int: ...
```

The lines dropped since the logger began: a full buffer, or a write that failed.

### Logger.debug

```python
def debug(message: str, /, **fields: Any) -> None: ...
```

### Logger.info

```python
def info(message: str, /, **fields: Any) -> None: ...
```

### Logger.warning

```python
def warning(message: str, /, **fields: Any) -> None: ...
```

### Logger.error

```python
def error(message: str, /, **fields: Any) -> None: ...
```

### Logger.exception

```python
def exception(message: str, /, **fields: Any) -> None: ...
```

An error, the exception being handled kept as its traceback under error.

### Logger.event

```python
def event(name: str, /, **fields: Any) -> None: ...
```

An event of the stream: named for itself, with no level and no message, written as a line is.

### Logger.bind

```python
def bind(**context: Any) -> Logger: ...
```

The logger of the same stream, buffer and console, its context these fields besides its own.

A key it had already takes the new value where it stood, as a dict's
update does, where it prints, in what is kept and for a query's where.

### Logger.flush

```python
async def flush() -> None: ...
```

Hands what the buffer holds to the store now, as the timer does every second.

### Logger.stop

```python
async def stop() -> None: ...
```

Hands over what the logger holds and stops its timer, as the store's close does.

## logger

```python
def logger(
    stream: str,
    *,
    level: Level | None = None,
    console: Console | None = None,
    time: ConsoleTime | None = None,
    hide_stream: bool = False,
    to: TextIO | None = None,
    redact: Iterable[str] = (),
    keep_url_passwords: bool = False,
    replace: Callable[[str, Any], Any] | None = None,
    source: bool = False,
    env: str | bool = True,
) -> Logger: ...
```

A logger of the console alone, for a program that wants the logger and no store:

    log = tinystore.logger("app", redact=tinystore.secrets)

``store.logger("app")`` in its place keeps every line too.

## trace

```python
@contextmanager
def trace(*, trace_id: str, span_id: str | None = None) -> Generator[None]: ...
```

Runs the block in a trace: 32 hex digits, and a span's 16.

## Line

```python
@dataclass(slots=True)
class Line:
    at: int  # unix nanoseconds
    stream: str
    level: int | None = None  # absent for an event
    event: str | None = None
    msg: str | None = None
    context: list[tuple[str, str]] = field(default_factory=_no_fields)
    attrs: list[tuple[str, str]] = field(default_factory=_no_fields)
    trace_id: str | None = None  # 32 hex digits
    span_id: str | None = None  # 16 hex digits
```

A line as a console writes it and the store keeps it: its fields already JSON.

## colors

```python
def colors(stream: TextIO) -> bool: ...
```

Whether stream shows colours, by the rule every logger and the command line keep.

The same rule in Python, Bun, Go and Rust, so that a program's own words
and the log lines printed beside them are coloured alike: off under
NO_COLOR or a TERM of dumb, on where FORCE_COLOR is other than 0, a pipe
or a file too, and otherwise on a terminal alone. On Windows it asks the
console to read the escape sequences colours are written with.

`painted = tinystore.colors(sys.stdout)`

## TraceCallsOptions

```python
class TraceCallsOptions(TypedDict, total=False):
    sample: float  # the share of traces kept, 0.01 one in a hundred: the same ones in every process, picked by the trace's id
    slower_than: Duration  # keeps a trace whose calls took longer than this, from its first call to its last answer
```

Which traces' calls a store keeps; a trace either takes is kept.

## TraceCalls

```python
@dataclass(frozen=True, slots=True)
class TraceCalls:
    count: int  # how many calls there were, 0 for a trace nothing was kept of
    took: timedelta  # from its first call to its last answer; the longest of them when several processes had a part
    calls: list[CallSum]  # the calls summed by what they are, the most repeated first
```

The calls of one trace, as ``store.calls`` gives them.

### TraceCalls.summary

```python
def summary() -> str: ...
```

The same as text, a line for each sum.

## CallSum

```python
@dataclass(slots=True)
class CallSum:
    method: str  # the method, a statement's kind for SQL: ``kv.get``, ``sql.all``, ``jobs.add``
    name: str | None = None  # the bucket's, the database's or the queue's name; None for a call on none
    text: str | None = None  # the statement, a ? where each value was; None for a call that has none
    in_tx: bool = False  # they were made inside a transaction
    place: str | None = None  # where the program made them, ``src/pages.py:15``, in a recording that can say
    count: int = 1  # how many there were
    took: timedelta = timedelta()  # how long they took together
    longest: timedelta = timedelta()  # how long the longest took
```

Calls that are the same, summed: the same method on the same handle with the same statement.

<!-- Generated by `bun run reference` in web/ from sdk/python/src/tinystore/records.py, sdk/python/src/tinystore/logger.py, sdk/python/src/tinystore/trace.py, sdk/python/src/tinystore/_console.py, sdk/python/src/tinystore/_trace_calls.py, sdk/python/src/tinystore/_calls.py. Edit the doc comments there, not this file. -->
