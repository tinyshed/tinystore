package sqldb

import (
	"context"
	"errors"
	"fmt"
	"sort"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
	"tinyshed.org/tinystore/limits"
)

// MirrorOptions is how a mirror opens: what names a row at the source, what
// marks it gone, and what makes it changed.
type MirrorOptions struct {
	// Key is the columns that name a row at the source: a unique index or the
	// table's primary key covers them.
	Key []string
	// Gone is a column that marks what the source dropped with the store's
	// time instead of deleting it; empty deletes it.
	Gone string
	// GoneUnit is the unit Gone marks the store's time in: Millis when
	// empty, or Seconds.
	GoneUnit Unit
	// ChangeOn is the columns whose change makes a row changed; every column
	// the rows carry but the key's when nil.
	ChangeOn []string
}

// TxMirror is what a mirror can do inside a transaction of its database too,
// from In: its Replace takes the source's list of a scope and its Upsert a
// change of some rows, and each answers what was added, changed and gone. A
// row the list gives as it is held is not written at all. Every Mirror has
// them.
type TxMirror[T any] struct {
	db      *DB
	table   string
	options MirrorOptions
	// tx is the transaction the mirror is taken into, and refused why it was not
	tx      *Tx
	refused error
}

// Mirror is a table that mirrors another system, from OpenMirror, by
// TxMirror's calls, and by a run, whose list comes in parts.
type Mirror[T any] struct{ TxMirror[T] }

// Diff is what a mirror's call changed, or what Mirror.Diff says it would; a
// Suspect one wrote nothing.
type Diff[T any] struct {
	Added   []Added[T]
	Changed []Changed[T]
	Gone    []T
	Same    int
	Suspect bool
	// Tag is a digest of what was added, changed and gone, as text, for IfSame.
	Tag string
}

// Added is a row that was added, as the source gave it. Before is a row that
// came back after it was marked gone, as the table held it; nil for a new one.
type Added[T any] struct {
	Before *T
	After  T
}

// Changed is a row that changed: as the table held it, and as the source
// gave it.
type Changed[T any] struct {
	Before T
	After  T
}

// ReplaceOption guards a Replace.
type ReplaceOption func(*guard)

// guard is what holds a Replace back from writing.
type guard struct {
	minKept *float64
	ifSame  *string
}

// MinKept writes nothing, and answers Suspect, when the list would leave
// fewer than fraction of the scope's live rows live.
func MinKept(fraction float64) ReplaceOption {
	return func(g *guard) { g.minKept = &fraction }
}

// IfSame writes one difference and no other, by the Tag of what Diff
// answered: when what the Replace would change is another by now, it fails
// with a conflict and writes nothing.
func IfSame(tag string) ReplaceOption {
	return func(g *guard) { g.ifSame = &tag }
}

func guardOf(options []ReplaceOption) guard {
	var g guard
	for _, option := range options {
		option(&g)
	}
	return g
}

// DeltaOption is what an Upsert writes besides its rows.
type DeltaOption func(*[]any)

// Gone marks the rows of keys gone in the Upsert's write, or deletes them in
// a mirror without a mark. A key is a struct or a map that carries the key's
// columns, a []any of their values in the key's order, or the value of a key
// of one column. One the table does not hold live is ignored, and one among
// the rows is invalid.
//
//	diff, err := prices.Upsert(ctx, page.Changed, sqldb.Gone(page.Deleted))
func Gone[K any](keys []K) DeltaOption {
	return func(gone *[]any) {
		for _, key := range keys {
			*gone = append(*gone, key)
		}
	}
}

// OpenMirror is the table name of db mirroring another system, its rows Ts:
//
//	works := sqldb.OpenMirror[Work](db, "works", sqldb.MirrorOptions{Key: []string{"course_id", "id"}, Gone: "gone_at"})
//	diff, err := works.Replace(ctx, map[string]any{"course_id": 1}, fetched)
func OpenMirror[T any](db *DB, table string, options MirrorOptions) *Mirror[T] {
	return &Mirror[T]{TxMirror[T]{db: db, table: table, options: options}}
}

