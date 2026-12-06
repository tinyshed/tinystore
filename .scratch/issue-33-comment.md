built on main (fcad3d27, 3d7a67ce, 06c3d161, 9b4ba59f and the commits after them), out with 0.3.0. it changes what `read` and `aggregate` answer: always a page, `{ series, next }` and `{ groups, next }`, so a call that took a list takes `.series` or `.groups`.

the case from the report:

```python
async for part in await store.metrics.read(name="ping_rtt_ms", since="30d", limit=10_000):
    export(part)
```

or a page at a time, to resume an export:

```python
page = await store.metrics.read(name="ping_rtt_ms", since="30d", limit=10_000)
more = await store.metrics.read(name="ping_rtt_ms", since="30d", limit=10_000, after=page.next)
```

- without `limit`, `read` is what it was: the whole answer, or `limit`. with it, a page of that many samples at most, 100,000 at most, and `next` while there's more. a page can hold fewer than `limit` and still have `next`, when it stopped at another bound first.
- a page stops before it would pass any bound, before it copies anything, so 30 days at 1 s read a page at a time. a series a page cuts says `more`, and the next page starts with the rest of it.
- `next` keeps the first page's range and clock, so `since="30d"` doesn't drift between pages. a `next` given with another query is refused.
- walking a page reads the pages after it one at a time: `for await` in ts, `async for` in python, `page.All(ctx)` in go, `page.all()` in rust, a `Stream` in async rust.
- `aggregate` pages the same way, a page ending only between whole buckets, so `rate`, `partial` and `gap` come out as one call gives them. one bucket that alone passes a bound is still `limit`.
- each page is a read of its own: samples written behind where the last page ended aren't seen, those ahead of it are.
- cli: `tinystore metrics ./data read ping_rtt_ms --since 30d --limit 10000 --json` ends with `{"next": …}` when there's more, and `--after` reads on.
- contract: MET-17.

guides: docs/guides/metrics/reading.md#read-a-long-range-in-pages, docs/guides/metrics/aggregates.md#aggregate-in-pages, docs/guides/cli/metrics.md.
