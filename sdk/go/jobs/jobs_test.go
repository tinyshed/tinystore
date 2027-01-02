package jobs_test

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/jobs"
	"tinyshed.org/tinystore/kv"
	"tinyshed.org/tinystore/sqldb"
)

type Reminder struct {
	UserID int    `json:"userId"`
	Text   string `json:"text"`
}

type Text struct {
	Text string `json:"text"`
}

func TestAnIDAddsAJobOnceSetMakesItWhateverItWasUpdateAndCancel(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		later := ways.Must(jobs.OpenQueue[Text](store, "later"))
		id := "chat:42:draft-1"
		if !ways.Must(later.Add(ctx, Text{"hi"}, jobs.ID(id), jobs.Delay(time.Hour))) {
			t.Fatal("the first add adds")
		}
		if ways.Must(later.Add(ctx, Text{"hi again"}, jobs.ID(id), jobs.Delay(time.Hour))) {
			t.Fatal("an id taken adds nothing")
		}
		added, found := ways.Must2(later.Get(ctx, id))
		if !found || added.State != jobs.StateScheduled || added.Value.Text != "hi" || added.Attempt != 0 {
			t.Fatalf("added %+v", added)
		}
		ways.Must(0, later.Set(ctx, id, Text{"edited"}, jobs.Delay(2*time.Hour)))
		if edited, _ := ways.Must2(later.Get(ctx, id)); edited.Value.Text != "edited" {
			t.Fatalf("edited %+v", edited)
		}
		if !ways.Must(later.Update(ctx, id, Text{"edited twice"})) {
			t.Fatal("an update of a job not started changes it")
		}
		if !ways.Must(later.Cancel(ctx, id)) {
			t.Fatal("a cancel takes the job")
		}
		if _, found := ways.Must2(later.Get(ctx, id)); found {
			t.Fatal("a cancelled job is gone")
		}
		if ways.Must(later.Update(ctx, id, Text{"too late"})) || ways.Must(later.Cancel(ctx, id)) {
			t.Fatal("an id with no job changes nothing")
		}
	})
}

// working runs a worker in the background, stopped by the returned function
// once its handlers under way answered.
func working[T any](t *testing.T, q *jobs.Queue[T], handler func(ctx context.Context, value T, run *jobs.Run) error, opts ...jobs.WorkOption) func() {
	t.Helper()
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan error, 1)
	go func() { done <- q.Work(ctx, handler, opts...) }()
	return func() {
		cancel()
		if err := <-done; err != nil {
			t.Errorf("work: %v", err)
		}
	}
}

func TestAWorkerRunsEachJobAsItFallsDueTheValueFirstAndTheRunSecond(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		reminders := ways.Must(jobs.OpenQueue[Reminder](store, "reminders"))
		var mu sync.Mutex
		var ran []string
		stop := working(t, reminders, func(ctx context.Context, r Reminder, run *jobs.Run) error {
			mu.Lock()
			defer mu.Unlock()
			ran = append(ran, r.Text+"|"+run.ID+"|"+string(rune('0'+run.Attempt)))
			return nil
		})
		ways.Must(reminders.Add(ctx, Reminder{1, "Call mom"}, jobs.ID("r1")))
		ways.Must(reminders.Add(ctx, Reminder{2, "Drink water"}))
		ways.Until(t, func() bool { mu.Lock(); defer mu.Unlock(); return len(ran) == 2 })
		stop()
		if ran[0] != "Call mom|r1|1" || ran[1] != "Drink water||1" {
			t.Fatalf("ran %v", ran)
		}
		if _, found := ways.Must2(reminders.Get(ctx, "r1")); found {
			t.Fatal("a done job is gone")
		}
	})
}

func TestWhatAHandlerReturnsSettlesItsJob(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		pushes := ways.Must(jobs.OpenQueue[string](store, "pushes", jobs.Backoff{Initial: time.Hour, Max: 2 * time.Hour}))
		for _, how := range []string{"done", "raised", "retry", "snooze", "fail"} {
			ways.Must(pushes.Add(ctx, how, jobs.ID(how)))
		}
		var ran atomic.Int32
		ways.Must(0, pushes.RunDue(ctx, func(ctx context.Context, how string, run *jobs.Run) error {
			ran.Add(1)
			switch how {
			case "raised":
				return errors.New("the provider is down")
			case "retry":
				return run.RetryAfter(10 * time.Minute)
			case "snooze":
				return run.Snooze(10 * time.Minute)
			case "fail":
				return run.Fail("the provider no longer knows the token")
			}
			return nil
		}))
		if ran.Load() != 5 {
			t.Fatalf("ran %d", ran.Load())
		}
		if _, found := ways.Must2(pushes.Get(ctx, "done")); found {
			t.Fatal("done is gone")
		}
		raised, _ := ways.Must2(pushes.Get(ctx, "raised"))
		if raised.State != jobs.StateScheduled || raised.Attempt != 1 || raised.Error != "the provider is down" {
			t.Fatalf("raised %+v", raised)
		}
		if retry, _ := ways.Must2(pushes.Get(ctx, "retry")); retry.State != jobs.StateScheduled || retry.Attempt != 1 {
			t.Fatalf("retry %+v", retry)
		}
		if snooze, _ := ways.Must2(pushes.Get(ctx, "snooze")); snooze.State != jobs.StateScheduled || snooze.Attempt != 0 {
			t.Fatalf("snooze %+v", snooze)
		}
		if fail, _ := ways.Must2(pushes.Get(ctx, "fail")); fail.State != jobs.StateFailed || fail.Error != "the provider no longer knows the token" {
			t.Fatalf("fail %+v", fail)
		}
		// contract: JOB-03
		if !ways.Must(pushes.Add(ctx, "fail", jobs.ID("fail"))) {
			t.Fatal("a failed job holds no id")
		}
		if again, _ := ways.Must2(pushes.Get(ctx, "fail")); again.State != jobs.StateWaiting || again.Error != "the provider no longer knows the token" {
			t.Fatalf("again %+v", again)
		}
	})
}

