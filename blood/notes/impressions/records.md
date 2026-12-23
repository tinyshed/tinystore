# Writing records in Blood

Written after the seven slices, by a model that learned the language from the skill
that same night. The engine is 5200 lines, its tests 3400.

## Took one try

- **The columns of integers.** Rice codes, dictionaries, trends, all with the Rust's
  bytes. Wrapping sums have names of their own, so where
  Rust says `wrapping_sub` there is `wrapping_sub` here.
- **Damaged rows.** 40,000 of each kind with a checksum that fits. None stopped the
  program, although every overflow would. `compress.Reader` notes the first problem
  and gives zeros, and that carries over to everything built on it.
- **The exchange with the Rust.** The first full run already printed the same 11,794
  events on both sides. What was wrong was my program that compared them.

## Took more

- **Views of strings in a list.** I wanted a list of views, to write a column without
  copying its texts. `for value in values { views.push(value) }` ends in "LenderKilled:
  lender was overwritten or dropped while a loan was live". I tried an index, a slice,
  a binding, `is .Some(one)`. What works is a function that returns what it is given,
  `lent(value)`. It has a file of its own now, with a comment that says why.
- **Opening a block and narrowing it in one function.** The result borrows the bytes,
  the function also changes the expander, and the compiler ties the two together.
  Twice I wrote the short version, twice I had to split it again. So `open` and
  `narrow` are two steps everywhere.
- **Conditions.** An enum with a list in two cases and a text in one is what I would
  write in Rust. Lending the list out of a `match` was refused. Now it is a flat
  struct with a small enum in it, and one of its fields is always empty.
- **Names are one per package**, those of tests too. `Window` in the checks and
  `Window` in the reads collide, and so did `HOUR` in two tests.

## Messages

- Best: "expected `std.Vec<u8>`, found `[u8]`", with the place and nothing else, and
  the one for a missing `?` that lists three ways to handle a failure.
- Good: "BorrowedReturn" and "view_escapes" say what to write instead.
- Worst: "LenderKilled" has no hint, and comes from the step after `check`. A green
  `check` is not the end.

## Where it made the code better

- **What a function touches is in its signature.** The files under `rows/` and
  `columns/` need nothing, and one sees it. In `segments/` all that says
  `needs { sqlite.Lib }` is a function that goes to the file. Decoding while the file
  is open for reading would stand out.
- **Writes as values.** Six kinds of writes on one page, `writes.blood`. A test writes
  a merge by hand to see what happens if a segment changed meanwhile.
- **`provide` with a clock that stands still.** A stream that keeps a day, packed and
  expired, is a test of ten lines that takes milliseconds.

## Where it did not help

It did not notice my worst bug: a table kept between two looks at the file, under an id
that means something else after a merge. Nothing in the types says "only as long as this
snapshot". I found it by reading, and then found the same in the Rust.

## Missed from Rust

- Methods in a chain. `api.list().filter(…).newest().page()` reads better than a
  struct with five fields. After my fights with views I did not try a value that
  borrows the stream and grows. The struct is easier to pass around, though.
- `impl Iterator`. `RowWalk` has `start`, `next` and `end`, and whoever forgets `end`
  keeps a statement open. `defer` on the next line is the habit.
- Tests in a module of their own.

## Would take back to Rust

- `needs` for the file: a function that decodes could not read by mistake.
- One `enum Write` instead of closures.
- Everything a package must pass, compiling and 159 tests included, in eleven seconds.

## The next engine?

Yes, for this kind: bytes, tables, clear steps. Most of the time went into the
engine, not into the language, and what I fought was always the same thing, views in
lists. I would not choose it yet where a wrong lifetime has to be found by the
compiler or not at all, because its checks have two stages that disagree now and then.
I would first want the message of the second stage to be as good as those of the first.
