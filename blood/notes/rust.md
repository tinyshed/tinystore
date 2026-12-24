# What the Rust could do better

## search: a purge can damage a large index. **A bug, in every release since 0.5.1**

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
**Fixed on `main`**: a page ends before the value that would take it past 4 MiB. `all()`
had the same trouble, since it asks for a thousand keys at a time. A walk over 400
values of a mebibyte held 408 MiB at its peak and now holds 12, and takes 90 ms instead
of 250.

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

## search: with typo tolerance a word's keys are looked up twice

`search/read.rs`. `correct` calls `held` for every word of five letters or more,
only to learn whether any document has it. `held` reads the index's segments, and
for each form of the word its key and its counts in the segments not folded yet.
Then `lists` finds the same keys again. The port reads a word's lists first, and
looks for a nearer word only when there are none (`read_words` in
`blood/search/find/correct.blood`). Most words are spelt right, so most searches
could save this. **Known from reading. Not measured.**

## search: a damaged vector can give a score of NaN

`search/vectors.rs`, `scored`. It checks a vector's size and its length, but not
the numbers in it. If one of them is damaged into NaN or infinity, so is the
cosine, and the hit gets it as its score instead of the search failing as
corrupt. One `is_finite` on the cosine would do. **Known from reading. Not
reproduced.** It takes a damaged file: a set refuses such numbers.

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

**Fixed on `main`**, `0141d0f0`: the store frees one large block as it opens, which raises
glibc's own bound. 127 to 58 µs, and no more memory at the peak.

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

## records: a small page pays for reading ahead it doesn't need

`records/ahead.rs`. After its first window a page hands ranges to new threads, about
ten a page here (1,913 `clone` for 200 pages). When a window costs 100 µs, starting
them costs more than they save. A page of 100 events among 5,000 packed ones,
median, three to five runs, Ryzen PC in Docker, 200,000 events:

| What reads                           | µs   |
|--------------------------------------|------|
| Rust as it is                        | 1110 |
| one window after another, no threads | 900  |
| the same, and glibc keeps the memory | 735  |
| the port                             | 345  |

It isn't useless: with 28,000 unpacked events in the way the same page takes 8.6 ms
with threads, 17 ms on one processor, and 15.7 ms in the port, which has none.
**Fixed on `main`**, `22f288d0`: a page starts them only once it has read alone for a
millisecond. 1217 to 785 µs, and the heavy page as before. What makes the other factor of two, 735 to 345, I did not look for.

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

## records: `top` and aggregates count events twice while segments merge

**Fixed on the branch `kv-finds`**, with a test that gives 9795 for 9600 without the
fix: a count that does not fit one snapshot is cut into windows of time, each read
whole in its own snapshot. The stale segment rows below went with it.

A bug, in the released code. `records/rows.rs`, `Rows`, walked by `walk/fold.rs`,
`run`. **Known from running the unmodified crate.**

`sh /src/blood/records/exchange/double-count/run.sh` writes 24,000 events in 24
streams, asks `top` and an aggregate of one name in a loop, and calls `maintain`
once beside it. Nothing is appended, so every answer must add up to 24,000. In
four runs with 15 MB of messages, 10 to 17 of the 22 answers of a run were 24,054,
24,108, 24,152 or 24,304. At rest they are right. The same program with messages a
tenth as long: no wrong answer in four runs. (Container on the owner's PC, release
build, 24 December 2026.)

**Why**, from reading. The walk copies 4 MiB in one snapshot, then goes on in a new
one after the last row, by `(first_at, id)`, blocks first and head rows last. A merge
in between makes new blocks with new ids:

    snapshot 1    [A 0-9][B 10-19]  | goes on after B
    merged        [ABCD 0-15][ABCD 16-39]
    snapshot 2                  [ABCD 16-39]     16 to 19 are counted again

If the new block begins before the place, its later events are missed instead. So may
be head rows that are packed after the blocks were walked. I saw only too many.

Below 4 MiB there is one snapshot, and so probably no test notices. `list` is not
affected: its windows end at a time and take only events before it.

**A second bug in the same place, only read, not seen.** `Each.schemas` keeps a
segment's shared row by the segment's id for the whole call. A merge writes that row
anew under the same id. A block of the next snapshot is then read with names and keys
of the old one: refused as corrupt, or worse, a wrong name. The port had exactly this
bug in its pages. `a merge between two windows of a read changes nothing the read
finds` in `records/tests/page_tests.blood` shows it.

To do: let the walk end a snapshot at a time instead of a row, as `read.rs` does with
its horizon, and count only the events before it. Metrics walk with the same `fold.rs`
over series, not over rows that merge. I did not check them.

## records: appends compress one at a time