// In is the mirror inside a transaction of its database: what its calls write
// commits with the transaction or not at all, and they see what it wrote. A
// list of any size is one call there, within the transaction's five seconds,
// and there is no run, which commits on its own.
//
//	err := db.Tx(ctx, func(tx *sqldb.Tx) error {
//		if _, err := prices.In(tx).Replace(ctx, scope, list); err != nil {
//			return err
//		}
//		_, err := tx.Exec(ctx, `update syncs set cursor = ? where shop = ?`, cursor, 1)
//		return err
//	})
func (m *Mirror[T]) In(tx tinystore.InTx) *TxMirror[T] {
	in := m.TxMirror
	if in.tx = m.db.own(tx); in.tx == nil {
		in.refused = core.Mistake(core.ReasonTxOtherFile, "%s: mirror %s: in a transaction of another database or of the store", m.db.describe, m.table)
	}
	return &in
}

// Replace makes the scope, the rows whose columns hold its values, nil for
// the whole table, what rows lists: it adds what the table lacks, writes what
// changed, and deletes, or marks gone, what the list leaves out. A row
// outside the scope is invalid, and so is one whose key holds a null. Values
// compare as the table keeps them: 4 given to a text column is "4", and a
// key's text compares by its unique index's collation. A list, or an answer,
// past one message goes in the parts of a run, as Begin makes one, and
// writes in one commit all the same.
func (m *TxMirror[T]) Replace(ctx context.Context, scope map[string]any, rows []T, options ...ReplaceOption) (Diff[T], error) {
	diff, err := m.replace(ctx, wire.MethodSqlMirror, scope, rows, options)
	if m.tx != nil || !pastOneMessage(err) {
		return diff, err
	}
	// refused before it was written: the same list, in parts over one run
	run := m.begin(scope, options)
	defer func() { _ = run.Close(ctx) }()
	if err := run.Add(ctx, rows); err != nil {
		return Diff[T]{}, err
	}
	return run.Commit(ctx)
}

// Diff is what Replace would change by now, and nothing is written: the same
// answer, its Tag among it. Show it to a person, and give its Tag back to
// Replace with IfSame. The list is one message of 64 MiB at most: past it,
// it fails with a limit, and a narrower scope is the way.
//
//	plan, err := prices.Diff(ctx, scope, list)
//	diff, err := prices.Replace(ctx, scope, list, sqldb.IfSame(plan.Tag)) // a conflict if it is another by now
func (m *TxMirror[T]) Diff(ctx context.Context, scope map[string]any, rows []T, options ...ReplaceOption) (Diff[T], error) {
	return m.replace(ctx, wire.MethodSqlMirrorDiff, scope, rows, options)
}

func (m *TxMirror[T]) replace(ctx context.Context, method uint16, scope map[string]any, rows []T, options []ReplaceOption) (Diff[T], error) {
	columns, values, err := scopeOf(scope)
	if err != nil {
		return Diff[T]{}, err
	}
	g := guardOf(options)
	asked := wire.SqlMirror{Mode: "replace", Scope: &columns, ScopeValues: &values, MinKept: g.minKept, IfSame: g.ifSame}
	return m.run(ctx, method, asked, rows)
}

// Begin begins a Replace of the scope whose list comes in parts: each Add
// gives a part, and Commit makes the scope what every part listed, in one
// write, so that only what no part named is gone. Nothing is sent until the
// first Add or Commit. A run never committed writes nothing: closed, idle
// for five minutes, its connection lost or the store closed; defer
// run.Close(ctx) lets go of one not committed.
//
//	run := works.Begin(map[string]any{"course_id": 1})
//	defer run.Close(ctx)
//	for page := range pages {
//		if err := run.Add(ctx, page); err != nil { … }
//	}
//	diff, err := run.Commit(ctx)
func (m *Mirror[T]) Begin(scope map[string]any, options ...ReplaceOption) *Run[T] {
	return m.begin(scope, options)
}