func TestAStepOneAttemptKeptIsFoundByTheNext(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		orders := ways.Must(jobs.OpenQueue[map[string]int](store, "orders"))
		ways.Must(orders.Add(ctx, map[string]int{"order": 7}, jobs.ID("order:7")))
		var charged atomic.Int32
		var attempts []string
		handle := func(ctx context.Context, _ map[string]int, run *jobs.Run) error {
			kept, err := jobs.Step(ctx, run, "charge", func(context.Context) (map[string]string, error) {
				charged.Add(1)
				return map[string]string{"charge": "ch_1"}, nil
			})
			if err != nil {
				return err
			}
			attempts = append(attempts, string(rune('0'+run.Attempt))+":"+kept["charge"])
			if run.Attempt == 1 {
				return run.RetryAt(time.Unix(0, 0))
			}
			return nil
		}
		ways.Must(0, orders.RunDue(ctx, handle))
		if strings.Join(attempts, ",") != "1:ch_1,2:ch_1" || charged.Load() != 1 {
			t.Fatalf("attempts %v, charged %d", attempts, charged.Load())
		}
	})
}

func TestWhatAHandlerReportsShowsWhileItsJobRunsAndACancelEndsItsCtx(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		videos := ways.Must(jobs.OpenQueue[map[string]int](store, "videos"))
		ways.Must(videos.Add(ctx, map[string]int{"video": 3}, jobs.ID("video:3")))
		released := make(chan struct{})
		stop := working(t, videos, func(ctx context.Context, _ map[string]int, run *jobs.Run) error {
			run.SetProgress(map[string]int{"frames": 120})
			<-released
			return nil
		})
		ways.Until(t, func() bool {
			job, _, _ := videos.Get(ctx, "video:3")
			return job.Progress != nil
		})
		running, _ := ways.Must2(videos.Get(ctx, "video:3"))
		if running.State != jobs.StateRunning || string(running.Progress) != `{"frames":120}` {
			t.Fatalf("running %+v %s", running, running.Progress)
		}
		close(released)
		stop()

		exports := ways.Must(jobs.OpenQueue[map[string]int](store, "exports"))
		ways.Must(exports.Add(ctx, map[string]int{"report": 9}, jobs.ID("export:9")))
		var ended atomic.Bool
		stop = working(t, exports, func(ctx context.Context, _ map[string]int, run *jobs.Run) error {
			<-ctx.Done()
			ended.Store(true)
			return run.Fail("it should settle nothing")
		})
		ways.Until(t, func() bool {
			job, _, _ := exports.Get(ctx, "export:9")
			return job.State == jobs.StateRunning
		})
		if !ways.Must(exports.Cancel(ctx, "export:9")) {
			t.Fatal("a cancel takes a running job")
		}
		ways.Until(t, ended.Load)
		stop()
		if _, found := ways.Must2(exports.Get(ctx, "export:9")); found {
			t.Fatal("what a cancelled handler returns settles nothing")
		}
	})
}

func TestAWatchFollowsItsJobToItsEnd(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		clips := ways.Must(jobs.OpenQueue[map[string]int](store, "clips"))
		ways.Must(clips.Add(ctx, map[string]int{"clip": 1}, jobs.ID("clip:1")))
		var mu sync.Mutex
		var seen []string
		watched := make(chan struct{})
		go func() {
			defer close(watched)
			for job, err := range clips.Watch(ctx, "clip:1") {
				if err != nil {
					t.Error(err)
					return
				}
				mu.Lock()
				seen = append(seen, string(job.State)+" "+string(job.Progress))
				mu.Unlock()
			}
		}()
		ways.Until(t, func() bool { mu.Lock(); defer mu.Unlock(); return len(seen) > 0 })
		released := make(chan struct{})
		stop := working(t, clips, func(ctx context.Context, _ map[string]int, run *jobs.Run) error {
			run.SetProgress(0.5)
			<-released
			return nil
		})
		ways.Until(t, func() bool { mu.Lock(); defer mu.Unlock(); return seen[len(seen)-1] == "running 0.5" })
		close(released)
		<-watched
		stop()
		if seen[0] != "waiting " || seen[len(seen)-1] != "done 0.5" {
			t.Fatalf("seen %q", seen)
		}
		for range clips.Watch(ctx, "clip:never") {
			t.Fatal("an id with no job yields nothing")
		}
		ways.Must(clips.Add(ctx, map[string]int{"clip": 2}, jobs.ID("clip:2"), jobs.Delay(time.Hour)))
		var states []jobs.State
		for job, err := range clips.Watch(ctx, "clip:2") {
			if err != nil {
				t.Fatal(err)
			}
			states = append(states, job.State)
			if job.State == jobs.StateScheduled {
				ways.Must(clips.Cancel(ctx, "clip:2"))
			}
		}
		if len(states) != 2 || states[1] != jobs.StateCancelled {
			t.Fatalf("states %v", states)
		}
	})
}

