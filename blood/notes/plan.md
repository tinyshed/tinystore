# The night's plan

The lead's own page: read it first after a context was cut, and keep it true
as things move. The rules are the skill `blood-port`; this is where we stand.

## What the owner asked

- Port kv, records, metrics and search to Blood with Opus 5.6 agents, the lead
  orchestrating, as an experiment. Asked on the night of 24 December 2026.
- **Done by 09:30 Moscow time**, the PC's own clock, comparison tables
  included: build times, time to start, RSS, binary size, kv, records,
  metrics, search, each against the Rust.
- **Code someone can keep and a flexible architecture come first**, before
  speed and before how much is ported. No spaghetti.
- Speeding things up is welcome where the tests pass, in the Rust too: agents
  report what they find there, the lead changes it.
- Agents say what the language is like to write, and hand the lead any work
  that repeats, to become a skill or shared code.
- SQLite 3.55.0 for Blood; the Rust stays on its own.
- Another model reviews: Helium small pieces, Neon a whole module once. How is
  in the skill; the environment is HOME, `d262afa3-34e3-459d-8f11-d1ad5328ca70`.
- Comments for people, in plain words: the skill's table shows how.
- Nothing builds on the VM. For this night the PC may give 12 threads and
  several builds at once, and the owner accepted what it costs in limits.
- The owner reads Russian, in plain words, and asks how it goes: answer with
  `send_to_user` and go on working.

## Where things are

| What                | Where                                                                      |
|---------------------|----------------------------------------------------------------------------|
| the branch `blood`  | a clone of its own: `D:\dev\projects\tinystore\.scratch\blood`, no push yet |
| the same from the VM | `/d/dev/projects/tinystore/.scratch/blood`                                 |
| the container       | `tinystore-blood-lab`, image `tinystore-blood` (Rust 1.100.1, Blood 0.0.21) |
| run something       | `docker exec tinystore-blood-lab sh /src/blood/tools/check.sh sqlite`       |
| Blood's own source  | `/work/ref-blood` in the container                                         |
| bandage, built      | the volume `tinystore-blood-bandage`, `/work/bandage/bandage`              |

Write a script to a file and run that: quotes and `\r` do not survive
PowerShell on their way to `sh`.

## The steps

- [x] the container, the skills, the rules, SQLite as a library (a test after an edit: 0.29 s)
- [x] `base`: the error
- [x] `sqlite`: connections and statements
- [x] `sqlite`: the shared writer, readers, checkpoints, migrations (10 tests)
- [x] `store`: the directory and its lock, the clock (2 tests)
- [x] `tools/check.sh`: check, tests, lint and bandage; a lane a package (`tools/b`)
- [x] 01:45: four agents started, briefs in `notes/briefs/`
- [x] Helium's review of `sqlite`: 18 findings, the real ones fixed with tests
      (15 pass), the rest in `notes/gaps.md`. The Rust has none of them.
- [x] the Rust side of the benchmarks: `bench/rust`, scenes in `bench/scenes.md`,
      built by `bench/build-rust.sh`, every scene ran
- [x] the Blood side of the scenes, all four engines: every answer the same as the
      Rust's on the first run (02:20). `bench/run.py`, `table.py`, `builds.py`,
      `build-programs.sh`, `lines.py`
- [x] kv: read, committed; Neon found 20 things, the agent fixed them, 114 tests
- [x] files both ways: `bench/swap.sh kv`; `search/exchange/run.sh` and
      `metrics/exchange/run.sh` by their agents
- [x] `testing`: the store every engine's tests open
- [x] all four engines written and committed by 02:58, then Neon's reviews of each
      (`notes/reviews/*-neon.md`)
- [x] kv and search: reviews worked in
- [x] metrics: review worked in, 159 tests
- [x] records: review worked in, 186 tests, Helium's second look worked in
- [x] no C at all, on `bsqlite` (03:20): works, two to seven times slower, `experiments/bsqlite/README.md`.
- [x] `Connection.exec`, once `batch`; every package and the boundaries checked together at 03:35, 603 tests
- [x] benchmarks and the tables (06:45): `notes/results.md`
- [x] `kv-finds` is in `main`, and two speedups the port led to: memory kept on glibc, no threads for a small page
- [x] the port as a library, in Bun, on Linux and Windows: `experiments/library/README.md`
- [ ] the owner decides what happens to `blood`; the branch is not pushed

