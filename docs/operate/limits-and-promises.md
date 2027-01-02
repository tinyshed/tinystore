# Limits and promises

This page lists the bounds, the defaults, the error kinds, and the main promises and non-promises of TinyStore. A call past a bound fails with `limit` or `invalid` naming the bound, and changes nothing.

## The store

| What                                                       | Limit or default                                                             |
|------------------------------------------------------------|------------------------------------------------------------------------------|
| durability                                                 | `'full'` for kv, jobs, sql, blobs and search; `'os'` for records and metrics |
| memory budget                                              | 256 MiB unless set; 1 GiB for `tinystore serve --listen`                     |
| a call waiting for memory                                  | 10 seconds, then `limit`                                                     |
| free disk the store keeps                                  | 1 GiB, `keep_free`                                                           |
| a time in the future                                       | 10 minutes ahead of the store's clock                                        |
| a sidecar with no clients                                  | exits after 30 seconds                                                       |
| command line connections a store opened with `cli` serves  | 4 at once; the next is told `GOAWAY` `limit`                                 |
| a `cli` store's close                                      | waits 2 seconds for the command line's calls, then cuts them off             |
| a name of a bucket, queue, stream, database, index, config | `[a-z0-9][a-z0-9_-]{0,63}`                                                   |

## SQL

| What                                 | Limit or default                                           |
|--------------------------------------|------------------------------------------------------------|
| a transaction                        | 5 seconds                                                  |
| rows `all` or `columns` holds        | the store's memory, inside a transaction too               |
| one `each` read                      | 5 seconds of one snapshot, then `limit` naming `list`      |
| an `each` ordered by a unique key    | a new snapshot every 5 seconds, after its last row         |
| rows `each` holds                    | a few parts of about 1 MiB                                 |
| writes in one shared commit          | 1,024, or 8 MiB                                            |
| values of one statement              | 32,766: an `insert` or `upsert` list's rows times columns  |
| readers                              | one per processor, 4 to 16, idle ones close after a minute |
| a mirror's list, and its scope       | 100,000 rows each                                          |
| a live query after a commit          | runs 10 milliseconds later, once for the commits between   |
| an undo's id                         | as long as `undoable` says; taken out within a minute      |
| an undo and a preview                | the rows they change, of the store's memory                |
| rows a live query's changes keep     | each row's key and 16 bytes, of the store's memory         |
| an entry of a log                    | 1 MiB                                                      |
| a page of a log's `list`             | 1,000 entries, and 1 MiB past the first                    |
| what a log's `tail` holds            | its place, and one page while it is read                   |
| a log's or a table's changes' `keep` | forever; removed within a minute, or a hundredth of `keep` |
| statements compiled per connection   | 128                                                        |

## KV

| What                               | Limit or default                              |
|------------------------------------|-----------------------------------------------|
| a key, with its owners             | 1 KiB                                         |
| a value                            | 1 MiB                                         |
| a page of `list`                   | 1,000 keys, and 4 MiB of values               |
| a raced `update` or transaction    | tried for 30 seconds, and 8 times at least    |
| a quota                            | one to eight windows; a `charge` has no bound |
| a rate limit's `pause`             | ends by the year 2262                         |
| calls waiting at a rate limit      | 512 a connection; one more waits for nothing  |
| rate limits and counters in memory | 100,000 keys per name, written every second   |
| an idle key's renewal              | once a thirtieth of its span has passed       |
| a `once` run's answer, kept        | 1 day unless `keep` says                      |

## Jobs

| What                     | Limit or default                                |
|--------------------------|-------------------------------------------------|
| `attempts`               | 10                                              |
| `backoff`                | from 1 s, doubling, up to 1 h, ±10 % at random  |
| `timeout`                | 1 minute per run                                |
| a lease                  | 30 seconds, renewed every 15 while a run lasts  |
| `keep` of failed jobs    | 7 days                                          |
| `keepDone` of done jobs  | 1 hour with a result, not kept without one      |
| `runs` of a schedule     | not kept                                        |
| waiting jobs             | 10,000,000 per queue, `maxWaiting`              |
| an id, a group           | 1 to 1,024 bytes                                |
| a value, a step's answer | 1 MiB of JSON                                   |
| a result, an answer      | 1 MiB of JSON                                   |
| an answer's name         | 1 to 256 bytes                                  |
| `waitFor`                | no end, unless `timeout`                        |
| progress                 | 4 KiB of JSON                                   |
| a page                   | 1,000 jobs or runs, or 4 MiB                    |
| `ahead`                  | exact to 10,000, then 10,000 and `aheadAtLeast` |