func TestAScheduleKeepsItsOneJobAndACronNeedsATimeZone(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		nightly := ways.Must(jobs.OpenSchedule(store, "nightly", jobs.Cron("10 3 * * *", "Europe/Berlin")))
		working, cancel := context.WithCancel(ctx)
		done := make(chan error, 1)
		go func() {
			done <- nightly.Work(working, func(context.Context, *jobs.Run) error { return nil })
		}()
		ways.Until(t, func() bool { _, err := nightly.Get(ctx); return err == nil })
		job := ways.Must(nightly.Get(ctx))
		if job.State != jobs.StateScheduled || job.Repeat != "10 3 * * * Europe/Berlin" {
			t.Fatalf("job %+v", job)
		}
		// contract: JOB-21
		ways.Must(0, nightly.RunNow(ctx))
		ways.Until(t, func() bool { after, err := nightly.Get(ctx); return err == nil && after.LastRun != nil })
		if after := ways.Must(nightly.Get(ctx)); after.State != jobs.StateScheduled || !after.At.Equal(job.At) {
			t.Fatalf("its later times as they were: %+v", after)
		}
		cancel()
		ways.Must(0, <-done)
		if !ways.Must(nightly.Cancel(ctx)) {
			t.Fatal("cancel removes the schedule's job")
		}
		if err := nightly.RunNow(ctx); !errors.Is(err, tinystore.ErrNotFound) {
			t.Fatalf("a run now of a cancelled schedule: %v", err)
		}
		_, err := jobs.OpenSchedule(store, "digest", jobs.Cron("0 20 * * *", ""))
		if !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("got %v", err)
		}
		_, err = jobs.OpenSchedule(store, "neither")
		if !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("got %v", err)
		}
	})
}

// finding is a check that finds what the test set last.
type finding struct {
	mu    sync.Mutex
	holds bool
	err   error
}

func (f *finding) set(holds bool, err error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.holds, f.err = holds, err
}

func (f *finding) check(context.Context, *jobs.Run) (bool, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.holds, f.err
}

// contract: JOB-26, JOB-27
func TestAnAlertTellsItsQueuesWorkerWhenItFiresAndClearsAndACancelForgetsIt(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		notices := ways.Must(jobs.OpenQueue[jobs.Notice](store, "notices"))
		heard := make(chan jobs.Notice, 10)
		stopHearing := working(t, notices, func(_ context.Context, notice jobs.Notice, _ *jobs.Run) error {
			heard <- notice
			return nil
		})
		defer stopHearing()
		next := func() jobs.Notice {
			t.Helper()
			select {
			case notice := <-heard:
				return notice
			case <-time.After(10 * time.Second):
				t.Fatal("no notice within ten seconds")
				return jobs.Notice{}
			}
		}
		probe := &finding{holds: true}
		disk := ways.Must(jobs.OpenAlert(store, "disk", jobs.Every(time.Hour), jobs.Notify(notices)))
		checking, stop := context.WithCancel(ctx)
		defer stop()
		done := make(chan error, 1)
		go func() { done <- disk.Work(checking, probe.check) }()

		ways.Must(0, disk.RunNow(ctx))
		fired := next()
		if fired.Alert != "disk" || !fired.Firing || !fired.Since.Equal(fired.At) || time.Since(fired.At).Abs() > time.Minute {
			t.Fatalf("fired %+v", fired)
		}
		if status := ways.Must(disk.Get(ctx)); status.State != jobs.AlertFiring || !status.Since.Equal(fired.Since) {
			t.Fatalf("firing %+v", status)
		}

		probe.set(false, errors.New("disk: timed out"))
		ways.Must(0, disk.RunNow(ctx))
		ways.Until(t, func() bool { status, err := disk.Get(ctx); return err == nil && status.Error != "" })
		status := ways.Must(disk.Get(ctx))
		if status.State != jobs.AlertFiring || !status.Since.Equal(fired.Since) || !strings.Contains(status.Error, "disk: timed out") {
			t.Fatalf("a check that failed %+v", status)
		}

		probe.set(false, nil)
		ways.Must(0, disk.RunNow(ctx))
		cleared := next()
		if cleared.Alert != "disk" || cleared.Firing || !cleared.Since.Equal(fired.Since) {
			t.Fatalf("cleared %+v", cleared)
		}
		status = ways.Must(disk.Get(ctx))
		if status.State != jobs.AlertClear || !status.Since.IsZero() || status.Error != "" || status.CheckedAt.Before(cleared.At) {
			t.Fatalf("clear %+v", status)
		}

		stop()
		ways.Must(0, <-done)
		if !ways.Must(disk.Cancel(ctx)) {
			t.Fatal("cancel forgets the alert")
		}
		if _, err := disk.Get(ctx); !errors.Is(err, tinystore.ErrNotFound) {
			t.Fatalf("a cancelled alert: %v", err)
		}
		if err := disk.RunNow(ctx); !errors.Is(err, tinystore.ErrNotFound) {
			t.Fatalf("a run now of a cancelled alert: %v", err)
		}
	})
}

