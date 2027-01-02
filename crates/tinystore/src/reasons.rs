// Written by crates/protocol from protocol/errors.catalogue; `just protocol` writes it again.

use crate::ErrorKind;
use crate::reason::Reason;

/// Another process holds the store's directory, which one process owns at a time.
pub const STORE_IN_USE: Reason = Reason {
    name: "store/in-use",
    kind: ErrorKind::InUse,
    code: "in_use",
    bound: None,
    fix: Some("Close the program that holds the directory, a server with `tinystore stop <dir>`; when it is an old process about to end, wait for it with `Options { wait: Some(Duration::from_secs(5)), ..Options::default() }`."),
    command: Some("Use the store through the program that holds it, or stop a server with `tinystore stop <dir>` and run this again."),
};

/// This store is open already, with other options than this open asks for.
pub const STORE_OPENED_OTHERWISE: Reason = Reason {
    name: "store/opened-otherwise",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Open the store once and pass its clone to what uses it; two opens of one database give the same options."),
    command: None,
};

/// A handle was used after its store closed.
pub const STORE_CLOSED: Reason = Reason {
    name: "store/closed",
    kind: ErrorKind::Closed,
    code: "closed",
    bound: None,
    fix: Some("Keep the `Store` alive as long as its handles are used: a handle does not keep it open."),
    command: None,
};

/// The server that answers is older than this program's TinyStore and has no such call.
pub const STORE_OLDER_SERVER: Reason = Reason {
    name: "store/older-server",
    kind: ErrorKind::Internal,
    code: "unimplemented",
    bound: None,
    fix: Some("Run the server with the same version as the program's package, or a newer one."),
    command: Some("Upgrade the server to this version of `tinystore`."),
};

/// The connection's token only reads, and the call writes or makes a name the store does not hold.
pub const STORE_READ_ONLY: Reason = Reason {
    name: "store/read-only",
    kind: ErrorKind::Internal,
    code: "permission",
    bound: None,
    fix: Some("Write in the program that holds the store: this connection was given a token that reads."),
    command: Some("Ask the store's owner for a token that writes: the one given here only reads."),
};

/// The connection or the disk failed after the write was sent, so it may or may not be saved.
pub const STORE_OUTCOME_UNKNOWN: Reason = Reason {
    name: "store/outcome-unknown",
    kind: ErrorKind::OutcomeUnknown,
    code: "outcome_unknown",
    bound: None,
    fix: Some("Read what the call writes, and write again only when it is not there; give a write that must not run twice a key of its own with `store.once(name)`."),
    command: Some("Read what the command writes before running it again."),
};

/// A call of `tinystore.sync` was made inside a running event loop, which it would block.
pub const SYNC_INSIDE_LOOP: Reason = Reason {
    name: "sync/inside-loop",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: None,
    command: None,
};

/// A value was sealed with an encryption key this store was not given.
pub const STORE_ENCRYPTION_KEY: Reason = Reason {
    name: "store/encryption-key",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Give the store the key that sealed it beside the newest one: `Options { older_encryption_keys: vec![old_key_file], .. }`."),
    command: None,
};

/// The call was given an option it does not have, which would have changed nothing.
pub const OPTION_UNKNOWN: Reason = Reason {
    name: "option/unknown",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: None,
    command: None,
};

/// A span of time was given without its unit, or in a unit that is none.
pub const OPTION_DURATION: Reason = Reason {
    name: "option/duration",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: None,
    command: None,
};

/// A name of a bucket, queue, stream, database, index or config is not one the store takes.
pub const NAME_INVALID: Reason = Reason {
    name: "name/invalid",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Name it with lowercase letters, digits, `_` and `-`, 64 at most, and put what varies, as a user's id, in the key: `drafts.under(&user_id)`."),
    command: Some("Name it with lowercase letters, digits, `_` and `-`, 64 at most."),
};

/// The name was in an earlier release and has left the public surface.
pub const NAME_GONE: Reason = Reason {
    name: "name/gone",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: None,
    command: None,
};

/// A cursor is not the next of a page of this query.
pub const PAGE_WRONG_CURSOR: Reason = Reason {
    name: "page/wrong-cursor",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Pass the `next` of the page before, unchanged, to the same query, and begin without one when the query changes."),
    command: Some("Pass the cursor the page before ended with, and begin without one when the filter changes."),
};

/// A call was made beside the transaction from inside its function, where it would wait for the writer the transaction holds, or miss what it wrote.
pub const TX_BYPASSED: Reason = Reason {
    name: "tx/bypassed",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Make the call through the transaction: `tx.exec`, `tx.all` or `tx.table` for its rows, `tx.with(&queue).add(…)` for a handle."),
    command: None,
};

