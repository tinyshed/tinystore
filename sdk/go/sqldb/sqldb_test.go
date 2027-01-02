package sqldb_test

import (
	"context"
	"errors"
	"fmt"
	"math"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"testing"
	"testing/fstest"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/jobs"
	"tinyshed.org/tinystore/kv"
	"tinyshed.org/tinystore/records"
	"tinyshed.org/tinystore/sqldb"
)

const notesTable = `create table notes (
    id         text primary key,
    author_id  integer not null,
    title      text not null,
    done       integer not null default 0 check (done in (0, 1)),
    tags       text not null default '[]' check (json_valid(tags)),
    created_at integer not null default 0,
    raw        blob
) strict`

type Note struct {
	ID        string
	AuthorID  int64
	Title     string
	Done      bool
	Tags      []string
	CreatedAt time.Time
	Raw       []byte
}

func app(t *testing.T, store *tinystore.Store) *sqldb.DB {
	t.Helper()
	migrations := fstest.MapFS{"0001_notes.sql": {Data: []byte(notesTable)}}
	return ways.Must(sqldb.Open(context.Background(), store, "app", sqldb.Migrations(migrations)))
}

func is(t *testing.T, err error, kind error) {
	t.Helper()
	if !errors.Is(err, kind) {
		t.Fatalf("got %v, want %v", err, kind)
	}
}

func TestAWriteReturnsOnceItIsDurableAndTheVerbsSayWhatComesBack(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		written := ways.Must(db.Exec(ctx, `insert into notes (id, author_id, title) values (?, ?, ?)`, "n1", 42, "Buy milk"))
		if written.Changes != 1 {
			t.Fatalf("written %+v", written)
		}
		ways.Must(db.Exec(ctx, `insert into notes (id, author_id, title) values (?, ?, ?)`, "n2", 42, "Call mom"))
		mine := ways.Must(sqldb.All[Note](ctx, db, `select * from notes where author_id = ? order by id`, 42))
		if len(mine) != 2 || mine[0].Title != "Buy milk" || mine[1].Title != "Call mom" {
			t.Fatalf("mine %+v", mine)
		}
		if _, found := ways.Must2(sqldb.One[sqldb.Row](ctx, db, `select * from notes where id = ?`, "none")); found {
			t.Fatal("no row is none")
		}
		if ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from notes`)) != 2 {
			t.Fatal("two notes")
		}
		done, found := ways.Must2(sqldb.One[Note](ctx, db, `update notes set done = 1 where id = ? returning *`, "n1"))
		if !found || !done.Done {
			t.Fatalf("done %+v", done)
		}
		_, _, err := sqldb.One[sqldb.Row](ctx, db, `update notes set done = 1 returning id`)
		is(t, err, tinystore.ErrInvalid)
		var count int64
		for note, err := range sqldb.Each[Note](ctx, db, `select * from notes order by id`) {
			if err != nil {
				t.Fatal(err)
			}
			count++
			if note.AuthorID != 42 {
				t.Fatalf("note %+v", note)
			}
		}
		if count != 2 {
			t.Fatalf("each read %d", count)
		}
	})
}

// contract: SQL-13
func TestEachReadsRowsAPartAtATimeAsTheServerReadsThem(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		ways.Must(db.Exec(ctx, `create table big (id integer primary key, data blob not null)`))
		ways.Must(db.Exec(ctx, `with recursive n(i) as (select 1 union all select i + 1 from n where i < 280)
			insert into big (id, data) select i, zeroblob(262144) from n`))
		type Big struct {
			ID   int64
			Data []byte
		}
		// All reads them whole too: the store's memory alone bounds a call's rows.
		if all := ways.Must(sqldb.All[Big](ctx, db, `select id, data from big`)); len(all) != 280 {
			t.Fatalf("all read %d rows", len(all))
		}

		var rows, bytes int64
		for row, err := range sqldb.OpenTable[Big](db, "big").OrderBy("id", sqldb.Asc).Each(ctx) {
			if err != nil {
				t.Fatal(err)
			}
			rows++
			if row.ID != rows {
				t.Fatalf("row %d after %d", row.ID, rows-1)
			}
			bytes += int64(len(row.Data))
		}
		if rows != 280 || bytes != 280*262144 {
			t.Fatalf("each read %d rows of %d bytes", rows, bytes)
		}
		var raw int64
		for row, err := range sqldb.Each[Big](ctx, db, `select id, data from big`) {
			if err != nil {
				t.Fatal(err)
			}
			raw += int64(len(row.Data))
		}
		if raw != 280*262144 {
			t.Fatalf("each read %d bytes", raw)
		}
	})
}

// rowsOf70MiB is 70 MiB of rows, 256 KiB each.
const rowsOf70MiB = `with recursive n(i) as (select 1 union all select i + 1 from n where i < 280)
	select i, zeroblob(262144) as data from n`

type sized struct {
	I    int64
	Data []byte
}

type sizedColumns struct {
	I    []int64
	Data [][]byte
}

// limitOf is what a limit error says of its bound: its name, what the call
// wanted and the bound.
func limitOf(t *testing.T, err error) (string, int64, int64) {
	t.Helper()
	var e *tinystore.Error
	if !errors.As(err, &e) || !errors.Is(err, tinystore.ErrLimit) {
		t.Fatalf("got %v, want a limit", err)
	}
	return e.Limit, e.Wanted, e.Bound
}

func TestAQueryReadsRowsPast64MiBWholeAndOneRowPastAMessageIsALimit(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		// The store's memory alone bounds a call's rows, 256 MiB here, 1 GiB a
		// server on the network holds: 64 MiB were once the most a call read.
		if rows := ways.Must(sqldb.All[sized](ctx, db, rowsOf70MiB)); len(rows) != 280 {
			t.Fatalf("all read %d rows", len(rows))
		}
		columns := ways.Must(sqldb.Columns[sizedColumns](ctx, db, rowsOf70MiB))
		if len(columns.Data) != 280 {
			t.Fatalf("columns read %d rows", len(columns.Data))
		}
		// a row is sent in one part of a message, whatever the store's memory holds
		_, err := sqldb.All[[]byte](ctx, db, `select zeroblob(70 * 1024 * 1024)`)
		if limit, wanted, _ := limitOf(t, err); limit != "row bytes" || wanted <= 70<<20 {
			t.Fatalf("got %v, want a row past one message", err)
		}
	})
}

// contract: ERR-05
func TestRowsPastTheStoresMemoryAreALimitThatNamesIt(t *testing.T) {
	// A remote server keeps the memory it was started with.
	opens := []struct {
		name  string
		ready bool
		opts  []tinystore.Option
	}{
		{"the core in this process", ways.Library() != "", []tinystore.Option{tinystore.Library(ways.Library())}},
		{"a private child", ways.Binary() != "", []tinystore.Option{tinystore.Private(), tinystore.Binary(ways.Binary())}},
		{"a sidecar", ways.Binary() != "", []tinystore.Option{tinystore.Idle(time.Millisecond), tinystore.Binary(ways.Binary())}},
	}
	for _, way := range opens {
		t.Run(way.name, func(t *testing.T) {
			if !way.ready {
				t.Skip("not built here")
			}
			defer ways.Recover(t)
			ctx := context.Background()
			dir := t.TempDir()
			store := ways.Must(tinystore.Open(ctx, dir, append(way.opts, tinystore.Memory(16<<20))...))
			defer func() {
				_ = store.Close()
				// a sidecar takes SERVE away before it lets go of the store's files
				ways.Until(t, func() bool { _, err := os.Stat(filepath.Join(dir, "server", "SERVE")); return err != nil })
			}()
			db := ways.Must(sqldb.Open(ctx, store, "app"))
			// The store's memory alone bounds a call's rows: All, Columns and a
			// transaction's reads hold them of it as they are read, and 70 MiB of
			// rows pass a store of 16 MiB, though no bound of their own.
			reads := map[string]func() error{
				"all": func() error { _, err := sqldb.All[sized](ctx, db, rowsOf70MiB); return err },
				"columns": func() error {
					_, err := sqldb.Columns[sizedColumns](ctx, db, rowsOf70MiB)
					return err
				},
				"a transaction's": func() error {
					return db.Tx(ctx, func(tx *sqldb.Tx) error { _, err := sqldb.All[sized](ctx, tx, rowsOf70MiB); return err })
				},
			}
			for name, read := range reads {
				err := read()
				if limit, wanted, bound := limitOf(t, err); limit != "store memory" || bound != 16<<20 || wanted <= 16<<20 {
					t.Fatalf("%s: got %v, want the store's memory", name, err)
				}
			}
			ids := `with recursive n(i) as (select 1 union all select i + 1 from n where i < 280) select i from n`
			if rows := ways.Must(sqldb.All[int64](ctx, db, ids)); len(rows) != 280 {
				t.Fatalf("all read %d ids", len(rows))
			}
		})
	}
}

func TestAKeyAlreadyHeldIsAConflictNamingTheDatabaseAndTheConstraint(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		ways.Must(db.Exec(ctx, `insert into notes (id, author_id, title) values ('k1', 1, 'a')`))
		_, err := db.Exec(ctx, `insert into notes (id, author_id, title) values ('k1', 1, 'b')`)
		var e *tinystore.Error
		if !errors.As(err, &e) || e.Kind != tinystore.Conflict || !strings.Contains(err.Error(), "sql app") {
			t.Fatalf("got %v", err)
		}
		if e.Constraint == nil || e.Constraint.Kind != "primaryKey" || e.Constraint.Table != "notes" || e.Constraint.Columns[0] != "id" {
			t.Fatalf("constraint %+v", e.Constraint)
		}
		err = db.Tx(ctx, func(tx *sqldb.Tx) error {
			_, err := tx.Exec(ctx, `insert into notes (id, author_id, title, done) values ('k2', 1, 'b', 7)`)
			return err
		})
		if !errors.As(err, &e) || e.Kind != tinystore.Invalid || e.Constraint == nil || e.Constraint.Kind != "check" {
			t.Fatalf("got %v", err)
		}
	})
}

func TestABatchWritesAllOfItsStatementsOrNone(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		ways.Must(0, db.Batch(ctx,
			sqldb.SQL(`insert into notes (id, author_id, title) values (?, 7, 'a')`, "b1"),
			sqldb.SQL(`insert into notes (id, author_id, title) values (?, ?, ?)`, "b2", 7, "b")))
		err := db.Batch(ctx,
			sqldb.SQL(`insert into notes (id, author_id, title) values ('b3', 7, 'c')`),
			sqldb.SQL(`insert into notes (id, author_id, title) values ('b1', 7, 'taken')`))
		is(t, err, tinystore.ErrConflict)
		if ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from notes where author_id = 7`)) != 2 {
			t.Fatal("a batch writes all or none")
		}
		for _, text := range []string{"attach database 'other.db' as other", "commit", "pragma query_only = off"} {
			_, err := sqldb.All[sqldb.Row](ctx, db, text)
			is(t, err, tinystore.ErrInvalid)
			_, err = db.Exec(ctx, text)
			is(t, err, tinystore.ErrInvalid)
		}
	})
}

type Title struct {
	Title string
}

