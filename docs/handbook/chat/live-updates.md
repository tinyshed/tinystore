# Live updates

A user has the chat open on a laptop and a phone. When a reply arrives, both
show it at once, without polling and without a message that somebody must
remember to publish. And when a chat grows long, one worker at a time writes
its summary, even if several processes try. This chapter uses a live query of
the SQL engine for what the database holds, Channels for what it doesn't, and
Locks for one holder of a key at a time.

## Tell every open tab

The reply worker from [Replies in the background](replies.md) saves the reply
in `messages`, and it does nothing else. The endpoint behind each tab follows
the chat's messages with a live query:

```ts
interface Shown {
	id: number
	role: string
	text: string
}

const shown = (chatId: number) =>
	db.live<Shown>`select id, role, text from messages where chat_id = ${chatId} order by id`

async function stream(chatId: number, since: string | undefined, send: (data: unknown) => void) {
	for await (const change of shown(chatId).changes({ key: 'id', since })) {
		send(change) // { added, changed, gone, reset, tag }
	}
}
```

```python
@dataclass
class Shown:
    id: int
    role: str
    text: str


def shown(chat_id: int) -> tinystore.Live[Shown]:
    return db.live(Shown, "select id, role, text from messages where chat_id = ? order by id", chat_id)


async def stream(chat_id: int, since: str | None, send) -> None:
    async for change in shown(chat_id).changes(key="id", since=since):
        await send(change)  # added, changed, gone, reset, tag
```

```go
type Shown struct {
	ID   int64
	Role string
	Text string
}

func shown(chatID int64) *sqldb.LiveQuery[Shown] {
	return sqldb.Live[Shown](db, "select id, role, text from messages where chat_id = ? order by id", chatID)
}

func stream(ctx context.Context, chatID int64, since string, send func(any)) error {
	for change, err := range shown(chatID).Changes(ctx, sqldb.Key("id"), sqldb.Since(since)) {
		if err != nil {
			return err
		}
		send(change) // Added, Changed, Gone, Reset, Tag
	}
	return nil // the browser went away
}
```

```rust
#[derive(Serialize, Deserialize)]
struct Shown {
    id: i64,
    role: String,
    text: String,
}

fn shown(db: &Database, chat_id: i64) -> Live<Shown> {
    db.live(sql!("select id, role, text from messages where chat_id = ? order by id", chat_id))
}

fn stream(db: &Database, chat_id: i64, since: &str, send: impl Fn(Change<Shown>)) -> tinystore::Result<()> {
    for change in shown(db, chat_id).changes().key(["id"]).since(since).open()? {
        send(change?); // added, changed, gone, reset, tag
    }
    Ok(())
}
```

TinyStore knows which tables each commit wrote. When a commit writes
`messages`, the query runs again, and each tab gets the rows that changed. A
new message, an edited one and a deleted chat all arrive this way, whoever
wrote them (contract SQL-32). A reply whose transaction rolled back is never
shown.

The browser listens through server-sent events and sends each change's `tag`
as the event's id. After a lost connection the browser sends the last id back,
and the endpoint passes it as `since`. If nothing changed in the meantime,
nothing is sent. Otherwise the first change has `reset: true` and the whole
chat (contract SQL-34).

## A tab that falls behind

A phone on a slow network cannot take changes as fast as a busy chat makes
them. The chat does not wait for it:

```scene
code ts
  for await (const change of shown(chatId).changes({ key: 'id', since })) {
    await send(change)
  }
end
actor worker "Reply worker" at 8,50  icon=cpu
actor db     "chat.db"      at 45,50 icon=database
actor laptop "Laptop tab"   at 88,22 icon=laptop
actor phone  "Phone tab"    at 88,80 icon=smartphone
link worker db
link db laptop
link db phone
set phone "on a slow network"

step "The worker saves a reply. Each tab's query runs again, and both tabs get the new row." line=1-2
  send worker -> db "reply 41"
  send db -> laptop "added: 41" color=ok
  & send db -> phone "added: 41" color=ok

step "More replies arrive while the phone still receives the last change. The worker never waits for it, and nothing is queued for it." line=2
  send worker -> db "replies 42, 43, 44"
  send db -> laptop "added: 42, 43, 44" color=ok
  set phone "still receiving 41"

step "The phone asks for the next change. It gets one, the difference between what it holds and the chat as it is now." line=1
  send db -> phone "added: 42, 43, 44" color=ok
  set phone "up to date"
```

