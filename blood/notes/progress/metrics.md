# metrics

All seven slices of the brief are done, and `delete` and `damaged` besides.
`check.sh metrics` is green: 159 tests. `check.sh compress`: 16.

## Works

- **compress**: see `compress.md` beside this.
- **The codec**: runs, block values, clocks, summaries, directories, heads. A
  clock of version 1, as v0.1.0 wrote it, reads.
- **`ingest`**, whole or not at all. A history longer than a head is packed on the
  way. A batch sent twice changes nothing, packed or not.
- **`maintain`**: packs heads into blocks, merges groups, removes what is too old.
- **`read`** with pages, and **`latest`**.
- **`aggregate`**: count, sum, avg, min, max, delta, increase, rate, first, last;
  `every`, `by`, `without`, `skip_nan`, `fill`. Whole blocks from their summaries.
- **`delete`** a series, and **`damaged`**, the ones whose bytes no longer read.

## Files of the Rust

`sh /src/blood/metrics/exchange/run.sh`, well under a minute. Both sides write the
same samples in 32 series: eight kinds of values, random bits among them, on four
kinds of times. In between they pack and expire. Then:

- 9 of the 12 tables have the same rows. In `heads`, `groups` and `payloads` some
  rows differ, because the two zstds make frames of slightly different length. That
  can also tip which way of packing is the shortest, and a directory without a
  frame still says how long its payloads are. The numbers of rows are equal.
- Each reads the store of the other, goes on writing and packing there, and reads
  again: 1128 lines of answers from `read`, `latest` and `aggregate`, the same bit
  for bit each time.

One difference on purpose: the new series of one call get their ids in the order
you gave them, and in the Rust they do not. So a read may list the same series in
another order. The exchange sends the first samples of each series alone.

## Decided

- Samples travel as two columns, `times` and `values`, not as a list of pairs.
- Names are settled inside the write that ingests. Only what this program said
  about `keep` lives in memory.
- Counters of labels and names are written once for each ingest.
- A read copies up to 500,000 samples out of the file, ends its transaction and
  unpacks them after. One series may be cut between two such portions.
- An increase is the last sample less the first, plus the value before each
  restart. A test holds it to adding every step.
- Damaged bytes: 2000 tampered rows for each decoder in every test run, with a
  checksum that fits. 20,000 each went through once.

- 29 mistakes put into the code by hand, one at a time: the tests noticed 21 at
  once. Four needed a new test or assertion, which they have now, and one was in
  a check that could never fail, which is gone. The other three only change how
  much is read, not the answer.

## After the review

Neon read all of it, `reviews/metrics-neon.md`. Each fix of 1 to 4 has a
test that fails without it. What was done for 5 and 6 changes no answer, so the
tests from before hold it, and nothing was measured.

| Finding                                      | What became of it                                                   |
|----------------------------------------------|---------------------------------------------------------------------|
| 1.1 two series mixed between portions        | fixed                                                               |
| 1.2 samples past `to` after 64 groups        | fixed                                                               |
| 1.3 a `next` with garbage reads from 0       | fixed: `Invalid`                                                    |
| 2.1 `maintain` never ends                    | fixed: a suspended series is not packed                             |
| 2.2 a healthy series suspended by a race     | fixed: `Conflict`, and one `maintain` at a time                     |
| 2.3 a failed ingest takes another's `keep`   | fixed: a keep is remembered once it is saved, new ones take turns   |
| 2.4 a full head refuses a batch it has       | fixed: samples it already has take no room                          |
| 3.1 least and greatest of a counter's block  | fixed: the Rust's                                                   |
| 4.1 overflow at the ends of time             | fixed                                                               |
| 4.2 a missing head reads as empty            | fixed: `Corrupt`, for a missing state too                           |
| 4.3 two damaged forms were taken             | fixed: steps for one time, a unit of 0, no change                   |
| 4.4 queries that are not checked             | fixed. The Rust lets an empty name pass and finds nothing           |
| 5.1 a statement for each payload             | done: one statement for a portion                                   |
| 5.2 a read of the file for each group        | done: one walk over all groups                                      |
| 5.3 the pool asked for each series           | done: once for each call                                            |
| 5.4 needless statements of an ingest         | in part: series are counted only when there is a new one            |
| 5.5 needless copies                          | done: all three                                                     |
| 6.1 savepoints in `write.blood`              | done: `Connection.nested`                                           |
| 6.2 names                                    | done: `BucketSorter`, `GroupSums`, `aggregation.blood` on its own   |

Left of 5.4:

- **Reading a new series back** from the file after writing it. To build its state
  here we would write down the defaults of the schema a second time.
- **Finding each name** on every ingest. A cache would have to follow every change
  of a name, a delete and a failed write included. It is one lookup by an index.

## Left

What is in `gaps.md`. The next piece would be pages of an aggregate.