func TestATransactionSeesItsOwnWritesCommitsAndRollsBackAnError(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		var titles []Title
		ways.Must(0, db.Tx(ctx, func(tx *sqldb.Tx) error {
			if _, err := tx.Exec(ctx, `insert into notes (id, author_id, title) values ('t1', 9, 'a')`); err != nil {
				return err
			}
			if _, err := tx.Exec(ctx, `insert into notes (id, author_id, title) values ('t1', 9, 'b')`); !errors.Is(err, tinystore.ErrConflict) {
				t.Errorf("a taken key is a conflict, inside the transaction too: %v", err)
			}
			var err error
			titles, err = sqldb.All[Title](ctx, tx, `select title from notes where author_id = 9`)
			return err
		}))
		if len(titles) != 1 || titles[0].Title != "a" {
			t.Fatalf("titles %+v", titles)
		}
		soldOut := errors.New("sold out")
		err := db.Tx(ctx, func(tx *sqldb.Tx) error {
			if _, err := tx.Exec(ctx, `delete from notes where author_id = 9`); err != nil {
				return err
			}
			return soldOut
		})
		if !errors.Is(err, soldOut) {
			t.Fatalf("got %v", err)
		}
		if ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from notes where author_id = 9`)) != 1 {
			t.Fatal("an error rolls back")
		}
	})
}

// contract: SQL-14
func TestAReadInATransactionCarriesTheRowsItCarriesOutsideOnePastOneAnswer(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		ways.Must(db.Exec(ctx, `with recursive n(i) as (select 1 union all select i + 1 from n where i < 20000)
			insert into notes (id, author_id, title) select printf('tx%05d', i), 14, printf('%0200d', i) from n`))
		const read = `select id, author_id, title from notes where author_id = 14 order by id`
		outside := ways.Must(sqldb.All[Note](ctx, db, read))
		var inside []Note
		ways.Must(0, db.Tx(ctx, func(tx *sqldb.Tx) error {
			var err error
			if inside, err = sqldb.All[Note](ctx, tx, read); err != nil {
				return err
			}
			_, err = tx.Exec(ctx, `delete from notes where author_id = 14`)
			return err
		}))
		if len(inside) != 20000 || !slices.EqualFunc(inside, outside, func(a, b Note) bool { return a.ID == b.ID && a.Title == b.Title }) {
			t.Fatalf("%d rows inside, %d outside", len(inside), len(outside))
		}
		if ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from notes where author_id = 14`)) != 0 {
			t.Fatal("the transaction committed its delete")
		}
	})
}

func TestTransactionsPastTheThreadsOfTheStoreWaitTheirTurnAndTheOneHoldingTheWriterGoesOn(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		other := ways.Must(sqldb.Open(ctx, store, "other"))
		gate := make(chan struct{})
		holding := make(chan error, 1)
		go func() {
			holding <- db.Tx(ctx, func(tx *sqldb.Tx) error {
				if _, err := tx.Exec(ctx, `insert into notes (id, author_id, title) values ('turn-0', 1, 'held')`); err != nil {
					return err
				}
				<-gate
				// another database's query runs on one of the store's threads, while the others wait for the writer
				_, err := sqldb.Scalar[int64](ctx, other, `select 1`)
				return err
			})
		}()
		waiting := make(chan error, 40)
		for n := 1; n <= 40; n++ {
			go func() {
				waiting <- db.Tx(ctx, func(tx *sqldb.Tx) error {
					_, err := tx.Exec(ctx, `insert into notes (id, author_id, title) values (?, 1, 'waited')`, fmt.Sprintf("turn-%d", n))
					return err
				})
			}()
		}
		// time for every transaction to reach the store before the one holding the writer goes on
		time.Sleep(100 * time.Millisecond)
		close(gate)
		if err := <-holding; err != nil {
			t.Fatalf("the transaction holding the writer: %v", err)
		}
		for range 40 {
			if err := <-waiting; err != nil {
				t.Fatalf("a transaction that waited its turn: %v", err)
			}
		}
		if count := ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from notes where id like 'turn-%'`)); count != 41 {
			t.Fatalf("%d transactions committed", count)
		}
	})
}

func TestAValueGoesAsSQLiteKeepsItAndOneItWouldChangeIsRefused(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		raw := []byte{0, 255, 7}
		at := time.Date(2026, 10, 10, 12, 0, 0, 123_000_000, time.UTC)
		ways.Must(db.Exec(ctx, `insert into notes (id, author_id, title, done, tags, created_at, raw) values (?, ?, ?, ?, ?, ?, ?)`,
			"v1", int64(1)<<60, "x", true, sqldb.JSON([]string{"home"}), at, raw))
		kept, _ := ways.Must2(sqldb.One[sqldb.Row](ctx, db, `select * from notes where id = ?`, "v1"))
		if kept["author_id"] != int64(1)<<60 || kept["done"] != int64(1) || kept["tags"] != `["home"]` || kept["created_at"] != int64(1791633600123) {
			t.Fatalf("kept %v", kept)
		}
		typed, _ := ways.Must2(sqldb.One[Note](ctx, db, `select * from notes where id = ?`, "v1"))
		if !typed.Done || len(typed.Tags) != 1 || !typed.CreatedAt.Equal(at) || string(typed.Raw) != string(raw) {
			t.Fatalf("typed %+v", typed)
		}
		for _, refused := range []any{[]string{"a"}, map[string]int{"a": 1}, uint64(math.MaxUint64), math.NaN()} {
			_, err := sqldb.All[sqldb.Row](ctx, db, `select ?`, refused)
			is(t, err, tinystore.ErrInvalid)
		}
		_, err := sqldb.All[sqldb.Row](ctx, db, `select ?, ?`, 1)
		is(t, err, tinystore.ErrInvalid)
		for _, n := range []int64{0, 127, -33, 65_536, 1 << 53, math.MinInt64, math.MaxInt64} {
			if ways.Must(sqldb.Scalar[int64](ctx, db, `select ?`, n)) != n {
				t.Fatalf("%d does not come back", n)
			}
		}
	})
}

type Samples struct {
	TS     []int64
	CPU    []*float64
	Hits   []*int64
	Host   []*string
	Raw    [][]byte
	Either []float64
}

func TestAStatementGivesByItsColumnsWhatItGivesByItsRows(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		ways.Must(db.Exec(ctx, `create table samples (ts integer not null, cpu real, hits integer, host text, raw blob) strict`))
		ways.Must(0, db.Batch(ctx,
			sqldb.SQL(`insert into samples values (?, ?, ?, ?, ?)`, 1000, 0.5, 7, "a", []byte{1}),
			sqldb.SQL(`insert into samples values (?, ?, ?, ?, ?)`, 2000, nil, nil, nil, nil),
			sqldb.SQL(`insert into samples values (?, ?, ?, ?, ?)`, 3000, 2.5, 9, "c", nil)))
		cols := ways.Must(sqldb.Columns[Samples](ctx, db, `select ts, cpu, hits, host, raw, coalesce(cpu, 0) as either from samples order by ts`))
		if fmt.Sprint(cols.TS) != "[1000 2000 3000]" || cols.CPU[1] != nil || *cols.CPU[2] != 2.5 || cols.Hits[1] != nil || *cols.Host[0] != "a" {
			t.Fatalf("columns %+v", cols)
		}
		if string(cols.Raw[0]) != "\x01" || cols.Raw[1] != nil || fmt.Sprint(cols.Either) != "[0.5 0 2.5]" {
			t.Fatalf("columns %+v", cols)
		}
		_, err := sqldb.Columns[Samples](ctx, db, `select ts, ts from samples`)
		is(t, err, tinystore.ErrInvalid)
		big := ways.Must(sqldb.Columns[struct{ I []int64 }](ctx, db, `with recursive n(i) as (select 1 union all select i + 1 from n where i < ?) select i from n`, 150_000))
		if len(big.I) != 150_000 || big.I[149_999] != 150_000 {
			t.Fatalf("a column past one message is whole: %d", len(big.I))
		}
	})
}

// contract: SQL-28
func TestAReaderJoinsTwoDatabasesByTheirNamesAndWritesToNeither(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		lms := ways.Must(sqldb.Open(ctx, store, "lms"))
		university := ways.Must(sqldb.Open(ctx, store, "university"))
		ways.Must(lms.Exec(ctx, `create table enrolments (user_id integer, course_id integer) strict`))
		ways.Must(university.Exec(ctx, `create table courses (id integer primary key, title text) strict`))
		ways.Must(university.Exec(ctx, `insert into courses values (1, 'Algebra'), (2, 'Physics')`))
		ways.Must(lms.Exec(ctx, `insert into enrolments values (7, 2), (7, 1), (8, 1)`))
		both := ways.Must(sqldb.OpenReader(ctx, store, lms, university))
		statement := `select c.title from lms.enrolments e join university.courses c on c.id = e.course_id
			where e.user_id = ? order by c.title`
		if titles := ways.Must(sqldb.All[string](ctx, both, statement, 7)); !slices.Equal(titles, []string{"Algebra", "Physics"}) {
			t.Fatalf("titles %v", titles)
		}
		if columns := ways.Must(sqldb.Describe(ctx, both, statement)); !slices.Equal(shown(columns), []string{"title TEXT true university.courses.title"}) {
			t.Fatalf("columns %v", shown(columns))
		}
		type titles struct{ Title []string }
		if columns := ways.Must(sqldb.Columns[titles](ctx, both, statement, 8)); !slices.Equal(columns.Title, []string{"Algebra"}) {
			t.Fatalf("columns %+v", columns)
		}
		walked := 0
		for _, err := range sqldb.Each[string](ctx, both, statement, 7) {
			if err != nil {
				t.Fatal(err)
			}
			walked++
		}
		if walked != 2 {
			t.Fatalf("walked %d rows", walked)
		}
		_, err := sqldb.All[int64](ctx, both, `delete from lms.enrolments returning user_id`)
		is(t, err, tinystore.ErrInvalid)
		if !strings.Contains(err.Error(), "only reads") {
			t.Fatalf("a write through a reader: %v", err)
		}
		if left := ways.Must(sqldb.Scalar[int64](ctx, lms, `select count(*) from enrolments`)); left != 3 {
			t.Fatalf("%d enrolments left", left)
		}
	})
}

// shown is each column as a line: its name, its type, whether null, and its
// table's own column.
func shown(columns []sqldb.Column) []string {
	lines := make([]string, len(columns))
	for i, column := range columns {
		nullable := "unsaid"
		if column.Nullable != nil {
			nullable = strconv.FormatBool(*column.Nullable)
		}
		lines[i] = fmt.Sprintf("%s %s %s %s.%s", column.Name, column.Type, nullable, column.Table, column.Column)
	}
	return lines
}

// contract: SQL-16, SQL-38
func TestDescribeNamesTheColumnsOfAStatementThatAnswersNoRowInItsOrder(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		statement := `select title, id, length(title) as size from notes where author_id = ?`
		columns := shown(ways.Must(sqldb.Describe(ctx, db, statement)))
		want := []string{"title TEXT false notes.title", "id TEXT false notes.id", "size  false ."}
		if !slices.Equal(columns, want) {
			t.Fatalf("columns %q, want %q", columns, want)
		}
		joined := `select n.title as heading, max(n.id) as last, ? as given from notes n`
		if columns := shown(ways.Must(sqldb.Describe(ctx, db, joined))); !slices.Equal(columns, []string{
			"heading TEXT true notes.title", "last  true .", "given  unsaid .",
		}) {
			t.Fatalf("over no rows, columns %q", columns)
		}
		if rows := ways.Must(sqldb.All[map[string]any](ctx, db, statement, 7)); len(rows) != 0 {
			t.Fatalf("rows %v", rows)
		}
		if again := shown(ways.Must(sqldb.Describe(ctx, db, statement, 7))); !slices.Equal(again, want) {
			t.Fatalf("with its value, columns %q", again)
		}
		_, err := sqldb.Describe(ctx, db, `delete from notes returning id`)
		is(t, err, tinystore.ErrInvalid)
		_, err = sqldb.Describe(ctx, db, `select titel from notes`)
		is(t, err, tinystore.ErrInvalid)
		if !strings.Contains(err.Error(), "no such column: titel") {
			t.Fatalf("a mistyped column: %v", err)
		}
	})
}

type Work struct {
	CourseID int64
	ID       string
	Title    string
	Grade    *float64
}

// contract: SQL-17, SQL-20
func TestAMirrorAnswersWhatWasAddedChangedAndGoneAndItsGuardWritesNothing(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		ways.Must(db.Exec(ctx, `create table works (course_id integer, id text, title text, grade real, gone_at integer, primary key (course_id, id))`))
		works := sqldb.OpenMirror[Work](db, "works", sqldb.MirrorOptions{Key: []string{"course_id", "id"}, Gone: "gone_at", ChangeOn: []string{"grade"}})
		grade := func(g float64) *float64 { return &g }
		work := func(id string, g *float64, title string) Work {
			return Work{CourseID: 1, ID: id, Title: title, Grade: g}
		}
		scope := map[string]any{"course_id": 1}
		first := ways.Must(works.Replace(ctx, scope, []Work{work("a", grade(4), "Essay"), work("b", nil, "Quiz"), work("c", grade(3), "Lab")}))
		if len(first.Added) != 3 || first.Same != 0 || first.Suspect {
			t.Fatalf("first %+v", first)
		}
		diff := ways.Must(works.Replace(ctx, scope, []Work{work("a", grade(4), "Essay (v2)"), work("b", grade(5), "Quiz"), work("d", nil, "Exam")}))
		if len(diff.Added) != 1 || diff.Added[0].After.ID != "d" || len(diff.Gone) != 1 || diff.Gone[0].ID != "c" || diff.Same != 1 {
			t.Fatalf("diff %+v", diff)
		}
		if len(diff.Changed) != 1 || diff.Changed[0].Before.Grade != nil || *diff.Changed[0].After.Grade != 5 {
			t.Fatalf("changed %+v", diff.Changed)
		}
		held := ways.Must(works.Replace(ctx, scope, nil, sqldb.MinKept(0.5)))
		if !held.Suspect || len(held.Gone) != 3 {
			t.Fatalf("held %+v", held)
		}
		if live := ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from works where gone_at is null`)); live != 3 {
			t.Fatalf("a suspect answer wrote: %d live", live)
		}
		upserted := ways.Must(works.Upsert(ctx, []Work{work("e", grade(1), "New")}))
		if len(upserted.Added) != 1 || len(upserted.Gone) != 0 {
			t.Fatalf("upserted %+v", upserted)
		}
		_, err := works.Replace(ctx, map[string]any{"course_id": 2}, []Work{work("a", grade(4), "Essay")})
		is(t, err, tinystore.ErrInvalid)
		if !strings.Contains(err.Error(), `sql app: mirror works: row (course_id 1, id "a")`) {
			t.Fatalf("outside the scope: %v", err)
		}
	})
}

