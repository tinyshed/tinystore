// Package jobs is work an application must do later, or now but outside the
// request that asked for it, as docs/guides/jobs/README.md has it: queues of values run
// in the order of their time, ids that find a job again, repeats, schedules
// and limits. A worker's handlers run in this process while the store claims
// the queue's jobs and hands each over on one stream.
//
//	emails, err := jobs.OpenQueue[Email](store, "emails")
//	_, err = emails.Add(ctx, Email{To: to, Subject: subject})
//	err = emails.Work(ctx, func(ctx context.Context, email Email, run *jobs.Run) error {
//		return smtp.Send(ctx, email)
//	})
package jobs

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"iter"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
	"tinyshed.org/tinystore/sqldb"
)

// State is where a job stands. StateBlocked: its run ended to wait for an
// answer, which WaitsFor names. StateUnknown: its last run ended without an
// answer, and nobody could say yet whether its work was done. StateDone: while
// its queue's Dedupe or KeepDone keeps it, or for an hour with a Result.
// StateCancelled only a watcher sees.
type State string

// A job's states.
const (
	StateScheduled State = "scheduled"
	StateWaiting   State = "waiting"
	StateRunning   State = "running"
	StateBlocked   State = "blocked"
	StateUnknown   State = "unknown"
	StateDone      State = "done"
	StateFailed    State = "failed"
	StateCancelled State = "cancelled"
)

// Job is a job as its queue holds it.
type Job[T any] struct {
	// ID is "" for a job added without one.
	ID    string
	Value T
	State State
	// At is when it runs next; for one done or failed, when its last run was
	// for; for one blocked, when its wait is over, the end of 9999 without a
	// timeout; for one unknown, when its check is asked again.
	At time.Time
	// Attempt counts its attempts, a running one included.
	Attempt int
	// Ahead counts the jobs that run before a waiting one, exactly up to 10,000.
	Ahead int
	// AheadAtLeast says counting Ahead stopped at 10,000, more being there:
	// past it Ahead is 10,000, never an estimate.
	AheadAtLeast bool
	// Progress is what its handler last reported of a running job, as JSON.
	Progress json.RawMessage
	// Error is why its last run failed.
	Error string
	Group string
	// Repeat is a repeating job's repeat as it keeps it: "@every 30s +6178ms", "10 3 * * * Europe/Berlin".
	Repeat string
	// LastRun is when the last run a handler finished started and ended; nil before one.
	LastRun *LastRun
	// LastSuccess is the last run of a schedule, or of a job that repeats, that
	// went well, however many failed since; nil before one.
	LastSuccess *LastRun
	// Result is what a done job answered with run.Done, or its check or Settle
	// said, as JSON; nil without one. It is kept for an hour unless the queue says.
	Result json.RawMessage
	// WaitsFor is the name of the answer a blocked job waits for.
	WaitsFor string
	// ExpiresAt is when it leaves its queue unless written again, its TTL's
	// end or its ExpiresAt; zero for a job without a term.
	ExpiresAt time.Time
	// row is where a job without an ID lies, which CancelJob names it by.
	row string
}

// Counts is how many jobs a queue holds in each state, from one snapshot; a
// done job has left it.
type Counts struct {
	// Scheduled jobs are due later.
	Scheduled int
	// Waiting jobs are due, and no handler runs them yet.
	Waiting int
	Running int
	// Failed jobs are kept for the queue's Keep.
	Failed int
	// Blocked jobs wait for an answer.
	Blocked int
	// Unknown jobs ended without an answer, and are not settled yet.
	Unknown int
}

// LastRun is when a run started and ended.
type LastRun struct {
	StartedAt, EndedAt time.Time
}

// source is what the calls and workers of a queue, a schedule or an alert need of it.
type source struct {
	store    *core.Store
	describe string
	opener   *core.Opener
	via      core.Via
	timeout  time.Duration
	home     core.Database
	// tx is the store's transaction the queue was taken into, whose commit makes its writes
	tx *core.StoreTx
	// err is what In refused, which every call answers
	err error
}

