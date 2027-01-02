# Store API for Python

Every public class, function and type of the store in `tinystore`, generated from its source. The [Store guide](../../handbook/start/directory.md) explains how to use them, and the [Bun and Node](../bun/store.md), [Go](../go/store.md) and [Rust](../rust/store.md) pages list the same API.

## SelfMetrics

```python
class SelfMetrics(TypedDict, total=False):
    system: bool  # the machine it runs on: its process's memory and processor, the system's; True unless said
```

What a store opened with ``self_metrics`` measures beside its own.

## Status

```python
@dataclass(frozen=True, slots=True)
class Status:
    server: str  # its version: v0.1.0, or (devel) for one built from a checkout
    protocol: int
    engines: list[str]  # the engines it serves
    capability: Literal['admin', 'data', 'read']  # admin may change a schema and drop records; data reads and writes; read only reads
```

What a server is, as its WELCOME said it to this store's connection.

## Store

```python
class Store:
    metrics: Metrics  # Series by name and labels, their reads and aggregates, and the program's instruments.
    clock: Clock  # The test's clock of a store opened with ``clock``, private or embedded; on any other, InvalidError.
```

The store in a directory, as this process reaches it. Close it once: ``async with`` does.

### Store.bucket

```python
@overload
def bucket[T](
    name: str,
    of: type[T],
    *,
    ttl: Duration | None = None,
    idle: Duration | None = None,
    encrypted: bool = False,
) -> Bucket[T]: ...
@overload
def bucket(
    name: str,
    of: None = None,
    *,
    ttl: Duration | None = None,
    idle: Duration | None = None,
    encrypted: bool = False,
) -> Bucket[Any]: ...
def bucket(
    name: str,
    of: Any = None,
    *,
    ttl: Duration | None = None,
    idle: Duration | None = None,
    encrypted: bool = False,
) -> Bucket[Any]: ...
```

A bucket of values of one type by key; without a type, any JSON value, or keys alone as a set:

    sessions = store.bucket("sessions", Session, idle="30d")
    codes = store.bucket("login-codes", int, ttl="15m")
    seen = store.bucket("stripe-events", ttl="7d")

A str, bytes, int, float or bool is kept as itself; a dataclass, a
TypedDict, a pydantic model or a list or dict of them as JSON.
``encrypted=True`` keeps every value sealed with the store's
encryption key. One of a database, ``db.bucket``, is kept in its file
beside its tables, and its writes commit with the rows in ``db.tx``,
through ``tx.with_(sessions)``.

### Store.once

```python
@overload
def once[T](
    name: str,
    of: type[T],
    *,
    keep: Duration | None = None,
    fresh: Duration | None = None,
    encrypted: bool = False,
) -> Once[T]: ...
@overload
def once(
    name: str,
    of: None = None,
    *,
    keep: Duration | None = None,
    fresh: Duration | None = None,
    encrypted: bool = False,
) -> Once[Any]: ...
def once(
    name: str,
    of: Any = None,
    *,
    keep: Duration | None = None,
    fresh: Duration | None = None,
    encrypted: bool = False,
) -> Once[Any]: ...
```

Functions run once a key, their JSON answers kept a day unless keep says.

``store.once("charges", Receipt)``; with fresh, shorter than keep, an
answer older than it is answered at once while one new one is made in
the background. With encrypted, every answer is sealed with the store's
encryption key, as an encrypted bucket's values are, and a name keeps
whether it is encrypted.

Those of a database, ``db.once``, are kept in its file: inside
``db.tx``, ``tx.with_(orders).run(…)`` keeps the answer in the commit of
the rows its function writes, or neither, so a request sent twice makes
one row whenever the process dies:

    orders = db.once("orders", Order, keep="1d")

### Store.queue

```python
@overload
def queue[T](
    name: str,
    of: type[T],
    *,
    attempts: int | None = None,
    backoff: Backoff | None = None,
    timeout: Duration | None = None,
    concurrency: int | Concurrency | None = None,
    rate: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    max_waiting: int | None = None,
    group_rate: str | None = None,
    quiet: Quiet | None = None,
    failed_to: Queue[Any] | None = None,
    keep_done: Duration | None = None,
    keep_runs: Duration | None = None,
) -> Queue[T]: ...
@overload
def queue(
    name: str,
    of: None = None,
    *,
    attempts: int | None = None,
    backoff: Backoff | None = None,
    timeout: Duration | None = None,
    concurrency: int | Concurrency | None = None,
    rate: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    max_waiting: int | None = None,
    group_rate: str | None = None,
    quiet: Quiet | None = None,
    failed_to: Queue[Any] | None = None,
    keep_done: Duration | None = None,
    keep_runs: Duration | None = None,
) -> Queue[Any]: ...
def queue(
    name: str,
    of: Any = None,
    *,
    attempts: int | None = None,
    backoff: Backoff | None = None,
    timeout: Duration | None = None,
    concurrency: int | Concurrency | None = None,
    rate: str | None = None,
    dedupe: Duration | Dedupe | None = None,
    keep: Duration | None = None,
    max_waiting: int | None = None,
    group_rate: str | None = None,
    quiet: Quiet | None = None,
    failed_to: Queue[Any] | None = None,
    keep_done: Duration | None = None,
    keep_runs: Duration | None = None,
) -> Queue[Any]: ...
```

