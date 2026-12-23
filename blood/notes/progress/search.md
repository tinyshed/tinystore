# search

All seven slices of the brief are done. `check.sh search` is green: 102 tests,
three of them with eight seeds each.

## Works

- **Words**: normal form, lower case, accents, Unicode's word rules, pairs for
  Chinese, Japanese and Thai, Russian stems. 400,000 random texts gave the same
  words as the Rust's analyzer; 300 of them are a test.
- **Postings, blocks, directories, runs**: the Rust's bytes.
- **Set, set_many, delete, get**, fields with weights, settings changed on open.
- **Search by words**, skipping blocks and documents that can't get in.
- **Filters**: `Eq`, `In`, `Missing`, `Range`, `Or`, `And`.
- **`maintain`** merges ten segments of a size and purges; **`optimize`** makes
  one segment.
- **Misspelt words**, **vectors** without clusters (`index.nearest`).

## Files of the Rust

`sh /src/blood/search/exchange/run.sh`, about half a minute. Both sides make the
same 2000 sets and 160 deletes, with a full merge in between. All 19 tables have
the same rows; only the order of keys inside JSON differs. Then each side changes
and searches the store of the other: 300 searches by words, filters and vectors
give the same hits, corrections and scores to six digits.

## Tests

The Rust has 222 in `search/`, 108 of them in the files ported here. 54 of those
run here under the same name, 54 do not:

- a few run under another name, such as the big one against the model, which here
  says "merging" and not "packing";
- most belong to prefixes, rebuilds, words and a vector together, layouts, totals
  and dropping an index, or are timings;
- the rest are one by one in `gaps.md`.

48 more are new here, 20 of them from the review.

Mistakes put into the code by hand, one at a time, are all noticed: eight before
the review, six after it (two of those the same as before).

## Decided

- **For the bench: the Rust's `maintain(&store)` is `optimize()` here.** Our
  `maintain()` is what the Rust does in the background every ten seconds. After
  `search-fill` call the same on both sides, or the searches read other files.
- **The words of a whole batch are counted together**, before the writer is
  taken. The writer gets each word once, sorted, and numbers instead of texts.
- **Only characters that may change go through NFKC**, with their neighbour. A
  Russian text with one stress mark is not composed again as a whole.
- **The dictionary for misspelt words is a sorted list** with a table of edits,
  not an automaton. Words that begin alike share the work.
- **A field added to an index with documents is refused.** The Rust reads them
  again beside the old index; that part is not ported.
- **A run is read whole**, 32 KiB, though a search may need one block of it. The
  Rust reads the block's bytes alone, through SQLite's blob handles. Ours need
  one more C function in `sqlite`.

## Left

- Nothing of the brief. Speed was not measured, as the brief asks.
- If speed is wanted, I would look first at: many pieces in one `insert` (the Rust
  writes 64), directories kept between searches, and blob handles.

## After the review

`notes/reviews/search-neon.md`, by its numbers. "Failed first" means that a test
failed before the fix.

1. **Fixed.** A purge begins a new run when the next block's place no longer fits
   16 bits. The test builds one word in 230,000 documents. Failed first.
2. **Fixed.** Maintenance leaves an index with lists from before the migration
   0002 alone. Failed first.
3. **Fixed.** Merges and searches drop documents that are gone before they read
   lengths. Failed first.
4. **Fixed.** A document with zero points is never found, with a filter or
   without, and the subtraction stops at 0. Failed first.
5. **Fixed at the source, not with `saturating_add`.** A block's bound is at most
   2.3 or the row is damaged, and `most_points` never goes past what the formula
   can give. Then no sum can overflow. Tests of both.
6. **Fixed, all five.** `rows/numbers.blood` reads counts and document numbers,
   and refuses what can't be. A piece, a block and a vector's cosine are checked
   once, when they are read. The tests are in `damage_tests.blood`, with the one
   for 5. All eight failed first.
7. **Fixed.** A document that a later one of the same call replaces is checked
   too. Failed first.
8. **Fixed.** `Eq` and `In` refuse NaN and infinity. Failed first.
9. **Fixed.** A dictionary knows its fields. Another opening with other fields
   makes a new one. Failed first.
10. **Fixed.** One lock, a full cache starts again with the new keys, and only new
    keys are counted. Failed first.
11. **Nothing to do.** The review found no bug. The rare Cyrillic blocks stay with
    Cyrillic.
12. **Speed.** Not measured.
    - Done: a word's key and pieces are read once, also for a misspelt word. A
      word under five letters never makes a dictionary. The documents gone are
      kept between searches by `gone_version`. `set_many` moves ids, values and
      words where it copied them. Runs and vector codes are read into one buffer,
      with the new `Statement.bytes_into` in `sqlite`. A search with no known word
      makes no buffer of sums.
    - Left, more code than it seems to save: see `gaps.md`.
13. **Fixed.** The SQL of `find/snapshot.blood` is in `rows/indexes.blood`. The
    caches are together in `caches/`, and a search takes one `Caches`.
    `rounded_up` has a file of its own. The `s` in `purge.blood` is renamed.

After all of it `exchange/run.sh` says the same as before: 19 tables with the same
rows, and the same answers on both sides.