func (s *source) call(ctx context.Context, method uint16, body func(handle uint64) []byte, idempotence core.Idempotence) ([]byte, error) {
	if s.err != nil {
		return nil, s.err
	}
	return s.via.Call(ctx, s.opener, method, body, idempotence)
}

// TxQueue is what a queue can do inside a transaction too, from In: its
// writes, and a read of one job. Every Queue has them.
//
// In a database's transaction they answer as they do outside one. The store's
// transaction keeps a write for its commit, which alone finds out what it
// does: there Add, Update, Upsert, Cancel and CancelJob say false, whatever
// the commit then makes of them; Gather, Answer and Settle are Invalid; and Get
// reads the queue without the transaction's own writes.
type TxQueue[T any] struct {
	source
	name string
}

// Queue is a queue of jobs of one type, run in the order of their time. What
// it can do inside a transaction too is TxQueue's; its work, its lists and its
// counts are made outside one.
type Queue[T any] struct{ TxQueue[T] }

// OpenQueue opens a queue of jobs of type T, kept as JSON, on a store or on a
// database whose file then keeps it. It opens at its first call; its error
// is a name or an option it refuses.
//
//	emails, err := jobs.OpenQueue[Email](store, "emails", jobs.Attempts(20), jobs.Backoff{Initial: 5 * time.Second, Max: 30 * time.Minute})
func OpenQueue[T any](home tinystore.Home, name string, opts ...QueueOption) (*Queue[T], error) {
	var o queueOptions
	for _, opt := range opts {
		opt.queue(&o)
	}
	of := core.HomeIn(home)
	describe := "jobs queue " + name
	if of.Database != nil {
		describe = of.Database.Describe() + ": " + describe
	}
	if err := core.CheckName(name, "queue"); err != nil {
		return nil, err
	}
	if o.err != nil {
		return nil, core.Wrap(core.Invalid, o.err, "%s", describe)
	}
	message := wire.JobsQueueOpen{Name: name, Attempts: o.attempts, Backoff: o.backoff, Concurrency: o.concurrency, Rate: o.rate, GroupRate: o.groupRate, MaxWaiting: o.maxWaiting, DedupeCalendar: o.calendar, Quiet: o.quiet}
	var err error
	if message.Timeout, err = core.MillisOf(o.timeout, describe+": timeout"); err != nil {
		return nil, err
	}
	if message.Dedupe, err = core.MillisOf(o.dedupe, describe+": dedupe"); err != nil {
		return nil, err
	}
	if message.Keep, err = core.MillisOf(o.keep, describe+": keep"); err != nil {
		return nil, err
	}
	if message.KeepDone, err = core.MillisOf(o.keepDone, describe+": keep done"); err != nil {
		return nil, err
	}
	if message.KeepRuns, err = core.MillisOf(o.keepRuns, describe+": keep runs"); err != nil {
		return nil, err
	}
	opener, err := openerOf(of, message, o.failedTo, describe)
	if err != nil {
		return nil, err
	}
	q := &Queue[T]{TxQueue[T]{name: name, source: source{
		store: of.Store, describe: describe, timeout: time.Minute,
		opener: opener, home: of.Database, via: of.Via(),
	}}}
	if o.timeout != nil {
		q.timeout = *o.timeout
	}
	return q, nil
}

// Name is the queue's name.
func (q *TxQueue[T]) Name() string { return q.name }

// In is the queue inside a transaction: the store's, whose commit makes its
// writes with the others, all or none, or a database's, whose writes commit
// with its rows.
func (q *Queue[T]) In(tx tinystore.InTx) *TxQueue[T] {
	in := q.TxQueue
	of := core.TxIn(tx)
	switch {
	case of.Store != nil:
		in.tx = of.Store
		in.err = of.Store.Takes(q.store.Link, q.home, "jobs.db", q.describe)
	case of.Database != nil:
		if q.home == nil || q.home != of.Database.Database() {
			in.err = core.Mistake(core.ReasonTxOtherFile, "%s: kept outside the database, in a transaction of %s",
				q.describe, of.Database.Database().Describe())
		}
		in.via = of.Database.Via()
	}
	return &in
}