type Price struct {
	Shop  int64
	Sku   string
	Price int64
}

// prices is a mirror whose shop 1 holds a, b and c.
func prices(t *testing.T, db *sqldb.DB) *sqldb.Mirror[Price] {
	t.Helper()
	ctx := context.Background()
	ways.Must(db.Exec(ctx, `create table prices (shop integer, sku text, price integer, gone_at integer, primary key (shop, sku))`))
	mirror := sqldb.OpenMirror[Price](db, "prices", sqldb.MirrorOptions{Key: []string{"shop", "sku"}, Gone: "gone_at"})
	ways.Must(mirror.Replace(ctx, map[string]any{"shop": 1}, []Price{{1, "a", 10}, {1, "b", 10}, {1, "c", 10}}))
	return mirror
}

// contract: SQL-51
func TestADiffWritesNothingAndIfSameWritesTheDifferenceItShowedOrNone(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		mirror, scope := prices(t, db), map[string]any{"shop": 1}
		ways.Must(mirror.Replace(ctx, scope, []Price{{1, "a", 10}, {1, "b", 10}})) // c is marked gone
		list := []Price{{1, "a", 11}, {1, "c", 12}, {1, "d", 10}}
		plan := ways.Must(mirror.Diff(ctx, scope, list))
		if len(plan.Added) != 2 || plan.Added[0].Before != nil || plan.Added[1].Before == nil || *plan.Added[1].Before != (Price{1, "c", 10}) {
			t.Fatalf("added %+v", plan.Added)
		}
		if len(plan.Changed) != 1 || len(plan.Gone) != 1 || !ways.Must(mirror.Diff(ctx, scope, nil, sqldb.MinKept(0.5))).Suspect {
			t.Fatalf("plan %+v", plan)
		}
		most := func() int64 { return ways.Must(sqldb.Scalar[int64](ctx, db, `select max(price) from prices`)) }
		ways.Must(db.Exec(ctx, `update prices set price = 9 where sku = 'b'`))
		_, err := mirror.Replace(ctx, scope, list, sqldb.IfSame(plan.Tag))
		is(t, err, tinystore.ErrConflict)
		if most() != 10 {
			t.Fatal("a diff, or a conflict, wrote")
		}
		tag := ways.Must(mirror.Diff(ctx, scope, list)).Tag
		if done := ways.Must(mirror.Replace(ctx, scope, list, sqldb.IfSame(tag))); done.Tag != tag || most() != 12 {
			t.Fatalf("done %+v", done)
		}
	})
}

// contract: SQL-52
func TestAnUpsertMarksTheKeysItIsGivenGoneInTheSameWrite(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		mirror := prices(t, app(t, store))
		diff := ways.Must(mirror.Upsert(ctx, []Price{{1, "a", 11}}, sqldb.Gone([]map[string]any{{"shop": 1, "sku": "b"}}), sqldb.Gone([][]any{{1, "c"}, {1, "never"}})))
		if len(diff.Changed) != 1 || len(diff.Gone) != 2 || diff.Gone[1].Sku != "c" {
			t.Fatalf("diff %+v", diff)
		}
		_, err := mirror.Upsert(ctx, []Price{{1, "a", 10}}, sqldb.Gone([]Price{{1, "a", 10}}))
		is(t, err, tinystore.ErrInvalid)
		_, err = mirror.Upsert(ctx, nil, sqldb.Gone([]map[string]any{{"shop": 1}}))
		if err == nil || !strings.Contains(err.Error(), `gone key 1: it carries no column "sku" of the key`) {
			t.Fatalf("a key that lacks a column: %v", err)
		}
	})
}

// contract: SQL-50
func TestAMirrorInATransactionCommitsWithItsRowsWhateverItsListWeighs(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		mirror, scope := prices(t, db), map[string]any{"shop": 1}
		live := func() int64 {
			return ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from prices where gone_at is null`))
		}
		stop := errors.New("stop")
		err := db.Tx(ctx, func(tx *sqldb.Tx) error {
			ways.Must(mirror.In(tx).Replace(ctx, scope, nil))
			return stop
		})
		if !errors.Is(err, stop) || live() != 3 {
			t.Fatalf("rolled back: %v, %d live", err, live())
		}
		many := make([]Price, 20_000) // ~4 MB, past one DATA
		for n := range many {
			many[n] = Price{1, fmt.Sprintf("%d:%s", n, strings.Repeat("x", 160)), 10}
		}
		ways.Must(0, db.Tx(ctx, func(tx *sqldb.Tx) error {
			in := mirror.In(tx)
			plan, err := in.Diff(ctx, scope, many)
			if err != nil {
				return err
			}
			diff, err := in.Replace(ctx, scope, many, sqldb.IfSame(plan.Tag))
			if err != nil {
				return err
			}
			if len(diff.Added) != 20_000 || len(diff.Gone) != 3 {
				return fmt.Errorf("%d added, %d gone", len(diff.Added), len(diff.Gone))
			}
			_, err = in.Upsert(ctx, nil, sqldb.Gone(many[1:]))
			return err
		}))
		if live() != 1 {
			t.Fatalf("%d live", live())
		}
	})
}

type Item struct {
	ID       string
	CourseID int64
	Name     string
}

// contract: SQL-26
func TestAReplacePastOneMessageGoesInPartsAndARunWritesOnlyAtItsCommit(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		ways.Must(db.Exec(ctx, `create table items (id text primary key, course_id integer not null, name text not null)`))
		items := sqldb.OpenMirror[Item](db, "items", sqldb.MirrorOptions{Key: []string{"id"}})
		item := func(n int, name ...string) Item {
			it := Item{ID: fmt.Sprintf("a:%d", n), CourseID: 1, Name: fmt.Sprintf("Lecture %d: %s", n, strings.Repeat("x", 160))}
			if len(name) > 0 {
				it.Name = name[0]
			}
			return it
		}
		rows := make([]Item, 20_000)
		for n := range rows {
			rows[n] = item(n)
		}
		scope := map[string]any{"course_id": 1}
		count := func() int64 { return ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from items`)) }

		first := ways.Must(items.Replace(ctx, scope, rows)) // ~4 MB, past one 2 MiB message
		if len(first.Added) != 20_000 || len(first.Gone) != 0 || first.Added[19_999].After != item(19_999) {
			t.Fatalf("first: %d added, %d gone", len(first.Added), len(first.Gone))
		}
		again := ways.Must(items.Replace(ctx, scope, rows[1:]))
		if again.Same != 19_999 || len(again.Gone) != 1 || again.Gone[0] != item(0) {
			t.Fatalf("again: %d same, gone %v", again.Same, again.Gone)
		}

		run := items.Begin(scope)
		defer func() { _ = run.Close(ctx) }()
		ways.Must(0, run.Add(ctx, rows[:2]))
		ways.Must(0, run.Add(ctx, []Item{item(2, "renamed")}))
		if n := count(); n != 19_999 {
			t.Fatalf("a part wrote the table: %d rows", n)
		}
		diff := ways.Must(run.Commit(ctx))
		if len(diff.Added) != 1 || diff.Added[0].After != item(0) {
			t.Fatalf("added %v", diff.Added)
		}
		if len(diff.Changed) != 1 || diff.Changed[0].Before != item(2) || diff.Changed[0].After != item(2, "renamed") {
			t.Fatalf("changed %v", diff.Changed)
		}
		if diff.Same != 1 || len(diff.Gone) != 19_997 {
			t.Fatalf("%d same, %d gone", diff.Same, len(diff.Gone))
		}
		err := run.Add(ctx, []Item{item(3)})
		is(t, err, tinystore.ErrInvalid)
		if !strings.Contains(err.Error(), "the run is committed or closed: begin another") {
			t.Fatalf("after the commit: %v", err)
		}

		closed := items.Begin(scope)
		ways.Must(0, closed.Add(ctx, []Item{item(9)}))
		ways.Must(0, closed.Close(ctx))
		if n := count(); n != 3 {
			t.Fatalf("a run closed wrote: %d rows", n)
		}
		_, err = closed.Commit(ctx)
		is(t, err, tinystore.ErrInvalid)
	})
}

