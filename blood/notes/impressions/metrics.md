# Writing metrics in Blood

Written right after the seven slices, by a model that learned the language from the
skill. The engine is 5900 lines, its tests 3000. `compress` below it is 500.

## Took one try

- **Bits.** Float bits, wrapping sums, shifts, checksums. `f64.from_bits`,
  `wrapping_sub` and `push_u32_le` are where you look for them.
- **Damaged rows.** I fed 20,000 tampered rows to each decoder and none stopped the
  program. Overflow traps, so I had expected to find some. `Reader` in `compress`
  never fails in the middle: it notes the first problem and returns zeros, and one
  `check()` at the end tells.
- **`delete` and `damaged`** with all their tests, the first time they compiled.
- **The exchange with Rust.** The first full run already gave the same numbers.
  Only the order of the series differed.

## Took more

- **Reading a slice out of a reader.** `let a = reader.take(4)` borrows the whole
  reader until you are done with `a`. A row with several parts could not be read at
  all until I returned places instead of slices, `part.of(row)`.
- **Literals in lists.** `for case in [(MINUTE, false), (DAY, true)]` works, and
  `[(false, 6), (true, 0)]` does not: "the literal has no type from its slot". Then
  it needs a `let` with the whole type. I met this again and again in tests.
- **Closures that you want to name.** `let quantile = { q: str => … }` is refused.
  A small function for each is fine, but it stands far from its only use.
- **One namespace for a package, tests included.** `changed`, `groups`, `mixed` and
  `DAY` were all taken by some other file. `priv` does not help. With a hundred
  files you invent names that are worse than the ones you wanted.
- **A test that opens the store in a loop.** The test clock belongs to `provide`, not
  to the store, so the second store began in the year 2084. The failure only said
  `returned error base.Error (tag 2)`.

## Messages

- Best: "found `u64`: convert it with `.to_i64()`", with the exact place.
- Worst: a test that ends with an error shows its type and a tag, not its text. I
  wrote `assert message_of(…) == ""` to see what went wrong.

## Where it made the code better

- **Writes as values.** Six changes to the file, one `match`. You can read there all
  that metrics ever does to its file.
- **No closures to store** also meant no background work, so `maintain` is a plain
  function that returns what it did. Tests are simpler for it.
- **`needs { sqlite.Lib }`** shows at once which functions touch the file. The whole
  codec has none.

## Missed from Rust

- Iterator chains with an index. Many loops here are `for i in 0..n`.
- Slices with a life of their own.
- Copy for a big struct. `Exact` has 280 bytes and lint says no, so I write
  `.clone()` where I mean it. That may even be better.

## Would take back to Rust

- The one `enum` of writes.
- Samples as two columns. Each step of the codec wants one of the two.
- Tests that change a sealed row and seal it again, in the normal test run.

## The next engine?

Yes, if it is like this one: bytes in, bytes out, a few tables. The check takes
seconds and finds most of what I do wrong, and I never looked for a crash. I would
want two things first: names that are private to a file, and errors of a test
printed with their text. For an engine full of callbacks, such as channels, I would
wait.
