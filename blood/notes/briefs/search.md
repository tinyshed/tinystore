# Brief: search

Read `everyone.md` beside this first. Lane and folder: `search`.
Rust: `crates/tinystore/src/search/`. Contracts: SRCH-*.
`blood/compress` is written by the metrics agent and should be ready about half
an hour after you start. This engine is where the language itself shows most:
nearly all its time is spent in our own code, not in SQLite. Keep the hot loops
in few, small, well-named functions.

1. **Words**: `analyzer.rs`, `document.rs`: text to words exactly as the Rust
   does, Russian stems included. Compare with words the Rust's tests list.
2. **Postings and the packed layout**: `postings.rs`, `packed.rs`,
   `segments.rs`. Same bytes as the Rust.
3. **Set and delete** documents, settings with weighted fields.
4. **Search by words**: `score.rs`, `execute.rs`, `read.rs`. The same documents
   in the same order as scoring every document gives: that is a test.
5. **Filters.**
6. **Merging and purging.**
7. **Misspelt words**, then **vectors** without clusters.

Left out: tables' indexes, rebuilds, legacy lists, layouts, synonyms, aliases,
snippets, matches, many indexes at once, hybrid, clusters.