func (m *TxMirror[T]) begin(scope map[string]any, options []ReplaceOption) *Run[T] {
	r := &Run[T]{db: m.db}
	columns, values, err := scopeOf(scope)
	if err != nil {
		r.refused = err
		return r
	}
	s, err := m.shape()
	if err != nil {
		r.refused = err
		return r
	}
	g := guardOf(options)
	r.begin = wire.SqlBegin{
		Table: s.table, Key: s.key, Gone: s.gone, GoneUnit: s.goneUnit, ChangeOn: s.changeOn,
		Scope: &columns, ScopeValues: &values, MinKept: g.minKept, IfSame: g.ifSame,
	}
	return r
}

// scopeOf is a scope's columns, sorted, and their values in their order.
func scopeOf(scope map[string]any) ([]string, []wire.Cell, error) {
	columns := make([]string, 0, len(scope))
	for column := range scope {
		columns = append(columns, column)
	}
	sort.Strings(columns)
	values := make([]wire.Cell, len(columns))
	for i, column := range columns {
		cell, err := cellOf(scope[column], "the scope's "+column)
		if err != nil {
			return nil, nil, err
		}
		values[i] = cell
	}
	return columns, values, nil
}

// pastOneMessage says whether a call was refused for a request or an answer
// past one message, which wrote nothing.
func pastOneMessage(err error) bool {
	return limitMet(err, limits.RequestBytes.Name) || limitMet(err, limits.AnswerBytes.Name)
}

func limitMet(err error, name string) bool {
	var e *core.Error
	return errors.As(err, &e) && e.Kind == core.Limit && e.Limit == name
}

// Run is a mirror's Replace whose list comes in parts, from Begin. Its parts
// wait on the server, outside the table, until Commit. A run is its
// connection's: every call of it goes on the one it began on, never again on
// another, since another holds none of its parts.
type Run[T any] struct {
	db *DB
	// refused is why the run cannot begin: its scope, or its mirror's options
	refused error
	begin   wire.SqlBegin
	mu      sync.Mutex
	conn    *core.Connection
	handle  uint64
	ended   bool
}

// Add gives a part of the list: rows of the first part's shape, inside the
// scope, each key once in the whole run. A part past one message goes as
// several. A part the server refuses ends the run.
func (r *Run[T]) Add(ctx context.Context, rows []T) error {
	r.mu.Lock()
	defer r.mu.Unlock()
	if err := r.started(ctx); err != nil {
		return err
	}
	return r.send(ctx, rows)
}

// Commit makes the scope what every part listed, in one write, and answers
// what changed.
func (r *Run[T]) Commit(ctx context.Context) (Diff[T], error) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if err := r.started(ctx); err != nil {
		return Diff[T]{}, err
	}
	r.ended = true
	_, items, trailer, err := core.Download(ctx, r.conn, wire.MethodSqlCommit, wire.Encode(&wire.SqlRun{Run: r.handle}))
	if err != nil {
		return Diff[T]{}, err
	}
	diff, err := joinedDiff(append(items, trailer))
	if err != nil {
		return Diff[T]{}, err
	}
	return diffOf[T](diff)
}

// Close lets go of a run not committed, which writes nothing; after Commit,
// or before anything was sent, it sends nothing.
func (r *Run[T]) Close(ctx context.Context) error {
	r.mu.Lock()
	defer r.mu.Unlock()
	begun := r.conn != nil && !r.ended
	r.ended = true
	if !begun || r.conn.Session.Ended() != nil {
		return nil
	}
	_, err := r.conn.Session.Call(ctx, wire.MethodSqlDrop, wire.Encode(&wire.SqlRun{Run: r.handle}))
	// a connection lost let go of the run already
	if lost, _ := core.IsConnectionLost(err); lost {
		return nil
	}
	return err
}

