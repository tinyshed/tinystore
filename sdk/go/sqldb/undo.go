package sqldb

import (
	"context"
	"encoding/json"
	"time"

	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// Undone is what an undo took back.
type Undone struct {
	// Undone is the rows that went back, in whole or in some of their columns.
	Undone int64
	// Skipped is what stayed, since somebody changed it after the transaction
	// did.
	Skipped []Skipped
	// Redo takes this undo back in its turn, given to db.Undo; empty when it
	// changed nothing, as the second undo of one id does.
	Redo string
}

// Skipped is a row that an undo left, or left in part, as others made it
// since.
type Skipped struct {
	Table string
	// Key is the values of its primary key in the key's order, or its rowid
	// in a table without one.
	Key []any
	// Columns are those somebody changed since; none when the row as a whole
	// cannot go back: another holds its key or a unique value of it, other
	// rows refer to it, or the row it refers to is gone.
	Columns []string
}

// RowOp is whether a row is added, changed or gone: "insert", "update" or
// "delete".
type RowOp string

const (
	RowInsert RowOp = "insert"
	RowUpdate RowOp = "update"
	RowDelete RowOp = "delete"
)

// RowChange is what a transaction would do to one row.
type RowChange struct {
	Table string
	// Key is the values of its primary key in the key's order, or its rowid
	// in a table without one.
	Key []any
	Op  RowOp
	// Before is the columns an update changes as they are, or the whole row
	// a delete takes; nil for an insert.
	Before Row
	// After is the same columns as they would be, or the whole row an insert
	// adds; nil for a delete.
	After Row
}

// UndoOption is an option of db.Undo.
type UndoOption interface{ undo(*wire.SqlUndo) }

type ifUnchanged struct{}

func (ifUnchanged) undo(asked *wire.SqlUndo) { asked.IfUnchanged = true }

// IfUnchanged has an undo take back all of it or none: it fails Conflict,
// and changes nothing, when anything was changed since.
func IfUnchanged() UndoOption { return ifUnchanged{} }

// Undoable has everything the transaction changes from here on be taken back
// for as long as keep says, by db.Undo with the id it gives: by any
// statement, a batch, a trigger or a cascade, in every table of rows. Asked
// twice in a transaction, it gives the same id, kept for the longer of the
// two.
//
//	var undo string
//	err := db.Tx(ctx, func(tx *sqldb.Tx) (err error) {
//		if undo, err = tx.Undoable(ctx, time.Hour); err != nil {
//			return err
//		}
//		_, err = tx.Exec(ctx, "update tasks set status = 'done' where list = ?", 4)
//		return err
//	})
func (tx *Tx) Undoable(ctx context.Context, keep time.Duration) (string, error) {
	if keep < time.Millisecond {
		return "", core.Errorf(core.Invalid, "%s: an undo kept for %s: a millisecond at least", tx.db.describe, keep)
	}
	asked := wire.SqlUndoable{Keep: uint64(keep.Milliseconds())}
	answer, err := tx.nested(ctx, wire.MethodSqlUndoable, wire.Encode(&asked))
	if err != nil {
		return "", err
	}
	var id wire.SqlUndoId
	err = core.Decode(answer, &id)
	return id.Undo, err
}

// Undo takes back what the transaction that gave undo changed, and only that,
// in a transaction of its own: a column goes back if it still holds what the
// transaction left there, a row it inserted goes if nobody touched it, and
// one it deleted comes back. What others changed since stays, and Skipped
// says which.
//
// A second undo of one id changes nothing and has no Redo; an id whose time
// ran out is NotFound.
func (db *DB) Undo(ctx context.Context, undo string, opts ...UndoOption) (Undone, error) {
	asked := wire.SqlUndo{Undo: undo}
	for _, opt := range opts {
		opt.undo(&asked)
	}
	var answer wire.SqlUndone
	err := db.store.Link.Run(ctx, core.Writing, func(c *core.Connection) (err error) {
		if asked.Handle, err = db.handle(ctx, c); err != nil {
			return err
		}
		body, err := c.Session.Call(ctx, wire.MethodSqlUndo, wire.Encode(&asked))
		if err != nil {
			return err
		}
		return core.Decode(body, &answer)
	})
	if err != nil {
		return Undone{}, err
	}
	back := Undone{Undone: int64(answer.Undone)}
	if answer.Redo != nil {
		back.Redo = *answer.Redo
	}
	for _, one := range answer.Skipped {
		back.Skipped = append(back.Skipped, Skipped{Table: one.Table, Key: one.Key, Columns: one.Columns})
	}
	return back, nil
}

// Preview runs fn as a transaction, says every row it changed, by whatever
// statement, in the order it first touched each, and rolls it back: what a
// large update or an import would do, before anybody lets it. Messages, jobs
// and events of handles in it never leave. What a virtual table keeps, and a
// change of the schema, run and are not among the changes.
//
//	changes, err := db.Preview(ctx, func(tx *sqldb.Tx) error {
//		_, err := tx.Exec(ctx, "update tasks set status = 'done' where list = ?", 4)
//		return err
//	})
func (db *DB) Preview(ctx context.Context, fn func(tx *Tx) error) ([]RowChange, error) {
	var changes []RowChange
	err := db.inTx(ctx, true, func(tx *Tx) error {
		if err := fn(tx); err != nil {
			return err
		}
		parts, err := tx.nestedParts(ctx, wire.MethodSqlPreview, wire.Encode(&wire.Empty{}))
		if err != nil {
			return err
		}
		for _, part := range parts {
			var some wire.SqlRowChanges
			if err := core.Decode(part, &some); err != nil {
				return err
			}
			for _, change := range some.Changes {
				changes = append(changes, rowChangeOf(change))
			}
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	return changes, nil
}

func rowChangeOf(change wire.SqlRowChange) RowChange {
	cells := func(values *[]wire.Cell) Row {
		if values == nil {
			return nil
		}
		row := make(Row, len(change.Columns))
		for i, column := range change.Columns {
			row[column] = (*values)[i]
		}
		return row
	}
	return RowChange{
		Table: change.Table, Key: change.Key, Op: RowOp(change.Op),
		Before: cells(change.Before), After: cells(change.After),
	}
}

// track keeps what a table's handle declares, which the next call tells the
// store: it then stands for every write of the table, whoever makes it.
func (db *DB) track(table wire.SqlTracked) {
	said, err := json.Marshal(table)
	if err != nil {
		return
	}
	db.mu.Lock()
	defer db.mu.Unlock()
	if !db.declared[string(said)] {
		if db.declared == nil {
			db.declared = map[string]bool{}
		}
		db.declared[string(said)] = true
		db.tracked = append(db.tracked, table)
	}
}

func (tx *Tx) track(table wire.SqlTracked) { tx.db.track(table) }

// tellTracked tells a connection what the database's tables declared since it
// was told last.
func (db *DB) tellTracked(ctx context.Context, c *core.Connection, handle uint64) error {
	db.mu.Lock()
	if db.toldTo != c {
		db.toldTo, db.told = c, 0
	}
	tables := db.tracked[db.told:]
	count := len(db.tracked)
	db.mu.Unlock()
	if len(tables) == 0 || !c.Knows(core.Track) {
		return nil
	}
	if _, err := c.Session.Call(ctx, wire.MethodSqlTrack, wire.Encode(&wire.SqlTrack{Handle: handle, Tables: tables})); err != nil {
		return err
	}
	db.mu.Lock()
	defer db.mu.Unlock()
	if db.toldTo == c {
		db.told = max(db.told, count)
	}
	return nil
}
