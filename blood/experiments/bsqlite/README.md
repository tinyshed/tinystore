# The port without any C

An experiment, 24 December 2026. The port normally stands on the real SQLite, a
C library. Here it stands on `bsqlite`, the SQLite that Blood's authors wrote in
Blood, as it is in the compiler's repository at 0.0.21.

**It works.** All four engines run and give the same answers as on the real
SQLite, and 360 kills lost nothing. Most scenes are two to four times slower,
kv's reads five to seven times. Two things it lacks matter to us: it can't write
to our `records.db` and `metrics.db`, and it leaves deleted data in the file. I
would not keep real data in it yet, see "Would I trust data to it?".

No C of SQLite's is left in the program. It links only libc and libm, as every
Blood program does.

## How to run it

In the container:

    sh /src/blood/experiments/bsqlite/run.sh test kv
    sh /src/blood/experiments/bsqlite/run.sh build /work/no-c-out/bench
    sh /src/blood/experiments/bsqlite/run.sh left /work/no-c-out/bench

| Here                            | What it is                                                                 |
|---------------------------------|----------------------------------------------------------------------------|
| `sqlite/`                       | the files of our `sqlite` package that talk to the database, written anew  |
| `changes/`                      | SQL of kv and metrics that bsqlite refuses or runs badly, said another way |
| `run.sh`                        | puts these and the port together in `/work/no-c` and works there           |
| `trial/`, `crash.py`            | a program that writes numbers, and the script that kills it                |

Everything else is the port's own. If kv or metrics changes the SQL that
`changes/` touches, `run.sh` stops and the patch has to be made again.

`failure.blood` needed another version too, and `open.blood` is new. bsqlite
wants the database next to the query at every step, but our `Statement` is a
small value that doesn't carry one, so the open databases live in a table there.
Every `package.blood` also has to allow the clock, files and output, because
bsqlite asks for them.

## The tests

| Package   | Pass       | What fails                                                                            |
|-----------|------------|---------------------------------------------------------------------------------------|
| `sqlite`  | 21 of 21   |                                                                                       |
| `kv`      | 113 of 114 | a read may ask for memory 3 times. Here it is 108, bsqlite's own included             |
| `records` | 175 of 179 | two use `explain query plan`, one `pragma data_version`, one opens a file of the Rust |
| `metrics` | 159 of 159 |                                                                                       |
| `search`  | 102 of 102 | nothing, and its SQL needed no change                                                 |

One of the `sqlite` tests is new: readers that open while others write.

## What bsqlite lacks

**I found no wrong answer.** What it can't do, it refuses as "unsupported".

1. **Files that shrink.** It won't write to a file with `auto_vacuum`, and
   records and metrics create theirs with it. So **it can't open the
   `records.db` and `metrics.db` that the Rust or the port wrote**. Files of kv
   and search work both ways, and the port on the real SQLite reads all four
   from here. `sqlite3 records.db "pragma auto_vacuum = none; vacuum"` should
   make such a file usable: I tried that on a tiny one only.
2. **Deleted data stays in the file.** There is no `secure_delete`, so the bytes
   of a deleted value can still be found there. That breaks our contract REC-20.
3. **Some subqueries.** The smallest that show it:

   | Refused                                                            | Works                           |
   |--------------------------------------------------------------------|---------------------------------|
   | `insert into t values (2, (select max(v) from t))`                 | `insert into t select …`        |
   | `insert … on conflict (id) do update set v = (select 9)`           | ask first, then bind the answer |
   | `select id from c where exists (select 1 from m where m.w >= c.v)` | `left join`                     |

   `exists` is fine when one `=` is all that ties it to the row outside.

## What behaves differently

- **What is saved when: no difference.** With `full`, each commit is one write
  and one wait for the disk, and only then does the caller hear "saved". With
  `os` it doesn't wait. I watched this with `strace`.
- **Crashes.** I killed the writing program 360 times, with 1 and with 8 callers.
  The real `sqlite3` then checked each file: all were whole, and all 663,553
  numbers called saved were there. A power cut I could not try.