// started begins the run on a connection of its own the first time; a run
// committed or closed is refused.
func (r *Run[T]) started(ctx context.Context) error {
	switch {
	case r.ended:
		return core.Errorf(core.Invalid, "%s: the run is committed or closed: begin another", r.db.describe)
	case r.refused != nil:
		return r.refused
	case r.conn != nil:
		return nil
	}
	c, err := r.db.store.Link.Connection(ctx)
	if err != nil {
		return err
	}
	handle, err := r.db.handle(ctx, c)
	if err != nil {
		return err
	}
	r.begin.Handle = handle
	answer, err := c.Session.Call(ctx, wire.MethodSqlBegin, wire.Encode(&r.begin))
	if err != nil {
		return err
	}
	var begun wire.Handle
	if err := core.Decode(answer, &begun); err != nil {
		return err
	}
	r.conn, r.handle = c, begun.Handle
	return nil
}

// send sends a part, halved until each half fits one message: the session
// refuses one past it before it leaves, so the run has not seen it.
func (r *Run[T]) send(ctx context.Context, rows []T) error {
	listed, err := listOf(rows)
	if err != nil {
		return err
	}
	_, err = r.conn.Session.Call(ctx, wire.MethodSqlAdd, wire.Encode(&wire.SqlAdd{Run: r.handle, Rows: listed}))
	if len(rows) < 2 || !limitMet(err, limits.RequestBytes.Name) {
		return err
	}
	half := (len(rows) + 1) / 2
	if err := r.send(ctx, rows[:half]); err != nil {
		return err
	}
	return r.send(ctx, rows[half:])
}

// joinedDiff is a difference from its parts, each list joined in their order.
func joinedDiff(parts [][]byte) (wire.SqlDiff, error) {
	var out wire.SqlDiff
	for _, body := range parts {
		var part wire.SqlDiff
		if err := core.Decode(body, &part); err != nil {
			return out, err
		}
		if len(out.Columns) == 0 {
			out.Columns = part.Columns
		}
		out.Added = append(out.Added, part.Added...)
		out.Before = append(out.Before, part.Before...)
		out.After = append(out.After, part.After...)
		out.Gone = append(out.Gone, part.Gone...)
		out.Returned = append(out.Returned, part.Returned...)
		out.Tag += part.Tag
		out.Same += part.Same
		out.Suspect = out.Suspect || part.Suspect
	}
	return out, nil
}

// Upsert writes what rows adds and changes, a delta of the source's, and
// marks gone the keys Gone names and no other row, all in one write.
func (m *TxMirror[T]) Upsert(ctx context.Context, rows []T, options ...DeltaOption) (Diff[T], error) {
	var gone []any
	for _, option := range options {
		option(&gone)
	}
	asked := wire.SqlMirror{Mode: "upsert"}
	// a server older than gone keys takes an upsert that has none
	if len(gone) > 0 {
		keys := make([][]wire.Cell, len(gone))
		for i, key := range gone {
			var err error
			if keys[i], err = keyCells(m.options.Key, key); err != nil {
				return Diff[T]{}, core.Errorf(core.Invalid, "gone key %d: %s", i+1, err)
			}
		}
		asked.GoneKeys = &keys
	}
	return m.run(ctx, wire.MethodSqlMirror, asked, rows)
}

// keyCells is a key's values in the order of its columns.
func keyCells(columns []string, key any) ([]wire.Cell, error) {
	_, fields, err := rowFields(key)
	if err != nil {
		values, composite := key.([]any)
		if !composite {
			values = []any{key}
		}
		if len(values) != len(columns) {
			return nil, fmt.Errorf("%d values for the key (%s)", len(values), strings.Join(columns, ", "))
		}
		fields = map[string]any{}
		for i, column := range columns {
			fields[column] = values[i]
		}
	}
	cells := make([]wire.Cell, len(columns))
	for i, column := range columns {
		value, carried := fields[column]
		if !carried {
			return nil, fmt.Errorf("it carries no column %q of the key", column)
		}
		if cells[i], err = fieldOf(value, column); err != nil {
			return nil, err
		}
	}
	return cells, nil
}

