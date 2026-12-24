# What came out

Measured in the morning of 24 December 2026 on a Ryzen 7 7700 (8 cores, 16 threads, 31 GB),
in a Debian container under Docker Desktop on Windows, with nothing else running. TinyStore at
`3b8989dd`, Rust 1.100.1, Blood 0.0.21. Five passes, the programs in turns, medians. Every
program answered every scene alike: `run.py` compares a check number.

`bench/scenes.md` says what the scenes do. The columns:

- **rust**: the original as it ships, with kv, records, metrics and search only. SQLite 3.53.2.
- **rust@kept**: the same program, glibc told to keep freed memory. What changes here is the
  allocator and not the language.
- **blood**: the port. SQLite 3.55.0.
- **blood-3532**: the port on the Rust's SQLite. It is level with `blood`, so the newer SQLite
  explains nothing.
- **bsqlite**: the port on the SQLite written in Blood, no C at all.

## Things done a second, more is better

| Scene                 | rust  | rust@kept | blood | blood-3532 | bsqlite | blood / rust | bsqlite / rust |
|-----------------------|-------|-----------|-------|------------|---------|--------------|----------------|
| start-empty           | 52    | 51        | 51    | 51         | 29      | 0.98         | 0.56           |
| kv-fill               | 105k  | 108k      | 99k   | 103k       | 38k     | 0.94         | 0.36           |
| start                 | 1.4k  | 1.6k      | 1.1k  | 1.1k       | 537     | 0.74         | 0.38           |
| kv-get, 1 caller      | 202k  | 200k      | 221k  | 224k       | 41k     | 1.10         | 0.20           |
| kv-get, 8 callers     | 1.49M | 1.62M     | 1.51M | 1.55M      | 231k    | 1.02         | 0.16           |
| kv-get, 64 callers    | 1.45M | 1.60M     | 1.03M | 968k       | 133k    | 0.71         | 0.09           |
| kv-get-big            | 178k  | 178k      | 182k  | 181k       | 34k     | 1.02         | 0.19           |
| kv-set-os, 1 caller   | 24k   | 25k       | 25k   | 26k        | 10k     | 1.04         | 0.42           |
| kv-set-os, 8 callers  | 46k   | 46k       | 45k   | 45k        | 13k     | 0.97         | 0.28           |
| kv-set-os, 64 callers | 93k   | 93k       | 94k   | 94k        | 20k     | 1.01         | 0.22           |
| kv-set, 1 caller      | 504   | 503       | 498   | 496        | 274     | 0.99         | 0.54           |
| kv-set, 8 callers     | 1.2k  | 1.3k      | 1.3k  | 1.3k       | 2.0k    | 1.05         | 1.65           |
| kv-set, 64 callers    | 12k   | 12k       | 6.1k  | 12k        | 9.4k    | 0.49         | 0.77           |
| records-append        | 300k  | 303k      | 369k  | 369k       | 252k    | 1.23         | 0.84           |
| records-list          | 808   | 802       | 2.4k  | 2.5k       | 857     | 3.02         | 1.06           |
| records-count         | 203   | 207       | 255   | 264        | 224     | 1.26         | 1.10           |
| records-one           | 13k   | 13k       | 13k   | 12k        | 7.1k    | 1.02         | 0.55           |
| metrics-ingest        | 610k  | 661k      | 712k  | 706k       | 387k    | 1.17         | 0.63           |
| metrics-read          | 7.6k  | 15k       | 16k   | 17k        | 3.2k    | 2.15         | 0.43           |
| metrics-sum           | 191   | 192       | 234   | 232        | 173     | 1.23         | 0.91           |
| search-fill           | 13k   | 12k       | 16k   | 16k        | 3.7k    | 1.24         | 0.29           |
| search-one            | 20k   | 21k       | 28k   | 27k        | 8.2k    | 1.39         | 0.41           |
| search-three          | 9.8k  | 10k       | 14k   | 14k        | 4.9k    | 1.46         | 0.50           |
| search-typo           | 8.7k  | 8.7k      | 11k   | 11k        | 4.0k    | 1.24         | 0.46           |

