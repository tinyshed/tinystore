package core

import (
	"cmp"
	"context"
	"fmt"
	"maps"
	"reflect"
	"slices"
	"strings"
	"time"

	"tinyshed.org/tinystore/internal/wire"
)

// A call read from its bytes: which method, which handle, which statement.
// It is what a recording and a trace know of a call, and the one place that
// knows it, so that no engine's own calls say anything of it.

// Watcher looks on as a connection's calls go by, a recording or a trace. It
// is told under the session's lock, of a request and of a stream's DATA with
// the ctx of whoever makes them, and calls nothing of the session.
type Watcher interface {
	// Asked is told that a stream opens with this request.
	Asked(ctx context.Context, stream uint32, method uint16, body []byte)
	// Sent is told of a DATA the client sends on it.
	Sent(ctx context.Context, stream uint32, body []byte, end bool)
	// Answered is told of a part of its answer, the last with end; an error
	// is a last one that failed.
	Answered(stream uint32, body []byte, end, failed bool)
	// Ended is told that the connection ended, and every stream with it.
	Ended()
}

// askedCall is what a request says of itself.
type askedCall struct {
	// method is the method, its statement's kind for SQL: kv.get, sql.all, sql.exec.
	method string
	// name is the handle's: a bucket's, a database's, a queue's.
	name string
	// text is a statement's, a ? for each value.
	text string
}

// opens says whether a method opens a handle, which the SDK does once a
// connection and no program asks for. A mirror's run is answered with a
// handle too, and is the program's own call.
func opens(d wire.Declared) bool { return d.Answer == "Handle" && d.Name != "sql.begin" }

// housekeeping says whether a method is the SDK's own and no call of the program's.
func housekeeping(d wire.Declared) bool {
	return opens(d) || slices.Contains([]string{"config.open", "config.follow", "metrics.instruments", "locks.renew"}, d.Name)
}

// follows says whether a method's stream stays open and says more as it
// happens, a subscription's or a worker's: its first answer is the call's.
func follows(d wire.Declared) bool {
	return slices.Contains([]string{
		"channels.subscribe", "config.follow", "jobs.watch", "jobs.work", "metrics.instruments", "records.lines", "records.tail",
		"sql.live.changes",
	}, d.Name)
}

// lasts says whether a stream's end is its call's: not a subscription's, nor
// that of a run handed to the program.
func lasts(d wire.Declared) bool { return d.Shape != "handover" && !follows(d) }

type handlePlace struct {
	engine uint16
	handle uint64
}

// names is what the handles of a connection are called, learnt from the
// opens that made them, by engine, a method's high byte, which numbers its
// handles itself: 1 is a bucket and a database both.
type names map[handlePlace]string

// namesOf is the names of the handles a connection has opened already.
func namesOf(c *Connection) names {
	known := names{}
	c.mu.Lock()
	opened := maps.Clone(c.handles)
	c.mu.Unlock()
	for key, o := range opened {
		if key.opener != nil {
			continue
		}
		<-o.done
		if o.err == nil {
			known.opened(key.method, []byte(key.body), o.handle)
		}
	}
	return known
}

func (n names) opened(method uint16, body []byte, handle uint64) {
	if name := n.ask(method, body).name; name != "" {
		n[handlePlace{method >> 8, handle}] = name
	}
}

// ask is what a request says of itself.
func (n names) ask(method uint16, body []byte) askedCall {
	declared, known := wire.Declaration(method)
	if !known {
		return askedCall{method: fmt.Sprintf("method %d", method)}
	}
	request := wire.NewMessage(declared.Request)
	if err := wire.Decode(body, request); err != nil {
		return askedCall{method: declared.Name}
	}
	said := reflect.ValueOf(request).Elem()
	asked := askedCall{method: declared.Name, name: n.nameOf(method, said), text: statementOf(said)}
	if query, ok := request.(*wire.SqlQuery); ok {
		asked.method = "sql." + query.Want
	}
	return asked
}

// askInTx is what a transaction's DATA says: its statement or the call
// inside it, or nothing for its end.
func (n names) askInTx(body []byte, database string) (askedCall, bool) {
	var said wire.SqlTxCall
	if err := wire.Decode(body, &said); err != nil || said.Want == "" {
		return askedCall{}, false
	}
	if said.Want == "call" && said.Method != nil && said.Body != nil {
		return n.ask(uint16(*said.Method), *said.Body), true
	}
	return askedCall{method: "sql." + said.Want, name: database, text: oneLine(said.Text)}, true
}

func (n names) nameOf(method uint16, said reflect.Value) string {
	for _, field := range []string{"Name", "Stream"} {
		if own := said.FieldByName(field); own.IsValid() && own.Kind() == reflect.String {
			return own.String()
		}
	}
	var found []string
	for _, handle := range handlesIn(said) {
		if name, ok := n[handlePlace{method >> 8, handle}]; ok && !slices.Contains(found, name) {
			found = append(found, name)
		}
	}
	return strings.Join(found, ", ")
}

// handlesIn is every handle a request holds, in itself, in the calls inside
// it and in a reader's databases.
func handlesIn(said reflect.Value) []uint64 {
	switch said.Kind() {
	case reflect.Pointer:
		if said.IsNil() {
			return nil
		}
		return handlesIn(said.Elem())
	case reflect.Slice:
		if kind := said.Type().Elem().Kind(); kind != reflect.Struct && kind != reflect.Pointer {
			return nil
		}
		var handles []uint64
		for i := range said.Len() {
			handles = append(handles, handlesIn(said.Index(i))...)
		}
		return handles
	case reflect.Struct:
		var handles []uint64
		for i := range said.NumField() {
			field := said.Field(i)
			switch said.Type().Field(i).Name {
			case "Handle":
				if field.Kind() == reflect.Pointer && !field.IsNil() {
					field = field.Elem()
				}
				if field.Kind() == reflect.Uint64 {
					handles = append(handles, field.Uint())
				}
			case "Databases":
				handles = append(handles, field.Interface().([]uint64)...)
			default:
				handles = append(handles, handlesIn(field)...)
			}
		}
		return handles
	}
	return nil
}

