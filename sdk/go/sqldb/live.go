package sqldb

import (
	"context"
	"iter"
	"time"

	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// LiveQuery is a query whose answer can be asked about later, from Live or a
// table's query: its Read gives the rows with a tag, IsCurrent says whether
// a tag's answer stands, and Changes waits for what changes of it, whichever
// statement, batch, job or process wrote.
type LiveQuery[T any] struct {
	db        *DB
	statement Piece
	read      func(got answered) ([]T, error)
	// table is the table whose primary key names a row when no key is given.
	table string
	err   error
}

// AnyLiveQuery is a live query whatever its rows are read into: a *LiveQuery.
type AnyLiveQuery interface {
	// asks is the database it reads and its statement, or why it is refused.
	asks() (*DB, Piece, error)
}

func (l *LiveQuery[T]) asks() (*DB, Piece, error) { return l.db, l.statement, l.err }

// Seen is an answer of a live query: its rows, and the tag that says later
// whether this is the answer still.
type Seen[T any] struct {
	Rows []T
	// Tag is a digest of the answer's rows, columns and order, as text: the
	// same for the same answer everywhere.
	Tag string
}

// Change is what changed of a live query's answer since the change before
// it.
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

// ChangesOption is how a live query's changes open: Key and Since.
type ChangesOption interface{ changes(*changesOptions) }

type changesOptions struct {
	key   []string
	since *string
	// opened says a stream opened once: one lost after it goes on over another.
	opened bool
}

type keyOption []string

// Key is the column whose value names one row of the answer, or the columns
// that do together: a table's query knows its primary key.
func Key(columns ...string) ChangesOption { return keyOption(columns) }

func (k keyOption) changes(o *changesOptions) { o.key = k }

type sinceOption string

// Since is the tag of the answer you hold already, from a Read or the last
// change: nothing comes first while that is the answer still.
func Since(tag string) ChangesOption { return sinceOption(tag) }

func (s sinceOption) changes(o *changesOptions) {
	tag := string(s)
	o.since = &tag
}

// Live is a query of db whose answer can be asked about later, its rows Ts:
//
//	tree := sqldb.Live[Page](db, "select id, title from pages where space = ? order by id", space)
//	seen, err := tree.Read(ctx)
//	for change, err := range tree.Changes(ctx, sqldb.Key("id"), sqldb.Since(seen.Tag)) { … }
func Live[T any](db *DB, text string, args ...any) *LiveQuery[T] {
	statement := statementOf(text, args)
	return &LiveQuery[T]{db: db, statement: statement, read: readAll[T], err: statement.err}
}

// Live is the query as one whose answer can be asked about later, as the
// package's Live makes one: its Changes tell its rows apart by the table's
// primary key, which the select names. One of a transaction, which ends
// with it, is Invalid at its first call.
func (q *Query[T]) Live() *LiveQuery[T] {
	statement := render(q.parts)
	live := &LiveQuery[T]{statement: statement, read: q.read, table: q.parts.table, err: statement.err}
	db, ok := q.runner.(*DB)
	if !ok && live.err == nil {
		live.err = q.refusal("a live query of a transaction, which ends with it: make it of the database")
	}
	live.db = db
	return live
}

// Read is the answer as it stands: its rows, and the tag that says later
// whether it is the answer still.
func (l *LiveQuery[T]) Read(ctx context.Context) (Seen[T], error) {
	if l.err != nil {
		return Seen[T]{}, l.err
	}
	parts, err := l.db.download(ctx, l.statement, wire.MethodSqlLiveRead, l.asked(""))
	if err != nil {
		return Seen[T]{}, err
	}
	var got answered
	var tag string
	for _, body := range parts {
		var part wire.SqlSeen
		if err := core.Decode(body, &part); err != nil {
			return Seen[T]{}, err
		}
		if got.columns == nil {
			got.columns = part.Rows.Columns
		}
		for _, row := range part.Rows.Rows {
			got.rows = append(got.rows, row)
		}
		if part.Tag != "" {
			tag = part.Tag
		}
	}
	rows, err := l.read(got)
	return Seen[T]{Rows: rows, Tag: tag}, err
}

// IsCurrent is whether the answer is still the one tag is of: the query runs
// again, and sends no row.
func (l *LiveQuery[T]) IsCurrent(ctx context.Context, tag string) (bool, error) {
	if l.err != nil {
		return false, l.err
	}
	var current wire.SqlCurrent
	err := l.db.store.Link.Run(ctx, core.Reading, func(c *core.Connection) error {
		handle, err := l.db.handle(ctx, c)
		if err != nil {
			return err
		}
		answer, err := c.Session.Call(ctx, wire.MethodSqlLiveCurrent, l.asked(tag)(handle))
		if err != nil {
			return err
		}
		return core.Decode(answer, &current)
	})
	return current.Same, err
}

func (l *LiveQuery[T]) asked(tag string) func(handle uint64) []byte {
	return func(handle uint64) []byte {
		return wire.Encode(&wire.SqlLive{Handle: handle, Text: l.statement.text, Values: l.statement.values, Tag: tag})
	}
}

// Changes is what changes of the answer: first the whole of it with Reset,
// unless Since is its tag, then a change for each commit that moved it,
// those of a burst as one. The next is computed only once its turn of the
// loop comes, so a slow reader gets fewer and larger ones. The loop waits
// for as long as it takes, goes on over a lost connection from the last
// tag, and ends when it is left, when ctx ends or when the store closes. A
// server that cannot be reached again ends it with a closed error: call it
// once more with the last tag.
//
//	for change, err := range tree.Changes(ctx, sqldb.Key("id"), sqldb.Since(tag)) {
//		if err != nil {
//			return err
//		}
//		send(change)
//	}
func (l *LiveQuery[T]) Changes(ctx context.Context, opts ...ChangesOption) iter.Seq2[Change[T], error] {
	var o changesOptions
	for _, opt := range opts {
		opt.changes(&o)
	}
	return func(yield func(Change[T], error) bool) {
		if l.err != nil {
			yield(Change[T]{}, l.err)
			return
		}
		for {
			more, err := l.follow(ctx, &o, yield)
			if !more {
				return
			}
			if lost, _ := core.IsConnectionLost(err); o.opened && (lost || core.KindOf(err) == core.Unavailable) {
				continue
			}
			yield(Change[T]{}, err)
			return
		}
	}
}

// follow reads one stream's changes into yield, o's since the last one's
// tag: whether the loop goes on, and the error that ended the stream.
func (l *LiveQuery[T]) follow(ctx context.Context, o *changesOptions, yield func(Change[T], error) bool) (bool, error) {
	stream, err := l.opened(ctx, o)
	if err != nil {
		return !l.db.closing(), err
	}
	o.opened = true
	forget := l.db.store.OnClose(core.StopFollowers, func() { stream.CancelAndWait(2 * time.Second) })
	defer forget()
	defer stream.Cancel()
	for {
		change, size, err := l.next(ctx, stream)
		if err != nil {
			return ctx.Err() == nil && !l.db.closing(), err
		}
		if change == nil {
			return false, nil
		}
		o.since = &change.Tag
		if !yield(*change, nil) {
			return false, nil
		}
		// the program asks for the next: only now does the server look for it
		stream.GiveBack(size)
	}
}

func (l *LiveQuery[T]) opened(ctx context.Context, o *changesOptions) (*core.Stream, error) {
	var stream *core.Stream
	err := l.db.store.Link.Run(ctx, core.Reading, func(c *core.Connection) error {
		handle, err := l.db.handle(ctx, c)
		if err != nil {
			return err
		}
		asked := wire.SqlChanges{Handle: handle, Text: l.statement.text, Values: l.statement.values, Key: o.key, Since: o.since}
		if len(o.key) == 0 {
			asked.Table = l.table
		}
		opening, err := c.Session.Open(ctx, wire.MethodSqlLiveChanges, wire.Encode(&asked), true)
		if err != nil {
			return err
		}
		if _, err := opening.Next(ctx); err != nil {
			opening.Cancel()
			return err
		}
		stream = opening
		return nil
	})
	return stream, err
}

// next is the next change, its parts joined, and the bytes of its last; none
// once the store closed.
func (l *LiveQuery[T]) next(ctx context.Context, stream *core.Stream) (*Change[T], int, error) {
	var columns []string
	var added, changed, gone [][]any
	for {
		event, err := stream.Next(ctx)
		if err != nil || event.End {
			return nil, 0, err
		}
		var part wire.SqlChange
		if err := core.Decode(event.Body, &part); err != nil {
			return nil, 0, err
		}
		if columns == nil {
			columns = part.Columns
		}
		added, changed, gone = joinedRows(added, part.Added), joinedRows(changed, part.Changed), joinedRows(gone, part.Gone)
		if part.More {
			stream.GiveBack(len(event.Body))
			continue
		}
		change := Change[T]{Reset: part.Reset, Tag: part.Tag}
		if change.Added, err = l.read(answered{columns, added}); err != nil {
			return nil, 0, err
		}
		if change.Changed, err = l.read(answered{columns, changed}); err != nil {
			return nil, 0, err
		}
		for _, key := range gone {
			if len(key) == 1 {
				change.Gone = append(change.Gone, key[0])
			} else {
				change.Gone = append(change.Gone, key)
			}
		}
		return &change, len(event.Body), nil
	}
}

func joinedRows(rows [][]any, more [][]wire.Cell) [][]any {
	for _, row := range more {
		rows = append(rows, row)
	}
	return rows
}

// closing is whether the store is closing, which ends what a loop follows.
func (db *DB) closing() bool {
	select {
	case <-db.store.Closing():
		return true
	default:
		return false
	}
}

// ExpectSame fails Conflict when a live query's answer is another now than
// the one tag is of, its own Read's or one a browser sent back: the query
// runs again here, where nothing can change it before the commit, and sees
// what the transaction wrote so far. Returned out of the function, it rolls
// the transaction back.
//
//	err = db.Tx(ctx, func(tx *sqldb.Tx) error {
//		if err := tx.ExpectSame(ctx, tree, seen.Tag); err != nil {
//			return err
//		}
//		_, err := tx.Exec(ctx, "delete from pages where id = ?", id)
//		return err
//	})
func (tx *Tx) ExpectSame(ctx context.Context, query AnyLiveQuery, tag string) error {
	db, statement, err := query.asks()
	if err != nil {
		return err
	}
	if db != tx.db {
		return core.Mistake(core.ReasonTxOtherFile, "%s: an answer of another database, expected in its transaction", tx.db.describe)
	}
	asked := wire.SqlExpect{Text: statement.text, Values: statement.values, Tag: tag}
	_, err = tx.nested(ctx, wire.MethodSqlLiveExpect, wire.Encode(&asked))
	return err
}
