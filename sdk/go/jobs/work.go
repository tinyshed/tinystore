package jobs

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"sync"
	"sync/atomic"
	"time"

	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// mostHandlers is how many handlers a client's worker runs at once at most,
// as the store bounds them.
const mostHandlers = 1024

// The pause before a worker dials again after a failure, doubling up to the last.
const (
	firstPause = 100 * time.Millisecond
	lastPause  = 30 * time.Second
)

// Run is this call on a job: what it is, its steps and progress, and the
// answers its handler returns. Its handler's ctx ends past its timeout, and
// when a cancel takes the job.
type Run struct {
	// ID is the job's id, "" for one added without.
	ID string
	// At is when the run was due, which "thirty days ago" counts from even when it starts late.
	At time.Time
	// Attempt is this run's number among the job's attempts, the first being 1.
	Attempt int
	// LastAttempt says a run that fails now fails its job for good.
	LastAttempt bool
	Group       string
	steps       *core.Connection
	number      uint64
	report      *reporter
	// waits is what ended the run to wait for an answer
	waits atomic.Pointer[outcome]
}

// outcome is how a run ends, made by its Done, Retry, Snooze or Fail, or by
// WaitFor: its handler returns it.
type outcome struct {
	run    *Run
	answer wire.JobsAnswer
}

func (o *outcome) Error() string {
	if o.answer.Error != nil {
		return "run." + o.answer.How + ": " + *o.answer.Error
	}
	return "run." + o.answer.How
}

// Is says that what WaitFor ended a run with is ErrWaiting.
func (o *outcome) Is(target error) bool { return target == ErrWaiting && o.answer.How == "wait" }

// Done ends the job with what came of it, anything JSON writes within 1 MiB,
// which Get, a watch and a list of Done jobs show as its Result: return it. A
// job with an ID is kept with its Result for an hour, or as long as the
// queue's KeepDone or Dedupe says. One without an ID is gone at once.
//
//	return run.Done(Synced{Rows: 812})
func (r *Run) Done(result any) error {
	encoded, err := bounded(result, "a job's result")
	if err != nil {
		return err
	}
	return &outcome{r, wire.JobsAnswer{How: "done", Result: &encoded}}
}

// Retry runs the job again after its backoff, the run counted as an attempt: return it.
func (r *Run) Retry() error { return &outcome{r, wire.JobsAnswer{How: "retry"}} }

// RetryAfter runs the job again d from now, the run counted as an attempt: return it.
func (r *Run) RetryAfter(d time.Duration) error { return r.timed("retry", d) }

// RetryAt runs the job again at a time, the run counted as an attempt: return it.
func (r *Run) RetryAt(t time.Time) error { return r.at("retry", t) }

// Snooze runs the job again d from now, the run not counted: return it.
func (r *Run) Snooze(d time.Duration) error { return r.timed("snooze", d) }

// SnoozeUntil runs the job again at a time, the run not counted: return it.
func (r *Run) SnoozeUntil(t time.Time) error { return r.at("snooze", t) }

// Fail fails the job for good now, its reason kept as its error: return it.
func (r *Run) Fail(reason any) error {
	text := fmt.Sprint(reason)
	if err, ok := reason.(error); ok {
		text = err.Error()
	}
	return &outcome{r, wire.JobsAnswer{How: "fail", Error: &text}}
}

func (r *Run) timed(how string, d time.Duration) error {
	ms, err := core.Millis(d, "a run's delay")
	if err != nil {
		return err
	}
	return &outcome{r, wire.JobsAnswer{How: how, Delay: &ms}}
}

func (r *Run) at(how string, t time.Time) error {
	at := t.UnixMilli()
	return &outcome{r, wire.JobsAnswer{How: how, At: &at}}
}

// SetProgress shows how far the job got, anything JSON writes within 4 KiB:
// the latest goes, ten a second at most.
func (r *Run) SetProgress(progress any) {
	text, err := json.Marshal(progress)
	if err != nil || len(text) > 4096 {
		return
	}
	r.report.set(string(text))
}

