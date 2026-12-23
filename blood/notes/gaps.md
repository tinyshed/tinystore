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