/// The transaction's function ended while a call it made was not awaited, so nothing of the transaction was committed.
pub const TX_UNAWAITED: Reason = Reason {
    name: "tx/unawaited",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: None,
    command: None,
};

/// A file's bytes were streamed inside a transaction, which takes a put's bytes whole.
pub const TX_STREAMS_INSIDE: Reason = Reason {
    name: "tx/streams-inside",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: None,
    command: None,
};

/// A handle was made inside the transaction's function, and its first open would wait for the writer the transaction holds.
pub const TX_NEW_HANDLE: Reason = Reason {
    name: "tx/new-handle",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: None,
    command: None,
};

/// The handle is kept in another file than the transaction's or the batch's, and no write is atomic across two files.
pub const TX_OTHER_FILE: Reason = Reason {
    name: "tx/other-file",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Take a handle in where it is kept: `db.bucket(…)`, `db.queue(…)` and `db.files(…)` in that database's own `db.tx`, `store.bucket(…)` in `store.tx`."),
    command: None,
};

/// The transaction was used after its function returned, when it had committed or rolled back.
pub const TX_ENDED: Reason = Reason {
    name: "tx/ended",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: None,
    command: None,
};

/// Two transactions each wait for the database the other one writes.
pub const TX_DEADLOCK: Reason = Reason {
    name: "tx/deadlock",
    kind: ErrorKind::Unavailable,
    code: "unavailable",
    bound: None,
    fix: Some("Run this transaction again from its start, and take the databases in the same order in every transaction that holds two."),
    command: None,
};

/// A call that waits for something outside the database was made in a transaction, which would hold the writer meanwhile.
pub const TX_SLOW_CALL: Reason = Reason {
    name: "tx/slow-call",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Make the call before the transaction, and write what it gave inside it."),
    command: None,
};

/// A migration's name is not its number and what it does.
pub const SQL_MIGRATION_NAME: Reason = Reason {
    name: "sql/migration-name",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Name each migration by its number and what it does, as a file or in code: `store.database(\"app\").migrations([(\"0001_notes.sql\", \"create table …\")]).open()`."),
    command: Some("Name the migration's file by its number and what it does: `0001_notes.sql`."),
};

/// A migration's file changed after the database applied it.
pub const SQL_EDITED_MIGRATION: Reason = Reason {
    name: "sql/edited-migration",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Put the migration's text back as it was, and write the change as the next one, `0008_what_it_does.sql`."),
    command: Some("Put the migration's text back as it was, and write the change as the next one, `0008_what_it_does.sql`."),
};

/// A migration the database applied was renamed, or another was put before it.
pub const SQL_MOVED_MIGRATION: Reason = Reason {
    name: "sql/moved-migration",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Give the applied migration its old name and number back, and number the new one after the last."),
    command: Some("Give the applied migration its old name and number back, and number the new one after the last."),
};

/// The database applied a migration this program does not have: a newer version of the program migrated it.
pub const SQL_NEWER_DATABASE: Reason = Reason {
    name: "sql/newer-database",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Run the version of the program that has the migration, or add the migration's file to this one."),
    command: Some("Give the migrations of the newest version of the program that opened this database."),
};

/// A draft of a migration changed after the database applied it.
pub const SQL_EDITED_DRAFT: Reason = Reason {
    name: "sql/edited-draft",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Save the rows written since the draft was applied, which are lost, then stop the program and run the command the message names, which applies the draft again."),
    command: Some("Save the rows written since the draft was applied, which are lost, then run the command the message names, which applies the draft again."),
};

/// The statement names a table or a view the database does not have.
pub const SQL_MISSING_TABLE: Reason = Reason {
    name: "sql/missing-table",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Correct the table's name, or create it in a migration and open the database with them: `store.database(\"app\").migrations(\"migrations\").open()`."),
    command: Some("List the tables with `tinystore schema <dir> <database>` and correct the name."),
};

/// The statement names a column none of its tables has.
pub const SQL_MISSING_COLUMN: Reason = Reason {
    name: "sql/missing-column",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Correct the column's name, or add the column in a new migration; text is quoted with `'`, since `\"` names a column."),
    command: Some("List the columns with `tinystore schema <dir> <database>` and correct the name."),
};

/// A statement has more or fewer placeholders than it was given values.
pub const SQL_PLACEHOLDERS: Reason = Reason {
    name: "sql/placeholders",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Give one value after the statement for each `?` in it: `sql!(\"select … where id = ?\", id)`."),
    command: None,
};

