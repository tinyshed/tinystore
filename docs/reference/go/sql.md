# SQL API for Go

Every public type, function and constant of the SQL engine in `tinyshed.org/tinystore/sqldb`, generated from its source. The [SQL guide](../../guides/sql/README.md) explains how to use them, and the [Bun and Node](../bun/sql.md), [Python](../python/sql.md) and [Rust](../rust/sql.md) pages list the same API.

## All

```go
func All[T any](ctx context.Context, r Runner, text string, args ...any) ([]T, error)
```

All is every row a statement gives, read into T: a struct, a map, or one column's value.

## Columns

```go
func Columns[T any](ctx context.Context, from Source, text string, args ...any) (T, error)
```

Columns is what All gives, by its columns: T is a struct whose fields are slices, one a column, by the column's name; a nil pointer where a row holds NULL. For rows by the thousand, a chart's points: they come faster, and nobody turns rows into columns after.

## Each

```go
func Each[T any](ctx context.Context, r Runner, text string, args ...any) iter.Seq2[T, error]
```

Each is the rows a statement gives, one at a time as their parts arrive: an export holds a part, not every row, however many there are. The server reads them a part at a time from one snapshot, which lasts five seconds at most: a walk that takes longer fails Limit, and is read a page at a time with a table's List, or ordered by its key with a table's Each, which reads on past it. Inside a transaction it reads all of them at once.

## One

```go
func One[T any](ctx context.Context, r Runner, text string, args ...any) (T, bool, error)
```

One is the one row a statement gives, and whether it gave one; two are Invalid, and a write that gave them rolls back.

## ReadRow

```go
func ReadRow[T any](columns []string, cells []any) (T, error)
```

ReadRow is a row of these columns and cells as a query reads it into T: a struct by its fields' columns, a map, or a single column's value. A table's search index reads its hits' rows with it.

## Scalar

```go
func Scalar[T any](ctx context.Context, r Runner, text string, args ...any) (T, error)
```

Scalar is the one value of the one row a statement gives, as count(\*) does; T's zero for NULL.

## Added

```go
type Added[T any] struct {
	Before *T
	After  T
}
```

Added is a row that was added, as the source gave it. Before is a row that came back after it was marked gone, as the table held it; nil for a new one.

## AnyLiveQuery

```go
type AnyLiveQuery interface {
	// contains filtered or unexported methods
}
```

AnyLiveQuery is a live query whatever its rows are read into: a \*LiveQuery.

## BoundStatement

```go
type BoundStatement struct {
	// contains filtered or unexported fields
}
```

BoundStatement is a statement bound to the database that runs it, from DB.Statement: what a stream's Where keeps a key to, as SQL's in (select …) does. A stream lives in records.db and belongs to no database, so the statement says whose it is. Nothing runs until a query reads it.

## Change

```go
type Change[T any] struct {
	// Added is the rows whose keys the answer did not have; every row after a
	// Reset.
	Added []T
	// Changed is the rows of the same key that are not as they were, each as
	// it is now.
	Changed []T
	// Gone is the keys of the rows the answer no longer has: a value each, or
	// a []any of them for a key of several columns.
	Gone []any
	// Reset says to forget what you held: Added is the whole answer. So comes
	// the first change, unless Since is the answer's tag still, and one that
	// keys cannot tell: rows that only changed places, or other columns.
	Reset bool
	// Tag is the answer's with this change in it: give it to Since to go on
	// from here.
	Tag string
}
```

Change is what changed of a live query's answer since the change before it.

## Changed

```go
type Changed[T any] struct {
	Before T
	After  T
}
```

Changed is a row that changed: as the table held it, and as the source gave it.

## ChangesOption

```go
type ChangesOption interface {
	// contains filtered or unexported methods
}
```

ChangesOption is how a live query's changes open: Key and Since.

### Key

```go
func Key(columns ...string) ChangesOption
```

Key is the column whose value names one row of the answer, or the columns that do together: a table's query knows its primary key.

### Since

```go
func Since(tag string) ChangesOption
```

Since is the tag of the answer you hold already, from a Read or the last change: nothing comes first while that is the answer still.

## Column

```go
type Column struct {
	// Name is its name as the statement's rows name it.
	Name string
	// Type is the type its table declares for it where it is a table's own
	// column, as SQLite keeps it, INTEGER or varchar(80); empty for an
	// expression.
	Type string
	// Nullable says whether a row may hold null there: false where none can,
	// true where the table's column takes it or the statement may make it, as
	// a left join that finds no row does, and nil where the statement does not
	// tell, as of a ?.
	Nullable *bool
	// Table is the table whose own column it is, through any view or
	// subquery; empty for an expression.
	Table string
	// Column is the column of that table, whatever the statement calls it.
	Column string
}
```

Column is a column a statement answers.

### Describe

```go
func Describe(ctx context.Context, from Source, text string, args ...any) ([]Column, error)
```

Describe is the columns a statement answers, in its order, whether or not it answers a row: the server compiles it and runs nothing. Text alone is described with its ?s left without values; a statement that writes is invalid.

	columns, err := sqldb.Describe(ctx, db, "select id, title from notes where author_id = ?")

## Condition

```go
type Condition interface {
	// contains filtered or unexported methods
}
```

Condition is a condition a query keeps to: equal values by column, Eq, or a piece of SQL.

## DB

```go
type DB struct {
	// contains filtered or unexported fields
}
```

DB is an application's database. The verb says what comes back: all the rows, one or none, one value, or what a write changed. A write with returning goes through a read's verb and runs on the writer, its rows given once it is durable.

### Open

```go
func Open(ctx context.Context, store *tinystore.Store, name string, opts ...Option) (*DB, error)
```

Open opens the application's database name, sql/\&lt;name>.db, once its migrations are applied and checked: a migration that fails, or one changed after it was applied, is told here, at the start. Without migrations the file opens as it is, an empty one when there is none.

### DB.Batch

```go
func (db *DB) Batch(ctx context.Context, statements ...Statement) error
```

Batch runs writes known before they run as one: all of them or none, in a shared commit. A write is a statement, or a job's add of a queue opened from the database, its Adding, which commits with the rows.

	err = db.Batch(ctx, sqldb.SQL(`update notes set body = ? where id = ?`, body, id), indexing.Adding(Index{NoteID: id}))

### DB.Drop

```go
func (db *DB) Drop(ctx context.Context) error
```

Drop removes this fork at once, its files with it: every handle of it is ErrClosed from then on, and the database it was made of is as it was. A database that is no fork is ErrInvalid, and stays.

### DB.DropChanges

```go
func (db *DB) DropChanges(ctx context.Context, table string) (bool, error)
```

DropChanges takes the triggers of OpenChanges off a table and forgets its changes, and says whether there were any.

### DB.DropLog

```go
func (db *DB) DropLog(ctx context.Context, name string) (bool, error)
```

DropLog drops the log name with every entry of it, and says whether there was one.

### DB.Exec

```go
func (db *DB) Exec(ctx context.Context, text string, args ...any) (Result, error)
```

Exec runs a write once it is durable; writes from many callers share a commit, each failing alone.

### DB.Fork

```go
func (db *DB) Fork(ctx context.Context, name string, opts ForkOptions) (*DB, error)
```

