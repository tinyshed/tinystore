# What was proposed before, and what it broke on

From a consilium of three reviewers (Opus, Astra, Neon) in two rounds on
2 January 2027, on how 370 public methods of the Bun SDK could become 100,
and from the blind readings after it: panels of ten simulated newcomers, each
shown one spelling without docs. Counts of readers who understood the call
are out of ten.

## The size of the surface

A hundred is not reachable without dropping abilities; about 300 is. All
three halved their largest class on paper and lost a scene at once. Twelve
engines need some 90 calls for opening handles, queries and metrics alone.
What could go was repetition: a call declared twice, once for the handle and
once for its transactional twin. It saves declarations and not words: a
program's author still learns about 200 names.

## Merges that fell

| Idea                                             | Why it fell                                                                                                                        |
|--------------------------------------------------|------------------------------------------------------------------------------------------------------------------------------------|
| `rateLimit` and `quota` as one `limit`           | a rate limit decides in memory, a quota's `allow` is a write to disk: one name hides the cost. They share a base, with two openers |
| `lock` and `semaphore` as one                    | a fence means that one holder excludes the others; a semaphore has none                                                            |
| `once` folded into a bucket                      | `set` could write over a receipt; a name keeps its kind in the file, so released answers would not open                            |
| `once` and a file's `getOrCreate`                | another input is a conflict for a payment and a rebuild for a derived file                                                         |
| `batch` and `tx`                                 | a batch shares its commit, a transaction holds the writer alone and pays its own sync                                              |
| `mirror.diff` and `db.preview`                   | a diff only reads, a preview holds the writer                                                                                      |
| `isCurrent(tag)` as a comparison of `read().tag` | the comparison brings every row over the wire, `isCurrent` none                                                                    |
| `add`, `set`, `update`, `upsert` as one `put`    | they differ in what they do to a waiting and to a running job; a mode is a flag that changes what a call does                      |
| `poll` and a directory's `changes` as a `tail`   | they answer at once and give each thing once; a tail waits and skips what a slow reader missed                                     |
| a log, events and a channel as one feed          | numbered for good, kept by time, kept by nobody                                                                                    |
| lists of jobs to add as `store.batch`            | it loses the atomic cancel, set and update beside the add                                                                          |

## Shapes that fell

| Idea                                                   | Why it fell                                                                                                              |
|--------------------------------------------------------|--------------------------------------------------------------------------------------------------------------------------|
| `list()` that is awaited for a page and looped for all | `limit` in a loop is a page's size and reads as a total; one unreadable job ends the walk; Go and Rust cannot say it     |
| `db.query(…).all()` in place of `db.all(…)`            | every read of every program changes, a forgotten ending runs nothing, and nobody misread `db.all`                        |
| `drop()` on the handle alone                           | in Rust opening creates what is to be dropped, and what is dropped is usually no longer declared. Dropping by name stays |
| a handle joining a transaction by itself               | the reader no longer sees what commits together                                                                          |
| one `close` for `stop`, `end`, `abort`, `forget`       | `upload.close()` reads as finishing the file, `directory.drop()` as deleting the folder                                  |

## Names that were read blind

| Today                 | Proposed                 | Read right | Outcome                                         |
|-----------------------|--------------------------|------------|-------------------------------------------------|
| `tx.with(emails)`     | `tx.bind(emails)`        | 9 and 9    | `with` stays; three reviewers had wanted `bind` |
| `tree.changes(…)`     | `tree.watch(…)`          | 8 and 6    | `changes` stays                                 |
| `b.all()` as the walk | `b.list()` in a loop     | 7 and 8    | `all` stays                                     |
| `edits.tail(id)`      | `edits.under(id).tail()` | 7 and 8    | `tail(id)` stays                                |
| `expectSame(seen)`    | `expectSame(tree, tag)`  | 8 and 7    | taken all the same: a method and two types went |

Newcomers misread most often a method that waits or answers a boolean by its
name alone, a flag whose word means something else elsewhere (`keep`, `from`,
`after`, `retryAfter`), and a word with a meaning of its own in the domain.

## What was taken

- A call that can join a transaction is declared once, in a base that the full
  handle extends; `tx.with(handle)` gives the base.
- Shared bases for what two handles say with the same signature.
- What only the SDK calls is internal and left out of the declarations.
- Pages are `{ items, next }` everywhere: no call fewer, thirteen shapes fewer.
- The JSON of the command line and the MCP tools kept its fields when the
  pages became `{ items, next }`: scripts read it, and a break there buys
  nothing that a reader of code sees.
