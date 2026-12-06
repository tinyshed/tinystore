# Code review brief

You review one area of TinyStore, an embedded data runtime on SQLite written
in Rust (`crates/tinystore` is the library, one module an engine). Your area
and the files it holds are named in your prompt. Nobody will edit code from
your report without checking it first, so say what you saw, where, and how
sure you are; do not soften or pad.

## Before you start

Read the repository's conventions in `D:\dev\projects\tinystore\AGENTS.md`:
only its sections `## Crates`, `## Runtime`, `## SQLite` and `## Editing
rules` (use Grep to find their line numbers, then Read those ranges). They
define what counts as a bad comment, a bad name, too long a function, and
where shared code belongs. Skip its huge status table.

## Then

Read every file of your area that is not a test in full, every line. Use
Read with `offset` and `limit` for files over 2000 lines. Of a test file
(`*_tests.rs`, `fixture.rs`, a `mod tests`), read the test names and what
each asserts; read one in full only where you suspect it. You may Grep the
rest of `crates/` to check whether something you found is duplicated
elsewhere, but do not read other areas in full.

You write two files: a map of your area and a report of findings. Both
paths are in your prompt.

## What to look for

| Kind        | What it means                                                                                                                      |
|-------------|------------------------------------------------------------------------------------------------------------------------------------|
| `comment`   | a comment that restates the code, repeats another comment, is stale against the code, is unclear, or is longer than its reason     |
| `name`      | an identifier a reader who never saw the code would misread or have to look up                                                     |
| `duplicate` | code repeated within your area that could be one function                                                                          |
| `shareable` | code your area has that another engine or module also has (Grep to confirm and name where), which could move to the root           |
| `dead`      | code, a parameter, a field or a branch that nothing uses or that cannot run                                                        |
| `shape`     | a function over 60 lines, a line over 120 columns, more than four parameters, a module-wide `allow`, nesting a reader gets lost in |
| `test`      | a test that asserts nothing that matters, duplicates another, sleeps for timing, is flaky by design, or a behaviour with no test   |
| `bug`       | something you believe is wrong: a race, a lost error, a wrong bound, an unchecked overflow, a promise of a comment the code breaks |
| `rule`      | a breach of a rule in AGENTS.md's sections above                                                                                   |

Prefer few findings you are sure of over many guesses. Do not report style
that rustfmt or clippy already decides. Do not propose new features.

## Map

The map lets a later reader, human or agent, work in your area without
reading it first. Write it from the code, never from a comment you could not
check, and mark what you only infer with "(inferred)". At most about 400
lines:

```markdown
# <area>: map

As read at commit 3e5ab4b, 18 October 2026.

## What it is
Two or three sentences: what the area does for a program, and what it stands on.

## Files
| File | What it holds |   (one line a file, tests included)

## Types and functions
For each main type: what it is, its fields that matter, and its public
functions with their signatures; then the internal functions a change is most
likely to touch, `path:line` each.

## How a write goes
Step by step, from the public call to the bytes on disk, naming each function.

## How a read goes
The same for a read.

## On disk
Files, SQLite tables and their columns, keys, what each row holds, formats
and their versions.

## Threads and background work
What runs where, what it holds, how it stops.

## Invariants
What must stay true, and the code or the test that keeps it.

## Edges
What it calls in other modules, and what calls it: the wire, the CLI,
another engine through `inside.rs` or `engine::SharedFile`.
```

## Report

Write the map and the report with the Write tool, each to the path your
prompt gives, and to no other file. Edit nothing, run no command, use no
Bash. The report:

```markdown
# <area>

Files read: <count>, <lines> lines.

## Findings

| #  | Kind      | Where              | What                                   | Change                                  | Sure |
|----|-----------|--------------------|----------------------------------------|-----------------------------------------|------|
| 1  | duplicate | `kv/bucket.rs:120` | `parse_key` and `key_of` do one thing  | keep `parse_key`, call it from `key_of` | 4    |

## The three that matter most

1. …
```

`Where` is `path:line` relative to `crates/tinystore/src` (or the crate for
`crates/cli`, `crates/ffi`, `crates/protocol`). `Sure` is 1 to 5. Order the
table by how much each change would help a reader, most first.

Your final message, after both files are written, is at most five lines: the
two paths, how many findings of each kind, and the single most important
one. Nothing else.