Fork copies this database whole, as it stands at one moment, and opens the copy under name, one the store does not hold yet, ErrConflict otherwise: to try something on real data and throw it away. What is written to either after that, the other does not see.

	trial, err := db.Fork(ctx, "app-trial", sqldb.ForkOptions{TTL: 2 * time.Hour})
	_, err = trial.Exec(ctx, "delete from orders where paid = 0")
	err = trial.Drop(ctx)

It is a full copy, made while the database is read and written as before: at once on a disk that shares blocks between files, and else as long as writing the database once takes. All that lives in the file comes along, its buckets, answers of Once, files, logs and tables' indexes. There is no merge: to keep what was tried, run the same statements on the database. After a restart it is opened with Backup(false).

### DB.Name

```go
func (db *DB) Name() string
```

Name is the database's name.

### DB.Preview

```go
func (db *DB) Preview(ctx context.Context, fn func(tx *Tx) error) ([]RowChange, error)
```

Preview runs fn as a transaction, says every row it changed, by whatever statement, in the order it first touched each, and rolls it back: what a large update or an import would do, before anybody lets it. Messages, jobs and events of handles in it never leave. What a virtual table keeps, and a change of the schema, run and are not among the changes.

	changes, err := db.Preview(ctx, func(tx *sqldb.Tx) error {
		_, err := tx.Exec(ctx, "update tasks set status = 'done' where list = ?", 4)
		return err
	})

### DB.Statement

```go
func (db *DB) Statement(text string, args ...any) BoundStatement
```

Statement is a statement bound to this database, for a stream's Where, which keeps a key to the values its one column gives: nothing runs until a query reads it, once as the query starts, on a reader of this file.

	teachers := db.Statement("select id from teachers")
	n, err := events.Count(ctx, records.Query{Since: 24 * time.Hour, Where: records.Where{"userId": teachers}})

### DB.Tx

```go
func (db *DB) Tx(ctx context.Context, fn func(tx *Tx) error) error
```

Tx runs fn in a transaction that holds the writer, for writes that depend on what its reads found: an error fn returns rolls it back, and is Tx's. It runs once, five seconds at most, past which the store rolls it back; inside it, call nothing that waits on the world, and call tx rather than db: fn takes no ctx that would say a call is inside it, so a write on db there is not refused, and waits for the writer the transaction holds.

### DB.Undo

```go
func (db *DB) Undo(ctx context.Context, undo string, opts ...UndoOption) (Undone, error)
```

Undo takes back what the transaction that gave undo changed, and only that, in a transaction of its own: a column goes back if it still holds what the transaction left there, a row it inserted goes if nobody touched it, and one it deleted comes back. What others changed since stays, and Skipped says which.

A second undo of one id changes nothing and has no Redo; an id whose time ran out is NotFound.

## DeltaOption

```go
type DeltaOption func(*[]any)
```

DeltaOption is what an Upsert writes besides its rows.

### Gone

```go
func Gone[K any](keys []K) DeltaOption
```

Gone marks the rows of keys gone in the Upsert's write, or deletes them in a mirror without a mark. A key is a struct or a map that carries the key's columns, a \[]any of their values in the key's order, or the value of a key of one column. One the table does not hold live is ignored, and one among the rows is invalid.

	diff, err := prices.Upsert(ctx, page.Changed, sqldb.Gone(page.Deleted))

## Diff

```go
type Diff[T any] struct {
	Added   []Added[T]
	Changed []Changed[T]
	Gone    []T
	Same    int
	Suspect bool
	// Tag is a digest of what was added, changed and gone, as text, for IfSame.
	Tag string
}
```

Diff is what a mirror's call changed, or what Mirror.Diff says it would; a Suspect one wrote nothing.

## Direction

```go
type Direction string
```

Direction is an order's direction.

### Asc

```go
const (
	Asc  Direction = "asc"
	Desc Direction = "desc"
)
```

The directions an order takes.

## EditOption

```go
type EditOption interface {
	// contains filtered or unexported methods
}
```

EditOption is how an Update or a Delete writes: IfVersion.

### IfVersion

```go
func IfVersion(version int64) EditOption
```

IfVersion writes only if every row the conditions match is at version, all of them, and otherwise nothing, failing with tinystore.ErrConflict and the version a row is at. No row at all is no conflict: the edit changes none.

## Eq

```go
type Eq map[string]any
```

Eq is equal values by column, written in the order of the columns' names: nil is is null, and a slice in (...).

## ForkOptions

```go
type ForkOptions struct {
	// TTL is how long the fork is kept: once it is over the store removes it
	// within a minute, in use or not. Zero keeps it until Drop.
	TTL time.Duration
	// Backup has backups take the fork, which they do not otherwise.
	Backup bool
	// RunJobs has the fork's queues run their jobs. Without it a worker on
	// one takes nothing: the jobs were copied, and run in the database they
	// were added to as well.
	RunJobs bool
}
```

ForkOptions are how a fork is kept; the zero value keeps it until Drop.

## History

```go
type History struct {
	// Table is the table a migration made for them: every column of the
	// table it is the history of, changed_at, an integer, and the primary key
	// of that table with its version column last.
	Table string
	// Keep is the past versions kept of a row, the newest ones; every one
	// when 0.
	Keep int
	// Merge has edits this soon after a row's newest past version add none
	// of their own, so that a person who saves every few seconds leaves one
	// version and not fifty: with By, only while the same one edits.
	Merge time.Duration
	// By is the table's column that names who made a version: an Update and
	// an upsert must set it, since one that forgot would pass for the one
	// before.
	By string
}
```

History keeps each row of a versioned table as it was before an edit of the table changed it, in a table of the program's own beside it, which the table's History reads:

	sqldb.History{Table: "tasks_history", Keep: 50, Merge: 10 * time.Minute, By: "updated_by"}

An Update, a Delete that marks, a Restore and an upsert's update keep the rows they change in the same write, both or neither, and a row deleted for good takes its history with it. Once the table is opened so, SQL by hand, a batch, a mirror and a trigger of this store keep the rows they change too: a write that leaves the version as it was has it raised, and one that does not set By leaves it null where it may be.

## ListOption

```go
type ListOption interface {
	// contains filtered or unexported methods
}
```

ListOption is how a page of rows reads.

### After

```go
func After(next string) ListOption
```

After reads the page after the one whose Next it is.

### Limit

```go
func Limit(n int) ListOption
```

Limit is how many rows a page holds: 100 unless given.

## LiveQuery

```go
type LiveQuery[T any] struct {
	// contains filtered or unexported fields
}
```

LiveQuery is a query whose answer can be asked about later, from Live or a table's query: its Read gives the rows with a tag, IsCurrent says whether a tag's answer stands, and Changes waits for what changes of it, whichever statement, batch, job or process wrote.

### Live

```go
func Live[T any](db *DB, text string, args ...any) *LiveQuery[T]
```

Live is a query of db whose answer can be asked about later, its rows Ts:

	tree := sqldb.Live[Page](db, "select id, title from pages where space = ? order by id", space)
	seen, err := tree.Read(ctx)
	for change, err := range tree.Changes(ctx, sqldb.Key("id"), sqldb.Since(seen.Tag)) { … }

### LiveQuery.Changes

```go
func (l *LiveQuery[T]) Changes(ctx context.Context, opts ...ChangesOption) iter.Seq2[Change[T], error]
```