// Step runs fn once in the job's run and keeps its answer, as JSON, across
// the job's attempts: the attempt after a retry, a lost worker or a restart
// gets the answer back without running fn again. A step whose attempt ends
// before its answer is kept runs again, so what fn does outside the store
// should bear doing twice. A name is the step's within its job, numbered in
// a loop: "model:1", "tool:1".
func Step[R any](ctx context.Context, run *Run, name string, fn func(ctx context.Context) (R, error)) (R, error) {
	var zero R
	asked := wire.Encode(&wire.JobsStep{Run: run.number, Name: name})
	answer, err := run.steps.Session.Call(ctx, wire.MethodJobsStep, asked)
	if err != nil {
		return zero, err
	}
	var kept wire.JobsKept
	if err := core.Decode(answer, &kept); err != nil {
		return zero, err
	}
	if kept.Found {
		var value R
		if err := json.Unmarshal([]byte(text(kept.Answer)), &value); err != nil {
			return zero, core.Wrap(core.Corrupt, err, "step %q: a kept answer that does not read", name)
		}
		return value, nil
	}
	value, err := fn(ctx)
	if err != nil {
		return zero, err
	}
	encoded, err := json.Marshal(value)
	if err != nil {
		return zero, core.Wrap(core.Invalid, err, "step %q: an answer JSON cannot write", name)
	}
	textAnswer := string(encoded)
	keep := wire.Encode(&wire.JobsStep{Run: run.number, Name: name, Answer: &textAnswer})
	if _, err := run.steps.Session.Call(ctx, wire.MethodJobsKeep, keep); err != nil {
		return zero, err
	}
	return value, nil
}

// reporter sends what a handler reports of its job: the latest, one send at
// a time and one each 100 ms at most.
type reporter struct {
	send    func(text string)
	mu      sync.Mutex
	latest  *string
	sending bool
	sent    time.Time
	timer   *time.Timer
	stopped bool
	idle    *sync.Cond
}

func newReporter(send func(text string)) *reporter {
	r := &reporter{send: send}
	r.idle = sync.NewCond(&r.mu)
	return r
}

func (r *reporter) set(text string) {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.latest = &text
	r.flush()
}

func (r *reporter) flush() {
	if r.stopped || r.sending || r.latest == nil {
		return
	}
	if wait := time.Until(r.sent.Add(100 * time.Millisecond)); wait > 0 {
		if r.timer == nil {
			r.timer = time.AfterFunc(wait, func() {
				r.mu.Lock()
				r.timer = nil
				r.flush()
				r.mu.Unlock()
			})
		}
		return
	}
	text := *r.latest
	r.latest, r.sending, r.sent = nil, true, time.Now()
	go func() {
		r.send(text)
		r.mu.Lock()
		r.sending = false
		r.idle.Broadcast()
		r.flush()
		r.mu.Unlock()
	}()
}

// stop drops what waits and lets what is being sent finish, before the run's answer follows it.
func (r *reporter) stop() {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.stopped = true
	if r.timer != nil {
		r.timer.Stop()
	}
	for r.sending {
		r.idle.Wait()
	}
}

// Work runs handler on each job as it falls due, until ctx ends or the store
// closes; then it takes no job more and returns once the handlers under way,
// each bounded by its timeout, have answered. As many run at once as the
// queue's concurrency lets, one when it sets none, or Concurrency's Total
// under it. A worker whose connection is lost reaches the store again, the
// jobs it held running again as a dead worker's would.
func (q *Queue[T]) Work(ctx context.Context, handler func(ctx context.Context, value T, run *Run) error, opts ...WorkOption) error {
	how, err := workingOf(opts, q.describe)
	if err != nil {
		return err
	}
	return keepWorking(ctx, &q.source, how, handling(handler))
}

