package tinystore_test

import (
	"context"
	"errors"
	"strings"
	"sync"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/kv"
)

func oneMore(count int64, _ bool) (int64, bool) { return count + 1, true }

// atOnce runs call n times at the same moment and fails the test for each that fails.
func atOnce(t *testing.T, n int, call func() error) {
	t.Helper()
	var done sync.WaitGroup
	start := make(chan struct{})
	for range n {
		done.Go(func() {
			<-start
			if err := call(); err != nil {
				t.Error(err)
			}
		})
	}
	close(start)
	done.Wait()
}

// contract: KV-14
func TestTwoHundredUpdatesOfOneKeyAtOnceAllCount(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		sold := ways.Must(kv.OpenBucket[int64](store, "sold"))
		atOnce(t, 200, func() error {
			_, _, err := sold.Update(ctx, "pen", oneMore)
			return err
		})
		if count, _ := ways.Must2(sold.Get(ctx, "pen")); count != 200 {
			t.Fatalf("%d of 200 updates count", count)
		}
	})
}

// contract: KV-14
func TestAnUpdateInsideAnothersChangeOfTheSameKeyWaitsForNoTurn(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		sold := ways.Must(kv.OpenBucket[int64](store, "sold"))
		runs := 0
		count, _, err := sold.Update(ctx, "pen", func(count int64, found bool) (int64, bool) {
			if runs++; runs == 1 {
				ways.Must2(sold.Update(ctx, "pen", oneMore))
			}
			return oneMore(count, found)
		})
		if err != nil || count != 2 || runs != 2 {
			t.Fatalf("%d after %d runs: %v", count, runs, err)
		}
	})
}

// contract: KV-14
func TestADeadlineEndsAnUpdateThatOtherWritesKeepComingBefore(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		visits := ways.Must(kv.OpenBucket[int64](store, "visits"))
		ctx, cancel := context.WithTimeout(context.Background(), 500*time.Millisecond)
		defer cancel()
		_, _, err := visits.Update(ctx, "ann", func(count int64, found bool) (int64, bool) {
			ways.Must(0, visits.Set(context.Background(), "ann", -1))
			return oneMore(count, found)
		})
		is(t, err, context.DeadlineExceeded)
	})
}

// contract: KV-33
func TestFiftyTransactionsThatReadAndWriteOneKeyAtOnceAllCommit(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		stock := ways.Must(kv.OpenBucket[int64](store, "stock"))
		atOnce(t, 50, func() error {
			return store.Tx(ctx, func(tx *tinystore.Tx) error {
				count, _, err := stock.In(tx).Get(ctx, "pen")
				if err != nil {
					return err
				}
				return stock.In(tx).Set(ctx, "pen", count+1)
			})
		})
		if count, _ := ways.Must2(stock.Get(ctx, "pen")); count != 50 {
			t.Fatalf("%d of 50 transactions count", count)
		}
	})
}

// contract: KV-33
func TestATransactionAKeyItReadChangesUnderEachTimeGivesUpWithAConflict(t *testing.T) {
	patience := core.RacePatience
	core.RacePatience = 0
	defer func() { core.RacePatience = patience }()
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		stock := ways.Must(kv.OpenBucket[int64](store, "stock"))
		runs := int64(0)
		err := store.Tx(ctx, func(tx *tinystore.Tx) error {
			runs++
			count, _, err := stock.In(tx).Get(ctx, "pen")
			if err != nil {
				return err
			}
			if err := stock.Set(ctx, "pen", runs); err != nil {
				return err
			}
			return stock.In(tx).Set(ctx, "pen", count-1)
		})
		is(t, err, tinystore.ErrConflict)
		var e *tinystore.Error
		said := "store.tx: other writes came first each time it was tried, for 30 seconds: "
		if !errors.As(err, &e) || e.What["check"] != "0" || !strings.HasPrefix(err.Error(), said) {
			t.Fatalf("got %q", err)
		}
		if got, _ := ways.Must2(stock.Get(ctx, "pen")); runs != 8 || got != 8 {
			t.Fatalf("%d runs, the other writes left %d", runs, got)
		}
	})
}

// contract: CFG-18
func TestFiftyChangesOfOneSettingAtOnceAllCount(t *testing.T) {
	type limits struct {
		RPS int `json:"rps" config:"live"`
	}
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		config := ways.Must(tinystore.OpenConfig(ctx, store, "raced", limits{100}))
		atOnce(t, 50, func() error { return config.Update(ctx, func(l *limits) { l.RPS++ }) })
		if rps := config.Get().RPS; rps != 150 {
			t.Fatalf("%d, not 150", rps)
		}
	})
}
