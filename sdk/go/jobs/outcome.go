package jobs

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strconv"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
	"tinyshed.org/tinystore/limits"
)

// ErrWaiting is what ends a run that waits for an answer, WaitFor's: a handler
// returns it as any error, and its job starts again once the answer comes. A
// handler that catches it and returns something else has failed its attempt.
var ErrWaiting = errors.New("the run ends here and its job waits for an answer: return this error")

// Failure is what a FailedTo queue's job says of the job that failed for good.
type Failure[T any] struct {
	// ID is the job's id, "" for one added without.
	ID string `json:"id"`
	// Queue is the queue it failed in: one queue may take the failures of many.
	Queue string `json:"queue"`
	Value T      `json:"value"`
	// Error is why its last run failed.
	Error string `json:"error"`
	// Attempts are the ones it had.
	Attempts int `json:"attempts"`
}

// Found is what a check found of a run that ended without an answer, or what
// a person says of a job StateUnknown to Settle: FoundDone, FoundNotDone or
// FoundUnknown.
type Found struct {
	how    string
	result *string
	err    error
}

// What a check finds beside FoundDone.
var (
	// FoundNotDone runs the job, or fails it for good when no attempt is left.
	FoundNotDone = Found{how: "not-done"}
	// FoundUnknown leaves the job StateUnknown.
	FoundUnknown = Found{how: "unknown"}
)

// FoundDone is that the work was done, with the job's result, anything JSON
// writes within 1 MiB.
func FoundDone(result any) Found {
	encoded, err := bounded(result, "a job's result")
	return Found{how: "done", result: &encoded, err: err}
}

// answer is what was found as the answer of the job it was asked of.
func (f Found) answer() wire.JobsAnswer {
	if f.err != nil {
		reason := f.err.Error()
		return wire.JobsAnswer{How: "unknown", Error: &reason}
	}
	if f.how == "" {
		reason := "the check answered no Found"
		return wire.JobsAnswer{How: "unknown", Error: &reason}
	}
	return wire.JobsAnswer{How: f.how, Result: f.result}
}

// bounded is the JSON of a job's result or of an answer, 1 MiB at most.
func bounded(value any, what string) (string, error) {
	encoded, err := json.Marshal(value)
	if err != nil {
		return "", core.Wrap(core.Invalid, err, "%s JSON cannot write", what)
	}
	if most := limits.JobBytes; int64(len(encoded)) > most.Bound {
		named := map[string]string{"limit": most.Name, "wanted": strconv.Itoa(len(encoded)), "bound": strconv.FormatInt(most.Bound, 10)}
		return "", core.Failed(string(core.Limit), fmt.Sprintf("%s of %d bytes, past %d", what, len(encoded), most.Bound), named)
	}
	return string(encoded), nil
}

// WaitFor is the answer Queue.Answer gave the job under name, and whether one
// came: false once the Timeout passed without one. While there is neither, it
// ends the run with ErrWaiting, which the handler returns: nothing is held and
// no attempt counted, and the job starts again from its beginning when the
// answer comes or the wait is over, its steps kept. So what comes before a
// wait runs twice unless it is a Step.
//
//	decision, ok, err := jobs.WaitFor[Decision](ctx, run, "approval", jobs.Timeout(7*24*time.Hour))
//	if err != nil {
//		return err
//	}
//	if !ok || !decision.Approved {
//		return nil // refused, or nobody answered in a week
//	}
//
// The timeout counts from the first time the job came to this wait; without
// one it waits for as long as it takes. An answer that came before the wait
// is given at once.
func WaitFor[R any](ctx context.Context, run *Run, name string, opts ...WaitOption) (answer R, ok bool, err error) {
	if waits := run.waits.Load(); waits != nil {
		return answer, false, waits
	}
	var o waitOptions
	for _, opt := range opts {
		opt.wait(&o)
	}
	timeout, err := core.MillisOf(o.timeout, "a wait's timeout")
	if err != nil {
		return answer, false, err
	}
	asked := wire.Encode(&wire.JobsAwait{Run: run.number, Name: name})
	body, err := run.steps.Session.Call(ctx, wire.MethodJobsAwait, asked)
	if err != nil {
		return answer, false, err
	}
	var found wire.JobsAwaited
	if err := core.Decode(body, &found); err != nil {
		return answer, false, err
	}
	switch {
	case found.Found:
		if err := json.Unmarshal([]byte(text(found.Answer)), &answer); err != nil {
			return answer, false, core.Wrap(core.Corrupt, err, "answer %q: it does not read", name)
		}
		return answer, true, nil
	case found.Over:
		return answer, false, nil
	}
	waits := &outcome{run, wire.JobsAnswer{How: "wait", Name: &name, Timeout: timeout}}
	run.waits.CompareAndSwap(nil, waits)
	return answer, false, run.waits.Load()
}