func TestAnAlertWithoutAQueueItCanTellIsRefused(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		notices := ways.Must(jobs.OpenQueue[jobs.Notice](store, "notices"))
		for _, opts := range [][]jobs.AlertOption{
			{jobs.Every(time.Minute)},
			{jobs.Every(time.Minute), jobs.Notify(nil)},
			{jobs.Notify(notices)},
			{jobs.Cron("0 20 * * *", ""), jobs.Notify(notices)},
		} {
			if _, err := jobs.OpenAlert(store, "refused", opts...); !errors.Is(err, tinystore.ErrInvalid) {
				t.Fatalf("got %v", err)
			}
		}
		db := ways.Must(sqldb.Open(ctx, store, "alerted"))
		inDB := ways.Must(jobs.OpenQueue[jobs.Notice](db, "notices"))
		kept := ways.Must(jobs.OpenAlert(store, "kept", jobs.Every(time.Hour), jobs.Notify(inDB)))
		err := kept.Work(ctx, (&finding{}).check)
		if !errors.Is(err, tinystore.ErrInvalid) || !strings.Contains(err.Error(), "sql alerted: jobs queue notices") {
			t.Fatalf("got %v", err)
		}
	})
}

// alertOnAClock runs test on an alert checked every minute that fires after
// five, through each way a store runs on a test's clock.
func alertOnAClock(t *testing.T, test func(a *clockedAlert)) {
	start := time.Date(2026, 12, 22, 14, 0, 0, 0, time.UTC)
	for _, way := range []struct {
		name  string
		ready bool
		opts  []tinystore.Option
	}{
		{"the core in this process", ways.Library() != "", []tinystore.Option{tinystore.Library(ways.Library())}},
		{"a private child", ways.Binary() != "", []tinystore.Option{tinystore.Private(), tinystore.Binary(ways.Binary())}},
	} {
		t.Run(way.name, func(t *testing.T) {
			if !way.ready {
				t.Skip("not built here")
			}
			defer ways.Recover(t)
			store := ways.Must(tinystore.Open(context.Background(), t.TempDir(), append(way.opts, tinystore.Clock(start))...))
			defer store.Close()
			notices := ways.Must(jobs.OpenQueue[jobs.Notice](store, "notices"))
			slow := ways.Must(jobs.OpenAlert(store, "slow", jobs.Every(time.Minute), jobs.For(5*time.Minute), jobs.Notify(notices)))
			test(&clockedAlert{t, store, slow, notices})
		})
	}
}

type clockedAlert struct {
	t       *testing.T
	store   *tinystore.Store
	alert   *jobs.Alert
	notices *jobs.Queue[jobs.Notice]
}

// check moves the clock to the next check, unless it is past it, answers it,
// and gives the time it ran at.
func (a *clockedAlert) check(holds bool, err error) time.Time {
	a.t.Helper()
	ctx := context.Background()
	at := ways.Must(a.store.Clock().Now(ctx))
	if next := ways.Must(a.alert.Get(ctx)).Next; next.After(at) {
		ways.Must(0, a.store.Clock().Set(ctx, next))
		at = next
	}
	ran := 0
	ways.Must(0, a.alert.RunDue(ctx, func(context.Context, *jobs.Run) (bool, error) {
		ran++
		return holds, err
	}))
	if ran != 1 {
		a.t.Fatalf("%d checks ran", ran)
	}
	return at
}

// told are the notices the alert's queue holds, which must be want.
func (a *clockedAlert) told(want ...jobs.Notice) {
	a.t.Helper()
	page := ways.Must(a.notices.List(context.Background()))
	var got []jobs.Notice
	for _, job := range page.Items {
		got = append(got, job.Value)
	}
	same := func(a, b jobs.Notice) bool {
		return a.Alert == b.Alert && a.Firing == b.Firing && a.Since.Equal(b.Since) && a.At.Equal(b.At)
	}
	if !slices.EqualFunc(got, want, same) {
		a.t.Fatalf("told %+v, not %+v", got, want)
	}
}

func (a *clockedAlert) status() jobs.AlertStatus {
	a.t.Helper()
	return ways.Must(a.alert.Get(context.Background()))
}

// contract: JOB-26
func TestAnAlertFiresOnceItsConditionHeldForLongEnoughAndClearsOnce(t *testing.T) {
	alertOnAClock(t, func(a *clockedAlert) {
		a.check(false, nil)
		if status := a.status(); status.State != jobs.AlertClear {
			a.t.Fatalf("clear %+v", status)
		}
		since := a.check(true, nil)
		for range 4 {
			a.check(true, nil)
			if status := a.status(); status.State != jobs.AlertPending {
				a.t.Fatalf("pending %+v", status)
			}
			a.told()
		}
		fired := jobs.Notice{Alert: "slow", Firing: true, Since: since, At: a.check(true, nil)}
		a.told(fired)

		still := a.check(true, nil)
		status := a.status()
		if status.State != jobs.AlertFiring || !status.Since.Equal(since) || !status.CheckedAt.Equal(still) || !status.Next.Equal(still.Add(time.Minute)) {
			a.t.Fatalf("firing %+v", status)
		}

		cleared := jobs.Notice{Alert: "slow", Since: since, At: a.check(false, nil)}
		a.check(false, nil)
		a.told(fired, cleared)
	})
}

// contract: JOB-27
func TestACheckThatFailsLeavesItsAlertAsItWasAndSaysWhy(t *testing.T) {
	alertOnAClock(t, func(a *clockedAlert) {
		since := a.check(true, nil)
		// what a failed check answers beside its error counts for nothing
		a.check(false, errors.New("the disk is asleep"))
		status := a.status()
		if status.State != jobs.AlertPending || !status.Since.Equal(since) || !strings.Contains(status.Error, "the disk is asleep") {
			a.t.Fatalf("pending %+v", status)
		}
		ways.Must(0, a.store.Clock().Advance(context.Background(), 5*time.Minute))
		at := a.check(true, nil)
		if status := a.status(); status.State != jobs.AlertFiring || status.Error != "" {
			a.t.Fatalf("firing %+v", status)
		}
		a.told(jobs.Notice{Alert: "slow", Firing: true, Since: since, At: at})
	})
}

