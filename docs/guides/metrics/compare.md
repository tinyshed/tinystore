# Compare now with usual

`compare` tells you whether a call is slower than usual. It computes the
`op` over the newest window and compares it with the median of the same `op`
over the windows before it. It does this in one call, under one clock. Your
program keeps no baseline of its own, and nothing is refreshed or cached.

```ts
const now = await store.metrics.compare({
	name: 'moodle_call_ms',
	where: { source: 'server' },
	op: 'p50',
	window: '15m',
	against: '7d',
	sameHour: true,
})
// { value: 840, usual: 310, ratio: 2.7, samples: 412, windows: 7 }
```

```python
now = await store.metrics.compare(
    "moodle_call_ms", op="p50", window="15m", where={"source": "server"}, against="7d", same_hour=True
)
# Compared(value=840.0, usual=310.0, ratio=2.7, samples=412, windows=7)
```

```go
now, err := metrics.Compare(ctx, store, metrics.Comparison{
	Name: "moodle_call_ms", Where: metrics.Where{"source": "server"}, Op: metrics.Percentile(50),
	Window: 15 * time.Minute, Against: 7 * 24 * time.Hour, SameHour: true,
})
// now.Value, now.Usual and now.Ratio are *float64: nil when there is none
```

```rust
let now = store
    .metrics()?
    .query()
    .name("moodle_call_ms")
    .filter("source", "server")
    .compare(Op::Percentile(50.0), Duration::from_mins(15))
    .against(Duration::from_hours(7 * 24))
    .same_hour()
    .run()?;
// Compared { value: Some(840.0), usual: Some(310.0), ratio: Some(2.7), samples: 412, windows: 7 }
```

## The windows it compares

`compare` reads `now` once from the store's clock. The newest window is
`[now − window, now]`, so it includes the call's own millisecond, as a read
`since` the window does. The windows before it are:

| Asked      | Windows before                                      | `against: '7d'`, `window: '15m'` |
|------------|-----------------------------------------------------|----------------------------------|
| `sameHour` | `[now − k·24h − window, now − k·24h)`, k = 1 … 7    | the same quarter hour of 7 days  |
| without it | `[now − (k+1)·window, now − k·window)`, k = 1 … 671 | every quarter hour of the week   |

- A day is 24 hours, in no time zone. So in the week after a clock change,
  `sameHour` compares with hours that are one hour off from local time.
- Without `sameHour`, the windows are counted back from the newest one, not
  from a grid that starts in 1970. There can be at most 1000 earlier
  windows. More fails with `invalid`. It has no pages on purpose: a median
  over more windows answers a different question, so ask it with a wider
  window or a shorter `against`. With `sameHour`, the window can be a day at
  most, and `against` must be a day at least.
- Each window is one aggregate of the series that the query finds, merged
  the way an aggregate without `by` merges them. So a window that lies
  inside one packed block is answered from the block's summary. The query
  can find any number of series. Each window is read on its own pass, and
  every pass uses the same clock. The windows are not promised to come from
  one snapshot.
- Each window reads the blocks it reaches on its own. If a packed block
  spans several windows, it is decoded once per window. So minute windows
  over blocks of several hours read each block dozens of times, and take
  longer than one aggregate over the same span would. A window as long as a
  block reads each block about once. So does `sameHour`, because its
  windows lie a day apart.

## What it answers

| Field     | Is                                              | Absent when                       |
|-----------|-------------------------------------------------|-----------------------------------|
| `value`   | the `op` over the newest window                 | the newest window has no samples  |
| `usual`   | the median of the `op` over the earlier windows | no earlier window has samples     |
| `ratio`   | `value / usual`                                 | either is absent, or `usual` is 0 |
| `samples` | the number of samples in the newest window      |                                   |
| `windows` | how many windows `usual` is based on            |                                   |

A window without samples doesn't count in the median, and it never counts
as zero. A partial window doesn't count either. A window is partial in the
same cases in which an aggregate marks a bucket as partial: retention cut it
short, or the step of a `rate` or an `increase` into its first sample
started at a sample that retention deleted, or after a NaN. `windows` says
how many windows were left. A NaN sample in any window fails with
`invalid`, as in an aggregate, unless the query skips NaN (`skipNaN`). So no
NaN reaches the median. If the count is even, the median is the mean of the
two middle values.

The `op` can be any op that an [aggregate](aggregates.md) accepts for the
series' kind, including percentiles. A timer's percentile lies between two
bounds of its buckets, so it isn't one number that you can compare.
`compare` refuses it with `invalid` unless the query asks for the
`estimate` (`estimate: true`, `estimate=True`, `Estimate: true`,
`.estimate()`). Then it compares the estimate, as the aggregate returns it.

## Each group, a page at a time

