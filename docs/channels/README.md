# Channels

Use Channels for live updates, such as typing indicators or new message notices, sent in memory to everyone listening now. Messages are delivered at most once, so missed or pre-restart messages are gone.

```ts
const events = store.channel<ChatEvent>('chat-events')

const sub = await events.under(chatId).subscribe(m => send(m.value), {
	onMissed: () => send({ kind: 'reload' }),
})
await events.under(chatId).publish({ kind: 'message', id: 41 })
await sub.stop()
```

```python
events = store.channel("chat-events", ChatEvent)

sub = await events.under(chat_id).subscribe(lambda m: send(m.value), on_missed=lambda missed: send({"kind": "reload"}))
await events.under(chat_id).publish(ChatEvent(kind="message", id=41))
await sub.stop()
```

```go
events, err := channels.OpenChannel[ChatEvent](store, "chat-events")

sub, err := events.Under(chatID).Subscribe(ctx, func(ctx context.Context, m channels.Message[ChatEvent]) error {
	send(m.Value)
	return nil
}, channels.OnMissed(func(channels.Missed) { send(reload) }))
err = events.Under(chatID).Publish(ctx, ChatEvent{Kind: "message", ID: 41})
err = sub.Stop(ctx)
```

```rust
let events = store.channel::<ChatEvent>("chat-events").open()?;

let sub = events.under(chat_id).on_missed(|_| reload()).subscribe(|m| send(m.value))?;
events.under(chat_id).publish(&ChatEvent { kind: "message".into(), id: 41 })?;
sub.stop();
```

A publisher never waits for a subscriber. For messages that must survive a crash, use a [queue](../jobs/README.md). To watch SQL row changes, use a [live query](../sql/live-and-logs.md).

## Subscribe and handle missed messages

A subscriber receives the messages published after it subscribed, in order, one call at a time. It misses some only when it falls behind or its connection drops.

```ts
const messages = store.channel<Chat>('messages')

const sub = await messages.under(roomId).subscribe(m => show(m.value), {
	onMissed: missed => reloadFromDb(), // { reason: 'behind' | 'reconnect', count?: number }
	onError: (error, m) => report(error),
})
await sub.stop()
```

```python
messages = store.channel("messages", Chat)

sub = await messages.under(room_id).subscribe(
    lambda m: show(m.value),
    on_missed=lambda missed: reload_from_db(),  # Missed(reason="behind" | "reconnect", count)
    on_error=lambda error, m: report(error),
)
await sub.stop()
```

```go
messages, err := channels.OpenChannel[Chat](store, "messages")

sub, err := messages.Under(roomID).Subscribe(ctx, func(ctx context.Context, m channels.Message[Chat]) error {
	show(m.Value)
	return nil // an error goes to OnError
},
	channels.OnMissed(func(missed channels.Missed) { reloadFromDB() }),
	channels.OnError(func(err error, m channels.Message[Chat]) { report(err) }),
)
err = sub.Stop(ctx)
```

```rust
let messages = store.channel::<Chat>("messages").open()?;

let sub = messages
    .under(&room_id)
    .on_missed(|missed| reload())
    .on_error(|error| report(error))
    .subscribe(|m| show(&m.value))?;
sub.stop();
```

- A failing handler goes to `onError` and does not retry. The next message follows.
- Without `onError`, the store logs one line per minute.
- `stop()` waits for the running call to finish. Inside its own handler, it returns right away.
- In Rust, dropping a `Subscription` does not stop it. Call `stop()` or close the store.
- In Python, a plain handler blocks the event loop. Make it `async` and use `asyncio.to_thread` for blocking work.
- Closing the store stops every subscription.

Use `under` to isolate branches, and `recursive` to listen to every branch below one.

```ts
await messages.under('eu', 'shop-7').publish(order) // the branch ['eu', 'shop-7']
await messages.under('eu').subscribe(onOrder, { recursive: true }) // eu and every branch below it
await messages.subscribe(onNotice) // the root alone
```

```python
await messages.under("eu", "shop-7").publish(order)
await messages.under("eu").subscribe(on_order, recursive=True)
await messages.subscribe(on_notice)
```

```go
err = messages.Under("eu", "shop-7").Publish(ctx, order)
_, err = messages.Under("eu").Subscribe(ctx, onOrder, channels.Recursive())
_, err = messages.Subscribe(ctx, onNotice)
```

```rust
messages.under("eu").under("shop-7").publish(&order)?;
let all_eu = messages.under("eu").recursive().subscribe(on_order)?;
let root = messages.subscribe(on_notice)?;
```

Read `m.branch` to see which branch sent a message. Without `recursive`, you hear only your exact branch.

You can also read messages in a loop with `each`.

```ts
for await (const m of messages.under(roomId).each({ onMissed })) {
	await save(m.value) // a throw leaves the loop and ends the subscription
}
```

```python
async for m in messages.under(room_id).each(on_missed=on_missed):
    await save(m.value)
```

