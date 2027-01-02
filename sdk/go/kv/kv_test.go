package kv_test

import (
	"context"
	"errors"
	"math"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/kv"
)

type Session struct {
	Device string `json:"device"`
	User   int    `json:"user"`
}

func check(t *testing.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}

func is(t *testing.T, err error, kind error) {
	t.Helper()
	if !errors.Is(err, kind) {
		t.Fatalf("got %v, want %v", err, kind)
	}
}

func TestAValueComesBackAsItWentInUnderItsOwner(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		sessions := ways.Must(kv.OpenBucket[Session](store, "sessions"))
		check(t, sessions.Under(7).Set(ctx, "token", Session{"phone", 1}))
		got, found := ways.Must2(sessions.Under(7).Get(ctx, "token"))
		if !found || got != (Session{"phone", 1}) {
			t.Fatalf("got %v %v", got, found)
		}
		if !ways.Must(sessions.Under("7").Has(ctx, "token")) {
			t.Fatal("an owner 7 and \"7\" are one branch")
		}
		if _, found := ways.Must2(sessions.Get(ctx, "token")); found {
			t.Fatal("the root holds nothing")
		}
		if _, found := ways.Must2(sessions.Under(8).Get(ctx, "token")); found {
			t.Fatal("another owner holds nothing")
		}
	})
}

func TestAStaleVersionIsAConflictNamingItsBucketAndKey(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		sessions := ways.Must(kv.OpenBucket[Session](store, "sessions"))
		check(t, sessions.Set(ctx, "k", Session{"a", 1}))
		first, _ := ways.Must2(sessions.Entry(ctx, "k"))
		check(t, sessions.Set(ctx, "k", Session{"b", 2}, kv.IfVersion(first.Version)))
		err := sessions.Set(ctx, "k", Session{"c", 3}, kv.IfVersion(first.Version))
		is(t, err, tinystore.ErrConflict)
		if !strings.Contains(err.Error(), `kv bucket sessions: key "k"`) {
			t.Fatalf("the conflict names %q", err)
		}
		var e *tinystore.Error
		if !errors.As(err, &e) || e.Kind != tinystore.Conflict {
			t.Fatalf("errors.As gives %v", e)
		}
		got, _ := ways.Must2(sessions.Get(ctx, "k"))
		if got.Device != "b" {
			t.Fatalf("got %v", got)
		}
	})
}

// State is what a student keeps across devices, as issue 41 reported it.
type State struct {
	Pinned []int `json:"pinned"`
	Read   []int `json:"read"`
}

// contract: KV-14
func TestUpdatesRacingOnAKeyBothKeepTheirChangeTheKeyThereOrCreated(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		states := ways.Must(kv.OpenBucket[State](store, "user-state"))
		// a phone pins a course while a laptop marks a page read: each change
		// waits at its first run for the other's, so that both read one version
		raced := func(key string) int64 {
			var runs atomic.Int64
			var bothRead, done sync.WaitGroup
			bothRead.Add(2)
			device := func(change func(*State)) {
				defer done.Done()
				first := true
				_, _, err := states.Update(ctx, key, func(state State, _ bool) (State, bool) {
					runs.Add(1)
					if first {
						first = false
						bothRead.Done()
						bothRead.Wait()
					}
					change(&state)
					return state, true
				})
				if err != nil {
					t.Error(err)
				}
			}
			done.Add(2)
			go device(func(s *State) { s.Pinned = append(s.Pinned, 2518) })
			go device(func(s *State) { s.Read = append(s.Read, 105564) })
			done.Wait()
			return runs.Load()
		}
		check(t, states.Set(ctx, "97516", State{Pinned: []int{}, Read: []int{}}))
		if runs := raced("97516"); runs != 3 {
			t.Fatalf("the change written second ran again: %d runs", runs)
		}
		if raced("41207") != 3 {
			t.Fatal("of two creates, the one refused ran again")
		}
		for _, key := range []string{"97516", "41207"} {
			got, _ := ways.Must2(states.Get(ctx, key))
			if len(got.Pinned) != 1 || got.Pinned[0] != 2518 || len(got.Read) != 1 || got.Read[0] != 105564 {
				t.Fatalf("%s: %+v", key, got)
			}
		}
	})
}

