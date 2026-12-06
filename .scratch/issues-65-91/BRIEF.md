# Issues #65–#91: what every implementing agent reads first

You are building one slice of the polylms batch, issues #65 to #91, in a git
worktree of `D:\dev\projects\tinystore` (Windows 11, Git Bash for the shell;
PowerShell is also there). You are Opus, the model the owner trusts to write
Rust. The API is decided: build it as the books read, with
`D:\dev\projects\tinystore\.scratch\issues-65-91\DECISIONS.md` over them
(its contract ids, its decided open calls, its final names). Where a book
leaves something open or turns out wrong against the code, decide the
smallest thing that keeps its promise and say so in your report. Never
rename what DECISIONS.md names.

## Read before writing code

1. `AGENTS.md` at the repository's root: the rules of the code, comments,
   tests, contracts, commits. They are gates, not advice.
2. `DECISIONS.md`, then your slice's book sections in the same folder.
3. The skills in `.agents/skills/`: `api-change` (every call in Rust, Bun
   and Node, Python and Go, a guide in four languages), `wire-change` when
   your slice crosses the wire, `sdk`, `verify`, `platform-traps` before
   touching files, processes, sockets or stdio, `format-change` if you change
   a table or bytes, `docs` for guide pages.
4. The code you change, whole, and the tests beside it.

## How the work is done

- Set `CARGO_TARGET_DIR` to the build folder your slice names, so that
  worktrees do not rebuild into each other's target or fill one disk.
- Everything in one worktree branch, in commits where the work is coherent,
  an issue or a part of one a commit (AGENTS.md "Commits": one Conventional
  Commits subject, English, imperative, lower case after the type, scoped;
  **no body, no trailers of any kind**; a `!` where a program's code breaks
  or a meaning changes). Do not push, do not touch `main`, do not open a PR,
  do not close or comment on issues.
- Generated files are written, never edited: after a `.wire` change run
  `just protocol`; after doc comments change `cd web && bun run reference`;
  after the command line's help changes `just cli-json`.
- A promise goes into `CONTRACTS.md` with the id DECISIONS.md gives, and the
  test that keeps it says `// contract: <ID>` (or the SDK's comment form).
- Tests through every way a store is reached for anything on the wire: the
  core in the process, a private child, a sidecar, a remote server (the `sdk`
  skill says how each SDK's suites run them).
- The guide of your engine in `docs/guides/<engine>/` changes in the commit
  that makes it true, in all four languages, plain developer English (the
  `docs` skill). A bound you add or move goes into
  `docs/handbook/production/limits.md`. Do not write a release page.
- **No duplicated code.** Before writing a helper, grep for one that does the
  same; a near-copy is lifted into one shared function and every call site
  moved to it. The owner reads diffs for this.
- **Edge cases**: think through empty, null and absent values, zero, an old
  file a released version wrote, a closed store, a cancel racing an answer,
  Windows, the engine's feature alone, an older server or client over the
  wire. Test the ones that matter.
- Before each commit: `just quick`. After a change to an engine's imports,
  also `cargo clippy -p tinystore --no-default-features --features <engine>`.
  Say in the report which checks ran and which could not.
- Other agents work in other worktrees on other slices at the same time.
  Stay inside your slice's files; where you must touch a shared file
  (`CONTRACTS.md`, `limits.md`, a generated codec, `docs/README.md`), keep the
  change small, so that merges stay easy.

## Your report, under 400 words

The branch name and each commit's hash and subject; what you built against
the book, every place you departed from it and why; the checks you ran with
their result; what you could not test (a platform, a way of reaching the
store) and why; the edge cases you checked; anything you noticed outside
your slice and did not touch.
