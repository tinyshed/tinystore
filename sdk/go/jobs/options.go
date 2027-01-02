package jobs

import (
	"context"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// Each call takes the options it has a use for, and a call given one it has
// none for does not compile: jobs.Attempts opens a queue and never adds a job.

// QueueOption is how a queue opens.
type QueueOption interface{ queue(*queueOptions) }

// ScheduleOption is how a schedule opens: its repeat, attempts, backoff and timeout.
type ScheduleOption interface{ schedule(*queueOptions) }

// AlertOption is how an alert opens: when it is checked, for how long its
// condition holds before it fires, the queue it tells, and a check's
// attempts, backoff and timeout.
type AlertOption interface{ alert(*queueOptions) }

// AddOption is what an Add gives besides its value: an id, a time, a group, a
// repeat, and a dedupe or a keep of the job's own.
type AddOption interface{ add(*jobOptions) }

// SetOption is what a Set or an Update gives besides its id and value: a time,
// a group, a repeat, and a dedupe or a keep of the job's own.
type SetOption interface{ set(*jobOptions) }

// ListOption is how a page of jobs reads.
type ListOption interface{ list(*listOptions) }

// WorkOption is how a worker runs its handlers.
type WorkOption interface{ work(*workOptions) }

type queueOptions struct {
	attempts    *uint64
	backoff     *wire.JobsBackoff
	timeout     *time.Duration
	concurrency *wire.JobsConcurrency
	rate        *wire.JobsRate
	groupRate   *wire.JobsRate
	dedupe      *time.Duration
	calendar    *wire.JobsCalendar
	keep        *time.Duration
	maxWaiting  *uint64
	quiet       *wire.JobsQuiet
	failedTo    *failedTo
	keepDone    *time.Duration
	keepRuns    *time.Duration
	every       *time.Duration
	cron        *cron
	lasting     *time.Duration
	notify      *source
	err         error
}

type jobOptions struct {
	id       *string
	at       *time.Time
	delay    *time.Duration
	group    *string
	every    *time.Duration
	cron     *cron
	dedupe   *time.Duration
	calendar *wire.JobsCalendar
	keep     *time.Duration
	ttl      *time.Duration
	expires  *time.Time
	quiet    *wire.JobsQuiet
	noQuiet  bool
}

type listOptions struct {
	prefix, state, after *string
	limit                *uint64
}

type workOptions struct {
	handlers *uint64
	// check is what a worker does with a job whose last run ended without an
	// answer, as the store takes it: "ask", "unknown", or nil to run it again
	check *string
	ask   func(ctx context.Context, held wire.JobsHeld, run *Run) (Found, error)
}

// RunsOption is how a page of runs reads.
type RunsOption interface{ runs(*runsOptions) }

type runsOptions struct {
	id, after *string
	limit     *uint64
}

// WaitOption is how a run waits for an answer.
type WaitOption interface{ wait(*waitOptions) }

type waitOptions struct{ timeout *time.Duration }

type attempts int

// Attempts is how many times a job runs before it fails for good, the first
// run counted: 10 unless given.
func Attempts(n int) attempts { return attempts(n) }

func (a attempts) queue(o *queueOptions)    { n := uint64(max(int(a), 0)); o.attempts = &n }
func (a attempts) schedule(o *queueOptions) { a.queue(o) }
func (a attempts) alert(o *queueOptions)    { a.queue(o) }

// Backoff is the wait before a retry: Initial, doubling each time up to Max,
// a tenth longer or shorter at random; 1 s doubling to 1 h unless given.
type Backoff struct {
	Initial, Max time.Duration
}

func (b Backoff) queue(o *queueOptions) {
	initial, err := core.Millis(b.Initial, "a backoff's initial")
	most, err2 := core.Millis(b.Max, "a backoff's max")
	if err != nil || err2 != nil {
		o.err = core.Errorf(core.Invalid, "a backoff of %s to %s", b.Initial, b.Max)
		return
	}
	o.backoff = &wire.JobsBackoff{Initial: initial, Max: most}
}

func (b Backoff) schedule(o *queueOptions) { b.queue(o) }
func (b Backoff) alert(o *queueOptions)    { b.queue(o) }

type timeout time.Duration

// Timeout is how long one run may take: a minute unless given. Past it the
// run's ctx ends, and what the handler then returns settles the job. Given to
// WaitFor, it is how long the job waits for its answer.
func Timeout(d time.Duration) timeout { return timeout(d) }

func (t timeout) queue(o *queueOptions)    { d := time.Duration(t); o.timeout = &d }
func (t timeout) schedule(o *queueOptions) { t.queue(o) }
func (t timeout) alert(o *queueOptions)    { t.queue(o) }
func (t timeout) wait(o *waitOptions)      { d := time.Duration(t); o.timeout = &d }

// Concurrency is how many jobs of a queue run at once: Total across every
// worker of the store, Group in each group, so that one customer's backlog
// holds back no other. Given to Work, Total is how many handlers that worker runs.
type Concurrency struct {
	Total, Group int
}

func (c Concurrency) queue(o *queueOptions) {
	o.concurrency = &wire.JobsConcurrency{}
	if c.Total > 0 {
		n := uint64(c.Total)
		o.concurrency.Total = &n
	}
	if c.Group > 0 {
		n := uint64(c.Group)
		o.concurrency.Group = &n
	}
}

func (c Concurrency) work(o *workOptions) {
	if c.Total > 0 {
		n := uint64(c.Total)
		o.handlers = &n
	}
}

type rate struct {
	n   int
	per time.Duration
}

// Rate bounds how many runs of a queue start a span: jobs.Rate(30, time.Second).
func Rate(n int, per time.Duration) rate { return rate{n, per} }

func (r rate) queue(o *queueOptions) {
	per, err := core.Millis(r.per, "a rate's span")
	if err != nil || r.n < 1 || per < 1 {
		o.err = core.Errorf(core.Invalid, "a rate of %d a %s", r.n, r.per)
		return
	}
	o.rate = &wire.JobsRate{Count: uint64(r.n), Per: per}
}

type groupRate rate

// GroupRate bounds how many runs of each group of a queue start a span,
// beside its Rate: jobs.GroupRate(2, time.Second), each account's own limit.
// It lives in memory, as Rate does.
func GroupRate(n int, per time.Duration) groupRate { return groupRate{n, per} }

func (r groupRate) queue(o *queueOptions) {
	per, err := core.Millis(r.per, "a group's rate's span")
	if err != nil || r.n < 1 || per < 1 {
		o.err = core.Errorf(core.Invalid, "a group's rate of %d a %s", r.n, r.per)
		return
	}
	o.groupRate = &wire.JobsRate{Count: uint64(r.n), Per: per}
}

type dedupe time.Duration

// Dedupe is how long a done job's id stays taken, from when it was done, so
// that the same id added again meanwhile adds nothing: a queue's, or given to
// an add or a set, the job's own in the place of its queue's.
func Dedupe(d time.Duration) dedupe { return dedupe(d) }

func (d dedupe) queue(o *queueOptions) { v := time.Duration(d); o.dedupe, o.calendar = &v, nil }
func (d dedupe) add(o *jobOptions)     { v := time.Duration(d); o.dedupe, o.calendar = &v, nil }
func (d dedupe) set(o *jobOptions)     { d.add(o) }

type dedupeCalendar wire.JobsCalendar

// DedupeCalendar keeps a done job's id taken until the local day, week or
// month it was done in ends, in a time zone, an IANA name:
// jobs.DedupeCalendar(tinystore.Day, "Europe/Moscow"). A queue's, or a job's own.
func DedupeCalendar(c tinystore.Calendar, timeZone string) dedupeCalendar {
	return dedupeCalendar{Calendar: string(c), TimeZone: timeZone}
}

func (d dedupeCalendar) queue(o *queueOptions) {
	v := wire.JobsCalendar(d)
	o.calendar, o.dedupe = &v, nil
}
func (d dedupeCalendar) add(o *jobOptions) { v := wire.JobsCalendar(d); o.calendar, o.dedupe = &v, nil }
func (d dedupeCalendar) set(o *jobOptions) { d.add(o) }

type keep time.Duration

// Keep is how long a failed job stays: a week unless given, and 0 not at all.
// Given to an add or a set, it is the job's own, in the place of its queue's.
func Keep(d time.Duration) keep { return keep(d) }

func (k keep) queue(o *queueOptions) { v := time.Duration(k); o.keep = &v }
func (k keep) add(o *jobOptions)     { v := time.Duration(k); o.keep = &v }
func (k keep) set(o *jobOptions)     { k.add(o) }

type ttl time.Duration

// TTL is how long after its last write a job leaves its queue unless written
// again: an Upsert, a Set or an Update that gives it renews it. A job does
// not start at or after its term; a run under way finishes, and a repeat ends.
func TTL(d time.Duration) ttl { return ttl(d) }

func (t ttl) add(o *jobOptions) { v := time.Duration(t); o.ttl, o.expires = &v, nil }
func (t ttl) set(o *jobOptions) { t.add(o) }

type expiresAt time.Time

// ExpiresAt is when a job leaves its queue, as TTL says; one already past is
// gone at once.
func ExpiresAt(t time.Time) expiresAt { return expiresAt(t) }

func (e expiresAt) add(o *jobOptions) { v := time.Time(e); o.expires, o.ttl = &v, nil }
func (e expiresAt) set(o *jobOptions) { e.add(o) }

type quiet wire.JobsQuiet

// Quiet is hours in which a job does not run: two wall-clock times of a day,
// HH:MM, in a time zone, an IANA name; a from after to wraps midnight. A time
// the store gives a job inside them, a retry's or a repeat's too, becomes
// their end. A queue's, or a job's own in the place of its queue's:
// jobs.Quiet("23:00", "07:00", "Europe/Moscow").
func Quiet(from, to, timeZone string) quiet { return quiet{From: from, To: to, TimeZone: timeZone} }

func (q quiet) queue(o *queueOptions) { v := wire.JobsQuiet(q); o.quiet = &v }
func (q quiet) add(o *jobOptions)     { v := wire.JobsQuiet(q); o.quiet, o.noQuiet = &v, false }
func (q quiet) set(o *jobOptions)     { q.add(o) }

type noQuiet struct{}

// NoQuiet holds a job by no quiet hours, its queue's neither.
func NoQuiet() noQuiet { return noQuiet{} }

func (noQuiet) add(o *jobOptions)   { o.quiet, o.noQuiet = nil, true }
func (n noQuiet) set(o *jobOptions) { n.add(o) }

type failedTo struct {
	name   string
	source *source
}

// FailedTo is the queue a job that failed for good is added to, in the very
// commit that fails it and whichever way it failed: an error past its
// attempts, run.Fail, a run whose process died, a check that found it not
// done. It is another queue kept in the same file, the store's or the
// database's:
//
//	failed, err := jobs.OpenQueue[jobs.Failure[Import]](store, "imports-failed")
//	imports, err := jobs.OpenQueue[Import](store, "imports", jobs.Attempts(5), jobs.FailedTo(failed))
func FailedTo[T any](queue *Queue[Failure[T]]) failedTo {
	if queue == nil {
		return failedTo{}
	}
	return failedTo{queue.name, &queue.source}
}

func (f failedTo) queue(o *queueOptions) { o.failedTo = &f }

type keepDone time.Duration

// KeepDone is how long a done job with an ID is kept to be read, with its
// result, by Get and by a list of the Done ones. It holds no ID, as Dedupe
// does: adding the ID again adds a job in its place. Without either a done job
// with a result is kept for an hour, and one without is gone at once. Zero
// keeps neither.
func KeepDone(d time.Duration) keepDone { return keepDone(d) }

func (k keepDone) queue(o *queueOptions) { v := time.Duration(k); o.keepDone = &v }

type keepRuns time.Duration

// KeepRuns keeps each run of a queue or a schedule this long, which its Runs
// reads: when it started and ended, and how, one whose process died too.
func KeepRuns(d time.Duration) keepRuns { return keepRuns(d) }

func (k keepRuns) queue(o *queueOptions)    { v := time.Duration(k); o.keepRuns = &v }
func (k keepRuns) schedule(o *queueOptions) { k.queue(o) }

type checking workOptions

// Check is asked before a job whose last run ended without an answer runs
// again, an error, a panic or a process that died: whether its work was done
// all the same. FoundDone ends the job with its result, FoundNotDone runs the
// handler, or fails the job with no attempt left, and FoundUnknown, or an
// error, leaves it StateUnknown, asked about again later and later until the
// check knows or Settle says. What the handler itself returned of its run,
// run.Fail, a retry or a snooze, is a clear no and asks nothing. Give every
// worker of the queue the same check: one without runs the job again.
//
//	err = courses.Work(ctx, create, jobs.Check(func(ctx context.Context, c Course, run *jobs.Run) (jobs.Found, error) {
//		id, found, err := remote.Find(ctx, c.Name)
//		if err != nil || !found {
//			return jobs.FoundNotDone, err
//		}
//		return jobs.FoundDone(id), nil
//	}))
func Check[T any](check func(ctx context.Context, value T, run *Run) (Found, error)) checking {
	ask := "ask"
	return checking{check: &ask, ask: func(ctx context.Context, held wire.JobsHeld, run *Run) (Found, error) {
		value, err := valueOf[T](held)
		if err != nil {
			return Found{}, run.Fail(err)
		}
		return check(ctx, value, run)
	}}
}

// CheckUnknown leaves a job whose last run ended without an answer
// StateUnknown, and never runs it a second time by itself: for a remote that
// cannot be asked, a messenger. Settle ends it.
func CheckUnknown() checking {
	unknown := "unknown"
	return checking{check: &unknown}
}

func (c checking) work(o *workOptions) { o.check, o.ask = c.check, c.ask }

type maxWaiting int

// MaxWaiting is how many jobs a queue holds waiting before an add is a Limit error.
func MaxWaiting(n int) maxWaiting { return maxWaiting(n) }

func (m maxWaiting) queue(o *queueOptions) { n := uint64(max(int(m), 0)); o.maxWaiting = &n }

type id string

// ID is a job's id, which finds it again and which an add of a taken one adds nothing under.
func ID(s string) id { return id(s) }

func (i id) add(o *jobOptions)   { s := string(i); o.id = &s }
func (i id) runs(o *runsOptions) { s := string(i); o.id = &s }

type at time.Time

// At is when a job runs.
func At(t time.Time) at { return at(t) }

func (a at) add(o *jobOptions) { t := time.Time(a); o.at = &t }
func (a at) set(o *jobOptions) { a.add(o) }

type delay time.Duration

// Delay is how long from now a job runs, on the store's clock.
func Delay(d time.Duration) delay { return delay(d) }

func (d delay) add(o *jobOptions) { v := time.Duration(d); o.delay = &v }
func (d delay) set(o *jobOptions) { d.add(o) }

type group string

// Group is the group a job runs in, which Concurrency's Group bounds.
func Group(g string) group { return group(g) }

func (g group) add(o *jobOptions) { s := string(g); o.group = &s }
func (g group) set(o *jobOptions) { g.add(o) }

type every time.Duration

// Every repeats a job every span, which needs an id; a schedule's repeat and
// an alert's checks too.
func Every(d time.Duration) every { return every(d) }

func (e every) add(o *jobOptions)        { v := time.Duration(e); o.every = &v }
func (e every) set(o *jobOptions)        { e.add(o) }
func (e every) schedule(o *queueOptions) { v := time.Duration(e); o.every = &v }
func (e every) alert(o *queueOptions)    { e.schedule(o) }

type cron struct {
	expr, timeZone string
}

// Cron repeats a job by a cron of five fields in a time zone, an IANA name,
// "UTC" among them: jobs.Cron("0 20 * * *", "Europe/Berlin").
func Cron(expr, timeZone string) cron { return cron{expr, timeZone} }

func (c cron) add(o *jobOptions)        { o.cron = &c }
func (c cron) set(o *jobOptions)        { o.cron = &c }
func (c cron) schedule(o *queueOptions) { o.cron = &c }
func (c cron) alert(o *queueOptions)    { o.cron = &c }

type lasting time.Duration

// For is how long every check finds an alert's condition before the alert
// fires; without it the first check that finds it fires. Time the program was
// down counts, when the check after it finds the condition still.
func For(d time.Duration) lasting { return lasting(d) }

func (l lasting) alert(o *queueOptions) { d := time.Duration(l); o.lasting = &d }

type notify struct{ queue *Queue[Notice] }

// Notify is the queue an alert's notices go to, which may take many alerts'.
// One kept in a database is refused, since its jobs commit in another file
// than the alert.
func Notify(queue *Queue[Notice]) notify { return notify{queue} }

func (n notify) alert(o *queueOptions) {
	if n.queue != nil {
		o.notify = &n.queue.source
	}
}

type prefix string

// Prefix lists the jobs whose ids start with it, in their byte order.
func Prefix(p string) prefix { return prefix(p) }

func (p prefix) list(o *listOptions) { s := string(p); o.prefix = &s }

type state string

// The states a list may keep to.
const (
	Scheduled state = "scheduled"
	Waiting   state = "waiting"
	Running   state = "running"
	Blocked   state = "blocked"
	Unknown   state = "unknown"
	Done      state = "done"
	Failed    state = "failed"
)

func (s state) list(o *listOptions) { v := string(s); o.state = &v }

type limit int

// Limit is how many jobs or runs a page holds: 100, and 1000 at most.
func Limit(n int) limit { return limit(n) }

func (l limit) list(o *listOptions) { n := uint64(max(int(l), 0)); o.limit = &n }
func (l limit) runs(o *runsOptions) { n := uint64(max(int(l), 0)); o.limit = &n }

type after string

// After starts a page after the page before's Next.
func After(next string) after { return after(next) }

func (a after) list(o *listOptions) {
	if a != "" {
		s := string(a)
		o.after = &s
	}
}

func (a after) runs(o *runsOptions) {
	if a != "" {
		s := string(a)
		o.after = &s
	}
}