Changes is what changes of the answer: first the whole of it with Reset, unless Since is its tag, then a change for each commit that moved it, those of a burst as one. The next is computed only once its turn of the loop comes, so a slow reader gets fewer and larger ones. The loop waits for as long as it takes, goes on over a lost connection from the last tag, and ends when it is left, when ctx ends or when the store closes. A server that cannot be reached again ends it with a closed error: call it once more with the last tag.

	for change, err := range tree.Changes(ctx, sqldb.Key("id"), sqldb.Since(tag)) {
		if err != nil {
			return err
		}
		send(change)
	}

### LiveQuery.IsCurrent

```go
func (l *LiveQuery[T]) IsCurrent(ctx context.Context, tag string) (bool, error)
```

IsCurrent is whether the answer is still the one tag is of: the query runs again, and sends no row.

### LiveQuery.Read

```go
func (l *LiveQuery[T]) Read(ctx context.Context) (Seen[T], error)
```

Read is the answer as it stands: its rows, and the tag that says later whether it is the answer still.

## Log

```go
type Log[T any] struct{ TxLog[T] }
```

Log is an append-only log of values by key, from OpenLog: an entry is never changed, each key numbers its own from 1, and a reader follows one from any number on. It appends and deletes by TxLog's calls.

### OpenLog

```go
func OpenLog[T any](db *DB, name string, options LogOptions) *Log[T]
```

OpenLog is a log of values by key kept in db's file, its values Ts: kept as JSON, and \[]byte as its bytes. It costs nothing until its first call.

	edits := sqldb.OpenLog[Edit](db, "edits", sqldb.LogOptions{Keep: 30 * 24 * time.Hour})
	seq, err := edits.Append(ctx, pageID, edit)
	for each, err := range edits.Tail(ctx, pageID, seq) { … }

### Log.Append

```go
func (l *Log[T]) Append(ctx context.Context, key any, value T) (int64, error)
```

Append appends value under key, text or an integer, and gives its number, the next after the key's newest. Appends made at once share a commit, and a number a transaction's rollback gives back is the next append's.

### Log.AppendIfSeq

```go
func (l *Log[T]) AppendIfSeq(ctx context.Context, key any, value T, seq int64) (int64, error)
```

AppendIfSeq appends only while the key's newest entry is the one numbered seq, 0 for none yet: a Conflict when somebody was first.

### Log.Compact

```go
func (l *Log[T]) Compact(
	ctx context.Context, key any, work func(state *T, entries []LogEntry[T]) (T, error),
) (LogReset[T], error)
```

Compact puts what work makes of a key's entries in their place. Work is given the state it made the last time, nil at first, and the entries after it, and returns the state with them in it; a long log comes in several runs, each given the state the one before made.

The state is written and the entries let go in one commit, or neither. What is appended while work runs stays, and a Conflict says that somebody else compacted the key meanwhile and nothing was written. It gives the state as it stands; a key without entries runs nothing.

	reset, err := edits.Compact(ctx, pageID, func(state *Page, entries []sqldb.LogEntry[Page]) (Page, error) {
		return merge(state, entries)
	})

### Log.Delete

```go
func (l *Log[T]) Delete(ctx context.Context, key any) (bool, error)
```

Delete deletes every entry of a key and its state in one commit, and says whether it had any: for a page that is deleted, or a person who asks. A reader of the key, one that holds its newest entry too, is given a Reset with no State. The delete takes that number, and what is appended next goes on after it. The key's name and that number stay, so that no number is given twice.

### Log.In

```go
func (l *Log[T]) In(tx tinystore.InTx) *TxLog[T]
```

In is the log's appends and deletes inside a transaction of its database: they commit with the rows or not at all. Its reads are made outside one.

	err := db.Tx(ctx, func(tx *sqldb.Tx) error {
		if _, err := tx.Exec(ctx, "update pages set title = ? where id = ?", title, id); err != nil {
			return err
		}
		_, err := edits.In(tx).Append(ctx, id, edit)
		return err
	})

### Log.List

```go
func (l *Log[T]) List(ctx context.Context, key any, page PageAfter) (LogPage[T], error)
```

List is a page of a key's entries after a number, without waiting for more: go on with the page's Next, and with Tail from the last entry's Seq.

### Log.Name

```go
func (l *Log[T]) Name() string
```

Name is the log's name.

### Log.Tail

```go
func (l *Log[T]) Tail(ctx context.Context, key any, after int64) iter.Seq2[Tailed[T], error]
```

Tail is a key's entries after the number after, 0 for the first kept, and then each as its commit makes it: no gap between the two, and none twice. The loop never ends by itself: it waits for the next entry until it is left, ctx ends or the store closes. First comes a Reset where the entries after after were compacted or dropped. A reader slower than the writers holds its place, not the entries, and a lost connection goes on from that place.

	for each, err := range edits.Tail(ctx, pageID, lastEventID) {
		if err != nil {
			return err
		}
		if each.Reset != nil {
			begin(each.Reset.State)
			continue
		}
		show(each.Value)
	}

## LogEntry

```go
type LogEntry[T any] struct {
	// Seq is its number among the entries of its key: 1, 2, 3 …, with never a
	// hole.
	Seq   int64
	Value T
	// At is when it was appended, by the store's clock.
	At time.Time
}
```

LogEntry is an entry of a log.

## LogOptions

```go
type LogOptions struct {
	// Keep is how long an entry is kept: the log's own, kept in the file; for
	// ever until an open says.
	Keep time.Duration
}
```

LogOptions is how a log or a table's changes open.

## LogPage

```go
type LogPage[T any] struct {
	Items []LogEntry[T]
	// Next is the next page's After; 0 once this holds the newest entry.
	Next int64
	// Newest is the number of the key's newest entry as the page was read; 0
	// before the first.
	Newest int64
	// Reset stands for the entries asked about that are not there any more;
	// nil when they are.
	Reset *LogReset[T]
}
```

LogPage is a page of a key's entries, in their order.

## LogReset

```go
type LogReset[T any] struct {
	// Seq is the number after which entries follow.
	Seq int64
	// State is what Compact made of the entries up to Seq; nil where Keep
	// dropped them or Delete deleted them.
	State *T
}
```

LogReset says to forget what you held of a key: it stands for the key's entries up to Seq, which are not all there any more.

## Mirror

```go
type Mirror[T any] struct{ TxMirror[T] }
```

Mirror is a table that mirrors another system, from OpenMirror, by TxMirror's calls, and by a run, whose list comes in parts.

### OpenMirror

```go
func OpenMirror[T any](db *DB, table string, options MirrorOptions) *Mirror[T]
```

OpenMirror is the table name of db mirroring another system, its rows Ts:

	works := sqldb.OpenMirror[Work](db, "works", sqldb.MirrorOptions{Key: []string{"course_id", "id"}, Gone: "gone_at"})
	diff, err := works.Replace(ctx, map[string]any{"course_id": 1}, fetched)

### Mirror.Begin

```go
func (m *Mirror[T]) Begin(scope map[string]any, options ...ReplaceOption) *Run[T]
```

Begin begins a Replace of the scope whose list comes in parts: each Add gives a part, and Commit makes the scope what every part listed, in one write, so that only what no part named is gone. Nothing is sent until the first Add or Commit. A run never committed writes nothing: closed, idle for five minutes, its connection lost or the store closed; defer run.Close(ctx) lets go of one not committed.

	run := works.Begin(map[string]any{"course_id": 1})
	defer run.Close(ctx)
	for page := range pages {
		if err := run.Add(ctx, page); err != nil { … }
	}
	diff, err := run.Commit(ctx)

