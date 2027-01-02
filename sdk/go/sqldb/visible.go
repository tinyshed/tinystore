package sqldb

import (
	"strings"
	"sync"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// VisibleTable is a table some of whose rows only some may see, from
// sqldb.Visible. It has no calls of its own: For gives the table as somebody
// sees it, and Unscoped every row, so a query that forgot to say who asks
// does not compile.
type VisibleTable[T, W any] struct {
	table *Table[T]
	rule  func(who W) Condition
}

// Visible says which rows of a table somebody may see: a condition on the
// table's rows, written for who asks. Every query and write of the table that
// For gives keeps to it, and so does a join, an include and the history of
// that table. SQL written by hand is not rewritten.
//
//	pages := sqldb.Visible(sqldb.OpenTable[Page](db, "pages", sqldb.Deleted("deleted_at")),
//		func(who Viewer) sqldb.Condition {
//			if who.Editor {
//				return sqldb.SQL("1") // every row
//			}
//			return sqldb.SQL("opens_at is null or opens_at <= ?", time.Now().UnixMilli())
//		})
//	rows, err := pages.For(viewer).Where(sqldb.Eq{"book": book}).All(ctx)
//	all, err := pages.Unscoped().Count(ctx) // a job's, said out loud
//
// The rule names the table's columns plainly, or by the table's own name,
// pages.book, where a subquery of its own needs it. One that gives nothing,
// nil, an empty Eq or an empty text, is Invalid at every call, and never
// every row: a rule that shows every row is sqldb.SQL("1").
func Visible[T, W any](table *Table[T], rule func(who W) Condition) *VisibleTable[T, W] {
	if table.parts.err == nil {
		table.runner.ruledTables().add(table.name)
	}
	return &VisibleTable[T, W]{table, rule}
}

// Name is the table's name.
func (v *VisibleTable[T, W]) Name() string { return v.table.name }

// For is the table as who sees it. A row they may not see is not there: no
// query finds or counts it, and an Update, a Delete, a Restore, a Purge and
// an upsert's update leave it as it is. An Insert is not asked about: it
// changes no row that is there, and gives back the row it wrote, one who may
// not see among them. The rule is asked here, once, a time in it too: make a
// table for each request.
func (v *VisibleTable[T, W]) For(who W) *Table[T] {
	return v.table.changed(func(p *parts) {
		var given Condition
		if v.rule != nil {
			given = v.rule(who)
		}
		if isNothing(given) {
			p.fail(v.table.refusal(`its rule of who sees its rows: it gave no SQL: a rule that shows every row is sqldb.SQL("1")`))
			return
		}
		rule := oneOf(given)
		p.fail(rule.piece.err)
		p.rule = &rule
	})
}

// Unscoped is the table with every row, whoever may see it: a job's, an
// export's, an administrator's.
func (v *VisibleTable[T, W]) Unscoped() *Table[T] { return v.table }

// In is the table inside a transaction of its database, pages.In(tx), its
// rule with it: what Table's In is.
func (v *VisibleTable[T, W]) In(tx tinystore.InTx) *VisibleTable[T, W] {
	return &VisibleTable[T, W]{v.table.In(tx), v.rule}
}

// In is the table inside a transaction of its database, with everything it
// was opened with, its deleted column and its rule among them, which
// OpenTable on the transaction would have to be told again: what it writes
// commits with the transaction or not at all, and it reads what the
// transaction wrote.
//
//	err := db.Tx(ctx, func(tx *sqldb.Tx) error {
//		_, err := tasks.In(tx).Where(sqldb.Eq{"list": 4}).Delete(ctx)
//		return err
//	})
func (t *Table[T]) In(tx tinystore.InTx) *Table[T] {
	of := databaseOf(t.runner).own(tx)
	if of == nil {
		return t.changed(func(p *parts) {
			p.fail(t.refusal("in a transaction of another database or of the store"))
		})
	}
	in := t.changed(func(*parts) {})
	in.runner = of
	return in
}

func (t *Table[T]) changed(change func(*parts)) *Table[T] {
	return &Table[T]{t.with(change), t.name}
}

// databaseOf is the database a table's calls reach, nil for a runner of none.
func databaseOf(r Runner) *DB {
	switch on := r.(type) {
	case *DB:
		return on
	case *Tx:
		return on.db
	}
	return nil
}

// isNothing is whether a rule gave no condition.
func isNothing(given Condition) bool {
	switch v := given.(type) {
	case nil:
		return true
	case Eq:
		return len(v) == 0
	case Piece:
		return v.err == nil && strings.TrimSpace(v.text) == ""
	}
	return false
}

// ruled is the tables of a database that Visible gave a rule, by their names:
// a join that names one alone would read every row of it, and is refused.
type ruled struct {
	mu     sync.Mutex
	tables map[string]bool
}

func (r *ruled) add(table string) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.tables == nil {
		r.tables = map[string]bool{}
	}
	r.tables[knownAs(table)] = true
}

func (r *ruled) has(table string) bool {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.tables[knownAs(table)]
}

func (db *DB) ruledTables() *ruled { return &db.ruled }