func TestAPageReadsTheIDsUnderAPrefix(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		chats := ways.Must(jobs.OpenQueue[int](store, "chats"))
		for _, n := range []string{"1", "2", "3"} {
			ways.Must(chats.Add(ctx, 1, jobs.ID("chat:4:"+n), jobs.Delay(time.Hour)))
		}
		ways.Must(chats.Add(ctx, 42, jobs.ID("chat:42:1"), jobs.Delay(time.Hour)))
		first := ways.Must(chats.List(ctx, jobs.Prefix("chat:4:"), jobs.Limit(2)))
		if len(first.Items) != 2 || first.Items[0].ID != "chat:4:1" {
			t.Fatalf("first %+v", first)
		}
		second := ways.Must(chats.List(ctx, jobs.Prefix("chat:4:"), jobs.Limit(2), jobs.After(first.Next)))
		if len(second.Items) != 1 || second.Items[0].ID != "chat:4:3" || second.Next != "" {
			t.Fatalf("second %+v", second)
		}
		var ids []string
		for job, err := range chats.All(ctx, jobs.Prefix("chat:")) {
			if err != nil {
				t.Fatal(err)
			}
			ids = append(ids, job.ID)
		}
		// byte order: "2" is 0x32, before ":" at 0x3a
		if strings.Join(ids, ",") != "chat:42:1,chat:4:1,chat:4:2,chat:4:3" {
			t.Fatalf("ids %v", ids)
		}
	})
}

func TestAPageWithNoPrefixListsTheJobsWithoutIDsAfterThoseWith(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		notifications := ways.Must(jobs.OpenQueue[int](store, "notifications"))
		ways.Must(notifications.Add(ctx, 1))
		ways.Must(notifications.Add(ctx, 2, jobs.ID("two")))
		var seen []string
		for job, err := range notifications.All(ctx, jobs.Waiting) {
			if err != nil {
				t.Fatal(err)
			}
			seen = append(seen, fmt.Sprintf("%s=%d", job.ID, job.Value))
		}
		if strings.Join(seen, ",") != "two=2,=1" {
			t.Fatalf("waiting %v", seen)
		}
	})
}

func TestAGroupRateStartsEachGroupsCountASpanAndHoldsBackNoOther(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		type message struct {
			Bot string
			N   int
		}
		messages := ways.Must(jobs.OpenQueue[message](store, "messages", jobs.GroupRate(2, time.Minute)))
		for _, m := range []message{{"a", 0}, {"a", 1}, {"a", 2}, {"b", 0}, {"b", 1}} {
			ways.Must(messages.Add(ctx, m, jobs.Group(m.Bot)))
		}
		var sent []string
		send := func(ctx context.Context, m message, run *jobs.Run) error {
			sent = append(sent, fmt.Sprintf("%s%d", m.Bot, m.N))
			return nil
		}
		ways.Must(0, messages.RunDue(ctx, send))
		if want := []string{"a0", "a1", "b0", "b1"}; !slices.Equal(sent, want) {
			t.Fatalf("sent %v in the first span, not %v", sent, want)
		}
		ways.Must(0, messages.RunDue(ctx, send))
		if len(sent) != 4 {
			t.Fatalf("sent %v, more within the span", sent)
		}
	})
}

// listed is every job a walk meets, or the test's end at the first error.
func listed[T any](t *testing.T, q *jobs.Queue[T], opts ...jobs.ListOption) []jobs.Job[T] {
	t.Helper()
	var all []jobs.Job[T]
	for job, err := range q.All(context.Background(), opts...) {
		if err != nil {
			t.Fatal(err)
		}
		all = append(all, job)
	}
	return all
}

// contract: JOB-15
func TestCancelJobTakesAListedJobWithoutAnIDByItsRowAndNoOther(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		emails := ways.Must(jobs.OpenQueue[map[string]string](store, "emails-unnamed"))
		for _, to := range []string{"typo@example.com", "ada@example.com", "grace@example.com"} {
			ways.Must(emails.Add(ctx, map[string]string{"to": to}, jobs.Delay(time.Hour)))
		}
		scheduled := listed(t, emails, jobs.Scheduled)
		if len(scheduled) != 3 || scheduled[0].ID != "" {
			t.Fatalf("listed %+v", scheduled)
		}
		if !ways.Must(emails.CancelJob(ctx, scheduled[0])) || ways.Must(emails.CancelJob(ctx, scheduled[0])) {
			t.Fatal("a listed job is cancelled once")
		}
		if _, err := emails.CancelJob(ctx, jobs.Job[map[string]string]{}); !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("a job no list gave names no row: %v", err)
		}
		ways.Must(0, store.Tx(ctx, func(tx *tinystore.Tx) error {
			_, err := emails.In(tx).CancelJob(ctx, scheduled[1])
			return err
		}))
		left := listed(t, emails)
		if len(left) != 1 || left[0].Value["to"] != "grace@example.com" {
			t.Fatalf("left %+v", left)
		}
	})
}