`start` opens kv and reads a key inside a running program, 0.7 ms against 0.9. A whole process,
from exec to exit, 60 runs each: rust 2.0 ms, blood 2.0, bsqlite 2.8.

**`kv-set` with 64 callers is not twice as slow.** The disk has a fast and a slow mood, and three
of the port's five passes met the slow one. Repeated in 13 turns: rust 12.4k, blood 12.2k,
blood-3532 12.2k.

Read these with care:

- `metrics-read`: all of the factor of two is glibc. Compare 15k and 16k.
- `records-list`: a small page. About half of the difference is reading ahead and glibc, see
  `rust.md`. With 28,000 unpacked events of another stream in the way it turns around: Rust 8.6 ms
  a page on its threads, the port 15.7.
- `kv-get`, 64 callers: the port loses. Its callers are 64 threads there on 16 processors.
- The port does less in places: no memory budget, no cancelling, no log of slow or damaged things,
  no background thread. `gaps.md` has the list. I can't say what share of the lead that is.

## Memory at its peak, MiB

| Scene                 | rust | rust@kept | blood | blood-3532 | bsqlite | blood / rust | bsqlite / rust |
|-----------------------|------|-----------|-------|------------|---------|--------------|----------------|
| start-empty           | 8.5  | 8.6       | 6.3   | 6.3        | 10.2    | 0.73         | 1.20           |
| kv-fill               | 21.6 | 21.4      | 21.5  | 22.5       | 39.2    | 0.99         | 1.81           |
| start                 | 8.2  | 8.1       | 6.3   | 6.4        | 10.3    | 0.77         | 1.26           |
| kv-get, 1 caller      | 10.4 | 10.9      | 10.4  | 10.2       | 14.4    | 1.00         | 1.39           |
| kv-get, 8 callers     | 19.0 | 18.9      | 18.1  | 18.1       | 25.9    | 0.95         | 1.36           |
| kv-get, 64 callers    | 24.0 | 23.9      | 28.7  | 28.6       | 48.4    | 1.20         | 2.02           |
| kv-get-big            | 8.9  | 8.8       | 7.1   | 7.2        | 11.9    | 0.80         | 1.34           |
| kv-set-os, 1 caller   | 11.1 | 11.2      | 10.0  | 9.9        | 27.9    | 0.90         | 2.52           |
| kv-set-os, 8 callers  | 12.9 | 12.9      | 12.1  | 12.4       | 29.3    | 0.94         | 2.27           |
| kv-set-os, 64 callers | 21.4 | 22.3      | 28.0  | 29.3       | 41.0    | 1.31         | 1.91           |
| kv-set, 1 caller      | 10.6 | 10.8      | 8.5   | 8.3        | 27.8    | 0.80         | 2.63           |
| kv-set, 8 callers     | 11.0 | 10.9      | 9.8   | 9.8        | 28.7    | 0.89         | 2.62           |
| kv-set, 64 callers    | 14.3 | 14.3      | 15.6  | 22.0       | 37.2    | 1.09         | 2.60           |
| records-append        | 26.6 | 25.3      | 19.2  | 19.1       | 24.8    | 0.72         | 0.93           |
| records-list          | 16.5 | 16.6      | 7.3   | 7.3        | 11.5    | 0.44         | 0.70           |
| records-count         | 17.9 | 18.1      | 7.6   | 7.4        | 11.8    | 0.42         | 0.66           |
| records-one           | 10.7 | 10.7      | 8.7   | 8.6        | 12.1    | 0.82         | 1.13           |
| metrics-ingest        | 12.3 | 12.4      | 12.8  | 12.9       | 16.8    | 1.04         | 1.36           |
| metrics-read          | 10.6 | 10.7      | 7.8   | 7.8        | 12.0    | 0.74         | 1.13           |
| metrics-sum           | 13.4 | 13.5      | 10.3  | 10.5       | 14.6    | 0.77         | 1.08           |
| search-fill           | 42.5 | 46.7      | 47.2  | 52.8       | 85.6    | 1.11         | 2.01           |
| search-one            | 11.6 | 11.6      | 8.5   | 8.4        | 11.8    | 0.74         | 1.02           |
| search-three          | 14.4 | 15.3      | 10.5  | 10.4       | 20.6    | 0.73         | 1.43           |
| search-typo           | 12.7 | 13.9      | 10.2  | 10.2       | 20.3    | 0.80         | 1.59           |