## Blobs

| What                    | Limit or default                                     |
|-------------------------|------------------------------------------------------|
| a file                  | none, unless `maxFileSize`                           |
| a path with its folders | 1 KiB and 16 segments                                |
| a content type          | 256 bytes                                            |
| `meta`                  | 2 KiB in all                                         |
| a page                  | 1,000 files                                          |
| a file kept as a row    | up to 16 KiB; larger ones are files of their own     |
| a set's files together  | none, unless `maxSize`, which the set keeps          |
| a folder of a set       | none, unless `maxFolderSize`, which the handle keeps |
| builds of a set at once | none, unless `builds`, which the handle keeps        |
| builds waiting          | none, unless `maxWaiting`; past it `limit` at once   |
| a `getOrCreate`'s run   | holds its path for 10 minutes unless `timeout` says  |
| a failed build          | not kept, unless `backoff`                           |
| a file not kept         | in the store's memory until its last reader is done  |
| files one write evicts  | 10,000                                               |
| a use a read records    | once an hour, or a thirtieth of `idle`               |

## Search

| What               | Limit or default                                                                            |
|--------------------|---------------------------------------------------------------------------------------------|
| a document         | 1 MiB                                                                                       |
| `setMany`          | 1,000 documents; 16 MiB of JSON                                                             |
| a search's text    | 1 KiB, its first 32 words                                                                   |
| a vector           | 4,096 dimensions                                                                            |
| `limit` + `offset` | 1,000; `limit` is 10; a `total` exact to 10,000                                             |
| a field's weight   | above 0, at most 1,000                                                                      |
| a filter           | 8 conditions, 1,000 values; a statement's rows, the store's memory                          |
| `vectorWeight`     | 0.5                                                                                         |
| a table's index    | the rows of one search's hits, held of the store's memory together, as one `all`            |
| `store.search`     | 1 to 32 indexes; a group's `limit` + `offset` 1,000, `limit` 10; `boost` above 0, default 1 |

## Channels and locks

| What                          | Limit or default                                                      |
|-------------------------------|-----------------------------------------------------------------------|
| a message                     | 1 MiB                                                                 |
| a branch's log                | its newest 1,024 messages or 4 MiB                                    |
| every channel's messages      | 64 MiB of the store's memory                                          |
| a store's subscriptions       | 10,000                                                                |
| a connection's pending output | 8 MiB                                                                 |
| a lock's `wait`               | 10 seconds                                                            |
| a lock's `ttl`, a lease       | 10 seconds in an SDK, 30 in `tinystore lock hold`, 1 second to 1 hour |
| a semaphore's `limit`         | 1 to 1,000                                                            |
| `maxHold`                     | none                                                                  |

## Records and metrics

| What                           | Limit or default                                           |
|--------------------------------|------------------------------------------------------------|
| a stream's `keep`              | 14 days                                                    |
| a logger's buffer              | 1,024 lines, written every second                          |
| a page of events               | 1,000, at most 10,000                                      |
| a list in a records `where`    | 1 to 1,000 values, each at most 4 KiB                      |
| a `top` or a `largest`         | 10 answers, at most 1,000                                  |
| a name's `keep` in metrics     | 30 days                                                    |
| instruments' writes            | 15 seconds, `flush`, a read, and close                     |
| sets of labels per instrument  | 2,000 between two sends, then `__overflow`                 |
| series in a store              | 100,000                                                    |
| an aggregate's answer          | the store's memory; a page, 1 to 100,000 buckets           |
| a metrics query's answer       | the store's memory; a page of a read, 1 to 100,000 samples |
| earlier windows of a `compare` | 1,000                                                      |
| the calls kept of a trace      | 7 days, 100 different ones, the rest summed by method      |