// contract: JOB-16
func TestCountsSayHowManyJobsAreInEachState(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		counted := ways.Must(jobs.OpenQueue[int](store, "counted"))
		if counts := ways.Must(counted.Counts(ctx)); counts != (jobs.Counts{}) {
			t.Fatalf("an empty queue counts %+v", counts)
		}
		ways.Must(counted.Add(ctx, 1, jobs.Delay(time.Hour)))
		ways.Must(counted.Add(ctx, 2))
		ways.Must(counted.Add(ctx, 3))
		var seen jobs.Counts
		ways.Must(0, counted.RunDue(ctx, func(ctx context.Context, n int, run *jobs.Run) error {
			var err error
			if n == 2 {
				seen, err = counted.Counts(ctx)
			}
			return err
		}))
		if seen != (jobs.Counts{Scheduled: 1, Waiting: 1, Running: 1}) {
			t.Fatalf("while one ran %+v", seen)
		}
		if counts := ways.Must(counted.Counts(ctx)); counts != (jobs.Counts{Scheduled: 1}) {
			t.Fatalf("after %+v", counts)
		}
	})
}

// contract: JOB-12
func TestAWalkMeetsAJobWhoseValueNoLongerReadsAsItsErrorAndGoesOn(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		loose := ways.Must(jobs.OpenQueue[map[string]any](store, "walked"))
		ways.Must(loose.Add(ctx, map[string]any{"userId": 1, "text": "first"}, jobs.Delay(time.Hour)))
		ways.Must(loose.Add(ctx, map[string]any{"userId": "not a number"}, jobs.Delay(time.Hour)))
		ways.Must(loose.Add(ctx, map[string]any{"userId": 3, "text": "last"}, jobs.Delay(time.Hour)))
		checked := ways.Must(jobs.OpenQueue[Reminder](store, "walked"))
		if _, err := checked.List(ctx); !errors.Is(err, tinystore.ErrCorrupt) {
			t.Fatalf("a page fails on it: %v", err)
		}
		var texts, failed []string
		for job, err := range checked.All(ctx) {
			if err != nil {
				failed = append(failed, err.Error())
				continue
			}
			texts = append(texts, job.Value.Text)
		}
		if strings.Join(texts, ",") != "first,last" || len(failed) != 1 || !strings.Contains(failed[0], "without an id") {
			t.Fatalf("walked %v, failed %v", texts, failed)
		}
	})
}

func TestAValueThatNoLongerReadsFailsItsJobNotItsQueue(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		loose := ways.Must(jobs.OpenQueue[map[string]any](store, "checked"))
		ways.Must(loose.Add(ctx, map[string]any{"userId": "not a number"}, jobs.ID("bad")))
		checked := ways.Must(jobs.OpenQueue[Reminder](store, "checked"))
		ways.Must(checked.Add(ctx, Reminder{5, "Call mom"}, jobs.ID("good")))
		var got []string
		ways.Must(0, checked.RunDue(ctx, func(ctx context.Context, r Reminder, run *jobs.Run) error {
			got = append(got, r.Text)
			return nil
		}))
		if len(got) != 1 || got[0] != "Call mom" {
			t.Fatalf("got %v", got)
		}
		bad, _ := ways.Must2(loose.Get(ctx, "bad"))
		if bad.State != jobs.StateFailed || !strings.Contains(bad.Error, "no longer reads") {
			t.Fatalf("bad %+v", bad)
		}
	})
}

func TestAWorkerRunsAsManyHandlersAtOnceAsItsConcurrencySays(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		refreshes := ways.Must(jobs.OpenQueue[int](store, "refreshes"))
		for n := range 4 {
			ways.Must(refreshes.Add(ctx, n))
		}
		var running, most, finished atomic.Int32
		stop := working(t, refreshes, func(ctx context.Context, _ int, run *jobs.Run) error {
			now := running.Add(1)
			for {
				was := most.Load()
				if now <= was || most.CompareAndSwap(was, now) {
					break
				}
			}
			time.Sleep(50 * time.Millisecond)
			running.Add(-1)
			finished.Add(1)
			return nil
		}, jobs.Concurrency{Total: 2})
		ways.Until(t, func() bool { return finished.Load() == 4 })
		stop()
		if most.Load() != 2 {
			t.Fatalf("most at once %d", most.Load())
		}
	})
}

// contract: JOB-22, JOB-23
func TestGatherAppendsWhatArrivesUnderOneIDToOneJobDueSettleAfterTheLast(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		batch := ways.Must(jobs.OpenQueue[[]int](store, "notify-batch"))
		first := ways.Must(batch.Gather(ctx, "grades:7", []int{1}, jobs.Settle(5*time.Minute).Max(time.Hour)))
		time.Sleep(20 * time.Millisecond)
		second := ways.Must(batch.Gather(ctx, "grades:7", []int{2}, jobs.Settle(5*time.Minute).Max(time.Hour)))
		if !first.Added || first.Count != 1 || second.Added || second.Count != 2 || !second.At.After(first.At) || second.At.Location() != time.UTC {
			t.Fatalf("gathered %+v then %+v", first, second)
		}
		job, _ := ways.Must2(batch.Get(ctx, "grades:7"))
		if len(job.Value) != 2 || job.Value[0] != 1 || job.Value[1] != 2 || !job.At.Equal(second.At) {
			t.Fatalf("one job of both %+v", job)
		}
		one := ways.Must(jobs.OpenQueue[int](store, "notify-one"))
		ways.Must(one.Add(ctx, 1, jobs.ID("one")))
		if _, err := one.Gather(ctx, "one", 2, jobs.Settle(time.Minute)); !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("a value no list: %v", err)
		}
	})
}

