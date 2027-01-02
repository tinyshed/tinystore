package sqldb

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"iter"
	"math"
	"reflect"
	"regexp"
	"slices"
	"sort"
	"strconv"
	"strings"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// A table's queries, built from pieces into the SQL a person would write: the
// builder adds the ands, the parentheses, the placeholders and the quotes
// around names, and nothing else. It runs in this process; the store sees
// the text and the values, as it would a statement written by hand.

// Direction is an order's direction.
type Direction string

// The directions an order takes.
const (
	Asc  Direction = "asc"
	Desc Direction = "desc"
)

// Order is an order a request chooses by name: sqldb.Order{"created_at", sqldb.Desc}.
type Order struct {
	Column    string
	Direction Direction
}

// Set is the columns an update sets: values, or pieces of SQL.
type Set map[string]any

type kept struct {
	piece Piece
	bare  bool
}

type ordered struct {
	piece     Piece
	direction Direction
	column    string
}

type included struct {
	name    string
	parts   parts
	columns []string
}

type parts struct {
	table, alias string
	selected     *Piece
	joins        []join
	conditions   []kept
	groups       []string
	having       []kept
	order        []ordered
	limit        *int64
	offset       *int64
	includes     []included
	// deleted is the column that marks a deleted row, unit the unit of its
	// mark, and sees which rows the query shows.
	deleted string
	unit    Unit
	sees    sees
	// history is what the table's edits keep of the rows they change.
	history *wire.SqlHistory
	// rule shows the rows somebody may see, of a table with a rule asked for them.
	rule *kept
	err  error
}

// sees is which rows a table with a deleted column shows: the live ones,
// unless a handle asks for the marked ones too, or alone.
type sees int

const (
	seesLive sees = iota
	seesAll
	seesDeleted
)

func (p parts) with(change func(*parts)) parts {
	next := p
	next.joins = append([]join{}, p.joins...)
	next.conditions = append([]kept{}, p.conditions...)
	next.groups = append([]string{}, p.groups...)
	next.having = append([]kept{}, p.having...)
	next.order = append([]ordered{}, p.order...)
	next.includes = append([]included{}, p.includes...)
	change(&next)
	return next
}

func (p *parts) fail(err error) {
	if p.err == nil && err != nil {
		p.err = err
	}
}

// Query is a query on a table: a value, each call giving a new one, so that
// the first stays as it was. All, One, Count, Each and List read; Update and
// Delete write.
type Query[T any] struct {
	runner  Runner
	parts   parts
	version string
}

// queried is any query, whatever its rows' type: what Select and Include take.
type queried interface {
	queryParts() parts
	queryRunner() Runner
}

func (q *Query[T]) queryParts() parts   { return q.parts }
func (q *Query[T]) queryRunner() Runner { return q.runner }
func (q *Query[T]) with(change func(*parts)) *Query[T] {
	return &Query[T]{q.runner, q.parts.with(change), q.version}
}

// Table is a table: its queries, and its rows' inserts and upserts. Its rows
// are T, a struct whose fields are the table's columns.
type Table[T any] struct {
	*Query[T]
	name string
}

var tableRef = regexp.MustCompile(`(?i)^\s*([A-Za-z_][\w$]*(?:\.[A-Za-z_][\w$]*)?)(?:\s+(?:as\s+)?([A-Za-z_][\w$]*))?\s*$`)

// TableOption is how a table opens: Deleted, Version, History.
type TableOption interface{ table(*tableOptions) }

type tableOptions struct {
	deleted, version string
	units            []Unit
	history          *History
}

// Unit is what a mark's number counts since 1970: Seconds, as SQLite's
// unixepoch() gives them, or Millis.
type Unit string

// The units a mark keeps the store's time in.
const (
	Millis  Unit = "ms"
	Seconds Unit = "s"
)

type deletedOption struct {
	column string
	units  []Unit
}

// Deleted marks a row deleted rather than deleting it: column, a nullable
// integer, holds when, by the store's clock, in milliseconds, or in seconds
// with sqldb.Deleted("deleted_at", sqldb.Seconds). Every query and write of
// the table passes the marked rows by, unless WithDeleted or DeletedOnly
// asks for them, and Delete marks rather than deletes.
func Deleted(column string, unit ...Unit) TableOption { return deletedOption{column, unit} }

func (d deletedOption) table(o *tableOptions) { o.deleted, o.units = d.column, d.units }

type versionOption string

// Version counts a row's versions in column, an integer, not null, default
// 0: every update of the table raises it by one, and an edit with IfVersion
// writes only rows at the version it names.
func Version(column string) TableOption { return versionOption(column) }

func (v versionOption) table(o *tableOptions) { o.version = string(v) }

// History keeps each row of a versioned table as it was before an edit of the
// table changed it, in a table of the program's own beside it, which the
// table's History reads:
//
//	sqldb.History{Table: "tasks_history", Keep: 50, Merge: 10 * time.Minute, By: "updated_by"}
//
// An Update, a Delete that marks, a Restore and an upsert's update keep the
// rows they change in the same write, both or neither, and a row deleted for
// good takes its history with it. Once the table is opened so, SQL by hand, a
// batch, a mirror and a trigger of this store keep the rows they change too: a
// write that leaves the version as it was has it raised, and one that does not
// set By leaves it null where it may be.
type History struct {
	// Table is the table a migration made for them: every column of the
	// table it is the history of, changed_at, an integer, and the primary key
	// of that table with its version column last.
	Table string
	// Keep is the past versions kept of a row, the newest ones; every one
	// when 0.
	Keep int
	// Merge has edits this soon after a row's newest past version add none
	// of their own, so that a person who saves every few seconds leaves one
	// version and not fifty: with By, only while the same one edits.
	Merge time.Duration
	// By is the table's column that names who made a version: an Update and
	// an upsert must set it, since one that forgot would pass for the one
	// before.
	By string
}

func (h History) table(o *tableOptions) { o.history = &h }

// keeping is what the edits of table keep, or why they cannot: the names
// leave as they are, unquoted.
func (h *History) keeping(table, version string, unit Unit) (*wire.SqlHistory, error) {
	switch {
	case h == nil:
		return nil, nil
	case h.Table == "":
		return nil, errors.New(`a history names its table: sqldb.History{Table: "tasks_history"}`)
	case h.Keep < 0:
		return nil, fmt.Errorf("a history keeps 1 version at least, not %d", h.Keep)
	case h.Merge < 0:
		return nil, fmt.Errorf("a history's merge of %s, before nothing", h.Merge)
	case version == "":
		return nil, errors.New("a history keeps a row's versions: open the table with a version column")
	}
	counted := string(unit)
	keeping := &wire.SqlHistory{Table: table, History: h.Table, Version: version, Unit: &counted}
	if h.Keep > 0 {
		keep := uint64(h.Keep)
		keeping.Keep = &keep
	}
	if h.Merge > 0 {
		merge := uint64(h.Merge.Milliseconds())
		keeping.Merge = &merge
	}
	if h.By != "" {
		keeping.By = &h.By
	}
	return keeping, nil
}

// Past is a past version of a row: the row as it was, its version with it,
// and when an edit replaced it.
type Past[T any] struct {
	Row T
	At  time.Time
}

// OpenTable is a table of a database, or of a transaction of it, "orders" or
// "orders as o", typed where it opens. It costs nothing until its first call.
//
//	tasks := sqldb.OpenTable[Task](db, "tasks", sqldb.Deleted("deleted_at"), sqldb.Version("version"))
func OpenTable[T any](r Runner, name string, opts ...TableOption) *Table[T] {
	var o tableOptions
	for _, opt := range opts {
		opt.table(&o)
	}
	matched := tableRef.FindStringSubmatch(name)
	p := parts{deleted: o.deleted}
	if matched == nil {
		p.err = core.Errorf(core.Invalid, "the table %q: a table is its name, and an alias after as", name)
	} else {
		p.table, p.alias = matched[1], matched[2]
	}
	unit, err := unitOf(o.units, "a table's deleted option")
	if err != nil {
		p.fail(core.Errorf(core.Invalid, "%s: table %s: %s", r.describeIt(), p.table, err))
	}
	p.unit = unit
	if p.history, err = o.history.keeping(p.table, o.version, unit); err != nil {
		p.fail(core.Errorf(core.Invalid, "%s: table %s: %s", r.describeIt(), p.table, err))
	}
	for _, column := range []string{o.deleted, o.version} {
		if _, err := identOf(column); column != "" && err != nil {
			p.fail(err)
		}
	}
	if p.err == nil && o.version != "" {
		r.track(wire.SqlTracked{Table: p.table, Version: o.version, History: p.history})
	}
	return &Table[T]{&Query[T]{r, p, o.version}, p.table}
}

