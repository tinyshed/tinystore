package sqldb_test

import (
	"bytes"
	"context"
	"errors"
	"iter"
	"slices"
	"sync"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/sqldb"
)

const ordersTable = `create table orders (id integer primary key, item text not null);
create table seats (flight integer, seat text, primary key (flight, seat));`

type Edit struct {
	By int `json:"by"`
}

func ordersApp(t *testing.T, store *tinystore.Store) *sqldb.DB {
	t.Helper()
	migrations := sqldb.MigrationFiles(map[string]string{"0001_orders.sql": ordersTable})
	return ways.Must(sqldb.Open(context.Background(), store, "app", migrations))
}

// stepped is a loop a test steps through, which gives up once its ctx does.
func stepped[E any](t *testing.T, loop iter.Seq2[E, error]) func() E {
	t.Helper()
	next, stop := iter.Pull2(loop)
	t.Cleanup(stop)
	return func() E {
		t.Helper()
		each, err, ok := next()
		if err != nil || !ok {
			t.Fatalf("the loop ended: %v", err)
		}
		return each
	}
}

func sum(state *Edit, entries []sqldb.LogEntry[Edit]) (Edit, error) {
	var total Edit
	if state != nil {
		total = *state
	}
	for _, entry := range entries {
		total.By += entry.Value.By
	}
	return total, nil
}

// contract: SQL-70
// contract: SQL-71
func TestEachKeyOfALogNumbersItsOwn(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := ordersApp(t, store)
		edits := sqldb.OpenLog[Edit](db, "edits", sqldb.LogOptions{Keep: 30 * 24 * time.Hour})
		if seq := ways.Must(edits.Append(ctx, 7, Edit{1})); seq != 1 {
			t.Fatalf("the first entry is %d", seq)
		}
		if seq := ways.Must(edits.Append(ctx, "other", Edit{1})); seq != 1 {
			t.Fatalf("another key's first entry is %d", seq)
		}
		err := db.Tx(ctx, func(tx *sqldb.Tx) error {
			_, err := edits.In(tx).AppendIfSeq(ctx, 7, Edit{2}, 1)
			return err
		})
		if err != nil {
			t.Fatal(err)
		}
		if _, err := edits.AppendIfSeq(ctx, 7, Edit{3}, 1); !errors.Is(err, tinystore.ErrConflict) {
			t.Fatalf("an append somebody was before: %v", err)
		}
		var all sync.WaitGroup
		for range 50 {
			all.Go(func() { ways.Must(edits.Append(ctx, 8, Edit{1})) })
		}
		all.Wait()
		page := ways.Must(edits.List(ctx, 8, sqldb.PageAfter{Limit: 10}))
		if len(page.Items) != 10 || page.Next != 10 || page.Newest != 50 || page.Reset != nil {
			t.Fatalf("a page: %+v", page)
		}
	})
}

// contract: SQL-72
// contract: SQL-73
func TestATailGoesOnLiveAndBeginsWithAState(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		edits := sqldb.OpenLog[Edit](ordersApp(t, store), "edits", sqldb.LogOptions{})
		for by := range 3 {
			ways.Must(edits.Append(ctx, 7, Edit{by + 1}))
		}
		next := stepped(t, edits.Tail(ctx, 7, 1))
		if a, b := next(), next(); a.Seq != 2 || b.Seq != 3 {
			t.Fatalf("the rows: %+v %+v", a, b)
		}
		go func() {
			for range 50 {
				ways.Must(edits.Append(ctx, 7, Edit{1}))
			}
		}()
		for seq := int64(4); seq <= 53; seq++ {
			if each := next(); each.Reset != nil || each.Seq != seq {
				t.Fatalf("entry %d: %+v", seq, each)
			}
		}
		made := ways.Must(edits.Compact(ctx, 7, sum))
		if made.Seq != 53 || made.State.By != 56 {
			t.Fatalf("compacted to %+v", made)
		}
		ways.Must(edits.Append(ctx, 7, Edit{9}))
		behind := stepped(t, edits.Tail(ctx, 7, 2))
		if first := behind(); first.Reset == nil || first.Reset.Seq != 53 || first.Reset.State.By != 56 {
			t.Fatalf("a reader behind: %+v", first)
		}
		if each := behind(); each.Seq != 54 || each.Value.By != 9 {
			t.Fatalf("the entry after the state: %+v", each)
		}
		_, err := edits.Compact(ctx, 7, func(state *Edit, entries []sqldb.LogEntry[Edit]) (Edit, error) {
			ways.Must(edits.Compact(ctx, 7, sum))
			return sum(state, entries)
		})
		if !errors.Is(err, tinystore.ErrConflict) {
			t.Fatalf("a compaction beaten: %v", err)
		}
	})
}

