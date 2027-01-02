package core

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"math"
	"sync"
	"time"

	"tinyshed.org/tinystore/internal/logline"
	"tinyshed.org/tinystore/internal/wire"
)

// The calls of a trace, TraceCalls at open and Store.Calls: what a store was
// asked with a ctx of records.WithTrace, summed by what it is and kept in a
// stream of records, tinystore_calls, where another process and the command
// line read it.
//
//	WithTrace(t) ─▶ 51 calls ─▶ 2 sums in memory ─▶ quiet for a second ─▶ one event of trace t
//
// A trace has no end a store could see, so its calls are written once it has
// made none for a second, or has gone on for ten.

const callsStream = "tinystore_calls"

const (
	callsKeep = 7 * 24 * time.Hour
	// settled is how long a trace makes no call before its calls are written,
	// and longest the longest it gathers them.
	settled = time.Second
	longest = 10 * time.Second
	// mostSums is the different calls of one trace told apart; those past
	// them are summed by their method alone.
	mostSums = 100
	// mostTraces is the traces gathered at once; past them one is written early.
	mostTraces = 10_000
	// traceBatch is the events an append of several traces carries.
	traceBatch = 200
)

// Tracing is which traces' calls a store keeps; a trace either takes is kept.
type Tracing struct {
	// Sample is the share of traces kept, 0 to 1.
	Sample float64
	// SlowerThan keeps a trace whose calls took longer; 0 keeps none for it.
	SlowerThan time.Duration
}

// TracedCalls is the calls of one trace, as Store.Calls gives them.
type TracedCalls struct {
	// Count is how many calls there were, 0 for a trace nothing was kept of.
	Count int
	// Took is from its first call to its last answer; the longest of them
	// when several processes had a part.
	Took time.Duration
	// Calls is the calls summed by what they are, the most repeated first.
	Calls []CallSum
}

// Summary is the same as text, a line for each sum.
func (c TracedCalls) Summary() string {
	return spellSums(counted(c.Count)+", "+spelledMs(c.Took), c.Calls)
}

// gathered is a trace's calls until they are written.
type gathered struct {
	trace [16]byte
	// span is the one its first call was made in, or one of its own: the
	// store keeps a trace with a span alone.
	span        [8]byte
	sampled     bool
	began, last time.Time
	underWay    int
	sums        map[sumKey]*CallSum
}

// Tracer gathers the calls of each trace and writes those of the traces that are kept.
type Tracer struct {
	link    *Link
	tracing Tracing
	opener  *Opener
	mu      sync.Mutex
	traces  map[[16]byte]*gathered
	timer   *time.Timer
	closed  bool
}

// Trace starts keeping the calls of a store's traces, until its close, which
// writes what is left.
func (s *Store) Trace(tracing Tracing) {
	keep := uint64(callsKeep / time.Millisecond)
	t := &Tracer{
		link: s.Link, tracing: tracing, traces: map[[16]byte]*gathered{},
		opener: &Opener{Method: wire.MethodRecordsOpen, Body: wire.Encode(&wire.RecordsOpen{Stream: callsStream, Keep: &keep})},
	}
	s.tracer = t
	s.Link.Watch(func(*Connection) Watcher {
		return &traceWatcher{tracer: t, names: names{}, under: map[uint32]*traceCall{}}
	})
	// with the loggers: what the workers and instruments asked is known by then
	s.OnClose(StopLoggers, t.close)
}

