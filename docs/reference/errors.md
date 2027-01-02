# Errors and their fixes

Every mistake that an error of TinyStore names, with what to write instead in
each language. An error has a `reason`, such as `tx/bypassed`, when your code
can act on it, and a `fix` that says how. Look up the reason here to read why
it happens.

```ts
try {
	await db.tx(async tx => {
		await db.exec`delete from carts` // db, not tx
	})
} catch (err) {
	if (err instanceof TinystoreError) console.log(err.reason, err.fix)
	// tx/bypassed Make the call through the transaction: `tx.exec`, …
}
```

```python
async def empty(tx: tinystore.SqlTx) -> None:
    await db.exec("delete from carts")  # db, not tx


try:
    await db.tx(empty)
except tinystore.TinystoreError as err:
    print(err.reason, err.fix)
    # tx/bypassed Make the call through the transaction: `tx.exec`, …
```

```go
carts, err := kv.OpenBucket[Cart](store, "carts") // the store's, not db's

err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	_, err := carts.In(tx).Delete(ctx, "42")
	return err
})
var failed *tinystore.Error
if errors.As(err, &failed) {
	fmt.Println(failed.Reason, failed.Fix)
	// tx/other-file Open the handle from the transaction's own database, …
}
```

```rust
if let Err(error) = db.tx(|_| db.exec(sql!("delete from carts"))) {
    println!("{:?} {:?}", error.reason(), error.fix());
    // Some("tx/bypassed") Some("Make the call through the transaction: `tx.exec`, …")
}
```

An error without a reason has neither: its [kind and its
message](../handbook/inside/time-and-errors.md) say all there is. A reason
keeps its name from release to release, and its fix is a fixed text. It never
contains a key, a row or a value of your store.

| Where        | What prints the fix                                                                            |
|--------------|------------------------------------------------------------------------------------------------|
| Bun and Node | an uncaught error, `console.log(err)` and `String(err)`                                        |
| Python       | a traceback, as the exception's notes; `str(err)` is the message alone                         |
| Go           | `err.Error()`, on the same line                                                                |
| Rust         | `{err:#}`, `{err:?}`, `unwrap` and an error returned from `main`; `{err}` is the message alone |
| `tinystore`  | a command's error and an MCP tool's answer                                                     |

## Mistakes

<!-- written from protocol/errors.catalogue by `just protocol`: reasons -->

### `store/in-use`

`in use`: another process holds the store's directory, which one process owns at a time.

- **TypeScript**: Open the directory without `embedded` in every process that uses it, `await open(dir)`, and they share one server.
- **Python**: Open the directory without `embedded` in every process that uses it, `await tinystore.open(dir)`, and they share one server.
- **Go**: Open the directory without `tinystore.Embedded()` in every process that uses it, `tinystore.Open(ctx, dir)`, and they share one server.
- **Rust**: Close the program that holds the directory, a server with `tinystore stop <dir>`; when it is an old process about to end, wait for it with `Options { wait: Some(Duration::from_secs(5)), ..Options::default() }`.
- **Command line**: Use the store through the program that holds it, or stop a server with `tinystore stop <dir>` and run this again.

