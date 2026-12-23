# kv

All seven slices of the brief are done, and Neon's review is worked in.
`check.sh kv` is green: 114 tests.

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

30 more are new here.

## Decided

- **A handle borrows the `Kv`** and `under` can fail. The Rust keeps a wrong
  owner until the next call.
- **`take` reads first and deletes what it read at its version**, in a commit it
  can share. If somebody wrote the key in between, it takes the writer for
  itself. Taking from an empty key needs no writer at all.
- **A `set` is one statement in every bucket**, unless the old or the new value
  is a big one. The Rust needs two when keys have a ttl. See `rust.md`.
- **A read of an idle key writes its renewal itself**, once a thirtieth of the
  term has passed. There is no background task to do it later.
- **Rate limits are written at every request**, not kept in memory.
- **A page also ends before its values pass 8 MiB.**
- **Calls in a transaction end in `_in`** and take `mut tx: kv.Tx`. A `Tx` owns the
  connection while the transaction runs and gives it back at the end. Tried: a
  struct cannot hold a `mut` borrow, so there is no `bucket.within(mut tx)`.
  `tx.set(bucket, ..)` would have as many signatures, and buckets and counters
  would need different names for `get` and `delete`.

## Not checked

- What a `set`, a counter or a rate limit costs. Only allocations are tested: a
  `get` of a text makes three.
- A disk that fills up in the middle of a write.

## After the review

Neon's findings, in `notes/reviews/kv-neon.md`. The fixes of parts
1, 3 and 4 each have a test that failed on the old code. Two do not: `take`, see
3.1, and `Expires`, which the compiler checks now. Parts 5 and 6 are rewrites
that the tests above cover.

| Finding                                                        | What became of it                                                                                                                                                                                                                                                       |
|----------------------------------------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| 1.1 a handle of another store in a nested transaction          | Fixed: `Tx` knows its `Kv`, and compares the paths of the two files.                                                                                                                                                                                                    |
| 1.2 a late renewal brings an expired key back                  | Fixed: a renewal looks at the clock when it is written.                                                                                                                                                                                                                 |
| 1.3 an answer no row can hold is called kept                   | Fixed: `kept` is false, the work is done once, and those who wait get `Invalid`.                                                                                                                                                                                        |
| 1.4 `take_in` renews, and can leave the row                    | Fixed: one step with one time. `get`, `entry` and their `_in` forms decode before they renew.                                                                                                                                                                           |
| 1.5 overflow in three places                                   | Fixed, all three with sums that stop at the ends.                                                                                                                                                                                                                       |
| 1.6 reads after SQLite ended the transaction                   | Fixed: `Tx.check`. `Connection.in_transaction` is public in `sqlite` for it.                                                                                                                                                                                            |
| 1.7 `update` reads again when `change` writes nothing          | Fixed: it decodes the cell it had. An idle key is still renewed then.                                                                                                                                                                                                   |
| 1.8 times before 1970 in a quota                               | Fixed. The test covers the answer, not the row's expiry.                                                                                                                                                                                                                |
| 2 a window of 1.5 ms ends a millisecond later than in the Rust | Left: spans are rounded up everywhere here, and a row says when it ends, so both programs read it the same.                                                                                                                                                             |
| 2 a text or a float in the value column                        | Left, in `gaps.md`: `sqlite` has no way to ask for these types.                                                                                                                                                                                                         |
| 3.1 `take` may never end                                       | Fixed. The new test also passed on the old code: it shows that `take` ends, not that it once did not.                                                                                                                                                                   |
| 4 a file without its revision                                  | Fixed: opening it is `Corrupt`.                                                                                                                                                                                                                                         |
| 4 `ttl` beats `expires_at` in silence                          | Fixed: one enum, `Expires`, `.In` or `.At`. `expire` takes it too, so a key can be given a time.                                                                                                                                                                        |
| 5.1 a second copy of the bytes at a read                       | Left, as you asked.                                                                                                                                                                                                                                                     |
| 5.2 clones when writing                                        | `write_cell` and `put_at` copy nothing now, and `put_at` is gone. Left: `Quota.allow` copies its windows, because a write may be carried out by another thread; an answer too big to keep is encoded twice, which is rare; JSON is copied once to put its tag in front. |
| 5.3 needless work                                              | Fixed: `update` of an idle key is one commit, `has_in` reads no value, the path is built once a read. Left: a name is looked up at each open.                                                                                                                           |
| 6.1 `sqlite.Connection` in the API                             | Fixed: `kv.Tx`.                                                                                                                                                                                                                                                         |
| 6.2 the comment on refused requests                            | Fixed.                                                                                                                                                                                                                                                                  |
| 6.3 gaps and two looks at the clock                            | Fixed: `take_in` takes a version, there is `list_in`, and a call looks at the clock once. A renewal looks again, on purpose.                                                                                                                                            |
