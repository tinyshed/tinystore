package sqldb_test

import (
	"errors"
	"reflect"
	"strings"
	"testing"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/search"
	"tinyshed.org/tinystore/sqldb"
)

const visiblePages = `create table pages (
    id integer primary key, book integer not null, title text not null,
    closed integer not null default 0, deleted_at integer, version integer not null default 0
);
create table pages_history (
    id integer, book integer, title text, closed integer, deleted_at integer, version integer,
    changed_at integer not null, primary key (id, version)
);
create table notes (id integer primary key, page integer not null);
insert into pages (id, book, title, closed) values (1, 1, 'Limits', 0), (2, 1, 'Series', 0), (3, 1, 'Answers', 1)`

type visiblePage struct {
	ID        int64
	Book      int64
	Title     string
	Closed    int64
	DeletedAt *int64
	Version   int64
}

type viewer struct{ editor bool }

var reader, editor = viewer{false}, viewer{true}

// pagesSeen has a rule with an or of its own, which must widen nothing beside it.
func pagesSeen(db *sqldb.DB) *sqldb.VisibleTable[visiblePage, viewer] {
	table := sqldb.OpenTable[visiblePage](db, "pages", sqldb.Deleted("deleted_at"), sqldb.Version("version"), sqldb.History{Table: "pages_history"})
	return sqldb.Visible(table, func(who viewer) sqldb.Condition {
		if who.editor {
			return sqldb.SQL("1")
		}
		return sqldb.SQL("closed = ? or closed = ?", 0, -1)
	})
}

func idsOf(rows []visiblePage) []int64 {
	ids := []int64{}
	for _, row := range rows {
		ids = append(ids, row.ID)
	}
	return ids
}

func refusedFor(t *testing.T, err error, why string) {
	t.Helper()
	if !errors.Is(err, tinystore.ErrInvalid) || !strings.Contains(err.Error(), why) {
		t.Fatalf("%v, want invalid: %s", err, why)
	}
}

func seesIDs(t *testing.T, rows []visiblePage, want ...int64) {
	t.Helper()
	if got := idsOf(rows); !reflect.DeepEqual(got, want) {
		t.Fatalf("rows %v, want %v", got, want)
	}
}

// contract: SQL-81
func TestEveryReadForAViewerFindsWhatTheRuleShows(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := ways.Must(sqldb.Open(ctx, store, "app", sqldb.MigrationFiles(map[string]string{"0001_pages.sql": visiblePages})))
		pages := pagesSeen(db)
		mine := pages.For(reader)
		wide := mine.Where(sqldb.SQL("book = 1 or 1")).OrderBy("id", sqldb.Asc)
		seesIDs(t, ways.Must(wide.All(ctx)), 1, 2)
		if n := ways.Must(mine.Count(ctx)); n != 2 {
			t.Fatalf("%d counted", n)
		}
		var walked []visiblePage
		for row, err := range wide.Each(ctx) {
			if err != nil {
				t.Fatal(err)
			}
			walked = append(walked, row)
		}
		seesIDs(t, walked, 1, 2)
		seesIDs(t, ways.Must(wide.Live().Read(ctx)).Rows, 1, 2)
		if n := ways.Must(pages.For(editor).Count(ctx)) + ways.Must(pages.Unscoped().Count(ctx)); n != 6 {
			t.Fatalf("an editor and a job see %d", n)
		}

		exec(ctx, db, `insert into notes (id, page) values (1, 1), (3, 3)`)
		notes, on := sqldb.OpenTable[sqldb.Row](db, "notes"), "pages.id = notes.page"
		if n := ways.Must(notes.Join(mine, on).Count(ctx)); n != 1 {
			t.Fatalf("a join reads %d", n)
		}
		if n := ways.Must(notes.LeftJoin(mine, on).Where(sqldb.SQL("pages.id is null")).Count(ctx)); n != 1 {
			t.Fatalf("a left join misses %d", n)
		}
		for _, name := range []string{"pages", "Pages as p", "main.pages"} {
			_, err := notes.Join(name, "1").All(ctx)
			refusedFor(t, err, "by its name")
		}
		_, err := notes.Join(mine.Where(sqldb.Eq{"id": 1}), on).All(ctx)
		refusedFor(t, err, "say them in the query")
		_, err = notes.Join(pages, on).All(ctx)
		refusedFor(t, err, "a table's name or its handle")
	})
}

// contract: SQL-80
func TestARuleThatGivesNothingIsRefusedAndNeverEveryRow(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := ways.Must(sqldb.Open(ctx, store, "app", sqldb.MigrationFiles(map[string]string{"0001_pages.sql": visiblePages})))
		for _, nothing := range []sqldb.Condition{nil, sqldb.Eq{}, sqldb.SQL(""), sqldb.SQL(" \n")} {
			pages := sqldb.Visible(sqldb.OpenTable[visiblePage](db, "pages"), func(viewer) sqldb.Condition { return nothing }).For(reader)
			one := pages.Where(sqldb.Eq{"id": 1})
			_, read := pages.All(ctx)
			_, counted := pages.Count(ctx)
			_, updated := one.Update(ctx, sqldb.Set{"title": "x"})
			_, deleted := one.Delete(ctx)
			_, inserted := pages.Insert(ctx, visiblePage{ID: 9, Title: "x"})
			_, past := pages.History(ctx, 1)
			_, followed := one.Live().Read(ctx)
			for _, err := range []error{read, counted, updated, deleted, inserted, past, followed} {
				refusedFor(t, err, "it gave no SQL")
			}
		}
	})
}

