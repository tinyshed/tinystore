# Benchmarks

These numbers compare TinyStore with PostgreSQL, Redis, MinIO, VictoriaMetrics, and Loki on one Linux container. The `0.1.0` round ran the workload tests, and `0.4.0` re-measured idle usage.

## At rest

| At rest                   | TinyStore | The five services                                                         |
|---------------------------|-----------|---------------------------------------------------------------------------|
| memory, every engine open | 16.7 MiB  | 402 MiB: Loki 133, PostgreSQL 126, MinIO 109, VictoriaMetrics 26, Redis 9 |
| ready after start         | 0.135 s   | 15.4 s, Loki's; PostgreSQL 0.07 s, MinIO 0.38 s                           |
| CPU per minute of rest    | 0.01 s    | 0.55 s                                                                    |
| processes                 | 1         | 5 servers, PostgreSQL's background workers and backends among them        |

Embedded in Bun, TinyStore adds 19 MiB above Bun alone (38 MiB). See the [at-rest report](https://github.com/tinyshed/research/blob/main/tinystore/reports/at-rest-2026-10-27.md).

## Mixed application workload

Each request reads a session and a note, logs a line, and increments a counter. One in ten updates the note and queues a job. One in fifty uploads a 16 KiB file. Every write syncs to disk before returning.

| Requests per second | TinyStore | In process | The five services |
|---------------------|-----------|------------|-------------------|
| 1 client            | 756       | 788        | 2,000             |
| 8 clients           | 3,700     | 4,000      | 8,800             |
| 64 clients          | 26,000    | 28,000     | 15,000            |
| 256 clients         | 47,000    | 39,000     | 21,000            |

| At 64 clients            | TinyStore | In process | The five services |
|--------------------------|-----------|------------|-------------------|
| p99 latency              | 24 ms     | 24 ms      | 23 ms             |
| memory, program included | 205 MiB   | 196 MiB    | 878 MiB           |
| CPU per request          | 127 µs    | 86 µs      | 191 µs            |

## Single engines

**KV** (128-byte values, 100,000 keys):

| Calls per second              | TinyStore | In process | Redis   | Valkey  |
|-------------------------------|-----------|------------|---------|---------|
| a read, 1 in flight           | 11,000    | 141,000    | 20,000  | 20,000  |
| a read, 64 in flight          | 217,000   | 352,000    | 357,000 | 355,000 |
| a synced write, 64 in flight  | 12,000    | 12,000     | 9,700   | 9,900   |
| an `'os'` write, 64 in flight | 29,000    | 29,000     | 189,000 | 192,000 |

A synced write compares with Redis `appendfsync always`, and an `'os'` write with `everysec`.

**SQL** (100,000 rows):

| Calls per second     | TinyStore | In process | PostgreSQL |
|----------------------|-----------|------------|------------|
| a row by its key, 1  | 6,900     | 32,000     | 11,000     |
| a row by its key, 64 | 136,000   | 180,000    | 27,000     |
| an insert, 1         | 342       | 363        | 599        |
| an insert, 64        | 12,000    | 14,000     | 18,000     |
| an insert, 256       | 26,000    | 33,000     | 20,000     |

**Files** (16 KiB and 1 MiB):

| Calls per second | TinyStore | In process | MinIO  |
|------------------|-----------|------------|--------|
| read 16 KiB, 1   | 5,100     | 17,000     | 2,500  |
| read 16 KiB, 64  | 21,000    | 30,000     | 36,000 |
| write 16 KiB, 64 | 2,800     | 2,800      | 606    |
| read 1 MiB, 16   | 472       | 990        | 2,700  |
| write 1 MiB, 16  | 425       | 495        | 276    |

**Metrics** (26M samples, TSBS DevOps) and **Logs** (2.6 GiB, LogHub):

| Metrics                     | TinyStore | VictoriaMetrics | Prometheus |
|-----------------------------|-----------|-----------------|------------|
| bytes per sample on disk    | 1.00      | 0.71            | 1.58       |
| samples ingested per second | 1.4 M     | 2.1 M           | 50,000 [1] |
| memory after ingest         | 15 MiB    | 258 MiB         | 104 MiB    |
| `cpu-max-all-8`             | 2.2 ms    | 4.3 ms          | 14 ms      |
| `double-groupby-1`          | 0.3 ms    | 0.5 ms          | 2.3 ms     |

[1] Through Prometheus' backfill.

| Logs                            | TinyStore  | Loki      | zstd -19 of the text |
|---------------------------------|------------|-----------|----------------------|
| on disk, share of the text      | 14.2 %     | 19.3 %    | 5.5 %                |
| lines ingested per second       | 0.8–2.2 M  | 136–276 k |                      |
| memory, HDFS's 11 million lines | 18 MiB     | 1,285 MiB |                      |
| the newest 100 lines            | 0.1–0.3 ms | 2–122 ms  |                      |
| count a rare word, BGL          | 1.3 s      | 15 s      |                      |
| count a rare word, HDFS         | 3.1 s      | 1.4 s     |                      |

## Where TinyStore loses

- **Few concurrent writers.** One to eight clients writing two engines sync two files. Use `db.queue` to commit rows and jobs in one file.
- **Unsynced KV writes.** `'os'` stops at ~29,000/s while Redis reaches ~190,000/s.
- **Large files.** MinIO reads 1 MiB files 5.7× faster than TinyStore's server (2.7× in process).
- **Metrics on disk.** VictoriaMetrics uses 0.71 bytes per sample versus TinyStore's 1.00.
- **Word counts over many lines.** On HDFS's 11 million lines, Loki counts a rare word in half the time.

## Test environment

AMD Ryzen 7 7700 (8 cores, 16 threads) under Docker Desktop on WSL2, Linux container (~3 ms sync). Bun 1.4.2, `@tinyshed/tinystore@0.1.0`, and Rust crate `tinystore` `0.1.0`.

Each figure is the median of three passes, or two for logs and metrics. Memory is PSS of every process, sampled ten times a second. Full method and raw data: [release-2026-10-23.md](https://github.com/tinyshed/research/blob/main/tinystore/reports/release-2026-10-23.md).

## See also

- [How it works](how-it-works.md): grouped commits and the memory budget.
- [Limits and promises](limits-and-promises.md): durability and bounds.
- [Connect](../start/connect.md): `db.queue` and open modes.