func TestATableInsertsUpdatesAndDeletesWhatItsConditionSays(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		notes := sqldb.OpenTable[Note](db, "notes")
		at := time.UnixMilli(1_791_547_200_123).UTC()
		note := ways.Must(notes.Insert(ctx, Note{ID: "tb1", AuthorID: 5, Title: "Buy milk", Tags: []string{"home"}, CreatedAt: at}))
		if note.ID != "tb1" || note.Done || !note.CreatedAt.Equal(at) || note.Tags[0] != "home" {
			t.Fatalf("note %+v", note)
		}
		two := ways.Must(notes.InsertMany(ctx, []Note{
			{ID: "tb2", AuthorID: 5, Title: "Call mom", Done: true, Tags: []string{}, CreatedAt: at},
			{ID: "tb3", AuthorID: 5, Title: "Read", Tags: []string{"books"}, CreatedAt: at},
		}))
		if len(two) != 2 || !two[0].Done || two[1].Done {
			t.Fatalf("two %+v", two)
		}
		if ways.Must(notes.Where(sqldb.Eq{"author_id": 5, "done": false}).Count(ctx)) != 2 {
			t.Fatal("two not done")
		}
		titles := ways.Must(sqldb.Select[Title](notes.Where(sqldb.Eq{"author_id": 5}).OrderBy("id", sqldb.Desc), "title").All(ctx))
		if len(titles) != 3 || titles[0].Title != "Read" {
			t.Fatalf("titles %+v", titles)
		}
		_, err := notes.Insert(ctx, Note{ID: "tb1", AuthorID: 5, Title: "again", CreatedAt: at})
		is(t, err, tinystore.ErrConflict)
		var seen []Note
		for row, err := range notes.Where(sqldb.Eq{"author_id": 5}).Where(sqldb.Has("tags", "home")).Each(ctx) {
			if err != nil {
				t.Fatal(err)
			}
			seen = append(seen, row)
		}
		if len(seen) != 1 || seen[0].ID != "tb1" {
			t.Fatalf("seen %+v", seen)
		}
		updated := ways.Must(notes.Where(sqldb.Eq{"id": "tb1"}).Update(ctx, sqldb.Set{"done": true, "title": sqldb.SQL("title || '!'")}))
		changed, _ := ways.Must2(notes.Where(sqldb.Eq{"id": "tb1"}).One(ctx))
		if updated.Changes != 1 || !changed.Done || changed.Title != "Buy milk!" {
			t.Fatalf("changed %+v", changed)
		}
		_, err = notes.Delete(ctx)
		is(t, err, tinystore.ErrInvalid)
		_, err = notes.Where(sqldb.And()).Update(ctx, sqldb.Set{"title": "x"})
		is(t, err, tinystore.ErrInvalid)
		if ways.Must(notes.Where(sqldb.Eq{"author_id": 5, "done": true}).Delete(ctx)).Changes != 2 {
			t.Fatal("the done notes are deleted")
		}
		made := ways.Must(notes.Upsert(ctx, Note{ID: "up1", AuthorID: 1, Title: "mine", Tags: []string{}}, sqldb.Conflict("id"), sqldb.Update("title"), sqldb.Where(sqldb.Eq{"author_id": 1})))
		stolen := ways.Must(notes.Upsert(ctx, Note{ID: "up1", AuthorID: 2, Title: "stolen", Tags: []string{}}, sqldb.Conflict("id"), sqldb.Update("title"), sqldb.Where(sqldb.Eq{"author_id": 2})))
		kept, _ := ways.Must2(notes.Where(sqldb.Eq{"id": "up1"}).One(ctx))
		if made.Changes != 1 || stolen.Changes != 0 || kept.Title != "mine" {
			t.Fatalf("made %+v stolen %+v kept %+v", made, stolen, kept)
		}
	})
}

// contract: SQL-15
func TestAnUpsertOfRowsWritesEveryRowOrNoneInOneStatement(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		notes := sqldb.OpenTable[Note](db, "notes")
		row := func(id string, author int64, title string) Note {
			return Note{ID: id, AuthorID: author, Title: title, Tags: []string{}}
		}
		mine := []sqldb.UpsertOption{sqldb.Conflict("id"), sqldb.Update("title"), sqldb.Where(sqldb.Eq{"author_id": 1})}
		ways.Must(notes.InsertMany(ctx, []Note{row("ul1", 1, "mine"), row("ul2", 2, "theirs")}))
		written := ways.Must(notes.UpsertMany(ctx, []Note{row("ul1", 1, "still mine"), row("ul2", 1, "stolen"), row("ul3", 1, "new")}, mine...))
		kept, _ := ways.Must2(notes.Where(sqldb.Eq{"id": "ul2"}).One(ctx))
		if written.Changes != 2 || kept.Title != "theirs" {
			t.Fatalf("written %+v kept %+v", written, kept)
		}
		ways.Must(db.Exec(ctx, `create trigger no_ul5 before insert on notes when new.id = 'ul5' begin select raise(abort, 'no'); end`))
		_, err := notes.UpsertMany(ctx, []Note{row("ul4", 1, "a"), row("ul5", 1, "b")}, mine...)
		is(t, err, tinystore.ErrInvalid)
		if _, found := ways.Must2(notes.Where(sqldb.Eq{"id": "ul4"}).One(ctx)); found {
			t.Fatal("one statement: none of its rows")
		}
		if none := ways.Must(notes.UpsertMany(ctx, nil, mine...)); none.Changes != 0 {
			t.Fatalf("none %+v", none)
		}
		_, err = notes.UpsertMany(ctx, []Note{row("ul6", 1, "a")}, sqldb.Conflict("id"))
		if !errors.Is(err, tinystore.ErrInvalid) || !strings.Contains(err.Error(), "the columns its update sets") {
			t.Fatalf("got %v", err)
		}
	})
}

func TestAPageReadsAfterTheLastRowOfTheOneBeforeAndOnlyItsOwnQuery(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		notes := sqldb.OpenTable[Note](db, "notes")
		for n := range 5 {
			ways.Must(notes.Insert(ctx, Note{ID: fmt.Sprintf("pg%d", n), AuthorID: 8, Title: fmt.Sprint(n), Tags: []string{}, CreatedAt: time.Unix(int64(1+n/2), 0)}))
		}
		newest := notes.Where(sqldb.Eq{"author_id": 8}).OrderBy("created_at", sqldb.Desc).OrderBy("id", sqldb.Desc)
		first := ways.Must(newest.List(ctx, sqldb.Limit(2)))
		second := ways.Must(newest.List(ctx, sqldb.Limit(2), sqldb.After(first.Next)))
		third := ways.Must(newest.List(ctx, sqldb.Limit(2), sqldb.After(second.Next)))
		var ids []string
		for _, page := range []tinystore.Page[Note]{first, second, third} {
			for _, row := range page.Items {
				ids = append(ids, row.ID)
			}
		}
		if strings.Join(ids, ",") != "pg4,pg3,pg2,pg1,pg0" || third.Next != "" {
			t.Fatalf("ids %v next %q", ids, third.Next)
		}
		other := notes.Where(sqldb.Eq{"author_id": 9}).OrderBy("created_at", sqldb.Desc).OrderBy("id", sqldb.Desc)
		_, err := other.List(ctx, sqldb.Limit(2), sqldb.After(first.Next))
		is(t, err, tinystore.ErrInvalid)
	})
}

func TestPagesReadOnPastANullAndAnInfinityInTheirOrder(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := ways.Must(sqldb.Open(ctx, store, "shop", sqldb.MigrationFiles(map[string]string{
			"0001_orders.sql": "create table orders (id integer primary key, shipped_at integer, total real)",
		})))
		ways.Must(db.Exec(ctx, `insert into orders values (1, null, 1.0), (2, null, 9e999), (3, null, -9e999),
			(4, 10, 2.0), (5, 20, 9e999)`))
		type Order struct {
			ID int64
		}
		orders := sqldb.OpenTable[Order](db, "orders")
		paged := func(query *sqldb.Query[Order]) string {
			var ids []string
			var after []sqldb.ListOption
			for {
				page := ways.Must(query.List(ctx, append(after, sqldb.Limit(2))...))
				for _, row := range page.Items {
					ids = append(ids, fmt.Sprint(row.ID))
				}
				if page.Next == "" {
					return strings.Join(ids, ",")
				}
				after = []sqldb.ListOption{sqldb.After(page.Next)}
			}
		}
		for _, each := range []struct {
			query *sqldb.Query[Order]
			want  string
		}{
			{orders.OrderBy("shipped_at", sqldb.Asc).OrderBy("id", sqldb.Asc), "1,2,3,4,5"},
			{orders.OrderBy("shipped_at", sqldb.Desc).OrderBy("id", sqldb.Desc), "5,4,3,2,1"},
			{orders.OrderBy("total", sqldb.Asc).OrderBy("id", sqldb.Asc), "3,1,4,2,5"},
		} {
			if got := paged(each.query); got != each.want {
				t.Fatalf("pages read %s, want %s", got, each.want)
			}
		}
	})
}

// contract: SQL-27
func TestPagesByAnOrderRowsShareGiveEveryRowOnceAndAUniqueOrderSkipsNonePastARowGone(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := ways.Must(sqldb.Open(ctx, store, "shop", sqldb.MigrationFiles(map[string]string{
			"0001_orders.sql": "create table orders (id integer primary key, shipped_at integer, weight)",
		})))
		// shipped_at: two nulls, five of 10, one of 20, three of 30; weight: an integer and the real that equals it
		ways.Must(db.Exec(ctx, `insert into orders values (1, null, 1), (2, null, 1.0), (3, 10, 1), (4, 10, 1.0), (5, 10, 2),
			(6, 10, 2.0), (7, 10, 2), (8, 20, 3), (9, 30, 3.0), (10, 30, 4), (11, 30, 4.5)`))
		type Order struct {
			ID int64
		}
		orders := sqldb.OpenTable[Order](db, "orders")
		ids := func(rows []Order) []int64 {
			out := make([]int64, len(rows))
			for i, row := range rows {
				out[i] = row.ID
			}
			return out
		}
		paged := func(query *sqldb.Query[Order], limit int) ([]int64, int) {
			var read []int64
			opts := []sqldb.ListOption{sqldb.Limit(limit)}
			for pages := 1; ; pages++ {
				page := ways.Must(query.List(ctx, opts...))
				read = append(read, ids(page.Items)...)
				if page.Next == "" {
					return read, pages
				}
				opts = []sqldb.ListOption{sqldb.Limit(limit), sqldb.After(page.Next)}
			}
		}
		for _, column := range []string{"shipped_at", "weight"} {
			for _, direction := range []sqldb.Direction{sqldb.Asc, sqldb.Desc} {
				query := orders.OrderBy(column, direction)
				whole := ids(ways.Must(query.All(ctx)))
				for limit := 1; limit <= 12; limit++ {
					read, pages := paged(query, limit)
					if !slices.Equal(read, whole) {
						t.Fatalf("%s %s, pages of %d: read %v, want %v", column, direction, limit, read, whole)
					}
					if want := (11 + limit - 1) / limit; pages != want {
						t.Fatalf("%s %s, pages of %d: %d pages, want %d: a page has a next only when a row follows it", column, direction, limit, pages, want)
					}
				}
			}
		}
		// by a unique column a page starts past its cursor's row, though that row is gone
		byID := orders.OrderBy("id", sqldb.Asc)
		first := ways.Must(byID.List(ctx, sqldb.Limit(2)))
		ways.Must(db.Exec(ctx, "delete from orders where id = 2"))
		second := ways.Must(byID.List(ctx, sqldb.Limit(2), sqldb.After(first.Next)))
		if got := ids(second.Items); !slices.Equal(got, []int64{3, 4}) {
			t.Fatalf("second page %v, want [3 4]", got)
		}
	})
}

type Post struct {
	ID    int64
	Title string
	Score *float64
	Big   *int64
	Raw   []byte
	Done  bool
}

type Author struct {
	ID    int64
	Name  string
	Posts []Post
}