/// A statement would begin or end a transaction, attach a file, set a pragma or make a temporary table on a connection other calls share.
pub const SQL_SHARED_CONNECTION: Reason = Reason {
    name: "sql/shared-connection",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Run writes that belong together in `db.tx(|tx| …)`, and read several databases with `store.reader([…])`."),
    command: Some("Give the statement alone: a write commits by itself."),
};

/// An update or a delete of a table's rows names no condition, which would write every row.
pub const SQL_NO_CONDITION: Reason = Reason {
    name: "sql/no-condition",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Say which rows with `.filter(…)` before the write."),
    command: None,
};

/// A table whose rule says who sees which rows was read without saying who asks.
pub const SQL_NO_VIEWER: Reason = Reason {
    name: "sql/no-viewer",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Say who asks: `pages.for_viewer(&viewer)`, in a join too."),
    command: None,
};

/// A statement that writes was given where only a read may run.
pub const SQL_WRITE_IN_READ: Reason = Reason {
    name: "sql/write-in-read",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Write with `db.exec`, `db.batch` or `db.tx`, and give this call a `select`."),
    command: Some("Give a `select` here, or allow writes with `--write`."),
};

/// A live query's changes tell its rows apart by a key, and none was given, or the answer does not hold it once a row.
pub const SQL_NO_ROW_KEY: Reason = Reason {
    name: "sql/no-row-key",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Name the column that tells the answer's rows apart, and select it: `tree.changes().key([\"id\"]).open()`."),
    command: None,
};

/// The answer a transaction expected is another by now, and nothing was written.
pub const SQL_STALE_ANSWER: Reason = Reason {
    name: "sql/stale-answer",
    kind: ErrorKind::Conflict,
    code: "conflict",
    bound: None,
    fix: Some("Read the query again with `read()`, decide on the rows it gives now, and run the transaction with the new `tag`."),
    command: None,
};

/// What a mirror would change is another by now than the difference that was shown, and nothing was written.
pub const SQL_STALE_DIFF: Reason = Reason {
    name: "sql/stale-diff",
    kind: ErrorKind::Conflict,
    code: "conflict",
    bound: None,
    fix: Some("Ask for the difference again, show that one, and replace with its tag."),
    command: None,
};

/// Somebody appended to the log's key first, and nothing was written.
pub const SQL_APPEND_RACED: Reason = Reason {
    name: "sql/append-raced",
    kind: ErrorKind::Conflict,
    code: "conflict",
    bound: None,
    fix: Some("Read what came since with `list`, make the entry again on top of it, and append it with `append_if_seq` and the newest number."),
    command: None,
};

/// A log that drops its entries after `keep` was compacted, whose state would be dropped with them.
pub const SQL_COMPACT_WITH_KEEP: Reason = Reason {
    name: "sql/compact-with-keep",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Use one of the two: leave `compact` out, and `keep` removes what is old, or keep the key's state in a log without `keep`."),
    command: None,
};

/// The undo is not kept any more: its time ran out, or the database never had it.
pub const SQL_UNDO_EXPIRED: Reason = Reason {
    name: "sql/undo-expired",
    kind: ErrorKind::NotFound,
    code: "not_found",
    bound: None,
    fix: Some("Say that it can no longer be taken back; to keep an undo longer, give `tx.undoable` a longer time."),
    command: None,
};

/// A migration is marked `-- additive`, and the program before it could not go on beside what it did.
pub const SQL_NOT_ADDITIVE: Reason = Reason {
    name: "sql/not-additive",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Take the line `-- additive` off the migration, and deploy the program with it, so that no older one opens the database after."),
    command: Some("Take the line `-- additive` off the migration, and deploy the program with it, so that no older one opens the database after."),
};

/// A draft, a copy from before a migration or a way back was asked of a database a node keeps, whose copies could not follow it back.
pub const SQL_WAY_BACK_ON_NODE: Reason = Reason {
    name: "sql/way-back-on-node",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Leave drafts and the copies before migrations out on a node, and go back with a new migration that undoes the last one."),
    command: Some("Go back with a new migration that undoes the last one: a node's database is never written back."),
};

/// A key was held again inside its own hold, which would wait for itself.
pub const LOCKS_NESTED_HOLD: Reason = Reason {
    name: "locks/nested-hold",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Hold the key once, at the outermost call, and pass what its function needs to the calls inside."),
    command: None,
};

