<!--
The landing page's words, read when the site is built: the heading is the
headline, the paragraph after it the pitch, the fences the sample, one a
language with its install command in install="…", the table under Engines
the engine list, and the section after it the numbers' heading, legend and
caveat. The design is web/src/routes/+page.svelte, and the numbers' cards are
read from the README's SVGs. Every call in the sample is the SDK's own: check
it against docs/reference/ before changing it. An engine links its overview
page once one is written, and its package README until then. The README shows
the headline, the pitch, the sample and the engines too, and so do the SDK
packages' READMEs in their own language: `bun run readme` in web/ writes them
there from this file.
-->

# A small storage runtime for applications.

SQL, key-value state, durable jobs, files, search, logs and metrics in one
directory, with one lifecycle, one memory budget and one backup.

```ts title="app.ts" install="bun add @tinyshed/tinystore"
import { open } from '@tinyshed/tinystore'

await using store = await open('./data')

const db = await store.database('app', { migrations: './migrations' })
await db.exec`insert into users (id, name) values (${42}, ${'Ada'})`

const sessions = store.bucket<Session>('sessions', { idle: '30d' })
await sessions.set(digest(token), { userId: 42 })

const emails = store.queue<Email>('emails')
await emails.add({ to: 'ada@example.com' })

const avatars = store.files('avatars')
await avatars.put('42.png', Bun.file('avatar.png'))

store.logger('api').info('user created', { userId: 42 })
store.metrics.counter('signups_total').inc()
```

```python title="app.py" install="pip install tinyshed-tinystore"
async with await tinystore.open("data") as store:
    db = await store.database("app", migrations="migrations")
    await db.exec("insert into users (id, name) values (?, ?)", 42, "Ada")

    sessions = store.bucket("sessions", Session, idle="30d")
    await sessions.set(digest(token), Session(user_id=42))

    emails = store.queue("emails", Email)
    await emails.add(Email(to="ada@example.com"))

    avatars = store.files("avatars")
    await avatars.put("42.png", Path("avatar.png").read_bytes())

    store.logger("api").info("user created", user_id=42)
    store.metrics.counter("signups_total").inc()
```

```go title="main.go" install="go get tinyshed.org/tinystore"
// errors left out
store, err := tinystore.Open(ctx, "data")
defer store.Close()

db, err := sqldb.Open(ctx, store, "app", sqldb.Migrations(os.DirFS("migrations")))
_, err = db.Exec(ctx, "insert into users (id, name) values (?, ?)", 42, "Ada")

sessions, err := kv.OpenBucket[Session](store, "sessions", kv.Idle(30*24*time.Hour))
err = sessions.Set(ctx, digest(token), Session{UserID: 42})

emails, err := jobs.OpenQueue[Email](store, "emails")
_, err = emails.Add(ctx, Email{To: "ada@example.com"})

avatars, err := blobs.OpenFiles(store, "avatars")
_, err = avatars.Put(ctx, "42.png", avatar)

slog.New(records.NewHandler(store, "api")).Info("user created", "userId", 42)
signups, err := metrics.OpenCounter(store, "signups_total")
signups.Inc()
```

```rust title="main.rs" install="cargo add tinystore"
let store = Store::open("data", Options::default())?;

let db = store.database("app").migrations("migrations").open()?;
db.exec(tinystore::sql!("insert into users (id, name) values (?, ?)", 42, "Ada"))?;

let sessions = store.bucket::<Session>("sessions").idle(Duration::from_hours(24 * 30)).open()?;
sessions.set(digest(&token), &Session { user_id: 42 })?;

let emails = store.queue::<Email>("emails").open()?;
emails.add(&Email { to: "ada@example.com".into() })?;

let avatars = store.files("avatars").open()?;
avatars.put("42.png", &avatar)?;

tracing::info!(user_id = 42, "user created"); // through store.logger("api").layer()
store.metrics()?.counter("signups_total").open()?.inc();
```

## Engines

|                                               |                   |                                                                         |
|-----------------------------------------------|-------------------|-------------------------------------------------------------------------|
| [SQL](../docs/guides/sql/README.md)           | Relational state  | Your own SQLite databases: checked migrations, a query builder.         |
| [KV](../docs/guides/kv/README.md)             | Application state | Values with expiry and versions; counters, rate limits, quotas, `once`. |
| [Jobs](../docs/guides/jobs/README.md)         | Background work   | Work that runs at its time: retries, steps, schedules, gathers, limits. |
| [Blobs](../docs/guides/blobs/README.md)       | Files             | Files by path, written whole or not at all, checked when read.          |
| [Search](../docs/guides/search/README.md)     | Words and vectors | Indexes of documents or of your tables, by words, by meaning, or both.  |
| [Channels](../docs/guides/channels/README.md) | Messages          | Messages to whoever listens now, sent from a transaction at its commit. |
| [Locks](../docs/guides/locks/README.md)       | Coordination      | Locks and semaphores with fences, across processes and connections.     |
| [Config](../docs/guides/config/README.md)     | Settings          | Files and the environment in layers; secrets; settings changed live.    |
| [Records](../docs/guides/records/README.md)   | Logs and events   | Read back by time, level, fields and text; followed as they arrive.     |
| [Metrics](../docs/guides/metrics/README.md)   | Time series       | Samples kept bit for bit, answered exactly.                             |
| [Backup](../docs/guides/backup/README.md)     | The whole store   | One checked zip of every engine, taken while it runs.                   |

## Measured against what it replaces.

|                   |                                                                                         |
|-------------------|-----------------------------------------------------------------------------------------|
| TinyStore         | `tinystore serve`, the server `open()` starts beside a program, with every engine open. |
| In process        | The same core loaded into the program: `open(dir, { embedded: true })`.                 |
| The five services | PostgreSQL 18, Redis 8.10, MinIO, VictoriaMetrics 1.154 and Loki 3.7, each as it ships. |

v0.1.0, medians of three passes in one Linux container on a Ryzen 7 7700,
driven from Bun 1.4.2 with Bun's own Redis, PostgreSQL and S3 clients; the
memory and the start at rest are v0.4.0's, measured again there. These
are not universal wins: with one to eight clients the services answer twice
the requests, Redis takes writes that skip the disk sync six times faster, and
VictoriaMetrics keeps a sample in fewer bytes.
[Every test, the wins and the losses](../docs/handbook/production/benchmarks.md) ·
[The round's report ↗](https://github.com/tinyshed/research/blob/main/tinystore/reports/release-2026-10-23.md)

### Memory, service by service

TinyStore 0.4.0 and each of the five services after a minute at rest, every
engine open, medians of three passes from the
[at-rest round of 27 October](https://github.com/tinyshed/research/blob/main/tinystore/reports/at-rest-2026-10-27.md).

|                 |           |
|-----------------|-----------|
| Loki            | 132.8 MiB |
| PostgreSQL      | 125.8 MiB |
| MinIO           | 109.1 MiB |
| VictoriaMetrics | 26.0 MiB  |
| Redis           | 8.8 MiB   |