The next change is computed only after the last one was taken. A slow tab gets
fewer and larger changes, and it never misses a row. [A reader slower than the
writers](../../guides/sql/live.md#a-reader-slower-than-the-writers) has the
details.

## The steps of a long reply

A reply can take a minute to write, and the tabs want to show it as it grows.
Saving the whole text again for every piece would be slow, and the live query
would send the whole text again each time. Append each piece to a
[log](../../guides/sql/logs.md) instead, under the reply's id:

```ts
const pieces = db.log<string>('reply-pieces', { keep: '1d' })

await pieces.append(replyId, 'Your meeting ') // the worker, for each piece that the model sends

for await (const piece of pieces.tail(replyId, { after: lastEventId })) {
	if (!piece.reset) send(piece.seq, piece.value) // the endpoint, for each tab
}
```

```python
pieces = db.log("reply-pieces", str, keep="1d")

await pieces.append(reply_id, "Your meeting ")  # the worker, for each piece that the model sends

async for piece in pieces.tail(reply_id, after=last_event_id):
    if isinstance(piece, tinystore.LogEntry):
        await send(piece.seq, piece.value)  # the endpoint, for each tab
```

```go
pieces := sqldb.OpenLog[string](db, "reply-pieces", sqldb.LogOptions{Keep: 24 * time.Hour})

_, err := pieces.Append(ctx, replyID, "Your meeting ") // the worker, for each piece that the model sends

for piece, err := range pieces.Tail(ctx, replyID, lastEventID) {
	if err != nil {
		return err
	}
	if piece.Reset == nil {
		send(piece.Seq, piece.Value) // the endpoint, for each tab
	}
}
```

```rust
let pieces = db.log::<String>("reply-pieces").keep(Duration::from_secs(86_400)).open()?;

pieces.append(reply_id, &"Your meeting ".to_owned())?; // the worker, for each piece that the model sends

for piece in pieces.tail(reply_id, last_event_id)? {
    if let Tailed::Entry(piece) = piece? {
        send(piece.seq, &piece.value); // the endpoint, for each tab
    }
}
```

The pieces are numbered 1, 2, 3 within the reply. A tab that reconnects sends
the number of its last piece and gets the ones after it, so it never reads the
pieces first and then misses one before it starts to listen. When the reply is
complete, the worker saves it in `messages`, and the live query shows it.

## What no table keeps

"The assistant is typing" is worth something now and nothing in a minute, so
it belongs in no table. A channel carries it to whoever listens at that
moment:

```ts
interface ChatEvent {
	kind: 'typing'
}

const events = store.channel<ChatEvent>('chat-events')

await events.under(chatId).publish({ kind: 'typing' }) // the worker, before it asks the model

const sub = await events.under(chatId).subscribe(m => send(m.value)) // the endpoint, beside the live query
```

```python
@dataclass
class ChatEvent:
    kind: str


events = store.channel("chat-events", ChatEvent)

await events.under(chat_id).publish(ChatEvent(kind="typing"))  # the worker, before it asks the model

sub = await events.under(chat_id).subscribe(lambda m: send(m.value))  # the endpoint, beside the live query
```

```go
type ChatEvent struct {
	Kind string `json:"kind"`
}

events, err := channels.OpenChannel[ChatEvent](store, "chat-events")

err = events.Under(chatID).Publish(ctx, ChatEvent{Kind: "typing"}) // the worker, before it asks the model

// the endpoint, beside the live query
sub, err := events.Under(chatID).Subscribe(ctx, func(ctx context.Context, m channels.Message[ChatEvent]) error {
	send(m.Value)
	return nil
})
```

```rust
#[derive(Serialize, Deserialize, Clone)]
struct ChatEvent {
    kind: String,
}

let events = store.channel::<ChatEvent>("chat-events").open()?;

events.under(chat_id).publish(&ChatEvent { kind: "typing".into() })?; // the worker, before it asks the model

let sub = events.under(chat_id).subscribe(move |m| send(m.value))?; // the endpoint, beside the live query
```

A channel is a name that messages of one type are published on. Every process
connected to the store shares it, so four web processes and a worker all
publish and listen in one place. `under(chatId)` is a branch of the channel, as
a bucket has branches: the messages of one chat.

A publisher never waits for a subscriber, and a subscriber that falls behind
loses the oldest messages and is told how many (contract CHAN-02, [Missed
messages](../../guides/channels/subscriptions.md#missed-messages)). That is
fine for "typing". It is the reason why a reply is not sent this way.

## One summary per chat at a time

When a chat passes a hundred messages, the chat asks the model for a summary
of it. Two replies finishing at once must not start two summaries of the same
chat, so the job holds a lock on the chat's id:

```ts
const summaries = store.lock('summaries', { ttl: '30s' })

const started = await summaries.tryHold(chatId, async lease => {
	const summary = await model.summarize(await history(chatId))
	const fence = lease.fence.toString().padStart(40, '0')
	await db.exec`update chats set summary = ${summary}, summary_fence = ${fence}
		where id = ${chatId} and summary_fence < ${fence}`
})
if (!started.acquired) return // another worker is writing this chat's summary
```

```python
summaries = store.lock("summaries", ttl="30s")

async with summaries.try_hold(chat_id) as lease:
    if lease is None:
        return  # another worker is writing this chat's summary
    summary = await model.summarize(await history(chat_id))
    fence = f"{lease.fence:040d}"
    await db.exec(
        "update chats set summary = ?, summary_fence = ? where id = ? and summary_fence < ?",
        summary, fence, chat_id, fence,
    )
```

```go
summaries, err := locks.OpenLock(store, "summaries", locks.TTL(30*time.Second))

started, err := summaries.TryHold(ctx, chatID, func(ctx context.Context, lease *locks.Lease) error {
	summary, err := model.Summarize(ctx, history(ctx, chatID))
	if err != nil {
		return err
	}
	fence := fmt.Sprintf("%040s", lease.Fence)
	_, err = db.Exec(ctx, `update chats set summary = ?, summary_fence = ? where id = ? and summary_fence < ?`,
		summary, fence, chatID, fence)
	return err
})
if err == nil && !started {
	return nil // another worker is writing this chat's summary
}
```

```rust
let summaries = store.lock("summaries").open()?;

let started = summaries.try_hold(chat_id, |lease| -> Result<(), AppError> {
    let summary = model.summarize(&history(chat_id)?)?;
    let fence = format!("{:040}", lease.fence().get());
    db.exec(sql!(
        "update chats set summary = ?, summary_fence = ? where id = ? and summary_fence < ?",
        summary,
        &fence,
        chat_id,
        &fence
    ))?;
    Ok(())
})?;
if started.is_none() {
    return Ok(()); // another worker is writing this chat's summary
}
```

The migration adds the two columns:

```sql title="migrations/0005_summaries.sql"
alter table chats add column summary text;
alter table chats add column summary_fence text not null default '';
```

`tryHold` runs the function only if nobody holds the key, and returns at once
otherwise, where `hold` would wait for the key. While the function runs, the
SDK renews the lease, and the key is let go when the function returns or
throws ([Leases over a connection](../../guides/locks/leases.md)).

## A worker that stalls

The summary takes a while, and a worker can freeze in the middle: a long
garbage-collection pause, a laptop lid closed on a development machine, a
virtual machine moved to another host. Its lease runs out, and another worker
takes the key. Then the first one wakes up:

```scene
code ts
  const started = await summaries.tryHold(chatId, async lease => {
    const summary = await model.summarize(await history(chatId))
    const fence = lease.fence.toString().padStart(40, '0')
    await db.exec`update chats set summary = ${summary}, summary_fence = ${fence}
      where id = ${chatId} and summary_fence < ${fence}`
  })
end
actor a    "Worker A"  at 10,22 icon=cpu
actor b    "Worker B"  at 10,80 icon=cpu
actor lock "summaries" at 48,50 icon=lock
actor db   "chat.db"   at 88,50 icon=database
link a lock
link b lock
link a db
link b db
set db "fence: none"

step "Worker A takes the lock on chat 7 and gets fence 41. It starts asking the model." line=1-2
  send a -> lock "tryHold 7"
  send lock -> a "fence 41" color=ok

step "Worker A freezes for a minute. It cannot renew its lease, so after 30 seconds the lease runs out." line=2
  mark a down
  say lock "lease 41 ran out"

step "Worker B takes the free key and gets fence 42, larger than every fence given before. It writes its summary." line=3-5
  send b -> lock "tryHold 7"
  send lock -> b "fence 42" color=ok
  send b -> db "update, fence 42"
  set db "fence: 42"

step "Worker A wakes up and writes its stale summary with fence 41. The where clause compares fences, so the update changes no row." line=4-5
  send a -> db "update, fence 41" color=bad
  say db "0 rows"
```

Every lease the store gives has a fence larger than every earlier one, across
restarts too (contract LOCK-02), and a lease that ran out is never renewed
(contract LOCK-05). The lock makes two writers at once rare, and the fence
makes the late one harmless: anything that keeps the largest fence it has
seen can refuse a late write, as the `where` clause does here. [Checking a
fence in SQL](../../guides/locks/fences.md#checking-a-fence-in-sql) says why
it is padded to 40 digits.

## Why this design?

**Why a live query and not an event per write.** The other way is to publish
an event in every transaction that changes a message. It works until one write
forgets it, and then nothing fails: a tab stays old until somebody reloads it.
An event also cannot say what changed in the reader's own query, so the reader
loads the whole chat again. The store sees every commit, so it can tell both.

**Why the query runs again.** TinyStore does not work out the difference from
the written rows, because a join, a `limit` or a `group by` makes that
different for every query. It runs the query, compares each row's digest with
the one the tab holds, and sends the difference. A commit that changed nothing
in the answer costs one run and no message.

**Why channels keep nothing on the disk.** Writing "typing" to a file would
cost a sync per event and fill the disk with what nobody reads again. What
must not be lost belongs in the database or in a queue.

**Why locks live in memory.** Every holder reaches the store through the
process that owns it, so giving a lease is a change in memory with no disk
sync ([Locks live in memory](../../guides/locks/holding.md#locks-live-in-memory)).
After a restart nobody holds anything, which is right: a lease kept on disk
would make a restarted store wait out the `ttl` of holders that no longer
exist.

**Why a fence and not just a lock.** No lock can stop a process that froze
while holding it: when it wakes, it does not know that its time ran out.
Only the thing it writes to can refuse it, and only if it can tell old from
new. The fence gives it that number, as Martin Kleppmann's essay on
distributed locks describes. A payment provider still needs an idempotency
key ([Fences outside the
store](../../guides/locks/fences.md#fences-outside-the-store)).

## See also

- [Replies in the background](replies.md): the worker that saves the replies.
- [Live queries](../../guides/sql/live.md): keys, tags, and a write that
  happens only if an answer still stands.
- [Logs](../../guides/sql/logs.md): numbers within a key, compaction, and what
  a reader gets when entries are gone.
- [Limits and defaults](../production/limits.md#channels-and-locks): every
  bound of Channels and Locks, from a message's size to `maxHold`.
- [Channels API reference](../../reference/bun/channels.md) and
  [Locks API reference](../../reference/bun/locks.md): every call of both.
