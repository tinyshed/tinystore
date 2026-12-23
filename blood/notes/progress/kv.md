# kv

All seven slices of the brief are done. `check.sh kv` is green: 99 tests.

## Works

- **Paths and values**: the Rust's bytes, checked against the constants of its
  tests and `testdata/kv/values.json`. Your own types go in as `Json<T>`.
- **Buckets**: get, entry, has, set, create, delete, take, expire, clear,
  branches, pages, `all`, `count`, `update`. Ttl and idle expiry, versions.
- **Maintenance**: `kv.maintain()`, called by the program.
- **Counters, rate limits, quotas, once, transactions.**

## Tests

The Rust has 129 in `kv/`, without the locks. 84 of them run here under the
same name, 45 do not:

| Not here | Why                                                                      |
|---------:|--------------------------------------------------------------------------|
|       15 | encryption                                                               |
|       11 | `once` with `fresh`, which builds in the background                      |
|        5 | copies on other nodes                                                    |
|        5 | counters kept in memory                                                  |
|        9 | one by one in `gaps.md`                                                  |

15 more are new here.

## Decided

- **A handle borrows the `Kv`** and `under` can fail. The Rust keeps a wrong
  owner until the next call.
- **`take` reads first, without the writer, and deletes what it read at its
  version.** If somebody was faster it looks again. The Rust decodes inside the
  write, but a write here is a plain value and cannot carry a decoder. Taking
  from an empty key now needs no writer at all.
- **A `set` is one statement in every bucket**, unless the old or the new value
  is a big one. The Rust needs two when keys have a ttl. See `rust.md`.
- **A read of an idle key writes its renewal itself**, once a thirtieth of the
  term has passed. There is no background task to do it later.
- **Rate limits are written at every request**, not kept in memory.
- **A page also ends before its values pass 8 MiB.**
- **Calls in a transaction end in `_in`** and take `mut tx`. A struct cannot hold
  a `mut` borrow, so there is no `tx.with(&bucket)`.

## Not checked

- A file written by the Rust, opened here, and the other way round.
- What a `set`, a counter or a rate limit costs. Only allocations are tested: a
  `get` of a text makes three.
- A disk that fills up in the middle of a write.
- In a transaction on two stores at once, on one thread, a handle of the wrong
  one is not noticed. With one transaction it is refused.
