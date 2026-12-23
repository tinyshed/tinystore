# Review: the kv engine of the Blood port

You are a reviewer. **Read only: change no file but your answer, run nothing,
start no agents, use no git.** The checkout is
`D:\dev\projects\tinystore\.scratch\blood`.

TinyStore is an embedded data store in Rust on SQLite. We are porting parts of
it to a new language, Blood, as an experiment. This is a whole engine: small
values by key, with expiry, versions, counters, rate limits, quotas, `once` and
transactions. Your one look at it should be a thorough one.

## Read

1. `.agents\skills\blood\SKILL.md`, and `guide\ownership.md` and
   `guide\concurrency.md` beside it: Blood is not Rust.
2. `.agents\skills\blood-port\SKILL.md`: our rules, above all "Code someone can
   keep" and "Comments".
3. All of `blood\kv\`. It stands on `blood\sqlite\` (`file.blood`,
   `nested.blood`) and `blood\store\`.
4. What it is ported from: `crates\tinystore\src\kv\`, and the lines KV-… of
   `CONTRACTS.md`.
5. `blood\notes\gaps.md`: what is left out on purpose. Don't report those.

## Look for, in this order

1. **Wrong results.** A lost or doubled write, a value of the wrong key or
   branch, a version that repeats, an expired or cleared key that comes back, a
   counter or a limit that lets too many through. Walk through two callers at
   once, a clear while others write, a clock that jumps back, a failure halfway.
2. **Files that differ from the Rust's**: paths, rows, the schema, revisions.
   Both programs must open each other's `kv.db`.
3. **Waiting forever** in `once` and in transactions.
4. **Errors lost** where the caller had to know.
5. **Speed on the hot path**: a point read and a small set. A statement, a copy
   or an allocation that need not be there.
6. **Shape**: what makes it hard to change later. A file with two ideas, a name
   that misleads, a comment a newcomer would not understand.

## Answer

Write `blood\notes\reviews\kv-neon.md` and say the same in your reply. For each
finding: the file and line, the exact steps or input that show it, what goes
wrong, a fix in one sentence, and how sure you are in percent. Worst first.
Then one paragraph: is this code you would like to take over, and what would you
change first. "Nothing found" is a good answer to any point; a guess dressed as
a fact is not.