### Mirror.Diff

```go
func (m *Mirror[T]) Diff(ctx context.Context, scope map[string]any, rows []T, options ...ReplaceOption) (Diff[T], error)
```

Diff is what Replace would change by now, and nothing is written: the same answer, its Tag among it. Show it to a person, and give its Tag back to Replace with IfSame. The list is one message of 64 MiB at most: past it, it fails with a limit, and a narrower scope is the way.

	plan, err := prices.Diff(ctx, scope, list)
	diff, err := prices.Replace(ctx, scope, list, sqldb.IfSame(plan.Tag)) // a conflict if it is another by now

### Mirror.In

```go
func (m *Mirror[T]) In(tx tinystore.InTx) *TxMirror[T]
```

In is the mirror inside a transaction of its database: what its calls write commits with the transaction or not at all, and they see what it wrote. A list of any size is one call there, within the transaction's five seconds, and there is no run, which commits on its own.

	err := db.Tx(ctx, func(tx *sqldb.Tx) error {
		if _, err := prices.In(tx).Replace(ctx, scope, list); err != nil {
			return err
		}
		_, err := tx.Exec(ctx, `update syncs set cursor = ? where shop = ?`, cursor, 1)
		return err
	})

### Mirror.Replace

```go
func (m *Mirror[T]) Replace(ctx context.Context, scope map[string]any, rows []T, options ...ReplaceOption) (Diff[T], error)
```

Replace makes the scope, the rows whose columns hold its values, nil for the whole table, what rows lists: it adds what the table lacks, writes what changed, and deletes, or marks gone, what the list leaves out. A row outside the scope is invalid, and so is one whose key holds a null. Values compare as the table keeps them: 4 given to a text column is "4", and a key's text compares by its unique index's collation. A list, or an answer, past one message goes in the parts of a run, as Begin makes one, and writes in one commit all the same.

### Mirror.Upsert

```go
func (m *Mirror[T]) Upsert(ctx context.Context, rows []T, options ...DeltaOption) (Diff[T], error)
```

Upsert writes what rows adds and changes, a delta of the source's, and marks gone the keys Gone names and no other row, all in one write.

## MirrorOptions

```go
type MirrorOptions struct {
	// Key is the columns that name a row at the source: a unique index or the
	// table's primary key covers them.
	Key []string
	// Gone is a column that marks what the source dropped with the store's
	// time instead of deleting it; empty deletes it.
	Gone string
	// GoneUnit is the unit Gone marks the store's time in: Millis when
	// empty, or Seconds.
	GoneUnit Unit
	// ChangeOn is the columns whose change makes a row changed; every column
	// the rows carry but the key's when nil.
	ChangeOn []string
}
```

MirrorOptions is how a mirror opens: what names a row at the source, what marks it gone, and what makes it changed.

## Option

```go
type Option interface {
	// contains filtered or unexported methods
}
```

Option is how a database opens.

### Backup

```go
func Backup(taken bool) Option
```

Backup says whether backups take the database. Backup(false) keeps its file and the bytes of its files in local/\&lt;name>.db rather than sql/, where no backup looks, open or not, and no node copies it: each node that opens it writes its own. A name lives in one folder: one whose file lies in the other is ErrInvalid, naming both.

### Durability

```go
func Durability(level string) Option
```

Durability is how far a commit of the database goes before it returns: "full" or "os"; the store's own unless given.

### MigrationCopies

```go
func MigrationCopies(newest int) Option
```

MigrationCopies keeps a copy of the database as it was before an open applies migrations that shipped, and of those copies the newest so many: sql/\&lt;name>.before-0007. tinystore migrate \&lt;store> \&lt;database> --take-back takes the database back to the newest, and loses what was written since. Each is a full copy, made while nothing else writes the database; one the disk has no room for is ErrLimit, with nothing applied.

### MigrationFiles

```go
func MigrationFiles(byName map[string]string) Option
```

MigrationFiles are a database's migrations as their text by their names, each its number and what it does; "0001" alone is Invalid.

	sqldb.MigrationFiles(map[string]string{"0001_notes.sql": "create table notes (id text primary key) strict"})

### Migrations

```go
func Migrations(fsys fs.FS) Option
```

Migrations are a database's migrations: the .sql files at the root of fsys, named 0001\_notes.sql, applied in the order of their names and checked at every open. An embed.FS of migrations/\*.sql is fs.Sub(migrations, "migrations").

## Order

```go
type Order struct {
	Column    string
	Direction Direction
}
```

Order is an order a request chooses by name: sqldb.Order{"created\_at", sqldb.Desc}.

## PageAfter

```go
type PageAfter struct {
	// After is the number the page begins after: the last page's Next, or 0
	// for the first kept.
	After int64
	// Limit is the entries at most: 100 when 0, and never more than 1000 or,
	// past the first, a megabyte.
	Limit int
}
```

PageAfter is which page a List reads.

## Past

```go
type Past[T any] struct {
	Row T
	At  time.Time
}
```

Past is a past version of a row: the row as it was, its version with it, and when an edit replaced it.

## Piece

```go
type Piece struct {
	// contains filtered or unexported fields
}
```

Piece is a piece of SQL and the values of its ?s, which are always values and never SQL: SQL makes one, and a call, a batch and a table's query take it.

### And

```go
func And(conditions ...Condition) Piece
```

And is conditions joined with and, in parentheses; an empty and finds everything.

### Has

```go
func Has(name string, value any) Piece
```

Has is a JSON list in column name holding value.

### Ident

```go
func Ident(name string) Piece
```

Ident is a name, quoted, never SQL: a column a request chooses.

### JSON

```go
func JSON(value any) Piece
```

JSON is a value kept as its JSON.

### List

```go
func List[T any](values []T) Piece
```

List is a list for in (...), as one value SQLite reads with json\_each: any length, the same statement.

### Or

```go
func Or(conditions ...Condition) Piece
```

Or is conditions joined with or, in parentheses; an empty or finds nothing.

### SQL

```go
func SQL(text string, values ...any) Piece
```

SQL is a piece of SQL from text and the values of its ?s; a piece or a query in a ?'s place is written in: sqldb.SQL("exists ?", paid).

### Piece.Text

```go
func (p Piece) Text() string
```

Text is the piece's SQL, and Values the values of its ?s.

### Piece.Values

```go
func (p Piece) Values() []any
```

Values are the values of the piece's ?s, as they leave.

## Query

```go
type Query[T any] struct {
	// contains filtered or unexported fields
}
```

Query is a query on a table: a value, each call giving a new one, so that the first stays as it was. All, One, Count, Each and List read; Update and Delete write.

### Select

```go
func Select[R any](q queried, columns string) *Query[R]
```

Select is a query's columns, as SQL text, and the type of the row they make.

### Query.All

```go
func (q *Query[T]) All(ctx context.Context) ([]T, error)
```

All is every row the query reads.

### Query.Count

```go
func (q *Query[T]) Count(ctx context.Context) (int64, error)
```

Count counts every row the conditions match, without the order and the limit.

### Query.Delete

```go
func (q *Query[T]) Delete(ctx context.Context, opts ...EditOption) (Result, error)
```

