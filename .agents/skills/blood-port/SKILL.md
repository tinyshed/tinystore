---
name: blood-port
description: Use before writing, testing or measuring any code of the Blood port of TinyStore under blood/ - its scope and rules, what must stay the same as the Rust and what may be faster, how to build and test in the container, how findings about the Rust are written down, and how numbers are taken.
---

# The Blood port

An experiment on the branch `blood`: kv, records, metrics and search over
one shared SQLite layer. It answers three questions:
how fast it builds, how fast it runs, and what the rewrite teaches about the
Rust. It is not a product, and nothing of it reaches `main`.

Read the `blood` skill first, then `guide/ownership.md`, `guide/ffi.md` and
`guide/concurrency.md` beside it. Blood changes weekly: trust the skill, the
compiler and `/work/ref-blood` over what you remember of any language.

## What stays the same

1. **The contracts.** CONTRACTS.md holds for what is ported. A contract
   dropped is a line in `blood/notes/gaps.md`, never a silence.
2. **The bytes in the files.** The schema, the paths, a row's encoding and a
   block's are the Rust's. The proof runs both ways: Rust reads a file the
   port wrote, and the port reads one Rust wrote.
3. **The SQLite.** The C library with the Rust's flags and pragmas, a sync a
   commit with `full`; never `bsqlite`. The port runs the newest release,
   3.55.0, and the Rust stays at its own 3.53.2, so the numbers are also
   taken with the port on 3.53.2 (`tools/vendor.sh crate`).
4. **The tests.** Port a behaviour's tests with it, under the Rust test's
   name. A test is never weakened to pass: one that cannot be ported is a
   line in `gaps.md` with why.

## What may change

Everything inside. Do not transliterate Rust: take the contract, the format
and the tests, and write what Blood does well. A faster algorithm, fewer
copies and fewer statements are wanted, with a measurement of before and
after on the same input. A speed gained by dropping a check, a sync or a
bound is a bug.

## Code someone can keep

This comes before speed and before how much is ported. Half the engines, clean,
beat all of them as a heap.

- **Layers, one way down**: `kv`, `records`, `metrics`, `search` stand on
  `store`, `store` on `sqlite`. An engine names no other engine; what two
  would both write goes to a package below them. SQL and C are called in
  `sqlite` and in an engine's one file of statements, nowhere else.
  `blood/bandage.toml` holds this, and a violation is a failure.
- **A file is one idea** with a sentence at its top that says it. Past 400
  lines, look for the second idea in it.
- **A public function reads as a list of steps**, each a call named with a
  verb. Over 40 lines needs a reason, over 60 is split.
- **Names a newcomer reads once**, so that most code needs no comment.
- **One byte layout, one parser**, and no block of code twice.
- **Swap by a service, not by a flag**: the clock, the disk and a store's
  settings come in through `needs`, which the tests replace.
- `Unsafe` only in `sqlite`, each use with what it relies on.

### Comments

A person opens the file to find out what a function is for and what they must
know to call it or change it. Write for them, the way you would tell a
colleague at the next desk.

- First sentence: what it does, in plain words. Then, only if it matters,
  what breaks if you get it wrong.
- Short sentences, everyday words, "you" and "we" are fine. Name the thing:
  "the writer lock", not "what its owner holds".
- No comment where the name says it all. Never the line below in other words.
- Say the reason with its consequence: "Close statements first, or SQLite
  keeps the file open."
- The Rust's comments are not a model: they are dense and roundabout. Take the
  fact from them and say it anew.

| Not this                                                                  | This                                                                            |
|---------------------------------------------------------------------------|---------------------------------------------------------------------------------|
| Each setting is the connection's own, so a reader opened again is the same | SQLite forgets settings when a connection closes, so we set them on every open. |
| Ends a read, so that the statement holds no snapshot and can run again.   | Call this when you are done with the rows. Until then the read blocks cleanup.  |
| What a code of SQLite's means to a caller.                                | Turns SQLite's error codes into our `base.Error`.                               |

The same goes for the text of errors and for notes: a person reads them.

A package is done when `blood check`, `blood lint`, its tests and `bandage`
pass and the lead has read it. The lead sends back what reads badly, whatever
its tests say.

Left out, and said in `gaps.md`: replication, the wire, the SDKs, `aio`,
backup, encryption, a store's own metrics, macOS and Windows.

## Finding something in the Rust

A bug, a needless copy or a faster way that the Rust could take too goes to
`blood/notes/rust.md`: the file and line, what is wrong or slow, how you
know, and what to do. Do not edit `crates/`: the lead makes the change on its
own branch with a test, a measurement and `just quick`.

