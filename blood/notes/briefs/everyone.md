# Brief for every agent of the port

You are Opus 5.6, porting one engine of TinyStore from Rust to Blood. The lead
runs the whole thing and reads your code. The owner cares most about **code a
person can keep**: clear files, simple names, a flexible shape. Then
correctness, then speed, then how much is done.

The checkout is `/d/dev/projects/tinystore/.scratch/blood`. Your code goes in
`blood/<your engine>/` there and nowhere else, except where your own brief says
so. The Rust is in `crates/tinystore/src/<engine>/`.

## Before you write

1. `.agents/skills/blood-port/SKILL.md`: the rules. All of it.
2. `.agents/skills/blood/SKILL.md`, then `guide/ownership.md`,
   `guide/effects.md`, `guide/testing.md` and `references/language.md` beside it.
3. `blood/base`, `blood/sqlite` and `blood/store`: what you stand on, and how
   code here should look.
4. CONTRACTS.md, your engine's part. Then the Rust of your engine, the module
   comments first.

## The shape of an engine

- **Writes are values.** `pub enum Write { Set { … } Delete { … } }` and
  `enum Answer { … }`, one function `apply(mut c, write) -> Result<Answer, …>`,
  and one private function that calls `file.write(...)` with it. That is the
  only place that does. A write carries everything it needs, the time too.
- **SQL lives in one file** of small functions, each one statement: the way
  `kv/cells.rs` does in the Rust.
- **Bytes live in their own files**, with no SQL and no store in them: they take
  bytes and give values, so tests need no disk.
- **Heavy work happens outside `file.read`**: copy the rows out, then decode.
- `pub linear struct` for the engine with `open` and `close`; handles such as
  a bucket or a stream are small values that borrow it.
- Embed the migrations' SQL as constants with exactly the Rust's text: the file
  remembers the text, and Rust must be able to open it.

## Running things

Only on the owner's PC, through the tool `mcp__computer__run_command` (load it
with ToolSearch if it is not there), shell `powershell`:

    docker exec tinystore-blood-lab sh /src/blood/tools/b kv test kv
    docker exec tinystore-blood-lab sh /src/blood/tools/check.sh kv

Replace `kv` with your lane. A check takes a second or two, so run it often:
write a little, check, go on. The folder reaches the PC with a delay of up to
three seconds after you save. Quotes do not survive PowerShell: put anything
longer into a script under `/src/blood/<your engine>/.scratch/` and run that.
Never build or run code on your own machine. No git, no docker commands but
`exec`, no benchmarks beside other agents.

To look something up: `sh /src/blood/tools/b kv map --sig 'std.text.*'`, and
`/work/ref-blood` for how Blood's own packages do it.

## Work in slices

Your brief lists slices in order. Finish one, `check.sh` green, before the
next: at the end a finished half is worth much and a full draft nothing. After
each slice, add to `blood/notes/progress/<engine>.md` what works, what is left
and what you decided.

Also keep, as the skill says: `blood/notes/impressions/<engine>.md`,
`blood/notes/rust.md` for what the Rust could do better (add at the end, others
write there too), `blood/notes/compiler.md`, `blood/notes/gaps.md`.

**Stop at 06:45 Moscow time** (`Get-Date` on the PC), or earlier when your
slices are done, with everything green. A slice that is not finished by then is
taken out, not left broken.

Your last message to the lead: which slices are done, how many tests pass and
how many of the Rust's are left, what repeats and should become shared code,
the three most useful things you learned, and anything you are not sure is
right.
