package sqldb_test

import (
	"errors"
	"reflect"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/sqldb"
)

const undoTasks = `create table tasks (
    id      integer primary key,
    list    integer not null,
    title   text not null,
    status  text not null default 'open',
    version integer not null default 0
);
create table tasks_past (
    id integer, list integer, title text, status text, version integer, changed_at integer,
    primary key (id, version)
);
insert into tasks (id, list, title) values (1, 4, 'Read'), (2, 4, 'Write'), (3, 5, 'Rest')`

type undoTask struct {
	ID      int64
	List    int64
	Title   string
	Status  string
	Version int64
}

// contract: SQL-60, SQL-62, SQL-63, SQL-65
func TestAnUndoTakesBackOneTransactionAndLeavesWhatOthersDidSince(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := ways.Must(sqldb.Open(ctx, store, "app", sqldb.MigrationFiles(map[string]string{"0001_tasks.sql": undoTasks})))
		var undo string
		err := db.Tx(ctx, func(tx *sqldb.Tx) (err error) {
			if undo, err = tx.Undoable(ctx, time.Hour); err != nil {
				return err
			}
			tasks := sqldb.OpenTable[undoTask](tx, "tasks", sqldb.Version("version"))
			_, err = tasks.Where(sqldb.Eq{"list": 4}).Update(ctx, sqldb.Set{"status": "done"})
			return err
		})
		if err != nil {
			t.Fatal(err)
		}
		tasks := sqldb.OpenTable[undoTask](db, "tasks", sqldb.Version("version"))
		ways.Must(tasks.Where(sqldb.Eq{"id": 1}).Update(ctx, sqldb.Set{"title": "Read on"}))
		exec(ctx, db, `update tasks set status = 'late' where id = 2`)

		if _, err := db.Undo(ctx, undo, sqldb.IfUnchanged()); !errors.Is(err, tinystore.ErrConflict) {
			t.Fatalf("all of it or none: %v", err)
		}
		back := ways.Must(db.Undo(ctx, undo))
		skipped := []sqldb.Skipped{{Table: "tasks", Key: []any{int64(2)}, Columns: []string{"status"}}}
		if back.Undone != 1 || back.Redo == "" || !reflect.DeepEqual(back.Skipped, skipped) {
			t.Fatalf("back %+v", back)
		}
		one, _, err := tasks.Where(sqldb.Eq{"id": 1}).One(ctx)
		if want := (undoTask{1, 4, "Read on", "open", 3}); err != nil || one != want {
			t.Fatalf("%+v, %v", one, err)
		}
		if again := ways.Must(db.Undo(ctx, undo)); !reflect.DeepEqual(again, sqldb.Undone{}) {
			t.Fatalf("a second undo changed %+v", again)
		}
		if redone := ways.Must(db.Undo(ctx, back.Redo)); redone.Undone != 1 {
			t.Fatalf("redone %+v", redone)
		}
		if _, err := db.Undo(ctx, "never"); !errors.Is(err, tinystore.ErrNotFound) {
			t.Fatalf("an id nobody gave: %v", err)
		}
	})
}

// contract: SQL-29, SQL-66
func TestAPreviewSaysEveryRowAndKeepsNone(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := ways.Must(sqldb.Open(ctx, store, "app", sqldb.MigrationFiles(map[string]string{"0001_tasks.sql": undoTasks})))
		changes := ways.Must(db.Preview(ctx, func(tx *sqldb.Tx) error {
			if _, err := tx.Exec(ctx, `update tasks set status = 'done' where id = 1`); err != nil {
				return err
			}
			_, err := tx.Exec(ctx, `delete from tasks where id = 3`)
			return err
		}))
		rest := sqldb.Row{"id": int64(3), "list": int64(5), "title": "Rest", "status": "open", "version": int64(0)}
		want := []sqldb.RowChange{
			{Table: "tasks", Key: []any{int64(1)}, Op: sqldb.RowUpdate, Before: sqldb.Row{"status": "open"}, After: sqldb.Row{"status": "done"}},
			{Table: "tasks", Key: []any{int64(3)}, Op: sqldb.RowDelete, Before: rest},
		}
		if !reflect.DeepEqual(changes, want) {
			t.Fatalf("changes %+v", changes)
		}
		if open := ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from tasks where status = 'open'`)); open != 3 {
			t.Fatalf("%d open", open)
		}

		history := sqldb.OpenTable[undoTask](db, "tasks", sqldb.Version("version"), sqldb.History{Table: "tasks_past"})
		exec(ctx, db, `update tasks set title = 'by hand' where id = 1`)
		if past := ways.Must(history.History(ctx, 1)); len(past) != 1 || past[0].Row.Title != "Read" {
			t.Fatalf("past %+v", past)
		}
	})
}