// contract: JOB-24
func TestAJobDueInsideItsQuietHoursIsDueAtTheirEndAndACallsOwnWins(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		now := time.Now().UTC()
		hour := func(n int) string { return fmt.Sprintf("%02d:00", (now.Hour()+n+24)%24) }
		pushes := ways.Must(jobs.OpenQueue[string](store, "pushes-at-night", jobs.Quiet(hour(-1), hour(2), "UTC")))
		ways.Must(pushes.Add(ctx, "held", jobs.ID("held")))
		ways.Must(pushes.Add(ctx, "urgent", jobs.ID("urgent"), jobs.NoQuiet()))
		end := now.Truncate(time.Hour).Add(2 * time.Hour)
		if held, _ := ways.Must2(pushes.Get(ctx, "held")); !held.At.Equal(end) {
			t.Fatalf("held until %v: %+v", end, held)
		}
		if urgent, _ := ways.Must2(pushes.Get(ctx, "urgent")); urgent.At.Sub(now) > time.Minute {
			t.Fatalf("no hours hold it: %+v", urgent)
		}
		_, err := pushes.Add(ctx, "x", jobs.Quiet("23:00", "23:00", "UTC"))
		if !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("the same two: %v", err)
		}
	})
}

// contract: JOB-17
func TestUpsertAddsAJobOrBringsTheOneThereToTheCallAndKeepsItsTime(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		polls := ways.Must(jobs.OpenQueue[string](store, "polls"))
		if !ways.Must(polls.Upsert(ctx, "group:1", "241-327", jobs.Every(3*time.Minute))) {
			t.Fatal("added")
		}
		added, _ := ways.Must2(polls.Get(ctx, "group:1"))
		if ways.Must(polls.Upsert(ctx, "group:1", "241-327", jobs.Every(3*time.Minute))) {
			t.Fatal("it already was so")
		}
		if !ways.Must(polls.Upsert(ctx, "group:1", "renamed", jobs.Every(3*time.Minute))) {
			t.Fatal("a new value")
		}
		if renamed, _ := ways.Must2(polls.Get(ctx, "group:1")); renamed.Value != "renamed" || !renamed.At.Equal(added.At) {
			t.Fatalf("its time kept: %+v", renamed)
		}
		ways.Must(polls.Upsert(ctx, "group:1", "renamed", jobs.Every(time.Hour)))
		if slower, _ := ways.Must2(polls.Get(ctx, "group:1")); !strings.HasPrefix(slower.Repeat, "@every 1h") {
			t.Fatalf("slower %+v", slower)
		}
	})
}

// contract: JOB-19
func TestAJobsTermShowsAndAJobPastItIsGoneWithItsIDFree(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		polls := ways.Must(jobs.OpenQueue[string](store, "terms"))
		before := time.Now()
		ways.Must(polls.Upsert(ctx, "group:1", "241-327", jobs.Every(3*time.Minute), jobs.TTL(14*24*time.Hour)))
		if job, _ := ways.Must2(polls.Get(ctx, "group:1")); job.ExpiresAt.Sub(before) < 14*24*time.Hour-time.Second {
			t.Fatalf("its term %+v", job)
		}
		ways.Must(polls.Add(ctx, "x", jobs.ID("past"), jobs.ExpiresAt(time.Now().Add(-time.Second))))
		if _, found := ways.Must2(polls.Get(ctx, "past")); found {
			t.Fatal("a job past its term is gone")
		}
		if !ways.Must(polls.Add(ctx, "x", jobs.ID("past"))) {
			t.Fatal("its id is free")
		}
	})
}

// contract: JOB-18, JOB-20
func TestAJobsOwnDedupeHoldsItsIDByALocalCalendarAndItsKeepOfZeroKeepsNothing(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		crawl := ways.Must(jobs.OpenQueue[string](store, "crawl", jobs.Attempts(1)))
		day := jobs.DedupeCalendar(tinystore.Day, "Europe/Moscow")
		ways.Must(crawl.Add(ctx, "241-327", jobs.ID("crawl:241-327"), day))
		ways.Must(crawl.Add(ctx, "push", jobs.ID("push:1"), jobs.Keep(0)))
		ways.Must(0, crawl.RunDue(ctx, func(_ context.Context, value string, _ *jobs.Run) error {
			if value == "push" {
				return errors.New("push service 503")
			}
			return nil
		}))
		if ways.Must(crawl.Add(ctx, "241-327", jobs.ID("crawl:241-327"))) {
			t.Fatal("held until Moscow's midnight")
		}
		if _, found := ways.Must2(crawl.Get(ctx, "push:1")); found {
			t.Fatal("failed, and kept not at all")
		}
		_, err := crawl.Add(ctx, "x", jobs.ID("x"), jobs.DedupeCalendar(tinystore.Day, "Mars/Olympus"))
		if !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("got %v", err)
		}
	})
}

func TestDedupeKeepsADoneIDTakenAndTheJobItsLastRun(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		welcome := ways.Must(jobs.OpenQueue[string](store, "welcome", jobs.Dedupe(time.Hour)))
		if !ways.Must(welcome.Add(ctx, "ada", jobs.ID("welcome:ada"))) {
			t.Fatal("the first add adds")
		}
		ways.Must(0, welcome.RunDue(ctx, func(context.Context, string, *jobs.Run) error { return nil }))
		if ways.Must(welcome.Add(ctx, "ada", jobs.ID("welcome:ada"))) {
			t.Fatal("a done id stays taken")
		}
		done, _ := ways.Must2(welcome.Get(ctx, "welcome:ada"))
		if done.State != jobs.StateDone || done.Value != "ada" || done.LastRun == nil || done.LastRun.EndedAt.Before(done.LastRun.StartedAt) {
			t.Fatalf("done %+v", done)
		}
	})
}

