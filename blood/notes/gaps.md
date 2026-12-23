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
  lengths up to 512 rows, 65,536 keys, one dictionary an index.
- **Maintenance does not run by itself**: call `Search.maintain`.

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
