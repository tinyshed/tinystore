# What the Rust could do better

## kv: a set in a bucket with a ttl could be one statement

`kv/bucket.rs`, `PutCell::write`. A `set` in a bucket with a ttl reads the cell
and then writes it, because the answer has to say which expiry the key kept.
`Bucket::set` throws that answer away; the wire is what needs it. The port keeps
the expiry inside SQLite:

    expires = case when c.expires is excluded.expires then c.expires
                   when c.expires <= ?now or <hidden> then excluded.expires
                   else c.expires end

The comment there says the read costs a third of a set's instructions.
**Known from reading and from the port's tests. Not measured in either.**
To do: a second statement beside `SET`, used by callers that ignore the stamp.

## kv: a page reads every value before the wire cuts it

`wire/kv.rs`, `list`, and `cells::page`. The page collects up to `limit` rows, a
thousand at most, and only then does the wire keep what fits the body. With
values of a mebibyte that is up to a gibibyte in memory for one page. The Rust
API's own `list` has no bound in bytes at all, though KV-13 says a page ends
before the value that passes its bytes.
**Known from reading the code. I did not run it.**
To do: give `cells::page` a bound in bytes and stop stepping there, as
`page_of_cells` in `blood/kv/cells.blood` does.

## kv: taking from an empty key could skip the writer

`kv/bucket.rs`, `take`. It always takes the writer, also when there is nothing to
take. A read first would answer that case alone, at the price of one more read
when there is something. Worth it only for callers that poll.
**An idea, not measured.**

## kv: `once` runs again for everybody who waited, if no row can hold the answer

`kv/once.rs`, `Once::build`. If the answer cannot be encoded, such as
`Some(None)`, `set` fails and `encode(..).ok()` is nothing too. The callers who
wait are then told only that the run ended. They find nothing kept, and each
runs the function again. KV-11 says once. The port did the same, and a test
there showed it.
**Known from reading the Rust. I did not run it.**
To do: pass the error on to those who wait.

## kv: a read that fails in a transaction still renews an idle key

`kv/bucket.rs`, `read_cell_in`. It renews the key, and only then does the caller
decode the value. If that is `Corrupt` and the program goes on and commits, the
failed call has moved the expiry (DUR-02). The port did the same, and a test
there showed it.
**Known from reading the Rust. I did not run it.**
To do: decode first, then renew.

## kv: a damaged time lets every request through a rate limit

`kv/rate_limit.rs`, `decide`. `start + n * self.interval` is not checked. With a
`due` near `i64::MAX`, which only a damaged file has, a release build wraps to a
negative time. That is under the limit, so the request passes. A debug build
panics. The port stops the sums at the ends of an `i64`.
**Known from reading the Rust. I did not run it.**
To do: `saturating_add` and `saturating_sub` in `decide`.