// contract: SQL-79
func TestADeletedKeyResetsATailThatHadItAll(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := ordersApp(t, store)
		edits := sqldb.OpenLog[Edit](db, "edits", sqldb.LogOptions{})
		ways.Must(edits.Append(ctx, 7, Edit{1}))
		next := stepped(t, edits.Tail(ctx, 7, 0))
		next()
		err := db.Tx(ctx, func(tx *sqldb.Tx) error {
			if _, err := tx.Exec(ctx, "delete from orders where id = 7"); err != nil {
				return err
			}
			deleted, err := edits.In(tx).Delete(ctx, 7)
			if err == nil && !deleted {
				t.Error("nothing deleted in the transaction")
			}
			return err
		})
		if err != nil {
			t.Fatal(err)
		}
		if each := next(); each.Reset == nil || each.Reset.Seq != 2 || each.Reset.State != nil {
			t.Fatalf("a tail that had it all: %+v", each)
		}
		if ways.Must(edits.Delete(ctx, 7)) {
			t.Fatal("a second delete found something")
		}
		if seq := ways.Must(edits.Append(ctx, 7, Edit{2})); seq != 3 {
			t.Fatalf("the entry after a delete is %d", seq)
		}
		if each := next(); each.Seq != 3 {
			t.Fatalf("the entry after a delete: %+v", each)
		}
	})
}

func TestALogOfBytesKeepsThemAndAStatePastOneMessageComesWhole(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := ordersApp(t, store)
		updates := sqldb.OpenLog[[]byte](db, "bytes", sqldb.LogOptions{})
		ways.Must(updates.Append(ctx, 1, []byte{0, 255}))
		if got := ways.Must(updates.List(ctx, 1, sqldb.PageAfter{})).Items[0].Value; !bytes.Equal(got, []byte{0, 255}) {
			t.Fatalf("bytes came back as %v", got)
		}
		large := bytes.Repeat([]byte{1, 2, 3}, 1_000_000)
		ways.Must(updates.Compact(ctx, 1, func(*[]byte, []sqldb.LogEntry[[]byte]) ([]byte, error) { return large, nil }))
		first := stepped(t, updates.Tail(ctx, 1, 0))()
		if first.Reset == nil || !bytes.Equal(*first.Reset.State, large) {
			t.Fatal("a large state did not come whole")
		}
		if dropped, again := ways.Must(db.DropLog(ctx, "bytes")), ways.Must(db.DropLog(ctx, "bytes")); !dropped || again {
			t.Fatalf("dropped %v, then %v", dropped, again)
		}
	})
}

// contract: SQL-76
func TestATablesChangesNameEveryRowWritten(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := ordersApp(t, store)
		orders := sqldb.OpenChanges(db, "orders", sqldb.LogOptions{Keep: 7 * 24 * time.Hour})
		ways.Must(orders.List(ctx, sqldb.PageAfter{}))
		next := stepped(t, orders.Tail(ctx, 0))
		exec(ctx, db, "insert into orders (id, item) values (70, 'desk')")
		exec(ctx, db, "delete from orders where id = 70")
		if got := next(); got != (sqldb.TableChange{Seq: 1, Op: "insert", Key: int64(70)}) {
			t.Fatalf("%+v", got)
		}
		if got := next(); got.Seq != 2 || got.Op != "delete" {
			t.Fatalf("%+v", got)
		}
		seats := sqldb.OpenChanges(db, "seats", sqldb.LogOptions{})
		ways.Must(seats.List(ctx, sqldb.PageAfter{}))
		exec(ctx, db, "insert into seats values (7, 'A1')")
		page := ways.Must(seats.List(ctx, sqldb.PageAfter{}))
		if key, ok := page.Items[0].Key.([]any); !ok || !slices.Equal(key, []any{int64(7), "A1"}) {
			t.Fatalf("a key of two columns: %#v", page.Items[0].Key)
		}
		if !ways.Must(db.DropChanges(ctx, "seats")) {
			t.Fatal("nothing dropped")
		}
	})
}