Delete deletes the rows the conditions match, and says how many it deleted. On a table with a deleted column it marks the live ones instead, with the store's time in the mark's unit, and raises a versioned table's version; IfVersion is Update's.

### Query.DeletedOnly

```go
func (q *Query[T]) DeletedOnly() *Query[T]
```

DeletedOnly is the query of the rows the deleted column marks, and of no other.

### Query.Each

```go
func (q *Query[T]) Each(ctx context.Context) iter.Seq2[T, error]
```

Each is the rows one at a time, as their parts arrive: for more than fits in memory. The server reads them from one snapshot of five seconds at most; ordered by columns by their names, a unique one last, as List is, it reads on past that after the last row it sent, and any other walk fails Limit there. Inside a transaction it reads the rows All does.

### Query.GroupBy

```go
func (q *Query[T]) GroupBy(columns ...string) *Query[T]
```

GroupBy groups the rows by columns, quoted as names.

### Query.Having

```go
func (q *Query[T]) Having(conditions ...Condition) *Query[T]
```

Having is a condition on the groups, as Where takes one.

### Query.Include

```go
func (q *Query[T]) Include(name string, query queried) *Query[T]
```

Include gives each row the rows of another query as a list under name, from the same statement: a field of that name holds them. The query names the row it belongs to in its where, by this table's alias, names its columns with Select, and has a limit, which counts for each row. Every value comes back as it is kept.

### Query.Join

```go
func (q *Query[T]) Join(table any, on any) *Query[T]
```

Join joins a table on a condition as SQL text or a piece of SQL: by its name, "users as u", which reads every row of it, or by its handle, pages.For(viewer), which reads the rows the handle shows. A table with a rule of who sees its rows is joined by its handle, and is Invalid by its name.

### Query.LeftJoin

```go
func (q *Query[T]) LeftJoin(table any, on any) *Query[T]
```

LeftJoin joins a table whose columns may be NULL where no row of it meets the condition.

### Query.Limit

```go
func (q *Query[T]) Limit(rows int) *Query[T]
```

Limit is how many rows the query reads at most.

### Query.List

```go
func (q *Query[T]) List(ctx context.Context, opts ...ListOption) (tinystore.Page[T], error)
```

List is a page after the last row of the one before, by the query's order. An order that ends in a unique column, created\_at then id, never repeats or hides a row whatever is written between two pages; an order whose last column rows share still gives every row once, as long as none of those rows is written between the pages. Next reads the next page, and only of this query; it is "" when no row follows the page.

### Query.Live

```go
func (q *Query[T]) Live() *LiveQuery[T]
```

Live is the query as one whose answer can be asked about later, as the package's Live makes one: its Changes tell its rows apart by the table's primary key, which the select names. One of a transaction, which ends with it, is Invalid at its first call.

### Query.Offset

```go
func (q *Query[T]) Offset(rows int) *Query[T]
```

Offset is how many rows the query skips.

### Query.One

```go
func (q *Query[T]) One(ctx context.Context) (T, bool, error)
```

One is the one row the query reads, and whether it read one; two are Invalid.

### Query.OrderBy

```go
func (q *Query[T]) OrderBy(column any, direction Direction) *Query[T]
```

OrderBy orders the rows by a column, quoted as a name, or by a piece of SQL: OrderBy(sqldb.SQL("lower(title)"), sqldb.Asc).

### Query.Purge

```go
func (q *Query[T]) Purge(ctx context.Context) (Result, error)
```

Purge deletes for good the rows the conditions match of those the query shows: the marked ones of DeletedOnly, or every one of WithDeleted. A query that shows the live rows alone refuses it, so that nothing live is purged by a query that forgot to ask.

### Query.Restore

```go
func (q *Query[T]) Restore(ctx context.Context) (Result, error)
```

Restore clears the mark of the marked rows the conditions match, whichever rows the query shows, and says how many came back; a versioned table's version goes up by one.

### Query.SQL

```go
func (q *Query[T]) SQL() (string, []any, error)
```

SQL is the text and the values the query sends, to read or to log.

### Query.Update

```go
func (q *Query[T]) Update(ctx context.Context, set Set, opts ...EditOption) (Result, error)
```

Update sets columns of the rows the conditions match, and says how many changed. A versioned table's version goes up by one, and with IfVersion the update writes only rows at that version.

### Query.Where

```go
func (q *Query[T]) Where(conditions ...Condition) *Query[T]
```

Where adds conditions with and: equal values, sqldb.Eq{"status": "paid"}, nil as is null and a slice as in (...); or a piece of SQL from sqldb.SQL.

### Query.WithDeleted

```go
func (q *Query[T]) WithDeleted() *Query[T]
```

WithDeleted is the query of every row, those the deleted column marks among them.

## Reader

```go
type Reader struct {
	// contains filtered or unexported fields
}
```

Reader reads several databases in one statement, each by its name as SQL's schema, from [OpenReader](#openreader). All, One, Scalar, Each, Columns and Describe take it as they take a database; a write goes through a database of its own.

### OpenReader

```go
func OpenReader(ctx context.Context, store *tinystore.Store, databases ...*DB) (*Reader, error)
```

OpenReader reads several of the store's databases in one statement, up to ten. It only reads, and no transaction is over two. Each is read as it stood when the statement first read it, which is no one moment of them all.

	both, err := sqldb.OpenReader(ctx, store, lms, university)
	enrolled, err := sqldb.All[Enrolled](ctx, both, `
		select e.user_id, c.title from lms.enrolments e
		join university.courses c on c.id = e.course_id where e.user_id = ?`, userID)

A name SQL reads as something else is quoted, "my-app".notes. Open it once, beside the databases.

## ReplaceOption

```go
type ReplaceOption func(*guard)
```

ReplaceOption guards a Replace.

### IfSame

```go
func IfSame(tag string) ReplaceOption
```

IfSame writes one difference and no other, by the Tag of what Diff answered: when what the Replace would change is another by now, it fails with a conflict and writes nothing.

### MinKept

```go
func MinKept(fraction float64) ReplaceOption
```

MinKept writes nothing, and answers Suspect, when the list would leave fewer than fraction of the scope's live rows live.

## Result

```go
type Result struct {
	Changes         int64
	LastInsertRowid int64
}
```

Result is what a write changed: the rows, and SQLite's rowid of the row it inserted, 0 when none.

## Row

```go
type Row = map[string]any
```

Row is a row as SQLite gave it, by its columns' names.

## RowChange

```go
type RowChange struct {
	Table string
	// Key is the values of its primary key in the key's order, or its rowid
	// in a table without one.
	Key []any
	Op  RowOp
	// Before is the columns an update changes as they are, or the whole row
	// a delete takes; nil for an insert.
	Before Row
	// After is the same columns as they would be, or the whole row an insert
	// adds; nil for a delete.
	After Row
}
```

RowChange is what a transaction would do to one row.

## RowOp

```go
type RowOp string
```

RowOp is whether a row is added, changed or gone: "insert", "update" or "delete".

### RowInsert

```go
const (
	RowInsert RowOp = "insert"
	RowUpdate RowOp = "update"
	RowDelete RowOp = "delete"
)
```

## Run

```go
type Run[T any] struct {
	// contains filtered or unexported fields
}
```

Run is a mirror's Replace whose list comes in parts, from Begin. Its parts wait on the server, outside the table, until Commit. A run is its connection's: every call of it goes on the one it began on, never again on another, since another holds none of its parts.