- **A full disk.** Writes fail and say why, the file stays whole, and writing
  goes on once there is room.
- **Locks.** The real `sqlite3` read and wrote a file 117 times each while we
  wrote 83,275 rows to it, with no error on either side.
- **Opening during a commit** fails at once with "database is locked". We now try
  again for up to five seconds.
- **Checkpoints** run inside a commit, not beside it as ours do. With a long read
  in the way, bsqlite tried again at every commit, and writes fell from about
  15,000 a second to 1,000. We now let the WAL grow between tries, and they stay
  above 20,000. The WAL grows for as long as the read lasts.
- **Damaged files.** I changed random bytes in 300 copies of a file: no crash, no
  hang. In 26 of them it answered where the real one said "damaged", and in 4 it
  was the other way round.

## Speed

A first look, one run each while other agents worked, so expect the numbers to
move. Both programs were built from the same sources, and all their answers agree.
Ryzen 7 7700, a container on Windows, SQLite 3.55.0. More is better.

| Scene                        | real SQLite | bsqlite | slower by |
|------------------------------|-------------|---------|-----------|
| `start`, stores opened /s    | 1,017       | 425     | 2.4       |
| `kv-get`, 1 caller, /s       | 219k        | 40k     | 5.5       |
| `kv-get`, 64 callers, /s     | 967k        | 134k    | 7.2       |
| `kv-set-os`, 1 caller, /s    | 24.7k       | 10.3k   | 2.4       |
| `kv-set-os`, 64 callers, /s  | 69.5k       | 17.8k   | 3.9       |
| `kv-set`, 64 callers, /s     | 8.0k        | 7.1k    | 1.1       |
| `records-append`, events /s  | 454k        | 311k    | 1.5       |
| `records-list`, pages /s     | 2,231       | 804     | 2.8       |
| `metrics-ingest`, samples /s | 674k        | 348k    | 1.9       |
| `metrics-read`, /s           | 14.7k       | 3.2k    | 4.6       |
| `search-fill`, documents /s  | 15.5k       | 3.7k    | 4.2       |
| `search-one`, /s             | 28.1k       | 8.1k    | 3.4       |

Why it is slower, and what helped:

- **The C interface was not the reason.** Without it, sets and searches take about
  as long as with it.
- **`start` took 30 ms** because bsqlite checks every page when it opens a file
  for writing. `open_writer_trusted` skips that, as SQLite does, and now it is
  2.4 ms.
- **`begin` is expensive.** Reading one key takes about 6 µs alone and 23 µs
  between `begin` and `rollback`. There bsqlite reads the WAL's index from the
  file, though it also has it in memory. We need the transaction, so that all
  queries of a read see the same moment. This is what I would ask its authors to
  change first.
- **`where id in (select value from json_each(…))` walks the whole table**: 889 µs
  for 12 rows out of 11,100. As a join it is 12 µs. That made `metrics-read` four
  times faster.
- **A query with a subquery is compiled again on every run.** kv used one to see
  whether a key had been cleared. As a query of its own, reads got a third
  faster.

## Would I trust data to it?

Not yet, though it did better than I expected: nothing I tried lost or changed a
saved row. But Blood calls itself pre-alpha, and one night of trials does not
replace the years SQLite has been tested for. For a cache, or data you can make
again: yes. For the only copy: no.

To go on with it, we need `auto_vacuum` and `secure_delete` from its authors, or
have to give up both.

## A bug of the port, found on the way

This one was on the **real** SQLite. Under steady writing the port's WAL kept
growing: to 807 MiB in five seconds of `kv-set-os` with 8 callers, and to 1,223 MiB
with 64. The Rust stayed near 128.

Once an attempt to restart the WAL had failed, `Checkpoints.after_commit` only asked
for a checkpoint on the side, and that never catches up with steady writes. The Rust
also runs one on the writer. The port does so now, with a test, and stays at 128 and
131 MiB.

## Not tried

- A power cut, or anything longer than some seconds.
- Damaged files under the engines: only with bsqlite's own command line.
- Keys chosen to collide in bsqlite's hash tables. It takes a random key against
  that when a file opens, and we give it none.