// handling is a queue's handler on the jobs the store hands over, its value read first.
func handling[T any](handler func(ctx context.Context, value T, run *Run) error) handle {
	return func(ctx context.Context, held wire.JobsHeld, run *Run) error {
		value, err := valueOf[T](held)
		if err != nil {
			return run.Fail(err)
		}
		return handler(ctx, value, run)
	}
}

func valueOf[T any](held wire.JobsHeld) (T, error) {
	var value T
	if held.Value != nil && *held.Value != "" {
		if err := json.Unmarshal([]byte(*held.Value), &value); err != nil {
			return value, fmt.Errorf("its value no longer reads: %w", err)
		}
	}
	return value, nil
}

// RunDue runs what is due when it starts and what falls due meanwhile, then
// returns; it never waits for a later job. Tests, scripts and commands use it.
func (q *Queue[T]) RunDue(ctx context.Context, handler func(ctx context.Context, value T, run *Run) error, opts ...WorkOption) error {
	how, err := workingOf(opts, q.describe)
	if err != nil {
		return err
	}
	_, err = runDue(ctx, &q.source, how, handling(handler))
	return err
}

func workingOf(opts []WorkOption, describe string) (workOptions, error) {
	var o workOptions
	for _, opt := range opts {
		opt.work(&o)
	}
	if o.handlers != nil && (*o.handlers < 1 || *o.handlers > mostHandlers) {
		return o, core.Errorf(core.Invalid, "%s: a worker of %d handlers, not 1 to %d", describe, *o.handlers, mostHandlers)
	}
	return o, nil
}

type handle func(ctx context.Context, held wire.JobsHeld, run *Run) error

// keepWorking runs a worker until ctx ends or the store closes: a stream on
// the link's connection, and another once one is lost.
func keepWorking(ctx context.Context, s *source, how workOptions, run handle) error {
	stopping := make(chan struct{})
	var stopOnce sync.Once
	stop := func() { stopOnce.Do(func() { close(stopping) }) }
	finished := make(chan struct{})
	forget := s.store.OnClose(core.StopWorkers, func() {
		stop()
		<-finished
	})
	defer forget()
	defer close(finished)
	go func() {
		select {
		case <-ctx.Done():
			stop()
		case <-stopping:
		case <-finished:
		}
	}()
	failures := core.FailureLog{Work: s.describe + " worker"}
	pause := firstPause
	for {
		select {
		case <-stopping:
			return nil
		default:
		}
		err := s.store.Link.Run(context.WithoutCancel(ctx), core.Reading, func(c *core.Connection) error {
			_, err := serve(ctx, c, s, how, false, stopping, run)
			return err
		})
		select {
		case <-stopping:
			return nil
		default:
		}
		if err == nil {
			failures.Succeeded()
			pause = firstPause
		} else {
			if k := core.KindOf(err); k == core.Invalid || k == core.PermissionDenied {
				return err
			}
			failures.Failed(err)
			pause = min(pause*2, lastPause)
		}
		select {
		case <-stopping:
			return nil
		case <-time.After(pause):
		}
	}
}

// runDue runs a stream that ends once nothing is due, and says how many jobs
// its handlers finished.
func runDue(ctx context.Context, s *source, how workOptions, run handle) (int, error) {
	finished := 0
	err := s.store.Link.Run(ctx, core.Reading, func(c *core.Connection) (err error) {
		finished, err = serve(ctx, c, s, how, true, nil, run)
		return err
	})
	return finished, err
}