// contract: KV-14
func TestAnUpdateWhoseChangeReturnsFalseWritesNothing(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		visits := ways.Must(kv.OpenBucket[int64](store, "visits"))
		check(t, visits.Set(ctx, "ann", 7))
		before, _ := ways.Must2(visits.Entry(ctx, "ann"))
		unchanged := func(count int64, found bool) (int64, bool) { return count, false }
		if count, found, err := visits.Update(ctx, "ann", unchanged); err != nil || !found || count != 7 {
			t.Fatalf("got %d %v %v", count, found, err)
		}
		if after, _ := ways.Must2(visits.Entry(ctx, "ann")); string(after.Version) != string(before.Version) {
			t.Fatal("a change that returns false wrote")
		}
		if _, found, err := visits.Update(ctx, "bob", unchanged); err != nil || found {
			t.Fatalf("got %v %v", found, err)
		}
		counted := func(count int64, _ bool) (int64, bool) { return count + 1, true }
		if count, found, err := visits.Update(ctx, "bob", counted); err != nil || !found || count != 1 {
			t.Fatalf("a key not there is created: %d %v %v", count, found, err)
		}
		if count, _, err := visits.Under(42).Update(ctx, "ann", counted); err != nil || count != 1 {
			t.Fatalf("a branch's own key: %d %v", count, err)
		}
	})
}

// contract: KV-14
func TestAnUpdateAnotherWriteComesBeforeEachTryGivesUpWithAConflict(t *testing.T) {
	patience := core.RacePatience
	core.RacePatience = 0
	defer func() { core.RacePatience = patience }()
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		visits := ways.Must(kv.OpenBucket[int64](store, "visits"))
		runs := int64(0)
		_, _, err := visits.Update(ctx, "ann", func(count int64, _ bool) (int64, bool) {
			runs++
			check(t, visits.Set(ctx, "ann", -runs))
			return count + 1, true
		})
		is(t, err, tinystore.ErrConflict)
		if want := `kv bucket visits: key "ann": other writes came first each time it was tried, for 30 seconds`; err.Error() != want {
			t.Fatalf("got %q", err)
		}
		if got, _ := ways.Must2(visits.Get(ctx, "ann")); runs != 8 || got != -8 {
			t.Fatalf("%d runs, the other writes left %d", runs, got)
		}
		refused := store.Tx(ctx, func(tx *tinystore.Tx) error {
			_, _, err := visits.In(tx).Update(ctx, "ann", func(count int64, _ bool) (int64, bool) { return count + 1, true })
			return err
		})
		is(t, refused, tinystore.ErrInvalid)
	})
}

func TestAnExpiryHoldsTheKeyUntilItsTimeAndExpireMovesItEitherWay(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		drafts := ways.Must(kv.OpenBucket[string](store, "drafts"))
		check(t, drafts.Set(ctx, "d", "hello", kv.TTL(time.Hour)))
		entry, _ := ways.Must2(drafts.Entry(ctx, "d"))
		if !entry.ExpiresAt.After(time.Now().Add(59 * time.Minute)) {
			t.Fatalf("expires at %v", entry.ExpiresAt)
		}
		check(t, drafts.Expire(ctx, "d", 2*time.Hour))
		entry, _ = ways.Must2(drafts.Entry(ctx, "d"))
		if !entry.ExpiresAt.After(time.Now().Add(119 * time.Minute)) {
			t.Fatalf("expires at %v", entry.ExpiresAt)
		}
		check(t, drafts.ExpireAt(ctx, "d", time.Now().Add(time.Minute)))
		entry, _ = ways.Must2(drafts.Entry(ctx, "d"))
		if !entry.ExpiresAt.Before(time.Now().Add(61 * time.Second)) {
			t.Fatalf("expires at %v", entry.ExpiresAt)
		}
		check(t, drafts.Set(ctx, "gone", "x", kv.ExpiresAt(time.Now().Add(-time.Second))))
		if _, found := ways.Must2(drafts.Get(ctx, "gone")); found {
			t.Fatal("a key past its expiry holds nothing")
		}
	})
}