func TestAJoinASubqueryAndAnIncludedQueryGiveEachRowItsRows(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := ways.Must(sqldb.Open(ctx, store, "included", sqldb.MigrationFiles(map[string]string{
			"0001_included.sql": `create table authors (id integer primary key, name text not null, active integer not null default 1) strict;
			create table posts (id integer primary key, author_id integer not null, title text not null,
				score real, big integer, raw blob, done integer not null default 0) strict;`,
		})))
		odd := "it's, (odd)\x00 \"text\""
		ways.Must(db.Exec(ctx, `insert into authors (id, name, active) values (1, 'ann', 1), (2, 'bob', 0), (3, 'eve', 1)`))
		ways.Must(db.Exec(ctx, `insert into posts (id, author_id, title, score, big, raw, done) values
			(1, 1, 'first', ?, ?, ?, 1), (2, 1, ?, 1e308, null, null, 0), (3, 1, 'third', null, -5, x'', 0),
			(4, 2, 'only', 2.5, 7, null, 1)`, 0.1+0.2, int64(1)<<60+1, []byte{0, 255, 39}, odd))
		joined := ways.Must(sqldb.OpenTable[sqldb.Row](db, "posts as p").Join("authors as a", "a.id = p.author_id").Where(sqldb.Eq{"a.active": 1}).OrderBy("p.id", sqldb.Asc).All(ctx))
		if len(joined) != 3 || joined[0]["title"] != "first" {
			t.Fatalf("joined %v", joined)
		}
		written := sqldb.Select[sqldb.Row](sqldb.OpenTable[sqldb.Row](db, "posts as p"), "1").Where(sqldb.SQL("p.author_id = a.id"))
		writers := ways.Must(sqldb.OpenTable[Author](db, "authors as a").Where(sqldb.SQL("exists ?", written)).OrderBy("name", sqldb.Asc).All(ctx))
		if len(writers) != 2 || writers[1].Name != "bob" {
			t.Fatalf("writers %+v", writers)
		}
		latest := sqldb.Select[Post](sqldb.OpenTable[Post](db, "posts as p"), "p.id, p.title, p.score, p.big, p.raw, p.done").
			Where(sqldb.SQL("p.author_id = a.id")).OrderBy("p.id", sqldb.Desc).Limit(2)
		authors := ways.Must(sqldb.OpenTable[Author](db, "authors as a").Include("posts", latest).OrderBy("a.id", sqldb.Asc).All(ctx))
		if len(authors) != 3 || len(authors[0].Posts) != 2 || len(authors[1].Posts) != 1 || len(authors[2].Posts) != 0 {
			t.Fatalf("authors %+v", authors)
		}
		third, second := authors[0].Posts[0], authors[0].Posts[1]
		if second.ID != 2 || second.Title != odd || *second.Score != 1e308 || second.Big != nil || second.Raw != nil {
			t.Fatalf("second %+v", second)
		}
		if third.Score != nil || *third.Big != -5 || third.Raw == nil || len(third.Raw) != 0 {
			t.Fatalf("third %+v", third)
		}
		ann, _ := ways.Must2(sqldb.OpenTable[Author](db, "authors as a").Include("posts", latest.Limit(3)).Where(sqldb.Eq{"a.id": 1}).One(ctx))
		first := ann.Posts[2]
		if *first.Score != 0.1+0.2 || *first.Big != int64(1)<<60+1 || string(first.Raw) != "\x00\xff'" || !first.Done {
			t.Fatalf("first %+v", first)
		}
		_, err := sqldb.OpenTable[Author](db, "authors as a").Include("posts", sqldb.OpenTable[Post](db, "posts as p").Limit(1)).All(ctx)
		is(t, err, tinystore.ErrInvalid)
	})
}

// contract: KV-14
func TestAnUpdateOfABucketTheDatabaseKeepsKeepsBothChangesAndRunsInsideItsTransaction(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		carts := ways.Must(kv.OpenBucket[[]string](db, "carts"))
		add := func(item string) func([]string, bool) ([]string, bool) {
			return func(cart []string, _ bool) ([]string, bool) { return append(cart, item), true }
		}
		var both sync.WaitGroup
		for _, item := range []string{"tea", "milk"} {
			both.Go(func() {
				if _, _, err := carts.Update(ctx, "ann", add(item)); err != nil {
					t.Error(err)
				}
			})
		}
		both.Wait()
		ways.Must(0, db.Tx(ctx, func(tx *sqldb.Tx) error {
			cart, _, err := carts.In(tx).Update(ctx, "ann", add("bread"))
			if err == nil && len(cart) != 3 {
				err = fmt.Errorf("cart %v", cart)
			}
			return err
		}))
		if cart, _ := ways.Must2(carts.Get(ctx, "ann")); len(cart) != 3 || !slices.Contains(cart, "tea") || !slices.Contains(cart, "milk") {
			t.Fatalf("cart %v", cart)
		}
	})
}

func TestABucketAndAQueueOpenedFromTheDatabaseCommitWithItsRows(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		sessions := ways.Must(kv.OpenBucket[map[string]string](db, "sessions"))
		emails := ways.Must(jobs.OpenQueue[map[string]string](db, "emails"))
		ways.Must(0, sessions.Set(ctx, "t-0", map[string]string{"user": "ann"}))
		declined := errors.New("declined")
		err := db.Tx(ctx, func(tx *sqldb.Tx) error {
			if _, err := tx.Exec(ctx, `insert into notes (id, author_id, title) values ('q1', 5, 'a')`); err != nil {
				return err
			}
			if err := sessions.In(tx).Set(ctx, "t-1", map[string]string{"user": "bob"}); err != nil {
				return err
			}
			if added, err := emails.In(tx).Add(ctx, map[string]string{"note": "q1"}, jobs.ID("q1")); err != nil || !added {
				return fmt.Errorf("add: %v %v", added, err)
			}
			if got, _, err := sessions.In(tx).Get(ctx, "t-1"); err != nil || got["user"] != "bob" {
				return fmt.Errorf("a read in the transaction sees its write: %v %v", got, err)
			}
			if job, found, err := emails.In(tx).Get(ctx, "q1"); err != nil || !found || job.State != jobs.StateWaiting {
				return fmt.Errorf("job %+v %v %v", job, found, err)
			}
			return declined
		})
		if !errors.Is(err, declined) {
			t.Fatalf("got %v", err)
		}
		if ways.Must(sessions.Has(ctx, "t-1")) {
			t.Fatal("a rolled back write is gone")
		}
		if _, found := ways.Must2(emails.Get(ctx, "q1")); found {
			t.Fatal("a rolled back job is gone")
		}
		ways.Must(0, db.Tx(ctx, func(tx *sqldb.Tx) error {
			if err := sessions.In(tx).Set(ctx, "t-1", map[string]string{"user": "bob"}); err != nil {
				return err
			}
			_, err := emails.In(tx).Add(ctx, map[string]string{"note": "q1"}, jobs.ID("q1"))
			return err
		}))
		if got, _ := ways.Must2(sessions.Get(ctx, "t-1")); got["user"] != "bob" {
			t.Fatal("a committed write stays")
		}
		elsewhere := ways.Must(kv.OpenBucket[int64](store, "sessions"))
		err = db.Tx(ctx, func(tx *sqldb.Tx) error { return elsewhere.In(tx).Set(ctx, "k", 1) })
		is(t, err, tinystore.ErrInvalid)
		err = store.Tx(ctx, func(tx *tinystore.Tx) error { return sessions.In(tx).Set(ctx, "k", map[string]string{}) })
		is(t, err, tinystore.ErrInvalid)
		err = db.Tx(ctx, func(tx *sqldb.Tx) error {
			late, err := kv.OpenBucket[int64](db, "late")
			if err != nil {
				return err
			}
			return late.In(tx).Set(ctx, "k", 1)
		})
		if !errors.Is(err, tinystore.ErrInvalid) || !strings.Contains(err.Error(), "(reason tx/new-handle)") {
			t.Fatalf("a bucket made after the transaction began is refused: %v", err)
		}
	})
}