func (m *TxMirror[T]) run(ctx context.Context, method uint16, asked wire.SqlMirror, rows []T) (Diff[T], error) {
	if m.refused != nil {
		return Diff[T]{}, m.refused
	}
	listed, err := listOf(rows)
	if err != nil {
		return Diff[T]{}, err
	}
	s, err := m.shape()
	if err != nil {
		return Diff[T]{}, err
	}
	asked.Table, asked.Key, asked.Gone, asked.GoneUnit, asked.ChangeOn = s.table, s.key, s.gone, s.goneUnit, s.changeOn
	asked.Rows = listed
	var parts [][]byte
	if m.tx != nil {
		parts, err = m.tx.mirrored(ctx, method, asked)
	} else {
		parts, err = m.db.mirrored(ctx, method, asked)
	}
	if err != nil {
		return Diff[T]{}, err
	}
	diff, err := joinedDiff(parts)
	if err != nil {
		return Diff[T]{}, err
	}
	return diffOf[T](diff)
}

// mirrored sends a mirror's request in a commit of its own, or as a read, and
// is its answer's parts.
func (db *DB) mirrored(ctx context.Context, method uint16, asked wire.SqlMirror) ([][]byte, error) {
	idempotence := core.Writing
	if method == wire.MethodSqlMirrorDiff {
		idempotence = core.Reading
	}
	var parts [][]byte
	err := db.store.Link.Run(ctx, idempotence, func(c *core.Connection) error {
		handle, err := db.handle(ctx, c)
		if err != nil {
			return err
		}
		asked.Handle = handle
		_, items, trailer, err := core.Download(ctx, c, method, wire.Encode(&asked))
		parts = append(items, trailer)
		return err
	})
	return parts, err
}

// listsInParts numbers the lists that go in parts, each call's its own.
var listsInParts atomic.Uint64

// mirrored sends a mirror's request in the transaction: whole, or, past one
// DATA, its rows and its gone keys in parts that the request then names.
func (tx *Tx) mirrored(ctx context.Context, method uint16, asked wire.SqlMirror) ([][]byte, error) {
	agreed := tx.conn.Session.Agreed()
	// the store may hold back half a stream's credit before it grants it again
	most := int(min(agreed.MaxBody, agreed.StreamCredit)/2) - 64
	if whole := wire.Encode(&asked); len(whole) <= most {
		return tx.nestedParts(ctx, method, whole)
	}
	parts := listsInParts.Add(1)
	rows := func(some [][]wire.Cell) wire.SqlMirrorPart {
		return wire.SqlMirrorPart{Parts: parts, Rows: wire.SqlRows{Columns: asked.Rows.Columns, Rows: some}}
	}
	if err := tx.sendInParts(ctx, asked.Rows.Rows, most, rows); err != nil {
		return nil, err
	}
	if asked.GoneKeys != nil {
		keys := func(some [][]wire.Cell) wire.SqlMirrorPart {
			return wire.SqlMirrorPart{Parts: parts, GoneKeys: some}
		}
		if err := tx.sendInParts(ctx, *asked.GoneKeys, most, keys); err != nil {
			return nil, err
		}
	}
	asked.Rows, asked.GoneKeys, asked.Parts = wire.SqlRows{}, nil, &parts
	return tx.nestedParts(ctx, method, wire.Encode(&asked))
}