// statementOf is a request's statement in one line, or a batch's, each
// different one once.
func statementOf(said reflect.Value) string {
	if text := said.FieldByName("Text"); text.IsValid() && text.Kind() == reflect.String {
		return oneLine(text.String())
	}
	statements, ok := said.Addr().Interface().(*wire.SqlBatch)
	if !ok {
		return ""
	}
	var lines []string
	for _, each := range statements.Statements {
		line := oneLine(each.Text)
		if each.Method != nil {
			declared, _ := wire.Declaration(uint16(*each.Method))
			line = declared.Name
		}
		if !slices.Contains(lines, line) {
			lines = append(lines, line)
		}
	}
	return strings.Join(lines, "; ")
}

func oneLine(text string) string { return strings.Join(strings.Fields(text), " ") }

// handleIn is the handle an open was answered with.
func handleIn(answer []byte) uint64 {
	var handle wire.Handle
	_ = wire.Decode(answer, &handle)
	return handle.Handle
}

// goesOn says whether a statement's rows go on in the transaction's next answer.
func goesOn(answer []byte) bool {
	var part wire.SqlTxAnswer
	return wire.Decode(answer, &part) == nil && part.More
}

// CallSum is calls that are the same, summed: the same method on the same
// handle with the same statement.
type CallSum struct {
	// Method is the method, a statement's kind for SQL: kv.get, sql.all, jobs.add.
	Method string
	// Name is the bucket's, the database's or the queue's; "" for a call on none.
	Name string
	// Text is the statement, a ? where each value was; "" for a call that has none.
	Text string
	// InTx says they were made inside a transaction.
	InTx bool
	// Place is where the program made them, src/pages.go:15, in a recording.
	Place string
	// Count is how many there were.
	Count int
	// Took is how long they took together.
	Took time.Duration
	// Longest is how long the longest took.
	Longest time.Duration
}

type sumKey struct {
	method, name, text string
	inTx               bool
	place              string
}

func keyOf(sum CallSum) sumKey { return sumKey{sum.Method, sum.Name, sum.Text, sum.InTx, sum.Place} }

// addSum adds a call, or several already summed, to the sums by what they are.
func addSum(sums map[sumKey]*CallSum, more CallSum) {
	key := keyOf(more)
	known, found := sums[key]
	if !found {
		sums[key] = &more
		return
	}
	known.Count += more.Count
	known.Took += more.Took
	known.Longest = max(known.Longest, more.Longest)
}

// sortedSums is the sums, the most repeated first, and of those as many the longest.
func sortedSums(sums map[sumKey]*CallSum) []CallSum {
	sorted := make([]CallSum, 0, len(sums))
	for _, sum := range sums {
		sorted = append(sorted, *sum)
	}
	slices.SortFunc(sorted, func(a, b CallSum) int {
		return cmp.Or(cmp.Compare(b.Count, a.Count), cmp.Compare(b.Took, a.Took), cmp.Compare(a.Text, b.Text))
	})
	return sorted
}

// spellSums writes sums as people and failing tests read them.
func spellSums(head string, sums []CallSum) string {
	width := 0
	for _, sum := range sums {
		width = max(width, len(fmt.Sprint(sum.Count)))
	}
	var out strings.Builder
	out.WriteString(head)
	for _, sum := range sums {
		what := strings.Join(strings.Fields(sum.Method+" "+sum.Name+" "+sum.Text), " ")
		tx, place := "", ""
		if sum.InTx {
			tx = ", in a transaction"
		}
		if sum.Place != "" {
			place = ", " + sum.Place
		}
		fmt.Fprintf(&out, "\n  %*s %s  (%s%s%s)", width+1, fmt.Sprintf("×%d", sum.Count), what, spelledMs(sum.Took), tx, place)
	}
	return out.String()
}

// spelledMs is a duration as a person reads it: 0.3 ms, 14 ms.
func spelledMs(took time.Duration) string {
	ms := float64(took) / float64(time.Millisecond)
	if ms < 10 {
		return strings.TrimSuffix(fmt.Sprintf("%.1f", ms), ".0") + " ms"
	}
	return fmt.Sprintf("%.0f ms", ms)
}

func counted(calls int) string {
	if calls == 1 {
		return "1 call"
	}
	return fmt.Sprintf("%d calls", calls)
}

type ownWorkKey struct{}

// OwnWork is ctx for what the SDK does for itself on a timer, a logger's
// write or a trace's: a recording leaves its calls out, and no trace takes
// them for its own.
func OwnWork(ctx context.Context) context.Context {
	return context.WithValue(ctx, ownWorkKey{}, true)
}

func isOwnWork(ctx context.Context) bool { return ctx.Value(ownWorkKey{}) != nil }

type insideTxKey struct{}

// insideTx is ctx for a read a store's transaction makes as it runs.
func insideTx(ctx context.Context) context.Context {
	return context.WithValue(ctx, insideTxKey{}, true)
}

func isInsideTx(ctx context.Context) bool { return ctx.Value(insideTxKey{}) != nil }