func TestCreateAndAddWriteAKeyOnlyWhereNoneIsAndSaySo(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		seen := ways.Must(kv.OpenBucket[struct{}](store, "stripe-events", kv.TTL(7*24*time.Hour)))
		if !ways.Must(seen.Add(ctx, "evt_1")) || ways.Must(seen.Add(ctx, "evt_1")) {
			t.Fatal("add says whether it added")
		}
		if !ways.Must(seen.Has(ctx, "evt_1")) {
			t.Fatal("a set holds its member")
		}
		names := ways.Must(kv.OpenBucket[string](store, "names"))
		if !ways.Must(names.Create(ctx, "ada", "Lovelace")) || ways.Must(names.Create(ctx, "ada", "Byron")) {
			t.Fatal("create says whether it created")
		}
		if got, _ := ways.Must2(names.Get(ctx, "ada")); got != "Lovelace" {
			t.Fatalf("got %q", got)
		}
	})
}

func TestTakeReadsAndBurnsAndDeleteSaysWhetherTheKeyWasThere(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		codes := ways.Must(kv.OpenBucket[int64](store, "login-codes", kv.TTL(15*time.Minute)))
		check(t, codes.Set(ctx, "123456", 42))
		if got, found := ways.Must2(codes.Take(ctx, "123456")); !found || got != 42 {
			t.Fatalf("took %v %v", got, found)
		}
		if _, found := ways.Must2(codes.Take(ctx, "123456")); found {
			t.Fatal("a code is taken once")
		}
		check(t, codes.Set(ctx, "654321", 7))
		if !ways.Must(codes.Delete(ctx, "654321")) || ways.Must(codes.Delete(ctx, "654321")) {
			t.Fatal("delete says whether the key was there")
		}
	})
}

func TestClearEmptiesABranchAndThoseUnderIt(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		carts := ways.Must(kv.OpenBucket[int64](store, "carts"))
		check(t, carts.Under("u1").Set(ctx, "a", 1))
		check(t, carts.Under("u1", "saved").Set(ctx, "b", 2))
		check(t, carts.Under("u2").Set(ctx, "a", 3))
		check(t, carts.Under("u1").Clear(ctx))
		if _, found := ways.Must2(carts.Under("u1").Get(ctx, "a")); found {
			t.Fatal("the branch is empty")
		}
		if _, found := ways.Must2(carts.Under("u1", "saved").Get(ctx, "b")); found {
			t.Fatal("a branch under it is empty")
		}
		if got, _ := ways.Must2(carts.Under("u2").Get(ctx, "a")); got != 3 {
			t.Fatal("another branch keeps its keys")
		}
	})
}

// contract: KV-15
func TestCountIsHowManyKeysAllWalksTheBranchItsOwnAnExpiredKeyNotCounted(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		uploads := ways.Must(kv.OpenBucket[int64](store, "upload-slots"))
		if n := ways.Must(uploads.Count(ctx)); n != 0 {
			t.Fatalf("an empty bucket counts %d", n)
		}
		check(t, uploads.Set(ctx, "a", 1))
		check(t, uploads.Set(ctx, "gone", 2, kv.ExpiresAt(time.Now().Add(-time.Second))))
		check(t, uploads.Under("u1").Set(ctx, "b", 3))
		check(t, uploads.Under("u1").Set(ctx, "c", 4))
		if n := ways.Must(uploads.Count(ctx)); n != 1 {
			t.Fatalf("the root's own live keys count %d", n)
		}
		if n := ways.Must(uploads.Under("u1").Count(ctx)); n != 2 {
			t.Fatalf("a branch counts %d", n)
		}
		check(t, uploads.Under("u1").Clear(ctx))
		if n := ways.Must(uploads.Under("u1").Count(ctx)); n != 0 {
			t.Fatalf("a cleared branch counts %d", n)
		}
	})
}

func TestListReadsAPageInTheOrderOfTheKeysAndAllWalksEveryPage(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		pages := ways.Must(kv.OpenBucket[int64](store, "pages")).Under("p")
		for i := range 25 {
			check(t, pages.Set(ctx, keyOf(i), int64(i)))
		}
		first := ways.Must(pages.List(ctx, kv.Limit(10)))
		if len(first.Items) != 10 || first.Items[0].Key != "k00" || first.Next != "k09" {
			t.Fatalf("first page %v next %q", first.Items, first.Next)
		}
		second := ways.Must(pages.List(ctx, kv.Limit(10), kv.After(first.Next)))
		if second.Items[0].Key != "k10" {
			t.Fatalf("second page starts at %q", second.Items[0].Key)
		}
		var walked []int64
		for entry, err := range pages.All(ctx, kv.Limit(7)) {
			check(t, err)
			walked = append(walked, entry.Value)
		}
		if len(walked) != 25 || walked[24] != 24 {
			t.Fatalf("walked %v", walked)
		}
	})
}

