# #64, a set of files as a cache: what every implementing agent reads first

You are building one slice of TinyStore's next release in a git worktree of
`D:\dev\projects\tinystore` (Windows 11, Git Bash for the shell; PowerShell
is also there). You are Opus, the model the owner trusts to write Rust. The
owner approved the API in `D:/dev/projects/tinystore/.scratch/files-cache/book.md`
(the sections of your slice, "Contracts" and "Decided"; the issue is
https://github.com/tinyshed/tinystore/issues/64): build it as it
reads, and where the book leaves something open or turns out wrong against
the code, decide the smallest thing that keeps its promise and say so in
your report. Never rename what the book names.

## Read before writing code

1. `AGENTS.md` at the repository's root: the rules of the code, comments,
   tests, contracts, commits. They are gates, not advice.
2. The skills in `.agents/skills/`: `api-change` (every call in Rust, Bun
   and Node, Python and Go, a guide in four languages), `wire-change` when
   your slice crosses the wire, `sdk`, `verify`, `platform-traps` before
   touching files, processes, sockets or stdio, `format-change` if you change
   a table, `docs` for guide pages.
3. The code you change, whole, and the tests beside it.

## How the work is done

- Everything in one worktree branch, in commits where the work is coherent
  (AGENTS.md "Commits": one Conventional Commits subject, English,
  imperative, lower case after the type, scoped; **no body, no trailers of
  any kind**; a `!` where a program's code breaks). Do not push, do not
  touch `main`, do not open a PR.
- Generated files are written, never edited: after a `.wire` change run
  `just protocol`; after doc comments change `cd web && bun run reference`;
  after the command line's help changes `just cli-json`.
- A promise you add goes into `CONTRACTS.md` with the id the book names, and
  the test that keeps it says `// contract: <ID>` (or the SDK's comment
  form).
- Tests through every way a store is reached for anything on the wire: the
  core in the process, a private child, a sidecar, a remote server (the `sdk`
  skill says how each SDK's suites run them).
- The guide of your engine in `docs/guides/<engine>/` changes in the commit
  that makes it true, in all four languages, plain developer English (the
  `docs` skill). Do not write a release page; I do that.
- Before each commit: `just quick`. After a change to an engine's imports,
  also `cargo clippy -p tinystore --no-default-features --features <engine>`
  (quick lints no feature alone, and CI does). Say in the report which checks
  ran and which could not.
- Other agents work in other worktrees on other slices at the same time.
  Stay inside your slice's files; where you must touch a shared file
  (`CONTRACTS.md`, a generated codec, `docs/README.md`), keep the change
  small, so that merges stay easy.

## Your report, under 400 words

The branch name and each commit's hash and subject; what you built against
the book, every place you departed from it and why; the checks you ran with
their result; what you could not test (a platform, a way of reaching the
store) and why; anything you noticed outside your slice and did not touch.

## Two slices at once, one file

Slice 1 (`idle`, `maxSize`, `whenFull`, `setMaxSize`, `trim`, `usage`,
metrics, `status --names`, the CLI) and slice 2 (`getOrCreate`) are built at
the same time from the same `main`, and both change blobs' schema. So that
the merge is mechanical:

- slice 1 owns migration **4** of blobs.db (`0004_cache.sql`) and migration
  **2** of a database's files (`0002_cache.sql`);
- slice 2 owns migration **5** of blobs.db (`0005_claims.sql`) and migration
  **3** of a database's files (`0003_claims.sql`), and adds only its claims
  table there. Where slice 2 needs `maxSize` or `whenFull` to refuse a
  result, it goes through the write path `put` already takes, which slice 1
  makes refuse; slice 2 tests that refusal only once both have landed, so
  leave that one test `#[ignore]` with the reason "needs slice 1" if it
  cannot pass alone.
- Contract ids: slice 1 BLOB-17 to 20, 23, 24; slice 2 BLOB-21 and 22.
- Both touch `blobs/files.rs`, the files' wire file and each SDK's files
  module: add, do not reorder, so that the hunks do not overlap.