// unitOf is the one unit a mark's option gives, Millis when it gives none:
// two, or one other than Millis and Seconds, is invalid.
func unitOf(units []Unit, option string) (Unit, error) {
	switch {
	case len(units) > 1:
		return "", fmt.Errorf("%s: one unit, not %d", option, len(units))
	case len(units) == 0 || units[0] == "":
		return Millis, nil
	case units[0] != Millis && units[0] != Seconds:
		return "", fmt.Errorf("%s: a unit %q: a mark's time is s or ms", option, string(units[0]))
	}
	return units[0], nil
}

// Name is the table's name.
func (t *Table[T]) Name() string { return t.name }

// Where adds conditions with and: equal values, sqldb.Eq{"status": "paid"},
// nil as is null and a slice as in (...); or a piece of SQL from sqldb.SQL.
func (q *Query[T]) Where(conditions ...Condition) *Query[T] {
	return q.with(func(p *parts) {
		for _, c := range conditions {
			p.conditions = append(p.conditions, keptOf(c)...)
		}
	})
}

func keptOf(c Condition) []kept {
	switch v := c.(type) {
	case Eq:
		names := make([]string, 0, len(v))
		for name := range v {
			names = append(names, name)
		}
		sort.Strings(names)
		out := make([]kept, len(names))
		for i, name := range names {
			out[i] = kept{equal(name, v[name]), true}
		}
		return out
	}
	return []kept{oneOf(c)}
}

// oneOf is a condition as one piece an and joins.
func oneOf(c Condition) kept {
	piece := checked(c.condition())
	return kept{piece, piece.bare || grouped(piece.text)}
}

// Select is a query's columns, as SQL text, and the type of the row they make.
func Select[R any](q queried, columns string) *Query[R] {
	selected := checked(Piece{text: columns})
	p := q.queryParts().with(func(p *parts) {
		p.fail(selected.err)
		p.selected = &selected
	})
	return &Query[R]{runner: q.queryRunner(), parts: p}
}

// Include gives each row the rows of another query as a list under name, from
// the same statement: a field of that name holds them. The query names the
// row it belongs to in its where, by this table's alias, names its columns
// with Select, and has a limit, which counts for each row. Every value comes
// back as it is kept.
func (q *Query[T]) Include(name string, query queried) *Query[T] {
	describe := fmt.Sprintf("the included %q", name)
	child := query.queryParts()
	return q.with(func(p *parts) {
		switch {
		case child.selected == nil:
			p.fail(core.Errorf(core.Invalid, "%s: it names its columns with Select", describe))
		case child.limit == nil:
			p.fail(core.Errorf(core.Invalid, "%s: it needs a limit, which counts for each row", describe))
		case len(child.includes) > 0:
			p.fail(core.Errorf(core.Invalid, "%s: an included query includes nothing itself", describe))
		}
		for _, each := range p.includes {
			if each.name == name {
				p.fail(core.Errorf(core.Invalid, "%s: an included list has a name of its own", describe))
			}
		}
		if child.selected == nil {
			return
		}
		columns, err := namesOf(child.selected.text, describe)
		p.fail(err)
		p.fail(child.err)
		p.includes = append(p.includes, included{name, child, columns})
	})
}

// Join joins a table on a condition as SQL text or a piece of SQL: by its
// name, "users as u", which reads every row of it, or by its handle,
// pages.For(viewer), which reads the rows the handle shows. A table with a
// rule of who sees its rows is joined by its handle, and is Invalid by its
// name.
func (q *Query[T]) Join(table any, on any) *Query[T] { return q.joined("join", table, on) }

// LeftJoin joins a table whose columns may be NULL where no row of it meets the condition.
func (q *Query[T]) LeftJoin(table any, on any) *Query[T] { return q.joined("left join", table, on) }

func (q *Query[T]) joined(kind string, table any, on any) *Query[T] {
	var condition Piece
	switch v := on.(type) {
	case string:
		condition = Piece{text: v}
	case Piece:
		condition = v
	default:
		condition = Piece{err: core.Errorf(core.Invalid, "a join's condition is SQL text or a piece of SQL, not %T", on)}
	}
	condition = checked(condition)
	return q.with(func(p *parts) {
		joined := joinedTable(q.runner, table)
		p.fail(joined.err)
		p.fail(condition.err)
		p.joins = append(p.joins, join{kind, joined, condition})
	})
}

// GroupBy groups the rows by columns, quoted as names.
func (q *Query[T]) GroupBy(columns ...string) *Query[T] {
	return q.with(func(p *parts) {
		for _, column := range columns {
			quoted, err := identOf(column)
			p.fail(err)
			p.groups = append(p.groups, quoted)
		}
	})
}

// Having is a condition on the groups, as Where takes one.
func (q *Query[T]) Having(conditions ...Condition) *Query[T] {
	return q.with(func(p *parts) {
		for _, c := range conditions {
			p.having = append(p.having, keptOf(c)...)
		}
	})
}

// OrderBy orders the rows by a column, quoted as a name, or by a piece of
// SQL: OrderBy(sqldb.SQL("lower(title)"), sqldb.Asc).
func (q *Query[T]) OrderBy(column any, direction Direction) *Query[T] {
	return q.with(func(p *parts) {
		if direction != Asc && direction != Desc {
			p.fail(core.Errorf(core.Invalid, "an order is asc or desc, not %q", direction))
		}
		switch v := column.(type) {
		case string:
			quoted, err := identOf(v)
			p.fail(err)
			p.order = append(p.order, ordered{Piece{text: quoted}, direction, v})
		case Piece:
			v = checked(v)
			p.fail(v.err)
			p.order = append(p.order, ordered{v, direction, ""})
		default:
			p.fail(core.Errorf(core.Invalid, "an order is by a column's name or a piece of SQL, not %T", column))
		}
	})
}

// Limit is how many rows the query reads at most.
func (q *Query[T]) Limit(rows int) *Query[T] {
	return q.with(func(p *parts) {
		if rows < 0 {
			p.fail(core.Errorf(core.Invalid, "a limit of %d: a whole number", rows))
		}
		n := int64(rows)
		p.limit = &n
	})
}

// Offset is how many rows the query skips.
func (q *Query[T]) Offset(rows int) *Query[T] {
	return q.with(func(p *parts) {
		if rows < 0 {
			p.fail(core.Errorf(core.Invalid, "an offset of %d: a whole number", rows))
		}
		n := int64(rows)
		p.offset = &n
	})
}

// SQL is the text and the values the query sends, to read or to log.
func (q *Query[T]) SQL() (string, []any, error) {
	rendered := render(q.parts)
	return rendered.text, rendered.values, rendered.err
}

// embedded is the query inside another piece of SQL: a subquery, in parentheses.
func (q *Query[T]) embedded() Piece {
	rendered := render(q.parts)
	return Piece{text: "(" + rendered.text + ")", values: rendered.values, err: rendered.err}
}

// All is every row the query reads.
func (q *Query[T]) All(ctx context.Context) ([]T, error) {
	got, err := q.runner.rows(ctx, render(q.parts), "all")
	if err != nil {
		return nil, err
	}
	return q.read(got)
}

// One is the one row the query reads, and whether it read one; two are Invalid.
func (q *Query[T]) One(ctx context.Context) (T, bool, error) {
	var zero T
	got, err := q.runner.rows(ctx, render(q.parts), "one")
	if err != nil {
		return zero, false, err
	}
	rows, err := q.read(got)
	if err != nil || len(rows) == 0 {
		return zero, false, err
	}
	return rows[0], true, nil
}

