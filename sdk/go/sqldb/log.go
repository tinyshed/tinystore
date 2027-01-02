package sqldb

import (
	"context"
	"encoding/json"
	"iter"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// LogEntry is an entry of a log.
type LogEntry[T any] struct {
	// Seq is its number among the entries of its key: 1, 2, 3 …, with never a
	// hole.
	Seq   int64
	Value T
	// At is when it was appended, by the store's clock.
	At time.Time
}

// LogReset says to forget what you held of a key: it stands for the key's
// entries up to Seq, which are not all there any more.
type LogReset[T any] struct {
	// Seq is the number after which entries follow.
	Seq int64
	// State is what Compact made of the entries up to Seq; nil where Keep
	// dropped them or Delete deleted them.
	State *T
}

// Tailed is what a log's Tail gives: an entry, or, where Reset is not nil,
// what stands for the entries that are not there any more.
type Tailed[T any] struct {
	LogEntry[T]
	Reset *LogReset[T]
}

// LogPage is a page of a key's entries, in their order.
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

// LogOptions is how a log or a table's changes open.
type LogOptions struct {
	// Keep is how long an entry is kept: the log's own, kept in the file; for
	// ever until an open says.
	Keep time.Duration
}

func (o LogOptions) keep() *uint64 {
	if o.Keep == 0 {
		return nil
	}
	keep := uint64(max(o.Keep.Milliseconds(), 0))
	return &keep
}

// PageAfter is which page a List reads.
type PageAfter struct {
	// After is the number the page begins after: the last page's Next, or 0
	// for the first kept.
	After int64
	// Limit is the entries at most: 100 when 0, and never more than 1000 or,
	// past the first, a megabyte.
	Limit int
}

func (p PageAfter) limit() uint64 {
	if p.Limit <= 0 {
		return 100
	}
	return uint64(p.Limit)
}

// TxLog is what a log can do inside a transaction of its database too, from
// In: its appends and its deletes, which there commit with the rows or not at
// all. Every Log has them.
type TxLog[T any] struct {
	db       *DB
	name     string
	describe string
	opener   *core.Opener
	via      core.Via
	// err is what In refused, which every call answers
	err error
}

// Log is an append-only log of values by key, from OpenLog: an entry is never
// changed, each key numbers its own from 1, and a reader follows one from any
// number on. It appends and deletes by TxLog's calls.
type Log[T any] struct{ TxLog[T] }

// OpenLog is a log of values by key kept in db's file, its values Ts: kept as
// JSON, and []byte as its bytes. It costs nothing until its first call.
//
//	edits := sqldb.OpenLog[Edit](db, "edits", sqldb.LogOptions{Keep: 30 * 24 * time.Hour})
//	seq, err := edits.Append(ctx, pageID, edit)
//	for each, err := range edits.Tail(ctx, pageID, seq) { … }
func OpenLog[T any](db *DB, name string, options LogOptions) *Log[T] {
	open := func(handle uint64) []byte {
		return wire.Encode(&wire.SqlLogOpen{Handle: handle, Log: name, Keep: options.keep()})
	}
	opener := db.keep(wire.MethodSqlLogOpen, open(0), func(ctx context.Context, c *core.Connection) ([]byte, error) {
		handle, err := db.handle(ctx, c)
		return open(handle), err
	})
	return &Log[T]{TxLog[T]{db: db, name: name, describe: db.describe + ": log " + name, opener: opener, via: db.via()}}
}

// DropLog drops the log name with every entry of it, and says whether there
// was one.
func (db *DB) DropLog(ctx context.Context, name string) (bool, error) {
	return db.dropped(ctx, wire.MethodSqlLogDrop, func(handle uint64) []byte {
		return wire.Encode(&wire.SqlLogDrop{Handle: handle, Log: name})
	})
}

func (db *DB) dropped(ctx context.Context, method uint16, body func(handle uint64) []byte) (bool, error) {
	var dropped wire.SqlDropped
	err := db.store.Link.Run(ctx, core.Writing, func(c *core.Connection) error {
		handle, err := db.handle(ctx, c)
		if err != nil {
			return err
		}
		answer, err := c.Session.Call(ctx, method, body(handle))
		if err != nil {
			return err
		}
		return core.Decode(answer, &dropped)
	})
	return dropped.Dropped, err
}

// Name is the log's name.
func (l *TxLog[T]) Name() string { return l.name }

// In is the log's appends and deletes inside a transaction of its database:
// they commit with the rows or not at all. Its reads are made outside one.
//
//	err := db.Tx(ctx, func(tx *sqldb.Tx) error {
//		if _, err := tx.Exec(ctx, "update pages set title = ? where id = ?", title, id); err != nil {
//			return err
//		}
//		_, err := edits.In(tx).Append(ctx, id, edit)
//		return err
//	})
func (l *Log[T]) In(tx tinystore.InTx) *TxLog[T] {
	in := l.TxLog
	if of := l.db.own(tx); of != nil {
		in.via = txVia{of}
	} else {
		in.err = core.Mistake(core.ReasonTxOtherFile, "%s: in a transaction of another database or of the store", l.describe)
	}
	return &in
}

// Delete deletes every entry of a key and its state in one commit, and says
// whether it had any: for a page that is deleted, or a person who asks. A
// reader of the key, one that holds its newest entry too, is given a Reset
// with no State. The delete takes that number, and what is appended next goes
// on after it. The key's name and that number stay, so that no number is given
// twice.
func (l *TxLog[T]) Delete(ctx context.Context, key any) (bool, error) {
	text, err := l.keyText(key)
	if err != nil {
		return false, err
	}
	answer, err := l.call(ctx, wire.MethodSqlLogDelete, func(log uint64) []byte {
		return wire.Encode(&wire.SqlLogDelete{Log: log, Key: text})
	}, core.Writing)
	if err != nil {
		return false, err
	}
	var deleted wire.SqlDropped
	err = core.Decode(answer, &deleted)
	return deleted.Dropped, err
}

// Append appends value under key, text or an integer, and gives its number,
// the next after the key's newest. Appends made at once share a commit, and a
// number a transaction's rollback gives back is the next append's.
func (l *TxLog[T]) Append(ctx context.Context, key any, value T) (int64, error) {
	return l.append(ctx, key, value, nil)
}

// AppendIfSeq appends only while the key's newest entry is the one numbered
// seq, 0 for none yet: a Conflict when somebody was first.
func (l *TxLog[T]) AppendIfSeq(ctx context.Context, key any, value T, seq int64) (int64, error) {
	expected, err := l.numbered(seq)
	if err != nil {
		return 0, err
	}
	return l.append(ctx, key, value, &expected)
}

func (l *TxLog[T]) append(ctx context.Context, key any, value T, ifSeq *uint64) (int64, error) {
	text, kept, err := l.keyed(key, value)
	if err != nil {
		return 0, err
	}
	answer, err := l.call(ctx, wire.MethodSqlLogAppend, func(log uint64) []byte {
		return wire.Encode(&wire.SqlLogAppend{Log: log, Key: text, Value: &kept, IfSeq: ifSeq})
	}, core.Writing)
	if err != nil {
		return 0, err
	}
	var appended wire.SqlLogAppended
	err = core.Decode(answer, &appended)
	return int64(appended.Seq), err
}

// List is a page of a key's entries after a number, without waiting for more:
// go on with the page's Next, and with Tail from the last entry's Seq.
func (l *Log[T]) List(ctx context.Context, key any, page PageAfter) (LogPage[T], error) {
	text, err := l.keyText(key)
	if err != nil {
		return LogPage[T]{}, err
	}
	after, err := l.numbered(page.After)
	if err != nil {
		return LogPage[T]{}, err
	}
	answer, err := l.call(ctx, wire.MethodSqlLogList, func(log uint64) []byte {
		return wire.Encode(&wire.SqlLogRead{Log: log, Key: text, After: after, Limit: page.limit()})
	}, core.Reading)
	if err != nil {
		return LogPage[T]{}, err
	}
	var read wire.SqlLogPage
	if err := core.Decode(answer, &read); err != nil {
		return LogPage[T]{}, err
	}
	got := LogPage[T]{Newest: int64(read.Newest)}
	if read.Next != nil {
		got.Next = int64(*read.Next)
	}
	if read.Reset != nil {
		if got.Reset, err = l.reset(*read.Reset, read.Reset.State); err != nil {
			return LogPage[T]{}, err
		}
	}
	got.Items, err = l.entries(read)
	return got, err
}

// Tail is a key's entries after the number after, 0 for the first kept, and
// then each as its commit makes it: no gap between the two, and none twice.
// The loop never ends by itself: it waits for the next entry until it is
// left, ctx ends or the store closes. First comes a Reset where the entries
// after after were compacted or dropped. A reader slower than the writers
// holds its place, not the entries, and a lost connection goes on from that
// place.
//
//	for each, err := range edits.Tail(ctx, pageID, lastEventID) {
//		if err != nil {
//			return err
//		}
//		if each.Reset != nil {
//			begin(each.Reset.State)
//			continue
//		}
//		show(each.Value)
//	}
func (l *Log[T]) Tail(ctx context.Context, key any, after int64) iter.Seq2[Tailed[T], error] {
	return func(yield func(Tailed[T], error) bool) {
		text, err := l.keyText(key)
		var from uint64
		if err == nil {
			from, err = l.numbered(after)
		}
		if err != nil {
			yield(Tailed[T]{}, err)
			return
		}
		tail := tailing[Tailed[T]]{
			db: l.db, opener: l.opener, method: wire.MethodSqlLogTail, after: from,
			asked: func(log, after uint64) []byte {
				return wire.Encode(&wire.SqlLogRead{Log: log, Key: text, After: after})
			},
			reader: l.pages,
			seq: func(each Tailed[T]) int64 {
				if each.Reset != nil {
					return each.Reset.Seq
				}
				return each.Seq
			},
		}
		tail.run(ctx, yield)
	}
}

// pages reads one stream's pages, a state that came in parts joined.
func (l *Log[T]) pages() func(body []byte) ([]Tailed[T], error) {
	var state []byte
	return func(body []byte) ([]Tailed[T], error) {
		var page wire.SqlLogPage
		if err := core.Decode(body, &page); err != nil {
			return nil, err
		}
		if page.Reset != nil && page.Reset.State != nil {
			state = append(state, *page.Reset.State...)
		}
		if page.More {
			return nil, nil
		}
		entries, err := l.entries(page)
		if err != nil {
			return nil, err
		}
		given := make([]Tailed[T], 0, len(entries)+1)
		if page.Reset != nil {
			var whole *[]byte
			if page.Reset.State != nil {
				whole = &state
			}
			reset, err := l.reset(*page.Reset, whole)
			if err != nil {
				return nil, err
			}
			given, state = append(given, Tailed[T]{Reset: reset}), nil
		}
		for _, entry := range entries {
			given = append(given, Tailed[T]{LogEntry: entry})
		}
		return given, nil
	}
}

// Compact puts what work makes of a key's entries in their place. Work is
// given the state it made the last time, nil at first, and the entries after
// it, and returns the state with them in it; a long log comes in several
// runs, each given the state the one before made.
//
// The state is written and the entries let go in one commit, or neither.
// What is appended while work runs stays, and a Conflict says that somebody
// else compacted the key meanwhile and nothing was written. It gives the
// state as it stands; a key without entries runs nothing.
//
//	reset, err := edits.Compact(ctx, pageID, func(state *Page, entries []sqldb.LogEntry[Page]) (Page, error) {
//		return merge(state, entries)
//	})
func (l *Log[T]) Compact(
	ctx context.Context, key any, work func(state *T, entries []LogEntry[T]) (T, error),
) (LogReset[T], error) {
	page, err := l.List(ctx, key, PageAfter{Limit: 1000})
	if err != nil {
		return LogReset[T]{}, err
	}
	var stands LogReset[T]
	if page.Reset != nil {
		stands = *page.Reset
	}
	began, newest := stands.Seq, page.Newest
	for len(page.Items) > 0 {
		made, err := work(stands.State, page.Items)
		if err != nil {
			return LogReset[T]{}, err
		}
		stands = LogReset[T]{Seq: page.Items[len(page.Items)-1].Seq, State: &made}
		if stands.Seq >= newest {
			break
		}
		if page, err = l.List(ctx, key, PageAfter{After: stands.Seq, Limit: 1000}); err != nil {
			return LogReset[T]{}, err
		}
		if page.Reset != nil {
			// compacted by somebody else: the write below finds it so, and says it
			break
		}
	}
	if stands.Seq == began {
		return stands, nil
	}
	text, kept, err := l.keyed(key, *stands.State)
	if err != nil {
		return LogReset[T]{}, err
	}
	_, err = l.call(ctx, wire.MethodSqlLogCompact, func(log uint64) []byte {
		return wire.Encode(&wire.SqlLogCompact{
			Log: log, Key: text, Began: uint64(began), Through: uint64(stands.Seq), State: &kept,
		})
	}, core.Writing)
	if err != nil {
		return LogReset[T]{}, err
	}
	return stands, nil
}

func (l *TxLog[T]) call(
	ctx context.Context, method uint16, body func(log uint64) []byte, idempotence core.Idempotence,
) ([]byte, error) {
	if l.err != nil {
		return nil, l.err
	}
	return l.via.Call(ctx, l.opener, method, body, idempotence)
}

func (l *TxLog[T]) keyText(key any) (string, error) {
	text, err := core.KeyText(key)
	return text, err
}

// keyed is a key's text, and a value as a log keeps it: bytes as they are,
// anything else as its JSON.
func (l *TxLog[T]) keyed(key any, value T) (string, wire.Cell, error) {
	text, err := l.keyText(key)
	if err != nil {
		return "", nil, err
	}
	if bytes, ok := any(value).([]byte); ok {
		return text, append([]byte{}, bytes...), nil
	}
	kept, err := json.Marshal(value)
	if err != nil {
		return "", nil, core.Errorf(core.Invalid, "%s: key %q: a value JSON cannot write: %v", l.describe, text, err)
	}
	return text, string(kept), nil
}

func (l *TxLog[T]) numbered(seq int64) (uint64, error) {
	if seq < 0 {
		return 0, core.Errorf(core.Invalid, "%s: the number of an entry is 0 or more, and not %d", l.describe, seq)
	}
	return uint64(seq), nil
}

func (l *Log[T]) entries(page wire.SqlLogPage) ([]LogEntry[T], error) {
	entries := make([]LogEntry[T], 0, len(page.Entries))
	for _, each := range page.Entries {
		entry := LogEntry[T]{Seq: int64(each.Seq), At: time.UnixMilli(each.At)}
		var err error
		var kept wire.Cell
		if each.Value != nil {
			kept = *each.Value
		}
		switch value := kept.(type) {
		case string:
			err = l.read([]byte(value), false, &entry.Value)
		case []byte:
			err = l.read(value, true, &entry.Value)
		}
		if err != nil {
			return nil, err
		}
		entries = append(entries, entry)
	}
	return entries, nil
}

func (l *Log[T]) reset(reset wire.SqlLogReset, state *[]byte) (*LogReset[T], error) {
	stands := &LogReset[T]{Seq: int64(reset.Seq)}
	if state == nil {
		return stands, nil
	}
	stands.State = new(T)
	return stands, l.read(*state, reset.Bytes, stands.State)
}

// read is a value from what a log keeps of it, its bytes or its JSON.
func (l *Log[T]) read(kept []byte, isBytes bool, value *T) error {
	bytes, wantsBytes := any(value).(*[]byte)
	if isBytes != wantsBytes {
		return core.Errorf(core.Invalid, "%s: a value kept as %s does not read as %T", l.describe, kindOf(isBytes), *value)
	}
	if wantsBytes {
		*bytes = append([]byte{}, kept...)
		return nil
	}
	if err := json.Unmarshal(kept, value); err != nil {
		return core.Errorf(core.Invalid, "%s: a value does not read as %T: %v", l.describe, *value, err)
	}
	return nil
}

func kindOf(isBytes bool) string {
	if isBytes {
		return "bytes"
	}
	return "JSON"
}

// tailing is what a loop follows from a number on, over as many connections
// as it takes.
type tailing[E any] struct {
	db     *DB
	opener *core.Opener
	method uint16
	after  uint64
	asked  func(handle, after uint64) []byte
	// reader reads one stream's pages, none of them for a page whose rest is
	// to come.
	reader func() func(body []byte) ([]E, error)
	seq    func(E) int64
	opened bool
}

func (t *tailing[E]) run(ctx context.Context, yield func(E, error) bool) {
	for {
		more, err := t.follow(ctx, yield)
		if !more {
			return
		}
		if lost, _ := core.IsConnectionLost(err); t.opened && (lost || core.KindOf(err) == core.Unavailable) {
			continue
		}
		var none E
		yield(none, err)
		return
	}
}

// follow reads one stream into yield: whether the loop goes on, and the error
// that ended the stream.
func (t *tailing[E]) follow(ctx context.Context, yield func(E, error) bool) (bool, error) {
	stream, err := t.open(ctx)
	if err != nil {
		return !t.db.closing(), err
	}
	t.opened = true
	forget := t.db.store.OnClose(core.StopFollowers, func() { stream.CancelAndWait(2 * time.Second) })
	defer forget()
	defer stream.Cancel()
	read := t.reader()
	for {
		event, err := stream.Next(ctx)
		if err != nil {
			return ctx.Err() == nil && !t.db.closing(), err
		}
		if event.End {
			return false, nil
		}
		given, err := read(event.Body)
		if err != nil {
			return true, err
		}
		for _, each := range given {
			t.after = uint64(t.seq(each))
			if !yield(each, nil) {
				return false, nil
			}
		}
		// the program asks past the page: only now does the server read the next
		stream.GiveBack(len(event.Body))
	}
}

func (t *tailing[E]) open(ctx context.Context) (*core.Stream, error) {
	var stream *core.Stream
	err := t.db.store.Link.Run(ctx, core.Reading, func(c *core.Connection) error {
		handle, err := core.HandleOn(ctx, c, t.opener)
		if err != nil {
			return err
		}
		opening, err := c.Session.Open(ctx, t.method, t.asked(handle, t.after), true)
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