/// A key was run again inside its own run, which would wait for itself.
pub const ONCE_NESTED_RUN: Reason = Reason {
    name: "once/nested-run",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Run the key once, at the outermost call, and give work inside it a key of its own."),
    command: None,
};

/// The key was run with another input, and its answer is of that one.
pub const ONCE_OTHER_INPUT: Reason = Reason {
    name: "once/other-input",
    kind: ErrorKind::Conflict,
    code: "conflict",
    bound: None,
    fix: Some("Give each request a key of its own, and send a request again under its key only with the same input."),
    command: None,
};

/// The run ends here, and its job starts again when the answer it waits for comes.
pub const JOBS_CAUGHT_WAIT: Reason = Reason {
    name: "jobs/caught-wait",
    kind: ErrorKind::Cancelled,
    code: "cancelled",
    bound: None,
    fix: Some("Return the error from the handler, with `?`."),
    command: None,
};

/// A time lies before what the stream or the metric keeps, or behind what it has packed.
pub const TIME_TOO_OLD: Reason = Reason {
    name: "time/too-old",
    kind: ErrorKind::TooOld,
    code: "too_old",
    bound: None,
    fix: Some("Check the time's unit first, since seconds read as milliseconds fall in 1970; history older than `keep` needs a longer `keep` where the name opens."),
    command: Some("Check the time's unit first: seconds read as milliseconds fall in 1970."),
};

/// A time lies more than ten minutes ahead of the store's clock.
pub const TIME_TOO_NEW: Reason = Reason {
    name: "time/too-new",
    kind: ErrorKind::TooNew,
    code: "too_new",
    bound: None,
    fix: Some("Check the time's unit first, since microseconds read as milliseconds fall far ahead, then the clock of the machine that gave it."),
    command: Some("Check the time's unit first, then the clock of the machine that gave it."),
};

/// The bucket's name cannot stand in the host of the endpoint, which `virtual` addressing puts it in.
pub const BLOBS_BUCKET_HOST: Reason = Reason {
    name: "blobs/bucket-host",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Open the set with `.addressing(Addressing::Path)`, or name a bucket of lower-case letters, digits and dashes at a service reached by its domain name."),
    command: Some("Write `addressing = \"path\"` in the file `--s3` names, or name a bucket of lower-case letters, digits and dashes at a service reached by its domain name."),
};

/// A search filters by a field the index was not opened with.
pub const SEARCH_UNKNOWN_FILTER: Reason = Reason {
    name: "search/unknown-filter",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Name the field where the index opens, `.filters([\"brand\"])`, and the index reads its documents again for it."),
    command: Some("Filter by one of the fields the index was opened with."),
};

/// A layer or a call names a setting the declaration does not have.
pub const CONFIG_UNKNOWN_SETTING: Reason = Reason {
    name: "config/unknown-setting",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Spell the setting as the declaration does, or declare it there with its default."),
    command: Some("List the settings with `tinystore config <dir> <name>` and correct the name."),
};

/// A required setting was given by no layer.
pub const CONFIG_MISSING_SETTING: Reason = Reason {
    name: "config/missing-setting",
    kind: ErrorKind::Invalid,
    code: "invalid",
    bound: None,
    fix: Some("Give the setting in the file or the variable the message names, or declare a default for it."),
    command: None,
};

/// A bucket's value is 1 MiB at most.
pub const LIMIT_VALUE_BYTES: Reason = Reason {
    name: "limit/value-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("value bytes"),
    fix: Some("Keep the value as a file, `store.files(name)`, and its path in the bucket."),
    command: Some("Keep the value as a file with `tinystore files put`, and its path in the bucket."),
};

/// A live setting's change is 16 KiB of JSON at most.
pub const LIMIT_SETTING_BYTES: Reason = Reason {
    name: "limit/setting-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("setting bytes"),
    fix: Some("Keep the data in a bucket or a table, and its name in the setting."),
    command: None,
};

/// Every change a config keeps is 256 KiB of JSON at most together.
pub const LIMIT_CONFIG_BYTES: Reason = Reason {
    name: "limit/config-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("config bytes"),
    fix: Some("Reset the changes no longer needed, and keep data in a bucket or a table rather than in settings."),
    command: None,
};

/// Too many callers wait for one lock or semaphore at once.
pub const LIMIT_LOCK_WAITERS: Reason = Reason {
    name: "limit/lock-waiters",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("lock waiters"),
    fix: Some("Try again after a pause, and hold the key for less, or split it into several keys."),
    command: None,
};