A queue of jobs of one type, JSON, run in the order of their time:

    emails = store.queue("emails", Email, attempts=20, backoff=Backoff(initial="5s", max="30m"))
    refreshes = store.queue("refreshes", Refresh, concurrency=Concurrency(total=8, group=2))

``failed_to`` is another queue kept in the same file, of
``Failed[Email]``, which a job that failed for good is added to in the
commit that fails it. ``keep_done`` is how long a done job with an id is
kept to be read: without it or ``dedupe``, an hour for a job with a
result, and not at all for one without. ``keep_runs`` keeps each run,
for ``runs``.

One of a database, ``db.queue``, is kept in its file, and its jobs
commit with the rows in ``db.tx``, through ``tx.with_(queue)``. It
shares the database's writer, which is the point and its cost.

### Store.files

```python
def files(
    name: str,
    *,
    ttl: Duration | None = None,
    idle: Duration | None = None,
    max_file_size: Size | None = None,
    max_size: Size | None = None,
    when_full: WhenFull | None = None,
    max_folder_size: Size | None = None,
    builds: Builds | None = None,
    s3: S3 | None = None,
) -> Files: ...
```

A named set of files by path, written whole and replaced whole:

    avatars = store.files("avatars")
    reports = store.files("reports", ttl="24h", max_file_size="2GiB")

``idle`` counts a file's term from its last get or head; ``max_size``
is the ceiling of the set's files together, kept in the set, past
which a write evicts the files used least recently, or with
``when_full="refuse"`` fails LimitError. ``max_folder_size`` is the
most each folder directly in the set may hold, its files and its
slots together, for writes through this handle: a write past it fails
LimitError and removes nothing. ``builds`` bounds how many of its
get_or_creates run at once. ``s3`` keeps the files' bytes in a bucket,
their rows in the store as ever.

Those of a database, ``db.files``, are kept in its file, a file's bytes
past 16 KiB in the folder beside it, and their writes commit with the
rows in ``db.tx``, through ``tx.with_(files)``.

### Store.counters

```python
def counters(
    name: str,
    *,
    ttl: Duration | None = None,
    flush_every: Duration | None = None,
) -> Counters: ...
```

Numbers by key that only add up: ``store.counters("login-attempts", ttl="15m")``.

``flush_every`` keeps counts in memory and writes them that often, so
that an add costs no commit and a crash loses at most that span.

### Store.rate_limit

```python
def rate_limit(name: str, *, rate: str, burst: int | None = None) -> RateLimit: ...
```

A smooth rate of requests a key: ``store.rate_limit("api", rate="100/s", burst=20)``.

### Store.quota

```python
def quota(name: str, **windows: str | CalendarWindow) -> Quota: ...
```

Uses by key in named windows, all or none, each counted from a key's first use.

``store.quota("ai", daily="100/1d", weekly="300/7d")``; or in a local day,
week or month: ``daily=tinystore.CalendarWindow(100, calendar="day", time_zone="Europe/Moscow")``.

### Store.schedule

```python
@overload
def schedule(
    name: str,
    handler: Callable[[Run], Awaitable[Outcome | None]] | Callable[[SyncRun], Outcome | None],
    *,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    attempts: int | None = None,
    backoff: Backoff | None = None,
    timeout: Duration | None = None,
    keep_runs: Duration | None = None,
) -> Schedule: ...
@overload
def schedule(
    name: str,
    handler: Callable[[], Awaitable[Outcome | None]] | Callable[[], Outcome | None],
    *,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    attempts: int | None = None,
    backoff: Backoff | None = None,
    timeout: Duration | None = None,
    keep_runs: Duration | None = None,
) -> Schedule: ...
def schedule(
    name: str,
    handler: Callable[..., Any],
    *,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    attempts: int | None = None,
    backoff: Backoff | None = None,
    timeout: Duration | None = None,
    keep_runs: Duration | None = None,
) -> Schedule: ...
```

A repeat the code owns: one repeating job under name, and handler run at each of its times.

It starts at once, as a queue's work does, and a plain handler runs in
a thread as one of ``work`` does. The code's repeat replaces the one
kept each time the program opens it. A handler that has no use for its
run takes no parameter:

    cleanup = store.schedule("cleanup", cleanup_deleted, cron="10 3 * * *", time_zone="Europe/Berlin")

``keep_runs="90d"`` keeps each run that long, for its ``runs``.

