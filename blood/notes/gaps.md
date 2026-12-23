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
- **KV-02**, the same rows: tested with the shared vectors, not yet with a file
  of the Rust's. JSON of floats is written by Blood's own library, and its digits
  were not compared with the Rust's.
- **KV-11**, a run that is abandoned: a bug that stops the program takes the run
  with it, so there is nobody left to let the key go.
- **KV-14** is per call: `update` has no form inside a transaction.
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
