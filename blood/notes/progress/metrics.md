# metrics

All seven slices of the brief are done, and `delete` and `damaged` besides.
`check.sh metrics` is green: 146 tests. `check.sh compress`: 16.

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
  rows differ, almost all of them with a zstd frame inside. The two zstds make
  frames of slightly different length, and that can also tip which way of packing
  is the shortest. The numbers of rows are equal.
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

## Left

What is in `gaps.md`. The next piece would be pages of an aggregate.