// sendInParts sends rows in as few calls of most bytes as halving them finds.
func (tx *Tx) sendInParts(ctx context.Context, rows [][]wire.Cell, most int, part func([][]wire.Cell) wire.SqlMirrorPart) error {
	if len(rows) == 0 {
		return nil
	}
	message := part(rows)
	body := wire.Encode(&message)
	if len(body) <= most {
		_, err := tx.nested(ctx, wire.MethodSqlMirrorPart, body)
		return err
	}
	if len(rows) == 1 {
		message := fmt.Sprintf("a row of %d bytes, past the %d a part of a list takes inside a transaction", len(body), most)
		what := map[string]string{
			"limit": limits.RequestBytes.Name, "wanted": strconv.Itoa(len(body)), "bound": strconv.Itoa(most),
		}
		return core.Failed(string(core.Limit), message, what)
	}
	half := (len(rows) + 1) / 2
	if err := tx.sendInParts(ctx, rows[:half], most, part); err != nil {
		return err
	}
	return tx.sendInParts(ctx, rows[half:], most, part)
}

// shape is the mirror as every call names it: its table, key, mark and
// compared columns.
type shape struct {
	table          string
	key            []string
	gone, goneUnit *string
	changeOn       *[]string
}

func (m *TxMirror[T]) shape() (shape, error) {
	unit, err := unitOf([]Unit{m.options.GoneUnit}, "a mirror's gone option")
	if err != nil {
		return shape{}, core.Errorf(core.Invalid, "%s: mirror %s: %s", m.db.describe, m.table, err)
	}
	s := shape{table: m.table, key: m.options.Key}
	if m.options.Gone != "" {
		gone := m.options.Gone
		s.gone = &gone
	}
	// milliseconds go unnamed, which a server older than the unit reads too
	if unit == Seconds {
		seconds := string(Seconds)
		s.goneUnit = &seconds
	}
	if m.options.ChangeOn != nil {
		s.changeOn = &m.options.ChangeOn
	}
	return s, nil
}

// listOf is rows as cells, the first row's columns once: rows of another
// shape are invalid.
func listOf[T any](rows []T) (wire.SqlRows, error) {
	var listed wire.SqlRows
	for i, row := range rows {
		names, fields, err := rowFields(row)
		if err != nil {
			return listed, err
		}
		if i == 0 {
			listed.Columns = names
		} else if fmt.Sprint(names) != fmt.Sprint(listed.Columns) {
			return listed, core.Errorf(core.Invalid, "row %d: not the first row's columns: give rows of one shape", i+1)
		}
		cells := make([]wire.Cell, len(names))
		for at, name := range names {
			if cells[at], err = fieldOf(fields[name], name); err != nil {
				return listed, err
			}
		}
		listed.Rows = append(listed.Rows, cells)
	}
	return listed, nil
}

// diffOf is a mirror's answer, each row read into T.
func diffOf[T any](diff wire.SqlDiff) (Diff[T], error) {
	read := func(rows [][]wire.Cell) ([]T, error) {
		out := make([]T, len(rows))
		for i, row := range rows {
			var err error
			if out[i], err = readRow[T](diff.Columns, row); err != nil {
				return nil, err
			}
		}
		return out, nil
	}
	out := Diff[T]{Same: int(diff.Same), Suspect: diff.Suspect, Tag: diff.Tag}
	added, err := read(diff.Added)
	if err != nil {
		return out, err
	}
	returned, err := read(diff.Returned)
	if err != nil {
		return out, err
	}
	// the last of the added came back, each as it was before
	fresh := len(added) - len(returned)
	for i, after := range added {
		row := Added[T]{After: after}
		if i >= fresh {
			row.Before = &returned[i-fresh]
		}
		out.Added = append(out.Added, row)
	}
	if out.Gone, err = read(diff.Gone); err != nil {
		return out, err
	}
	before, err := read(diff.Before)
	if err != nil {
		return out, err
	}
	after, err := read(diff.After)
	if err != nil {
		return out, err
	}
	for i := range before {
		out.Changed = append(out.Changed, Changed[T]{Before: before[i], After: after[i]})
	}
	return out, nil
}