`compareGroups` answers the same thing for each group of series apart:
which host is slower than usual, not only whether the fleet is. Groups work
as in an [aggregate](aggregates.md#groups): `by` keeps labels, `without`
drops them, and with neither every series of the name is one group. Each
group comes with its `name` and `labels` beside the fields of `compare`'s
answer. A group with no sample in any window is left out.

```ts
const page = await store.metrics.compareGroups({
	name: 'rpc_ms', by: ['host'], op: 'avg', window: '15m', against: '1d', limit: 100,
})
for await (const host of page) {
	if ((host.ratio ?? 0) > 2) console.log(`${host.labels.host} is slow: ${host.value} ms, usually ${host.usual}`)
}
```

```python
page = await store.metrics.compare_groups("rpc_ms", by=["host"], op="avg", window="15m", against="1d", limit=100)
async for host in page:
    if (host.ratio or 0) > 2:
        print(f"{host.labels['host']} is slow: {host.value} ms, usually {host.usual}")
```

```go
page, err := metrics.CompareGroups(ctx, store, metrics.Comparison{
	Name: "rpc_ms", By: []string{"host"}, Op: metrics.Avg,
	Window: 15 * time.Minute, Against: 24 * time.Hour, Limit: 100,
})
for host, err := range page.All(ctx) {
	if err == nil && host.Ratio != nil && *host.Ratio > 2 {
		fmt.Println(host.Labels["host"], "is slow:", *host.Value)
	}
}
```

```rust
let hosts = store.metrics()?.query().name("rpc_ms").by(&["host"]).limit(100)
    .compare(Op::Avg, Duration::from_mins(15)).against(Duration::from_hours(24));
for host in hosts.groups()?.all() {
    let host = host?;
    if host.ratio.is_some_and(|ratio| ratio > 2.0) {
        println!("{} is slow: {:?} ms, usually {:?}", host.labels["host"], host.value, host.usual);
    }
}
```

- Without `limit` you get every group in one answer, however many series
  the query finds. If the whole answer is larger than the store's memory,
  it fails with a `limit` error that names `store memory`.
- With `limit`, a page holds `limit` groups, and `next` points at the page
  after it. Walking the page (`for await`, `async for`, `All`, `all()`)
  reads the pages one at a time. The pages compare the same windows,
  because they keep the first page's clock. A page that is not the last
  always holds a group.
- A group can have any number of series, for every `op`, a percentile too.
  So `compareGroups({ name, op: 'p99', …, limit: 10 })` without `by`
  compares one name of 5000 series as a whole.

## Alert on a comparison

An [alert](../jobs/alerts.md) checks a condition on a repeat. Give it a check
that calls `compare`. When the call has been more than twice as slow as usual
for five minutes, a job goes to your queue, and one more goes there when the
call is back to normal.

```ts
import type { Notice } from '@tinyshed/tinystore'

const notices = store.queue<Notice>('notices')
store.alert('moodle-slow', {
	every: '1m',
	for: '5m',
	notify: notices,
	check: async () => {
		const now = await store.metrics.compare({
			name: 'moodle_call_ms', op: 'p50', window: '15m', against: '7d', sameHour: true,
		})
		return (now.ratio ?? 0) > 2
	},
})
```

```python
notices = store.queue("notices", tinystore.Notice)


async def slow(run: tinystore.Run) -> bool:
    now = await store.metrics.compare("moodle_call_ms", op="p50", window="15m", against="7d", same_hour=True)
    return (now.ratio or 0) > 2


store.alert("moodle-slow", slow, every="1m", for_="5m", notify=notices)
```

```go
notices, err := jobs.OpenQueue[jobs.Notice](store, "notices")
slow, err := jobs.OpenAlert(store, "moodle-slow", jobs.Every(time.Minute), jobs.For(5*time.Minute), jobs.Notify(notices))
err = slow.Work(ctx, func(ctx context.Context, run *jobs.Run) (bool, error) {
	now, err := metrics.Compare(ctx, store, metrics.Comparison{Name: "moodle_call_ms", Op: metrics.Percentile(50),
		Window: 15 * time.Minute, Against: 7 * 24 * time.Hour, SameHour: true})
	return now.Ratio != nil && *now.Ratio > 2, err
})
```

```rust
let notices = store.queue::<Notice>("notices").open()?;
let stats = store.metrics()?;
let slow = store
    .alert("moodle-slow")
    .every(Duration::from_mins(1))
    .held_for(Duration::from_mins(5))
    .notify(&notices)
    .work(move |_run| -> tinystore::Result<bool> {
        let now = stats.query().name("moodle_call_ms").compare(Op::Percentile(50.0), Duration::from_mins(15))
            .against(Duration::from_hours(7 * 24)).same_hour().run()?;
        Ok(now.ratio.is_some_and(|ratio| ratio > 2.0))
    })?;
```

This check treats a missing `ratio` as "not slow", so the alert clears when the
newest window has no samples. If silence is a problem too, make the check fail
or return `true` when `value` is absent.

The queue's worker sends the notice on, for example to a chat or a pager.
[Alerts](../jobs/alerts.md) shows one, and explains what a notice holds and
what happens when a check fails.