## Size of the program

| Program                           | MB   |
|-----------------------------------|------|
| rust, the four engines, stripped  | 8.98 |
| blood                             | 5.27 |
| bsqlite                           | 8.28 |

## Files

The three files that `run.py` measures are as large in the port as in the Rust, within a percent,
and each side reads what the other wrote.

## Building

`bench/builds.py`, 12 jobs, seconds. Tests of all four engines, or of kv alone, end when the tests
have passed. The Rust side has close to three times the code in these engines, so
part of the difference is the amount of code.

| What a programmer waits for         | rust | of it building | blood | rust / blood |
|-------------------------------------|------|----------------|-------|--------------|
| tests from nothing                  | 57.4 | 26.3           | 29.6  | 1.9          |
| tests, dependencies ready           | 45.7 | 18.4           | 30.1  | 1.5          |
| nothing changed                     | 27.4 | 0.05           | 24.4  | 1.1          |
| an edit, every test of four engines | 30.9 | 3.7            | 24.2  | 1.3          |
| one engine, first time              | 15.3 | 8.0            | 1.9   | 8.2          |
| an edit, one engine's tests         | 8.2  | 0.82           | 1.9   | 4.2          |
| a new test, one engine's tests      | 8.3  | 1.00           | 2.4   | 3.4          |
| check, first time                   | 6.8  | 6.8            | 2.2   | 3.1          |
| an edit, check                      | 0.93 | 0.91           | 0.04  | 23.6         |
| release program, from nothing       | 46.6 | 46.6           | 3.9   | 12.1         |
| an edit, release program            | 16.4 | 16.4           | 1.8   | 9.4          |

- An edit changes one function that every `set` goes through. `blood check` reads such an edit in
  0.04 s; I tried wrong ones too, and it refuses them in 0.13 s.
- From nothing, Rust also compiles its dependencies and SQLite. Blood's standard library comes
  compiled, and our SQLite is a library built once. "Dependencies ready" is the fairer line.
- Most of a run over four engines is the tests themselves, 27 s in the Rust. The two sides don't
  have the same tests, so compare the lines about one engine first.

## Lines of code

Without blank lines and comments. "Of unported files" are whole files the port left out. The rest
of the Rust still holds features the port lacks, so only the second table compares languages: its
files write and read the same bytes on both sides.

| part     | rust code | of unported files | blood code | rust tests | of unported files | blood tests |
|----------|-----------|-------------------|------------|------------|-------------------|-------------|
| sqlite   | 2945      | 1214              | 767        | 1434       | 832               | 416         |
| compress | 463       | 0                 | 326        | 219        | 0                 | 238         |
| kv       | 4269      | 3275              | 1802       | 1825       | 1599              | 1666        |
| records  | 6383      | 2366              | 4161       | 4518       | 2235              | 3317        |
| metrics  | 7870      | 5178              | 4573       | 3283       | 3782              | 2808        |
| search   | 6608      | 4256              | 4118       | 3081       | 2372              | 1650        |
| all      | 28538     | 16289             | 15747      | 14360      | 10820             | 10095       |

| formats  | rust lines | blood lines | rust characters | blood characters |
|----------|------------|-------------|-----------------|------------------|
| compress | 463        | 326         | 13343           | 8939             |
| metrics  | 2077       | 1776        | 67471           | 62297            |
| records  | 2168       | 1959        | 74795           | 71356            |

## Tests

604, all green: base 3, sqlite 21, store 2, testing 1, compress 16, kv 114, records 186, metrics 159,
search 102. Without C the same tests give kv 113 of 114, records 175 of 179, metrics 159 of 159,
search 102 of 102 (records had 179 then).