/// The store has as many subscriptions as it takes at once.
pub const LIMIT_SUBSCRIPTIONS: Reason = Reason {
    name: "limit/subscriptions",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("subscriptions"),
    fix: Some("Subscribe once in a process, close what nobody listens to, and hand each message on inside the program."),
    command: None,
};

/// A job's payload, its result or a step's answer is 1 MiB of JSON at most.
pub const LIMIT_JOB_BYTES: Reason = Reason {
    name: "limit/job-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("job bytes"),
    fix: Some("Keep the data as a file and give the job the file's path."),
    command: Some("Keep the data as a file and give the job the file's path."),
};

/// A run's progress is 4 KiB of JSON at most.
pub const LIMIT_PROGRESS_BYTES: Reason = Reason {
    name: "limit/progress-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("progress bytes"),
    fix: Some("Report a count or a step in the progress, and give what the job made as its result."),
    command: None,
};

/// A mirror compares 100,000 rows of a list with its scope at most.
pub const LIMIT_MIRROR_ROWS: Reason = Reason {
    name: "limit/mirror-rows",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("mirror rows"),
    fix: Some("Give the mirror a narrower scope, and replace one scope after another."),
    command: None,
};

/// An entry of a log is 1 MiB at most.
pub const LIMIT_LOG_ENTRY_BYTES: Reason = Reason {
    name: "limit/log-entry-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("log entry bytes"),
    fix: Some("Keep the data as a file and its path in the entry."),
    command: None,
};

/// An event is 256 KiB at most, its name, fields and text together.
pub const LIMIT_EVENT_BYTES: Reason = Reason {
    name: "limit/event-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("event bytes"),
    fix: Some("Keep the large part as a file and its path in the event's fields."),
    command: Some("Keep the large part as a file and its path in the event's fields."),
};

/// The events of one append are 4 MiB at most together.
pub const LIMIT_APPEND_BYTES: Reason = Reason {
    name: "limit/append-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("append bytes"),
    fix: Some("Append the events in several lists, each of which is written whole."),
    command: Some("Append the events in several commands, each of which is written whole."),
};

/// A value a statement gives a `where` is 4 KiB of JSON at most.
pub const LIMIT_WHERE_VALUE_BYTES: Reason = Reason {
    name: "limit/where-value-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("where value bytes"),
    fix: Some("Have the statement select a short key the events carry, not the text itself."),
    command: None,
};

/// An aggregate's exact sum of integers no longer fits its 128 bits.
pub const LIMIT_SUM_RANGE: Reason = Reason {
    name: "limit/sum-range",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("sum range"),
    fix: Some("Aggregate a shorter range, or keep the field in a larger unit."),
    command: None,
};

/// An ingest is 100,000 samples at most.
pub const LIMIT_INGEST_SAMPLES: Reason = Reason {
    name: "limit/ingest-samples",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("ingest samples"),
    fix: Some("Ingest the samples in several calls, each of which is written whole."),
    command: None,
};

/// An ingest's samples with their labels are 32 MiB at most.
pub const LIMIT_INGEST_BYTES: Reason = Reason {
    name: "limit/ingest-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("ingest bytes"),
    fix: Some("Ingest the samples in several calls, each of which is written whole."),
    command: None,
};

/// A gauge's replace is 10,000 samples at most.
pub const LIMIT_REPLACE_SAMPLES: Reason = Reason {
    name: "limit/replace-samples",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("replace samples"),
    fix: Some("Replace shorter ranges one after another, each of which is replaced whole."),
    command: Some("Correct shorter ranges one after another, each of which is replaced whole."),
};

/// A gauge's replace is 4 MiB at most with the series' labels.
pub const LIMIT_REPLACE_BYTES: Reason = Reason {
    name: "limit/replace-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("replace bytes"),
    fix: Some("Replace shorter ranges one after another, each of which is replaced whole."),
    command: Some("Correct shorter ranges one after another, each of which is replaced whole."),
};

/// One exporter's text is 100,000 samples at most.
pub const LIMIT_TEXT_SAMPLES: Reason = Reason {
    name: "limit/text-samples",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("text samples"),
    fix: Some("Cut the text between two metrics, and ingest each part."),
    command: Some("Cut the text between two metrics, or write it as a stream."),
};

/// One exporter's text is 32 MiB at most.
pub const LIMIT_TEXT_BYTES: Reason = Reason {
    name: "limit/text-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("text bytes"),
    fix: Some("Cut the text between two metrics, and ingest each part."),
    command: Some("Cut the text between two metrics, or write it as a stream."),
};

