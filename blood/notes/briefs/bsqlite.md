# Brief: the port without any C

Read `notes/briefs/everyone.md` first, all of it: its rules hold here too.

Blood's authors wrote SQLite again in Blood, `bsqlite`, in the compiler's own
repository: `/work/ref-blood/pkg/bsqlite` in the container. The owner wants to
know what happens if our port stands on it, with no C in the program at all.
This is an experiment beside the port. The port itself stays on the real SQLite.

## What is known

`bench/on-bsqlite.sh` already runs the port on bsqlite through the C interface
that comes with it. Read that script: it lists what bsqlite does not have and
what was changed for it. With those changes kv, records and search run and give
the right answers, 109 of kv's 114 tests pass, and it is three to four times
slower than the real one:

| Scene                      | real SQLite | bsqlite through C |
|----------------------------|-------------|-------------------|
| `start`, ms                | 1           | 29                |
| `kv-get`, one caller, /s   | 200k        | 63k               |
| `kv-set-os`, one caller, /s | 24k        | 11k               |
| `search-one`, /s           | 18k         | 4.7k              |

## What to make

Everything in `blood/experiments/bsqlite/`, nothing outside it.

1. **The package `sqlite` again, over bsqlite's own API** (`Database`,
   `prepare`, `Statement`, `step`, see its README), with the same public names
   as `blood/sqlite`, so that the engines above compile without a change. Only
   `lib.blood`, `statement.blood` and `connection.blood` should need another
   version. The group commit, the readers and the migrations stay the port's:
   take them from `blood/sqlite` when you build, don't copy them here.
2. **`run.sh`**, which puts the port and your files together in a folder of its
   own, `/work/no-c`, and tests a package or builds the benchmark program there.
   Adding bsqlite to that workspace is part of it. No C library is linked:
   check with `ldd` and `nm` what is left.
3. The tests of `sqlite`, `kv`, `records`, `metrics` and `search` on it, one
   package at a time. For each that fails: is it bsqlite that lacks something,
   says something wrong, or is it us? A wrong answer of bsqlite is the most
   interesting find: cut it to the smallest SQL that shows it.
4. Why is it slower? `start` takes 29 ms: it seems to check the whole file when
   it opens, and there may be a way to say it is trusted. Look for what we do in
   a way that does not suit it, such as compiling a statement again. Don't change
   bsqlite.

If the types can't be made to fit in an hour, stop and say what is in the way.

## Report

`blood/experiments/bsqlite/README.md`, for the owner, short and plain: what works,
what does not and why, what is different in behaviour (locks, waiting, crashes,
what is saved when), and whether you would trust data to it. A first look at speed
with `bench/scenes.md`'s program is fine, one run each; the lead takes the real
numbers later. Stop at 06:45 Moscow time at the latest.
