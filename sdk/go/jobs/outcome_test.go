package jobs_test

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/jobs"
	"tinyshed.org/tinystore/sqldb"
)

// contract: JOB-29
func TestADoneJobsResultIsKeptWhileKeepDoneKeepsIt(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		syncs := ways.Must(jobs.OpenQueue[int](store, "syncs", jobs.KeepDone(time.Hour)))
		ways.Must(syncs.Add(ctx, 1, jobs.ID("account-1")))
		ways.Must(0, syncs.RunDue(ctx, func(ctx context.Context, _ int, run *jobs.Run) error {
			if err := run.Done(strings.Repeat("x", 1<<20)); !errors.Is(err, tinystore.ErrLimit) {
				t.Errorf("a result past its bound is a limit error: %v", err)
			}
			return run.Done(map[string]int{"rows": 812})
		}))
		job, _ := ways.Must2(syncs.Get(ctx, "account-1"))
		if job.State != jobs.StateDone || string(job.Result) != `{"rows":812}` {
			t.Fatalf("done %+v", job)
		}
		if done := listed(t, syncs, jobs.Done); len(done) != 1 {
			t.Fatalf("a list of the done ones: %+v", done)
		}
		if !ways.Must(syncs.Add(ctx, 1, jobs.ID("account-1"))) {
			t.Fatal("a job kept to be read holds no id")
		}
	})
}

// contract: JOB-29
func TestAResultIsKeptWhereTheQueueSaysNothing(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		addUp := func(ctx context.Context, n int, run *jobs.Run) error {
			if n == 1 {
				return run.Done(42)
			}
			return nil
		}
		db := ways.Must(sqldb.Open(ctx, store, "sums"))
		for _, home := range []tinystore.Home{store, db} {
			sums := ways.Must(jobs.OpenQueue[int](home, "sums"))
			ways.Must(sums.Add(ctx, 1, jobs.ID("sum-1")))
			ways.Must(sums.Add(ctx, 2, jobs.ID("no-result")))
			ways.Must(0, sums.RunDue(ctx, addUp))
			if job, found := ways.Must2(sums.Get(ctx, "sum-1")); !found || string(job.Result) != "42" {
				t.Fatalf("done %+v", job)
			}
			if job, found := ways.Must2(sums.Get(ctx, "no-result")); found {
				t.Fatalf("done without a result: %+v", job)
			}
			if !ways.Must(sums.Add(ctx, 1, jobs.ID("sum-1"))) {
				t.Fatal("a job kept for its result holds no id")
			}
		}
		unkept := ways.Must(jobs.OpenQueue[int](store, "unkept", jobs.KeepDone(0)))
		ways.Must(unkept.Add(ctx, 1, jobs.ID("sum-1")))
		ways.Must(0, unkept.RunDue(ctx, addUp))
		if job, found := ways.Must2(unkept.Get(ctx, "sum-1")); found {
			t.Fatalf("kept for no time: %+v", job)
		}
	})
}

// contract: JOB-30
func TestAJobThatFailedForGoodGoesToTheQueueForIt(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := ways.Must(sqldb.Open(ctx, store, "imports"))
		for _, home := range []tinystore.Home{store, db} {
			failed := ways.Must(jobs.OpenQueue[jobs.Failure[Text]](home, "imports-failed"))
			imports := ways.Must(jobs.OpenQueue[Text](home, "imports", jobs.Attempts(1), jobs.FailedTo(failed)))
			ways.Must(imports.Add(ctx, Text{"a file"}, jobs.ID("import-1")))
			ways.Must(0, imports.RunDue(ctx, func(ctx context.Context, _ Text, run *jobs.Run) error {
				if !run.LastAttempt {
					t.Error("its one attempt is its last")
				}
				return errors.New("no such file")
			}))
			want := jobs.Failure[Text]{ID: "import-1", Queue: "imports", Value: Text{"a file"}, Error: "no such file", Attempts: 1}
			if told := listed(t, failed); len(told) != 1 || told[0].Value != want {
				t.Fatalf("told %+v", told)
			}
			if _, err := jobs.OpenQueue[jobs.Failure[Text]](home, "imports-failed", jobs.FailedTo(ways.Must(jobs.OpenQueue[jobs.Failure[jobs.Failure[Text]]](home, "imports-failed")))); !errors.Is(err, tinystore.ErrInvalid) {
				t.Fatalf("a queue that fails to itself: %v", err)
			}
		}
		elsewhere := ways.Must(jobs.OpenQueue[jobs.Failure[Text]](db, "imports-failed"))
		if _, err := jobs.OpenQueue[Text](store, "others", jobs.FailedTo(elsewhere)); !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("a queue of another file: %v", err)
		}
	})
}