### Store.alert

```python
@overload
def alert(
    name: str,
    check: Callable[[Run], Awaitable[bool]] | Callable[[SyncRun], bool],
    *,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    for_: Duration | None = None,
    notify: Queue[Notice],
    attempts: int | None = None,
    backoff: Backoff | None = None,
    timeout: Duration | None = None,
) -> Alert: ...
@overload
def alert(
    name: str,
    check: Callable[[], Awaitable[bool]] | Callable[[], bool],
    *,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    for_: Duration | None = None,
    notify: Queue[Notice],
    attempts: int | None = None,
    backoff: Backoff | None = None,
    timeout: Duration | None = None,
) -> Alert: ...
def alert(
    name: str,
    check: Callable[..., Any],
    *,
    every: Duration | None = None,
    cron: str | None = None,
    time_zone: str | None = None,
    for_: Duration | None = None,
    notify: Queue[Notice],
    attempts: int | None = None,
    backoff: Backoff | None = None,
    timeout: Duration | None = None,
) -> Alert: ...
```

A condition the program checks on a repeat, started at once as a schedule is.

Once every check has found it for as long as ``for_``, one ``Notice``
goes to the ``notify`` queue, and one more once a check no longer
finds it. What the checks found is kept through a restart:

    async def too_long(run: tinystore.Run) -> bool:
        return (await emails.counts()).waiting > 1000

    notices = store.queue("notices", tinystore.Notice)
    store.alert("queue-long", too_long, every="1m", for_="5m", notify=notices)

- ``check``: whether the condition holds now. One that raises, or
  answers no bool, runs again after its backoff and leaves the alert
  as it was. A plain one runs in a thread, as a handler of ``work``.
  It may take no parameter, when it has no use for its run.
- ``for_``: how long the condition holds before the alert fires; the
  first check that finds it fires without one.
- ``notify``: one queue may take the notices of many alerts. One kept
  in a database is ``InvalidError``.

### Store.channel

```python
@overload
def channel[T](name: str, of: type[T]) -> Channel[T]: ...
@overload
def channel(name: str, of: None = None) -> Channel[Any]: ...
def channel(name: str, of: Any = None) -> Channel[Any]: ...
```

A channel of messages of one type, JSON, which every subscriber listening at that moment receives:

messages = store.channel("messages", Chat)
await messages.under(room_id).publish(Chat(sender="ann", text="hi"))
sub = await messages.under(room_id).subscribe(lambda m: show(m.value))

### Store.lock

```python
def lock(
    name: str,
    *,
    ttl: Duration = '10s',
    max_hold: Duration | None = None,
) -> Lock: ...
```

Keys held one holder at a time, across every program of the store:

    invoices = store.lock("invoices", ttl="10s")
    async with invoices.hold(invoice.id) as lease:
        await charge(invoice, fence=lease.fence)

- ``ttl``: how long a lease lasts from its last renewal, 1 s to 1 hour;
  this program renews it at a third of it while the block runs.
- ``max_hold``: how long a lease lasts from its grant, however it is
  renewed: past it the next in line holds the key.

### Store.semaphore

```python
def semaphore(
    name: str,
    *,
    limit: int,
    background: int | None = None,
    breaker: Breaker | None = None,
    ttl: Duration = '10s',
    max_hold: Duration | None = None,
) -> Semaphore: ...
```

Keys held by up to limit holders at a time, 1 to 1000:

uploads = store.semaphore("uploads", limit=3, ttl="30s")
async with uploads.hold(user.id):
    await upload(file)

``background`` is how many of a key's places background holds may take
at once, 1 to limit; every place unless given. ``breaker`` puts a key
down for a pause once its holds failed so many times in a row.

### Store.directory

```python
def directory(
    name: str,
    *,
    path: str | None = None,
    every: Duration | None = None,
    ignore: list[str] | None = None,
    growing: bool = False,
) -> Directory: ...
```

A folder of the store's machine under a name, which the store lists and reads and never writes:

movies = store.directory("movies", path="D:/Movies")
photos = store.directory("photos", path="/mnt/photos", every="15m", ignore=["*.part", ".*"])

Over a token, path is left out: the directory is the server's own, by its name.

### Store.events

```python
@overload
def events() -> AllEvents: ...
@overload
def events(stream: str, *, keep: Duration | None = None) -> Events: ...
def events(
    stream: str | None = None,
    *,
    keep: Duration | None = None,
) -> Events | AllEvents: ...
```

A stream of events by name, made with its first event; without a name, every stream, to read:

audit = store.events("audit", keep="365d")
await audit.append("role.changed", {"user": 42, "role": "admin"})
page = await store.events().list(since="1h", min_level="warn")

### Store.logger

