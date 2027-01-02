---
name: verify
description: Use while working on an engine, to run its tests in seconds with just t, before committing or pushing a change to TinyStore, when reporting which checks ran, and whenever a test fails or seems flaky - just quick and just check, CI on Linux, macOS and Windows, lint for each platform and feature set, every SDK's suites, timings, and how to tell a flaky test from a broken one.
---

# Verifying a change

CI (`.github/workflows/ci.yml`) is the gate, and a red run is real. Every
push, to any branch, lints and tests the workspace on Linux, macOS and
Windows, each linting the code its platform compiles and the library with
each feature set alone, then builds the core and `tinystore` and runs Bun's
suites, Go's, Python's and Bun's again under Node over them. Its `quality`
job checks formatting, that every codec and vector is what `protocol/*.wire`
writes, that a test names every contract, each SDK's lint and types, and the
workflows. The Site workflow checks and tests `web/` on `main`, as `just web`
does here. Say in your report which checks ran, where, and which could not.

## While you work

- `just t kv`: one engine's tests with the library built for that engine
  alone, a rebuild of 2-3 s where every feature takes 14-27 s (Ryzen 7 7700,
  Windows 11, Rust 1.100.1, five jobs). `just t kv,backup` builds a part that
  needs another and runs the last one's tests; a second argument is a filter
  of your own, `just t kv bucket`. It is not the check before a commit: tests
  behind other features are not built, and `just t kv` runs 120 of kv's 223.
- Not `just t wire`: the wire speaks for every engine, and the test of its
  vectors fails without them all. `just quick` runs it.

## Runs that cost little

On a day of 435 runs, agents of an SDK built a core they had not changed for
37 minutes, 98 runs ended in a compile error, and a check of 30 seconds waited
behind a run of 20 minutes (2 January 2027, Ryzen 7 7700, Windows 11).

- **An SDK's work compiles no Rust.** `just build`, `python-core` and
  `node-core` put the core into `target/core/`, and take it from
  `target/cores/` when the same source was built before: a second. The key is a
  digest of `crates/` and what builds it, uncommitted edits included, and the
  last five stay. CI and a release never read it.
- **These need no core**, so they wait for no build: `just sdk-check`,
  `sdk-python-check`, `codec-go`, `codec-python`, `contracts`, `surface`,
  `tables`, `fmt-check`, and `bun run check` in `web/`.
- **Join steps with `&&`**, since after `;` the next one runs on the old build.
  A pipe answers with its last command: `set -o pipefail` before `| tail`.
- **Ask for failures alone**: `AGENT=1 bun test`, `pytest -q`, one file or one
  filter while you work.
- **Leave one line a run** where several share a machine: the name, when it was
  asked, began and ended, and its exit. Without it nobody can say what waited.

## Before every commit

- `just quick`: what changed since the branch's upstream, the working tree
  and new files included, in minutes: formatting, clippy, the tests of each
  area touched, the area's lint set alone and the widest (four sets for a
  root file or what every engine stands on, where CI runs all of them), and
  each SDK the change reaches. Its table of what runs for what is at the top
  of `tools/quick.ts`; `QUICK_PLAN=1 just quick` prints it and runs nothing.
  Then commit and push: the owner does not wait on a local full run.

## After the push

- CI is the full run: `gh run list --branch main`, then `gh run view <id>
  --log-failed` for what failed, fixed in the next commit. A push cancels
  the run before it on the same branch, and a change of `docs/`, `web/`,
  `.agents/` or the root's README and AGENTS alone starts none.
- A run red only because GitHub had no macOS machine, a job "cancelled" with
  no step run, wants `gh run rerun <id> --failed` and no new push. A push cancels
  the jobs still under way: when one has failed, read the others first.
- `just check` runs all of CI here, half an hour: for a change too wide for
  `just quick`, or a platform's failure to reproduce before pushing again.
- Run `just` from Git Bash on Windows: a recipe runs in PowerShell, and
  `sdk-go`'s `test -z` finds `test` only on Git's `PATH`.
- `just lint-actions` needs Docker; Docker Desktop may be stopped
  (`platform-traps`).
- `just test-linux`: clippy and the tests in a Linux container, for a host
  that is not Linux; CI runs Linux anyway.
- Never while a measurement runs: a build beside it moves its numbers.

## A test that fails, or seems to

- A suite of an SDK that fails now and then on CI: `gh workflow run ci.yml
  --ref <branch> -f repeat=10 -f suites='["python"]' -f systems='["windows-latest"]'`
  runs it ten times and counts the failures, beside the branch's own run;
  without `suites`, Bun's and Python's. A suite is run another way, on more
  processors above all, once such a run is clean: Python's was on Linux, and
  Bun's with `--parallel` was not.
- Reproduce before theorising: the test alone a few hundred times,
  `cargo test -p tinystore --lib <name>` in a loop, then its module's tests
  while another suite runs beside it for load.
- A test that passes alone and fails under load usually times something
  from the wrong start: take the start before the thing whose clock you
  compare with, or give the store a `TestClock`.
- A test file whose process never exits: a call, a worker, a subscription,
  a watch or a lock is still open. A store left open holds no loop by itself
  (STORE-16).
- Prove a new test tests something: break the code it guards for a moment,
  watch it fail, put the code back, and check with `git diff` that it is.
- Never weaken or delete a test to make a change pass; when behaviour
  changes on purpose, change the test and say what the new contract is.
- A failure in CI: `gh run list --branch <branch>`, then `gh run view <id>
  --log-failed`.

## Timings

A timing beside the code is an `#[ignore]` test, run by hand with
`cargo test --release -p tinystore --lib <name> -- --ignored --nocapture`.
It compares what it measures against what it replaces in the same run, in
turns, the median of several passes, and its numbers go into a research round with the machine, the versions and the command (AGENTS.md
"Measurements"). A run whose passes differ by more than the effect measured
says nothing: make each pass longer before believing it.

## After the checks

State what changed, which checks ran on which platform, what could not run
and why. Do not claim a platform was tested from another operating system:
the Linux container is not macOS, and only CI's macOS runner runs there.
