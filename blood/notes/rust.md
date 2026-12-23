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

## search: a text with one accent is composed again as a whole

`search/analyzer.rs`, `Folding::fold`. If the quick check finds one character that
may change, the whole field goes through `text.nfkc()`. Russian texts with stress
marks are such texts. Only the character and its neighbours can change, so the
rest could skip it, as `normalize` in `blood/search/text/normalize.blood` does. The
two gave the same words on 400,000 random texts.
**The way is proven, the gain is not measured in either.**

## search: a set looks at every word's text three times

`search/document.rs`, `analyze`, sorts a document's words as strings in a
`BTreeMap`, and `search/write.rs`, `join_keys`, then hashes each again to find it
among the batch's. The port counts the words of the whole batch in one map: a word
is hashed once and is a number from then on (`blood/search/batch.blood`).
**Known from reading. Not measured in either.**

## unicode-segmentation joins an emoji to a word

Version 1.12, `word.rs`: after a letter and one of `. : '`, a joiner (U+200D) and an
emoji are taken into the word, though there is no letter after the dot. The rules
of UAX #29 break before the dot. For us it changes only where a word ends, never
its text, so matches may mark a few characters too many.
**Known from reading the crate. I did not run it.**

## Every engine: glibc gives memory back after each call and asks for it again

Found because `metrics-read` was twice as fast in Blood. One read takes some
hundred kilobytes and frees them at its end. They lie at the end of the heap,
and glibc returns what is over 128 KiB there to the system at once. So the next
read asks for the memory again and pays a page fault for every 4 KiB.

| 200 reads of a series, 6 hours each | median, µs | page faults |
|-------------------------------------|------------|-------------|
| Rust as it ships                    | 133 to 194 | 7369        |
| Rust, the answer allocated once     | 116 to 197 |             |
| Rust, glibc told never to trim      | 64 to 98   |             |
| Blood, which has its own allocator  | 64 to 80   | 664         |

Three runs each in the lab's container, Ryzen 7 7700, agents working beside, so
the numbers are rough and the order of the rows is what counts. How:
`MALLOC_TRIM_THRESHOLD_=1000000000 MALLOC_TOP_PAD_=8000000
MALLOC_MMAP_THRESHOLD_=100000000` before the program.

**Measured.** A program with an allocator of its own, mimalloc or jemalloc, does
not have it, nor do Windows and macOS for all we know. Ours do: the command line
and the SDKs on Linux.
To do, a decision for the owner: an allocator in `crates/cli` and `crates/ffi`,
or buffers kept between calls. Until then, `metrics/read.rs`'s `within` can find
its window by search and allocate once, since the samples are in order there.
That alone is some 10%.

## records: a read of one stream goes past every waiting event of the others

`records/rows.rs`, the walk over head rows. Its index is by time, for all
streams together, and the stream is only checked. 28,000 events of another
stream, appended one by one and not packed yet, made a page of 100 events take
8 ms instead of 0.4. Both programs do the same.
**Measured by accident**: `records-list` before and after `records-one` in
`bench/scenes.md`, agents working beside. Packing ends it, so it lasts about a
minute after a burst. Worth an index on `(stream, last_at)` only if somebody
meets it.