## Where things run

Nothing builds on the machine the agent runs on. Everything runs in the
container `tinystore-blood-lab` on the owner's PC, through the computer's
`run_command`:

    docker exec tinystore-blood-lab sh /src/blood/tools/b kv test kv

The first word names your lane, which has a store of its own.

`/src` is this checkout, `/work` a volume for what is built,
`/work/ref-blood` Blood's own source at the release in use. An agent works in
its own package's folder, runs its own package's tests, and gives a build at
most four jobs. No agent runs git, touches another package, restarts the
container or measures: the lead does.

## Work that repeats

The third time you write the same shape, look up the same signature or fall
into the same trap, stop and report it to the lead: what repeats, the places,
and what would end it, a function in a package below, a trait, a tool or a
paragraph of this skill. The lead makes it once for everyone and tells the
others. Do not copy it a fourth time, and do not write a shared helper of your
own that a neighbour cannot see.

What is there already: `testing.TempStore`, a store in a folder of its own on a
clock the test moves, with `testing.Services` to `provide`, `testing.number` for
a query's number and `testing.kind_of` for the error a call failed with. An
engine names the package in `test_deps`; `kv/fixture_tests.blood` shows the use.

## What Blood is like

Keep `blood/notes/impressions/<package>.md` as you go, not from memory at the
end. What took one try and what took five; which message of the compiler sent
you straight to the fix and which sent you astray; what you missed from Rust
and what you would take back to it; where the language made the design better
and where it forced it. An example with each, a few lines long. "It is nice"
says nothing. End with one paragraph: would you write the next engine in it?

## Review by another model

Whoever wrote the code does not see its holes, so another family of models
reads it. The lead runs the reviews: an agent only says its piece is ready.

| Who    | Model           | What it gets                                                     |
|--------|-----------------|------------------------------------------------------------------|
| Helium | `gemini-helium` | one file or one function, as soon as it passes: quick and narrow |
| Neon   | `gemini-4-neon` | a whole finished module once: its quota is small, never pieces   |

1. The piece passes `tools/check.sh` first. No quota goes on what the compiler
   would say.
2. `delegate_task`, role `review`, provider `antigravity` in the owner's
   environment HOME (find both with `t3_environment_links` and
   `orchestrator_capabilities`; ids change). It runs on Windows, so give paths
   as `D:\dev\projects\tinystore\.scratch\blood\…`.
3. The brief names the files, the Rust they come from, the contracts by id, and
   says: read only, change nothing, run nothing, start no agents of your own.
   It asks for bugs with the input that shows each, differences from the Rust's
   behaviour, races and lost errors, and what a newcomer cannot follow. Each
   finding has a file, a line and how sure the reviewer is. "Nothing found" is
   a good answer.
4. The reviewer does not know Blood: tell it to read `.agents/skills/blood`.
   A finding about the language itself is checked against the compiler.
5. **A finding is a guess until a test shows it.** The author writes the test
   that fails, then the fix, or says in one line why it is not a bug.
6. After the fixes, the same reviewer's thread looks once more, at the changes
   only. Two rounds at most, then the lead decides.

## A bug of the compiler

Cut it to the smallest program that shows it, write it in
`blood/notes/compiler.md` with the version and a way round, use the way
round, and go on. Twenty minutes without a way round: report it and take the
next piece.

## Numbers

The lead takes them, alone on the machine, once every agent has stopped.

- Release builds of both, in one container, SQLite built by the same clang
  with the same flags. Rust is measured as it ships and also with
  `-C target-cpu=x86-64-v3 -C overflow-checks=yes`, which is what Blood does.
- The same work on the same data, the two in turns, the median of several
  passes, with the spread. The scope each side covers is said beside it.
- **Builds**: from nothing, after a changed body, after a new test, the check
  alone; peak memory of the compiler. Against the Rust cut to the same
  engines, not the whole library.
- **A program**: size of the stripped binary, time from start to the first
  answer on an empty and on a full store, RSS idle, after load and at its peak.
- **kv**: reads and writes by 1, 8 and 64 callers, small and large values,
  p50 and p99, syncs a commit carries.
- **records and metrics**: ingest, packing, a read of a range, an aggregate,
  bytes an event and bytes a sample in the file.
- **search**: indexing, a word, a filter, a misspelt word, vectors; the same
  answers from both, checked before a time is believed.
- **The code**: lines of each engine, tests ported and tests left.

What is not ported is not measured, and its row says so.
