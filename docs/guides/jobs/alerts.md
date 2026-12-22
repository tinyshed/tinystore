# Alerts

An alert checks a condition on a repeat and tells a queue when the condition
has held for long enough, and once more when it no longer holds. Use it for a
queue that grows, a call that is slower than usual or a disk that fills up.
Alerts are part of the Jobs engine: the check is your own function, and what
it found is kept in `jobs.db`, so a restart loses nothing.

```ts
import type { Notice } from '@tinyshed/tinystore'

const emails = store.queue<Email>('emails')
const notices = store.queue<Notice>('notices')

const long = store.alert('queue-long', {
	every: '1m',
	for: '5m',
	notify: notices,
	check: async () => (await emails.counts()).waiting > 1000,
})

notices.work(async notice => {
	await chat.send(`${notice.alert} ${notice.firing ? 'fires' : 'cleared'}, since ${notice.since}`)
})
```

```python
emails = store.queue("emails", Email)
notices = store.queue("notices", tinystore.Notice)


async def too_long(run: tinystore.Run) -> bool:
    return (await emails.counts()).waiting > 1000


long = store.alert("queue-long", too_long, every="1m", for_="5m", notify=notices)


async def tell(notice: tinystore.Notice, run: tinystore.Run) -> None:
    await chat.send(f"{notice.alert} {'fires' if notice.firing else 'cleared'}, since {notice.since}")


notices.work(tell)
```

```go
emails, err := jobs.OpenQueue[Email](store, "emails")
notices, err := jobs.OpenQueue[jobs.Notice](store, "notices")

long, err := jobs.OpenAlert(store, "queue-long", jobs.Every(time.Minute), jobs.For(5*time.Minute), jobs.Notify(notices))
go long.Work(ctx, func(ctx context.Context, run *jobs.Run) (bool, error) {
	counts, err := emails.Counts(ctx)
	return counts.Waiting > 1000, err
})

err = notices.Work(ctx, func(ctx context.Context, notice jobs.Notice, run *jobs.Run) error {
	if notice.Firing {
		return chat.Send(ctx, fmt.Sprintf("%s fires, since %s", notice.Alert, notice.Since))
	}
	return chat.Send(ctx, fmt.Sprintf("%s cleared, since %s", notice.Alert, notice.Since))
})
```

```rust
use tinystore::jobs::Notice;

let emails = store.queue::<Email>("emails").open()?;
let notices = store.queue::<Notice>("notices").open()?;

let long = store
    .alert("queue-long")
    .every(Duration::from_mins(1))
    .held_for(Duration::from_mins(5))
    .notify(&notices)
    .work(move |_run| -> tinystore::Result<bool> { Ok(emails.counts()?.waiting > 1000) })?;

let telling = notices.work(|notice: Notice, _run| {
    chat.send(&format!("{} {}", notice.alert, if notice.firing { "fires" } else { "cleared" }))
})?;
```

The check runs every minute. If every check for five minutes finds more than
1000 jobs waiting, one notice goes to the `notices` queue. When a later check
finds fewer, one more goes there. In between, the queue gets nothing.

## How long the condition must hold

`for / for_ / For / held_for` sets how long the condition must hold before the
alert fires. An alert is always in one of three states:

| State     | Means                                                       |
|-----------|-------------------------------------------------------------|
| `clear`   | the last check found nothing                                |
| `pending` | the checks find the condition, but not for long enough yet  |
| `firing`  | the condition held for long enough, and no check cleared it |

- Without it, the alert fires at the first check that finds the condition.
- One check that finds nothing starts the count again.
- The time is counted from the start of the first check that found the
  condition. An alert can fire up to a second early, because two checks never
  start exactly a minute apart.
- An alert clears at the first check that finds nothing. If a condition comes
  and goes, make the check itself steadier, for example with a longer window.

