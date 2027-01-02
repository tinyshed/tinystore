# TinyStore documentation

TinyStore stores all your app data in one directory on disk. It gives you SQL, KV, jobs, files, search, channels, locks, config, logs, metrics, and backups.

The core is written in Rust. Rust programs call it directly. TypeScript on Bun and Node, Python, and Go use the same core through an SDK.

```ts
import { open } from '@tinyshed/tinystore'

await using store = await open('./data')

const sessions = store.bucket<Session>('sessions', { idle: '30d' })
const emails = store.queue<Email>('emails')
```

```python
import tinystore

async with await tinystore.open("data") as store:
    sessions = store.bucket("sessions", Session, idle="30d")
    emails = store.queue("emails", Email)
```

```go
store, err := tinystore.Open(ctx, "data")
if err != nil {
	return err
}
defer store.Close()

sessions, err := kv.OpenBucket[Session](store, "sessions", kv.Idle(30*24*time.Hour))
emails, err := jobs.OpenQueue[Email](store, "emails")
```

```rust
let store = Store::open("data", Options::default())?;

let sessions = store.bucket::<Session>("sessions").idle(Duration::from_hours(24 * 30)).open()?;
let emails = store.queue::<Email>("emails").open()?;
```

## What does it replace?

Each engine replaces a separate server and stores its data in the directory. You open the directory once, and every engine shares the same error types and backup.

| Engine                               | Replaces                         | Keeps in        |
|--------------------------------------|----------------------------------|-----------------|
| [SQL](sql/README.md)                 | PostgreSQL or MySQL              | `sql/<name>.db` |
| [KV](kv/README.md)                   | Redis                            | `kv.db`         |
| [Jobs](jobs/README.md)               | a queue service and workers      | `jobs.db`       |
| [Blobs](blobs/README.md)             | S3 or a folder                   | `blobs/`        |
| [Search](search/README.md)           | Elasticsearch or a vector store  | `search.db`     |
| [Channels](channels/README.md)       | Redis pub/sub                    | memory          |
| [Locks](locks/README.md)             | Redis locks                      | memory          |
| [Config](config/README.md)           | config files and env helpers     | `kv.db`         |
| [Records](records/README.md)         | Loki or Elasticsearch            | `records.db`    |
| [Metrics](metrics/README.md)         | Prometheus                       | `metrics.db`    |
| [Backup](operate/backup-and-keys.md) | separate backups for each server | one zip file    |

In SQL, KV, jobs, blobs and search, a write returns after it is synced to disk. Logs and metrics skip the sync by default, so they write faster. A power loss can take the newest ones.

## When is TinyStore not a good fit?

- **Many machines writing one table.** One process owns a store directory at a time. Other processes share it through that owner or a server, and each file writes on one node. Use PostgreSQL or MySQL if many machines must write the same rows at once.
- **Top speed for one engine alone.** Other tools can beat TinyStore at their own single job. Redis handles unsynced writes faster, and MinIO reads large files faster. See [Benchmarks](operate/benchmarks.md) for where TinyStore wins and loses.
- **Frozen APIs before 1.0.** Minor releases before `1.0` may still rename calls. Check [Releases](releases/README.md) before you upgrade.

## Where do you start?

- **New here?** Follow [Quickstart](start/quickstart.md) to install TinyStore and run a small app in ten minutes.
- **Opening in production?** Read [Connect](start/connect.md) for sidecar, private, embedded, and remote modes.
- **Need one engine?** Pick a row in the table above.
- **Looking up a call or error?** Open the [API reference](reference/api.md) or [Errors and their fixes](reference/errors.md).
- **Writing a wire client?** Read the [Wire protocol](wire.md).

<!-- contents
What follows is the documentation's table of contents, here and on the site,
whose sidebar is read from it. Each second-level heading is a part, a tab of
the site's header. Each third-level heading is a section of that part's
sidebar. Each item is a page, in reading order. The docs skill says how a page
is written: .agents/skills/docs/SKILL.md.
-->

## Start

- [Overview](README.md)
- [Quickstart](start/quickstart.md)
- [Connect](start/connect.md)
- [Testing](start/testing.md)
- [Rust with async](start/rust-async.md)
- [Python without asyncio](start/python-sync.md)

## Engines

### SQL

- [Overview](sql/README.md)
- [Migrations](sql/migrations.md)
- [Tables and queries](sql/tables.md)
- [History and undo](sql/history-and-undo.md)
- [Visibility](sql/visibility.md)
- [Live queries and logs](sql/live-and-logs.md)
- [Mirror](sql/mirror.md)

### KV

- [Overview](kv/README.md)
- [Counters, rate limits, and quotas](kv/limits.md)
- [Once](kv/once.md)

### Jobs

- [Overview](jobs/README.md)
- [Ids and watching](jobs/ids-and-watching.md)
- [Outcomes and answers](jobs/outcomes-and-answers.md)
- [Schedules and alerts](jobs/schedules-and-alerts.md)

### Blobs

- [Overview](blobs/README.md)
- [Caching](blobs/caching.md)
- [Get or create](blobs/get-or-create.md)
- [S3 and directories](blobs/s3-and-directories.md)

### Search

- [Overview](search/README.md)
- [Filters and vectors](search/filters-and-vectors.md)
- [Tables, many indexes, and rebuilds](search/tables-many-and-rebuilds.md)

### Channels

- [Overview](channels/README.md)

### Locks

- [Overview](locks/README.md)

### Config

- [Overview](config/README.md)
- [Live and runtime settings](config/live-and-runtime.md)

### Records

- [Overview](records/README.md)
- [Reading](records/reading.md)
- [Deleting and repair](records/deleting-and-repair.md)

### Metrics

- [Overview](metrics/README.md)
- [Reading](metrics/reading.md)
- [Prometheus and self-metrics](metrics/prometheus-and-self-metrics.md)

## Operate

- [Command line](operate/cli.md)
- [Serve and deploy](operate/serve-and-deploy.md)
- [Backup and encryption keys](operate/backup-and-keys.md)
- [Nodes](operate/nodes.md)
- [Running it](operate/running.md)
- [AI agents and MCP](operate/mcp.md)
- [Limits and promises](operate/limits-and-promises.md)
- [How it works](operate/how-it-works.md)
- [Benchmarks](operate/benchmarks.md)

## Reference

- [API reference](reference/api.md)
- [Errors and their fixes](reference/errors.md)
- [Wire protocol](wire.md)

## Releases

- [All releases](releases/README.md)
- [0.16.0](releases/v0.16.0.md)
- [0.15.0](releases/v0.15.0.md)
- [0.14.0](releases/v0.14.0.md)
- [0.13.1](releases/v0.13.1.md)
- [0.13.0](releases/v0.13.0.md)
- [0.12.0](releases/v0.12.0.md)
- [0.11.0](releases/v0.11.0.md)
- [0.10.0](releases/v0.10.0.md)
- [0.9.0](releases/v0.9.0.md)
- [0.8.0](releases/v0.8.0.md)
- [0.7.1](releases/v0.7.1.md)
- [0.7.0](releases/v0.7.0.md)
- [0.6.0](releases/v0.6.0.md)
- [0.5.1](releases/v0.5.1.md)
- [0.5.0](releases/v0.5.0.md)
- [0.4.1](releases/v0.4.1.md)
- [0.4.0](releases/v0.4.0.md)
- [0.3.0](releases/v0.3.0.md)
- [0.2.0](releases/v0.2.0.md)
- [0.1.1](releases/v0.1.1.md)
- [0.1.0](releases/v0.1.0.md)
