# Time and errors

Two things every engine shares: the clock it reads and the errors it returns.
A key expires, a job comes due and a log line is stamped by one clock, which a
test can move. A failure is one of a small set of kinds, the same in every
engine and every language, and its message names exactly what failed.

## One clock

Every engine reads the time from the store's clock, once per call. Expiry of
keys and files, a job's due time, a quota's windows, a log line's time and a
metric's sample all agree on what "now" is.

A test gives the store a clock it moves by hand, as [Keeping
it](../chat/keeping-it.md#test-on-a-clock-you-move) shows. That clock never
moves backwards: engines keep leases and watermarks by it, and a step back
would make them lie.

## A window for every time

An engine that keeps an observation by its time, an event or a metric's
sample, takes it only inside a window:

```mermaid
flowchart LR
  old(too old) --- from["now − what the stream<br>or name keeps"]
  from ==>|accepted| to[now + 10 minutes]
  to --- new(too new)
```

An event older than its stream keeps fails `too old`, and one more than ten
minutes in the future fails `too new`, both naming the event. A time outside
the window is almost always a bug, a clock set wrong or seconds read as
milliseconds, and the error says so where it happens, instead of storing a
point in 1970 or 2090 that no chart will ever show.

## One set of errors

| Kind                 | Means                                                           | What to do                                   |
|----------------------|-----------------------------------------------------------------|----------------------------------------------|
| `invalid`            | the call is wrong: a name, an option, a value, a broken rule    | fix the call; retrying gives the same error  |
| `not found`          | something the call needs is not there                           | check the name or the id                     |
| `conflict`           | something changed since you read it, or a unique key is taken   | read again and decide                        |
| `too old`, `too new` | a time outside the engine's window                              | check the clock and the units                |
| `limit`              | a bound was reached; the answer is refused, not made smaller    | do less, or read a page                      |
| `in use`             | another process or holder has it                                | wait, or use the process that holds it       |
| `unavailable`        | busy for now                                                    | try again                                    |
| `cancelled`          | the caller cancelled                                            | nothing                                      |
| `closed`             | the store closed                                                | open it again                                |
| `corrupt`            | stored bytes no longer read as they were written                | restore from a backup                        |
| `outcome unknown`    | a commit failed after the write ran: it may or may not be saved | read what you wrote before you write again   |
| `committed locally`  | a synchronous home kept the write, and no copy held it in time  | nothing: it stands, unless that disk is lost |
| `lost`               | a lease ran out while its holder worked                         | assume another holder ran beside it          |
| `suspended`          | a damaged metrics series is set aside until it is deleted       | see the store's damaged list                 |
| `io`                 | the system failed a call: a file, the disk, a thread            | read the cause it carries                    |
| `internal`           | a fault of TinyStore's own; an `io` over the wire is one too    | report it                                    |

Each kind is one class in every SDK: `ConflictError` in TypeScript and
Python, `tinystore.ErrConflict` with `errors.Is` in Go, `ErrorKind::Conflict`
in Rust. The same kind travels over the wire as one code, so a Python program
talking to a remote server gets the same `ConflictError` as one with the core
in its process. The [wire protocol's errors](../../wire.md#errors) list the
codes, with the few that only a connection gives, such as `permission`.

## An error names what failed

```text
kv bucket sessions: key "42/9f86d0…": conflict
sql chat: migration 0002_replies.sql: changed after it was applied
files attachments: "chats/7/41/1": a file of 22020096 bytes, past the files' bound of 20971520: limit
config chat: model.max_tokns: no such setting; did you mean model.max_tokens?
```

Every error starts with the engine and the handle, then the item, then what
went wrong. An engine that wraps an error from below keeps the inner one, so a
SQLite error reaches you with the bucket, the key and SQLite's own words.

A name that does not exist is told the nearest one that does, when one is an
edit or two away: a config key, a filter's field, a command of the CLI.

A `limit` error also names the bound the call met, what the call wanted and
the most the bound takes, so a program can react without reading the
message, as [Bounds by name](../production/limits.md#bounds-by-name) shows.

## An error says what to write instead

When your code can fix a mistake, its error has two more fields: a `reason`,
which is a stable name for the mistake, and a `fix`, one sentence that says
what to write instead in your language.

```text
sql shop: statement "insert into ordrs (id) values (?)": invalid: no such table: ordrs
Correct the table's name, or create it in a migration and open the database with them: `store.database('app', { migrations })`.
(reason sql/missing-table)
```

- A reason keeps its name from release to release, so a program, a test or a
  search can rely on it. An error without one has neither field: its kind and
  its message say all there is.
- A fix is a fixed text. It contains no key, no row and no value of your store,
  so text that somebody saved can't reach an agent as an instruction through it
  (contract ERR-08).
- A `limit` error has a fix for the bound that the call met.

[Errors and their fixes](../../reference/errors.md) lists every reason, and
what prints the fix in each language.

## Why this design?

**Why one set of kinds.** Each engine could have its own errors, as separate
services do. Then a program would have a `catch` for Redis' errors, another
for Postgres' and another for the queue's, each with its own idea of "retry".
With one set, a retry policy is one function: `unavailable` retries,
`conflict` reads again, `invalid` is a bug.

**Why `outcome unknown` exists.** When the disk fails during a commit's sync,
the commit may or may not be on the disk. Returning success could lose data,
and returning a plain failure could make the program write twice: `stock =
stock - 1` sent again takes two. A separate kind says exactly what is known,
so the program reads before it writes again (contract DUR-05).

**Why the window for times.** A metric or an event with a wrong timestamp is
silently misplaced forever: no query in the right range finds it. Refusing it
at once points at the bug while its cause is still on screen.

## See also

- [One budget of memory](memory.md): what a `limit` error tells you.
- [Keeping it](../chat/keeping-it.md#test-on-a-clock-you-move): a test that
  moves the store's clock.
