# 0.9.0: what every implementing agent reads first

You are building one slice of TinyStore 0.9.0 in a git worktree of
`D:\dev\projects\tinystore` (Windows 11, Git Bash for the shell; PowerShell
is also there). You are Opus, the model the owner trusts to write Rust. The
owner approved the API in `D:\dev\projects\tinystore\.scratch\0.9.0\book.md`
(the section of your slice and "Approved, 16 November"): build it as it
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