// Count counts every row the conditions match, without the order and the limit.
func (q *Query[T]) Count(ctx context.Context) (int64, error) {
	counted := q.parts.with(func(p *parts) {
		p.selected = &Piece{text: "count(*)"}
		p.order, p.limit, p.offset, p.includes = nil, nil, nil, nil
	})
	statement := render(counted)
	if len(counted.groups) > 0 {
		inner := render(counted.with(func(p *parts) { p.selected = &Piece{text: "1"} }))
		statement = Piece{text: "select count(*) from (" + inner.text + ")", values: inner.values, err: inner.err}
	}
	got, err := q.runner.rows(ctx, statement, "scalar")
	if err != nil || len(got.rows) == 0 || len(got.rows[0]) == 0 {
		return 0, err
	}
	n, _ := got.rows[0][0].(int64)
	return n, nil
}

// Each is the rows one at a time, as their parts arrive: for more than fits
// in memory. The server reads them from one snapshot of five seconds at most;
// ordered by columns by their names, a unique one last, as List is, it reads
// on past that after the last row it sent, and any other walk fails Limit
// there. Inside a transaction it reads the rows All does.
func (q *Query[T]) Each(ctx context.Context) iter.Seq2[T, error] {
	return func(yield func(T, error) bool) {
		var zero T
		var columns []string
		for values, err := range q.runner.each(ctx, render(q.parts), walkOrder(q.parts.order)) {
			if err != nil {
				yield(zero, err)
				return
			}
			if len(values) > 0 {
				if _, mark := values[0].(columnsMark); mark {
					columns = make([]string, len(values)-1)
					for i, v := range values[1:] {
						columns[i] = v.(string)
					}
					continue
				}
			}
			rows, err := q.read(answered{columns, [][]any{values}})
			var row T
			if len(rows) > 0 {
				row = rows[0]
			}
			if !yield(row, err) || err != nil {
				return
			}
		}
	}
}

// ListOption is how a page of rows reads.
type ListOption interface{ list(*listOptions) }

type listOptions struct {
	limit int64
	after string
}

type limitOption int

// Limit is how many rows a page holds: 100 unless given.
func Limit(n int) ListOption { return limitOption(n) }

func (l limitOption) list(o *listOptions) { o.limit = int64(l) }

type afterOption string

// After reads the page after the one whose Next it is.
func After(next string) ListOption { return afterOption(next) }

func (a afterOption) list(o *listOptions) { o.after = string(a) }

// List is a page after the last row of the one before, by the query's order.
// An order that ends in a unique column, created_at then id, never repeats or
// hides a row whatever is written between two pages; an order whose last
// column rows share still gives every row once, as long as none of those rows
// is written between the pages. Next reads the next page, and only of this
// query; it is "" when no row follows the page.
func (q *Query[T]) List(ctx context.Context, opts ...ListOption) (tinystore.Page[T], error) {
	o := listOptions{limit: 100}
	for _, opt := range opts {
		opt.list(&o)
	}
	order := q.parts.order
	for _, each := range order {
		if each.column == "" {
			return tinystore.Page[T]{}, core.Errorf(core.Invalid, "a page is read by the query's order, of columns by their names: OrderBy first")
		}
	}
	if len(order) == 0 {
		return tinystore.Page[T]{}, core.Errorf(core.Invalid, "a page is read by the query's order, of columns by their names: OrderBy first")
	}
	// A page reads its limit's rows after its cursor: the query's own Limit or
	// Offset would be dropped, and Limit(100) page through every row.
	if q.parts.limit != nil || q.parts.offset != nil {
		return tinystore.Page[T]{}, core.Errorf(core.Invalid, "List after a limit or an offset: List pages the rows itself and takes its own limit")
	}
	if o.limit < 0 {
		return tinystore.Page[T]{}, core.Errorf(core.Invalid, "a page limit of %d: a whole number", o.limit)
	}
	digest := digestOf(render(q.parts.withoutRules()))
	// One row more than the page's: whether it shares the last row's order
	// says where the next page starts.
	limit := o.limit
	if limit > 0 {
		limit++
	}
	paged := q.parts.with(func(p *parts) { p.limit = &limit })
	var after *cursor
	if o.after != "" {
		read, err := cursorOf(o.after, digest)
		if err != nil {
			return tinystore.Page[T]{}, err
		}
		after = &read
		keyset := keysetOf(order, read.values, read.given > 0)
		paged = paged.with(func(p *parts) { p.conditions = append(p.conditions, kept{keyset, true}) })
		if read.given > 0 {
			offset := read.given
			paged = paged.with(func(p *parts) { p.offset = &offset })
		}
	}
	got, err := q.runner.rows(ctx, render(paged), "all")
	if err != nil {
		return tinystore.Page[T]{}, err
	}
	next, err := nextOf(got, order, o.limit, after)
	if err != nil {
		return tinystore.Page[T]{}, err
	}
	if int64(len(got.rows)) > o.limit {
		got.rows = got.rows[:o.limit]
	}
	rows, err := q.read(got)
	if err != nil {
		return tinystore.Page[T]{}, err
	}
	if next == nil {
		return tinystore.Page[T]{Items: rows}, nil
	}
	return tinystore.Page[T]{Items: rows, Next: cursorText(*next, digest)}, nil
}

// cursor is where a page ends: its last row's order values. When the row
// after it shares them, an order that ends in no unique column, given counts
// the rows of those values the pages gave so far, and the next page reads
// from the first of them and skips as many; otherwise it is 0, and the next
// page reads the rows past those values.
//
//	order by views, pages of 2      views  1 1 | 1 2 | 2 3
//	the first page's cursor         values [1], given 2: a third row of 1 follows
//	the second page's cursor        values [2], given 1: a second row of 2 follows
type cursor struct {
	values []any
	given  int64
}

// nextOf is the cursor of the page after the first limit of rows, which hold
// one row more when one follows the page: nil when none does.
func nextOf(got answered, order []ordered, limit int64, after *cursor) (*cursor, error) {
	if len(got.rows) == 0 {
		return nil, nil
	}
	places := make([]int, len(order))
	for i, each := range order {
		name := each.column[strings.LastIndex(each.column, ".")+1:]
		places[i] = slices.Index(got.columns, name)
		if places[i] < 0 {
			return nil, core.Errorf(core.Invalid, "the page is ordered by %s, which its rows lack: select it", each.column)
		}
	}
	if limit == 0 || int64(len(got.rows)) <= limit {
		return nil, nil
	}
	valuesOf := func(row []any) []any {
		values := make([]any, len(places))
		for i, at := range places {
			values[i] = row[at]
		}
		return values
	}
	last := valuesOf(got.rows[limit-1])
	if !sameValues(valuesOf(got.rows[limit]), last) {
		return &cursor{values: last}, nil
	}
	run := int64(1)
	for run < limit && sameValues(valuesOf(got.rows[limit-1-run]), last) {
		run++
	}
	given := run
	// A page that begins and ends among the rows its cursor's values name adds to what was given of them.
	if after != nil && after.given > 0 && run == limit && sameValues(after.values, last) {
		given += after.given
	}
	return &cursor{values: last, given: given}, nil
}

func sameValues(a, b []any) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if !sameValue(a[i], b[i]) {
			return false
		}
	}
	return true
}

// sameValue is whether SQLite orders two values as one: bytes by their
// content, and an integer and the real that is exactly it, as `1 is 1.0`.
func sameValue(a, b any) bool {
	x, xBytes := a.([]byte)
	y, yBytes := b.([]byte)
	if xBytes || yBytes {
		return xBytes && yBytes && bytes.Equal(x, y)
	}
	return wholeOf(a) == wholeOf(b)
}

// wholeOf is a number as an int64 when it is one exactly, a real as itself
// otherwise, and any other value as it is.
func wholeOf(v any) any {
	value := reflect.ValueOf(v)
	switch value.Kind() {
	case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
		return value.Int()
	case reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64:
		return int64(value.Uint())
	case reflect.Float32, reflect.Float64:
		number := value.Float()
		// past int64's range a conversion is the platform's choice: no integer is that real
		if number >= -(1<<63) && number < 1<<63 && float64(int64(number)) == number {
			return int64(number)
		}
		return number
	}
	return v
}