/// One call sets 1,000 documents at most.
pub const LIMIT_SET_MANY_DOCUMENTS: Reason = Reason {
    name: "limit/set-many-documents",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("set_many documents"),
    fix: Some("Cut the list with `documents.chunks(SET_MANY_DOCUMENTS.bound as usize)`, each part of which is written whole."),
    command: None,
};

/// One call sets 16 MiB of documents at most.
pub const LIMIT_SET_MANY_BYTES: Reason = Reason {
    name: "limit/set-many-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("set_many bytes"),
    fix: Some("Cut the list into smaller calls, each of which is written whole."),
    command: None,
};

/// A document is 1 MiB of JSON at most.
pub const LIMIT_DOCUMENT_BYTES: Reason = Reason {
    name: "limit/document-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("document bytes"),
    fix: Some("Index the document's parts, as its chapters, each under an id of its own."),
    command: None,
};

/// A search reaches its first 1,000 hits, offset and limit together.
pub const LIMIT_SEARCH_HITS: Reason = Reason {
    name: "limit/search-hits",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("search hits"),
    fix: Some("Narrow the search by its text or a filter rather than page past the first thousand."),
    command: Some("Narrow the search by its text or a filter rather than page past the first thousand."),
};

/// A search's text is 1 KiB at most.
pub const LIMIT_SEARCH_TEXT: Reason = Reason {
    name: "limit/search-text",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("search text"),
    fix: Some("Search for the words that matter, the first 32 of which are read."),
    command: Some("Search for the words that matter, the first 32 of which are read."),
};

/// A search's filter is 8 conditions at most.
pub const LIMIT_FILTER_CONDITIONS: Reason = Reason {
    name: "limit/filter-conditions",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("filter conditions"),
    fix: Some("Keep one field in the document that says what several conditions ask, and filter by it."),
    command: None,
};

/// The lists of a search's filter are 1,000 values at most together.
pub const LIMIT_FILTER_VALUES: Reason = Reason {
    name: "limit/filter-values",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("filter values"),
    fix: Some("Filter by a field the documents share, as their group's id, or open the index from a table and give the `where` a statement."),
    command: None,
};

/// A text a filter keeps or asks for is 256 bytes at most.
pub const LIMIT_FILTER_TEXT: Reason = Reason {
    name: "limit/filter-text",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("filter text"),
    fix: Some("Filter by a short field, as an id or a slug, and search the long text by its words."),
    command: None,
};

/// A vector is 4,096 dimensions at most.
pub const LIMIT_VECTOR_DIMENSIONS: Reason = Reason {
    name: "limit/vector-dimensions",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("vector dimensions"),
    fix: Some("Ask the model for shorter vectors, 4,096 dimensions or fewer."),
    command: None,
};

/// One request to the store is 64 MiB at most.
pub const LIMIT_REQUEST_BYTES: Reason = Reason {
    name: "limit/request-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("request bytes"),
    fix: Some("Cut the call's list into several calls, or stream a file's bytes with an upload."),
    command: Some("Cut what the command writes into several commands."),
};

/// One answer of the store is 64 MiB at most.
pub const LIMIT_ANSWER_BYTES: Reason = Reason {
    name: "limit/answer-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("answer bytes"),
    fix: Some("Read a page at a time with `limit` and `next`, or the rows one by one with `db.each`."),
    command: Some("Ask for fewer rows with a limit."),
};

/// The call alone would hold more than the store's memory.
pub const LIMIT_STORE_MEMORY: Reason = Reason {
    name: "limit/store-memory",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("store memory"),
    fix: Some("Read less at once, a page with `limit` and `next`, or open the store with more: `Options { memory: 1 << 30, .. }`."),
    command: Some("Ask for less at once: a shorter range, or a page."),
};

/// The calls under way hold the store's memory together.
pub const LIMIT_STORE_MEMORY_NOW: Reason = Reason {
    name: "limit/store-memory-now",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("store memory, now"),
    fix: Some("Try again after a pause, and run fewer large reads at once."),
    command: Some("Try again after a pause."),
};

/// The disk has less free than the write needs beside what the store keeps free.
pub const LIMIT_DISK_SPACE: Reason = Reason {
    name: "limit/disk-space",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("disk space"),
    fix: Some("Free room on the store's disk, then write again."),
    command: Some("Free room on the store's disk, then run this again."),
};

/// A counter would leave the range of a 64-bit integer.
pub const LIMIT_COUNTER_RANGE: Reason = Reason {
    name: "limit/counter-range",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("counter range"),
    fix: Some("Count in a larger unit, so that the sum stays inside 64 bits."),
    command: None,
};