## The agents

Started at 01:45 with `delegate_task`, Claude Opus 5.6, effort high. A task's
end wakes the lead; do not poll. Message one with `t3_thread_send` to its
thread. Thread ids are `thread:` + `delegated-task:command%3Amcp%3A4043ddd2-7bbe-4b4e-8ff0-bd63d440af24%3Adelegate-task%3A` + this:

| Engine              | The id's end                           |
|---------------------|----------------------------------------|
| kv, finished 02:01  | `188fa14b-598a-486b-9e76-4b764f6124ff` |
| metrics, `compress` | `6327044b-9bbe-4efc-be9e-e6d01afb8fa0` |
| records             | `c658480d-8b25-4fb5-a7b3-28ae4d87c00a` |
| search              | `1f61a02d-b69d-4370-8305-2e03889bdfe2` |

The fifth, without C, has a thread of its own: `thread:` +
`delegated-task:command%3Amcp%3A8c175fa5-e053-47d3-97f4-34019bf11f9c%3Adelegate-task%3A`
+ `d1f681f4-6bbd-4e99-acab-5da509517d50`.

Reviews go to HOME, provider `antigravity`, project tinystore there:
`1a6d6164-7187-4a3f-8fd6-7827e896f7db`.

## Decisions

- **A write is a value, not a closure.** Blood's closures cannot be stored, so
  a group of commits cannot queue them as the Rust does. A file is generic
  over its engine's write and answer, the engine passes the one function that
  applies a write, and whoever leads applies them all. Each waiting caller has
  a channel that brings it the lead or its answer. What a file is given returns
  a `Result`, since a closure's type cannot name its error. A lone write skips
  the line.
- **A batch of one write needs no savepoint**: its transaction is one. The
  Rust makes one always; measure it there too.
- **A file is `linear`**: opened once, closed by a move, lent to tasks.
- **Given SQL is out**: no engine ported here runs a program's statement, so
  the authorizer and the commit hook are gaps, not losses.
- **SQLite takes our locks**, in `sqlite/shim.c`: with its own, 8 readers were
  nine times slower than the Rust. With ours and a kept `rollback`, a point read
  is level with it (a first look at 02:00, agents running beside).
- **glibc's allocator is half of some differences**: it gives memory back after each
  read. `run.py` runs `rust@kept` with that turned off, to tell the language from
  the allocator. See `notes/rust.md`.
- **Search**: the Rust's `maintain` is our `optimize`.
- **The scenes must be fair**: in the Rust, bytes are `kv::Bytes`; `Vec<u8>` is
  JSON there and made it look eight times slower.
- A C call holds its thread of the pool: a run with 64 callers sets
  `BLOOD_THREADS` to at least as many.

## The Rust, meanwhile

- `main` has Rust 1.100.1 (`56a89047`) and `just t` (`3b8989dd`), pushed, CI
  51446830689 green on every platform at the second try.
- To do on `main` after the night: `crates/cli/tests/cli/lock.rs`, the test
  `a_command_runs_while_it_holds_the_key…` failed once on a slow Windows runner.
  The first hold lasts 4 s and each try beside it starts a process, so the tries
  can miss it. Have the hold last until the test has seen the refusal.
- Branch `kv-finds`, a worktree at `.scratch/kv-finds`, upstream `main`, six commits,
  not pushed: ask the owner, who should see the two bugs first.
  - `fix(search)`: a purge damaged large indexes, in releases since 0.5.1. Reproduced
    on a release build, 230,000 documents. Neon found it in the port.
  - `fix(records)`: `top`, `count` by name and aggregates counted events twice while
    segments merged. Found by the records agent, 9795 for 9600 in the test.
  - `fix(records)` twice more: an event from before 1970, a segment a delete emptied.
  - `perf(metrics)` and `fix(kv)`: small.
  - `just quick` passed (2459 tests); after it only two `cfg_attr` lines changed, and the
    lints of `records`, `metrics` and the workspace pass.
  - Looked at and not a bug in the Rust: Neon's 2.2 of metrics.
- What the port found for the Rust: `notes/rust.md`.
