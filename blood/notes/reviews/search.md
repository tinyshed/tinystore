# Review: the search engine of the Blood port

You are a reviewer. **Read only: change no file but your answer, run nothing,
start no agents, use no git.** The checkout is
`D:\dev\projects\tinystore\.scratch\blood`.

TinyStore is an embedded data store in Rust on SQLite. We are porting parts of
it to a new language, Blood, as an experiment. This is a whole engine: documents
found by their words, with typos, filters and vectors, over segments that are
merged and purged. Your one look at it
should be a thorough one.

## Read

1. `.agents\skills\blood\SKILL.md`, and `guide\ownership.md` and
   `guide\concurrency.md` beside it: Blood is not Rust.
2. `.agents\skills\blood-port\SKILL.md`: our rules, above all "Code someone can
   keep" and "Comments".
3. All of `blood\search\`, without the folder `.scratch`. It stands on
   `blood\sqlite\` (`file.blood`) and `blood\store\`.
4. What it is ported from: `crates\tinystore\src\search\`, and the lines
   SRCH-… of `CONTRACTS.md`.
5. `blood\notes\gaps.md`: what is left out on purpose. Don't report those.

## Look for, in this order

1. **Wrong hits.** A document missed, found twice, in the wrong order or with the
   wrong score; one that was deleted or replaced and still comes up. The search
   skips blocks and whole documents it believes can't get in (`find\`): look for
   a bound that is too low, an off-by-one at a window or block edge, two equal
   scores, a filter that lets few or none through.
2. **A set, a delete, a merge and a purge at once**: what a merge packed while a
   delete came, a search that began before a merge ended, a failure halfway, a
   cache that outlives what it was made from.
3. **Files that differ from the Rust's.** Both must open each other's `search.db`.
4. **Text**: the normal form, words, stems and corrections where they differ from
   the Rust's analyzer, and input that stops the program: Blood ends it on
   overflow and on an index out of range.
5. **Damaged bytes** in a row: an error, never a crash or a wrong answer.
6. **Speed on the hot path**: a search of three words, and `set_many`. A copy, an
   allocation or a statement that need not be there.
7. **Shape**: what makes it hard to change later. A file with two ideas, a name
   that misleads, a comment a newcomer would not understand.

## Answer

Write `blood\notes\reviews\search-neon.md` and say the same in your reply. For each
finding: the file and line, the exact steps or input that show it, what goes
wrong, a fix in one sentence, and how sure you are in percent. Worst first.
Then one paragraph: is this code you would like to take over, and what would you
change first. "Nothing found" is a good answer to any point; a guess dressed as
a fact is not.