/// The queue holds as many waiting jobs as its `maxWaiting` takes.
pub const LIMIT_WAITING_JOBS: Reason = Reason {
    name: "limit/waiting-jobs",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("waiting jobs"),
    fix: Some("Add again once its workers have caught up, or run more of them at once; `maxWaiting` is set where the queue opens."),
    command: Some("Add again once the queue's workers have caught up."),
};

/// A transaction holds its database's writer for 5 seconds at most.
pub const LIMIT_TRANSACTION_MILLIS: Reason = Reason {
    name: "limit/transaction-millis",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("transaction millis"),
    fix: Some("Do what is slow before the transaction, and write a long list in several transactions or in one batch."),
    command: None,
};

/// A walk of a statement's rows read one snapshot for 5 seconds.
pub const LIMIT_SNAPSHOT_MILLIS: Reason = Reason {
    name: "limit/snapshot-millis",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("snapshot millis"),
    fix: Some("Walk a table by its key, `table.each()`, or read pages with `list`, and do slow work after the rows are read."),
    command: None,
};

/// A mirror's run waited five minutes for its next part.
pub const LIMIT_MIRROR_RUN_IDLE_MILLIS: Reason = Reason {
    name: "limit/mirror-run-idle-millis",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("mirror run idle millis"),
    fix: Some("Fetch the source's list first, then begin the run and add its parts one after another."),
    command: None,
};

/// One connection holds 64 mirror runs open at once.
pub const LIMIT_MIRROR_RUNS: Reason = Reason {
    name: "limit/mirror-runs",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("mirror runs"),
    fix: Some("Commit or close a run before the next begins."),
    command: None,
};

/// One reader reads 10 databases at most.
pub const LIMIT_READER_DATABASES: Reason = Reason {
    name: "limit/reader-databases",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("reader databases"),
    fix: Some("Read the databases in groups of ten, and join the answers in the program."),
    command: None,
};

/// One row of a walk is larger than a message of its connection.
pub const LIMIT_ROW_BYTES: Reason = Reason {
    name: "limit/row-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("row bytes"),
    fix: Some("Select the columns the loop needs, and read a large one by its row's key."),
    command: None,
};

/// More events have one and the same time than a page holds.
pub const LIMIT_PAGE_EVENTS: Reason = Reason {
    name: "limit/page-events",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("page events"),
    fix: Some("Read with a larger `limit`, since a page ends between two times."),
    command: Some("Read with a larger `--limit`, since a page ends between two times."),
};

/// The store holds as many series as its `maxSeries` takes.
pub const LIMIT_SERIES_IN_A_STORE: Reason = Reason {
    name: "limit/series-in-a-store",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("series in a store"),
    fix: Some("Take out the label that has a value for each user or request, since every set of labels is a series."),
    command: None,
};

/// The file is larger than its set takes.
pub const LIMIT_FILE_BYTES: Reason = Reason {
    name: "limit/file-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("file bytes"),
    fix: Some("Make the file smaller, or give the set a larger `maxFileSize` where it opens."),
    command: Some("Make the file smaller: the set's program says how large one may be."),
};

/// The set of files is full.
pub const LIMIT_SET_BYTES: Reason = Reason {
    name: "limit/set-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("set bytes"),
    fix: Some("Delete files the set no longer needs, or give it a larger `maxSize` where it opens."),
    command: Some("Delete files the set no longer needs, or change its ceiling with `tinystore files`."),
};

/// A folder of the set is full.
pub const LIMIT_FOLDER_BYTES: Reason = Reason {
    name: "limit/folder-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("folder bytes"),
    fix: Some("Delete files of that folder, or give the set a larger `maxFolderSize` where it opens."),
    command: None,
};

/// As many builds wait for their turn as the set's `maxWaiting` takes.
pub const LIMIT_WAITING_BUILDS: Reason = Reason {
    name: "limit/waiting-builds",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("waiting builds"),
    fix: Some("Answer that the file is not ready and ask again later, or run more builds at once where the set opens."),
    command: None,
};

/// One request to a bucket of S3 writes 5 GiB at most.
pub const LIMIT_LINK_BYTES: Reason = Reason {
    name: "limit/link-bytes",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("link bytes"),
    fix: Some("Upload the file through the store, which sends it in parts."),
    command: None,
};

/// The lists of one request would take more than their share of the store's memory.
pub const LIMIT_BODY_MEMORY: Reason = Reason {
    name: "limit/body-memory",
    kind: ErrorKind::Limit,
    code: "limit",
    bound: Some("body memory"),
    fix: Some("Cut the call's list into several calls."),
    command: None,
};