// EditOption is how an Update or a Delete writes: IfVersion.
type EditOption interface{ edit(*editOptions) }

type editOptions struct{ ifVersion *int64 }

type ifVersionOption int64

// IfVersion writes only if every row the conditions match is at version, all
// of them, and otherwise nothing, failing with tinystore.ErrConflict and the
// version a row is at. No row at all is no conflict: the edit changes none.
func IfVersion(version int64) EditOption { return ifVersionOption(version) }

func (e ifVersionOption) edit(o *editOptions) {
	version := int64(e)
	o.ifVersion = &version
}

func editOf(opts []EditOption) editOptions {
	var o editOptions
	for _, opt := range opts {
		opt.edit(&o)
	}
	return o
}

// Update sets columns of the rows the conditions match, and says how many
// changed. A versioned table's version goes up by one, and with IfVersion
// the update writes only rows at that version.
func (q *Query[T]) Update(ctx context.Context, set Set, opts ...EditOption) (Result, error) {
	if err := q.refuseEveryRow("an update"); err != nil {
		return Result{}, err
	}
	if len(set) == 0 {
		return Result{}, core.Errorf(core.Invalid, "an update sets at least one column")
	}
	names := make([]string, 0, len(set))
	for name := range set {
		names = append(names, name)
	}
	sort.Strings(names)
	var texts []string
	var values []any
	for _, name := range names {
		if name == q.version {
			return Result{}, q.refusal("the version column is the handle's to raise: set the others")
		}
		column, err := identOf(name)
		if err != nil {
			return Result{}, err
		}
		if piece, ok := set[name].(Piece); ok {
			piece = checked(piece)
			if piece.err != nil {
				return Result{}, piece.err
			}
			texts = append(texts, column+" = "+piece.text)
			values = append(values, piece.values...)
			continue
		}
		cell, err := fieldOf(set[name], name)
		if err != nil {
			return Result{}, err
		}
		texts = append(texts, column+" = ?")
		values = append(values, cell)
	}
	if err := q.namesItsAuthor("an update", names); err != nil {
		return Result{}, err
	}
	return q.edit(ctx, assigned{texts: texts, values: values, merges: true}, q.parts.sees, editOf(opts).ifVersion)
}

// Delete deletes the rows the conditions match, and says how many it
// deleted. On a table with a deleted column it marks the live ones instead,
// with the store's time in the mark's unit, and raises a versioned table's
// version; IfVersion is Update's.
func (q *Query[T]) Delete(ctx context.Context, opts ...EditOption) (Result, error) {
	if err := q.refuseEveryRow("a delete"); err != nil {
		return Result{}, err
	}
	ifVersion := editOf(opts).ifVersion
	if q.parts.deleted == "" {
		if ifVersion != nil {
			return Result{}, q.refusal("IfVersion on a delete is a mark's: open the table with a deleted column")
		}
		return q.deleteForGood(ctx)
	}
	mark := assigned{texts: []string{mustIdent(q.parts.deleted) + " = ?"}, now: q.parts.unit}
	return q.edit(ctx, mark, seesLive, ifVersion)
}

// WithDeleted is the query of every row, those the deleted column marks among them.
func (q *Query[T]) WithDeleted() *Query[T] { return q.seeing(seesAll) }

// DeletedOnly is the query of the rows the deleted column marks, and of no other.
func (q *Query[T]) DeletedOnly() *Query[T] { return q.seeing(seesDeleted) }

func (q *Query[T]) seeing(s sees) *Query[T] {
	return q.with(func(p *parts) {
		if p.deleted == "" {
			p.fail(q.refusal("only a table with a deleted column has marked rows to show"))
		}
		p.sees = s
	})
}

// Restore clears the mark of the marked rows the conditions match, whichever
// rows the query shows, and says how many came back; a versioned table's
// version goes up by one.
func (q *Query[T]) Restore(ctx context.Context) (Result, error) {
	if err := q.refuseEveryRow("a restore"); err != nil {
		return Result{}, err
	}
	if q.parts.deleted == "" {
		return Result{}, q.refusal("a restore clears a mark: open the table with a deleted column")
	}
	return q.edit(ctx, assigned{texts: []string{mustIdent(q.parts.deleted) + " = null"}}, seesDeleted, nil)
}

// Purge deletes for good the rows the conditions match of those the query
// shows: the marked ones of DeletedOnly, or every one of WithDeleted. A
// query that shows the live rows alone refuses it, so that nothing live is
// purged by a query that forgot to ask.
func (q *Query[T]) Purge(ctx context.Context) (Result, error) {
	if err := q.refuseEveryRow("a purge"); err != nil {
		return Result{}, err
	}
	if q.parts.sees == seesLive {
		return Result{}, q.refusal("a purge deletes for good, and only what DeletedOnly or WithDeleted shows: ask one first")
	}
	return q.deleteForGood(ctx)
}

// deleteForGood deletes the rows the conditions match, of those the query
// shows, from the file, their history with them.
func (q *Query[T]) deleteForGood(ctx context.Context) (Result, error) {
	where := conditionsText(q.parts.keptTo(q.parts.sees))
	statement := Piece{text: "delete from " + mustIdent(q.parts.table) + " where " + where.text, values: where.values, err: where.err}
	return q.runner.exec(ctx, q.keeping(statement, false))
}

// keeping is statement, a write of the table's, keeping the rows it changes
// when the table has a history; merges is false for a delete and a restore,
// which name no one.
func (q *Query[T]) keeping(statement Piece, merges bool) Piece {
	if q.parts.history == nil {
		return statement
	}
	keeping := *q.parts.history
	if !merges {
		keeping.Merge = nil
	}
	statement.history = &keeping
	return statement
}

// namesItsAuthor refuses a write that leaves unsaid who makes it, on a table
// whose history says who made each version.
func (q *Query[T]) namesItsAuthor(what string, sets []string) error {
	history := q.parts.history
	if history == nil || history.By == nil || slices.Contains(sets, *history.By) {
		return nil
	}
	return q.refusal(fmt.Sprintf("%s sets %s, who makes it: the history tells versions by it", what, *history.By))
}

// edit is an update of the rows s shows of those the conditions match, which
// Update, a marking Delete and Restore are. A versioned table's version goes
// up by one. With ifVersion, one statement writes every row the conditions
// match or none, guarded by a read of a row at another version, and after
// one that wrote none, the same read in the same transaction tells a
// conflict from no row at all.
func (q *Query[T]) edit(ctx context.Context, set assigned, s sees, ifVersion *int64) (Result, error) {
	sets, values := set.texts, set.values
	version := ""
	if q.version != "" {
		version = mustIdent(q.version)
		sets = append(sets, version+" = "+version+" + 1")
	}
	table := mustIdent(q.parts.table)
	named := q.parts.keptTo(s)
	updating := func(conditions []kept) Piece {
		where := conditionsText(conditions)
		text := "update " + table + " set " + strings.Join(sets, ", ") + " where " + where.text
		return q.keeping(Piece{text: text, values: append(values, where.values...), now: set.now, err: where.err}, set.merges)
	}
	if ifVersion == nil {
		return q.runner.exec(ctx, updating(named))
	}
	if version == "" {
		return Result{}, q.refusal("IfVersion is a versioned table's: open the table with a version column")
	}
	at := func(test string) kept {
		return kept{Piece{text: version + " " + test + " ?", values: []any{*ifVersion}}, true}
	}
	other := conditionsText(append(append([]kept{}, named...), at("is not")))
	guard := kept{Piece{text: "not exists (select 1 from " + table + " where " + other.text + ")", values: other.values}, true}
	statement := updating(append(append([]kept{}, named...), at("="), guard))
	if statement.err != nil {
		return Result{}, statement.err
	}
	why := Piece{text: "select " + version + " from " + table + " where " + other.text + " limit 1", values: other.values}
	edit := func(on Runner) (Result, error) {
		done, err := on.exec(ctx, statement)
		if err != nil || done.Changes > 0 {
			return done, err
		}
		found, err := on.rows(ctx, why, "one")
		if err != nil || len(found.rows) == 0 {
			return done, err
		}
		return done, core.Errorf(core.Conflict, "%s: table %s: the row is at version %v, not %d", q.runner.describeIt(), q.parts.table, found.rows[0][0], *ifVersion)
	}
	db, ok := q.runner.(*DB)
	if !ok {
		return edit(q.runner)
	}
	var done Result
	err := db.Tx(ctx, func(tx *Tx) error {
		var err error
		done, err = edit(tx)
		return err
	})
	return done, err
}