// Add adds a job unless its id is taken, and says whether it added one. An
// id is taken by a job scheduled, waiting or running, or done while the
// queue's dedupe keeps it; a job failed for good holds no id, and the new
// job takes its place. It returns once the job is on disk; a job without an
// id is always added. Inside the store's transaction it is kept for the
// commit, and says false: nobody knows yet whether it adds the job.
func (q *TxQueue[T]) Add(ctx context.Context, value T, opts ...AddOption) (bool, error) {
	var o jobOptions
	for _, opt := range opts {
		opt.add(&o)
	}
	return q.changed(ctx, wire.MethodJobsAdd, value, o)
}

// Adding is a job's add for a batch of the database the queue was opened
// from: db.Batch writes it with its statements, so the job commits with the
// rows or not at all, and shares the commit with every other write of the
// file, where db.Tx holds the writer and pays a sync of its own. It adds as
// Add does, unless its id is taken.
//
//	err = db.Batch(ctx, sqldb.SQL(`update notes set body = ? where id = ?`, body, id), indexing.Adding(Index{NoteID: id}))
func (q *Queue[T]) Adding(value T, opts ...AddOption) sqldb.Statement {
	var o jobOptions
	for _, opt := range opts {
		opt.add(&o)
	}
	call, err := q.callOf(value, o)
	body := func(handle uint64) []byte {
		c := call
		c.Handle = handle
		return wire.Encode(&c)
	}
	return core.Statements.Lent(core.Lent{Home: q.home, File: "jobs.db", What: "jobs queue " + q.name, Opener: q.opener, Method: wire.MethodJobsAdd, Body: body, Err: err}).(sqldb.Statement)
}

// Set makes the id's job this value at this time, whatever it was: one
// waiting is made new, a failed one starts again, and a running one runs
// once more after this run, with this value.
func (q *TxQueue[T]) Set(ctx context.Context, id string, value T, opts ...SetOption) error {
	o := jobOptions{id: &id}
	for _, opt := range opts {
		opt.set(&o)
	}
	_, err := q.changed(ctx, wire.MethodJobsSet, value, o)
	return err
}

// Update changes the id's job when it is not running, the steps kept for the
// old value dropped with it, and says whether it did.
func (q *TxQueue[T]) Update(ctx context.Context, id string, value T, opts ...SetOption) (bool, error) {
	o := jobOptions{id: &id}
	for _, opt := range opts {
		opt.set(&o)
	}
	return q.changed(ctx, wire.MethodJobsUpdate, value, o)
}

// Upsert adds the job under id when it is free, as Add does, or brings the
// one there to this call: its value, group, repeat and options of its own
// where they differ, its time, attempts and steps as they were. A changed
// value drops the steps kept for the old one; a changed repeat moves a job
// not yet due to the repeat's next time. It says whether it added or changed
// anything: a job that already was so is not written, so it is cheap to call
// on every request. At and Delay count only when it adds. Inside the store's
// transaction it is kept for the commit, and says false.
//
//	changed, err := polls.Upsert(ctx, "group:"+g, Poll{Group: g}, jobs.Every(3*time.Minute))
func (q *TxQueue[T]) Upsert(ctx context.Context, id string, value T, opts ...SetOption) (bool, error) {
	o := jobOptions{id: &id}
	for _, opt := range opts {
		opt.set(&o)
	}
	return q.changed(ctx, wire.MethodJobsUpsert, value, o)
}

// Settling is how a gather waits: Settle after the last gather under an id,
// and, with Max, never later than that after the gather that started it.
type Settling struct {
	settle time.Duration
	max    *time.Duration
}

// Settle makes a gathered job run d after the last gather under its id.
func Settle(d time.Duration) Settling { return Settling{settle: d} }

