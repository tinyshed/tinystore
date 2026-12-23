# What the Rust could do better

## search: a purge can damage a large index. **A bug, in every release since 0.10.0**

`search/purge.rs`, `take_out_of_run`: `written.len() as u16`. Taking a document
out widens the gap between its neighbours, and a block packs every gap as wide as
its widest, so blocks grow: 128 documents in a row take 3 bytes, and 19 once one
of them is gone. A run of 32 KiB may grow past 64 KiB, and then a block's place
no longer fits and is cut without a word. From then on every search of that word
fails as corrupt.

**Reproduced** on `3b8989dd`, release build: 230,000 documents that share a word,
3594 of them deleted, one `maintain`. Before it 230,000 are found, after it:

    index notes: key 1: block at document 167681: run 4294967296: a piece's
    directory: a block placed past the next or past its run's end: corrupt

It takes a large index, a word that almost every document has, and deletes or
changes spread over it. The documents themselves stay whole, so rebuilding the
index repairs it.

Neon found it while reviewing the port, which had copied it. Fixed on the branch
`kv-finds` with a test that fails without the fix: the run is cut in two, as a
merge does it. The bytes of the file keep their layout.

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

## metrics: an increase needs no sum of every step

`metrics/bucket.rs`, `step`, and `metrics/summary.rs`, lines 80 to 90. For each
sample of a counter both add the value to the exact sum and take the one before
away again. Between restarts all of that cancels: the increase is the last value
less the first, plus the value before each restart. That is two exact additions
for a run and one for each restart, not two for each sample. The sums are exact,
so the result is the same bits. The port does it in `exact_increase`,
`blood/metrics/summary.blood`, and a test holds it to the long way.
**Known from reading, and from the port's tests. Not measured in either.**

## metrics: whole numbers can be summed as integers first

`metrics/summary.rs` and `bucket.rs` put every sample through `Exact::add_float`.
When the values of a run are whole and below 2^43, an `i64` holds the sum of all
320, and one addition to the `Exact` is enough. Counters and many gauges are
whole. `Exact.add_all` in `blood/metrics/exact.blood` does it.
**Not measured.**

## metrics: registering many series counts each label again and again

`metrics/registry.rs`, `register`. For every new series it runs one
`COUNT_POSTING` for each label and one `COUNT_NAME_LABEL` for each label of the
program. A first scrape of 5000 series with 5 labels and a name is 55,000 updates,
most of them of the same few rows. The port adds them up in memory and writes each
row once at the end, `write_counts` in `blood/metrics/store_batches.blood`.
**Known from reading. Not measured.**
Careful: `Registering` can be dropped with a part of a write that is undone, so the
sums would have to live in it, as `registered` does.

## metrics: small things on the way of an ingest

- `ingest.rs`, `SET_NEWEST` runs for every series, though it is about the name.
  Once for each name is enough.
- `registry.rs`, `RESOLVE` finds the series and `ingest.rs`, `STATE` then reads its
  state: two statements where one join does both.
- `clock.rs:298` walks all steps of every block when a clock is read, and `fill`
  walks them again for the blocks that are decoded. For an aggregate answered from
  summaries the first walk is the only use of the steps. Without it, damaged steps
  under a good checksum are found only by whoever reads those samples.

**Known from reading. Not measured.**
