---
name: slow-read
description: Use when a read, a count, a top or an aggregate of TinyStore is slow or meets a bound, when adding a call that reads more than a few rows, and when adding or moving a bound a call meets - the rule on bounds, the walk's two layers, the order in which a read is made cheap, the tests that hold its answer and its cost, how to measure it, and the traps each step has already hit.
---

# Making a read cheap, and keeping it right

Issues #123 to #126 were one habit: a bound on a call's work, a page as the
way past it, and every call written by hand against its storage. This skill
is what replaced the habit and what the work that replaced it cost to learn.
The design and its measurements are research's `tinystore/plan/walk.md`.

## The rule

- **A call is bounded by what it holds, never by what it does.** No bound on
  the series, the samples or the rows a call reads: work is cancelled, not
  cut. What a call holds it reserves of the store's memory, in bytes.
- **A page's size is the answer's.** A list in an index's order pages by its
  key. A computed answer is whole or a stream; a page of one never shrinks
  with what it cost to compute.
- **A bound is a `Limit` of `limits.rs` and nowhere else**, with its kind:
  the compiler refuses one made in an engine. The test's list `LEAVING`,
  the bounds on work, on memory of their own and on an answer, only
  shrinks. If you want to add to it, the call is missing a walk.

## Which layer

| The storage                                    | Use                                     | Why                                                       |
|------------------------------------------------|-----------------------------------------|-----------------------------------------------------------|
| whatever a statement gives, sql                | `walk::reads`, `Reads`                  | SQLite is the executor; the walk owns parts and snapshots |
| rows that say what they hold, records, metrics | `walk::fold`, `Source` and `Fold`       | a stretch from its row's facts, or from its bytes         |
| a ranking, search                              | neither                                 | a best-k passes postings over by their bounds             |
| a write that must be whole                     | neither: one commit, bounded as an item | pieces would leave it half done                           |

A `Source` is written once a storage, a `Fold` once a call. A source calls
back with each stretch: a statement's rows borrow their statement, so it
cannot return them.

**A stretch is what must come from one snapshot.** In records it is a row.
In metrics it is a whole series, `metrics/snapshot/walked.rs`: packing or a
`replace` between two snapshots of one series would repeat a sample or read
as damage, and a read that meets damage suspends the series, which writes.
What is found before the walk, a query's series, may be gone by its
snapshot: pass it over, never fail it.

**A page of a computed answer is a walk of its own stretch of the range**,
`metrics/counting/paged.rs`: one item more than the page has left, then
twice the stretch before, so that dense data is read once and sparse data
no more than twice. Cut a group only where the walk met an item past the
page: a group that says `more` with nothing after it has the next group
joined into it by whoever walks the pages.

## The order in which a read is made cheap

Take the first step that applies, measure, and only then the next. Each was
worth this much on 438,000 log lines, Windows, one run:

| Step                                                                 | A count | An aggregate by a field |
|----------------------------------------------------------------------|--------:|------------------------:|
| every event built whole                                              |  670 ms |                  790 ms |
| 3. events built of the parts the call asks alone (`Asks`)            |         |                  244 ms |
| 2. a block's columns, each different value read once, no event built |         |                   76 ms |
| 1. a row's own facts, no byte of it read                             |  0.4 ms |                         |

1. **From what a row says of itself.** Look at the table and its covering
   index before the decoder: `blocks.count`, a block's summary. A fact is
   trusted only while it is exactly what the bytes would give. For a
   block's count that is four conditions, each a test: the range holds the
   row whole; its stream still keeps its first event; no delete left a hole
   in its segment, since a block's count goes on counting its slots; no
   read met it damaged. A fact may sit on another row, as a segment's
   holes: that is the source's to look up, once a segment.
2. **From columns, with no item built.** Read the columns the call asks,
   and each different value once a block: the allocations a built event
   costs are most of its time. Only where the columns decide what the read
   keeps exactly; anything they only may hold goes to step 3.
3. **Built of the asked parts alone.** The old path with fewer columns
   expanded. Two to three times, cheap to write, and its answers are the
   old code's.
4. **Whole**, where the answer is the item: a list, a page, a tail.

## What a value of a key is, in records

A step that reads less must give what `value_of` gives of a whole event.
Each line has broken a fast path once:

- `stream`, `name` and `level` are the event's own, before a field so named.
- `message` is the event's message, else a field's or a context's.
- A field's value before its context's.
- A key written twice is its last value: the last column its shape keeps
  the key in.
- A shape past a segment's 64 keeps its fields whole, as JSON: no column.
- A row that waits holds its events in the order they were given, not of
  their times, and is parsed whole.
- A range ends before its `to`; a stream is read from where its own keep
  begins.

## Holding the answer and the cost