func keyOf(i int) string {
	return "k" + string(rune('0'+i/10)) + string(rune('0'+i%10))
}

func TestTTLAndIdleAreOneOrTheOtherAndANameIsCheckedBeforeAnythingLeaves(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		_, err := kv.OpenBucket[string](store, "both", kv.TTL(time.Hour), kv.Idle(time.Hour))
		is(t, err, tinystore.ErrInvalid)
		_, err = kv.OpenBucket[string](store, "Bad Name")
		is(t, err, tinystore.ErrInvalid)
		_, err = kv.OpenBucket[string](store, "negative", kv.TTL(-time.Second))
		is(t, err, tinystore.ErrInvalid)
	})
}

func TestEachTypeKeepsItsValuesAsTheCoreKeepsARustType(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		strs := ways.Must(kv.OpenBucket[string](store, "strings"))
		check(t, strs.Set(ctx, "s", "héllo 😀"))
		if got, _ := ways.Must2(strs.Get(ctx, "s")); got != "héllo 😀" {
			t.Fatalf("got %q", got)
		}
		raw := ways.Must(kv.OpenBucket[[]byte](store, "bytes"))
		check(t, raw.Set(ctx, "b", []byte{0, 255, 7}))
		if got, _ := ways.Must2(raw.Get(ctx, "b")); string(got) != string([]byte{0, 255, 7}) {
			t.Fatalf("got %v", got)
		}
		floats := ways.Must(kv.OpenBucket[float64](store, "floats"))
		check(t, floats.Set(ctx, "f", math.Copysign(0, -1)))
		if got, _ := ways.Must2(floats.Get(ctx, "f")); !math.Signbit(got) {
			t.Fatal("-0 keeps its sign")
		}
		flags := ways.Must(kv.OpenBucket[bool](store, "flags"))
		check(t, flags.Set(ctx, "on", true))
		if got, _ := ways.Must2(flags.Get(ctx, "on")); !got {
			t.Fatal("true reads back true")
		}
		panels := ways.Must(kv.OpenBucket[[]Session](store, "panels"))
		check(t, panels.Set(ctx, "p", []Session{{"a", 1}, {"b", 2}}))
		if got, _ := ways.Must2(panels.Get(ctx, "p")); len(got) != 2 || got[1] != (Session{"b", 2}) {
			t.Fatalf("got %v", got)
		}
		check(t, strs.Set(ctx, "mixed", "text"))
		mixed := ways.Must(kv.OpenBucket[int64](store, "strings"))
		_, _, err := mixed.Get(ctx, "mixed")
		is(t, err, tinystore.ErrCorrupt)
		// a uint64 past an int64 is kept, as Rust keeps a u64
		wide := ways.Must(kv.OpenBucket[uint64](store, "wide"))
		check(t, wide.Set(ctx, "j", math.MaxUint64))
		if got, _ := ways.Must2(wide.Get(ctx, "j")); got != math.MaxUint64 {
			t.Fatalf("the largest uint64 reads back %d", got)
		}
	})
}

func TestAddGivesTheNewCountEachBranchApartAndAnAbsentCounterIsZero(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		attempts := ways.Must(kv.OpenCounters(store, "login-attempts", kv.TTL(15*time.Minute)))
		if ways.Must(attempts.Add(ctx, "10.0.0.1", 1)) != 1 || ways.Must(attempts.Add(ctx, "10.0.0.1", 4)) != 5 {
			t.Fatal("add gives the new count")
		}
		if ways.Must(attempts.Under("eu").Add(ctx, "10.0.0.1", 1)) != 1 {
			t.Fatal("a branch counts apart")
		}
		if ways.Must(attempts.Get(ctx, "10.0.0.2")) != 0 {
			t.Fatal("an absent counter is 0")
		}
		if !ways.Must(attempts.Delete(ctx, "10.0.0.1")) || ways.Must(attempts.Get(ctx, "10.0.0.1")) != 0 {
			t.Fatal("delete removes the counter")
		}
		check(t, attempts.Clear(ctx))
		if ways.Must(attempts.Under("eu").Get(ctx, "10.0.0.1")) != 0 {
			t.Fatal("clear removes the branches under it")
		}
		hits := ways.Must(kv.OpenCounters(store, "page-hits", kv.FlushEvery(time.Second)))
		var adding sync.WaitGroup
		for range 20 {
			adding.Add(1)
			go func() {
				defer adding.Done()
				_, err := hits.Add(ctx, "/", 1)
				if err != nil {
					t.Error(err)
				}
			}()
		}
		adding.Wait()
		if ways.Must(hits.Get(ctx, "/")) != 20 {
			t.Fatal("counters kept in memory count all the same")
		}
	})
}

