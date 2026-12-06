## Editing rules

- **Write for someone who has never seen this code**, reading top to bottom,
  once, without opening another module to find out what a name means. Every
  identifier has to survive that pass. **The fix is never a comment** — rename
  it, delete it, split it, or collapse the two branches into one.
- A comment says what the code cannot: why this way, what broke last time,
  which trap is being avoided. Never restate the line below. A doc comment that
  restates its declaration is worse than none; `missing_docs` stays off for
  that reason.
- **Comment prose** is ordinary prose. A doc comment, and any comment of more
  than one sentence, has a capital and full stops; a short inline label may
  omit the stop.
  - A simple why is **one line**; two when one would be too wide. Wrapped prose
    stays within 80 columns; a single line may run to 100 to keep a small fact
    on one line.
  - A long explanation is paragraphs separated by a blank `//` line, one piece
    of reasoning each, the first sentence the summary.
  - A table, a small diagram or a worked example beats prose when it explains
    the behaviour more directly. A worked example is also a test case, so it
    cannot drift.
  - A field whose meaning its name and type give gets no comment; when a type's
    comment starts explaining fields, move each explanation onto its field.
  - Where durability, concurrency, `unsafe`, SQLite or file-system behaviour,
    protocol state or a memory bound is at stake, say enough that a reviewer
    need not rebuild the invariant from the code.
- **A public API speaks a small, familiar vocabulary**, in Rust and in every
  SDK, as [plan/dx.md](plan/dx.md) says: a type is given once, where a handle
  opens; the daily calls are plain verbs; what the engine chooses goes into the
  builder that opens a handle, never into a call. A proposal shows the call
  site first, and an API slice ends with the newcomer check.
- **A public function reads as a list of steps**: each a call named with a
  verb, the details in the functions it calls. A function over 40 lines needs a
  reason and over 60 is split; no line passes 120 columns; more than four
  parameters become a named value.
- **One byte layout, one parser.** Decoding, reuse and partial reads all start
  from what it returns.
- **No crate- or module-wide `allow`.** An `#[expect]` or `#[allow]` sits on one
  item with its `reason`.
- **Tests sit beside what they test.** A behaviour test of `bucket.rs` is
  `bucket_tests.rs`, included with `#[path]`; a small unit test stays inline in
  `mod tests`. What several test files share is a `#[cfg(test)]` module such as
  `kv/fixture.rs`.
- **A markdown table is aligned**, its cells padded so that the pipes line up as
  an IDE formats one.
- Errors carry what failed and keep their cause; a decoding error names the
  invariant that broke rather than the offset it was standing at.
- Do not weaken or delete a test to make a change pass. When behaviour changes
  on purpose, update the test and state the new contract.
- Do not commit machine-specific paths or a corpus.

