# What the port leaves out

Each line is something the Rust promises or does and the port does not.

## SQLite layer

- **A foreign key checked at the commit** (`deferrable initially deferred`) that
  one write breaks fails the whole commit, not that write alone. No table of the
  ported engines has one.
- **Two files, each transaction writing the other's**: they wait for each other
  forever. The Rust notices and fails one. No ported engine writes two files.
- **`insert or rollback` and `raise(rollback)`** inside a write: a statement run
  after it is saved on its own. The Rust blocks that with a commit hook. Our
  engines write all their SQL themselves and use neither.
- **A program's own SQL** is not guarded: no engine here takes any.
- **macOS** needs `fullfsync` for a real sync. Linux only here.
- **Migrations** run with foreign keys on. Fine until a step rebuilds a table
  others point to.
- **The one who commits wakes everybody itself**, some microseconds each. In the
  Rust those who are woken wake others. With 64 callers and no wait for the disk
  that is a third of the time, and the port writes about 15% less. Blood 0.0.21
  can't build the type it needs, see `compiler.md`.
- **Vacuum, copies, replication, backup, cancelling a read, `submit`.**

## kv

- **KV-08**, counters kept in memory: every add is written before it returns.
- **KV-16, KV-17**, `once` with `fresh`: a stale answer while a new one is built
  in the background. There is no background work here.
- **KV-21**, encrypted buckets and answers. A name the Rust made encrypted is
  refused as holding something else.
- **KV-11**, a run that is abandoned: a bug that stops the program takes the run
  with it, so there is nobody left to let the key go.
- **KV-14** is per call: `update` has no form inside a transaction.
- **A value column that holds a text or a float**, which only a hand-edited file
  has, is read as bytes. The Rust calls it corrupt.
- **An answer of `once` that could not be saved** is not logged. `fetch` says so
  with `kept: false`, and `run` does not.
- **Renewals of idle keys** are written by the read itself, so now and then a
  read waits for a commit.
- **Rate limits** wait for the disk at each request that passes. The Rust keeps
  them in memory and writes once a second, so do not compare the two speeds
  without saying this.
- **Maintenance does not run by itself**: call `Kv.maintain`.
- **Configs, locks, the metrics of `once` and maintenance.**

Tests of the Rust with no test of the same name here, besides those of the parts
above:

- `a read of an idle key waits for no commit`: not true here, see above.
- `an error keeps nothing and a panic lets its key go`: the first half is
  `an error keeps nothing`. There are no panics to catch.
- `a run takes the callers own error type`: `work` fails with `base.Error` only.
- `a run tried in a point read is refused before it claims its key`: async only.
- `an integer key is its decimal spelling`: keys are text, write `"$id"`.
- `a dynamic value reads whatever the row holds`: a type is always given.
- `counters join a transaction unless they live in memory`: the first half is
  `counters join a transaction`.
- `a value of another type is corrupt rather than misread`: is part of `a take
  whose value no longer reads keeps it`.
- `sets from many callers`: a timing.

## search

- **SRCH-06, SRCH-28**, rebuilds: a new field or filter for an index that has
  documents is refused. An index the Rust is rebuilding is not opened.
- **SRCH-07, 08, 17, 19, 20, 21**, tables' indexes. **SRCH-11, 13**, prefixes.
  **SRCH-12**, layouts. **SRCH-14, 22**, matches and snippets. **SRCH-15**, words
  and a vector in one search. **SRCH-16**, status. **SRCH-18**, totals.
  **SRCH-23**, synonyms. **SRCH-24 to 27, 29**, many indexes. **SRCH-30, 31**,
  aliases.
- **SRCH-02** with `recall`: no clusters. An index of the Rust that has them,
  or a table, layouts or synonyms, is refused with a sentence that says why.
- **Lists from before the Rust's migration 0002** (`legacy.rs`) are not read. An
  index that still has them is refused.
- **Aliases** in a file of the Rust: searches find them, but nothing can set one.
- **Free pages** are not given back to the disk after a purge.
- **Dropping an index**, and listing them.
- **Memory** kept between searches is not counted against a limit of the store:
  lengths up to 512 rows, 65,536 keys, one dictionary an index, and the numbers
  of its documents that are gone.
- **Maintenance does not run by itself**: call `Search.maintain`.

Speed the review asked for and we left, because each needs more code than it
seems to save. None of it was measured:

- **One pass over a document's JSON** for all fields and filters. Each field reads
  the JSON again from its start. One pass needs a tree of paths beside the parser.
- **64 pieces in one `insert`**, as the Rust has it, and one buffer for all of them.
- **Directories kept between searches**, by `lists_version`. It needs a limit on
  their memory.
- **A block read without its run.** It needs blob handles in `sqlite`.
- **One length read alone.** The lock and the lookup cost about as much as copying
  the 128 lengths of a block, I think.
- **A cursor in the filter's documents, a summary of the marked words of a window,
  and one query for all terms of a filter.** Each is a second way to do what a
  search or a loop does now.

Tests of the Rust with no test of the same name here, besides those of the parts
above:

- `through a long mix the file stays near a fresh build`: not ported, and with no
  pages given back it may not hold.
- `a crash between steps of merging or purging`: here a store is closed in the
  middle of a merge and opened again. No copy of the file is taken at each step.
- `a list whose next block goes back before the window fails corrupt`.
- `the best by their blocks bounds are the best by every posting` and the one with
  a filter: they work on lists made by hand. Here whole searches are compared.
- `a bound from a blocks largest frequency and shortest length`: only old lists
  have such bounds.
- `text the quick check passes folds as it does composed again`, `random text folds
  a grapheme at a time`, `a piece between spaces is cut as the rules cut the text
  whole`: they compare two ways inside the Rust. Here the 300 texts of the Rust
  take their place.