func TestARateLimitLetsItsBurstThroughThenSaysWhenToTryAgain(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		api := ways.Must(kv.OpenRateLimit(store, "api", kv.Rate(2, time.Minute)))
		tenant := api.Under("tenant-7")
		first := ways.Must(tenant.Allow(ctx, "user-1"))
		if !first.OK || first.Left != 1 || !first.RetryAt.IsZero() {
			t.Fatalf("first %+v", first)
		}
		if ways.Must(tenant.Allow(ctx, "user-1")).Left != 0 {
			t.Fatal("the burst is spent")
		}
		third := ways.Must(tenant.Allow(ctx, "user-1"))
		if third.OK || !third.RetryAt.After(time.Now().Add(29*time.Second)) {
			t.Fatalf("third %+v", third)
		}
		if !ways.Must(api.Allow(ctx, "user-1")).OK {
			t.Fatal("another branch counts apart")
		}
		_, err := tenant.Allow(ctx, "user-2", kv.Uses(3))
		is(t, err, tinystore.ErrInvalid)
		check(t, tenant.Reset(ctx, "user-1"))
		if !ways.Must(tenant.Allow(ctx, "user-1")).OK {
			t.Fatal("a reset key starts afresh")
		}
		_, err = kv.OpenRateLimit(store, "bad")
		is(t, err, tinystore.ErrInvalid)
	})
}

func TestAQuotaCountsInEveryWindowOrInNoneAndGivesUsesBack(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		ai := ways.Must(kv.OpenQuota(store, "ai", kv.Window("daily", 2, 24*time.Hour), kv.Window("weekly", 3, 7*24*time.Hour)))
		first := ways.Must(ai.Allow(ctx, "user-1"))
		daily := first.Windows["daily"]
		if !first.OK || daily.Used != 1 || daily.Limit != 2 || daily.Left != 1 || first.Windows["weekly"].Left != 2 {
			t.Fatalf("first %+v", first)
		}
		if !daily.ResetsAt.After(time.Now()) {
			t.Fatal("a window resets later")
		}
		ways.Must(ai.Allow(ctx, "user-1"))
		if ways.Must(ai.Allow(ctx, "user-1")).OK {
			t.Fatal("a full window refuses")
		}
		check(t, ai.Refund(ctx, "user-1"))
		if !ways.Must(ai.Allow(ctx, "user-1")).OK {
			t.Fatal("a refund gives a use back")
		}
		check(t, ai.Reset(ctx, "user-1"))
		if ways.Must(ai.Peek(ctx, "user-1")).Windows["daily"].Used != 0 {
			t.Fatal("a reset forgets the uses")
		}
	})
}

// contract: KV-25
func TestARefundOfAnAnswerGoesToTheWindowsItWasCountedIn(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		tokens := ways.Must(kv.OpenQuota(store, "held", kv.Window("short", 10, time.Second), kv.Window("daily", 50, 24*time.Hour)))
		held := ways.Must(tokens.Allow(ctx, "team-1", kv.Uses(4)))
		time.Sleep(time.Until(held.Windows["short"].ResetsAt) + 20*time.Millisecond)
		ways.Must(tokens.Allow(ctx, "team-1", kv.Uses(2)))
		check(t, tokens.Refund(ctx, "team-1", kv.Uses(3), kv.Of(held)))
		now := ways.Must(tokens.Peek(ctx, "team-1")).Windows
		if now["short"].Used != 2 || now["daily"].Used != 3 {
			t.Fatalf("after the refund %+v", now)
		}
		api := ways.Must(kv.OpenRateLimit(store, "no-windows", kv.Rate(1, time.Second)))
		is(t, tokens.Refund(ctx, "team-1", kv.Of(ways.Must(api.Allow(ctx, "k")))), tinystore.ErrInvalid)
	})
}