// contract: SQL-82, SQL-83
func TestAWriteForAViewerLeavesARowTheyMayNotSee(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := ways.Must(sqldb.Open(ctx, store, "app", sqldb.MigrationFiles(map[string]string{"0001_pages.sql": visiblePages})))
		pages := pagesSeen(db)
		mine, all := pages.For(reader), pages.Unscoped()
		hidden, title := mine.Where(sqldb.Eq{"id": 3}), sqldb.Set{"title": "x"}
		written := []sqldb.Result{
			ways.Must(hidden.Update(ctx, title)),
			ways.Must(hidden.Update(ctx, title, sqldb.IfVersion(9))),
			ways.Must(hidden.Delete(ctx, sqldb.IfVersion(0))),
			ways.Must(hidden.WithDeleted().Purge(ctx)),
			ways.Must(mine.Upsert(ctx, visiblePage{ID: 3, Title: "x"}, sqldb.Conflict("id"), sqldb.Update("title"))),
		}
		ways.Must(all.Where(sqldb.Eq{"id": 3}).Delete(ctx))
		written = append(written, ways.Must(hidden.Restore(ctx)))
		for i, each := range written {
			if each.Changes != 0 {
				t.Fatalf("write %d changed a row its writer may not see", i)
			}
		}
		if _, err := mine.Where(sqldb.Eq{"id": 1}).Update(ctx, title, sqldb.IfVersion(9)); !errors.Is(err, tinystore.ErrConflict) {
			t.Fatalf("a row they see at another version: %v", err)
		}
		if row := ways.Must(mine.Insert(ctx, visiblePage{ID: 4, Title: "For the teacher", Closed: 1})); row.ID != 4 {
			t.Fatalf("an insert gave back %+v", row)
		}
		seesIDs(t, ways.Must(mine.OrderBy("id", sqldb.Asc).All(ctx)), 1, 2)

		closed := all.Where(sqldb.Eq{"id": 4})
		ways.Must(closed.Update(ctx, sqldb.Set{"title": "Open", "closed": 0}))
		ways.Must(closed.Update(ctx, sqldb.Set{"title": "Better"}))
		past := ways.Must(mine.History(ctx, 4))
		if len(past) != 1 || past[0].Row.Title != "Open" || len(ways.Must(all.History(ctx, 4))) != 2 {
			t.Fatalf("the versions a viewer might have seen: %+v", past)
		}
	})
}

// contract: SQL-84
func TestATableInATransactionAndAPagesCursorKeepTheRule(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := ways.Must(sqldb.Open(ctx, store, "app", sqldb.MigrationFiles(map[string]string{"0001_pages.sql": visiblePages})))
		pages := pagesSeen(db)
		err := db.Tx(ctx, func(tx *sqldb.Tx) error {
			mine := pages.In(tx).For(reader)
			ways.Must(mine.Insert(ctx, visiblePage{ID: 4, Title: "Inside"}))
			if n := ways.Must(mine.Count(ctx)); n != 3 {
				t.Errorf("inside, %d", n)
			}
			if done := ways.Must(pages.For(reader).In(tx).Where(sqldb.SQL("id in (1, 3)")).Delete(ctx)); done.Changes != 1 {
				t.Errorf("deleted %d", done.Changes)
			}
			_, err := sqldb.OpenTable[sqldb.Row](tx, "notes").Join("pages", "1").All(ctx)
			refusedFor(t, err, "by its name")
			return nil
		})
		if err != nil {
			t.Fatal(err)
		}
		if n := ways.Must(pages.Unscoped().WithDeleted().Count(ctx)); n != 4 {
			t.Fatalf("a delete in the transaction marks: %d left", n)
		}
		other := ways.Must(sqldb.Open(ctx, store, "other"))
		_ = other.Tx(ctx, func(tx *sqldb.Tx) error {
			_, err := pages.In(tx).Unscoped().All(ctx)
			refusedFor(t, err, "another database")
			return nil
		})

		clock := 0
		timed := sqldb.Visible(sqldb.OpenTable[visiblePage](db, "pages"), func(viewer) sqldb.Condition {
			clock++
			return sqldb.SQL("closed <= ?", clock)
		})
		first := ways.Must(timed.For(reader).OrderBy("id", sqldb.Asc).List(ctx, sqldb.Limit(2)))
		second := ways.Must(timed.For(reader).OrderBy("id", sqldb.Asc).List(ctx, sqldb.Limit(2), sqldb.After(first.Next)))
		seesIDs(t, second.Items, 3, 4)
	})
}

// contract: SQL-81
func TestASearchOfATablesIndexKeepsToAViewersQuery(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := ways.Must(sqldb.Open(ctx, store, "app", sqldb.MigrationFiles(map[string]string{"0001_pages.sql": visiblePages})))
		index := ways.Must(search.OpenIndex[visiblePage](db, "pages_search", search.Table("pages"), search.Fields{"title": 1}))
		if err := index.Ready(ctx); err != nil {
			t.Fatal(err)
		}
		for who, hits := range map[viewer]int{reader: 0, editor: 1} {
			ids := sqldb.Select[sqldb.Row](pagesSeen(db).For(who), "id")
			if found := ways.Must(index.Search(ctx, "answers", search.Where{"id": ids})); len(found.Hits) != hits {
				t.Fatalf("%+v finds %d", who, len(found.Hits))
			}
		}
	})
}