// current is the trace a call is made in, when its calls are gathered, one
// more of them under way.
func (t *Tracer) current(ctx context.Context) *gathered {
	trace, span := logline.TraceOf(ctx)
	if trace == ([16]byte{}) || isOwnWork(ctx) {
		return nil
	}
	sampled := shareOf(hex.EncodeToString(trace[:])) < t.tracing.Sample
	if !sampled && t.tracing.SlowerThan == 0 {
		return nil
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.closed {
		return nil
	}
	now := time.Now()
	found := t.traces[trace]
	if found == nil {
		if span == ([8]byte{}) {
			_, _ = rand.Read(span[:])
		}
		t.makeRoom()
		found = &gathered{trace: trace, span: span, sampled: sampled, began: now, sums: map[sumKey]*CallSum{}}
		t.traces[trace] = found
		if t.timer == nil {
			t.timer = time.AfterFunc(settled/4, t.writeSettled)
		}
	}
	found.last = now
	found.underWay++
	return found
}

// makeRoom writes one trace early when as many as may be are gathered.
func (t *Tracer) makeRoom() {
	if len(t.traces) < mostTraces {
		return
	}
	for _, each := range t.traces {
		if kept := t.take(each); kept != nil {
			go func() { _ = t.write(context.Background(), []wire.RecordsNewEvent{*kept}) }()
		}
		return
	}
}

func (t *Tracer) writeSettled() {
	t.mu.Lock()
	now := time.Now()
	var kept []wire.RecordsNewEvent
	for _, each := range t.traces {
		if each.underWay == 0 && now.Sub(each.last) >= settled || now.Sub(each.began) >= longest {
			if event := t.take(each); event != nil {
				kept = append(kept, *event)
			}
		}
	}
	t.timer = nil
	if len(t.traces) > 0 && !t.closed {
		t.timer = time.AfterFunc(settled/4, t.writeSettled)
	}
	t.mu.Unlock()
	// nobody waits for it, and a trace lost is a trace not kept
	_ = t.write(context.Background(), kept)
}

// flush writes what was gathered of a trace, or of every one, rather than
// wait for it to settle.
func (t *Tracer) flush(ctx context.Context, only *[16]byte) error {
	t.mu.Lock()
	var kept []wire.RecordsNewEvent
	for trace, each := range t.traces {
		if only == nil || *only == trace {
			if event := t.take(each); event != nil {
				kept = append(kept, *event)
			}
		}
	}
	t.mu.Unlock()
	return t.write(ctx, kept)
}

func (t *Tracer) close() {
	t.mu.Lock()
	t.closed = true
	if t.timer != nil {
		t.timer.Stop()
	}
	t.mu.Unlock()
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	_ = t.flush(ctx, nil)
}

// take stops gathering a trace and gives its event when it is kept; the
// tracer's lock is held.
func (t *Tracer) take(each *gathered) *wire.RecordsNewEvent {
	delete(t.traces, each.trace)
	slow := t.tracing.SlowerThan > 0 && each.last.Sub(each.began) > t.tracing.SlowerThan
	if len(each.sums) == 0 || !each.sampled && !slow {
		return nil
	}
	return eventOf(each)
}

func (t *Tracer) write(ctx context.Context, kept []wire.RecordsNewEvent) error {
	ctx = OwnWork(ctx)
	for at := 0; at < len(kept); at += traceBatch {
		events := kept[at:min(at+traceBatch, len(kept))]
		_, err := ViaLink{Link: t.link}.Call(ctx, t.opener, wire.MethodRecordsAppend, func(handle uint64) []byte {
			return wire.Encode(&wire.RecordsAppend{Handle: handle, Events: events})
		}, Writing)
		if err != nil {
			return err
		}
	}
	return nil
}

// keptSum is a sum as the event holds it, the same from every SDK.
type keptSum struct {
	Method  string  `json:"method"`
	Count   int     `json:"count"`
	Name    string  `json:"name,omitempty"`
	Text    string  `json:"text,omitempty"`
	InTx    bool    `json:"inTx,omitempty"`
	Took    float64 `json:"took"`
	Longest float64 `json:"longest"`
}

type keptCalls struct {
	Count int       `json:"count"`
	Took  float64   `json:"took"`
	Calls []keptSum `json:"calls"`
}

// eventOf is the event a trace's calls are kept as.
func eventOf(trace *gathered) *wire.RecordsNewEvent {
	took := trace.last.Sub(trace.began)
	kept := keptCalls{Took: milliseconds(took)}
	for _, sum := range sortedSums(trace.sums) {
		kept.Count += sum.Count
		kept.Calls = append(kept.Calls, keptSum{
			sum.Method, sum.Count, sum.Name, sum.Text, sum.InTx, milliseconds(sum.Took), milliseconds(sum.Longest),
		})
	}
	fields, err := json.Marshal(kept)
	if err != nil {
		return nil
	}
	message := counted(kept.Count) + ", " + spelledMs(took)
	return &wire.RecordsNewEvent{
		Name: "calls", Message: &message, Fields: ptr(string(fields)),
		TraceId: ptr(trace.trace[:]), SpanId: ptr(trace.span[:]),
	}
}

// milliseconds is a duration's, to the microsecond, past which a clock says nothing.
func milliseconds(d time.Duration) float64 {
	return math.Round(float64(d)/float64(time.Microsecond)) / 1000
}

// shareOf is where a trace falls among all of them, 0 to 1, by its id alone,
// so that every process keeps the same traces: FNV-1a over its hex digits,
// since not every maker of ids makes all of them random.
func shareOf(traceID string) float64 {
	share := uint32(0x811c9dc5)
	for i := range len(traceID) {
		share = (share ^ uint32(traceID[i])) * 0x01000193
	}
	return float64(share) / (1 << 32)
}

// traceCall is a call under way: of a trace, or an open, whose handle's name
// is learnt whoever asks.
type traceCall struct {
	method      uint16
	declared    wire.Declared
	at          time.Time
	took        time.Duration
	trace       *gathered
	asked       askedCall
	inTx        bool
	open        []byte
	statement   *askedCall
	statementAt time.Time
}

// traceWatcher tells each call of one connection to the trace it was made in.
type traceWatcher struct {
	tracer *Tracer
	names  names
	under  map[uint32]*traceCall
}

func (w *traceWatcher) Asked(ctx context.Context, stream uint32, method uint16, body []byte) {
	declared, known := wire.Declaration(method)
	if !known {
		return
	}
	asking := &traceCall{method: method, declared: declared, at: time.Now(), inTx: isInsideTx(ctx)}
	if opens(declared) {
		asking.open = append([]byte{}, body...)
	} else if asking.trace = w.tracer.traceFor(ctx, declared); asking.trace == nil {
		return
	} else {
		asking.asked = w.names.ask(method, body)
	}
	w.under[stream] = asking
}

// traceFor is the trace of a call the program makes, none for the SDK's own.
func (t *Tracer) traceFor(ctx context.Context, declared wire.Declared) *gathered {
	if housekeeping(declared) {
		return nil
	}
	return t.current(ctx)
}

func (w *traceWatcher) Sent(_ context.Context, stream uint32, body []byte, end bool) {
	asking := w.under[stream]
	if asking == nil || asking.trace == nil || asking.declared.Name != "sql.tx" || end {
		return
	}
	if asked, ok := w.names.askInTx(body, asking.asked.name); ok {
		asking.statement, asking.statementAt = &asked, time.Now()
	}
}

func (w *traceWatcher) Answered(stream uint32, body []byte, end, failed bool) {
	asking := w.under[stream]
	if asking == nil {
		return
	}
	now := time.Now()
	if asking.trace != nil && asking.statement != nil && (end || !goesOn(body)) {
		w.tracer.sum(asking.trace, *asking.statement, true, now.Sub(asking.statementAt), false)
		asking.statement = nil
	}
	if asking.took == 0 || end && lasts(asking.declared) {
		asking.took = now.Sub(asking.at)
	}
	// a stream that stays open is its first answer, and none of its trace's calls under way
	if end || !lasts(asking.declared) {
		w.settle(stream, asking)
	}
	if end && asking.open != nil && !failed {
		w.names.opened(asking.method, asking.open, handleIn(body))
	}
}

func (w *traceWatcher) Ended() {
	for stream, asking := range w.under {
		w.settle(stream, asking)
	}
}

func (w *traceWatcher) settle(stream uint32, asking *traceCall) {
	delete(w.under, stream)
	if asking.trace != nil {
		w.tracer.sum(asking.trace, asking.asked, asking.inTx, asking.took, true)
	}
}

// sum adds a call to its trace's, one fewer under way when it is over.
func (t *Tracer) sum(trace *gathered, asked askedCall, inTx bool, took time.Duration, over bool) {
	t.mu.Lock()
	defer t.mu.Unlock()
	trace.last = time.Now()
	if over {
		trace.underWay--
	}
	call := CallSum{asked.method, asked.name, asked.text, inTx, "", 1, took, took}
	if _, known := trace.sums[keyOf(call)]; !known && len(trace.sums) >= mostSums {
		call.Name, call.Text = "", ""
	}
	addSum(trace.sums, call)
}

// Calls is the calls kept of a trace, whichever processes made them.
func (s *Store) Calls(ctx context.Context, traceID string) (TracedCalls, error) {
	var trace [16]byte
	if n, err := hex.Decode(trace[:], []byte(traceID)); err != nil || n != len(trace) || len(traceID) != 32 {
		return TracedCalls{}, Errorf(Invalid, "the trace id %q: 32 hex digits", traceID)
	}
	if s.tracer != nil {
		// what this program gathered is read at once, rather than once it settled
		if err := s.tracer.flush(ctx, &trace); err != nil {
			return TracedCalls{}, err
		}
	}
	sums := map[sumKey]*CallSum{}
	var all TracedCalls
	query := wire.RecordsQuery{Streams: []string{callsStream}, TraceId: ptr(trace[:])}
	for {
		answer, err := s.Link.Call(OwnWork(ctx), Reading, wire.MethodRecordsList, wire.Encode(&query))
		if err != nil {
			return TracedCalls{}, err
		}
		var page wire.RecordsPage
		if err := Decode(answer, &page); err != nil {
			return TracedCalls{}, err
		}
		for _, event := range page.Events {
			if err := all.add(event, sums); err != nil {
				return TracedCalls{}, err
			}
		}
		if page.Next == nil {
			all.Calls = sortedSums(sums)
			return all, nil
		}
		query.After = page.Next
	}
}

// add adds what one event keeps of the trace.
func (c *TracedCalls) add(event wire.RecordsEvent, sums map[sumKey]*CallSum) error {
	if event.Fields == nil {
		return nil
	}
	var kept keptCalls
	if err := json.Unmarshal([]byte(*event.Fields), &kept); err != nil {
		return Wrap(Internal, err, "the calls of a trace that do not read")
	}
	c.Count += kept.Count
	c.Took = max(c.Took, duration(kept.Took))
	for _, sum := range kept.Calls {
		addSum(sums, CallSum{
			sum.Method, sum.Name, sum.Text, sum.InTx, "", sum.Count, duration(sum.Took), duration(sum.Longest),
		})
	}
	return nil
}

func duration(ms float64) time.Duration { return time.Duration(ms * float64(time.Millisecond)) }