See [One directory, many engines](../handbook/start/directory.md#four-ways-to-open-a-store).

### `store/opened-otherwise`

`invalid`: this store is open already, with other options than this open asks for.

- **TypeScript**: Open the store once, in a module of its own, and import it where it is used; two opens of one directory give the same options.
- **Python**: Open the store once and pass it to what uses it; two opens of one directory give the same options.
- **Go**: Open the store once and pass it to what uses it; two opens of one directory give the same options.
- **Rust**: Open the store once and pass its clone to what uses it; two opens of one database give the same options.

See [One directory, many engines](../handbook/start/directory.md#four-ways-to-open-a-store).

### `store/closed`

`closed`: a handle was used after its store closed.

- **TypeScript**: Keep the store open as long as the program runs, and call `await store.close()` last, after every call is awaited.
- **Python**: Keep the work inside `async with await tinystore.open(dir) as store:`, whose end closes the store.
- **Go**: Keep the store open as long as the program runs, and `defer store.Close()` where it is opened, not where it is used.
- **Rust**: Keep the `Store` alive as long as its handles are used: a handle does not keep it open.

See [One directory, many engines](../handbook/start/directory.md#close-the-store).

### `store/older-server`

`unimplemented`: the server that answers is older than this program's TinyStore and has no such call.

Run the server with the same version as the program's package, or a newer one.

From the command line: Upgrade the server to this version of `tinystore`.

See [Rolling deploys](../handbook/production/rolling-deploys.md#when-the-two-copies-differ).

### `store/read-only`

`permission`: the connection's token only reads, and the call writes or makes a name the store does not hold.

- **TypeScript**: Connect with a token that writes, `connect(url, { token })`, or make the name in the program that owns the store.
- **Python**: Connect with a token that writes, `tinystore.connect(url, token=token)`, or make the name in the program that owns the store.
- **Go**: Connect with a token that writes, `tinystore.Connect(ctx, url, token)`, or make the name in the program that owns the store.
- **Rust**: Write in the program that holds the store: this connection was given a token that reads.
- **Command line**: Ask the store's owner for a token that writes: the one given here only reads.

See [The server](../handbook/nodes/server.md#connect).

### `store/outcome-unknown`

`outcome unknown`: the connection or the disk failed after the write was sent, so it may or may not be saved.

- **TypeScript**: Read what the call writes, and write again only when it is not there; give a write that must not run twice a key of its own in `store.once(name).run(key, fn)`.
- **Python**: Read what the call writes, and write again only when it is not there; give a write that must not run twice a key of its own in `store.once(name).run(key, fn)`.
- **Go**: Read what the call writes, and write again only when it is not there; give a write that must not run twice a key of its own with `kv.OpenOnce`.
- **Rust**: Read what the call writes, and write again only when it is not there; give a write that must not run twice a key of its own with `store.once(name)`.
- **Command line**: Read what the command writes before running it again.

See [Time and errors](../handbook/inside/time-and-errors.md#one-set-of-errors).

### `sync/inside-loop`

`invalid`: a call of `tinystore.sync` was made inside a running event loop, which it would block. Only in Python.

- **Python**: In async code, `import tinystore` and await its calls: `await settings.get(key)`; `tinystore.sync` is for code without a loop.

See [Python without asyncio](../handbook/start/python-sync.md).

### `store/encryption-key`

`invalid`: a value was sealed with an encryption key this store was not given.

- **TypeScript**: Give the store the key that sealed it beside the newest one: `open(dir, { encryptionKeyFile, olderEncryptionKeys: [oldKeyFile] })`.
- **Python**: Give the store the key that sealed it beside the newest one: `tinystore.open(dir, encryption_key_file=new, older_encryption_keys=[old])`.
- **Go**: Give the store the key that sealed it beside the newest one: `tinystore.OlderEncryptionKeys(oldKeyFile)`.
- **Rust**: Give the store the key that sealed it beside the newest one: `Options { older_encryption_keys: vec![old_key_file], .. }`.

See [Encrypted buckets](../guides/kv/encrypted.md#older-keys).

### `option/unknown`

`invalid`: the call was given an option it does not have, which would have changed nothing. Only in TypeScript, Python.

- **TypeScript**: Spell the option as the message offers it, or leave it out: the call's options are those its type declares.
- **Python**: Spell the option as the message offers it, or leave it out: the call takes those its signature names.

See [API reference](api.md).

### `option/duration`

`invalid`: a span of time was given without its unit, or in a unit that is none. Only in TypeScript, Python, Go.

- **TypeScript**: Write the span as text with its unit: `'30d'`, `'1h30m'`, `'15m'`, `'1s'` or `'250ms'`.
- **Python**: Write the span as text with its unit, `"30d"`, `"1h30m"` or `"250ms"`, or as a `timedelta`.
- **Go**: Write the span as text with its unit: `"30d"`, `"1h30m"`, `"15m"`, `"1s"` or `"250ms"`.

See [Expiry](../guides/kv/expiry.md#the-three-kinds-of-term).

### `name/invalid`

`invalid`: a name of a bucket, queue, stream, database, index or config is not one the store takes.

- **TypeScript**: Name it with lowercase letters, digits, `_` and `-`, 64 at most, and put what varies, as a user's id, in the key: `store.bucket('drafts').under(userId)`.
- **Python**: Name it with lowercase letters, digits, `_` and `-`, 64 at most, and put what varies, as a user's id, in the key: `store.bucket("drafts").under(user_id)`.
- **Go**: Name it with lowercase letters, digits, `_` and `-`, 64 at most, and put what varies, as a user's id, in the key: `drafts.Under(userID)`.
- **Rust**: Name it with lowercase letters, digits, `_` and `-`, 64 at most, and put what varies, as a user's id, in the key: `drafts.under(&user_id)`.
- **Command line**: Name it with lowercase letters, digits, `_` and `-`, 64 at most.

See [Limits and defaults](../handbook/production/limits.md#the-store).

### `name/gone`

`invalid`: the name was in an earlier release and has left the public surface. Only in TypeScript, Python.

- **TypeScript**: Write the name that replaced it, which the release's page lists under Changed names.
- **Python**: Write the name that replaced it, which the release's page lists under Changed names.

See [Releases](../releases/README.md).

### `page/wrong-cursor`

`invalid`: a cursor is not the next of a page of this query.

Pass the `next` of the page before, unchanged, to the same query, and begin without one when the query changes.

From the command line: Pass the cursor the page before ended with, and begin without one when the filter changes.

See [Tables and queries](../guides/sql/tables.md#pages).

### `tx/bypassed`

`invalid`: a call was made beside the transaction from inside its function, where it would wait for the writer the transaction holds, or miss what it wrote.

- **TypeScript**: Make the call through the transaction: `tx.exec`, `tx.all` or `tx.table` for its rows, `tx.with(queue).add(…)` for a handle.
- **Python**: Make the call through the transaction: `tx.exec`, `tx.all` or `tx.table` for its rows, `tx.with_(queue).add(…)` for a handle.
- **Go**: Make the call through the transaction: `tx.Exec(ctx, …)` for its rows, `queue.In(tx).Add(ctx, …)` for a handle.
- **Rust**: Make the call through the transaction: `tx.exec`, `tx.all` or `tx.table` for its rows, `tx.with(&queue).add(…)` for a handle.

See [Buckets and queues in a database](../guides/sql/buckets-and-queues.md#what-joins-a-transaction).

### `tx/unawaited`

`invalid`: the transaction's function ended while a call it made was not awaited, so nothing of the transaction was committed. Only in TypeScript, Python.

- **TypeScript**: Write `await` before each call of the transaction, or `await Promise.all([…])` around several, before its function returns.
- **Python**: Write `await` before each call of the transaction, or `await asyncio.gather(…)` around several, before its function returns; in `tinystore.sync`, wait for each thread's future, `future.result()`.

See [Writes and transactions](../guides/sql/writes.md#a-transaction).

### `tx/streams-inside`

`invalid`: a file's bytes were streamed inside a transaction, which takes a put's bytes whole. Only in TypeScript, Python.

- **TypeScript**: Put the bytes whole, `await tx.with(files).put(path, bytes)`, and read or stream them after the commit.
- **Python**: Put the bytes whole, `await tx.with_(files).put(path, data)`, and read or stream them after the commit.

See [Buckets and queues in a database](../guides/sql/buckets-and-queues.md#what-joins-a-transaction).

### `tx/new-handle`

`invalid`: a handle was made inside the transaction's function, and its first open would wait for the writer the transaction holds. Only in TypeScript, Python, Go.

- **TypeScript**: Make the handle before the transaction, `const sends = db.queue('sends')`, and take it in with `tx.with(sends)`.
- **Python**: Make the handle before the transaction, `sends = db.queue("sends")`, and take it in with `tx.with_(sends)`.
- **Go**: Open the handle before the transaction, `sends, err := jobs.OpenQueue[Mail](db, "sends")`, and take it in with `sends.In(tx)`.

See [Buckets and queues in a database](../guides/sql/buckets-and-queues.md#what-joins-a-transaction).

### `tx/other-file`

`invalid`: the handle is kept in another file than the transaction's or the batch's, and no write is atomic across two files.

- **TypeScript**: Take a handle in where it is kept: `db.bucket(…)`, `db.queue(…)` and `db.files(…)` in that database's own `db.tx`, `store.bucket(…)` in `store.tx`.
- **Python**: Take a handle in where it is kept: `db.bucket(…)`, `db.queue(…)` and `db.files(…)` in that database's own `db.tx`, `store.bucket(…)` in `store.tx`.
- **Go**: Take a handle in where it is kept: one opened from a database, `kv.OpenBucket[T](db, …)`, in that database's own `db.Tx`, one opened from the store in `store.Tx`.
- **Rust**: Take a handle in where it is kept: `db.bucket(…)`, `db.queue(…)` and `db.files(…)` in that database's own `db.tx`, `store.bucket(…)` in `store.tx`.

See [Buckets and queues in a database](../guides/sql/buckets-and-queues.md#why-not-two-files).

### `tx/ended`

`invalid`: the transaction was used after its function returned, when it had committed or rolled back. Only in TypeScript, Python, Go.

- **TypeScript**: Make every call of `tx` inside the function given to `db.tx`, awaited before it returns, and return from it what the rest needs.
- **Python**: Make every call of `tx` inside the function given to `db.tx`, awaited before it returns, and return from it what the rest needs.
- **Go**: Make every call of `tx` inside the function given to `db.Tx`, before it returns, and keep no `tx` past it.

See [Writes and transactions](../guides/sql/writes.md#a-transaction).

### `tx/deadlock`

`unavailable`: two transactions each wait for the database the other one writes.

Run this transaction again from its start, and take the databases in the same order in every transaction that holds two.

See [Writes and transactions](../guides/sql/writes.md#a-transaction).

### `tx/slow-call`

`invalid`: a call that waits for something outside the database was made in a transaction, which would hold the writer meanwhile.

Make the call before the transaction, and write what it gave inside it.

See [Writes and transactions](../guides/sql/writes.md#a-transaction).

### `sql/migration-name`

`invalid`: a migration's name is not its number and what it does.

- **TypeScript**: Name each migration by its number and what it does, as a file or in code: `store.database('app', { migrations: { '0001_notes.sql': 'create table …' } })`.
- **Python**: Name each migration by its number and what it does, as a file or in code: `store.database("app", migrations={"0001_notes.sql": "create table …"})`.
- **Go**: Name each migration by its number and what it does, as a file or in code: `sqldb.MigrationFiles(map[string]string{"0001_notes.sql": "create table …"})`.
- **Rust**: Name each migration by its number and what it does, as a file or in code: `store.database("app").migrations([("0001_notes.sql", "create table …")]).open()`.
- **Command line**: Name the migration's file by its number and what it does: `0001_notes.sql`.

See [Migrations](../guides/sql/migrations.md#a-migration-file).

### `sql/edited-migration`

`invalid`: a migration's file changed after the database applied it.

Put the migration's text back as it was, and write the change as the next one, `0008_what_it_does.sql`.

See [Migrations](../guides/sql/migrations.md#change-a-schema).

### `sql/moved-migration`

`invalid`: a migration the database applied was renamed, or another was put before it.

Give the applied migration its old name and number back, and number the new one after the last.

See [Migrations](../guides/sql/migrations.md#change-a-schema).

### `sql/newer-database`

`invalid`: the database applied a migration this program does not have: a newer version of the program migrated it.

Run the version of the program that has the migration, or add the migration's file to this one.

From the command line: Give the migrations of the newest version of the program that opened this database.

See [Migrations](../guides/sql/migrations.md#several-programs-one-database).

### `sql/edited-draft`

`invalid`: a draft of a migration changed after the database applied it.

Save the rows written since the draft was applied, which are lost, then stop the program and run the command the message names, which applies the draft again.

From the command line: Save the rows written since the draft was applied, which are lost, then run the command the message names, which applies the draft again.

See [Migrations](../guides/sql/migrations.md#a-migration-still-being-written).

### `sql/missing-table`

`invalid`: the statement names a table or a view the database does not have.

- **TypeScript**: Correct the table's name, or create it in a migration and open the database with them: `store.database('app', { migrations })`.
- **Python**: Correct the table's name, or create it in a migration and open the database with them: `store.database("app", migrations=…)`.
- **Go**: Correct the table's name, or create it in a migration and open the database with them: `sqldb.Migrations(os.DirFS("migrations"))`.
- **Rust**: Correct the table's name, or create it in a migration and open the database with them: `store.database("app").migrations("migrations").open()`.
- **Command line**: List the tables with `tinystore schema <dir> <database>` and correct the name.

See [Migrations](../guides/sql/migrations.md#a-migration-file).

### `sql/missing-column`

`invalid`: the statement names a column none of its tables has.

Correct the column's name, or add the column in a new migration; text is quoted with `'`, since `"` names a column.

From the command line: List the columns with `tinystore schema <dir> <database>` and correct the name.

See [Migrations](../guides/sql/migrations.md#change-a-schema).

### `sql/placeholders`

`invalid`: a statement has more or fewer placeholders than it was given values.

- **TypeScript**: Write each value where it belongs, `` db.all`select … where id = ${id}` ``, and the template counts them.
- **Python**: Give one value after the statement for each `?` in it: `db.all("select … where id = ?", id)`.
- **Go**: Give one value after the statement for each `?` in it: `db.Exec(ctx, "update … where id = ?", id)`.
- **Rust**: Give one value after the statement for each `?` in it: `sql!("select … where id = ?", id)`.

See [Writes and transactions](../guides/sql/writes.md#values).

### `sql/shared-connection`

`invalid`: a statement would begin or end a transaction, attach a file, set a pragma or make a temporary table on a connection other calls share.

- **TypeScript**: Run writes that belong together in `db.tx(async tx => …)`, and read several databases with `store.reader([…])`.
- **Python**: Run writes that belong together in `await db.tx(fn)`, and read several databases with `store.reader([…])`.
- **Go**: Run writes that belong together in `db.Tx(ctx, func(tx *sqldb.Tx) error { … })`, and read several databases with a reader of them.
- **Rust**: Run writes that belong together in `db.tx(|tx| …)`, and read several databases with `store.reader([…])`.
- **Command line**: Give the statement alone: a write commits by itself.

See [Writes and transactions](../guides/sql/writes.md#a-transaction).

### `sql/no-condition`

`invalid`: an update or a delete of a table's rows names no condition, which would write every row.

- **TypeScript**: Say which rows with `.where({ … })` before the write.
- **Python**: Say which rows with `.where(…)` before the write.
- **Go**: Say which rows with `.Where(…)` before the write.
- **Rust**: Say which rows with `.filter(…)` before the write.

See [Tables and queries](../guides/sql/tables.md#update-and-delete).

### `sql/no-viewer`

`invalid`: a table whose rule says who sees which rows was read without saying who asks.

- **TypeScript**: Say who asks: `pages.for(viewer)`, in a join too.
- **Python**: Say who asks: `pages.for_(viewer)`, in a join too.
- **Go**: Say who asks: `pages.For(viewer)`, in a join too.
- **Rust**: Say who asks: `pages.for_viewer(&viewer)`, in a join too.

See [Rows that somebody may see](../guides/sql/visible.md#write-the-rule).

### `sql/write-in-read`

`invalid`: a statement that writes was given where only a read may run.

- **TypeScript**: Write with `db.exec`, `db.batch` or `db.tx`, and give this call a `select`.
- **Python**: Write with `db.exec`, `db.batch` or `db.tx`, and give this call a `select`.
- **Go**: Write with `db.Exec`, `db.Batch` or `db.Tx`, and give this call a `select`.
- **Rust**: Write with `db.exec`, `db.batch` or `db.tx`, and give this call a `select`.
- **Command line**: Give a `select` here, or allow writes with `--write`.

See [One read over several databases](../guides/sql/several-databases.md#what-it-doesnt-do).

### `sql/no-row-key`

`invalid`: a live query's changes tell its rows apart by a key, and none was given, or the answer does not hold it once a row.

- **TypeScript**: Name the column that tells the answer's rows apart, and select it: `tree.changes({ key: 'id' })`.
- **Python**: Name the column that tells the answer's rows apart, and select it: `tree.changes(key="id")`.
- **Go**: Name the column that tells the answer's rows apart, and select it: `tree.Changes(ctx, sqldb.Key("id"))`.
- **Rust**: Name the column that tells the answer's rows apart, and select it: `tree.changes().key(["id"]).open()`.

See [Live queries](../guides/sql/live.md#the-key-of-a-row).

### `sql/stale-answer`

`conflict`: the answer a transaction expected is another by now, and nothing was written.

- **TypeScript**: Read the query again with `read()`, decide on the rows it gives now, and run the transaction with the new `tag`.
- **Python**: Read the query again with `read()`, decide on the rows it gives now, and run the transaction with the new `tag`.
- **Go**: Read the query again with `Read`, decide on the rows it gives now, and run the transaction with the new `Tag`.
- **Rust**: Read the query again with `read()`, decide on the rows it gives now, and run the transaction with the new `tag`.

See [Live queries](../guides/sql/live.md#write-only-if-nothing-changed).

### `sql/stale-diff`

`conflict`: what a mirror would change is another by now than the difference that was shown, and nothing was written.

Ask for the difference again, show that one, and replace with its tag.

See [Mirrors](../guides/sql/mirror.md#show-the-difference-first).

### `sql/append-raced`

`conflict`: somebody appended to the log's key first, and nothing was written.

- **TypeScript**: Read what came since, `log.list(key, { after: seq })`, make the entry again on top of it, and append it with the newest `ifSeq`.
- **Python**: Read what came since, `log.list(key, after=seq)`, make the entry again on top of it, and append it with the newest `if_seq`.
- **Go**: Read what came since with `List`, make the entry again on top of it, and append it with `AppendIfSeq` and the newest number.
- **Rust**: Read what came since with `list`, make the entry again on top of it, and append it with `append_if_seq` and the newest number.

See [Logs](../guides/sql/logs.md#append-only-if-nobody-was-first).

### `sql/compact-with-keep`

`invalid`: a log that drops its entries after `keep` was compacted, whose state would be dropped with them.

Use one of the two: leave `compact` out, and `keep` removes what is old, or keep the key's state in a log without `keep`.

See [Logs](../guides/sql/logs.md#when-entries-are-gone).

### `sql/undo-expired`

`not found`: the undo is not kept any more: its time ran out, or the database never had it.

- **TypeScript**: Say that it can no longer be taken back; to keep an undo longer, give `tx.undoable('1d')` a longer time.
- **Python**: Say that it can no longer be taken back; to keep an undo longer, give `tx.undoable("1d")` a longer time.
- **Go**: Say that it can no longer be taken back; to keep an undo longer, give `tx.Undoable` a longer time.
- **Rust**: Say that it can no longer be taken back; to keep an undo longer, give `tx.undoable` a longer time.

See [Undo and preview](../guides/sql/undo.md#limits-and-defaults).

### `sql/not-additive`

`invalid`: a migration is marked `-- additive`, and the program before it could not go on beside what it did.

Take the line `-- additive` off the migration, and deploy the program with it, so that no older one opens the database after.

See [Migrations](../guides/sql/migrations.md#a-migration-the-version-before-can-live-with).

### `sql/way-back-on-node`

`invalid`: a draft, a copy from before a migration or a way back was asked of a database a node keeps, whose copies could not follow it back.

Leave drafts and the copies before migrations out on a node, and go back with a new migration that undoes the last one.

From the command line: Go back with a new migration that undoes the last one: a node's database is never written back.

See [Migrations](../guides/sql/migrations.md#go-back-after-a-deploy).

### `locks/nested-hold`

`invalid`: a key was held again inside its own hold, which would wait for itself.

Hold the key once, at the outermost call, and pass what its function needs to the calls inside.

See [Holding and waiting](../guides/locks/holding.md#where-hold-may-not-be-called).

### `once/nested-run`

`invalid`: a key was run again inside its own run, which would wait for itself.

Run the key once, at the outermost call, and give work inside it a key of its own.

See [Once](../guides/kv/once.md#what-run-does).

### `once/other-input`

`conflict`: the key was run with another input, and its answer is of that one.

Give each request a key of its own, and send a request again under its key only with the same input.

See [Once](../guides/kv/once.md#refuse-a-different-request-under-the-same-key).

### `jobs/caught-wait`

`cancelled`: the run ends here, and its job starts again when the answer it waits for comes.

- **TypeScript**: Let the error through: in a `catch` for everything, write `if (err instanceof WaitingError) throw err` first.
- **Python**: Let the error through: write no `except BaseException` around `run.wait_for`, or raise it again.
- **Go**: Return the error from the handler, as it is or wrapped with `%w`.
- **Rust**: Return the error from the handler, with `?`.

See [Wait for a person](../guides/jobs/answers.md#let-the-end-of-the-run-through).

### `time/too-old`

`too old`: a time lies before what the stream or the metric keeps, or behind what it has packed.

Check the time's unit first, since seconds read as milliseconds fall in 1970; history older than `keep` needs a longer `keep` where the name opens.

From the command line: Check the time's unit first: seconds read as milliseconds fall in 1970.

See [Time and errors](../handbook/inside/time-and-errors.md#a-window-for-every-time).

### `time/too-new`

`too new`: a time lies more than ten minutes ahead of the store's clock.

Check the time's unit first, since microseconds read as milliseconds fall far ahead, then the clock of the machine that gave it.

From the command line: Check the time's unit first, then the clock of the machine that gave it.

See [Time and errors](../handbook/inside/time-and-errors.md#a-window-for-every-time).

### `blobs/bucket-host`

`invalid`: the bucket's name cannot stand in the host of the endpoint, which `virtual` addressing puts it in.

- **TypeScript**: Open the set with `addressing: 'path'`, or name a bucket of lower-case letters, digits and dashes at a service reached by its domain name.
- **Python**: Open the set with `addressing="path"`, or name a bucket of lower-case letters, digits and dashes at a service reached by its domain name.
- **Go**: Open the set with `Addressing: blobs.PathAddressing`, or name a bucket of lower-case letters, digits and dashes at a service reached by its domain name.
- **Rust**: Open the set with `.addressing(Addressing::Path)`, or name a bucket of lower-case letters, digits and dashes at a service reached by its domain name.
- **Command line**: Write `addressing = "path"` in the file `--s3` names, or name a bucket of lower-case letters, digits and dashes at a service reached by its domain name.

See [Files in S3](../guides/blobs/s3.md#where-the-bucket-stands-in-an-address).

### `search/unknown-filter`

`invalid`: a search filters by a field the index was not opened with.

- **TypeScript**: Name the field where the index opens, `store.index('products', { fields, filters: ['brand'] })`, and the index reads its documents again for it.
- **Python**: Name the field where the index opens, `store.index("products", Product, fields=…, filters=["brand"])`, and the index reads its documents again for it.
- **Go**: Name the field where the index opens, `search.Filters("brand")`, and the index reads its documents again for it.
- **Rust**: Name the field where the index opens, `.filters(["brand"])`, and the index reads its documents again for it.
- **Command line**: Filter by one of the fields the index was opened with.

See [Filters](../guides/search/filters.md#conditions).

### `config/unknown-setting`

`invalid`: a layer or a call names a setting the declaration does not have.

Spell the setting as the declaration does, or declare it there with its default.

From the command line: List the settings with `tinystore config <dir> <name>` and correct the name.

See [Layers and files](../guides/config/layers.md#the-declaration).

### `config/missing-setting`

`invalid`: a required setting was given by no layer.

Give the setting in the file or the variable the message names, or declare a default for it.

See [Secrets and required settings](../guides/config/secrets.md#required-settings).

<!-- end of what `just protocol` writes -->

## Limits

A call past a bound has a reason too: `limit/` and the bound's name. [Bounds by
name](../handbook/production/limits.md#bounds-by-name) lists the numbers.

<!-- written from protocol/errors.catalogue by `just protocol`: limits -->

### `limit/value-bytes`

`limit`: a bucket's value is 1 MiB at most.

- **TypeScript**: Keep the value as a file, `store.files(name).put(path, bytes)`, and its path in the bucket.
- **Python**: Keep the value as a file, `store.files(name).put(path, data)`, and its path in the bucket.
- **Go**: Keep the value as a file, with `blobs.OpenFiles(store, name)`, and its path in the bucket.
- **Rust**: Keep the value as a file, `store.files(name)`, and its path in the bucket.
- **Command line**: Keep the value as a file with `tinystore files put`, and its path in the bucket.

See [Uploads](../guides/blobs/uploads.md).

### `limit/setting-bytes`

`limit`: a live setting's change is 16 KiB of JSON at most.

Keep the data in a bucket or a table, and its name in the setting.

See [Live settings](../guides/config/live.md#limits-and-defaults).

### `limit/config-bytes`

`limit`: every change a config keeps is 256 KiB of JSON at most together.

Reset the changes no longer needed, and keep data in a bucket or a table rather than in settings.

See [Live settings](../guides/config/live.md#limits-and-defaults).

### `limit/lock-waiters`

`limit`: too many callers wait for one lock or semaphore at once.

Try again after a pause, and hold the key for less, or split it into several keys.

See [Holding and waiting](../guides/locks/holding.md#one-key-one-holder).

### `limit/subscriptions`

`limit`: the store has as many subscriptions as it takes at once.

Subscribe once in a process, close what nobody listens to, and hand each message on inside the program.

See [Subscriptions and missed messages](../guides/channels/subscriptions.md#limits-and-defaults).

### `limit/job-bytes`

`limit`: a job's payload, its result or a step's answer is 1 MiB of JSON at most.

Keep the data as a file and give the job the file's path.

See [How a job ended](../guides/jobs/outcomes.md#limits-and-defaults).

### `limit/progress-bytes`

`limit`: a run's progress is 4 KiB of JSON at most.

Report a count or a step in the progress, and give what the job made as its result.

See [Watching a job](../guides/jobs/watching.md#what-a-job-says).

### `limit/mirror-rows`

`limit`: a mirror compares 100,000 rows of a list with its scope at most.

Give the mirror a narrower scope, and replace one scope after another.

See [Mirrors](../guides/sql/mirror.md#limits-and-defaults).

### `limit/log-entry-bytes`

`limit`: an entry of a log is 1 MiB at most.

Keep the data as a file and its path in the entry.

See [Logs](../guides/sql/logs.md#limits-and-defaults).

### `limit/event-bytes`

`limit`: an event is 256 KiB at most, its name, fields and text together.

Keep the large part as a file and its path in the event's fields.

See [Events](../guides/records/events.md#limits).

### `limit/append-bytes`

`limit`: the events of one append are 4 MiB at most together.

Append the events in several lists, each of which is written whole.

From the command line: Append the events in several commands, each of which is written whole.

See [Events](../guides/records/events.md#limits).

### `limit/where-value-bytes`

`limit`: a value a statement gives a `where` is 4 KiB of JSON at most.

Have the statement select a short key the events carry, not the text itself.

See [Reading](../guides/records/reading.md#a-where-kept-to-a-databases-statement).

### `limit/sum-range`

`limit`: an aggregate's exact sum of integers no longer fits its 128 bits.

Aggregate a shorter range, or keep the field in a larger unit.

See [Reading](../guides/records/reading.md#count-top-and-aggregate).

### `limit/ingest-samples`

`limit`: an ingest is 100,000 samples at most.

Ingest the samples in several calls, each of which is written whole.

See [Ingesting](../guides/metrics/ingesting.md#limits).

### `limit/ingest-bytes`

`limit`: an ingest's samples with their labels are 32 MiB at most.

Ingest the samples in several calls, each of which is written whole.

See [Ingesting](../guides/metrics/ingesting.md#limits).

### `limit/replace-samples`

`limit`: a gauge's replace is 10,000 samples at most.

Replace shorter ranges one after another, each of which is replaced whole.

From the command line: Correct shorter ranges one after another, each of which is replaced whole.

See [Ingesting](../guides/metrics/ingesting.md#correcting-a-gauge-after-the-fact).

### `limit/replace-bytes`

`limit`: a gauge's replace is 4 MiB at most with the series' labels.

Replace shorter ranges one after another, each of which is replaced whole.

From the command line: Correct shorter ranges one after another, each of which is replaced whole.

See [Ingesting](../guides/metrics/ingesting.md#correcting-a-gauge-after-the-fact).

### `limit/text-samples`

`limit`: one exporter's text is 100,000 samples at most.

Cut the text between two metrics, and ingest each part.

From the command line: Cut the text between two metrics, or write it as a stream.

See [Ingesting](../guides/metrics/ingesting.md#from-prometheus).

### `limit/text-bytes`

`limit`: one exporter's text is 32 MiB at most.

Cut the text between two metrics, and ingest each part.

From the command line: Cut the text between two metrics, or write it as a stream.

See [Ingesting](../guides/metrics/ingesting.md#from-prometheus).

### `limit/set-many-documents`

`limit`: one call sets 1,000 documents at most.

- **TypeScript**: Cut the list into calls of `limits.setManyDocuments.bound` documents, each of which is written whole.
- **Python**: Cut the list into calls of `bounds.SET_MANY_DOCUMENTS.bound` documents, each of which is written whole.
- **Go**: Cut the list with `slices.Chunk(documents, int(limits.SetManyDocuments.Bound))`, each part of which is written whole.
- **Rust**: Cut the list with `documents.chunks(SET_MANY_DOCUMENTS.bound as usize)`, each part of which is written whole.

See [Limits and defaults](../handbook/production/limits.md#bounds-by-name).

### `limit/set-many-bytes`

`limit`: one call sets 16 MiB of documents at most.

Cut the list into smaller calls, each of which is written whole.

See [Limits and defaults](../handbook/production/limits.md#bounds-by-name).

### `limit/document-bytes`

`limit`: a document is 1 MiB of JSON at most.

Index the document's parts, as its chapters, each under an id of its own.

See [Fields and weights](../guides/search/fields.md#limits).

### `limit/search-hits`

`limit`: a search reaches its first 1,000 hits, offset and limit together.

Narrow the search by its text or a filter rather than page past the first thousand.

See [Fields and weights](../guides/search/fields.md#pages).

### `limit/search-text`

`limit`: a search's text is 1 KiB at most.

Search for the words that matter, the first 32 of which are read.

See [Fields and weights](../guides/search/fields.md#limits).

### `limit/filter-conditions`

`limit`: a search's filter is 8 conditions at most.

Keep one field in the document that says what several conditions ask, and filter by it.

See [Filters](../guides/search/filters.md#limits).

### `limit/filter-values`

`limit`: the lists of a search's filter are 1,000 values at most together.

Filter by a field the documents share, as their group's id, or open the index from a table and give the `where` a statement.

See [Filters](../guides/search/filters.md#the-rows-of-a-statement).

### `limit/filter-text`

`limit`: a text a filter keeps or asks for is 256 bytes at most.

Filter by a short field, as an id or a slug, and search the long text by its words.

See [Filters](../guides/search/filters.md#limits).

### `limit/vector-dimensions`

`limit`: a vector is 4,096 dimensions at most.

Ask the model for shorter vectors, 4,096 dimensions or fewer.

See [Vectors](../guides/search/vectors.md#limits).

### `limit/request-bytes`

`limit`: one request to the store is 64 MiB at most.

Cut the call's list into several calls, or stream a file's bytes with an upload.

From the command line: Cut what the command writes into several commands.

See [Limits and defaults](../handbook/production/limits.md#over-the-wire).

### `limit/answer-bytes`

`limit`: one answer of the store is 64 MiB at most.

- **TypeScript**: Read a page at a time with `limit` and `next`, or the rows one by one with `db.each`.
- **Python**: Read a page at a time with `limit` and `next`, or the rows one by one with `db.each`.
- **Go**: Read a page at a time with a limit and its `Next`, or the rows one by one with `sqldb.Each`.
- **Rust**: Read a page at a time with `limit` and `next`, or the rows one by one with `db.each`.
- **Command line**: Ask for fewer rows with a limit.

See [Limits and defaults](../handbook/production/limits.md#over-the-wire).

### `limit/store-memory`

`limit`: the call alone would hold more than the store's memory.

- **TypeScript**: Read less at once, a page with `limit` and `next`, or open the store with more: `open(dir, { memory: '1GiB' })`.
- **Python**: Read less at once, a page with `limit` and `next`, or open the store with more: `tinystore.open(dir, memory="1GiB")`.
- **Go**: Read less at once, a page with a limit and its `Next`, or open the store with more: `tinystore.Memory(1 << 30)`.
- **Rust**: Read less at once, a page with `limit` and `next`, or open the store with more: `Options { memory: 1 << 30, .. }`.
- **Command line**: Ask for less at once: a shorter range, or a page.

See [Limits and defaults](../handbook/production/limits.md#the-store).

### `limit/store-memory-now`

`limit`: the calls under way hold the store's memory together.

Try again after a pause, and run fewer large reads at once.

From the command line: Try again after a pause.

See [Limits and defaults](../handbook/production/limits.md#the-store).

### `limit/disk-space`

`limit`: the disk has less free than the write needs beside what the store keeps free.

Free room on the store's disk, then write again.

From the command line: Free room on the store's disk, then run this again.

See [Running it](../handbook/production/running-it.md#when-the-disk-fills).

### `limit/counter-range`

`limit`: a counter would leave the range of a 64-bit integer.

Count in a larger unit, so that the sum stays inside 64 bits.

See [Counters](../guides/kv/counters.md#how-counters-behave).

### `limit/waiting-jobs`

`limit`: the queue holds as many waiting jobs as its `maxWaiting` takes.

Add again once its workers have caught up, or run more of them at once; `maxWaiting` is set where the queue opens.

From the command line: Add again once the queue's workers have caught up.

See [Limits and defaults](../handbook/production/limits.md#jobs).

### `limit/transaction-millis`

`limit`: a transaction holds its database's writer for 5 seconds at most.

Do what is slow before the transaction, and write a long list in several transactions or in one batch.

See [Writes and transactions](../guides/sql/writes.md#a-transaction).

### `limit/snapshot-millis`

`limit`: a walk of a statement's rows read one snapshot for 5 seconds.

- **TypeScript**: Walk a table by its key, `table.each()`, or read pages with `list`, and do slow work after the rows are read.
- **Python**: Walk a table by its key, `table.each()`, or read pages with `list`, and do slow work after the rows are read.
- **Go**: Walk a table by its key, `table.Each(ctx)`, or read pages with `List`, and do slow work after the rows are read.
- **Rust**: Walk a table by its key, `table.each()`, or read pages with `list`, and do slow work after the rows are read.

See [Tables and queries](../guides/sql/tables.md#every-row-one-at-a-time).

### `limit/mirror-run-idle-millis`

`limit`: a mirror's run waited five minutes for its next part.

Fetch the source's list first, then begin the run and add its parts one after another.

See [Mirrors](../guides/sql/mirror.md#a-list-in-parts).

### `limit/mirror-runs`

`limit`: one connection holds 64 mirror runs open at once.

Commit or close a run before the next begins.

See [Mirrors](../guides/sql/mirror.md#a-list-in-parts).

### `limit/reader-databases`

`limit`: one reader reads 10 databases at most.

Read the databases in groups of ten, and join the answers in the program.

See [One read over several databases](../guides/sql/several-databases.md#what-it-costs).

### `limit/row-bytes`

`limit`: one row of a walk is larger than a message of its connection.

Select the columns the loop needs, and read a large one by its row's key.

See [Tables and queries](../guides/sql/tables.md#every-row-one-at-a-time).

### `limit/page-events`

`limit`: more events have one and the same time than a page holds.

Read with a larger `limit`, since a page ends between two times.

From the command line: Read with a larger `--limit`, since a page ends between two times.

See [Reading](../guides/records/reading.md#events-with-the-same-time).

### `limit/series-in-a-store`

`limit`: the store holds as many series as its `maxSeries` takes.

Take out the label that has a value for each user or request, since every set of labels is a series.

See [Ingesting](../guides/metrics/ingesting.md#how-many-series).

### `limit/file-bytes`

`limit`: the file is larger than its set takes.

Make the file smaller, or give the set a larger `maxFileSize` where it opens.

From the command line: Make the file smaller: the set's program says how large one may be.

See [Uploads](../guides/blobs/uploads.md#sizes).

### `limit/set-bytes`

`limit`: the set of files is full.

Delete files the set no longer needs, or give it a larger `maxSize` where it opens.

From the command line: Delete files the set no longer needs, or change its ceiling with `tinystore files`.

See [Caching](../guides/blobs/caching.md#a-quota-that-refuses).

### `limit/folder-bytes`

`limit`: a folder of the set is full.

Delete files of that folder, or give the set a larger `maxFolderSize` where it opens.

See [Reservations](../guides/blobs/reservations.md#a-quota-for-each-folder).

### `limit/waiting-builds`

`limit`: as many builds wait for their turn as the set's `maxWaiting` takes.

Answer that the file is not ready and ask again later, or run more builds at once where the set opens.

See [Get or create](../guides/blobs/get-or-create.md#bound-the-builds).

### `limit/link-bytes`

`limit`: one request to a bucket of S3 writes 5 GiB at most.

Upload the file through the store, which sends it in parts.

See [Files in S3](../guides/blobs/s3.md#the-browser-sends-the-file-itself).

### `limit/body-memory`

`limit`: the lists of one request would take more than their share of the store's memory.

Cut the call's list into several calls.

See [Limits and defaults](../handbook/production/limits.md#over-the-wire).

<!-- end of what `just protocol` writes -->

## See also

- [Time and errors](../handbook/inside/time-and-errors.md): the kinds of error
  and what each means.
- [Limits and defaults](../handbook/production/limits.md): every bound.
