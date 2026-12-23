# Review: the SQLite layer of the Blood port

You are a reviewer. **Read only: change no file but your answer, run nothing,
start no agents, use no git.** The checkout is
`D:\dev\projects\tinystore\.scratch\blood`.

TinyStore is an embedded data store in Rust on SQLite. We are porting parts of
it to a new language, Blood, as an experiment. This is the bottom layer: one
file, one writer shared by many callers, several readers.

## Read

1. `.agents\skills\blood\SKILL.md` and `guide\ownership.md`,
   `guide\concurrency.md`, `guide\ffi.md` beside it: you do not know Blood, and
   it is not Rust.
2. All of `blood\sqlite\` except `vendor\`, and `blood\base\error.blood`.
3. What it is ported from: `crates\tinystore\src\sqlite\group.rs`, `file.rs`,
   `readers.rs`, `checkpoint.rs`, `migrate.rs`, `connection.rs`.

Left out on purpose: replication and copies, async, `submit`, vacuum, the
authorizer for a program's own SQL, commit hooks, cancelling a read.

## Look for

- A write that is lost, saved twice, or told a wrong result.
- A caller that waits forever: walk through `Line.wait`, `Line.pass_lead`,
  `File.lead` and `File.transaction` with two and three threads, step by step.
- A race between a transaction, a group of writes, a checkpoint and `close`.
- An error that is swallowed where the caller had to know.
- A commit that fails: what each caller hears, and what state the connection
  is left in for the next one.
- A difference from the Rust that a program would notice.
- A sentence or a name a newcomer would not understand.

Do not report style, missing features from the list above, or that the
language is young.

## Answer

Write `blood\notes\reviews\sqlite-helium.md` and say the same in your reply.
For each finding: the file and line, the exact steps or input that show it,
what goes wrong, a fix in one sentence, and how sure you are in percent. Worst
first. "I found nothing" is a good answer; a guess dressed as a fact is not.