func (tx *Tx) ruledTables() *ruled { return &tx.db.ruled }

// ruledTables of a reader of several databases are none: it opens no table
// with a rule that it could write down.
func (r *Reader) ruledTables() *ruled { return &ruled{} }

// knownAs is a table's name as SQLite finds it: whatever its case, main.
// before it or not.
func knownAs(table string) string { return strings.ToLower(ownName(table)) }

// ownName is a table's name without the schema before it.
func ownName(table string) string { return table[strings.LastIndex(table, ".")+1:] }

// join is a table a query joins, with what its handle keeps its rows to, and
// on what.
type join struct {
	kind  string
	table parts
	on    Piece
}

// joinedTable is the table a join was given: by its name, refused when it has
// a rule that a name alone would read past, or by its handle.
func joinedTable(r Runner, table any) parts {
	switch v := table.(type) {
	case string:
		matched := tableRef.FindStringSubmatch(v)
		if matched == nil {
			return parts{err: core.Errorf(core.Invalid, "the table %q: a table is its name, and an alias after as", v)}
		}
		if r.ruledTables().has(matched[1]) {
			return parts{err: core.Mistake(core.ReasonSqlNoViewer,
				"a join of %s by its name, which would read the rows its rule hides", matched[1])}
		}
		return parts{table: matched[1], alias: matched[2]}
	case queried:
		p := v.queryParts()
		if p.err == nil && (len(p.conditions) > 0 || len(p.joins) > 0 || p.isShaped()) {
			return parts{err: core.Errorf(core.Invalid, "a join of %s with a query's steps: say them in the query that joins it", p.table)}
		}
		return p
	}
	return parts{err: core.Errorf(core.Invalid, "a join is of a table's name or its handle, not %T", table)}
}

// isShaped is whether the query has what an update or a delete of SQLite's
// takes none of.
func (p parts) isShaped() bool {
	return p.limit != nil || p.offset != nil || len(p.order) > 0 || len(p.groups) > 0 ||
		len(p.having) > 0 || p.selected != nil || len(p.includes) > 0
}

// withoutRules is the query as it reads without its rules, which whom it is
// read for and when change and its cursors do not.
func (p parts) withoutRules() parts {
	return p.with(func(p *parts) {
		p.rule = nil
		for i := range p.joins {
			p.joins[i].table.rule = nil
		}
		for i := range p.includes {
			p.includes[i].parts = p.includes[i].parts.withoutRules()
		}
	})
}

// shown is what a handle keeps its table's rows to, beside a query's own
// conditions, where the table has its own name: the mark s asks for, and the
// rule of who sees them.
func (p parts) shown(s sees) []kept {
	var out []kept
	if mark := markOf(p, s, ""); mark != nil {
		out = append(out, *mark)
	}
	if p.rule != nil {
		out = append(out, *p.rule)
	}
	return out
}

// keptTo is a query's own conditions, then what its handle keeps its rows to.
func (p parts) keptTo(s sees) []kept {
	return append(append([]kept{}, p.conditions...), p.shown(s)...)
}

// readName is the name a query's own table goes by in a read.
func (p parts) readName() string {
	switch {
	case p.alias != "":
		return p.alias
	case p.rule != nil:
		return ownName(p.table)
	}
	return p.table
}

// sourceOf is a table as a read names it after from or join: its name, or,
// when its rows are kept to conditions, a query of those rows under that
// name. There the conditions read as they do alone, whatever the query around
// joins, and a left join gives a row it hides as it gives one that is not
// there. SQLite reads such a query as part of the one around it, by the same
// indexes.
//
//	(select * from "pages" where "deleted_at" is null and (opens_at is null or opens_at <= ?)) as "p"
func sourceOf(p parts, conditions []kept) Piece {
	name := mustIdent(p.table)
	if len(conditions) == 0 {
		if p.alias != "" {
			name += " as " + mustIdent(p.alias)
		}
		return Piece{text: name}
	}
	named := p.alias
	if named == "" {
		named = ownName(p.table)
	}
	where := conditionsText(conditions)
	return Piece{text: "(select * from " + name + " where " + where.text + ") as " + mustIdent(named), values: where.values, err: where.err}
}

// pastOf reads the past versions of row, the newest first. A table's rule is
// asked twice, of the row as it is now and of each version as it was: a page
// opened today shows nothing of what it said while it was closed, and one
// closed today nothing at all.
func pastOf(p parts, history *wire.SqlHistory, row Piece) Piece {
	past, newest := wholeIdent(history.History), " order by "+wholeIdent(history.Version)+" desc"
	if p.rule == nil {
		return Piece{text: "select * from " + past + " where " + row.text + newest, values: row.values}
	}
	seen := conditionsText([]kept{{row, true}, *p.rule})
	return Piece{
		text: "select * from " + past + " as " + mustIdent(ownName(p.table)) + " where " + seen.text +
			" and exists (select 1 from " + mustIdent(p.table) + " where " + seen.text + ")" + newest,
		values: append(append([]any{}, seen.values...), seen.values...),
		err:    seen.err,
	}
}