```python
def logger(
    stream: str,
    *,
    level: Level | Levels | None = None,
    console: Console | None = None,
    time: ConsoleTime | None = None,
    hide_stream: bool = False,
    to: TextIO | None = None,
    redact: Iterable[str] = (),
    keep_url_passwords: bool = False,
    replace: Callable[[str, Any], Any] | None = None,
    source: bool = False,
    env: str | bool = True,
    buffer: int = 1024,
    keep: Duration | None = None,
) -> Logger: ...
```

A logger of the stream: each line printed as it is logged and kept within a second.

A call never waits; what its buffer has no room for is dropped and
counted. The store's close hands over what it holds:

    log = store.logger("api", redact=tinystore.secrets)
    log.info("signed in", user=42)

``level`` is the least level kept and printed, or each apart:
``level={"store": "info", "console": "warning"}`` keeps every line
from info and prints warnings and errors. LOG_LEVEL wins over the
level kept, and LOG_CONSOLE_LEVEL over the level printed.

### Store.log_handler

```python
def log_handler(
    stream: str,
    level: Level | Levels | None = None,
    **options: Any,
) -> LogHandler: ...
```

A handler for a program that logs through logging, its lines printed and kept as the store's logger's:

logging.getLogger("worker").addHandler(store.log_handler("worker", level={"console": "warning"}))

A record's extra are its fields, its logger's name in its context.
The level and the options are the store's logger's, so LOG_LEVEL and
the config log reach the handler too. Leave the handler's own logging
level unset: it drops a record before the logger sees it.

### Store.database

```python
async def database(
    name: str,
    *,
    migrations: Migrations | None = None,
    durability: Durability | None = None,
    backup: bool = True,
    migration_copies: int = 0,
) -> Database: ...
```

The application's database name, sql/&lt;name>.db, once its migrations are applied and checked.

A migration that fails, or one changed after it was applied, is told
here, at the start. Without migrations the file opens as it is, an
empty one when there is none:

    db = await store.database("app", migrations=Path(__file__).parent / "migrations")

``migrations`` is a directory of .sql files, or the files themselves
by name. Each is named by its number and what it does, in code too:

    notes = {"0001_notes.sql": "create table notes (id integer primary key, title text not null)"}
    db = await store.database("app", migrations=notes)

``backup=False`` keeps its file and the bytes of its files in
local/&lt;name>.db rather than sql/, where no backup looks, open or not,
and no node copies it: each node that opens it writes its own. A name
lives in one folder: one whose file lies in the other is InvalidError,
naming both:

    uploads = await store.database("uploads", backup=False)

``migration_copies=2`` keeps a copy of the database as it was before an
open applies migrations that shipped, and of those copies the newest
two, ``sql/&lt;name>.before-0007``. ``tinystore migrate &lt;store>
&lt;database> --take-back`` takes the database back to the newest, and
loses what was written since. Each is a full copy, made while nothing
else writes the database; one the disk has no room for is LimitError,
with nothing applied.

### Store.reader

```python
def reader(databases: Sequence[Database]) -> DatabaseReader: ...
```

Reads several of the store's databases in one statement, each by its name as SQL's schema.

Up to ten. It only reads: a write goes through a database of its own,
and no transaction is over two. Each is read as it stood when the
statement first read it, which is no one moment of them all:

    both = store.reader([lms, university])
    enrolled = await both.all(
        Enrolled,
        "select e.user_id, c.title from lms.enrolments e "
        "join university.courses c on c.id = e.course_id where e.user_id = ?",
        user_id,
    )

A name SQL reads as something else is quoted, ``"my-app".notes``. Open
it once, beside the databases.

### Store.index

```python
@overload
def index[T](
    name: str,
    of: type[T],
    *,
    fields: Fields | None = None,
    filters: Sequence[str] = (),
    typo_tolerance: bool | None = None,
    layouts: Sequence[KeyboardLayout] = (),
    synonyms: Mapping[str, str] | None = None,
    vectors: Vectors | None = None,
    hybrid: Hybrid | None = None,
    rebuild: Literal['automatic', 'manual'] | None = None,
) -> SearchIndex[T]: ...
@overload
def index(
    name: str,
    of: None = None,
    *,
    fields: Fields | None = None,
    filters: Sequence[str] = (),
    typo_tolerance: bool | None = None,
    layouts: Sequence[KeyboardLayout] = (),
    synonyms: Mapping[str, str] | None = None,
    vectors: Vectors | None = None,
    hybrid: Hybrid | None = None,
    rebuild: Literal['automatic', 'manual'] | None = None,
) -> SearchIndex[Any]: ...
def index(
    name: str,
    of: Any = None,
    *,
    fields: Fields | None = None,
    filters: Sequence[str] = (),
    typo_tolerance: bool | None = None,
    layouts: Sequence[KeyboardLayout] = (),
    synonyms: Mapping[str, str] | None = None,
    vectors: Vectors | None = None,
    hybrid: Hybrid | None = None,
    rebuild: Literal['automatic', 'manual'] | None = None,
) -> SearchIndex[Any]: ...
```

