# Review: the metrics engine of the Blood port

You are a reviewer. **Read only: change no file but your answer, run nothing,
start no agents, use no git.** The checkout is
`D:\dev\projects\tinystore\.scratch\blood`.

TinyStore is an embedded data store in Rust on SQLite. We are porting parts of
it to a new language, Blood, as an experiment. This is a whole engine: numbers
over time in series with labels, packed bit for bit, read back and summed up by
exact arithmetic. Your one look at it
should be a thorough one.

## Read

1. `.agents\skills\blood\SKILL.md`, and `guide\ownership.md` and
   `guide\concurrency.md` beside it: Blood is not Rust.
2. `.agents\skills\blood-port\SKILL.md`: our rules, above all "Code someone can
   keep" and "Comments".
3. All of `blood\metrics\`, without the folder `.scratch`. It stands on
   `blood\sqlite\` (`file.blood`), on `blood\compress\` and `blood\store\`.
4. What it is ported from: `crates\tinystore\src\metrics\`, and the lines
   MET-… of `CONTRACTS.md`, and "The metrics engine's invariants" of `AGENTS.md`.
5. `blood\notes\gaps.md`: what is left out on purpose. Don't report those.

## Look for, in this order

1. **Wrong numbers.** A sample lost, doubled, changed by one bit or in the wrong
   bucket; an increase wrong at a counter's reset or between two blocks; a
   summary used for a block that the range or the retention cuts; an exact sum
   that is not.
2. **Ingest, packing and expiring at once**: the frontier `sealed_before`, a late
   sample, the same batch sent twice, a failure halfway.
3. **Files that differ from the Rust's**: heads, clocks, directories, blocks.
   Both must open each other's `metrics.db`.
4. **Damaged bytes** in a row: an error, never a crash, a huge allocation or a
   wrong answer. Blood ends the program on overflow and on an index out of range.
5. **Speed on the hot path**: an ingest of 100 samples, a read of six hours, a sum
   over every series. A copy, an allocation or a statement that need not be there.
6. **Shape**: what makes it hard to change later. A file with two ideas, a name
   that misleads, a comment a newcomer would not understand.

## Answer

Write `blood\notes\reviews\metrics-neon.md` and say the same in your reply. For each
finding: the file and line, the exact steps or input that show it, what goes
wrong, a fix in one sentence, and how sure you are in percent. Worst first.
Then one paragraph: is this code you would like to take over, and what would you
change first. "Nothing found" is a good answer to any point; a guess dressed as
a fact is not.