// assigned is what an edit sets: its columns' assignments and their values,
// and with now, the unit of the store's time its first ? takes, a mark's;
// merges is whether a history may take the edit into the one before it.
type assigned struct {
	texts  []string
	values []any
	now    Unit
	merges bool
}

func (q *Query[T]) refusal(why string) error {
	return core.Errorf(core.Invalid, "%s: table %s: %s", q.runner.describeIt(), q.parts.table, why)
}

// markOf is the condition that shows the rows s asks for of a table with a
// deleted column, its column named by owner, a read's alias; nil on a table
// without one, or for every row.
func markOf(p parts, s sees, owner string) *kept {
	if p.deleted == "" || s == seesAll {
		return nil
	}
	column := p.deleted
	if owner != "" {
		column = owner + "." + column
	}
	test := " is null"
	if s == seesDeleted {
		test = " is not null"
	}
	return &kept{Piece{text: mustIdent(column) + test}, true}
}

// refuseEveryRow refuses an update or a delete of every row, which SQL says plainly.
func (q *Query[T]) refuseEveryRow(what string) error {
	if q.parts.err != nil {
		return q.parts.err
	}
	some := false
	for _, each := range q.parts.conditions {
		some = some || each.piece.text != "1"
	}
	if !some {
		return core.Mistake(core.ReasonSqlNoCondition, "%s without a condition", what)
	}
	if len(q.parts.joins) > 0 {
		return core.Errorf(core.Invalid, "%s of a join: write it in SQL", what)
	}
	// SQLite's update and delete take none of these: Limit(10).Delete(ctx)
	// would delete every row the conditions match.
	if q.parts.isShaped() {
		return core.Errorf(core.Invalid, "%s with a limit, offset, order, group, select or include: narrow it by conditions, or write it in SQL", what)
	}
	return nil
}

// read reads the rows a query answered, each included query's rows read
// into the field of its name.
func (q *Query[T]) read(got answered) ([]T, error) {
	if err := checkColumns(got.columns); err != nil {
		return nil, err
	}
	includes := map[string]included{}
	for _, each := range q.parts.includes {
		includes[each.name] = each
	}
	out := make([]T, 0, len(got.rows))
	for _, values := range got.rows {
		if len(includes) > 0 {
			values = append([]any{}, values...)
			for i, column := range got.columns {
				if each, ok := includes[column]; ok {
					rows, err := includedRows(each, values[i])
					if err != nil {
						return nil, err
					}
					values[i] = rows
				}
			}
		}
		row, err := readRow[T](got.columns, values)
		if err != nil {
			return nil, err
		}
		out = append(out, row)
	}
	return out, nil
}

// includedValue is the rows an included query gave a row, which a slice field reads.
type includedValue struct {
	columns []string
	rows    [][]any
}

func init() {
	readIncluded = func(into reflect.Value, value any, column string) (bool, error) {
		listed, ok := value.(includedValue)
		if !ok {
			return false, nil
		}
		t := into.Type()
		switch {
		case t.Kind() == reflect.Slice:
			slice := reflect.MakeSlice(t, len(listed.rows), len(listed.rows))
			for i, row := range listed.rows {
				if err := readInto(slice.Index(i), listed.columns, row); err != nil {
					return true, err
				}
			}
			into.Set(slice)
		case t.Kind() == reflect.Interface:
			rows := make([]Row, len(listed.rows))
			for i, row := range listed.rows {
				m := Row{}
				for j, name := range listed.columns {
					m[name] = row[j]
				}
				rows[i] = m
			}
			into.Set(reflect.ValueOf(rows))
		default:
			return true, core.Errorf(core.Invalid, "the included %s reads into a slice, not %s", column, t)
		}
		return true, nil
	}
}

func includedRows(each included, value any) (includedValue, error) {
	if value == nil {
		return includedValue{each.columns, nil}, nil
	}
	text, ok := value.(string)
	if !ok {
		return includedValue{}, core.Errorf(core.Corrupt, "the included %q came back as no text", each.name)
	}
	rows, err := literalRows(text)
	return includedValue{each.columns, rows}, err
}

var (
	quotedName = `("(?:[^"]|"")+"|[A-Za-z_][\w$]*)`
	aliased    = regexp.MustCompile(`(?i)\s+as\s+` + quotedName + `\s*$`)
	columnName = regexp.MustCompile(`^(?:` + quotedName + `\.)?` + quotedName + `$`)
)

// namesOf is the names of the columns a select's text gives, in their order:
// a column's own, or what follows its as.
func namesOf(selected, describe string) ([]string, error) {
	bare := func(quoted string) string {
		if strings.HasPrefix(quoted, `"`) {
			return strings.ReplaceAll(quoted[1:len(quoted)-1], `""`, `"`)
		}
		return quoted
	}
	var names []string
	for _, item := range itemsOf(selected) {
		found := ""
		if m := aliased.FindStringSubmatch(item); m != nil {
			found = m[1]
		} else if m := columnName.FindStringSubmatch(item); m != nil {
			found = m[2]
		}
		if found == "" {
			return nil, core.Errorf(core.Invalid, "%s: the column %q needs a name: write it as ... as name", describe, item)
		}
		for _, n := range names {
			if n == bare(found) {
				return nil, core.Errorf(core.Invalid, "%s: two columns named %s", describe, n)
			}
		}
		names = append(names, bare(found))
	}
	return names, nil
}

// itemsOf is a select's items: its text cut at the commas outside quotes and parentheses.
func itemsOf(selected string) []string {
	var items []string
	depth, start := 0, 0
	for at := 0; at < len(selected); at++ {
		switch c := selected[at]; {
		case c == '\'' || c == '"' || c == '`':
			end := strings.IndexByte(selected[at+1:], c)
			if end < 0 {
				at = len(selected)
			} else {
				at += end + 1
			}
		case c == '(':
			depth++
		case c == ')':
			depth--
		case c == ',' && depth == 0:
			items = append(items, strings.TrimSpace(selected[start:at]))
			start = at + 1
		}
	}
	return append(items, strings.TrimSpace(selected[start:]))
}

// includedText is an included query as one value of its row: its rows as SQL
// literals, (1,'a'),(2,NULL), in its order. SQLite's quote() writes an
// integer, a float, a text and bytes so that each reads back as it is kept,
// where JSON would lose bytes and a float's last digits.
func includedText(each included) Piece {
	child := each.parts
	type alias struct {
		order ordered
		name  string
	}
	aliases := make([]alias, len(child.order))
	for i, o := range child.order {
		aliases[i] = alias{o, fmt.Sprintf(`"$o%d"`, i+1)}
	}
	texts := []string{child.selected.text}
	values := append([]any{}, child.selected.values...)
	for _, a := range aliases {
		texts = append(texts, a.order.piece.text+" as "+a.name)
		values = append(values, a.order.piece.values...)
	}
	inner := render(child.with(func(p *parts) { p.selected = &Piece{text: strings.Join(texts, ", "), values: values} }))
	literals := make([]string, len(each.columns))
	for i, column := range each.columns {
		literals[i] = literalOf(column)
	}
	order := ""
	if len(aliases) > 0 {
		by := make([]string, len(aliases))
		for i, a := range aliases {
			by[i] = a.name + " " + string(a.order.direction)
		}
		order = " order by " + strings.Join(by, ", ")
	}
	row := strings.Join(literals, " || ',' || ")
	return Piece{
		text:   "(select group_concat('(' || " + row + " || ')', ','" + order + ") from (" + inner.text + "))",
		values: inner.values,
		err:    inner.err,
	}
}

