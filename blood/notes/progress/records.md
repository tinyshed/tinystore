# records

All seven slices of the brief are done. `check.sh records` is green: 159 tests.
About 5200 lines of engine and 3400 of tests.

## Works

- **Append**: a list is one write, all or nothing. Ids, the window of accepted
  times, late events in a head of their own.
- **`maintain`**: removes what is too old, packs heads into segments, merges small
  segments.
- **`page`** of a stream or of all: ranges, both directions, names, level, trace,
  conditions, text, `next`.
- **`count`** and **`top`**. A count of a range reads only the rows the range cuts.
- **Bytes**: everything new is written in the newest version. Blocks 2 to 5, head
  rows 1 and 2, segment rows 1 and 2 are read. Uncompressed rows are the Rust's,
  byte for byte. Compressed ones differ inside the zstd frame.

## Files of the Rust

`sh /src/blood/records/exchange/run.sh`, under a minute once it is built. The Rust
writes 12,000 events of every shape in three streams and deletes some, which
leaves holes. Blood copies them to a store of its own. Then each goes on with the
store of the other, appending, packing and merging. After each step both print
every event, 11 counts and 22 lists of most frequent values:

- on a store of the Rust: the same, 12,432 lines
- on a store of Blood: the same
- after each went on with the store of the other: the same, 13,032 lines

A smaller store of the Rust is kept in `testdata/today.db` and read by the tests,
as is the file of v0.1.0. `run.sh keep` makes the first one anew.

While comparing I found a bug in the Rust: `top` and aggregates count events twice
while segments merge. See `rust.md`; `exchange/double-count/run.sh` shows it.

## Tests

The Rust has 276 in `records/`. 132 run here under the same name.

| Not here | Why                                                                         |
|---------:|-----------------------------------------------------------------------------|
|       98 | in files that are only about what is left out                               |
|       46 | one by one or by their part in `gaps.md`, some here under another name      |

27 more are new here. Three of them say the most:

- `random reads find what a plain list of all events holds`: 200 random appends and
  1000 random reads, whatever was packed and merged in between. Once with 700 appends
  and 3500 reads, and with two other seeds.
- the damaged rows: 3000 of each kind with a checksum that fits, 40,000 once.
- `a merge between two windows of a read changes nothing the read finds`. I had
  that bug, see below.

30 mistakes put into the code by hand, one at a time: 25 were noticed at once. Four
needed a new test, which they have. One changes nothing.

## Decided

- **`Query` is one struct** with everything optional, instead of a chain of calls.
  `page`, `count` and `top` all take it.
- **Values are compared as JSON text**, as the Rust does: `42` is not `42.0`.
- **`top` counts strings by what they say**, however they are escaped, but numbers as
  they are spelled. The Rust makes `1.0` and `1.00` one value.
- **A window reads its segments' shared rows itself** and never keeps them for the
  next window. I kept them first, to save time. A merge between two windows writes
  the row anew under the same id, and the read then failed as damaged.
- **A count that would copy more than 16 MiB at once** goes window by window. That
  happens when deletes left holes in most blocks.
- **Damaged rows are remembered in memory** and passed over by packing and merging.
  The Rust logs them and can drop them.
- **Dates inside texts** are taken out and stored as differences, as in the Rust.
  It is the least obvious code here: begin with the comment in `columns/stamp.blood`.

## Not checked

- Speed. I ran no benchmark.
- How much memory a page or a pack takes at most.
- A disk that fills up.

## Left

What is in `gaps.md`. The next pieces would be `largest` and aggregates, on top of
`scan` in `reads/count.blood`.