// serve opens a worker's stream on a connection and runs it to its end,
// which the store sends after a stop or a GOAWAY once the jobs in hand are
// answered, or once nothing is due when it ends when idle. It says how many
// jobs its handlers finished.
func serve(ctx context.Context, c *core.Connection, s *source, how workOptions, untilIdle bool, stopping <-chan struct{}, run handle) (int, error) {
	// the stream outlives ctx: a stop ends it once the handlers under way answered
	streaming := context.WithoutCancel(ctx)
	id, err := core.HandleOn(streaming, c, s.opener)
	if err != nil {
		return 0, err
	}
	asked := wire.Encode(&wire.JobsWork{Handle: id, Concurrency: how.handlers, UntilIdle: untilIdle, Check: how.check})
	stream, err := c.Session.Open(streaming, wire.MethodJobsWork, asked, false)
	if err != nil {
		return 0, err
	}
	w := &workStream{source: s, conn: c, stream: stream, run: run, how: how, runs: map[uint64]*running{}}
	served := make(chan struct{})
	defer close(served)
	if stopping != nil {
		go func() {
			select {
			case <-stopping:
				_ = stream.Send(streaming, wire.Encode(&wire.JobsAnswer{How: "stop"}), false)
			case <-served:
			}
		}()
	}
	return w.serve(streaming)
}

// workStream is a worker's stream on one connection: the jobs the store
// hands over, and the handlers they run here.
type workStream struct {
	source   *source
	conn     *core.Connection
	stream   *core.Stream
	run      handle
	how      workOptions
	mu       sync.Mutex
	runs     map[uint64]*running
	finished int
	running  sync.WaitGroup
}

type running struct {
	cancel    context.CancelCauseFunc
	cancelled bool
}

var errCancelled = errors.New("a cancel took the job while it ran")

func (w *workStream) serve(ctx context.Context) (int, error) {
	defer w.running.Wait()
	started, err := w.stream.Next(ctx)
	if err != nil {
		w.cancelAll()
		return 0, err
	}
	for !started.End {
		event, err := w.stream.Next(ctx)
		if err != nil {
			w.cancelAll()
			return w.count(), err
		}
		w.stream.Consumed(len(event.Body))
		if event.End {
			break
		}
		var held wire.JobsHeld
		if err := core.Decode(event.Body, &held); err != nil {
			w.cancelAll()
			return w.count(), err
		}
		w.take(ctx, held)
	}
	w.running.Wait()
	return w.count(), nil
}

func (w *workStream) count() int {
	w.mu.Lock()
	defer w.mu.Unlock()
	return w.finished
}

func (w *workStream) cancelAll() {
	w.mu.Lock()
	defer w.mu.Unlock()
	for _, r := range w.runs {
		r.cancel(errCancelled)
	}
}

// take runs a job the store handed over at once, since it sends no more than
// the handlers; or cancels one.
func (w *workStream) take(ctx context.Context, held wire.JobsHeld) {
	w.mu.Lock()
	if held.Cancelled {
		if r, ok := w.runs[held.Run]; ok {
			r.cancelled = true
			r.cancel(errCancelled)
		}
		w.mu.Unlock()
		return
	}
	runCtx, cancel := context.WithCancelCause(ctx)
	r := &running{cancel: cancel}
	w.runs[held.Run] = r
	w.mu.Unlock()
	w.running.Add(1)
	go func() {
		defer w.running.Done()
		defer func() {
			w.mu.Lock()
			delete(w.runs, held.Run)
			w.mu.Unlock()
			cancel(nil)
		}()
		w.handle(runCtx, held, r)
	}()
}

// handle asks one job's check, when its last run ended without an answer,
// runs its handler and sends the answer it ended with; a job a cancel took
// gets none.
func (w *workStream) handle(ctx context.Context, held wire.JobsHeld, r *running) {
	number := held.Run
	report := newReporter(func(progress string) {
		_ = w.stream.Send(context.Background(), wire.Encode(&wire.JobsAnswer{Run: number, How: "progress", Progress: &progress}), false)
	})
	begin := func() *Run {
		return &Run{ID: text(held.Id), At: core.Moment(held.At), Attempt: int(held.Attempt), LastAttempt: held.LastAttempt,
			Group: text(held.Group), steps: w.conn, number: number, report: report}
	}
	answer, asked := w.asked(ctx, held, begin)
	if !asked {
		answer = w.ran(ctx, held, begin())
	}
	report.stop()
	w.mu.Lock()
	cancelled := r.cancelled
	if !cancelled {
		w.finished++
	}
	w.mu.Unlock()
	if cancelled {
		return
	}
	if w.how.check == nil {
		// only a worker with a check says so, and an older store knows no such field
		answer.Unanswered = false
	}
	answer.Run = number
	_ = w.stream.Send(context.Background(), wire.Encode(&answer), false)
}