An index of documents of one type by id, found again by their words, vectors or both:

    articles = store.index("articles", Article, fields={"title": 2, "body": 1})
    result = await articles.search("как испечь хлеб")

Change an index by opening it with other options under the same name,
and never version its name.

Opening an index with other settings than it holds changes it, and
one that needs every document read again does so beside it, the old
rows answering until the new ones switch in; ``rebuild="manual"``
waits for ``store.reindex``. A word the index holds nowhere as written
is read as another English form of it, "pear" as "pears", or as the
nearest to a misspelt one; ``typo_tolerance=False`` reads words as
written alone, as for codes and ids. With ``layouts=["ru", "en"]``, a word
that finds nothing as typed is read as the same keys type in the
other keyboard layout, when it finds something there, and
``corrected`` says so. With ``synonyms={"ml": "machine learning"}``,
a search for each short form, one word, finds a document that holds
its phrase, of 1 to 8 words adjacent and in order, and a search for
the phrase's words one that holds the short form.

### Store.reindex

```python
async def reindex(
    name: str,
    of: Any = None,
    *,
    fields: Fields | None = None,
    filters: Sequence[str] = (),
    typo_tolerance: bool | None = None,
    layouts: Sequence[KeyboardLayout] = (),
    synonyms: Mapping[str, str] | None = None,
    vectors: Vectors | None = None,
    hybrid: Hybrid | None = None,
    rebuild: Literal['automatic', 'manual'] | None = None,
) -> SearchIndex[Any]: ...
```

Opens an index as index does and reads it again beside itself in the background, as a change would.

### Store.search

```python
async def search(text: str, *, among: Sequence[Among]) -> ManyResult: ...
```

One question asked of several indexes in one call, each with its own options:

    found = await store.search("algebra", among=[search.Among(courses, boost=2, limit=5), search.Among(people)])

``groups`` holds each index's hits in the order asked, with ``more``,
or the error it failed with while the others answer; ``merged`` merges
every group's hits by reciprocal rank fusion, the hit at rank r of its
group weighing boost / (60 + r), since scores of two indexes cannot be
compared. The store's indexes are searched in one snapshot; a table's
index in its database's, and groups of different files are not one moment.

### Store.drop_index

```python
async def drop_index(name: str) -> bool: ...
```

Drops an index and every document it holds, in the background; says whether there was one.

### Store.indexes

```python
async def indexes() -> list[IndexInfo]: ...
```

Every index the store holds: its documents and vectors, when it was last opened, and a rebuild under way.

### Store.tx

```python
@overload
async def tx[R](fn: Callable[[Tx], Awaitable[R]]) -> R: ...
@overload
async def tx[R](fn: Callable[[SyncTx], R]) -> R: ...
async def tx(fn: Callable[[Any], Any]) -> Any: ...
```

Runs fn as one transaction over the handles it takes in with ``tx.with_(handle)``, and gives what it returns.

Reads go at once; writes commit together when fn returns, after a check
that nothing it read has changed, and fn runs again a moment later when
something did, so it does nothing else that must happen once. It raises
ConflictError only once other writes came first for 30 seconds. A plain
function runs in a thread, its tx that of ``tinystore.sync``,
whose calls it makes without await.

### Store.config

```python
@overload
async def config[T](
    name: str,
    layers: Sequence[type[T] | Layer],
    *,
    validate: Callable[[T], object] | type | None = None,
    strict: bool = False,
) -> Config[T]: ...
@overload
async def config(
    name: str,
    layers: Sequence[Any],
    *,
    validate: Callable[[Any], object] | type | None = None,
    strict: bool = False,
) -> Config[Any]: ...
async def config(
    name: str,
    layers: Sequence[Any],
    *,
    validate: Callable[[Any], object] | type | None = None,
    strict: bool = False,
) -> Config[Any]: ...
```

A program's settings as one typed value: the declaration first, then dicts, files and the environment.

Each layer goes over the ones before it, and a live setting's change
over them all:

    config = await store.config("app", [Settings, file("app.yaml"), env("APP", vars={"port": "PORT"})])

It follows every change, whoever makes it, until the store closes; the
same config opened again in the process shares its one stream.
``validate``, a function that raises or a pydantic model, checks the
whole value at open and before a change is kept; ``strict`` refuses to
open while a kept change no longer fits, rather than ignoring it.

### Store.backup

```python
async def backup(
    path: str | os.PathLike[str],
    *,
    include: Sequence[str] = (),
    include_encryption_key: bool = False,
) -> Backup: ...
```

A backup of every engine of the store as one zip, made while the store keeps working.

