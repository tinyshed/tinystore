# Brief: kv

Read `everyone.md` beside this first. Lane and folder: `kv`.
Rust: `crates/tinystore/src/kv/`. Contracts: KV-*.

1. **Paths and values**: `path.rs`, `value.rs`, as pure bytes. Same bytes as
   the Rust, proved with the constants from its tests.
2. **Buckets**: get, set, delete, has, with a time to live, idle expiry,
   versions and `if_version`; big values in their own rows; owners (branches);
   a page of keys; clear, small and large. This slice is measured, so think
   about the hot path: a point read and a small set.
3. **Maintenance**: deleting what expired and what a big clear hid.
4. **Counters**: add in one statement, read, overflow is refused.
5. **Rate limits and quotas.**
6. **Once**: one caller runs the work, the others wait for its answer, within
   the process.
7. **Transactions**: several of these in one, through `File.transaction`.

Left out: encryption, replication, configs, locks, renewals in the background,
counters buffered in memory.
