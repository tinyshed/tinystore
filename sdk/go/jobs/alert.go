package jobs

import (
	"context"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// Alert is a condition the program checks on a repeat, and the worker that
// checks it. Once every check has found it for as long as For says, one
// Notice goes to the queue Notify names, and one more once a check no longer
// finds it. What the checks found is kept through a restart.
type Alert struct {
	// checks are a schedule's runs: only what they answer, and what Get reads, is an alert's own
	checks Schedule
}

// Notice is what an alert's job says: that its condition has held long
// enough, or that it no longer holds.
type Notice struct {
	// Alert is the alert's name.
	Alert string `json:"alert"`
	// Firing is true when it fires, false when it cleared.
	Firing bool `json:"firing"`
	// Since is when a check first found the condition: the notice that it
	// cleared repeats it, which pairs the two.
	Since time.Time `json:"since"`
	// At is when the check that decided it began.
	At time.Time `json:"at"`
}

// AlertState is where an alert stands.
type AlertState string

// An alert's states.
const (
	// AlertClear is an alert whose last check found nothing.
	AlertClear AlertState = "clear"
	// AlertPending is an alert whose condition has not held for long enough.
	AlertPending AlertState = "pending"
	AlertFiring  AlertState = "firing"
)

// AlertStatus is where an alert stands, as its last check left it.
type AlertStatus struct {
	State AlertState
	// Since is when a check first found the condition that holds now, the
	// zero time while it is clear.
	Since time.Time
	// CheckedAt is when the last check began, one that failed among them; the
	// zero time before the first.
	CheckedAt time.Time
	// Next is when the next check is due.
	Next time.Time
	// Error is why the last check failed, when it did: the state is of the
	// check before it.
	Error string
}

// OpenAlert opens an alert of the store: jobs.Every(d) or jobs.Cron(expr,
// zone), one of them, jobs.Notify(queue), jobs.For(d), and its attempts,
// backoff and timeout. Work checks it.
//
//	notices, err := jobs.OpenQueue[jobs.Notice](store, "notices")
//	long, err := jobs.OpenAlert(store, "queue-long", jobs.Every(time.Minute), jobs.For(5*time.Minute), jobs.Notify(notices))
//	err = long.Work(ctx, func(ctx context.Context, run *jobs.Run) (bool, error) {
//		counts, err := emails.Counts(ctx)
//		return counts.Waiting > 1000, err
//	})
func OpenAlert(home tinystore.Home, name string, opts ...AlertOption) (*Alert, error) {
	var o queueOptions
	for _, opt := range opts {
		opt.alert(&o)
	}
	schedule, repeat, err := openRepeat(home, "alert", name, o)
	if err != nil {
		return nil, err
	}
	describe := schedule.describe
	if o.notify == nil {
		return nil, core.Errorf(core.Invalid, "%s: an alert needs jobs.Notify, the queue it tells", describe)
	}
	if o.notify.store.Link != schedule.store.Link {
		return nil, core.Errorf(core.Invalid, "%s: it tells a queue of its own store, not another's", describe)
	}
	message := wire.JobsAlertOpen{Name: name, Every: repeat.Every, Cron: repeat.Cron, TimeZone: repeat.TimeZone,
		Attempts: repeat.Attempts, Backoff: repeat.Backoff, Timeout: repeat.Timeout}
	if message.For, err = core.MillisOf(o.lasting, describe+": for"); err != nil {
		return nil, err
	}
	told := o.notify.opener
	// the open names the queue by its handle, which is a connection's own
	schedule.opener = &core.Opener{Method: wire.MethodJobsAlertOpen, Make: func(ctx context.Context, c *core.Connection) ([]byte, error) {
		handle, err := core.HandleOn(ctx, c, told)
		if err != nil {
			return nil, err
		}
		here := message
		here.Notify = handle
		return wire.Encode(&here), nil
	}}
	return &Alert{checks: schedule}, nil
}

// Work runs check at each of the alert's times until ctx ends or the store
// closes, as a queue's Work does: whether the condition holds now. A check
// that returns an error runs again after its backoff, and leaves the alert as
// it was.
func (a *Alert) Work(ctx context.Context, check func(ctx context.Context, run *Run) (bool, error)) error {
	return a.checks.Work(ctx, answering(check))
}

// RunDue checks the condition when a check is due, as a queue's RunDue runs what is due.
func (a *Alert) RunDue(ctx context.Context, check func(ctx context.Context, run *Run) (bool, error)) error {
	return a.checks.RunDue(ctx, answering(check))
}

// answering is a check as a schedule's handler: what it found ends its run.
func answering(check func(ctx context.Context, run *Run) (bool, error)) func(ctx context.Context, run *Run) error {
	return func(ctx context.Context, run *Run) error {
		holds, err := check(ctx, run)
		if err != nil {
			return err
		}
		return &outcome{run, wire.JobsAnswer{How: "done", Holds: &holds}}
	}
}

// Get is where the alert stands; tinystore.ErrNotFound once a cancel took it.
func (a *Alert) Get(ctx context.Context) (AlertStatus, error) {
	answer, err := a.checks.call(ctx, wire.MethodJobsAlertGet, func(handle uint64) []byte {
		return wire.Encode(&wire.Handle{Handle: handle})
	}, core.Reading)
	if err != nil {
		return AlertStatus{}, err
	}
	var found wire.JobsAlert
	if err := core.Decode(answer, &found); err != nil {
		return AlertStatus{}, err
	}
	if !found.Found {
		return AlertStatus{}, core.Errorf(core.NotFound, "%s: a cancel took it, until the program opens it again", a.checks.describe)
	}
	return AlertStatus{State: AlertState(found.State), Since: core.MomentOf(found.Since),
		CheckedAt: core.MomentOf(found.CheckedAt), Next: core.MomentOf(found.Next), Error: text(found.Error)}, nil
}

// Cancel forgets the alert and where it stood, until the program opens it
// again: one that fires says nothing more. It says whether there was one.
func (a *Alert) Cancel(ctx context.Context) (bool, error) { return a.checks.Cancel(ctx) }

// RunNow checks once as soon as a worker is free, its later times as they
// were, as a schedule's RunNow does.
func (a *Alert) RunNow(ctx context.Context) error { return a.checks.RunNow(ctx) }