// literalOf is a column as an SQL literal that keeps it whole: quote() cuts a
// text at a zero byte, so it goes as its bytes.
func literalOf(column string) string {
	c := wholeIdent(column)
	return "case when typeof(" + c + ") = 'text' and instr(cast(" + c + " as blob), x'00') > 0 " +
		"then 'T' || quote(cast(" + c + " as blob)) else quote(" + c + ") end"
}

// literalRows is the rows an included query gave, read from their literals:
// (1,'it”s',NULL),(2,X'00ff',1.5).
func literalRows(text string) ([][]any, error) {
	r := &literals{text: text}
	var rows [][]any
	for !r.done() {
		if err := r.expect('('); err != nil {
			return nil, err
		}
		var row []any
		for {
			value, err := r.literal()
			if err != nil {
				return nil, err
			}
			row = append(row, value)
			if r.next() != ',' {
				break
			}
			r.at++
		}
		if err := r.expect(')'); err != nil {
			return nil, err
		}
		rows = append(rows, row)
		if !r.done() {
			if err := r.expect(','); err != nil {
				return nil, err
			}
		}
	}
	return rows, nil
}

type literals struct {
	text string
	at   int
}

func (r *literals) done() bool { return r.at >= len(r.text) }

func (r *literals) next() byte {
	if r.done() {
		return 0
	}
	return r.text[r.at]
}

func (r *literals) expect(c byte) error {
	if r.next() != c {
		return r.broken()
	}
	r.at++
	return nil
}

var integer = regexp.MustCompile(`^-?\d+$`)

func (r *literals) literal() (any, error) {
	switch r.next() {
	case '\'':
		return r.quoted()
	case 'X':
		return r.hex()
	case 'T':
		r.at++
		bytes, err := r.hex()
		return string(bytes), err
	}
	if strings.HasPrefix(r.text[r.at:], "NULL") {
		r.at += 4
		return nil, nil
	}
	end := r.at
	for end < len(r.text) && r.text[end] != ',' && r.text[end] != ')' {
		end++
	}
	word := r.text[r.at:end]
	r.at = end
	if integer.MatchString(word) {
		n, err := strconv.ParseInt(word, 10, 64)
		if err != nil {
			return nil, r.broken()
		}
		return n, nil
	}
	f, err := strconv.ParseFloat(word, 64)
	if err != nil {
		return nil, r.broken()
	}
	return f, nil
}

// quoted is a text in single quotes, a quote inside it doubled.
func (r *literals) quoted() (string, error) {
	var value strings.Builder
	r.at++
	for {
		end := strings.IndexByte(r.text[r.at:], '\'')
		if end < 0 {
			return "", r.broken()
		}
		value.WriteString(r.text[r.at : r.at+end])
		r.at += end + 1
		if r.next() != '\'' {
			return value.String(), nil
		}
		value.WriteByte('\'')
		r.at++
	}
}

// hex is bytes as X'00ff'.
func (r *literals) hex() ([]byte, error) {
	if !strings.HasPrefix(r.text[r.at:], "X'") {
		return nil, r.broken()
	}
	end := strings.IndexByte(r.text[r.at+2:], '\'')
	if end < 0 {
		return nil, r.broken()
	}
	bytes, err := hex.DecodeString(r.text[r.at+2 : r.at+2+end])
	if err != nil {
		return nil, r.broken()
	}
	r.at += end + 3
	return bytes, nil
}

func (r *literals) broken() error {
	stop := min(r.at+20, len(r.text))
	return core.Errorf(core.Corrupt, "included rows that do not read at %d: %s", r.at, r.text[r.at:stop])
}

func conditionsText(conditions []kept) Piece {
	pieces := make([]Piece, len(conditions))
	for i, each := range conditions {
		pieces[i] = each.piece
		if each.bare {
			pieces[i].bare = true
		}
	}
	return joinedWith(pieces, "and")
}

// render is the query as one statement.
func render(p parts) Piece {
	if p.err != nil {
		return Piece{err: p.err}
	}
	columns := columnsText(p)
	if columns.err != nil {
		return columns
	}
	sources := sourcesText(p)
	if sources.err != nil {
		return sources
	}
	text := "select " + columns.text + " from " + sources.text
	values := append(columns.values, sources.values...)
	filters := filtersText(p)
	if filters.err != nil {
		return filters
	}
	page := pageText(p)
	text += filters.text + page.text
	values = append(append(values, filters.values...), page.values...)
	return Piece{text: text, values: values}
}

// namesItsTable is whether a read names its own table's columns by an owner:
// under an alias, or beside a join's of the same names.
func (p parts) namesItsTable() bool { return p.alias != "" || len(p.joins) > 0 }

// sourcesText is what a query reads: its table, as its alias names it, and
// the tables it joins.
func sourcesText(p parts) Piece {
	var rule []kept
	if p.rule != nil && p.namesItsTable() {
		rule = []kept{*p.rule}
	}
	source := sourceOf(p, rule)
	if source.err != nil {
		return source
	}
	text, values := source.text, append([]any{}, source.values...)
	for _, each := range p.joins {
		joined := sourceOf(each.table, each.table.shown(each.table.sees))
		if joined.err != nil {
			return joined
		}
		text += " " + each.kind + " " + joined.text + " on " + each.on.text
		values = append(append(values, joined.values...), each.on.values...)
	}
	return Piece{text: text, values: values}
}

// columnsText is what a query selects: the columns it chose or its table's
// own, then each included query's rows as a column.
func columnsText(p parts) Piece {
	var values []any
	columns := "*"
	switch {
	case p.selected != nil:
		columns = p.selected.text
		values = append(values, p.selected.values...)
	case len(p.joins) > 0 || len(p.includes) > 0:
		columns = mustIdent(p.readName()) + ".*"
	}
	for _, each := range p.includes {
		listed := includedText(each)
		if listed.err != nil {
			return listed
		}
		columns += ", " + listed.text + " as " + mustIdent(each.name)
		values = append(values, listed.values...)
	}
	return Piece{text: columns, values: values}
}

// filtersText is a query's where, group by and having, each after a space.
func filtersText(p parts) Piece {
	var text string
	var values []any
	conditions := p.keptTo(p.sees)
	if p.namesItsTable() {
		// a join's columns of the same name would make the bare column ambiguous
		conditions = append([]kept{}, p.conditions...)
		if mark := markOf(p, p.sees, p.readName()); mark != nil {
			conditions = append(conditions, *mark)
		}
	}
	if len(conditions) > 0 {
		where := conditionsText(conditions)
		if where.err != nil {
			return where
		}
		text += " where " + where.text
		values = append(values, where.values...)
	}
	if len(p.groups) > 0 {
		text += " group by " + strings.Join(p.groups, ", ")
	}
	if len(p.having) > 0 {
		having := conditionsText(p.having)
		if having.err != nil {
			return having
		}
		text += " having " + having.text
		values = append(values, having.values...)
	}
	return Piece{text: text, values: values}
}

// pageText is a query's order, limit and offset, each after a space.
func pageText(p parts) Piece {
	var text string
	var values []any
	if len(p.order) > 0 {
		by := make([]string, len(p.order))
		for i, each := range p.order {
			by[i] = each.piece.text + " " + string(each.direction)
			values = append(values, each.piece.values...)
		}
		text += " order by " + strings.Join(by, ", ")
	}
	if p.limit != nil {
		text += " limit cast(? as integer)"
		values = append(values, *p.limit)
	}
	if p.offset != nil {
		if p.limit == nil {
			text += " limit -1"
		}
		text += " offset cast(? as integer)"
		values = append(values, *p.offset)
	}
	return Piece{text: text, values: values}
}

// walkOrder is the columns a walk's rows are ordered by, as its rows name
// them, when each is a column by its name: the server reads on past one
// snapshot by them, as List pages by them.
func walkOrder(order []ordered) []wire.SqlOrder {
	if len(order) == 0 {
		return nil
	}
	walked := make([]wire.SqlOrder, len(order))
	for i, each := range order {
		if each.column == "" {
			return nil
		}
		name := each.column[strings.LastIndex(each.column, ".")+1:]
		walked[i] = wire.SqlOrder{Column: name, Descending: each.direction == Desc}
	}
	return walked
}

