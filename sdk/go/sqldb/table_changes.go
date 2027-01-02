package sqldb

import (
	"context"
	"iter"

	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// TableChange is a change of one row of a table, or, with Reset, that the
// changes asked about are not all there any more.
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

// TableChangePage is a page of a table's changes, in their order.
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

// TableChanges is every row of a table written since its changes were first
// read, by any statement, trigger or process, from OpenChanges.
type TableChanges struct {
	db       *DB
	table    string
	describe string
	opener   *core.Opener
}

// OpenChanges is what is written of a table of db, kept from its first read
// on: what happened to each row and its primary key, in the order of the
// commits. It puts three triggers on the table, which stay until
// DropChanges.
//
//	orders := sqldb.OpenChanges(db, "orders", sqldb.LogOptions{Keep: 7 * 24 * time.Hour})
//	for change, err := range orders.Tail(ctx, cursor) { … } // change.Seq, change.Op, change.Key
func OpenChanges(db *DB, table string, options LogOptions) *TableChanges {
	opener := &core.Opener{Method: wire.MethodSqlTableFollow, Make: func(ctx context.Context, c *core.Connection) ([]byte, error) {
		handle, err := db.handle(ctx, c)
		return wire.Encode(&wire.SqlTableFollow{Handle: handle, Table: table, Keep: options.keep()}), err
	}}
	return &TableChanges{db: db, table: table, describe: db.describe + ": changes of " + table, opener: opener}
}

// DropChanges takes the triggers of OpenChanges off a table and forgets its
// changes, and says whether there were any.
func (db *DB) DropChanges(ctx context.Context, table string) (bool, error) {
	return db.dropped(ctx, wire.MethodSqlTableUnfollow, func(handle uint64) []byte {
		return wire.Encode(&wire.SqlTableUnfollow{Handle: handle, Table: table})
	})
}

// Table is the table's name.
func (t *TableChanges) Table() string { return t.table }

// List is a page of the changes after a number, without waiting for more: go
// on with the page's Next.
func (t *TableChanges) List(ctx context.Context, page PageAfter) (TableChangePage, error) {
	if page.After < 0 {
		return TableChangePage{}, t.notANumber(page.After)
	}
	answer, err := t.db.via().Call(ctx, t.opener, wire.MethodSqlTableChanges, func(changes uint64) []byte {
		return wire.Encode(&wire.SqlTableRead{Changes: changes, After: uint64(page.After), Limit: page.limit()})
	}, core.Reading)
	if err != nil {
		return TableChangePage{}, err
	}
	var read wire.SqlTableChanges
	if err := core.Decode(answer, &read); err != nil {
		return TableChangePage{}, err
	}
	got := TableChangePage{Items: tableChanges(read), Newest: int64(read.Newest)}
	if read.Next != nil {
		got.Next = int64(*read.Next)
	}
	if read.Reset != nil {
		reset := int64(*read.Reset)
		got.Reset = &reset
	}
	return got, nil
}

// Tail is the changes after the number after, 0 for the first kept, and then
// each as its commit makes it. The loop never ends by itself: it waits for
// the next until it is left, ctx ends or the store closes. First comes one
// with Reset where the changes after after are not all there any more: read
// the table again.
func (t *TableChanges) Tail(ctx context.Context, after int64) iter.Seq2[TableChange, error] {
	return func(yield func(TableChange, error) bool) {
		if after < 0 {
			yield(TableChange{}, t.notANumber(after))
			return
		}
		tail := tailing[TableChange]{
			db: t.db, opener: t.opener, method: wire.MethodSqlTableTail, after: uint64(after),
			asked: func(changes, after uint64) []byte {
				return wire.Encode(&wire.SqlTableRead{Changes: changes, After: after})
			},
			reader: func() func(body []byte) ([]TableChange, error) { return changesPage },
			seq:    func(change TableChange) int64 { return change.Seq },
		}
		tail.run(ctx, yield)
	}
}

func (t *TableChanges) notANumber(after int64) error {
	return core.Errorf(core.Invalid, "%s: the number of a change is 0 or more, and not %d", t.describe, after)
}

func changesPage(body []byte) ([]TableChange, error) {
	var page wire.SqlTableChanges
	if err := core.Decode(body, &page); err != nil {
		return nil, err
	}
	changes := tableChanges(page)
	if page.Reset != nil {
		changes = append([]TableChange{{Seq: int64(*page.Reset), Reset: true}}, changes...)
	}
	return changes, nil
}

func tableChanges(page wire.SqlTableChanges) []TableChange {
	changes := make([]TableChange, 0, len(page.Changes))
	for _, each := range page.Changes {
		change := TableChange{Seq: int64(each.Seq), Op: each.Op, Key: each.Key}
		if len(each.Key) == 1 {
			change.Key = each.Key[0]
		}
		changes = append(changes, change)
	}
	return changes
}