It is written beside path and renamed once whole, so that a backup
that fails leaves no zip. A file of the program's goes in only when
``include`` names it by its path in the store's directory, and the
store's encryption key only with ``include_encryption_key``, the zip
not being encrypted:

    backup = await store.backup("backup-2026-10-13.zip", include=["secret.key"])
    if backup.key_left_out:
        print("keep encryption.key apart: the backup opens with it alone")

### Store.status

```python
async def status() -> Status: ...
```

What the server this store reaches is: its version, protocol, engines and capability.

A client newer than its server learns here what it may ask for; a call
past it is UnimplementedError, naming the server's version.

### Store.calls

```python
async def calls(*, trace_id: str) -> TraceCalls: ...
```

The calls made inside a trace, summed by what they are, of whichever process made them.

Kept by a store opened with ``trace_calls``, for seven days. A trace
nothing was kept of has a ``count`` of 0:

    seen = await store.calls(trace_id=trace_id)
    print(seen.summary())
    # 51 calls, 14 ms
    #   ×50 sql.one app select title from pages where id = ?  (9 ms)
    #    ×1 sql.all app select id from pages  (1 ms)

### Store.close

```python
async def close() -> None: ...
```

Stops every worker, each once its handlers under way have answered, then closes the connection.

Before the connection closes it cancels every subscription, ``each``
loop, tail and watch, whose loops end with ClosedError. A private
child or the core in this process lets the directory go before this
returns; the directory's sidecar goes once it has been idle.

## open

```python
async def open(
    directory: str | os.PathLike[str],
    *,
    private: bool = False,
    embedded: bool = False,
    cli: bool = False,
    library: str | None = None,
    binary: str | None = None,
    idle: Duration | None = None,
    clock: datetime | None = None,
    durability: Durability | None = None,
    encryption_key_file: str | os.PathLike[str] | None = None,
    older_encryption_keys: Sequence[str | os.PathLike[str]] = (),
    self_metrics: bool | SelfMetrics = False,
    max_series: int | None = None,
    memory: Size | None = None,
    trace_calls: bool | TraceCallsOptions = False,
) -> Store: ...
```

Opens the store in a directory, and returns once it answers.

Through the directory's sidecar, found through its SERVE file or started,
unless asked otherwise: ``private=True`` starts a server of this process's
own, a child that lives and dies with it, for tests and scripts;
``embedded=True`` runs the core inside this process, through the module
this platform's wheel carries or the ``library`` given. A directory that
cannot be served fails here: one that another process holds, embedded or
through a private server, for the 15 s a sidecar is waited for is
InUseError, naming that process. A cancel or a timeout around it, such as
``asyncio.timeout``, stops it at once and keeps no connection; the
``CancelledError`` carries a note of what it waited for.

- ``cli``: lets the ``tinystore`` command line write to this store while
  the program runs: the store listens on a socket, or on Windows a named
  pipe, that only the user it runs as may reach. Needs ``embedded``: a
  sidecar lets the command line in already.
- ``binary``: the tinystore binary; TINYSTORE_BIN, this platform's wheel's
  or PATH's when absent.
- ``idle``: how long a sidecar this process starts stays once its last
  connection has gone; 30 s unless given, ``"0s"`` for ever. One found
  running keeps its own.
- ``clock``: runs the store on a test's clock, starting at this time,
  which ``store.clock`` moves forward instead of a test waiting; a
  private or an embedded store's.
- ``durability``: how far a commit of the store's files goes before it
  returns. Unless given, kv, jobs, files, search and every database commit
  ``"full"``, and records and metrics ``"os"``; given, every file commits
  so. ``"os"`` does not wait for the disk. It is the store's, set by
  whoever opens it first: one found open with another, or with none when
  this asks one, is refused.
- ``encryption_key_file``: the file of the store's encryption key, 64 hex
  digits, kept apart from the data; the store reads it and never makes it.
- ``older_encryption_keys``: the files of the store's older keys, which
  open the values they sealed and seal nothing new: a key being rotated
  out, until ``reseal`` has sealed every value again, or one found after a
  restore that left it out. Each file must be there. A sidecar found
  running keeps the keys it was started with.
- ``self_metrics``: measures the store into its own metrics, under names
  that start with ``tinystore_``: its commits and their waits, its files,
  its memory and the machine it runs on, which ``{"system": False}``
  leaves out. Off unless asked for; a sidecar found running keeps its own.
- ``max_series``: the metrics series the store holds at most, a new
  series past them a LimitError; 100,000 unless given. A sidecar found
  running keeps its own.
- ``memory``: what the store's work holds at once, in bytes or as
  ``"1GiB"``: a call that alone wants more is a LimitError naming
  ``store memory``. 256 MiB unless given; a sidecar found running keeps
  its own.
- ``trace_calls``: keeps the calls this program makes inside
  ``tinystore.trace``, for ``store.calls(trace_id=…)`` to read: a
  statement's text and never its values. ``True`` keeps every trace's, for
  development; ``{"sample": 0.01, "slower_than": "200ms"}`` one trace in a
  hundred and every slow one. They are kept seven days in the stream
  ``tinystore_calls``. Off unless asked for.

