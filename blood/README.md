# TinyStore in Blood, an experiment

kv, records, metrics and search of TinyStore, ported in one night from Rust to
[Blood](https://github.com/anomalyco/blood) by Claude Opus 5.6 agents. **This is not a
product.** What we ship and support is the Rust in `crates/`.

The files are the same: each side opens and reads what the other wrote. But the port does
less, and [notes/gaps.md](notes/gaps.md) says what is missing.

| Question                              | Where                                                |
|---------------------------------------|------------------------------------------------------|
| How fast, how big, how long to build? | [notes/results.md](notes/results.md)                 |
| Can another language load it?         | [experiments/library](experiments/library/README.md) |
| And without any C?                    | [experiments/bsqlite](experiments/bsqlite/README.md) |
| What is Blood like to write?          | [notes/impressions](notes/impressions)               |
| What did it teach us about the Rust?  | [notes/rust.md](notes/rust.md)                       |
| How did the night go?                 | [notes/plan.md](notes/plan.md)                       |