// contract: JOB-02
func TestABatchWritesItsStatementsAndAQueuesAddsTogetherOrNoneOfThem(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		indexing := ways.Must(jobs.OpenQueue[map[string]string](db, "indexing"))
		insert := func(id string) sqldb.Statement {
			return sqldb.SQL(`insert into notes (id, author_id, title) values (?, 13, 'a')`, id)
		}
		ways.Must(0, db.Batch(ctx, insert("j1"), indexing.Adding(map[string]string{"note": "j1"}, jobs.ID("j1"))))
		if job, found := ways.Must2(indexing.Get(ctx, "j1")); !found || job.Value["note"] != "j1" {
			t.Fatalf("the job commits with the row: %+v %v", job, found)
		}

		err := db.Batch(ctx, indexing.Adding(map[string]string{"note": "j2"}, jobs.ID("j2")), insert("j1"))
		is(t, err, tinystore.ErrConflict)
		if _, found := ways.Must2(indexing.Get(ctx, "j2")); found {
			t.Fatal("the job rolled back with the batch")
		}

		inJobs := ways.Must(jobs.OpenQueue[map[string]string](store, "indexing"))
		err = db.Batch(ctx, insert("j3"), inJobs.Adding(map[string]string{"note": "j3"}))
		if !errors.Is(err, tinystore.ErrInvalid) || !strings.Contains(err.Error(), "kept in jobs.db, outside this batch of sql app") {
			t.Fatalf("a queue of jobs.db is refused: %v", err)
		}
		_, err = sqldb.All[sqldb.Row](ctx, db, `select * from notes where ?`, indexing.Adding(map[string]string{}))
		is(t, err, tinystore.ErrInvalid)
		if ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from notes where author_id = 13`)) != 1 {
			t.Fatal("a refused batch writes nothing")
		}
	})
}

// contract: REC-13
func TestAStreamOpenedThroughTheDatabaseAppendsWithItsTransactionAndItsBatchOrNever(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := app(t, store)
		audit := ways.Must(records.OpenEvents(db, "notes-audit"))
		inRecords := ways.Must(records.OpenEvents(store, "notes-audit"))
		streamed := func() []string {
			page := ways.Must(inRecords.List(ctx, records.Query{}))
			ids := make([]string, len(page.Items))
			for i, event := range page.Items {
				ids[i] = event.ID
			}
			return ids
		}
		insert := func(tx *sqldb.Tx, id string) error {
			_, err := tx.Exec(ctx, `insert into notes (id, author_id, title) values (?, 21, 'a')`, id)
			return err
		}
		err := db.Tx(ctx, func(tx *sqldb.Tx) error {
			if err := insert(tx, "e1"); err != nil {
				return err
			}
			if kept, err := audit.In(tx).Append(ctx, "note.added", map[string]string{"note": "e1"}, records.ID("e0")); !kept || err != nil {
				t.Fatalf("kept for the commit: %v %v", kept, err)
			}
			return insert(tx, "e1")
		})
		is(t, err, tinystore.ErrConflict)
		if ids := streamed(); len(ids) != 0 {
			t.Fatalf("a rolled back event reached the stream: %v", ids)
		}

		ways.Must(0, db.Tx(ctx, func(tx *sqldb.Tx) error {
			if err := insert(tx, "e1"); err != nil {
				return err
			}
			if kept, err := audit.In(tx).Append(ctx, "note.added", map[string]string{"note": "e1"}, records.ID("e1")); !kept || err != nil {
				t.Fatalf("kept for the commit: %v %v", kept, err)
			}
			if again, err := audit.In(tx).Append(ctx, "note.added", nil, records.ID("e1")); again || err != nil {
				t.Fatalf("an id the transaction holds: %v %v", again, err)
			}
			return nil
		}))
		if ids := streamed(); !slices.Equal(ids, []string{"e1"}) {
			t.Fatalf("in the stream when db.Tx returned: %v", ids)
		}

		ways.Must(0, db.Batch(ctx, sqldb.SQL(`insert into notes (id, author_id, title) values ('e2', 21, 'b')`),
			audit.Appending("note.added", map[string]string{"note": "e2"}, records.ID("e2"))))
		if ids := streamed(); !slices.Equal(ids, []string{"e1", "e2"}) {
			t.Fatalf("in the stream when db.Batch returned: %v", ids)
		}
		err = db.Batch(ctx, inRecords.Appending("never", nil))
		if !errors.Is(err, tinystore.ErrInvalid) || !strings.Contains(err.Error(), "kept in records.db, outside this batch of sql app") {
			t.Fatalf("a stream opened on the store is refused: %v", err)
		}
		if count := ways.Must(audit.Count(ctx, records.Query{})); count != 2 {
			t.Fatalf("%d events", count)
		}
	})
}

// contract: JOB-02
func TestAWorkerRunsAJobItsBatchAddedOnceTheBatchCommits(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx, cancel := context.WithCancel(context.Background())
		db := app(t, store)
		sent := ways.Must(jobs.OpenQueue[map[string]string](db, "batched"))
		seen := make(chan string, 1)
		done := make(chan error, 1)
		go func() {
			done <- sent.Work(ctx, func(_ context.Context, email map[string]string, _ *jobs.Run) error {
				seen <- email["note"]
				return nil
			})
		}()
		ways.Must(0, db.Batch(ctx, sqldb.SQL(`insert into notes (id, author_id, title) values ('w2', 14, 'a')`),
			sent.Adding(map[string]string{"note": "w2"})))
		select {
		case note := <-seen:
			if note != "w2" {
				t.Fatalf("ran %q", note)
			}
		case <-time.After(10 * time.Second):
			t.Fatal("the worker slept past the commit")
		}
		cancel()
		if err := <-done; err != nil {
			t.Fatalf("work: %v", err)
		}
	})
}

func TestADatabaseOpensWithoutMigrationsAndRefusesOneChangedAfterItWasApplied(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		app(t, store)
		scratch := ways.Must(sqldb.Open(ctx, store, "scratch"))
		if ways.Must(sqldb.Scalar[int64](ctx, scratch, `select 1`)) != 1 {
			t.Fatal("a database without migrations opens as it is")
		}
		_, err := sqldb.Open(ctx, store, "app", sqldb.MigrationFiles(map[string]string{"0001_notes.sql": notesTable + ";"}))
		if !errors.Is(err, tinystore.ErrInvalid) || !strings.Contains(err.Error(), "0001_notes.sql changed after it was applied") {
			t.Fatalf("got %v", err)
		}
	})
}

// contract: WIRE-10
func TestQueriesWhoseContextEndsStopOnTheServer(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		db := app(t, store)
		// more queries of minutes than the server has threads and the file readers
		const slow = `with recursive c(x) as (select 1 union all select x + 1 from c where x < 1000000000) select count(*) from c`
		visit, leave := context.WithCancel(context.Background())
		panels := make(chan error, 20)
		for range 20 {
			go func() {
				_, err := sqldb.Scalar[int64](visit, db, slow)
				panels <- err
			}()
		}
		time.Sleep(100 * time.Millisecond)
		leave()
		for range 20 {
			if err := <-panels; !errors.Is(err, context.Canceled) {
				t.Fatalf("a query its context cancelled: %v", err)
			}
		}
		timed, done := context.WithTimeout(context.Background(), 100*time.Millisecond)
		defer done()
		if _, err := sqldb.Scalar[int64](timed, db, slow); !errors.Is(err, context.DeadlineExceeded) {
			t.Fatalf("a query past its context's deadline: %v", err)
		}
		started := time.Now()
		if ways.Must(sqldb.Scalar[int64](context.Background(), db, `select 1`)) != 1 {
			t.Fatal("select 1")
		}
		if waited := time.Since(started); waited > 2*time.Second {
			t.Fatalf("the next query waited %v", waited)
		}
	})
}

const tasksTable = `create table tasks (
    id         integer primary key,
    title      text not null,
    deleted_at integer,
    version    integer not null default 0
) strict`

type Task struct {
	ID        int64
	Title     string
	DeletedAt *int64
	Version   int64
}

func sp(t *testing.T, store *tinystore.Store) *sqldb.DB {
	t.Helper()
	migrations := fstest.MapFS{"0001_tasks.sql": {Data: []byte(tasksTable)}}
	return ways.Must(sqldb.Open(context.Background(), store, "sp", sqldb.Migrations(migrations)))
}

func titles(tasks []Task) []string {
	out := make([]string, len(tasks))
	for i, task := range tasks {
		out[i] = task.Title
	}
	return out
}

// contract: SQL-21, SQL-23, SQL-24
func TestASecondWriterFromTheOldVersionIsRefusedAndADeletedRowIsGoneFromTheHandle(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := sp(t, store)
		tasks := sqldb.OpenTable[Task](db, "tasks", sqldb.Deleted("deleted_at"), sqldb.Version("version"))
		ways.Must(tasks.Insert(ctx, Task{ID: 1, Title: "first"}))
		one := tasks.Where(sqldb.Eq{"id": 1})
		seen, _ := ways.Must2(one.One(ctx))
		if done := ways.Must(one.Update(ctx, sqldb.Set{"title": "from a"}, sqldb.IfVersion(seen.Version))); done.Changes != 1 {
			t.Fatalf("a %+v", done)
		}
		_, err := one.Update(ctx, sqldb.Set{"title": "from b"}, sqldb.IfVersion(seen.Version))
		is(t, err, tinystore.ErrConflict)
		if err.Error() != "sql sp: table tasks: the row is at version 1, not 0" {
			t.Fatalf("b %v", err)
		}
		if got, _ := ways.Must2(one.One(ctx)); got.Title != "from a" {
			t.Fatalf("b wrote %+v", got)
		}

		if done := ways.Must(one.Delete(ctx)); done.Changes != 1 {
			t.Fatalf("delete %+v", done)
		}
		if n := ways.Must(tasks.Count(ctx)); n != 0 {
			t.Fatalf("count %d", n)
		}
		if _, found := ways.Must2(one.One(ctx)); found {
			t.Fatal("a deleted row is gone from the handle")
		}
		marked, _ := ways.Must2(tasks.WithDeleted().Where(sqldb.Eq{"id": 1}).One(ctx))
		if marked.Version != 2 || marked.DeletedAt == nil {
			t.Fatalf("marked %+v", marked)
		}
		if done := ways.Must(one.Restore(ctx)); done.Changes != 1 {
			t.Fatalf("restore %+v", done)
		}
		if got, _ := ways.Must2(one.One(ctx)); got.Version != 3 {
			t.Fatalf("restored %+v", got)
		}
		if n := ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from tasks`)); n != 1 {
			t.Fatalf("by hand %d", n)
		}
	})
}

// contract: SQL-21, SQL-22
func TestEveryCallOfAHandleWithADeletedColumnPassesTheMarkedRowsByUnlessAsked(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := sp(t, store)
		tasks := sqldb.OpenTable[Task](db, "tasks", sqldb.Deleted("deleted_at"))
		ways.Must(tasks.InsertMany(ctx, []Task{{ID: 1, Title: "a"}, {ID: 2, Title: "b"}, {ID: 3, Title: "c"}}))
		two := tasks.Where(sqldb.Eq{"id": 2})
		if first, again := ways.Must(two.Delete(ctx)), ways.Must(two.Delete(ctx)); first.Changes != 1 || again.Changes != 0 {
			t.Fatalf("deletes %+v %+v", first, again)
		}
		byID := tasks.OrderBy("id", sqldb.Asc)
		if got := titles(ways.Must(byID.All(ctx))); !slices.Equal(got, []string{"a", "c"}) {
			t.Fatalf("all %v", got)
		}
		if page := ways.Must(byID.List(ctx, sqldb.Limit(10))); !slices.Equal(titles(page.Items), []string{"a", "c"}) {
			t.Fatalf("list %+v", page)
		}
		var walked []Task
		for row, err := range byID.Each(ctx) {
			walked = append(walked, ways.Must(row, err))
		}
		if !slices.Equal(titles(walked), []string{"a", "c"}) {
			t.Fatalf("each %v", walked)
		}
		positive := sqldb.SQL("id > ?", 0)
		if done := ways.Must(tasks.Where(positive).Update(ctx, sqldb.Set{"title": "x"})); done.Changes != 2 {
			t.Fatalf("update %+v", done)
		}
		if done := ways.Must(two.Update(ctx, sqldb.Set{"title": "x"})); done.Changes != 0 {
			t.Fatalf("update of a marked row %+v", done)
		}
		if got := titles(ways.Must(tasks.DeletedOnly().All(ctx))); !slices.Equal(got, []string{"b"}) {
			t.Fatalf("deleted only %v", got)
		}
		if n := ways.Must(tasks.WithDeleted().Count(ctx)); n != 3 {
			t.Fatalf("with deleted %d", n)
		}

		_, err := tasks.Where(positive).Purge(ctx)
		is(t, err, tinystore.ErrInvalid)
		if !strings.Contains(err.Error(), "sql sp: table tasks: a purge deletes for good") {
			t.Fatalf("live %v", err)
		}
		if done := ways.Must(tasks.DeletedOnly().Where(positive).Purge(ctx)); done.Changes != 1 {
			t.Fatalf("purge %+v", done)
		}
		ways.Must(tasks.Where(sqldb.Eq{"id": 3}).Delete(ctx))
		if done := ways.Must(tasks.WithDeleted().Where(positive).Purge(ctx)); done.Changes != 2 {
			t.Fatalf("purge of both %+v", done)
		}
		_, err = sqldb.OpenTable[Task](db, "tasks").WithDeleted().All(ctx)
		is(t, err, tinystore.ErrInvalid)
	})
}

// contract: SQL-21, SQL-24
func TestAnInsertStartsARowAtVersion0AndAMarkedRowKeepsItsKeyFromAnInsert(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := sp(t, store)
		tasks := sqldb.OpenTable[Task](db, "tasks", sqldb.Deleted("deleted_at"), sqldb.Version("version"))
		if got := ways.Must(tasks.Insert(ctx, Task{ID: 1, Title: "a", Version: 7})); got.Version != 0 {
			t.Fatalf("insert %+v", got)
		}
		ways.Must(tasks.Upsert(ctx, Task{ID: 2, Title: "b", Version: 5}, sqldb.Conflict("id"), sqldb.Update("title")))
		if got, _ := ways.Must2(tasks.Where(sqldb.Eq{"id": 2}).One(ctx)); got.Version != 0 {
			t.Fatalf("an upsert's insert %+v", got)
		}
		ways.Must(tasks.Where(sqldb.Eq{"id": 1}).Delete(ctx))
		_, err := tasks.Insert(ctx, Task{ID: 1, Title: "again"})
		is(t, err, tinystore.ErrConflict)
		ways.Must(tasks.Upsert(ctx, Task{ID: 1, Title: "again"}, sqldb.Conflict("id"), sqldb.Update("title")))
		if back, _ := ways.Must2(tasks.Where(sqldb.Eq{"id": 1}).One(ctx)); back.Title != "again" || back.DeletedAt != nil {
			t.Fatalf("back %+v", back)
		}
	})
}