// contract: KV-26, KV-27
func TestAnAllowWaitsForItsTurnAndTheEndOfItsContextLeavesTheLine(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		api := ways.Must(kv.OpenRateLimit(store, "turns", kv.Rate(10, 2*time.Second), kv.Burst(1)))
		turn := func(ctx context.Context) (kv.Allowance, error) {
			return api.Allow(ctx, "account-1", kv.Wait(10*time.Second))
		}
		if !ways.Must(turn(ctx)).OK {
			t.Fatal("its turn is now")
		}
		short, cancel := context.WithTimeout(ctx, 20*time.Millisecond)
		defer cancel()
		if _, err := turn(short); !errors.Is(err, context.DeadlineExceeded) {
			t.Fatalf("a wait past its context: %v", err)
		}
		began := time.Now()
		var wg sync.WaitGroup
		for range 3 {
			wg.Add(1)
			go func() {
				defer wg.Done()
				if got, err := turn(ctx); err != nil || !got.OK {
					t.Errorf("a turn: %+v, %v", got, err)
				}
			}()
		}
		wg.Wait()
		if took := time.Since(began); took < 400*time.Millisecond {
			t.Fatalf("three turns in %s", took)
		}
		hurried := ways.Must(api.Allow(ctx, "account-1", kv.Wait(time.Millisecond)))
		if hurried.OK || hurried.RetryAt.IsZero() {
			t.Fatalf("hurried %+v", hurried)
		}
	})
}

// contract: KV-22
func TestAPausedKeyPassesNothingUntilItsPauseEndsWhichOnlyGrowsAndAResetEnds(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		api := ways.Must(kv.OpenRateLimit(store, "remote", kv.Rate(20, time.Second), kv.Burst(20)))
		until := time.Now().Add(time.Hour).Truncate(time.Millisecond)
		check(t, api.Pause(ctx, "account-1", until.Add(-time.Microsecond)))
		check(t, api.Pause(ctx, "account-1", until.Add(-time.Minute)))
		answer := ways.Must(api.Allow(ctx, "account-1"))
		if answer.OK || answer.Left != 0 || !answer.RetryAt.Equal(until) {
			t.Fatalf("paused %+v, until %s", answer, until)
		}
		if peeked := ways.Must(api.Peek(ctx, "account-1")); peeked.OK || !peeked.RetryAt.Equal(until) {
			t.Fatalf("peeked %+v", peeked)
		}
		if !ways.Must(api.Under("eu").Allow(ctx, "account-1")).OK {
			t.Fatal("another branch is not paused")
		}
		check(t, api.Reset(ctx, "account-1"))
		if ways.Must(api.Allow(ctx, "account-1")).Left != 19 {
			t.Fatal("a reset ends the pause")
		}
	})
}

// contract: KV-23, KV-24
func TestAChargeCountsPastTheLimitOfAWindowThatResetsAtALocalMidnight(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		tokens := ways.Must(kv.OpenQuota(store, "tokens",
			kv.WindowCalendar("daily", 1000, tinystore.Day, "Europe/Moscow"), kv.Window("ever", 20000, 365*24*time.Hour)))
		if !ways.Must(tokens.Charge(ctx, "team-1", 900)).OK {
			t.Fatal("a charge within the limits leaves room")
		}
		over := ways.Must(tokens.Charge(ctx, "team-1", 250))
		daily, ever := over.Windows["daily"], over.Windows["ever"]
		if over.OK || daily.Used != 1150 || daily.Left != 0 || ever.Used != 1150 || ever.Left != 18850 {
			t.Fatalf("over %+v", over)
		}
		// Moscow is three hours ahead of UTC all year
		if at := daily.ResetsAt.UTC(); at.Hour() != 21 || at.Minute() != 0 || !over.RetryAt.Equal(at) {
			t.Fatalf("resets at %s, retry at %s", at, over.RetryAt)
		}
		if ways.Must(tokens.Allow(ctx, "team-1")).OK {
			t.Fatal("the next use waits for the window")
		}
		if again := ways.Must(tokens.Charge(ctx, "team-1", 0)); again.OK || again.Windows["daily"].Used != 1150 {
			t.Fatalf("a charge of nothing counts nothing: %+v", again)
		}
		bad := ways.Must(kv.OpenQuota(store, "bad", kv.WindowCalendar("daily", 1, tinystore.Day, "Mars/Olympus")))
		_, err := bad.Peek(ctx, "k")
		is(t, err, tinystore.ErrInvalid)
	})
}

