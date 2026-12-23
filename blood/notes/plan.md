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
- [ ] `sqlite`: the shared writer, readers, checkpoints, migrations
- [ ] `store`: the directory and its lock, the clock, files opened for an engine
- [ ] bandage in `tools/check.sh`, the first commit of the branch
- [ ] by about 03:00: briefs, then an agent each for kv, records, metrics; search fourth, the first to go if time is short
- [ ] files read both ways, Rust and Blood
- [ ] by about 07:30: agents stopped, the lead reads the code
- [ ] benchmarks, the tables, the report to the owner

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
- A C call holds its thread of the pool: a run with 64 callers sets
  `BLOOD_THREADS` to at least as many.

## The Rust, meanwhile

- `main` has Rust 1.100.1 (`56a89047`) and `just t` (`3b8989dd`), pushed.
  CI 51446830689: all green but `lock::a_command_runs_while_it_holds_the_key…`
  on Windows, run again. The first hold lasts 4 s and each try beside it
  starts a process: on a slow runner the tries may miss it. Not proven; if it
  fails again, have the first hold last until the test has seen the refusal.