// Answer gives the job under id the answer name, anything JSON writes, which
// its run waits for with WaitFor: a job that waits for it starts again at
// once, and one that has not come to its wait yet finds it there. The first
// answer counts: it says whether this one did, and not one before it or the
// end of the wait. A job that is gone, done or failed, is
// tinystore.ErrNotFound. Inside a database's transaction it commits with the
// rows; the store's is refused, since it answers what it did only then.
//
//	first, err := refunds.Answer(ctx, "refund:41", "approval", Decision{Approved: true})
func (q *TxQueue[T]) Answer(ctx context.Context, id, name string, answer any) (bool, error) {
	encoded, err := bounded(answer, "an answer")
	if err != nil {
		return false, err
	}
	return q.changes(ctx, wire.MethodJobsAnswer, func(handle uint64) []byte {
		return wire.Encode(&wire.JobsAnswerTo{Handle: handle, Id: id, Name: name, Answer: encoded})
	})
}

// Settle settles the job under id that is StateUnknown, as somebody who
// looked says: FoundDone(42), done with this result, or FoundNotDone, after
// which it runs again, or fails for good with no attempt left. It says
// whether it did: false for a job that is not unknown, one settled meanwhile
// among them.
func (q *TxQueue[T]) Settle(ctx context.Context, id string, found Found) (bool, error) {
	if found.err != nil {
		return false, found.err
	}
	if found.how != "done" && found.how != "not-done" {
		return false, core.Errorf(core.Invalid, "%s: a job is settled as FoundDone or as FoundNotDone", q.describe)
	}
	return q.changes(ctx, wire.MethodJobsSettle, func(handle uint64) []byte {
		return wire.Encode(&wire.JobsSettle{Handle: handle, Id: id, Done: found.how == "done", Result: found.result})
	})
}

// changes makes a call that says whether it changed its job.
func (q *TxQueue[T]) changes(ctx context.Context, method uint16, body func(handle uint64) []byte) (bool, error) {
	if q.err == nil && q.tx != nil {
		return false, core.Errorf(core.Invalid, "%s: an answer and a settlement say what they did: make them outside the store's transaction", q.describe)
	}
	return changedOf(q.call(ctx, method, body, core.Writing))
}

// RunOutcome is how a run ended.
type RunOutcome string

// How a run ended.
const (
	RunRunning RunOutcome = "running"
	RunDone    RunOutcome = "done"
	// RunFailed was its job's last attempt, or ended by run.Fail.
	RunFailed RunOutcome = "failed"
	// RunRetried failed, and its job runs again.
	RunRetried RunOutcome = "retried"
	RunSnoozed RunOutcome = "snoozed"
	// RunBlocked ended to wait for an answer.
	RunBlocked RunOutcome = "blocked"
	// RunUnknown ended without an answer, and nobody can say what it did.
	RunUnknown RunOutcome = "unknown"
	// RunDied is a run whose process died, or whose worker vanished.
	RunDied      RunOutcome = "died"
	RunCancelled RunOutcome = "cancelled"
)

