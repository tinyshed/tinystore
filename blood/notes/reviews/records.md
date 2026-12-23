# Review: the records engine of the Blood port

You are a reviewer. **Read only: change no file but your answer, run nothing,
start no agents, use no git.** The checkout is
`D:\dev\projects\tinystore\.scratch\blood`.

TinyStore is an embedded data store in Rust on SQLite. We are porting parts of
it to a new language, Blood, as an experiment. This is a whole engine: events
and logs, appended to streams, packed into compressed segments, merged, expired,
and read by pages, counts and tops. Your one look at it
should be a thorough one.

## Read

1. `.agents\skills\blood\SKILL.md`, and `guide\ownership.md` and
   `guide\concurrency.md` beside it: Blood is not Rust.
2. `.agents\skills\blood-port\SKILL.md`: our rules, above all "Code someone can
   keep" and "Comments".
3. All of `blood\records\`, without the folder `.scratch`. It stands on
   `blood\sqlite\` (`file.blood`), on `blood\compress\` and `blood\store\`.
4. What it is ported from: `crates\tinystore\src\records\`, and the lines
   REC-… of `CONTRACTS.md`.
5. `blood\notes\gaps.md`: what is left out on purpose. Don't report those.

## Look for, in this order

1. **Wrong results.** An event lost, doubled or out of order: at the edge of a
   page, among events of one time, between waiting rows and packed blocks, while
   a pack or a merge runs beside a read. A block skipped by its filter, its times
   or its levels that did hold a match. An id written twice in one append.
2. **Packing, merging and expiring** while others append and read; a failure
   halfway; an event that comes late.
3. **Files that differ from the Rust's**: rows, blocks, segments, the order that
   merges keep. Both must open each other's `records.db`.
4. **Damaged bytes** in a row: an error, never a crash, a huge allocation or a
   wrong answer. Blood ends the program on overflow and on an index out of range.
5. **Speed on the hot path**: an append of 100 events, a page, a count. A copy, an
   allocation or a statement that need not be there.
6. **Shape**: what makes it hard to change later. A file with two ideas, a name
   that misleads, a comment a newcomer would not understand.

## Answer

Write `blood\notes\reviews\records-neon.md` and say the same in your reply. For each
finding: the file and line, the exact steps or input that show it, what goes
wrong, a fix in one sentence, and how sure you are in percent. Worst first.
Then one paragraph: is this code you would like to take over, and what would you
change first. "Nothing found" is a good answer to any point; a guess dressed as
a fact is not.
