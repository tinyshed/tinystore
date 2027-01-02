"""Every reason an error may carry, and its fix.

Written by crates/protocol from protocol/errors.catalogue; `just protocol` writes it again.
"""

# ruff: noqa: E501
# fmt: off
from __future__ import annotations

from typing import Literal, NamedTuple

Reason = Literal[
    "store/in-use",
    "store/opened-otherwise",
    "store/closed",
    "store/older-server",
    "store/read-only",
    "store/outcome-unknown",
    "sync/inside-loop",
    "store/encryption-key",
    "option/unknown",
    "option/duration",
    "name/invalid",
    "name/gone",
    "page/wrong-cursor",
    "tx/bypassed",
    "tx/unawaited",
    "tx/streams-inside",
    "tx/new-handle",
    "tx/other-file",
    "tx/ended",
    "tx/deadlock",
    "tx/slow-call",
    "sql/migration-name",
    "sql/edited-migration",
    "sql/moved-migration",
    "sql/newer-database",
    "sql/edited-draft",
    "sql/missing-table",
    "sql/missing-column",
    "sql/placeholders",
    "sql/shared-connection",
    "sql/no-condition",
    "sql/no-viewer",
    "sql/write-in-read",
    "sql/no-row-key",
    "sql/stale-answer",
    "sql/stale-diff",
    "sql/append-raced",
    "sql/compact-with-keep",
    "sql/undo-expired",
    "sql/not-additive",
    "sql/way-back-on-node",
    "locks/nested-hold",
    "once/nested-run",
    "once/other-input",
    "jobs/caught-wait",
    "time/too-old",
    "time/too-new",
    "blobs/bucket-host",
    "search/unknown-filter",
    "config/unknown-setting",
    "config/missing-setting",
    "limit/value-bytes",
    "limit/setting-bytes",
    "limit/config-bytes",
    "limit/lock-waiters",
    "limit/subscriptions",
    "limit/job-bytes",
    "limit/progress-bytes",
    "limit/mirror-rows",
    "limit/log-entry-bytes",
    "limit/event-bytes",
    "limit/append-bytes",
    "limit/where-value-bytes",
    "limit/sum-range",
    "limit/ingest-samples",
    "limit/ingest-bytes",
    "limit/replace-samples",
    "limit/replace-bytes",
    "limit/text-samples",
    "limit/text-bytes",
    "limit/set-many-documents",
    "limit/set-many-bytes",
    "limit/document-bytes",
    "limit/search-hits",
    "limit/search-text",
    "limit/filter-conditions",
    "limit/filter-values",
    "limit/filter-text",
    "limit/vector-dimensions",
    "limit/request-bytes",
    "limit/answer-bytes",
    "limit/store-memory",
    "limit/store-memory-now",
    "limit/disk-space",
    "limit/counter-range",
    "limit/waiting-jobs",
    "limit/transaction-millis",
    "limit/snapshot-millis",
    "limit/mirror-run-idle-millis",
    "limit/mirror-runs",
    "limit/reader-databases",
    "limit/row-bytes",
    "limit/page-events",
    "limit/series-in-a-store",
    "limit/file-bytes",
    "limit/set-bytes",
    "limit/folder-bytes",
    "limit/waiting-builds",
    "limit/link-bytes",
    "limit/body-memory",
]
"""The name of a mistake a program's author can act on: ``tx/bypassed``."""


class Remedy(NamedTuple):
    """What a reason says of its error: its class, by its code, and what to write instead."""

    code: str
    fix: str