// contract: SQL-23, SQL-24
func TestAnUpsertOntoAMarkedRowBringsItBackAndAnIfVersionWritesEveryRowOrNone(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := sp(t, store)
		tasks := sqldb.OpenTable[Task](db, "tasks", sqldb.Deleted("deleted_at"), sqldb.Version("version"))
		ways.Must(tasks.InsertMany(ctx, []Task{{ID: 1, Title: "a"}, {ID: 2, Title: "b"}}))
		ways.Must(tasks.Where(sqldb.Eq{"id": 1}).Delete(ctx))
		ways.Must(tasks.Upsert(ctx, Task{ID: 1, Title: "back"}, sqldb.Conflict("id"), sqldb.Update("title")))
		if back, _ := ways.Must2(tasks.Where(sqldb.Eq{"id": 1}).One(ctx)); back.Title != "back" || back.DeletedAt != nil || back.Version != 2 {
			t.Fatalf("back %+v", back)
		}
		_, err := tasks.Upsert(ctx, Task{ID: 1, Title: "v"}, sqldb.Conflict("id"), sqldb.Update("version"))
		is(t, err, tinystore.ErrInvalid)
		_, err = tasks.Where(sqldb.Eq{"id": 1}).Update(ctx, sqldb.Set{"version": 9})
		is(t, err, tinystore.ErrInvalid)

		both := tasks.Where(sqldb.Eq{"id": []int64{1, 2}})
		_, err = both.Update(ctx, sqldb.Set{"title": "z"}, sqldb.IfVersion(0))
		is(t, err, tinystore.ErrConflict)
		if !strings.Contains(err.Error(), "the row is at version 2, not 0") {
			t.Fatalf("refused %v", err)
		}
		if b, _ := ways.Must2(tasks.Where(sqldb.Eq{"id": 2}).One(ctx)); b.Title != "b" {
			t.Fatalf("none %+v", b)
		}
		ways.Must(tasks.Where(sqldb.Eq{"id": 2}).Update(ctx, sqldb.Set{"title": "b2"}))
		ways.Must(tasks.Where(sqldb.Eq{"id": 2}).Update(ctx, sqldb.Set{"title": "b3"}))
		if done := ways.Must(both.Update(ctx, sqldb.Set{"title": "z"}, sqldb.IfVersion(2))); done.Changes != 2 {
			t.Fatalf("all %+v", done)
		}
		if done := ways.Must(tasks.Where(sqldb.Eq{"id": 9}).Update(ctx, sqldb.Set{"title": "z"}, sqldb.IfVersion(0))); done.Changes != 0 {
			t.Fatalf("no row %+v", done)
		}
		_, err = sqldb.OpenTable[Task](db, "tasks").Where(sqldb.Eq{"id": 1}).Update(ctx, sqldb.Set{"title": "z"}, sqldb.IfVersion(3))
		is(t, err, tinystore.ErrInvalid)

		err = db.Tx(ctx, func(tx *sqldb.Tx) error {
			one := sqldb.OpenTable[Task](tx, "tasks", sqldb.Deleted("deleted_at"), sqldb.Version("version")).Where(sqldb.Eq{"id": 1})
			if done, err := one.Update(ctx, sqldb.Set{"title": "in tx"}, sqldb.IfVersion(3)); err != nil || done.Changes != 1 {
				return fmt.Errorf("update %+v: %w", done, err)
			}
			if _, err := one.Delete(ctx, sqldb.IfVersion(3)); !errors.Is(err, tinystore.ErrConflict) {
				return fmt.Errorf("delete from 3: %w", err)
			}
			_, err := one.Delete(ctx, sqldb.IfVersion(4))
			return err
		})
		if err != nil {
			t.Fatal(err)
		}
		if got, _ := ways.Must2(tasks.DeletedOnly().Where(sqldb.Eq{"id": 1}).One(ctx)); got.Title != "in tx" {
			t.Fatalf("in tx %+v", got)
		}
	})
}

const marksTables = `create table works (id text primary key, grade text, gone_at integer);
create table tasks (id integer primary key, title text, deleted_at integer);
create table versioned (id integer primary key, title text, deleted_at integer, version integer not null default 0)`

type Grade struct {
	ID    string
	Grade string
}

type Marked struct {
	ID        int64
	Title     string
	DeletedAt *int64
}

// contract: SQL-25
func TestATablesDeleteAndAMirrorsGoneMarkWithTheStoresClockInTheUnitTheirColumnNames(t *testing.T) {
	at := time.Date(2026, 11, 27, 9, 0, 0, 750_000_000, time.UTC)
	opens := []struct {
		name  string
		ready bool
		opts  []tinystore.Option
	}{
		{"the core in this process", ways.Library() != "", []tinystore.Option{tinystore.Library(ways.Library())}},
		{"a private child", ways.Binary() != "", []tinystore.Option{tinystore.Private(), tinystore.Binary(ways.Binary())}},
	}
	for _, way := range opens {
		t.Run(way.name, func(t *testing.T) {
			if !way.ready {
				t.Skip("not built here")
			}
			defer ways.Recover(t)
			ctx := context.Background()
			store := ways.Must(tinystore.Open(ctx, t.TempDir(), append(way.opts, tinystore.Clock(at))...))
			defer store.Close()
			migrations := fstest.MapFS{"0001_marks.sql": {Data: []byte(marksTables)}}
			db := ways.Must(sqldb.Open(ctx, store, "uni", sqldb.Migrations(migrations)))
			scalar := func(text string) int64 { return ways.Must(sqldb.Scalar[int64](ctx, db, text)) }

			works := sqldb.OpenMirror[Grade](db, "works", sqldb.MirrorOptions{Key: []string{"id"}, Gone: "gone_at", GoneUnit: sqldb.Seconds})
			ways.Must(works.Replace(ctx, nil, []Grade{{"a", "4"}, {"b", "5"}}))
			ways.Must(works.Replace(ctx, nil, []Grade{{"a", "4"}}))
			seconds := at.Unix()
			if gone := scalar(`select gone_at from works where id = 'b'`); gone != seconds {
				t.Fatalf("gone at %d, want the clock's second %d", gone, seconds)
			}

			tasks := sqldb.OpenTable[Marked](db, "tasks", sqldb.Deleted("deleted_at", sqldb.Seconds))
			ways.Must(tasks.InsertMany(ctx, []Marked{{ID: 1, Title: "draft"}, {ID: 2, Title: "plan"}}))
			ways.Must(0, store.Clock().Advance(ctx, 24*time.Hour))
			ways.Must(tasks.Where(sqldb.Eq{"id": 1}).Delete(ctx))
			day := int64(86_400)
			if marked := scalar(`select deleted_at from tasks where id = 1`); marked != seconds+day {
				t.Fatalf("marked %d, want %d", marked, seconds+day)
			}
			ways.Must(sqldb.OpenTable[Marked](db, "tasks", sqldb.Deleted("deleted_at")).Where(sqldb.Eq{"id": 2}).Delete(ctx))
			if marked := scalar(`select deleted_at from tasks where id = 2`); marked != at.UnixMilli()+day*1000 {
				t.Fatalf("marked %d, want %d", marked, at.UnixMilli()+day*1000)
			}
			// a purge asked in seconds finds the mark kept in seconds, and not the one in milliseconds
			purged := ways.Must(tasks.DeletedOnly().Where(sqldb.SQL("deleted_at <= ?", seconds+day)).Purge(ctx))
			if purged.Changes != 1 {
				t.Fatalf("purged %+v", purged)
			}

			// IfVersion's update runs in a transaction, and marks there by the same clock
			versioned := sqldb.OpenTable[Marked](db, "versioned", sqldb.Deleted("deleted_at", sqldb.Seconds), sqldb.Version("version"))
			ways.Must(versioned.Insert(ctx, Marked{ID: 1, Title: "kept"}))
			ways.Must(versioned.Where(sqldb.Eq{"id": 1}).Delete(ctx, sqldb.IfVersion(0)))
			if marked := scalar(`select deleted_at from versioned where id = 1`); marked != seconds+day {
				t.Fatalf("marked with IfVersion %d, want %d", marked, seconds+day)
			}

			_, err := sqldb.OpenTable[Marked](db, "tasks", sqldb.Deleted("deleted_at", "min")).Count(ctx)
			is(t, err, tinystore.ErrInvalid)
			if !strings.Contains(err.Error(), `a table's deleted option: a unit "min": a mark's time is s or ms`) {
				t.Fatalf("a table's unit: %v", err)
			}
			minutes := sqldb.OpenMirror[Grade](db, "works", sqldb.MirrorOptions{Key: []string{"id"}, Gone: "gone_at", GoneUnit: "min"})
			_, err = minutes.Replace(ctx, nil, []Grade{{"a", "4"}})
			is(t, err, tinystore.ErrInvalid)
			if !strings.Contains(err.Error(), `sql uni: mirror works: a mirror's gone option: a unit "min": a mark's time is s or ms`) {
				t.Fatalf("a mirror's unit: %v", err)
			}
		})
	}
}

const pastTables = `create table tasks (
    id         integer primary key,
    title      text not null,
    done       integer not null default 0,
    updated_by text,
    deleted_at integer,
    version    integer not null default 0
) strict;
create table tasks_history (
    id         integer not null,
    title      text not null,
    done       integer not null,
    updated_by text,
    deleted_at integer,
    version    integer not null,
    changed_at integer not null,
    primary key (id, version)
) strict;
create table grades (
    student text not null,
    course  integer not null,
    mark    integer not null,
    version integer not null default 0,
    primary key (course, student)
) strict;
create table grades_history (
    student    text not null,
    course     integer not null,
    mark       integer not null,
    version    integer not null,
    changed_at integer not null,
    primary key (course, student, version)
) strict`

type Versioned struct {
	ID        int64
	Title     string
	Done      bool
	UpdatedBy string
	DeletedAt *time.Time
	Version   int64
}

func past(t *testing.T, store *tinystore.Store) *sqldb.DB {
	t.Helper()
	migrations := fstest.MapFS{"0001_past.sql": {Data: []byte(pastTables)}}
	return ways.Must(sqldb.Open(context.Background(), store, "past", sqldb.Migrations(migrations)))
}

// versioned is the tasks a handle keeps the past versions of, as history says.
func versioned(r sqldb.Runner, history sqldb.History) *sqldb.Table[Versioned] {
	return sqldb.OpenTable[Versioned](r, "tasks", sqldb.Deleted("deleted_at"), sqldb.Version("version"), history)
}

// versions are the versions a history gave, the newest first: each its number and its title.
func versions(past []sqldb.Past[Versioned]) []string {
	out := make([]string, len(past))
	for i, each := range past {
		out[i] = fmt.Sprintf("%d %s", each.Row.Version, each.Row.Title)
	}
	return out
}

func wantVersions(t *testing.T, past []sqldb.Past[Versioned], want ...string) {
	t.Helper()
	if got := versions(past); !slices.Equal(got, want) {
		t.Fatalf("versions %q, want %q", got, want)
	}
}

func refusedWith(t *testing.T, err error, why string) {
	t.Helper()
	is(t, err, tinystore.ErrInvalid)
	if !strings.Contains(err.Error(), why) {
		t.Fatalf("refused %v, want %s", err, why)
	}
}

// contract: SQL-29
func TestEveryEditOfAHandleKeepsTheRowAsItWasAsTheTableReadsOneAndWhen(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := past(t, store)
		tasks := versioned(db, sqldb.History{Table: "tasks_history"})
		ways.Must(tasks.Insert(ctx, Versioned{ID: 1, Title: "v0"}))
		wantVersions(t, ways.Must(tasks.History(ctx, 1)))
		one := tasks.Where(sqldb.Eq{"id": 1})
		started := time.Now()
		ways.Must(one.Update(ctx, sqldb.Set{"title": "v1", "done": true}))
		ways.Must(one.Update(ctx, sqldb.Set{"title": "v2"}, sqldb.IfVersion(1)))
		ways.Must(one.Delete(ctx))
		ways.Must(one.Restore(ctx))
		ways.Must(tasks.Upsert(ctx, Versioned{ID: 1, Title: "v5"}, sqldb.Conflict("id"), sqldb.Update("title")))
		if back, _ := ways.Must2(one.One(ctx)); back.Title != "v5" || back.Version != 5 {
			t.Fatalf("back %+v", back)
		}

		kept := ways.Must(tasks.History(ctx, 1))
		wantVersions(t, kept, "4 v2", "3 v2", "2 v2", "1 v1", "0 v0")
		if !kept[0].Row.Done || kept[4].Row.Done {
			t.Fatalf("done %+v", kept)
		}
		if kept[1].Row.DeletedAt == nil || kept[2].Row.DeletedAt != nil {
			t.Fatalf("the mark is a version too: %+v", kept)
		}
		for _, each := range kept {
			if away := each.At.Sub(started).Abs(); away > time.Minute {
				t.Fatalf("replaced %v from now", away)
			}
		}
		rows := sqldb.OpenTable[sqldb.Row](db, "tasks", sqldb.Version("version"), sqldb.History{Table: "tasks_history"})
		if _, found := ways.Must(rows.History(ctx, 1))[0].Row["changed_at"]; found {
			t.Fatal("changed_at is the entry's At, and no column of its row")
		}

		ways.Must(db.Exec(ctx, `update tasks set title = 'by hand' where id = 1`))
		if err := db.Batch(ctx, sqldb.SQL(`update tasks set title = 'in a batch' where id = 1`)); err != nil {
			t.Fatal(err)
		}
		ways.Must(one.Update(ctx, sqldb.Set{"title": "v8"}))
		wantVersions(t, ways.Must(tasks.History(ctx, 1))[:2], "7 in a batch", "6 by hand")
	})
}