## Nodes

| What                                       | Limit or default                                  |
|--------------------------------------------|---------------------------------------------------|
| a link that has not shown its token        | closed after 10 seconds, or past 64 KiB before it |
| links that have not shown their tokens yet | 64 at once                                        |

## Over the wire

Every SDK sends calls as requests of up to 64 MiB and receives answers of up to 64 MiB. When a message exceeds the 2 MiB frame size, it splits into frames and reassembles cleanly. The engine still commits it once.

- A request past 64 MiB is refused before sending and changes nothing.
- An answer past 64 MiB fails with `limit` (`answer bytes`) on reads. On writes, it fails with `outcome_unknown` because the write already ran.
- Against a server of `0.13` or older, every request and answer is limited to one 2 MiB frame.
- Rust programs call engines directly and do not hit wire frame limits.

## Bounds by name

A `limit` error carries three fields: `limit` (name), `wanted`, and `bound` (in Rust, via `error.fact(...)`). SDKs export matching constants from `testdata/wire/limits.json`. They are `limits` in TypeScript and Go, `tinystore.bounds` in Python (not `tinystore.limits`), and `tinystore::limits` in Rust.

```ts
import { limits } from '@tinyshed/tinystore'

const courses = store.index<Course>('courses', { fields: { name: 1 } })
const most = limits.setManyDocuments.bound
for (let at = 0; at < catalogue.length; at += most) {
	await courses.setMany(catalogue.slice(at, at + most))
}
```

```python
from tinystore import bounds

courses = store.index("courses", Course, fields={"name": 1})
most = bounds.SET_MANY_DOCUMENTS.bound
for at in range(0, len(catalogue), most):
    await courses.set_many(catalogue[at : at + most])
```

```go
courses, err := search.OpenIndex[Course](store, "courses", search.Fields{"name": 1})
for batch := range slices.Chunk(catalogue, int(limits.SetManyDocuments.Bound)) {
	if err := courses.SetMany(ctx, batch); err != nil {
		return err
	}
}
```

```rust
use tinystore::limits::SET_MANY_DOCUMENTS;

let courses = store.index::<Course>("courses").field("name", 1.0).open()?;
for batch in catalogue.chunks(SET_MANY_DOCUMENTS.bound as usize) {
    courses.set_many(batch.iter().map(|(id, course)| (id, course)))?;
}
```