`records/events.rs`, `Records::codec`. All appends share one zstd context behind a
mutex and compress while they hold it. Eight threads that append wait for each other
before they even get to the writer, where they could share a commit. The port has a
pool, `compress/pool.blood`.
**Measured, and not worth it.** With a pool, 8 threads appending 100 or 1000 events a
call were 4 and 6% faster, medians of ten turns, and held a third more memory.
Compressing is a small part of an append; the writer they share is not.

## records: small things in packing

- `records/pack.rs`, `pack_one`, sorts all events of a segment. Head rows nearly
  always come in order, so one pass that checks would do. The sort of Rust's library
  finds sorted input itself, so the gain is small.
- `records/ints.rs`, `put_direct`, writes a column in up to five ways and keeps the
  shortest. `compress` can say what a way costs without writing it, `RiceCost`.
- `records/ints.rs`, `gcd` over all values goes on after it reached 1, where nothing
  can change any more.

**Ideas from reading. Not measured.**

## records: no test for a row that begins where a window ends

I broke that edge in the port on purpose, by one nanosecond, and all ported tests
passed. `events at the time where a window ends are read once` in
`records/tests/page_tests.blood` catches it. The Rust is right there, only the test is
missing. I looked for one in `read_tests.rs` and `ahead_tests.rs`.

## metrics: a bigger batch over a full head can be refused

`metrics/ingest.rs`, `store_in_pieces`. When a head holds exactly its 16,384
samples, unpacked, and a batch comes that begins with those same samples and goes
on, there is no room, and nothing before the batch's first sample to pack. The call
fails with `Limit`, though its new samples could be written.
**Known from reading, from Neon's review. Rare**: the head must be full to the
sample. To do: leave out of the batch what the head holds bit for bit, `fits` has
both at hand.

Neon's other point about the Rust, that a race suspends a healthy series, is not a
bug there: an ingest that packs writes groups of more blocks than the raced one, and
those are never merged. A test of it passed on the unchanged code.

## records: what the review of the port found in the Rust too

From `reviews/records-neon.md`, by its numbers. The first five are shown on the
unmodified crate by one program, about a minute with its build:

    sh /src/blood/records/exchange/rust-findings/run.sh

- **5, an event from before 1970. A bug, shown. Fixed on `kv-finds`.** With `keep` of 100 years an append
  one second before 1970 returns `Ok(1)`. After that every `list` of the stream is
  `corrupt: an event's time before 1970`, and `maintain` passes the row over and
  returns `Ok`. The stream stays unreadable until that row is dropped.
  `events.rs`, `check`: refuse a time below zero, as `TooOld`.
- **6, a segment whose events were all deleted. A bug, shown. Fixed on `kv-finds`.** 100 days past its
  `keep` of one day the segment and its id are still there, `maintain` says it
  expired nothing, and appending the id again writes nothing. `COUNT_EXPIRED` in
  `maintain.rs` counts `count - erased`, and a stream with 0 is left out. Ask instead
  whether any row is past `keep`. Old notes in `expired` stay for the same reason, in
  a store where nothing expires any more.
- **7, a full last page with a `next`. Shown, and not a bug, I think.** Four events
  match, the limit is 4, a fifth event matches nothing: the page has a `next`, and the
  one after it is empty and has none. REC-05 allows it, the empty page is the last. To
  know better, a page would have to read on until one more event matches. For the 50
  newest events of one user that can be the whole range. The guide could say that the
  last page may be empty.
- **10, small segments left after a crash. A bug, shown, but it only costs speed.**
  Four small segments as a crash between packing and merging leaves them: three passes
  later they are still four. They merge only after the stream packs again.
  `expire_pack_and_merge` in `maintain.rs` merges `packing.streams`. The port asks the
  index `segments_by_size` for all streams with four small ones.
- **11, an append while a pack ends. A bug, shown, rare.** `pack_one` removes the
  stream from `waiting` after its commit. An append of the same moment has put its
  time there already, and that is lost. The next event, a minute late, then waits with
  those on time and stretches their segment. 26 times in 60 rounds of 200 streams,
  against 3797 where it went right. The answers stay right, only segments get longer.
  The port keeps the id of the head row with the time: a pack forgets only what is not
  newer than the last row it took. See `late.blood`.

From reading only:

- **1, a damaged shape** with whole fields and keys too: `Schema::parse` in
  `segment.rs` takes it, and values may go to the wrong events. Refuse it there. Needs
  a checksum that fits, so a bug of a writer rather than a bad disk.
- **3, a damaged stamp**: `spell` in `stamp.rs` computes `seconds * pow10(digits)`,
  which can overflow near the first and last times. A release build goes on with
  another fraction, a debug build panics. `wall.rem_euclid(pow10(digits))` can't.
- **12, a rice code with bytes behind its last value** is taken by `ints.rs`, which
  asks `short()` and not whether the code is at its end.
- **A count after a read met a damaged segment row**, not in the review: `list` fails,
  while `count` reads only times and answers. REC-06 wants both to fail. In `rows.rs`,
  `times_in` never looks at the segment's own row.