// contract: SQL-29
func TestAnEditThatConflictsMeetsNoRowOrRollsBackKeepsNothing(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := past(t, store)
		history := sqldb.History{Table: "tasks_history"}
		tasks := versioned(db, history)
		ways.Must(tasks.Insert(ctx, Versioned{ID: 1, Title: "v0"}))
		_, err := tasks.Where(sqldb.Eq{"id": 1}).Update(ctx, sqldb.Set{"title": "late"}, sqldb.IfVersion(7))
		is(t, err, tinystore.ErrConflict)
		if done := ways.Must(tasks.Where(sqldb.Eq{"id": 2}).Update(ctx, sqldb.Set{"title": "no one"})); done.Changes != 0 {
			t.Fatalf("no one's %+v", done)
		}

		changed := errors.New("changed my mind")
		var inside []sqldb.Past[Versioned]
		err = db.Tx(ctx, func(tx *sqldb.Tx) error {
			tasks := versioned(tx, history)
			if _, err := tasks.Where(sqldb.Eq{"id": 1}).Update(ctx, sqldb.Set{"title": "undone"}, sqldb.IfVersion(0)); err != nil {
				return err
			}
			if _, err := tasks.Upsert(ctx, Versioned{ID: 1, Title: "too"}, sqldb.Conflict("id"), sqldb.Update("title")); err != nil {
				return err
			}
			var err error
			if inside, err = tasks.History(ctx, 1); err != nil {
				return err
			}
			return changed
		})
		is(t, err, changed)
		wantVersions(t, inside, "1 undone", "0 v0")
		wantVersions(t, ways.Must(tasks.History(ctx, 1)))

		err = db.Tx(ctx, func(tx *sqldb.Tx) error {
			_, err := versioned(tx, history).Where(sqldb.Eq{"id": 1}).Delete(ctx)
			return err
		})
		if err != nil {
			t.Fatal(err)
		}
		wantVersions(t, ways.Must(tasks.History(ctx, 1)), "0 v0")
	})
}

// contract: SQL-30
func TestAHistoryHoldsTheNewestVersionsOfEachRowAndARowDeletedForGoodTakesItsOwn(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := past(t, store)
		history := sqldb.History{Table: "tasks_history", Keep: 3}
		tasks := versioned(db, history)
		ways.Must(tasks.InsertMany(ctx, []Versioned{{ID: 1, Title: "v0"}, {ID: 2, Title: "v0"}}))
		for edit := 1; edit <= 5; edit++ {
			both := tasks.Where(sqldb.Eq{"id": []int{1, 2}})
			if done := ways.Must(both.Update(ctx, sqldb.Set{"title": fmt.Sprintf("v%d", edit)})); done.Changes != 2 {
				t.Fatalf("both %+v", done)
			}
		}
		wantVersions(t, ways.Must(tasks.History(ctx, 1)), "4 v4", "3 v3", "2 v2")
		wantVersions(t, ways.Must(tasks.History(ctx, 2)), "4 v4", "3 v3", "2 v2")

		ways.Must(tasks.Where(sqldb.Eq{"id": 1}).Delete(ctx))
		wantVersions(t, ways.Must(tasks.History(ctx, 1)), "5 v5", "4 v4", "3 v3")
		if done := ways.Must(tasks.DeletedOnly().Where(sqldb.Eq{"id": 1}).Purge(ctx)); done.Changes != 1 {
			t.Fatalf("purged %+v", done)
		}
		wantVersions(t, ways.Must(tasks.History(ctx, 1)))
		wantVersions(t, ways.Must(tasks.History(ctx, 2)), "4 v4", "3 v3", "2 v2")
		unmarked := sqldb.OpenTable[Versioned](db, "tasks", sqldb.Version("version"), history)
		ways.Must(unmarked.Where(sqldb.Eq{"id": 2}).Delete(ctx))
		wantVersions(t, ways.Must(tasks.History(ctx, 2)))
	})
}

func TestTheHistoryOfAKeyOfSeveralColumnsTakesTheirValuesInItsOrder(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		type Course struct {
			Student string
			Course  int64
			Mark    int64
		}
		ctx := context.Background()
		grades := sqldb.OpenTable[Course](past(t, store), "grades", sqldb.Version("version"), sqldb.History{Table: "grades_history"})
		ways.Must(grades.Insert(ctx, Course{"ada", 7, 3}))
		ways.Must(grades.Where(sqldb.Eq{"student": "ada"}).Update(ctx, sqldb.Set{"mark": 5}))
		if kept := ways.Must(grades.History(ctx, 7, "ada")); len(kept) != 1 || kept[0].Row != (Course{"ada", 7, 3}) {
			t.Fatalf("kept %+v", kept)
		}
		if kept := ways.Must(grades.History(ctx, 8, "ada")); len(kept) != 0 {
			t.Fatalf("another row's %+v", kept)
		}
		_, err := grades.History(ctx, 7)
		refusedWith(t, err, "sql past: table grades: its key is (course, student), and History was given 1 values")
	})
}

// contract: SQL-31
func TestAHistoryThatCannotHoldItsTableAndAnEditWhoseAuthorIsUnsaidAreRefused(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		db := past(t, store)
		tasks := versioned(db, sqldb.History{Table: "tasks_history", By: "updated_by"})
		ways.Must(tasks.Insert(ctx, Versioned{ID: 1, Title: "v0", UpdatedBy: "ann"}))
		one := tasks.Where(sqldb.Eq{"id": 1})
		_, err := one.Update(ctx, sqldb.Set{"title": "whose?"})
		refusedWith(t, err, "sql past: table tasks: an update sets updated_by, who makes it: the history tells versions by it")
		_, err = tasks.Upsert(ctx, Versioned{ID: 1, Title: "whose?", UpdatedBy: "ben"}, sqldb.Conflict("id"), sqldb.Update("title"))
		refusedWith(t, err, "sql past: table tasks: an upsert sets updated_by, who makes it: the history tells versions by it")

		ways.Must(db.Exec(ctx, `alter table tasks add column priority integer`))
		_, err = one.Update(ctx, sqldb.Set{"title": "v1", "updated_by": "ben"})
		refusedWith(t, err, "table tasks: its history tasks_history has no column priority: add it in a migration")
		if title := ways.Must(sqldb.Scalar[string](ctx, db, `select title from tasks`)); title != "v0" {
			t.Fatalf("a refused edit wrote %s", title)
		}
		if n := ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from tasks_history`)); n != 0 {
			t.Fatalf("a refused edit kept %d", n)
		}

		for _, refused := range []struct {
			opts []sqldb.TableOption
			why  string
		}{
			{[]sqldb.TableOption{sqldb.History{Table: "tasks_history"}}, "open the table with a version column"},
			{[]sqldb.TableOption{sqldb.Version("version"), sqldb.History{Table: "tasks_history", Keep: -1}}, "a history keeps 1 version at least"},
			{[]sqldb.TableOption{sqldb.Version("version"), sqldb.History{Table: "tasks_history", Merge: -time.Second}}, "a history's merge of -1s"},
			{[]sqldb.TableOption{sqldb.Version("version"), sqldb.History{}}, "a history names its table"},
		} {
			_, err := sqldb.OpenTable[Versioned](db, "tasks", refused.opts...).Where(sqldb.Eq{"id": 1}).Update(ctx, sqldb.Set{"title": "v1"})
			refusedWith(t, err, refused.why)
		}
		_, err = sqldb.OpenTable[Versioned](db, "tasks", sqldb.Version("version")).History(ctx, 1)
		refusedWith(t, err, "open the table with sqldb.History")
	})
}

// contract: SQL-30, SQL-31
func TestAHistoryMergesOneAuthorsEditsWithinItsSpanOnTheStoresClock(t *testing.T) {
	start := time.Date(2026, 12, 1, 9, 0, 0, 750_000_000, time.UTC)
	opens := []struct {
		name  string
		ready bool
		opts  []tinystore.Option
	}{
		{"the core in this process", ways.Library() != "", []tinystore.Option{tinystore.Library(ways.Library())}},
		{"a private child", ways.Binary() != "", []tinystore.Option{tinystore.Private(), tinystore.Binary(ways.Binary())}},
	}
	for _, way := range opens {
		t.Run(way.name, func(t *testing.T) {
			if !way.ready {
				t.Skip("not built here")
			}
			defer ways.Recover(t)
			ctx := context.Background()
			store := ways.Must(tinystore.Open(ctx, t.TempDir(), append(way.opts, tinystore.Clock(start))...))
			defer store.Close()
			db := past(t, store)
			tasks := versioned(db, sqldb.History{Table: "tasks_history", Merge: 10 * time.Minute, By: "updated_by"})
			ways.Must(tasks.Insert(ctx, Versioned{ID: 1, Title: "v0", UpdatedBy: "ann"}))
			one := tasks.Where(sqldb.Eq{"id": 1})
			edit := func(by, title string) {
				ways.Must(one.Update(ctx, sqldb.Set{"title": title, "updated_by": by}))
				ways.Must(0, store.Clock().Advance(ctx, time.Minute))
			}
			// the newest version kept, and when it was replaced after the start
			newest := func(want string, after time.Duration) {
				t.Helper()
				kept := ways.Must(tasks.History(ctx, 1))
				wantVersions(t, kept[:1], want)
				if at := kept[0].At.Sub(start); at != after {
					t.Fatalf("%s replaced after %v, want %v", want, at, after)
				}
			}

			edit("ann", "ann 1")
			edit("ann", "ann 2")
			edit("ann", "ann 3")
			newest("0 v0", 0)
			edit("ben", "ben 1")
			edit("ben", "ben 2")
			newest("3 ann 3", 3*time.Minute)
			ways.Must(0, store.Clock().Advance(ctx, 10*time.Minute))
			edit("ben", "ben 3")
			newest("5 ben 2", 15*time.Minute)
			// a delete names no one, and merges with nothing
			ways.Must(one.Delete(ctx))
			newest("6 ben 3", 16*time.Minute)
			wantVersions(t, ways.Must(tasks.History(ctx, 1)), "6 ben 3", "5 ben 2", "3 ann 3", "0 v0")

			inSeconds := sqldb.OpenTable[Versioned](db, "tasks", sqldb.Deleted("deleted_at", sqldb.Seconds), sqldb.Version("version"),
				sqldb.History{Table: "tasks_history"})
			ways.Must(inSeconds.Insert(ctx, Versioned{ID: 2, Title: "v0"}))
			ways.Must(inSeconds.Where(sqldb.Eq{"id": 2}).Update(ctx, sqldb.Set{"title": "v1"}))
			second := start.Add(16 * time.Minute).Truncate(time.Second)
			if kept := ways.Must(sqldb.Scalar[int64](ctx, db, `select changed_at from tasks_history where id = 2`)); kept != second.Unix() {
				t.Fatalf("kept %d, want the clock's second %d", kept, second.Unix())
			}
			if at := ways.Must(inSeconds.History(ctx, 2))[0].At; !at.Equal(second) {
				t.Fatalf("replaced at %v, want %v", at, second)
			}
		})
	}
}

// contract: ERR-08
func TestAMigrationNamedByItsNumberAloneSaysHowOneIsNamed(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		_, err := sqldb.Open(context.Background(), store, "named", sqldb.MigrationFiles(map[string]string{"0001": "create table notes (id text)"}))
		var refused *tinystore.Error
		if !errors.As(err, &refused) || !errors.Is(err, tinystore.ErrInvalid) || refused.Reason != "sql/migration-name" ||
			!strings.Contains(refused.Fix, `sqldb.MigrationFiles(map[string]string{"0001_notes.sql": "create table …"})`) {
			t.Fatalf("a migration named 0001: %v", err)
		}
	})
}
