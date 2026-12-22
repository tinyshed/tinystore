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

## EventPage

```python
@dataclass(frozen=True, slots=True)
class EventPage:
    events: list[Event]
    next: str | None
```

A page of events, and the page after it; the last page has none.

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
class Query(Counted, total=False):
    newest: bool  # newest first; oldest first without it
    limit: int  # the events of a page: 1000, and 10,000 at most
    after: str  # a page's next, with the rest of the query as it was
```

What a list finds, and how its page reads.

## Events

```python
class Events(_Reads):
    stream: str
    home: Home | None  # the database the stream was opened through, whose transactions and batches its appends join
```

A stream of events: written with append, which waits for the file, and read back.

### Events.opener

```python
@property
def opener() -> Opener: ...
```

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

### Events.append_lines

```python
async def append_lines(lines: list[Line]) -> None: ...
```

A logger's lines, each an event of this stream.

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
class TxEvents:
    ...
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
class AllEvents(_Reads):
    ...
```

Every stream's events, to read: ``store.events()``.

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

### Logger.take_record

```python
def take_record(record: logging.LogRecord, formatter: logging.Formatter) -> None: ...
```

Prints and keeps a logging record as the logger's levels say.

Its extra are its fields, and its logger's name is in its context.

### Logger.take

```python
def take(line: Line) -> None: ...
```

Prints a line made elsewhere and keeps it, from any thread, never waiting.

It is printed from the level printed and kept from the level kept; an
event, which has no level, is printed and kept.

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

<!-- Generated by `bun run reference` in web/ from sdk/python/src/tinystore/records.py, sdk/python/src/tinystore/logger.py, sdk/python/src/tinystore/trace.py, sdk/python/src/tinystore/_console.py. Edit the doc comments there, not this file. -->