// Max makes a gathered job run at the latest d after the gather that started it.
func (s Settling) Max(d time.Duration) Settling { s.max = &d; return s }

// Gathered is what a gather did: whether it started the job, how many items
// the job holds now, and when it is due. Count is 0 when a done job its
// dedupe holds keeps the id, and nothing was gathered.
type Gathered struct {
	Added bool
	Count int
	At    time.Time
}

// Gather appends items, a slice, to the list of the job under id: a job
// scheduled or waiting takes them after its own, in the order they came, and
// is due Settle after this gather, never later than Max after the gather that
// started it. With no job there it adds one of these items; a running one
// runs on with what it read, and its next run takes only what is gathered
// meanwhile, at its settle time, once it ends well; a retry takes both, and a
// failure for good leaves the gathered ones a job of their own. A done job its
// dedupe holds keeps the id; a failed one gives it up, as to Add. A value that is no list, there or here,
// a job that repeats, or At, Delay or a repeat among opts is an Invalid
// error. It answers what it did, which the store's transaction knows only at
// its commit: inside one it is refused.
//
//	gathered, err := batch.Gather(ctx, "grades:7", []Notice{{Course: 1}}, jobs.Settle(5*time.Minute).Max(time.Hour))
func (q *TxQueue[T]) Gather(ctx context.Context, id string, items T, settling Settling, opts ...SetOption) (Gathered, error) {
	if q.err != nil {
		return Gathered{}, q.err
	}
	if q.tx != nil {
		return Gathered{}, core.Errorf(core.Invalid, "%s: a gather answers what it did: gather outside the transaction", q.describe)
	}
	o := jobOptions{id: &id}
	for _, opt := range opts {
		opt.set(&o)
	}
	call, err := q.callOf(items, o)
	if err != nil {
		return Gathered{}, err
	}
	asked := wire.JobsGather{Call: &call}
	if asked.Settle, err = core.Millis(settling.settle, "a gather's settle"); err != nil {
		return Gathered{}, err
	}
	if asked.Max, err = core.MillisOf(settling.max, "a gather's max"); err != nil {
		return Gathered{}, err
	}
	answer, err := q.call(ctx, wire.MethodJobsGather, func(handle uint64) []byte {
		c, g := call, asked
		c.Handle = handle
		g.Call = &c
		return wire.Encode(&g)
	}, core.Writing)
	if err != nil {
		return Gathered{}, err
	}
	var gathered wire.JobsGathered
	if err := core.Decode(answer, &gathered); err != nil {
		return Gathered{}, err
	}
	return Gathered{Added: gathered.Added, Count: int(gathered.Count), At: core.Moment(gathered.At)}, nil
}

func (q *TxQueue[T]) changed(ctx context.Context, method uint16, value T, o jobOptions) (bool, error) {
	call, err := q.callOf(value, o)
	if err != nil {
		return false, err
	}
	if q.tx != nil {
		return q.staged(core.JobOp{Opener: q.opener, Method: method, Call: &call})
	}
	answer, err := q.call(ctx, method, func(handle uint64) []byte {
		c := call
		c.Handle = handle
		return wire.Encode(&c)
	}, core.Writing)
	return changedOf(answer, err)
}

// staged keeps a write for the store's transaction to make at its commit. It
// says false: a program that tells somebody of a job only when one was added
// tells nobody before one is.
func (q *TxQueue[T]) staged(op core.JobOp) (bool, error) {
	if q.err != nil {
		return false, q.err
	}
	return false, q.tx.KeepJob(op)
}

func changedOf(answer []byte, err error) (bool, error) {
	if err != nil {
		return false, err
	}
	var changed wire.JobsChanged
	if err := core.Decode(answer, &changed); err != nil {
		return false, err
	}
	return changed.Changed, nil
}

