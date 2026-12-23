# Writing search in Blood

Written the same night, by a model that learned the language from the skill.

## Took one try

- **The Russian stemmer, the word rules, the normal form.** They compiled after
  two rounds, and the only wrong word in 400,000 texts was a bug of my own: I
  used 0 for "not found", and a NUL character is 0.
- **Blocks and directories.** 11 tests, all green on their first run.
- **Merging and purging**, 370 lines. The one failure was real: I had forgotten
  that filters have no lengths. The error said which part and which row.

## Took more

- **A cursor into JSON in a loop.** `at = at.get_field(name)?` is refused, because
  a field borrows the cursor it came from. A loop that goes down a path had to
  become a function that calls itself.
- **`for word in words(text)`** when a parameter is called `words` too: "a closure
  is second-class". Nothing in the message says that a name is taken twice.
  `search.words(text)` was the way out.
- **Items of a loop are borrowed.** Three times I pushed one into a list and was
  refused. `for term in move terms` is right, and the hint said it.
- **`xs.any { … }` in an `if`** needs parentheses. It is a small rule and I forgot
  it every time. The message shows the right form.

## Messages

- Best: "takes argument 2 by `move`, but this argument is `view` … write `move` on
  it, or `.clone()` it".
- Worst: a list written straight into a call, `f([… for n in 0..40])`, gives
  "expected `[Document<Article>]`, found `Vec<?0>`". With a `let` in between it
  works. The message does not say so.

## Where it made the code better

- **Writes as values.** A merge step is a value: packed beside the writer, handed
  over, written in one go. In the Rust the same idea took a type of its own.
- **Tests with a seed.** `test "…" (seed: u64)` runs eight mixes and names the
  seed that failed.
- **Overflow stops the program.** So the points of a score could be plain sums.

## Missed from Rust

- **Integer types that mix.** `.to_u64()` stands on every index into a list.
- **Ranges in `match`**, for letters and lengths.
- **Something to share read-only data between searches.** `Shared` must be
  released by hand and doesn't go into a `Map`, so the cached lengths are
  copied out under a lock.

## Would take back to Rust

- Comparing with a slow model for every search, by seed, as the first test and
  not the last.
- The check itself: from an edit to the answer in seconds.

## The next engine?

Yes. This one is mostly plain code over numbers, and that is where the language
is at its best: short, fast to check, no lifetimes to write. I would first ask
for a way to share read-only data, because an engine that searches wants to keep
much in memory.