| Constant             | The error's `limit`  | Bound     | What it bounds                                                  |
|----------------------|----------------------|-----------|-----------------------------------------------------------------|
| `VALUE_BYTES`        | `value bytes`        | 1 MiB     | a bucket's value                                                |
| `SETTING_BYTES`      | `setting bytes`      | 16 KiB    | a live setting's change, as JSON                                |
| `CONFIG_BYTES`       | `config bytes`       | 256 KiB   | every change a config keeps                                     |
| `LOCK_WAITERS`       | `lock waiters`       | 10,000    | callers waiting for one lock or semaphore                       |
| `SUBSCRIPTIONS`      | `subscriptions`      | 10,000    | subscriptions to the store's channels                           |
| `JOB_BYTES`          | `job bytes`          | 1 MiB     | a job's payload, result or step's answer, as JSON               |
| `PROGRESS_BYTES`     | `progress bytes`     | 4 KiB     | a run's progress, as JSON                                       |
| `MIRROR_ROWS`        | `mirror rows`        | 100,000   | the rows of a mirror's list, and the rows in its scope          |
| `LOG_ENTRY_BYTES`    | `log entry bytes`    | 1 MiB     | an entry of a log, as JSON or as bytes                          |
| `EVENT_BYTES`        | `event bytes`        | 256 KiB   | one event                                                       |
| `APPEND_BYTES`       | `append bytes`       | 4 MiB     | the events of one append                                        |
| `WHERE_VALUE_BYTES`  | `where value bytes`  | 4 KiB     | a value that a statement of a records `where` gives, as JSON    |
| `SUM_RANGE`          | `sum range`          | 128       | the bits a sum of integers in an aggregate's `stats` is held in |
| `INGEST_SAMPLES`     | `ingest samples`     | 100,000   | the samples of one `ingest`, in one write                       |
| `INGEST_BYTES`       | `ingest bytes`       | 32 MiB    | the samples of one `ingest` with their labels                   |
| `REPLACE_SAMPLES`    | `replace samples`    | 10,000    | the samples of one gauge's `replace`                            |
| `REPLACE_BYTES`      | `replace bytes`      | 4 MiB     | the samples of one `replace` with the series' labels            |
| `TEXT_SAMPLES`       | `text samples`       | 100,000   | the samples of one exporter's text                              |
| `TEXT_BYTES`         | `text bytes`         | 32 MiB    | one exporter's text                                             |
| `SET_MANY_DOCUMENTS` | `set_many documents` | 1,000     | the documents of one `setMany`                                  |
| `SET_MANY_BYTES`     | `set_many bytes`     | 16 MiB    | the documents of one `setMany` as JSON                          |
| `DOCUMENT_BYTES`     | `document bytes`     | 1 MiB     | one document as JSON, or a table's row as its index reads it    |
| `SEARCH_HITS`        | `search hits`        | 1,000     | `offset` and `limit` of one search together                     |
| `SEARCH_TEXT`        | `search text`        | 1 KiB     | a search's text                                                 |
| `FILTER_CONDITIONS`  | `filter conditions`  | 8         | the conditions of one search's filter                           |
| `FILTER_VALUES`      | `filter values`      | 1,000     | the values in the lists of one search's conditions              |
| `FILTER_TEXT`        | `filter text`        | 256 bytes | a text that a filter keeps or asks for                          |
| `VECTOR_DIMENSIONS`  | `vector dimensions`  | 4,096     | a vector                                                        |
| `REQUEST_BYTES`      | `request bytes`      | 64 MiB    | one request from an SDK; 2 MiB to a server of 0.13              |
| `ANSWER_BYTES`       | `answer bytes`       | 64 MiB    | one answer to an SDK; 2 MiB from a server of 0.13               |

Bounds that an option sets have no constant. For the whole store, these are `store memory`, `store memory, now`, and `series in a store`. For one queue or set of files, examples are `waiting jobs`, `waiting builds`, `file bytes`, `folder bytes`, and `set bytes`.

## One clock and error kinds

Every engine reads the store's clock, which is the system's clock unless a test sets one. A test's clock never moves backwards. Events and metrics accept timestamps from `now - keep` up to `now + 10 minutes`. Outside that window, calls fail with `too old` or `too new`.

| Kind                 | Meaning                                              | What to do                   |
|----------------------|------------------------------------------------------|------------------------------|
| `invalid`            | wrong name, option, value, or rule                   | fix the call                 |
| `not found`          | missing item                                         | check name or id             |
| `conflict`           | changed since read, or unique key taken              | read again and decide        |
| `too old`, `too new` | timestamp outside accepted window                    | check clock and units        |
| `limit`              | bound reached; answer refused, never cut             | do less or read a page       |
| `in use`             | another process or holder owns it                    | wait or use the holder       |
| `unavailable`        | busy for now                                         | try again                    |
| `cancelled`          | caller cancelled                                     | nothing                      |
| `closed`             | store closed                                         | open it again                |
| `corrupt`            | stored bytes failed check                            | restore from backup          |
| `outcome unknown`    | commit failed after running; may or may not be saved | read before writing again    |
| `committed locally`  | synchronous home committed without copy confirmation | stands unless that disk dies |
| `lost`               | lease expired while holder worked                    | assume another holder ran    |
| `suspended`          | damaged metrics series set aside                     | check damaged list           |
| `io`                 | OS, disk, or thread failure                          | read the cause               |
| `internal`           | TinyStore fault (or wire `io`)                       | report it                    |

Errors that code can fix also carry a stable `reason` and a fixed `fix` string. The `fix` holds no user data. See [Errors and their fixes](../reference/errors.md).

## Contract promises

Each promise in `CONTRACTS.md` has an id tied to automated tests. These are the ones that programs rely on most.