func (q *TxQueue[T]) callOf(value T, o jobOptions) (wire.JobsCall, error) {
	text, err := json.Marshal(value)
	if err != nil {
		return wire.JobsCall{}, core.Wrap(core.Invalid, err, "%s: a value JSON cannot write", q.describe)
	}
	call := wire.JobsCall{Id: o.id, Value: string(text), Group: o.group}
	if o.at != nil {
		at := o.at.UnixMilli()
		call.At = &at
	}
	if call.Delay, err = core.MillisOf(o.delay, "a job's delay"); err != nil {
		return call, err
	}
	if call.Every, err = core.MillisOf(o.every, "a job's repeat"); err != nil {
		return call, err
	}
	if o.cron != nil {
		call.Cron, call.TimeZone = &o.cron.expr, &o.cron.timeZone
	}
	if call.Dedupe, err = core.MillisOf(o.dedupe, "a job's dedupe"); err != nil {
		return call, err
	}
	if call.Keep, err = core.MillisOf(o.keep, "a job's keep"); err != nil {
		return call, err
	}
	if call.Ttl, err = core.MillisOf(o.ttl, "a job's ttl"); err != nil {
		return call, err
	}
	if o.expires != nil {
		at := o.expires.UnixMilli()
		call.ExpiresAt = &at
	}
	call.DedupeCalendar = o.calendar
	call.Quiet, call.NoQuiet = o.quiet, o.noQuiet
	return call, nil
}

// Cancel takes the job under id, whatever its state, and says whether there
// was one: a running one's ctx ends, and what its handler returns then
// settles nothing; a repeating one stops.
func (q *TxQueue[T]) Cancel(ctx context.Context, id string) (bool, error) {
	if q.tx != nil {
		return q.staged(core.JobOp{Opener: q.opener, Method: wire.MethodJobsCancel, ID: id})
	}
	return cancel(ctx, &q.source, id)
}

// CancelJob takes a job a list gave, whatever its state, and says whether it
// was there: by its ID, or for one without, by the row it was listed from. A
// job retried, run again for its repeat or cancelled since is in no row, and
// its cancel takes nothing, never another job. Go has no overloading, so a
// job and an id each have their call.
//
//	for job, err := range emails.All(ctx, jobs.Scheduled) {
//		if err == nil && job.Value.To == bounced {
//			_, err = emails.CancelJob(ctx, job)
//		}
//	}
func (q *TxQueue[T]) CancelJob(ctx context.Context, job Job[T]) (bool, error) {
	if job.ID != "" {
		return q.Cancel(ctx, job.ID)
	}
	if job.row == "" {
		return false, core.Errorf(core.Invalid, "%s: a job without an id names no row: cancel the job a list gave", q.describe)
	}
	if q.tx != nil {
		return q.staged(core.JobOp{Opener: q.opener, Method: wire.MethodJobsCancel, Row: job.row})
	}
	return changedOf(q.call(ctx, wire.MethodJobsCancel, func(handle uint64) []byte {
		return wire.Encode(&wire.JobsId{Handle: handle, Row: &job.row})
	}, core.Writing))
}

// Counts is how many jobs the queue holds in each state, from one snapshot;
// it reads no value.
func (q *Queue[T]) Counts(ctx context.Context) (Counts, error) {
	answer, err := q.call(ctx, wire.MethodJobsCounts, func(handle uint64) []byte {
		return wire.Encode(&wire.Handle{Handle: handle})
	}, core.Reading)
	if err != nil {
		return Counts{}, err
	}
	var counts wire.JobsCounts
	if err := core.Decode(answer, &counts); err != nil {
		return Counts{}, err
	}
	return Counts{int(counts.Scheduled), int(counts.Waiting), int(counts.Running), int(counts.Failed),
		int(counts.Blocked), int(counts.Unknown)}, nil
}

func cancel(ctx context.Context, s *source, id string) (bool, error) {
	return changedOf(s.call(ctx, wire.MethodJobsCancel, func(handle uint64) []byte {
		return wire.Encode(&wire.JobsId{Handle: handle, Id: id})
	}, core.Writing))
}

