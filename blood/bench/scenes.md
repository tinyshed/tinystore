# What we measure

Two programs, `bench/rust` and the package beside it in Blood, run the same scenes on the same
made-up data. `bench <scene> <directory> [callers]` runs one scene and prints
one line of JSON. Scenes that read expect the scene that fills to have run.

## The data

One generator for both, SplitMix64 from the seed 42, so both sides get the very
same bytes. `pick(n)` is the next number modulo `n`.

- **A word** is `w` and a number from 0 to 19,999. Small numbers are more
  common, as in a real text: `pick(pick(20000) + 1)`.
- **A key** is `user-` and six digits.

## The scenes

| Scene            | What it does                                                               |
|------------------|----------------------------------------------------------------------------|
| `start`          | open the store and kv, read one key, close                                 |
| `kv-fill`        | 100,000 keys with values of 100 bytes, by 64 callers, durability `os`       |
| `kv-get`         | 200,000 reads of random keys, split between the callers                    |
| `kv-get-big`     | 20,000 reads of values of 8 KiB, 1,000 keys                                |
| `kv-set`         | random keys set to 100 bytes for 5 seconds, durability `full`               |
| `kv-set-os`      | the same with `os`: no wait for the disk, so the code itself shows          |
| `records-append` | 200,000 events, 100 a call, then packing                                   |
| `records-one`    | events one a call for 5 seconds, durability `os`                            |
| `records-list`   | 200 pages of 100 events where `status` is 500                              |
| `records-count`  | 20 counts of the events where `status` is 500                              |
| `metrics-ingest` | 100 gauges, 20,000 samples each 10 s apart, 100 samples of a series a call, then packing |
| `metrics-read`   | 200 reads of one series over 6 hours                                       |
| `metrics-sum`    | 20 sums over every series, a bucket an hour                                |
| `search-fill`    | 20,000 documents, a title of 6 words and a body of 60, 500 a call           |
| `search-one`     | 2,000 searches of one word, 10 hits                                        |
| `search-three`   | 1,000 searches of three words, 10 hits                                     |
| `search-typo`    | 300 searches of a word with one letter wrong                               |

An event is `request` at info with `status` (500 once in 50, else 200), `ms`
(0 to 999) and `path` (`/p/` and 0 to 99). A sample is a slow wave with two
decimals: `round(50 + 40·sin(i/500 + series) + pick(100)/50, 2)`.

## What a line says

`scene`, `ops`, `seconds`, `per_second`, `p50_us` and `p99_us` of one call,
`peak_kb` (the process at its largest, `VmHWM`), `rss_kb` (at the end),
`file_bytes` where the scene fills, and `check`: a number both sides must agree
on, such as a sum or the hits found. **If the checks differ, the times mean
nothing.**
