# Logs

A log of the SQL engine keeps values in order under a key and numbers them 1,
2, 3 and so on. A reader gives the number of the last entry it has, gets
everything after it, and then gets each new entry when it is committed. Use it
for the steps of an AI answer, a chat, an activity feed or the edits of a
document.

```ts
interface Step {
	kind: 'text' | 'tool'
	text: string
}

const steps = db.log<Step>('steps', { keep: '30d' })

const { seq } = await steps.append(answerId, { kind: 'text', text: 'Looking at the plan' }) // 1

for await (const step of steps.tail(answerId, { after: 0 })) {
	if (!step.reset) send(step.seq, step.value) // entry 1, then each new one
}
```

```python
@dataclass
class Step:
    kind: str
    text: str


steps = db.log("steps", Step, keep="30d")

seq = await steps.append(answer_id, Step("text", "Looking at the plan"))  # 1

async for step in steps.tail(answer_id, after=0):
    if isinstance(step, tinystore.LogEntry):
        await send(step.seq, step.value)  # entry 1, then each new one
```

```go
type Step struct {
	Kind string `json:"kind"`
	Text string `json:"text"`
}

steps := sqldb.OpenLog[Step](db, "steps", sqldb.LogOptions{Keep: 30 * 24 * time.Hour})

seq, err := steps.Append(ctx, answerID, Step{"text", "Looking at the plan"}) // 1

for step, err := range steps.Tail(ctx, answerID, 0) {
	if err != nil {
		return err
	}
	if step.Reset == nil {
		send(step.Seq, step.Value) // entry 1, then each new one
	}
}
```

```rust
let steps = db.log::<Step>("steps").keep(Duration::from_secs(30 * 86_400)).open()?;

let seq = steps.append(answer_id, &Step { kind: "text".into(), text: "Looking at the plan".into() })?; // 1

for step in steps.tail(answer_id, 0)? {
    if let Tailed::Entry(step) = step? {
        send(step.seq, &step.value); // entry 1, then each new one
    }
}
```

The log lives in the database's file. It needs no migration, because TinyStore
creates its own tables for it. A value is stored as JSON, and bytes are stored
as they are.

## Resume where a browser stopped

The `tail` loop never ends by itself. It waits for the next entry until you
leave the loop or the store closes. No entry is missing between the stored
ones and the live ones, and none comes twice.

A browser's `EventSource` sends the id of the last event that it received when
it reconnects. If you use the entry's number as the event's id, that header is
all the state that you need:

```ts
app.get('/answers/:id/steps', async (request, response) => {
	const after = Number(request.headers['last-event-id'] ?? 0)
	for await (const step of steps.tail(request.params.id, { after })) {
		if (step.reset) response.write('event: reload\ndata:\n\n')
		else response.write(`id: ${step.seq}\ndata: ${JSON.stringify(step.value)}\n\n`)
	}
})
```

Each key has its own numbers, and they never have a hole. A reader that sees 3
and then 5 knows that it lost an entry, and that the missing one doesn't belong
to another key.

A reader that is slower than the writers doesn't fill the server's memory. The
store remembers only the reader's place, and reads the next page from the file
when the reader asks for it. If the connection to a remote store is lost, the
loop continues from its place on a new connection.

## Append with your rows

Inside a transaction, the entry is saved with the rows, or neither is saved:

```ts
await db.tx(async tx => {
	await tx.exec`update tasks set status = 'done' where id = ${taskId}`
	await tx.with(activity).append(boardId, { task: taskId, did: 'finished', by: userId })
})
```

```python
async def finish(tx: tinystore.SqlTx) -> None:
    await tx.exec("update tasks set status = 'done' where id = ?", task_id)
    await tx.with_(activity).append(board_id, Did(task_id, "finished", user_id))


await db.tx(finish)
```

```go
err := db.Tx(ctx, func(tx *sqldb.Tx) error {
	if _, err := tx.Exec(ctx, `update tasks set status = 'done' where id = ?`, taskID); err != nil {
		return err
	}
	_, err := activity.In(tx).Append(ctx, boardID, Did{taskID, "finished", userID})
	return err
})
```

```rust
db.tx(|tx| -> tinystore::Result<()> {
    tx.exec(sql!("update tasks set status = 'done' where id = ?", task_id))?;
    tx.with(&activity).append(board_id, &Did { task: task_id, did: "finished", by: user_id })?;
    Ok(())
})?;
```

An append outside a transaction shares its commit with other writes that run
at the same time, so many appends at once are much faster than a transaction
each.

## Append only if nobody was first

When the order of entries matters, pass the number of the newest entry that
you saw. The append fails with a conflict if somebody added an entry since:

```ts
await moves.append(gameId, move, { ifSeq: 41 }) // { seq: 42 }, or ConflictError
```

```python
await moves.append(game_id, move, if_seq=41)  # 42, or ConflictError
```

```go
seq, err := moves.AppendIfSeq(ctx, gameID, move, 41) // 42, or tinystore.ErrConflict
```

```rust
moves.append_if_seq(game_id, &move_, 41)?; // 42, or ErrorKind::Conflict
```

Use `0` for a key that must not have an entry yet.

## Read a page

`list` returns entries without waiting for new ones:

```ts
const page = await steps.list(answerId, { after: 0, limit: 50 })
// { items: [{ seq, value, at }, …], next: 50, newest: 212 }
```

```python
page = await steps.list(answer_id, after=0, limit=50)  # page.items, page.next, page.newest
```

```go
page, err := steps.List(ctx, answerID, sqldb.PageAfter{After: 0, Limit: 50}) // page.Items, page.Next, page.Newest
```

```rust
let page = steps.list(answer_id, 50, 0)?; // page.items, page.next, page.newest
```