// ran is how a job's handler ended its run, within the queue's timeout.
func (w *workStream) ran(ctx context.Context, held wire.JobsHeld, run *Run) wire.JobsAnswer {
	timed, stop := context.WithTimeout(ctx, w.source.timeout)
	defer stop()
	err := w.handled(timed, held, run)
	return answerOf(err, run, errors.Is(timed.Err(), context.DeadlineExceeded), w.source.timeout)
}

// asked is what the check says of a job whose last run ended without an
// answer, as the job's answer; false for any other job, and for one that was
// not done and runs now, which the store hears before its handler begins.
func (w *workStream) asked(ctx context.Context, held wire.JobsHeld, begin func() *Run) (wire.JobsAnswer, bool) {
	if !held.Ask || w.how.ask == nil {
		return wire.JobsAnswer{}, false
	}
	timed, stop := context.WithTimeout(ctx, w.source.timeout)
	defer stop()
	found, err := w.checked(timed, held, begin())
	var unread *outcome
	if errors.As(err, &unread) && unread.answer.How == "fail" {
		return unread.answer, true
	}
	if err != nil {
		reason := fmt.Sprintf("the check failed: %v", err)
		return wire.JobsAnswer{How: "unknown", Error: &reason}, true
	}
	if found.how != "not-done" || held.Spent {
		return found.answer(), true
	}
	_ = w.stream.Send(context.Background(), wire.Encode(&wire.JobsAnswer{Run: held.Run, How: "not-done"}), false)
	return wire.JobsAnswer{}, false
}

func (w *workStream) checked(ctx context.Context, held wire.JobsHeld, run *Run) (found Found, err error) {
	defer func() {
		if r := recover(); r != nil {
			err = fmt.Errorf("it panicked: %v", r)
		}
	}()
	return w.how.ask(ctx, held, run)
}

func (w *workStream) handled(ctx context.Context, held wire.JobsHeld, run *Run) (err error) {
	defer func() {
		if r := recover(); r != nil {
			err = fmt.Errorf("the handler panicked: %v", r)
		}
	}()
	return w.run(ctx, held, run)
}

// answerOf is how a handler's error ends its run: done for none, an
// answer the run made, or a retry naming the error. A run that went on past
// the end of its wait has failed its attempt, whatever it answered.
func answerOf(err error, run *Run, timedOut bool, timeout time.Duration) wire.JobsAnswer {
	if waits := run.waits.Load(); waits != nil && !errors.Is(err, ErrWaiting) {
		reason := fmt.Sprintf("the handler caught what its wait for the answer %q ended it with, and went on: return ErrWaiting", *waits.answer.Name)
		return wire.JobsAnswer{How: "retry", Error: &reason, Unanswered: true}
	}
	if err == nil {
		return wire.JobsAnswer{How: "done"}
	}
	var made *outcome
	if errors.As(err, &made) {
		if made.run != run {
			reason := "the handler returned an answer another run made"
			return wire.JobsAnswer{How: "retry", Error: &reason, Unanswered: true}
		}
		return made.answer
	}
	reason := err.Error()
	if timedOut && errors.Is(err, context.DeadlineExceeded) {
		reason = fmt.Sprintf("the run passed its timeout of %s", timeout)
	}
	return wire.JobsAnswer{How: "retry", Error: &reason, Unanswered: true}
}