// Get is where the job under id is, and whether there is one.
func (q *TxQueue[T]) Get(ctx context.Context, id string) (Job[T], bool, error) {
	return get[T](ctx, &q.source, id)
}

func get[T any](ctx context.Context, s *source, id string) (Job[T], bool, error) {
	answer, err := s.call(ctx, wire.MethodJobsGet, func(handle uint64) []byte {
		return wire.Encode(&wire.JobsId{Handle: handle, Id: id})
	}, core.Reading)
	if err != nil {
		return Job[T]{}, false, err
	}
	var found wire.JobsJob
	if err := core.Decode(answer, &found); err != nil || !found.Found {
		return Job[T]{}, false, err
	}
	job, err := jobOf[T](s, found)
	return job, err == nil, err
}

// jobOf is a job as the store sent it, its value read as the queue reads one.
func jobOf[T any](s *source, found wire.JobsJob) (Job[T], error) {
	job := Job[T]{
		ID: text(found.Id), State: State(found.State), At: core.MomentOf(found.At), Attempt: int(found.Attempt),
		Ahead: int(found.Ahead), AheadAtLeast: found.AheadAtLeast, Error: text(found.Error), Group: text(found.Group),
		Repeat: text(found.Repeat),
		row:    text(found.Row),
	}
	if found.Value != nil && *found.Value != "" {
		if err := json.Unmarshal([]byte(*found.Value), &job.Value); err != nil {
			named := fmt.Sprintf("id %q", job.ID)
			if job.ID == "" {
				named = "a job without an id"
			}
			return job, core.Wrap(core.Corrupt, err, "%s: %s: a value that does not read", s.describe, named)
		}
	}
	if found.Progress != nil {
		job.Progress = json.RawMessage(*found.Progress)
	}
	job.LastRun = runBetween(found.StartedAt, found.EndedAt)
	job.LastSuccess = runBetween(found.SuccessStartedAt, found.SuccessEndedAt)
	job.WaitsFor = text(found.WaitsFor)
	if found.Result != nil {
		job.Result = json.RawMessage(*found.Result)
	}
	if found.ExpiresAt != nil {
		job.ExpiresAt = core.Moment(*found.ExpiresAt)
	}
	return job, nil
}

// runBetween is a run from when it started and ended; nil before one.
func runBetween(started, ended *int64) *LastRun {
	if started == nil {
		return nil
	}
	if ended == nil {
		ended = started
	}
	return &LastRun{core.Moment(*started), core.Moment(*ended)}
}

func text(s *string) string {
	if s == nil {
		return ""
	}
	return *s
}

// List is a page of the queue's jobs: with no prefix every job, those with
// ids by id, then those without as they run, then those without that failed.
func (q *Queue[T]) List(ctx context.Context, opts ...ListOption) (tinystore.Page[Job[T]], error) {
	page, err := q.page(ctx, opts, false)
	if err != nil {
		return tinystore.Page[Job[T]]{}, err
	}
	out := tinystore.Page[Job[T]]{Next: text(page.Next)}
	for _, found := range page.Jobs {
		job, err := jobOf[T](&q.source, found)
		if err != nil {
			return tinystore.Page[Job[T]]{}, err
		}
		out.Items = append(out.Items, job)
	}
	return out, nil
}

// page is a page of the queue's jobs as the store sent it; a walk's has a
// job whose value no longer reads as its failure in its place.
func (q *Queue[T]) page(ctx context.Context, opts []ListOption, walk bool) (wire.JobsPage, error) {
	var o listOptions
	for _, opt := range opts {
		opt.list(&o)
	}
	answer, err := q.call(ctx, wire.MethodJobsList, func(handle uint64) []byte {
		list := wire.JobsList{Handle: handle, Prefix: o.prefix, State: o.state, After: o.after, Limit: o.limit, Walk: walk}
		return wire.Encode(&list)
	}, core.Reading)
	if err != nil {
		return wire.JobsPage{}, err
	}
	var page wire.JobsPage
	return page, core.Decode(answer, &page)
}

