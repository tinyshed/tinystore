A person asks for their data to go. Their rows, buckets and files went, but
a stream only appended, so a year of their events stayed until `keep`
passed. `delete` takes the events a query finds out of the streams, and
what the store kept only for them ([Deleting events](../guides/records/deleting.md)):

```ts
const deleted = await store.events().delete({
	streams: ['activity', 'client-errors', 'key-calls', 'oauth-steps'],
	where: { userId: 97516 },
}) // 412
```

```python
deleted = await store.events().delete(streams=["activity", "client-errors"], where={"userId": 97516})  # 412
```

```go
events, err := records.OpenAllEvents(store)
deleted, err := events.Delete(ctx, records.Query{Streams: []string{"activity", "client-errors"}, Where: records.Where{"userId": 97516}})
```

```rust
let deleted = store.all_events()?.list().streams(["activity", "client-errors"]).filter("userId", &97516).delete()?;
```

- It takes a read's query, `where` required, with its lists, `{ not }` and
  `{ prefix }`, and answers how many it deleted.
- With the events go a context only they had, their keys among `fields`,
  their values in the filters, and their bytes: the store writes zeros over
  what it frees and empties the WAL, so neither `records.db` nor its WAL
  keeps them once the call returns.
- It moves no cursor: a poll from a place given before it still gives every
  other event once, and events of one time keep their order.
- It writes a stream a part at a time, so a delete cut off is finished by
  running it again. It reaches neither a backup taken before it nor another
  node's `records.db`; the guide says what to do there.
- An event's id stays held until `keep` passes its time, so a producer that
  sends it again writes nothing.

Not yet on the command line or among the MCP tools.