type Receipt struct {
	Receipt string `json:"receipt"`
}

func TestARunKeepsItsAnswerAndAnErrorKeepsNothing(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		charges := ways.Must(kv.OpenOnce[Receipt](store, "charges"))
		var ran atomic.Int32
		charge := func(context.Context) (Receipt, error) {
			n := ran.Add(1)
			return Receipt{"r-" + string(rune('0'+n))}, nil
		}
		if ways.Must(charges.Run(ctx, "order-1", charge)).Receipt != "r-1" || ways.Must(charges.Run(ctx, "order-1", charge)).Receipt != "r-1" {
			t.Fatal("the second run gets the first's answer")
		}
		if ran.Load() != 1 {
			t.Fatal("the function ran once")
		}
		if got, found := ways.Must2(charges.Get(ctx, "order-1")); !found || got.Receipt != "r-1" {
			t.Fatal("the answer is kept")
		}
		if !ways.Must(charges.Delete(ctx, "order-1")) || ways.Must(charges.Run(ctx, "order-1", charge)).Receipt != "r-2" {
			t.Fatal("a deleted answer runs again")
		}
		declines := ways.Must(kv.OpenOnce[string](store, "declines", kv.Keep(time.Hour)))
		timedOut := errors.New("the card network timed out")
		_, err := declines.Run(ctx, "order-2", func(context.Context) (string, error) { return "", timedOut })
		if !errors.Is(err, timedOut) {
			t.Fatalf("got %v", err)
		}
		if ways.Must(declines.Run(ctx, "order-2", func(context.Context) (string, error) { return "charged", nil })) != "charged" {
			t.Fatal("an error keeps nothing")
		}
		atOnce := ways.Must(kv.OpenOnce[int](store, "at-once")).Under("shop-1")
		var slow atomic.Int32
		var running sync.WaitGroup
		answers := make([]int, 2)
		for i := range 2 {
			running.Add(1)
			go func() {
				defer running.Done()
				answers[i], err = atOnce.Run(ctx, "order-3", func(context.Context) (int, error) {
					slow.Add(1)
					time.Sleep(50 * time.Millisecond)
					return 99, nil
				})
			}()
		}
		running.Wait()
		if answers[0] != 99 || answers[1] != 99 || slow.Load() != 1 {
			t.Fatalf("answers %v, ran %d", answers, slow.Load())
		}
	})
}

// contract: SEC-03, KV-21
func TestOnceOpenedEncryptedKeepsItsAnswersAndItsNameKeepsWhetherItIs(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		books := ways.Must(kv.OpenOnce[string](store, "grade-books", kv.Encrypted(), kv.Fresh(10*time.Minute), kv.Keep(time.Hour)))
		book := func(context.Context) (string, error) { return "grades of student 1", nil }
		if got := ways.Must(books.Fetch(ctx, "1", book)); got.Value != "grades of student 1" || got.Stale {
			t.Fatalf("got %+v", got)
		}
		again := func(context.Context) (string, error) { return "ran again", nil }
		if ways.Must(books.Run(ctx, "1", again)) != "grades of student 1" {
			t.Fatal("the kept answer")
		}
		if moved := ways.Must(books.Reseal(ctx)); moved != 0 {
			t.Fatalf("resealed %d, sealed with the store's own key already", moved)
		}
		plain := ways.Must(kv.OpenOnce[string](store, "grade-books"))
		_, _, err := plain.Get(ctx, "1")
		is(t, err, tinystore.ErrInvalid)
		if !strings.Contains(err.Error(), "the name holds encrypted once's answers, not once's answers") {
			t.Fatalf("got %v", err)
		}
		_, err = ways.Must(kv.OpenOnce[string](store, "plain-books")).Reseal(ctx)
		is(t, err, tinystore.ErrInvalid)
	})
}