## load_config

```python
@overload
async def load_config[T](
    name: str,
    layers: Sequence[type[T] | Layer],
    *,
    validate: Callable[[T], object] | type | None = None,
    library: str | None = None,
) -> LoadedConfig[T]: ...
```

## load_config

```python
@overload
async def load_config(
    name: str,
    layers: Sequence[Any],
    *,
    validate: Callable[[Any], object] | type | None = None,
    library: str | None = None,
) -> LoadedConfig[Any]: ...
```

## load_config

```python
async def load_config(
    name: str,
    layers: Sequence[Any],
    *,
    validate: Callable[[Any], object] | type | None = None,
    library: str | None = None,
) -> LoadedConfig[Any]: ...
```

Reads a program's settings as ``store.config`` does, with no store.

It needs no directory, writes nothing, and leaves nothing to close:

    config = await tinystore.load_config("worker", [Settings, env("WORKER")])
    config.value.concurrency

It reads its layers once, so a ``live`` setting is refused. ``validate``
checks the whole value, as ``store.config``'s does. The core runs inside
this process, as an ``embedded`` store's: from this platform's wheel, or
the ``library`` given.

## connect

```python
async def connect(
    url: str,
    *,
    token: str,
    tls: ssl.SSLContext | None = None,
    trace_calls: bool | TraceCallsOptions = False,
) -> Store: ...
```

Connects to a remote server.

``tls://`` checks the server's certificate before the token leaves;
``tcp://`` sends the token in the clear, for a network its operator trusts.
A cancel or a timeout around it stops it as it stops ``open``.
``trace_calls`` keeps the calls of its traces, as ``open``'s does.

## Page

```python
@dataclass(frozen=True, slots=True)
class Page[T]:
    items: list[T]
    next: str | None  # where the next page starts, the list's ``after``; None on the last page
```

One page of a list: a bucket's entries, files, jobs, runs, events, a table's rows, metrics' names.

    def shown[T](page: tinystore.Page[T]) -> str:
        return f"{page.items}{', and more' if page.next else ''}"

## Clock

```python
class Clock:
    ...
```

The clock of a store opened with ``private=True, clock=...``.

Moving it forward expires keys, makes jobs due and ages records at once;
a store on the system's time refuses it with InvalidError:

    store = await tinystore.open(dir, private=True, clock=datetime(2026, 10, 9, 9, tzinfo=UTC))
    await store.clock.advance("1h")

### Clock.now

```python
async def now() -> datetime: ...
```

The time the server's clock reads.

### Clock.advance

```python
async def advance(by: Duration) -> datetime: ...
```

Moves the clock forward by a while, and gives the time it then reads.

### Clock.set

```python
async def set(to: datetime) -> datetime: ...
```

Sets the clock to a time, which may not be before its own, and gives it.

## Constraint

```python
@dataclass(frozen=True, slots=True)
class Constraint:
    kind: Literal['unique', 'primaryKey', 'foreignKey', 'check', 'notNull']
    table: str | None  # the table, when SQLite names it
    columns: list[str]  # the columns, when SQLite names them
    name: str | None  # a check's name, or its text when it has none; the index of a unique key on an expression
```

A constraint a database's write broke, as SQLite names it.

A unique or a primary key already held is a ConflictError, any other an
InvalidError:

    except tinystore.ConflictError as err:
        if err.constraint and "email" in err.constraint.columns:
            return "that email is taken"

## TinystoreError

```python
class TinystoreError(Exception):
    code: ClassVar[str] = 'internal'
    message: str
```

## InvalidError

```python
class InvalidError(TinystoreError):
    ...
```

The request cannot be done as asked.

## NotFoundError

```python
class NotFoundError(TinystoreError):
    ...
```

What the call needs is not there: a file to copy or rename.

## LimitError

```python
class LimitError(TinystoreError):
    ...
```

A bound: memory, size or count. Later, or smaller, it may go through.

A limit the store names says which, what the call would have taken of it,
and the bound: ``set_many documents``, 1001, 1000.

## ClosedError

```python
class ClosedError(TinystoreError):
    ...
```

The store, the handle or the connection closed.

## InUseError

```python
class InUseError(TinystoreError):
    ...
```

A name is taken, or another process holds what was asked for.

## ConflictError

```python
class ConflictError(TinystoreError):
    ...
```

A condition or a version no longer holds: read again, then decide.

## CorruptError

```python
class CorruptError(TinystoreError):
    ...
```

Stored bytes no longer read.

## TooOldError

```python
class TooOldError(TinystoreError):
    ...
```

A time before its engine's window.

## TooNewError

```python
class TooNewError(TinystoreError):
    ...
```

A time past its engine's window, ahead of the store's clock.

