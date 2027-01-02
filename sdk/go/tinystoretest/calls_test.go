package tinystoretest_test

import (
	"context"
	"errors"
	"fmt"
	"regexp"
	"strings"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/channels"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/jobs"
	"tinyshed.org/tinystore/kv"
	"tinyshed.org/tinystore/records"
	"tinyshed.org/tinystore/sqldb"
	"tinyshed.org/tinystore/tinystoretest"
)

const traceID = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1"

// pages opens a database with fifty rows in the store.
func pages(t *testing.T, store *tinystore.Store) *sqldb.DB {
	t.Helper()
	ctx := context.Background()
	db := ways.Must(sqldb.Open(ctx, store, "app"))
	ways.Must(db.Exec(ctx, "create table pages (id integer primary key, title text)"))
	for id := range 50 {
		ways.Must(db.Exec(ctx, "insert into pages values (?, ?)", id, fmt.Sprintf("page %d", id)))
	}
	return db
}

func TestTheCallsRecordedThroughEveryWay(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := pages(t, store)
		sessions := ways.Must(kv.OpenBucket[int](store, "sessions"))
		ways.Must(0, sessions.Set(ctx, "before", 1))
		emails := ways.Must(jobs.OpenQueue[int](store, "emails"))
		chat := ways.Must(channels.OpenChannel[string](store, "chat"))
		calls := ways.Must(tinystoretest.RecordCalls(store, func() error {
			for id := range 50 {
				if _, err := sqldb.Scalar[string](ctx, db, "select title\n\tfrom pages where id = ?", id); err != nil {
					return err
				}
			}
			ways.Must2(sessions.Get(ctx, "before"))
			ways.Must(emails.Add(ctx, 1))
			ways.Must(0, chat.Publish(ctx, "hi"))
			if err := db.Tx(ctx, func(tx *sqldb.Tx) error {
				_, err := tx.Exec(ctx, "update pages set title = ? where id = ?", "new", 1)
				return err
			}); err != nil {
				return err
			}
			return store.Tx(ctx, func(tx *tinystore.Tx) error {
				held, _, err := sessions.In(tx).Get(ctx, "a")
				if err != nil {
					return err
				}
				return sessions.In(tx).Set(ctx, "a", held+1)
			})
		}))
		var made []string
		for _, call := range calls[50:] {
			made = append(made, fmt.Sprintf("%s %s %v", call.Method, call.Name, call.InTx))
		}
		want := "kv.get sessions false, jobs.add emails false, channels.publish chat false, sql.tx app false, " +
			"sql.exec app true, kv.get sessions true, kv.tx sessions false"
		if got := strings.Join(made, ", "); got != want {
			t.Fatalf("the calls after the loop:\n%s\nnot\n%s", got, want)
		}
		summary := calls.Summary()
		loop := regexp.MustCompile(`^57 calls\n  ×50 sql\.scalar app select title from pages where id = \?  \(.* ms, calls_test\.go:\d+\)\n`)
		if !loop.MatchString(summary) {
			t.Fatal(summary)
		}
	})
}

func TestARecordingGivesItsWorksErrorAndEndsWithIt(t *testing.T) {
	if ways.Library() == "" {
		t.Skip("the core's library is not built")
	}
	defer ways.Recover(t)
	ctx := context.Background()
	store := tinystoretest.Open(t)
	kept := ways.Must(kv.OpenBucket[int](store, "kept"))
	mine := errors.New("mine")
	calls, err := tinystoretest.RecordCalls(store, func() error {
		ways.Must2(kept.Get(ctx, "a"))
		return mine
	})
	ways.Must2(kept.Get(ctx, "b"))
	if !errors.Is(err, mine) || len(calls) != 1 || calls[0].Took <= 0 {
		t.Fatalf("%v: %+v", err, calls)
	}
}

