# Issues #65–#91: what every book-writing agent reads first

The owner asked tonight (19 November 2026) for a speedrun of every open issue,
#65 to #91, all filed by polylms, an application that embeds TinyStore 0.10.0
from Bun. Before any code, every change a program would write differently gets
a book: the call sites first, in TypeScript, Python, Go and Rust. You write
the book for one area. You write no code and no Rust, and you change no file
outside `.scratch/issues-65-91/`.

The issues' texts are in `D:\dev\projects\tinystore\.scratch\issues-65-91\issues.txt`.
The repository is `D:\dev\projects\tinystore` at `main` 42ae041d (Windows 11,
Git Bash; PowerShell also there). A finished book of the same kind, as a
template for shape and tone: `.scratch/0.9.0/book.md`, and
`.scratch/files-cache/book.md`.

## Read first

1. `AGENTS.md`: the rules of the code and the invariants a design must keep
   (Runtime, SQLite, the metrics engine's invariants).
2. `.agents/skills/api-change/SKILL.md`: the naming rules. They are gates:
   one concept one word across engines and languages, at most two words a
   name, a flag never changes what a call does, typed time, storage words stay
   inside, the word people already know, engine choices in the opening builder.
3. `CONTRACTS.md` for your engines, the guide of each engine in
   `docs/guides/<engine>/`, and the code you would change, in
   `crates/tinystore/src/<engine>/`, `protocol/<engine>.wire`, and each SDK
   (`sdk/js`, `sdk/python`, `sdk/go`).

## What the book holds, an issue at a time

- **What is true today**, read from the code, not from the issue: confirm or
  correct the issue's repro and its claims. Say plainly when the issue is a
  bug (a wrong answer, a silent no-op, a crash, a misleading error), when
  what it asks already exists, and when it asks for something the invariants
  forbid. Name the files and lines you read.
- **The call sites**, in TypeScript, Python, Go and Rust, each in its own
  idiom (Rust a builder ending in `open()` or a plain call, Bun an options
  object, Python keyword arguments, Go functional options), and what each
  returns. Reuse the words the store already speaks (look them up in the other
  engines: `since`, `every`, `calendar`, `timeZone`, `where`, `keep`, `ttl`,
  `limit`, pages `{ items, next }`); where two engines would say the same
  thing, they say it the same way.
- **The semantics** in short bullets: edge cases (absent, zero, empty, an old
  file, a closed store, over the wire, a sidecar, a remote server), what
  fails and with which kind, what a released store's file needs (a migration?
  the `format-change` skill), whether it crosses the wire (`yes`/`no`), and
  the contract it makes, with the next free id of its engine: today the
  highest are KV-14, JOB-16, SQL-13, SRCH-16, REC-14, MET-23, LOCK-07,
  CHAN-04, LOG-11, CLI-08, STORE-11, CFG-16, BLOB-24. Take ids in order from
  there for your area only.
- **Open**: what you chose between and why, with your recommendation. Where
  the issue's own proposed name breaks a rule above, propose a better one and
  say why. Where a part is large or risky, say so and propose the smallest
  first step that answers the issue.
- **Cost**, a guess in days, marked as not measured.

Start the book with a table of its changes (#, change, engines, wire, cost,
bug or feature), like the 0.9.0 book. Keep it tight: an issue in 40–90 lines
unless it is one of the big ones. Plain developer English. Code blocks only
for code.

## Your report, under 250 words

The path of the book, one line per issue (bug or feature, wire or not, cost),
and the open calls you most want the owner to see.
