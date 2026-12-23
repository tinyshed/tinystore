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