To read the next page, pass `next` as `after`. It is empty when the page
contains the newest entry. To show a page and then follow the log, call `tail`
with the number of the last entry that you have.

## Compact a long log

The edits of a document grow without end, but a new reader only needs the
result. `compact` replaces the entries of a key with a state that your function
makes from them:

```ts
await edits.compact(pageId, (state, entries) => merge(state, entries))
```

```python
await edits.compact(page_id, lambda state, entries: merge(state, entries))
```

```go
_, err := edits.Compact(ctx, pageID, func(state *Edit, entries []sqldb.LogEntry[Edit]) (Edit, error) {
	return merge(state, entries)
})
```

```rust
edits.compact(page_id, |state, entries| merge(state, entries))?;
```

Your function gets the state from the last time, which is empty at first, and
the entries after it. A long log arrives in several calls, and each call gets
the state that the call before it returned. The function may be async, and no
write waits for it.

- The state is saved and the entries are removed in one commit. If your
  function fails, nothing changes.
- An entry that is appended while your function runs stays in the log.
- If somebody else compacted the same key meanwhile, `compact` fails with a
  conflict and changes nothing. The other state is already there, so you can
  ignore the error.

The state has the type of an entry, because a state is what the entries add up
to. The numbers continue after it.

## Delete a key

When a page is deleted, or a person asks you to delete what you know about
them, delete the key's entries together with the row:

```ts
await db.tx(async tx => {
	await tx.exec`delete from pages where id = ${pageId}`
	await tx.with(edits).delete(pageId) // true, or false if there was nothing to delete
})
```

```python
async def remove(tx: tinystore.SqlTx) -> None:
    await tx.exec("delete from pages where id = ?", page_id)
    await tx.with_(edits).delete(page_id)  # True, or False if there was nothing to delete


await db.tx(remove)
```

```go
err := db.Tx(ctx, func(tx *sqldb.Tx) error {
	if _, err := tx.Exec(ctx, "delete from pages where id = ?", pageID); err != nil {
		return err
	}
	_, err := edits.In(tx).Delete(ctx, pageID) // true, or false if there was nothing to delete
	return err
})
```

```rust
db.tx(|tx| -> tinystore::Result<()> {
    tx.exec(sql!("delete from pages where id = ?", page_id))?;
    tx.with(&edits).delete(page_id)?; // true, or false if there was nothing to delete
    Ok(())
})?;
```

Outside a transaction, call `edits.delete(pageId)`. All entries of the key and
its state are deleted in one commit.

Every reader of the key gets a reset without a state, even a reader that
already has the newest entry. The delete uses the key's next number for this
reset. If the newest entry was 41, the reset has the number 42, and the next
entry that you append is 43. An append with `ifSeq: 41` fails with a conflict,
so a late edit can't bring a deleted page back.

Two things stay in the log: the key itself and its last number. Without them, a
reader could get the same number for two different entries. If the key is
personal data, such as an email address, use an id as the key instead.

> [!WARNING]
> SQLite doesn't overwrite deleted bytes. It marks their space as free, and the
> old bytes can stay in the database's file until something else is written
> there. Backups that you made before the delete also still contain the
> entries.

## When entries are gone

A reader can ask for entries that were compacted or deleted, or that `keep`
dropped. It then gets a reset first, and the entries that still exist after it:

```ts
for await (const edit of edits.tail(pageId, { after: 12 })) {
	if (edit.reset) begin(edit.state) // everything up to edit.seq, or undefined if keep dropped it
	else apply(edit.value)
}
```

```python
async for edit in edits.tail(page_id, after=12):
    if isinstance(edit, tinystore.LogReset):
        begin(edit.state)  # everything up to edit.seq, or None if keep dropped it
    else:
        apply(edit.value)
```

```go
for edit, err := range edits.Tail(ctx, pageID, 12) {
	if err != nil {
		return err
	}
	if edit.Reset != nil {
		begin(edit.Reset.State) // everything up to edit.Reset.Seq, or nil if Keep dropped it
		continue
	}
	apply(edit.Value)
}
```

```rust
for edit in edits.tail(page_id, 12)? {
    match edit? {
        Tailed::Reset(reset) => begin(reset.state), // everything up to reset.seq, or None
        Tailed::Entry(edit) => apply(edit.value),
    }
}
```

A new reader of a compacted log starts the same way, with the state. A page
from `list` contains the reset in its `reset` field. A reader also gets a reset
if its number is higher than the newest entry, for example after you restored
an older backup.

`keep` belongs to the log, and it is saved in the file. If you open the log
without `keep`, its current setting stays. A log with `keep` can't be
compacted, because its state would have to be dropped with the entries that it
was made from.

## Limits and defaults

| What                          | Limit or default                                         |
|-------------------------------|----------------------------------------------------------|
| an entry                      | 1 MiB (`log entry bytes`), and a larger one fails        |
| `keep`                        | forever, and entries are removed within about a minute   |
| a page of `list`              | 100 entries, 1,000 at most, and 1 MiB past the first one |
| what a `tail` holds           | its place, and one page while you read it                |
| entries per call of `compact` | 1,000, and 1 MiB past the first one                      |
| an entry of another process   | reaches a `tail` within a second                         |
| a key whose entries are gone  | keeps its name and its last number                       |

`dropLog(name)` removes a log and all its entries. Keep a larger value, such as
an image, in [files](../blobs/README.md) and append its path.

## See also

- [Changes of a table](changes.md), for a log that the table's own writes fill.
- [Live queries](live.md), for what changed in the answer of a query.
- [Channels](../channels/README.md), for messages that nobody needs to read
  later.
- [Transactions and writes](writes.md).