// keysetOf is the condition that starts a page after a row's order values,
// or at them, the rows that share them too. SQLite orders a null before every
// value, first in ascending order and last in descending, and a comparison
// with a null is never true: equal is `is`, and past a null is every value
// ascending and nothing descending.
//
//	after   ("views" > ? or ("views" is ? and "id" > ?))
//	at      ("views" > ? or ("views" is ? and "id" > ?) or ("views" is ? and "id" is ?))
func keysetOf(order []ordered, after []any, at bool) Piece {
	var alternatives []string
	var values []any
	for at, each := range order {
		column := each.piece.text
		var value any
		if at < len(after) {
			value = after[at]
		}
		if value == nil && each.direction == Desc {
			continue
		}
		var equal []string
		for _, earlier := range order[:at] {
			equal = append(equal, earlier.piece.text+" is ?")
		}
		values = append(values, after[:min(at, len(after))]...)
		past := column + " is not null"
		switch {
		case value == nil:
		case each.direction == Desc:
			past = "(" + column + " < ? or " + column + " is null)"
			values = append(values, value)
		default:
			past = column + " > ?"
			values = append(values, value)
		}
		if len(equal) == 0 {
			alternatives = append(alternatives, past)
		} else {
			alternatives = append(alternatives, "("+strings.Join(append(equal, past), " and ")+")")
		}
	}
	if at {
		var equal []string
		for i, each := range order {
			equal = append(equal, each.piece.text+" is ?")
			var value any
			if i < len(after) {
				value = after[i]
			}
			values = append(values, value)
		}
		if len(equal) == 1 {
			alternatives = append(alternatives, equal[0])
		} else {
			alternatives = append(alternatives, "("+strings.Join(equal, " and ")+")")
		}
	}
	if len(alternatives) == 0 {
		return Piece{text: "0"}
	}
	return Piece{text: "(" + strings.Join(alternatives, " or ") + ")", values: values}
}

// jsonable is a value as a cursor carries it: bytes as {"b": hex}.
func jsonable(value any) any {
	if bytes, ok := value.([]byte); ok {
		return map[string]string{"b": hex.EncodeToString(bytes)}
	}
	return value
}

// digestOf is a short digest of a query, which a cursor carries so that
// another query refuses it: FNV-1a of its text and its values' JSON, as
// every SDK writes it.
func digestOf(statement Piece) string {
	items := make([]any, len(statement.values))
	for i, v := range statement.values {
		items[i] = jsonable(v)
	}
	text := statement.text + "\x00" + pythonJSON(items)
	hash := uint32(0x811C9DC5)
	for i := 0; i < len(text); i++ {
		hash = (hash ^ uint32(text[i])) * 0x01000193
	}
	return strconv.FormatUint(uint64(hash), 16)
}

// pythonJSON is JSON as Python's json.dumps writes it by default: ", " and ": "
// between items, which the digest of every SDK reads alike.
func pythonJSON(value any) string {
	text, _ := json.Marshal(value)
	var out strings.Builder
	inString := false
	for i := 0; i < len(text); i++ {
		c := text[i]
		out.WriteByte(c)
		switch {
		case c == '"' && (i == 0 || text[i-1] != '\\'):
			inString = !inString
		case !inString && (c == ',' || c == ':'):
			out.WriteByte(' ')
		}
	}
	return out.String()
}

// cursorText is a page's cursor: the query's digest q, its last row's order
// values v, an infinity, which JSON has no number for, as {"r": "+Inf"}, and,
// when rows share them, how many were given, g.
func cursorText(at cursor, digest string) string {
	items := make([]any, len(at.values))
	for i, v := range at.values {
		if f, ok := v.(float64); ok && math.IsInf(f, 0) {
			items[i] = map[string]string{"r": strconv.FormatFloat(f, 'g', -1, 64)}
			continue
		}
		items[i] = jsonable(v)
	}
	written := map[string]any{"q": digest, "v": items}
	if at.given > 0 {
		written["g"] = at.given
	}
	text, _ := json.Marshal(written)
	return base64.RawURLEncoding.EncodeToString(text)
}

func cursorOf(text, digest string) (cursor, error) {
	notOne := core.Mistake(core.ReasonPageWrongCursor, "a cursor that is not one")
	raw, err := base64.RawURLEncoding.DecodeString(strings.TrimRight(text, "="))
	var read struct {
		Q string          `json:"q"`
		V []any           `json:"v"`
		G json.RawMessage `json:"g"`
	}
	decoder := json.NewDecoder(strings.NewReader(string(raw)))
	decoder.UseNumber()
	if err != nil || decoder.Decode(&read) != nil {
		return cursor{}, notOne
	}
	if read.Q != digest || read.V == nil {
		return cursor{}, core.Mistake(core.ReasonPageWrongCursor, "a cursor of another query")
	}
	var given int64
	if read.G != nil {
		given, err = strconv.ParseInt(string(read.G), 10, 64)
		if err != nil || given <= 0 {
			return cursor{}, notOne
		}
	}
	values, err := cursorValuesOf(read.V)
	return cursor{values: values, given: given}, err
}

func cursorValuesOf(items []any) ([]any, error) {
	out := make([]any, len(items))
	for i, v := range items {
		switch item := v.(type) {
		case map[string]any:
			if r, ok := item["r"]; ok {
				f, err := strconv.ParseFloat(fmt.Sprint(r), 64)
				if err != nil {
					return nil, core.Mistake(core.ReasonPageWrongCursor, "a cursor that is not one")
				}
				out[i] = f
				continue
			}
			bytes, _ := hex.DecodeString(fmt.Sprint(item["b"]))
			out[i] = bytes
		case json.Number:
			if n, err := item.Int64(); err == nil {
				out[i] = n
			} else {
				f, _ := item.Float64()
				out[i] = f
			}
		default:
			out[i] = item
		}
	}
	return out, nil
}

// Insert inserts a row and gives it back as the file keeps it: the defaults
// and the generated columns the database filled. On a versioned table the row
// starts at version 0, whatever it gives for the column.
func (t *Table[T]) Insert(ctx context.Context, row T) (T, error) {
	var zero T
	rows, err := t.InsertMany(ctx, []T{row})
	if err != nil || len(rows) == 0 {
		return zero, err
	}
	return rows[0], nil
}

// InsertMany inserts rows of one shape as one write, all of them or none,
// and gives them back as the file keeps them.
func (t *Table[T]) InsertMany(ctx context.Context, rows []T) ([]T, error) {
	if len(rows) == 0 {
		return nil, nil
	}
	if t.parts.err != nil {
		return nil, t.parts.err
	}
	given := make([]any, len(rows))
	for i, row := range rows {
		given[i] = row
	}
	statement := insertOf(t.name, given, t.version)
	if statement.err != nil {
		return nil, statement.err
	}
	got, err := t.runner.rows(ctx, Piece{text: statement.text + " returning *", values: statement.values}, "all")
	if err != nil {
		return nil, err
	}
	return t.read(got)
}

// UpsertOption is what an upsert says: the columns whose taken values make
// it an update, the columns that update sets, and the condition the row that
// holds them must meet.
type UpsertOption interface{ upsert(*upsertOptions) }

type upsertOptions struct {
	conflict, update []string
	where            Condition
}

type conflictOption []string

// Conflict names the columns whose values, when taken, make an upsert an update.
func Conflict(columns ...string) UpsertOption { return conflictOption(columns) }

func (c conflictOption) upsert(o *upsertOptions) { o.conflict = c }

type updateOption []string

// Update names the columns an upsert's update sets from the row.
func Update(columns ...string) UpsertOption { return updateOption(columns) }

func (u updateOption) upsert(o *upsertOptions) { o.update = u }

type whereOption struct{ c Condition }

// Where is the condition the row that holds an upsert's key must meet, its
// owner's, so that an id from a request changes nothing of another's row.
func Where(c Condition) UpsertOption { return whereOption{c} }

func (w whereOption) upsert(o *upsertOptions) { o.where = w.c }

