package kv_test

import (
	"context"
	"errors"
	"sync"
	"testing"
	"testing/fstest"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/kv"
	"tinyshed.org/tinystore/sqldb"
)

// contract: KV-30
func TestTheSameRequestGetsTheKeptAnswerAndAnotherUnderItsKeyIsRefused(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		charges := ways.Must(kv.OpenOnce[int](store, "charges"))
		runs := 0
		charge := func(context.Context) (int, error) { runs++; return runs, nil }
		for _, body := range []map[string]any{{"item": "lamp", "count": 2}, {"count": 2.0, "item": "lamp"}} {
			if got := ways.Must(charges.Run(ctx, "key-1", charge, kv.Input(body))); got != 1 {
				t.Fatalf("%v: answer %d", body, got)
			}
		}
		if got := ways.Must(charges.Fetch(ctx, "key-1", charge)); got.Value != 1 {
			t.Fatalf("no input asks for the key's answer: %+v", got)
		}
		_, err := charges.Run(ctx, "key-1", charge, kv.Input(map[string]any{"item": "chair"}))
		if !errors.Is(err, tinystore.ErrConflict) || runs != 1 {
			t.Fatalf("another input: %v, %d runs", err, runs)
		}
		ways.Must(charges.Run(ctx, "key-2", charge, kv.Input([]byte{1, 2})))
		if got := ways.Must(charges.Run(ctx, "key-2", charge, kv.Input([]int{1, 2}))); got != 2 {
			t.Fatalf("bytes are their numbers: %d", got)
		}
	})
}

// contract: KV-32
func TestAnAnswerOfADatabaseCommitsWithItsRowsOrNotAtAll(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		migrations := fstest.MapFS{"0001_orders.sql": {Data: []byte("create table orders (id integer primary key, item text not null)")}}
		db := ways.Must(sqldb.Open(ctx, store, "app", sqldb.Migrations(migrations)))
		orders := ways.Must(kv.OpenOnce[int64](db, "orders"))
		died := errors.New("the process died here")
		place := func(key, item string, dies bool) (int64, error) {
			var id int64
			err := db.Tx(ctx, func(tx *sqldb.Tx) (err error) {
				id, err = orders.In(tx).Run(ctx, key, func(ctx context.Context) (int64, error) {
					return sqldb.Scalar[int64](ctx, tx, "insert into orders (item) values (?) returning id", item)
				}, kv.Input(item))
				if err == nil && dies {
					err = died
				}
				return err
			})
			return id, err
		}
		if _, err := place("key-1", "lamp", true); !errors.Is(err, died) {
			t.Fatal(err)
		}
		if _, found, err := orders.Get(ctx, "key-1"); found || err != nil {
			t.Fatalf("kept with no commit: %v, %v", found, err)
		}
		first := ways.Must(place("key-1", "lamp", false))
		if again := ways.Must(place("key-1", "lamp", false)); again != first {
			t.Fatalf("%d, then %d", first, again)
		}
		if _, err := place("key-1", "chair", false); !errors.Is(err, tinystore.ErrConflict) {
			t.Fatalf("another input: %v", err)
		}
		var wg sync.WaitGroup
		both := make([]int64, 2)
		for i := range both {
			wg.Go(func() { both[i] = ways.Must(place("key-2", "desk", false)) })
		}
		wg.Wait()
		rows := ways.Must(sqldb.Scalar[int64](ctx, db, "select count(*) from orders"))
		if both[0] != both[1] || rows != 2 {
			t.Fatalf("two transactions of one key: %v, %d rows", both, rows)
		}
		if got := ways.Must(orders.Run(ctx, "key-3", func(context.Context) (int64, error) { return 9, nil })); got != 9 {
			t.Fatalf("outside a transaction: %d", got)
		}
	})
}
