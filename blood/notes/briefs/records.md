# Brief: records

Read `everyone.md` beside this first. Lane and folder: `records`.
Rust: `crates/tinystore/src/records/`. Contracts: REC-*, NOT-12.
`blood/compress` is written by the metrics agent and should be ready about half
an hour after you start: begin with what does not need it. If you miss
something in it, ask the lead rather than writing your own.

1. **Events**: fields of JSON kept as they were written, levels, ids, the
   bounds; conditions of a `where`.
2. **Append and the head**: `events.rs`, `head.rs`, the tables. A batch is one
   write, and its time window is checked.
3. **The columns**: `ints.rs`, `text.rs`, `values.rs`, `stamp.rs`, `bloom.rs`,
   then `block.rs` and `segment.rs`. The newest version is written, and every
   version in the Rust's tests is read. Same bytes as the Rust.
4. **Packing** a head into segments, and merging them.
5. **Reads**: a range, newest or oldest first, a page at a time, conditions,
   blocks skipped by their bloom filters.
6. **Counts**: how many, and the most frequent values.
7. **Retention**.

Left out: loggers and `tracing`, other programs' lines, outboxes in other
databases, tails, polls, sessions, repair, delete, fuzzing.
