# Writing kv in Blood

Written right after the seven slices, by a model that learned the language from
the skill that same night.

## Took one try

- The SQL functions, about 400 lines, compiled the first time. `defer
  select.reset()` right after the query is hard to forget.
- The first 32 tests of buckets and pages, most over a real file, were green the
  first time they compiled.
- A test moves the clock with `std.sys.Clock.Test.advance(minutes(20))`. No clock
  is passed around anywhere: a function says `needs { std.sys.Clock }`.

## Took more

- **`take`.** I put a function into the write that checks the row. "field
  `Take.reads`: a closure" was reported at `Kv.open` and four more places that
  only mention the file's type. Threads cannot share function values, so I
  changed the design: read, then delete at that version. It is better now.
- **A list of runs with channels.** `Map` wants values that can be thrown away,
  and a channel's end cannot. `Vec` works, with functions of its own:
  `push_linear`, `new_linear`, `drain_with`.
- **An error type of the caller's own.** `run<V, E>(work: () -> V fails E)` cannot
  tell `E` when the work never fails. I gave up and use `base.Error`.
- **A fixture that closes and opens again.** `errdefer f.close()` counts as a move,
  so `f.reopen()` after it is refused. Errors before it are kept with `try` and
  raised after.

## Messages

- Best: "inferred struct literal (or labeled call argument): .. pass a
  plain positional argument", "closure parameter 1 expects `move`; write
  `{ move count => .. }`". They say what to type.
- Worst: without `ffi: Ffi {}` in the manifest every test that opens a store is
  refused, with the same half a screen for each. The hint is right but comes last.

## Where it made the code better

- **A `Tx` that owns the connection.** `Tx { c: move c, kv }`, run the caller's
  code, `c = move back`. The compiler makes sure it comes back on every path. It
  worked at the first try.

- **Writes as values.** All of kv's changes are one enum of eleven cases and one
  `match`. In the Rust they are closures in the files of each handle.
- **Overflow stops the program.** Rounding 292 years up to a millisecond
  overflowed. A test hit it and named the line. A Rust release build
  wraps such a sum and goes on.

## Missed from Rust

- A transaction that a bucket can hold on to. A struct cannot have a `mut` field:
  "mutability goes before the parameter name". So the `_in` functions repeat
  every signature once more.
- Short signatures. `needs { sqlite.Lib, std.sys.Clock } fails { base.Error }`
  stands on almost every function and pushes most of them past 120 columns.

## Would take back to Rust

- `needs` for the clock and the disk.
- The check itself: seconds from an edit to all the tests.

## The next engine?

Yes, for an engine like this one: rows, a few rules, small functions. The
language kept me out of trouble with the connection and the locks, and I never
debugged a crash. I would hesitate where the design wants stored callbacks or
background work, since both had to be designed around here.