/// Every reason of the catalogue, in its order.
pub const ALL: &[Reason] = &[
    STORE_IN_USE,
    STORE_OPENED_OTHERWISE,
    STORE_CLOSED,
    STORE_OLDER_SERVER,
    STORE_READ_ONLY,
    STORE_OUTCOME_UNKNOWN,
    SYNC_INSIDE_LOOP,
    STORE_ENCRYPTION_KEY,
    OPTION_UNKNOWN,
    OPTION_DURATION,
    NAME_INVALID,
    NAME_GONE,
    PAGE_WRONG_CURSOR,
    TX_BYPASSED,
    TX_UNAWAITED,
    TX_STREAMS_INSIDE,
    TX_NEW_HANDLE,
    TX_OTHER_FILE,
    TX_ENDED,
    TX_DEADLOCK,
    TX_SLOW_CALL,
    SQL_MIGRATION_NAME,
    SQL_EDITED_MIGRATION,
    SQL_MOVED_MIGRATION,
    SQL_NEWER_DATABASE,
    SQL_EDITED_DRAFT,
    SQL_MISSING_TABLE,
    SQL_MISSING_COLUMN,
    SQL_PLACEHOLDERS,
    SQL_SHARED_CONNECTION,
    SQL_NO_CONDITION,
    SQL_NO_VIEWER,
    SQL_WRITE_IN_READ,
    SQL_NO_ROW_KEY,
    SQL_STALE_ANSWER,
    SQL_STALE_DIFF,
    SQL_APPEND_RACED,
    SQL_COMPACT_WITH_KEEP,
    SQL_UNDO_EXPIRED,
    SQL_NOT_ADDITIVE,
    SQL_WAY_BACK_ON_NODE,
    LOCKS_NESTED_HOLD,
    ONCE_NESTED_RUN,
    ONCE_OTHER_INPUT,
    JOBS_CAUGHT_WAIT,
    TIME_TOO_OLD,
    TIME_TOO_NEW,
    BLOBS_BUCKET_HOST,
    SEARCH_UNKNOWN_FILTER,
    CONFIG_UNKNOWN_SETTING,
    CONFIG_MISSING_SETTING,
    LIMIT_VALUE_BYTES,
    LIMIT_SETTING_BYTES,
    LIMIT_CONFIG_BYTES,
    LIMIT_LOCK_WAITERS,
    LIMIT_SUBSCRIPTIONS,
    LIMIT_JOB_BYTES,
    LIMIT_PROGRESS_BYTES,
    LIMIT_MIRROR_ROWS,
    LIMIT_LOG_ENTRY_BYTES,
    LIMIT_EVENT_BYTES,
    LIMIT_APPEND_BYTES,
    LIMIT_WHERE_VALUE_BYTES,
    LIMIT_SUM_RANGE,
    LIMIT_INGEST_SAMPLES,
    LIMIT_INGEST_BYTES,
    LIMIT_REPLACE_SAMPLES,
    LIMIT_REPLACE_BYTES,
    LIMIT_TEXT_SAMPLES,
    LIMIT_TEXT_BYTES,
    LIMIT_SET_MANY_DOCUMENTS,
    LIMIT_SET_MANY_BYTES,
    LIMIT_DOCUMENT_BYTES,
    LIMIT_SEARCH_HITS,
    LIMIT_SEARCH_TEXT,
    LIMIT_FILTER_CONDITIONS,
    LIMIT_FILTER_VALUES,
    LIMIT_FILTER_TEXT,
    LIMIT_VECTOR_DIMENSIONS,
    LIMIT_REQUEST_BYTES,
    LIMIT_ANSWER_BYTES,
    LIMIT_STORE_MEMORY,
    LIMIT_STORE_MEMORY_NOW,
    LIMIT_DISK_SPACE,
    LIMIT_COUNTER_RANGE,
    LIMIT_WAITING_JOBS,
    LIMIT_TRANSACTION_MILLIS,
    LIMIT_SNAPSHOT_MILLIS,
    LIMIT_MIRROR_RUN_IDLE_MILLIS,
    LIMIT_MIRROR_RUNS,
    LIMIT_READER_DATABASES,
    LIMIT_ROW_BYTES,
    LIMIT_PAGE_EVENTS,
    LIMIT_SERIES_IN_A_STORE,
    LIMIT_FILE_BYTES,
    LIMIT_SET_BYTES,
    LIMIT_FOLDER_BYTES,
    LIMIT_WAITING_BUILDS,
    LIMIT_LINK_BYTES,
    LIMIT_BODY_MEMORY,
];