## metrics

- **MET-07**, the store's memory: an answer is not counted against a limit, and
  neither is what an aggregate holds. `fill` has a bound of its own, a million
  buckets for a group. A read copies 500,000 samples at a time, whatever they weigh.
- **MET-17, 20, 21, 28, 35**, pages of an aggregate: `limit` with `aggregate` is
  refused. Pages of a `read` work, but a `next` of the Rust is not one of ours.
- **MET-27** and calendars: buckets have a fixed length, counted from 1970 in UTC.
- **MET-08**, percentiles. **MET-09, 10, 14, 15, 18, 24, 29, 31 to 34**: instruments,
  Prometheus text, `compare`, the store's own metrics. **MET-11** only in part:
  `__overflow` in a file of the Rust stays a group of its own, but nobody here
  writes it.
- **MET-19**, `replace`. **`explain`, `describe`, lists of names and labels.** What
  they need in the file is kept up to date.
- **Maintenance does not run by itself**: call `Metrics.maintain`.
- **Free pages** are not given back to the disk after packing or expiring.
- **Durability** is the store's, `Full` by default. The Rust's metrics use `Os`
  unless told otherwise. Set it before you compare the speed of an ingest.
- **A series that is suspended or deleted** is not logged. `damaged` lists the first.
- **Facts of an error** (`limit`, `at`, `packed`) are only in its text.
- **Cancelling a read.**
- **A clock's steps** are checked when a block lists its times, not when the clock
  is read. An aggregate that needs only summaries does not notice damaged steps.
  The checksum still covers them.
- **The bound of a histogram** that is 10^15 or more, or very small, may be written
  in another way than JavaScript does. Then the label `le` is another one.

Tests of the Rust with no test of the same name here, besides those of the parts
above and of memory:

- `a value alone read back into the times their caller gives` and its neighbour:
  part of `values alone read back` and `any block comes back`.
- `a page …` that count what a page costs: the cost is not counted here. One test
  does it another way, `a series whose blocks lie whole in their buckets is
  answered with no sample read`: it deletes the samples first.
- `an infinity or a nan makes the sum what a float sum makes it`: `Exact.add_float`
  says no to them and leaves the choice to you.
- `a series past the stores bound is a limit`: is part of `a store holds the series
  its options say`.
- `heads a bulk load grew leave their pages once packed` and the one after an
  expiry: they need the pages given back.
- `a file this release wrote is refused by the steps v0 3 0 knows`: about older
  releases of the Rust.

## records

Left out by the brief: loggers, other programs' lines, outboxes, polls and tails,
sessions, repair, delete. And besides:

- **Aggregates, `largest`, `all()`**, the lists of streams and of fields. Instead of
  `all()` ask for pages with `after`.
- **REC-14**: segments packed before the Rust's v0.6 have no counts of their keys,
  and nobody adds them here. Nothing we have shows these counts yet.
- **REC-22**: a condition from an SQL statement.
- **REC-27**: `top` holds every different value in memory without a limit. There is
  no memory budget here at all, so packing does not make smaller segments when
  memory is short either.
- **REC-26**: `top` counts `1.0` and `1.00` apart, and so objects with their keys in
  another order. The Rust reads the values first.
- **Reading ahead** on several threads. A page is read by the caller alone. That is
  faster for a small page and half as fast for one with much to read: see `rust.md`.
- **Free pages** are not given back to the disk after packing.
- **Damaged rows** are passed over silently until the next start. No log, no list.
  A damaged head row also makes its stream pack at every `maintain`, not once an
  hour, so its segments come out small.
- **Maintenance does not run by itself**: call `Records.maintain`.
- **Durability** is the store's, `Full` by default. The Rust's records use `Os`
  unless told otherwise. Set it before you compare the speed of an append.
- **Cancelling a read.**
- **A number in the tables that can't be**, such as a head row that counts -1 events:
  everything that reads the row fails as `Corrupt`, `maintain` too, once it has done the
  other streams. That stream is not packed until somebody repairs the row.
- **One waiting row whose event count can't be right stops the packing of its stream**,
  the good rows beside it too, and one such segment stops the merges. Skipping the row
  as a broken one would be kinder.
- **A segment that says more events were deleted than it had** is refused only if it
  expires alone. Beside others its negative number goes into the sum.
- **A late event can be taken for one on time, or the other way round**, if two appends
  and a pack finish at the same moment and report in another order. No answer changes,
  only how well the segments are sorted, and it is right again once the stream's waiting
  events are packed.
- **REC-05**: a page that is full may be followed by an empty one, as in the Rust. See
  finding 7 in `rust.md`.
- **A level out of range** in a damaged block is cut to 32 bits, not refused. In a
  head row it is refused.

Tests of the Rust with no test of the same name here, besides those of the parts
above and of memory:

- `a block of version 3 …` and `… version 4 …`: one test, `blocks of versions 3 and 4
  read as they were written`.
- `a file v0.1.0 wrote reads and polls …`: the reading half. That v0.1.0 refuses the
  file afterwards needs v0.1.0.
- `a late segment merges after one that ends at its time and a poll …`: without the
  poll. `appends of one id at once …`: without the tail.
- `what a read looks for is found in a block as in a head`: many tests here read
  everything twice, waiting and packed.
- `conditions compare by their values`: conditions are not compared here.
- `byte strings come back whatever bytes they hold`: only texts are stored so here.
- `a line's level …` and `a colour marks …`: about other programs' lines.
- `three reads of a packed corpus`, `a corpus by its columns`, `one small event under
  zstd`, `a thousand lines …`, `what a stream leaves in its file`: measurements.
