# Issues #65–#91: the decisions over the six books

19 November 2026. The books are `book-jobs.md`, `book-metrics.md`,
`book-records.md`, `book-search.md`, `book-sql-testing.md` and `book-small.md`
in this folder. Where this file and a book differ, this file wins. Names are
final after the newcomer check (see "Newcomers" at the end).

## Contract ids, unified

The books took ids each from the same free number; these are the ids to use.

| Id       | Promise                                                                                      | Issue |
|----------|----------------------------------------------------------------------------------------------|-------|
| JOB-03   | reworded: `add` adds only to a free id (no job to run, running, or done within its `dedupe`) | #72   |
| JOB-17   | `upsert` keeps time, attempts and steps when value and repeat are the job's                  | #71   |
| JOB-18   | a done job's id is held until its `dedupe` ends, span or calendar                            | #73   |
| JOB-19   | a job does not start at or after its term; a repeat ends at it                               | #74   |
| JOB-20   | a failed job is gone after its own `keep` or its queue's; at once for zero                   | #75   |
| JOB-21   | `runNow` runs a schedule once, never beside a run, later times unchanged                     | #76   |
| MET-24   | a read sees the caller's instruments' changes without a `flush`                              | #77   |
| MET-25   | an unknown metrics query field is refused, named                                             | #78   |
| MET-26   | `fill` gives every bucket of the range retention keeps                                       | #79   |
| MET-27   | a calendar bucket carries its local `date`                                                   | #79   |
| MET-28   | a walk of aggregate pages yields each group once, whole                                      | #80   |
| MET-29   | `maxSeries` folds past it into `__overflow`, said once in every SDK                          | #81   |
| MET-30   | an ingest of up to 100,000 samples and 32 MiB is one write                                   | #89   |
| REC-15   | an unknown records query field is refused, named                                             | #78   |
| REC-16   | `fill` gives a row for every span of the range the stream keeps                              | #79   |
| REC-17   | a calendar row carries its local `date`                                                      | #79   |
| REC-18   | a `where` list is one of; `not` finds the absent key; a value it cannot take is refused      | #82   |
| REC-19   | `largest` gives what sorting by the key's number would give first                            | #84   |
| REC-20   | after a delete, nothing finds a deleted event or a value only it held                        | #83   |
| REC-21   | a delete moves no cursor, place or order                                                     | #83   |
| SRCH-17  | a where by a statement answers as the same values as a list                                  | #65   |
| SRCH-18  | `total` is exact to 10,000, else `atLeast`; never an estimate                                | #66   |
| SRCH-19  | a table index keyed by several columns follows each row once                                 | #67   |
| SRCH-20  | another table or key is read beside, then switched in                                        | #68   |
| SRCH-21  | a table a migration dropped drops its index; a rebuilt one keeps it                          | #68   |
| SQL-14   | a read in a transaction carries what it carries outside                                      | #69   |
| SQL-15   | an upsert of a list writes every row or none, in one statement                               | #70   |
| STORE-12 | `openTemp`'s store lives in its own directory, removed at close                              | #89   |
| STORE-13 | a store opened with `cli` removes its `SERVE` before it lets go of `LOCK`                    | #88   |
| KV-15    | `count` equals what `all` walks; no expired or cleared key                                   | #91   |
| LOCK-08  | `waited` is at least the time the ask stood in line                                          | #85   |
| CHAN-05  | `subscribers` counts every subscription a publish now would reach                            | #87   |
| CLI-05   | changed: writes go through a server, a sidecar, or a `cli` endpoint                          | #88   |
| SEC-07   | a `cli` endpoint admits no other local user                                                  | #88   |

Wire fields both books took: `store.Options` 17 is #89's `clock`, 18 is
#88's `cli`.

## Open calls, decided

- #71 `upsert`. #72 the `!` change, and the guide shows `set` for "look now".
  #73 calendar `dedupe` counted from when the job was done. #74 `ttl` and
  `expiresAt`, no `expired` state, no day/night repeat (two crons). #75 `keep`
  per add, zero means not kept; `keepValue` not built. #76 `runNow`, no
  `catchUp`; the lost missed run on a changed repeat is fixed.
- #77 a read writes the totals first, by default, no option. #78 the bug fix
  only (SDKs refuse unknown fields, the core's own message); no `name`/`names`
  pair. #79 `fill` and `date` in both engines; no `value: 0` in metrics;
  `fill` with `limit` is `invalid` in this step. #80 the walk joins split
  groups; totals and `by` merging are docs; several ops deferred. #81 the
  warning in every SDK's own lines and `maxSeries`.
- #82 the full conditions (a list, `{ not }`, `{ prefix }`), `feat(records)!`.
  #84 `largest` and `message` as a key. #83 `delete`, holes in block v5,
  migration 0005, no `erasable` flag; built after #82.
- #65 step 1 (the message, n log n) and the statement. #66 `total: { count, atLeast }`,
  exact to 10,000. #67 several key columns, the message without syntax, search
  migration 0003. #68 the docs, table or key changed beside, a dropped table
  drops its index; documents with other vector dimensions stay refused with a
  better message.
- #69 `parts`, gated by the server's version. #70 the list form, `update` still
  required; no `update: 'all'`, no `keep`, `set` later. #89 `openTemp` in a
  `testing` entry, the embedded clock, the Bun clock bug, `ingest` to 100,000
  in one write; no splitting.
- #91 `count` of the branch's own keys; `status --names` hinted. #85
  `waited`, the gauges, the lost label; no keyless hold, no breaker. #90 an
  Error's causes, `logger(stream)` refuses a non-text; `named` and
  `error(unknown)` declined. #86 `ms` and `spelled` exported; Go's parser only
  when asked. #87 `subscribers()` now, `presence` later.
- #88 `cli`, a design change to AGENTS.md's Runtime and Dependencies: built
  last, its own commits, flagged to the owner.

## Newcomers

Three Haiku agents at effort max, 19 November: two read bare call sites, one
compared the names in doubt blind. What changed because of them:

- **#76 `trigger` → `runNow`.** Both read `trigger` with low confidence; the
  blind pick was `runNow`, and a schedule already has `runDue`. Wire method
  `jobs.runNow`. JOB-21 reads "`runNow` MUST run …".
- **#66 `exact: false` → `atLeast: true`.** Both picked `atLeast`: it says
  which way the number is off. `total: { count, atLeast }`, `atLeast` true
  when counting stopped at 10,000.
- **#70 `update` stays required.** A newcomer could not tell what an upsert
  without `update` does to a stored row. So `upsert` takes a list, as
  `insert` does, and `update` is still named; the Bun `TypeError` becomes
  `InvalidError`. SQL-15: an upsert of a list MUST write every row or none, in
  one statement.

Kept against a reviewer, and why:

- `ttl` over `idle` (#74): two readers hesitated on when it counts from, but
  it is kv's word for exactly this (from the last write), and one concept is
  one word. The guide's first line on it says "counts from the job's last
  write: an `upsert` renews it".
- `delete` over `erase` (#83): five engines say `delete`.
- `largest` over `list({ orderBy })` (#84): read right with high confidence;
  a list stays pages in time order.
- `subscribers()` (#87): read as a number with high confidence.
- `cli` (#88): the best of the options, weakly; the guide says "lets the
  `tinystore` command line write to this store while the program runs".
- `keep: '0s'` (#75), `fill` with no `value` in metrics (#79), `[[…]]` for a
  list value (#82): kept; the guides say each where it is shown.