## SuspendedError

```python
class SuspendedError(TinystoreError):
    ...
```

A metrics series whose bytes no longer read, set aside until it is deleted.

## OutcomeUnknownError

```python
class OutcomeUnknownError(TinystoreError):
    ...
```

A write whose commit may or may not have happened.

The connection was lost while it was in flight, or the store's commit
failed. Read what it wrote before writing again.

## CommittedLocallyError

```python
class CommittedLocallyError(TinystoreError):
    ...
```

A synchronous commit its home made that no copy it waits for held in time.

The write stands, and losing that home's disk would lose it.

## LostError

```python
class LostError(TinystoreError):
    ...
```

A lease that ran out or was revoked at its max_hold while its function ran.

Another holder may have run beside it. The function's work stands, and a
system that compares fences refused what came late.

## PermissionDeniedError

```python
class PermissionDeniedError(TinystoreError):
    ...
```

The connection's capability does not allow it: a data token changing a schema.

## UnimplementedError

```python
class UnimplementedError(TinystoreError):
    ...
```

A method the server does not have.

## CallCancelledError

```python
class CallCancelledError(TinystoreError):
    ...
```

A call the store cancelled; named apart from asyncio's, which a cancelled task raises.

## UnavailableError

```python
class UnavailableError(TinystoreError):
    ...
```

The server is closing; the call was not run and may be sent on another connection.

## InternalError

```python
class InternalError(TinystoreError):
    ...
```

A fault of the store's own.

## ProtocolError

```python
class ProtocolError(TinystoreError):
    ...
```

A frame or a message that breaks the protocol; the connection ends with it.

## UnauthenticatedError

```python
class UnauthenticatedError(TinystoreError):
    ...
```

A remote connection whose token the server does not know.

## bounds

```python
VALUE_BYTES = Limit('value bytes', 1 << 20)
SETTING_BYTES = Limit('setting bytes', 16 << 10)
CONFIG_BYTES = Limit('config bytes', 256 << 10)
LOCK_WAITERS = Limit('lock waiters', 10000)
SUBSCRIPTIONS = Limit('subscriptions', 10000)
JOB_BYTES = Limit('job bytes', 1 << 20)
PROGRESS_BYTES = Limit('progress bytes', 4 << 10)
MIRROR_ROWS = Limit('mirror rows', 100000)
LOG_ENTRY_BYTES = Limit('log entry bytes', 1 << 20)
EVENT_BYTES = Limit('event bytes', 256 << 10)
APPEND_BYTES = Limit('append bytes', 4 << 20)
WHERE_VALUE_BYTES = Limit('where value bytes', 4 << 10)
SUM_RANGE = Limit('sum range', 128)
INGEST_SAMPLES = Limit('ingest samples', 100000)
INGEST_BYTES = Limit('ingest bytes', 32 << 20)
REPLACE_SAMPLES = Limit('replace samples', 10000)
REPLACE_BYTES = Limit('replace bytes', 4 << 20)
TEXT_SAMPLES = Limit('text samples', 100000)
TEXT_BYTES = Limit('text bytes', 32 << 20)
SET_MANY_DOCUMENTS = Limit('set_many documents', 1000)
SET_MANY_BYTES = Limit('set_many bytes', 16 << 20)
DOCUMENT_BYTES = Limit('document bytes', 1 << 20)
SEARCH_HITS = Limit('search hits', 1000)
SEARCH_TEXT = Limit('search text', 1 << 10)
FILTER_CONDITIONS = Limit('filter conditions', 8)
FILTER_VALUES = Limit('filter values', 1000)
FILTER_TEXT = Limit('filter text', 256)
VECTOR_DIMENSIONS = Limit('vector dimensions', 4096)
REQUEST_BYTES = Limit('request bytes', 64 << 20)
ANSWER_BYTES = Limit('answer bytes', 64 << 20)
```

The bounds one call meets, each by the name a ``LimitError`` gives it.

The same table as Rust's ``tinystore::limits`` and the other SDKs'. A program
cuts its batches to a bound before it calls, and tells which bound a
``LimitError`` met without reading its text:

    from tinystore import bounds

    most = bounds.SET_MANY_DOCUMENTS.bound
    for at in range(0, len(courses), most):
        await index.set_many(courses[at : at + most])

    except LimitError as error:
        if error.limit == bounds.REQUEST_BYTES.name: ...

A bound the store's options set, its memory (``store memory``) or its
``max_series`` (``series in a store``), is named the same way and is not here.
``tinystore.limits`` is another thing: rate limits and quotas.

<!-- Generated by `bun run reference` in web/ from sdk/python/src/tinystore/store.py, sdk/python/src/tinystore/_page.py, sdk/python/src/tinystore/clock.py, sdk/python/src/tinystore/errors.py, sdk/python/src/tinystore/bounds.py. Edit the doc comments there, not this file. -->