```go
for m, err := range messages.Under(roomID).Each(ctx, channels.OnMissed(onMissed)) {
	if err != nil {
		return err
	}
	if err := save(ctx, m.Value); err != nil {
		return err // leaving the loop ends the subscription
	}
}
```

```rust
for m in messages.under(&room_id).each()? {
    save(&m?.value)?;
}
```

When a subscriber misses messages, `onMissed` fires with a `reason`.

| `reason`    | When                                                | `count`                   |
|-------------|-----------------------------------------------------|---------------------------|
| `behind`    | the subscriber fell behind the branch log           | exact                     |
| `reconnect` | the connection dropped and the SDK subscribed again | absent, loss was possible |

Two misses before the next call combine into one with their counts added. Always subscribe first, then load current state from your database.

```ts
const sub = await messages.under(chatId).subscribe(m => append(m.value), {
	onMissed: async () => replaceAll(await loadMessages(chatId)),
})
replaceAll(await loadMessages(chatId)) // after subscribing, never before
```

```python
sub = await messages.under(chat_id).subscribe(
    lambda m: append(m.value),
    on_missed=lambda missed: asyncio.create_task(reload(chat_id)),
)
await reload(chat_id)  # after subscribing, never before
```

```go
sub, err := messages.Under(chatID).Subscribe(ctx, appendMessage,
	channels.OnMissed(func(channels.Missed) { reload(ctx, chatID) }))
reload(ctx, chatID) // after subscribing, never before
```

```rust
let sub = messages.under(&chat_id).on_missed(move |_| reload(chat_id)).subscribe(append)?;
reload(chat_id); // after subscribing, never before
```

## Publish from a transaction

A message published inside `store.tx` or `db.tx` goes out only after the transaction commits. A rollback sends nothing.

```ts
await db.tx(async tx => {
	const reply = await tx.one<{ id: number }>`insert into messages (chat_id, text) values (${chatId}, ${text}) returning id`
	await tx.with(events).under(chatId).publish({ kind: 'message', id: reply!.id })
})
```

```python
async def reply(tx: tinystore.SqlTx) -> None:
    row = await tx.one("insert into messages (chat_id, text) values (?, ?) returning id", chat_id, text)
    await tx.with_(events).under(chat_id).publish(ChatEvent(kind="message", id=row["id"]))


await db.tx(reply)
```

```go
err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	id, err := sqldb.Scalar[int64](ctx, tx, `insert into messages (chat_id, text) values (?, ?) returning id`, chatID, text)
	if err != nil {
		return err
	}
	return events.In(tx).Under(chatID).Publish(ctx, ChatEvent{Kind: "message", ID: id})
})
```

```rust
db.tx(|tx| -> tinystore::Result<()> {
    let id: i64 = tx.scalar(sql!("insert into messages (chat_id, text) values (?, ?) returning id", chat_id, text))?;
    tx.with(&events).under(chat_id).publish(&ChatEvent { kind: "message".into(), id })?;
    Ok(())
})?;
```

Messages from one file's transactions arrive in commit order. Messages from different files have no shared order. If a savepoint fails and the transaction continues, its messages are dropped.

Over a connection, a database transaction sends its messages to the server, which releases them at commit. A store transaction sends its messages after its commit answers.

> [!WARNING]
> **Messages live only in memory**
> A crash between commit and delivery loses the message. Use a [queue in the database](../sql/README.md) for work that must happen after a crash.

## Count active subscribers

`subscribers()` returns how many subscriptions would receive a publish on that branch right now. This includes `recursive` subscriptions on parent branches and active `each` loops.

```ts
const live = store.channel<Change>('live')

const watched = (await live.under(courseId).subscribers()) > 0
setTimeout(sync, watched ? 15_000 : 300_000)
```

```python
live = store.channel("live", Change)

watched = await live.under(course_id).subscribers() > 0
```

```go
live, err := channels.OpenChannel[Change](store, "live")

n, err := live.Under(courseID).Subscribers(ctx) // an int
watched := n > 0
```

```rust
let live = store.channel::<Change>("live").open()?;

let watched = live.under(course_id).subscribers()? > 0; // a usize
```

- It counts every process connected to the store. Each node of a replicated store counts only its own.
- Without `under`, it counts only root subscriptions.
- Through a server, a write token can publish and subscribe. A read token can only subscribe.

## Limits and defaults

| What                    | Limit                  |
|-------------------------|------------------------|
| One message             | 1 MiB                  |
| One branch log          | 1,024 messages, 4 MiB  |
| All channel messages    | 64 MiB of store memory |
| One connection output   | 8 MiB                  |
| Subscriptions per store | 10,000                 |

## See also

- [Live queries and logs](../sql/live-and-logs.md): watch SQL row changes without publishing.
- [Jobs](../jobs/README.md): durable queues that survive crashes.
- [Records](../records/README.md): append-only history you can read later.
- [API reference](../reference/api.md): every Channels call in each language.
