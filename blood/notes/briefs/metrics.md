# Brief: metrics, and the shared `compress`

Read `everyone.md` beside this first. Lane and folder: `metrics`. You also own
`blood/compress` (lane `compress`), which records will use too, so do it first
and tell nobody has to wait: it should be ready within half an hour.
Rust: `crates/tinystore/src/metrics/` and `compress/`. Contracts: MET-* and
AGENTS.md, "The metrics engine's invariants".

1. **`compress`**: varints, bits written and read a word at a time, rice codes,
   CRC-32, the zstd frame. Same bytes as the Rust. Try `std.compress` for zstd:
   it must read what C's zstd wrote and the other way round.
2. **The codec** of a run of samples: `codec.rs`, `values.rs`, `clock.rs`,
   `residuals.rs`, `summary.rs`, `directory.rs`. Every float comes back bit for
   bit, NaN payloads and `-0` too. Property tests, and blocks written by Rust.
3. **Series and ingest**: names, labels, postings, heads, `ingest` whole or not
   at all, the time window.
4. **Packing** a head into blocks and groups.
5. **Reads**: `read` a range, `latest`.
6. **Aggregates**: sum, average, minimum, maximum, count and a counter's
   increase, by bucket and by label, whole blocks from their summaries.
7. **Retention**: what a name keeps no longer.

Left out: instruments, the recorder, Prometheus text, the store's own metrics,
`compare`, `explain`, `replace`, remote clients, percentiles.
