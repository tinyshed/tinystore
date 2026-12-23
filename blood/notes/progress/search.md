# search

All seven slices of the brief are done. `check.sh search` is green: 82 tests,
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

28 more are new here.

Eight mistakes put into the code by hand, one at a time, are all noticed.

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
  writes 64), directories kept between searches, blob handles, and reading codes
  into one buffer: `bytes_at` makes a new one for every row of a scan.