// PastRun is one run of a job, as its queue or its schedule keeps it.
type PastRun struct {
	// ID is the job's; a schedule's is its name.
	ID string
	// At is when it was due.
	At time.Time
	// Attempt is its number among its job's attempts, the first being 1.
	Attempt   int
	StartedAt time.Time
	// EndedAt is the zero time while it runs; for one whose process died, up
	// to half a minute after.
	EndedAt time.Time
	Outcome RunOutcome
	Error   string
	// Result is what run.Done answered, as JSON; nil without one.
	Result json.RawMessage
}

// Runs is a page of the runs the queue's jobs made, or with ID those of one
// job, the last started first: when each started and ended, how, and why it
// failed, one whose process died among them. A queue opened without KeepRuns
// keeps none.
func (q *Queue[T]) Runs(ctx context.Context, opts ...RunsOption) (tinystore.Page[PastRun], error) {
	return runsOf(ctx, &q.source, opts)
}

// Runs is a page of the schedule's runs, the last started first, one whose
// process died among them. A schedule opened without KeepRuns keeps none.
//
//	page, err := sync.Runs(ctx, jobs.Limit(20))
func (s *Schedule) Runs(ctx context.Context, opts ...RunsOption) (tinystore.Page[PastRun], error) {
	return runsOf(ctx, &s.source, opts)
}

func runsOf(ctx context.Context, s *source, opts []RunsOption) (tinystore.Page[PastRun], error) {
	var o runsOptions
	for _, opt := range opts {
		opt.runs(&o)
	}
	body, err := s.call(ctx, wire.MethodJobsRuns, func(handle uint64) []byte {
		return wire.Encode(&wire.JobsRuns{Handle: handle, Id: o.id, After: o.after, Limit: o.limit})
	}, core.Reading)
	if err != nil {
		return tinystore.Page[PastRun]{}, err
	}
	var page wire.JobsRunsPage
	if err := core.Decode(body, &page); err != nil {
		return tinystore.Page[PastRun]{}, err
	}
	out := tinystore.Page[PastRun]{Next: text(page.Next)}
	for _, run := range page.Runs {
		kept := PastRun{ID: text(run.Id), At: core.Moment(run.At), Attempt: int(run.Attempt), StartedAt: core.Moment(run.StartedAt),
			EndedAt: core.MomentOf(run.EndedAt), Outcome: RunOutcome(run.Outcome), Error: text(run.Error)}
		if run.Result != nil {
			kept.Result = json.RawMessage(*run.Result)
		}
		out.Items = append(out.Items, kept)
	}
	return out, nil
}

// openerOf is what opens a queue, which names the one its failures go to by
// that queue's handle, a connection's own.
func openerOf(of core.HomeOf, message wire.JobsQueueOpen, failed *failedTo, describe string) (*core.Opener, error) {
	body := func(database *uint64) []byte {
		kept := message
		kept.Database = database
		return wire.Encode(&kept)
	}
	if failed == nil {
		return of.Opener(wire.MethodJobsQueueOpen, body), nil
	}
	switch told := failed.source; {
	case told == nil:
		return nil, core.Errorf(core.Invalid, "%s: FailedTo is the queue its failed jobs go to", describe)
	case told.store.Link != of.Store.Link || told.home != of.Database:
		return nil, core.Errorf(core.Invalid, "%s: its failed jobs go to a queue of its own file, and not to %s", describe, told.describe)
	case failed.name == message.Name:
		return nil, core.Errorf(core.Invalid, "%s: its failed jobs go to another queue, and not to itself", describe)
	}
	open := func(ctx context.Context, c *core.Connection) ([]byte, error) {
		handle, err := core.HandleOn(ctx, c, failed.source.opener)
		if err != nil {
			return nil, err
		}
		here := message
		here.FailedTo = &handle
		if of.Database != nil {
			database, err := of.Database.Handle(ctx, c)
			if err != nil {
				return nil, err
			}
			here.Database = &database
		}
		return wire.Encode(&here), nil
	}
	if of.Database != nil {
		return of.Database.Keep(wire.MethodJobsQueueOpen, body(nil), open), nil
	}
	return &core.Opener{Method: wire.MethodJobsQueueOpen, Make: open}, nil
}
