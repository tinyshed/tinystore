package core

import (
	"context"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"time"

	"tinyshed.org/tinystore/internal/wire"
)

// Call is one call a store got.
type Call struct {
	// Method is the method, a statement's kind for SQL: kv.get, sql.all, jobs.add.
	Method string
	// Name is the bucket's, the database's or the queue's; "" for a call on none.
	Name string
	// Text is the statement in one line, a ? where each value was; "" for a
	// call that has none.
	Text string
	// InTx says it was made inside a transaction.
	InTx bool
	// Place is where the program made it, src/pages.go:15.
	Place string
	// Took is how long it took to answer: to the first answer for a stream
	// that stays open, as a subscription does, and 0 when none came.
	Took time.Duration
}

// Calls is the calls a store got, in the order they were made.
type Calls []Call

// Summed is the same calls summed: the same method on the same handle with
// the same statement from the same place, the most repeated first.
func (c Calls) Summed() []CallSum {
	sums := map[sumKey]*CallSum{}
	for _, call := range c {
		addSum(sums, CallSum{call.Method, call.Name, call.Text, call.InTx, call.Place, 1, call.Took, call.Took})
	}
	return sortedSums(sums)
}

// Summary is the calls as text, the most repeated first, for a test to print
// when it fails:
//
//	51 calls
//	  ×50 sql.one app select title from pages where id = ?  (9 ms, pages.go:15)
//	   ×1 sql.all app select id from pages  (1 ms, pages.go:14)
func (c Calls) Summary() string { return spellSums(counted(len(c)), c.Summed()) }

// Record runs work and gives every call the store got meanwhile, of
// whichever goroutine made it.
func Record(link *Link, work func() error) (Calls, error) {
	kept := &recorded{}
	current := link.ready()
	known := names{}
	if current != nil {
		known = namesOf(current)
	}
	stop := link.Watch(func(c *Connection) Watcher {
		if c == current {
			return &recorder{kept: kept, names: known, under: map[uint32]*recording{}}
		}
		return &recorder{kept: kept, names: names{}, under: map[uint32]*recording{}}
	})
	defer stop()
	err := work()
	stop()
	return kept.all(), err
}

// recorded is the calls kept so far, which a call under way still changes.
type recorded struct {
	mu    sync.Mutex
	calls []*Call
}

func (r *recorded) keep(asked askedCall, inTx bool) *Call {
	call := &Call{Method: asked.method, Name: asked.name, Text: asked.text, InTx: inTx, Place: place()}
	r.mu.Lock()
	defer r.mu.Unlock()
	r.calls = append(r.calls, call)
	return call
}

func (r *recorded) took(call *Call, since time.Time) {
	r.mu.Lock()
	defer r.mu.Unlock()
	// a clock that did not move between the two still says an answer came
	call.Took = max(time.Since(since), 1)
}

func (r *recorded) all() Calls {
	r.mu.Lock()
	defer r.mu.Unlock()
	calls := make(Calls, len(r.calls))
	for i, call := range r.calls {
		calls[i] = *call
	}
	return calls
}

// recording is a call under way: when it was asked, and how its stream goes on.
type recording struct {
	method   uint16
	declared wire.Declared
	at       time.Time
	call     *Call
	// open is an open's request, until its answer says the handle.
	open []byte
	// statement is a transaction's whose answer comes next, asked at its time.
	statement   *Call
	statementAt time.Time
}

// recorder keeps one connection's calls; its session's lock guards it.
type recorder struct {
	kept  *recorded
	names names
	under map[uint32]*recording
}

func (r *recorder) Asked(ctx context.Context, stream uint32, method uint16, body []byte) {
	declared, known := wire.Declaration(method)
	if !known {
		return
	}
	asking := &recording{method: method, declared: declared, at: time.Now()}
	r.under[stream] = asking
	if opens(declared) {
		asking.open = append([]byte{}, body...)
	}
	if !housekeeping(declared) && !isOwnWork(ctx) {
		asking.call = r.kept.keep(r.names.ask(method, body), isInsideTx(ctx))
	}
}

func (r *recorder) Sent(_ context.Context, stream uint32, body []byte, end bool) {
	asking := r.under[stream]
	if asking == nil || asking.call == nil || asking.declared.Name != "sql.tx" || end {
		return
	}
	if asked, ok := r.names.askInTx(body, asking.call.Name); ok {
		asking.statement, asking.statementAt = r.kept.keep(asked, true), time.Now()
	}
}

func (r *recorder) Answered(stream uint32, body []byte, end, failed bool) {
	asking := r.under[stream]
	if asking == nil {
		return
	}
	first := asking.call != nil && asking.call.Took == 0
	if asking.statement != nil && (end || !goesOn(body)) {
		r.kept.took(asking.statement, asking.statementAt)
		asking.statement = nil
	}
	if asking.call != nil && (first || end && lasts(asking.declared)) {
		r.kept.took(asking.call, asking.at)
	}
	if !end {
		return
	}
	delete(r.under, stream)
	if asking.open != nil && !failed {
		r.names.opened(asking.method, asking.open, handleIn(body))
	}
}

func (r *recorder) Ended() { clear(r.under) }

// module is how the functions of this SDK are named, its tests' apart.
const module = "tinyshed.org/tinystore"

// place is the nearest caller outside the SDK, its file as the program's
// directory knows it.
func place() string {
	var pcs [64]uintptr
	frames := runtime.CallersFrames(pcs[:runtime.Callers(2, pcs[:])])
	for {
		frame, more := frames.Next()
		ours := strings.HasPrefix(frame.Function, module) && !strings.HasSuffix(frame.File, "_test.go")
		if !ours && frame.File != "" && !strings.HasPrefix(frame.Function, "runtime.") {
			return knownHere(frame.File) + ":" + strconv.Itoa(frame.Line)
		}
		if !more {
			return ""
		}
	}
}

func knownHere(file string) string {
	here, err := os.Getwd()
	if err != nil {
		return file
	}
	relative, err := filepath.Rel(here, file)
	if err != nil {
		return file
	}
	return filepath.ToSlash(relative)
}