reasons: dict[str, Remedy] = {
    # Another process holds the store's directory, which one process owns at a time.
    "store/in-use": Remedy("in_use", "Open the directory without `embedded` in every process that uses it, `await tinystore.open(dir)`, and they share one server."),
    # This store is open already, with other options than this open asks for.
    "store/opened-otherwise": Remedy("invalid", "Open the store once and pass it to what uses it; two opens of one directory give the same options."),
    # A handle was used after its store closed.
    "store/closed": Remedy("closed", "Keep the work inside `async with await tinystore.open(dir) as store:`, whose end closes the store."),
    # The server that answers is older than this program's TinyStore and has no such call.
    "store/older-server": Remedy("unimplemented", "Run the server with the same version as the program's package, or a newer one."),
    # The connection's token only reads, and the call writes or makes a name the store does not hold.
    "store/read-only": Remedy("permission", "Connect with a token that writes, `tinystore.connect(url, token=token)`, or make the name in the program that owns the store."),
    # The connection or the disk failed after the write was sent, so it may or may not be saved.
    "store/outcome-unknown": Remedy("outcome_unknown", "Read what the call writes, and write again only when it is not there; give a write that must not run twice a key of its own in `store.once(name).run(key, fn)`."),
    # A call of `tinystore.sync` was made inside a running event loop, which it would block.
    "sync/inside-loop": Remedy("invalid", "In async code, `import tinystore` and await its calls: `await settings.get(key)`; `tinystore.sync` is for code without a loop."),
    # A value was sealed with an encryption key this store was not given.
    "store/encryption-key": Remedy("invalid", "Give the store the key that sealed it beside the newest one: `tinystore.open(dir, encryption_key_file=new, older_encryption_keys=[old])`."),
    # The call was given an option it does not have, which would have changed nothing.
    "option/unknown": Remedy("invalid", "Spell the option as the message offers it, or leave it out: the call takes those its signature names."),
    # A span of time was given without its unit, or in a unit that is none.
    "option/duration": Remedy("invalid", 'Write the span as text with its unit, `"30d"`, `"1h30m"` or `"250ms"`, or as a `timedelta`.'),
    # A name of a bucket, queue, stream, database, index or config is not one the store takes.
    "name/invalid": Remedy("invalid", "Name it with lowercase letters, digits, `_` and `-`, 64 at most, and put what varies, as a user's id, in the key: `store.bucket(\"drafts\").under(user_id)`."),
    # The name was in an earlier release and has left the public surface.
    "name/gone": Remedy("invalid", "Write the name that replaced it, which the release's page lists under Changed names."),
    # A cursor is not the next of a page of this query.
    "page/wrong-cursor": Remedy("invalid", "Pass the `next` of the page before, unchanged, to the same query, and begin without one when the query changes."),
    # A call was made beside the transaction from inside its function, where it would wait for the writer the transaction holds, or miss what it wrote.
    "tx/bypassed": Remedy("invalid", "Make the call through the transaction: `tx.exec`, `tx.all` or `tx.table` for its rows, `tx.with_(queue).add(…)` for a handle."),
    # The transaction's function ended while a call it made was not awaited, so nothing of the transaction was committed.
    "tx/unawaited": Remedy("invalid", "Write `await` before each call of the transaction, or `await asyncio.gather(…)` around several, before its function returns; in `tinystore.sync`, wait for each thread's future, `future.result()`."),
    # A file's bytes were streamed inside a transaction, which takes a put's bytes whole.
    "tx/streams-inside": Remedy("invalid", "Put the bytes whole, `await tx.with_(files).put(path, data)`, and read or stream them after the commit."),
    # A handle was made inside the transaction's function, and its first open would wait for the writer the transaction holds.
    "tx/new-handle": Remedy("invalid", 'Make the handle before the transaction, `sends = db.queue("sends")`, and take it in with `tx.with_(sends)`.'),
    # The handle is kept in another file than the transaction's or the batch's, and no write is atomic across two files.
    "tx/other-file": Remedy("invalid", "Take a handle in where it is kept: `db.bucket(…)`, `db.queue(…)` and `db.files(…)` in that database's own `db.tx`, `store.bucket(…)` in `store.tx`."),
    # The transaction was used after its function returned, when it had committed or rolled back.
    "tx/ended": Remedy("invalid", "Make every call of `tx` inside the function given to `db.tx`, awaited before it returns, and return from it what the rest needs."),
    # Two transactions each wait for the database the other one writes.
    "tx/deadlock": Remedy("unavailable", "Run this transaction again from its start, and take the databases in the same order in every transaction that holds two."),
    # A call that waits for something outside the database was made in a transaction, which would hold the writer meanwhile.
    "tx/slow-call": Remedy("invalid", "Make the call before the transaction, and write what it gave inside it."),
    # A migration's name is not its number and what it does.
    "sql/migration-name": Remedy("invalid", 'Name each migration by its number and what it does, as a file or in code: `store.database("app", migrations={"0001_notes.sql": "create table …"})`.'),
    # A migration's file changed after the database applied it.
    "sql/edited-migration": Remedy("invalid", "Put the migration's text back as it was, and write the change as the next one, `0008_what_it_does.sql`."),
    # A migration the database applied was renamed, or another was put before it.
    "sql/moved-migration": Remedy("invalid", "Give the applied migration its old name and number back, and number the new one after the last."),
    # The database applied a migration this program does not have: a newer version of the program migrated it.
    "sql/newer-database": Remedy("invalid", "Run the version of the program that has the migration, or add the migration's file to this one."),
    # A draft of a migration changed after the database applied it.
    "sql/edited-draft": Remedy("invalid", "Save the rows written since the draft was applied, which are lost, then stop the program and run the command the message names, which applies the draft again."),
    # The statement names a table or a view the database does not have.
    "sql/missing-table": Remedy("invalid", "Correct the table's name, or create it in a migration and open the database with them: `store.database(\"app\", migrations=…)`."),
    # The statement names a column none of its tables has.
    "sql/missing-column": Remedy("invalid", "Correct the column's name, or add the column in a new migration; text is quoted with `'`, since `\"` names a column."),
    # A statement has more or fewer placeholders than it was given values.
    "sql/placeholders": Remedy("invalid", 'Give one value after the statement for each `?` in it: `db.all("select … where id = ?", id)`.'),
    # A statement would begin or end a transaction, attach a file, set a pragma or make a temporary table on a connection other calls share.
    "sql/shared-connection": Remedy("invalid", "Run writes that belong together in `await db.tx(fn)`, and read several databases with `store.reader([…])`."),
    # An update or a delete of a table's rows names no condition, which would write every row.
    "sql/no-condition": Remedy("invalid", "Say which rows with `.where(…)` before the write."),
    # A table whose rule says who sees which rows was read without saying who asks.
    "sql/no-viewer": Remedy("invalid", "Say who asks: `pages.for_(viewer)`, in a join too."),
    # A statement that writes was given where only a read may run.
    "sql/write-in-read": Remedy("invalid", "Write with `db.exec`, `db.batch` or `db.tx`, and give this call a `select`."),
    # A live query's changes tell its rows apart by a key, and none was given, or the answer does not hold it once a row.
    "sql/no-row-key": Remedy("invalid", "Name the column that tells the answer's rows apart, and select it: `tree.changes(key=\"id\")`."),
    # The answer a transaction expected is another by now, and nothing was written.
    "sql/stale-answer": Remedy("conflict", "Read the query again with `read()`, decide on the rows it gives now, and run the transaction with the new `tag`."),
    # What a mirror would change is another by now than the difference that was shown, and nothing was written.
    "sql/stale-diff": Remedy("conflict", "Ask for the difference again, show that one, and replace with its tag."),
    # Somebody appended to the log's key first, and nothing was written.
    "sql/append-raced": Remedy("conflict", "Read what came since, `log.list(key, after=seq)`, make the entry again on top of it, and append it with the newest `if_seq`."),
    # A log that drops its entries after `keep` was compacted, whose state would be dropped with them.
    "sql/compact-with-keep": Remedy("invalid", "Use one of the two: leave `compact` out, and `keep` removes what is old, or keep the key's state in a log without `keep`."),
    # The undo is not kept any more: its time ran out, or the database never had it.
    "sql/undo-expired": Remedy("not_found", 'Say that it can no longer be taken back; to keep an undo longer, give `tx.undoable("1d")` a longer time.'),
    # A migration is marked `-- additive`, and the program before it could not go on beside what it did.
    "sql/not-additive": Remedy("invalid", "Take the line `-- additive` off the migration, and deploy the program with it, so that no older one opens the database after."),
    # A draft, a copy from before a migration or a way back was asked of a database a node keeps, whose copies could not follow it back.
    "sql/way-back-on-node": Remedy("invalid", "Leave drafts and the copies before migrations out on a node, and go back with a new migration that undoes the last one."),
    # A key was held again inside its own hold, which would wait for itself.
    "locks/nested-hold": Remedy("invalid", "Hold the key once, at the outermost call, and pass what its function needs to the calls inside."),
    # A key was run again inside its own run, which would wait for itself.
    "once/nested-run": Remedy("invalid", "Run the key once, at the outermost call, and give work inside it a key of its own."),
    # The key was run with another input, and its answer is of that one.
    "once/other-input": Remedy("conflict", "Give each request a key of its own, and send a request again under its key only with the same input."),
    # The run ends here, and its job starts again when the answer it waits for comes.
    "jobs/caught-wait": Remedy("cancelled", "Let the error through: write no `except BaseException` around `run.wait_for`, or raise it again."),
    # A time lies before what the stream or the metric keeps, or behind what it has packed.
    "time/too-old": Remedy("too_old", "Check the time's unit first, since seconds read as milliseconds fall in 1970; history older than `keep` needs a longer `keep` where the name opens."),
    # A time lies more than ten minutes ahead of the store's clock.
    "time/too-new": Remedy("too_new", "Check the time's unit first, since microseconds read as milliseconds fall far ahead, then the clock of the machine that gave it."),
    # The bucket's name cannot stand in the host of the endpoint, which `virtual` addressing puts it in.
    "blobs/bucket-host": Remedy("invalid", 'Open the set with `addressing="path"`, or name a bucket of lower-case letters, digits and dashes at a service reached by its domain name.'),
    # A search filters by a field the index was not opened with.
    "search/unknown-filter": Remedy("invalid", 'Name the field where the index opens, `store.index("products", Product, fields=…, filters=["brand"])`, and the index reads its documents again for it.'),
    # A layer or a call names a setting the declaration does not have.
    "config/unknown-setting": Remedy("invalid", "Spell the setting as the declaration does, or declare it there with its default."),
    # A required setting was given by no layer.
    "config/missing-setting": Remedy("invalid", "Give the setting in the file or the variable the message names, or declare a default for it."),
    # A bucket's value is 1 MiB at most.
    "limit/value-bytes": Remedy("limit", "Keep the value as a file, `store.files(name).put(path, data)`, and its path in the bucket."),
    # A live setting's change is 16 KiB of JSON at most.
    "limit/setting-bytes": Remedy("limit", "Keep the data in a bucket or a table, and its name in the setting."),
    # Every change a config keeps is 256 KiB of JSON at most together.
    "limit/config-bytes": Remedy("limit", "Reset the changes no longer needed, and keep data in a bucket or a table rather than in settings."),
    # Too many callers wait for one lock or semaphore at once.
    "limit/lock-waiters": Remedy("limit", "Try again after a pause, and hold the key for less, or split it into several keys."),
    # The store has as many subscriptions as it takes at once.
    "limit/subscriptions": Remedy("limit", "Subscribe once in a process, close what nobody listens to, and hand each message on inside the program."),
    # A job's payload, its result or a step's answer is 1 MiB of JSON at most.
    "limit/job-bytes": Remedy("limit", "Keep the data as a file and give the job the file's path."),
    # A run's progress is 4 KiB of JSON at most.
    "limit/progress-bytes": Remedy("limit", "Report a count or a step in the progress, and give what the job made as its result."),
    # A mirror compares 100,000 rows of a list with its scope at most.
    "limit/mirror-rows": Remedy("limit", "Give the mirror a narrower scope, and replace one scope after another."),
    # An entry of a log is 1 MiB at most.
    "limit/log-entry-bytes": Remedy("limit", "Keep the data as a file and its path in the entry."),
    # An event is 256 KiB at most, its name, fields and text together.
    "limit/event-bytes": Remedy("limit", "Keep the large part as a file and its path in the event's fields."),
    # The events of one append are 4 MiB at most together.
    "limit/append-bytes": Remedy("limit", "Append the events in several lists, each of which is written whole."),
    # A value a statement gives a `where` is 4 KiB of JSON at most.
    "limit/where-value-bytes": Remedy("limit", "Have the statement select a short key the events carry, not the text itself."),
    # An aggregate's exact sum of integers no longer fits its 128 bits.
    "limit/sum-range": Remedy("limit", "Aggregate a shorter range, or keep the field in a larger unit."),
    # An ingest is 100,000 samples at most.
    "limit/ingest-samples": Remedy("limit", "Ingest the samples in several calls, each of which is written whole."),
    # An ingest's samples with their labels are 32 MiB at most.
    "limit/ingest-bytes": Remedy("limit", "Ingest the samples in several calls, each of which is written whole."),
    # A gauge's replace is 10,000 samples at most.
    "limit/replace-samples": Remedy("limit", "Replace shorter ranges one after another, each of which is replaced whole."),
    # A gauge's replace is 4 MiB at most with the series' labels.
    "limit/replace-bytes": Remedy("limit", "Replace shorter ranges one after another, each of which is replaced whole."),
    # One exporter's text is 100,000 samples at most.
    "limit/text-samples": Remedy("limit", "Cut the text between two metrics, and ingest each part."),
    # One exporter's text is 32 MiB at most.
    "limit/text-bytes": Remedy("limit", "Cut the text between two metrics, and ingest each part."),
    # One call sets 1,000 documents at most.
    "limit/set-many-documents": Remedy("limit", "Cut the list into calls of `bounds.SET_MANY_DOCUMENTS.bound` documents, each of which is written whole."),
    # One call sets 16 MiB of documents at most.
    "limit/set-many-bytes": Remedy("limit", "Cut the list into smaller calls, each of which is written whole."),
    # A document is 1 MiB of JSON at most.
    "limit/document-bytes": Remedy("limit", "Index the document's parts, as its chapters, each under an id of its own."),
    # A search reaches its first 1,000 hits, offset and limit together.
    "limit/search-hits": Remedy("limit", "Narrow the search by its text or a filter rather than page past the first thousand."),
    # A search's text is 1 KiB at most.
    "limit/search-text": Remedy("limit", "Search for the words that matter, the first 32 of which are read."),
    # A search's filter is 8 conditions at most.
    "limit/filter-conditions": Remedy("limit", "Keep one field in the document that says what several conditions ask, and filter by it."),
    # The lists of a search's filter are 1,000 values at most together.
    "limit/filter-values": Remedy("limit", "Filter by a field the documents share, as their group's id, or open the index from a table and give the `where` a statement."),
    # A text a filter keeps or asks for is 256 bytes at most.
    "limit/filter-text": Remedy("limit", "Filter by a short field, as an id or a slug, and search the long text by its words."),
    # A vector is 4,096 dimensions at most.
    "limit/vector-dimensions": Remedy("limit", "Ask the model for shorter vectors, 4,096 dimensions or fewer."),
    # One request to the store is 64 MiB at most.
    "limit/request-bytes": Remedy("limit", "Cut the call's list into several calls, or stream a file's bytes with an upload."),
    # One answer of the store is 64 MiB at most.
    "limit/answer-bytes": Remedy("limit", "Read a page at a time with `limit` and `next`, or the rows one by one with `db.each`."),
    # The call alone would hold more than the store's memory.
    "limit/store-memory": Remedy("limit", 'Read less at once, a page with `limit` and `next`, or open the store with more: `tinystore.open(dir, memory="1GiB")`.'),
    # The calls under way hold the store's memory together.
    "limit/store-memory-now": Remedy("limit", "Try again after a pause, and run fewer large reads at once."),
    # The disk has less free than the write needs beside what the store keeps free.
    "limit/disk-space": Remedy("limit", "Free room on the store's disk, then write again."),
    # A counter would leave the range of a 64-bit integer.
    "limit/counter-range": Remedy("limit", "Count in a larger unit, so that the sum stays inside 64 bits."),
    # The queue holds as many waiting jobs as its `maxWaiting` takes.
    "limit/waiting-jobs": Remedy("limit", "Add again once its workers have caught up, or run more of them at once; `maxWaiting` is set where the queue opens."),
    # A transaction holds its database's writer for 5 seconds at most.
    "limit/transaction-millis": Remedy("limit", "Do what is slow before the transaction, and write a long list in several transactions or in one batch."),
    # A walk of a statement's rows read one snapshot for 5 seconds.
    "limit/snapshot-millis": Remedy("limit", "Walk a table by its key, `table.each()`, or read pages with `list`, and do slow work after the rows are read."),
    # A mirror's run waited five minutes for its next part.
    "limit/mirror-run-idle-millis": Remedy("limit", "Fetch the source's list first, then begin the run and add its parts one after another."),
    # One connection holds 64 mirror runs open at once.
    "limit/mirror-runs": Remedy("limit", "Commit or close a run before the next begins."),
    # One reader reads 10 databases at most.
    "limit/reader-databases": Remedy("limit", "Read the databases in groups of ten, and join the answers in the program."),
    # One row of a walk is larger than a message of its connection.
    "limit/row-bytes": Remedy("limit", "Select the columns the loop needs, and read a large one by its row's key."),
    # More events have one and the same time than a page holds.
    "limit/page-events": Remedy("limit", "Read with a larger `limit`, since a page ends between two times."),
    # The store holds as many series as its `maxSeries` takes.
    "limit/series-in-a-store": Remedy("limit", "Take out the label that has a value for each user or request, since every set of labels is a series."),
    # The file is larger than its set takes.
    "limit/file-bytes": Remedy("limit", "Make the file smaller, or give the set a larger `maxFileSize` where it opens."),
    # The set of files is full.
    "limit/set-bytes": Remedy("limit", "Delete files the set no longer needs, or give it a larger `maxSize` where it opens."),
    # A folder of the set is full.
    "limit/folder-bytes": Remedy("limit", "Delete files of that folder, or give the set a larger `maxFolderSize` where it opens."),
    # As many builds wait for their turn as the set's `maxWaiting` takes.
    "limit/waiting-builds": Remedy("limit", "Answer that the file is not ready and ask again later, or run more builds at once where the set opens."),
    # One request to a bucket of S3 writes 5 GiB at most.
    "limit/link-bytes": Remedy("limit", "Upload the file through the store, which sends it in parts."),
    # The lists of one request would take more than their share of the store's memory.
    "limit/body-memory": Remedy("limit", "Cut the call's list into several calls."),
}