// contract: JOB-31, JOB-32
func TestACheckIsAskedBeforeAJobRunsAgainAndAPersonSettlesWhatItCannotSay(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		courses := ways.Must(jobs.OpenQueue[string](store, "courses", jobs.Backoff{Initial: time.Millisecond, Max: time.Millisecond}, jobs.KeepDone(time.Hour)))
		var made, asked atomic.Int32
		create := func(ctx context.Context, name string, run *jobs.Run) error {
			made.Add(1)
			return errors.New("socket closed")
		}
		check := jobs.Check(func(ctx context.Context, name string, run *jobs.Run) (jobs.Found, error) {
			if asked.Add(1) == 1 {
				return jobs.FoundNotDone, nil
			}
			return jobs.FoundDone(name), nil
		})
		ways.Must(courses.Add(ctx, "physics", jobs.ID("physics")))
		ways.Until(t, func() bool {
			ways.Must(0, courses.RunDue(ctx, create, check))
			job, _ := ways.Must2(courses.Get(ctx, "physics"))
			return job.State == jobs.StateDone
		})
		if job, _ := ways.Must2(courses.Get(ctx, "physics")); string(job.Result) != `"physics"` || made.Load() != 2 || asked.Load() != 2 {
			t.Fatalf("made %d, asked %d: %+v", made.Load(), asked.Load(), job)
		}

		ways.Must(courses.Add(ctx, "a message", jobs.ID("sent?")))
		ways.Must(0, courses.RunDue(ctx, create, jobs.CheckUnknown()))
		if job, _ := ways.Must2(courses.Get(ctx, "sent?")); job.State != jobs.StateUnknown {
			t.Fatalf("unknown %+v", job)
		}
		if counts := ways.Must(courses.Counts(ctx)); counts.Unknown != 1 {
			t.Fatalf("counts %+v", counts)
		}
		if _, err := courses.Settle(ctx, "sent?", jobs.FoundUnknown); !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("unknown settles nothing: %v", err)
		}
		if !ways.Must(courses.Settle(ctx, "sent?", jobs.FoundDone(42))) || ways.Must(courses.Settle(ctx, "sent?", jobs.FoundNotDone)) {
			t.Fatal("a job is settled once")
		}
		if job, _ := ways.Must2(courses.Get(ctx, "sent?")); job.State != jobs.StateDone || string(job.Result) != "42" {
			t.Fatalf("settled %+v", job)
		}
	})
}

// contract: JOB-33
func TestARunThatWaitsEndsAndItsJobStartsAgainWithTheAnswer(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		refunds := ways.Must(jobs.OpenQueue[string](store, "refunds", jobs.Attempts(1), jobs.KeepDone(time.Hour)))
		for _, id := range []string{"wrapped", "over", "swallowed"} {
			ways.Must(refunds.Add(ctx, id, jobs.ID(id)))
		}
		var over atomic.Bool
		refund := func(ctx context.Context, how string, run *jobs.Run) error {
			var opts []jobs.WaitOption
			if how == "over" {
				opts = append(opts, jobs.Timeout(time.Millisecond))
			}
			approved, ok, err := jobs.WaitFor[bool](ctx, run, "approval", opts...)
			switch {
			case err != nil && how == "swallowed":
				return nil
			case err != nil:
				return fmt.Errorf("the refund stopped: %w", err)
			case !ok:
				over.Store(true)
			}
			return run.Done(approved)
		}
		ways.Until(t, func() bool { ways.Must(0, refunds.RunDue(ctx, refund)); return over.Load() })
		job, _ := ways.Must2(refunds.Get(ctx, "wrapped"))
		if job.State != jobs.StateBlocked || job.WaitsFor != "approval" || job.Attempt != 0 {
			t.Fatalf("blocked %+v", job)
		}
		if job, _ := ways.Must2(refunds.Get(ctx, "swallowed")); job.State != jobs.StateFailed || !strings.Contains(job.Error, "return ErrWaiting") {
			t.Fatalf("swallowed %+v", job)
		}
		if !ways.Must(refunds.Answer(ctx, "wrapped", "approval", true)) || ways.Must(refunds.Answer(ctx, "wrapped", "approval", false)) {
			t.Fatal("the first answer counts")
		}
		ways.Must(0, refunds.RunDue(ctx, refund))
		if job, _ := ways.Must2(refunds.Get(ctx, "wrapped")); string(job.Result) != "true" {
			t.Fatalf("answered %+v", job)
		}
		if _, err := refunds.Answer(ctx, "wrapped", "approval", true); !errors.Is(err, tinystore.ErrNotFound) {
			t.Fatalf("an answer to a job that is done: %v", err)
		}
	})
}

// contract: JOB-34
func TestAScheduleKeepsItsRunsAndSaysWhenOneLastWentWell(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		sync := ways.Must(jobs.OpenSchedule(store, "sync", jobs.Every(time.Hour), jobs.Attempts(1), jobs.KeepRuns(90*24*time.Hour)))
		for _, err := range []error{nil, errors.New("the remote is down")} {
			ways.Must(0, sync.RunNow(ctx))
			ways.Must(0, sync.RunDue(ctx, func(ctx context.Context, run *jobs.Run) error {
				if err != nil {
					return err
				}
				return run.Done(812)
			}))
		}
		page := ways.Must(sync.Runs(ctx, jobs.Limit(1)))
		if len(page.Items) != 1 || page.Items[0].Outcome != jobs.RunFailed || page.Items[0].Error != "the remote is down" {
			t.Fatalf("the last run first: %+v", page)
		}
		rest := ways.Must(sync.Runs(ctx, jobs.After(page.Next)))
		if len(rest.Items) != 1 || rest.Items[0].Outcome != jobs.RunDone || string(rest.Items[0].Result) != "812" {
			t.Fatalf("then the one before: %+v", rest)
		}
		if job := ways.Must(sync.Get(ctx)); job.LastSuccess == nil || !job.LastSuccess.StartedAt.Equal(rest.Items[0].StartedAt) {
			t.Fatalf("when it last went well: %+v", job)
		}
	})
}