// contract: JOB-25
func TestAheadCountsExactlyToTenThousandAndAheadAtLeastSaysWhenItStopped(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		videos := ways.Must(jobs.OpenQueue[int](store, "videos"))
		ways.Must(0, store.Tx(ctx, func(tx *tinystore.Tx) error {
			for at := range 10_000 {
				if _, err := videos.In(tx).Add(ctx, at, jobs.ID(fmt.Sprintf("%05d", at))); err != nil {
					return err
				}
			}
			return nil
		}))
		ways.Must(videos.Add(ctx, 10_000, jobs.ID("10000")))
		ways.Must(videos.Add(ctx, 10_001, jobs.ID("10001")))
		for id, want := range map[string]struct {
			ahead   int
			atLeast bool
		}{"00000": {0, false}, "10000": {10_000, false}, "10001": {10_000, true}} {
			if job, _ := ways.Must2(videos.Get(ctx, id)); job.Ahead != want.ahead || job.AheadAtLeast != want.atLeast {
				t.Fatalf("%s: ahead %d at least %v, want %+v", id, job.Ahead, job.AheadAtLeast, want)
			}
		}
	})
}

func TestATransactionOfTheStoreMakesItsJobsTogetherOrNone(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		fanout := ways.Must(jobs.OpenQueue[map[string]string](store, "fanout"))
		ways.Must(0, store.Tx(ctx, func(tx *tinystore.Tx) error {
			for _, member := range []string{"ann", "bob"} {
				added, err := fanout.In(tx).Add(ctx, map[string]string{"member": member}, jobs.ID(member))
				if err != nil || added {
					return fmt.Errorf("an add nobody made yet says %v: %v", added, err)
				}
			}
			changed, err := fanout.In(tx).Upsert(ctx, "eva", map[string]string{"member": "eva"})
			if err != nil || changed {
				return fmt.Errorf("an upsert nobody made yet says %v: %v", changed, err)
			}
			cancelled, err := fanout.In(tx).Cancel(ctx, "bob")
			if err == nil && cancelled {
				return errors.New("a cancel nobody made yet says it took the job")
			}
			return err
		}))
		if ann, _ := ways.Must2(fanout.Get(ctx, "ann")); ann.Value["member"] != "ann" {
			t.Fatalf("ann %+v", ann)
		}
		if _, found := ways.Must2(fanout.Get(ctx, "bob")); found {
			t.Fatal("bob was cancelled in the same commit")
		}
		err := store.Tx(ctx, func(tx *tinystore.Tx) error {
			if _, err := fanout.In(tx).Add(ctx, map[string]string{"member": "eve"}, jobs.ID("eve")); err != nil {
				return err
			}
			return fanout.In(tx).Set(ctx, "", map[string]string{"member": "nobody"})
		})
		var e *tinystore.Error
		if !errors.As(err, &e) || e.Kind != tinystore.Invalid || e.What["write"] != "1" {
			t.Fatalf("got %v", err)
		}
		if _, found := ways.Must2(fanout.Get(ctx, "eve")); found {
			t.Fatal("a refused write takes the others with it")
		}
		seen := ways.Must(kv.OpenBucket[bool](store, "seen"))
		err = store.Tx(ctx, func(tx *tinystore.Tx) error {
			if _, err := fanout.In(tx).Add(ctx, map[string]string{"member": "zed"}, jobs.ID("zed")); err != nil {
				return err
			}
			return seen.In(tx).Set(ctx, "zed", true)
		})
		if !errors.Is(err, tinystore.ErrInvalid) || !strings.Contains(err.Error(), "kept in kv.db, outside this transaction of jobs.db") {
			t.Fatalf("got %v", err)
		}
	})
}

func TestRunDueRunsWhatTheTestsClockMadeDue(t *testing.T) {
	if ways.Binary() == "" {
		t.Skip("tinystore is not built here")
	}
	defer ways.Recover(t)
	ctx := context.Background()
	start := time.Date(2026, 10, 9, 9, 0, 0, 0, time.UTC)
	store := ways.Must(tinystore.Open(ctx, t.TempDir(), tinystore.Private(), tinystore.Binary(ways.Binary()), tinystore.Clock(start)))
	defer store.Close()
	reminders := ways.Must(jobs.OpenQueue[Reminder](store, "reminders"))
	ways.Must(reminders.Add(ctx, Reminder{42, "Call mom"}, jobs.Delay(time.Hour)))
	var ran []time.Time
	remind := func(ctx context.Context, _ Reminder, run *jobs.Run) error {
		ran = append(ran, run.At)
		return nil
	}
	ways.Must(0, reminders.RunDue(ctx, remind))
	if len(ran) != 0 {
		t.Fatal("nothing is due yet")
	}
	ways.Must(0, store.Clock().Advance(ctx, time.Hour))
	ways.Must(0, reminders.RunDue(ctx, remind))
	if len(ran) != 1 || !ran[0].Equal(start.Add(time.Hour)) {
		t.Fatalf("ran %v", ran)
	}
}
