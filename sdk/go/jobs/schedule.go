package jobs

import (
	"context"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// repeat is the one repeating job a schedule and an alert each keep under
// their name.
type repeat struct {
	source
	name string
}

// Schedule is a repeat the code owns: one repeating job under its name, and
// the worker that runs it. The code's repeat replaces the one kept each time
// the program opens it.
type Schedule struct{ repeat }

// OpenSchedule opens a schedule of the store: jobs.Every(d) or
// jobs.Cron(expr, zone), one of them, its attempts, backoff and timeout, and
// jobs.KeepRuns(d) for Runs.
//
//	cleanup, err := jobs.OpenSchedule(store, "cleanup", jobs.Cron("10 3 * * *", "Europe/Berlin"))
func OpenSchedule(home tinystore.Home, name string, opts ...ScheduleOption) (*Schedule, error) {
	var o queueOptions
	for _, opt := range opts {
		opt.schedule(&o)
	}
	kept, message, err := openRepeat(home, "schedule", name, o)
	if err != nil {
		return nil, err
	}
	kept.opener = &core.Opener{Method: wire.MethodJobsScheduleOpen, Body: wire.Encode(&message)}
	return &Schedule{kept}, nil
}

// openRepeat checks what a schedule's open and an alert's both take, and
// makes what their calls and worker need but the opener, which is each one's own.
func openRepeat(home tinystore.Home, kind, name string, o queueOptions) (repeat, wire.JobsScheduleOpen, error) {
	describe := "jobs " + kind + " " + name
	message := wire.JobsScheduleOpen{Name: name, Attempts: o.attempts, Backoff: o.backoff}
	refused := func(err error) (repeat, wire.JobsScheduleOpen, error) { return repeat{}, message, err }
	if err := core.CheckName(name, kind); err != nil {
		return refused(err)
	}
	if o.err != nil {
		return refused(core.Wrap(core.Invalid, o.err, "%s", describe))
	}
	if (o.every == nil) == (o.cron == nil) {
		return refused(core.Errorf(core.Invalid, "%s: it runs every span or by a cron, one of them", describe))
	}
	var err error
	if message.Every, err = core.MillisOf(o.every, describe+": every"); err != nil {
		return refused(err)
	}
	if message.Timeout, err = core.MillisOf(o.timeout, describe+": timeout"); err != nil {
		return refused(err)
	}
	if message.KeepRuns, err = core.MillisOf(o.keepRuns, describe+": keep runs"); err != nil {
		return refused(err)
	}
	if o.cron != nil {
		if o.cron.timeZone == "" {
			return refused(core.Errorf(core.Invalid, "%s: a cron needs a time zone, \"UTC\" among them", describe))
		}
		message.Cron, message.TimeZone = &o.cron.expr, &o.cron.timeZone
	}
	of := core.HomeIn(home)
	kept := repeat{name: name, source: source{store: of.Store, describe: describe, timeout: time.Minute, via: core.ViaLink{Link: of.Store.Link}}}
	if o.timeout != nil {
		kept.timeout = *o.timeout
	}
	return kept, message, nil
}

// Work runs handler at each of the schedule's times until ctx ends or the
// store closes, as a queue's Work does.
func (s *Schedule) Work(ctx context.Context, handler func(ctx context.Context, run *Run) error) error {
	return s.work(ctx, handler)
}

// RunDue runs the schedule's job when it is due, as a queue's RunDue does.
func (s *Schedule) RunDue(ctx context.Context, handler func(ctx context.Context, run *Run) error) error {
	return s.runDue(ctx, handler)
}

func (r *repeat) work(ctx context.Context, handler func(ctx context.Context, run *Run) error) error {
	return keepWorking(ctx, &r.source, workOptions{}, withoutValue(handler))
}

func (r *repeat) runDue(ctx context.Context, handler func(ctx context.Context, run *Run) error) error {
	_, err := runDue(ctx, &r.source, workOptions{}, withoutValue(handler))
	return err
}

// withoutValue is a repeat's handler on the jobs the store hands over, which carry no value.
func withoutValue(handler func(ctx context.Context, run *Run) error) handle {
	return func(ctx context.Context, _ wire.JobsHeld, run *Run) error { return handler(ctx, run) }
}

// Get is when the schedule runs next, how its last run went and when one last
// went well, what a page of cron jobs shows: its At, LastRun, Error and
// LastSuccess.
func (s *Schedule) Get(ctx context.Context) (Job[struct{}], error) {
	job, found, err := get[struct{}](ctx, &s.source, s.name)
	if err == nil && !found {
		err = core.Errorf(core.NotFound, "%s: no job until the schedule is worked", s.describe)
	}
	return job, err
}

// Cancel removes its job, and with an alert's where it stood, until the
// program opens it again: it runs no more, and an alert that fires says
// nothing more. It says whether there was one.
func (r *repeat) Cancel(ctx context.Context) (bool, error) {
	return cancel(ctx, &r.source, r.name)
}

// RunNow runs it once as soon as a worker is free, an alert's check as a
// schedule's run, under its own rules, and leaves its later times as they
// were: run at 03:29, a schedule of 03:30 runs again at 03:30. A run under way
// is followed by one more right after it, never beside it. One whose job a
// cancel took is tinystore.ErrNotFound until the program opens it again.
func (r *repeat) RunNow(ctx context.Context) error {
	_, err := r.call(ctx, wire.MethodJobsRunNow, func(handle uint64) []byte {
		return wire.Encode(&wire.Handle{Handle: handle})
	}, core.Writing)
	return err
}