### Run.Add

```go
func (r *Run[T]) Add(ctx context.Context, rows []T) error
```

Add gives a part of the list: rows of the first part's shape, inside the scope, each key once in the whole run. A part past one message goes as several. A part the server refuses ends the run.

### Run.Close

```go
func (r *Run[T]) Close(ctx context.Context) error
```

Close lets go of a run not committed, which writes nothing; after Commit, or before anything was sent, it sends nothing.

### Run.Commit

```go
func (r *Run[T]) Commit(ctx context.Context) (Diff[T], error)
```

Commit makes the scope what every part listed, in one write, and answers what changed.

## Runner

```go
type Runner interface {
	// contains filtered or unexported methods
}
```

Runner reads and writes a database: the database itself, or a transaction of it.

## Seen

```go
type Seen[T any] struct {
	Rows []T
	// Tag is a digest of the answer's rows, columns and order, as text: the
	// same for the same answer everywhere.
	Tag string
}
```

Seen is an answer of a live query: its rows, and the tag that says later whether this is the answer still.

## Set

```go
type Set map[string]any
```

Set is the columns an update sets: values, or pieces of SQL.

## Skipped

```go
type Skipped struct {
	Table string
	// Key is the values of its primary key in the key's order, or its rowid
	// in a table without one.
	Key []any
	// Columns are those somebody changed since; none when the row as a whole
	// cannot go back: another holds its key or a unique value of it, other
	// rows refer to it, or the row it refers to is gone.
	Columns []string
}
```

Skipped is a row that an undo left, or left in part, as others made it since.

## Source

```go
type Source interface {
	// contains filtered or unexported methods
}
```

Source is what Columns and Describe read: a database, or a reader of several.

## Statement

```go
type Statement = Piece
```

Statement is a write of a batch: a piece of SQL, or a queue's Adding.

## Table

```go
type Table[T any] struct {
	*Query[T]
	// contains filtered or unexported fields
}
```

Table is a table: its queries, and its rows' inserts and upserts. Its rows are T, a struct whose fields are the table's columns.

### OpenTable

```go
func OpenTable[T any](r Runner, name string, opts ...TableOption) *Table[T]
```

OpenTable is a table of a database, or of a transaction of it, "orders" or "orders as o", typed where it opens. It costs nothing until its first call.

	tasks := sqldb.OpenTable[Task](db, "tasks", sqldb.Deleted("deleted_at"), sqldb.Version("version"))

### Table.All

```go
func (q Table[T]) All(ctx context.Context) ([]T, error)
```

All is every row the query reads.

### Table.Count

```go
func (q Table[T]) Count(ctx context.Context) (int64, error)
```

Count counts every row the conditions match, without the order and the limit.

### Table.Delete

```go
func (q Table[T]) Delete(ctx context.Context, opts ...EditOption) (Result, error)
```

Delete deletes the rows the conditions match, and says how many it deleted. On a table with a deleted column it marks the live ones instead, with the store's time in the mark's unit, and raises a versioned table's version; IfVersion is Update's.

### Table.DeletedOnly

```go
func (q Table[T]) DeletedOnly() *Query[T]
```

DeletedOnly is the query of the rows the deleted column marks, and of no other.

### Table.Each

```go
func (q Table[T]) Each(ctx context.Context) iter.Seq2[T, error]
```

Each is the rows one at a time, as their parts arrive: for more than fits in memory. The server reads them from one snapshot of five seconds at most; ordered by columns by their names, a unique one last, as List is, it reads on past that after the last row it sent, and any other walk fails Limit there. Inside a transaction it reads the rows All does.

### Table.GroupBy

```go
func (q Table[T]) GroupBy(columns ...string) *Query[T]
```

GroupBy groups the rows by columns, quoted as names.

### Table.Having

```go
func (q Table[T]) Having(conditions ...Condition) *Query[T]
```

Having is a condition on the groups, as Where takes one.

### Table.History

```go
func (t *Table[T]) History(ctx context.Context, key ...any) ([]Past[T], error)
```

History is the past versions of the row under key, the newest first, from the table the option History names: each the row as it was, as All reads one, and when an edit replaced it. The key is the primary key's value, or the values of a key of several columns in its order: History(ctx, 7, "a"). The row as it is now is not among them, nor need it be there: a marked row's history reads on.

### Table.In

```go
func (t *Table[T]) In(tx tinystore.InTx) *Table[T]
```

In is the table inside a transaction of its database, with everything it was opened with, its deleted column and its rule among them, which OpenTable on the transaction would have to be told again: what it writes commits with the transaction or not at all, and it reads what the transaction wrote.

	err := db.Tx(ctx, func(tx *sqldb.Tx) error {
		_, err := tasks.In(tx).Where(sqldb.Eq{"list": 4}).Delete(ctx)
		return err
	})

### Table.Include

```go
func (q Table[T]) Include(name string, query queried) *Query[T]
```

Include gives each row the rows of another query as a list under name, from the same statement: a field of that name holds them. The query names the row it belongs to in its where, by this table's alias, names its columns with Select, and has a limit, which counts for each row. Every value comes back as it is kept.

### Table.Insert

```go
func (t *Table[T]) Insert(ctx context.Context, row T) (T, error)
```

Insert inserts a row and gives it back as the file keeps it: the defaults and the generated columns the database filled. On a versioned table the row starts at version 0, whatever it gives for the column.

### Table.InsertMany

```go
func (t *Table[T]) InsertMany(ctx context.Context, rows []T) ([]T, error)
```

InsertMany inserts rows of one shape as one write, all of them or none, and gives them back as the file keeps them.

### Table.Join

```go
func (q Table[T]) Join(table any, on any) *Query[T]
```

Join joins a table on a condition as SQL text or a piece of SQL: by its name, "users as u", which reads every row of it, or by its handle, pages.For(viewer), which reads the rows the handle shows. A table with a rule of who sees its rows is joined by its handle, and is Invalid by its name.

### Table.LeftJoin

```go
func (q Table[T]) LeftJoin(table any, on any) *Query[T]
```

LeftJoin joins a table whose columns may be NULL where no row of it meets the condition.

### Table.Limit

```go
func (q Table[T]) Limit(rows int) *Query[T]
```

Limit is how many rows the query reads at most.

### Table.List

```go
func (q Table[T]) List(ctx context.Context, opts ...ListOption) (tinystore.Page[T], error)
```

List is a page after the last row of the one before, by the query's order. An order that ends in a unique column, created\_at then id, never repeats or hides a row whatever is written between two pages; an order whose last column rows share still gives every row once, as long as none of those rows is written between the pages. Next reads the next page, and only of this query; it is "" when no row follows the page.

### Table.Live

```go
func (q Table[T]) Live() *LiveQuery[T]
```

Live is the query as one whose answer can be asked about later, as the package's Live makes one: its Changes tell its rows apart by the table's primary key, which the select names. One of a transaction, which ends with it, is Invalid at its first call.

### Table.Name

```go
func (t *Table[T]) Name() string
```

Name is the table's name.

### Table.Offset

```go
func (q Table[T]) Offset(rows int) *Query[T]
```

Offset is how many rows the query skips.

### Table.One

```go
func (q Table[T]) One(ctx context.Context) (T, bool, error)
```

One is the one row the query reads, and whether it read one; two are Invalid.

### Table.OrderBy