- **Keep the slow path reachable from a test** and compare every fast call
  with it on one store that has every shape of data: `reading_whole` and
  the `varied` fixture of `records/count_tests.rs`. An aggregate by a key no
  event has is the slow path's count of spans.
- **Or ask both paths in every test, while there are two.** Metrics
  answered each aggregate without `limit` twice under `cfg(test)`, by the
  walk and by the old path of one snapshot, and compared them bit for bit:
  the whole suite was the comparison. The old path went, with its bounds,
  once `read`, `latest` and the comparison had left it too.
- **A test that asserts a bound's error is the promise changing.** Rewrite
  it to what the call answers now, and reword its contract in the same
  commit; never delete it.
- **Cost is a test, at two sizes.** `walk::fold::run` counts the stretches
  answered from rows, those read and their bytes. Assert them at four
  blocks and at sixteen: what was not asked must cost nothing, and a range
  that cuts one row reads that row whatever lies beside it. A round is run
  by hand and the next regression comes between two.
- **Break each check once** and watch its test fail, then put it back in a
  command of its own. A restore chained into a test command reverted a
  finished edit here once; `git status` showed it.
- **The old suites are the widest net.** Run the engine's whole module, not
  the new tests alone.

## Measuring

- A real store shows what a synthetic one hides: #126 did not reproduce on
  generated data. Real stores are private: never in a repository, an issue
  or a report; a report names one and says what it holds.
- Before and after in one sitting: `git worktree add --detach
  .scratch/base HEAD`, the same harness built `--release` against both, the
  median of five calls after one. A number from another session is no
  baseline.
- Call the core from Rust, so that no SDK is in the number.
- A number goes to research with its machine, versions, corpus and
  command, as AGENTS.md's Measurements has it.

## Traps

- **A walk reserves its room before it reads**, and a store may be given a
  megabyte: `run` takes a quarter of the store's memory at most. A walk
  that reserved its 4 MiB whole failed every count on such a store, and no
  test opened one. Open a store with `memory: Some(1 << 20)` in a test of
  each new walk.
- **A packed series keeps a head** in metrics' fixtures, and their blocks
  are an hour each: to test that no sample is read, end the range where the
  first head begins, and to test a block cut, ask a width an hour is no
  multiple of.

- **A stretch at a time loses what one snapshot of everything batched.**
  Metrics' walk copied each series' payloads in a statement of its own
  where the call before it copied a thousand in one, and a day's chart of
  576 series went from 9 ms to 11.6: no test counted statements. The source
  now reads its series' rows some series ahead and copies their payloads
  together (`snapshot/walked.rs`), and a walk's cost says how many
  statements copied. Measure a small read against the release before, not
  the large one alone.
- **A walk's order is not the file's.** An aggregate passes its series a
  group after another, and their rows lie in the file by their ids: read in
  the walk's order, each series' rows were a seek to another page, 1.6 µs a
  series on a chart of 576. Read the rows of the series ahead in the file's
  order, then hand them over in the walk's. And a call that needs no order
  of its own, a `read`, finds its series in the snapshot that reads them, a
  part at a time, with no read of its own to find them.
- **Time the old path and the new in one build before guessing.** While the
  old path was still a test's oracle, one `#[ignore]` test timed both on
  the same store with a timer around each part, and showed in ten minutes
  what two hypotheses had not: where the rows and the payloads cost more.

- **A function a call no longer uses fails another feature set's lint.**
  The library is linted with each engine alone: code one engine uses sits
  behind that engine's feature, and a kind or a constant only some builds
  make needs its `cfg` or its `allow` with a reason. Run the engine's sets,
  and `sql`, `kv` and `wire` when a root file moved.
- **Lint once with every feature before the sets one by one.** A loop over
  five sets prints one mistake five times, and each costs a build.
- **Try each step with `just t metrics`**, or the engine the read is of: its
  tests with the library built for it alone, in seconds.
- **`just quick` may skip `just sdk`.** Run it when a core read changed:
  every SDK reads through it.
- **`&dyn Fn(&str) -> Option<&T>` ties the answer to the key's lifetime.**
  Name it: `&dyn Fn(&str) -> Option<&'e T>`.
- **A `use` of a bound under another name** keeps the callers as they were:
  `pub(crate) use crate::limits::SNAPSHOT_MILLIS as HELD;`.
- **A reference page quotes a doc comment.** After one changed, `cd web &&
  bun run reference`; a link to a private item fails it.
- **Clippy in tests** refuses `n % 5 == 0` for `is_multiple_of`, a tuple of
  two long vectors for a named type, and `Ok(x += y)`.
- **A count from a row's facts does not find that row's damage.** It fails
  as a list does once a read met the damage, and says so in its contract.