// contract: WIRE-17
func TestTheCallsOfATraceAreSummedWithNoValueInThem(t *testing.T) {
	if ways.Library() == "" {
		t.Skip("the core's library is not built")
	}
	defer ways.Recover(t)
	store := tinystoretest.Open(t, tinystore.TraceCalls())
	db := pages(t, store)
	ctx := records.WithTrace(context.Background(), traceID, "")
	for id := range 20 {
		ways.Must(db.Exec(ctx, "update pages set title = ? where id = ?", "a secret", id))
	}
	seen := ways.Must(store.Calls(context.Background(), traceID))
	if seen.Count != 20 || len(seen.Calls) != 1 || seen.Took <= 0 {
		t.Fatalf("%+v", seen)
	}
	if got := seen.Calls[0]; got.Method != "sql.exec" || got.Name != "app" || got.Text != "update pages set title = ? where id = ?" {
		t.Fatalf("%+v", got)
	}
	if !strings.HasPrefix(seen.Summary(), "20 calls, ") || strings.Contains(seen.Summary(), "secret") {
		t.Fatal(seen.Summary())
	}
}

func TestASlowTraceIsKeptAndNotAQuickOne(t *testing.T) {
	if ways.Library() == "" {
		t.Skip("the core's library is not built")
	}
	defer ways.Recover(t)
	background := context.Background()
	store := tinystoretest.Open(t, tinystore.TraceCalls(tinystore.SlowerThan(40*time.Millisecond)))
	kept := ways.Must(kv.OpenBucket[int](store, "kept"))
	ways.Must2(kept.Get(background, "warm"))
	ways.Must2(kept.Get(records.WithTrace(background, traceID, ""), "a"))
	slowID := strings.Repeat("b2", 16)
	slow := records.WithTrace(background, slowID, "")
	ways.Must2(kept.Get(slow, "a"))
	time.Sleep(80 * time.Millisecond)
	ways.Must2(kept.Get(slow, "a"))
	if seen := ways.Must(store.Calls(background, traceID)); seen.Count != 0 {
		t.Fatalf("a quick trace was kept: %s", seen.Summary())
	}
	if seen := ways.Must(store.Calls(background, slowID)); seen.Count != 2 || seen.Took < 75*time.Millisecond {
		t.Fatalf("a slow trace: %s", seen.Summary())
	}
}

func TestATraceIsWrittenOnceItIsQuietAndByTheClose(t *testing.T) {
	if ways.Library() == "" {
		t.Skip("the core's library is not built")
	}
	defer ways.Recover(t)
	background := context.Background()
	dir := t.TempDir()
	traced := records.WithTrace(background, traceID, "")
	store := ways.Must(tinystore.Open(background, dir, tinystore.Embedded(), tinystore.TraceCalls()))
	kept := ways.Must(kv.OpenBucket[int](store, "kept"))
	ways.Must2(kept.Get(traced, "a"))
	time.Sleep(1700 * time.Millisecond)
	written := ways.Must(records.OpenEvents(store, "tinystore_calls"))
	if n := ways.Must(written.Count(background, records.Query{})); n != 1 {
		t.Fatalf("%d events of a quiet trace", n)
	}
	ways.Must2(kept.Get(traced, "a"))
	ways.Must(0, store.Close())
	again := ways.Must(tinystore.Open(background, dir, tinystore.Embedded()))
	defer func() { _ = again.Close() }()
	if seen := ways.Must(again.Calls(background, traceID)); seen.Count != 2 {
		t.Fatal(seen.Summary())
	}
}

func TestAnOpenThatWouldKeepNoTraceIsRefused(t *testing.T) {
	for _, opt := range []tinystore.TraceCallsOption{tinystore.Sample(0), tinystore.Sample(2), tinystore.SlowerThan(-1)} {
		if _, err := tinystore.Open(context.Background(), t.TempDir(), tinystore.TraceCalls(opt)); !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("an open that would keep no trace: %v", err)
		}
	}
}
