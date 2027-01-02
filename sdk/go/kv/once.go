package kv

import (
	"context"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// TxOnce is what once's answers can do inside a transaction of their database
// too, from In. Every Once has its Get and its Delete, and a Run of its own.
type TxOnce[T any] struct {
	parts
	values core.Values[T]
}

// Once runs a function once a key and keeps its answer: a request sent twice
// is answered as the first was rather than done twice. The core lets one run
// of a key go at a time, every client of the store included: it answers the
// kept answer, or hands the run to this client and keeps what it sends back.
// Opened with Fresh, a kept answer older than it is answered at once, and the
// core may hand this client the build of the next one, which runs in the
// background.
type Once[T any] struct {
	TxOnce[T]
	// aged opens the handle that Fetch asks through, which reads each
	// answer's age: Run without Fresh opens as an older client did, and so
	// still reaches an older server.
	aged *core.Opener
}

// Fetched is an answer with how old it is: Stale once it is older than the
// Fresh its answers opened with.
type Fetched[T any] struct {
	Value T
	Age   time.Duration
	Stale bool
}

// OpenOnce opens answers of type T kept once a key, a day unless Keep says: in
// the store's kv.db, or in a database's file, where In takes them into its
// transaction.
//
//	charges, err := kv.OpenOnce[Receipt](store, "charges", kv.Keep(24*time.Hour))
//	books, err := kv.OpenOnce[GradeBook](store, "cabinet-books", kv.Fresh(10*time.Minute), kv.Keep(12*time.Hour))
//	grades, err := kv.OpenOnce[GradeBook](store, "grade-books", kv.Encrypted())
//	orders, err := kv.OpenOnce[int64](db, "orders") // commits with db's rows, by In
func OpenOnce[T any](home tinystore.Home, name string, opts ...OnceOption) (*Once[T], error) {
	var o onceOptions
	for _, opt := range opts {
		opt.once(&o)
	}
	if err := core.CheckName(name, "once"); err != nil {
		return nil, err
	}
	keepMs, err := core.MillisOf(o.keep, "kv once "+name+": keep")
	if err != nil {
		return nil, err
	}
	freshMs, err := core.MillisOf(o.fresh, "kv once "+name+": fresh")
	if err != nil {
		return nil, err
	}
	of := core.HomeIn(home)
	// Only this client, which reads Refresh, sends Fresh: the core hands a
	// build in the background only to a handle opened with it, so an older
	// client never reads one as a run of its own.
	opener := func(aged bool) *core.Opener {
		return of.Opener(wire.MethodKvOnceOpen, func(database *uint64) []byte {
			return wire.Encode(&wire.KvOnceOpen{
				Name: name, Keep: keepMs, Fresh: freshMs, Aged: aged, Encrypted: o.encrypted, Database: database,
			})
		})
	}
	aged := opener(true)
	plain := aged
	if freshMs == nil {
		plain = opener(false)
	}
	opened := parts{store: of.Store, name: name, opener: plain, home: of.Database, via: of.Via()}
	return &Once[T]{TxOnce[T]{opened, core.JSONValues[T]()}, aged}, nil
}

// Under is the answers of a branch, each key apart from the same key elsewhere.
func (o *Once[T]) Under(owners ...any) *Once[T] {
	return &Once[T]{*o.TxOnce.Under(owners...), o.aged}
}

// In is the answers inside a transaction of the database that keeps them: an
// answer commits with the rows its function writes through the same tx, or
// neither does.
//
//	err = db.Tx(ctx, func(tx *sqldb.Tx) error {
//		id, err := orders.In(tx).Run(ctx, key, func(ctx context.Context) (int64, error) {
//			return sqldb.Scalar[int64](ctx, tx, "insert into orders (item) values (?) returning id", body.Item)
//		}, kv.Input(body))
//		return err
//	})
func (o *Once[T]) In(tx tinystore.InTx) *TxOnce[T] {
	taken := o.in(tx, "kv once "+o.name)
	if taken.tx != nil && taken.err == nil {
		taken.err = core.Mistake(core.ReasonTxOtherFile, "kv once %s: a store's transaction sends its writes at its commit", o.name)
	}
	return &TxOnce[T]{taken, o.values}
}

// Run is the answer kept for key, or fn's, which is kept. A run of a key
// that another runs, here or in another process, waits for it and gets its
// answer; an error of fn keeps nothing and is Run's, so the next run runs fn
// again. A connection lost after fn returned and before its answer was kept
// is OutcomeUnknown. Input has a key run with another input fail.
func (o *Once[T]) Run(ctx context.Context, key string, fn func(ctx context.Context) (T, error), opts ...RunOption) (T, error) {
	answer, err := o.ask(ctx, o.opener, key, fn, opts)
	return answer.Value, err
}

// Fetch is Run's answer with how old it is. Opened with Fresh, a kept answer
// older than it comes back at once, Stale, and fn may make the next one in
// the background, on a context that the caller's cancel does not reach: its
// answer replaces the kept one, and its error, which no caller sees, keeps it
// until Keep ends.
//
//	book, err := books.Fetch(ctx, userID, func(ctx context.Context) (GradeBook, error) { return cabinet.Book(ctx, userID) })
func (o *Once[T]) Fetch(ctx context.Context, key string, fn func(ctx context.Context) (T, error), opts ...RunOption) (Fetched[T], error) {
	return o.ask(ctx, o.aged, key, fn, opts)
}

// madeFrom is the input of a run's options as the core reads it.
func madeFrom(opts []RunOption, what string) (*[]byte, error) {
	var o runOptions
	for _, opt := range opts {
		opt.run(&o)
	}
	if !o.given {
		return nil, nil
	}
	text, err := core.InputJSON(o.input, what)
	return &text, err
}

func (o *Once[T]) ask(ctx context.Context, opener *core.Opener, key string, fn func(ctx context.Context) (T, error), opts []RunOption) (Fetched[T], error) {
	if o.err != nil {
		return Fetched[T]{}, o.err
	}
	input, err := madeFrom(opts, "kv once "+o.name)
	if err != nil {
		return Fetched[T]{}, err
	}
	stream, kept, err := o.claim(ctx, opener, key, input)
	if err != nil || stream == nil {
		return kept, err
	}
	if kept.Stale {
		go o.build(context.WithoutCancel(ctx), stream, fn)
		return kept, nil
	}
	made, answer, err := o.made(ctx, fn)
	if err != nil {
		// fn's own error is the one to give
		_ = end(ctx, stream, wire.Encode(&wire.KvAnswer{}))
		return Fetched[T]{}, err
	}
	if err := end(ctx, stream, answer); err != nil {
		return Fetched[T]{}, err
	}
	return Fetched[T]{Value: made}, nil
}

// made runs fn and encodes what it answered as the run's last DATA.
func (o *Once[T]) made(ctx context.Context, fn func(ctx context.Context) (T, error)) (T, []byte, error) {
	var zero T
	answer, err := fn(ctx)
	if err != nil {
		return zero, nil, err
	}
	raw, err := o.values.Encode(answer)
	if err != nil {
		return zero, nil, err
	}
	return answer, wire.Encode(&wire.KvAnswer{Found: true, Value: &raw}), nil
}

// build runs a build the core handed over in the background, its caller
// answered already: what fn makes, or not found when it fails, goes back as
// the run's last DATA. A connection lost or a store closed meanwhile ends it
// with nothing kept, and no one hears, since no caller waits for it.
func (o *Once[T]) build(ctx context.Context, stream *core.Stream, fn func(ctx context.Context) (T, error)) {
	_, answer, err := o.made(ctx, fn)
	if err != nil {
		answer = wire.Encode(&wire.KvAnswer{})
	}
	_ = end(ctx, stream, answer)
}

// claim asks for key's run: the answer kept for it, or the run the core
// handed over, which a connection lost before the answer asks for again. A
// run handed over with a kept answer, Stale, is a build in the background.
func (o *Once[T]) claim(ctx context.Context, opener *core.Opener, key string, input *[]byte) (*core.Stream, Fetched[T], error) {
	var stream *core.Stream
	var kept Fetched[T]
	err := o.store.Link.Run(ctx, core.Reading, func(c *core.Connection) error {
		handle, err := core.HandleOn(ctx, c, opener)
		if err != nil {
			return err
		}
		st, err := c.Session.Open(ctx, wire.MethodKvOnceRun, wire.Encode(&wire.KvCall{Handle: handle, Under: o.under, Key: key, Input: input}), false)
		if err != nil {
			return err
		}
		first, err := st.Next(ctx)
		if err != nil {
			st.Cancel()
			return err
		}
		var offered wire.KvAnswer
		if err := core.Decode(first.Body, &offered); err != nil {
			st.Cancel()
			return err
		}
		if !first.End {
			if offered.Refresh {
				kept, err = o.fetched(offered)
				kept.Stale = true
			}
			if err != nil {
				// the build is never made: the key goes back now, not when the connection drops
				st.Cancel()
				return err
			}
			stream = st
			return nil
		}
		if !offered.Found {
			return core.Errorf(core.Protocol, "kv once %s: a run ended without its answer", o.name)
		}
		kept, err = o.fetched(offered)
		return err
	})
	return stream, kept, err
}

// fetched is an answer the core kept, with its age.
func (o *Once[T]) fetched(offered wire.KvAnswer) (Fetched[T], error) {
	var raw wire.Raw
	if offered.Value != nil {
		raw = *offered.Value
	}
	value, err := o.values.Decode(raw)
	var age time.Duration
	if offered.Age != nil {
		age = time.Duration(*offered.Age) * time.Millisecond
	}
	return Fetched[T]{Value: value, Age: age, Stale: offered.Stale}, err
}

// end sends the run's answer as the stream's last DATA, and waits for the
// core's, once it is kept.
func end(ctx context.Context, stream *core.Stream, answer []byte) error {
	err := stream.Send(ctx, answer, true)
	if err == nil {
		_, err = stream.Next(ctx)
	}
	if lost, _ := core.IsConnectionLost(err); lost {
		return core.MistakeFrom(core.ReasonStoreOutcomeUnknown, err, "the connection was lost before the answer was kept; the next run may run again")
	}
	return err
}

// Clear forgets every answer of this branch and of the branches under it, in
// one commit. A run under way meanwhile keeps its answer once it ends.
func (o *Once[T]) Clear(ctx context.Context) error {
	_, err := o.via.Call(ctx, o.opener, wire.MethodKvClear, func(handle uint64) []byte {
		return wire.Encode(&wire.KvBranch{Handle: handle, Under: o.under})
	}, core.Writing)
	return err
}

// Reseal seals again with the store's sealing key every answer of this
// branch, and of the branches under it, that an older key sealed, and says how
// many, as an encrypted bucket's Reseal does; answers opened without
// Encrypted are an Invalid error.
func (o *Once[T]) Reseal(ctx context.Context) (uint64, error) {
	answer, err := o.via.Call(ctx, o.opener, wire.MethodKvReseal, func(handle uint64) []byte {
		return wire.Encode(&wire.KvBranch{Handle: handle, Under: o.under})
	}, core.Writing)
	if err != nil {
		return 0, err
	}
	var resealed wire.KvResealed
	if err := core.Decode(answer, &resealed); err != nil {
		return 0, err
	}
	return resealed.Count, nil
}

// Under is the answers of a branch, each key apart from the same key elsewhere.
func (o *TxOnce[T]) Under(owners ...any) *TxOnce[T] { return &TxOnce[T]{o.below(owners), o.values} }

// Run is the answer kept for key, or fn's, which the transaction's commit
// keeps with everything else it writes. Another transaction that runs the key
// waits for the writer, as any does, and then gets the kept answer. A run of
// the key under way outside a transaction is tinystore.ErrConflict, since it
// may need the writer this transaction holds. An error of fn keeps nothing.
func (o *TxOnce[T]) Run(ctx context.Context, key string, fn func(ctx context.Context) (T, error), opts ...RunOption) (T, error) {
	var zero T
	input, err := madeFrom(opts, "kv once "+o.name)
	if err != nil {
		return zero, err
	}
	claimed, err := o.call(ctx, wire.MethodKvOnceClaim, wire.KvCall{Key: key, Input: input}, core.Writing)
	if err != nil {
		return zero, err
	}
	kept, found, err := keptValue(claimed, o.values)
	if err != nil || found {
		return kept, err
	}
	answer, err := fn(ctx)
	if err != nil {
		// fn's own error is the one to give
		_ = o.keep(ctx, wire.KvKept{Key: key})
		return zero, err
	}
	raw, err := o.values.Encode(answer)
	if err != nil {
		return zero, err
	}
	if err := o.keep(ctx, wire.KvKept{Key: key, Found: true, Value: &raw}); err != nil {
		return zero, err
	}
	return answer, nil
}

// Get is the answer kept for key, and whether one is; a transaction sees what
// it kept itself.
func (o *TxOnce[T]) Get(ctx context.Context, key string) (T, bool, error) {
	var zero T
	answer, err := o.call(ctx, wire.MethodKvOnceGet, wire.KvCall{Key: key}, core.Reading)
	if err != nil {
		return zero, false, err
	}
	return keptValue(answer, o.values)
}

// Delete forgets the answer kept for key, so that its next run runs fn again,
// and says whether there was one.
func (o *TxOnce[T]) Delete(ctx context.Context, key string) (bool, error) {
	return foundOf(o.call(ctx, wire.MethodKvOnceDelete, wire.KvCall{Key: key}, core.Writing))
}

// keep ends the run: its answer, or none when its function failed.
func (o *TxOnce[T]) keep(ctx context.Context, kept wire.KvKept) error {
	_, err := o.via.Call(ctx, o.opener, wire.MethodKvOnceKeep, func(handle uint64) []byte {
		kept.Handle, kept.Under = handle, o.under
		return wire.Encode(&kept)
	}, core.Writing)
	return err
}

// keptValue is the value of an answer's body, and whether one was kept.
func keptValue[T any](body []byte, values core.Values[T]) (T, bool, error) {
	var zero T
	var kept wire.KvAnswer
	if err := core.Decode(body, &kept); err != nil || !kept.Found {
		return zero, false, err
	}
	var raw wire.Raw
	if kept.Value != nil {
		raw = *kept.Value
	}
	value, err := values.Decode(raw)
	return value, err == nil, err
}