```go
func (q Table[T]) OrderBy(column any, direction Direction) *Query[T]
```

OrderBy orders the rows by a column, quoted as a name, or by a piece of SQL: OrderBy(sqldb.SQL("lower(title)"), sqldb.Asc).

### Table.Purge

```go
func (q Table[T]) Purge(ctx context.Context) (Result, error)
```

Purge deletes for good the rows the conditions match of those the query shows: the marked ones of DeletedOnly, or every one of WithDeleted. A query that shows the live rows alone refuses it, so that nothing live is purged by a query that forgot to ask.

### Table.Restore

```go
func (q Table[T]) Restore(ctx context.Context) (Result, error)
```

Restore clears the mark of the marked rows the conditions match, whichever rows the query shows, and says how many came back; a versioned table's version goes up by one.

### Table.SQL

```go
func (q Table[T]) SQL() (string, []any, error)
```

SQL is the text and the values the query sends, to read or to log.

### Table.Update

```go
func (q Table[T]) Update(ctx context.Context, set Set, opts ...EditOption) (Result, error)
```

Update sets columns of the rows the conditions match, and says how many changed. A versioned table's version goes up by one, and with IfVersion the update writes only rows at that version.

### Table.Upsert

```go
func (t *Table[T]) Upsert(ctx context.Context, row T, opts ...UpsertOption) (Result, error)
```

Upsert inserts a row, or, when the columns Conflict names are taken, sets the columns Update names on the row that holds them, when that row meets Where: its Changes is 0 when Where kept it. On a table with a deleted column the update clears a row's mark, since the row came back, and on a versioned one it raises the version.

### Table.UpsertMany

```go
func (t *Table[T]) UpsertMany(ctx context.Context, rows []T, opts ...UpsertOption) (Result, error)
```

UpsertMany upserts rows of one shape as one statement, all of them or none, each as Upsert does one: its Changes is the rows it wrote, without those whose key Where kept. SQLite refuses a list that holds one key twice.

### Table.Where

```go
func (q Table[T]) Where(conditions ...Condition) *Query[T]
```

Where adds conditions with and: equal values, sqldb.Eq{"status": "paid"}, nil as is null and a slice as in (...); or a piece of SQL from sqldb.SQL.

### Table.WithDeleted

```go
func (q Table[T]) WithDeleted() *Query[T]
```

WithDeleted is the query of every row, those the deleted column marks among them.

## TableChange

```go
type TableChange struct {
	// Seq is its number: 1, 2, 3 … of this table, in the order of the commits.
	Seq int64
	// Op is insert, update or delete.
	Op string
	// Key is the row's primary key: a value, or a []any of them for a key of
	// several columns.
	Key any
	// Reset says to read the table again: the changes after Seq follow.
	Reset bool
}
```

TableChange is a change of one row of a table, or, with Reset, that the changes asked about are not all there any more.

## TableChangePage

```go
type TableChangePage struct {
	Items []TableChange
	// Next is the next page's After; 0 once this holds the newest change.
	Next int64
	// Newest is the number of the newest change as the page was read.
	Newest int64
	// Reset says that changes asked about are gone: read the table again.
	// Items are those after the number it holds; nil when none are gone.
	Reset *int64
}
```

TableChangePage is a page of a table's changes, in their order.

## TableChanges

```go
type TableChanges struct {
	// contains filtered or unexported fields
}
```

TableChanges is every row of a table written since its changes were first read, by any statement, trigger or process, from OpenChanges.

### OpenChanges

```go
func OpenChanges(db *DB, table string, options LogOptions) *TableChanges
```

OpenChanges is what is written of a table of db, kept from its first read on: what happened to each row and its primary key, in the order of the commits. It puts three triggers on the table, which stay until DropChanges.

	orders := sqldb.OpenChanges(db, "orders", sqldb.LogOptions{Keep: 7 * 24 * time.Hour})
	for change, err := range orders.Tail(ctx, cursor) { … } // change.Seq, change.Op, change.Key

### TableChanges.List

```go
func (t *TableChanges) List(ctx context.Context, page PageAfter) (TableChangePage, error)
```

List is a page of the changes after a number, without waiting for more: go on with the page's Next.

### TableChanges.Table

```go
func (t *TableChanges) Table() string
```

Table is the table's name.

### TableChanges.Tail

```go
func (t *TableChanges) Tail(ctx context.Context, after int64) iter.Seq2[TableChange, error]
```

Tail is the changes after the number after, 0 for the first kept, and then each as its commit makes it. The loop never ends by itself: it waits for the next until it is left, ctx ends or the store closes. First comes one with Reset where the changes after after are not all there any more: read the table again.

## TableOption

```go
type TableOption interface {
	// contains filtered or unexported methods
}
```

TableOption is how a table opens: Deleted, Version, History.

### Deleted

```go
func Deleted(column string, unit ...Unit) TableOption
```

Deleted marks a row deleted rather than deleting it: column, a nullable integer, holds when, by the store's clock, in milliseconds, or in seconds with sqldb.Deleted("deleted\_at", sqldb.Seconds). Every query and write of the table passes the marked rows by, unless WithDeleted or DeletedOnly asks for them, and Delete marks rather than deletes.

### Version

```go
func Version(column string) TableOption
```

Version counts a row's versions in column, an integer, not null, default 0: every update of the table raises it by one, and an edit with IfVersion writes only rows at the version it names.

## Tailed

```go
type Tailed[T any] struct {
	LogEntry[T]
	Reset *LogReset[T]
}
```

Tailed is what a log's Tail gives: an entry, or, where Reset is not nil, what stands for the entries that are not there any more.

## Tx

```go
type Tx struct {
	// contains filtered or unexported fields
}
```

Tx is a database's transaction, from db.Tx. Its reads see its writes, a call that fails leaves it as it was before the call, and its calls go one at a time, in order. A bucket, a queue, a mirror or a channel takes it in with In: bucket.In(tx), and what they write commits with the rows.

### Tx.Exec

```go
func (tx *Tx) Exec(ctx context.Context, text string, args ...any) (Result, error)
```

Exec runs a write in the transaction.

### Tx.ExpectSame

```go
func (tx *Tx) ExpectSame(ctx context.Context, query AnyLiveQuery, tag string) error
```

ExpectSame fails Conflict when a live query's answer is another now than the one tag is of, its own Read's or one a browser sent back: the query runs again here, where nothing can change it before the commit, and sees what the transaction wrote so far. Returned out of the function, it rolls the transaction back.

	err = db.Tx(ctx, func(tx *sqldb.Tx) error {
		if err := tx.ExpectSame(ctx, tree, seen.Tag); err != nil {
			return err
		}
		_, err := tx.Exec(ctx, "delete from pages where id = ?", id)
		return err
	})

### Tx.Undoable

```go
func (tx *Tx) Undoable(ctx context.Context, keep time.Duration) (string, error)
```

Undoable has everything the transaction changes from here on be taken back for as long as keep says, by db.Undo with the id it gives: by any statement, a batch, a trigger or a cascade, in every table of rows. Asked twice in a transaction, it gives the same id, kept for the longer of the two.

	var undo string
	err := db.Tx(ctx, func(tx *sqldb.Tx) (err error) {
		if undo, err = tx.Undoable(ctx, time.Hour); err != nil {
			return err
		}
		_, err = tx.Exec(ctx, "update tasks set status = 'done' where list = ?", 4)
		return err
	})

