# Deleting and repair

Use `delete` when you must erase one person's events across streams, such as for a privacy request. Use `damaged` and `drop` when a corrupted segment (a packed block of events on disk) blocks reads.

```ts
const deleted = await store.events().delete({
	streams: ['activity', 'client-errors', 'key-calls', 'oauth-steps'],
	where: { userId: 97516 },
}) // 412
const gone = await store.events('activity').delete({ where: { userId: [97516, 97517] }, to: new Date('2026-06-01') })
```

```python
deleted = await store.events().delete(streams=["activity", "client-errors"], where={"userId": 97516})  # 412
gone = await store.events("activity").delete(where={"userId": [97516, 97517]}, to=datetime(2026, 6, 1, tzinfo=UTC))
```

```go
events, err := records.OpenAllEvents(store)
deleted, err := events.Delete(ctx, records.Query{
	Streams: []string{"activity", "client-errors"},
	Where:   records.Where{"userId": 97516},
}) // 412
activity, err := records.OpenEvents(store, "activity")
gone, err := activity.Delete(ctx, records.Query{Where: records.Where{"userId": []int{97516, 97517}}})
```

```rust
let deleted = store.all_events()?.list().streams(["activity", "client-errors"]).filter("userId", &97516).delete()?;
let gone = store.events("activity").open()?.list().filter("userId", &[97516, 97517]).delete()?; // u64
```

Do not use `delete` for normal cleanup. Set each stream's `keep` duration instead.

## Delete a person's events

`delete` accepts a normal query filter with `where` on fields or context.

- `where` is required. Deleting without `where` fails with `invalid`.
- `search`, `newest`, `limit`, and `after` are refused with `invalid`.
- Matching events, their unique contexts, their field counts, and their filter entries are all removed.
- Freed bytes are zeroed and the write-ahead log (WAL) flushes before `delete` returns.

Events appended while `delete` runs may stay. Run `delete` again to catch them.

## Repeat deletes and handle gaps

Each stream part commits separately, so a crash or cancel stops partway through. Run `delete` again to finish and count the rest. For requests that must finish, run `delete` inside a [job](../jobs/README.md).

Packing and merging wait for a delete to finish. Appends and reads do not wait.

Existing `poll` cursors keep working and skip deleted events. Event `id` values stay reserved until `keep` expires, so do not put personal data in an `id`.

Delete again after restoring an older backup, and run `delete` separately on each node. Space freed by earlier releases and `0.1.0` files larger than 8 MiB can keep old bytes. Open any database with pending `db.events` before deleting, or those events wait until reopen.

> [!WARNING]
> **Deletes cannot be undone**
> `delete` removes matching events permanently. Check your `where` condition before running it.

## List and drop damaged segments

If a read, pack, or merge hits a bad checksum, it fails with `corrupt` and records the segment. Packing and merging skip that segment so other reads and writes continue.

```ts
for (const damage of await store.events().damaged()) {
	console.log(damage.part, damage.stream, damage.first, damage.last, damage.error) // what broke, and when
	await store.events().drop(damage)
}
```

```python
for damage in await store.events().damaged():
    print(damage.part, damage.stream, damage.first, damage.last, damage.error)
    await store.events().drop(damage)
```

```go
damaged, err := events.Damaged(ctx)
for _, damage := range damaged {
	err = events.Drop(ctx, damage)
}
```

```rust
let events = store.all_events()?;
for damage in events.damaged()? {
    events.drop(&damage)?;
}
```

The store never drops damaged segments automatically. If you have a backup, restore it to another directory and re-append events between `damage.first` and `damage.last` before calling `drop`. Append events that have an `id` after `drop`, because the stream holds their ids until then. `drop` removes every event of the segment. It refuses parts that still read cleanly.

## See also

- [Records](README.md): logging, events, and `keep`.
- [Reading records](reading.md): query filters and `where`.
- [Backup and encryption keys](../operate/backup-and-keys.md): restore backups and verify checksums.
- [API reference](../reference/api.md): every Records call in each language.