// All is every job the options name, a page at a time, holding nothing
// between pages. A job whose value no longer reads is a Corrupt error in its
// place, naming it, and the walk goes on past it.
func (q *Queue[T]) All(ctx context.Context, opts ...ListOption) iter.Seq2[Job[T], error] {
	return func(yield func(Job[T], error) bool) {
		next := ""
		for {
			page, err := q.page(ctx, append(opts, After(next)), true)
			if err != nil {
				yield(Job[T]{}, err)
				return
			}
			for _, found := range page.Jobs {
				if !yield(q.walked(found)) {
					return
				}
			}
			if page.Next == nil || *page.Next == "" {
				return
			}
			next = *page.Next
		}
	}
}

// walked is a job of a walk's page, or why its value no longer reads.
func (q *Queue[T]) walked(found wire.JobsJob) (Job[T], error) {
	if failure := found.Failure; failure != nil {
		var what map[string]string
		if failure.What != nil {
			what = *failure.What
		}
		return Job[T]{}, core.Failed(failure.Code, failure.Message, what)
	}
	job, err := jobOf[T](&q.source, found)
	if err != nil {
		return Job[T]{}, err
	}
	return job, nil
}

// Watch is the job under id as it is, then again each time it changes; it
// ends with the job, done, failed or cancelled, a state only a watcher sees.
// An id with no job yields nothing. A watch whose connection is lost watches
// again on the next; a job that ended meanwhile ends it without its last state.
func (q *Queue[T]) Watch(ctx context.Context, id string) iter.Seq2[Job[T], error] {
	return func(yield func(Job[T], error) bool) {
		var last *wire.JobsJob
		for {
			var stream *core.Stream
			err := q.store.Link.Run(ctx, core.Reading, func(c *core.Connection) error {
				handle, err := core.HandleOn(ctx, c, q.opener)
				if err != nil {
					return err
				}
				st, err := c.Session.Open(ctx, wire.MethodJobsWatch, wire.Encode(&wire.JobsId{Handle: handle, Id: id}), true)
				if err != nil {
					return err
				}
				if _, err := st.Next(ctx); err != nil {
					return err
				}
				stream = st
				return nil
			})
			if err != nil {
				yield(Job[T]{}, err)
				return
			}
			again, done := q.watching(ctx, stream, &last, yield)
			stream.Cancel()
			if done || !again {
				return
			}
		}
	}
}

// watching reads a watch's stream: whether to watch again on another
// connection, and whether the caller is done.
func (q *Queue[T]) watching(ctx context.Context, stream *core.Stream, last **wire.JobsJob, yield func(Job[T], error) bool) (again, done bool) {
	for {
		event, err := stream.Next(ctx)
		if err != nil {
			if lost, _ := core.IsConnectionLost(err); lost || errors.Is(err, tinystore.ErrUnavailable) {
				return true, false
			}
			yield(Job[T]{}, err)
			return false, true
		}
		stream.Consumed(len(event.Body))
		if event.End {
			return false, false
		}
		var found wire.JobsJob
		if err := core.Decode(event.Body, &found); err != nil {
			yield(Job[T]{}, err)
			return false, true
		}
		if *last == nil || !showsTheSame(**last, found) {
			*last = &found
			job, err := jobOf[T](&q.source, found)
			if !yield(job, err) {
				return false, true
			}
		}
	}
}

// showsTheSame says whether two reports show a watcher the same: the job's
// state, place, attempt, time, progress, error and what it waits for.
func showsTheSame(a, b wire.JobsJob) bool {
	return a.State == b.State && a.Ahead == b.Ahead && a.AheadAtLeast == b.AheadAtLeast && a.Attempt == b.Attempt &&
		same(a.At, b.At) &&
		text(a.Progress) == text(b.Progress) && text(a.Error) == text(b.Error) && text(a.WaitsFor) == text(b.WaitsFor)
}

func same(a, b *int64) bool {
	return (a == nil) == (b == nil) && (a == nil || *a == *b)
}