## TxLog

```go
type TxLog[T any] struct {
	// contains filtered or unexported fields
}
```

TxLog is what a log can do inside a transaction of its database too, from In: its appends and its deletes, which there commit with the rows or not at all. Every Log has them.

### TxLog.Append

```go
func (l *TxLog[T]) Append(ctx context.Context, key any, value T) (int64, error)
```

Append appends value under key, text or an integer, and gives its number, the next after the key's newest. Appends made at once share a commit, and a number a transaction's rollback gives back is the next append's.

### TxLog.AppendIfSeq

```go
func (l *TxLog[T]) AppendIfSeq(ctx context.Context, key any, value T, seq int64) (int64, error)
```

AppendIfSeq appends only while the key's newest entry is the one numbered seq, 0 for none yet: a Conflict when somebody was first.

### TxLog.Delete

```go
func (l *TxLog[T]) Delete(ctx context.Context, key any) (bool, error)
```

Delete deletes every entry of a key and its state in one commit, and says whether it had any: for a page that is deleted, or a person who asks. A reader of the key, one that holds its newest entry too, is given a Reset with no State. The delete takes that number, and what is appended next goes on after it. The key's name and that number stay, so that no number is given twice.

### TxLog.Name

```go
func (l *TxLog[T]) Name() string
```

Name is the log's name.

## TxMirror

```go
type TxMirror[T any] struct {
	// contains filtered or unexported fields
}
```

TxMirror is what a mirror can do inside a transaction of its database too, from In: its Replace takes the source's list of a scope and its Upsert a change of some rows, and each answers what was added, changed and gone. A row the list gives as it is held is not written at all. Every Mirror has them.

### TxMirror.Diff

```go
func (m *TxMirror[T]) Diff(ctx context.Context, scope map[string]any, rows []T, options ...ReplaceOption) (Diff[T], error)
```

Diff is what Replace would change by now, and nothing is written: the same answer, its Tag among it. Show it to a person, and give its Tag back to Replace with IfSame. The list is one message of 64 MiB at most: past it, it fails with a limit, and a narrower scope is the way.

	plan, err := prices.Diff(ctx, scope, list)
	diff, err := prices.Replace(ctx, scope, list, sqldb.IfSame(plan.Tag)) // a conflict if it is another by now

### TxMirror.Replace

```go
func (m *TxMirror[T]) Replace(ctx context.Context, scope map[string]any, rows []T, options ...ReplaceOption) (Diff[T], error)
```

Replace makes the scope, the rows whose columns hold its values, nil for the whole table, what rows lists: it adds what the table lacks, writes what changed, and deletes, or marks gone, what the list leaves out. A row outside the scope is invalid, and so is one whose key holds a null. Values compare as the table keeps them: 4 given to a text column is "4", and a key's text compares by its unique index's collation. A list, or an answer, past one message goes in the parts of a run, as Begin makes one, and writes in one commit all the same.

### TxMirror.Upsert

```go
func (m *TxMirror[T]) Upsert(ctx context.Context, rows []T, options ...DeltaOption) (Diff[T], error)
```

Upsert writes what rows adds and changes, a delta of the source's, and marks gone the keys Gone names and no other row, all in one write.

## UndoOption

```go
type UndoOption interface {
	// contains filtered or unexported methods
}
```

UndoOption is an option of db.Undo.

### IfUnchanged

```go
func IfUnchanged() UndoOption
```

IfUnchanged has an undo take back all of it or none: it fails Conflict, and changes nothing, when anything was changed since.

## Undone

```go
type Undone struct {
	// Undone is the rows that went back, in whole or in some of their columns.
	Undone int64
	// Skipped is what stayed, since somebody changed it after the transaction
	// did.
	Skipped []Skipped
	// Redo takes this undo back in its turn, given to db.Undo; empty when it
	// changed nothing, as the second undo of one id does.
	Redo string
}
```

Undone is what an undo took back.

## Unit

```go
type Unit string
```

Unit is what a mark's number counts since 1970: Seconds, as SQLite's unixepoch() gives them, or Millis.

### Millis

```go
const (
	Millis  Unit = "ms"
	Seconds Unit = "s"
)
```

The units a mark keeps the store's time in.

## UpsertOption

```go
type UpsertOption interface {
	// contains filtered or unexported methods
}
```

UpsertOption is what an upsert says: the columns whose taken values make it an update, the columns that update sets, and the condition the row that holds them must meet.

### Conflict

```go
func Conflict(columns ...string) UpsertOption
```

Conflict names the columns whose values, when taken, make an upsert an update.

### Update

```go
func Update(columns ...string) UpsertOption
```

Update names the columns an upsert's update sets from the row.

### Where

```go
func Where(c Condition) UpsertOption
```

Where is the condition the row that holds an upsert's key must meet, its owner's, so that an id from a request changes nothing of another's row.

## VisibleTable

```go
type VisibleTable[T, W any] struct {
	// contains filtered or unexported fields
}
```

VisibleTable is a table some of whose rows only some may see, from sqldb.Visible. It has no calls of its own: For gives the table as somebody sees it, and Unscoped every row, so a query that forgot to say who asks does not compile.

### Visible

```go
func Visible[T, W any](table *Table[T], rule func(who W) Condition) *VisibleTable[T, W]
```

Visible says which rows of a table somebody may see: a condition on the table's rows, written for who asks. Every query and write of the table that For gives keeps to it, and so does a join, an include and the history of that table. SQL written by hand is not rewritten.

	pages := sqldb.Visible(sqldb.OpenTable[Page](db, "pages", sqldb.Deleted("deleted_at")),
		func(who Viewer) sqldb.Condition {
			if who.Editor {
				return sqldb.SQL("1") // every row
			}
			return sqldb.SQL("opens_at is null or opens_at <= ?", time.Now().UnixMilli())
		})
	rows, err := pages.For(viewer).Where(sqldb.Eq{"book": book}).All(ctx)
	all, err := pages.Unscoped().Count(ctx) // a job's, said out loud

The rule names the table's columns plainly, or by the table's own name, pages.book, where a subquery of its own needs it. One that gives nothing, nil, an empty Eq or an empty text, is Invalid at every call, and never every row: a rule that shows every row is sqldb.SQL("1").

### VisibleTable.For

```go
func (v *VisibleTable[T, W]) For(who W) *Table[T]
```

For is the table as who sees it. A row they may not see is not there: no query finds or counts it, and an Update, a Delete, a Restore, a Purge and an upsert's update leave it as it is. An Insert is not asked about: it changes no row that is there, and gives back the row it wrote, one who may not see among them. The rule is asked here, once, a time in it too: make a table for each request.

### VisibleTable.In

```go
func (v *VisibleTable[T, W]) In(tx tinystore.InTx) *VisibleTable[T, W]
```

In is the table inside a transaction of its database, pages.In(tx), its rule with it: what Table's In is.

### VisibleTable.Name

```go
func (v *VisibleTable[T, W]) Name() string
```

Name is the table's name.

### VisibleTable.Unscoped

```go
func (v *VisibleTable[T, W]) Unscoped() *Table[T]
```

Unscoped is the table with every row, whoever may see it: a job's, an export's, an administrator's.

<!-- Generated by `bun run reference` in web/ from sdk/go/sqldb/. Edit the doc comments there, not this file. -->
