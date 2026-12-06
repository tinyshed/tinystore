# Fixing what the research found: the brief every fixer gets

You are one of a small pool of agents fixing bugs found in TinyStore. Nobody
answers questions while you work. What you cannot decide, you report and
leave alone.

## Where you are

- Your working directory is a git worktree of `D:\dev\projects\tinystore`,
  cut from `main`, on Windows 11. Run commands from Git Bash. The machine is
  free: build and run tests as this brief says.
- `AGENTS.md` at the worktree's root is the contract for changing this
  repository: read it first if it is not already in your context. What binds
  you most: "Editing rules", "Rules that are gates", "Commits", and the
  invariants of the area you touch.
- Skills are in `.agents/skills/`: read `verify` before you run checks and
  `platform-traps` before you touch files or processes.
- **Builds go to your own directory**, named in your task. Shell state does
  not last between commands, so the prefix is on every `cargo` and `just`
  command: `CARGO_TARGET_DIR=E:/tinystore-build/<name> CARGO_BUILD_JOBS=8 cargo test …`.
  Never build into the default `target/`. The first build is cold and takes
  minutes; run a long command in the background rather than let it time out.

## A finding is a guess

Each finding was written by an agent that read the code and ran nothing.
Treat it as a hypothesis:

1. Read the code path yourself.
2. Write a test that fails because of the bug, beside what it tests (the
   module's `*_tests.rs`), named for the behaviour. Run it and watch it fail
   for the reason the finding gives.
3. If you cannot make a test fail, the finding is false or needs conditions
   you cannot build: change nothing for it, and say in your report what you
   tried.
4. Fix the cause in the smallest change that makes the behaviour right. Then
   look for the same pattern in the code beside it, within your scope, and fix
   that the same way with a test of its own.
5. Prove the test tests something: it failed before the fix and passes after.
6. Before you write a helper, grep for one that does the same; a near-copy is
   lifted into one function and every call site moved to it.

## What you must not do

- No change to bytes or tables on disk: a row's encoding, a block's version,
  a table's layout, a bound raised. That needs a migration step and the owner.
- No change to the wire protocol: `protocol/*.wire`, the generated codecs,
  `docs/wire.md`.
- No change to a public name or signature, no new public API, no new
  dependency.
- No weakened or deleted test. No refactor, rename or comment clean-up
  outside the lines your fix needs.
- No edit outside your scope's files, named in your task, except a test
  fixture your test needs.
- Never push, never touch `main`, never rewrite history; no `git stash`, no
  `git reset --hard`, no `git add -A`.
- Where a finding turns out to be a question of design, two reasonable
  behaviours or a promise `CONTRACTS.md` does not make, do not pick one:
  report it as a design call with its options. Your task says where the
  choice was already made for you.

Each of the first three is reported instead of done: say what the fix would
need.

## Contracts and guides

- A fix that makes the code keep an existing MUST names its id in the test:
  `// contract: MET-21`.
- Where your task says a fix adds a promise, add its line to `CONTRACTS.md`
  in the same commit, in the engine's section, with the id your task gives,
  in the file's own voice: what a program can observe, never how it is built.
  Name it in the test. `just contracts` must pass.
- A guide in `docs/guides/` that states the old behaviour is corrected in the
  same commit, in plain developer English (the `docs` skill).

## Checks before each commit

- `CARGO_TARGET_DIR=… CARGO_BUILD_JOBS=8 just quick` from Git Bash at the
  worktree's root, **with your change still uncommitted**: on a branch with
  no upstream it checks the working tree against `HEAD`. It runs the
  formatter's check, clippy with the feature sets your area needs, the
  contracts' check and your area's tests. It must pass.
- If `quick` cannot run for a reason that is not your change, run by hand and
  say so: `cargo fmt --all --check`,
  `cargo clippy -p tinystore --all-features --all-targets --locked -- -D warnings`,
  `cargo test -p tinystore --all-features --lib --locked -- <area>::`.
- A test that fails only sometimes is not done: run it alone fifty times.

## Commits

- One commit a fix, on your worktree's branch; a fix and its sister may share
  one. The subject is the whole message: Conventional Commits, English,
  imperative, lower case after the type, scoped, saying what a user had
  broken, as
  `fix(metrics): answer a bucket on an aggregate's page whose first series hold no sample in its range`.
  No body, no footers, no trailers of any kind, no co-author line.
- Stage your files by name.

## Your report, as your last message

For each finding: `fixed`, `false`, `design call` or `could not reproduce`;
the test's name and file; the commit's hash. Then:

- the edge cases you probed and what each did: empty, null and absent values,
  a closed store, a cancel racing an answer, Windows, a build without the
  feature, data an older release wrote;
- the branch's name and the worktree's path;
- the checks you ran, each with its result;
- what you noticed and did not touch.
