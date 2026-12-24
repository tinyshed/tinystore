# records

All seven slices of the brief are done, and the review is worked in.
`check.sh records` is green: 185 tests.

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

53 more are new here. Three of them say the most:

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

## After the review

`notes/reviews/records-neon.md`, by its numbers. "Failed first" means that a test
failed before the fix.

1. **Fixed.** `read_shared` refuses a shape that has whole fields and columns. Failed
   first. Damaged rows of a segment with whole fields are tried too now.
2. **Fixed.** A segment of only holes has no blocks. Failed first.
3. **Fixed**, with `rem_floor`. Failed first.
4. **Fixed.** A read remembers a damaged row, and a count of a range that has one goes
   window by window, which fails as a page does. The test asks what the Rust's asks.
   Failed first, for a block, a head row and a segment's own row.
5. **Fixed.** A time before 1970 is `TooOld`. Failed first.
6. **Fixed.** A pass asks whether a row is too old, not how many events it has. Old
   notes leave too. Both failed first.
7. **Not a bug.** A full page may have a `next` that leads to an empty one. To know
   better it would read on for one more match, maybe to the end of the range.
8. **Fixed.** Failed first.
9. **Fixed in one place.** `tables/numbers.blood` reads every count, weight and size
   and refuses what can't be. The test tries ten damages, and before the fix the
   first one ended the program. It also found that a walk over rows that failed at its first row left its
   statements open, so that the next read failed too. Fixed.
10. **Fixed.** `maintain` merges every stream with four small segments, not only those
    it packed. A stream that fails stops no other, and its error comes at the end. All
    failed first.
11. **Fixed.** `late.blood` keeps the head row's id with the newest time, so it does not
    matter who reports first. The id written twice failed first. The race has a test of
    each order, which I could only write with the fix.
12. **Fixed, all three.** Failed first.
13. **Done, not measured.** No copy of an expanded text, no label for an event that is
    fine, no lists for parts that no event has, one pass over the fields for all
    columns, one copy less for texts in a row, no clone of a stream's name. `top` looks
    for a message first and stops when every event has its value.
14. **Fixed.** `rows/block_values.blood` has what `top` reads. Everything that reads a
    block allows its bytes itself, so no caller can forget it. One function writes JSON
    strings, `json_string`, with a test of the escapes. `steps_of` is no longer `priv`.

Then I broke the new code by hand in twelve ways. Eight were noticed at once. One showed
that a count did not fail over a damaged segment row, see 4, and three needed a test.

`exchange/run.sh` after all of it: the same, three times. What of this is in the Rust
too is in `rust.md`, and `exchange/rust-findings/run.sh` shows it.