| Id       | TinyStore promises                                                                 |
|----------|------------------------------------------------------------------------------------|
| DUR-01   | a write that returned success survives the process dying, at the file's durability |
| DUR-02   | a transaction commits all its changes or none                                      |
| DUR-03   | writes grouped into one commit each fail alone, unless one rolls back the commit   |
| DUR-05   | a write whose outcome cannot be known answers `outcome unknown`, never success     |
| DUR-06   | a write is atomic within one file, and across two only when you joined them        |
| DUR-08   | a reader sees one consistent snapshot, every commit whole                          |
| DUR-09   | packing, merging and expiry never change an answer                                 |
| KV-01    | a value comes back bit for bit, or fails `corrupt`, never a plausible wrong value  |
| BLOB-01  | a file appears whole at its commit, or not at all                                  |
| BLOB-02  | a whole read is checked against the file's SHA-256                                 |
| ERR-01   | every failure is one of a few kinds, the same in every engine and language         |
| ERR-02   | an error names what failed and keeps its cause                                     |
| ERR-05   | a call past a bound fails `limit`, naming the bound, and never answers less        |
| ERR-06   | a call that fails `limit` or `invalid` changes nothing                             |
| ERR-07   | damage to one item never stops its neighbours                                      |
| STORE-09 | a read you cancel stops at once, one past its timeout soon after, and frees holds  |
| JOB-01   | a job never runs before its time, and due jobs start in time order                 |
| JOB-02   | a job added in a transaction commits with its rows, or not at all                  |
| JOB-05   | a job whose lease ended runs again, and its stale lease settles nothing            |
| JOB-06   | a step runs once per job, across its attempts                                      |
| KV-11    | `once` runs a key's function once and keeps its answer for the others              |
| LOCK-01  | a key has one holder at a time, given to waiters in order                          |
| LOCK-02  | each lease's fence is larger than every earlier one                                |
| CHAN-02  | a publisher never waits, and a slow subscriber is told what it missed              |
| WIRE-01  | every SDK answers as the Rust core does, embedded, as a sidecar or remote          |
| WIRE-05  | a write whose connection ended before its answer surfaces as `outcome unknown`     |
| WIRE-10  | a read whose client cancels it, or leaves, stops on the server too                 |
| WIRE-11  | an `open` or `connect` you cancel stops at once and keeps no connection            |
| WIRE-13  | a request or an answer past one frame still arrives as one, and commits once       |
| SEC-01   | a read token only reads what the store holds, and makes nothing                    |
| SEC-02   | a remote connection shows its token; a local server proves itself to its client    |
| SEC-03   | an encrypted bucket's file shows no value                                          |
| SEC-06   | no other user of the machine reads `SERVE` or connects to a local server           |
| BAK-02   | a restore checks every byte, and leaves nothing when it fails                      |

## What TinyStore does not promise

| Id     | Not promised                                                                                      |
|--------|---------------------------------------------------------------------------------------------------|
| NOT-01 | a write across two files is not atomic, unless you opened one engine inside the other's file      |
| NOT-02 | channels deliver at most once, in memory: a message nobody hears, or before a restart, is gone    |
| NOT-03 | locks live in the memory of the process that holds the store, and do not coordinate two stores    |
| NOT-04 | a copy's reads are stale by its lag                                                               |
| NOT-05 | a promotion made while the old home still writes may lose what the old home took after it         |
| NOT-06 | `committed locally` means no copy held the write, and a failover may lose it                      |
| NOT-08 | `ingest` refuses a new value behind what a series packed; only a gauge's `replace` changes it     |
| NOT-09 | a log line that finds its buffer full is dropped and counted                                      |
| NOT-10 | a vector search with `recall` may miss some of the exact best                                     |
| NOT-11 | nothing before `v0.1.0` is compatible: formats, schemas and the protocol change without migration |
| NOT-12 | events of one time that v0.1.0 packed keep its order, not always the order they were appended     |

## See also

- [How it works](how-it-works.md): writer grouping, memory budget, and checkpoints.
- [Errors and their fixes](../reference/errors.md): every `reason` and its `fix`.
- [Wire protocol](../wire.md): frame codes and transport rules.