func TestReadsDecideTheWritesWhichCommitTogether(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		stock := ways.Must(kv.OpenBucket[int64](store, "stock"))
		orders := ways.Must(kv.OpenBucket[string](store, "orders"))
		check(t, stock.Set(ctx, "sku-1", 1))
		check(t, store.Tx(ctx, func(tx *tinystore.Tx) error {
			left, _, err := stock.In(tx).Get(ctx, "sku-1")
			if err != nil || left < 1 {
				return err
			}
			if err := stock.In(tx).Set(ctx, "sku-1", left-1); err != nil {
				return err
			}
			if after, _, _ := stock.In(tx).Get(ctx, "sku-1"); after != 0 {
				t.Errorf("a read sees the transaction's own write, %d", after)
			}
			return orders.In(tx).Set(ctx, "o-1", "sku-1")
		}))
		if got, _ := ways.Must2(stock.Get(ctx, "sku-1")); got != 0 {
			t.Fatalf("stock %d", got)
		}
		if got, _ := ways.Must2(orders.Get(ctx, "o-1")); got != "sku-1" {
			t.Fatalf("order %q", got)
		}
		contended := ways.Must(kv.OpenBucket[int64](store, "contended"))
		check(t, contended.Set(ctx, "sku-2", 10))
		runs := 0
		check(t, store.Tx(ctx, func(tx *tinystore.Tx) error {
			runs++
			left, _, err := contended.In(tx).Get(ctx, "sku-2")
			if err != nil {
				return err
			}
			if runs == 1 {
				if err := contended.Set(ctx, "sku-2", 5); err != nil {
					return err
				}
			}
			return contended.In(tx).Set(ctx, "sku-2", left-1)
		}))
		if got, _ := ways.Must2(contended.Get(ctx, "sku-2")); runs != 2 || got != 4 {
			t.Fatalf("runs %d, left %d", runs, got)
		}
		notes := ways.Must(kv.OpenBucket[string](store, "notes"))
		changed := errors.New("changed my mind")
		err := store.Tx(ctx, func(tx *tinystore.Tx) error {
			if err := notes.In(tx).Set(ctx, "n", "draft"); err != nil {
				return err
			}
			return changed
		})
		if !errors.Is(err, changed) {
			t.Fatalf("got %v", err)
		}
		if _, found := ways.Must2(notes.Get(ctx, "n")); found {
			t.Fatal("an error writes nothing")
		}
	})
}

func TestTakeCreateDeleteAndClearAnswerAsTheCommitWillLeaveTheKeys(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		codes := ways.Must(kv.OpenBucket[int64](store, "tx-codes"))
		check(t, codes.Set(ctx, "c1", 1))
		check(t, codes.Under("u1").Set(ctx, "c2", 2))
		attempts := ways.Must(kv.OpenCounters(store, "tx-attempts"))
		check(t, store.Tx(ctx, func(tx *tinystore.Tx) error {
			in := codes.In(tx)
			if got, found, _ := in.Take(ctx, "c1"); !found || got != 1 {
				t.Errorf("took %d %v", got, found)
			}
			if _, found, _ := in.Get(ctx, "c1"); found {
				t.Error("a taken key holds nothing")
			}
			if created, _ := in.Create(ctx, "c1", 3); !created {
				t.Error("create writes where none is")
			}
			if created, _ := in.Create(ctx, "c1", 4); created {
				t.Error("create writes nowhere a key is")
			}
			if deleted, _ := in.Delete(ctx, "missing"); deleted {
				t.Error("delete says the key was not there")
			}
			if err := in.Under("u1").Clear(ctx); err != nil {
				return err
			}
			if _, found, _ := in.Under("u1").Get(ctx, "c2"); found {
				t.Error("a cleared branch holds nothing")
			}
			_, err := attempts.In(tx).Add(ctx, "ip", 2)
			return err
		}))
		if got, _ := ways.Must2(codes.Get(ctx, "c1")); got != 3 {
			t.Fatalf("c1 %d", got)
		}
		if ways.Must(attempts.Get(ctx, "ip")) != 2 {
			t.Fatal("the counter added with the commit")
		}
	})
}

func TestAHandleOfAnotherStoreIsRefused(t *testing.T) {
	ways.EachWay(t, func(t *testing.T, way ways.Way) {
		ctx := context.Background()
		store := ways.Open(t, way)
		other := ways.Open(t, way)
		theirs := ways.Must(kv.OpenBucket[int64](other, "stock"))
		err := store.Tx(ctx, func(tx *tinystore.Tx) error {
			_, _, err := theirs.In(tx).Get(ctx, "sku-1")
			return err
		})
		is(t, err, tinystore.ErrInvalid)
	})
}