// Upsert inserts a row, or, when the columns Conflict names are taken, sets
// the columns Update names on the row that holds them, when that row meets
// Where: its Changes is 0 when Where kept it. On a table with a deleted
// column the update clears a row's mark, since the row came back, and on a
// versioned one it raises the version.
func (t *Table[T]) Upsert(ctx context.Context, row T, opts ...UpsertOption) (Result, error) {
	return t.upsert(ctx, []any{row}, "one", opts)
}

// UpsertMany upserts rows of one shape as one statement, all of them or
// none, each as Upsert does one: its Changes is the rows it wrote, without
// those whose key Where kept. SQLite refuses a list that holds one key twice.
func (t *Table[T]) UpsertMany(ctx context.Context, rows []T, opts ...UpsertOption) (Result, error) {
	given := make([]any, len(rows))
	for i, row := range rows {
		given[i] = row
	}
	return t.upsert(ctx, given, "all", opts)
}

func (t *Table[T]) upsert(ctx context.Context, rows []any, want string, opts []UpsertOption) (Result, error) {
	var o upsertOptions
	for _, opt := range opts {
		opt.upsert(&o)
	}
	if t.parts.err != nil {
		return Result{}, t.parts.err
	}
	if len(o.conflict) == 0 {
		return Result{}, core.Errorf(core.Invalid, "an upsert names its conflict columns, the key")
	}
	if len(o.update) == 0 {
		return Result{}, core.Errorf(core.Invalid, "an upsert names the columns its update sets")
	}
	if len(rows) == 0 {
		return Result{}, nil
	}
	insert := insertOf(t.name, rows, t.version)
	if insert.err != nil {
		return Result{}, insert.err
	}
	keys := make([]string, len(o.conflict))
	for i, key := range o.conflict {
		keys[i] = mustIdent(key)
	}
	sets := make([]string, 0, len(o.update)+2)
	for _, name := range o.update {
		if name == t.version {
			return Result{}, t.refusal("the version column is the handle's to raise: update the others")
		}
		sets = append(sets, mustIdent(name)+" = excluded."+mustIdent(name))
	}
	if err := t.namesItsAuthor("an upsert", o.update); err != nil {
		return Result{}, err
	}
	if t.parts.deleted != "" {
		sets = append(sets, mustIdent(t.parts.deleted)+" = null")
	}
	if t.version != "" {
		sets = append(sets, mustIdent(t.version)+" = "+mustIdent(t.version)+" + 1")
	}
	text := insert.text + " on conflict (" + strings.Join(keys, ", ") + ") do update set " + strings.Join(sets, ", ")
	values := insert.values
	// in an upsert's update, a column is the row's that holds the key
	var conditions []kept
	if o.where != nil {
		conditions = append(conditions, oneOf(o.where))
	}
	if t.parts.rule != nil {
		conditions = append(conditions, *t.parts.rule)
	}
	if len(conditions) > 0 {
		condition := conditionsText(conditions)
		if condition.err != nil {
			return Result{}, condition.err
		}
		text += " where " + condition.text
		values = append(values, condition.values...)
	}
	// returning, as every SDK writes it: a row comes back when one was written
	got, err := t.runner.rows(ctx, t.keeping(Piece{text: text + " returning *", values: values}, true), want)
	return Result{Changes: int64(len(got.rows))}, err
}

// changedAt is the history's own column: when its row was replaced.
const changedAt = "changed_at"

// History is the past versions of the row under key, the newest first, from
// the table the option History names: each the row as it was, as All reads
// one, and when an edit replaced it. The key is the primary key's value, or
// the values of a key of several columns in its order: History(ctx, 7, "a").
// The row as it is now is not among them, nor need it be there: a marked
// row's history reads on.
func (t *Table[T]) History(ctx context.Context, key ...any) ([]Past[T], error) {
	if t.parts.err != nil {
		return nil, t.parts.err
	}
	history := t.parts.history
	if history == nil {
		return nil, t.refusal("a history is a table's that keeps one: open the table with sqldb.History")
	}
	values := make([]any, len(key))
	for i, value := range key {
		cell, err := cellOf(value, "a row's key")
		if err != nil {
			return nil, err
		}
		values[i] = cell
	}
	columns, err := t.keyColumns(ctx)
	if err != nil {
		return nil, err
	}
	if len(columns) != len(values) {
		return nil, t.refusal(fmt.Sprintf("its key is (%s), and History was given %d values", strings.Join(columns, ", "), len(values)))
	}
	row := make([]string, len(columns))
	for i, column := range columns {
		row[i] = wholeIdent(column) + " = ?"
	}
	named := Piece{text: strings.Join(row, " and "), values: values}
	got, err := t.runner.rows(ctx, pastOf(t.parts, history, named), "all")
	if err != nil {
		return nil, err
	}
	return t.past(got)
}

// keyColumns are the columns of the table's primary key, by their places in it.
func (t *Table[T]) keyColumns(ctx context.Context) ([]string, error) {
	named, err := t.runner.rows(ctx, SQL("select name from pragma_table_info(?) where pk > 0 order by pk", t.name), "all")
	if err != nil {
		return nil, err
	}
	if len(named.rows) == 0 {
		return nil, t.refusal("a history needs a primary key, and the table has none")
	}
	columns := make([]string, len(named.rows))
	for i, row := range named.rows {
		columns[i] = fmt.Sprint(row[0])
	}
	return columns, nil
}

// past is the past versions a history's rows hold, each with when it was replaced.
func (t *Table[T]) past(got answered) ([]Past[T], error) {
	if len(got.rows) == 0 {
		return nil, nil
	}
	place := slices.Index(got.columns, changedAt)
	if place < 0 {
		return nil, t.refusal("its history has no column " + changedAt)
	}
	versions := answered{columns: slices.Delete(slices.Clone(got.columns), place, place+1)}
	out := make([]Past[T], len(got.rows))
	for i, row := range got.rows {
		at, ok := row[place].(int64)
		if !ok {
			return nil, t.refusal("a history's " + changedAt + " that is no integer")
		}
		if t.parts.unit == Seconds {
			at *= 1000
		}
		out[i].At = core.Moment(at)
		versions.rows = append(versions.rows, slices.Delete(slices.Clone(row), place, place+1))
	}
	rows, err := t.read(versions)
	if err != nil {
		return nil, err
	}
	for i, row := range rows {
		out[i].Row = row
	}
	return out, nil
}

// wholeIdent is a name quoted as one, a point in it its own: as SQLite gave
// it, or as the store reads a history's names.
func wholeIdent(name string) string { return `"` + strings.ReplaceAll(name, `"`, `""`) + `"` }

// insertOf is an insert of rows of the same columns, the first row's, each
// row's version 0 on a versioned table whatever the row gave.
func insertOf(table string, rows []any, version string) Piece {
	names, _, err := rowFields(rows[0])
	if err != nil {
		return Piece{err: err}
	}
	if len(names) == 0 {
		return Piece{err: core.Errorf(core.Invalid, "a row to insert with no column")}
	}
	var values []any
	tuples := make([]string, len(rows))
	marks := strings.TrimSuffix(strings.Repeat("?, ", len(names)), ", ")
	for i, row := range rows {
		rowNames, fields, err := rowFields(row)
		if err != nil {
			return Piece{err: err}
		}
		for _, name := range rowNames {
			if _, ok := indexOf(names, name); !ok {
				return Piece{err: core.Errorf(core.Invalid, "row %d has %s, which the first row has not: insert rows of one shape", i+1, name)}
			}
		}
		for _, name := range names {
			cell, err := fieldOf(fields[name], name)
			if err != nil {
				return Piece{err: err}
			}
			if version != "" && name == version {
				cell = int64(0)
			}
			values = append(values, cell)
		}
		tuples[i] = "(" + marks + ")"
	}
	columns := make([]string, len(names))
	for i, name := range names {
		columns[i] = mustIdent(name)
	}
	return Piece{
		text:   "insert into " + mustIdent(table) + " (" + strings.Join(columns, ", ") + ") values " + strings.Join(tuples, ", "),
		values: values,
	}
}

func indexOf(names []string, name string) (int, bool) {
	for i, n := range names {
		if n == name {
			return i, true
		}
	}
	return -1, false
}