`every`, or `cron` with a time zone, sets when the check runs, as for
[a schedule](schedules.md#every-and-cron).

## What a notice says

A notice is the same JSON in every language:

```json
{"alert": "queue-long", "firing": true, "since": "2026-12-22T14:05:00.012Z", "at": "2026-12-22T14:10:00.009Z"}
```

| Field    | Is                                                   |
|----------|------------------------------------------------------|
| `alert`  | the alert's name, so one queue can serve many alerts |
| `firing` | `true` when the alert fires, `false` when it clears  |
| `since`  | when a check first found the condition               |
| `at`     | when the check that decided it started               |

The times are ISO 8601 text in Bun and Node, a `datetime` in Python, a
`time.Time` in Go and a `SystemTime` in Rust.

**The notice that an alert cleared repeats the `since` of the one that it
fired.** So `alert` and `since` together identify the pair. For example, use
them as a key for the id of the chat message you sent, and edit that message
when the alert clears.

The store adds each notice once, but its handler can run more than once, as
for [every job](README.md#what-it-guarantees). If sending the first notice
fails and is retried, the second one can arrive before it. Compare their `at`
if the order matters.

## Ask where an alert stands

```ts
await long.get() // { state: 'firing', since, checkedAt, next, error: undefined }
```

```python
await long.get()  # AlertStatus(state="firing", since=..., checked_at=..., next=..., error=None)
```

```go
status, err := long.Get(ctx) // status.State == jobs.AlertFiring, status.Since, status.CheckedAt, status.Next, status.Error
```

```rust
let status = long.get()?; // Some(AlertStatus { state: AlertState::Firing, since, checked_at, next, error: None })
```

`error` says why the last check failed, if it did. `runNow` checks once as
soon as a worker is free. `runDue` checks if a check is due, which
[a test](testing.md) uses. `stop` stops the checks but keeps the state. In Go,
the checks stop when the `ctx` of `Work` ends.

From a terminal, `tinystore alerts` lists every alert of a store:

```sh
tinystore alerts ./data
```

```text
lms-slow    firing   since 14:05:00         checked 2m ago   for 5m → notices
queue-long  pending  since 14:14:00         checked 12s ago  for 5m → notices
disk-low    clear                           checked 12s ago  → notices  its last check failed: disk: timed out
old-rule    firing   since 19 Dec 09:12:00  checked 3d ago   → notices  no program checks it, due 3d ago
```

[Alerts on the command line](../cli/status-and-logs.md#alerts) explains the
columns and `--json`.

## When a check fails

A check that throws says nothing about the condition. The alert keeps its
state: it doesn't fire, and it doesn't clear. The check runs again after its
backoff, as [a schedule's failed run](schedules.md#how-a-repeat-behaves) does,
and `get` shows the error (contract JOB-27).

So when a check can't find out the answer, let it fail. Don't catch the error
and return `false`, because that would clear an alert that still matters:

```ts
store.alert('disk-low', {
	every: '1m',
	notify: notices,
	check: async () => {
		const [disk] = await store.metrics.latest({ name: 'tinystore_disk_free_bytes', since: '5m' })
		if (disk === undefined) throw new Error('disk: no sample in five minutes')
		return disk.value < 5 * 1024 ** 3
	},
})
```

```python
async def disk_low(run: tinystore.Run) -> bool:
    disk = await store.metrics.latest(name="tinystore_disk_free_bytes", since="5m")
    if not disk:
        raise RuntimeError("disk: no sample in five minutes")
    return disk[0].value < 5 * 1024**3


store.alert("disk-low", disk_low, every="1m", notify=notices)
```

```go
low, err := jobs.OpenAlert(store, "disk-low", jobs.Every(time.Minute), jobs.Notify(notices))
err = low.Work(ctx, func(ctx context.Context, run *jobs.Run) (bool, error) {
	disk, err := metrics.Latest(ctx, store, metrics.Query{Name: "tinystore_disk_free_bytes", Since: 5 * time.Minute})
	if err != nil {
		return false, err
	}
	if len(disk) == 0 {
		return false, errors.New("disk: no sample in five minutes")
	}
	return disk[0].Value < 5<<30, nil
})
```

```rust
let stats = store.metrics()?;
let low = store.alert("disk-low").every(Duration::from_mins(1)).notify(&notices).work(move |_run| -> Result<bool, String> {
    let disk = stats.query().name("tinystore_disk_free_bytes").since(Duration::from_mins(5)).latest()
        .map_err(|error| error.to_string())?;
    let newest = disk.first().ok_or("disk: no sample in five minutes")?;
    Ok(newest.value < 5.0 * 1024.0 * 1024.0 * 1024.0)
})?;
```

This one reads [the store's own metrics](../metrics/self-metrics.md), so open
the store with `selfMetrics`. To alert on a metric that is higher than usual,
see [Alert on a comparison](../metrics/compare.md#alert-on-a-comparison).

In Bun, Node and Python, a check that returns something other than a boolean
fails too, and the error says so. A forgotten `return` never counts as `false`.

An alert doesn't tell the queue that its check keeps failing. `get` and
`tinystore alerts` show it.

## What a restart or a change does

- **A restart or a crash** keeps the state. Each notice is written in the same
  commit as the state, so none is sent twice and none is lost (contract
  JOB-26).
- **Time the program was down counts** if the first check after it still finds
  the condition, because no check found otherwise.
- **Two processes that open the same alert** share it. Each check runs in one
  of them.
- **A changed `every`, `cron`, `for` or `notify`** takes effect the next time
  the program opens the alert, and the state stays. An alert that is firing
  doesn't fire again, and its notice that it cleared goes to the new queue
  (contract JOB-28).
- **A full queue** delays the notice. If the queue is at its `maxWaiting`, the
  check fails with an error that names the queue, and runs again later. The
  state stays as it was, so the notice comes once there is room.

## Forget an alert

If you delete an alert from your code, its state stays in the store.
`tinystore alerts` keeps listing it and says that no program checks it. To
remove it, open it once more and cancel it:

```ts
const old = store.alert('old-rule', { every: '1d', notify: notices, check: () => false })
await old.cancel() // true: the alert and its state are gone
await old.stop()
```

```python
async def never(run: tinystore.Run) -> bool:
    return False


old = store.alert("old-rule", never, every="1d", notify=notices)
await old.cancel()  # True: the alert and its state are gone
await old.stop()
```

```go
old, err := jobs.OpenAlert(store, "old-rule", jobs.Every(24*time.Hour), jobs.Notify(notices))
_, err = old.Cancel(ctx) // true: the alert and its state are gone
```

```rust
let old = store.alert("old-rule").every(Duration::from_hours(24)).notify(&notices).open()?;
old.cancel()?; // true: the alert and its state are gone
```

`cancel` sends no notice, even if the alert was firing. In Bun, Node and
Python, opening an alert also starts its checks. If one was missed, it can run
before the `cancel`, and an alert that was firing then sends its notice that it
cleared. In Go and Rust, opening it checks nothing.

## Limits and defaults

| What                        | Value                                                                                          |
|-----------------------------|------------------------------------------------------------------------------------------------|
| how long it must hold       | nothing: the first check that finds the condition fires                                        |
| `attempts` of a check       | 10, then the alert waits for its next time                                                     |
| `backoff` of a failed check | 1 second, doubling up to 1 hour, never past the next time                                      |
| `timeout` of a check        | 1 minute                                                                                       |
| `notify`                    | a queue of the same store; a queue kept [in a database](your-database.md) fails with `invalid` |
| the name                    | `[a-z0-9][a-z0-9_-]{0,63}`; a name that a queue or a schedule already has fails with `invalid` |

## See also

- [Schedules and cron](schedules.md): `every`, `cron` and how a repeat
  behaves.
- [Compare now with usual](../metrics/compare.md): is a call slower than
  usual?
- [Jobs](README.md): the engine's overview.
